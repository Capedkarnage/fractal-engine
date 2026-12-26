use std::{
    cell::RefCell,
    collections::HashMap,
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};
use bytemuck::Zeroable;
use cgmath::{Euler, InnerSpace, Matrix, Matrix3, Matrix4, Quaternion, Rad, SquareMatrix, Vector3};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::core::{
    components::{
        camera::{Camera, CameraMode},
        light::{Light, LightType},
        material::MaterialShader,
        material::{BlendMode, CullMode, Material as MaterialSettings},
        mesh3d::{Mesh3D, PrimitiveKind, PrimitiveShape},
        sprite2d::Sprite2D,
        ui::{UiButton, UiFrame, UiImage, UiRectF, UiText, UiViewport, collect_ui_nodes},
        viewport::Viewport,
        world_environment::{ToneMapping, WorldEnvironment},
    },
    physics::{Collider2D, Collider3D, ColliderShape2D, ColliderShape3D},
    scene::{Object, Scene},
    transform::{ChunkPosition3D, Transform2D, Transform3D},
};

#[cfg(test)]
use crate::core::components::ui::{UiDimension, UiLayout, UiRect, resolve_layout_rect};

use super::{
    anti_aliasing::AntiAliasing,
    model::{BoundingSphere, DrawModel, Material as GpuMaterial, Model, ModelVertex, Vertex},
    resources,
    texture::Texture,
};

#[rustfmt::skip]
const OPENGL_TO_WGPU_MATRIX: Matrix4<f32> = Matrix4::from_cols(
    cgmath::Vector4::new(1.0, 0.0, 0.0, 0.0),
    cgmath::Vector4::new(0.0, 1.0, 0.0, 0.0),
    cgmath::Vector4::new(0.0, 0.0, 0.5, 0.0),
    cgmath::Vector4::new(0.0, 0.0, 0.5, 1.0),
);

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    view_position: [f32; 4],
    view_proj: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct InstanceRaw {
    model: [[f32; 4]; 4],
    normal: [[f32; 3]; 3],
    debug_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct UiVertex {
    position: [f32; 2],
    tex_coords: [f32; 2],
    color: [f32; 4],
}

impl Vertex for UiVertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRIBUTES,
        }
    }
}

struct UiDrawCall {
    vertices: Range<u32>,
    bind_group: wgpu::BindGroup,
    clip_rect: Option<UiRectF>,
}

struct PendingUiDraw {
    vertices: Vec<UiVertex>,
    texture: Rc<Texture>,
    z_index: i32,
    order: usize,
    clip_rect: Option<UiRectF>,
}

const UI_FONT_SIZE: f32 = 24.0;
const UI_FONT_CELL_SIZE: u32 = 40;
const UI_FONT_ATLAS_WIDTH: u32 = 640;
const UI_FONT_ATLAS_HEIGHT: u32 = 320;

#[derive(Clone, Copy)]
struct UiGlyph {
    width: usize,
    height: usize,
    xmin: i32,
    ymin: i32,
    advance_width: f32,
    uv: [f32; 4],
}

struct UiFontMetrics {
    glyphs: HashMap<char, UiGlyph>,
    ascent: f32,
    line_height: f32,
}

struct UiFontData {
    image: image::RgbaImage,
    metrics: UiFontMetrics,
}

struct UiFontAtlas {
    texture: Rc<Texture>,
    metrics: UiFontMetrics,
}

impl UiFontAtlas {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self> {
        Self::from_bytes(
            device,
            queue,
            include_bytes!("../../../res/fonts/InterVariable.ttf"),
            "Built-in Inter",
        )
    }

    fn from_bytes(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bytes: &[u8],
        label: &str,
    ) -> Result<Self> {
        let font_data = rasterize_ui_font(bytes, label)?;
        let image = image::DynamicImage::ImageRgba8(font_data.image);
        let texture = Texture::from_image_with_filter(
            device,
            queue,
            &image,
            Some(label),
            false,
            wgpu::FilterMode::Linear,
        )?;
        Ok(Self {
            texture: Rc::new(texture),
            metrics: font_data.metrics,
        })
    }
}

fn rasterize_ui_font(bytes: &[u8], label: &str) -> Result<UiFontData> {
    let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
        .map_err(|error| anyhow!("Failed to load UI font '{label}': {error}"))?;
    let line_metrics = font
        .horizontal_line_metrics(UI_FONT_SIZE)
        .ok_or_else(|| anyhow!("UI font '{label}' has no horizontal line metrics"))?;
    let mut image = image::RgbaImage::from_pixel(
        UI_FONT_ATLAS_WIDTH,
        UI_FONT_ATLAS_HEIGHT,
        image::Rgba([255, 255, 255, 0]),
    );
    let mut glyphs = HashMap::new();

    for (index, character) in (32_u8..127).map(char::from).enumerate() {
        let column = index as u32 % (UI_FONT_ATLAS_WIDTH / UI_FONT_CELL_SIZE);
        let row = index as u32 / (UI_FONT_ATLAS_WIDTH / UI_FONT_CELL_SIZE);
        let x = column * UI_FONT_CELL_SIZE + 2;
        let y = row * UI_FONT_CELL_SIZE + 2;
        let (metrics, bitmap) = font.rasterize(character, UI_FONT_SIZE);
        if metrics.width as u32 + 4 > UI_FONT_CELL_SIZE
            || metrics.height as u32 + 4 > UI_FONT_CELL_SIZE
        {
            bail!("Glyph '{character}' in UI font '{label}' exceeds its font-atlas cell");
        }

        for bitmap_y in 0..metrics.height {
            for bitmap_x in 0..metrics.width {
                let coverage = bitmap[bitmap_y * metrics.width + bitmap_x];
                image.put_pixel(
                    x + bitmap_x as u32,
                    y + bitmap_y as u32,
                    image::Rgba([255, 255, 255, coverage]),
                );
            }
        }

        // Include 1px of the 2px transparent border so bilinear filtering
        // completes its edge ramp inside the quad instead of clipping at the edge
        let pad = 1.0_f32;
        let (u_min, u_max) = if metrics.width == 0 {
            (0.0, 0.0)
        } else {
            (
                (x as f32 - pad) / UI_FONT_ATLAS_WIDTH as f32,
                (x as f32 + metrics.width as f32 + pad) / UI_FONT_ATLAS_WIDTH as f32,
            )
        };
        let (v_min, v_max) = if metrics.height == 0 {
            (0.0, 0.0)
        } else {
            (
                (y as f32 - pad) / UI_FONT_ATLAS_HEIGHT as f32,
                (y as f32 + metrics.height as f32 + pad) / UI_FONT_ATLAS_HEIGHT as f32,
            )
        };
        glyphs.insert(
            character,
            UiGlyph {
                width: metrics.width,
                height: metrics.height,
                xmin: metrics.xmin,
                ymin: metrics.ymin,
                advance_width: metrics.advance_width,
                uv: [u_min, v_min, u_max, v_max],
            },
        );
    }

    Ok(UiFontData {
        image,
        metrics: UiFontMetrics {
            glyphs,
            ascent: line_metrics.ascent,
            line_height: line_metrics.new_line_size,
        },
    })
}

impl Vertex for InstanceRaw {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        use std::mem;

