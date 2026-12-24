//! Graphics devices: which ones exist, which one to open and what is left when one fails.
//!
//! A program asks for a list of [`attempts`] and works through it until one of them draws.
//! Only [`Driver::bind`] has to run on the thread that owns the window. [`Attempt::load`]
//! and [`Connection::open`] belong on a worker, because a driver can take seconds.

use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::Duration,
};

use glam::Mat4;
use rengine_core::{Shape, Transform};
use thiserror::Error;

use crate::{
    Instance, Quality, RenderError, SceneRenderer, VIEWPORT_FORMAT, memory, passes::DEPTH,
};

/// Longest wait for the first picture of a new device.
const TRIAL: Duration = Duration::from_secs(10);
/// A card that has nothing else to do finishes that picture in a few milliseconds.
const USUAL: Duration = Duration::from_secs(2);
/// Pixels per side of that picture. A row of it fills exactly one aligned row of a buffer.
const TRIAL_SIDE: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT / 4;

/// A graphics interface of the operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Api {
    /// Windows, Linux and Android.
    Vulkan,
    /// Windows.
    Dx12,
    /// macOS.
    Metal,
    /// Older devices. The system decides which card it uses.
    Gl,
}

impl Api {
    /// Interfaces of this platform that offer a choice of cards, the preferred one first.
    pub const NATIVE: &'static [Self] = if cfg!(windows) {
        &[Self::Vulkan, Self::Dx12]
    } else if cfg!(target_vendor = "apple") {
        &[Self::Metal]
    } else {
        &[Self::Vulkan]
    };

    /// Name of the interface in every language.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vulkan => "Vulkan",
            Self::Dx12 => "Direct3D 12",
            Self::Metal => "Metal",
            Self::Gl => "OpenGL",
        }
    }

    const fn backends(self) -> wgpu::Backends {
        match self {
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Metal => wgpu::Backends::METAL,
            Self::Gl => wgpu::Backends::GL,
        }
    }

    const fn of(backend: wgpu::Backend) -> Option<Self> {
        match backend {
            wgpu::Backend::Vulkan => Some(Self::Vulkan),
            wgpu::Backend::Dx12 => Some(Self::Dx12),
            wgpu::Backend::Metal => Some(Self::Metal),
            wgpu::Backend::Gl => Some(Self::Gl),
            wgpu::Backend::Noop | wgpu::Backend::BrowserWebGpu => None,
        }
    }

    fn instance(self) -> wgpu::Instance {
        wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: self.backends(),
            ..Default::default()
        })
    }
}

/// Identity of a card across interfaces and restarts.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CardId {
    /// PCI vendor.
    pub vendor: u32,
    /// PCI device.
    pub device: u32,
    /// Name reported by the driver.
    pub name: String,
}

impl CardId {
    fn of(info: &wgpu::AdapterInfo) -> Self {
        Self {
            vendor: info.vendor,
            device: info.device,
            name: info.name.clone(),
        }
    }

    /// Compare PCI numbers and use the name only for drivers without them.
    pub fn matches(&self, other: &Self) -> bool {
        if self.device != 0 && other.device != 0 {
            (self.vendor, self.device) == (other.vendor, other.device)
        } else {
            self.name == other.name
        }
    }
}

/// What a card is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A separate card with its own memory.
    Discrete,
    /// Part of the processor, sharing its memory.
    Integrated,
    /// Provided by a virtual machine or unknown.
    #[default]
    Other,
    /// Drawing on the processor. Correct, but slow.
    Software,
}

impl Kind {
    const fn of(kind: wgpu::DeviceType) -> Self {
        match kind {
            wgpu::DeviceType::DiscreteGpu => Self::Discrete,
            wgpu::DeviceType::IntegratedGpu => Self::Integrated,
            wgpu::DeviceType::Cpu => Self::Software,
            wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => Self::Other,
        }
    }
}

/// Optional functions of a card with one interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Abilities {
    /// Usable values for [`crate::Quality::samples`], ascending.
    pub samples: Vec<u32>,
    /// Render passes can be timed.
    pub timing: bool,
    /// The driver offers ray tracing. REngine does not use it, because wgpu opens it only
    /// for programs that vouch for it with unsafe code.
    pub rays: bool,
}

