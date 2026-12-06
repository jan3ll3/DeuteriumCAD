//! The manipulator of Move/Copy: the triad laid into the sketch plane.
//!
//! * Two arrows translate along the sketch X axis (red) and Y axis (green).
//! * A ring (blue) turns about the manipulator's origin, the axis normal to
//!   the sketch.
//! * The square in the middle moves freely in the plane.
//!
//! The parts are laid out in the sketch plane around the origin and
//! projected through the camera like the sketch, so they lie in the plane
//! when the view is turned. Their sizes are fixed in screen points, egui's
//! DPI-independent unit (`pixels_per_point` physical pixels each): the
//! sketch length of every part comes from the size of a point at the origin
//! in the frame it is drawn, so the manipulator keeps its size on screen
//! while the view zooms. Hit tests run on the projected shapes, in screen
//! points, so they follow what is drawn. [`Gizmo`] is pure geometry; the
//! Move/Copy tool (`modify::move_copy`) decides which parts are shown and
//! what dragging them does.

use cad_math::Vec2;
use egui::epaint::Mesh;
use egui::{Color32, Painter, Pos2, Shape, Stroke};
use std::f64::consts::TAU;

/// Length of an arrow from the origin to its tip, in points.
pub const ARROW: f32 = 84.0;
/// Where an arrow's shaft starts, clear of the square, in points.
pub const SHAFT_START: f32 = 13.0;
/// Length of an arrow head, in points.
const HEAD: f32 = 16.0;
/// Half the width of an arrow head, in points.
const HEAD_HALF: f32 = 6.5;
/// Radius of the ring, in points.
pub const RING: f32 = 58.0;
/// Half the side of the square in the middle, in points.
pub const SQUARE: f32 = 7.0;
/// How far from a part the pointer may be and still grab it, in points.
pub const PICK: f32 = 7.0;
/// Segments of the ring.
const RING_SEGMENTS: usize = 96;

/// The arrow along the sketch X axis.
pub const X_INK: Color32 = Color32::from_rgb(230, 72, 62);
/// The arrow along the sketch Y axis.
pub const Y_INK: Color32 = Color32::from_rgb(74, 196, 92);
/// The ring.
pub const RING_INK: Color32 = Color32::from_rgb(70, 132, 246);
/// The square in the middle.
pub const CENTER_INK: Color32 = Color32::from_rgb(236, 238, 242);
/// A dark rim under every part, so the manipulator stands out on any
/// background.
pub(super) const HALO: Color32 = Color32::from_black_alpha(130);

/// A part of the manipulator that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handle {
    /// The arrow along the sketch X axis.
    ArrowX,
    /// The arrow along the sketch Y axis.
    ArrowY,
    /// The ring: turns about the origin.
    Ring,
    /// The square in the middle: moves freely in the plane.
    Center,
}

impl Handle {
    /// The direction an arrow points in (sketch coordinates).
    pub fn axis(self) -> Option<Vec2> {
        match self {
            Handle::ArrowX => Some(Vec2::X),
            Handle::ArrowY => Some(Vec2::Y),
            Handle::Ring | Handle::Center => None,
        }
    }
}

/// Which parts are shown (and can be grabbed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// The two arrows.
    pub arrows: bool,
    /// The ring.
    pub ring: bool,
    /// The square in the middle.
    pub center: bool,
}

impl Parts {
    /// Every part (Free Move).
    pub const ALL: Parts = Parts {
        arrows: true,
        ring: true,
        center: true,
    };

    /// Is the handle one of the parts?
    pub fn shows(self, h: Handle) -> bool {
        match h {
            Handle::ArrowX | Handle::ArrowY => self.arrows,
            Handle::Ring => self.ring,
            Handle::Center => self.center,
        }
    }
}

/// How the manipulator is drawn this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// The part under the pointer or being dragged, drawn brighter.
    pub hot: Option<Handle>,
    /// Drawn faded (Set Pivot: the parts do not move the geometry).
    pub faded: bool,
    /// A turn being dragged, from and to (radians from the sketch X axis):
    /// the swept part of the ring is filled.
    pub sweep: Option<(f64, f64)>,
}