        wgpu::VertexBufferLayout {
            array_stride: mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: mem::size_of::<[f32; 4]>() as wgpu::BufferAddress,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: mem::size_of::<[f32; 8]>() as wgpu::BufferAddress,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: mem::size_of::<[f32; 12]>() as wgpu::BufferAddress,
                    shader_location: 8,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: mem::size_of::<[f32; 16]>() as wgpu::BufferAddress,
                    shader_location: 9,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: mem::size_of::<[f32; 19]>() as wgpu::BufferAddress,
                    shader_location: 10,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: mem::size_of::<[f32; 22]>() as wgpu::BufferAddress,
                    shader_location: 11,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: mem::size_of::<[f32; 25]>() as wgpu::BufferAddress,
                    shader_location: 12,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

impl InstanceRaw {
    fn from_world_transform(world: Matrix4<f32>, debug_color: [f32; 3]) -> Self {
        let linear = Matrix3::from_cols(world.x.truncate(), world.y.truncate(), world.z.truncate());
        let normal = linear
            .invert()
            .map(|matrix| matrix.transpose())
            .unwrap_or_else(Matrix3::identity);

        Self {
            model: world.into(),
            normal: normal.into(),
            debug_color: [debug_color[0], debug_color[1], debug_color[2], 1.0],
        }
    }
}

pub const MAX_LIGHTS_PER_SCENE: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuLight {
    position: [f32; 4],
    direction: [f32; 4],
    color_intensity: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LightUniform {
    count: [u32; 4],
    lights: [GpuLight; MAX_LIGHTS_PER_SCENE],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct EnvironmentUniform {
    ambient: [f32; 4],
    fog_color: [f32; 4],
    fog_parameters: [f32; 4],
    tone_parameters: [f32; 4],
    color_adjustments: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BackgroundUniform {
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TaaParameters {
    inverse_current_view_projection: [[f32; 4]; 4],
    previous_view_projection: [[f32; 4]; 4],
    feedback: f32,
    history_valid: u32,
    current_jitter_uv: [f32; 2],
}

struct TaaTargets {
    history_colors: [Texture; 2],
    history_depths: [Texture; 2],
    bind_groups: [wgpu::BindGroup; 2],
}

struct CameraFrame {
    view_position: [f32; 4],
    view_projection: Matrix4<f32>,
    viewport_pixels: [u32; 4],
    mode: CameraMode,
    position: ChunkPosition3D,
}

#[derive(Clone, Copy)]
struct ChunkAwareTransform {
    position: ChunkPosition3D,
    linear: Matrix3<f32>,
}

impl ChunkAwareTransform {
    fn identity() -> Self {
        Self {
            position: ChunkPosition3D::origin(0.0),
            linear: Matrix3::identity(),
        }
    }

    fn matrix_relative_to(self, origin: ChunkPosition3D) -> Matrix4<f32> {
        Matrix4::from_translation(self.position.relative_to(origin)) * Matrix4::from(self.linear)
    }
}

struct ViewportFrame {
    root: Object,
    display_object_id: usize,
    parent_transform: ChunkAwareTransform,
    parent_transform_2d: ChunkAwareTransform,
    camera: CameraFrame,
    light_uniform: LightUniform,
    environment_uniform: EnvironmentUniform,
    background: BackgroundUniform,
    draw_items: Range<usize>,
    collider_draw_items: Range<usize>,
    sprite_draws: Range<usize>,
}

struct ViewportRenderTargets {
    width: u32,
    height: u32,
    anti_aliasing: AntiAliasing,
    output: Rc<Texture>,
    intermediate: Option<Texture>,
    depth: Option<Texture>,
}

struct ViewportImage {
    texture: Rc<Texture>,
    uv_max: [f32; 2],
}

struct ViewportBindings {
    _light_buffer: wgpu::Buffer,
    light_bind_group: wgpu::BindGroup,
    _environment_buffer: wgpu::Buffer,
    environment_bind_group: wgpu::BindGroup,
    _background_buffer: wgpu::Buffer,
    background_bind_group: wgpu::BindGroup,
}

impl EnvironmentUniform {
    fn from_environment(environment: Option<WorldEnvironment>) -> Self {
        let Some(environment) = environment else {
            return Self {
                ambient: [0.0; 4],
                fog_color: [0.0; 4],
                fog_parameters: [0.0, 1.0, 0.0, 0.0],
                tone_parameters: [0.0, 0.0, 1.0, 1.0],
                color_adjustments: [1.0, 0.0, 0.0, 0.0],
            };
        };

        let ambient_color = environment.ambient_color();
        let (fog_color, fog_parameters) =
            environment
                .fog()
                .map_or(([0.0; 4], [0.0, 1.0, 0.0, 0.0]), |fog| {
                    let color = fog.color();
                    (
                        [color.x, color.y, color.z, 1.0],
                        [fog.start(), fog.end(), 1.0, 0.0],
                    )
                });
        let tone_mapping = match environment.tone_mapping() {
            ToneMapping::Linear => 0.0,
            ToneMapping::Reinhard => 1.0,
            ToneMapping::Aces => 2.0,
        };
        let (brightness, contrast, saturation) = environment.color_adjustments();

        Self {
            ambient: [
                ambient_color.x,
                ambient_color.y,
                ambient_color.z,
                environment.ambient_energy(),
            ],
            fog_color,
            fog_parameters,
            tone_parameters: [tone_mapping, environment.exposure(), brightness, contrast],
            color_adjustments: [saturation, 0.0, 0.0, 0.0],
        }
    }
}

struct DrawItem {
    model: Rc<Model>,
    instance: InstanceRaw,
    material_keys: Vec<Option<String>>,
    sort_position: Vector3<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct MaterialPipelineState {
    cull_mode: CullMode,
    blend_mode: BlendMode,
    depth_test_enabled: bool,
    depth_write_enabled: bool,
    wireframe: bool,
}

impl Default for MaterialPipelineState {
    fn default() -> Self {
        Self {
            cull_mode: CullMode::Back,
            blend_mode: BlendMode::Opaque,
            depth_test_enabled: true,
            depth_write_enabled: true,
            wireframe: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MaterialPipelineKey {
    shader_key: Option<String>,
    sample_count: u32,
    state: MaterialPipelineState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FpsStats {
    pub min_fps: f32,
    pub max_fps: f32,
    pub average_fps: f32,
    pub average_frame_time_ms: f32,
}

#[derive(Default)]
struct FpsAccumulator {
    frame_count: u32,
    total_frame_time_seconds: f32,
    min_fps: f32,
    max_fps: f32,
}

impl FpsAccumulator {
    fn record(&mut self, frame_time_seconds: f32) {
        if frame_time_seconds <= 0.0 {
            return;
        }

        let fps = 1.0 / frame_time_seconds;
        self.frame_count += 1;
        self.total_frame_time_seconds += frame_time_seconds;
        self.min_fps = if self.frame_count == 1 {
            fps
        } else {
            self.min_fps.min(fps)
        };
        self.max_fps = self.max_fps.max(fps);
    }

    fn finish(&self, interval_seconds: f32) -> Option<FpsStats> {
        if self.frame_count == 0 || interval_seconds <= 0.0 {
            return None;
        }

        Some(FpsStats {
            min_fps: self.min_fps,
            max_fps: self.max_fps,
            average_fps: self.frame_count as f32 / interval_seconds,
            average_frame_time_ms: self.total_frame_time_seconds / self.frame_count as f32 * 1000.0,
        })
    }
}

#[derive(Clone, Copy)]
struct FrustumPlane {
    normal: Vector3<f32>,
    distance: f32,
}

struct Frustum {
    planes: [FrustumPlane; 6],
}

impl Frustum {
    fn from_view_projection(matrix: Matrix4<f32>) -> Self {
        let rows = [
            [matrix.x.x, matrix.y.x, matrix.z.x, matrix.w.x],
            [matrix.x.y, matrix.y.y, matrix.z.y, matrix.w.y],
            [matrix.x.z, matrix.y.z, matrix.z.z, matrix.w.z],
            [matrix.x.w, matrix.y.w, matrix.z.w, matrix.w.w],
        ];
        let coefficients = [
            add_rows(rows[3], rows[0]),
            subtract_rows(rows[3], rows[0]),
            add_rows(rows[3], rows[1]),
            subtract_rows(rows[3], rows[1]),
            rows[2],
            subtract_rows(rows[3], rows[2]),
        ];

        Self {
            planes: coefficients.map(|coefficients| {
                let normal = Vector3::new(coefficients[0], coefficients[1], coefficients[2]);
                let length = normal.magnitude();
                if length > f32::EPSILON && length.is_finite() {
                    FrustumPlane {
                        normal: normal / length,
                        distance: coefficients[3] / length,
                    }
                } else {
                    FrustumPlane {
                        normal: Vector3::new(0.0, 0.0, 0.0),
                        distance: f32::INFINITY,
                    }
                }
            }),
        }
    }

    fn intersects_sphere(&self, center: Vector3<f32>, radius: f32) -> bool {
        self.planes
            .iter()
            .all(|plane| plane.normal.dot(center) + plane.distance >= -radius)
    }
}

fn add_rows(left: [f32; 4], right: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|index| left[index] + right[index])
}

fn subtract_rows(left: [f32; 4], right: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|index| left[index] - right[index])
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    surface_format: wgpu::TextureFormat,
    is_surface_configured: bool,
    scene_pipeline_layout: wgpu::PipelineLayout,
    camera_bind_group_layout: wgpu::BindGroupLayout,
    light_bind_group_layout: wgpu::BindGroupLayout,
    environment_bind_group_layout: wgpu::BindGroupLayout,
    background_bind_group_layout: wgpu::BindGroupLayout,
    background_pipeline_layout: wgpu::PipelineLayout,
    background_pipeline: wgpu::RenderPipeline,
    render_pipeline: wgpu::RenderPipeline,
    wireframe_pipeline: wgpu::RenderPipeline,
    wireframe_enabled: bool,
    wireframe_overlay_enabled: bool,
    collider_view_enabled: bool,
    chunk_render_distance: u32,
    fxaa_pipeline: wgpu::RenderPipeline,
    fxaa_bind_group_layout: wgpu::BindGroupLayout,
    taa_pipeline: wgpu::RenderPipeline,
    taa_bind_group_layout: wgpu::BindGroupLayout,
    taa_uniform_buffer: wgpu::Buffer,
    postprocess_sampler: wgpu::Sampler,
    postprocess_color: Option<Texture>,
    taa_targets: Option<TaaTargets>,
    anti_aliasing: AntiAliasing,
    supported_msaa: [bool; 4],
    history_index: usize,
    taa_frame_index: u32,
    history_valid: bool,
    previous_view_projection: Matrix4<f32>,
    previous_camera_position: Option<ChunkPosition3D>,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    ui_texture_bind_group_layout: wgpu::BindGroupLayout,
    ui_pipeline: wgpu::RenderPipeline,
    ui_white_texture: Rc<Texture>,
    default_material_texture: Rc<Texture>,
    default_material_normal_texture: Rc<Texture>,
    default_ui_font_atlas: UiFontAtlas,
    ui_font_atlases: RefCell<HashMap<String, UiFontAtlas>>,
    material_assets: RefCell<HashMap<String, Rc<GpuMaterial>>>,
    material_textures: RefCell<HashMap<(String, bool), Rc<Texture>>>,
    ui_vertex_buffer: wgpu::Buffer,
    ui_vertex_capacity: usize,
    primitive_models: HashMap<PrimitiveShape, Rc<Model>>,
    depth_texture: Texture,
    viewport_targets: Vec<ViewportRenderTargets>,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    clear_color: wgpu::Color,
    last_render_time: Option<Instant>,
    fps: f32,
    fps_window_start: Instant,
    fps_accumulator: FpsAccumulator,
    pending_fps_stats: Option<FpsStats>,
    material_shaders: RefCell<HashMap<String, MaterialShader>>,
    material_pipeline_states: RefCell<HashMap<String, MaterialPipelineState>>,
    custom_shader_sources: RefCell<HashMap<String, String>>,
    material_pipelines: RefCell<HashMap<MaterialPipelineKey, Arc<wgpu::RenderPipeline>>>,
    outline_hull_pipeline: wgpu::RenderPipeline,
}

impl Renderer {
    pub async fn new(window: Arc<Window>) -> Result<Self> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            #[cfg(not(target_arch = "wasm32"))]
            backends: wgpu::Backends::PRIMARY,
            #[cfg(target_arch = "wasm32")]
            backends: wgpu::Backends::GL,
            flags: Default::default(),
            memory_budget_thresholds: Default::default(),
            backend_options: Default::default(),
            display: None,
        });
        let surface = instance.create_surface(window)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: true,
            })
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Renderer Device"),
                required_features: wgpu::Features::empty(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                required_limits: if cfg!(target_arch = "wasm32") {
                    wgpu::Limits::downlevel_webgl2_defaults()
                } else {
                    wgpu::Limits::default()
                },
                memory_hints: Default::default(),
                trace: wgpu::Trace::Off,
                default_queue: wgpu::QueueDescriptor::default(),
            })
            .await?;

        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .find(|format| format.has_srgb_suffix())
            .or_else(|| surface_caps.formats.first())
            .copied()
            .ok_or_else(|| anyhow!("The surface exposes no supported formats"))?;
        let surface_sample_flags = adapter.get_texture_format_features(format).flags;
        let depth_sample_flags = adapter
            .get_texture_format_features(Texture::DEPTH_FORMAT)
            .flags;
        let supported_msaa = [2, 4, 8, 16].map(|sample_count| {
            surface_sample_flags.sample_count_supported(sample_count)
                && depth_sample_flags.sample_count_supported(sample_count)
        });
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: surface_caps
                .present_modes
                .first()
                .copied()
                .ok_or_else(|| anyhow!("The surface exposes no present modes"))?,
            alpha_mode: surface_caps
                .alpha_modes
                .first()
                .copied()
                .ok_or_else(|| anyhow!("The surface exposes no alpha modes"))?,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);

        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[
                    texture_layout_entry(
                        0,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                    ),
                    texture_layout_entry(
                        1,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                    texture_layout_entry(
                        2,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                    ),
                    texture_layout_entry(
                        3,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                    uniform_layout_entry(4, wgpu::ShaderStages::VERTEX_FRAGMENT),
                    texture_layout_entry(
                        5,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                    ),
                    texture_layout_entry(
                        6,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: std::num::NonZeroU64::new(16),
                        },
                        count: None,
                    },
                ],
                label: Some("Mesh Material Layout"),
            });
        let ui_texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[
                    texture_layout_entry(
                        0,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                    ),
                    texture_layout_entry(
                        1,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                ],
                label: Some("2D Image Layout"),
            });
        let ui_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("2D Pipeline Layout"),
            bind_group_layouts: &[Some(&ui_texture_bind_group_layout)],
            immediate_size: 0,
        });
        let ui_pipeline = create_ui_pipeline(&device, &ui_pipeline_layout, config.format);
        let white_pixel = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([255, 255, 255, 255]),
        ));
        let ui_white_texture = Rc::new(Texture::from_image(
            &device,
            &queue,
            &white_pixel,
            Some("2D White Pixel"),
            false,
        )?);
        let default_material_texture = create_solid_material_texture(
            &device,
            &queue,
            [255, 255, 255, 255],
            false,
            "Default Material Texture",
        )?;
        let default_material_normal_texture = create_solid_material_texture(
            &device,
            &queue,
            [128, 128, 255, 255],
            true,
            "Default Material Normal",
        )?;
        let default_ui_font_atlas = UiFontAtlas::new(&device, &queue)?;

        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[uniform_layout_entry(
                    0,
                    wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                )],
                label: Some("Camera Layout"),
            });
        let light_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[uniform_layout_entry(
                    0,
                    wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                )],
                label: Some("Light Layout"),
            });

        let environment_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[uniform_layout_entry(0, wgpu::ShaderStages::FRAGMENT)],
                label: Some("World Environment Layout"),
            });

        let background_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[uniform_layout_entry(0, wgpu::ShaderStages::FRAGMENT)],
                label: Some("Viewport Background Layout"),
            });
        let background_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Viewport Background Pipeline Layout"),
                bind_group_layouts: &[Some(&background_bind_group_layout)],
                immediate_size: 0,
            });
        let background_pipeline =
            create_background_pipeline(&device, &background_pipeline_layout, config.format, 1);

        let scene_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Mesh Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&texture_bind_group_layout),
                    Some(&camera_bind_group_layout),
                    Some(&light_bind_group_layout),
                    Some(&environment_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let render_pipeline = create_render_pipeline(
            &device,
            &scene_pipeline_layout,
            config.format,
            &[Some(ModelVertex::desc()), Some(InstanceRaw::desc())],
            1,
            include_str!("shaders/shader.wgsl"),
            MaterialPipelineState::default(),
        );
        let outline_hull_pipeline = create_render_pipeline_with_options(
            &device,
            &scene_pipeline_layout,
            config.format,
            &[Some(ModelVertex::desc()), Some(InstanceRaw::desc())],
            1,
            include_str!("shaders/outline.wgsl"),
            Some(wgpu::Face::Front),
            false,
        );
        let wireframe_pipeline = create_wireframe_pipeline(
            &device,
            &scene_pipeline_layout,
            config.format,
            &[Some(ModelVertex::desc()), Some(InstanceRaw::desc())],
            1,
        );

        let fxaa_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[
                    texture_layout_entry(
                        0,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                    ),
                    texture_layout_entry(
                        1,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                ],
                label: Some("FXAA Bind Group Layout"),
            });
        let fxaa_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("FXAA Pipeline Layout"),
            bind_group_layouts: &[Some(&fxaa_bind_group_layout)],
            immediate_size: 0,
        });
        let fxaa_pipeline = create_fullscreen_pipeline(
            &device,
            &fxaa_pipeline_layout,
            &[Some(color_target_state(config.format))],
            None,
            include_str!("shaders/fxaa.wgsl"),
        )
        .await?;

        let taa_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[
                    texture_layout_entry(
                        0,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                    ),
                    texture_layout_entry(
                        1,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Depth,
                        },
                    ),
                    texture_layout_entry(
                        2,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                    ),
                    texture_layout_entry(
                        3,
                        wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Depth,
                        },
                    ),
                    texture_layout_entry(
                        4,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                    uniform_layout_entry(5, wgpu::ShaderStages::FRAGMENT),
                ],
                label: Some("TAA Bind Group Layout"),
            });
        let taa_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("TAA Pipeline Layout"),
            bind_group_layouts: &[Some(&taa_bind_group_layout)],
            immediate_size: 0,
        });
        let taa_pipeline = create_fullscreen_pipeline(
            &device,
            &taa_pipeline_layout,
            &[
                Some(color_target_state(config.format)),
                Some(color_target_state(config.format)),
            ],
            Some(wgpu::DepthStencilState {
                format: Texture::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            include_str!("shaders/taa.wgsl"),
        )
        .await?;
        let taa_parameters = TaaParameters {
            inverse_current_view_projection: Matrix4::identity().into(),
            previous_view_projection: Matrix4::identity().into(),
            feedback: 0.9,
            history_valid: 0,
            current_jitter_uv: [0.0; 2],
        };
        let taa_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("TAA Parameters"),
            contents: bytemuck::bytes_of(&taa_parameters),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let postprocess_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let depth_texture =
            Texture::create_depth_texture_with_samples(&device, &config, "Depth Texture", 1);
        let instance_capacity = 1;
        let instance_buffer = create_instance_buffer(&device, instance_capacity);
        let ui_vertex_buffer = create_ui_vertex_buffer(&device, 6);

        Ok(Self {
            surface,
            device,
            queue,
            config,
            surface_format: format,
            is_surface_configured: true,
            scene_pipeline_layout,
            camera_bind_group_layout,
            light_bind_group_layout,
            environment_bind_group_layout,
            background_bind_group_layout,
            background_pipeline_layout,
            background_pipeline,
            render_pipeline,
            wireframe_pipeline,
            wireframe_enabled: false,
            wireframe_overlay_enabled: false,
            collider_view_enabled: false,
            chunk_render_distance: 0,
            fxaa_pipeline,
            fxaa_bind_group_layout,
            taa_pipeline,
            taa_bind_group_layout,
            taa_uniform_buffer,
            postprocess_sampler,
            postprocess_color: None,
            taa_targets: None,
            anti_aliasing: AntiAliasing::None,
            supported_msaa,
            history_index: 0,
            taa_frame_index: 0,
            history_valid: false,
            previous_view_projection: Matrix4::identity(),
            previous_camera_position: None,
            texture_bind_group_layout,
            ui_texture_bind_group_layout,
            ui_pipeline,
            ui_white_texture,
            default_material_texture,
            default_material_normal_texture,
            default_ui_font_atlas,
            ui_font_atlases: RefCell::new(HashMap::new()),
            material_assets: RefCell::new(HashMap::new()),
            material_textures: RefCell::new(HashMap::new()),
            ui_vertex_buffer,
            ui_vertex_capacity: 6,
            primitive_models: HashMap::new(),
            depth_texture,
            viewport_targets: Vec::new(),
            instance_buffer,
            instance_capacity,
            clear_color: wgpu::Color::BLACK,
            last_render_time: None,
            fps: 0.0,
            fps_window_start: Instant::now(),
            fps_accumulator: FpsAccumulator::default(),
            pending_fps_stats: None,
            material_shaders: RefCell::new(HashMap::new()),
            material_pipeline_states: RefCell::new(HashMap::new()),
            custom_shader_sources: RefCell::new(HashMap::new()),
            material_pipelines: RefCell::new(HashMap::new()),
            outline_hull_pipeline: outline_hull_pipeline,
        })
    }

    pub fn fps(&self) -> f32 {
        self.fps
    }

    pub fn take_fps_stats(&mut self) -> Option<FpsStats> {
        self.pending_fps_stats.take()
    }

    pub fn wireframe_enabled(&self) -> bool {
        self.wireframe_enabled
    }

    pub fn set_wireframe_enabled(&mut self, enabled: bool) {
        self.wireframe_enabled = enabled;
    }

    pub fn wireframe_overlay_enabled(&self) -> bool {
        self.wireframe_overlay_enabled
    }

    pub fn set_wireframe_overlay_enabled(&mut self, enabled: bool) {
        self.wireframe_overlay_enabled = enabled;
    }

    pub fn collider_view_enabled(&self) -> bool {
        self.collider_view_enabled
    }

    pub fn set_collider_view_enabled(&mut self, enabled: bool) {
        self.collider_view_enabled = enabled;
    }

    pub fn set_chunk_render_distance(&mut self, distance: u32) {
        self.chunk_render_distance = distance;
    }

    pub async fn load_model(&self, file_name: &str) -> Result<Rc<Model>> {
        let model = resources::load_model(
            file_name,
            &self.device,
            &self.queue,
            &self.texture_bind_group_layout,
        )
        .await?;
        Ok(Rc::new(model))
    }

    pub async fn load_text_asset(&self, file_name: &str) -> Result<String> {
        resources::load_string(file_name).await
    }

    pub async fn load_texture_asset(&self, file_name: &str) -> Result<Rc<Texture>> {
        Ok(Rc::new(
            resources::load_texture(file_name, &self.device, &self.queue, false).await?,
        ))
    }

    pub fn register_shader_source(&self, key: impl Into<String>, wgsl: impl Into<String>) {
        let key = key.into();
        self.custom_shader_sources
            .borrow_mut()
            .insert(key.clone(), wgsl.into());
        self.material_pipelines
            .borrow_mut()
            .retain(|cache_key, _| cache_key.shader_key.as_deref() != Some(&key));
    }

    /// Preloads a material for runtime assignment to a mesh slot.
    ///
    /// Materials loaded as part of `Scene::load` are prepared automatically.
    pub async fn load_material_asset(&self, material: &MaterialSettings) -> Result<()> {
        let key = material_asset_key(material)?;
        if let MaterialShader::Custom(shader_key) = material.shader()
            && !self.custom_shader_sources.borrow().contains_key(shader_key)
        {
            let source = resources::load_string(shader_key)
                .await
                .map_err(|error| anyhow!("Failed to load custom shader '{shader_key}': {error}"))?;
            self.register_shader_source(shader_key.clone(), source);
        }
        self.material_shaders
            .borrow_mut()
            .insert(key.clone(), material.shader().clone());
        self.material_pipeline_states.borrow_mut().insert(
            key.clone(),
            MaterialPipelineState {
                cull_mode: material.cull_mode(),
                blend_mode: material.blend_mode(),
                depth_test_enabled: material.depth_test_enabled(),
                depth_write_enabled: material.depth_write_enabled(),
                wireframe: material.wireframe(),
            },
        );

        if self.material_assets.borrow().contains_key(&key) {
            return Ok(());
        }

        let base_color_texture = if let Some(path) = material.base_color_texture() {
            self.load_material_texture(path, false).await?
        } else {
            Rc::clone(&self.default_material_texture)
        };
        let normal_texture = if let Some(path) = material.normal_texture() {
            self.load_material_texture(path, true).await?
        } else {
            Rc::clone(&self.default_material_normal_texture)
        };
        let metallic_roughness_texture = if let Some(path) = material.metallic_roughness_texture() {
            self.load_material_texture(path, true).await?
        } else {
            Rc::clone(&self.default_material_texture)
        };
        let gpu_material = Rc::new(GpuMaterial::new(
            &self.device,
            material.name(),
            base_color_texture,
            normal_texture,
            metallic_roughness_texture,
            material.base_color(),
            material.outline_color(),
            material.metallic(),
            material.roughness(),
            material
                .shader_param("outline_scale")
                .unwrap_or(1.06)
                .clamp(1.0, 2.0),
            material.shader_params(),
            &self.texture_bind_group_layout,
        ));
        self.material_assets.borrow_mut().insert(key, gpu_material);
        Ok(())
    }

    async fn load_material_texture(&self, path: &str, is_data: bool) -> Result<Rc<Texture>> {
        let key = (path.to_owned(), is_data);
        if let Some(texture) = self.material_textures.borrow().get(&key) {
            return Ok(Rc::clone(texture));
        }

        let texture = Rc::new(
            resources::load_material_texture(path, &self.device, &self.queue, is_data).await?,
        );
        self.material_textures
            .borrow_mut()
            .insert(key, Rc::clone(&texture));
        Ok(texture)
    }

    pub async fn load_font_asset(&self, file_name: &str) -> Result<()> {
        if self.ui_font_atlases.borrow().contains_key(file_name) {
            return Ok(());
        }

        let bytes = resources::load_binary(file_name).await?;
        let atlas = UiFontAtlas::from_bytes(&self.device, &self.queue, &bytes, file_name)?;
        self.ui_font_atlases
            .borrow_mut()
            .insert(file_name.to_owned(), atlas);
        Ok(())
    }

    fn primitive_model(&mut self, shape: PrimitiveShape) -> Result<Rc<Model>> {
        if let Some(model) = self.primitive_models.get(&shape) {
            return Ok(Rc::clone(model));
        }

        let model = Rc::new(resources::create_primitive_model(
            shape,
            &self.device,
            &self.queue,
            &self.texture_bind_group_layout,
        )?);
        self.primitive_models.insert(shape, Rc::clone(&model));
        Ok(model)
    }

    fn resolve_mesh_pipeline(
        &self,
        material_key: Option<&str>,
        sample_count: u32,
        fallback: &Arc<wgpu::RenderPipeline>,
    ) -> Result<(Arc<wgpu::RenderPipeline>, MaterialPipelineState)> {
        let state = material_key
            .and_then(|key| self.material_pipeline_states.borrow().get(key).copied())
            .unwrap_or_default();
        let shader = material_key.and_then(|key| self.material_shaders.borrow().get(key).cloned());
        let shader_key = shader.and_then(|shader| match shader {
            MaterialShader::Custom(key) => Some(key),
            MaterialShader::StandardPbr | MaterialShader::Outline => None,
        });
        if shader_key.is_none() && state == MaterialPipelineState::default() {
            return Ok((Arc::clone(fallback), state));
        }

        let cache_key = MaterialPipelineKey {
            shader_key: shader_key.clone(),
            sample_count,
            state,
        };
        if let Some(existing) = self.material_pipelines.borrow().get(&cache_key) {
            return Ok((Arc::clone(existing), state));
        }

        let source = if let Some(shader_key) = &shader_key {
            self.custom_shader_sources
                .borrow()
                .get(shader_key)
                .cloned()
                .ok_or_else(|| anyhow!("Custom shader '{shader_key}' has not been registered"))?
        } else {
            include_str!("shaders/shader.wgsl").to_owned()
        };

        let error_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = Arc::new(create_render_pipeline(
            &self.device,
            &self.scene_pipeline_layout,
            self.surface_format,
            &[Some(ModelVertex::desc()), Some(InstanceRaw::desc())],
            sample_count,
            &source,
            state,
        ));
        if let Some(err) = pollster::block_on(error_scope.pop()) {
            let shader_name = shader_key.as_deref().unwrap_or("standard PBR");
            bail!("Material shader '{shader_name}' failed validation: {err}");
        }

        self.material_pipelines
            .borrow_mut()
            .insert(cache_key, Arc::clone(&pipeline));
        Ok((pipeline, state))
    }

    /// Returns the currently selected anti-aliasing mode.
    pub fn anti_aliasing(&self) -> AntiAliasing {
        self.anti_aliasing
    }

    /// Checks whether this adapter supports a mode, including the surface/depth sample counts.
    pub fn supports_anti_aliasing(&self, mode: AntiAliasing) -> bool {
        let sample_count = mode.sample_count();
        sample_count == 1
            || [2, 4, 8, 16]
                .into_iter()
                .position(|supported_count| supported_count == sample_count)
                .is_some_and(|index| self.supported_msaa[index])
    }

    /// Selects an anti-aliasing mode, rebuilding render targets when needed.
    ///
    /// Returns an error when the adapter does not support a requested MSAA sample count.
    pub fn set_anti_aliasing(&mut self, mode: AntiAliasing) -> Result<()> {
        if !self.supports_anti_aliasing(mode) {
            bail!(
                "The active adapter does not support {}x MSAA for the surface and depth formats",
                mode.sample_count()
            );
        }
        if self.anti_aliasing == mode {
            return Ok(());
        }

        self.anti_aliasing = mode;
        self.render_pipeline = create_render_pipeline(
            &self.device,
            &self.scene_pipeline_layout,
            self.surface_format,
            &[Some(ModelVertex::desc()), Some(InstanceRaw::desc())],
            mode.sample_count(),
            include_str!("shaders/shader.wgsl"),
            MaterialPipelineState::default(),
        );
        self.wireframe_pipeline = create_wireframe_pipeline(
            &self.device,
            &self.scene_pipeline_layout,
            self.surface_format,
            &[Some(ModelVertex::desc()), Some(InstanceRaw::desc())],
            mode.sample_count(),
        );
        self.recreate_render_targets();
        Ok(())
    }

    pub fn set_clear_color(&mut self, color: wgpu::Color) {
        self.clear_color = color;
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            self.is_surface_configured = false;
            return;
        }

        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.recreate_render_targets();
        self.is_surface_configured = true;
    }

    fn recreate_render_targets(&mut self) {
        self.viewport_targets.clear();
        let sample_count = self.anti_aliasing.sample_count();
        self.background_pipeline = create_background_pipeline(
            &self.device,
            &self.background_pipeline_layout,
            self.surface_format,
            sample_count,
        );
        self.depth_texture = Texture::create_depth_texture_with_samples(
            &self.device,
            &self.config,
            "Scene Depth Texture",
            1,
        );
        self.postprocess_color = (self.anti_aliasing == AntiAliasing::Taa).then(|| {
            Texture::create_render_target(
                &self.device,
                &self.config,
                "Post-processing Color Target",
                self.surface_format,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
        });

        self.taa_targets = if self.anti_aliasing == AntiAliasing::Taa {
            Some(self.create_taa_targets())
        } else {
            None
        };
        self.history_index = 0;
        self.taa_frame_index = 0;
        self.history_valid = false;
        self.previous_view_projection = Matrix4::identity();
        self.previous_camera_position = None;
    }

    fn create_taa_targets(&self) -> TaaTargets {
        let history_colors = std::array::from_fn(|index| {
            Texture::create_render_target(
                &self.device,
                &self.config,
                if index == 0 {
                    "TAA History Color A"
                } else {
                    "TAA History Color B"
                },
                self.surface_format,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
        });
        let history_depths = std::array::from_fn(|index| {
            Texture::create_depth_texture_with_samples(
                &self.device,
                &self.config,
                if index == 0 {
                    "TAA History Depth A"
                } else {
                    "TAA History Depth B"
                },
                1,
            )
        });
        let current_color = &self
            .postprocess_color
            .as_ref()
            .expect("TAA target is created")
            .view;

        let bind_groups = std::array::from_fn(|index| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                layout: &self.taa_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(current_color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.depth_texture.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&history_colors[index].view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&history_depths[index].view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.postprocess_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.taa_uniform_buffer.as_entire_binding(),
                    },
                ],
                label: Some(if index == 0 {
                    "TAA History A Bind Group"
                } else {
                    "TAA History B Bind Group"
                }),
            })
        });

        TaaTargets {
            history_colors,
            history_depths,
            bind_groups,
        }
    }

    pub fn render(&mut self, scene: &Scene) -> Result<()> {
        if !self.is_surface_configured {
            return Ok(());
        }

        let now = Instant::now();
        if let Some(last_render_time) = self.last_render_time {
            let frame_seconds = now.duration_since(last_render_time).as_secs_f32();
            if frame_seconds > 0.0 {
                self.fps = 1.0 / frame_seconds;
                self.fps_accumulator.record(frame_seconds);
            }
        }
        self.last_render_time = Some(now);
        let fps_window_seconds = now.duration_since(self.fps_window_start).as_secs_f32();
        if fps_window_seconds >= Duration::from_millis(100).as_secs_f32() {
            self.pending_fps_stats = self.fps_accumulator.finish(fps_window_seconds);
            self.fps_accumulator = FpsAccumulator::default();
            self.fps_window_start = now;
        }

        let mut viewports = find_viewports(scene, self.config.width, self.config.height)?;
        if self.anti_aliasing == AntiAliasing::Taa && viewports.len() > 1 {
            bail!("TAA currently supports only one active camera viewport");
        }
        if self.anti_aliasing == AntiAliasing::Taa && viewports.is_empty() {
            bail!("TAA requires a viewport with an active camera");
        }

        let unjittered_view_projection = viewports
            .first()
            .map_or_else(Matrix4::identity, |viewport| {
                viewport.camera.view_projection
            });
        let mut current_view_projection = unjittered_view_projection;
        let mut current_jitter_uv = [0.0; 2];
        if self.anti_aliasing == AntiAliasing::Taa {
            let sample_index = self.taa_frame_index + 1;
            let [_, _, viewport_width, viewport_height] = viewports[0].camera.viewport_pixels;
            let jitter_x = (halton(sample_index, 2) - 0.5) * 2.0 / viewport_width as f32;
            let jitter_y = -(halton(sample_index, 3) - 0.5) * 2.0 / viewport_height as f32;
            current_jitter_uv = [jitter_x * 0.5, -jitter_y * 0.5];
            current_view_projection =
                Matrix4::from_translation(Vector3::new(jitter_x, jitter_y, 0.0))
                    * unjittered_view_projection;
            viewports[0].camera.view_projection = current_view_projection;
        }

        self.viewport_targets.truncate(viewports.len());
        let mut viewport_images = HashMap::with_capacity(viewports.len());
        for (index, viewport) in viewports.iter().enumerate() {
            let [_, _, width, height] = viewport.camera.viewport_pixels;
            let (target_width, target_height) = if self.anti_aliasing == AntiAliasing::Taa {
                (self.config.width, self.config.height)
            } else {
                (width, height)
            };
            let needs_recreate = self.viewport_targets.get(index).is_none_or(|target| {
                target.width != target_width
                    || target.height != target_height
                    || target.anti_aliasing != self.anti_aliasing
            });
            if needs_recreate {
                let output = Rc::new(Texture::create_render_target_with_size(
                    &self.device,
                    target_width,
                    target_height,
                    "Viewport UI Output",
                    self.surface_format,
                    1,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                ));
                let intermediate = if self.anti_aliasing.sample_count() > 1 {
                    Some(Texture::create_render_target_with_size(
                        &self.device,
                        target_width,
                        target_height,
                        "Viewport MSAA Color Target",
                        self.surface_format,
                        self.anti_aliasing.sample_count(),
                        wgpu::TextureUsages::RENDER_ATTACHMENT,
                    ))
                } else if self.anti_aliasing == AntiAliasing::Fxaa {
                    Some(Texture::create_render_target_with_size(
                        &self.device,
                        target_width,
                        target_height,
                        "Viewport FXAA Color Target",
                        self.surface_format,
                        1,
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                    ))
                } else {
                    None
                };
                let depth = (self.anti_aliasing != AntiAliasing::Taa).then(|| {
                    Texture::create_depth_texture_with_size(
                        &self.device,
                        target_width,
                        target_height,
                        "Viewport Depth Texture",
                        self.anti_aliasing.sample_count(),
                    )
                });
                let targets = ViewportRenderTargets {
                    width: target_width,
                    height: target_height,
                    anti_aliasing: self.anti_aliasing,
                    output,
                    intermediate,
                    depth,
                };
                if index == self.viewport_targets.len() {
                    self.viewport_targets.push(targets);
                } else {
                    self.viewport_targets[index] = targets;
                }
            }
            let target = &self.viewport_targets[index];
            let uv_max = if self.anti_aliasing == AntiAliasing::Taa {
                [
                    width as f32 / target_width.max(1) as f32,
                    height as f32 / target_height.max(1) as f32,
                ]
            } else {
                [1.0, 1.0]
            };
            viewport_images.insert(
                viewport.display_object_id,
                ViewportImage {
                    texture: Rc::clone(&target.output),
                    uv_max,
                },
            );
        }

        let default_background = self.clear_color;
        let mut draw_items = Vec::new();
        let collider_view_enabled = self.collider_view_enabled;
        let chunk_render_distance = self.chunk_render_distance;
        let mut resolve_primitive = |shape| self.primitive_model(shape);
        for viewport in &mut viewports {
            let environment = find_world_environment(&viewport.root)?;
            viewport.environment_uniform = EnvironmentUniform::from_environment(environment);
            viewport.background = environment.map_or(
                BackgroundUniform {
                    color: [
                        default_background.r as f32,
                        default_background.g as f32,
                        default_background.b as f32,
                        default_background.a as f32,
                    ],
                },
                |environment| {
                    let color = environment.background_color();
                    BackgroundUniform {
                        color: [color.x, color.y, color.z, 1.0],
                    }
                },
            );
            viewport.light_uniform = collect_lights(
                &viewport.root,
                viewport.parent_transform,
                viewport.camera.position,
            )?;
            let start = draw_items.len();
            let frustum = Frustum::from_view_projection(viewport.camera.view_projection);
            collect_draw_items(
                &viewport.root,
                viewport.parent_transform,
                viewport.camera.position,
                chunk_render_distance,
                Some(&frustum),
                &mut resolve_primitive,
                &mut draw_items,
            )?;
            viewport.draw_items = start..draw_items.len();

            if collider_view_enabled {
                let collider_start = draw_items.len();
                collect_collider_draw_items(
                    &viewport.root,
                    viewport.parent_transform,
                    viewport.parent_transform_2d,
                    viewport.camera.position,
                    chunk_render_distance,
                    true,
                    viewport.camera.mode,
                    Some(&frustum),
                    &mut resolve_primitive,
                    &mut draw_items,
                )?;
                viewport.collider_draw_items = collider_start..draw_items.len();
            }
        }
        drop(resolve_primitive);

        let mut pending_2d_draws = Vec::new();
        for viewport in &mut viewports {
            let start = pending_2d_draws.len();
            pending_2d_draws.extend(collect_sprite_draws(
                viewport,
                &self.ui_white_texture,
                chunk_render_distance,
            )?);
            viewport.sprite_draws = start..pending_2d_draws.len();
        }
        let ui_overlay_start = pending_2d_draws.len();
        {
            let custom_font_atlases = self.ui_font_atlases.borrow();
            pending_2d_draws.extend(collect_ui_draws(
                scene,
                self.config.width,
                self.config.height,
                &self.ui_white_texture,
                &self.default_ui_font_atlas,
                &custom_font_atlases,
                &viewport_images,
            )?);
        }
        let (ui_vertices, ui_draw_calls) = build_ui_draw_calls(
            &self.device,
            &self.ui_texture_bind_group_layout,
            pending_2d_draws,
        );
        let ui_overlay_draws = ui_overlay_start..ui_draw_calls.len();
        if viewports.is_empty() && ui_draw_calls.is_empty() {
            bail!("Scene has no viewport with an active camera or visible UI");
        }
        self.ensure_ui_vertex_capacity(ui_vertices.len());
        if !ui_vertices.is_empty() {
            self.queue.write_buffer(
                &self.ui_vertex_buffer,
                0,
                bytemuck::cast_slice(&ui_vertices),
            );
        }

        let camera_bind_groups = viewports
            .iter()
            .map(|viewport| {
                let uniform = CameraUniform {
                    view_position: viewport.camera.view_position,
                    view_proj: viewport.camera.view_projection.into(),
                };
                let buffer = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Viewport Camera Uniform Buffer"),
                        contents: bytemuck::bytes_of(&uniform),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    layout: &self.camera_bind_group_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    }],
                    label: Some("Viewport Camera Bind Group"),
                })
            })
            .collect::<Vec<_>>();

        let viewport_bindings = viewports
            .iter()
            .map(|viewport| {
                let light_buffer =
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Viewport Light Uniform Buffer"),
                            contents: bytemuck::bytes_of(&viewport.light_uniform),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                let light_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    layout: &self.light_bind_group_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: light_buffer.as_entire_binding(),
                    }],
                    label: Some("Viewport Light Bind Group"),
                });
                let environment_buffer =
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Viewport Environment Uniform Buffer"),
                            contents: bytemuck::bytes_of(&viewport.environment_uniform),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                let environment_bind_group =
                    self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        layout: &self.environment_bind_group_layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: environment_buffer.as_entire_binding(),
                        }],
                        label: Some("Viewport Environment Bind Group"),
                    });
                let background_buffer =
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Viewport Background Uniform Buffer"),
                            contents: bytemuck::bytes_of(&viewport.background),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                let background_bind_group =
                    self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        layout: &self.background_bind_group_layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: background_buffer.as_entire_binding(),
                        }],
                        label: Some("Viewport Background Bind Group"),
                    });

                ViewportBindings {
                    _light_buffer: light_buffer,
                    light_bind_group,
                    _environment_buffer: environment_buffer,
                    environment_bind_group,
                    _background_buffer: background_buffer,
                    background_bind_group,
                }
            })
            .collect::<Vec<_>>();

        if self.anti_aliasing == AntiAliasing::Taa {
            let inverse_current_view_projection = current_view_projection
                .invert()
                .ok_or_else(|| anyhow!("The camera view-projection matrix is not invertible"))?;
            let previous_view_projection = if self.history_valid {
                let previous_camera_position = self
                    .previous_camera_position
                    .unwrap_or(viewports[0].camera.position);
                let origin_delta = viewports[0]
                    .camera
                    .position
                    .relative_to(previous_camera_position);
                self.previous_view_projection * Matrix4::from_translation(origin_delta)
            } else {
                unjittered_view_projection
            };
            let taa_parameters = TaaParameters {
                inverse_current_view_projection: inverse_current_view_projection.into(),
                previous_view_projection: previous_view_projection.into(),
                feedback: 0.9,
                history_valid: u32::from(self.history_valid),
                current_jitter_uv,
            };
            self.queue.write_buffer(
                &self.taa_uniform_buffer,
                0,
                bytemuck::bytes_of(&taa_parameters),
            );
        }

        let instance_data: Vec<_> = draw_items.iter().map(|item| item.instance).collect();
        self.ensure_instance_capacity(instance_data.len());
        if !instance_data.is_empty() {
            self.queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&instance_data),
            );
        }

        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return Ok(()),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Lost => bail!("Lost rendering surface"),
        };

        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Window Background Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
        }

        let material_assets = self.material_assets.borrow();
        for (viewport_index, (viewport, (camera_bind_group, bindings))) in viewports
            .iter()
            .zip(camera_bind_groups.iter().zip(&viewport_bindings))
            .enumerate()
        {
            let [x, y, width, height] = viewport.camera.viewport_pixels;
            let target = &self.viewport_targets[viewport_index];
            let scene_color_view = if self.anti_aliasing == AntiAliasing::Taa {
                &self
                    .postprocess_color
                    .as_ref()
                    .expect("TAA intermediate target is created")
                    .view
            } else {
                target
                    .intermediate
                    .as_ref()
                    .map_or(&target.output.view, |intermediate| &intermediate.view)
            };
            let resolve_target =
                (self.anti_aliasing.sample_count() > 1).then_some(&target.output.view);
            let depth_view = if self.anti_aliasing == AntiAliasing::Taa {
                &self.depth_texture.view
            } else {
                &target
                    .depth
                    .as_ref()
                    .expect("viewport depth target exists")
                    .view
            };
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Viewport Background Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_color_view,
                        resolve_target,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(self.clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.background_pipeline);
                pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
                pass.set_scissor_rect(x, y, width, height);
                pass.set_bind_group(0, &bindings.background_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }

            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Viewport Scene Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_color_view,
                    resolve_target,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&self.render_pipeline);
            pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, width, height);
            pass.set_bind_group(3, &bindings.environment_bind_group, &[]);
            if !viewport.draw_items.is_empty() {
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                if !self.wireframe_enabled {
                    let sample_count = self.anti_aliasing.sample_count();
                    let default_pipeline = Arc::new(self.render_pipeline.clone());
                    let mut active_pipeline = Arc::clone(&default_pipeline);
                    pass.set_pipeline(&active_pipeline);

                    let mut draw_calls = Vec::new();
                    for index in viewport.draw_items.clone() {
                        let item = &draw_items[index];
                        let start = index as u32;
                        for mesh in &item.model.meshes {
                            let slot_key = item
                                .material_keys
                                .get(mesh.material)
                                .and_then(Option::as_ref);

                            let material = if let Some(key) = slot_key {
                                material_assets
                                    .get(key)
                                    .map(Rc::as_ref)
                                    .ok_or_else(|| {
                                        anyhow!(
                                            "Material for mesh slot {} was not loaded; call Renderer::load_material_asset before rendering",
                                            mesh.material
                                        )
                                    })?
                            } else {
                                item.model.materials.get(mesh.material).ok_or_else(|| {
                                    anyhow!(
                                        "Mesh '{}' refers to missing material slot {}",
                                        mesh.name,
                                        mesh.material
                                    )
                                })?
                            };
                            let (pipeline, state) = self.resolve_mesh_pipeline(
                                slot_key.map(String::as_str),
                                sample_count,
                                &default_pipeline,
                            )?;
                            let is_outline = slot_key.is_some_and(|key| {
                                matches!(
                                    self.material_shaders.borrow().get(key),
                                    Some(MaterialShader::Outline)
                                )
                            });
                            let camera_position = Vector3::new(
                                viewport.camera.view_position[0],
                                viewport.camera.view_position[1],
                                viewport.camera.view_position[2],
                            );
                            let distance_squared =
                                (item.sort_position - camera_position).magnitude2();
                            draw_calls.push((
                                state.blend_mode != BlendMode::Opaque,
                                distance_squared,
                                start,
                                mesh,
                                material,
                                pipeline,
                                state,
                                is_outline,
                            ));
                        }
                    }
                    draw_calls.sort_by(|left, right| match left.0.cmp(&right.0) {
                        std::cmp::Ordering::Equal if left.0 => right.1.total_cmp(&left.1),
                        std::cmp::Ordering::Equal => left.2.cmp(&right.2),
                        order => order,
                    });

                    let mut outline_draws = Vec::new();
                    for (_, _, start, mesh, material, pipeline, state, is_outline) in draw_calls {
                        if !Arc::ptr_eq(&pipeline, &active_pipeline) {
                            pass.set_pipeline(&pipeline);
                            active_pipeline = pipeline;
                        }
                        if state.wireframe {
                            pass.draw_mesh_wireframe_instanced(
                                mesh,
                                material,
                                start..start + 1,
                                camera_bind_group,
                                &bindings.light_bind_group,
                            );
                        } else {
                            pass.draw_mesh_instanced(
                                mesh,
                                material,
                                start..start + 1,
                                camera_bind_group,
                                &bindings.light_bind_group,
                            );
                        }
                        if is_outline {
                            outline_draws.push((mesh, material, start));
                        }
                    }

                    if !outline_draws.is_empty() {
                        pass.set_pipeline(&self.outline_hull_pipeline);
                        for (mesh, material, start) in outline_draws {
                            pass.draw_mesh_instanced(
                                mesh,
                                material,
                                start..start + 1,
                                camera_bind_group,
                                &bindings.light_bind_group,
                            );
                        }
                    }
                }
                if self.wireframe_enabled || self.wireframe_overlay_enabled {
                    pass.set_pipeline(&self.wireframe_pipeline);
                    for index in viewport.draw_items.clone() {
                        let item = &draw_items[index];
                        let start = index as u32;
                        pass.draw_model_wireframe_instanced(
                            &item.model,
                            start..start + 1,
                            camera_bind_group,
                            &bindings.light_bind_group,
                        );
                    }
                }
            }
            if !viewport.collider_draw_items.is_empty() {
                pass.set_pipeline(&self.wireframe_pipeline);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for index in viewport.collider_draw_items.clone() {
                    let item = &draw_items[index];
                    let start = index as u32;
                    pass.draw_model_wireframe_instanced(
                        &item.model,
                        start..start + 1,
                        camera_bind_group,
                        &bindings.light_bind_group,
                    );
                }
            }
        }
        drop(material_assets);

        for (viewport_index, viewport) in viewports.iter().enumerate() {
            let target = &self.viewport_targets[viewport_index];
            match self.anti_aliasing {
                AntiAliasing::Fxaa => {
                    let color = target
                        .intermediate
                        .as_ref()
                        .expect("FXAA viewport intermediate is created");
                    let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        layout: &self.fxaa_bind_group_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&color.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&self.postprocess_sampler),
                            },
                        ],
                        label: Some("Viewport FXAA Bind Group"),
                    });
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Viewport FXAA Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target.output.view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(self.clear_color),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&self.fxaa_pipeline);
                    pass.set_bind_group(0, &bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
                AntiAliasing::Taa => {
                    let targets = self.taa_targets.as_ref().expect("TAA targets are created");
                    let next_history_index = 1 - self.history_index;
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Viewport TAA Resolve Pass"),
                        color_attachments: &[
                            Some(wgpu::RenderPassColorAttachment {
                                view: &target.output.view,
                                resolve_target: None,
                                depth_slice: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(self.clear_color),
                                    store: wgpu::StoreOp::Store,
                                },
                            }),
                            Some(wgpu::RenderPassColorAttachment {
                                view: &targets.history_colors[next_history_index].view,
                                resolve_target: None,
                                depth_slice: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                    store: wgpu::StoreOp::Store,
                                },
                            }),
                        ],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &targets.history_depths[next_history_index].view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        occlusion_query_set: None,
                        timestamp_writes: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&self.taa_pipeline);
                    pass.set_bind_group(0, &targets.bind_groups[self.history_index], &[]);
                    pass.draw(0..3, 0..1);
                }
                AntiAliasing::None
                | AntiAliasing::Msaa2x
                | AntiAliasing::Msaa4x
                | AntiAliasing::Msaa8x
                | AntiAliasing::Msaa16x => {}
            }

            if !viewport.sprite_draws.is_empty() {
                let [_, _, width, height] = viewport.camera.viewport_pixels;
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Viewport 2D Overlay Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target.output.view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.ui_pipeline);
                pass.set_vertex_buffer(0, self.ui_vertex_buffer.slice(..));
                pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, width, height);
                for draw in &ui_draw_calls[viewport.sprite_draws.clone()] {
                    pass.set_bind_group(0, &draw.bind_group, &[]);
                    pass.draw(draw.vertices.clone(), 0..1);
                }
            }
        }

        if !ui_draw_calls.is_empty() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("2D Overlay Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.ui_pipeline);
            pass.set_vertex_buffer(0, self.ui_vertex_buffer.slice(..));
            pass.set_scissor_rect(0, 0, self.config.width, self.config.height);
            for draw in &ui_draw_calls[ui_overlay_draws] {
                if let Some(clip) = draw.clip_rect {
                    let left = clip.x.floor().max(0.0).min(self.config.width as f32) as u32;
                    let top = clip.y.floor().max(0.0).min(self.config.height as f32) as u32;
                    let right = (clip.x + clip.width)
                        .ceil()
                        .max(left as f32)
                        .min(self.config.width as f32) as u32;
                    let bottom = (clip.y + clip.height)
                        .ceil()
                        .max(top as f32)
                        .min(self.config.height as f32) as u32;
                    pass.set_scissor_rect(left, top, right - left, bottom - top);
                }
                pass.set_bind_group(0, &draw.bind_group, &[]);
                pass.draw(draw.vertices.clone(), 0..1);
            }
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(output);
        if self.anti_aliasing == AntiAliasing::Taa {
            self.history_index = 1 - self.history_index;
            self.taa_frame_index = self.taa_frame_index.wrapping_add(1);
            self.history_valid = true;
            self.previous_view_projection = unjittered_view_projection;
            self.previous_camera_position =
                viewports.first().map(|viewport| viewport.camera.position);
        }
        Ok(())
    }

    fn ensure_instance_capacity(&mut self, needed: usize) {
        if needed <= self.instance_capacity {
            return;
        }

        self.instance_capacity = needed.next_power_of_two();
        self.instance_buffer = create_instance_buffer(&self.device, self.instance_capacity);
    }

    fn ensure_ui_vertex_capacity(&mut self, needed: usize) {
        if needed <= self.ui_vertex_capacity {
            return;
        }

        self.ui_vertex_capacity = needed.next_power_of_two();
        self.ui_vertex_buffer = create_ui_vertex_buffer(&self.device, self.ui_vertex_capacity);
    }
}

