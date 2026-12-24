//! Pictures of whole scenes.
//!
//! Windows can draw on the processor without any graphics card, so these tests always run
//! there. Other systems need a driver, for example lavapipe.

use std::error::Error;

use super::*;
use crate::gpu::{self, Fault, Started};

const SIZE: [u32; 2] = [256, 192];

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// One open device and the camera of the scene below.
struct Studio {
    gpu: Started,
    camera: Mat4,
}

impl Studio {
    /// Draws on the processor on Windows and on any available device elsewhere.
    fn open(quality: Quality) -> Outcome<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: if cfg!(windows) {
                wgpu::Backends::DX12
            } else {
                wgpu::Backends::all()
            },
            ..Default::default()
        });
        let options = wgpu::RequestAdapterOptions {
            force_fallback_adapter: cfg!(windows),
            ..Default::default()
        };
        let adapter = pollster::block_on(instance.request_adapter(&options))?;
        Self::with(&adapter, quality)
    }

    fn with(adapter: &wgpu::Adapter, quality: Quality) -> Outcome<Self> {
        let perspective = glam::camera::rh::proj::directx::perspective;
        let look_at = glam::camera::rh::view::look_at_mat4;
        Ok(Self {
            gpu: pollster::block_on(gpu::start(adapter, quality))?,
            camera: perspective(0.8, 4. / 3., 0.1, 100.)
                * look_at(Vec3::new(3.1, 2.6, 5.2), Vec3::new(0., 0.4, 0.), Vec3::Y),
        })
    }

    /// A second renderer on the same device that never drew anything before.
    fn renderer(&self, quality: Quality) -> Outcome<SceneRenderer> {
        let samples = self.gpu.abilities.samples.clone();
        let renderer = SceneRenderer::with_quality(&self.gpu.device, SIZE, quality, samples)?;
        Ok(renderer)
    }

    /// Draw and fail on anything that the device reports.
    fn draw(&self, renderer: &mut SceneRenderer, objects: &[Instance]) -> Outcome<Vec<u8>> {
        let gpu = &self.gpu;
        gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pixels = readback(renderer, &gpu.device, &gpu.queue, self.camera, objects)?;
        gpu.health.check()?;
        Ok(pixels)
    }
}

/// Three shapes on the ground. The one in the middle is selected.
fn objects() -> Vec<Instance> {
    let object = |shape, x: f32, turn: f32, color, selected| Instance {
        texture: None,
        shape,
        transform: Transform {
            translation: [x, 0.5, 0.2 * x],
            rotation: Quat::from_rotation_y(turn).to_array(),
            scale: [1.; 3],
        },
        color,
        selected,
    };
    vec![
        object(Shape::Cone, -1.5, 0., [0.2, 0.7, 0.3], false),
        object(Shape::Cube, 0., 0.6, [0.95, 0.35, 0.12], true),
        object(Shape::Sphere, 1.5, 0., [0.3, 0.4, 0.95], false),
    ]
}

fn pixels(picture: &[u8]) -> impl Iterator<Item = &[u8; 4]> {
    picture.as_chunks::<4>().0.iter()
}

/// Mean squared difference per color channel.
fn error(a: &[u8], b: &[u8]) -> f64 {
    let square = |(a, b): (&u8, &u8)| f64::from(a.abs_diff(*b)).powi(2);
    a.iter().zip(b).map(square).sum::<f64>() / a.len() as f64
}

/// The green ground has little blue and the red cube little of the rest.
fn darker(a: &[u8; 4], b: &[u8; 4]) -> bool {
    a.iter().zip(b).any(|(a, b)| a.saturating_add(6) < *b)
}