impl Abilities {
    /// Read what a card offers. A device has to be opened with [`FEATURES`] to use it.
    pub fn of(adapter: &wgpu::Adapter) -> Self {
        let features = adapter.features();
        let specific = features.contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
        let supports = |format, count| {
            adapter
                .get_texture_format_features(format)
                .flags
                .sample_count_supported(count)
        };
        Self {
            samples: [1, 2, 4, 8]
                .into_iter()
                .filter(|&count| {
                    // The standard promises exactly these two.
                    matches!(count, 1 | 4)
                        || specific && supports(VIEWPORT_FORMAT, count) && supports(DEPTH, count)
                })
                .collect(),
            timing: features.contains(wgpu::Features::TIMESTAMP_QUERY),
            rays: features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY),
        }
    }
}

/// Optional features of a device that the renderer makes use of.
pub const FEATURES: wgpu::Features =
    wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES.union(wgpu::Features::TIMESTAMP_QUERY);

/// One interface that a card can be used with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Support {
    /// The interface.
    pub api: Api,
    /// Version text of the driver, possibly empty.
    pub driver: String,
    /// Optional functions.
    pub abilities: Abilities,
}

/// A graphics card of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Stable identity for the settings.
    pub id: CardId,
    /// What the card is.
    pub kind: Kind,
    /// At least one interface.
    pub apis: Vec<Support>,
}

/// List the graphics cards without opening one. Loads the drivers, so call it on a worker.
///
/// Interfaces in `skip` are left out, for example because their driver stopped the program
/// before.
pub fn cards(skip: &[Api]) -> Vec<Card> {
    let apis = Api::NATIVE.iter().filter(|api| !skip.contains(api));
    let found = apis.flat_map(|&api| {
        api.instance()
            .enumerate_adapters(api.backends())
            .into_iter()
            .map(move |adapter| {
                let info = adapter.get_info();
                let support = Support {
                    api,
                    abilities: Abilities::of(&adapter),
                    driver: info.driver_info.clone(),
                };
                (CardId::of(&info), Kind::of(info.device_type), support)
            })
    });
    group(found)
}

fn group(found: impl Iterator<Item = (CardId, Kind, Support)>) -> Vec<Card> {
    let mut cards: Vec<Card> = vec![];
    for (id, kind, support) in found {
        match cards.iter_mut().find(|card| card.id.matches(&id)) {
            // Two equal cards cannot be told apart. The first one stands for both.
            Some(card) if card.apis.iter().any(|a| a.api == support.api) => {}
            Some(card) => {
                card.kind = card.kind.min(kind);
                card.apis.push(support);
            }
            None => cards.push(Card {
                id,
                kind,
                apis: vec![support],
            }),
        }
    }
    cards.sort_by_key(|card| card.kind);
    cards
}

/// What the user asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wish {
    /// Interface, or none for the platform's preference.
    pub api: Option<Api>,
    /// Card, or none for the fastest one.
    pub card: Option<CardId>,
}

/// One way to start drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// Interface to load.
    pub api: Api,
    /// Only this card, or none for the fastest one.
    pub card: Option<CardId>,
    /// Accept drawing on the processor.
    pub software: bool,
}

/// Ways to start drawing, the wanted one first and the slowest one last.
///
/// Interfaces in `avoid` are only used if nothing else works.
pub fn attempts(wish: &Wish, avoid: &[Api]) -> Vec<Attempt> {
    order(wish, avoid, Api::NATIVE)
}

fn order(wish: &Wish, avoid: &[Api], native: &[Api]) -> Vec<Attempt> {
    let mut apis: Vec<Api> = wish
        .api
        .into_iter()
        .chain(native.iter().copied())
        .chain([Api::Gl])
        .filter(|api| *api == Api::Gl || native.contains(api))
        .collect();
    let mut seen = vec![];
    apis.retain(|api| {
        !seen.contains(api) && {
            seen.push(*api);
            true
        }
    });
    apis.sort_by_key(|api| avoid.contains(api));
    let attempt = |api, card: Option<&CardId>, software| Attempt {
        api,
        card: card.cloned(),
        software,
    };
    let mut list = vec![];
    if let Some(card) = &wish.card {
        let chosen = apis.iter().filter(|api| **api != Api::Gl);
        list.extend(chosen.map(|&api| attempt(api, Some(card), true)));
    }
    list.extend(apis.iter().map(|&api| attempt(api, None, false)));
    list.extend(apis.iter().map(|&api| attempt(api, None, true)));
    list
}