fn texture_layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    }
}

fn uniform_layout_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Scene Instance Buffer"),
        size: (capacity * std::mem::size_of::<InstanceRaw>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_ui_vertex_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("2D Vertex Buffer"),
        size: (capacity * std::mem::size_of::<UiVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_solid_material_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: [u8; 4],
    is_data: bool,
    label: &str,
) -> Result<Rc<Texture>> {
    let image =
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(1, 1, image::Rgba(color)));
    Ok(Rc::new(Texture::from_image_with_filter(
        device,
        queue,
        &image,
        Some(label),
        is_data,
        wgpu::FilterMode::Linear,
    )?))
}

fn create_ui_texture_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    texture: &Texture,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&texture.view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&texture.sampler),
            },
        ],
        label: Some(label),
    })
}

fn create_ui_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("2D Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ui.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("2D Render Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(UiVertex::desc())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_render_pipeline_with_options(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    vertex_layouts: &[Option<wgpu::VertexBufferLayout<'_>>],
    sample_count: u32,
    shader_source: &str,
    cull_mode: Option<wgpu::Face>,
    depth_write_enabled: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Render Shader"),
        source: wgpu::ShaderSource::Wgsl(shader_source.into()),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Scene Render Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: vertex_layouts,
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: Texture::DEPTH_FORMAT,
            depth_write_enabled: Some(depth_write_enabled),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn create_render_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    vertex_layouts: &[Option<wgpu::VertexBufferLayout<'_>>],
    sample_count: u32,
    shader_source: &str,
    state: MaterialPipelineState,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Render Shader"),
        source: wgpu::ShaderSource::Wgsl(shader_source.into()),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Scene Render Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: vertex_layouts,
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: blend_state(state.blend_mode),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: if state.wireframe {
                wgpu::PrimitiveTopology::LineList
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: match state.cull_mode {
                CullMode::Back => Some(wgpu::Face::Back),
                CullMode::Front => Some(wgpu::Face::Front),
                CullMode::Disabled => None,
            },
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: Texture::DEPTH_FORMAT,
            depth_write_enabled: Some(state.depth_write_enabled),
            depth_compare: Some(if state.depth_test_enabled {
                wgpu::CompareFunction::Less
            } else {
                wgpu::CompareFunction::Always
            }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn blend_state(mode: BlendMode) -> Option<wgpu::BlendState> {
    match mode {
        BlendMode::Opaque => None,
        BlendMode::Alpha => Some(wgpu::BlendState::ALPHA_BLENDING),
        BlendMode::Additive => Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        }),
        BlendMode::Multiply => Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::Zero,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        }),
    }
}

fn create_wireframe_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    vertex_layouts: &[Option<wgpu::VertexBufferLayout<'_>>],
    sample_count: u32,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Wireframe Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/wireframe.wgsl").into()),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Wireframe Render Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: vertex_layouts,
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: Texture::DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn color_target_state(format: wgpu::TextureFormat) -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format,
        blend: Some(wgpu::BlendState::REPLACE),
        write_mask: wgpu::ColorWrites::ALL,
    }
}

fn create_background_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Viewport Background Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/background.wgsl").into()),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Viewport Background Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(color_target_state(color_format))],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

async fn create_fullscreen_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    targets: &[Option<wgpu::ColorTargetState>],
    depth_stencil: Option<wgpu::DepthStencilState>,
    shader_source: &str,
) -> Result<wgpu::RenderPipeline> {
    let shader_error_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Anti-aliasing Shader"),
        source: wgpu::ShaderSource::Wgsl(shader_source.into()),
    });

    let compilation_info = shader.get_compilation_info().await;
    let scoped_error = shader_error_scope.pop().await;
    let errors: Vec<_> = compilation_info
        .messages
        .into_iter()
        .filter(|message| message.message_type == wgpu::CompilationMessageType::Error)
        .map(|message| match message.location {
            Some(location) => format!(
                "{}:{}: {}",
                location.line_number, location.line_position, message.message
            ),
            None => message.message,
        })
        .collect();
    if !errors.is_empty() || scoped_error.is_some() {
        let details = if errors.is_empty() {
            scoped_error
                .expect("shader error scope contains an error")
                .to_string()
        } else {
            errors.join("\n")
        };
        bail!("Anti-aliasing shader compilation failed:\n{details}");
    }

    Ok(
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Anti-aliasing Pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        }),
    )
}

