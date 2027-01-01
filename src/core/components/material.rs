// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Shader program used to render a [`Material`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialShader {
    StandardPbr,
    /// Standard PBR surface with an expanded silhouette hull.
    ///
    /// Set `outline_color` for the outline tint and the `outline_scale` shader
    /// parameter for its expansion (default `1.06`); the surface keeps its
    /// independent `base_color`.
    Outline,
    /// WGSL asset path, loaded by the engine when the material is prepared.
    /// Sources can also be supplied programmatically through
    /// `Renderer::register_shader_source`.
    ///
    /// Custom shaders define their own `vs_main` and `fs_main` using the engine
    /// mesh inputs and bind-group layouts. Scalar parameters are packed by
    /// sorted key in a read-only `array<vec4<f32>>` at group 0, binding 7;
    /// scalar index `i` is read from `[i / 4][i % 4]`. Use
    /// [`Material::shader_param_index`] for an index, and
    /// `material_params[index / 4u][index % 4u]` in WGSL.
    Custom(String),
}

impl Default for MaterialShader {
    fn default() -> Self {
        Self::StandardPbr
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CullMode {
    #[default]
    Back,
    Front,
    Disabled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Opaque,
    Alpha,
    Additive,
    Multiply,
}

/// Serializable surface and shader settings for a mesh material slot.
///
/// The `StandardPbr` shader uses the PBR fields. The metallic-roughness texture
/// follows glTF channels: roughness in green and metallic in blue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    name: String,
    shader: MaterialShader,
    shader_params: BTreeMap<String, f32>,
    base_color: [f32; 4],
    outline_color: [f32; 4],
    base_color_texture: Option<String>,
    normal_texture: Option<String>,
    metallic_roughness_texture: Option<String>,
    metallic: f32,
    roughness: f32,
    cull_mode: CullMode,
    blend_mode: BlendMode,
    depth_test_enabled: bool,
    depth_write_enabled: bool,
    wireframe: bool,
}

impl Material {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    pub fn shader(&self) -> &MaterialShader {
        &self.shader
    }

    pub fn set_shader(&mut self, shader: MaterialShader) {
        self.shader = shader;
    }

    pub fn shader_param(&self, key: &str) -> Option<f32> {
        self.shader_params
            .get(key)
            .copied()
            .filter(|value| value.is_finite())
    }

    pub fn set_shader_param(&mut self, key: impl Into<String>, value: f32) {
        let key = key.into();
        if value.is_finite() {
            self.shader_params.insert(key, value);
        } else {
            self.shader_params.remove(&key);
        }
    }

    pub fn clear_shader_param(&mut self, key: &str) -> Option<f32> {
        self.shader_params.remove(key)
    }

    pub fn shader_params(&self) -> &BTreeMap<String, f32> {
        &self.shader_params
    }

    /// Returns this parameter's packed scalar index for custom WGSL materials.
    ///
    /// Indices follow the sorted order of keys in [`Self::shader_params`].
    pub fn shader_param_index(&self, key: &str) -> Option<u32> {
        self.shader_params
            .keys()
            .position(|param_key| param_key == key)
            .and_then(|index| u32::try_from(index).ok())
    }

    pub fn base_color(&self) -> [f32; 4] {
        self.base_color
            .map(|value| finite_clamp(value, 0.0, 1.0, 1.0))
    }

    pub fn set_base_color(&mut self, color: [f32; 4]) {
        self.base_color = color.map(|value| finite_clamp(value, 0.0, 1.0, 1.0));
    }

    pub fn outline_color(&self) -> [f32; 4] {
        self.outline_color
            .map(|value| finite_clamp(value, 0.0, 1.0, 1.0))
    }

    pub fn set_outline_color(&mut self, color: [f32; 4]) {
        self.outline_color = color.map(|value| finite_clamp(value, 0.0, 1.0, 1.0));
    }

    pub fn cull_mode(&self) -> CullMode {
        self.cull_mode
    }

    pub fn set_cull_mode(&mut self, mode: CullMode) {
        self.cull_mode = mode;
    }

    pub fn blend_mode(&self) -> BlendMode {
        self.blend_mode
    }

    pub fn set_blend_mode(&mut self, mode: BlendMode) {
        self.blend_mode = mode;
    }

    pub fn depth_test_enabled(&self) -> bool {
        self.depth_test_enabled
    }

