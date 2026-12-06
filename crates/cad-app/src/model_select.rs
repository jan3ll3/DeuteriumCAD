//! SELECT panel in model mode: Window, Freeform and Paint selection by
//! dragging on the canvas, Selection Priority (what a click or a drag
//! takes: bodies, faces or edges) and Selection Filters (which kinds can
//! be selected at all).
//!
//! A window dragged left to right takes what it encloses, right to left
//! what it touches; a freeform lasso drawn clockwise encloses, counter-
//! clockwise crosses; paint takes what the pointer passes over. Shift adds
//! to the selection, Ctrl removes from it. While a tool dialog is open the
//! drag fills its active field instead (what the field takes: bodies,
//! faces or edges), adding to it, Ctrl taking away
//! (`crate::tool_dialog::take_region`).
//!
//! The left button on the canvas is followed here ([`gesture`]) rather than
//! through egui's click and drag flags: a press is a click as long as the
//! pointer stays within the drag threshold of where it went down, however
//! long the button is held, and a drag once it goes further. egui also ends
//! a click after 0.8 s (a slow click, or a slow frame between press and
//! release, was then a one-pixel window that emptied the selection), and
//! the modifier keys are those the button events carry, held at the press
//! or at the release (the key state at the end of the frame has already
//! lost a Shift released together with the button).

use crate::app::CadApp;
use crate::pick::Hit;
use crate::sketch_mode::SelectMode;
use cad_api::{EdgeRef, FaceRef};
use cad_doc::BodyId;
use cad_math::{DVec2, DVec3};

/// What a click or a drag selects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// A click takes the face or edge under the pointer (not its body;
    /// a mesh body has no faces and is taken whole); a drag
    /// takes bodies.
    #[default]
    Default,
    /// Bodies.
    Bodies,
    /// Faces.
    Faces,
    /// Edges.
    Edges,
}

impl Priority {
    /// The choices, in menu order.
    pub const ALL: [Priority; 4] = [
        Priority::Default,
        Priority::Bodies,
        Priority::Faces,
        Priority::Edges,
    ];

    /// The menu label.
    pub fn label(self) -> &'static str {
        match self {
            Priority::Default => "Default",
            Priority::Bodies => "Select Body Priority",
            Priority::Faces => "Select Face Priority",
            Priority::Edges => "Select Edge Priority",
        }
    }
}

/// Which kinds can be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    /// Bodies.
    pub bodies: bool,
    /// Faces.
    pub faces: bool,
    /// Edges.
    pub edges: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            bodies: true,
            faces: true,
            edges: true,
        }
    }
}

/// The model-mode selection state.
#[derive(Clone, Debug, Default)]
pub struct ModelSelect {
    /// What a drag on empty canvas does.
    pub mode: SelectMode,
    /// What clicks and drags take.
    pub priority: Priority,
    /// What can be selected.
    pub filter: Filter,
    /// The drag in progress: its path in pixels.
    pub drag: Option<Vec<DVec2>>,
    /// The left-button press on the canvas being followed ([`gesture`]).
    pub press: Option<Press>,
    /// The Selection Priority window is open.
    pub show_priority: bool,
    /// The Selection Filters window is open.
    pub show_filters: bool,
}

/// How a click or a drag changes the selection: Shift adds, Ctrl
/// (Command on macOS) removes, neither replaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Change {
    /// What is taken becomes the selection.
    #[default]
    Replace,
    /// Shift: added to the selection.
    Add,
    /// Ctrl: taken out of the selection.
    Remove,
}

impl Change {
    /// The change the keys ask for (Shift wins when both are held).
    pub fn of(shift: bool, ctrl: bool) -> Change {
        if shift {
            Change::Add
        } else if ctrl {
            Change::Remove
        } else {
            Change::Replace
        }
    }

    /// The `select.set` mode.
    pub fn mode(self) -> &'static str {
        match self {
            Change::Replace => "replace",
            Change::Add => "add",
            Change::Remove => "remove",
        }
    }
}