fn transform_position(transform: Matrix4<f32>, position: Vector3<f32>) -> Vector3<f32> {
    let world_position = transform * cgmath::Vector4::new(position.x, position.y, position.z, 1.0);
    Vector3::new(world_position.x, world_position.y, world_position.z)
}

fn world_transform_3d(parent: ChunkAwareTransform, object: &Object) -> ChunkAwareTransform {
    if !object
        .component_status::<Transform3D>()
        .is_some_and(|status| status.is_active())
    {
        return parent;
    }

    let Some(transform) = object.get_component::<Transform3D>() else {
        return parent;
    };

    let scale = transform.scale();
    let local_linear = Matrix3::from(transform.rotation())
        * Matrix3::from_diagonal(Vector3::new(scale.x, scale.y, scale.z));
    ChunkAwareTransform {
        position: parent
            .position
            .translated(ChunkPosition3D::from_3d(&transform), parent.linear),
        linear: parent.linear * local_linear,
    }
}

fn world_transform_2d(parent: ChunkAwareTransform, object: &Object) -> ChunkAwareTransform {
    if !object
        .component_status::<Transform2D>()
        .is_some_and(|status| status.is_active())
    {
        return parent;
    }

    let Some(transform) = object.get_component::<Transform2D>() else {
        return parent;
    };

    let scale = transform.scale();
    let local_linear = Matrix3::from_angle_z(Rad(transform.rotation()))
        * Matrix3::from_diagonal(Vector3::new(scale.x, scale.y, 1.0));
    ChunkAwareTransform {
        position: parent
            .position
            .translated(ChunkPosition3D::from_2d(&transform), parent.linear),
        linear: parent.linear * local_linear,
    }
}

