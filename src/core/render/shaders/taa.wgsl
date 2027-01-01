// SPDX-License-Identifier: MPL-2.0
struct FullscreenOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> FullscreenOutput {
    let positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let position = positions[vertex_index];
    var out: FullscreenOutput;
    out.position = vec4<f32>(position, 0.0, 1.0);
    out.uv = vec2<f32>(position.x * 0.5 + 0.5, 0.5 - position.y * 0.5);
    return out;
}

@group(0) @binding(0)
var current_color: texture_2d<f32>;
@group(0) @binding(1)
var current_depth: texture_depth_2d;
@group(0) @binding(2)
var history_color: texture_2d<f32>;
@group(0) @binding(3)
var history_depth: texture_depth_2d;
@group(0) @binding(4)
var color_sampler: sampler;

struct TaaParameters {
    inverse_current_view_projection: mat4x4<f32>,
    previous_view_projection: mat4x4<f32>,
    feedback: f32,
    history_valid: u32,
    current_jitter_uv: vec2<f32>,
}
@group(0) @binding(5)
var<uniform> taa: TaaParameters;

struct FragmentOutput {
    @location(0) present_color: vec4<f32>,
    @location(1) history_color: vec4<f32>,
    @builtin(frag_depth) history_depth: f32,
}

@fragment
fn fs_main(in: FullscreenOutput) -> FragmentOutput {
    let dimensions = textureDimensions(current_color);
    let maximum_pixel = vec2<i32>(dimensions) - vec2<i32>(1);
    let current_uv = in.uv + taa.current_jitter_uv;
    let pixel = clamp(vec2<i32>(current_uv * vec2<f32>(dimensions)), vec2<i32>(0), maximum_pixel);
    let current = textureSampleLevel(current_color, color_sampler, current_uv, 0.0);
    let depth = textureLoad(current_depth, pixel, 0);
    var resolved = current;

    if (taa.history_valid != 0u) {
        let current_ndc = vec4<f32>(current_uv.x * 2.0 - 1.0, 1.0 - current_uv.y * 2.0, depth, 1.0);
        let world_homogeneous = taa.inverse_current_view_projection * current_ndc;
        if (abs(world_homogeneous.w) > 0.00001) {
            let world_position = world_homogeneous / world_homogeneous.w;
            let previous_clip = taa.previous_view_projection * world_position;
            if (previous_clip.w > 0.00001) {
                let previous_ndc = previous_clip.xyz / previous_clip.w;
                let previous_uv = vec2<f32>(
                    previous_ndc.x * 0.5 + 0.5,
                    0.5 - previous_ndc.y * 0.5,
                );
                let inside_history = all(previous_uv >= vec2<f32>(0.0))
                    && all(previous_uv <= vec2<f32>(1.0));

                if (inside_history) {
                    let history_pixel = clamp(vec2<i32>(previous_uv * vec2<f32>(dimensions)), vec2<i32>(0), maximum_pixel);
                    let previous_depth = textureLoad(history_depth, history_pixel, 0);
                    let depth_tolerance = max(0.0005, previous_ndc.z * 0.002);

                    if (abs(previous_depth - previous_ndc.z) <= depth_tolerance) {
                        let history = textureSampleLevel(history_color, color_sampler, previous_uv, 0.0);
                        let north = textureLoad(current_color, max(pixel + vec2<i32>(0, -1), vec2<i32>(0)), 0).rgb;
                        let south = textureLoad(
                            current_color,
                            min(pixel + vec2<i32>(0, 1), vec2<i32>(dimensions) - vec2<i32>(1)),
                            0,
                        ).rgb;
                        let west = textureLoad(current_color, max(pixel + vec2<i32>(-1, 0), vec2<i32>(0)), 0).rgb;
                        let east = textureLoad(
                            current_color,
                            min(pixel + vec2<i32>(1, 0), vec2<i32>(dimensions) - vec2<i32>(1)),
                            0,
                        ).rgb;
                        let neighborhood_min = min(current.rgb, min(min(north, south), min(west, east)));
                        let neighborhood_max = max(current.rgb, max(max(north, south), max(west, east)));
                        let clamped_history = clamp(history.rgb, neighborhood_min, neighborhood_max);
                        resolved = vec4<f32>(
                            mix(current.rgb, clamped_history, taa.feedback),
                            current.a,
                        );
                    }
                }
            }
        }
    }

    var out: FragmentOutput;
    out.present_color = resolved;
    out.history_color = resolved;
    out.history_depth = depth;
    return out;
}
