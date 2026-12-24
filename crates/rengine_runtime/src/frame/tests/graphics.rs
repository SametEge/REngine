//! The way from a click to the renderer, and the same panels on one device after another.

use rengine_render::{SceneRenderer, VIEWPORT_FORMAT, gpu, wgpu};
use rengine_ui::{
    EditorUi,
    graphics::{Command, Level, Quality},
};

use super::*;
use crate::graphics::{Canvas, Viewport, prepare};

#[test]
fn a_click_on_the_graphics_page_reaches_the_renderer_and_the_file() -> Test {
    let dir = tempfile::tempdir()?;
    let mut graphics = Graphics::open(Some(dir.path()));
    let mut a = App::new()?;
    let modifiers = Modifiers::COMMAND;
    let mut settings = key(Key::Comma, true);
    if let Event::Key {
        modifiers: held, ..
    } = &mut settings
    {
        *held = modifiers;
    }
    let raw = RawInput {
        events: vec![settings, key(Key::Comma, false)],
        modifiers,
        ..Default::default()
    };
    a.frame(raw, None);
    a.settle();
    a.click(a.locate("Graphics")?);
    // The page looks for cards on its own as long as nobody has told it any.
    assert_eq!(a.panels.take_graphics_command(), Some(Command::Search));
    let old = Notice::info("The previous card and interface are in use again.");
    a.e.message = Some(old);
    obey(Command::Search, &mut a.e, &mut graphics);
    assert!(a.e.message.is_some(), "nobody has chosen anything");
    assert_eq!(
        graphics.take_search(std::time::Instant::now()),
        Some(vec![])
    );
    graphics.found(vec![]);
    present_settings(&mut a.e, &mut graphics, Instant::now());
    a.settle();
    assert_eq!(a.panels.take_graphics_command(), None);

    a.click(a.locate("Ultra")?);
    let command = a.panels.take_graphics_command().ok_or("no command")?;
    obey(command, &mut a.e, &mut graphics);
    assert_eq!(a.e.message, None, "it was about another card");
    let ultra = Level::Ultra.quality();
    assert_eq!(graphics.settings().quality, ultra);
    present_settings(&mut a.e, &mut graphics, Instant::now());
    a.settle();
    assert_eq!(a.panels.take_graphics_command(), None, "applied once");
    drop(graphics);
    let text = std::fs::read_to_string(dir.path().join("settings/graphics.json"))?;
    let saved: serde_json::Value = serde_json::from_str(&text)?;
    let quality: Quality = serde_json::from_value(saved["quality"].clone())?;
    assert_eq!(quality, ultra);
    assert_eq!(saved.as_object().map(|all| all.len()), Some(1));
    Ok(())
}

#[test]
fn news_about_the_graphics_reach_every_page_once() -> Test {
    let dir = tempfile::tempdir()?;
    let damaged = || -> Test<Graphics> {
        std::fs::create_dir_all(dir.path().join("settings"))?;
        std::fs::write(dir.path().join("settings/graphics.json"), "?")?;
        Ok(Graphics::open(Some(dir.path())))
    };
    let mut session = EditorSession::starter()?;
    let now = Instant::now();
    session.files.view.screen = Page::Editor;
    present_settings(&mut session, &mut damaged()?, now);
    let text = session.message.take().map(|notice| notice.text);
    assert!(text.is_some_and(|text| text.starts_with("Could not read the graphics")));
    assert_eq!(session.files.view.notice, None);
    // The start page has no line for the notices of the editor.
    session.files.view.screen = Page::Welcome;
    let mut graphics = damaged()?;
    present_settings(&mut session, &mut graphics, now);
    let shown = session.files.view.notice.take();
    assert!(shown.is_some_and(|text| text.starts_with("Could not read the graphics")));
    present_settings(&mut session, &mut graphics, now);
    assert_eq!(session.files.view.notice, None);
    // Its own message about a project is more important.
    session.files.view.notice = Some("Project".into());
    present_settings(&mut session, &mut damaged()?, now);
    assert_eq!(session.files.view.notice.as_deref(), Some("Project"));
    Ok(())
}

#[test]
fn input_without_a_picture_is_forgotten_except_for_releases() {
    let at = pos2(5., 5.);
    let mut events = vec![
        key(Key::W, true),
        Event::Text("w".into()),
        Event::PointerMoved(at),
        mouse(at, true),
        key(Key::Delete, true),
        Event::Paste("chair".into()),
        Event::Zoom(2.),
        mouse(at, false),
        key(Key::W, false),
        Event::WindowFocused(false),
        Event::PointerGone,
    ];
    forget_presses(&mut events);
    let rest = [
        mouse(at, false),
        key(Key::W, false),
        Event::WindowFocused(false),
        Event::PointerGone,
    ];
    assert_eq!(events, rest);
    // A key that was held when the device failed is up again, and nothing was typed.
    let context = Context::default();
    let run = |events| {
        let raw = RawInput {
            events,
            ..Default::default()
        };
        let _ = context.run(raw, |_| ());
    };
    run(vec![key(Key::W, true)]);
    assert!(context.input(|input| input.key_down(Key::W)));
    run(events);
    assert!(!context.input(|input| input.key_down(Key::W) || input.pointer.any_click()));
}

