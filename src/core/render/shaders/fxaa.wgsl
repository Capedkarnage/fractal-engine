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
var frame: texture_2d<f32>;
@group(0) @binding(1)
var frame_sampler: sampler;

fn luminance(color: vec3<f32>) -> f32 {
    return dot(color, vec3<f32>(0.299, 0.587, 0.114));
}

@fragment
fn fs_main(in: FullscreenOutput) -> @location(0) vec4<f32> {
    let inverse_size = 1.0 / vec2<f32>(textureDimensions(frame));
    let northwest = textureSample(frame, frame_sampler, in.uv + vec2<f32>(-1.0, -1.0) * inverse_size);
    let northeast = textureSample(frame, frame_sampler, in.uv + vec2<f32>(1.0, -1.0) * inverse_size);
    let southwest = textureSample(frame, frame_sampler, in.uv + vec2<f32>(-1.0, 1.0) * inverse_size);
    let southeast = textureSample(frame, frame_sampler, in.uv + vec2<f32>(1.0, 1.0) * inverse_size);
    let center = textureSample(frame, frame_sampler, in.uv);

    let luma_northwest = luminance(northwest.rgb);
    let luma_northeast = luminance(northeast.rgb);
    let luma_southwest = luminance(southwest.rgb);
    let luma_southeast = luminance(southeast.rgb);
    let luma_center = luminance(center.rgb);
    let luma_min = min(
        luma_center,
        min(min(luma_northwest, luma_northeast), min(luma_southwest, luma_southeast)),
    );
    let luma_max = max(
        luma_center,
        max(max(luma_northwest, luma_northeast), max(luma_southwest, luma_southeast)),
    );

    var direction = vec2<f32>(
        -((luma_northwest + luma_northeast) - (luma_southwest + luma_southeast)),
        (luma_northwest + luma_southwest) - (luma_northeast + luma_southeast),
    );
    let direction_reduce = max(
        (luma_northwest + luma_northeast + luma_southwest + luma_southeast) * 0.03125,
        0.0078125,
    );
    let reciprocal_minimum = 1.0 / (min(abs(direction.x), abs(direction.y)) + direction_reduce);
    direction = clamp(direction * reciprocal_minimum, vec2<f32>(-8.0), vec2<f32>(8.0)) * inverse_size;

    let sample_a = 0.5 * (
        textureSample(frame, frame_sampler, in.uv + direction * (1.0 / 3.0 - 0.5))
        + textureSample(frame, frame_sampler, in.uv + direction * (2.0 / 3.0 - 0.5))
    );
    let sample_b = sample_a * 0.5 + 0.25 * (
        textureSample(frame, frame_sampler, in.uv + direction * -0.5)
        + textureSample(frame, frame_sampler, in.uv + direction * 0.5)
    );
    let luma_sample_b = luminance(sample_b.rgb);
    let result = select(sample_b, sample_a, luma_sample_b < luma_min || luma_sample_b > luma_max);
    return vec4<f32>(result.rgb, center.a);
}
