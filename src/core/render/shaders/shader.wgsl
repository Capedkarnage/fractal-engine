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
}

@group(0) @binding(4)
var<uniform> material: MaterialData;

@group(0) @binding(5)
var t_metallic_roughness: texture_2d<f32>;
@group(0) @binding(6)
var s_metallic_roughness: sampler;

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
    @location(0) tex_coords: vec2<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) world_tangent: vec3<f32>,
    @location(3) world_bitangent: vec3<f32>,
    @location(4) world_normal: vec3<f32>,
    @location(5) view_direction: vec3<f32>,
};

@vertex
fn vs_main(model_vertex: VertexInput, instance: InstanceInput) -> VertexOutput {
    let model_matrix = mat4x4<f32>(
        instance.model_matrix_0,
        instance.model_matrix_1,
        instance.model_matrix_2,
        instance.model_matrix_3,
    );
    let normal_matrix = mat3x3<f32>(
        instance.normal_matrix_0,
        instance.normal_matrix_1,
        instance.normal_matrix_2,
    );
    let world_position = model_matrix * vec4<f32>(model_vertex.position, 1.0);

    var output: VertexOutput;
    output.clip_position = camera.view_proj * world_position;
    output.tex_coords = model_vertex.tex_coords;
    output.world_position = world_position.xyz;
    output.world_tangent = normalize(normal_matrix * model_vertex.tangent);
    output.world_bitangent = normalize(normal_matrix * model_vertex.bitangent);
    output.world_normal = normalize(normal_matrix * model_vertex.normal);
    output.view_direction = camera.view_pos.xyz - world_position.xyz;
    return output;
}

@group(0) @binding(0)
var t_base_color: texture_2d<f32>;
@group(0) @binding(1)
var s_base_color: sampler;
@group(0) @binding(2)
var t_normal: texture_2d<f32>;
@group(0) @binding(3)
var s_normal: sampler;

const PI: f32 = 3.14159265359;

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn distribution_ggx(normal: vec3<f32>, half_vector: vec3<f32>, roughness: f32) -> f32 {
    let alpha = roughness * roughness;
    let alpha_squared = alpha * alpha;
    let n_dot_h = max(dot(normal, half_vector), 0.0);
    let denominator = n_dot_h * n_dot_h * (alpha_squared - 1.0) + 1.0;
    return alpha_squared / max(PI * denominator * denominator, 0.0001);
}

fn geometry_schlick_ggx(n_dot_v: f32, roughness: f32) -> f32 {
    let value = roughness + 1.0;
    let k = value * value / 8.0;
    return n_dot_v / max(n_dot_v * (1.0 - k) + k, 0.0001);
}

fn geometry_smith(normal: vec3<f32>, view_dir: vec3<f32>, light_dir: vec3<f32>, roughness: f32) -> f32 {
    let n_dot_v = max(dot(normal, view_dir), 0.0);
    let n_dot_l = max(dot(normal, light_dir), 0.0);
    return geometry_schlick_ggx(n_dot_v, roughness)
        * geometry_schlick_ggx(n_dot_l, roughness);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let base_sample = textureSample(t_base_color, s_base_color, input.tex_coords);
    let base_color = base_sample * material.base_color;
    let roughness_metallic_sample =
        textureSample(t_metallic_roughness, s_metallic_roughness, input.tex_coords);
    let metallic = clamp(material.surface.x * roughness_metallic_sample.b, 0.0, 1.0);
    let roughness = clamp(material.surface.y * roughness_metallic_sample.g, 0.04, 1.0);

    let sampled_normal = textureSample(t_normal, s_normal, input.tex_coords).xyz * 2.0 - 1.0;
    let tangent = normalize(input.world_tangent);
    let bitangent = normalize(input.world_bitangent);
    let normal = normalize(
        tangent * sampled_normal.x
            + bitangent * sampled_normal.y
            + normalize(input.world_normal) * sampled_normal.z,
    );
    let view_dir = normalize(input.view_direction);
    let f0 = mix(vec3<f32>(0.04), base_color.rgb, metallic);

    var result = environment.ambient.rgb
        * environment.ambient.a
        * base_color.rgb
        * (1.0 - metallic);

    for (var index = 0u; index < scene_lights.count.x; index = index + 1u) {
        let light = scene_lights.lights[index];
        let kind = u32(light.params.x + 0.5);
        let color = light.color_intensity.xyz * light.color_intensity.w;
        if (kind == 0u) {
            result += color * base_color.rgb * (1.0 - metallic);
            continue;
        }

        var light_dir_world: vec3<f32>;
        var attenuation = 1.0;
        if (kind == 1u) {
            light_dir_world = -normalize(light.direction.xyz);
        } else {
            let to_light = light.position.xyz - input.world_position;
            let distance = max(length(to_light), 0.0001);
            light_dir_world = to_light / distance;
            let range_fraction = distance / max(light.params.y, 0.001);
            let range_falloff = pow(max(1.0 - pow(range_fraction, 4.0), 0.0), 2.0);
            attenuation = range_falloff / (1.0 + range_fraction * range_fraction);
            if (kind == 3u) {
                let cone_cosine = dot(-light_dir_world, normalize(light.direction.xyz));
                attenuation *= smoothstep(light.params.w, light.params.z, cone_cosine);
            }
        }

        let light_dir = normalize(light_dir_world);
        let half_vector = normalize(view_dir + light_dir);
        let n_dot_l = max(dot(normal, light_dir), 0.0);
        let fresnel = fresnel_schlick(max(dot(half_vector, view_dir), 0.0), f0);
        let normal_distribution = distribution_ggx(normal, half_vector, roughness);
        let geometry = geometry_smith(normal, view_dir, light_dir, roughness);
        let specular = normal_distribution * geometry * fresnel
            / max(4.0 * max(dot(normal, view_dir), 0.0) * n_dot_l, 0.0001);
        let diffuse_weight = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic);
        let radiance = color * attenuation;
        result += (diffuse_weight * base_color.rgb / PI + specular) * radiance * n_dot_l;
    }

    if (environment.fog_parameters.z > 0.5) {
        let view_distance = length(input.view_direction);
        let fog_amount = clamp(
            (view_distance - environment.fog_parameters.x)
                / (environment.fog_parameters.y - environment.fog_parameters.x),
            0.0,
            1.0,
        );
        result = mix(result, environment.fog_color.rgb, fog_amount);
    }

    result *= exp2(environment.tone_parameters.y) * environment.tone_parameters.z;
    result = (result - vec3<f32>(0.5)) * environment.tone_parameters.w + vec3<f32>(0.5);
    let luminance = dot(result, vec3<f32>(0.2126, 0.7152, 0.0722));
    result = mix(
        vec3<f32>(luminance),
        result,
        environment.color_adjustments.x,
    );

    let tone_mapping = u32(environment.tone_parameters.x + 0.5);
    if (tone_mapping == 1u) {
        result = result / (vec3<f32>(1.0) + max(result, vec3<f32>(0.0)));
    } else if (tone_mapping == 2u) {
        let value = max(result, vec3<f32>(0.0));
        result = clamp(
            (value * (2.51 * value + vec3<f32>(0.03)))
                / (value * (2.43 * value + vec3<f32>(0.59)) + vec3<f32>(0.14)),
            vec3<f32>(0.0),
            vec3<f32>(1.0),
        );
    } else {
        result = clamp(result, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    return vec4<f32>(result, base_color.a);
}