/// The manipulator laid out for one frame: its origin in the sketch and the
/// screen image of every part.
#[derive(Clone, Debug)]
pub struct Gizmo {
    /// Where it sits (sketch coordinates).
    pub origin: Vec2,
    /// Sketch length of one screen point at the origin.
    pub upp: f64,
    /// The parts shown.
    pub parts: Parts,
    center: Pos2,
    x: [Pos2; 2],
    y: [Pos2; 2],
    ring: Vec<Pos2>,
    square: [Pos2; 4],
}

impl Gizmo {
    /// Lays the manipulator out at `origin`, `upp` sketch units to the
    /// point, through the sketch-to-screen projection; `None` when it is not
    /// on the screen.
    pub fn new(
        origin: Vec2,
        upp: f64,
        parts: Parts,
        project: &dyn Fn(Vec2) -> Option<Pos2>,
    ) -> Option<Self> {
        if !(upp.is_finite() && upp > 0.0 && origin.is_finite()) {
            return None;
        }
        let at = |dir: Vec2, points: f32| project(origin + dir * (points as f64 * upp));
        let center = project(origin)?;
        let x = [at(Vec2::X, SHAFT_START)?, at(Vec2::X, ARROW)?];
        let y = [at(Vec2::Y, SHAFT_START)?, at(Vec2::Y, ARROW)?];
        let ring = (0..RING_SEGMENTS)
            .filter_map(|i| {
                at(
                    Vec2::from_angle(TAU * i as f64 / RING_SEGMENTS as f64),
                    RING,
                )
            })
            .collect();
        let corner = |sx: f64, sy: f64| project(origin + Vec2::new(sx, sy) * (SQUARE as f64 * upp));
        let square = [
            corner(-1.0, -1.0)?,
            corner(1.0, -1.0)?,
            corner(1.0, 1.0)?,
            corner(-1.0, 1.0)?,
        ];
        Some(Self {
            origin,
            upp,
            parts,
            center,
            x,
            y,
            ring,
            square,
        })
    }

    /// The origin on the screen.
    #[cfg(test)]
    pub fn screen_origin(&self) -> Pos2 {
        self.center
    }

    /// The tip of an arrow on the screen.
    #[cfg(test)]
    pub fn tip(&self, h: Handle) -> Option<Pos2> {
        match h {
            Handle::ArrowX => Some(self.x[1]),
            Handle::ArrowY => Some(self.y[1]),
            Handle::Ring | Handle::Center => None,
        }
    }

    /// The part under the screen point `p`, if any: the square first, then
    /// the nearer arrow, then the ring.
    pub fn hit(&self, p: Pos2) -> Option<Handle> {
        if self.parts.shows(Handle::Center)
            && (inside_convex(&self.square, p) || p.distance(self.center) <= SQUARE + 1.5)
        {
            return Some(Handle::Center);
        }
        if self.parts.shows(Handle::ArrowX) {
            let dx = segment_distance(p, self.x[0], self.x[1]);
            let dy = segment_distance(p, self.y[0], self.y[1]);
            let (d, h) = if dx <= dy {
                (dx, Handle::ArrowX)
            } else {
                (dy, Handle::ArrowY)
            };
            if d <= PICK {
                return Some(h);
            }
        }
        if self.parts.shows(Handle::Ring) && polygon_distance(p, &self.ring) <= PICK {
            return Some(Handle::Ring);
        }
        None
    }

    /// Where the value box of a part goes (sketch coordinates) and the
    /// direction it is pushed away in: beyond the tip of an arrow, on the
    /// ring at `angle` radians from the sketch X axis, next to the square.
    pub fn anchor(origin: Vec2, upp: f64, h: Handle, angle: f64) -> (Vec2, Vec2) {
        match h {
            Handle::ArrowX | Handle::ArrowY => {
                let axis = h.axis().unwrap_or(Vec2::X);
                (origin + axis * (ARROW as f64 * upp), axis)
            }
            Handle::Ring => {
                let dir = Vec2::from_angle(angle);
                (origin + dir * (RING as f64 * upp), dir)
            }
            Handle::Center => (
                origin + Vec2::new(-1.0, -1.0) * (SQUARE as f64 * upp),
                Vec2::new(-1.0, -1.0),
            ),
        }
    }

