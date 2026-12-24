//! Everything that lives on one graphics device and ends with it.

use std::{
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use egui::{ClippedPrimitive, TextureId, TexturesDelta};
use rengine_render::{
    Instance, Quality, RenderError, SceneRenderer,
    gpu::{Fault, Gpu, Next, Picture},
    wgpu,
};
use rengine_ui::{EditorUi, egui_wgpu, graphics::Active};
use winit::{dpi::PhysicalSize, window::Window};

use super::{Images, convert};
use crate::EditorSession;

/// Longest wait for the last picture of a device that ends. A working card needs milliseconds.
const FAREWELL: Duration = Duration::from_millis(500);
/// Longest wait for a busy card before the window looks at its events again.
const BREATH: Duration = Duration::from_millis(50);

/// The remains of a device. Waiting for its last work can take seconds, so [`super::start`]
/// drops it on another thread.
pub(crate) type Retired = Box<dyn Send>;

/// One frame, ready to be drawn.
pub(crate) struct Content<'a> {
    pub session: &'a EditorSession,
    pub instances: &'a [Instance],
    /// Leave the scene out if no device survives it.
    pub plain: bool,
    /// Pixels of the viewport.
    pub extent: [u32; 2],
    pub panels: &'a [ClippedPrimitive],
    pub pixels_per_point: f32,
    pub images: &'a TexturesDelta,
    pub quality: Quality,
}

/// Outcome of a frame that reached the window.
pub(crate) struct Drawn {
    /// A scene that cannot be drawn does not stop the panels.
    pub scene: Result<(), RenderError>,
    /// The processor finished its part. Handing the picture over can wait for the screen.
    pub submitted: Instant,
}

/// Work that a device finishes in this order.
#[derive(Default)]
struct Queue {
    older: Option<wgpu::SubmissionIndex>,
    newer: Option<wgpu::SubmissionIndex>,
}

/// The parts of a device that take part in drawing.
pub(crate) struct Canvas<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub scene: &'a mut SceneRenderer,
    pub ui: &'a mut EditorUi,
    pub viewport: &'a mut Viewport,
}

/// The scene as an image of the panels.
pub(crate) struct Viewport {
    texture: TextureId,
    extent: [u32; 2],
    /// What the renderer was asked for. It may use less.
    quality: Quality,
    /// Worker with the shaders for another quality.
    compiling: Option<JoinHandle<()>>,
}

/// An open device with everything that the editor keeps on it.
pub(crate) struct Screen {
    gpu: Gpu,
    ui: EditorUi,
    viewport: Viewport,
    /// The last two pictures, as far as the card still draws them.
    queue: Queue,
}

impl Screen {
    /// Prepare a device for the panels. This compiles shaders, so it belongs on a worker.
    pub fn new(mut gpu: Gpu, quality: Quality) -> Result<Self, Fault> {
        let health = gpu.health.clone();
        let (ui, viewport) = health.guard(|| {
            let format = gpu.config.format;
            prepare(&gpu.device, &mut gpu.renderer, format, quality)
        })?;
        health.check()?;
        Ok(Self {
            gpu,
            ui,
            viewport,
            queue: Queue::default(),
        })
    }

    /// Describe the device for the settings.
    pub fn active(&self) -> Active {
        convert::active(&self.gpu)
    }

    /// Image of the scene for the panels.
    pub fn texture(&self) -> TextureId {
        self.viewport.texture
    }

    /// Longest side of an image that the device can hold.
    pub fn longest_side(&self) -> usize {
        self.gpu.device.limits().max_texture_dimension_2d as usize
    }

    /// Take the window over. The previous device must have left it.
    pub fn attach(&mut self, size: PhysicalSize<u32>, images: &Images) -> Result<(), Fault> {
        // The worker has done this already if no other device was in the window.
        if self.size() != [size.width, size.height] {
            self.resize(size)?;
        }
        let Self { gpu, ui, .. } = self;
        gpu.health
            .guard(|| images.restore(&mut ui.renderer, &gpu.device, &gpu.queue))?;
        gpu.health.check()
    }

    /// Whether the card is at most one picture behind. Otherwise it gets a moment, and after that
    /// the window has to see its events. The driver would keep the window waiting much longer.
    pub fn keeps_up(&mut self) -> bool {
        done(&self.gpu, &mut self.queue.older)
    }

    /// Whether the card has finished every picture. Another size waits for that inside the driver,
    /// so ask here before. It gets a moment as well.
    pub fn rests(&mut self) -> bool {
        done(&self.gpu, &mut self.queue.newer)
    }

