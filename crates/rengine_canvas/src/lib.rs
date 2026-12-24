//! Draw the shapes of egui with the processor.
//!
//! Setup has to open on a computer whose graphics driver is missing or broken, because it is the
//! program that says so. The editor shows its panels like this until its graphics card is ready,
//! which takes long while another program keeps the card busy. Colours are mixed in the same way
//! as on the card.

use std::collections::HashMap;

use egui::{
    ClippedPrimitive, Color32, ColorImage, TextureId, TexturesDelta,
    epaint::{ImageData, Primitive, Vertex},
};

/// Parts of a pixel in the exact arithmetic of the edges.
const ONE: i64 = 256;

/// A picture in memory.
#[derive(Default)]
pub struct Canvas {
    /// Width in pixels.
    pub width: usize,
    /// Pixels row by row from the top.
    pub pixels: Vec<Color32>,
}

impl Canvas {
    /// Empty the picture for a new size.
    pub fn reset(&mut self, width: usize, height: usize) {
        self.width = width;
        self.pixels.clear();
        self.pixels.resize(width * height, Color32::BLACK);
    }

    fn height(&self) -> usize {
        self.pixels.len() / self.width.max(1)
    }
}

/// Holds the fonts and pictures of egui between two frames.
#[derive(Default)]
pub struct Painter {
    textures: HashMap<TextureId, ColorImage>,
}

impl Painter {
    /// Draw one frame. `scale` is the number of pixels in a point.
    pub fn paint(
        &mut self,
        canvas: &mut Canvas,
        changes: &TexturesDelta,
        primitives: &[ClippedPrimitive],
        scale: f32,
    ) {
        for (id, change) in &changes.set {
            let ImageData::Color(image) = &change.image;
            match (change.pos, self.textures.get_mut(id)) {
                (Some(place), Some(texture)) => patch(texture, image, place),
                _ => {
                    self.textures.insert(*id, (**image).clone());
                }
            }
        }
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in primitives
        {
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            let Some(texture) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let edge = |v: f32, end: usize| ((v * scale).round() as i64).clamp(0, end as i64);
            let clip = Clip {
                left: edge(clip_rect.min.x, canvas.width),
                right: edge(clip_rect.max.x, canvas.width),
                top: edge(clip_rect.min.y, canvas.height()),
                bottom: edge(clip_rect.max.y, canvas.height()),
            };
            for corners in mesh.indices.as_chunks::<3>().0 {
                let corner = |n: usize| mesh.vertices.get(corners[n] as usize).copied();
                if let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) {
                    triangle(canvas, &clip, texture, [a, b, c], scale);
                }
            }
        }
        for id in &changes.free {
            self.textures.remove(id);
        }
    }
}

/// Replace a part of a texture.
fn patch(texture: &mut ColorImage, part: &ColorImage, [left, top]: [usize; 2]) {
    let width = texture.size[0];
    for (n, row) in part.pixels.chunks_exact(part.size[0].max(1)).enumerate() {
        let start = (top + n) * width + left;
        if let Some(place) = texture.pixels.get_mut(start..start + row.len()) {
            place.copy_from_slice(row);
        }
    }
}

/// Visible pixels, without `right` and `bottom`.
struct Clip {
    left: i64,
    right: i64,
    top: i64,
    bottom: i64,
}

