// A single frame uniform is shared between the light, grid and surface passes.
struct Frame {
    view_projection: mat4x4f,
    inverse_view_projection: mat4x4f,
    sun_projection: mat4x4f,
    sun: vec3f,
    grid: f32,
    radiance: vec4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var shadows: texture_depth_2d;
@group(1) @binding(1) var comparison: sampler_comparison;
@group(2) @binding(0) var albedo: texture_2d<f32>;
@group(2) @binding(1) var bilinear: sampler;

struct Vertex {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) x: vec4f,
    @location(3) y: vec4f,
    @location(4) z: vec4f,
    @location(5) origin: vec4f,
    @location(6) color_selection: vec4f,
    @location(7) uv: vec2f,
    @location(8) color: vec3f,
}

struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) color_selection: vec4f,
    @location(3) uv: vec2f,
    @location(4) color: vec3f,
}

fn position(v: Vertex) -> vec4f {
    return mat4x4f(v.x, v.y, v.z, v.origin) * vec4f(v.position, 1.0);
}

@vertex
fn shadow_vertex(v: Vertex) -> @builtin(position) vec4f {
    return frame.sun_projection * position(v);
}

@vertex
fn mesh_vertex(v: Vertex) -> Surface {
    let point = position(v);
    // Transforms contain rotation and positive axis scales only. Inverse-transpose
    // reduces to reciprocal scale along each rotated local axis.
    let normal_matrix = mat3x3f(
        v.x.xyz / dot(v.x.xyz, v.x.xyz),
        v.y.xyz / dot(v.y.xyz, v.y.xyz),
        v.z.xyz / dot(v.z.xyz, v.z.xyz),
    );
    return Surface(frame.view_projection * point, point.xyz,
                   normalize(normal_matrix * v.normal), v.color_selection, v.uv, v.color);
}

fn sunlight(world: vec3f) -> f32 {
    let light = (frame.sun_projection * vec4f(world, 1.0)).xyz;
    let uv = light.xy * vec2f(0.5, -0.5) + 0.5;
    if any(abs(light.xy) > vec2f(0.998)) || light.z < 0.0 || light.z > 1.0 {
        return 1.0;
    }
    let texel = 1.4 / vec2f(textureDimensions(shadows));
    var amount = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            amount += textureSampleCompareLevel(
                shadows, comparison, uv + vec2f(f32(x), f32(y)) * texel, light.z - 0.00016
            );
        }
    }
    return amount / 9.0;
}

fn to_linear(color: vec3f) -> vec3f {
    return select(pow((color + 0.055) / 1.055, vec3f(2.4)), color / 12.92, color <= vec3f(0.04045));
}

fn to_srgb(linear: vec3f) -> vec3f {
    return select(pow(linear, vec3f(1.0 / 2.4)) * 1.055 - 0.055,
                  linear * 12.92, linear <= vec3f(0.0031308));
}

@fragment
fn mesh_fragment(v: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let n = normalize(select(-v.normal, v.normal, front));
    let base = to_linear(v.color_selection.rgb) * v.color * textureSample(albedo, bilinear, v.uv).rgb;
    let sky = mix(vec3f(0.24, 0.20, 0.19), vec3f(0.42, 0.50, 0.65), n.y * 0.5 + 0.5);
    let key = frame.radiance.rgb * max(dot(n, frame.sun), 0.0) * sunlight(v.position);
    let bounce = vec3f(0.07, 0.10, 0.14) * max(dot(n, vec3f(0.85, 0.2, -0.48)), 0.0);
    let lit = base * (key + sky + bounce);
    // The alpha channel stores a coverage mask until the final composition pass.
    return vec4f(to_srgb(lit), v.color_selection.a);
}

struct SkyVertex {
    @builtin(position) clip: vec4f,
    @location(0) ndc: vec2f,
}

@vertex
fn sky_vertex(@builtin(vertex_index) i: u32) -> SkyVertex {
    let xy = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return SkyVertex(vec4f(xy, 1.0, 1.0), xy);
}

fn lines(uv: vec2f, footprint: vec2f, spacing: f32) -> f32 {
    let cell = abs(fract(uv / spacing + 0.5) - 0.5) * spacing;
    let width = (1.0 - smoothstep(vec2f(0.0), vec2f(1.0), cell / footprint))
              * (1.0 - smoothstep(vec2f(0.08), vec2f(0.4), footprint / spacing));
    return max(width.x, width.y);
}

@fragment
fn sky_fragment(v: SkyVertex) -> @location(0) vec4f {
    let p = v.ndc;
    let gradient = mix(vec3f(0.084, 0.108, 0.17), vec3f(0.155, 0.223, 0.326), 0.5 + 0.5 * p.y);
    let bg = gradient + vec3f(0.02, 0.032, 0.044) * (1.0 - dot(p, p));
    let near = frame.inverse_view_projection * vec4f(p, 0.0, 1.0);
    let mid = frame.inverse_view_projection * vec4f(p, 0.5, 1.0);
    let origin = near.xyz / near.w;
    let ray = normalize(mid.xyz / mid.w - origin);
    let t = -origin.y / select(ray.y, 0.00001, abs(ray.y) < 0.00001);
    let world = origin + ray * t;
    let uv = world.xz;
    let pixel = max(fwidth(uv), vec2f(0.00001));
    let lod = max(log2(18.0 * min(pixel.x, pixel.y)), 0.0);
    let spacing = exp2(floor(lod));
    let fine = lines(uv, pixel, spacing);
    let coarse = lines(uv, pixel, spacing * 2.0);
    let major = lines(uv, pixel, 4.0 * spacing);
    let grid = vec3f(0.78, 0.9, 1.0) * (0.079 * mix(fine, coarse, fract(lod)) + 0.045 * major);
    let axes = 1.0 - smoothstep(vec2f(0.0), vec2f(1.3), abs(uv) / pixel);
    let axis_color = axes.x * vec3f(0.012, 0.12, 0.25) + axes.y * vec3f(0.28, 0.04, 0.04);
    let fade = smoothstep(0.015, 0.26, abs(ray.y)) * (1.0 - smoothstep(50.0, 160.0, t));
    if t <= 0.0 {
        return vec4f(bg, 0.0);
    }
    let surface = bg + frame.grid * fade * (grid + axis_color);
    let shade = mix(1.0, mix(0.71, 1.0, sunlight(world)), frame.radiance.a);
    return vec4f(surface * shade, 0.0);
}