/// A left-button press on the canvas, followed from the press to the
/// release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    /// Where the button went down, in points.
    pub origin: egui::Pos2,
    /// The pointer went further than the drag threshold from `origin`: a
    /// drag, not a click.
    pub dragged: bool,
    /// Esc gave it up: the release does nothing.
    pub cancelled: bool,
    /// Shift was held at the press, during it or at the release.
    pub shift: bool,
    /// Ctrl (Command on macOS) was held at the press, during it or at the
    /// release.
    pub ctrl: bool,
}

impl Press {
    fn new(origin: egui::Pos2, keys: egui::Modifiers) -> Press {
        let mut p = Press {
            origin,
            dragged: false,
            cancelled: false,
            shift: false,
            ctrl: false,
        };
        p.keys(keys);
        p
    }

    /// The pointer at `p`.
    fn reach(&mut self, p: egui::Pos2, threshold: f32) {
        self.dragged |= self.origin.distance(p) > threshold;
    }

    /// The keys held now.
    fn keys(&mut self, keys: egui::Modifiers) {
        self.shift |= keys.shift;
        self.ctrl |= keys.command;
    }

    /// What it is while the button is still down.
    fn held(&self) -> Gesture {
        if self.cancelled || !self.dragged {
            Gesture::Idle
        } else {
            Gesture::Drag {
                from: self.origin,
                ended: false,
                shift: self.shift,
                ctrl: self.ctrl,
            }
        }
    }

    /// What it was, released.
    fn released(&self) -> Gesture {
        if self.cancelled {
            Gesture::Idle
        } else if self.dragged {
            Gesture::Drag {
                from: self.origin,
                ended: true,
                shift: self.shift,
                ctrl: self.ctrl,
            }
        } else {
            Gesture::Click {
                at: self.origin,
                shift: self.shift,
                ctrl: self.ctrl,
            }
        }
    }
}

/// What the left button did on the canvas this frame ([`gesture`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// Nothing to act on: no press, or a press still within the threshold.
    Idle,
    /// The pointer went past the drag threshold: a drag.
    Drag {
        /// Where the button went down (points).
        from: egui::Pos2,
        /// Released this frame.
        ended: bool,
        /// Shift was held (at the press, during the drag or the release).
        shift: bool,
        /// Ctrl was held.
        ctrl: bool,
    },
    /// Released within the threshold: a click.
    Click {
        /// Where the button went down (points).
        at: egui::Pos2,
        /// Shift was held at the press or the release.
        shift: bool,
        /// Ctrl was held at the press or the release.
        ctrl: bool,
    },
}

impl Gesture {
    /// The keys a click or a drag was made with: Shift, Ctrl.
    pub fn keys(self) -> Option<(bool, bool)> {
        match self {
            Gesture::Idle => None,
            Gesture::Drag { shift, ctrl, .. } | Gesture::Click { shift, ctrl, .. } => {
                Some((shift, ctrl))
            }
        }
    }
}

/// Did the press at `p` go to the canvas itself: egui gave it the viewport
/// (`response`), and no window, menu, navigation gizmo or navigation bar lies over
/// that point (egui lets the canvas under a button that only senses clicks
/// take the drag of a press on that button).
fn on_canvas(response: &egui::Response, p: egui::Pos2) -> bool {
    response.rect.contains(p)
        && (response.is_pointer_button_down_on() || response.clicked())
        && response
            .ctx
            .layer_id_at(p)
            .is_none_or(|l| l == response.layer_id)
}

