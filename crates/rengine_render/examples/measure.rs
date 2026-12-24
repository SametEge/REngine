//! Renderer benchmark: the same scene, camera and size for every build, card, graphics API
//! and quality.
//!
//! ```text
//! cargo run --release -p rengine_render --example measure -- --scene MyGame/scene.json --backend vulkan
//! ```
//!
//! Frames are drawn without a limit, so the numbers show the cost of a frame and not the
//! refresh rate of the monitor. Nothing appears on the screen: the finished picture is copied
//! into a texture of the same size. `--window true` shows it in a real window instead, which
//! adds the cost of the desktop. One line of JSON is printed at the end.

use std::{
    collections::VecDeque,
    error::Error,
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use glam::{Mat4, Quat, Vec3, camera::rh};
use rengine_core::{ProjectSnapshot, Shape};
use rengine_render::{
    Instance, Quality, SceneRenderer, Shadows, Timing, Upscaler, VIEWPORT_FORMAT,
    gpu::{Abilities, FEATURES},
    memory, wgpu,
};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId, WindowLevel},
};

type Fail = Box<dyn Error>;

/// Time for pipelines, clocks and the desktop compositor to settle.
const WARM_UP: Duration = Duration::from_millis(1500);
/// Pictures whose GPU time can be in flight at once.
const SLOTS: usize = 8;
/// Pictures that a window keeps in flight.
const LATENCY: usize = 2;

struct Options {
    label: String,
    scene: PathBuf,
    backend: wgpu::Backends,
    adapter: String,
    size: [u32; 2],
    seconds: f32,
    copies: u32,
    /// Outline one object, as the editor does.
    selected: bool,
    /// Turn every eighth object in each frame, as a running game does.
    moving: bool,
    window: bool,
    quality: Quality,
    /// Let the renderer measure its passes, as the editor does.
    clocks: bool,
    /// Change the size and the quality all the time. Shows leaks and crashes, not speed.
    restless: bool,
    picture: Option<PathBuf>,
}

impl Options {
    fn read() -> Result<Self, Fail> {
        let mut options = Self {
            label: "measure".into(),
            scene: PathBuf::from("scene.json"),
            backend: wgpu::Backends::VULKAN,
            adapter: String::new(),
            size: [1600, 900],
            seconds: 6.,
            copies: 1,
            selected: false,
            moving: false,
            window: false,
            quality: Quality::default(),
            clocks: true,
            restless: false,
            picture: None,
        };
        let mut arguments = std::env::args().skip(1);
        while let Some(key) = arguments.next() {
            let value = arguments.next().ok_or("every option needs a value")?;
            match key.as_str() {
                "--label" => options.label = value,
                "--scene" => options.scene = value.into(),
                "--backend" => {
                    options.backend = match value.as_str() {
                        "vulkan" => wgpu::Backends::VULKAN,
                        "dx12" => wgpu::Backends::DX12,
                        "metal" => wgpu::Backends::METAL,
                        "gl" => wgpu::Backends::GL,
                        _ => return Err("unknown graphics API".into()),
                    }
                }
                "--adapter" => options.adapter = value.to_lowercase(),
                "--width" => options.size[0] = value.parse()?,
                "--height" => options.size[1] = value.parse()?,
                "--seconds" => options.seconds = value.parse()?,
                "--copies" => options.copies = value.parse::<u32>()?.clamp(1, 64),
                "--selected" => options.selected = value.parse()?,
                "--moving" => options.moving = value.parse()?,
                "--window" => options.window = value.parse()?,
                "--clocks" => options.clocks = value.parse()?,
                "--restless" => options.restless = value.parse()?,
                "--scale" => options.quality.scale = value.parse()?,
                "--sharpness" => options.quality.sharpness = value.parse()?,
                "--samples" => options.quality.samples = value.parse()?,
                "--upscaler" => {
                    options.quality.upscaler = match value.as_str() {
                        "fsr1" => Upscaler::Fsr1,
                        "bilinear" => Upscaler::Bilinear,
                        _ => return Err("unknown upscaler".into()),
                    }
                }
                "--shadows" => {
                    options.quality.shadows = match value.as_str() {
                        "off" => Shadows::Off,
                        "low" => Shadows::Low,
                        "medium" => Shadows::Medium,
                        "high" => Shadows::High,
                        _ => return Err("unknown shadow quality".into()),
                    }
                }
                "--picture" => options.picture = Some(value.into()),
                _ => return Err(format!("unknown option {key}").into()),
            }
        }
        Ok(options)
    }
}