fn viewport_pixels(rect: UiRectF) -> Option<[u32; 4]> {
    if !rect.width.is_finite() || !rect.height.is_finite() {
        return None;
    }

    let width = rect.width.ceil().max(0.0) as u32;
    let height = rect.height.ceil().max(0.0) as u32;
    (width > 0 && height > 0).then_some([0, 0, width, height])
}

fn find_viewports(
    scene: &Scene,
    surface_width: u32,
    surface_height: u32,
) -> Result<Vec<ViewportFrame>> {
    let surface = UiRectF {
        x: 0.0,
        y: 0.0,
        width: surface_width as f32,
        height: surface_height as f32,
    };
    let display_nodes = collect_ui_nodes(scene, surface)
        .into_iter()
        .map(|node| (node.object.identity(), (node.rect, node.visible)))
        .collect::<HashMap<_, _>>();

    fn find_camera(
        object: &Object,
        parent_transform: ChunkAwareTransform,
        parent_transform_2d: ChunkAwareTransform,
        root: bool,
        viewport_name: &str,
        pixel_viewport: [u32; 4],
        active_camera: &mut Option<CameraFrame>,
    ) -> Result<()> {
        if !root && has_active_viewport(object) {
            return Ok(());
        }

        let world_transform = world_transform_3d(parent_transform, object);
        let world_transform_2d = world_transform_2d(parent_transform_2d, object);
        if object
            .component_status::<Camera>()
            .is_some_and(|status| status.is_active())
        {
            if let Some(camera) = object.get_component::<Camera>() {
                if camera.is_active() {
                    if active_camera.is_some() {
                        bail!(
                            "Viewport '{}' has multiple active cameras; only one camera may be active per viewport",
                            viewport_name
                        );
                    }
                    let (camera_transform, projection) = match camera.mode() {
                        CameraMode::ThreeD => {
                            let aspect_ratio = pixel_viewport[2] as f32 / pixel_viewport[3] as f32;
                            (
                                world_transform,
                                cgmath::perspective(
                                    cgmath::Deg(camera.fov_y_degrees()),
                                    aspect_ratio,
                                    camera.near(),
                                    camera.far(),
                                ),
                            )
                        }
                        CameraMode::TwoD => {
                            let aspect_ratio = pixel_viewport[2] as f32 / pixel_viewport[3] as f32;
                            let half_height = camera.orthographic_size() * 0.5;
                            (
                                world_transform_2d,
                                cgmath::ortho(
                                    -half_height * aspect_ratio,
                                    half_height * aspect_ratio,
                                    -half_height,
                                    half_height,
                                    -1000.0,
                                    1000.0,
                                ),
                            )
                        }
                    };
                    if let Some(view_linear) = camera_transform.linear.invert() {
                        active_camera.replace(CameraFrame {
                            view_position: [0.0, 0.0, 0.0, 1.0],
                            view_projection: OPENGL_TO_WGPU_MATRIX
                                * projection
                                * Matrix4::from(view_linear),
                            viewport_pixels: pixel_viewport,
                            mode: camera.mode(),
                            position: camera_transform.position,
                        });
                    }
                }
            }
        }

        for child in object.children() {
            find_camera(
                &child,
                world_transform,
                world_transform_2d,
                false,
                viewport_name,
                pixel_viewport,
                active_camera,
            )?;
        }
        Ok(())
    }

    fn visit(
        object: &Object,
        parent_transform: ChunkAwareTransform,
        parent_transform_2d: ChunkAwareTransform,
        display_nodes: &HashMap<usize, (UiRectF, bool)>,
        viewports: &mut Vec<ViewportFrame>,
    ) -> Result<()> {
        let world_transform = world_transform_3d(parent_transform, object);
        let world_transform_2d = world_transform_2d(parent_transform_2d, object);
        if object
            .component_status::<Viewport>()
            .is_some_and(|status| status.is_active())
        {
            if !object
                .component_status::<UiViewport>()
                .is_some_and(|status| status.is_active())
            {
                bail!(
                    "Viewport '{}' must have a UiViewport and UiLayout on the same object",
                    object.name()
                );
            }
            if let Some((display_rect, visible)) = display_nodes.get(&object.identity()).copied()
                && visible
                && let Some(pixel_viewport) = viewport_pixels(display_rect)
            {
                let mut camera = None;
                find_camera(
                    object,
                    parent_transform,
                    parent_transform_2d,
                    true,
                    &object.name(),
                    pixel_viewport,
                    &mut camera,
                )?;
                let camera = camera.ok_or_else(|| {
                    anyhow!(
                        "Viewport '{}' has no active camera in its descendants",
                        object.name()
                    )
                })?;
                viewports.push(ViewportFrame {
                    root: object.clone(),
                    display_object_id: object.identity(),
                    parent_transform,
                    parent_transform_2d,
                    camera,
                    light_uniform: LightUniform::zeroed(),
                    environment_uniform: EnvironmentUniform::from_environment(None),
                    background: BackgroundUniform { color: [0.0; 4] },
                    draw_items: 0..0,
                    collider_draw_items: 0..0,
                    sprite_draws: 0..0,
                });
            } else if !display_nodes.contains_key(&object.identity()) {
                bail!(
                    "Viewport '{}' requires an active UiLayout and UiViewport display",
                    object.name()
                );
            }
        }

        for child in object.children() {
            visit(
                &child,
                world_transform,
                world_transform_2d,
                display_nodes,
                viewports,
            )?;
        }
        Ok(())
    }

    let mut viewports = Vec::new();
    for object in scene.objects() {
        visit(
            &object,
            ChunkAwareTransform::identity(),
            ChunkAwareTransform::identity(),
            &display_nodes,
            &mut viewports,
        )?;
    }
    Ok(viewports)
}

