//! Small previews for Project Files, drawn on the import worker without a GPU.
use egui::{Color32, ColorImage};
use glam::{Vec2, Vec3};
use rengine_assets::Model;

/// Twice the tile size in logical points, for sharp previews on scaled displays.
pub(super) const SIZE: usize = 96;
pub(super) const BACKGROUND: Color32 = Color32::from_rgb(21, 37, 52);
/// Samples per pixel edge.
const FINE: usize = 2;
const WIDTH: usize = SIZE * FINE;
/// Samples that all triangles of one model may look at. A detailed model needs a tenth of it,
/// but a small file can repeat a triangle that covers the whole picture.
const WORK: usize = 32 << 20;

fn linear(value: u8) -> f32 {
    let v = f32::from(value) / 255.;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
fn encoded(value: f32) -> u8 {
    let v = value.clamp(0., 1.);
    let v = if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (v * 255.).round() as u8
}

/// Shaded view from the front right and slightly above, with the true proportions.
pub(super) fn model(mesh: &Model) -> ColorImage {
    let size = Vec3::from(mesh.size());
    let towards = Vec3::new(0.55, 0.5, 0.85).normalize();
    let right = Vec3::Y.cross(towards).normalize();
    let up = towards.cross(right);
    let light = (towards + Vec3::Y * 0.7 - right * 0.45).normalize();

    // The unit box is centered, so its corners bound every vertex.
    let half = size * 0.5;
    let reach = |axis: Vec3| (axis.abs() * half).element_sum();
    let scale = WIDTH as f32 * 0.46 / reach(right).max(reach(up)).max(f32::MIN_POSITIVE);

    let mut depth = vec![f32::NEG_INFINITY; WIDTH * WIDTH];
    let mut color = vec![Vec3::ZERO; WIDTH * WIDTH];
    let mut work = WORK;
    let vertices = mesh.vertices();
    for part in mesh.parts() {
        let texture = part.texture.and_then(|i| mesh.textures().get(i));
        let range = part.indices.start as usize..part.indices.end as usize;
        for index in mesh
            .indices()
            .get(range)
            .unwrap_or_default()
            .as_chunks::<3>()
            .0
        {
            let corner = index.map(|i| &vertices[i as usize]);
            let point = corner.map(|v| Vec3::from(v.position) * size);
            let [a, b, c] = point.map(|p| {
                Vec2::new(p.dot(right), -p.dot(up)) * scale + Vec2::splat(WIDTH as f32 / 2.)
            });
            let area = (b - a).perp_dot(c - a);
            if area.abs() < 1e-9 {
                continue;
            }
            let normal = (point[1] - point[0])
                .cross(point[2] - point[0])
                .normalize_or_zero();
            // Open surfaces show both sides, so a face pointing away is lit like its front.
            let normal = normal * normal.dot(towards).signum();
            let brightness = 0.3 + 0.7 * normal.dot(light).max(0.);
            let low = a.min(b).min(c).max(Vec2::ZERO);
            let high = a.max(b).max(c).min(Vec2::splat(WIDTH as f32 - 1.));
            let columns = low.x.floor() as usize..=high.x.ceil().max(0.) as usize;
            let rows = low.y.floor() as usize..=high.y.ceil().max(0.) as usize;
            let cells = columns.clone().count() * rows.clone().count();
            let Some(rest) = work.checked_sub(cells) else {
                return resolve(&depth, &color);
            };
            work = rest;
            for y in rows {
                for x in columns.clone() {
                    if x >= WIDTH || y >= WIDTH {
                        continue;
                    }
                    let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let weight = [
                        (c - b).perp_dot(p - b) / area,
                        (a - c).perp_dot(p - c) / area,
                        (b - a).perp_dot(p - a) / area,
                    ];
                    if weight.iter().any(|w| *w < 0.) {
                        continue;
                    }
                    let mix = |f: &dyn Fn(usize) -> f32| -> f32 {
                        (0..3).map(|i| weight[i] * f(i)).sum()
                    };
                    let z = mix(&|i| point[i].dot(towards));
                    let cell = y * WIDTH + x;
                    if z <= depth[cell] {
                        continue;
                    }
                    depth[cell] = z;
                    let mut tint =
                        Vec3::from([0, 1, 2].map(|channel| mix(&|i| corner[i].color[channel])));
                    if let Some(image) = texture {
                        let [u, v] = [0, 1].map(|axis| mix(&|i| corner[i].uv[axis]).rem_euclid(1.));
                        let (w, h) = image.dimensions();
                        let texel = image.get_pixel(
                            ((u * w as f32) as u32).min(w - 1),
                            ((v * h as f32) as u32).min(h - 1),
                        );
                        tint *= Vec3::new(linear(texel[0]), linear(texel[1]), linear(texel[2]));
                    }
                    color[cell] = tint * brightness;
                }
            }
        }
    }
    resolve(&depth, &color)
}

/// Average the samples of each pixel to smooth the outline.
fn resolve(depth: &[f32], color: &[Vec3]) -> ColorImage {
    let empty = Vec3::from([BACKGROUND.r(), BACKGROUND.g(), BACKGROUND.b()].map(linear));
    let mut out = ColorImage::filled([SIZE, SIZE], BACKGROUND);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut sum = Vec3::ZERO;
            for sample in 0..FINE * FINE {
                let cell = (y * FINE + sample / FINE) * WIDTH + x * FINE + sample % FINE;
                sum += if depth[cell].is_finite() {
                    color[cell]
                } else {
                    empty
                };
            }
            let [r, g, b] = (sum / (FINE * FINE) as f32).to_array().map(encoded);
            out[(x, y)] = Color32::from_rgb(r, g, b);
        }
    }
    out
}

