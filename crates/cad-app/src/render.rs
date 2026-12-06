//! wgpu renderer for the viewport, driven through an egui paint callback.
//!
//! GPU resources (pipelines, per-body vertex/index buffers, the dynamic
//! uniform buffer and the per-frame line buffer) live inside egui-wgpu's
//! `CallbackResources`; every frame the application builds a [`FrameData`]
//! describing what to draw and which bodies need (re)uploading.
//!
//! Hover and selection highlights (`crate::highlight`) are drawn after the
//! shaded faces: tints over the triangles of the highlighted faces and
//! bodies ([`FrameData::highlights`], their own pipeline, which passes where
//! the face itself is the nearest surface) and thick lines over edges
//! ([`FrameData::wide_lines`], widened on screen by the vertex shader). They
//! were once more draws of the same triangles through the face pipeline,
//! whose `Less` depth test rejected every fragment of a triangle drawn a
//! second time at the same depth, so a hovered or selected face never
//! changed colour.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use std::collections::HashMap;
use std::ops::Range;
use wgpu::util::DeviceExt;

/// MSAA sample count of the swap chain (must match `NativeOptions`).
pub const MSAA_SAMPLES: u32 = 4;

/// Depth buffer format (must match `NativeOptions::depth_buffer = 32`).
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const OBJECT_STRIDE: u64 = 256;
/// Object uniforms a frame can hold.
pub const MAX_OBJECTS: u64 = 4096;

/// Shaded mesh vertex.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshVertex {
    /// Position.
    pub pos: [f32; 3],
    /// Normal.
    pub normal: [f32; 3],
    /// Analysis colour mixed over the object colour by its alpha (zero for
    /// none).
    pub color: [f32; 4],
}

/// Line vertex.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LineVertex {
    /// Position.
    pub pos: [f32; 3],
    /// Colour.
    pub color: [f32; 4],
    /// 1 for lines of the model (body edges) that a section plane cuts, 0
    /// for overlays (grid, previews, analyses).
    pub clip: f32,
}

impl LineVertex {
    /// An overlay vertex (not cut by a section plane).
    pub fn new(pos: [f32; 3], color: [f32; 4]) -> Self {
        Self {
            pos,
            color,
            clip: 0.0,
        }
    }
}

/// A corner of a thick line segment (highlighted edges): the segment's two
/// ends, and which end and side of the quad drawn for it this corner is.
/// The vertex shader widens the segment on screen, so the width is in
/// pixels whatever the zoom. Six vertices (two triangles) per segment
/// ([`push_wide_polyline`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct WideVertex {
    /// One end of the segment.
    pub a: [f32; 3],
    /// The other end.
    pub b: [f32; 3],
    /// Colour.
    pub color: [f32; 4],
    /// x: 0 at `a`, 1 at `b`; y: the side, -1 or 1; z: the width in pixels;
    /// w: 1 when a section plane cuts it; 2 also shows it through faces.
    pub params: [f32; 4],
}

/// Appends the segments of the polyline `pts` as thick lines `width` pixels
/// wide (`cut`: a section plane cuts them away, as it cuts body edges).
pub fn push_wide_polyline(
    out: &mut Vec<WideVertex>,
    pts: &[[f32; 3]],
    color: [f32; 4],
    width: f32,
    cut: bool,
) {
    let cut = if cut { 1.0 } else { 0.0 };
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        for (end, side) in [
            (0.0, -1.0),
            (0.0, 1.0),
            (1.0, 1.0),
            (0.0, -1.0),
            (1.0, 1.0),
            (1.0, -1.0),
        ] {
            out.push(WideVertex {
                a,
                b,
                color,
                params: [end, side, width, cut],
            });
        }
    }
}

/// A vertex of an image (Canvas, Decal).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ImageVertex {
    /// Position.
    pub pos: [f32; 3],
    /// Normal (Decals are lit by it).
    pub normal: [f32; 3],
    /// Image coordinates: (0, 0) top left, (1, 1) bottom right; outside
    /// that the image is not drawn.
    pub uv: [f32; 2],
    /// x: opacity; y: 1 when lit.
    pub params: [f32; 2],
}

