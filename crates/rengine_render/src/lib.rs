//! GPU resources shared between scene rendering and viewport composition.

mod clock;
mod geometry;
pub mod gpu;
pub mod memory;
mod passes;
mod quality;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use bytemuck::{Pod, Zeroable};
pub use clock::Timing;
use clock::{Clock, Stage};
use glam::{Mat4, Quat, Vec3};
use passes::{Finish, Passes, Sizes, Targets, Upscale};
pub use quality::{Quality, SCALE, Shadows, Upscaler};
use rengine_assets::{AssetError, AssetPool, Handle, Model};
use rengine_core::{EntityUid, Lighting, SceneError, Shape, Transform};
use thiserror::Error;
pub use wgpu;

/// The off-screen color target sampled by egui.
pub const VIEWPORT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// GPU buffers for a triangle mesh with 32-bit indices.
pub struct Mesh {
    /// Vertex attributes.
    pub vertices: wgpu::Buffer,
    /// Triangle indices.
    pub indices: wgpu::Buffer,
    /// Number of valid indices in the buffer.
    pub index_count: u32,
}

/// One frame's render input, detached from the simulation world.
#[derive(Clone, Copy)]
pub struct Instance {
    /// Optional local base color override.
    pub texture: Option<EntityUid>,
    /// Selects a primitive or imported mesh cached by the renderer.
    pub shape: Shape,
    /// World pose for this frame.
    pub transform: Transform,
    /// Display-referred sRGB components, each in the interval [0, 1].
    pub color: [f32; 3],
    /// Include visible pixels in the selection outline.
    pub selected: bool,
}

