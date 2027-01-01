// SPDX-License-Identifier: MPL-2.0
struct Camera {
    view_pos: vec4<f32>,
    view_proj: mat4x4<f32>,
}
@group(1) @binding(0)
var<uniform> camera: Camera;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(5) model_matrix_0: vec4<f32>,
    @location(6) model_matrix_1: vec4<f32>,
    @location(7) model_matrix_2: vec4<f32>,
    @location(8) model_matrix_3: vec4<f32>,
    @location(12) debug_color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) debug_color: vec4<f32>,
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    let model_matrix = mat4x4<f32>(
        input.model_matrix_0,
        input.model_matrix_1,
        input.model_matrix_2,
        input.model_matrix_3,
    );
    var output: VertexOutput;
    output.clip_position = camera.view_proj * model_matrix * vec4<f32>(input.position, 1.0);
    output.debug_color = vec4<f32>(
        clamp(input.debug_color.rgb * 1.25 + vec3<f32>(0.0, 0.05, 0.05), vec3<f32>(0.0), vec3<f32>(1.0)),
        1.0,
    );
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return input.debug_color;
}
