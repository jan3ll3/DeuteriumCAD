//! The preview on the sketch plane, the issue markers and the manipulator
//! (the Move/Copy triad to move and turn, corner squares to scale).

use super::{Drag, Grip, InsertDrawing, Ready, target_frame};
use crate::app::CadApp;
use crate::camera::Pose;
use crate::sketch_mode::gizmo::{Gizmo, Handle, Look, Parts};
use cad_io::drawing::Affine2;
use cad_io::drawing::heal::IssueKind;
use cad_math::{DMat4, DVec2, DVec4, Frame, Point2, Vec2};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// The preview's curves.
pub const PREVIEW: Color32 = Color32::from_rgb(70, 220, 205);
/// Open ends.
pub const OPEN_END: Color32 = Color32::from_rgb(240, 70, 60);
/// Gaps.
pub const GAP: Color32 = Color32::from_rgb(255, 150, 40);
/// Crossings.
pub const CROSSING: Color32 = Color32::from_rgb(230, 70, 230);
/// Branch points.
pub const BRANCH: Color32 = Color32::from_rgb(240, 220, 70);
/// Half the side of a corner square, in points.
const CORNER: f32 = 4.5;
/// How far from a grip the pointer may be and still take it, in points.
const PICK: f32 = 7.0;
/// Snap radius of reference points, in points.
const SNAP: f32 = 10.0;
/// Gaps get their size written next to them up to this many.
const GAP_LABELS: usize = 60;

/// The colour of an issue's marker.
pub fn issue_color(kind: &IssueKind) -> Color32 {
    match kind {
        IssueKind::OpenEnd => OPEN_END,
        IssueKind::Gap { .. } => GAP,
        IssueKind::Crossing => CROSSING,
        IssueKind::Branch { .. } => BRANCH,
    }
}

/// Plane coordinates (after a 2D affine map) to the screen, with the
/// camera's matrix built once per frame rather than per point.
pub struct Projector {
    m: DMat4,
    viewport: DVec2,
    origin: Pos2,
    ppp: f32,
}

impl Projector {
    /// Projects the points `pre(q)` of the plane `frame`.
    pub fn new(app: &CadApp, frame: &Frame, pre: &Affine2, rect: Rect, ppp: f32) -> Self {
        let f = DMat4::from_cols(
            frame.x.extend(0.0),
            frame.y.extend(0.0),
            frame.z.extend(0.0),
            frame.origin.extend(1.0),
        );
        let [a, b, c, d, e, g] = pre.m;
        let p = DMat4::from_cols(
            DVec4::new(a, b, 0.0, 0.0),
            DVec4::new(c, d, 0.0, 0.0),
            DVec4::new(0.0, 0.0, 1.0, 0.0),
            DVec4::new(e, g, 0.0, 1.0),
        );
        Projector {
            m: app.camera.view_proj() * f * p,
            viewport: app.camera.viewport,
            origin: rect.min,
            ppp,
        }
    }

    /// The screen position of `q`.
    pub fn at(&self, q: Point2) -> Option<Pos2> {
        let c = self.m * DVec4::new(q.x, q.y, 0.0, 1.0);
        if c.w <= 1e-9 {
            return None;
        }
        let x = (c.x / c.w * 0.5 + 0.5) * self.viewport.x;
        let y = (1.0 - (c.y / c.w * 0.5 + 0.5)) * self.viewport.y;
        let p = pos2(
            self.origin.x + x as f32 / self.ppp,
            self.origin.y + y as f32 / self.ppp,
        );
        p.is_finite().then_some(p)
    }
}

/// Sketch length of one screen point at the anchor.
fn units_per_point(app: &CadApp, frame: &Frame, at: Vec2, ppp: f32) -> f64 {
    app.camera.pixel_size_at(frame.uv_to_world(at)) * ppp as f64
}

/// The manipulator laid out for this frame.
struct Layout {
    gizmo: Option<Gizmo>,
    corners: [Option<Pos2>; 4],
}

impl Layout {
    fn new(app: &CadApp, r: &Ready, frame: &Frame, rect: Rect, ppp: f32) -> Self {
        let upp = units_per_point(app, frame, r.opts.at, ppp);
        let sketch = Projector::new(app, frame, &Affine2::IDENTITY, rect, ppp);
        let gizmo = Gizmo::new(r.opts.at, upp, Parts::ALL, &|uv| sketch.at(uv));
        let local = Projector::new(app, frame, &r.cache.e, rect, ppp);
        let corners = match r.cache.local_bounds {
            Some((lo, hi)) => box_corners(lo, hi).map(|q| local.at(q)),
            None => [None; 4],
        };
        Layout { gizmo, corners }
    }