/// Visible objects of a saved project, repeated on a square grid to raise the load.
fn load(options: &Options) -> Result<(ProjectSnapshot, Vec<Instance>), Fail> {
    let mut document: serde_json::Value = serde_json::from_slice(&std::fs::read(&options.scene)?)?;
    let fields = document.as_object_mut().ok_or("not a project")?;
    // A saved project wraps the snapshot in its own identity and file list.
    let known = ["revision", "lighting", "entities", "resources", "scenes"];
    fields.retain(|key, _| known.contains(&key.as_str()));
    let project: ProjectSnapshot = serde_json::from_value(document)?;
    let mut objects = vec![];
    let middle = (options.copies - 1) as f32 * 0.5;
    for x in 0..options.copies {
        for z in 0..options.copies {
            let offset = Vec3::new(x as f32 - middle, 0., z as f32 - middle) * 12.;
            for data in project.entities().values() {
                if data.components.hidden || data.components.marker() {
                    continue;
                }
                let mut transform = data.transform;
                transform.translation = (Vec3::from(transform.translation) + offset).to_array();
                objects.push(Instance {
                    texture: None,
                    shape: match data.shape {
                        Shape::Mesh(_) => Shape::Cube,
                        shape => shape,
                    },
                    transform,
                    color: data.color,
                    selected: false,
                });
            }
        }
    }
    if let Some(object) = objects.last_mut() {
        object.selected = options.selected;
    }
    Ok((project, objects))
}

/// First view of the editor, further away when the scene is repeated.
fn camera(options: &Options) -> Mat4 {
    let aspect = options.size[0] as f32 / options.size[1] as f32;
    let slope = 0.33 * (1.5 / aspect).max(1.);
    let distance = 14. * (1. + 0.55 * (options.copies - 1) as f32);
    let orientation =
        Quat::from_rotation_y(25_f32.to_radians()) * Quat::from_rotation_x(-26_f32.to_radians());
    let forward = orientation * Vec3::NEG_Z;
    rh::proj::directx::perspective(2. * slope.atan(), aspect, 0.03, 8192.)
        * rh::view::look_to_mat4(Vec3::Y - forward * distance, forward, Vec3::Y)
}

type Mapped = mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>;

/// GPU time between the start and the end of the scene, read without waiting for it.
struct Clock {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    slots: Vec<(wgpu::Buffer, Option<Mapped>)>,
    period: f32,
    times: Vec<f32>,
}

