use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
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
        ui::{
            EguiWidget, EguiWidgetKind, ViewportUiFrame, set_viewport_ui_frame, viewport_ui_frame,
        },
        viewport::{EditorGizmoViewport, Viewport, ViewportScene},
        world_environment::{ToneMapping, WorldEnvironment},
    },
    physics::{Collider2D, Collider3D, ColliderShape2D, ColliderShape3D},
    scene::{Object, Scene},
    transform::{ChunkPosition3D, Transform2D, Transform3D},
};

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
}

struct PendingUiDraw {
    vertices: Vec<UiVertex>,
    texture: Rc<Texture>,
    z_index: i32,
    order: usize,
}

#[derive(Clone, Copy)]
#[cfg(test)]
struct UiRectF {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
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
    scene_wide: bool,
    parent_transform: ChunkAwareTransform,
    parent_transform_2d: ChunkAwareTransform,
    camera: CameraFrame,
    light_uniform: LightUniform,
    environment_uniform: EnvironmentUniform,
    background: BackgroundUniform,
    draw_items: Range<usize>,
    collider_draw_items: Range<usize>,
    sprite_draws: Range<usize>,
    transparent: bool,
}

struct ViewportRenderTargets {
    width: u32,
    height: u32,
    anti_aliasing: AntiAliasing,
    output: Rc<Texture>,
    ui_view: wgpu::TextureView,
    intermediate: Option<Texture>,
    depth: Option<Texture>,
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

#[derive(Clone)]
struct GizmoModels {
    perspective: Rc<Model>,
    orthographic: Rc<Model>,
    light: Rc<Model>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GizmoKind {
    PerspectiveCamera,
    OrthographicCamera,
    Light,
}

struct SceneGizmo {
    kind: GizmoKind,
    transform: Matrix4<f32>,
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
    gizmos_enabled: bool,
    gizmo_models: Option<GizmoModels>,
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
    egui_renderer: egui_wgpu::Renderer,
    ui_white_texture: Rc<Texture>,
    viewport_empty_texture: Rc<Texture>,
    viewport_texture_ids: HashMap<usize, egui::TextureId>,
    invalid_viewports: HashSet<usize>,
    default_material_texture: Rc<Texture>,
    default_material_normal_texture: Rc<Texture>,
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
            })
            .await?;

        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .find(|format| format.is_srgb())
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
        let egui_renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());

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
        let viewport_empty_texture = create_solid_material_texture(
            &device,
            &queue,
            [0, 0, 0, 255],
            false,
            "Empty Viewport Texture",
        )?;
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
            gizmos_enabled: true,
            gizmo_models: None,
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
            egui_renderer,
            ui_white_texture,
            viewport_empty_texture,
            viewport_texture_ids: HashMap::new(),
            invalid_viewports: HashSet::new(),
            default_material_texture,
            default_material_normal_texture,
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
        if enabled {
            self.wireframe_overlay_enabled = false;
        }
    }

    pub fn wireframe_overlay_enabled(&self) -> bool {
        self.wireframe_overlay_enabled
    }

    pub fn set_wireframe_overlay_enabled(&mut self, enabled: bool) {
        self.wireframe_overlay_enabled = enabled;
        if enabled {
            self.wireframe_enabled = false;
        }
    }

    pub fn collider_view_enabled(&self) -> bool {
        self.collider_view_enabled
    }

    pub fn set_collider_view_enabled(&mut self, enabled: bool) {
        self.collider_view_enabled = enabled;
    }

    pub fn gizmos_enabled(&self) -> bool {
        self.gizmos_enabled
    }

    pub fn set_gizmos_enabled(&mut self, enabled: bool) {
        self.gizmos_enabled = enabled;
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

    /// Prepares the textures used by viewport widgets before drawing the egui frame.
    pub fn prepare_viewport_ui(&mut self, scene: &Scene, context: &egui::Context) {
        let scene_wide_id = selected_scene_wide_viewport(scene);
        let mut active = HashSet::new();
        let mut invalid = HashSet::new();
        let mut sources = HashMap::new();
        for object in scene.descendants() {
            if !has_active_viewport(&object) {
                continue;
            }
            if object
                .get_component::<Viewport>()
                .is_some_and(|viewport| viewport.target().is_none())
            {
                continue;
            }
            let Some(target) = viewport_display_target(&object) else {
                if !self.invalid_viewports.contains(&object.identity()) {
                    log::warn!(
                        "Viewport '{}' has no valid Egui Widget (Viewport) display target",
                        object.name()
                    );
                }
                invalid.insert(object.identity());
                continue;
            };
            let scene_wide = object
                .component_status::<ViewportScene>()
                .is_some_and(|status| status.is_active());
            if sources
                .insert(target.identity(), object.identity())
                .is_some()
            {
                log::error!(
                    "Multiple viewports target the same Egui viewport widget '{}'",
                    target.name()
                );
            }
            if scene_wide_id.map_or(!scene_wide, |id| scene_wide && object.identity() == id) {
                active.insert(target.identity());
            }
        }
        self.invalid_viewports = invalid;
        self.viewport_texture_ids.retain(|id, texture| {
            if active.contains(id) {
                true
            } else {
                self.egui_renderer.free_texture(texture);
                false
            }
        });
        for id in active {
            let texture = self.viewport_texture_ids.entry(id).or_insert_with(|| {
                self.egui_renderer.register_native_texture(
                    &self.device,
                    &self.viewport_empty_texture.view,
                    wgpu::FilterMode::Linear,
                )
            });
            self.egui_renderer.update_egui_texture_from_wgpu_texture(
                &self.device,
                &self.viewport_empty_texture.view,
                wgpu::FilterMode::Linear,
                *texture,
            );
        }
        set_viewport_ui_frame(
            context,
            ViewportUiFrame {
                textures: self.viewport_texture_ids.clone(),
                rects: HashMap::new(),
                sources,
                taa_surface_size: (self.anti_aliasing == AntiAliasing::Taa)
                    .then_some([self.config.width.max(1), self.config.height.max(1)]),
            },
        );
    }

    pub fn render(&mut self, scene: &Scene) -> Result<()> {
        let context = egui::Context::default();
        self.prepare_viewport_ui(scene, &context);
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(self.config.width as f32, self.config.height as f32),
                )),
                ..Default::default()
            },
            |ui| scene.egui_ui(ui),
        );
        self.render_with_egui(scene, &context, output)
    }

    pub fn render_with_egui(
        &mut self,
        scene: &Scene,
        context: &egui::Context,
        output: egui::FullOutput,
    ) -> Result<()> {
        let egui::FullOutput {
            shapes,
            pixels_per_point,
            textures_delta,
            ..
        } = output;
        let mut textures_delta = textures_delta;
        for (id, deltas) in &textures_delta.set {
            for delta in deltas {
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let texture_ids_to_free = textures_delta.free.iter().copied().collect::<Vec<_>>();
        textures_delta.clear();

        let paint_jobs = context.tessellate(shapes, pixels_per_point);
        let viewports = viewport_ui_frame(context).rects;
        let result = self.render_frame(scene, &paint_jobs, pixels_per_point, &viewports);
        for id in texture_ids_to_free {
            self.egui_renderer.free_texture(&id);
        }
        result
    }

    fn render_frame(
        &mut self,
        scene: &Scene,
        paint_jobs: &[egui::ClippedPrimitive],
        pixels_per_point: f32,
        viewport_rects: &HashMap<usize, egui::Rect>,
    ) -> Result<()> {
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

        let viewport_bounds = viewport_rects
            .iter()
            .filter_map(|(&id, &rect)| {
                egui_rect_to_viewport_pixels(
                    rect,
                    pixels_per_point,
                    self.config.width,
                    self.config.height,
                )
                .map(|bounds| (id, bounds))
            })
            .collect();
        let mut viewports = find_viewports_in_rect(scene, &viewport_bounds)?;
        if self.anti_aliasing == AntiAliasing::Taa && viewports.len() > 1 {
            bail!("TAA currently supports only one active camera viewport");
        }
        let unjittered_view_projection = viewports
            .first()
            .map_or_else(Matrix4::identity, |viewport| {
                viewport.camera.view_projection
            });
        let mut current_view_projection = unjittered_view_projection;
        let mut current_jitter_uv = [0.0; 2];
        if self.anti_aliasing == AntiAliasing::Taa
            && let Some(viewport) = viewports.first_mut()
        {
            let sample_index = self.taa_frame_index + 1;
            let [_, _, viewport_width, viewport_height] = viewport.camera.viewport_pixels;
            let jitter_x = (halton(sample_index, 2) - 0.5) * 2.0 / viewport_width as f32;
            let jitter_y = -(halton(sample_index, 3) - 0.5) * 2.0 / viewport_height as f32;
            current_jitter_uv = [jitter_x * 0.5, -jitter_y * 0.5];
            current_view_projection =
                Matrix4::from_translation(Vector3::new(jitter_x, jitter_y, 0.0))
                    * unjittered_view_projection;
            viewport.camera.view_projection = current_view_projection;
        }

        self.viewport_targets.truncate(viewports.len());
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
                // egui expects gamma-encoded samples, not an sRGB-decoded texture view.
                let ui_view = output.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.surface_format.remove_srgb_suffix()),
                    ..Default::default()
                });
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
                    ui_view,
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
            if let Some(texture_id) = self.viewport_texture_ids.get(&viewport.display_object_id) {
                self.egui_renderer.update_egui_texture_from_wgpu_texture(
                    &self.device,
                    &target.ui_view,
                    wgpu::FilterMode::Linear,
                    *texture_id,
                );
            }
        }

        if self.gizmos_enabled
            && self.gizmo_models.is_none()
            && viewports
                .iter()
                .any(|viewport| is_editor_gizmo_viewport(&viewport.root))
        {
            self.gizmo_models = Some(create_gizmo_models(
                &self.device,
                &self.queue,
                &self.texture_bind_group_layout,
            )?);
        }
        let gizmo_models = self.gizmo_models.clone();
        let gizmos_enabled = self.gizmos_enabled;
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
            let roots = viewport_scene_roots(scene, viewport);
            let skip_nested_viewports = !viewport.scene_wide;
            viewport.light_uniform =
                collect_lights_for_roots(&roots, viewport.camera.position, skip_nested_viewports)?;
            let start = draw_items.len();
            let frustum = Frustum::from_view_projection(viewport.camera.view_projection);
            for (root, parent_transform, _) in &roots {
                collect_draw_items_with_scope(
                    root,
                    *parent_transform,
                    viewport.camera.position,
                    chunk_render_distance,
                    Some(&frustum),
                    skip_nested_viewports,
                    &mut resolve_primitive,
                    &mut draw_items,
                )?;
            }
            viewport.draw_items = start..draw_items.len();

            let editor_gizmos = gizmos_enabled && is_editor_gizmo_viewport(&viewport.root);
            if collider_view_enabled || editor_gizmos {
                let collider_start = draw_items.len();
                for (root, parent_transform, parent_transform_2d) in &roots {
                    let modes: &[CameraMode] = if is_editor_gizmo_viewport(&viewport.root) {
                        &[CameraMode::TwoD, CameraMode::ThreeD]
                    } else {
                        std::slice::from_ref(&viewport.camera.mode)
                    };
                    if collider_view_enabled {
                        for mode in modes {
                            collect_collider_draw_items_with_scope(
                                root,
                                *parent_transform,
                                *parent_transform_2d,
                                viewport.camera.position,
                                chunk_render_distance,
                                true,
                                *mode,
                                Some(&frustum),
                                skip_nested_viewports,
                                &mut resolve_primitive,
                                &mut draw_items,
                            )?;
                        }
                    }
                    if editor_gizmos {
                        let mut gizmos = Vec::new();
                        collect_scene_gizmos(
                            root,
                            *parent_transform,
                            *parent_transform_2d,
                            viewport.camera.position,
                            chunk_render_distance,
                            true,
                            skip_nested_viewports,
                            &mut gizmos,
                        );
                        let models = gizmo_models
                            .as_ref()
                            .expect("editor gizmo models initialized");
                        for gizmo in gizmos {
                            let (model, color) = match gizmo.kind {
                                GizmoKind::PerspectiveCamera => {
                                    (&models.perspective, [0.2, 0.8, 1.0])
                                }
                                GizmoKind::OrthographicCamera => {
                                    (&models.orthographic, [0.2, 0.8, 1.0])
                                }
                                GizmoKind::Light => (&models.light, [1.0, 0.85, 0.2]),
                            };
                            if is_visible(&model.bounds, gizmo.transform, &frustum) {
                                draw_items.push(DrawItem {
                                    model: Rc::clone(model),
                                    instance: InstanceRaw::from_world_transform(
                                        gizmo.transform,
                                        color,
                                    ),
                                    material_keys: Vec::new(),
                                    sort_position: transform_position(
                                        gizmo.transform,
                                        model.bounds.center,
                                    ),
                                });
                            }
                        }
                    }
                }
                viewport.collider_draw_items = collider_start..draw_items.len();
            }
        }
        drop(resolve_primitive);

        let mut pending_2d_draws = Vec::new();
        for viewport in &mut viewports {
            let start = pending_2d_draws.len();
            pending_2d_draws.extend(collect_sprite_draws(
                viewport,
                scene,
                &self.ui_white_texture,
                chunk_render_distance,
            )?);
            viewport.sprite_draws = start..pending_2d_draws.len();
        }
        let (ui_vertices, ui_draw_calls) = build_ui_draw_calls(
            &self.device,
            &self.ui_texture_bind_group_layout,
            pending_2d_draws,
        );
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

        if self.anti_aliasing == AntiAliasing::Taa
            && let Some(viewport) = viewports.first()
        {
            let inverse_current_view_projection = current_view_projection
                .invert()
                .ok_or_else(|| anyhow!("The camera view-projection matrix is not invertible"))?;
            let previous_view_projection = if self.history_valid {
                let previous_camera_position = self
                    .previous_camera_position
                    .unwrap_or(viewport.camera.position);
                let origin_delta = viewport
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
            let (render_x, render_y) = if self.anti_aliasing == AntiAliasing::Taa {
                (x, y)
            } else {
                (0, 0)
            };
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
                let clear = if viewport.transparent {
                    wgpu::Color::TRANSPARENT
                } else {
                    self.clear_color
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Viewport Background Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_color_view,
                        resolve_target,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                });
                if !viewport.transparent {
                    pass.set_pipeline(&self.background_pipeline);
                    pass.set_viewport(
                        render_x as f32,
                        render_y as f32,
                        width as f32,
                        height as f32,
                        0.0,
                        1.0,
                    );
                    pass.set_scissor_rect(render_x, render_y, width, height);
                    pass.set_bind_group(0, &bindings.background_bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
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
            pass.set_viewport(
                render_x as f32,
                render_y as f32,
                width as f32,
                height as f32,
                0.0,
                1.0,
            );
            pass.set_scissor_rect(render_x, render_y, width, height);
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
                let [x, y, width, height] = viewport.camera.viewport_pixels;
                let (render_x, render_y) = if self.anti_aliasing == AntiAliasing::Taa {
                    (x, y)
                } else {
                    (0, 0)
                };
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
                pass.set_viewport(
                    render_x as f32,
                    render_y as f32,
                    width as f32,
                    height as f32,
                    0.0,
                    1.0,
                );
                pass.set_scissor_rect(render_x, render_y, width, height);
                for draw in &ui_draw_calls[viewport.sprite_draws.clone()] {
                    pass.set_bind_group(0, &draw.bind_group, &[]);
                    pass.draw(draw.vertices.clone(), 0..1);
                }
            }
        }

        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        let command_buffers = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            paint_jobs,
            &screen_descriptor,
        );
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui Pass"),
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
            self.egui_renderer
                .render(&mut pass.forget_lifetime(), paint_jobs, &screen_descriptor);
        }
        self.queue.submit(
            command_buffers
                .into_iter()
                .chain(std::iter::once(encoder.finish())),
        );
        self.queue.present(output);
        if self.anti_aliasing == AntiAliasing::Taa {
            if let Some(viewport) = viewports.first() {
                self.history_index = 1 - self.history_index;
                self.taa_frame_index = self.taa_frame_index.wrapping_add(1);
                self.history_valid = true;
                self.previous_view_projection = unjittered_view_projection;
                self.previous_camera_position = Some(viewport.camera.position);
            } else {
                self.history_valid = false;
                self.previous_camera_position = None;
                self.taa_frame_index = 0;
            }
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
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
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
            .translated(transform.render_position(), parent.linear),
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

/// Returns editor manipulation transforms relative to the camera without flattening chunk positions.
pub fn editor_gizmo_transforms(
    object: &Object,
    camera: &Object,
    is_2d: bool,
) -> Option<(Matrix4<f32>, Matrix3<f32>, Matrix3<f32>)> {
    fn hierarchy(object: &Object, is_2d: bool, include_object: bool) -> ChunkAwareTransform {
        let mut objects = Vec::new();
        let mut current = if include_object {
            Some(object.clone_handle())
        } else {
            object.parent()
        };
        while let Some(object) = current {
            current = object.parent();
            objects.push(object);
        }
        objects
            .into_iter()
            .rev()
            .fold(ChunkAwareTransform::identity(), |parent, object| {
                if is_2d {
                    world_transform_2d(parent, &object)
                } else {
                    world_transform_3d(parent, &object)
                }
            })
    }

    let parent = hierarchy(object, is_2d, false);
    let world = if is_2d {
        world_transform_2d(parent, object)
    } else {
        world_transform_3d(parent, object)
    };
    let camera = hierarchy(camera, false, true);
    camera.linear.invert()?;
    Some((
        world.matrix_relative_to(camera.position),
        parent.linear,
        camera.linear,
    ))
}

fn viewport_pixels(width: u32, height: u32) -> Option<[u32; 4]> {
    (width > 0 && height > 0).then_some([0, 0, width, height])
}

fn egui_rect_to_viewport_pixels(
    rect: egui::Rect,
    pixels_per_point: f32,
    surface_width: u32,
    surface_height: u32,
) -> Option<[u32; 4]> {
    let coordinates = [rect.min.x, rect.min.y, rect.max.x, rect.max.y];
    if !pixels_per_point.is_finite()
        || pixels_per_point <= 0.0
        || coordinates.iter().any(|coordinate| !coordinate.is_finite())
    {
        return None;
    }

    let width = ((rect.max.x * pixels_per_point).ceil() - (rect.min.x * pixels_per_point).floor())
        .clamp(0.0, surface_width as f32) as u32;
    let height = ((rect.max.y * pixels_per_point).ceil() - (rect.min.y * pixels_per_point).floor())
        .clamp(0.0, surface_height as f32) as u32;
    viewport_pixels(width, height)
}

#[cfg(test)]
fn find_viewports(
    scene: &Scene,
    surface_width: u32,
    surface_height: u32,
) -> Result<Vec<ViewportFrame>> {
    let Some(bounds) = viewport_pixels(surface_width, surface_height) else {
        return Ok(Vec::new());
    };
    let displays = scene
        .descendants()
        .filter(|object| has_active_viewport(object))
        .filter_map(|object| viewport_display_target(&object))
        .map(|target| (target.identity(), bounds))
        .collect();
    find_viewports_in_rect(scene, &displays)
}

fn selected_scene_wide_viewport(scene: &Scene) -> Option<usize> {
    scene
        .descendants()
        .filter(|object| {
            has_active_viewport(object)
                && viewport_display_target(object).is_some()
                && object
                    .component_status::<ViewportScene>()
                    .is_some_and(|status| status.is_active())
        })
        .map(|object| object.identity())
        .last()
}

fn find_viewports_in_rect(
    scene: &Scene,
    viewport_bounds: &HashMap<usize, [u32; 4]>,
) -> Result<Vec<ViewportFrame>> {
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
            let camera_name = object.name();
            if let Some(mut camera) = object.get_component_mut::<Camera>() {
                if camera.is_active() {
                    if active_camera.is_some() {
                        camera.set_active(false);
                        log::warn!(
                            "Disabled camera '{}' because viewport '{}' already has an active camera",
                            camera_name,
                            viewport_name
                        );
                    } else {
                        let (camera_transform, projection) = match camera.mode() {
                            CameraMode::ThreeD => {
                                let aspect_ratio =
                                    pixel_viewport[2] as f32 / pixel_viewport[3] as f32;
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
                                let aspect_ratio =
                                    pixel_viewport[2] as f32 / pixel_viewport[3] as f32;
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
        scene: &Scene,
        object: &Object,
        parent_transform: ChunkAwareTransform,
        parent_transform_2d: ChunkAwareTransform,
        viewport_bounds: &HashMap<usize, [u32; 4]>,
        scene_wide_id: Option<usize>,
        viewports: &mut Vec<ViewportFrame>,
    ) -> Result<()> {
        let world_transform = world_transform_3d(parent_transform, object);
        let world_transform_2d = world_transform_2d(parent_transform_2d, object);
        if object
            .component_status::<Viewport>()
            .is_some_and(|status| status.is_active())
        {
            let scene_wide = object
                .component_status::<ViewportScene>()
                .is_some_and(|status| status.is_active());
            let is_selected =
                scene_wide_id.map_or(!scene_wide, |id| scene_wide && object.identity() == id);
            if let Some(target) = viewport_display_target(object)
                && let Some(&viewport_bounds) = viewport_bounds.get(&target.identity())
                && is_selected
                && viewport_bounds[2] > 0
                && viewport_bounds[3] > 0
            {
                let mut camera = None;
                find_camera(
                    object,
                    parent_transform,
                    parent_transform_2d,
                    true,
                    &object.name(),
                    viewport_bounds,
                    &mut camera,
                )?;
                if scene_wide && camera.is_none() {
                    for root in scene.objects() {
                        if root
                            .component_status::<ViewportScene>()
                            .is_some_and(|status| status.is_active())
                            && !has_active_viewport(&root)
                        {
                            continue;
                        }
                        find_camera(
                            &root,
                            ChunkAwareTransform::identity(),
                            ChunkAwareTransform::identity(),
                            true,
                            &object.name(),
                            viewport_bounds,
                            &mut camera,
                        )?;
                    }
                }
                if let Some(camera) = camera {
                    if viewports
                        .iter()
                        .any(|viewport| viewport.display_object_id == target.identity())
                    {
                        bail!(
                            "Multiple viewports target the same Egui viewport widget '{}'",
                            target.name()
                        );
                    }
                    viewports.push(ViewportFrame {
                        root: object.clone(),
                        display_object_id: target.identity(),
                        scene_wide,
                        parent_transform,
                        parent_transform_2d,
                        camera,
                        light_uniform: LightUniform::zeroed(),
                        environment_uniform: EnvironmentUniform::from_environment(None),
                        background: BackgroundUniform { color: [0.0; 4] },
                        draw_items: 0..0,
                        collider_draw_items: 0..0,
                        sprite_draws: 0..0,
                        transparent: object
                            .get_component::<Viewport>()
                            .is_some_and(|viewport| viewport.transparent()),
                    });
                }
            }
        }

        for child in object.children() {
            visit(
                scene,
                &child,
                world_transform,
                world_transform_2d,
                viewport_bounds,
                scene_wide_id,
                viewports,
            )?;
        }
        Ok(())
    }

    let scene_wide_id = selected_scene_wide_viewport(scene);
    let mut viewports = Vec::new();
    for object in scene.objects() {
        visit(
            scene,
            &object,
            ChunkAwareTransform::identity(),
            ChunkAwareTransform::identity(),
            viewport_bounds,
            scene_wide_id,
            &mut viewports,
        )?;
    }
    Ok(viewports)
}

fn viewport_scene_roots(
    scene: &Scene,
    viewport: &ViewportFrame,
) -> Vec<(Object, ChunkAwareTransform, ChunkAwareTransform)> {
    if viewport.scene_wide {
        scene
            .objects()
            .map(|root| {
                (
                    root,
                    ChunkAwareTransform::identity(),
                    ChunkAwareTransform::identity(),
                )
            })
            .collect()
    } else {
        vec![(
            viewport.root.clone(),
            viewport.parent_transform,
            viewport.parent_transform_2d,
        )]
    }
}

fn collect_sprite_draws(
    viewport: &ViewportFrame,
    scene: &Scene,
    white_texture: &Rc<Texture>,
    chunk_render_distance: u32,
) -> Result<Vec<PendingUiDraw>> {
    fn visit(
        object: &Object,
        parent_transform: ChunkAwareTransform,
        root: bool,
        skip_nested_viewports: bool,
        viewport: &ViewportFrame,
        white_texture: &Rc<Texture>,
        chunk_render_distance: u32,
        order: &mut usize,
        draws: &mut Vec<PendingUiDraw>,
    ) -> Result<()> {
        if skip_nested_viewports && !root && has_active_viewport(object) {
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
                push_ui_draw(vertices, texture, sprite.z_index(), order, draws);
            }
        }
        for child in object.children() {
            visit(
                &child,
                world_transform,
                false,
                skip_nested_viewports,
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
    for (root, _, parent_transform_2d) in viewport_scene_roots(scene, viewport) {
        visit(
            &root,
            parent_transform_2d,
            true,
            !viewport.scene_wide,
            viewport,
            white_texture,
            chunk_render_distance,
            &mut order,
            &mut draws,
        )?;
    }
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
        });
    }
    (vertices, calls)
}

fn push_ui_draw(
    vertices: Vec<UiVertex>,
    texture: Rc<Texture>,
    z_index: i32,
    order: &mut usize,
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
    });
    *order += 1;
}

#[cfg(test)]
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

#[cfg(test)]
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

fn has_active_viewport(object: &Object) -> bool {
    object
        .component_status::<Viewport>()
        .is_some_and(|status| status.is_active())
}

fn has_viewport_widget(object: &Object) -> bool {
    object
        .get_component::<EguiWidget>()
        .is_some_and(|widget| matches!(widget.kind(), EguiWidgetKind::Viewport { .. }))
}

fn viewport_display_target(object: &Object) -> Option<Object> {
    let target = object
        .get_component::<Viewport>()?
        .target()?
        .resolve(object)?;
    has_viewport_widget(&target).then_some(target)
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

#[cfg(test)]
fn collect_lights(
    root: &Object,
    parent_transform: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
) -> Result<LightUniform> {
    let roots = [(
        root.clone(),
        parent_transform,
        ChunkAwareTransform::identity(),
    )];
    collect_lights_for_roots(&roots, camera_position, true)
}

fn collect_lights_for_roots(
    roots: &[(Object, ChunkAwareTransform, ChunkAwareTransform)],
    camera_position: ChunkPosition3D,
    skip_nested_viewports: bool,
) -> Result<LightUniform> {
    fn visit(
        object: &Object,
        parent_transform: ChunkAwareTransform,
        camera_position: ChunkPosition3D,
        root: bool,
        skip_nested_viewports: bool,
        lights: &mut Vec<GpuLight>,
    ) {
        if skip_nested_viewports && !root && has_active_viewport(object) {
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
            visit(
                &child,
                world_transform,
                camera_position,
                false,
                skip_nested_viewports,
                lights,
            );
        }
    }

    let mut lights = Vec::new();
    for (root, parent_transform, _) in roots {
        visit(
            root,
            *parent_transform,
            camera_position,
            true,
            skip_nested_viewports,
            &mut lights,
        );
    }

    if lights.len() > MAX_LIGHTS_PER_SCENE {
        bail!(
            "Viewport render scope has {} active lights; the renderer supports at most {}",
            lights.len(),
            MAX_LIGHTS_PER_SCENE
        );
    }

    let mut uniform = LightUniform::zeroed();
    uniform.count[0] = lights.len() as u32;
    uniform.lights[..lights.len()].copy_from_slice(&lights);
    Ok(uniform)
}

#[cfg(test)]
fn collect_draw_items(
    object: &Object,
    parent_transform: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    frustum: Option<&Frustum>,
    resolve_primitive: &mut impl FnMut(PrimitiveShape) -> Result<Rc<Model>>,
    draw_items: &mut Vec<DrawItem>,
) -> Result<()> {
    collect_draw_items_with_scope(
        object,
        parent_transform,
        camera_position,
        chunk_render_distance,
        frustum,
        true,
        resolve_primitive,
        draw_items,
    )
}

fn collect_draw_items_with_scope(
    object: &Object,
    parent_transform: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    frustum: Option<&Frustum>,
    skip_nested_viewports: bool,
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
        skip_nested_viewports,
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
    skip_nested_viewports: bool,
    resolve_primitive: &mut impl FnMut(PrimitiveShape) -> Result<Rc<Model>>,
    draw_items: &mut Vec<DrawItem>,
) -> Result<()> {
    if skip_nested_viewports && !root && has_active_viewport(object) {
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
            skip_nested_viewports,
            resolve_primitive,
            draw_items,
        )?;
    }
    Ok(())
}

#[cfg(test)]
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
    collect_collider_draw_items_with_scope(
        object,
        parent_transform,
        parent_transform_2d,
        camera_position,
        chunk_render_distance,
        root,
        camera_mode,
        frustum,
        true,
        resolve_primitive,
        draw_items,
    )
}

fn collect_collider_draw_items_with_scope(
    object: &Object,
    parent_transform: ChunkAwareTransform,
    parent_transform_2d: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    root: bool,
    camera_mode: CameraMode,
    frustum: Option<&Frustum>,
    skip_nested_viewports: bool,
    resolve_primitive: &mut impl FnMut(PrimitiveShape) -> Result<Rc<Model>>,
    draw_items: &mut Vec<DrawItem>,
) -> Result<()> {
    if skip_nested_viewports && !root && has_active_viewport(object) {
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
        collect_collider_draw_items_with_scope(
            &child,
            world_transform,
            world_transform_2d,
            camera_position,
            chunk_render_distance,
            false,
            camera_mode,
            frustum,
            skip_nested_viewports,
            resolve_primitive,
            draw_items,
        )?;
    }
    Ok(())
}

fn is_editor_gizmo_viewport(object: &Object) -> bool {
    object
        .component_status::<EditorGizmoViewport>()
        .is_some_and(|status| status.is_active())
}

fn collect_scene_gizmos(
    object: &Object,
    parent_3d: ChunkAwareTransform,
    parent_2d: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    root: bool,
    skip_nested_viewports: bool,
    gizmos: &mut Vec<SceneGizmo>,
) {
    if is_editor_gizmo_viewport(object)
        || (skip_nested_viewports && !root && has_active_viewport(object))
    {
        return;
    }

    let world_3d = world_transform_3d(parent_3d, object);
    let world_2d = world_transform_2d(parent_2d, object);
    if object
        .component_status::<Camera>()
        .is_some_and(|status| status.is_active())
        && let Some(camera) = object.get_component::<Camera>()
    {
        let (world, kind, half_height) = match camera.mode() {
            CameraMode::TwoD => (
                world_2d,
                GizmoKind::OrthographicCamera,
                camera.orthographic_size() * 0.5,
            ),
            CameraMode::ThreeD => (
                world_3d,
                GizmoKind::PerspectiveCamera,
                (camera.fov_y_degrees().to_radians() * 0.5).tan(),
            ),
        };
        if world
            .position
            .is_within_chunk_render_distance(camera_position, chunk_render_distance)
        {
            gizmos.push(SceneGizmo {
                kind,
                transform: world.matrix_relative_to(camera_position)
                    * Matrix4::from_nonuniform_scale(
                        half_height * camera.aspect_ratio(),
                        half_height,
                        1.0,
                    ),
            });
        }
    }
    if object
        .component_status::<Light>()
        .is_some_and(|status| status.is_active())
        && let Some(light) = object.get_component::<Light>()
        && light.light_type() != LightType::Ambient
        && world_3d
            .position
            .is_within_chunk_render_distance(camera_position, chunk_render_distance)
    {
        gizmos.push(SceneGizmo {
            kind: GizmoKind::Light,
            transform: world_3d.matrix_relative_to(camera_position),
        });
    }
    for child in object.children() {
        collect_scene_gizmos(
            &child,
            world_3d,
            world_2d,
            camera_position,
            chunk_render_distance,
            false,
            skip_nested_viewports,
            gizmos,
        );
    }
}

fn create_gizmo_models(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> Result<GizmoModels> {
    fn line_model(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        positions: &[[f32; 3]],
        indices: &[u32],
    ) -> Result<Rc<Model>> {
        let mut model = resources::create_primitive_model(
            PrimitiveShape::new(PrimitiveKind::Cube, [1.0; 3]),
            device,
            queue,
            layout,
        )?;
        let vertices: Vec<ModelVertex> = positions
            .iter()
            .map(|&position| ModelVertex {
                position,
                ..ModelVertex::zeroed()
            })
            .collect();
        let mesh = &mut model.meshes[0];
        mesh.vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Gizmo vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        mesh.wireframe_index_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Gizmo line indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        mesh.num_wireframe_elements = indices.len() as u32;
        model.bounds = BoundingSphere::from_positions(positions.iter().copied().map(Vector3::from));
        Ok(Rc::new(model))
    }

    let push_neg_z_arrow = |positions: &mut Vec<[f32; 3]>,
                            indices: &mut Vec<u32>,
                            shaft_len: f32,
                            tip_len: f32,
                            head_radius: f32| {
        let base = positions.len() as u32;
        positions.extend_from_slice(&[
            [0.0, 0.0, 0.0],
            [0.0, 0.0, -(shaft_len + tip_len)],
            [head_radius, 0.0, -shaft_len],
            [-head_radius, 0.0, -shaft_len],
            [0.0, head_radius, -shaft_len],
            [0.0, -head_radius, -shaft_len],
        ]);
        indices.extend_from_slice(&[
            base,
            base + 1,
            base + 1,
            base + 2,
            base + 1,
            base + 3,
            base + 1,
            base + 4,
            base + 1,
            base + 5,
        ]);
    };

    // Perspective frustum + -Z position arrow.
    let mut persp_positions = vec![
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [0.0, 0.0, 0.0],
    ];
    let mut persp_indices = vec![0, 1, 1, 2, 2, 3, 3, 0, 4, 0, 4, 1, 4, 2, 4, 3];
    push_neg_z_arrow(&mut persp_positions, &mut persp_indices, 0.75, 0.18, 0.08);
    let perspective = line_model(device, queue, layout, &persp_positions, &persp_indices)?;

    // Orthographic frame + -Z position arrow.
    let mut ortho_positions = vec![
        [-1.0, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    let mut ortho_indices = vec![0, 1, 1, 2, 2, 3, 3, 0];
    push_neg_z_arrow(&mut ortho_positions, &mut ortho_indices, 0.75, 0.18, 0.08);
    let orthographic = line_model(device, queue, layout, &ortho_positions, &ortho_indices)?;

    // Light hub + -Z direction arrow.
    let mut light_positions = vec![
        [-0.3, 0.0, 0.0],
        [0.3, 0.0, 0.0],
        [0.0, -0.3, 0.0],
        [0.0, 0.3, 0.0],
        [0.0, 0.0, -0.3],
        [0.0, 0.0, 0.3],
    ];
    let mut light_indices = vec![0, 1, 2, 3, 4, 5];
    push_neg_z_arrow(&mut light_positions, &mut light_indices, 1.32, 0.28, 0.14);
    let light = line_model(device, queue, layout, &light_positions, &light_indices)?;

    Ok(GizmoModels {
        perspective,
        orthographic,
        light,
    })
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
        viewport_object.add_component(Viewport::for_target(&viewport_object));
        viewport_object.add_component(EguiWidget::viewport());

        let mut parent = viewport_object.create_object("Camera Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.override_position(Vector3::new(2.0, 0.0, 0.0));
        parent.add_component(parent_transform);

        let camera_object = parent.create_object("Camera");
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
        viewport.add_component(Viewport::for_target(&viewport));
        viewport.add_component(EguiWidget::viewport());
        let camera = viewport.create_object("2D Camera");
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
    fn viewport_requires_a_drawn_ui_target() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::new());
        let camera = viewport.create_object("Camera");
        camera.add_component(Transform3D::new());
        camera.add_component(Camera::new_3d(1.0));

        assert!(
            find_viewports_in_rect(&scene, &HashMap::new())
                .unwrap()
                .is_empty()
        );

        viewport.add_component(EguiWidget::viewport());
        let target = crate::core::scene::ObjectReference::from_object(&viewport);
        viewport
            .get_component_mut::<Viewport>()
            .unwrap()
            .set_target(Some(target));
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| scene.egui_ui(ui),
        );
        let rects = viewport_ui_frame(&context).rects;
        let bounds = rects
            .into_iter()
            .filter_map(|(id, rect)| {
                egui_rect_to_viewport_pixels(rect, 1.0, 800, 600).map(|rect| (id, rect))
            })
            .collect();
        let viewports = find_viewports_in_rect(&scene, &bounds).unwrap();
        assert_eq!(viewports.len(), 1);
        assert_eq!(viewports[0].camera.viewport_pixels, [0, 0, 800, 600]);
        output.textures_delta.clear();
    }

    #[test]
    fn viewport_uses_a_separate_widget_and_rejects_duplicate_targets() {
        let mut scene = Scene::new();
        let target = scene.create_object("Display");
        target.add_component(EguiWidget::viewport());
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&target));
        let camera = viewport.create_object("Camera");
        camera.add_component(Transform3D::new());
        camera.add_component(Camera::new_3d(1.0));
        let bounds = HashMap::from([(target.identity(), [10, 20, 300, 200])]);
        let viewports = find_viewports_in_rect(&scene, &bounds).unwrap();
        assert_eq!(viewports.len(), 1);
        assert_eq!(viewports[0].display_object_id, target.identity());
        assert_eq!(viewports[0].camera.viewport_pixels, [10, 20, 300, 200]);

        let mut second = scene.create_object("Second viewport");
        second.add_component(Viewport::for_target(&target));
        let camera = second.create_object("Camera");
        camera.add_component(Transform3D::new());
        camera.add_component(Camera::new_3d(1.0));
        assert!(find_viewports_in_rect(&scene, &bounds).is_err());

        scene.destroy_object(&target);
        assert!(find_viewports_in_rect(&scene, &bounds).unwrap().is_empty());
    }

    #[test]
    fn viewport_without_a_camera_and_scene_without_a_viewport_are_safe() {
        let mut scene = Scene::new();
        scene
            .create_object("Viewport")
            .add_component(Viewport::new());
        assert!(find_viewports(&scene, 800, 600).unwrap().is_empty());

        let scene = Scene::new();
        assert!(find_viewports(&scene, 800, 600).unwrap().is_empty());
    }

    #[test]
    fn renderer_supports_multiple_viewport_targets() {
        let mut scene = Scene::new();
        let mut bounds = HashMap::new();
        for (index, name) in ["Viewport One", "Viewport Two"].into_iter().enumerate() {
            let mut viewport = scene.create_object(name);
            viewport.add_component(Viewport::for_target(&viewport));
            viewport.add_component(EguiWidget::viewport());
            let camera = viewport.create_object("Camera");
            camera.add_component(Transform3D::new());
            camera.add_component(Camera::new_3d(1.0));
            bounds.insert(viewport.identity(), [0, 0, 400 + index as u32 * 100, 300]);
        }

        let viewports = find_viewports_in_rect(&scene, &bounds).unwrap();
        assert_eq!(viewports.len(), 2);
        assert_eq!(viewports[0].camera.viewport_pixels, [0, 0, 400, 300]);
        assert_eq!(viewports[1].camera.viewport_pixels, [0, 0, 500, 300]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a working X11 display and GPU"]
    #[allow(deprecated)]
    fn viewport_texture_renders_through_egui_on_gpu() {
        use winit::{
            dpi::PhysicalSize, event_loop::EventLoop, platform::x11::EventLoopBuilderExtX11,
            window::Window,
        };

        let event_loop = EventLoop::builder()
            .with_x11()
            .with_any_thread(true)
            .build()
            .unwrap();
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_visible(false)
                        .with_inner_size(PhysicalSize::new(320, 240)),
                )
                .unwrap(),
        );
        let mut renderer = pollster::block_on(Renderer::new(window)).unwrap();
        let mut scene = Scene::new();
        let target = scene.create_object("Display");
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&target));
        viewport.add_component(ViewportScene);
        viewport.add_component(EditorGizmoViewport);
        let mut widget = EguiWidget::viewport();
        *widget.kind_mut() = EguiWidgetKind::Viewport {
            width: 120.0,
            height: 80.0,
        };
        target.add_component(widget);
        let mut environment = WorldEnvironment::new();
        environment.set_background_color(Vector3::new(0.25, 0.0, 0.0));
        viewport.add_component(environment);
        let camera = viewport.create_object("Camera");
        let mut editor_transform = Transform3D::new();
        editor_transform.override_position(Vector3::new(0.0, 0.0, 3.0));
        camera.add_component(editor_transform);
        camera.add_component(Camera::new_3d(1.0));
        viewport
            .create_object("HUD")
            .add_component(EguiWidget::label("Viewport HUD"));
        let scene_camera = scene.create_object("Scene camera");
        let mut transform = Transform3D::new();
        transform.override_position(Vector3::new(-0.5, -0.5, 0.0));
        scene_camera.add_component(transform);
        let mut scene_camera_component = Camera::new_3d(1.0);
        scene_camera_component.set_active(false);
        scene_camera.add_component(scene_camera_component);
        let light = scene.create_object("Light");
        let mut transform = Transform3D::new();
        transform.override_position(Vector3::new(0.5, 0.5, 0.0));
        light.add_component(transform);
        light.add_component(Light::point(Vector3::new(1.0, 1.0, 1.0), 1.0, 5.0));
        let collider_2d = scene.create_object("2D collider");
        let mut transform = Transform2D::new();
        transform.override_position(cgmath::Vector2::new(-1.0, 0.0));
        collider_2d.add_component(transform);
        collider_2d.add_component(Collider2D::cuboid([0.3, 0.3]));
        let collider_3d = scene.create_object("3D collider");
        let mut transform = Transform3D::new();
        transform.override_position(Vector3::new(1.0, 0.0, 0.0));
        collider_3d.add_component(transform);
        collider_3d.add_component(Collider3D::cuboid([0.3, 0.3, 0.3]));
        let context = egui::Context::default();

        for (mode, width, gizmos, colliders, editor_viewport) in [
            (AntiAliasing::None, 120.0, false, false, true),
            (AntiAliasing::None, 120.0, true, false, true),
            (AntiAliasing::None, 120.0, false, true, true),
            (AntiAliasing::Msaa4x, 130.0, true, true, true),
            (AntiAliasing::Fxaa, 160.0, true, true, true),
            (AntiAliasing::Taa, 140.0, true, true, true),
            (AntiAliasing::None, 120.0, true, false, false),
        ] {
            if !renderer.supports_anti_aliasing(mode) {
                continue;
            }
            renderer.set_gizmos_enabled(gizmos);
            renderer.set_collider_view_enabled(colliders);
            if !editor_viewport {
                viewport.remove_component::<EditorGizmoViewport>();
            }
            *target.get_component_mut::<EguiWidget>().unwrap().kind_mut() =
                EguiWidgetKind::Viewport {
                    width,
                    height: 80.0,
                };
            renderer.set_anti_aliasing(mode).unwrap();
            renderer.prepare_viewport_ui(&scene, &context);
            let texture_id = renderer.viewport_texture_ids[&target.identity()];
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 240.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let mut display = ui.new_child(egui::UiBuilder::new().max_rect(
                        egui::Rect::from_min_size(egui::pos2(30.0, 40.0), egui::vec2(200.0, 150.0)),
                    ));
                    scene.egui_ui(&mut display);
                },
            );
            assert!(output.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture_id)
            }));
            assert!(output.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == "Viewport HUD")
            }));
            let paint_jobs = context.tessellate(output.shapes.clone(), output.pixels_per_point);
            renderer.render_with_egui(&scene, &context, output).unwrap();
            assert_eq!(renderer.viewport_targets.len(), 1);
            if mode != AntiAliasing::Taa {
                assert_eq!(
                    (
                        renderer.viewport_targets[0].width,
                        renderer.viewport_targets[0].height
                    ),
                    (width as u32, 80)
                );
            }
            let extent = wgpu::Extent3d {
                width: 320,
                height: 240,
                depth_or_array_layers: 1,
            };
            let screenshot = renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Viewport test output"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: renderer.surface_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Viewport test readback"),
                size: 320 * 240 * 4,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder =
                renderer
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("Viewport test encoder"),
                    });
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [320, 240],
                pixels_per_point: 1.0,
            };
            let commands = renderer.egui_renderer.update_buffers(
                &renderer.device,
                &renderer.queue,
                &mut encoder,
                &paint_jobs,
                &screen,
            );
            {
                let view = screenshot.create_view(&wgpu::TextureViewDescriptor::default());
                let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Viewport test egui pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                });
                renderer
                    .egui_renderer
                    .render(&mut pass.forget_lifetime(), &paint_jobs, &screen);
            }
            encoder.copy_texture_to_buffer(
                screenshot.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(320 * 4),
                        rows_per_image: Some(240),
                    },
                },
                extent,
            );
            renderer
                .queue
                .submit(commands.into_iter().chain([encoder.finish()]));
            let (send, receive) = std::sync::mpsc::channel();
            buffer.map_async(wgpu::MapMode::Read, .., move |result| {
                send.send(result).unwrap()
            });
            renderer
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            receive.recv().unwrap().unwrap();
            let pixels = buffer.get_mapped_range(..).unwrap();
            let (red, blue) = match renderer.surface_format {
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => (2, 0),
                _ => (0, 2),
            };
            let has_camera = pixels.chunks_exact(4).any(|pixel| {
                pixel[blue] > 150
                    && pixel[1] > 150
                    && u16::from(pixel[blue]) > u16::from(pixel[red]) + 30
            });
            let has_light = pixels.chunks_exact(4).any(|pixel| {
                pixel[red] > 200
                    && pixel[1] > 200
                    && u16::from(pixel[blue]) + 30 < u16::from(pixel[1])
            });
            let has_collider = |start_x: usize, end_x: usize| {
                (45..115).any(|y| {
                    (start_x..end_x).any(|x| {
                        let pixel = &pixels[(y * 320 + x) * 4..][..4];
                        pixel[red] > 220 && (80..180).contains(&pixel[1]) && pixel[blue] < 100
                    })
                })
            };
            let middle = 30 + width as usize / 2;
            let expected_gizmos = gizmos && editor_viewport;
            assert_eq!(has_camera, expected_gizmos, "{mode:?}: camera gizmo");
            assert_eq!(has_light, expected_gizmos, "{mode:?}: light gizmo");
            assert_eq!(
                has_collider(30, middle),
                colliders && editor_viewport,
                "{mode:?}: 2D collider"
            );
            assert_eq!(
                has_collider(middle, 30 + width as usize),
                colliders,
                "{mode:?}: 3D collider"
            );
            let inside = (110 * 320 + 35) * 4;
            let outside = (5 * 320 + 5) * 4;
            let expected_red: u8 = if renderer.surface_format.is_srgb() {
                137
            } else {
                64
            };
            assert!(
                pixels[inside + red].abs_diff(expected_red) <= 5 && pixels[inside + blue] < 30,
                "{mode:?}: viewport pixel {:?}",
                &pixels[inside..inside + 4]
            );
            assert!(
                pixels[outside + blue] > 100 && pixels[outside + red] < 30,
                "{mode:?}: outside pixel {:?}",
                &pixels[outside..outside + 4]
            );
            drop(pixels);
            buffer.unmap();
        }
    }

    #[test]
    fn egui_viewport_rect_converts_size_and_preserves_partially_clipped_views() {
        let rect = egui::Rect::from_min_max(egui::pos2(10.25, 20.5), egui::pos2(80.1, 40.1));
        let clipped = egui::Rect::from_min_max(egui::pos2(-10.25, 20.5), egui::pos2(80.1, 90.1));

        assert_eq!(
            egui_rect_to_viewport_pixels(rect, 1.5, 200, 120),
            Some([0, 0, 106, 31])
        );
        assert_eq!(
            egui_rect_to_viewport_pixels(clipped, 1.5, 100, 60),
            Some([0, 0, 100, 60])
        );
    }

    #[test]
    fn egui_viewport_rect_rejects_empty_bounds() {
        let rect = egui::Rect::from_min_max(egui::pos2(20.0, 10.0), egui::pos2(10.0, 5.0));

        assert_eq!(egui_rect_to_viewport_pixels(rect, 1.0, 100, 100), None);
    }

    #[test]
    fn viewport_composite_rectangles_convert_pixels_to_clip_space() {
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
    fn active_camera_selects_the_view_and_viewport_fills_the_window() {
        let mut scene = Scene::new();
        let mut left = scene.create_object("Left Viewport");
        left.add_component(Viewport::for_target(&left));
        left.add_component(EguiWidget::viewport());

        let first = left.create_object("Inactive Camera");
        first.add_component(Transform3D::new());
        let mut first_camera = Camera::new_3d(1.0);
        first_camera.set_active(false);
        first.add_component(first_camera);

        let mut camera_parent = left.create_object("Camera Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.override_position(Vector3::new(5.0, 0.0, 0.0));
        camera_parent.add_component(parent_transform);
        let active_camera_object = camera_parent.create_object("Active Camera");
        active_camera_object.add_component(Transform3D::new());
        active_camera_object.add_component(Camera::new_3d(1.0));

        let viewports = find_viewports(&scene, 800, 600).unwrap();
        assert_eq!(viewports.len(), 1);
        assert_eq!(
            viewports[0]
                .camera
                .position
                .relative_to(ChunkPosition3D::origin(0.0)),
            Vector3::new(5.0, 0.0, 0.0)
        );
        assert_eq!(viewports[0].camera.viewport_pixels, [0, 0, 800, 600]);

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
    fn camera_inherits_interpolated_rigid_body_position() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        viewport.add_component(EguiWidget::viewport());
        let mut player = viewport.create_object("Player");
        player.add_component(Transform3D::new());
        let mut body = crate::core::physics::RigidBody3D::new();
        body.set_linear_velocity([2.0, 0.0, 0.0]);
        player.add_component(body);
        let camera = player.create_object("Camera");
        camera.add_component(Transform3D::new());
        camera.add_component(Camera::new_3d(1.0));

        let mut physics = crate::core::physics::PhysicsWorld3D::new();
        physics.set_gravity([0.0, 0.0, 0.0]);
        physics.step(&scene, std::time::Duration::from_millis(100));
        physics.apply_render_interpolation(0.5);
        let viewports = find_viewports(&scene, 800, 600).unwrap();
        let position = viewports[0]
            .camera
            .position
            .relative_to(ChunkPosition3D::origin(0.0));
        assert!((position.x - 0.1).abs() < 0.001);
        assert!((player.get_component::<Transform3D>().unwrap().position().x - 0.2).abs() < 0.001);
        physics.clear_render_interpolation();
    }

    #[test]
    fn viewport_disables_later_active_cameras() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        viewport.add_component(EguiWidget::viewport());
        let first = viewport.create_object("First camera");
        first.add_component(Transform3D::new());
        first.add_component(Camera::new_3d(1.0));
        let second = viewport.create_object("Second camera");
        second.add_component(Transform3D::new());
        second.add_component(Camera::new_3d(1.0));

        assert_eq!(find_viewports(&scene, 800, 600).unwrap().len(), 1);
        assert!(first.get_component::<Camera>().unwrap().is_active());
        assert!(!second.get_component::<Camera>().unwrap().is_active());
    }

    #[test]
    fn scene_wide_viewport_disables_cameras_in_later_roots() {
        let mut scene = Scene::new();
        let viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        viewport.add_component(EguiWidget::viewport());
        viewport.add_component(ViewportScene);
        let first = scene.create_object("First camera");
        first.add_component(Transform3D::new());
        first.add_component(Camera::new_3d(1.0));
        let second = scene.create_object("Second camera");
        second.add_component(Transform3D::new());
        second.add_component(Camera::new_3d(1.0));

        assert_eq!(find_viewports(&scene, 800, 600).unwrap().len(), 1);
        assert!(first.get_component::<Camera>().unwrap().is_active());
        assert!(!second.get_component::<Camera>().unwrap().is_active());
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
        let world_object = viewport.create_object("World Object");
        world_object.add_component(Transform3D::new());
        world_object.add_component(Mesh3D::new(Rc::clone(&model)));

        let nested_viewport = viewport.create_object("Nested Viewport");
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
    fn scene_wide_editor_viewport_draws_sibling_meshes_and_overrides_game_viewports() {
        let mut scene = Scene::new();

        let mut game_scene_root = scene.create_object("Game Scene Root");
        let mut game_viewport = game_scene_root.create_object("Game Viewport");
        game_viewport.add_component(Viewport::new());
        let game_camera = game_viewport.create_object("Game Camera");
        game_camera.add_component(Transform3D::new());
        game_camera.add_component(Camera::new_3d(1.0));

        let model = Rc::new(Model {
            meshes: Vec::new(),
            materials: Vec::new(),
            bounds: BoundingSphere::default(),
        });
        let game_object = scene.create_object("Game Mesh");
        game_object.add_component(Transform3D::new());
        game_object.add_component(Mesh3D::new(Rc::clone(&model)));
        let nested_game_mesh = game_viewport.create_object("Nested Game Mesh");
        nested_game_mesh.add_component(Transform3D::new());
        nested_game_mesh.add_component(Mesh3D::new(Rc::clone(&model)));

        let mut editor_viewport = scene.create_object("Editor Viewport");
        editor_viewport.add_component(Viewport::for_target(&editor_viewport));
        editor_viewport.add_component(ViewportScene);
        editor_viewport.add_component(EguiWidget::viewport());
        let editor_camera = editor_viewport.create_object("Editor Camera");
        editor_camera.add_component(Transform3D::new());
        editor_camera.add_component(Camera::new_3d(1.0));

        let viewports = find_viewports(&scene, 800, 600).unwrap();
        assert_eq!(viewports.len(), 1);
        assert!(viewports[0].scene_wide);
        assert_eq!(viewports[0].root.identity(), editor_viewport.identity());

        let roots = viewport_scene_roots(&scene, &viewports[0]);
        assert!(
            roots
                .iter()
                .any(|(root, _, _)| root.is_same_object(&game_scene_root))
        );
        assert!(
            roots
                .iter()
                .any(|(root, _, _)| root.is_same_object(&game_object))
        );

        let mut draw_items = Vec::new();
        let mut resolve_primitive = |_| -> Result<Rc<Model>> { unreachable!() };
        for (root, parent_transform, _) in &roots {
            collect_draw_items_with_scope(
                root,
                *parent_transform,
                viewports[0].camera.position,
                0,
                None,
                false,
                &mut resolve_primitive,
                &mut draw_items,
            )
            .unwrap();
        }
        assert_eq!(draw_items.len(), 2);
    }

    #[test]
    fn scene_wide_viewport_can_find_a_sibling_camera() {
        let mut scene = Scene::new();
        let viewport = scene.create_object("Game Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        viewport.add_component(ViewportScene);
        viewport.add_component(EguiWidget::viewport());

        let camera = scene.create_object("Game Camera");
        let mut camera_transform = Transform3D::new();
        camera_transform.override_position(Vector3::new(0.0, 0.0, 3.0));
        camera.add_component(camera_transform);
        camera.add_component(Camera::new_3d(1.0));

        let viewports = find_viewports(&scene, 800, 600).unwrap();
        assert_eq!(viewports.len(), 1);
        assert_eq!(
            viewports[0]
                .camera
                .position
                .relative_to(ChunkPosition3D::origin(0.0)),
            Vector3::new(0.0, 0.0, 3.0)
        );
    }

    #[test]
    fn later_scene_wide_viewport_takes_precedence() {
        let mut scene = Scene::new();
        let mut game_viewport = scene.create_object("Game Viewport");
        game_viewport.add_component(Viewport::for_target(&game_viewport));
        game_viewport.add_component(ViewportScene);
        game_viewport.add_component(EguiWidget::viewport());
        let game_camera = game_viewport.create_object("Game Camera");
        game_camera.add_component(Transform3D::new());
        game_camera.add_component(Camera::new_3d(1.0));

        let mut editor_viewport = scene.create_object("Editor Viewport");
        editor_viewport.add_component(Viewport::for_target(&editor_viewport));
        editor_viewport.add_component(ViewportScene);
        editor_viewport.add_component(EguiWidget::viewport());
        let editor_camera = editor_viewport.create_object("Editor Camera");
        editor_camera.add_component(Transform3D::new());
        editor_camera.add_component(Camera::new_3d(1.0));

        let viewports = find_viewports(&scene, 800, 600).unwrap();
        assert_eq!(viewports.len(), 1);
        assert_eq!(viewports[0].root.identity(), editor_viewport.identity());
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
        let first = viewport.create_object("Environment One");
        first.add_component(WorldEnvironment::new());
        let second = viewport.create_object("Environment Two");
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

        let child = parent.create_object("Child");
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
    fn editor_gizmo_transform_keeps_large_chunks_camera_relative() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.set_chunk_size(100.0);
        parent_transform.override_chunk(Vector3::new(1_000_000_000_000, 0, 0));
        parent_transform.override_position(Vector3::new(1.0, 0.0, 0.0));
        parent.add_component(parent_transform);
        let child = parent.create_object("Child");
        let mut child_transform = Transform3D::new();
        child_transform.set_chunk_size(100.0);
        child_transform.override_position(Vector3::new(3.0, 0.0, 0.0));
        child.add_component(child_transform);
        let camera = scene.create_object("Camera");
        let mut camera_transform = Transform3D::new();
        camera_transform.set_chunk_size(100.0);
        camera_transform.override_chunk(Vector3::new(1_000_000_000_000, 0, 0));
        camera.add_component(camera_transform);
        let (world, _, _) = editor_gizmo_transforms(&child, &camera, false).unwrap();
        assert!((world.w.x - 4.0).abs() < 0.001);
    }

    #[test]
    fn editor_gizmos_follow_hierarchy_and_exclude_the_editor_camera() {
        let mut scene = Scene::new();
        let mut editor = scene.create_object("Editor viewport");
        editor.add_component(Viewport::new());
        editor.add_component(EditorGizmoViewport);
        let editor_camera = editor.create_object("Editor camera");
        editor_camera.add_component(Transform3D::new());
        editor_camera.add_component(Camera::new_3d(1.0));

        let mut parent = scene.create_object("Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.set_chunk_size(100.0);
        parent_transform.override_chunk(Vector3::new(1_000_000_000, 0, 0));
        parent_transform.override_position(Vector3::new(2.0, 0.0, 0.0));
        parent.add_component(parent_transform);
        let camera = parent.create_object("Camera");
        let mut transform = Transform3D::new();
        transform.override_position(Vector3::new(3.0, 0.0, 0.0));
        camera.add_component(transform);
        let mut camera_component = Camera::new_3d(2.0);
        camera_component.set_active(false);
        camera.add_component(camera_component);
        let light = parent.create_object("Light");
        light.add_component(Transform3D::new());
        light.add_component(Light::point(Vector3::new(1.0, 1.0, 1.0), 1.0, 10.0));
        let ambient = parent.create_object("Ambient");
        ambient.add_component(Light::ambient(Vector3::new(1.0, 1.0, 1.0), 1.0));
        let camera_2d = scene.create_object("2D camera");
        camera_2d.add_component(Transform2D::new());
        camera_2d.add_component(Camera::new_2d(2.0));

        let mut origin_transform = Transform3D::new();
        origin_transform.set_chunk_size(100.0);
        origin_transform.override_chunk(Vector3::new(1_000_000_000, 0, 0));
        let origin = ChunkPosition3D::from_3d(&origin_transform);
        let mut gizmos = Vec::new();
        for root in scene.objects() {
            collect_scene_gizmos(
                &root,
                ChunkAwareTransform::identity(),
                ChunkAwareTransform::identity(),
                origin,
                1,
                true,
                false,
                &mut gizmos,
            );
        }

        assert!(is_editor_gizmo_viewport(&editor));
        assert!(!is_editor_gizmo_viewport(&parent));
        let camera_gizmo = gizmos
            .iter()
            .find(|gizmo| gizmo.kind == GizmoKind::PerspectiveCamera)
            .unwrap();
        assert_eq!(camera_gizmo.transform.w.x, 5.0);
        assert_eq!(
            gizmos
                .iter()
                .filter(|gizmo| gizmo.kind == GizmoKind::PerspectiveCamera)
                .count(),
            1
        );
        assert_eq!(
            gizmos
                .iter()
                .filter(|gizmo| gizmo.kind == GizmoKind::Light)
                .count(),
            1
        );
        assert!(
            gizmos
                .iter()
                .any(|gizmo| gizmo.kind == GizmoKind::OrthographicCamera)
        );
    }

    #[test]
    fn scene_gizmos_respect_nested_viewport_scope() {
        let mut scene = Scene::new();
        let mut root = scene.create_object("Root");
        let mut nested = root.create_object("Nested viewport");
        nested.add_component(Viewport::new());
        let light = nested.create_object("Light");
        light.add_component(Transform3D::new());
        light.add_component(Light::point(Vector3::new(1.0, 1.0, 1.0), 1.0, 10.0));
        let mut gizmos = Vec::new();
        for skip_nested in [true, false] {
            gizmos.clear();
            collect_scene_gizmos(
                &root,
                ChunkAwareTransform::identity(),
                ChunkAwareTransform::identity(),
                ChunkPosition3D::origin(0.0),
                0,
                true,
                skip_nested,
                &mut gizmos,
            );
            assert_eq!(gizmos.len(), usize::from(!skip_nested));
        }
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

        let ambient = viewport.create_object("Ambient");
        ambient.add_component(Light::ambient(Vector3::new(1.0, 1.0, 1.0), 0.2));

        let directional = viewport.create_object("Directional");
        directional.add_component(Transform3D::new());
        directional.add_component(Light::directional(Vector3::new(1.0, 0.9, 0.8), 0.5));

        let point = viewport.create_object("Point");
        let mut point_transform = Transform3D::new();
        point_transform.override_position(Vector3::new(2.0, 3.0, 4.0));
        point.add_component(point_transform);
        point.add_component(Light::point(Vector3::new(1.0, 0.0, 0.0), 2.0, 10.0));

        let spot = viewport.create_object("Spot");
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
                .create_object("Ambient")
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