/// Follows the left button on the canvas (`response`, the viewport) and
/// says what it did this frame. A press is a click when the pointer stays
/// within the drag threshold (egui's `max_click_dist`, 6 points) of where
/// it went down until the release, however long the button is held, and a
/// drag as soon as it goes further; every pointer event of the frame
/// counts, so a swing out and back within one frame is a drag, as egui has
/// it. The keys are those of the button events and of the frames between
/// (see the module notes).
pub fn gesture(app: &mut CadApp, response: &egui::Response) -> Gesture {
    let ctx = response.ctx.clone();
    let threshold = ctx.options(|o| o.input_options.max_click_dist);
    type Ev = (egui::Pos2, Option<(bool, egui::Modifiers)>);
    let (events, down, held): (Vec<Ev>, bool, egui::Modifiers) = ctx.input(|i| {
        let events = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::PointerMoved(p) => Some((*p, None)),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                } => Some((*pos, Some((*pressed, *modifiers)))),
                _ => None,
            })
            .collect();
        (
            events,
            i.pointer.button_down(egui::PointerButton::Primary),
            i.modifiers,
        )
    });
    let mut press = app.model_select.press.take();
    let mut out = Gesture::Idle;
    // The keys of this frame's button events.
    let mut keys_seen = egui::Modifiers::NONE;
    for (p, button) in events {
        match button {
            None => {
                if let Some(pr) = &mut press {
                    pr.reach(p, threshold);
                }
            }
            Some((true, keys)) => {
                keys_seen |= keys;
                // A new press (the last one's release, if it never came,
                // is past).
                press = on_canvas(response, p).then(|| Press::new(p, keys));
            }
            Some((false, keys)) => {
                keys_seen |= keys;
                if let Some(mut pr) = press.take() {
                    pr.reach(p, threshold);
                    pr.keys(keys);
                    out = pr.released();
                }
            }
        }
    }
    if let Some(pr) = &mut press {
        if down {
            pr.keys(held);
            out = pr.held();
        } else {
            // The release never came (the window lost the pointer).
            press = None;
        }
    }
    app.model_select.press = press;
    if out == Gesture::Idle && press.is_none() && response.clicked() {
        // A click egui gave the canvas that was not followed here.
        let at = response
            .interact_pointer_pos()
            .unwrap_or(response.rect.center());
        let keys = keys_seen | held;
        out = Gesture::Click {
            at,
            shift: keys.shift,
            ctrl: keys.command,
        };
    }
    out
}

/// The press being followed, while it is still a click: the hover stays
/// on what was under the pointer when the button went down (a hand that
/// wanders a pixel or two takes what it pressed on).
pub fn pressing_at(app: &CadApp) -> Option<egui::Pos2> {
    app.model_select
        .press
        .filter(|p| !p.dragged && !p.cancelled)
        .map(|p| p.origin)
}

/// Esc: gives up the press being followed, and the selection drag with it.
/// Returns whether a drag was given up (Esc then does nothing else).
pub fn cancel(app: &mut CadApp) -> bool {
    if let Some(p) = &mut app.model_select.press {
        p.cancelled = true;
    }
    let dragging = app.model_select.drag.take().is_some();
    if dragging {
        app.status = "Selection cancelled".into();
    }
    dragging
}

/// What a selection drag takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bodies,
    Faces,
    Edges,
}

/// What a drag takes for the open tool dialog's active field (`None`: no
/// tool dialog takes it; the drag selects).
fn dialog_kind(app: &CadApp) -> Option<Kind> {
    use crate::selector::Takes;
    Some(match crate::tool_dialog::region_takes(app)? {
        Takes::Bodies(_) | Takes::Objects | Takes::PlaneOrBody => Kind::Bodies,
        Takes::Faces | Takes::FacePoint | Takes::FaceOrEdge | Takes::Profiles => Kind::Faces,
        Takes::Edges | Takes::BlendEdges => Kind::Edges,
        _ => return None,
    })
}

/// Hands what a drag took to the open tool dialog's active field.
fn to_dialog(app: &mut CadApp, s: Selected, change: Change) {
    crate::tool_dialog::take_region(app, s.bodies, s.faces, s.edges, change == Change::Remove);
}