/// Reasons why a device cannot be opened.
#[derive(Debug, Error)]
pub enum GpuError {
    /// No driver for this interface found a card that can draw into the window.
    #[error("no graphics card works with {}", .0.label())]
    NoCard(Api),
    /// The chosen card is missing or does not support the interface.
    #[error("the selected graphics card is not available with {}", .0.label())]
    OtherCard(Api),
    /// The window and the device share no picture format.
    #[error("the window has no compatible presentation format")]
    IncompatibleSurface,
    /// The driver refused the window.
    #[error("surface creation failed: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),
    /// The driver refused to open the device.
    #[error("GPU initialization failed: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    /// Resources for the first picture were refused.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// The device failed while drawing the first picture.
    #[error(transparent)]
    Fault(#[from] Fault),
    /// The device accepted work but did not finish it.
    #[error("the graphics card did not finish the first picture in time")]
    Silent,
    /// The driver reported no error, but the first picture shows something else.
    #[error("the graphics card drew a wrong first picture")]
    Wrong,
}

/// An error of an open device. It must be replaced afterwards.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Fault {
    /// The driver was restarted or updated, or the card was removed.
    #[error("the graphics card stopped responding: {0}")]
    Lost(String),
    /// An allocation failed.
    #[error("the graphics card is out of memory")]
    Memory,
    /// The driver or wgpu rejected a command.
    #[error("GPU failure: {0}")]
    Rejected(String),
}

/// First error that a device reported from any thread.
#[derive(Clone, Default)]
pub struct Health(Arc<Mutex<Option<Fault>>>);

impl Health {
    fn watch(device: &wgpu::Device) -> Self {
        let health = Self::default();
        let errors = health.clone();
        device.on_uncaptured_error(Arc::new(move |error| {
            errors.report(match error {
                wgpu::Error::OutOfMemory { .. } => Fault::Memory,
                wgpu::Error::Validation { description, .. }
                | wgpu::Error::Internal { description, .. } => Fault::Rejected(description),
            });
        }));
        let lost = health.clone();
        device.set_device_lost_callback(move |_, message| lost.report(Fault::Lost(message)));
        health
    }

    fn report(&self, fault: Fault) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // The loss explains the errors that follow and precede it.
        if slot.is_none() || matches!(fault, Fault::Lost(_)) {
            *slot = Some(fault);
        }
    }

    /// Fail once the device reported an error.
    pub fn check(&self) -> Result<(), Fault> {
        let slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.clone().map_or(Ok(()), Err)
    }

    /// Run the graphics calls of a frame.
    ///
    /// wgpu and egui-wgpu report a device that disappears in the middle of a frame by a panic,
    /// which becomes a fault here. Keep state that outlives the device out of `calls`.
    pub fn guard<T>(&self, calls: impl FnOnce() -> T) -> Result<T, Fault> {
        catch_unwind(AssertUnwindSafe(calls)).map_err(|panic| {
            let reported = self.check().err();
            reported.unwrap_or_else(|| Fault::Rejected(message(&*panic)))
        })
    }
}

fn message(panic: &(dyn Any + Send)) -> String {
    let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned());
    text.or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "the driver stopped a command".into())
}

impl Attempt {
    /// Load the drivers for the interface. This can take a while and never fails. Without a
    /// driver the next step does.
    pub fn load(&self) -> Driver {
        Driver {
            attempt: self.clone(),
            instance: self.api.instance(),
        }
    }

    /// Draw the first picture without a window, as Setup does before the first start. The window
    /// can still refuse the card later.
    pub async fn prove(&self) -> Result<Proof, GpuError> {
        let adapter = self.api.instance();
        let adapter = adapter.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        });
        let adapter = adapter.await.map_err(|_| GpuError::NoCard(self.api))?;
        let info = adapter.get_info();
        let kind = Kind::of(info.device_type);
        if !self.software && kind == Kind::Software {
            return Err(GpuError::NoCard(self.api));
        }
        start(&adapter, Quality::default()).await?;
        Ok(Proof {
            api: self.api,
            card: CardId::of(&info),
            kind,
        })
    }

    /// Load the drivers and bind the window at once, on the thread that owns the window.
    pub fn connect(
        &self,
        window: impl Into<wgpu::SurfaceTarget<'static>>,
    ) -> Result<Connection, GpuError> {
        self.load().bind(window)
    }
}

