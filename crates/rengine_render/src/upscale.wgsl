// Enlarges the scene picture to the viewport and draws the selection outline.
//
// `enlarge` (EASU) and `sharpen` (RCAS) are WGSL versions of FsrEasuF and FsrRcasF
// from ffx_fsr1.h of AMD FidelityFX Super Resolution 1.0. The notice of that file:
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files(the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and / or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions :
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.
//
// The float approximations come from ffx_a.h, copyright (c) 2014 Michal Drobot,
// under the same terms.

struct Sizes {
    // The scene picture and the viewport in pixels.
    small: vec2f,
    full: vec2f,
    // Linear strength of the sharpening, 1.0 is the strongest.
    sharpness: f32,
    // 1.0 while an object is selected.
    outline: f32,
    unused: vec2f,
}
// `picture` is the scene for `enlarge` and `stretch`, and the enlarged scene for `sharpen`.
@group(0) @binding(0) var picture: texture_2d<f32>;
// The scene picture. Its alpha channel is the coverage of the selected objects.
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var bilinear: sampler;
@group(0) @binding(3) var<uniform> sizes: Sizes;

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4f(xy, 0.0, 1.0);
}

// Stroke around the selection, as wide as at full resolution.
fn outlined(color: vec3f, pixel: vec2f) -> vec4f {
    if sizes.outline == 0.0 {
        return vec4f(color, 1.0);
    }
    let center = textureSampleLevel(scene, bilinear, pixel / sizes.full, 0.0).a;
    var expanded = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2f(f32(x), f32(y)) * select(2.0, 1.0, abs(x) + abs(y) == 2);
            let at = (pixel + offset) / sizes.full;
            expanded = max(expanded, textureSampleLevel(scene, bilinear, at, 0.0).a);
        }
    }
    let stroke = vec3f(0.39, 0.90, 1.0);
    return vec4f(mix(color, stroke, max(0.0, expanded - center)), 1.0);
}

@fragment
fn stretch(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let color = textureSampleLevel(picture, bilinear, pixel.xy / sizes.full, 0.0).rgb;
    return outlined(color, pixel.xy);
}

// ffx_a.h: APrxLoRcpF1 and APrxLoRsqF1.
fn rough_reciprocal(a: f32) -> f32 {
    return bitcast<f32>(0x7ef07ebbu - bitcast<u32>(a));
}
fn rough_inverse_root(a: f32) -> f32 {
    return bitcast<f32>(0x5f347d74u - (bitcast<u32>(a) >> 1u));
}