fn kind(app: &CadApp) -> Option<Kind> {
    if let Some(k) = dialog_kind(app) {
        return Some(k);
    }
    let f = app.model_select.filter;
    let want = match app.model_select.priority {
        Priority::Default | Priority::Bodies => Kind::Bodies,
        Priority::Faces => Kind::Faces,
        Priority::Edges => Kind::Edges,
    };
    let ok = |k: Kind| match k {
        Kind::Bodies => f.bodies,
        Kind::Faces => f.faces,
        Kind::Edges => f.edges,
    };
    [want, Kind::Bodies, Kind::Faces, Kind::Edges]
        .into_iter()
        .find(|k| ok(*k))
}

/// Is `p` inside the closed polygon `poly`?
fn in_polygon(p: DVec2, poly: &[DVec2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

/// Twice the signed area of a polygon (positive counter-clockwise in a
/// y-down screen means clockwise on screen).
fn signed_area(poly: &[DVec2]) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum()
}

/// The region a finished window or lasso drag covers, and whether it
/// takes what it encloses (else what it crosses).
fn region(mode: SelectMode, path: &[DVec2]) -> Option<(Vec<DVec2>, bool)> {
    let (first, last) = (*path.first()?, *path.last()?);
    match mode {
        SelectMode::Window => {
            let (lo, hi) = (first.min(last), first.max(last));
            let poly = vec![lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)];
            Some((poly, last.x >= first.x))
        }
        SelectMode::Freeform => {
            if path.len() < 3 {
                return None;
            }
            // Clockwise on screen (y down) encloses.
            Some((path.to_vec(), signed_area(path) > 0.0))
        }
        SelectMode::Paint => None,
    }
}

/// The screen region of a finished window or lasso drag.
struct Region<'a> {
    poly: &'a [DVec2],
    lo: DVec2,
    hi: DVec2,
    /// An axis-aligned rectangle (a window): containment is a box test.
    rect: bool,
}

impl<'a> Region<'a> {
    fn new(poly: &'a [DVec2], rect: bool) -> Self {
        let (mut lo, mut hi) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
        for p in poly {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        Region { poly, lo, hi, rect }
    }

    fn contains(&self, p: DVec2) -> bool {
        p.x >= self.lo.x
            && p.x <= self.hi.x
            && p.y >= self.lo.y
            && p.y <= self.hi.y
            && (self.rect || in_polygon(p, self.poly))
    }

    /// Does the box `lo..hi` miss the region's box?
    fn misses(&self, lo: DVec2, hi: DVec2) -> bool {
        hi.x < self.lo.x || lo.x > self.hi.x || hi.y < self.lo.y || lo.y > self.hi.y
    }

    /// Does the segment `a b` cross the region's outline?
    fn crosses_outline(&self, a: DVec2, b: DVec2) -> bool {
        let n = self.poly.len();
        (0..n).any(|i| segments_meet(a, b, self.poly[i], self.poly[(i + 1) % n]))
    }

    /// Does the segment touch the region (an end inside, or a crossing)?
    fn touches_segment(&self, a: DVec2, b: DVec2) -> bool {
        if self.misses(a.min(b), a.max(b)) {
            return false;
        }
        self.contains(a) || self.contains(b) || self.crosses_outline(a, b)
    }

    /// Does the triangle touch the region, a window inside it included?
    fn touches_triangle(&self, t: [DVec2; 3]) -> bool {
        if self.misses(t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2])) {
            return false;
        }
        t.iter().any(|p| self.contains(*p))
            || (0..3).any(|i| self.crosses_outline(t[i], t[(i + 1) % 3]))
            || self.poly.iter().any(|p| in_triangle(*p, t))
    }
}