fn collect_ui_draws(
    scene: &Scene,
    width: u32,
    height: u32,
    white_texture: &Rc<Texture>,
    default_font_atlas: &UiFontAtlas,
    custom_font_atlases: &HashMap<String, UiFontAtlas>,
    viewport_images: &HashMap<usize, ViewportImage>,
) -> Result<Vec<PendingUiDraw>> {
    let root_rect = UiRectF {
        x: 0.0,
        y: 0.0,
        width: width as f32,
        height: height as f32,
    };
    let mut draws = Vec::new();
    let mut order = 0;
    for node in collect_ui_nodes(scene, root_rect) {
        let object = &node.object;
        let rect = node.rect;
        if !node.visible
            || rect.width <= 0.0
            || rect.height <= 0.0
            || node.clip_rect.width <= 0.0
            || node.clip_rect.height <= 0.0
        {
            continue;
        }
        let z_index = node.z_index;
        let clip = Some(node.clip_rect);
        if object
            .component_status::<UiFrame>()
            .is_some_and(|status| status.is_active())
            && let Some(frame) = object.get_component::<UiFrame>()
        {
            let vertices = ui_rect_vertices(rect, frame.color(), width, height);
            push_ui_draw(
                vertices,
                Rc::clone(white_texture),
                z_index,
                &mut order,
                clip,
                &mut draws,
            );
        }
        if object
            .component_status::<UiButton>()
            .is_some_and(|status| status.is_active())
            && let Some(button) = object.get_component::<UiButton>()
        {
            let vertices = ui_rect_vertices(rect, button.background_color(), width, height);
            push_ui_draw(
                vertices,
                Rc::clone(white_texture),
                z_index,
                &mut order,
                clip,
                &mut draws,
            );
        }
        if object
            .component_status::<UiImage>()
            .is_some_and(|status| status.is_active())
            && let Some(image) = object.get_component::<UiImage>()
        {
            let texture = image.texture().cloned().ok_or_else(|| {
                anyhow!(
                    "UI image '{}' has no loaded texture; load it through Scene::load",
                    image.image_path()
                )
            })?;
            let vertices = ui_rect_vertices(rect, image.tint(), width, height);
            push_ui_draw(vertices, texture, z_index, &mut order, clip, &mut draws);
        }
        if object
            .component_status::<UiViewport>()
            .is_some_and(|status| status.is_active())
        {
            let viewport_image = viewport_images.get(&object.identity()).ok_or_else(|| {
                anyhow!(
                    "UI viewport '{}' has no active Viewport on the same object",
                    object.name()
                )
            })?;
            let [u, v] = viewport_image.uv_max;
            let uvs = [[0.0, 0.0], [u, 0.0], [u, v], [0.0, v]];
            let vertices = ui_rect_vertices_with_uv(rect, [1.0; 4], uvs, width, height);
            push_ui_draw(
                vertices,
                Rc::clone(&viewport_image.texture),
                z_index,
                &mut order,
                clip,
                &mut draws,
            );
        }
        if object
            .component_status::<UiText>()
            .is_some_and(|status| status.is_active())
            && let Some(text) = object.get_component::<UiText>()
        {
            let font_atlas = if let Some(font_path) = text.font_path() {
                custom_font_atlases.get(font_path).ok_or_else(|| {
                    anyhow!(
                        "UI text font '{font_path}' is not loaded; load it through Scene::load or Renderer::load_font_asset"
                    )
                })?
            } else {
                default_font_atlas
            };
            let vertices = ui_text_vertices(&text, rect, width, height, &font_atlas.metrics);
            push_ui_draw(
                vertices,
                Rc::clone(&font_atlas.texture),
                z_index,
                &mut order,
                clip,
                &mut draws,
            );
        }
    }
    draws.sort_by_key(|draw| (draw.z_index, draw.order));
    Ok(draws)
}

fn collect_sprite_draws(
    viewport: &ViewportFrame,
    white_texture: &Rc<Texture>,
    chunk_render_distance: u32,
) -> Result<Vec<PendingUiDraw>> {
    fn visit(
        object: &Object,
        parent_transform: ChunkAwareTransform,
        root: bool,
        viewport: &ViewportFrame,
        white_texture: &Rc<Texture>,
        chunk_render_distance: u32,
        order: &mut usize,
        draws: &mut Vec<PendingUiDraw>,
    ) -> Result<()> {
        if !root && has_active_viewport(object) {
            return Ok(());
        }
        let world_transform = world_transform_2d(parent_transform, object);
        if world_transform
            .position
            .is_within_chunk_render_distance(viewport.camera.position, chunk_render_distance)
            && object
                .component_status::<Sprite2D>()
                .is_some_and(|status| status.is_active())
        {
            if let Some(sprite) = object.get_component::<Sprite2D>() {
                let texture = if let Some(texture) = sprite.texture() {
                    Rc::clone(texture)
                } else if let Some(path) = sprite.image_path() {
                    bail!(
                        "2D sprite image '{}' has no loaded texture; load it through Scene::load",
                        path
                    );
                } else {
                    Rc::clone(white_texture)
                };
                let size = sprite.size();
                let half_width = size.x * 0.5;
                let half_height = size.y * 0.5;
                let local_positions = [
                    [-half_width, half_height],
                    [half_width, half_height],
                    [half_width, -half_height],
                    [-half_width, -half_height],
                ];
                let clip_positions = local_positions.map(|position| {
                    let clip = viewport.camera.view_projection
                        * world_transform.matrix_relative_to(viewport.camera.position)
                        * cgmath::Vector4::new(position[0], position[1], 0.0, 1.0);
                    [clip.x / clip.w, clip.y / clip.w]
                });
                let vertices = quad_vertices(clip_positions, sprite.color());
                push_ui_draw(vertices, texture, sprite.z_index(), order, None, draws);
            }
        }
        for child in object.children() {
            visit(
                &child,
                world_transform,
                false,
                viewport,
                white_texture,
                chunk_render_distance,
                order,
                draws,
            )?;
        }
        Ok(())
    }

    if viewport.camera.mode != CameraMode::TwoD {
        return Ok(Vec::new());
    }
    let mut draws = Vec::new();
    let mut order = 0;
    visit(
        &viewport.root,
        viewport.parent_transform_2d,
        true,
        viewport,
        white_texture,
        chunk_render_distance,
        &mut order,
        &mut draws,
    )?;
    draws.sort_by_key(|draw| (draw.z_index, draw.order));
    Ok(draws)
}

fn build_ui_draw_calls(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    pending_draws: Vec<PendingUiDraw>,
) -> (Vec<UiVertex>, Vec<UiDrawCall>) {
    let mut vertices = Vec::new();
    let mut calls = Vec::with_capacity(pending_draws.len());
    for draw in pending_draws {
        let start = vertices.len() as u32;
        vertices.extend(draw.vertices);
        let end = vertices.len() as u32;
        let bind_group =
            create_ui_texture_bind_group(device, layout, &draw.texture, "2D Draw Bind Group");
        calls.push(UiDrawCall {
            vertices: start..end,
            bind_group,
            clip_rect: draw.clip_rect,
        });
    }
    (vertices, calls)
}

fn push_ui_draw(
    vertices: Vec<UiVertex>,
    texture: Rc<Texture>,
    z_index: i32,
    order: &mut usize,
    clip_rect: Option<UiRectF>,
    draws: &mut Vec<PendingUiDraw>,
) {
    if vertices.is_empty() {
        return;
    }
    draws.push(PendingUiDraw {
        vertices,
        texture,
        z_index,
        order: *order,
        clip_rect,
    });
    *order += 1;
}

fn ui_rect_vertices(
    rect: UiRectF,
    color: [f32; 4],
    surface_width: u32,
    surface_height: u32,
) -> Vec<UiVertex> {
    ui_rect_vertices_with_uv(
        rect,
        color,
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        surface_width,
        surface_height,
    )
}

fn ui_rect_vertices_with_uv(
    rect: UiRectF,
    color: [f32; 4],
    uvs: [[f32; 2]; 4],
    surface_width: u32,
    surface_height: u32,
) -> Vec<UiVertex> {
    if surface_width == 0 || surface_height == 0 || rect.width <= 0.0 || rect.height <= 0.0 {
        return Vec::new();
    }
    let left = -1.0 + 2.0 * rect.x / surface_width as f32;
    let right = -1.0 + 2.0 * (rect.x + rect.width) / surface_width as f32;
    let top = 1.0 - 2.0 * rect.y / surface_height as f32;
    let bottom = 1.0 - 2.0 * (rect.y + rect.height) / surface_height as f32;
    let positions = [[left, top], [right, top], [right, bottom], [left, bottom]];
    [0, 1, 2, 0, 2, 3]
        .into_iter()
        .map(|index| UiVertex {
            position: positions[index],
            tex_coords: uvs[index],
            color,
        })
        .collect()
}

fn quad_vertices(positions: [[f32; 2]; 4], color: [f32; 4]) -> Vec<UiVertex> {
    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    [0, 1, 2, 0, 2, 3]
        .into_iter()
        .map(|index| UiVertex {
            position: positions[index],
            tex_coords: uvs[index],
            color,
        })
        .collect()
}

fn ui_text_vertices(
    text: &UiText,
    rect: UiRectF,
    surface_width: u32,
    surface_height: u32,
    font: &UiFontMetrics,
) -> Vec<UiVertex> {
    if surface_width == 0 || surface_height == 0 || rect.width <= 0.0 || rect.height <= 0.0 {
        return Vec::new();
    }

    let scale = text.text_size() / UI_FONT_SIZE;
    let line_height = (font.line_height * scale).max(1.0).round();
    let mut cursor_x = rect.x;
    let mut baseline = (rect.y + font.ascent * scale).round();
    let mut vertices = Vec::new();
    let pad = 1.0 * scale;

    for character in text.text().chars() {
        if character == '\n' {
            cursor_x = rect.x;
            baseline += line_height;
            continue;
        }

        let glyph = font
            .glyphs
            .get(&character)
            .or_else(|| font.glyphs.get(&'?'));
        let Some(glyph) = glyph else {
            continue;
        };

        let advance = glyph.advance_width * scale;
        let glyph_extent = ((glyph.xmin + glyph.width as i32) as f32 * scale).max(advance);

        if cursor_x > rect.x && cursor_x + glyph_extent > rect.x + rect.width {
            cursor_x = rect.x;
            baseline += line_height;
        }

        if baseline > rect.y + rect.height {
            break;
        }

        if glyph.width > 0 && glyph.height > 0 {
            let glyph_rect = UiRectF {
                x: cursor_x + glyph.xmin as f32 * scale - pad,
                y: baseline - (glyph.ymin as f32 + glyph.height as f32) * scale - pad,
                width: glyph.width as f32 * scale + pad * 2.0,
                height: glyph.height as f32 * scale + pad * 2.0,
            };
            let uv = glyph.uv;
            vertices.extend(ui_rect_vertices_with_uv(
                glyph_rect,
                text.color(),
                [
                    [uv[0], uv[1]],
                    [uv[2], uv[1]],
                    [uv[2], uv[3]],
                    [uv[0], uv[3]],
                ],
                surface_width,
                surface_height,
            ));
        }

        cursor_x += advance;
    }

    vertices
}

fn has_active_viewport(object: &Object) -> bool {
    object
        .component_status::<Viewport>()
        .is_some_and(|status| status.is_active())
}

fn find_world_environment(root: &Object) -> Result<Option<WorldEnvironment>> {
    fn visit(
        object: &Object,
        root: bool,
        environment: &mut Option<WorldEnvironment>,
    ) -> Result<()> {
        if !root && has_active_viewport(object) {
            return Ok(());
        }
        if object
            .component_status::<WorldEnvironment>()
            .is_some_and(|status| status.is_active())
        {
            if let Some(component) = object.get_component::<WorldEnvironment>() {
                if environment.is_some() {
                    bail!("Viewport subtree contains more than one active WorldEnvironment");
                }
                *environment = Some(*component);
            }
        }

        for child in object.children() {
            visit(&child, false, environment)?;
        }
        Ok(())
    }

    let mut environment = None;
    visit(root, true, &mut environment)?;
    Ok(environment)
}

fn halton(mut index: u32, base: u32) -> f32 {
    let mut fraction = 1.0 / base as f32;
    let mut value = 0.0;
    while index > 0 {
        value += fraction * (index % base) as f32;
        index /= base;
        fraction /= base as f32;
    }
    value
}

fn collect_lights(
    root: &Object,
    parent_transform: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
) -> Result<LightUniform> {
    fn visit(
        object: &Object,
        parent_transform: ChunkAwareTransform,
        camera_position: ChunkPosition3D,
        root: bool,
        lights: &mut Vec<GpuLight>,
    ) {
        if !root && has_active_viewport(object) {
            return;
        }
        let world_transform = world_transform_3d(parent_transform, object);
        if object
            .component_status::<Light>()
            .is_some_and(|status| status.is_active())
        {
            if let Some(light) = object.get_component::<Light>() {
                let position = world_transform.position.relative_to(camera_position);
                let mut direction = -world_transform.linear.z;
                if direction.magnitude2() <= f32::EPSILON {
                    direction = -Vector3::unit_z();
                } else {
                    direction = direction.normalize();
                }

                let (kind, range, inner_cos, outer_cos) = match light.light_type() {
                    LightType::Ambient => (0.0, 0.0, 0.0, 0.0),
                    LightType::Directional => (1.0, 0.0, 0.0, 0.0),
                    LightType::Point { range } => (2.0, range.max(0.001), 0.0, 0.0),
                    LightType::Spot {
                        range,
                        inner_angle_degrees,
                        outer_angle_degrees,
                    } => {
                        let inner = inner_angle_degrees.min(outer_angle_degrees);
                        let outer = inner_angle_degrees.max(outer_angle_degrees);
                        (
                            3.0,
                            range.max(0.001),
                            inner.to_radians().cos(),
                            outer.to_radians().cos(),
                        )
                    }
                };
                let color = light.color();
                lights.push(GpuLight {
                    position: [position.x, position.y, position.z, 1.0],
                    direction: [direction.x, direction.y, direction.z, 0.0],
                    color_intensity: [color.x, color.y, color.z, light.intensity()],
                    params: [kind, range, inner_cos, outer_cos],
                });
            }
        }

        for child in object.children() {
            visit(&child, world_transform, camera_position, false, lights);
        }
    }

    let mut lights = Vec::new();
    visit(root, parent_transform, camera_position, true, &mut lights);

    if lights.len() > MAX_LIGHTS_PER_SCENE {
        bail!(
            "Viewport subtree has {} active lights; the renderer supports at most {}",
            lights.len(),
            MAX_LIGHTS_PER_SCENE
        );
    }

    let mut uniform = LightUniform::zeroed();
    uniform.count[0] = lights.len() as u32;
    uniform.lights[..lights.len()].copy_from_slice(&lights);
    Ok(uniform)
}

fn collect_draw_items(
    object: &Object,
    parent_transform: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    frustum: Option<&Frustum>,
    resolve_primitive: &mut impl FnMut(PrimitiveShape) -> Result<Rc<Model>>,
    draw_items: &mut Vec<DrawItem>,
) -> Result<()> {
    collect_draw_items_recursive(
        object,
        parent_transform,
        camera_position,
        chunk_render_distance,
        true,
        frustum,
        resolve_primitive,
        draw_items,
    )
}