/// An image to upload (RGBA, rows top to bottom).
#[derive(Clone, Debug)]
pub struct ImageUpload {
    /// Key of the image.
    pub key: u64,
    /// Size in pixels.
    pub size: [u32; 2],
    /// RGBA8 pixels.
    pub rgba: std::sync::Arc<Vec<u8>>,
}

/// Triangles textured with an uploaded image.
#[derive(Clone, Debug, Default)]
pub struct ImageDraw {
    /// Image key.
    pub key: u64,
    /// Vertices.
    pub vertices: Vec<ImageVertex>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Drawn over everything (a Canvas shown through bodies).
    pub through: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    /// View direction (xyz).
    forward: [f32; 4],
    /// Background colour (xyz) and 1.0 for orthographic projection (w).
    misc: [f32; 4],
    /// Screen right in the world (xyz).
    right: [f32; 4],
    /// Screen up in the world (xyz).
    up: [f32; 4],
    /// Section plane: the side `dot(xyz, p) > w` is cut away; xyz is zero
    /// without a section.
    clip: [f32; 4],
    /// Viewport size in pixels (xy), for line widths.
    viewport: [f32; 4],
}

/// Per-object shading parameters.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ObjectUniform {
    /// Colour (RGBA).
    pub color: [f32; 4],
    /// x: rim highlight strength; y: zebra stripe count (0: no zebra);
    /// z: 1 for horizontal stripes; w: 1 for stripes locked to the body.
    pub params: [f32; 4],
    /// x: zebra opacity; y: 1 for the environment-map (chrome) look;
    /// z: metallic; w: roughness of a material appearance (0: plain CAD
    /// shading).
    pub extra: [f32; 4],
}

impl ObjectUniform {
    /// A plain object of colour `color` with rim highlight `rim`.
    pub fn plain(color: [f32; 4], rim: f32) -> Self {
        Self {
            color,
            params: [rim, 0.0, 0.0, 0.0],
            extra: [0.0; 4],
        }
    }
}

/// A mesh to upload.
#[derive(Clone, Debug)]
pub struct MeshUpload {
    /// Key of the mesh (unique per body version).
    pub key: u64,
    /// Vertices.
    pub vertices: Vec<MeshVertex>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Edge lines of the body.
    pub edges: Vec<LineVertex>,
}

/// One draw of (a range of) a mesh with an object uniform.
#[derive(Clone, Debug)]
pub struct MeshDraw {
    /// Mesh key.
    pub key: u64,
    /// Object uniform index into [`FrameData::objects`].
    pub object: u32,
    /// Index range (`None` = whole mesh).
    pub range: Option<Range<u32>>,
}

/// Everything the renderer needs for one frame.
#[derive(Clone, Debug, Default)]
pub struct FrameData {
    /// View-projection matrix (column-major).
    pub view_proj: [[f32; 4]; 4],
    /// Eye position.
    pub eye: [f32; 3],
    /// Light direction (towards the light).
    pub light: [f32; 3],
    /// Unit view direction of the camera.
    pub forward: [f32; 3],
    /// Orthographic projection?
    pub ortho: bool,
    /// Background top colour.
    pub background: [f32; 3],
    /// Meshes to upload before drawing.
    pub uploads: Vec<MeshUpload>,
    /// Keys that must stay resident; everything else is evicted.
    pub keep: Vec<u64>,
    /// Object uniforms referenced by draws.
    pub objects: Vec<ObjectUniform>,
    /// Shaded draws.
    pub draws: Vec<MeshDraw>,
    /// Hover and selection tints: (ranges of) meshes drawn over the shaded
    /// faces in their object's colour, its alpha the strength, where the
    /// face is the nearest surface (`crate::highlight`).
    pub highlights: Vec<MeshDraw>,
    /// Edge draws: keys of meshes whose edge lines are drawn.
    pub edge_draws: Vec<u64>,
    /// Dynamic lines (grid, construction geometry, previews).
    pub lines: Vec<LineVertex>,
    /// Thick lines (highlighted edges), drawn last.
    pub wide_lines: Vec<WideVertex>,
    /// Viewport size in pixels (the widths of `wide_lines` are in pixels).
    pub viewport_px: [f32; 2],
    /// Draw shaded faces?
    pub shaded: bool,
    /// Without shading, still let the faces hide edges (they write depth
    /// only).
    pub depth_faces: bool,
    /// Draw the edges hidden behind faces, faintly.
    pub hidden_edges: bool,
    /// Screen right and up in the world (zebra stripes follow the screen).
    pub right: [f32; 3],
    /// See `right`.
    pub up: [f32; 3],
    /// Section plane (normal towards the side cut away, offset).
    pub clip: Option<([f32; 3], f32)>,
    /// Images to upload before drawing.
    pub image_uploads: Vec<ImageUpload>,
    /// Image keys that must stay resident.
    pub image_keep: Vec<u64>,
    /// Canvases and decals.
    pub image_draws: Vec<ImageDraw>,
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    edges: Option<wgpu::Buffer>,
    edge_count: u32,
}