/// Fill the pixels whose centre lies in a triangle. Neighbours never share a pixel and never
/// leave a gap, so transparent edges look even.
fn triangle(
    canvas: &mut Canvas,
    clip: &Clip,
    texture: &ColorImage,
    mut corners: [Vertex; 3],
    scale: f32,
) {
    let exact = |v: f32| (f64::from(v) * f64::from(scale) * ONE as f64).round() as i64;
    let place = |v: &Vertex| [exact(v.pos.x), exact(v.pos.y)];
    let area = |c: &[Vertex; 3]| {
        let [a, b, c] = [place(&c[0]), place(&c[1]), place(&c[2])];
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    if area(&corners) < 0 {
        corners.swap(1, 2);
    }
    let size = area(&corners);
    if size == 0 {
        return;
    }
    let points = [place(&corners[0]), place(&corners[1]), place(&corners[2])];
    // First pixel whose centre is not before a position.
    let first = |v: i64| (v - ONE / 2 + ONE - 1).div_euclid(ONE);
    let rows = points.map(|p| p[1]);
    let top = first(rows.into_iter().min().unwrap_or_default()).max(clip.top);
    let bottom = (first(rows.into_iter().max().unwrap_or_default()) + 1).min(clip.bottom);

    let values = corners.map(|v| {
        let [r, g, b, a] = v.color.to_array().map(f32::from);
        [r, g, b, a, v.uv.x, v.uv.y]
    });
    let flat = values[0] == values[1] && values[0] == values[2];
    let slope = |n: usize, axis: usize| {
        let other = 1 - axis;
        let side = |p: usize| (points[p][other] - points[0][other]) as f32;
        let value = |p: usize| values[p][n] - values[0][n];
        let sign = if axis == 0 { 1_f32 } else { -1. };
        sign * (value(1) * side(2) - value(2) * side(1)) / size as f32
    };
    let across: [f32; 6] = std::array::from_fn(|n| slope(n, 0));
    let down: [f32; 6] = std::array::from_fn(|n| slope(n, 1));

    for y in top..bottom {
        let centre = y * ONE + ONE / 2;
        let (mut left, mut right) = (clip.left, clip.right);
        for n in 0..3 {
            let (a, b) = (points[n], points[(n + 1) % 3]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            // Pixels on an upper or left edge belong to this triangle, all others do not.
            let own = dy < 0 || (dy == 0 && dx > 0);
            let limit = dx * (centre - a[1]) + dy * a[0] - i64::from(!own);
            match dy.signum() {
                1 => right = right.min((limit.div_euclid(dy) - ONE / 2).div_euclid(ONE) + 1),
                -1 => left = left.max(first(-limit.div_euclid(-dy))),
                _ if limit < 0 => right = left,
                _ => {}
            }
        }
        if left >= right {
            continue;
        }
        let row = y as usize * canvas.width;
        let line = &mut canvas.pixels[row + left as usize..row + right as usize];
        let offset = [
            (left * ONE + ONE / 2 - points[0][0]) as f32,
            (centre - points[0][1]) as f32,
        ];
        let mut value: [f32; 6] =
            std::array::from_fn(|n| values[0][n] + offset[0] * across[n] + offset[1] * down[n]);
        if flat {
            let color = shade(texture, &values[0]);
            if color[3] >= 254.5 {
                line.fill(mix(color, Color32::BLACK));
            } else {
                line.iter_mut()
                    .for_each(|pixel| *pixel = mix(color, *pixel));
            }
            continue;
        }
        for pixel in line {
            *pixel = mix(shade(texture, &value), *pixel);
            for n in 0..6 {
                value[n] += across[n] * ONE as f32;
            }
        }
    }
}

/// Colour of a triangle times the texture between the four nearest pixels.
fn shade(texture: &ColorImage, value: &[f32; 6]) -> [f32; 4] {
    let [width, height] = texture.size;
    let near = |v: f32, size: usize| {
        let v = (v * size as f32 - 0.5).clamp(0., size as f32 - 1.);
        let low = v.floor();
        let next = (low as usize + 1).min(size - 1);
        (low as usize, next, v - low)
    };
    let (x0, x1, fx) = near(value[4], width);
    let (y0, y1, fy) = near(value[5], height);
    let at = |x: usize, y: usize| {
        let pixel = texture.pixels.get(y * width + x).copied();
        pixel.unwrap_or_default().to_array().map(f32::from)
    };
    let mut color = at(x0, y0);
    // Text lies exactly on pixels, so this is only needed for scaled pictures.
    if fx != 0. || fy != 0. {
        let (b, c, d) = (at(x1, y0), at(x0, y1), at(x1, y1));
        for n in 0..4 {
            let upper = color[n] + (b[n] - color[n]) * fx;
            let lower = c[n] + (d[n] - c[n]) * fx;
            color[n] = upper + (lower - upper) * fy;
        }
    }
    std::array::from_fn(|n| color[n] * value[n] / 255.)
}

/// Lay a colour over another one. Both are already multiplied with their opacity.
fn mix(over: [f32; 4], under: Color32) -> Color32 {
    let rest = 1. - over[3] / 255.;
    let under = under.to_array().map(f32::from);
    let [r, g, b, a] =
        std::array::from_fn(|n| (over[n] + under[n] * rest + 0.5).clamp(0., 255.) as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Mesh, Rect, TextureOptions,
        epaint::{ImageDelta, textures::TexturesDelta},
        pos2,
    };

    const WHITE: TextureId = TextureId::Managed(0);

    fn texture(size: [usize; 2], pixels: Vec<Color32>) -> TexturesDelta {
        let image = ColorImage::new(size, pixels);
        TexturesDelta {
            set: vec![(WHITE, ImageDelta::full(image, TextureOptions::LINEAR))],
            free: vec![],
        }
    }

    fn all() -> Rect {
        Rect::from_min_max(pos2(0., 0.), pos2(1000., 1000.))
    }

    fn draw(
        size: [usize; 2],
        changes: &TexturesDelta,
        meshes: Vec<(Rect, Mesh)>,
        scale: f32,
    ) -> Vec<Color32> {
        let primitives: Vec<_> = meshes
            .into_iter()
            .map(|(clip_rect, mesh)| ClippedPrimitive {
                clip_rect,
                primitive: Primitive::Mesh(mesh),
            })
            .collect();
        let mut canvas = Canvas::default();
        canvas.reset(size[0], size[1]);
        Painter::default().paint(&mut canvas, changes, &primitives, scale);
        canvas.pixels
    }

    /// Triangles around a point, like the round corners of egui.
    fn fan(color: Color32) -> Mesh {
        let mut mesh = Mesh::with_texture(WHITE);
        let middle = pos2(10.3, 9.8);
        mesh.colored_vertex(middle, color);
        for n in 0..12_u32 {
            let angle = n as f32 / 12. * std::f32::consts::TAU;
            mesh.colored_vertex(
                pos2(10.3 + 8.1 * angle.cos(), 9.8 + 7.7 * angle.sin()),
                color,
            );
            mesh.add_triangle(0, n + 1, (n + 1) % 12 + 1);
        }
        mesh
    }

    #[test]
    fn neighbours_share_no_pixel_and_leave_no_gap() {
        let white = texture([1, 1], vec![Color32::WHITE]);
        let half = Color32::from_rgba_premultiplied(100, 100, 100, 128);
        let once = mix([100., 100., 100., 128.], Color32::BLACK);
        for scale in [1., 1.25, 1.5, 2.] {
            let side = (20. * scale) as usize;
            let pixels = draw([side, side], &white, vec![(all(), fan(half))], scale);
            let inside = pixels.iter().filter(|p| **p == once).count();
            let empty = pixels.iter().filter(|p| **p == Color32::BLACK).count();
            assert_eq!(inside + empty, side * side, "no pixel is painted twice");
            // The area of a twelve-sided figure.
            let area = 3. * 8.1 * 7.7 * scale * scale;
            assert!(
                (inside as f32 - area).abs() < area * 0.04,
                "{inside} {area}"
            );
            let middle = side / 2 * side + side / 2;
            assert_eq!(pixels[middle], once);
        }
    }

    #[test]
    fn a_rectangle_covers_exactly_its_pixels_and_the_clip() {
        let white = texture([1, 1], vec![Color32::WHITE]);
        let mut mesh = Mesh::with_texture(WHITE);
        let rect = Rect::from_min_max(pos2(1., 1.), pos2(4., 3.));
        mesh.add_colored_rect(rect, Color32::RED);
        let clip = Rect::from_min_max(pos2(0., 0.), pos2(3., 9.));
        let pixels = draw([5, 4], &white, vec![(clip, mesh.clone())], 1.);
        let red: Vec<_> = (0..20).filter(|n| pixels[*n] == Color32::RED).collect();
        assert_eq!(red, [6, 7, 11, 12]);
        // The other direction of the corners changes nothing.
        for corners in mesh.indices.as_chunks_mut::<3>().0 {
            corners.swap(0, 2);
        }
        assert_eq!(draw([5, 4], &white, vec![(clip, mesh)], 1.), pixels);
    }

    #[test]
    fn pictures_and_their_later_parts_arrive_unchanged() {
        let gray = |n: u8| Color32::from_gray(n * 20);
        let mut changes = texture([3, 2], (0..6).map(gray).collect());
        let part = ColorImage::new([2, 1], vec![Color32::RED, Color32::GREEN]);
        changes.set.push((
            WHITE,
            ImageDelta::partial([1, 1], part, TextureOptions::LINEAR),
        ));
        let mut mesh = Mesh::with_texture(WHITE);
        let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        let place = Rect::from_min_max(pos2(0., 0.), pos2(3., 2.));
        mesh.add_rect_with_uv(place, whole, Color32::WHITE);
        let pixels = draw([3, 2], &changes, vec![(all(), mesh.clone())], 1.);
        assert_eq!(
            pixels,
            [
                gray(0),
                gray(1),
                gray(2),
                gray(3),
                Color32::RED,
                Color32::GREEN
            ]
        );
        // Twice the size lies between the pixels, and never outside of them.
        let large = draw([6, 4], &changes, vec![(all(), mesh)], 2.);
        assert_eq!(large[0], gray(0));
        assert_eq!(large[1], Color32::from_gray(5));
    }

    #[test]
    fn a_missing_texture_or_a_flat_triangle_paints_nothing() {
        let white = texture([1, 1], vec![Color32::WHITE]);
        let mut line = Mesh::with_texture(WHITE);
        for x in [1., 3., 5.] {
            line.colored_vertex(pos2(x, 1.), Color32::RED);
        }
        line.add_triangle(0, 1, 2);
        line.indices.extend([0, 1, 9]);
        let mut unknown = Mesh::with_texture(TextureId::User(7));
        unknown.add_rect_with_uv(all(), all(), Color32::RED);
        let pixels = draw([6, 3], &white, vec![(all(), line), (all(), unknown)], 1.);
        assert!(pixels.iter().all(|p| *p == Color32::BLACK));
    }
}