/// The editor on a real device, drawn into a texture instead of a window.
struct Stage {
    name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene: SceneRenderer,
    ui: EditorUi,
    viewport: Viewport,
    target: wgpu::Texture,
}

const SIZE: [u32; 2] = [1440, 920];

impl Stage {
    fn open(backends: wgpu::Backends) -> Test<Option<Self>> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&options)) else {
            return Ok(None);
        };
        let descriptor = wgpu::DeviceDescriptor {
            required_features: adapter.features() & gpu::FEATURES,
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
        let quality = rengine_render::Quality::default();
        let samples = gpu::Abilities::of(&adapter).samples;
        let mut scene = SceneRenderer::with_quality(&device, [64; 2], quality, samples)?;
        let (ui, viewport) = prepare(&device, &mut scene, VIEWPORT_FORMAT, quality);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Editor picture"),
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: VIEWPORT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let info = adapter.get_info();
        Ok(Some(Self {
            name: format!("{} {:?}", info.name, info.backend),
            device,
            queue,
            scene,
            ui,
            viewport,
            target,
        }))
    }

    fn draw(&mut self, content: &Content<'_>) -> Test<Vec<u8>> {
        // An error of wgpu panics here, because nothing else asks for it.
        let canvas = Canvas {
            device: &self.device,
            queue: &self.queue,
            scene: &mut self.scene,
            ui: &mut self.ui,
            viewport: &mut self.viewport,
        };
        canvas
            .draw(&self.target.create_view(&Default::default()), SIZE, content)
            .0?;
        let stride = (SIZE[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Editor picture"),
            size: u64::from(stride * SIZE[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            self.target.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let bytes = buffer.slice(..).get_mapped_range();
        let rows = bytes.chunks_exact(stride as usize);
        Ok(rows
            .flat_map(|row| &row[..SIZE[0] as usize * 4])
            .copied()
            .collect())
    }
}

/// Share of pixels that a person could tell apart.
fn difference(a: &[u8], b: &[u8]) -> f64 {
    let pixels = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
    let count = pixels.len() as f64;
    let differs =
        |(a, b): &(&[u8; 4], &[u8; 4])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24);
    pixels.filter(differs).count() as f64 / count
}

/// The next frame of the editor with everything that a device needs for it.
fn pass(a: &mut App, images: &mut Images) -> (egui::FullOutput, [u32; 2]) {
    a.time += 0.04;
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            SIZE.map(|n| n as f32).into(),
        )),
        time: Some(a.time),
        ..Default::default()
    };
    let (output, viewport) = editor_pass(
        &mut a.e,
        &mut a.panels,
        Duration::from_millis(40),
        &a.ctx,
        // Every device calls its first image of the scene like this.
        TextureId::User(0),
        (raw, None),
        &mut a.draws,
    );
    images.store(&output.textures_delta);
    images.free(&output.textures_delta);
    let extent = [viewport.width(), viewport.height()].map(|side| side.round() as u32);
    (output, extent)
}