    /// The grip under `p`: the triad first, then the corners.
    fn hit(&self, p: Pos2) -> Option<Grip> {
        if let Some(h) = self.gizmo.as_ref().and_then(|g| g.hit(p)) {
            return Some(Grip::Gizmo(h));
        }
        self.corners
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.map(|c| (i, c.distance(p))))
            .filter(|(_, d)| *d <= CORNER + PICK * 0.5)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| Grip::Corner(i))
    }
}

/// The corners of a box, counter-clockwise from the lower left.
pub fn box_corners(lo: Point2, hi: Point2) -> [Point2; 4] {
    [lo, Point2::new(hi.x, lo.y), hi, Point2::new(lo.x, hi.y)]
}

/// Re-flattens the healed curves when the zoom asks for a finer or allows
/// a coarser tolerance, or when healing changed them.
fn flatten(app: &mut CadApp, frame: &Frame, ppp: f32) {
    let upp = {
        let Some(r) = app.insert.as_ref().and_then(InsertDrawing::ready) else {
            return;
        };
        units_per_point(app, frame, r.opts.at, ppp)
    };
    let Some(r) = app.insert.as_mut().and_then(InsertDrawing::ready_mut) else {
        return;
    };
    let c = &mut r.cache;
    let diag = c.local_bounds.map_or(1.0, |(lo, hi)| lo.distance(hi));
    let tol = (upp * 0.35).max(diag * 5e-5).max(1e-9);
    let stale = c.flat_generation != c.generation
        || c.flat.len() != c.healed.curves.len()
        || c.flat_tol.is_nan()
        || c.flat_tol <= 0.0
        || tol < c.flat_tol / 2.5
        || tol > c.flat_tol * 2.5;
    if !stale {
        return;
    }
    c.flat = c
        .healed
        .curves
        .iter()
        .map(|k| k.seg.flatten(tol, 512))
        .collect();
    c.flat_tol = tol;
    c.flat_generation = c.generation;
}

/// Draws the preview, the markers and the manipulator.
pub fn draw(app: &mut CadApp, painter: &Painter, rect: Rect, ppp: f32) {
    let Some(st) = &app.insert else {
        return;
    };
    let Some(frame) = target_frame(app, &st.target) else {
        return;
    };
    if st.ready().is_none() {
        return;
    }
    flatten(app, &frame, ppp);
    let Some(st) = &app.insert else {
        return;
    };
    let Some(r) = st.ready() else {
        return;
    };
    if r.cache.error.is_some() {
        return;
    }
    let local = Projector::new(app, &frame, &r.cache.e, rect, ppp);
    let stroke = Stroke::new(1.5, PREVIEW);
    for poly in &r.cache.flat {
        let pts: Vec<Pos2> = poly.iter().filter_map(|q| local.at(*q)).collect();
        if pts.len() >= 2 {
            painter.add(Shape::line(pts, stroke));
        }
    }
    for p in &r.cache.healed.points {
        if let Some(s) = local.at(*p) {
            painter.circle_filled(s, 2.0, PREVIEW);
        }
    }
    // The box and the manipulator.
    let layout = Layout::new(app, r, &frame, rect, ppp);
    let corners: Vec<Pos2> = layout.corners.iter().flatten().copied().collect();
    if corners.len() == 4 {
        let mut ring = corners.clone();
        ring.push(corners[0]);
        painter.extend(Shape::dashed_line(
            &ring,
            Stroke::new(1.0, PREVIEW.gamma_multiply(0.6)),
            5.0,
            4.0,
        ));
    }
    draw_issues(painter, r, st.selected_issue, &local, painter.ctx());
    draw_reference(painter, app, r, st, &frame, rect, ppp);
    if let Some(g) = &layout.gizmo {
        let hot = st.drag.as_ref().map(|d| d.grip).or(st.hot);
        let look = Look {
            hot: match hot {
                Some(Grip::Gizmo(h)) => Some(h),
                _ => None,
            },
            faded: st.reference.armed,
            sweep: st.drag.as_ref().and_then(|d| match d.grip {
                Grip::Gizmo(Handle::Ring) => Some((
                    (d.from - d.opts.at).to_angle(),
                    (d.from - d.opts.at).to_angle() + (r.opts.rotate - d.opts.rotate).to_radians(),
                )),
                _ => None,
            }),
        };
        let sketch = Projector::new(app, &frame, &Affine2::IDENTITY, rect, ppp);
        g.paint(painter, &look, &|uv| sketch.at(uv));
    }
    for (i, c) in layout.corners.iter().enumerate() {
        let Some(c) = c else { continue };
        let hot =
            matches!(st.drag.as_ref().map(|d| d.grip).or(st.hot), Some(Grip::Corner(k)) if k == i);
        let fill = if hot {
            Color32::WHITE
        } else {
            Color32::from_rgb(220, 226, 236)
        };
        painter.rect(
            Rect::from_center_size(*c, vec2(CORNER * 2.0, CORNER * 2.0)),
            1.0,
            fill,
            Stroke::new(1.5, crate::sketch_mode::gizmo::RING_INK),
            egui::StrokeKind::Middle,
        );
    }
}