/// Fit a texture into the tile without stretching it.
pub(super) fn texture(image: &image::DynamicImage) -> ColorImage {
    let small = image.thumbnail(SIZE as u32, SIZE as u32).to_rgba8();
    let mut out = ColorImage::filled([SIZE, SIZE], Color32::TRANSPARENT);
    let (w, h) = small.dimensions();
    let (left, top) = ((SIZE as u32 - w) / 2, (SIZE as u32 - h) / 2);
    for (x, y, pixel) in small.enumerate_pixels() {
        let [r, g, b, a] = pixel.0;
        out[((left + x) as usize, (top + y) as usize)] =
            Color32::from_rgba_unmultiplied(r, g, b, a);
    }
    out
}

/// Peak levels of 16-bit samples over time.
pub(super) fn waveform(samples: &[u8]) -> ColorImage {
    let mut out = ColorImage::filled([SIZE, SIZE], BACKGROUND);
    let middle = SIZE / 2;
    let step = samples.len().div_ceil(SIZE).max(2).next_multiple_of(2);
    for (x, chunk) in samples.chunks(step).take(SIZE).enumerate() {
        let peak = chunk
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| usize::from(i16::from_le_bytes(*s).unsigned_abs()))
            .max()
            .unwrap_or_default();
        let height = peak * (middle - 6) / 32768;
        for y in middle - height..=middle + height {
            out[(x, y)] = Color32::LIGHT_GREEN;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covered(image: &ColorImage) -> usize {
        image.pixels.iter().filter(|c| **c != BACKGROUND).count()
    }

    #[test]
    fn model_preview_is_a_filled_shaded_shape() -> Result<(), Box<dyn std::error::Error>> {
        let bytes = include_bytes!("../../tests/fixtures/Kristal.gltf");
        let mesh = Model::from_glb(&rengine_game::media::embedded(bytes)?)?;
        let image = model(&mesh);
        // Eight triangles used to appear as six separate dots.
        let area = covered(&image);
        assert!((1200..SIZE * SIZE * 3 / 4).contains(&area), "{area}");
        let center = image[(SIZE / 2, SIZE / 2)];
        assert_ne!(center, BACKGROUND);
        let shades: std::collections::BTreeSet<_> =
            image.pixels.iter().map(|c| c.to_array()).collect();
        assert!(shades.len() > 4, "every face has the same shade");
        // The preview keeps a margin on all sides.
        for i in 0..SIZE {
            for edge in [(0, i), (SIZE - 1, i), (i, 0), (i, SIZE - 1)] {
                assert_eq!(image[edge], BACKGROUND);
            }
        }
        Ok(())
    }

    #[test]
    fn a_small_file_cannot_ask_for_endless_drawing() -> Result<(), Box<dyn std::error::Error>> {
        // The same large triangle again and again. The file is shorter than two megabytes.
        const FACES: usize = 300_000;
        let points = "AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAIA/";
        let (data, count) = ("AAEC".repeat(FACES), 3 * FACES);
        let text = format!(
            r#"{{"asset":{{"version":"2.0"}},
            "buffers":[{{"byteLength":{},"uri":"data:application/octet-stream;base64,{points}{data}"}}],
            "bufferViews":[{{"buffer":0,"byteLength":36}},
                {{"buffer":0,"byteOffset":36,"byteLength":{count}}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
                "min":[0,0,0],"max":[1,1,1]}},
                {{"bufferView":1,"componentType":5121,"count":{count},"type":"SCALAR"}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
            "nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}],"scene":0}}"#,
            count + 36
        );
        let mesh = Model::from_glb(&rengine_game::media::embedded(text.as_bytes())?)?;
        let (tell, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || tell.send(covered(&model(&mesh))));
        let patience = std::time::Duration::from_secs(60);
        let area = done.recv_timeout(patience).map_err(|_| "still drawing")?;
        assert!(area > 500, "{area}");
        Ok(())
    }

    #[test]
    fn texture_keeps_its_shape_and_silence_stays_a_line() {
        let wide = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            40,
            10,
            image::Rgba([255, 0, 0, 255]),
        ));
        let tile = texture(&wide);
        assert_eq!(tile[(SIZE / 2, 2)], Color32::TRANSPARENT);
        assert_eq!(tile[(SIZE / 2, SIZE / 2)], Color32::from_rgb(255, 0, 0));
        assert_eq!(covered(&waveform(&[0; 4000])), SIZE);
        let loud: Vec<u8> = (0..4000).flat_map(|_| i16::MIN.to_le_bytes()).collect();
        assert!(covered(&waveform(&loud)) > SIZE * 80);
    }
}