/// Set `RENGINE_PICTURES` to a folder to look at the results.
#[test]
#[ignore = "requires a native graphics adapter"]
fn another_device_goes_on_with_the_same_picture_of_the_editor() -> Test {
    let mut stages = vec![];
    for backends in [
        wgpu::Backends::VULKAN,
        wgpu::Backends::DX12,
        wgpu::Backends::METAL,
    ] {
        stages.extend(Stage::open(backends)?);
    }
    let (first, others) = stages.split_first_mut().ok_or("no graphics adapter")?;
    let mut a = App::new()?;
    // A new context hands out every image again, like at the start of the editor.
    a.ctx = Context::default();
    let mut images = Images::default();
    let mut frame = |a: &mut App, stages: &mut [&mut Stage], plain, quality| {
        let mut pictures = vec![];
        let (output, extent) = pass(a, &mut images);
        let panels = a.ctx.tessellate(output.shapes, output.pixels_per_point);
        for stage in stages {
            let content = Content {
                session: &a.e,
                instances: &a.draws,
                plain,
                extent,
                panels: &panels,
                pixels_per_point: output.pixels_per_point,
                images: &output.textures_delta,
                quality,
            };
            pictures.push(stage.draw(&content)?);
        }
        if let Some(folder) = std::env::var_os("RENGINE_PICTURES") {
            let folder = Path::new(&folder);
            for (n, picture) in pictures.iter().enumerate() {
                let path = folder.join(format!("{}-{n}.png", a.ctx.cumulative_pass_nr()));
                image::save_buffer(path, picture, SIZE[0], SIZE[1], image::ColorType::Rgba8)?;
            }
        }
        Test::Ok((pictures, images.clone()))
    };
    let usual = rengine_render::Quality::default();
    for _ in 0..6 {
        frame(&mut a, &mut [&mut *first], false, usual)?;
    }
    for other in others {
        // The other device starts in the middle, when egui has sent all images long ago.
        let (_, copies) = frame(&mut a, &mut [&mut *first], false, usual)?;
        copies.restore(&mut other.ui.renderer, &other.device, &other.queue);
        let (pictures, _) = frame(&mut a, &mut [&mut *first, &mut *other], false, usual)?;
        let share = difference(&pictures[0], &pictures[1]);
        println!("{} and {}: {:.3} %", first.name, other.name, share * 100.);
        assert!(share < 0.01, "{share}");
    }
    // A lighter picture keeps the panels, and without the scene only its place changes.
    let (sharp, _) = frame(&mut a, &mut [&mut *first], false, usual)?;
    let low = rengine_render::Quality {
        scale: 59,
        samples: 1,
        ..usual
    };
    // The shaders for it are compiled beside the frames.
    let begin = Instant::now();
    while first.scene.quality() != low {
        frame(&mut a, &mut [&mut *first], false, low)?;
        assert!(begin.elapsed() < Duration::from_secs(60), "no shaders");
    }
    let (light, _) = frame(&mut a, &mut [&mut *first], false, low)?;
    let (plain, _) = frame(&mut a, &mut [&mut *first], true, low)?;
    let softer = difference(&sharp[0], &light[0]);
    println!("lighter picture: {:.3} %", softer * 100.);
    assert!(softer > 0. && softer < 0.1, "{softer}");
    let viewport = a.viewport.expand(1.);
    let outside = |picture: &[u8]| {
        let mut picture = picture.to_vec();
        for (n, pixel) in picture.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (n % SIZE[0] as usize, n / SIZE[0] as usize);
            if viewport.contains(pos2(x as f32, y as f32)) {
                *pixel = [0; 4];
            }
        }
        picture
    };
    assert_eq!(difference(&outside(&sharp[0]), &outside(&plain[0])), 0.);
    Ok(())
}

/// The first pictures of the window, long before the driver of the card is ready.
#[cfg(windows)]
#[test]
fn the_processor_shows_the_panels_before_any_device_draws() -> Test {
    use rengine_canvas::{Canvas, Painter};
    const SIDE: [usize; 2] = [900, 540];
    let mut graphics = Graphics::open(None);
    graphics.painted(true);
    graphics.begin();
    let mut session = EditorSession::starter()?;
    let mut panels = Panels::default();
    let context = Context::default();
    let (mut painter, mut canvas) = (Painter::default(), Canvas::default());
    let mut show = |session: &mut EditorSession, graphics: &mut Graphics| {
        present_settings(session, graphics, Instant::now());
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 540.))),
            ..Default::default()
        };
        let (output, viewport) = editor_pass(
            session,
            &mut panels,
            Duration::from_millis(40),
            &context,
            NO_SCENE,
            (raw, None),
            &mut vec![],
        );
        canvas.reset(SIDE[0], SIDE[1]);
        let shapes = context.tessellate(output.shapes, 1.);
        painter.paint(&mut canvas, &output.textures_delta, &shapes, 1.);
        // Bright pixels are texts and symbols. The panels themselves are dark.
        let bright = |area: Rect| {
            let inside = |n: usize| area.contains(pos2((n % SIDE[0]) as f32, (n / SIDE[0]) as f32));
            let pixels = canvas.pixels.iter().enumerate();
            pixels.filter(|(n, p)| inside(*n) && p.g() > 110).count()
        };
        let header = bright(Rect::from_min_max(pos2(0., 0.), pos2(900., 44.)));
        let middle = Rect::from_center_size(viewport.center(), vec2(300., 60.));
        (header, bright(middle))
    };
    // The first frames settle the sizes of the panels.
    show(&mut session, &mut graphics);
    let (header, middle) = show(&mut session, &mut graphics);
    assert!(header > 300, "no header: {header}");
    // The explanation leaves with the first device. The handles of the selection stay.
    graphics.painted(false);
    let (_, handles) = show(&mut session, &mut graphics);
    assert!(
        middle > handles + 200,
        "nothing explains the empty view: {middle} and {handles}"
    );
    Ok(())
}