/// A card that drew a picture without a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    /// Interface that worked.
    pub api: Api,
    /// The card.
    pub card: CardId,
    /// What the card is.
    pub kind: Kind,
}

/// Loaded drivers of one interface.
pub struct Driver {
    attempt: Attempt,
    instance: wgpu::Instance,
}

impl Driver {
    /// Bind the window. Call this on the thread that owns the window.
    pub fn bind(
        self,
        window: impl Into<wgpu::SurfaceTarget<'static>>,
    ) -> Result<Connection, GpuError> {
        Ok(Connection {
            surface: self.instance.create_surface(window)?,
            attempt: self.attempt,
            instance: self.instance,
        })
    }
}

/// A window bound to a driver, before a card is chosen.
pub struct Connection {
    attempt: Attempt,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
}

/// An open device that has already drawn a picture.
pub struct Gpu {
    /// Target of the window.
    pub surface: wgpu::Surface<'static>,
    /// Current format, size and synchronization of the window.
    pub config: wgpu::SurfaceConfiguration,
    /// The device.
    pub device: wgpu::Device,
    /// Commands for the device.
    pub queue: wgpu::Queue,
    /// Renderer for the scene, created for the trial picture.
    pub renderer: SceneRenderer,
    /// Errors reported so far.
    pub health: Health,
    /// Interface in use.
    pub api: Api,
    /// Card in use.
    pub card: CardId,
    /// What the card is.
    pub kind: Kind,
    /// Version text of the driver, possibly empty.
    pub driver: String,
    /// Optional functions, all enabled.
    pub abilities: Abilities,
}

impl Connection {
    async fn adapter(&self) -> Result<wgpu::Adapter, GpuError> {
        let api = self.attempt.api;
        if let Some(card) = &self.attempt.card {
            return self
                .instance
                .enumerate_adapters(api.backends())
                .into_iter()
                .find(|adapter| {
                    card.matches(&CardId::of(&adapter.get_info()))
                        && adapter.is_surface_supported(&self.surface)
                })
                .ok_or(GpuError::OtherCard(api));
        }
        let adapter = self
            .instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&self.surface),
                ..Default::default()
            })
            .await
            .map_err(|_| GpuError::NoCard(api))?;
        // Try the other interfaces before drawing on the processor.
        if !self.attempt.software && adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            return Err(GpuError::NoCard(api));
        }
        Ok(adapter)
    }

    /// Open the card and draw a first picture with this quality to prove that the driver
    /// works.
    pub async fn open(self, quality: Quality) -> Result<Gpu, GpuError> {
        self.open_within(quality, TRIAL, || {}).await
    }

    /// Like [`Self::open`], for a program that has something to show meanwhile.
    ///
    /// Another program can keep the card busy, so that the first picture takes up to `limit`
    /// although the driver works. `busy` is called once as soon as that is likely.
    pub async fn open_within(
        self,
        quality: Quality,
        limit: Duration,
        busy: impl FnOnce(),
    ) -> Result<Gpu, GpuError> {
        let adapter = self.adapter().await?;
        let info = adapter.get_info();
        let Started {
            device,
            queue,
            health,
            renderer,
            abilities,
        } = start_within(&adapter, quality, limit, busy).await?;
        let mut config = self
            .surface
            .get_default_config(&adapter, 1, 1)
            .ok_or(GpuError::IncompatibleSurface)?;
        // The panels and the scene already hold display colors.
        let plain = [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8Unorm,
        ];
        let formats = self.surface.get_capabilities(&adapter).formats;
        if let Some(format) = formats.into_iter().find(|format| plain.contains(format)) {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        Ok(Gpu {
            api: Api::of(info.backend).unwrap_or(self.attempt.api),
            card: CardId::of(&info),
            kind: Kind::of(info.device_type),
            driver: info.driver_info,
            surface: self.surface,
            config,
            device,
            queue,
            renderer,
            health,
            abilities,
        })
    }
}

/// A device without a window.
pub(crate) struct Started {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub health: Health,
    pub renderer: SceneRenderer,
    pub abilities: Abilities,
}

pub(crate) async fn start(adapter: &wgpu::Adapter, quality: Quality) -> Result<Started, GpuError> {
    start_within(adapter, quality, TRIAL, || {}).await
}