impl Clock {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let buffer = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Frame times"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let align = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;
        Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Frame times"),
                ty: wgpu::QueryType::Timestamp,
                count: SLOTS as u32 * 2,
            }),
            resolved: buffer(
                align * SLOTS as u64,
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            slots: (0..SLOTS)
                .map(|_| {
                    let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
                    (buffer(16, usage), None)
                })
                .collect(),
            period: queue.get_timestamp_period(),
            times: vec![],
        }
    }

    fn collect(&mut self, keep: bool) {
        for (buffer, pending) in &mut self.slots {
            let Some(Ok(result)) = pending.as_ref().map(mpsc::Receiver::try_recv) else {
                continue;
            };
            *pending = None;
            if result.is_err() {
                continue;
            }
            let ticks: Vec<u64> =
                bytemuck::pod_collect_to_vec(&buffer.slice(..).get_mapped_range());
            if keep && let [start, end] = ticks[..] {
                self.times
                    .push(end.saturating_sub(start) as f32 * self.period / 1e6);
            }
            buffer.unmap();
        }
    }

    fn free(&self) -> Option<usize> {
        self.slots.iter().position(|(_, pending)| pending.is_none())
    }

    fn finish(&self, encoder: &mut wgpu::CommandEncoder, slot: usize) {
        let first = slot as u32 * 2;
        let place = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT * slot as u64;
        encoder.write_timestamp(&self.queries, first + 1);
        encoder.resolve_query_set(&self.queries, first..first + 2, &self.resolved, place);
        encoder.copy_buffer_to_buffer(&self.resolved, place, &self.slots[slot].0, 0, 16);
    }

    fn map(&mut self, slot: usize) {
        let (sender, receiver) = mpsc::channel();
        let (buffer, pending) = &mut self.slots[slot];
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        *pending = Some(receiver);
    }
}

/// Where finished pictures go.
enum Target {
    Window {
        window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
    },
    /// Stands for a window without showing anything.
    Memory {
        view: wgpu::TextureView,
        pending: VecDeque<wgpu::SubmissionIndex>,
    },
}

struct Run {
    target: Target,
    info: wgpu::AdapterInfo,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: SceneRenderer,
    blitter: wgpu::util::TextureBlitter,
    clock: Option<Clock>,
    project: ProjectSnapshot,
    objects: Vec<Instance>,
    moving: bool,
    camera: Mat4,
    opened: Instant,
    last: Instant,
    /// Time from one finished picture to the next.
    frames: Vec<f32>,
    /// Time to record and submit one picture.
    records: Vec<f32>,
    /// Time of each pass, measured by the renderer.
    passes: Vec<Timing>,
    /// Bytes on the card after the first pictures and at the end.
    memory: [Option<u64>; 2],
}

fn window(options: &Options, events: &ActiveEventLoop) -> Result<Arc<Window>, Fail> {
    let size = PhysicalSize::new(options.size[0], options.size[1]);
    let attributes = Window::default_attributes()
        .with_title("REngine measure")
        .with_inner_size(size)
        .with_position(PhysicalPosition::new(0, 0))
        .with_decorations(false)
        .with_resizable(false)
        // Stay visible without taking the keyboard from another program.
        .with_active(false)
        .with_window_level(WindowLevel::AlwaysOnTop);
    Ok(Arc::new(events.create_window(attributes)?))
}

