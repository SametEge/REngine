//! GPU state shared between frames. Size-dependent textures are grouped in Targets.

use crate::{PackedInstance, VIEWPORT_FORMAT, geometry::Vertex};

const MSAA: u32 = 4;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

fn attachment(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
) -> wgpu::TextureView {
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if samples == 1 {
        usage |= wgpu::TextureUsages::TEXTURE_BINDING;
        if cfg!(test) && format == VIEWPORT_FORMAT {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
    }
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
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

pub(super) struct Targets {
    pub size: [u32; 2],
    pub output: wgpu::TextureView,
    pub multisample: wgpu::TextureView,
    pub resolved: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub mask: wgpu::BindGroup,
}

impl Targets {
    pub fn new(device: &wgpu::Device, size: [u32; 2], compose: &wgpu::RenderPipeline) -> Self {
        let resolved = attachment(device, "Color and selection mask", size, VIEWPORT_FORMAT, 1);
        let mask = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Selection mask"),
            layout: &compose.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&resolved),
            }],
        });
        Self {
            size,
            output: attachment(device, "Scene viewport", size, VIEWPORT_FORMAT, 1),
            multisample: attachment(device, "Scene color MSAA", size, VIEWPORT_FORMAT, MSAA),
            resolved,
            depth: attachment(device, "Scene depth MSAA", size, DEPTH, MSAA),
            mask,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Shadow,
    Mesh,
    Grid,
    Compose,
}

fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: Option<&wgpu::PipelineLayout>,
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
        Pass::Compose => ("fullscreen", Some("compose")),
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
        label: Some(vs),
        layout,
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
        depth_stencil: (pass != Pass::Compose).then_some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: pass != Pass::Grid,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias,
        }),
        multisample: wgpu::MultisampleState {
            count: if matches!(pass, Pass::Mesh | Pass::Grid) {
                MSAA
            } else {
                1
            },
            ..Default::default()
        },
        multiview: None,
        cache: None,
    })
}

pub(super) struct Passes {
    pub shadow: wgpu::RenderPipeline,
    pub grid: wgpu::RenderPipeline,
    pub mesh: wgpu::RenderPipeline,
    pub compose: wgpu::RenderPipeline,
    pub frame: wgpu::BindGroup,
    pub lighting: wgpu::BindGroup,
    pub shadow_map: wgpu::TextureView,
    pub albedo: wgpu::BindGroupLayout,
    pub linear: wgpu::Sampler,
}

impl Passes {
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

    pub fn new(device: &wgpu::Device, uniform: &wgpu::Buffer) -> Self {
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
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let side = 2048.min(device.limits().max_texture_dimension_2d);
        let shadow_map = attachment(device, "Sun depth", [side; 2], DEPTH, 1);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Sun comparison"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let lighting = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Lighting"),
            layout: &lighting_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&shadow_map),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let albedo = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Base color"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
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
        Self {
            shadow: pipeline(device, &scene, Some(&shadow_layout), Pass::Shadow),
            mesh: pipeline(device, &scene, Some(&scene_layout), Pass::Mesh),
            grid: pipeline(device, &scene, Some(&scene_layout), Pass::Grid),
            compose: pipeline(device, &outline, None, Pass::Compose),
            frame,
            lighting,
            shadow_map,
            albedo,
            linear,
        }
    }
}