async fn start_within(
    adapter: &wgpu::Adapter,
    quality: Quality,
    limit: Duration,
    busy: impl FnOnce(),
) -> Result<Started, GpuError> {
    let abilities = Abilities::of(adapter);
    let limits = [
        wgpu::Limits::default(),
        wgpu::Limits::downlevel_defaults(),
        wgpu::Limits::downlevel_webgl2_defaults(),
    ]
    .map(|limits| limits.using_resolution(adapter.limits()))
    .into_iter()
    .find(|limits| limits.check_limits(&adapter.limits()))
    .unwrap_or_else(|| adapter.limits());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("REngine"),
            required_features: adapter.features() & FEATURES,
            required_limits: limits,
            ..Default::default()
        })
        .await?;
    let health = Health::watch(&device);
    let samples = abilities.samples.clone();
    let first = || trial(&device, &queue, &health, quality, samples, limit, busy);
    let mut renderer = health.guard(first)??;
    renderer.set_timing(&device, &queue, true);
    Ok(Started {
        device,
        queue,
        health,
        renderer,
        abilities,
    })
}

/// Draw one object with every pass, wait for it and look at the result.
fn trial(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    health: &Health,
    quality: Quality,
    samples: Vec<u32>,
    limit: Duration,
    busy: impl FnOnce(),
) -> Result<SceneRenderer, GpuError> {
    let mut renderer = SceneRenderer::with_quality(device, [TRIAL_SIDE; 2], quality, samples)?;
    health.check()?;
    let object = Instance {
        texture: None,
        shape: Shape::Cube,
        transform: Transform {
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        },
        color: [1.; 3],
        selected: true,
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    // The cube fills the middle half of the picture.
    let camera = Mat4::from_translation(glam::Vec3::new(0., 0., 0.5));
    renderer.render(device, queue, &mut encoder, camera, &[object], true)?;
    let picture = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("First picture"),
        size: u64::from(TRIAL_SIDE * TRIAL_SIDE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let texture = renderer.view().texture();
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &picture,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(TRIAL_SIDE * 4),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (sender, receiver) = mpsc::channel();
    picture
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result.is_ok());
        });
    let wait = |time| {
        let all = wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(time),
        };
        // A device that disappeared does not finish anything either. It has its own error.
        device.poll(all).is_ok() || health.check().is_err()
    };
    let finished = patiently(wait, limit, busy);
    health.check()?;
    if !finished {
        return Err(GpuError::Silent);
    }
    if receiver.try_recv() != Ok(true) {
        return Err(GpuError::Silent);
    }
    if !shows_cube(&picture.slice(..).get_mapped_range()) {
        return Err(GpuError::Wrong);
    }
    Ok(renderer)
}

/// Call `wait` with the time it may take, and `busy` before a wait that is longer than usual.
/// Returns whether the work is done.
fn patiently(wait: impl Fn(Duration) -> bool, limit: Duration, busy: impl FnOnce()) -> bool {
    let first = USUAL.min(limit);
    wait(first)
        || limit > first && {
            busy();
            wait(limit - first)
        }
}

/// Whether the first picture has a bright object in the middle and a dark sky in the corner.
fn shows_cube(pixels: &[u8]) -> bool {
    let color = |x: u32, y: u32| {
        let start = ((y * TRIAL_SIDE + x) * 4) as usize;
        pixels.iter().skip(start).take(3).copied()
    };
    // Even without the sun a white object is brighter than the sky behind it.
    let object = color(TRIAL_SIDE / 2, TRIAL_SIDE / 2).min();
    let sky = color(1, 1).max();
    object >= Some(128) && (Some(1)..Some(128)).contains(&sky)
}

/// Result of asking the window for the next picture.
pub enum Next {
    /// Draw into this picture and show it.
    Draw(Picture),
    /// The window changed. Configure it again and draw later.
    Reconfigure,
    /// The screen is busy. Draw later.
    Skip,
}

/// The next picture of the window.
///
/// wgpu panics if the device disappeared before the picture is shown or given back. This
/// type reports it as a [`Fault`] instead.
pub struct Picture {
    /// Target for the last render pass of the frame.
    pub view: wgpu::TextureView,
    texture: Option<wgpu::SurfaceTexture>,
    health: Health,
}