fn draw_issues(
    painter: &Painter,
    r: &Ready,
    selected: Option<usize>,
    local: &Projector,
    ctx: &egui::Context,
) {
    let gaps = r
        .cache
        .healed
        .issues
        .iter()
        .filter(|i| matches!(i.kind, IssueKind::Gap { .. }))
        .count();
    for issue in &r.cache.healed.issues {
        let Some(p) = local.at(issue.at) else {
            continue;
        };
        let c = issue_color(&issue.kind);
        match issue.kind {
            IssueKind::OpenEnd => {
                painter.circle_stroke(p, 5.0, Stroke::new(2.0, c));
            }
            IssueKind::Gap { size } => {
                // A bracket either side of the gap and its size.
                let st = Stroke::new(2.0, c);
                for s in [-1.0f32, 1.0] {
                    let x = p.x + s * 7.0;
                    painter.line_segment([pos2(x, p.y - 6.0), pos2(x, p.y + 6.0)], st);
                    painter.line_segment([pos2(x, p.y - 6.0), pos2(x - s * 3.0, p.y - 6.0)], st);
                    painter.line_segment([pos2(x, p.y + 6.0), pos2(x - s * 3.0, p.y + 6.0)], st);
                }
                if gaps <= GAP_LABELS {
                    painter.text(
                        p + vec2(10.0, -9.0),
                        egui::Align2::LEFT_BOTTOM,
                        fmt_len(size),
                        egui::FontId::proportional(11.0),
                        c,
                    );
                }
            }
            IssueKind::Crossing => {
                let st = Stroke::new(2.0, c);
                painter.line_segment([p + vec2(-5.0, -5.0), p + vec2(5.0, 5.0)], st);
                painter.line_segment([p + vec2(-5.0, 5.0), p + vec2(5.0, -5.0)], st);
            }
            IssueKind::Branch { .. } => {
                let d = 4.5;
                painter.add(Shape::closed_line(
                    vec![
                        p + vec2(0.0, -d),
                        p + vec2(d, 0.0),
                        p + vec2(0.0, d),
                        p + vec2(-d, 0.0),
                    ],
                    Stroke::new(1.5, c),
                ));
            }
        }
    }
    // The issue picked in the list pulses.
    if let Some(issue) = selected.and_then(|i| r.cache.healed.issues.get(i))
        && let Some(p) = local.at(issue.at)
    {
        let t = ctx.input(|i| i.time) as f32;
        let rad = 11.0 + 3.0 * (t * 6.0).sin();
        painter.circle_stroke(
            p,
            rad + 1.5,
            Stroke::new(3.0, Color32::from_black_alpha(140)),
        );
        painter.circle_stroke(p, rad, Stroke::new(2.0, Color32::WHITE));
        ctx.request_repaint();
    }
}

fn draw_reference(
    painter: &Painter,
    app: &CadApp,
    r: &Ready,
    st: &InsertDrawing,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    if st.reference.points.is_empty() {
        return;
    }
    let placed = Projector::new(app, frame, &r.cache.m, rect, ppp);
    let pts: Vec<Pos2> = st
        .reference
        .points
        .iter()
        .filter_map(|p| placed.at(*p))
        .collect();
    let ink = Color32::from_rgb(255, 230, 120);
    if let [a, b] = pts[..] {
        painter.line_segment([a, b], Stroke::new(1.5, ink));
        if let Some(d) = reference_distance(r, &st.reference.points) {
            painter.text(
                a.lerp(b, 0.5) + vec2(0.0, -6.0),
                egui::Align2::CENTER_BOTTOM,
                fmt_len(d),
                egui::FontId::proportional(12.0),
                ink,
            );
        }
    }
    for p in pts {
        painter.circle_stroke(p, 5.0, Stroke::new(2.0, ink));
        painter.circle_filled(p, 2.0, ink);
    }
}