/// Do the segments `a b` and `c d` meet (touching counts)?
fn segments_meet(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let cross = |o: DVec2, p: DVec2, q: DVec2| (p - o).perp_dot(q - o);
    let (d1, d2) = (cross(a, b, c), cross(a, b, d));
    let (d3, d4) = (cross(c, d, a), cross(c, d, b));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    let on = |p: DVec2, q: DVec2, r: DVec2, v: f64| {
        v == 0.0
            && r.x >= p.x.min(q.x)
            && r.x <= p.x.max(q.x)
            && r.y >= p.y.min(q.y)
            && r.y <= p.y.max(q.y)
    };
    on(a, b, c, d1) || on(a, b, d, d2) || on(c, d, a, d3) || on(c, d, b, d4)
}

/// Is `p` inside (or on) the triangle?
fn in_triangle(p: DVec2, t: [DVec2; 3]) -> bool {
    let s = |a: DVec2, b: DVec2| (b - a).perp_dot(p - a);
    let (x, y, z) = (s(t[0], t[1]), s(t[1], t[2]), s(t[2], t[0]));
    (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0)
}

/// The bodies, faces or edges a window or lasso takes: bodies are tested in
/// parallel against the screen region (their tessellation is the scene's).
fn in_region(app: &CadApp, k: Kind, poly: &[DVec2], enclose: bool) -> Selected {
    use rayon::prelude::*;
    let doc = &app.session.document;
    let proj = app.camera.projector();
    // A window is a rectangle: four corners, axis-aligned.
    let rect = poly.len() == 4
        && poly[0].y == poly[1].y
        && poly[1].x == poly[2].x
        && poly[2].y == poly[3].y
        && poly[3].x == poly[0].x;
    let region = Region::new(poly, rect);
    let cached = &app.scene.bodies;
    let items: Vec<(BodyId, &std::sync::Arc<cad_brep::Body>)> = doc
        .bodies()
        .iter()
        .filter(|(id, _)| !doc.is_body_hidden(**id))
        .map(|(id, b)| (*id, b))
        .collect();
    let parts: Vec<Selected> = items
        .par_iter()
        .map(|(id, body)| {
            let mut out = Selected::default();
            let Some(c) = cached.get(id).filter(|c| c.current) else {
                return out;
            };
            take_from_body(&proj, &region, enclose, k, *id, body, c, &mut out);
            out
        })
        .collect();
    let mut out = Selected::default();
    for p in parts {
        out.bodies.extend(p.bodies);
        out.faces.extend(p.faces);
        out.edges.extend(p.edges);
    }
    out
}