/// GPU state stored in egui's callback resources.
pub struct Renderer {
    mesh_pipeline: wgpu::RenderPipeline,
    /// Faces that only write depth (Wireframe with hidden or visible edges).
    depth_pipeline: wgpu::RenderPipeline,
    /// Edges behind faces, faint.
    hidden_line_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    /// Hover and selection tints over faces.
    highlight_pipeline: wgpu::RenderPipeline,
    /// Thick lines.
    wide_pipeline: wgpu::RenderPipeline,
    bg_pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    objects: wgpu::Buffer,
    objects_bg: wgpu::BindGroup,
    meshes: HashMap<u64, GpuMesh>,
    lines: wgpu::Buffer,
    lines_capacity: u64,
    line_count: u32,
    wide: wgpu::Buffer,
    wide_capacity: u64,
    wide_count: u32,
    image_pipeline: wgpu::RenderPipeline,
    /// Images shown through bodies.
    image_through_pipeline: wgpu::RenderPipeline,
    image_layout: wgpu::BindGroupLayout,
    image_sampler: wgpu::Sampler,
    images: HashMap<u64, wgpu::BindGroup>,
    /// This frame's image triangles: (key, index range, through).
    image_batches: Vec<(u64, Range<u32>, bool)>,
    image_vertices: Option<wgpu::Buffer>,
    image_indices: Option<wgpu::Buffer>,
}

/// Drops the meshes a frame no longer needs: every mesh whose key the frame
/// does not keep (unless it keeps nothing while drawing something: a frame
/// built without the scene). The renderer and the tests that follow its
/// bookkeeping without a GPU share it.
pub fn retain_meshes<T>(meshes: &mut HashMap<u64, T>, frame: &FrameData) {
    if !frame.keep.is_empty() || frame.draws.is_empty() {
        let keep: std::collections::HashSet<u64> = frame.keep.iter().copied().collect();
        meshes.retain(|k, _| keep.contains(k));
    }
}

