// SPDX-License-Identifier: MPL-2.0
struct Camera {
    view_pos: vec4<f32>,
    view_proj: mat4x4<f32>,
}
@group(1) @binding(0)
var<uniform> camera: Camera;

struct Light {
    position: vec4<f32>,
    direction: vec4<f32>,
    color_intensity: vec4<f32>,
    params: vec4<f32>,
}

struct SceneLights {
    count: vec4<u32>,
    lights: array<Light, 16>,
}
@group(2) @binding(0)
var<uniform> scene_lights: SceneLights;

struct WorldEnvironment {
    ambient: vec4<f32>,
    fog_color: vec4<f32>,
    fog_parameters: vec4<f32>,
    tone_parameters: vec4<f32>,
    color_adjustments: vec4<f32>,
}
@group(3) @binding(0)
var<uniform> environment: WorldEnvironment;

struct MaterialData {
    base_color: vec4<f32>,
    surface: vec4<f32>,
    outline_color: vec4<f32>,
}

@group(0) @binding(0) var t_base_color: texture_2d<f32>;
@group(0) @binding(1) var s_base_color: sampler;
@group(0) @binding(2) var t_normal: texture_2d<f32>;
@group(0) @binding(3) var s_normal: sampler;
@group(0) @binding(4) var<uniform> material: MaterialData;
@group(0) @binding(5) var t_metallic_roughness: texture_2d<f32>;
@group(0) @binding(6) var s_metallic_roughness: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) tex_coords: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) tangent: vec3<f32>,
    @location(4) bitangent: vec3<f32>,
};

struct InstanceInput {
    @location(5) model_matrix_0: vec4<f32>,
    @location(6) model_matrix_1: vec4<f32>,
    @location(7) model_matrix_2: vec4<f32>,
    @location(8) model_matrix_3: vec4<f32>,
    @location(9) normal_matrix_0: vec3<f32>,
    @location(10) normal_matrix_1: vec3<f32>,
    @location(11) normal_matrix_2: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) view_distance: f32,
};

@vertex
fn vs_main(model_vertex: VertexInput, instance: InstanceInput) -> VertexOutput {
    let model_matrix = mat4x4<f32>(
        instance.model_matrix_0,
        instance.model_matrix_1,
        instance.model_matrix_2,
        instance.model_matrix_3,
    );

    // Uniform scale around local origin keeps hard-edged cubes sealed with zero gaps.
    let expanded_local = model_vertex.position * material.surface.z;
    let world_position = (model_matrix * vec4<f32>(expanded_local, 1.0)).xyz;

    var output: VertexOutput;
    output.clip_position = camera.view_proj * vec4<f32>(world_position, 1.0);
    output.view_distance = length(camera.view_pos.xyz - world_position);
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let _keep_bindings = scene_lights.count.x + u32(material.base_color.x);
    var color = material.outline_color.rgb;

    if (environment.fog_parameters.z > 0.5) {
        let fog_amount = clamp(
            (input.view_distance - environment.fog_parameters.x)
                / (environment.fog_parameters.y - environment.fog_parameters.x),
            0.0,
            1.0,
        );
        color = mix(color, environment.fog_color.rgb, fog_amount);
    }

    return vec4<f32>(color, material.outline_color.a);
}