/// What of one body the region takes.
#[allow(clippy::too_many_arguments)]
fn take_from_body(
    proj: &crate::camera::Projector,
    region: &Region,
    enclose: bool,
    k: Kind,
    id: BodyId,
    body: &cad_brep::Body,
    c: &crate::scene::CachedBody,
    out: &mut Selected,
) {
    let screen = |p: DVec3| proj.project(p).map(|(px, _)| px);
    // Enclosed: every point inside. Crossed: some part touches.
    let polyline_taken = |pts: &[DVec3]| -> bool {
        if enclose {
            !pts.is_empty()
                && pts
                    .iter()
                    .all(|p| screen(*p).is_some_and(|q| region.contains(q)))
        } else {
            let px: Vec<Option<DVec2>> = pts.iter().map(|p| screen(*p)).collect();
            px.iter().flatten().any(|q| region.contains(*q))
                || px.windows(2).any(
                    |w| matches!((w[0], w[1]), (Some(a), Some(b)) if region.touches_segment(a, b)),
                )
        }
    };
    // A set of triangles (index ranges of the scene's mesh).
    let triangles_taken = |ranges: &[std::ops::Range<u32>]| -> bool {
        let at = |i: u32| c.positions[i as usize];
        if enclose {
            ranges.iter().all(|r| {
                c.indices[r.start as usize..r.end as usize]
                    .iter()
                    .all(|&i| screen(at(i)).is_some_and(|q| region.contains(q)))
            }) && ranges.iter().any(|r| !r.is_empty())
        } else {
            ranges.iter().any(|r| {
                c.indices[r.start as usize..r.end as usize]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .any(
                        |t| match (screen(at(t[0])), screen(at(t[1])), screen(at(t[2]))) {
                            (Some(a), Some(b), Some(d)) => region.touches_triangle([a, b, d]),
                            _ => false,
                        },
                    )
            })
        }
    };
    match k {
        Kind::Bodies => {
            if body.is_mesh() {
                // A mesh body is taken by its box (a big mesh is not
                // walked): the corners enclosed, or a corner / edge of the
                // box in the region.
                let corners = c.bbox.corners();
                let px: Vec<Option<DVec2>> = corners.iter().map(|p| screen(*p)).collect();
                let hit = if enclose {
                    px.iter().all(|q| q.is_some_and(|q| region.contains(q)))
                } else {
                    px.iter().flatten().any(|q| region.contains(*q))
                        || [
                            (0, 1),
                            (1, 3),
                            (3, 2),
                            (2, 0),
                            (4, 5),
                            (5, 7),
                            (7, 6),
                            (6, 4),
                            (0, 4),
                            (1, 5),
                            (2, 6),
                            (3, 7),
                        ]
                        .iter()
                        .any(|&(a, b)| {
                            matches!((px[a], px[b]), (Some(a), Some(b)) if region.touches_segment(a, b))
                        })
                };
                if hit {
                    out.bodies.push(id);
                }
                return;
            }
            let ranges: Vec<_> = c.faces.iter().map(|(_, r)| r.clone()).collect();
            let taken = if enclose {
                // Enclosed bodies: all faces, and the edges of faces
                // (silhouettes of curved faces lie on the mesh).
                triangles_taken(&ranges)
            } else {
                triangles_taken(&ranges) || c.edges.iter().any(|(_, pts)| polyline_taken(pts))
            };
            if taken {
                out.bodies.push(id);
            }
        }
        Kind::Faces => {
            if body.is_mesh() {
                return;
            }
            for (fid, range) in &c.faces {
                if triangles_taken(std::slice::from_ref(range))
                    && let Some(face) = body.faces.get(*fid)
                {
                    out.faces.push(FaceRef {
                        body: id,
                        name: face.name,
                    });
                }
            }
        }
        Kind::Edges => {
            if body.is_mesh() {
                return;
            }
            for (eid, pts) in &c.edges {
                let Some(edge) = body.edges.get(*eid) else {
                    continue;
                };
                if !edge.degenerate && polyline_taken(pts) {
                    out.edges.push(EdgeRef {
                        body: id,
                        name: edge.name,
                    });
                }
            }
        }
    }
}

#[derive(Default)]
struct Selected {
    bodies: Vec<BodyId>,
    faces: Vec<FaceRef>,
    edges: Vec<EdgeRef>,
}

impl Selected {
    fn add_hit(&mut self, app: &CadApp, k: Kind, h: &Hit) {
        let doc = &app.session.document;
        let Some(body) = doc.body(h.body) else {
            return;
        };
        match k {
            Kind::Bodies => {
                if !self.bodies.contains(&h.body) {
                    self.bodies.push(h.body);
                }
            }
            Kind::Faces => {
                if let Some(f) = h.face.and_then(|f| body.faces.get(f)) {
                    let r = FaceRef {
                        body: h.body,
                        name: f.name,
                    };
                    if !self.faces.contains(&r) {
                        self.faces.push(r);
                    }
                }
            }
            Kind::Edges => {
                if let Some(e) = h.edge.and_then(|e| body.edges.get(e)) {
                    let r = EdgeRef {
                        body: h.body,
                        name: e.name,
                    };
                    if !self.edges.contains(&r) {
                        self.edges.push(r);
                    }
                }
            }
        }
    }
}

