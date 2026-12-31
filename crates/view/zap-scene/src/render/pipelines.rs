//! Shader modules and render pipelines. Every pipeline draws into a pass with a depth attachment, so all of
//! them carry the same depth format; 2D simply never tests against it.

use crate::render::camera::CAMERA_UNIFORM_SIZE;
use crate::render::mesh::{INSTANCE_SIZE, MESH_VERTEX_SIZE};
use crate::render::tess::FLAT_VERTEX_SIZE;

const COMMON: &str = include_str!("shaders/common.wgsl");
const GRID: &str = include_str!("shaders/grid.wgsl");
const FLAT: &str = include_str!("shaders/flat.wgsl");
const MESH: &str = include_str!("shaders/mesh.wgsl");

pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const PICK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
/// Bytes of the `LayerParams` uniform in `flat.wgsl`.
pub(crate) const LAYER_UNIFORM_SIZE: u64 = 32;

/// Samples per pixel of what is seen. Every backend offers four for the formats drawn (WebGPU guarantees no
/// other count, WebGL2 at least four). Pick indices are drawn with one: ids cannot be averaged.
pub(crate) const SAMPLES: u32 = 4;

const FLAT_ATTRIBUTES: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
    0 => Float32x2,
    1 => Unorm8x4,
    2 => Uint32,
    3 => Float32x4,
    4 => Unorm8x4,
    5 => Float32x4,
    6 => Float32x4,
    7 => Float32x2,
    8 => Uint32,
];
const MESH_ATTRIBUTES: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![
    0 => Float32x3,
    1 => Float32x3,
];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    2 => Float32x4,
    3 => Float32x4,
    4 => Float32x4,
    5 => Float32x4,
    6 => Float32x4,
    7 => Uint32,
];

/// The same geometry drawn twice: once for color, once for pick indices.
#[derive(Debug)]
pub(crate) struct Pair {
    pub color: wgpu::RenderPipeline,
    pub pick: wgpu::RenderPipeline,
}

impl Pair {
    pub fn get(&self, pick: bool) -> &wgpu::RenderPipeline {
        if pick { &self.pick } else { &self.color }
    }
}

#[derive(Debug)]
pub(crate) struct Pipelines {
    pub camera_layout: wgpu::BindGroupLayout,
    pub layer_layout: wgpu::BindGroupLayout,
    /// Layers in the plan view: no depth test, painter's order by z.
    pub flat_2d: Pair,
    /// Layers in 3D, as planes at their elevation.
    pub flat_3d: Pair,
    pub mesh: Pair,
    /// The grid behind the layers in the plan view, over the whole target.
    pub grid: wgpu::RenderPipeline,
}

#[derive(Clone, Copy)]
struct Depth {
    write: bool,
    compare: wgpu::CompareFunction,
}

impl Pipelines {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Pipelines {
        let camera_layout = camera_layout(device);
        let layer_layout = uniform_layout(
            device,
            "zap-scene layer",
            LAYER_UNIFORM_SIZE,
            wgpu::ShaderStages::VERTEX,
        );
        let flat_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("zap-scene flat"),
            bind_group_layouts: &[Some(&camera_layout), Some(&layer_layout)],
            immediate_size: 0,
        });
        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("zap-scene mesh"),
            bind_group_layouts: &[Some(&camera_layout)],
            immediate_size: 0,
        });
        let grid_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("zap-scene grid"),
            bind_group_layouts: &[Some(&camera_layout)],
            immediate_size: 0,
        });
        let grid_module = module(device, "zap-scene grid.wgsl", GRID);
        let flat_module = module(device, "zap-scene flat.wgsl", FLAT);
        let mesh_module = module(device, "zap-scene mesh.wgsl", MESH);

        let flat_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: FLAT_VERTEX_SIZE,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &FLAT_ATTRIBUTES,
        })];
        let mesh_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: MESH_VERTEX_SIZE,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &MESH_ATTRIBUTES,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_SIZE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &INSTANCE_ATTRIBUTES,
            }),
        ];

        let flat = |label: &str, depth: Depth| Pair {
            color: pipeline(
                device,
                label,
                &flat_layout,
                &flat_module,
                ("vs_flat", "fs_flat_color"),
                &flat_buffers,
                color_target(color_format),
                depth,
            ),
            pick: pipeline(
                device,
                label,
                &flat_layout,
                &flat_module,
                ("vs_flat", "fs_flat_pick"),
                &flat_buffers,
                pick_target(),
                depth,
            ),
        };
        let flat_2d = flat(
            "zap-scene flat 2d",
            Depth {
                write: false,
                compare: wgpu::CompareFunction::Always,
            },
        );
        let flat_3d = flat(
            "zap-scene flat 3d",
            Depth {
                write: true,
                compare: wgpu::CompareFunction::LessEqual,
            },
        );
        let mesh_depth = Depth {
            write: true,
            compare: wgpu::CompareFunction::Less,
        };
        let mesh = Pair {
            color: pipeline(
                device,
                "zap-scene mesh",
                &mesh_layout,
                &mesh_module,
                ("vs_mesh", "fs_mesh_color"),
                &mesh_buffers,
                color_target(color_format),
                mesh_depth,
            ),
            pick: pipeline(
                device,
                "zap-scene mesh pick",
                &mesh_layout,
                &mesh_module,
                ("vs_mesh", "fs_mesh_pick"),
                &mesh_buffers,
                pick_target(),
                mesh_depth,
            ),
        };
        let grid = pipeline(
            device,
            "zap-scene grid",
            &grid_layout,
            &grid_module,
            ("vs_grid", "fs_grid"),
            &[],
            color_target(color_format),
            Depth {
                write: false,
                compare: wgpu::CompareFunction::Always,
            },
        );
        Pipelines {
            grid,
            camera_layout,
            layer_layout,
            flat_2d,
            flat_3d,
            mesh,
        }
    }
}

fn module(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    let source = format!("{COMMON}\n{body}");
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

/// Group 0: the camera uniform, and the glyph atlas with its sampler.
fn camera_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("zap-scene camera"),
        entries: &[
            entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(CAMERA_UNIFORM_SIZE),
                },
            ),
            entry(
                1,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entry(
                2,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ],
    })
}

fn uniform_layout(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(size),
            },
            count: None,
        }],
    })
}

fn color_target(format: wgpu::TextureFormat) -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format,
        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
    }
}

fn pick_target() -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format: PICK_FORMAT,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    }
}

#[allow(clippy::too_many_arguments)]
fn pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    (vertex_entry, fragment_entry): (&str, &str),
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    target: wgpu::ColorTargetState,
    depth: Depth,
) -> wgpu::RenderPipeline {
    let samples = if target.format == PICK_FORMAT { 1 } else { SAMPLES };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vertex_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            // 2D shapes come in either winding (and mirroring flips it); bodies are shaded two-sided.
            cull_mode: None,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(depth.write),
            depth_compare: Some(depth.compare),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..wgpu::MultisampleState::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(target)],
        }),
        multiview_mask: None,
        cache: None,
    })
}