    /// Paints the parts shown.
    pub fn paint(&self, painter: &Painter, look: &Look, project: &dyn Fn(Vec2) -> Option<Pos2>) {
        let ink = |base: Color32, h: Handle| -> (Color32, f32) {
            let hot = look.hot == Some(h);
            let c = if hot {
                base.lerp_to_gamma(Color32::WHITE, 0.45)
            } else {
                base
            };
            let c = if look.faded { c.gamma_multiply(0.4) } else { c };
            (c, if hot { 1.2 } else { 0.0 })
        };
        if self.parts.ring {
            let (c, extra) = ink(RING_INK, Handle::Ring);
            if let Some((from, to)) = look.sweep {
                self.paint_sweep(painter, project, from, to, c);
            }
            let width = 2.2 + extra;
            painter.add(Shape::closed_line(
                self.ring.clone(),
                Stroke::new(width + 2.5, HALO),
            ));
            painter.add(Shape::closed_line(self.ring.clone(), Stroke::new(width, c)));
        }
        if self.parts.arrows {
            for (h, base, seg) in [
                (Handle::ArrowX, X_INK, self.x),
                (Handle::ArrowY, Y_INK, self.y),
            ] {
                let (c, extra) = ink(base, h);
                paint_arrow(painter, seg, c, 2.6 + extra);
            }
        }
        if self.parts.center {
            let (c, extra) = ink(CENTER_INK, Handle::Center);
            let outline = Stroke::new(1.0 + extra, Color32::from_rgb(40, 44, 52));
            painter.add(Shape::convex_polygon(
                self.square.to_vec(),
                c,
                Stroke::new(outline.width + 2.0, HALO),
            ));
            painter.add(Shape::convex_polygon(self.square.to_vec(), c, outline));
        }
    }

    /// Fills the part of the ring a turn swept and marks where it started.
    fn paint_sweep(
        &self,
        painter: &Painter,
        project: &dyn Fn(Vec2) -> Option<Pos2>,
        from: f64,
        to: f64,
        ink: Color32,
    ) {
        let r = RING as f64 * self.upp;
        let steps = ((to - from).abs() / (TAU / RING_SEGMENTS as f64)).ceil() as usize;
        let steps = steps.clamp(1, 4 * RING_SEGMENTS);
        let rim: Vec<Pos2> = (0..=steps)
            .filter_map(|i| {
                let t = from + (to - from) * i as f64 / steps as f64;
                project(self.origin + Vec2::from_angle(t) * r)
            })
            .collect();
        let fill = Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), 48);
        let mut mesh = Mesh::default();
        mesh.colored_vertex(self.center, fill);
        for p in &rim {
            mesh.colored_vertex(*p, fill);
        }
        for i in 1..rim.len() as u32 {
            mesh.add_triangle(0, i, i + 1);
        }
        if rim.len() >= 2 {
            painter.add(Shape::mesh(mesh));
        }
        for t in [from, to] {
            if let Some(p) = project(self.origin + Vec2::from_angle(t) * r) {
                painter.line_segment([self.center, p], Stroke::new(1.2, ink));
            }
        }
    }
}

/// An arrow from `seg[0]` to the tip `seg[1]` with a filled head.
pub(super) fn paint_arrow(painter: &Painter, seg: [Pos2; 2], ink: Color32, width: f32) {
    let [start, tip] = seg;
    let along = tip - start;
    let len = along.length();
    if len < 1e-3 {
        return;
    }
    let u = along / len;
    let n = egui::vec2(-u.y, u.x);
    let head = HEAD.min(len * 0.6);
    let base = tip - u * head;
    let triangle = vec![tip, base + n * HEAD_HALF, base - n * HEAD_HALF];
    painter.line_segment([start, base], Stroke::new(width + 2.5, HALO));
    painter.add(Shape::convex_polygon(
        triangle.clone(),
        HALO,
        Stroke::new(2.0, HALO),
    ));
    painter.line_segment([start, base], Stroke::new(width, ink));
    painter.add(Shape::convex_polygon(triangle, ink, Stroke::NONE));
}