    /// Give the pictures of the window another size.
    pub fn resize(&mut self, size: PhysicalSize<u32>) -> Result<(), Fault> {
        let health = self.gpu.health.clone();
        health.guard(|| self.gpu.resize(size.width, size.height))
    }

    /// Pixels of the window that the device draws at.
    pub fn size(&self) -> [u32; 2] {
        [self.gpu.config.width, self.gpu.config.height]
    }

    /// Ask the window for the next picture.
    pub fn acquire(&mut self, vsync: bool) -> Result<Next, Fault> {
        let health = self.gpu.health.clone();
        health.guard(|| self.gpu.set_vsync(vsync))?;
        self.gpu.acquire()
    }

    /// Draw and show a frame.
    pub fn show(
        &mut self,
        window: &Window,
        picture: Picture,
        content: &Content<'_>,
    ) -> Result<Drawn, Fault> {
        let size = self.size();
        let Self {
            gpu,
            ui,
            viewport,
            queue,
        } = self;
        let (scene, work) = gpu.health.guard(|| {
            let canvas = Canvas {
                device: &gpu.device,
                queue: &gpu.queue,
                scene: &mut gpu.renderer,
                ui,
                viewport,
            };
            canvas.draw(&picture.view, size, content)
        })?;
        let submitted = Instant::now();
        queue.older = queue.newer.replace(work);
        window.pre_present_notify();
        picture.present()?;
        Ok(Drawn { scene, submitted })
    }

    /// Settings that the renderer uses.
    pub fn quality(&self) -> Quality {
        self.gpu.renderer.quality()
    }

    /// Pixels of the scene and of the viewport.
    pub fn pixels(&self) -> [[u32; 2]; 2] {
        [self.gpu.renderer.inner(), self.gpu.renderer.size()]
    }

    /// Time that the card spent on one of the latest frames.
    pub fn timing(&self) -> Option<rengine_render::Timing> {
        self.gpu.renderer.timing()
    }

    /// Bytes that the editor keeps on the card.
    pub fn allocated(&self) -> Option<u64> {
        self.gpu.allocated()
    }

    /// Leave the window. Only one device can draw into it at a time.
    pub fn retire(self) -> Retired {
        let Gpu {
            surface,
            device,
            queue,
            renderer,
            health,
            ..
        } = self.gpu;
        // A fault of a device that ends does not matter any more.
        let _ = health.guard(|| {
            // The window keeps its pictures only until the card has finished them.
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(FAREWELL),
            });
            drop(surface);
        });
        Box::new((self.ui, renderer, queue, device))
    }
}

/// Wait a moment for one picture and forget it as soon as it is finished.
fn done(gpu: &Gpu, work: &mut Option<wgpu::SubmissionIndex>) -> bool {
    let Some(index) = work else {
        return true;
    };
    let wait = wgpu::PollType::Wait {
        submission_index: Some(index.clone()),
        timeout: Some(BREATH),
    };
    // A device that failed has nothing to wait for. The next picture reports it.
    let answer = gpu.health.guard(|| gpu.device.poll(wait));
    let busy = matches!(answer, Ok(Err(wgpu::PollError::Timeout)));
    if !busy {
        *work = None;
    }
    !busy
}

/// Create the resources of the panels and show the scene as one of their images.
pub(crate) fn prepare(
    device: &wgpu::Device,
    scene: &mut SceneRenderer,
    format: wgpu::TextureFormat,
    quality: Quality,
) -> (EditorUi, Viewport) {
    let mut ui = EditorUi {
        renderer: egui_wgpu::Renderer::new(device, format, Default::default()),
    };
    let viewport = Viewport {
        texture: ui.register_viewport(device, scene.view()),
        extent: scene.size(),
        quality,
        compiling: None,
    };
    (ui, viewport)
}