impl Run {
    fn new(options: &Options, window: Option<Arc<Window>>) -> Result<Self, Fail> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: options.backend,
            ..Default::default()
        });
        let window = match window {
            Some(window) => Some((instance.create_surface(Arc::clone(&window))?, window)),
            None => None,
        };
        let fits = |adapter: &wgpu::Adapter| {
            let surface = window.as_ref().map(|(surface, _)| surface);
            surface.is_none_or(|surface| adapter.is_surface_supported(surface))
        };
        let adapter = instance
            .enumerate_adapters(options.backend)
            .into_iter()
            .filter(fits)
            .find(|a| a.get_info().name.to_lowercase().contains(&options.adapter))
            .ok_or("no matching graphics adapter")?;
        let clocks =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let timed = adapter.features().contains(clocks);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_features: adapter.features() & (clocks | FEATURES),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            }))?;
        let (target, format) = match window {
            Some((surface, window)) => {
                let mut config = surface
                    .get_default_config(&adapter, options.size[0], options.size[1])
                    .ok_or("no presentation format")?;
                let plain = [
                    wgpu::TextureFormat::Bgra8Unorm,
                    wgpu::TextureFormat::Rgba8Unorm,
                ];
                let formats = surface.get_capabilities(&adapter).formats;
                if let Some(format) = formats.into_iter().find(|f| plain.contains(f)) {
                    config.format = format;
                }
                config.present_mode = wgpu::PresentMode::AutoNoVsync;
                surface.configure(&device, &config);
                let format = config.format;
                let target = Target::Window {
                    window,
                    surface,
                    config,
                };
                (target, format)
            }
            None => {
                let format = wgpu::TextureFormat::Bgra8Unorm;
                let usage = wgpu::TextureUsages::empty();
                let target = Target::Memory {
                    view: picture(&device, options.size, format, usage),
                    pending: VecDeque::new(),
                };
                (target, format)
            }
        };
        let (project, objects) = load(options)?;
        let mut renderer = SceneRenderer::with_quality(
            &device,
            options.size,
            options.quality,
            Abilities::of(&adapter).samples,
        )?;
        renderer.set_timing(&device, &queue, options.clocks);
        renderer.set_lighting(project.lighting());
        Ok(Self {
            blitter: wgpu::util::TextureBlitter::new(&device, format),
            clock: timed.then(|| Clock::new(&device, &queue)),
            info: adapter.get_info(),
            target,
            device,
            queue,
            renderer,
            project,
            objects,
            moving: options.moving,
            camera: camera(options),
            opened: Instant::now(),
            last: Instant::now(),
            frames: vec![],
            records: vec![],
            passes: vec![],
            memory: [None; 2],
        })
    }

    /// Changes that people make while they work, but many times per second.
    fn disturb(&mut self, options: &Options) {
        let frame = self.frames.len();
        if frame.is_multiple_of(7) {
            let [width, height] = options.size;
            let less = (frame as u32).wrapping_mul(37) % (width.min(height) / 2);
            self.renderer
                .resize(&self.device, width - less, height - less / 2);
        }
        if frame.is_multiple_of(11) {
            let turn = frame / 11;
            let quality = Quality {
                scale: 50 + (turn * 13 % 51) as u8,
                upscaler: [Upscaler::Fsr1, Upscaler::Bilinear][turn % 2],
                samples: [1, 2, 4, 8][turn % 4],
                shadows: [Shadows::Off, Shadows::Low, Shadows::High][turn % 3],
                ..options.quality
            };
            self.renderer.set_quality(&self.device, quality);
        }
    }

    fn frame(&mut self) -> Result<(), Fail> {
        let (view, picture) = match &mut self.target {
            Target::Window {
                surface, config, ..
            } => match surface.get_current_texture() {
                Ok(picture) => (
                    picture.texture.create_view(&Default::default()),
                    Some(picture),
                ),
                Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Timeout) => {
                    surface.configure(&self.device, config);
                    return Ok(());
                }
                Err(error) => return Err(error.into()),
            },
            Target::Memory { view, pending } => {
                if pending.len() == LATENCY {
                    self.device.poll(wgpu::PollType::Wait {
                        submission_index: pending.pop_front(),
                        timeout: Some(Duration::from_secs(10)),
                    })?;
                }
                (view.clone(), None)
            }
        };
        let begin = Instant::now();
        let measuring = self.opened.elapsed() > WARM_UP;
        if self.moving {
            let turn = Quat::from_rotation_y(0.01);
            for object in self.objects.iter_mut().step_by(8) {
                let rotation = Quat::from_array(object.transform.rotation);
                object.transform.rotation = (turn * rotation).normalize().to_array();
            }
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let slot = self.clock.as_mut().and_then(|clock| {
            clock.collect(measuring);
            clock.free()
        });
        if let (Some(clock), Some(slot)) = (&self.clock, slot) {
            encoder.write_timestamp(&clock.queries, slot as u32 * 2);
        }
        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            self.camera,
            &self.objects,
            true,
        )?;
        if let (Some(clock), Some(slot)) = (&self.clock, slot) {
            clock.finish(&mut encoder, slot);
        }
        self.blitter
            .copy(&self.device, &mut encoder, self.renderer.view(), &view);
        let submitted = self.queue.submit([encoder.finish()]);
        if let (Some(clock), Some(slot)) = (&mut self.clock, slot) {
            clock.map(slot);
        }
        match (&mut self.target, picture) {
            (Target::Window { window, .. }, Some(picture)) => {
                window.pre_present_notify();
                picture.present();
            }
            (Target::Memory { pending, .. }, _) => pending.push_back(submitted),
            (Target::Window { .. }, None) => {}
        }
        self.device.poll(wgpu::PollType::Poll)?;
        let end = Instant::now();
        if measuring {
            self.frames.push((end - self.last).as_secs_f32() * 1e3);
            self.records.push((end - begin).as_secs_f32() * 1e3);
            self.passes.extend(self.renderer.timing());
            let memory = memory::allocated(&self.device);
            self.memory = [self.memory[0].or(memory), memory];
        }
        self.last = end;
        Ok(())
    }

    /// Save exactly what the renderer produced, for a comparison of two builds.
    fn save(&mut self, path: &PathBuf) -> Result<(), Fail> {
        let size = self.renderer.view().texture().size();
        let [width, height] = [size.width, size.height];
        let usage = wgpu::TextureUsages::COPY_SRC;
        let copy = picture(&self.device, [width, height], VIEWPORT_FORMAT, usage);
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Picture"),
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            self.camera,
            &self.objects,
            true,
        )?;
        wgpu::util::TextureBlitter::new(&self.device, VIEWPORT_FORMAT).copy(
            &self.device,
            &mut encoder,
            self.renderer.view(),
            &copy,
        );
        encoder.copy_texture_to_buffer(
            copy.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        receiver.recv()??;
        let data = buffer.slice(..).get_mapped_range();
        let pixels: Vec<u8> = data
            .chunks_exact(row as usize)
            .flat_map(|line| line[..width as usize * 4].to_vec())
            .collect();
        image::RgbaImage::from_raw(width, height, pixels)
            .ok_or("picture size")?
            .save(path)?;
        Ok(())
    }

    /// Milliseconds that a frame of the editor waits when somebody changes a setting.
    fn switch(&mut self) -> serde_json::Value {
        let start = Quality::default();
        self.renderer.set_quality(&self.device, start);
        let since = |begin: Instant| (begin.elapsed().as_secs_f64() * 1e4).round() / 10.;
        // The editor does this on another thread.
        let begin = Instant::now();
        if let Some(compile) =
            (self.renderer).precompile(&self.device, Quality { scale: 77, ..start })
        {
            compile();
        }
        let shaders = since(begin);
        let mut wait = |quality| {
            let begin = Instant::now();
            self.renderer.set_quality(&self.device, quality);
            since(begin)
        };
        let smaller = Quality { scale: 77, ..start };
        let harder = Quality {
            samples: 1,
            ..smaller
        };
        let darker = Quality {
            shadows: Shadows::High,
            ..harder
        };
        serde_json::json!({
            "shaders_beside": shaders,
            "upscaler": wait(smaller),
            "samples": wait(harder),
            "shadows": wait(darker),
        })
    }

    fn report(&mut self, options: &Options) -> serde_json::Value {
        let quality = format!("{:?}", self.renderer.quality());
        let inner = self.renderer.inner();
        let switch = self.switch();
        let frames = Times::of(&self.frames);
        let records = Times::of(&self.records);
        let gpu = self.clock.as_ref().map(|c| Times::of(&c.times));
        let pass = |time: fn(&Timing) -> f32| {
            let times: Vec<f32> = self.passes.iter().map(time).collect();
            Times::of(&times).json()["mean"].clone()
        };
        serde_json::json!({
            "label": options.label,
            "api": self.info.backend.to_str(),
            "gpu": self.info.name,
            "driver": self.info.driver_info,
            "size": options.size,
            "objects": self.objects.len(),
            "selected": options.selected,
            "moving": options.moving,
            "sun": self.project.lighting().elevation_degrees,
            "window": matches!(self.target, Target::Window { .. }),
            "quality": quality,
            "inner": inner,
            "frames": self.frames.len(),
            "fps": 1e3 / frames.mean,
            "fps_low_1": 1e3 / frames.worst,
            "frame_ms": frames.json(),
            "record_ms": records.json(),
            "gpu_ms": gpu.map(|t| t.json()),
            "pass_ms": {
                "shadows": pass(|t| t.shadows),
                "scene": pass(|t| t.scene),
                "finish": pass(|t| t.finish),
            },
            "memory_mib": self.memory.map(|bytes| bytes.map(|bytes| bytes >> 20)),
            "switch_ms": switch,
        })
    }
}