impl Picture {
    /// Show the picture after its commands were submitted.
    pub fn present(mut self) -> Result<(), Fault> {
        let texture = self.texture.take();
        self.health
            .guard(|| texture.map(wgpu::SurfaceTexture::present))?;
        self.health.check()
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        if let Some(texture) = self.texture.take() {
            // The next call of `Gpu::acquire` reports the fault.
            let _ = self.health.guard(|| drop(texture));
        }
    }
}

impl Gpu {
    /// Apply a new size to the window. Zero is ignored, since a minimized window has no picture.
    pub fn resize(&mut self, width: u32, height: u32) {
        let limit = self.device.limits().max_texture_dimension_2d;
        if width > 0 && height > 0 {
            self.config.width = width.min(limit);
            self.config.height = height.min(limit);
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Wait for the screen between pictures, or present them immediately.
    pub fn set_vsync(&mut self, vsync: bool) {
        let mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.resize(self.config.width, self.config.height);
        }
    }

    /// Bytes of all textures and buffers that this program keeps on the card. None if the
    /// interface does not count them.
    pub fn allocated(&self) -> Option<u64> {
        memory::allocated(&self.device)
    }

    /// Ask the window for the next picture. Any fault means that the device must be replaced.
    pub fn acquire(&self) -> Result<Next, Fault> {
        self.health.check()?;
        match self.health.guard(|| self.surface.get_current_texture())? {
            Ok(texture) => Ok(Next::Draw(Picture {
                view: texture.texture.create_view(&Default::default()),
                texture: Some(texture),
                health: self.health.clone(),
            })),
            Err(wgpu::SurfaceError::Outdated) => Ok(Next::Reconfigure),
            Err(wgpu::SurfaceError::Timeout) => Ok(Next::Skip),
            Err(wgpu::SurfaceError::OutOfMemory) => Err(Fault::Memory),
            Err(error @ (wgpu::SurfaceError::Lost | wgpu::SurfaceError::Other)) => {
                // A lost device answers with a general error and explains it separately.
                self.health.check()?;
                Err(Fault::Lost(error.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &[Api] = &[Api::Vulkan, Api::Dx12];

    /// Wait for work that takes `work`, and return what happened.
    fn waited(work: Duration, limit: Duration) -> (bool, bool, Duration) {
        let (spent, told) = (
            std::cell::Cell::new(Duration::ZERO),
            std::cell::Cell::new(false),
        );
        let done = patiently(
            |time| {
                let now = spent.get() + time;
                spent.set(now.min(work));
                now >= work
            },
            limit,
            || told.set(true),
        );
        (done, told.get(), spent.get())
    }

    #[test]
    fn a_busy_card_gets_time_and_is_named_as_the_reason() {
        let second = Duration::from_secs(1);
        // Usual work says nothing.
        assert_eq!(waited(second, second * 60), (true, false, second));
        // Another program is in front.
        assert_eq!(waited(second * 28, second * 60), (true, true, second * 28));
        // Nobody waits for ever, and never longer than allowed.
        assert_eq!(waited(second * 90, second * 60), (false, true, second * 60));
        assert_eq!(waited(second * 90, second), (false, false, second));
    }

    fn card(vendor: u32, device: u32, name: &str) -> CardId {
        CardId {
            vendor,
            device,
            name: name.into(),
        }
    }

    fn brief(list: &[Attempt]) -> Vec<(Api, bool, bool)> {
        list.iter()
            .map(|a| (a.api, a.card.is_some(), a.software))
            .collect()
    }

    #[test]
    fn automatic_start_tries_every_interface_before_the_processor() {
        assert_eq!(
            brief(&order(&Wish::default(), &[], WINDOWS)),
            [
                (Api::Vulkan, false, false),
                (Api::Dx12, false, false),
                (Api::Gl, false, false),
                (Api::Vulkan, false, true),
                (Api::Dx12, false, true),
                (Api::Gl, false, true),
            ]
        );
    }

    #[test]
    fn a_choice_comes_first_and_the_other_ways_remain() {
        let wish = Wish {
            api: Some(Api::Dx12),
            card: Some(card(0x1002, 0x164e, "Radeon")),
        };
        assert_eq!(
            brief(&order(&wish, &[], WINDOWS))[..5],
            [
                (Api::Dx12, true, true),
                (Api::Vulkan, true, true),
                (Api::Dx12, false, false),
                (Api::Vulkan, false, false),
                (Api::Gl, false, false),
            ]
        );
    }

    #[test]
    fn interfaces_that_failed_before_or_belong_elsewhere_do_not_come_first() {
        let avoided = order(&Wish::default(), &[Api::Vulkan], WINDOWS);
        assert_eq!(
            brief(&avoided)[..3],
            [
                (Api::Dx12, false, false),
                (Api::Gl, false, false),
                (Api::Vulkan, false, false),
            ]
        );
        // Settings copied from Windows to a Mac.
        let foreign = Wish {
            api: Some(Api::Dx12),
            card: None,
        };
        let list = order(&foreign, &[], &[Api::Metal]);
        assert!(list.iter().all(|attempt| attempt.api != Api::Dx12));
        assert_eq!(list[0].api, Api::Metal);
    }

    #[test]
    fn one_card_appears_once_with_all_its_interfaces() {
        let support = |api| Support {
            api,
            driver: String::new(),
            abilities: Abilities::default(),
        };
        let nvidia = card(0x10de, 0x2f04, "GeForce");
        let amd = card(0x1002, 0x164e, "Radeon");
        let cards = group(
            [
                (amd.clone(), Kind::Integrated, support(Api::Vulkan)),
                (nvidia.clone(), Kind::Discrete, support(Api::Vulkan)),
                (nvidia.clone(), Kind::Discrete, support(Api::Dx12)),
                (nvidia.clone(), Kind::Discrete, support(Api::Dx12)),
                (amd.clone(), Kind::Integrated, support(Api::Dx12)),
            ]
            .into_iter(),
        );
        let apis = |card: &Card| card.apis.iter().map(|s| s.api).collect::<Vec<_>>();
        assert_eq!(cards.len(), 2);
        assert_eq!((&cards[0].id, apis(&cards[0])), (&nvidia, WINDOWS.to_vec()));
        assert_eq!((&cards[1].id, apis(&cards[1])), (&amd, WINDOWS.to_vec()));
    }

    #[test]
    fn cards_without_numbers_are_compared_by_name() {
        assert!(card(1, 2, "Old name").matches(&card(1, 2, "New name")));
        assert!(!card(1, 2, "Same").matches(&card(1, 3, "Same")));
        assert!(card(1, 0, "Same").matches(&card(1, 2, "Same")));
        assert!(!card(1, 0, "One").matches(&card(1, 0, "Two")));
    }

    #[test]
    fn only_a_bright_object_before_a_dark_sky_is_a_first_picture() {
        let picture = |object: u8, sky: u8| {
            let mut pixels = [sky, sky, sky, 255].repeat((TRIAL_SIDE * TRIAL_SIDE) as usize);
            let middle = ((TRIAL_SIDE / 2 * TRIAL_SIDE + TRIAL_SIDE / 2) * 4) as usize;
            pixels[middle..middle + 3].fill(object);
            pixels
        };
        assert!(shows_cube(&picture(180, 60)));
        for wrong in [(0, 0), (255, 255), (60, 180), (180, 0), (60, 60)] {
            assert!(
                !shows_cube(&picture(wrong.0, wrong.1)),
                "accepted {wrong:?}"
            );
        }
        assert!(!shows_cube(&[]));
    }

    #[test]
    fn a_panic_of_a_driver_becomes_a_fault() {
        let health = Health::default();
        assert_eq!(health.guard(|| 7), Ok(7));
        let stop = |health: &Health| health.guard(|| std::panic::resume_unwind(Box::new("bad")));
        let unexplained: Result<(), _> = stop(&health);
        assert_eq!(unexplained, Err(Fault::Rejected("bad".into())));
        health.report(Fault::Lost("removed".into()));
        let explained: Result<(), _> = stop(&health);
        assert_eq!(explained, Err(Fault::Lost("removed".into())));
    }

    #[test]
    fn a_lost_device_explains_the_errors_around_it() {
        let health = Health::default();
        assert_eq!(health.check(), Ok(()));
        health.report(Fault::Rejected("first".into()));
        health.report(Fault::Memory);
        assert_eq!(health.check(), Err(Fault::Rejected("first".into())));
        health.report(Fault::Lost("driver restarted".into()));
        health.report(Fault::Memory);
        assert_eq!(health.check(), Err(Fault::Lost("driver restarted".into())));
    }
}