fn collect_draw_items_recursive(
    object: &Object,
    parent_transform: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    root: bool,
    frustum: Option<&Frustum>,
    resolve_primitive: &mut impl FnMut(PrimitiveShape) -> Result<Rc<Model>>,
    draw_items: &mut Vec<DrawItem>,
) -> Result<()> {
    if !root && has_active_viewport(object) {
        return Ok(());
    }

    let world_transform = world_transform_3d(parent_transform, object);
    let render_transform = world_transform.matrix_relative_to(camera_position);
    if world_transform
        .position
        .is_within_chunk_render_distance(camera_position, chunk_render_distance)
        && object
            .component_status::<Mesh3D>()
            .is_some_and(|status| status.is_active())
    {
        if let Some(mesh) = object.get_component::<Mesh3D>() {
            let model = if let Some(model) = mesh.model() {
                Some(Rc::clone(model))
            } else if let Some(shape) = mesh.primitive_shape() {
                Some(resolve_primitive(shape)?)
            } else {
                None
            };
            if let Some(model) = model {
                let material_keys = mesh
                    .material_slots()
                    .iter()
                    .map(|material| material.as_ref().map(material_asset_key).transpose())
                    .collect::<Result<Vec<_>>>()?;
                for (slot, key) in material_keys.iter().enumerate() {
                    if key.is_some() && !model.meshes.iter().any(|mesh| mesh.material == slot) {
                        bail!(
                            "Mesh '{}' has no material slot {slot} for its assigned material",
                            object.name()
                        );
                    }
                }
                if frustum
                    .is_none_or(|frustum| is_visible(&model.bounds, render_transform, frustum))
                {
                    let sort_position = transform_position(render_transform, model.bounds.center);
                    draw_items.push(DrawItem {
                        model,
                        instance: InstanceRaw::from_world_transform(
                            render_transform,
                            [0.0, 0.85, 1.0],
                        ),
                        material_keys,
                        sort_position,
                    });
                }
            }
        }
    }

    for child in object.children() {
        collect_draw_items_recursive(
            &child,
            world_transform,
            camera_position,
            chunk_render_distance,
            false,
            frustum,
            resolve_primitive,
            draw_items,
        )?;
    }
    Ok(())
}

fn collect_collider_draw_items(
    object: &Object,
    parent_transform: ChunkAwareTransform,
    parent_transform_2d: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    root: bool,
    camera_mode: CameraMode,
    frustum: Option<&Frustum>,
    resolve_primitive: &mut impl FnMut(PrimitiveShape) -> Result<Rc<Model>>,
    draw_items: &mut Vec<DrawItem>,
) -> Result<()> {
    if !root && has_active_viewport(object) {
        return Ok(());
    }

    let world_transform = world_transform_3d(parent_transform, object);
    let world_transform_2d = world_transform_2d(parent_transform_2d, object);
    let world_position = match camera_mode {
        CameraMode::TwoD => world_transform_2d.position,
        CameraMode::ThreeD => world_transform.position,
    };
    let collider =
        if world_position.is_within_chunk_render_distance(camera_position, chunk_render_distance) {
            match camera_mode {
                CameraMode::TwoD => object
                    .component_status::<Collider2D>()
                    .is_some_and(|status| status.is_active())
                    .then(|| {
                        object.get_component::<Collider2D>().map(|collider| {
                            (
                                collider_2d_primitive(collider.shape()),
                                world_transform_2d.matrix_relative_to(camera_position)
                                    * collider_offset_transform_2d(*collider),
                            )
                        })
                    })
                    .flatten(),
                CameraMode::ThreeD => object
                    .component_status::<Collider3D>()
                    .is_some_and(|status| status.is_active())
                    .then(|| {
                        object.get_component::<Collider3D>().map(|collider| {
                            (
                                collider_3d_primitive(collider.shape()),
                                world_transform.matrix_relative_to(camera_position)
                                    * collider_offset_transform_3d(*collider),
                            )
                        })
                    })
                    .flatten(),
            }
        } else {
            None
        };
    if let Some((shape, transform)) = collider {
        let model = resolve_primitive(shape)?;
        if frustum.is_none_or(|frustum| is_visible(&model.bounds, transform, frustum)) {
            draw_items.push(DrawItem {
                sort_position: transform_position(transform, model.bounds.center),
                model,
                instance: InstanceRaw::from_world_transform(transform, [1.0, 0.12, 0.02]),
                material_keys: Vec::new(),
            });
        }
    }

    for child in object.children() {
        collect_collider_draw_items(
            &child,
            world_transform,
            world_transform_2d,
            camera_position,
            chunk_render_distance,
            false,
            camera_mode,
            frustum,
            resolve_primitive,
            draw_items,
        )?;
    }
    Ok(())
}

fn collider_offset_transform_2d(collider: Collider2D) -> Matrix4<f32> {
    let offset = collider.offset_position();
    Matrix4::from_translation(Vector3::new(offset[0], offset[1], 0.0))
        * Matrix4::from_angle_z(Rad(collider.offset_rotation()))
}

fn collider_offset_transform_3d(collider: Collider3D) -> Matrix4<f32> {
    let offset = collider.offset_position();
    let rotation = collider.offset_rotation();
    Matrix4::from_translation(Vector3::new(offset[0], offset[1], offset[2]))
        * Matrix4::from(Quaternion::from(Euler::new(
            Rad(rotation[0]),
            Rad(rotation[1]),
            Rad(rotation[2]),
        )))
}

fn collider_2d_primitive(shape: ColliderShape2D) -> PrimitiveShape {
    match shape {
        ColliderShape2D::Ball { radius } => PrimitiveShape::new(PrimitiveKind::Sphere, [radius; 3]),
        ColliderShape2D::Cuboid { half_extents } => PrimitiveShape::new(
            PrimitiveKind::Cube,
            [half_extents[0] * 2.0, half_extents[1] * 2.0, 0.001],
        ),
        ColliderShape2D::Capsule {
            half_height,
            radius,
        } => PrimitiveShape::new(
            PrimitiveKind::Capsule,
            [radius, half_height * 2.0 + radius * 2.0, radius],
        ),
    }
}

fn collider_3d_primitive(shape: ColliderShape3D) -> PrimitiveShape {
    match shape {
        ColliderShape3D::Ball { radius } => PrimitiveShape::new(PrimitiveKind::Sphere, [radius; 3]),
        ColliderShape3D::Cuboid { half_extents } => PrimitiveShape::new(
            PrimitiveKind::Cube,
            [
                half_extents[0] * 2.0,
                half_extents[1] * 2.0,
                half_extents[2] * 2.0,
            ],
        ),
        ColliderShape3D::CapsuleY {
            half_height,
            radius,
        } => PrimitiveShape::new(
            PrimitiveKind::Capsule,
            [radius, half_height * 2.0 + radius * 2.0, radius],
        ),
        ColliderShape3D::Cylinder {
            half_height,
            radius,
        } => PrimitiveShape::new(PrimitiveKind::Cylinder, [radius, half_height * 2.0, radius]),
        ColliderShape3D::Cone {
            half_height,
            radius,
        } => PrimitiveShape::new(PrimitiveKind::Cone, [radius, half_height * 2.0, radius]),
    }
}

fn is_visible(bounds: &BoundingSphere, world_transform: Matrix4<f32>, frustum: &Frustum) -> bool {
    let world_center = (world_transform
        * cgmath::Vector4::new(bounds.center.x, bounds.center.y, bounds.center.z, 1.0))
    .truncate();
    let scale = Vector3::new(
        world_transform.x.x,
        world_transform.x.y,
        world_transform.x.z,
    )
    .magnitude()
    .max(
        Vector3::new(
            world_transform.y.x,
            world_transform.y.y,
            world_transform.y.z,
        )
        .magnitude(),
    )
    .max(
        Vector3::new(
            world_transform.z.x,
            world_transform.z.y,
            world_transform.z.z,
        )
        .magnitude(),
    );
    frustum.intersects_sphere(world_center, bounds.radius * scale)
}