impl Canvas<'_> {
    /// Record and submit a frame. The scene goes into the image of the viewport and the
    /// panels go into `target` with `size` pixels.
    pub fn draw(
        mut self,
        target: &wgpu::TextureView,
        size: [u32; 2],
        content: &Content<'_>,
    ) -> (Result<(), RenderError>, wgpu::SubmissionIndex) {
        self.adapt(content);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Editor frame"),
            });
        let scene = if content.plain {
            Ok(())
        } else {
            self.draw_scene(&mut encoder, content)
        };
        let panels = &mut self.ui.renderer;
        Images::update(panels, self.device, self.queue, content.images);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: content.pixels_per_point,
        };
        let commands = panels.update_buffers(
            self.device,
            self.queue,
            &mut encoder,
            content.panels,
            &screen,
        );
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Editor panels"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        panels.render(&mut pass.forget_lifetime(), content.panels, &screen);
        let work = self
            .queue
            .submit(commands.into_iter().chain([encoder.finish()]));
        for id in &content.images.free {
            panels.free_texture(id);
        }
        (scene, work)
    }

    /// Follow the size of the viewport and the settings.
    fn adapt(&mut self, content: &Content<'_>) {
        if self.viewport.quality != content.quality && self.ready(content.quality) {
            self.viewport.quality = content.quality;
            self.scene.set_quality(self.device, content.quality);
        }
        if self.viewport.extent != content.extent {
            self.viewport.extent = content.extent;
            let [width, height] = content.extent;
            self.scene.resize(self.device, width, height);
            self.ui.renderer.update_egui_texture_from_wgpu_texture(
                self.device,
                self.scene.view(),
                wgpu::FilterMode::Linear,
                self.viewport.texture,
            );
        }
    }

    /// Whether the renderer has the shaders for this quality. Compiling them takes longer than
    /// a frame, so until a worker is done the picture stays as it is.
    fn ready(&mut self, quality: Quality) -> bool {
        if let Some(worker) = self
            .viewport
            .compiling
            .take_if(|worker| worker.is_finished())
        {
            // After a panic the renderer tries again here, where it counts as a fault.
            let _ = worker.join();
            return true;
        }
        if self.viewport.compiling.is_none() {
            let Some(compile) = self.scene.precompile(self.device, quality) else {
                return true;
            };
            let worker = thread::Builder::new().name("Shaders".into());
            self.viewport.compiling = worker.spawn(compile).ok();
        }
        // Without another thread this one has to do it.
        self.viewport.compiling.is_none()
    }

    fn draw_scene(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        content: &Content<'_>,
    ) -> Result<(), RenderError> {
        let Self {
            device,
            queue,
            scene,
            ..
        } = self;
        let Content {
            session, instances, ..
        } = *content;
        scene.set_lighting(session.visible_scene().lighting());
        scene.sync_models(device, queue, &session.studio.models)?;
        scene.sync_images(device, queue, &session.library.images);
        let player = session.player_pose();
        for (&id, model) in &session.studio.models {
            let shape = rengine_core::Shape::Mesh(id);
            if model.playable() && instances.iter().any(|i| i.shape == shape) {
                let pose = player
                    .filter(|(mesh, _)| *mesh == id)
                    .map(|(_, pose)| pose)
                    .unwrap_or_default();
                scene.animate(queue, id, pose)?;
            }
        }
        let [width, height] = scene.size();
        let camera = session.camera.view_projection(width as f32 / height as f32);
        scene.render(device, queue, encoder, camera, instances, session.grid)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn a_smaller_picture_waits_for_its_shaders_and_no_frame_does() -> Result<(), Box<dyn Error>> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..Default::default()
        });
        let options = wgpu::RequestAdapterOptions {
            force_fallback_adapter: true,
            ..Default::default()
        };
        let adapter = pollster::block_on(instance.request_adapter(&options))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let usual = Quality::default();
        let mut scene = SceneRenderer::with_quality(&device, [64; 2], usual, vec![1, 4])?;
        let format = rengine_render::VIEWPORT_FORMAT;
        let (mut ui, mut viewport) = prepare(&device, &mut scene, format, usual);
        let session = EditorSession::starter()?;
        let mut draw = |quality| {
            let content = Content {
                session: &session,
                instances: &[],
                plain: false,
                extent: [64; 2],
                panels: &[],
                pixels_per_point: 1.,
                images: &TexturesDelta::default(),
                quality,
            };
            Canvas {
                device: &device,
                queue: &queue,
                scene: &mut scene,
                ui: &mut ui,
                viewport: &mut viewport,
            }
            .adapt(&content);
            scene.quality()
        };
        let small = Quality { scale: 59, ..usual };
        assert_eq!(draw(small), usual, "this frame does not wait");
        // The choice can change meanwhile.
        let smaller = Quality { scale: 50, ..usual };
        let begin = Instant::now();
        while draw(smaller) != smaller {
            assert!(begin.elapsed() < Duration::from_secs(60), "no shaders");
            thread::sleep(Duration::from_millis(1));
        }
        // From now on every change belongs to the next frame.
        assert_eq!(draw(usual), usual);
        assert_eq!(draw(small), small);
        Ok(())
    }
}