/// Failures detected before recording a render pass.
#[derive(Debug, Error)]
pub enum RenderError {
    /// The primitive cache could not be populated or read.
    #[error(transparent)]
    Asset(#[from] AssetError),
    /// The camera cannot be inverted to reconstruct ground intersections.
    #[error("invalid view-projection matrix")]
    InvalidCamera,
    /// An invalid object transform was passed to the renderer.
    #[error(transparent)]
    Transform(#[from] SceneError),
    /// An invalid display color was passed to the renderer.
    #[error("expected a finite sRGB color in the unit interval")]
    InvalidColor,
    /// A mesh reference could not be resolved before rendering.
    #[error("missing imported mesh or material")]
    MissingModel,
    /// The upload exceeds the graphics device or CPU allocation limits.
    #[error("scene exceeds graphics resource limits")]
    Capacity,
}

const PRIMITIVES: [Shape; 5] = [
    Shape::Cube,
    Shape::Sphere,
    Shape::Cylinder,
    Shape::Cone,
    Shape::Plane,
];

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct PackedInstance {
    model: [[f32; 4]; 4],
    color_selection: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    view_projection: [[f32; 4]; 4],
    inverse: [[f32; 4]; 4],
    sun_projection: [[f32; 4]; 4],
    sun: [f32; 3],
    grid: f32,
    radiance: [f32; 4],
}

/// Light projection without shadows. It moves every point out of the shadow map, and
/// `sunlight` in scene.wgsl returns at once for those.
const UNSHADED: [[f32; 4]; 4] = [[0.; 4], [0.; 4], [0.; 4], [2., 2., 2., 1.]];

impl Frame {
    fn new(
        camera: Mat4,
        objects: &[Instance],
        grid: bool,
        lighting: Lighting,
    ) -> Result<Self, RenderError> {
        lighting.validate()?;
        if !camera.is_finite() || camera.determinant() == 0.0 {
            return Err(RenderError::InvalidCamera);
        }
        let inverse = camera.inverse();
        if !inverse.is_finite() {
            return Err(RenderError::InvalidCamera);
        }
        // Fit a view-independent shadow volume to the scene and its ground projections.
        let (east, north) = lighting.azimuth_degrees.to_radians().sin_cos();
        let (up, horizontal) = lighting.elevation_degrees.to_radians().sin_cos();
        let sun = Vec3::new(east * horizontal, up, -north * horizontal);
        // Keep the original warm daylight exposure at 50,000 lux.
        let power = Vec3::from(lighting.color) * (lighting.illuminance_lux / 50_000.);
        let direct = Vec3::new(1., 0.88, 0.71) * power;
        let shadow = power.max_element().min(1.) * (up / 0.02).clamp(0., 1.);
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for object in objects {
            object.transform.validate()?;
            if !object.color.iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err(RenderError::InvalidColor);
            }
            let center = Vec3::from(object.transform.translation);
            let radius = Vec3::from(object.transform.scale).length() * 0.5;
            // At grazing angles a projected ground point can be arbitrarily distant.
            // Keep the light volume tight for shadows between visible objects.
            let ground = if up > 0.02 {
                center - sun * (center.y / sun.y)
            } else {
                center
            };
            min = min.min(center.min(ground) - radius);
            max = max.max(center.max(ground) + radius);
        }
        let (center, radius) = if objects.is_empty() {
            (Vec3::ZERO, 1.0)
        } else {
            ((min + max) * 0.5, (max - min).length() * 0.5 + 0.25)
        };
        let vertical = if up.abs() > 0.999 { Vec3::Z } else { Vec3::Y };
        let light_view =
            glam::camera::rh::view::look_to_mat4(center + sun * (radius + 1.0), -sun, vertical);
        let light_projection = glam::camera::rh::proj::directx::orthographic(
            -radius,
            radius,
            -radius,
            radius,
            0.1,
            2.0 * radius + 2.0,
        );
        Ok(Self {
            view_projection: camera.to_cols_array_2d(),
            inverse: inverse.to_cols_array_2d(),
            sun_projection: (light_projection * light_view).to_cols_array_2d(),
            sun: sun.to_array(),
            grid: f32::from(grid),
            radiance: direct.extend(shadow).to_array(),
        })
    }
}

struct Batch {
    mesh: Handle<Mesh>,
    range: std::ops::Range<u32>,
    /// Range in the previous frame.
    previous: std::ops::Range<u32>,
    source: Option<Arc<Model>>,
    last_pose: Option<rengine_assets::Locomotion>,
    textures: Vec<wgpu::BindGroup>,
}

/// One off-screen viewport. All graphics resources belong to the constructing device.
pub struct SceneRenderer {
    passes: Passes,
    targets: Targets,
    output: wgpu::TextureView,
    size: [u32; 2],
    quality: Quality,
    /// Sample counts that the device supports for the scene.
    samples: Vec<u32>,
    clock: Option<Clock>,
    meshes: AssetPool<Mesh>,
    batches: BTreeMap<Shape, Batch>,
    white: OnceLock<wgpu::BindGroup>,
    lighting: Lighting,
    overrides: BTreeMap<EntityUid, wgpu::BindGroup>,
    texture_ids: Vec<Option<EntityUid>>,
    staging: Vec<PackedInstance>,
    /// Contents of `instances` after the previous frame.
    uploaded: Vec<PackedInstance>,
    /// Light projection of the previous frame, or none if its shadow map or its instances
    /// cannot be used again.
    settled: Option<[[f32; 4]; 4]>,
    skin: Vec<rengine_assets::ModelVertex>,
    instances: wgpu::Buffer,
    uniform: wgpu::Buffer,
}

fn viewport_size(device: &wgpu::Device, width: u32, height: u32) -> [u32; 2] {
    let limit = device.limits().max_texture_dimension_2d;
    [width.clamp(1, limit), height.clamp(1, limit)]
}

fn instance_buffer(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Scene instances"),
        size: bytes,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl SceneRenderer {
    /// Upload each primitive once and allocate the initial viewport attachments.
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Result<Self, RenderError> {
        // The standard promises exactly these sample counts.
        Self::with_quality(device, [width, height], Quality::default(), vec![1, 4])
    }

    /// Start with other settings than the default.
    ///
    /// `samples` are the counts from [`gpu::Abilities`] for a device that was opened with
    /// [`gpu::FEATURES`], and otherwise 1 and 4.
    pub fn with_quality(
        device: &wgpu::Device,
        [width, height]: [u32; 2],
        quality: Quality,
        samples: Vec<u32>,
    ) -> Result<Self, RenderError> {
        let mut meshes = AssetPool::new()?;
        let mut batches = BTreeMap::new();
        for shape in PRIMITIVES {
            batches.insert(
                shape,
                Batch {
                    mesh: meshes.insert(Mesh::upload(device, shape))?,
                    range: 0..0,
                    previous: 0..0,
                    source: None,
                    last_pose: None,
                    textures: Vec::new(),
                },
            );
        }
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Scene frame uniforms"),
            size: size_of::<Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let quality = quality.fit(&samples);
        let passes = Passes::new(device, &uniform, quality);
        let size = viewport_size(device, width, height);
        Ok(Self {
            targets: Targets::new(device, size, quality, &passes),
            output: passes::viewport(device, size),
            passes,
            size,
            quality,
            samples,
            clock: None,
            meshes,
            batches,
            white: OnceLock::new(),
            lighting: Lighting::default(),
            overrides: Default::default(),
            texture_ids: vec![],
            staging: Vec::new(),
            uploaded: Vec::new(),
            settled: None,
            skin: Vec::new(),
            instances: instance_buffer(device, 128 * size_of::<PackedInstance>() as u64),
            uniform,
        })
    }

    /// Set the sun for the next frame. Invalid descriptors fail frame validation.
    pub fn set_lighting(&mut self, lighting: Lighting) {
        self.lighting = lighting;
    }

    /// Change the picture quality from the next frame on. Values that the device does not
    /// support become the next lower ones. [`Self::view`] stays the same texture.
    pub fn set_quality(&mut self, device: &wgpu::Device, quality: Quality) {
        let quality = quality.fit(&self.samples);
        let old = std::mem::replace(&mut self.quality, quality);
        self.passes.adapt(device, old, quality);
        if quality.shadows != old.shadows {
            self.settled = None;
        }
        let small = |q: Quality| (q.inner(self.size) != self.size).then_some(q.upscaler);
        let sizes = |q: Quality| (q.inner(self.size), q.samples, small(q));
        if sizes(quality) != sizes(old) {
            self.targets = Targets::new(device, self.size, quality, &self.passes);
        }
    }

    /// What [`Self::set_quality`] has to compile for these settings, which can take longer
    /// than a frame. Run it on another thread and change the quality afterwards. None if
    /// everything is ready.
    pub fn precompile(
        &self,
        device: &wgpu::Device,
        quality: Quality,
    ) -> Option<impl FnOnce() + Send + 'static + use<>> {
        if quality.scale >= 100 || self.passes.upscale.get().is_some() {
            return None;
        }
        let (device, upscale) = (device.clone(), Arc::clone(&self.passes.upscale));
        Some(move || {
            upscale.get_or_init(|| Upscale::new(&device));
        })
    }

    /// Settings in use, after unsupported values were replaced.
    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Pixels of the viewport.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Pixels that the scene is drawn at.
    pub fn inner(&self) -> [u32; 2] {
        self.targets.inner
    }

    /// Measure the time of the render passes, if the device was opened with
    /// [`wgpu::Features::TIMESTAMP_QUERY`].
    pub fn set_timing(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, on: bool) {
        if self.clock.is_some() != on {
            self.clock = on.then(|| Clock::new(device, queue)).flatten();
        }
    }

    /// Latest finished measurement, a few frames old. None if passes are not measured.
    pub fn timing(&self) -> Option<Timing> {
        self.clock.as_ref().and_then(Clock::latest)
    }

    /// Synchronize immutable project assets with this device, retaining unchanged
    /// buffers and material bindings across frames. Include assets needed by undo.
    pub fn sync_models(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        models: &BTreeMap<EntityUid, Arc<Model>>,
    ) -> Result<(), RenderError> {
        let removed = self.batches.extract_if(
            ..,
            |shape, _| matches!(shape, Shape::Mesh(id) if !models.contains_key(id)),
        );
        for (_, old) in removed {
            self.settled = None;
            self.meshes.remove(old.mesh)?;
        }
        for (&id, model) in models {
            let shape = Shape::Mesh(id);
            if self
                .batches
                .get(&shape)
                .and_then(|batch| batch.source.as_ref())
                .is_some_and(|cached| Arc::ptr_eq(cached, model))
            {
                continue;
            }
            let limits = device.limits();
            if size_of_val(model.vertices()) as u64 > limits.max_buffer_size
                || size_of_val(model.indices()) as u64 > limits.max_buffer_size
                || model.textures().iter().any(|image| {
                    image.width().max(image.height()) > limits.max_texture_dimension_2d
                })
            {
                return Err(RenderError::Capacity);
            }
            let textures = model
                .textures()
                .iter()
                .map(|image| {
                    self.passes.base_color(
                        device,
                        queue,
                        image.width(),
                        image.height(),
                        image.as_raw(),
                    )
                })
                .collect();
            let mesh = Mesh::from_slices(device, model.vertices(), model.indices());
            let batch = Batch {
                mesh: self.meshes.insert(mesh)?,
                source: Some(Arc::clone(model)),
                last_pose: None,
                textures,
                range: 0..0,
                previous: 0..0,
            };
            self.settled = None;
            if let Some(old) = self.batches.insert(shape, batch) {
                self.meshes.remove(old.mesh)?;
            }
        }
        Ok(())
    }

    /// Cache immutable RGBA images used by scene instances.
    pub fn sync_images(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &BTreeMap<EntityUid, (u32, u32, Vec<u8>)>,
    ) {
        self.overrides.retain(|id, _| images.contains_key(id));
        for (&id, (w, h, data)) in images {
            if *w > 0
                && *h > 0
                && (*w).max(*h) <= device.limits().max_texture_dimension_2d
                && data.len() == *w as usize * *h as usize * 4
            {
                self.overrides
                    .entry(id)
                    .or_insert_with(|| self.passes.base_color(device, queue, *w, *h, data));
            }
        }
    }
    /// Upload the current pose without replacing indices, textures or undo assets.
    pub fn animate(
        &mut self,
        queue: &wgpu::Queue,
        id: EntityUid,
        state: rengine_assets::Locomotion,
    ) -> Result<(), RenderError> {
        let batch = self
            .batches
            .get_mut(&Shape::Mesh(id))
            .ok_or(RenderError::MissingModel)?;
        if batch.last_pose == Some(state) {
            return Ok(());
        }
        let model = batch.source.as_ref().ok_or(RenderError::MissingModel)?;
        model.animate(state, &mut self.skin);
        if !self.skin.is_empty() {
            let buffer = &self.meshes.get(batch.mesh)?.vertices;
            queue.write_buffer(buffer, 0, bytemuck::cast_slice(&self.skin));
            batch.last_pose = Some(state);
            self.settled = None;
        }
        Ok(())
    }

    /// Recreate attachments only on a size change. Refresh the UI registration afterwards.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let size = viewport_size(device, width, height);
        if self.size != size {
            self.size = size;
            self.output = passes::viewport(device, size);
            self.targets = Targets::new(device, size, self.quality, &self.passes);
        }
    }