/// Drives a selection drag (Window, Freeform, Paint) on the canvas from the
/// left button's `gesture` ([`gesture`]): Shift adds what it takes, Ctrl
/// removes it, neither replaces the selection. `px` maps a pointer position
/// to pixels. Returns whether a drag is going on or just ended.
pub fn drag(
    app: &mut CadApp,
    gesture: Gesture,
    response: &egui::Response,
    px: impl Fn(egui::Pos2) -> DVec2,
) -> bool {
    let Gesture::Drag {
        from,
        ended,
        shift,
        ctrl,
    } = gesture
    else {
        return false;
    };
    let change = Change::of(shift, ctrl);
    let paint = app.model_select.mode == SelectMode::Paint;
    let at = response
        .ctx
        .input(|i| i.pointer.latest_pos())
        .unwrap_or(from);
    let p = px(at);
    match &mut app.model_select.drag {
        Some(path) => {
            if path.last().is_none_or(|l| l.distance(p) > 2.0) {
                path.push(p);
            }
        }
        None => {
            let start = px(from);
            app.model_select.drag = Some(vec![start, p]);
            if paint {
                // A new paint starts a new selection (Shift adds, Ctrl
                // takes away), from where the button went down; in a
                // dialog's field it adds.
                if change == Change::Replace && dialog_kind(app).is_none() {
                    app.session.selection.clear();
                }
                paint_at(app, start, change);
            }
        }
    }
    if paint {
        paint_at(app, p, change);
    }
    if ended && let Some(path) = app.model_select.drag.take() {
        finish(app, &path, change);
    }
    true
}

fn paint_at(app: &mut CadApp, p: DVec2, change: Change) {
    let Some(k) = kind(app) else {
        return;
    };
    let doc = &app.session.document;
    let hidden = |b: BodyId| doc.is_body_hidden(b);
    let Some(h) = crate::pick::pick(&app.scene, &app.camera, p, &hidden, 6.0) else {
        return;
    };
    let mut s = Selected::default();
    s.add_hit(app, k, &h);
    // Each stroke adds (or with Ctrl takes away); a plain paint cleared
    // the selection when it began.
    let stroke = if change == Change::Remove {
        Change::Remove
    } else {
        Change::Add
    };
    if dialog_kind(app).is_some() {
        to_dialog(app, s, stroke);
        return;
    }
    apply(app, s, stroke);
}