fn picture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Finished picture"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// Summary of a list of milliseconds.
struct Times {
    mean: f32,
    median: f32,
    p99: f32,
    /// Mean of the slowest hundredth.
    worst: f32,
}

impl Times {
    fn of(values: &[f32]) -> Self {
        let mut sorted = values.to_vec();
        sorted.sort_by(f32::total_cmp);
        let count = sorted.len().max(1);
        let at = |share: f32| {
            let index = (count as f32 * share) as usize;
            sorted.get(index.min(count - 1)).copied().unwrap_or(0.)
        };
        let slowest = &sorted[sorted.len() - (count / 100).max(1).min(sorted.len())..];
        Self {
            mean: sorted.iter().sum::<f32>() / count as f32,
            median: at(0.5),
            p99: at(0.99),
            worst: slowest.iter().sum::<f32>() / slowest.len().max(1) as f32,
        }
    }

    fn json(&self) -> serde_json::Value {
        let round = |v: f32| (f64::from(v) * 1e4).round() / 1e4;
        serde_json::json!({
            "mean": round(self.mean),
            "median": round(self.median),
            "p99": round(self.p99),
            "worst_1": round(self.worst),
        })
    }
}

impl Options {
    /// Draw one frame and report at the end. None while more frames are wanted.
    fn advance(&self, run: &mut Run) -> Option<Result<(), Fail>> {
        if self.restless {
            run.disturb(self);
        }
        if let Err(error) = run.frame() {
            return Some(Err(error));
        }
        let wanted = WARM_UP + Duration::from_secs_f32(self.seconds.max(0.1));
        if run.opened.elapsed() < wanted {
            return None;
        }
        // The report tries other settings afterwards.
        let saved = match &self.picture {
            Some(path) => run.save(path),
            None => Ok(()),
        };
        println!("{}", run.report(self));
        Some(saved)
    }
}

struct Program {
    options: Options,
    run: Option<Run>,
    result: Result<(), Fail>,
}

impl Program {
    fn end(&mut self, events: &ActiveEventLoop, result: Result<(), Fail>) {
        self.result = result;
        self.run = None;
        events.exit();
    }
}

impl ApplicationHandler for Program {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.run.is_none() {
            let window = window(&self.options, events);
            match window.and_then(|window| Run::new(&self.options, Some(window))) {
                Ok(run) => self.run = Some(run),
                Err(error) => self.end(events, Err(error)),
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
            self.end(events, Err("the window was closed".into()));
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        events.set_control_flow(ControlFlow::Poll);
        let Some(run) = &mut self.run else { return };
        if let Some(result) = self.options.advance(run) {
            self.end(events, result);
        }
    }
}

fn main() -> Result<(), Fail> {
    let options = Options::read()?;
    if !options.window {
        let mut run = Run::new(&options, None)?;
        loop {
            if let Some(result) = options.advance(&mut run) {
                return result;
            }
        }
    }
    let mut program = Program {
        options,
        run: None,
        result: Ok(()),
    };
    EventLoop::new()?.run_app(&mut program)?;
    program.result
}