    pub fn set_depth_test_enabled(&mut self, enabled: bool) {
        self.depth_test_enabled = enabled;
    }

    pub fn depth_write_enabled(&self) -> bool {
        self.depth_write_enabled
    }

    pub fn set_depth_write_enabled(&mut self, enabled: bool) {
        self.depth_write_enabled = enabled;
    }

    pub fn wireframe(&self) -> bool {
        self.wireframe
    }

    pub fn set_wireframe(&mut self, enabled: bool) {
        self.wireframe = enabled;
    }

    pub fn base_color_texture(&self) -> Option<&str> {
        self.base_color_texture.as_deref()
    }

    pub fn set_base_color_texture(&mut self, path: impl Into<String>) {
        self.base_color_texture = Some(path.into());
    }

    pub fn clear_base_color_texture(&mut self) {
        self.base_color_texture = None;
    }

    pub fn normal_texture(&self) -> Option<&str> {
        self.normal_texture.as_deref()
    }

    pub fn set_normal_texture(&mut self, path: impl Into<String>) {
        self.normal_texture = Some(path.into());
    }

    pub fn clear_normal_texture(&mut self) {
        self.normal_texture = None;
    }

    pub fn metallic_roughness_texture(&self) -> Option<&str> {
        self.metallic_roughness_texture.as_deref()
    }

    pub fn set_metallic_roughness_texture(&mut self, path: impl Into<String>) {
        self.metallic_roughness_texture = Some(path.into());
    }

    pub fn clear_metallic_roughness_texture(&mut self) {
        self.metallic_roughness_texture = None;
    }

    pub fn metallic(&self) -> f32 {
        finite_clamp(self.metallic, 0.0, 1.0, 0.0)
    }

    pub fn set_metallic(&mut self, metallic: f32) {
        self.metallic = finite_clamp(metallic, 0.0, 1.0, 0.0);
    }

    pub fn roughness(&self) -> f32 {
        finite_clamp(self.roughness, 0.04, 1.0, 0.5)
    }

    pub fn set_roughness(&mut self, roughness: f32) {
        self.roughness = finite_clamp(roughness, 0.04, 1.0, 0.5);
    }
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: "Default Material".to_owned(),
            shader: MaterialShader::StandardPbr,
            shader_params: BTreeMap::new(),
            base_color: [1.0; 4],
            outline_color: [1.0, 0.56, 0.12, 1.0],
            base_color_texture: None,
            normal_texture: None,
            metallic_roughness_texture: None,
            metallic: 0.0,
            roughness: 0.5,
            cull_mode: CullMode::Back,
            blend_mode: BlendMode::Opaque,
            depth_test_enabled: true,
            depth_write_enabled: true,
            wireframe: false,
        }
    }
}

fn finite_clamp(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_param_indices_follow_sorted_key_order() {
        let mut material = Material::new("Custom");
        material.set_shader_param("roughness", 0.5);
        material.set_shader_param("amount", 0.25);

        assert_eq!(material.shader_param_index("amount"), Some(0));
        assert_eq!(material.shader_param_index("roughness"), Some(1));
        assert_eq!(material.shader_param_index("missing"), None);
    }

    #[test]
    fn outline_color_and_render_state_have_independent_defaults() {
        let material = Material::default();

        assert_eq!(material.base_color(), [1.0; 4]);
        assert_eq!(material.outline_color(), [1.0, 0.56, 0.12, 1.0]);
        assert_eq!(material.cull_mode(), CullMode::Back);
        assert_eq!(material.blend_mode(), BlendMode::Opaque);
        assert!(material.depth_test_enabled());
        assert!(material.depth_write_enabled());
        assert!(!material.wireframe());
    }

    #[test]
    fn material_render_options_round_trip_through_ron() {
        let mut material = Material::new("Custom Surface");
        material.set_cull_mode(CullMode::Front);
        material.set_blend_mode(BlendMode::Alpha);
        material.set_depth_test_enabled(false);
        material.set_depth_write_enabled(false);
        material.set_wireframe(true);
        material.set_outline_color([0.1, 0.2, 0.3, 0.4]);

        let serialized = ron::ser::to_string(&material).unwrap();
        let deserialized: Material = ron::de::from_str(&serialized).unwrap();

        assert_eq!(deserialized, material);
    }
}
