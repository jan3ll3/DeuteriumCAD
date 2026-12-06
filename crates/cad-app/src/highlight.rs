//! Hover and selection highlighting in the viewport
//! (`docs/behaviour/solid-modify-construct.md` 7.4, 7.5): the face
//! under the pointer takes a light-blue tint and a selected face a stronger
//! blue, a hovered edge a light thick line and a selected edge a blue one,
//! and a hovered or selected body tints all its faces (a mesh body, which
//! has no faces, is tinted as a body). Inside a dialog the faces and edges
//! its selection field holds are drawn the same way on the bodies as they
//! were before the feature (`crate::selector::decorate`).
//!
//! The colours are the theme's ([`crate::appearance::Highlight`]). Nothing
//! is uploaded again when the hover or the selection changes: a face's tint
//! is a draw of the face's index range of the body's resident mesh through
//! the renderer's highlight pipeline ([`FrameData::highlights`]), an edge's
//! line a few vertices of the frame's thick lines
//! ([`FrameData::wide_lines`]).

use crate::appearance::Highlight;
use crate::pick::Hit;
use crate::render::{FrameData, MeshDraw, ObjectUniform, push_wide_polyline};
use crate::scene::CachedBody;
use cad_api::Selection;
use cad_doc::BodyId;
use cad_math::DVec3;
use std::ops::Range;

/// How an entity is highlighted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Under the pointer: what a click would take.
    Hover,
    /// Selected, or held by a dialog's selection field.
    Selected,
}

impl Mark {
    /// The mark of an entity that is `selected` and/or `hovered` (selected
    /// wins), if any.
    pub fn of(selected: bool, hovered: bool) -> Option<Mark> {
        if selected {
            Some(Mark::Selected)
        } else if hovered {
            Some(Mark::Hover)
        } else {
            None
        }
    }

    /// The tint of a face or body.
    pub fn tint(self, hl: &Highlight) -> [f32; 4] {
        match self {
            Mark::Hover => hl.hover,
            Mark::Selected => hl.selected,
        }
    }

    /// The colour and width (points) of an edge's line.
    pub fn edge(self, hl: &Highlight) -> ([f32; 4], f32) {
        match self {
            Mark::Hover => (hl.edge_hover, hl.edge_hover_width),
            Mark::Selected => (hl.edge_selected, hl.edge_selected_width),
        }
    }
}

/// Lays the tint of `mark` over the triangles `range` (all of them for
/// `None`) of the resident mesh `key`. `strength` scales the tint's alpha
/// (the bodies are dimmed behind an active sketch).
pub fn tint(
    frame: &mut FrameData,
    hl: &Highlight,
    key: u64,
    range: Option<Range<u32>>,
    mark: Mark,
    strength: f32,
) {
    let mut color = mark.tint(hl);
    color[3] *= strength;
    let rim = match mark {
        Mark::Hover => 0.3,
        Mark::Selected => 0.45,
    };
    let uniform = ObjectUniform::plain(color, rim);
    // Tints of one kind share their object uniform, and the faces that
    // follow each other in a mesh's index buffer one draw (Select All on a
    // body of a thousand faces is one draw, not a thousand uniforms past
    // the frame's budget).
    let last = frame.highlights.last_mut();
    if let Some(d) = last
        && frame.objects.get(d.object as usize) == Some(&uniform)
    {
        if d.key == key
            && let (Some(a), Some(b)) = (d.range.as_mut(), range.as_ref())
            && a.end == b.start
        {
            a.end = b.end;
            return;
        }
        let object = d.object;
        frame.highlights.push(MeshDraw { key, object, range });
        return;
    }
    let object = frame.objects.len() as u32;
    frame.objects.push(uniform);
    frame.highlights.push(MeshDraw { key, object, range });
}

/// A thick line of `mark` along the edge polyline `pl` (`ppp`: pixels per
/// point, the widths are in points). A section plane cuts it as it cuts the
/// edge.
pub fn edge(frame: &mut FrameData, hl: &Highlight, pl: &[DVec3], mark: Mark, ppp: f32) {
    draw_edge(frame, hl, pl, mark, ppp, false);
}

/// A blend-tool edge highlight visible through the model's faces.
pub fn edge_through(frame: &mut FrameData, hl: &Highlight, pl: &[DVec3], mark: Mark, ppp: f32) {
    draw_edge(frame, hl, pl, mark, ppp, true);
}

