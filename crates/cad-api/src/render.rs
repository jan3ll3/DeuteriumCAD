//! Path-traced pictures of the visible bodies, in one place for the
//! `render.image` command (a file for an agent) and the application's
//! Render window (a preview that is saved on request): both gather the
//! bodies and their appearances the same way and trace them with
//! [`cad_render`].

use crate::Session;
use cad_brep::{BodyMesh, tessellate};
use cad_doc::{BodyId, Document};
pub use cad_render::{Control, Image, TraceOptions, View};
use cad_render::{Material, TraceItem};

/// The look of a body that has no appearance of its own.
pub const DEFAULT_MATERIAL: Material = Material {
    color: [0.72, 0.74, 0.77],
    metallic: 0.0,
    roughness: 0.45,
    opacity: 1.0,
};

/// The material a body renders with: its appearance, or the default.
pub fn material_of(doc: &Document, body: BodyId) -> Material {
    doc.body_appearance(body)
        .map_or(DEFAULT_MATERIAL, |a| Material {
            color: a.color,
            metallic: a.metallic,
            roughness: a.roughness,
            opacity: a.opacity,
        })
}

/// What a render shows: triangles with their materials. It owns them, so a
/// render can run on another thread while the document goes on changing.
#[derive(Clone, Default)]
pub struct RenderScene {
    items: Vec<(BodyMesh, Material)>,
}

impl RenderScene {
    /// A scene of meshes the caller already has.
    pub fn new(items: Vec<(BodyMesh, Material)>) -> Self {
        Self { items }
    }

    /// The visible bodies of the session, tessellated with its tolerance.
    pub fn visible_bodies(s: &Session) -> Self {
        let items = s
            .document
            .bodies()
            .keys()
            .copied()
            .filter(|b| !s.document.is_body_hidden(*b))
            .filter_map(|b| {
                s.document
                    .body(b)
                    .map(|body| (tessellate(body, &s.tess), material_of(&s.document, b)))
            })
            .collect();
        Self { items }
    }

    /// Number of bodies.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Is there nothing to render?
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn trace_items(&self) -> Vec<TraceItem<'_>> {
        self.items
            .iter()
            .map(|(mesh, material)| TraceItem {
                mesh,
                material: *material,
            })
            .collect()
    }

    /// The picture, in one pass of `opts.samples` samples per pixel.
    pub fn trace(&self, opts: &TraceOptions) -> Image {
        cad_render::path_trace(&self.trace_items(), opts)
    }

    /// The picture in passes of `passes[i]` samples per pixel
    /// ([`cad_render::pass_schedule`]): `on_pass` gets the picture so far
    /// after each. Returns false when `control` cancelled it. The last
    /// picture is the one [`RenderScene::trace`] gives for the same total.
    pub fn trace_progressive(
        &self,
        opts: &TraceOptions,
        passes: &[usize],
        control: &Control,
        on_pass: impl FnMut(Image, usize),
    ) -> bool {
        cad_render::path_trace_progressive(&self.trace_items(), opts, passes, control, on_pass)
    }
}