    /// The single-sample, gamma-encoded Rgba8Unorm view for egui.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.output
    }

    /// Upload the objects. Returns the light projection of the previous frame if all of them
    /// stood in the same places, because their shadows are still correct for it.
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        objects: &[Instance],
    ) -> Result<Option<[[f32; 4]; 4]>, RenderError> {
        // After a failure the next frame starts from scratch.
        let settled = self.settled.take();
        let limit = device.limits().max_buffer_size;
        if objects.len() > u32::MAX as usize
            || objects.len() as u64 > limit / size_of::<PackedInstance>() as u64
        {
            return Err(RenderError::Capacity);
        }
        self.texture_ids.clear();
        std::mem::swap(&mut self.staging, &mut self.uploaded);
        self.staging.clear();
        self.staging
            .try_reserve(objects.len())
            .map_err(|_| RenderError::Capacity)?;
        for (&shape, batch) in &mut self.batches {
            let start = self.staging.len() as u32;
            for object in objects.iter().filter(|obj| obj.shape == shape) {
                let t = object.transform;
                let model = Mat4::from_scale_rotation_translation(
                    Vec3::from(t.scale),
                    Quat::from_array(t.rotation).normalize(),
                    Vec3::from(t.translation),
                );
                let [r, g, b] = object.color;
                self.texture_ids.push(object.texture);
                self.staging.push(PackedInstance {
                    model: model.to_cols_array_2d(),
                    color_selection: [r, g, b, f32::from(object.selected)],
                });
            }
            batch.previous = std::mem::replace(&mut batch.range, start..self.staging.len() as u32);
        }
        if self.staging.len() != objects.len() {
            return Err(RenderError::MissingModel);
        }
        let upload = bytemuck::cast_slice(&self.staging);
        let required = upload.len() as u64;
        if required > self.instances.size() {
            self.instances = instance_buffer(device, required.next_power_of_two().min(limit));
        }
        if !upload.is_empty() && (settled.is_none() || self.staging != self.uploaded) {
            queue.write_buffer(&self.instances, 0, upload);
        }
        // Colors and the selection cast no shadow.
        fn places(list: &[PackedInstance]) -> impl Iterator<Item = [[f32; 4]; 4]> {
            list.iter().map(|instance| instance.model)
        }
        Ok(settled.filter(|_| {
            self.batches.values().all(|b| b.range == b.previous)
                && places(&self.staging).eq(places(&self.uploaded))
        }))
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        albedo: Option<&wgpu::BindGroup>,
    ) -> Result<(), RenderError> {
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for batch in self.batches.values() {
            if batch.range.is_empty() {
                continue;
            }
            let mesh = self.meshes.get(batch.mesh)?;
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            // The depth-only pass draws all parts in a single call.
            let Some(white) = albedo else {
                pass.draw_indexed(0..mesh.index_count, 0, batch.range.clone());
                continue;
            };
            let mut start = batch.range.start;
            while start < batch.range.end {
                let id = self.texture_ids[start as usize];
                let mut end = start + 1;
                while end < batch.range.end && self.texture_ids[end as usize] == id {
                    end += 1;
                }
                let custom = id.and_then(|id| self.overrides.get(&id));
                if let Some(model) = &batch.source {
                    for part in model.parts() {
                        let group = custom
                            .or_else(|| part.texture.and_then(|i| batch.textures.get(i)))
                            .unwrap_or(white);
                        pass.set_bind_group(2, group, &[]);
                        pass.draw_indexed(part.indices.clone(), 0, start..end);
                    }
                } else {
                    pass.set_bind_group(2, custom.unwrap_or(white), &[]);
                    pass.draw_indexed(0..mesh.index_count, 0, start..end);
                }
                start = end;
            }
        }
        Ok(())
    }

    /// Encode shadows, lit geometry, the optional grid and selection edges.
    /// Submit the encoder once per rendered frame before reusing the uniform buffer.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view_projection: Mat4,
        instances: &[Instance],
        grid: bool,
    ) -> Result<(), RenderError> {
        let mut frame = Frame::new(view_projection, instances, grid, self.lighting)?;
        if self.quality.shadows == Shadows::Off {
            frame.sun_projection = UNSHADED;
        }
        let settled = self.prepare(device, queue, instances)?;
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame));
        let passes = &self.passes;
        let white = self
            .white
            .get_or_init(|| passes.base_color(device, queue, 1, 1, &[255; 4]));
        let targets = &self.targets;
        if let Some(clock) = &mut self.clock {
            clock.begin();
        }
        if frame.sun_projection != UNSHADED && settled != Some(frame.sun_projection) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Sun shadow map"),
                color_attachments: &[],
                depth_stencil_attachment: Some(depth_target(
                    &passes.shadow_map,
                    wgpu::StoreOp::Store,
                )),
                timestamp_writes: time(&mut self.clock, Stage::Shadows),
                ..Default::default()
            });
            pass.set_pipeline(&passes.shadow);
            pass.set_bind_group(0, &passes.frame, &[]);
            self.draw(&mut pass, None)?;
        }
        {
            // A single sample per pixel needs no separate target.
            let (view, resolve_target, store) = match &targets.multisample {
                Some(samples) => (samples, Some(&targets.resolved), wgpu::StoreOp::Discard),
                None => (&targets.resolved, None, wgpu::StoreOp::Store),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Lit world and ground"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store,
                    },
                })],
                depth_stencil_attachment: Some(depth_target(
                    &targets.depth,
                    wgpu::StoreOp::Discard,
                )),
                timestamp_writes: time(&mut self.clock, Stage::Scene),
                ..Default::default()
            });
            pass.set_pipeline(&passes.mesh);
            pass.set_bind_group(0, &passes.frame, &[]);
            pass.set_bind_group(1, &passes.lighting, &[]);
            pass.set_bind_group(2, white, &[]);
            self.draw(&mut pass, Some(white))?;
            pass.set_pipeline(&passes.grid);
            pass.draw(0..3, 0..1);
        }
        let selected = instances.iter().any(|instance| instance.selected);
        if let Some(upscale) = passes.upscale.get() {
            let sizes = Sizes {
                small: targets.inner.map(|side| side as f32),
                full: self.size.map(|side| side as f32),
                sharpness: f32::from(self.quality.sharpness) / 100.,
                outline: f32::from(selected),
                unused: [0.; 2],
            };
            queue.write_buffer(&upscale.sizes, 0, bytemuck::bytes_of(&sizes));
        }
        let output = &self.output;
        let steps = match (&targets.finish, passes.upscale.get()) {
            (Finish::Compose(mask), _) if selected => [Some((&passes.compose, mask, output)), None],
            (Finish::Compose(mask), _) => [Some((&passes.plain, mask, output)), None],
            (Finish::Stretch(scene), Some(p)) => [Some((&p.stretch, scene, output)), None],
            (
                Finish::Fsr1 {
                    enlarge,
                    enlarged,
                    sharpen,
                },
                Some(p),
            ) => [
                Some((&p.enlarge, enlarge, enlarged)),
                Some((&p.sharpen, sharpen, output)),
            ],
            // Targets are only created for a smaller picture together with these passes.
            (_, None) => [None, None],
        };
        for (pipeline, input, target) in steps.into_iter().flatten() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Selection outline and upscaling"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: time(&mut self.clock, Stage::Finish),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, input, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some(clock) = &mut self.clock {
            clock.end(encoder);
        }
        self.settled = Some(frame.sun_projection);
        Ok(())
    }
}

/// Queries around the next pass while the passes are measured.
fn time(clock: &mut Option<Clock>, stage: Stage) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
    clock.as_mut().and_then(|clock| clock.pass(stage))
}

fn depth_target(
    view: &wgpu::TextureView,
    store: wgpu::StoreOp,
) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.0),
            store,
        }),
        stencil_ops: None,
    }
}