fn material_asset_key(material: &MaterialSettings) -> Result<String> {
    Ok(ron::ser::to_string(material)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::ui::UiSize;

    fn add_viewport_display(object: &mut Object, position: UiSize, size: UiSize) {
        object.add_component(UiLayout::new(position, size));
        object.add_component(UiViewport);
    }

    #[test]
    fn fps_accumulator_reports_interval_statistics() {
        let mut accumulator = FpsAccumulator::default();
        accumulator.record(0.01);
        accumulator.record(0.02);

        let stats = accumulator.finish(0.03).unwrap();
        assert_eq!(stats.min_fps, 50.0);
        assert_eq!(stats.max_fps, 100.0);
        assert!((stats.average_fps - 200.0 / 3.0).abs() < 0.001);
        assert_eq!(stats.average_frame_time_ms, 15.0);
        assert!(FpsAccumulator::default().finish(0.1).is_none());
    }

    #[test]
    fn frustum_culling_keeps_intersections_and_rejects_outside_spheres() {
        let frustum = Frustum::from_view_projection(Matrix4::identity());

        assert!(frustum.intersects_sphere(Vector3::new(0.0, 0.0, 0.5), 0.0));
        assert!(frustum.intersects_sphere(Vector3::new(1.05, 0.0, 0.5), 0.1));
        assert!(!frustum.intersects_sphere(Vector3::new(2.0, 0.0, 0.5), 0.1));
        assert!(!frustum.intersects_sphere(Vector3::new(0.0, 0.0, -1.0), 0.1));
    }

    #[test]
    fn viewport_finds_a_camera_anywhere_in_its_descendants() {
        let mut scene = Scene::new();
        let mut viewport_object = scene.create_object("Viewport");
        viewport_object.add_component(Viewport::new());
        add_viewport_display(
            &mut viewport_object,
            UiSize::from_scale(0.0, 0.0),
            UiSize::from_scale(1.0, 1.0),
        );

        let mut parent = viewport_object.create_child("Camera Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.override_position(Vector3::new(2.0, 0.0, 0.0));
        parent.add_component(parent_transform);

        let camera_object = parent.create_child("Camera");
        let mut camera_transform = Transform3D::new();
        camera_transform.override_position(Vector3::new(1.0, 2.0, 3.0));
        camera_object.add_component(camera_transform);
        camera_object.add_component(Camera::new_3d(16.0 / 9.0));

        let viewports = find_viewports(&scene, 1920, 1080).unwrap();
        assert_eq!(viewports.len(), 1);
        assert_eq!(
            viewports[0]
                .camera
                .position
                .relative_to(ChunkPosition3D::origin(0.0)),
            Vector3::new(3.0, 2.0, 3.0)
        );
    }

    #[test]
    fn viewport_builds_an_orthographic_camera_for_2d_scenes() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("2D Viewport");
        viewport.add_component(Viewport::new());
        add_viewport_display(
            &mut viewport,
            UiSize::from_scale(0.0, 0.0),
            UiSize::from_scale(1.0, 1.0),
        );
        let camera = viewport.create_child("2D Camera");
        let mut transform = Transform2D::new();
        transform.override_position(cgmath::Vector2::new(3.0, 2.0));
        camera.add_component(transform);
        camera.add_component(Camera::new_2d(1.0));

        let viewports = find_viewports(&scene, 800, 600).unwrap();
        assert_eq!(viewports.len(), 1);
        assert_eq!(viewports[0].camera.mode, CameraMode::TwoD);
        assert_eq!(
            viewports[0]
                .camera
                .position
                .relative_to(ChunkPosition3D::origin(0.0)),
            Vector3::new(3.0, 2.0, 0.0)
        );
        assert!((viewports[0].camera.view_projection.x.x - 0.15).abs() < 0.0001);
        assert!((viewports[0].camera.view_projection.y.y - 0.2).abs() < 0.0001);
    }

    #[test]
    fn viewport_requires_a_ui_display_target() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::new());
        let camera = viewport.create_child("Camera");
        camera.add_component(Transform3D::new());
        camera.add_component(Camera::new_3d(1.0));

        let Err(error) = find_viewports(&scene, 800, 600) else {
            panic!("viewport without a UI target should fail");
        };
        assert!(error.to_string().contains("UiViewport"));
    }

    #[test]
    fn ui_layout_combines_parent_scale_pixel_offsets_and_anchor() {
        let layout = {
            let mut layout = UiLayout::new(
                crate::core::components::ui::UiSize::new(
                    UiDimension::new(0.5, 10.0),
                    UiDimension::new(0.25, 20.0),
                ),
                crate::core::components::ui::UiSize::new(
                    UiDimension::new(0.5, -20.0),
                    UiDimension::new(0.0, 100.0),
                ),
            );
            layout.set_anchor_point(cgmath::Vector2::new(0.5, 0.5));
            layout
        };
        let rect = resolve_layout_rect(
            &layout,
            UiRect {
                x: 100.0,
                y: 50.0,
                width: 800.0,
                height: 600.0,
            },
        );

        assert_eq!(rect.x, 320.0);
        assert_eq!(rect.y, 170.0);
        assert_eq!(rect.width, 380.0);
        assert_eq!(rect.height, 100.0);
    }

    #[test]
    fn ui_anchor_defaults_to_top_left_and_can_be_set_or_cleared() {
        let mut layout = UiLayout::new(
            UiSize::from_offset(0.0, 0.0),
            UiSize::from_offset(20.0, 10.0),
        );
        let parent = UiRect {
            x: 30.0,
            y: 40.0,
            width: 100.0,
            height: 80.0,
        };

        assert_eq!(layout.anchor_point(), cgmath::Vector2::new(0.0, 0.0));
        let top_left_rect = resolve_layout_rect(&layout, parent);
        assert_eq!((top_left_rect.x, top_left_rect.y), (30.0, 40.0));

        layout.set_anchor_point(cgmath::Vector2::new(1.0, 1.0));
        let bottom_right_rect = resolve_layout_rect(&layout, parent);
        assert_eq!((bottom_right_rect.x, bottom_right_rect.y), (10.0, 30.0));

        layout.clear_anchor_point();
        assert_eq!(layout.anchor_point(), cgmath::Vector2::new(0.0, 0.0));
    }

    #[test]
    fn ui_root_uses_screen_scale_and_children_use_parent_scale() {
        let mut root_layout = UiLayout::new(
            UiSize::from_scale_and_offset(0.5, 0.5, 0.0, 0.0),
            UiSize::from_offset(400.0, 300.0),
        );
        root_layout.set_anchor_point(cgmath::Vector2::new(0.5, 0.5));
        let root_rect = resolve_layout_rect(
            &root_layout,
            UiRect {
                x: 0.0,
                y: 0.0,
                width: 1280.0,
                height: 720.0,
            },
        );
        assert_eq!(root_rect.x, 440.0);
        assert_eq!(root_rect.y, 210.0);

        let mut child_layout = UiLayout::new(
            UiSize::from_scale_and_offset(0.5, 0.5, 10.0, -5.0),
            UiSize::from_scale_and_offset(0.5, 0.5, -20.0, 10.0),
        );
        child_layout.set_anchor_point(cgmath::Vector2::new(0.5, 0.5));
        let child_rect = resolve_layout_rect(&child_layout, root_rect);

        assert_eq!(child_rect.x, 560.0);
        assert_eq!(child_rect.y, 275.0);
        assert_eq!(child_rect.width, 180.0);
        assert_eq!(child_rect.height, 160.0);
    }

    #[test]
    fn ui_rectangles_convert_top_left_pixel_coordinates_to_clip_space() {
        let vertices = ui_rect_vertices(
            UiRectF {
                x: 25.0,
                y: 10.0,
                width: 50.0,
                height: 40.0,
            },
            [1.0; 4],
            100,
            100,
        );

        assert_eq!(vertices.len(), 6);
        assert_eq!(vertices[0].position, [-0.5, 0.8]);
        assert_eq!(vertices[2].position, [0.5, 0.0]);
    }

    #[test]
    fn ui_text_uses_antialiased_case_sensitive_glyphs() {
        let font = rasterize_ui_font(
            include_bytes!("../../../res/fonts/InterVariable.ttf"),
            "test Inter",
        )
        .expect("bundled UI font should rasterize");
        let text = UiText::new("Aa");
        let vertices = ui_text_vertices(
            &text,
            UiRectF {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            100,
            100,
            &font.metrics,
        );

        assert_eq!(vertices.len(), 2 * 6);
        assert_ne!(
            font.metrics.glyphs[&'A'].advance_width,
            font.metrics.glyphs[&'a'].advance_width
        );
        assert!(
            font.image
                .pixels()
                .any(|pixel| (1..255).contains(&pixel[3]))
        );
    }

    #[test]
    fn custom_font_asset_produces_antialiased_glyphs() {
        let font = rasterize_ui_font(
            include_bytes!("../../../res/fonts/JetBrainsMono-Light.ttf"),
            "JetBrains Mono Light",
        )
        .expect("JetBrains Mono Light should rasterize");

        assert!(font.metrics.glyphs.contains_key(&'a'));
        assert!(
            font.image
                .pixels()
                .any(|pixel| (1..255).contains(&pixel[3]))
        );
    }

    #[test]
    fn active_camera_selects_the_view_and_ui_layout_sets_viewport_size() {
        let mut scene = Scene::new();
        let mut left = scene.create_object("Left Viewport");
        left.add_component(Viewport::new());
        add_viewport_display(
            &mut left,
            UiSize::from_scale(0.0, 0.0),
            UiSize::from_scale(0.5, 1.0),
        );

        let first = left.create_child("Inactive Camera");
        first.add_component(Transform3D::new());
        let mut first_camera = Camera::new_3d(1.0);
        first_camera.set_active(false);
        first.add_component(first_camera);

        let mut camera_parent = left.create_child("Camera Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.override_position(Vector3::new(5.0, 0.0, 0.0));
        camera_parent.add_component(parent_transform);
        let active_camera_object = camera_parent.create_child("Active Camera");
        active_camera_object.add_component(Transform3D::new());
        active_camera_object.add_component(Camera::new_3d(1.0));

        let mut right = scene.create_object("Right Viewport");
        right.add_component(Viewport::new());
        add_viewport_display(
            &mut right,
            UiSize::from_scale(0.5, 0.0),
            UiSize::from_scale(0.5, 1.0),
        );
        let right_camera = right.create_child("Camera");
        right_camera.add_component(Transform3D::new());
        right_camera.add_component(Camera::new_3d(1.0));

        let viewports = find_viewports(&scene, 800, 600).unwrap();
        assert_eq!(viewports.len(), 2);
        assert_eq!(
            viewports[0]
                .camera
                .position
                .relative_to(ChunkPosition3D::origin(0.0)),
            Vector3::new(5.0, 0.0, 0.0)
        );
        assert_eq!(viewports[0].camera.viewport_pixels, [0, 0, 400, 600]);
        assert_eq!(viewports[1].camera.viewport_pixels, [0, 0, 400, 600]);

        first
            .get_component_mut::<Camera>()
            .unwrap()
            .set_active(true);
        active_camera_object
            .get_component_mut::<Camera>()
            .unwrap()
            .set_active(false);
        let switched_viewports = find_viewports(&scene, 800, 600).unwrap();
        assert_eq!(
            switched_viewports[0].camera.view_position,
            [0.0, 0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn viewport_rejects_multiple_active_cameras() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::new());
        add_viewport_display(
            &mut viewport,
            UiSize::from_scale(0.0, 0.0),
            UiSize::from_scale(1.0, 1.0),
        );
        for _ in 0..2 {
            let camera = viewport.create_child("Camera");
            camera.add_component(Transform3D::new());
            camera.add_component(Camera::new_3d(1.0));
        }

        assert!(find_viewports(&scene, 800, 600).is_err());
    }

    #[test]
    fn viewport_draw_scope_excludes_siblings_and_nested_viewports() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::new());

        let model = Rc::new(Model {
            meshes: Vec::new(),
            materials: Vec::new(),
            bounds: BoundingSphere::default(),
        });
        let world_object = viewport.create_child("World Object");
        world_object.add_component(Transform3D::new());
        world_object.add_component(Mesh3D::new(Rc::clone(&model)));

        let nested_viewport = viewport.create_child("Nested Viewport");
        nested_viewport.add_component(Viewport::new());
        nested_viewport.add_component(Transform3D::new());
        nested_viewport.add_component(Mesh3D::new(Rc::clone(&model)));

        let outside_object = scene.create_object("Outside Object");
        outside_object.add_component(Transform3D::new());
        outside_object.add_component(Mesh3D::new(model));

        let mut draw_items = Vec::new();
        let mut resolve_primitive = |_| -> Result<Rc<Model>> { unreachable!() };
        collect_draw_items(
            &viewport,
            ChunkAwareTransform::identity(),
            ChunkPosition3D::origin(0.0),
            0,
            None,
            &mut resolve_primitive,
            &mut draw_items,
        )
        .unwrap();
        assert_eq!(draw_items.len(), 1);
    }

    #[test]
    fn world_environment_settings_are_transferred_to_the_shader_uniform() {
        let mut environment = WorldEnvironment::new();
        environment.set_ambient_color(Vector3::new(0.5, 0.6, 0.7));
        environment.set_ambient_energy(0.25);
        environment.set_fog(Some(
            crate::core::components::world_environment::FogSettings::new(
                Vector3::new(0.1, 0.2, 0.3),
                10.0,
                50.0,
            ),
        ));
        environment.set_tone_mapping(ToneMapping::Aces);
        environment.set_exposure(1.0);
        environment.set_color_adjustments(1.2, 0.8, 0.7);

        let uniform = EnvironmentUniform::from_environment(Some(environment));
        assert_eq!(uniform.ambient, [0.5, 0.6, 0.7, 0.25]);
        assert_eq!(uniform.fog_color, [0.1, 0.2, 0.3, 1.0]);
        assert_eq!(uniform.fog_parameters, [10.0, 50.0, 1.0, 0.0]);
        assert_eq!(uniform.tone_parameters, [2.0, 1.0, 1.2, 0.8]);
        assert_eq!(uniform.color_adjustments[0], 0.7);
    }

    #[test]
    fn viewport_rejects_multiple_active_world_environments() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::new());
        let first = viewport.create_child("Environment One");
        first.add_component(WorldEnvironment::new());
        let second = viewport.create_child("Environment Two");
        second.add_component(WorldEnvironment::new());

        assert!(find_world_environment(&viewport).is_err());
    }

    #[test]
    fn mesh_draw_items_use_hierarchical_transforms() {
        let mut scene = Scene::new();
        let model = Rc::new(Model {
            meshes: Vec::new(),
            materials: Vec::new(),
            bounds: BoundingSphere::default(),
        });
        let mut parent = scene.create_object("Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.override_position(Vector3::new(2.0, 0.0, 0.0));
        parent.add_component(parent_transform);
        parent.add_component(Mesh3D::new(Rc::clone(&model)));
        assert!(parent.component_status::<Mesh3D>().unwrap().is_active());

        let child = parent.create_child("Child");
        let mut child_transform = Transform3D::new();
        child_transform.override_position(Vector3::new(1.0, 0.0, 0.0));
        child.add_component(child_transform);
        child.add_component(Mesh3D::new(model));
        assert!(child.component_status::<Mesh3D>().unwrap().is_active());

        let mut draw_items = Vec::new();
        let mut resolve_primitive = |_| -> Result<Rc<Model>> { unreachable!() };
        collect_draw_items(
            &parent,
            ChunkAwareTransform::identity(),
            ChunkPosition3D::origin(0.0),
            0,
            None,
            &mut resolve_primitive,
            &mut draw_items,
        )
        .unwrap();

        assert_eq!(draw_items.len(), 2);
        assert_eq!(draw_items[0].instance.model[3], [2.0, 0.0, 0.0, 1.0]);
        assert_eq!(draw_items[1].instance.model[3], [3.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn primitive_meshes_are_resolved_when_collecting_draw_items() {
        let mut scene = Scene::new();
        let object = scene.create_object("Sphere");
        object.add_component(Transform3D::new());
        let primitive = Mesh3D::sphere(2.0);
        let expected_shape = primitive.primitive_shape().unwrap();
        object.add_component(primitive);

        let model = Rc::new(Model {
            meshes: Vec::new(),
            materials: Vec::new(),
            bounds: BoundingSphere::default(),
        });
        let mut resolved_shapes = Vec::new();
        let mut resolve_primitive = |shape| {
            resolved_shapes.push(shape);
            Ok(Rc::clone(&model))
        };
        let mut draw_items = Vec::new();
        collect_draw_items(
            &object,
            ChunkAwareTransform::identity(),
            ChunkPosition3D::origin(0.0),
            0,
            None,
            &mut resolve_primitive,
            &mut draw_items,
        )
        .unwrap();
        drop(resolve_primitive);

        assert_eq!(resolved_shapes, vec![expected_shape]);
        assert_eq!(draw_items.len(), 1);
    }

    #[test]
    fn collider_debug_shapes_match_physics_dimensions() {
        let cuboid = collider_3d_primitive(ColliderShape3D::Cuboid {
            half_extents: [1.0, 2.0, 3.0],
        });
        assert_eq!(cuboid.kind(), PrimitiveKind::Cube);
        assert_eq!(cuboid.dimensions(), [2.0, 4.0, 6.0]);

        let capsule = collider_3d_primitive(ColliderShape3D::CapsuleY {
            half_height: 1.5,
            radius: 0.5,
        });
        assert_eq!(capsule.kind(), PrimitiveKind::Capsule);
        assert_eq!(capsule.dimensions(), [0.5, 4.0, 0.5]);

        let rectangle = collider_2d_primitive(ColliderShape2D::Cuboid {
            half_extents: [2.0, 3.0],
        });
        assert_eq!(rectangle.kind(), PrimitiveKind::Cube);
        assert_eq!(rectangle.dimensions(), [4.0, 6.0, 0.001]);
    }

    #[test]
    fn collider_debug_draws_follow_2d_hierarchy_and_camera_mode() {
        let mut scene = Scene::new();
        let object = scene.create_object("Collider");
        let mut transform = Transform2D::new();
        transform.override_position(cgmath::Vector2::new(2.0, 3.0));
        object.add_component(transform);
        object.add_component(Collider2D::cuboid([1.0, 1.0]));

        let model = Rc::new(Model {
            meshes: Vec::new(),
            materials: Vec::new(),
            bounds: BoundingSphere::default(),
        });
        let mut resolve_primitive = |_| Ok(Rc::clone(&model));
        let mut draw_items = Vec::new();
        collect_collider_draw_items(
            &object,
            ChunkAwareTransform::identity(),
            ChunkAwareTransform::identity(),
            ChunkPosition3D::origin(0.0),
            0,
            true,
            CameraMode::TwoD,
            None,
            &mut resolve_primitive,
            &mut draw_items,
        )
        .unwrap();
        assert_eq!(draw_items.len(), 1);
        assert_eq!(draw_items[0].instance.model[3], [2.0, 3.0, 0.0, 1.0]);
        assert_eq!(draw_items[0].instance.debug_color, [1.0, 0.12, 0.02, 1.0]);

        draw_items.clear();
        collect_collider_draw_items(
            &object,
            ChunkAwareTransform::identity(),
            ChunkAwareTransform::identity(),
            ChunkPosition3D::origin(0.0),
            0,
            true,
            CameraMode::ThreeD,
            None,
            &mut resolve_primitive,
            &mut draw_items,
        )
        .unwrap();
        assert!(draw_items.is_empty());
    }

    #[test]
    fn scene_lights_include_all_supported_types_and_world_positions() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::new());

        let ambient = viewport.create_child("Ambient");
        ambient.add_component(Light::ambient(Vector3::new(1.0, 1.0, 1.0), 0.2));

        let directional = viewport.create_child("Directional");
        directional.add_component(Transform3D::new());
        directional.add_component(Light::directional(Vector3::new(1.0, 0.9, 0.8), 0.5));

        let point = viewport.create_child("Point");
        let mut point_transform = Transform3D::new();
        point_transform.override_position(Vector3::new(2.0, 3.0, 4.0));
        point.add_component(point_transform);
        point.add_component(Light::point(Vector3::new(1.0, 0.0, 0.0), 2.0, 10.0));

        let spot = viewport.create_child("Spot");
        spot.add_component(Transform3D::new());
        spot.add_component(Light::spot(
            Vector3::new(0.0, 0.0, 1.0),
            3.0,
            12.0,
            15.0,
            30.0,
        ));

        let lights = collect_lights(
            &viewport,
            ChunkAwareTransform::identity(),
            ChunkPosition3D::origin(0.0),
        )
        .unwrap();
        assert_eq!(lights.count[0], 4);
        assert_eq!(
            lights.lights.map(|light| light.params[0]),
            [
                0.0, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0
            ]
        );
        assert_eq!(lights.lights[2].position, [2.0, 3.0, 4.0, 1.0]);
        assert_eq!(lights.lights[3].direction, [0.0, 0.0, -1.0, 0.0]);
        assert!((lights.lights[3].params[2] - 15.0_f32.to_radians().cos()).abs() < 0.0001);
        assert!((lights.lights[3].params[3] - 30.0_f32.to_radians().cos()).abs() < 0.0001);
    }

    #[test]
    fn scene_light_limit_returns_an_error_instead_of_dropping_lights() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::new());
        for _ in 0..=MAX_LIGHTS_PER_SCENE {
            viewport
                .create_child("Ambient")
                .add_component(Light::ambient(Vector3::new(1.0, 1.0, 1.0), 0.1));
        }

        assert!(
            collect_lights(
                &viewport,
                ChunkAwareTransform::identity(),
                ChunkPosition3D::origin(0.0),
            )
            .is_err()
        );
    }
}