/// The placed distance between the two reference points (mm).
pub fn reference_distance(r: &Ready, points: &[Point2]) -> Option<f64> {
    match points {
        [a, b] => Some(r.cache.m.apply(*a).distance(r.cache.m.apply(*b))),
        _ => None,
    }
}

/// A length for the screen: enough digits for small gaps.
pub fn fmt_len(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.1} mm")
    } else if v.abs() >= 1.0 {
        format!("{v:.3} mm")
    } else {
        format!("{v:.4} mm")
    }
}

/// The viewport's clicks and drags while the dialog is open: drag the
/// triad to move or turn, a corner to scale (Shift: stretch one axis),
/// click points for Scale by reference.
pub fn interact(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    rect: Rect,
    ppp: f32,
) {
    let Some(st) = &app.insert else {
        return;
    };
    let Some(frame) = target_frame(app, &st.target) else {
        return;
    };
    let Some(r) = st.ready() else {
        return;
    };
    let layout = Layout::new(app, r, &frame, rect, ppp);
    let to_px = |p: Pos2| {
        DVec2::new(
            ((p.x - rect.min.x) * ppp) as f64,
            ((p.y - rect.min.y) * ppp) as f64,
        )
    };
    let hover = response.hover_pos();
    let shift = ctx.input(|i| i.modifiers.shift);
    let uv = |app: &CadApp, p: Pos2| crate::sketch_mode::uv_at(app, &frame, to_px(p));
    let armed = st.reference.armed;
    // Snap candidates for the reference: the healed nodes on the screen.
    let snap = if armed {
        hover.and_then(|h| snap_node(app, r, &frame, rect, ppp, h))
    } else {
        None
    };
    let press = ctx.input(|i| i.pointer.press_origin());
    let start = (response.drag_started_by(egui::PointerButton::Primary) && !armed)
        .then(|| press.or(hover))
        .flatten()
        .and_then(|p| layout.hit(p).map(|g| (g, p)));
    let hover_uv = hover.and_then(|p| uv(app, p));
    let start_uv = start.and_then(|(g, p)| uv(app, p).map(|u| (g, u)));
    let dragging = response.dragged_by(egui::PointerButton::Primary);
    let released = response.drag_stopped() || !ctx.input(|i| i.pointer.primary_down());
    let clicked = response.clicked();
    let click_uv = clicked.then_some(hover_uv).flatten();
    let Some(st) = &mut app.insert else {
        return;
    };
    if st.drag.is_none() {
        st.hot = if armed {
            None
        } else {
            hover.and_then(|p| layout.hit(p))
        };
    }
    if let Some((grip, from)) = start_uv
        && let Some(r) = st.ready_mut()
    {
        let opts = r.opts.clone();
        r.freeze_fit();
        let base = r.opts.clone();
        st.drag = Some(Drag {
            grip,
            from,
            opts,
            base,
        });
        st.hot = Some(grip);
    }
    if let Some(d) = st.drag.clone() {
        if dragging && let Some(to) = hover_uv {
            if let Some(r) = st.ready_mut() {
                apply_drag(r, &d, to, shift);
                r.refresh(true);
            }
            ctx.request_repaint();
        }
        if released {
            st.drag = None;
            if let Some(r) = st.ready_mut() {
                r.refresh(false);
            }
        }
        return;
    }
    if armed && let Some(uv) = click_uv {
        let file = match snap {
            Some(q) => q,
            None => {
                let Some(r) = st.ready() else { return };
                let Some(inv) = r.cache.m.inverse() else {
                    return;
                };
                inv.apply(uv)
            }
        };
        let rf = &mut st.reference;
        if rf.points.len() >= 2 {
            rf.points.clear();
        }
        rf.points.push(file);
        if rf.points.len() == 2 {
            rf.armed = false;
            if let Some(r) = st.ready()
                && let Some(d) = reference_distance(r, &st.reference.points)
            {
                st.reference.distance = d;
            }
        }
    }
}

/// The healed node nearest to the pointer within the snap radius, as a
/// drawing point.
fn snap_node(
    app: &CadApp,
    r: &Ready,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    pointer: Pos2,
) -> Option<Point2> {
    let local = Projector::new(app, frame, &r.cache.e, rect, ppp);
    let best = r
        .cache
        .healed
        .nodes
        .iter()
        .filter_map(|q| local.at(*q).map(|s| (q, s.distance(pointer))))
        .filter(|(_, d)| *d <= SNAP)
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    // Back to drawing units: q = L(file).
    r.cache.l.inverse().map(|inv| inv.apply(*best.0))
}