/// "1 body", "3 faces".
fn count(n: usize, k: Kind) -> String {
    let (one, many) = match k {
        Kind::Bodies => ("body", "bodies"),
        Kind::Faces => ("face", "faces"),
        Kind::Edges => ("edge", "edges"),
    };
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Applies a finished drag with `change` and says in the status bar what
/// it took and what is selected now.
pub fn finish(app: &mut CadApp, path: &[DVec2], change: Change) {
    let Some(k) = kind(app) else {
        app.status = "Selection Filters: every kind is off".into();
        return;
    };
    let mode = app.model_select.mode;
    let name = match mode {
        SelectMode::Window => "Window",
        SelectMode::Freeform => "Freeform",
        SelectMode::Paint => "Paint",
    };
    let head = if mode == SelectMode::Paint {
        // Painted along the way.
        format!("{name} selection")
    } else {
        let Some((poly, enclose)) = region(mode, path) else {
            return;
        };
        let s = in_region(app, k, &poly, enclose);
        let n = s.bodies.len() + s.faces.len() + s.edges.len();
        if dialog_kind(app).is_some() {
            to_dialog(app, s, change);
            return;
        }
        apply(app, s, change);
        let verb = match change {
            Change::Replace => "",
            Change::Add => " added",
            Change::Remove => " removed",
        };
        format!("{name} selection: {}{verb}", count(n, k))
    };
    let summary = app.session.selection.summary();
    app.status = if summary.is_empty() {
        format!("{head}; nothing selected")
    } else {
        format!("{head}; selected: {summary}")
    };
}

fn apply(app: &mut CadApp, s: Selected, change: Change) {
    let sel = &mut app.session.selection;
    match change {
        Change::Remove => {
            sel.bodies.retain(|b| !s.bodies.contains(b));
            sel.faces.retain(|f| !s.faces.contains(f));
            sel.edges.retain(|e| !s.edges.contains(e));
            return;
        }
        Change::Replace => sel.clear(),
        Change::Add => {}
    }
    for b in s.bodies {
        if !sel.bodies.contains(&b) {
            sel.bodies.push(b);
        }
    }
    for f in s.faces {
        if !sel.faces.contains(&f) {
            sel.faces.push(f);
        }
    }
    for e in s.edges {
        if !sel.edges.contains(&e) {
            sel.edges.push(e);
        }
    }
}

/// A click under the priority and filters: what of the hit is selected.
pub fn filter_hit(app: &CadApp, hit: Option<Hit>) -> Option<Hit> {
    let mut h = hit?;
    let f = app.model_select.filter;
    match app.model_select.priority {
        Priority::Default => {}
        Priority::Bodies => {
            h.face = None;
            h.edge = None;
        }
        Priority::Faces => h.edge = None,
        Priority::Edges => {
            h.face = None;
            h.edge?;
        }
    }
    if !f.faces {
        h.face = None;
    }
    if !f.edges {
        h.edge = None;
    }
    if !f.bodies && h.face.is_none() && h.edge.is_none() {
        return None;
    }
    Some(h)
}

/// Draws the drag in progress.
pub fn draw(app: &CadApp, painter: &egui::Painter, rect: egui::Rect, ppp: f32) {
    let Some(path) = &app.model_select.drag else {
        return;
    };
    let to_pos =
        |p: DVec2| egui::pos2(rect.min.x + p.x as f32 / ppp, rect.min.y + p.y as f32 / ppp);
    let col = egui::Color32::from_rgb(90, 160, 255);
    let fill = egui::Color32::from_rgba_unmultiplied(90, 160, 255, 30);
    match app.model_select.mode {
        SelectMode::Window => {
            if let (Some(a), Some(b)) = (path.first(), path.last()) {
                let r = egui::Rect::from_two_pos(to_pos(*a), to_pos(*b));
                // Dashed when crossing (right to left).
                painter.rect_filled(r, 0.0, fill);
                painter.rect_stroke(
                    r,
                    0.0,
                    egui::Stroke::new(1.0, col),
                    egui::StrokeKind::Inside,
                );
            }
        }
        SelectMode::Freeform | SelectMode::Paint => {
            let pts: Vec<egui::Pos2> = path.iter().map(|p| to_pos(*p)).collect();
            painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, col)));
        }
    }
}

/// The Selection Priority and Selection Filters windows.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    if app.model_select.show_priority {
        let mut open = true;
        let corner = crate::dock::place(
            app,
            ctx,
            crate::dock::Slot::SelectionPriority,
            "selection_priority",
        );
        egui::Window::new("Selection Priority")
            .id(egui::Id::new("selection_priority"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(corner)
            .show(ctx, |ui| {
                for p in Priority::ALL {
                    let r = ui.radio_value(&mut app.model_select.priority, p, p.label());
                    crate::ui::mark(ui, ("selection_priority", p.label()), r.rect);
                }
            });
        app.model_select.show_priority = open;
    }
    if app.model_select.show_filters {
        let mut open = true;
        let corner = crate::dock::place(
            app,
            ctx,
            crate::dock::Slot::SelectionFilters,
            "selection_filters",
        );
        egui::Window::new("Selection Filters")
            .id(egui::Id::new("selection_filters"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(corner)
            .show(ctx, |ui| {
                let f = &mut app.model_select.filter;
                for (on, label) in [
                    (&mut f.bodies, "Bodies"),
                    (&mut f.faces, "Faces"),
                    (&mut f.edges, "Edges"),
                ] {
                    let r = ui.checkbox(on, label);
                    crate::ui::mark(ui, ("selection_filters", label), r.rect);
                }
                if ui.button("Select All Kinds").clicked() {
                    *f = Filter::default();
                }
            });
        app.model_select.show_filters = open;
    }
}

#[cfg(test)]
mod tests;