fn outline(picture: &[u8]) -> usize {
    let cyan = |p: &&[u8; 4]| p[0] < 130 && p[1] > 200 && p[2] > 225;
    pixels(picture).filter(cyan).count()
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn every_quality_shows_the_same_scene() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let scene = objects();
    let full = Quality::default();
    let mut renderer = studio.renderer(full)?;
    let reference = studio.draw(&mut renderer, &scene)?;
    assert!(pixels(&reference).all(|pixel| pixel[3] == 255));
    let stroke = outline(&reference);
    assert!(stroke > 100, "the selection has no outline");
    let mut errors = BTreeMap::new();
    for (name, scale, upscaler, samples) in [
        ("half bilinear", 50, Upscaler::Bilinear, 4),
        ("half fsr", 50, Upscaler::Fsr1, 4),
        ("performance", 59, Upscaler::Fsr1, 4),
        ("most bilinear", 77, Upscaler::Bilinear, 4),
        ("most fsr", 77, Upscaler::Fsr1, 4),
        ("hard edges", 100, Upscaler::Fsr1, 1),
        ("small hard edges", 67, Upscaler::Fsr1, 1),
        ("soft edges", 100, Upscaler::Fsr1, 8),
    ] {
        let quality = Quality {
            scale,
            upscaler,
            samples,
            ..full
        };
        renderer.set_quality(&studio.gpu.device, quality);
        assert_eq!(renderer.inner(), quality.inner(SIZE));
        let picture = studio.draw(&mut renderer, &scene)?;
        assert!(pixels(&picture).all(|pixel| pixel[3] == 255), "{name}");
        let difference = error(&picture, &reference);
        let width = outline(&picture);
        eprintln!("{name}: error {difference:.2}, outline {width} of {stroke} pixels");
        errors.insert(name, difference);
    }
    // Going back restores every pixel.
    renderer.set_quality(&studio.gpu.device, full);
    assert!(studio.draw(&mut renderer, &scene)? == reference);
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn work_kept_from_the_last_frame_changes_no_pixel() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let gpu = &studio.gpu;
    let mut renderer = studio.renderer(Quality::default())?;
    renderer.set_timing(&gpu.device, &gpu.queue, true);
    let (character, triangle) = (EntityUid::generate(), EntityUid::generate());
    let model = Arc::new(Model::character_from_glb(include_bytes!(
        "../../../rengine_assets/tests/fixtures/trail-bot.glb"
    ))?);
    let mut models = BTreeMap::from([(character, Arc::clone(&model))]);
    let mut walker = objects()[0];
    walker.shape = Shape::Mesh(character);
    walker.transform.translation = [-0.6, 0.875, 1.2];
    walker.transform.scale = model.size();
    let mut scene = objects();
    scene.push(walker);
    let mut lighting = Lighting::default();
    let mut quality = Quality::default();
    let mut pose = rengine_assets::Locomotion::default();
    let mut last = vec![];
    for step in [
        "start",
        "nothing",
        "select",
        "color",
        "move",
        "walk",
        "swap",
        "sun",
        "less shadow",
        "no shadow",
        "move without shadow",
        "shadow again",
        "remove",
        "other model",
        "nothing again",
    ] {
        match step {
            "select" => scene[0].selected = true,
            "color" => scene[1].color = [0.9, 0.9, 0.2],
            "move" => scene[2].transform.translation[1] = 1.4,
            "walk" => (0..20).for_each(|_| pose.advance(1. / 60., 1.6, false)),
            // The upload stays the same, but another shape casts one of the shadows.
            "swap" => scene[1].shape = Shape::Sphere,
            "sun" => lighting.azimuth_degrees += 40.,
            "less shadow" => quality.shadows = Shadows::Low,
            "no shadow" => quality.shadows = Shadows::Off,
            "move without shadow" => scene[1].transform.translation[0] = 0.4,
            "shadow again" => quality.shadows = Shadows::High,
            "remove" => {
                scene.remove(1);
            }
            "other model" => {
                models.insert(triangle, Arc::new(textured_triangle()?));
                scene[0].shape = Shape::Mesh(triangle);
            }
            _ => {}
        }
        let mut fresh = studio.renderer(quality)?;
        renderer.set_quality(&gpu.device, quality);
        for renderer in [&mut renderer, &mut fresh] {
            renderer.set_lighting(lighting);
            renderer.sync_models(&gpu.device, &gpu.queue, &models)?;
            renderer.animate(&gpu.queue, character, pose)?;
        }
        let kept = studio.draw(&mut renderer, &scene)?;
        let expected = studio.draw(&mut fresh, &scene)?;
        assert!(
            kept == expected,
            "a fresh renderer draws `{step}` differently"
        );
        assert_eq!(
            kept == last,
            step.starts_with("nothing"),
            "`{step}` must be visible"
        );
        last = kept;
    }
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn an_unchanged_shadow_map_is_drawn_once() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let gpu = &studio.gpu;
    if !gpu.abilities.timing {
        eprintln!("This driver cannot measure passes.");
        return Ok(());
    }
    let mut renderer = studio.renderer(Quality::default())?;
    assert_eq!(renderer.timing(), None);
    renderer.set_timing(&gpu.device, &gpu.queue, true);
    let mut scene = objects();
    // Each measurement is read some frames later.
    let settle = |renderer: &mut SceneRenderer, scene: &mut [Instance], turn: f32| {
        for _ in 0..8 {
            scene[1].transform.translation[0] += turn;
            studio.draw(renderer, scene)?;
        }
        Ok::<_, Box<dyn Error>>(renderer.timing().ok_or("no measurement arrived")?)
    };
    let moving = settle(&mut renderer, &mut scene, 0.01)?;
    let still = settle(&mut renderer, &mut scene, 0.)?;
    eprintln!("moving: {moving:?}, still: {still:?}");
    assert!(moving.shadows > 0. && moving.scene > 0. && moving.finish > 0.);
    assert!(still.shadows == 0. && still.scene > 0. && still.total() > still.scene);
    renderer.set_timing(&gpu.device, &gpu.queue, false);
    assert_eq!(renderer.timing(), None);
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn shadows_can_be_reduced_and_switched_off() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let scene = objects();
    let picture = |shadows| {
        let quality = Quality {
            shadows,
            ..Quality::default()
        };
        studio.draw(&mut studio.renderer(quality)?, &scene)
    };
    let bright = picture(Shadows::Off)?;
    let mut counts = vec![];
    for shadows in [Shadows::Low, Shadows::Medium, Shadows::High] {
        let shaded = picture(shadows)?;
        let pairs = pixels(&shaded).zip(pixels(&bright));
        let darker = pairs.filter(|(a, b)| darker(a, b)).count();
        // Shadows only take light away.
        let brighter = |(a, b): (&[u8; 4], &[u8; 4])| a[1] > b[1].saturating_add(1);
        assert!(!pixels(&shaded).zip(pixels(&bright)).any(brighter));
        counts.push(darker);
    }
    eprintln!("shaded pixels: {counts:?}");
    // The sun stands high. The next test knows where the shadow has to be.
    let (least, most) = (counts.iter().min(), counts.iter().max());
    assert!(least > Some(&500) && most < least.map(|n| n * 11 / 10).as_ref());
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn a_shadow_lies_where_the_ball_hides_the_sun() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let ball = &objects()[2..];
    let center = Vec3::from(ball[0].transform.translation);
    let sun = Vec3::from(Frame::new(studio.camera, ball, true, Lighting::default())?.sun);
    let hits = |from: Vec3, direction: Vec3| {
        let along = (center - from).dot(direction);
        along > 0. && (center - from).length_squared() - along * along < 0.25
    };
    // Can this place on the ground see the sun? None where the camera sees something else.
    let inverse = studio.camera.inverse();
    let [width, height] = SIZE.map(|side| side as f32);
    let shade: Vec<_> = (0..SIZE[0] * SIZE[1])
        .map(|i| {
            let x = ((i % SIZE[0]) as f32 + 0.5) / width * 2. - 1.;
            let y = 1. - ((i / SIZE[0]) as f32 + 0.5) / height * 2.;
            let eye = inverse.project_point3(Vec3::new(x, y, 0.));
            let view = (inverse.project_point3(Vec3::new(x, y, 1.)) - eye).normalize();
            let ground = eye - view * (eye.y / view.y);
            (view.y < 0. && !hits(eye, view)).then(|| hits(ground, sun))
        })
        .collect();
    assert!(shade.iter().filter(|shade| **shade == Some(true)).count() > 100);
    // A pixel at an edge can show both sides.
    let row = SIZE[0] as usize;
    let edge = |i: usize| {
        let around = [row + 1, row, row - 1, 1];
        around.iter().any(|&step| {
            let near = |place| shade.get(place).is_some_and(|other| *other != shade[i]);
            near(i.wrapping_sub(step)) || near(i + step)
        })
    };
    let picture = |shadows| {
        let quality = Quality {
            shadows,
            ..Quality::default()
        };
        studio.draw(&mut studio.renderer(quality)?, ball)
    };
    let bright = picture(Shadows::Off)?;
    for shadows in [Shadows::Low, Shadows::Medium, Shadows::High] {
        let shaded = picture(shadows)?;
        for (i, (a, b)) in pixels(&shaded).zip(pixels(&bright)).enumerate() {
            let right = shade[i].is_none_or(|shade| shade == darker(a, b));
            assert!(right || edge(i), "{shadows:?}: {:?}", (i % row, i / row));
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn viewports_of_any_size_draw_with_every_quality() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let device = &studio.gpu.device;
    let mut renderer = studio.renderer(Quality::default())?;
    for (scale, upscaler, samples) in [
        (100, Upscaler::Fsr1, 4),
        (50, Upscaler::Fsr1, 4),
        (73, Upscaler::Fsr1, 1),
        (50, Upscaler::Bilinear, 4),
    ] {
        let before = renderer.view().clone();
        renderer.set_quality(
            device,
            Quality {
                scale,
                upscaler,
                samples,
                ..Quality::default()
            },
        );
        assert!(renderer.view() == &before, "the interface keeps this view");
        for [width, height] in [[1, 1], [2, 3], [1, 200], [333, 7], [200, 150]] {
            renderer.resize(device, width, height);
            assert_eq!(renderer.size(), [width, height]);
            let texture = renderer.view().texture();
            assert_eq!([texture.width(), texture.height()], [width, height]);
            let picture = studio.draw(&mut renderer, &objects())?;
            assert!(pixels(&picture).all(|pixel| pixel[3] == 255));
        }
    }
    // Nothing to draw is a scene as well.
    renderer.resize(device, 64, 64);
    studio.draw(&mut renderer, &[])?;
    // More than the device allows is cut off.
    renderer.set_quality(device, Quality::default());
    let limit = device.limits().max_texture_dimension_2d;
    renderer.resize(device, u32::MAX, 0);
    assert_eq!(renderer.size(), [limit, 1]);
    studio.gpu.health.check()?;
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn a_device_that_disappears_is_a_fault_and_the_next_one_draws() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let mut renderer = studio.renderer(Quality::default())?;
    let before = studio.draw(&mut renderer, &objects())?;
    let gpu = &studio.gpu;
    gpu.device.destroy();
    // Whatever the driver does now, the thread survives and the fault is known.
    for _ in 0..3 {
        let frame = gpu
            .health
            .guard(|| studio.draw(&mut renderer, &objects()).is_ok());
        assert_ne!(frame, Ok(true), "a lost device cannot draw");
        renderer.resize(&gpu.device, 100, 80);
        renderer.set_quality(
            &gpu.device,
            Quality {
                scale: 50,
                ..Quality::default()
            },
        );
    }
    assert!(matches!(gpu.health.check(), Err(Fault::Lost(_))));
    drop(renderer);
    let next = Studio::open(Quality::default())?;
    let mut renderer = next.renderer(Quality::default())?;
    assert!(next.draw(&mut renderer, &objects())? == before);
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn own_memory_on_the_card_is_counted() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let device = &studio.gpu.device;
    let used = || crate::memory::allocated(device);
    let Some(before) = used() else {
        eprintln!("This interface does not count memory.");
        return Ok(());
    };
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8 << 20,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let during = used().ok_or("the count disappeared")?;
    assert!((8 << 20..16 << 20).contains(&(during - before)));
    drop(buffer);
    device.poll(wgpu::PollType::Poll)?;
    assert!(used() < Some(during));
    // The smaller picture and shadow map free memory.
    let mut renderer = studio.renderer(Quality::default())?;
    let full = used().ok_or("the count disappeared")?;
    renderer.set_quality(
        device,
        Quality {
            scale: 50,
            samples: 1,
            shadows: Shadows::Low,
            ..Quality::default()
        },
    );
    device.poll(wgpu::PollType::Poll)?;
    assert!(used() < Some(full - (8 << 20)));
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn shaders_for_a_smaller_picture_can_be_compiled_beside_the_frames() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let device = &studio.gpu.device;
    let mut renderer = studio.renderer(Quality::default())?;
    let half = Quality {
        scale: 50,
        ..Quality::default()
    };
    assert!(renderer.precompile(device, Quality::default()).is_none());
    let compile = renderer
        .precompile(device, half)
        .ok_or("nothing to compile")?;
    let worker = std::thread::spawn(compile);
    let before = studio.draw(&mut renderer, &objects())?;
    worker.join().map_err(|_| "the worker panicked")?;
    assert!(renderer.precompile(device, half).is_none());
    // Compiled shaders alone change nothing.
    assert!(studio.draw(&mut renderer, &objects())? == before);
    renderer.set_quality(device, half);
    let after = studio.draw(&mut renderer, &objects())?;
    assert!(after == studio.draw(&mut studio.renderer(half)?, &objects())?);
    Ok(())
}

#[test]
#[cfg_attr(not(windows), ignore = "requires a graphics driver")]
fn changes_of_size_and_quality_leave_nothing_on_the_card() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let device = &studio.gpu.device;
    let mut renderer = studio.renderer(Quality::default())?;
    let settled = |renderer: &mut SceneRenderer| {
        renderer.set_quality(device, Quality::default());
        renderer.resize(device, SIZE[0], SIZE[1]);
        studio.draw(renderer, &objects())?;
        // Textures end with the last picture that uses them.
        for _ in 0..3 {
            device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })?;
        }
        Ok::<_, Box<dyn Error>>(crate::memory::allocated(device))
    };
    // The upscaler stays after its first use.
    let half = Quality {
        scale: 50,
        ..Quality::default()
    };
    renderer.set_quality(device, half);
    studio.draw(&mut renderer, &objects())?;
    let before = settled(&mut renderer)?;
    for step in 0..48_u8 {
        let quality = Quality {
            scale: 50 + step,
            upscaler: [Upscaler::Fsr1, Upscaler::Bilinear][usize::from(step % 2)],
            samples: [1, 2, 4, 8][usize::from(step % 4)],
            shadows: [Shadows::Off, Shadows::Low, Shadows::High][usize::from(step % 3)],
            ..Quality::default()
        };
        renderer.set_quality(device, quality);
        renderer.resize(device, 200 + u32::from(step), 150);
        studio.draw(&mut renderer, &objects())?;
    }
    assert_eq!(settled(&mut renderer)?, before);
    Ok(())
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn every_card_draws_the_picture_of_the_processor() -> Outcome {
    let studio = Studio::open(Quality::default())?;
    let expected = studio.draw(&mut studio.renderer(Quality::default())?, &objects())?;
    let instance = wgpu::Instance::default();
    let mut tried = 0;
    for adapter in instance.enumerate_adapters(wgpu::Backends::all()) {
        let info = adapter.get_info();
        let name = format!("{} with {}", info.name, info.backend);
        let studio =
            Studio::with(&adapter, Quality::default()).map_err(|e| format!("{name}: {e}"))?;
        let mut renderer = studio.renderer(Quality::default())?;
        let picture = studio.draw(&mut renderer, &objects())?;
        let difference = error(&picture, &expected);
        eprintln!("{name}: error {difference:.2}, {:?}", studio.gpu.abilities);
        assert!(difference < 12., "{name} draws another picture");
        for &samples in &studio.gpu.abilities.samples {
            for scale in [100, 59] {
                renderer.set_quality(
                    &studio.gpu.device,
                    Quality {
                        samples,
                        scale,
                        shadows: Shadows::High,
                        ..Quality::default()
                    },
                );
                assert_eq!(renderer.quality().samples, samples);
                let picture = studio.draw(&mut renderer, &objects())?;
                let difference = error(&picture, &expected);
                eprintln!("  {samples} samples, {scale} %: error {difference:.2}");
                assert!(difference < 60., "{name} draws another picture");
            }
        }
        tried += 1;
    }
    assert!(tried > 0, "no graphics driver found");
    Ok(())
}