/// The options a drag gives, from those at its start.
pub fn apply_drag(r: &mut Ready, d: &Drag, to: Vec2, shift: bool) {
    // From the values at the start, a fit turned into its scale.
    let b = &d.base;
    let mut o = b.clone();
    let delta = to - d.from;
    match d.grip {
        Grip::Gizmo(Handle::ArrowX) => o.at.x = b.at.x + delta.x,
        Grip::Gizmo(Handle::ArrowY) => o.at.y = b.at.y + delta.y,
        Grip::Gizmo(Handle::Center) => o.at = b.at + delta,
        Grip::Gizmo(Handle::Ring) => {
            let a0 = (d.from - b.at).to_angle();
            let a1 = (to - b.at).to_angle();
            let turn = ((a1 - a0).to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
            // Whole degrees; Shift: 15° steps.
            let step = if shift { 15.0 } else { 1.0 };
            let a = ((b.rotate + turn) / step).round() * step;
            o.rotate = (a + 180.0).rem_euclid(360.0) - 180.0;
        }
        Grip::Corner(_) => {
            // In the frame of the box, where the anchor is the origin.
            let Some(inv) = b.outer().inverse() else {
                return;
            };
            let (q0, q) = (inv.apply(d.from), inv.apply(to));
            if shift {
                // Stretch the axis the pointer moved along most.
                let k = [q.x / q0.x, q.y / q0.y];
                let score = |x: f64| {
                    if x.is_finite() && x > 0.0 {
                        x.ln().abs()
                    } else {
                        -1.0
                    }
                };
                let axis = if score(k[0]) >= score(k[1]) { 0 } else { 1 };
                if score(k[axis]) >= 0.0 {
                    o.stretch[axis] = b.stretch[axis] * k[axis].max(1e-3);
                }
            } else if q0.length() > 1e-12 {
                o.scale = b.scale * (q.length() / q0.length()).max(1e-6);
            }
        }
    }
    r.opts = o;
}

/// Frames the placed drawing once (and turns the camera to the plane when
/// `look` is set).
pub fn frame_preview(app: &mut CadApp, look: bool) {
    let Some(st) = &app.insert else {
        return;
    };
    let Some(frame) = target_frame(app, &st.target) else {
        return;
    };
    let Some((lo, hi)) = st.ready().and_then(|r| r.cache.bounds) else {
        return;
    };
    let mut min = cad_math::DVec3::splat(f64::INFINITY);
    let mut max = cad_math::DVec3::splat(f64::NEG_INFINITY);
    for c in box_corners(lo, hi) {
        let w = frame.uv_to_world(c);
        min = min.min(w);
        max = max.max(w);
    }
    if look {
        app.camera.look_at_plane(frame.origin, frame.x, frame.z);
    }
    app.camera.fit(min, max);
    if let Some(st) = &mut app.insert {
        st.framed = true;
    }
}

/// Zooms to issue `index` and highlights it.
pub fn zoom_to_issue(app: &mut CadApp, index: usize) {
    let Some(st) = &app.insert else {
        return;
    };
    let Some(frame) = target_frame(app, &st.target) else {
        return;
    };
    let Some(r) = st.ready() else {
        return;
    };
    let Some(issue) = r.cache.healed.issues.get(index) else {
        return;
    };
    let uv = r.cache.e.apply(issue.at);
    let diag = r.cache.bounds.map_or(10.0, |(lo, hi)| lo.distance(hi));
    let reach = match issue.kind {
        IssueKind::Gap { size } => size * 6.0,
        _ => 0.0,
    }
    .max(diag * 0.02)
    .max(0.05);
    let mut min = cad_math::DVec3::splat(f64::INFINITY);
    let mut max = cad_math::DVec3::splat(f64::NEG_INFINITY);
    for c in box_corners(uv - Vec2::splat(reach), uv + Vec2::splat(reach)) {
        let w = frame.uv_to_world(c);
        min = min.min(w);
        max = max.max(w);
    }
    if let Some((target, distance)) = app.camera.framing(min, max) {
        let pose = Pose {
            target,
            distance,
            ..app.camera.goal()
        };
        app.camera.animate_to(pose);
    }
    if let Some(st) = &mut app.insert {
        st.selected_issue = Some(index);
    }
}
