//! GPU state shared between frames. Size-dependent textures are grouped in Targets.

use std::sync::{Arc, OnceLock};

use bytemuck::{Pod, Zeroable};

use crate::{PackedInstance, Quality, Shadows, Upscaler, VIEWPORT_FORMAT, geometry::Vertex};

pub(super) const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLED: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING;

fn attachment(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
    later: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | later,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// The picture that egui samples. It outlives every change of the quality.
pub(super) fn viewport(device: &wgpu::Device, size: [u32; 2]) -> wgpu::TextureView {
    let later = SAMPLED | wgpu::TextureUsages::COPY_SRC;
    attachment(device, "Scene viewport", size, VIEWPORT_FORMAT, 1, later)
}

/// Attachments between the scene and the viewport.
pub(super) struct Targets {
    /// Pixels that the scene is drawn at.
    pub inner: [u32; 2],
    /// Samples that are averaged into `resolved`, or none with a single one.
    pub multisample: Option<wgpu::TextureView>,
    pub resolved: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub finish: Finish,
}

/// Way of the scene picture into the viewport, with everything its passes read.
pub(super) enum Finish {
    /// Both have the same size.
    Compose(wgpu::BindGroup),
    Stretch(wgpu::BindGroup),
    Fsr1 {
        enlarge: wgpu::BindGroup,
        enlarged: wgpu::TextureView,
        sharpen: wgpu::BindGroup,
    },
}

impl Targets {
    /// `quality` has to fit the device and `passes`.
    pub fn new(device: &wgpu::Device, size: [u32; 2], quality: Quality, passes: &Passes) -> Self {
        let inner = quality.inner(size);
        let samples = quality.samples;
        let resolved = attachment(
            device,
            "Color and selection mask",
            inner,
            VIEWPORT_FORMAT,
            1,
            SAMPLED,
        );
        let finish = match passes.upscale.get() {
            Some(upscale) if inner != size => match quality.upscaler {
                Upscaler::Bilinear => Finish::Stretch(upscale.bind(device, &resolved, &resolved)),
                Upscaler::Fsr1 => {
                    let enlarged =
                        attachment(device, "Enlarged scene", size, VIEWPORT_FORMAT, 1, SAMPLED);
                    Finish::Fsr1 {
                        enlarge: upscale.bind(device, &resolved, &resolved),
                        sharpen: upscale.bind(device, &enlarged, &resolved),
                        enlarged,
                    }
                }
            },
            _ => Finish::Compose(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Selection mask"),
                layout: &passes.mask,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&resolved),
                }],
            })),
        };
        Self {
            inner,
            multisample: (samples > 1).then(|| {
                attachment(
                    device,
                    "Scene color MSAA",
                    inner,
                    VIEWPORT_FORMAT,
                    samples,
                    wgpu::TextureUsages::empty(),
                )
            }),
            resolved,
            depth: attachment(
                device,
                "Scene depth",
                inner,
                DEPTH,
                samples,
                wgpu::TextureUsages::empty(),
            ),
            finish,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Shadow,
    Mesh,
    Grid,
    /// Fill the target with the result of this fragment function.
    Picture(&'static str),
}

fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    samples: u32,
    pass: Pass,
) -> wgpu::RenderPipeline {
    let attributes = [
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 7 => Float32x2, 8 => Float32x3],
        },
        wgpu::VertexBufferLayout {
            array_stride: size_of::<PackedInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4],
        },
    ];
    let (vs, fs) = match pass {
        Pass::Shadow => ("shadow_vertex", None),
        Pass::Mesh => ("mesh_vertex", Some("mesh_fragment")),
        Pass::Grid => ("sky_vertex", Some("sky_fragment")),
        Pass::Picture(entry) => ("fullscreen", Some(entry)),
    };
    let targets = [Some(VIEWPORT_FORMAT.into())];
    let bias = if pass == Pass::Shadow {
        wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.0,
            clamp: 0.0,
        }
    } else {
        Default::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fs.unwrap_or(vs)),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: if matches!(pass, Pass::Mesh | Pass::Shadow) {
                &attributes
            } else {
                &[]
            },
        },
        fragment: fs.map(|entry| wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: Default::default(),
        depth_stencil: (!matches!(pass, Pass::Picture(_))).then_some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: pass != Pass::Grid,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias,
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        multiview: None,
        cache: None,
    })
}

/// Uniform of upscale.wgsl.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(super) struct Sizes {
    pub small: [f32; 2],
    pub full: [f32; 2],
    pub sharpness: f32,
    pub outline: f32,
    /// Some OpenGL drivers need multiples of 16 bytes.
    pub unused: [f32; 2],
}

/// Passes for a scene picture that is smaller than the viewport.
pub(super) struct Upscale {
    pub stretch: wgpu::RenderPipeline,
    pub enlarge: wgpu::RenderPipeline,
    pub sharpen: wgpu::RenderPipeline,
    pub sizes: wgpu::Buffer,
    bilinear: wgpu::Sampler,
    layout: wgpu::BindGroupLayout,
}

