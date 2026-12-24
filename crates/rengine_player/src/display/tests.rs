//! Pictures of the game without a window.

use std::{collections::BTreeMap, error::Error, sync::mpsc, time::Duration};

use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};
use rengine_game::{course, package::Package};
use rengine_render::{SceneRenderer, wgpu};

use super::Painter;
use crate::screen::Screen;

const SIZE: [u32; 2] = [1280, 720];

struct Canvas {
    painter: Painter,
    texture: wgpu::Texture,
    context: Context,
}

impl Canvas {
    /// Draw one frame and read its pixels. They also become a file in the folder `PICTURES`
    /// for a look by eye.
    fn picture(
        &mut self,
        name: &str,
        game: Option<&mut Screen>,
        events: Vec<Event>,
    ) -> Result<Vec<[u8; 3]>, Box<dyn Error>> {
        let size = vec2(SIZE[0] as f32, SIZE[1] as f32);
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let (device, queue) = (self.painter.device.clone(), self.painter.queue.clone());
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let view = self.texture.create_view(&Default::default());
        let tick = Duration::from_millis(17);
        self.painter.paint(&self.context, raw, game, tick, &view)?;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Picture"),
            size: u64::from(SIZE[0] * SIZE[1] * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE[0] * 4),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        queue.submit([encoder.finish()]);
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(error.into());
        }
        let (sender, ready) = mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })?;
        ready.recv_timeout(Duration::from_secs(1))??;
        let bytes = buffer.slice(..).get_mapped_range();
        let pixels = bytes.as_chunks::<4>().0.iter();
        let pixels: Vec<_> = pixels.map(|[r, g, b, _]| [*r, *g, *b]).collect();
        if let Some(folder) = std::env::var_os("PICTURES") {
            let mut file = format!("P6 {} {} 255\n", SIZE[0], SIZE[1]).into_bytes();
            file.extend(pixels.iter().flatten());
            let path = std::path::Path::new(&folder).join(format!("{name}.ppm"));
            std::fs::write(path, file)?;
        }
        Ok(pixels)
    }
}

/// How many pixels have this colour. A picture may be dithered by one step.
fn count(pixels: &[[u8; 3]], color: [u8; 3]) -> usize {
    let near = |pixel: &&[u8; 3]| pixel.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 1);
    pixels.iter().filter(near).count()
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn native_gpu_pictures_of_the_game() -> Result<(), Box<dyn Error>> {
    let gpu = wgpu::Instance::default();
    let adapter = pollster::block_on(gpu.request_adapter(&Default::default()))?;
    eprintln!("Testing the game on {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Window"),
        size: wgpu::Extent3d {
            width: SIZE[0],
            height: SIZE[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let renderer = SceneRenderer::new(&device, 1, 1)?;
    let mut canvas = Canvas {
        painter: Painter::new(device, queue, format, renderer),
        texture,
        context: Context::default(),
    };
    canvas.painter.fit(SIZE);
    let mut screen = Screen::new(Package {
        title: "Kristal Avı".into(),
        turkish: true,
        scene: course::build(3, true)?,
        flames: vec![],
        models: BTreeMap::new(),
        images: BTreeMap::new(),
        clips: BTreeMap::new(),
    })?;

    let loading = canvas.picture("1-loading", None, vec![])?;
    let playing = canvas.picture("2-playing", Some(&mut screen), vec![])?;
    let changed = loading.iter().zip(&playing).filter(|(a, b)| a != b).count();
    assert!(changed * 2 > playing.len(), "only {changed} pixels changed");
    // The sun gives every face its own shade, so an empty or flat picture has few colours.
    let colors: std::collections::BTreeSet<_> = playing.iter().collect();
    assert!(colors.len() > 200, "only {} colours", colors.len());
    // The score is the only bright thing in its corner.
    let corner = |pixels: &[[u8; 3]]| {
        let rows = pixels.chunks(SIZE[0] as usize).take(60);
        let corner = rows.flat_map(|row| &row[..200]);
        corner.filter(|pixel| pixel[2] > 160).count()
    };
    assert_eq!(corner(&loading), 0);
    assert!(corner(&playing) > 100, "no score");

    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let menu = canvas.picture("3-menu", Some(&mut screen), vec![escape])?;
    let panel = [14, 20, 35];
    assert!(count(&playing, panel) < 1000);
    assert!(count(&menu, panel) > 20_000, "{}", count(&menu, panel));
    Ok(())
}