/// Distance from `p` to the segment `ab`.
pub(super) fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// Distance from `p` to the closed polygon's outline.
fn polygon_distance(p: Pos2, poly: &[Pos2]) -> f32 {
    (0..poly.len())
        .map(|i| segment_distance(p, poly[i], poly[(i + 1) % poly.len()]))
        .fold(f32::INFINITY, f32::min)
}

/// Is `p` inside the convex polygon (either winding)?
fn inside_convex(poly: &[Pos2], p: Pos2) -> bool {
    let mut sign = 0.0f32;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let cross = (b - a).x * (p - a).y - (b - a).y * (p - a).x;
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    sign != 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    /// Looking straight at the plane: `upp` sketch units per point, the
    /// sketch origin at (500, 400), y up.
    fn straight(upp: f64) -> impl Fn(Vec2) -> Option<Pos2> {
        move |uv: Vec2| {
            Some(pos2(
                500.0 + (uv.x / upp) as f32,
                400.0 - (uv.y / upp) as f32,
            ))
        }
    }

    #[test]
    fn the_parts_are_hit_where_they_are_drawn() {
        let project = straight(0.5);
        let g = Gizmo::new(Vec2::new(10.0, 20.0), 0.5, Parts::ALL, &project).unwrap();
        let o = g.screen_origin();
        assert_eq!(o, pos2(520.0, 360.0));
        assert_eq!(g.hit(o), Some(Handle::Center));
        assert_eq!(g.hit(o + vec2(SQUARE - 1.0, 1.0)), Some(Handle::Center));
        // Along the arrows, up to the tip.
        for d in [SHAFT_START + 2.0, 40.0, ARROW - 1.0] {
            assert_eq!(g.hit(o + vec2(d, 0.0)), Some(Handle::ArrowX), "{d}");
            assert_eq!(g.hit(o + vec2(0.0, -d)), Some(Handle::ArrowY), "{d}");
            assert_eq!(g.hit(o + vec2(d, PICK - 1.0)), Some(Handle::ArrowX));
        }
        assert_eq!(g.tip(Handle::ArrowX), Some(o + vec2(ARROW, 0.0)));
        assert_eq!(g.tip(Handle::ArrowY), Some(o + vec2(0.0, -ARROW)));
        // The ring, between the arrows and on the far side.
        for deg in [45.0f32, 135.0, 200.0, 300.0] {
            let (s, c) = deg.to_radians().sin_cos();
            let p = o + vec2(c, -s) * RING;
            assert_eq!(g.hit(p), Some(Handle::Ring), "{deg}");
            assert_eq!(
                g.hit(o + vec2(c, -s) * (RING + PICK - 1.5)),
                Some(Handle::Ring)
            );
            assert_eq!(g.hit(o + vec2(c, -s) * (RING - PICK - 3.0)), None, "{deg}");
        }
        // Where the arrows cross the ring, the arrows win.
        assert_eq!(g.hit(o + vec2(RING, 0.0)), Some(Handle::ArrowX));
        assert_eq!(g.hit(o + vec2(ARROW + 20.0, 0.0)), None);
        assert_eq!(g.hit(o + vec2(-30.0, 30.0)), None);
    }

    #[test]
    fn hidden_parts_are_not_hit() {
        let project = straight(1.0);
        let parts = Parts {
            arrows: false,
            ring: true,
            center: false,
        };
        let g = Gizmo::new(Vec2::ZERO, 1.0, parts, &project).unwrap();
        let o = g.screen_origin();
        assert_eq!(g.hit(o), None);
        assert_eq!(g.hit(o + vec2(40.0, 0.0)), None);
        assert_eq!(g.hit(o + vec2(0.0, -RING)), Some(Handle::Ring));
        let only_arrows = Parts {
            arrows: true,
            ..Parts::default()
        };
        let g = Gizmo::new(Vec2::ZERO, 1.0, only_arrows, &project).unwrap();
        assert_eq!(g.hit(o + vec2(40.0, 0.0)), Some(Handle::ArrowX));
        assert_eq!(g.hit(o + vec2(0.0, -RING)), Some(Handle::ArrowY));
        assert_eq!(g.hit(o + vec2(-RING, 0.0)), None);
        assert!(only_arrows.shows(Handle::ArrowY) && !only_arrows.shows(Handle::Ring));
    }

    #[test]
    fn the_size_on_screen_does_not_depend_on_the_zoom() {
        // The same sketch origin at three zoom levels: the parts measure the
        // same in points, their sketch length changes with the zoom.
        for upp in [0.05, 0.5, 20.0] {
            let project = straight(upp);
            let g = Gizmo::new(Vec2::new(3.0, 4.0), upp, Parts::ALL, &project).unwrap();
            let o = g.screen_origin();
            let tip = g.tip(Handle::ArrowX).unwrap();
            assert!((tip.distance(o) - ARROW).abs() < 1e-3, "{upp}");
            assert_eq!(g.hit(o + vec2(0.0, -(ARROW - 2.0))), Some(Handle::ArrowY));
            let (at, dir) = Gizmo::anchor(g.origin, upp, Handle::ArrowX, 0.0);
            assert!((at - Vec2::new(3.0 + ARROW as f64 * upp, 4.0)).length() < 1e-9);
            assert_eq!(dir, Vec2::X);
        }
    }

    #[test]
    fn a_turned_view_lays_the_parts_into_the_plane() {
        // The plane seen at 60 degrees: x stays, y is foreshortened by half.
        let project = |uv: Vec2| Some(pos2(100.0 + uv.x as f32, 100.0 - 0.5 * uv.y as f32));
        let g = Gizmo::new(Vec2::ZERO, 1.0, Parts::ALL, &project).unwrap();
        let o = g.screen_origin();
        assert_eq!(g.hit(o + vec2(ARROW - 2.0, 0.0)), Some(Handle::ArrowX));
        assert_eq!(
            g.hit(o + vec2(0.0, -0.5 * ARROW + 2.0)),
            Some(Handle::ArrowY)
        );
        // The ring is an ellipse.
        assert_eq!(g.hit(o + vec2(0.0, 0.5 * RING)), Some(Handle::Ring));
        assert_eq!(g.hit(o + vec2(-RING, 0.0)), Some(Handle::Ring));
        assert_eq!(g.hit(o + vec2(0.0, RING)), None);
    }

    #[test]
    fn nothing_is_laid_out_off_the_screen() {
        let behind = |_: Vec2| None;
        assert!(Gizmo::new(Vec2::ZERO, 1.0, Parts::ALL, &behind).is_none());
        let project = straight(1.0);
        assert!(Gizmo::new(Vec2::ZERO, 0.0, Parts::ALL, &project).is_none());
        assert!(Gizmo::new(Vec2::new(f64::NAN, 0.0), 1.0, Parts::ALL, &project).is_none());
    }

    #[test]
    fn painting_does_not_panic_in_any_look() {
        let ctx = egui::Context::default();
        let project = straight(1.0);
        let g = Gizmo::new(Vec2::ZERO, 1.0, Parts::ALL, &project).unwrap();
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter();
            for look in [
                Look::default(),
                Look {
                    hot: Some(Handle::Ring),
                    faded: true,
                    sweep: Some((0.0, 1.0)),
                },
                Look {
                    hot: Some(Handle::ArrowX),
                    sweep: Some((2.0, -5.0)),
                    ..Look::default()
                },
            ] {
                g.paint(painter, &look, &project);
            }
        });
        assert!(!out.shapes.is_empty());
        out.drop_without_applying_deltas();
    }
}