impl Upscale {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("upscale.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Upscaling"),
            entries: &[
                picture_entry(0),
                picture_entry(1),
                sampler_entry(2, wgpu::SamplerBindingType::Filtering),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let passes = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Upscaling"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let create = |entry| pipeline(device, &module, &passes, 1, Pass::Picture(entry));
        Self {
            stretch: create("stretch"),
            enlarge: create("enlarge"),
            sharpen: create("sharpen"),
            sizes: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Upscaling sizes"),
                size: size_of::<Sizes>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            // The edge of the picture continues outside of it.
            bilinear: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Upscaling"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            layout,
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        picture: &wgpu::TextureView,
        scene: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Upscaling"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(picture),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(scene),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.bilinear),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.sizes.as_entire_binding(),
                },
            ],
        })
    }
}

fn picture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32, kind: wgpu::SamplerBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(kind),
        count: None,
    }
}

pub(super) struct Passes {
    pub shadow: wgpu::RenderPipeline,
    pub grid: wgpu::RenderPipeline,
    pub mesh: wgpu::RenderPipeline,
    pub compose: wgpu::RenderPipeline,
    /// The same picture as `compose` while nothing is selected.
    pub plain: wgpu::RenderPipeline,
    /// Created for the first scene picture that is smaller than the viewport. Another thread
    /// can do that beside the frames.
    pub upscale: Arc<OnceLock<Upscale>>,
    pub frame: wgpu::BindGroup,
    pub lighting: wgpu::BindGroup,
    pub shadow_map: wgpu::TextureView,
    pub albedo: wgpu::BindGroupLayout,
    pub linear: wgpu::Sampler,
    mask: wgpu::BindGroupLayout,
    shadows: wgpu::BindGroupLayout,
    comparison: wgpu::Sampler,
    scene: wgpu::ShaderModule,
    scene_layout: wgpu::PipelineLayout,
}

/// An empty shadow map and its binding. Without shadows one texel keeps the binding valid.
fn sun_depth(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    comparison: &wgpu::Sampler,
    shadows: Shadows,
) -> (wgpu::TextureView, wgpu::BindGroup) {
    let limit = device.limits().max_texture_dimension_2d;
    let side = shadows.side().unwrap_or(1).min(limit);
    let map = attachment(device, "Sun depth", [side; 2], DEPTH, 1, SAMPLED);
    let lighting = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Lighting"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&map),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(comparison),
            },
        ],
    });
    (map, lighting)
}

impl Passes {
    /// Follow new settings and keep everything that does not depend on the change.
    pub fn adapt(&mut self, device: &wgpu::Device, old: Quality, new: Quality) {
        if new.samples != old.samples {
            let create =
                |pass| pipeline(device, &self.scene, &self.scene_layout, new.samples, pass);
            (self.mesh, self.grid) = (create(Pass::Mesh), create(Pass::Grid));
        }
        if new.shadows != old.shadows {
            (self.shadow_map, self.lighting) =
                sun_depth(device, &self.shadows, &self.comparison, new.shadows);
        }
        if new.scale < 100 {
            self.upscale.get_or_init(|| Upscale::new(device));
        }
    }

    /// Hardware sRGB decoding keeps material factors and shading in linear space.
    pub fn base_color(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> wgpu::BindGroup {
        use wgpu::util::{DeviceExt, TextureDataOrder};
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Base color image"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::MipMajor,
            rgba,
        );
        let view = texture.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Base color binding"),
            layout: &self.albedo,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.linear),
                },
            ],
        })
    }

    pub fn new(device: &wgpu::Device, uniform: &wgpu::Buffer, quality: Quality) -> Self {
        let scene = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let outline = device.create_shader_module(wgpu::include_wgsl!("outline.wgsl"));

        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Frame uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let frame = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Frame"),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Shadow pass"),
            bind_group_layouts: &[&frame_layout],
            push_constant_ranges: &[],
        });
        let lighting_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Lighting resources"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                sampler_entry(1, wgpu::SamplerBindingType::Comparison),
            ],
        });
        let comparison = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Sun comparison"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let (shadow_map, lighting) =
            sun_depth(device, &lighting_layout, &comparison, quality.shadows);
        let albedo = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Base color"),
            entries: &[
                picture_entry(0),
                sampler_entry(1, wgpu::SamplerBindingType::Filtering),
            ],
        });
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Albedo bilinear"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Scene pass"),
            bind_group_layouts: &[&frame_layout, &lighting_layout, &albedo],
            push_constant_ranges: &[],
        });
        let mask = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Selection mask"),
            entries: &[picture_entry(0)],
        });
        let picture_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Selection outline"),
            bind_group_layouts: &[&mask],
            push_constant_ranges: &[],
        });
        let samples = quality.samples;
        let picture = |entry| pipeline(device, &outline, &picture_layout, 1, Pass::Picture(entry));
        let upscale = OnceLock::new();
        if quality.scale < 100 {
            upscale.get_or_init(|| Upscale::new(device));
        }
        Self {
            shadow: pipeline(device, &scene, &shadow_layout, 1, Pass::Shadow),
            mesh: pipeline(device, &scene, &scene_layout, samples, Pass::Mesh),
            grid: pipeline(device, &scene, &scene_layout, samples, Pass::Grid),
            compose: picture("compose"),
            plain: picture("plain"),
            upscale: Arc::new(upscale),
            frame,
            lighting,
            shadow_map,
            albedo,
            linear,
            mask,
            shadows: lighting_layout,
            comparison,
            scene,
            scene_layout,
        }
    }
}