fn draw_edge(
    frame: &mut FrameData,
    hl: &Highlight,
    pl: &[DVec3],
    mark: Mark,
    ppp: f32,
    through: bool,
) {
    let (color, width) = mark.edge(hl);
    let pts: Vec<[f32; 3]> = pl
        .iter()
        .map(|p| [p.x as f32, p.y as f32, p.z as f32])
        .collect();
    let first = frame.wide_lines.len();
    push_wide_polyline(&mut frame.wide_lines, &pts, color, width * ppp, true);
    if through {
        for vertex in &mut frame.wide_lines[first..] {
            vertex.params[3] = 2.0;
        }
    }
}

/// The canvas highlights of body `id` (its cached mesh `c`): the body tinted
/// when it is selected or hovered as a body, its selected and hovered faces
/// tinted, its selected and hovered edges drawn as thick lines.
#[allow(clippy::too_many_arguments)]
pub fn canvas_body(
    frame: &mut FrameData,
    hl: &Highlight,
    c: &CachedBody,
    id: BodyId,
    sel: &Selection,
    hover: Option<Hit>,
    strength: f32,
    ppp: f32,
) {
    let mine = hover.filter(|h| h.body == id);
    let body_hovered = mine.is_some_and(|h| h.face.is_none() && h.edge.is_none());
    if let Some(m) = Mark::of(sel.bodies.contains(&id), body_hovered) {
        tint(frame, hl, c.key, None, m, strength);
    }
    let faces_held = sel.faces.iter().any(|f| f.body == id);
    if faces_held || mine.is_some_and(|h| h.face.is_some()) {
        for (fid, range) in &c.faces {
            let name = c.body.faces.get(*fid).map(|f| f.name);
            let selected = faces_held
                && name.is_some_and(|n| sel.faces.iter().any(|f| f.body == id && f.name == n));
            let hovered = mine.is_some_and(|h| h.face == Some(*fid));
            if let Some(m) = Mark::of(selected, hovered) {
                tint(frame, hl, c.key, Some(range.clone()), m, strength);
            }
        }
    }
    let edges_held = sel.edges.iter().any(|e| e.body == id);
    if edges_held || mine.is_some_and(|h| h.edge.is_some()) {
        for (eid, pl) in &c.edges {
            let name = c.body.edges.get(*eid).map(|e| e.name);
            let selected = edges_held
                && name.is_some_and(|n| sel.edges.iter().any(|e| e.body == id && e.name == n));
            let hovered = mine.is_some_and(|h| h.edge == Some(*eid));
            if let Some(m) = Mark::of(selected, hovered) {
                edge(frame, hl, pl, m, ppp);
            }
        }
    }
}

/// Pixels per point of the viewport (the camera's viewport is in pixels,
/// the viewport rectangle in points); 1 before the first layout.
pub fn pixels_per_point(app: &crate::app::CadApp) -> f32 {
    let w = app.viewport_rect.width();
    let ppp = if app.viewport_rect.is_finite() && w > 0.0 {
        app.camera.viewport.x as f32 / w
    } else {
        1.0
    };
    if ppp.is_finite() && ppp > 0.0 {
        ppp
    } else {
        1.0
    }
}

/// What the frame marks on a face, for tests: the mark of the tint drawn
/// over the triangles `range` of mesh `key` (alone or with the faces next
/// to it in the index buffer), if any (the strongest one). A tint of the
/// whole body is not a mark of the face.
#[cfg(test)]
pub fn face_mark(frame: &FrameData, hl: &Highlight, key: u64, range: &Range<u32>) -> Option<Mark> {
    let mut found = None;
    for d in &frame.highlights {
        let covers = d
            .range
            .as_ref()
            .is_some_and(|r| r.start <= range.start && range.end <= r.end);
        if d.key != key || !covers {
            continue;
        }
        let c = frame.objects[d.object as usize].color;
        let rgb = |x: [f32; 4]| [x[0], x[1], x[2]];
        if rgb(c) == rgb(hl.selected) {
            return Some(Mark::Selected);
        }
        if rgb(c) == rgb(hl.hover) {
            found = Some(Mark::Hover);
        }
    }
    found
}

/// The thick-line segments of a frame, for tests: their ends, colour and
/// width in pixels.
#[cfg(test)]
pub fn wide_segments(frame: &FrameData) -> Vec<([f32; 3], [f32; 3], [f32; 4], f32)> {
    frame
        .wide_lines
        .as_chunks::<6>()
        .0
        .iter()
        .map(|q| (q[0].a, q[0].b, q[0].color, q[0].params[2]))
        .collect()
}
