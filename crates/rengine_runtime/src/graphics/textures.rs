//! Copies of the images that the interface keeps on the graphics card.
//!
//! egui hands out every image once. Another device needs all of them again.

use std::{collections::BTreeMap, sync::Arc};

use egui::{ColorImage, ImageData, TextureId, TextureOptions, TexturesDelta, epaint::ImageDelta};
use rengine_render::wgpu;
use rengine_ui::egui_wgpu;

/// Latest content of every image.
#[derive(Clone, Default)]
pub(crate) struct Images(BTreeMap<TextureId, (Arc<ColorImage>, TextureOptions)>);

impl Images {
    /// Note the changes of a pass. This does not touch the device, so it cannot fail.
    pub fn store(&mut self, delta: &TexturesDelta) {
        for (id, change) in &delta.set {
            let ImageData::Color(image) = &change.image;
            if let Some(at) = change.pos {
                if let Some((whole, options)) = self.0.get_mut(id) {
                    *options = change.options;
                    patch(Arc::make_mut(whole), image, at);
                }
            } else {
                self.0.insert(*id, (Arc::clone(image), change.options));
            }
        }
    }

    /// Forget images after the last frame that used them.
    pub fn free(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.0.remove(id);
        }
    }

    /// Upload the changes of a pass to a device that has everything before them.
    pub fn update(
        renderer: &mut egui_wgpu::Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        delta: &TexturesDelta,
    ) {
        for (id, change) in &delta.set {
            if change.pos.is_some() && renderer.texture(id).is_none() {
                // The whole image was too large for this device.
                continue;
            }
            upload(renderer, device, queue, *id, change);
        }
    }

    /// Upload every image to a new device.
    pub fn restore(
        &self,
        renderer: &mut egui_wgpu::Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) {
        for (id, (image, options)) in &self.0 {
            let whole = ImageDelta::full(Arc::clone(image), *options);
            upload(renderer, device, queue, *id, &whole);
        }
    }
}

/// Upload an image, unless the device cannot hold it. egui leaves missing images out.
fn upload(
    renderer: &mut egui_wgpu::Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    id: TextureId,
    change: &ImageDelta,
) {
    let limit = device.limits().max_texture_dimension_2d as usize;
    if change.image.width().max(change.image.height()) <= limit {
        renderer.update_texture(device, queue, id, change);
    } else {
        renderer.free_texture(&id);
    }
}

fn patch(whole: &mut ColorImage, part: &ColorImage, [x, y]: [usize; 2]) {
    let (width, stride) = (part.size[0], whole.size[0]);
    if width == 0 {
        return;
    }
    let below = whole.pixels.chunks_exact_mut(stride.max(1)).skip(y);
    for (to, from) in below.zip(part.pixels.chunks_exact(width)) {
        if let Some(to) = to.get_mut(x..x + width) {
            to.copy_from_slice(from);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    fn delta(set: Vec<(TextureId, ImageDelta)>, free: Vec<TextureId>) -> TexturesDelta {
        TexturesDelta { set, free }
    }

    fn plain(size: [usize; 2], color: Color32) -> ColorImage {
        ColorImage::filled(size, color)
    }

    const ID: TextureId = TextureId::Managed(3);

    #[test]
    fn partial_changes_end_up_in_the_copy() {
        let mut images = Images::default();
        let whole = ImageDelta::full(plain([4, 3], Color32::BLACK), TextureOptions::LINEAR);
        let part = ImageDelta::partial(
            [1, 1],
            plain([2, 2], Color32::WHITE),
            TextureOptions::NEAREST,
        );
        images.store(&delta(vec![(ID, whole), (ID, part)], vec![]));
        let (image, options) = &images.0[&ID];
        assert_eq!(*options, TextureOptions::NEAREST);
        let white: Vec<_> = (image.pixels.iter())
            .enumerate()
            .filter_map(|(n, p)| (*p == Color32::WHITE).then_some(n))
            .collect();
        assert_eq!(white, [5, 6, 9, 10]);
        // A change of something unknown or outside of the image is harmless.
        let stray = |at| ImageDelta::partial(at, plain([2, 2], Color32::RED), Default::default());
        images.store(&delta(
            vec![(TextureId::Managed(9), stray([0, 0])), (ID, stray([3, 2]))],
            vec![],
        ));
        assert!(!images.0.contains_key(&TextureId::Managed(9)));
        assert!(!images.0[&ID].0.pixels.contains(&Color32::RED));
        images.free(&delta(vec![], vec![ID]));
        assert!(images.0.is_empty());
    }

    #[test]
    fn a_new_device_gets_the_same_images_as_the_old_one() -> Result<(), &'static str> {
        // Everything that egui itself sends: the font, its growth and an image of a panel.
        let context = egui::Context::default();
        let mut images = Images::default();
        let mut expected: BTreeMap<TextureId, ColorImage> = BTreeMap::new();
        let mut handle = None;
        for pass in 0..4_u8 {
            let output = context.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label(format!("Pass {pass} · ğüşiöç {}", char::from(b'a' + pass)));
                    ui.heading(format!("{pass}{pass}"));
                });
                if pass == 1 {
                    let image = plain([5, 5], Color32::BLUE);
                    handle = Some(ctx.load_texture("logo", image, Default::default()));
                }
                if pass == 3 {
                    handle = None;
                }
            });
            for (id, change) in &output.textures_delta.set {
                let ImageData::Color(image) = &change.image;
                match change.pos {
                    None => drop(expected.insert(*id, (**image).clone())),
                    Some([x, y]) => {
                        let whole = expected.get_mut(id).ok_or("a change without an image")?;
                        for row in 0..image.height() {
                            for column in 0..image.width() {
                                whole[(x + column, y + row)] = image[(column, row)];
                            }
                        }
                    }
                }
            }
            images.store(&output.textures_delta);
            images.free(&output.textures_delta);
            for id in &output.textures_delta.free {
                expected.remove(id);
            }
            assert_eq!(images.0.len(), expected.len());
            for (id, (image, _)) in &images.0 {
                assert_eq!(image.pixels, expected[id].pixels, "{id:?} in pass {pass}");
            }
        }
        assert_eq!((handle.is_none(), expected.len()), (true, 1));
        Ok(())
    }
}
