// Dilation of resolved selection coverage gives a screen-space stroke of
// constant width, including silhouettes with sharp corners or nonuniform scale.
@group(0) @binding(0) var color_mask: texture_2d<f32>;

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4f(xy, 0.0, 1.0);
}

@fragment
fn compose(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let coord = vec2i(pixel.xy);
    let center = textureLoad(color_mask, coord, 0);
    var expanded = 0.0;
    let limit = vec2i(textureDimensions(color_mask)) - vec2i(1);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2i(x, y) * select(2, 1, abs(x) + abs(y) == 2);
            let sample_coord = clamp(coord + offset, vec2i(0), limit);
            expanded = max(expanded, textureLoad(color_mask, sample_coord, 0).a);
        }
    }
    let outline = vec3f(0.39, 0.90, 1.0);
    return vec4f(mix(center.rgb, outline, max(0.0, expanded - center.a)), 1.0);
}

// The same picture without a selection.
@fragment
fn plain(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return vec4f(textureLoad(color_mask, vec2i(pixel.xy), 0).rgb, 1.0);
}