impl Renderer {
    /// Creates pipelines and buffers.
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("DeuteriumCAD shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals layout"),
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
        let objects_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("objects layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<ObjectUniform>() as u64
                    ),
                },
                count: None,
            }],
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals bg"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let objects = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("objects"),
            size: OBJECT_STRIDE * MAX_OBJECTS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let objects_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("objects bg"),
            layout: &objects_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &objects,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<ObjectUniform>() as u64),
                }),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("DeuteriumCAD layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&objects_layout)],
            immediate_size: 0,
        });
        let color_target = wgpu::ColorTargetState {
            format: target_format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let multisample = wgpu::MultisampleState {
            count: MSAA_SAMPLES,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };
        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mesh pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mesh"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<MeshVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.0,
                    clamp: 0.0,
                },
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mesh"),
                compilation_options: Default::default(),
                targets: &[Some(color_target.clone())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("line pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                compilation_options: Default::default(),
                targets: &[Some(color_target.clone())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let mesh_layout = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4],
        })];
        let line_layout = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32],
        })];
        let depth_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("depth-only mesh pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mesh"),
                compilation_options: Default::default(),
                buffers: &mesh_layout,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.0,
                    clamp: 0.0,
                },
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mesh"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let hidden_line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hidden line pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                compilation_options: Default::default(),
                buffers: &line_layout,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line_hidden"),
                compilation_options: Default::default(),
                targets: &[Some(color_target.clone())],
            }),
            multiview_mask: None,
            cache: None,
        });
        // Tints over faces: the same triangles as the faces, without the
        // faces' depth bias, so they pass where their face is the nearest
        // surface (`LessEqual`; a second draw through the face pipeline
        // fails its `Less` test at the depth the face itself wrote) and stay
        // hidden behind what is in front.
        let highlight_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("highlight pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mesh"),
                compilation_options: Default::default(),
                buffers: &mesh_layout,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_highlight"),
                compilation_options: Default::default(),
                targets: &[Some(color_target.clone())],
            }),
            multiview_mask: None,
            cache: None,
        });
        // Thick lines: two triangles per segment, widened on screen.
        let wide_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("wide line pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_wide"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<WideVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                compilation_options: Default::default(),
                targets: &[Some(color_target.clone())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let bg_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("background pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_bg"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_bg"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image layout"),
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
        let image_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("image layout"),
                bind_group_layouts: &[
                    Some(&globals_layout),
                    Some(&objects_layout),
                    Some(&image_layout),
                ],
                immediate_size: 0,
            });
        let image_pipeline_with = |through: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if through {
                    "image through pipeline"
                } else {
                    "image pipeline"
                }),
                layout: Some(&image_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_image"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<ImageVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2],
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                // Over the faces they lie on (pulled forward), not over what
                // is in front of them; a Canvas shown through bodies ignores
                // depth.
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(if through {
                        wgpu::CompareFunction::Always
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState {
                        constant: -4,
                        slope_scale: -1.0,
                        clamp: 0.0,
                    },
                }),
                multisample,
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_image"),
                    compilation_options: Default::default(),
                    targets: &[Some(color_target.clone())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let image_pipeline = image_pipeline_with(false);
        let image_through_pipeline = image_pipeline_with(true);
        let image_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("image sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let lines_capacity = 1 << 16;
        let lines = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lines"),
            size: lines_capacity * std::mem::size_of::<LineVertex>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let wide_capacity = 1 << 12;
        let wide = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wide lines"),
            size: wide_capacity * std::mem::size_of::<WideVertex>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            mesh_pipeline,
            depth_pipeline,
            hidden_line_pipeline,
            line_pipeline,
            highlight_pipeline,
            wide_pipeline,
            bg_pipeline,
            globals,
            globals_bg,
            objects,
            objects_bg,
            meshes: HashMap::new(),
            lines,
            lines_capacity,
            line_count: 0,
            wide,
            wide_capacity,
            wide_count: 0,
            image_pipeline,
            image_through_pipeline,
            image_layout,
            image_sampler,
            images: HashMap::new(),
            image_batches: Vec::new(),
            image_vertices: None,
            image_indices: None,
        }
    }

    /// Uploads new images, drops unused ones and packs this frame's image
    /// triangles into one vertex and one index buffer.
    fn upload_images(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &FrameData) {
        for up in &frame.image_uploads {
            let [w, h] = up.size;
            if w == 0 || h == 0 || up.rgba.len() != (w * h * 4) as usize {
                continue;
            }
            let texture = device.create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("image"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &up.rgba,
            );
            let view = texture.create_view(&Default::default());
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("image bg"),
                layout: &self.image_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.image_sampler),
                    },
                ],
            });
            self.images.insert(up.key, bg);
        }
        self.images.retain(|k, _| frame.image_keep.contains(k));
        self.image_batches.clear();
        let mut vertices: Vec<ImageVertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for d in &frame.image_draws {
            if !self.images.contains_key(&d.key) || d.indices.is_empty() {
                continue;
            }
            let base = vertices.len() as u32;
            let start = indices.len() as u32;
            vertices.extend_from_slice(&d.vertices);
            indices.extend(d.indices.iter().map(|i| i + base));
            self.image_batches
                .push((d.key, start..indices.len() as u32, d.through));
        }
        if indices.is_empty() {
            self.image_vertices = None;
            self.image_indices = None;
            return;
        }
        self.image_vertices = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("image vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
        self.image_indices = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("image indices"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
        );
    }

    fn draw_images(&self, pass: &mut wgpu::RenderPass<'static>) {
        let (Some(v), Some(i)) = (&self.image_vertices, &self.image_indices) else {
            return;
        };
        pass.set_bind_group(1, &self.objects_bg, &[0]);
        pass.set_vertex_buffer(0, v.slice(..));
        pass.set_index_buffer(i.slice(..), wgpu::IndexFormat::Uint32);
        // Images on faces first, then those shown through everything.
        for through in [false, true] {
            pass.set_pipeline(if through {
                &self.image_through_pipeline
            } else {
                &self.image_pipeline
            });
            for (key, range, t) in &self.image_batches {
                if *t != through {
                    continue;
                }
                if let Some(bg) = self.images.get(key) {
                    pass.set_bind_group(2, bg, &[]);
                    pass.draw_indexed(range.clone(), 0, 0..1);
                }
            }
        }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &FrameData) {
        for up in &frame.uploads {
            if up.vertices.is_empty() || up.indices.is_empty() {
                self.meshes.remove(&up.key);
                continue;
            }
            let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh vertices"),
                contents: bytemuck::cast_slice(&up.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh indices"),
                contents: bytemuck::cast_slice(&up.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            let edges = (!up.edges.is_empty()).then(|| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mesh edges"),
                    contents: bytemuck::cast_slice(&up.edges),
                    usage: wgpu::BufferUsages::VERTEX,
                })
            });
            self.meshes.insert(
                up.key,
                GpuMesh {
                    vertices,
                    indices,
                    index_count: up.indices.len() as u32,
                    edges,
                    edge_count: up.edges.len() as u32,
                },
            );
        }
        retain_meshes(&mut self.meshes, frame);
        let globals = Globals {
            view_proj: frame.view_proj,
            eye: [frame.eye[0], frame.eye[1], frame.eye[2], 1.0],
            light: [frame.light[0], frame.light[1], frame.light[2], 0.0],
            forward: [frame.forward[0], frame.forward[1], frame.forward[2], 0.0],
            misc: [
                frame.background[0],
                frame.background[1],
                frame.background[2],
                if frame.ortho { 1.0 } else { 0.0 },
            ],
            right: [frame.right[0], frame.right[1], frame.right[2], 0.0],
            up: [frame.up[0], frame.up[1], frame.up[2], 0.0],
            clip: match frame.clip {
                Some((n, d)) => [n[0], n[1], n[2], d],
                None => [0.0; 4],
            },
            viewport: [frame.viewport_px[0], frame.viewport_px[1], 0.0, 0.0],
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        let n = frame.objects.len().min(MAX_OBJECTS as usize);
        if n > 0 {
            let mut bytes = vec![0u8; n * OBJECT_STRIDE as usize];
            for (i, o) in frame.objects.iter().take(n).enumerate() {
                let b = bytemuck::bytes_of(o);
                bytes[i * OBJECT_STRIDE as usize..i * OBJECT_STRIDE as usize + b.len()]
                    .copy_from_slice(b);
            }
            queue.write_buffer(&self.objects, 0, &bytes);
        }
        let count = frame.lines.len() as u64;
        if count > self.lines_capacity {
            self.lines_capacity = count.next_power_of_two();
            self.lines = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lines"),
                size: self.lines_capacity * std::mem::size_of::<LineVertex>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if count > 0 {
            queue.write_buffer(&self.lines, 0, bytemuck::cast_slice(&frame.lines));
        }
        self.line_count = count as u32;
        let wide = frame.wide_lines.len() as u64;
        if wide > self.wide_capacity {
            self.wide_capacity = wide.next_power_of_two();
            self.wide = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("wide lines"),
                size: self.wide_capacity * std::mem::size_of::<WideVertex>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if wide > 0 {
            queue.write_buffer(&self.wide, 0, bytemuck::cast_slice(&frame.wide_lines));
        }
        self.wide_count = wide as u32;
        self.upload_images(device, queue, frame);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'static>, frame: &FrameData) {
        pass.set_bind_group(0, &self.globals_bg, &[]);
        pass.set_pipeline(&self.bg_pipeline);
        pass.set_bind_group(1, &self.objects_bg, &[0]);
        pass.draw(0..3, 0..1);
        if frame.shaded || frame.depth_faces {
            pass.set_pipeline(if frame.shaded {
                &self.mesh_pipeline
            } else {
                &self.depth_pipeline
            });
            self.draw_meshes(pass, &frame.draws);
        }
        if frame.shaded || frame.depth_faces {
            self.draw_images(pass);
        }
        // The hover and selection tints, over the faces they belong to.
        if !frame.highlights.is_empty() {
            pass.set_pipeline(&self.highlight_pipeline);
            self.draw_meshes(pass, &frame.highlights);
        }
        if frame.hidden_edges {
            pass.set_pipeline(&self.hidden_line_pipeline);
            pass.set_bind_group(1, &self.objects_bg, &[0]);
            for key in &frame.edge_draws {
                let Some(m) = self.meshes.get(key) else {
                    continue;
                };
                if let Some(e) = &m.edges {
                    pass.set_vertex_buffer(0, e.slice(..));
                    pass.draw(0..m.edge_count, 0..1);
                }
            }
        }
        pass.set_pipeline(&self.line_pipeline);
        pass.set_bind_group(1, &self.objects_bg, &[0]);
        for key in &frame.edge_draws {
            let Some(m) = self.meshes.get(key) else {
                continue;
            };
            if let Some(e) = &m.edges {
                pass.set_vertex_buffer(0, e.slice(..));
                pass.draw(0..m.edge_count, 0..1);
            }
        }
        if self.line_count > 0 {
            pass.set_vertex_buffer(0, self.lines.slice(..));
            pass.draw(0..self.line_count, 0..1);
        }
        // Highlighted edges, over the edges they highlight.
        if self.wide_count > 0 {
            pass.set_pipeline(&self.wide_pipeline);
            pass.set_bind_group(1, &self.objects_bg, &[0]);
            pass.set_vertex_buffer(0, self.wide.slice(..));
            pass.draw(0..self.wide_count, 0..1);
        }
    }

    /// Draws (ranges of) resident meshes with their object uniforms through
    /// the pipeline set on `pass`.
    fn draw_meshes(&self, pass: &mut wgpu::RenderPass<'static>, draws: &[MeshDraw]) {
        for d in draws {
            let Some(m) = self.meshes.get(&d.key) else {
                continue;
            };
            if d.object as u64 >= MAX_OBJECTS {
                continue;
            }
            pass.set_bind_group(1, &self.objects_bg, &[d.object * OBJECT_STRIDE as u32]);
            pass.set_vertex_buffer(0, m.vertices.slice(..));
            pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
            let range = d.range.clone().unwrap_or(0..m.index_count);
            if range.end <= m.index_count && range.start < range.end {
                pass.draw_indexed(range, 0, 0..1);
            }
        }
    }
}

/// The per-frame paint callback.
pub struct ViewportCallback {
    /// Frame contents.
    pub frame: FrameData,
}

impl CallbackTrait for ViewportCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(r) = resources.get_mut::<Renderer>() {
            r.upload(device, queue, &self.frame);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(r) = resources.get::<Renderer>() {
            r.draw(pass, &self.frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates the pipelines and renders one frame offscreen when a wgpu
    /// adapter is available; skipped (with a note) otherwise so CI machines
    /// without a GPU still pass.
    #[test]
    fn offscreen_frame() {
        let instance = wgpu::Instance::default();
        let adapter =
            match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            })) {
                Ok(a) => a,
                Err(_) => {
                    eprintln!("no wgpu adapter available; skipping offscreen render test");
                    return;
                }
            };
        let (device, queue) =
            match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("no wgpu device: {e}; skipping");
                    return;
                }
            };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = Renderer::new(&device, format);
        let size = wgpu::Extent3d {
            width: 64,
            height: 48,
            depth_or_array_layers: 1,
        };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("color"),
            size,
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size,
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let tri = MeshUpload {
            key: 1,
            vertices: vec![
                MeshVertex {
                    pos: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    color: [0.0; 4],
                },
                MeshVertex {
                    pos: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    color: [0.0; 4],
                },
                MeshVertex {
                    pos: [0.0, 1.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    color: [0.0; 4],
                },
            ],
            indices: vec![0, 1, 2],
            edges: vec![
                LineVertex {
                    pos: [0.0; 3],
                    color: [1.0; 4],
                    clip: 0.0,
                },
                LineVertex {
                    pos: [1.0, 0.0, 0.0],
                    color: [1.0; 4],
                    clip: 0.0,
                },
            ],
        };
        let frame = FrameData {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            eye: [0.0, 0.0, 5.0],
            light: [0.0, 0.0, 1.0],
            forward: [0.0, 0.0, -1.0],
            ortho: false,
            background: [0.3, 0.3, 0.3],
            uploads: vec![tri],
            keep: vec![1],
            objects: vec![
                ObjectUniform {
                    color: [1.0; 4],
                    params: [0.0; 4],
                    extra: [0.0; 4],
                },
                ObjectUniform {
                    color: [0.5, 0.6, 0.7, 1.0],
                    params: [0.0; 4],
                    extra: [0.0; 4],
                },
            ],
            draws: vec![MeshDraw {
                key: 1,
                object: 1,
                range: None,
            }],
            edge_draws: vec![1],
            lines: vec![
                LineVertex {
                    pos: [0.0; 3],
                    color: [1.0; 4],
                    clip: 0.0,
                },
                LineVertex {
                    pos: [0.0, 1.0, 0.0],
                    color: [1.0; 4],
                    clip: 0.0,
                },
            ],
            shaded: true,
            depth_faces: false,
            hidden_edges: true,
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            clip: None,
            // A 2 × 2 canvas over part of the view.
            image_uploads: vec![ImageUpload {
                key: 7,
                size: [2, 2],
                rgba: std::sync::Arc::new(vec![200; 16]),
            }],
            image_keep: vec![7],
            highlights: vec![MeshDraw {
                key: 1,
                object: 1,
                range: None,
            }],
            wide_lines: {
                let mut w = Vec::new();
                push_wide_polyline(
                    &mut w,
                    &[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
                    [0.2, 0.5, 1.0, 1.0],
                    3.0,
                    true,
                );
                w
            },
            viewport_px: [64.0, 48.0],
            image_draws: vec![ImageDraw {
                key: 7,
                vertices: [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]
                    .iter()
                    .map(|p| ImageVertex {
                        pos: [p[0], p[1], 0.2],
                        normal: [0.0, 0.0, 1.0],
                        uv: [p[0] + 0.5, 0.5 - p[1]],
                        params: [0.5, 0.0],
                    })
                    .collect(),
                indices: vec![0, 1, 2, 0, 2, 3],
                through: false,
            }],
        };
        renderer.upload(&device, &queue, &frame);
        assert_eq!(renderer.image_batches.len(), 1);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("offscreen"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            renderer.draw(&mut pass, &frame);
        }
        queue.submit([encoder.finish()]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    }
}

#[cfg(test)]
pub(crate) mod highlight_tests;

#[cfg(test)]
mod shader_tests {
    /// The WGSL compiles and validates (also where no GPU is available).
    #[test]
    fn the_shaders_validate() {
        let module = naga::front::wgsl::parse_str(include_str!("shaders.wgsl"))
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(include_str!("shaders.wgsl"))));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("valid shader module");
    }

    /// The uniform structs keep the sizes the shader expects.
    #[test]
    fn uniform_sizes_match_the_shader() {
        assert_eq!(std::mem::size_of::<super::ObjectUniform>(), 48);
        assert_eq!(std::mem::size_of::<super::Globals>(), 64 + 8 * 16);
        assert_eq!(std::mem::size_of::<super::WideVertex>(), 56);
        assert_eq!(std::mem::size_of::<super::MeshVertex>(), 40);
        assert_eq!(std::mem::size_of::<super::LineVertex>(), 32);
    }
}