// Luma times two.
fn luma(c: vec3f) -> f32 {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

// The reference gathers 2x2 texels per channel. Single loads need the same number
// of fetches here and do not depend on how a sampler rounds texel borders.
fn texel(at: vec2i) -> vec3f {
    let last = vec2i(textureDimensions(picture)) - vec2i(1);
    return textureLoad(picture, clamp(at, vec2i(0), last), 0).rgb;
}

struct Edge {
    direction: vec2f,
    length: f32,
}

// FsrEasuSetF: gradient around one of the four nearest texels.
//    a
//  b c d
//    e
fn edge(sum: Edge, weight: f32, a: f32, b: f32, c: f32, d: f32, e: f32) -> Edge {
    let dc = d - c;
    let cb = c - b;
    let across = d - b;
    var x = saturate(abs(across) * rough_reciprocal(max(abs(dc), abs(cb))));
    x *= x;
    let ec = e - c;
    let ca = c - a;
    let down = e - a;
    var y = saturate(abs(down) * rough_reciprocal(max(abs(ec), abs(ca))));
    y *= y;
    return Edge(sum.direction + vec2f(across, down) * weight, sum.length + (x + y) * weight);
}

struct Kernel {
    direction: vec2f,
    stretch: vec2f,
    lobe: f32,
    clip: f32,
}

// FsrEasuTapF: the color in rgb and its weight in a.
fn tap(kernel: Kernel, offset: vec2f, color: vec3f) -> vec4f {
    let d = kernel.direction;
    let v = vec2f(offset.x * d.x + offset.y * d.y, offset.y * d.x - offset.x * d.y)
          * kernel.stretch;
    let distance2 = min(dot(v, v), kernel.clip);
    var base = 2.0 / 5.0 * distance2 - 1.0;
    var window = kernel.lobe * distance2 - 1.0;
    base *= base;
    window *= window;
    base = 25.0 / 16.0 * base - (25.0 / 16.0 - 1.0);
    let weight = base * window;
    return vec4f(color * weight, weight);
}

// FsrEasuF with the 12 texels around the output pixel.
//    b c
//  e f g h
//  i j k l
//    n o
@fragment
fn enlarge(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let position = pixel.xy * sizes.small / sizes.full - 0.5;
    let whole = floor(position);
    let p = position - whole;
    let at = vec2i(whole);
    let b = texel(at + vec2i(0, -1));
    let c = texel(at + vec2i(1, -1));
    let e = texel(at + vec2i(-1, 0));
    let f = texel(at);
    let g = texel(at + vec2i(1, 0));
    let h = texel(at + vec2i(2, 0));
    let i = texel(at + vec2i(-1, 1));
    let j = texel(at + vec2i(0, 1));
    let k = texel(at + vec2i(1, 1));
    let l = texel(at + vec2i(2, 1));
    let n = texel(at + vec2i(0, 2));
    let o = texel(at + vec2i(1, 2));
    let bl = luma(b);
    let cl = luma(c);
    let el = luma(e);
    let fl = luma(f);
    let gl = luma(g);
    let hl = luma(h);
    let il = luma(i);
    let jl = luma(j);
    let kl = luma(k);
    let ll = luma(l);
    let nl = luma(n);
    let ol = luma(o);
    var sum = Edge(vec2f(0.0), 0.0);
    sum = edge(sum, (1.0 - p.x) * (1.0 - p.y), bl, el, fl, gl, jl);
    sum = edge(sum, p.x * (1.0 - p.y), cl, fl, gl, hl, kl);
    sum = edge(sum, (1.0 - p.x) * p.y, fl, il, jl, kl, nl);
    sum = edge(sum, p.x * p.y, gl, jl, kl, ll, ol);

    // Normalize the direction. A flat area has none.
    let size2 = dot(sum.direction, sum.direction);
    let flat_area = size2 < 1.0 / 32768.0;
    var direction = select(sum.direction, vec2f(1.0, sum.direction.y), flat_area);
    direction *= select(rough_inverse_root(size2), 1.0, flat_area);
    var strength = sum.length * 0.5;
    strength *= strength;
    let diagonal = dot(direction, direction)
                 * rough_reciprocal(max(abs(direction.x), abs(direction.y)));
    let lobe = 0.5 + ((1.0 / 4.0 - 0.04) - 0.5) * strength;
    let kernel = Kernel(
        direction,
        vec2f(1.0 + (diagonal - 1.0) * strength, 1.0 - 0.5 * strength),
        lobe,
        rough_reciprocal(lobe),
    );
    var color = tap(kernel, vec2f(0.0, -1.0) - p, b);
    color += tap(kernel, vec2f(1.0, -1.0) - p, c);
    color += tap(kernel, vec2f(-1.0, 1.0) - p, i);
    color += tap(kernel, vec2f(0.0, 1.0) - p, j);
    color += tap(kernel, vec2f(0.0, 0.0) - p, f);
    color += tap(kernel, vec2f(-1.0, 0.0) - p, e);
    color += tap(kernel, vec2f(1.0, 1.0) - p, k);
    color += tap(kernel, vec2f(2.0, 1.0) - p, l);
    color += tap(kernel, vec2f(2.0, 0.0) - p, h);
    color += tap(kernel, vec2f(1.0, 0.0) - p, g);
    color += tap(kernel, vec2f(1.0, 2.0) - p, o);
    color += tap(kernel, vec2f(0.0, 2.0) - p, n);
    // Remove ringing: stay within the four nearest texels.
    let low = min(min(f, g), min(j, k));
    let high = max(max(f, g), max(j, k));
    return vec4f(min(high, max(low, color.rgb / color.a)), 1.0);
}

// FsrRcasF, followed by the selection outline.
//    b
//  d e f
//    h
@fragment
fn sharpen(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let at = vec2i(pixel.xy);
    let b = texel(at + vec2i(0, -1));
    let d = texel(at + vec2i(-1, 0));
    let e = texel(at);
    let f = texel(at + vec2i(1, 0));
    let h = texel(at + vec2i(0, 1));
    let low = min(min(b, d), min(f, h));
    let high = max(max(b, d), max(f, h));
    // The strongest negative lobe that keeps the result between 0 and 1. A ring that is
    // completely black or white sets no limit. The reference divides zero by zero there
    // and relies on hardware that ignores the invalid operand of `max`.
    let hit_low = select(min(low, e) / max(4.0 * high, vec3f(1e-6)), vec3f(1.0),
                         high == vec3f(0.0));
    let hit_high = select((1.0 - max(high, e)) / min(4.0 * low - 4.0, vec3f(-1e-6)),
                          vec3f(-1.0), low == vec3f(1.0));
    let lobes = max(-hit_low, hit_high);
    let limit = 0.25 - 1.0 / 16.0;
    let lobe = max(-limit, min(max(lobes.r, max(lobes.g, lobes.b)), 0.0)) * sizes.sharpness;
    // The reference uses an approximate reciprocal, which darkens flat areas by one step.
    let color = (lobe * (b + d + h + f) + e) / (4.0 * lobe + 1.0);
    return outlined(saturate(color), pixel.xy);
}
