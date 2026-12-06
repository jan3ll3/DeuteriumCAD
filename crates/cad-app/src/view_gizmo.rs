//! The navigation gizmo in the viewport's top-right corner.
//!
//! Three axes turned with the camera, painted with egui primitives: X red,
//! Y green and Z blue, the colours of the origin axes in the 3D view. The
//! positive end of each axis is a solid circle with the axis letter, joined
//! to the centre by a short spoke; the negative end is a fainter circle
//! without a spoke, which shows its letter ("−X") only under the pointer.
//! The circles are painted back to front, so the ends facing the viewer are
//! on top; the one under the pointer lights up. While the pointer is over
//! the gizmo a round backdrop and the 90° arrows fade in. Small square
//! patches sit at the eight corners of the cube the axes span (a little
//! inside it), quieter than the axis ends, and brighten with the backdrop.
//!
//! - Click an end to look from that side ([`AxisEnd::view`]): −Y Front,
//!   +Y Back, +X Right, −X Left, +Z Top, −Z Bottom, with the up directions
//!   of [`StandardView::axes`]. Clicking the side already looked from turns
//!   to the opposite side.
//! - Click a corner patch for the isometric view from that corner, +Z up
//!   ([`Corner::rotation`]); clicking the corner already looked from turns
//!   to the opposite corner.
//! - The four straight arrows turn the view 90° about the screen's
//!   horizontal or vertical axis through the orbit pivot (the camera
//!   target), towards the side the arrow points at: the side that lay
//!   beyond the edge of the screen the arrow points to comes to face the
//!   viewer. From Front, Up gives Top, Down Bottom, Right Right and Left
//!   Left. The two curved arrows at the top right roll the view 90° about
//!   the viewing direction; the model turns on the screen the way the arrow
//!   curves (the clockwise arrow turns it clockwise). See [`Arrow::turn`]:
//!   turns are composed exactly and snapped to the 24 axis-aligned
//!   orientations ([`snap`]), so from a standard view they always land on an
//!   axis-aligned view and repeated clicks never drift.
//! - Drag the gizmo to orbit, exactly like dragging in the viewport (the
//!   middle button pans); the wheel over it zooms.
//! - The house at the top-left goes home (the `Home` key does the same):
//!   the isometric view, fitted, unless another home was set.
//! - The ▾ at the bottom-right, like a right-click on the gizmo, opens the
//!   view menu: Go Home, Fit, Orthographic / Perspective, Set current view as
//!   Home (Fit to View / Fixed Distance), Reset Home and the standard views.
//!
//! View changes animate over [`crate::camera::TRANSITION_SECONDS`] (see
//! [`Camera::animate_to`](crate::camera::Camera::animate_to)).

use crate::app::{CadApp, VIEWPORT_MARGIN};
use crate::camera::{Pose, StandardView, view_rotation};
use crate::ui;
use cad_math::{ANGULAR_TOL, DQuat, DVec2, DVec3};
use egui::epaint::{Mesh, Vertex};
use egui::{
    Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, TextureId, Vec2, pos2,
    vec2,
};

/// Side of the square the gizmo occupies with its arrows and buttons (its
/// rectangle is `CadApp::view_gizmo_rect`), in points.
pub const BOX: f32 = 124.0;
/// Distance from the centre to an axis end while the axis lies in the
/// screen plane, in points.
pub const AXIS: f32 = 27.0;
/// Radius of a positive end's circle, in points.
pub const END_RADIUS: f32 = 8.5;
/// Radius of a negative end's circle, in points (it grows to
/// [`END_RADIUS`] under the pointer, to hold its label).
pub const NEG_RADIUS: f32 = 6.5;
/// Where the corner patches sit: each component of a corner's offset from
/// the centre, as a share of [`AXIS`] (1 would put them on the corners of
/// the cube whose faces the axis ends touch).
pub const CORNER_AT: f32 = 0.78;
/// Half the side of a corner patch, in points.
pub const CORNER_HALF: f32 = 3.6;
/// Radius of the backdrop disc shown while the pointer is over the gizmo:
/// past the farthest a corner patch can reach (`AXIS · CORNER_AT · √3` plus
/// its half side).
const BACKDROP: f32 = 45.0;
/// Distance from the centre to the middle of a straight arrow, in points.
const ARROW_AT: f32 = 51.5;
/// Length of a straight arrow's triangle, in points.
const ARROW_LEN: f32 = 7.0;
/// Half the width of a straight arrow's triangle, in points.
const ARROW_HALF: f32 = 6.5;
/// Radius of the curved arrows' arc, in points.
const ROLL_AT: f32 = 57.0;
/// The clockwise curved arrow on its arc: screen angles in degrees,
/// clockwise from the right (screen y points down), from the tail to the
/// tip of the head. It ends next to the right arrow.
const ROLL_CLOCKWISE: (f32, f32) = (-39.0, -13.0);
/// The counter-clockwise curved arrow, likewise; it ends next to the up
/// arrow.
const ROLL_COUNTER: (f32, f32) = (-51.0, -77.0);
/// Length of a curved arrow's head along its arc, in points.
const HEAD_LEN: f32 = 6.5;
/// Half the width of a curved arrow's head, in points.
const HEAD_HALF: f32 = 4.5;
/// How far from an arrow's middle a click still takes it, in points.
const ARROW_PICK: f32 = 8.5;
/// Side of the home and menu buttons in the corners of the box, in points.
const BUTTON: f32 = 18.0;
/// How long the backdrop and the arrows take to fade in or out, in seconds.
const FADE_SECONDS: f32 = 0.15;

/// The axis colours: X red, Y green, Z blue.
pub const AXIS_COLORS: [Color32; 3] = [
    Color32::from_rgb(232, 84, 84),
    Color32::from_rgb(86, 204, 96),
    Color32::from_rgb(88, 140, 255),
];
/// The arrows, and the home and menu buttons.
const BUTTON_INK: Color32 = Color32::from_rgb(178, 184, 192);
/// The arrows and buttons under the pointer.
const BUTTON_HOT: Color32 = Color32::from_rgb(244, 246, 250);

// ---------------------------------------------------------------------
// Axis ends and arrows
// ---------------------------------------------------------------------

/// One end of a world axis: a circle of the gizmo, and the side of the
/// model its view looks from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AxisEnd {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl AxisEnd {
    /// All six ends.
    pub const ALL: [AxisEnd; 6] = [
        AxisEnd::PosX,
        AxisEnd::NegX,
        AxisEnd::PosY,
        AxisEnd::NegY,
        AxisEnd::PosZ,
        AxisEnd::NegZ,
    ];

    /// The world axis: 0 X, 1 Y, 2 Z.
    pub fn axis(self) -> usize {
        match self {
            AxisEnd::PosX | AxisEnd::NegX => 0,
            AxisEnd::PosY | AxisEnd::NegY => 1,
            AxisEnd::PosZ | AxisEnd::NegZ => 2,
        }
    }

    /// The positive end of its axis?
    pub fn is_positive(self) -> bool {
        matches!(self, AxisEnd::PosX | AxisEnd::PosY | AxisEnd::PosZ)
    }

    /// Unit direction from the centre: the camera looks at the model from
    /// there.
    pub fn direction(self) -> DVec3 {
        let mut d = DVec3::ZERO;
        d[self.axis()] = if self.is_positive() { 1.0 } else { -1.0 };
        d
    }

    /// The other end of the axis.
    pub fn opposite(self) -> AxisEnd {
        match self {
            AxisEnd::PosX => AxisEnd::NegX,
            AxisEnd::NegX => AxisEnd::PosX,
            AxisEnd::PosY => AxisEnd::NegY,
            AxisEnd::NegY => AxisEnd::PosY,
            AxisEnd::PosZ => AxisEnd::NegZ,
            AxisEnd::NegZ => AxisEnd::PosZ,
        }
    }

    /// The standard view that looks from this side.
    pub fn view(self) -> StandardView {
        match self {
            AxisEnd::PosX => StandardView::Right,
            AxisEnd::NegX => StandardView::Left,
            AxisEnd::PosY => StandardView::Back,
            AxisEnd::NegY => StandardView::Front,
            AxisEnd::PosZ => StandardView::Top,
            AxisEnd::NegZ => StandardView::Bottom,
        }
    }

    /// Name of the view from this side: "Front", "Top", ...
    pub fn name(self) -> &'static str {
        match self {
            AxisEnd::PosX => "Right",
            AxisEnd::NegX => "Left",
            AxisEnd::PosY => "Back",
            AxisEnd::NegY => "Front",
            AxisEnd::PosZ => "Top",
            AxisEnd::NegZ => "Bottom",
        }
    }

    /// The label: "X" on a positive end, "−X" (a minus sign) on a negative
    /// one.
    pub fn label(self) -> &'static str {
        match self {
            AxisEnd::PosX => "X",
            AxisEnd::NegX => "\u{2212}X",
            AxisEnd::PosY => "Y",
            AxisEnd::NegY => "\u{2212}Y",
            AxisEnd::PosZ => "Z",
            AxisEnd::NegZ => "\u{2212}Z",
        }
    }

    /// The colour of its axis.
    pub fn color(self) -> Color32 {
        AXIS_COLORS[self.axis()]
    }
}

/// A corner of the cube the axes span, by the signs of its X, Y and Z: a
/// small patch of the gizmo, and the isometric view from that corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Corner(pub [i8; 3]);

impl Corner {
    /// All eight corners.
    pub const ALL: [Corner; 8] = [
        Corner([1, 1, 1]),
        Corner([1, 1, -1]),
        Corner([1, -1, 1]),
        Corner([1, -1, -1]),
        Corner([-1, 1, 1]),
        Corner([-1, 1, -1]),
        Corner([-1, -1, 1]),
        Corner([-1, -1, -1]),
    ];

    fn vector(self) -> DVec3 {
        DVec3::new(self.0[0] as f64, self.0[1] as f64, self.0[2] as f64)
    }

    /// Unit direction from the centre: the camera looks at the model from
    /// there.
    pub fn direction(self) -> DVec3 {
        self.vector().normalize()
    }

    /// The corner diagonally across the cube.
    pub fn opposite(self) -> Corner {
        Corner(self.0.map(|c| -c))
    }

    /// The camera orientation of its view: looking from [`Self::direction`]
    /// with +Z up.
    pub fn rotation(self) -> DQuat {
        view_rotation(-self.direction(), DVec3::Z)
    }

    /// Name of the view: "Top Front Right", ...
    pub fn name(self) -> String {
        let [x, y, z] = self.0;
        format!(
            "{} {} {}",
            if z > 0 { "Top" } else { "Bottom" },
            if y > 0 { "Back" } else { "Front" },
            if x > 0 { "Right" } else { "Left" }
        )
    }

    /// A short label: "+X−Y+Z", ...
    pub fn label(self) -> String {
        ["X", "Y", "Z"]
            .iter()
            .zip(self.0)
            .map(|(a, c)| format!("{}{a}", if c > 0 { "+" } else { "\u{2212}" }))
            .collect()
    }
}

/// One of the 90° arrows around the gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arrow {
    /// Above the gizmo: the side beyond the top of the screen comes round.
    Up,
    /// Below it: the side beyond the bottom of the screen comes round.
    Down,
    /// Left of it: the side beyond the left edge comes round.
    Left,
    /// Right of it: the side beyond the right edge comes round.
    Right,
    /// The curved arrow at the top right turning clockwise: the model rolls
    /// clockwise on the screen.
    RollClockwise,
    /// The curved arrow at the top right turning counter-clockwise.
    RollCounterClockwise,
}

impl Arrow {
    /// All six arrows.
    pub const ALL: [Arrow; 6] = [
        Arrow::Up,
        Arrow::Down,
        Arrow::Left,
        Arrow::Right,
        Arrow::RollClockwise,
        Arrow::RollCounterClockwise,
    ];

    /// What it does, for the status bar.
    pub fn name(self) -> &'static str {
        match self {
            Arrow::Up => "Turned up 90°",
            Arrow::Down => "Turned down 90°",
            Arrow::Left => "Turned left 90°",
            Arrow::Right => "Turned right 90°",
            Arrow::RollClockwise => "Rolled 90° clockwise",
            Arrow::RollCounterClockwise => "Rolled 90° counter-clockwise",
        }
    }

    /// The camera orientation one click turns `rotation` to.
    ///
    /// Up and Down turn the camera 90° about the screen's horizontal axis,
    /// Left and Right about its vertical axis, towards the side the arrow
    /// points at: Up moves the camera over the top (it then looks along the
    /// old screen-down direction, the old viewing direction pointing up on
    /// the screen), Right moves it round to the right. The rolls turn it
    /// about the viewing direction; the model turns on the screen the way
    /// the arrow curves, so after a clockwise roll what pointed up on the
    /// screen points right.
    ///
    /// The new camera axes are the old ones swapped and negated (no sine or
    /// cosine of 90° is computed), then snapped to the world axes when they
    /// lie on them to within [`ANGULAR_TOL`]: from any of the 24
    /// axis-aligned orientations the result is exactly another, and four
    /// turns the same way give back exactly the orientation they started
    /// from.
    pub fn turn(self, rotation: DQuat) -> DQuat {
        let right = rotation * DVec3::X;
        let up = rotation * DVec3::Y;
        let forward = rotation * DVec3::NEG_Z;
        let (forward, up) = match self {
            Arrow::Up => (-up, forward),
            Arrow::Down => (up, -forward),
            Arrow::Right => (-right, up),
            Arrow::Left => (right, up),
            Arrow::RollClockwise => (forward, -right),
            Arrow::RollCounterClockwise => (forward, right),
        };
        snap(view_rotation(forward, up))
    }

    /// The direction a straight arrow points on the screen (y down); `None`
    /// for the curved ones.
    fn screen_dir(self) -> Option<Vec2> {
        match self {
            Arrow::Up => Some(vec2(0.0, -1.0)),
            Arrow::Down => Some(vec2(0.0, 1.0)),
            Arrow::Left => Some(vec2(-1.0, 0.0)),
            Arrow::Right => Some(vec2(1.0, 0.0)),
            Arrow::RollClockwise | Arrow::RollCounterClockwise => None,
        }
    }

    /// A curved arrow's arc: from the tail to the tip of the head, in
    /// degrees (see [`ROLL_CLOCKWISE`]).
    fn arc(self) -> Option<(f32, f32)> {
        match self {
            Arrow::RollClockwise => Some(ROLL_CLOCKWISE),
            Arrow::RollCounterClockwise => Some(ROLL_COUNTER),
            _ => None,
        }
    }
}

/// What a click on the gizmo takes: an axis end, a corner patch or an
/// arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    End(AxisEnd),
    Corner(Corner),
    Arrow(Arrow),
}

/// The world axis (±X, ±Y or ±Z, exactly) along which the unit vector `v`
/// points, when it does to within [`ANGULAR_TOL`].
fn axis_aligned(v: DVec3) -> Option<DVec3> {
    let r = v.round();
    // Adding zero turns the −0.0 of a rounded component into +0.0.
    (r.abs().element_sum() == 1.0 && (v - r).length() < ANGULAR_TOL).then_some(r + DVec3::ZERO)
}

/// `rotation` snapped to the nearest of the 24 axis-aligned orientations
/// when it lies within [`ANGULAR_TOL`] of one (rebuilt from the exact world
/// axes, so the same orientation always gives the same bits); otherwise
/// unchanged. A standard view's rotation ([`StandardView::rotation`]) snaps
/// to itself.
pub fn snap(rotation: DQuat) -> DQuat {
    match (
        axis_aligned(rotation * DVec3::NEG_Z),
        axis_aligned(rotation * DVec3::Y),
    ) {
        (Some(f), Some(u)) if f.dot(u) == 0.0 => view_rotation(f, u),
        _ => rotation,
    }
}

// ---------------------------------------------------------------------
// Geometry on the screen
// ---------------------------------------------------------------------

/// An axis end as drawn.
#[derive(Clone, Copy, Debug)]
pub struct EndShape {
    /// Which end.
    pub end: AxisEnd,
    /// The centre of its circle.
    pub at: Pos2,
    /// The radius of its circle (not hovered).
    pub radius: f32,
    /// How much it points away from the viewer: −1 straight at the viewer,
    /// 1 straight away.
    pub depth: f64,
}

/// A corner patch as drawn.
#[derive(Clone, Copy, Debug)]
pub struct CornerShape {
    /// Which corner.
    pub corner: Corner,
    /// The centre of its patch.
    pub at: Pos2,
    /// How far it lies away from the viewer, in units of [`AXIS`] like an
    /// end's depth (the patches sit `CORNER_AT · √3` from the centre), so
    /// ends and patches overlap the way they lie.
    pub depth: f64,
}

/// An axis end or a corner patch: what the gizmo paints back to front.
#[derive(Clone, Copy, Debug)]
pub enum Item {
    End(EndShape),
    Corner(CornerShape),
}

impl Item {
    fn depth(&self) -> f64 {
        match self {
            Item::End(e) => e.depth,
            Item::Corner(c) => c.depth,
        }
    }

    /// What a click on it takes.
    fn pick(&self) -> Pick {
        match self {
            Item::End(e) => Pick::End(e.end),
            Item::Corner(c) => Pick::Corner(c.corner),
        }
    }

    /// Is `pos` on it?
    fn holds(&self, pos: Pos2) -> bool {
        match self {
            Item::End(e) => e.at.distance(pos) <= e.radius + 0.5,
            Item::Corner(c) => {
                let d = pos - c.at;
                d.x.abs() <= CORNER_HALF + 1.5 && d.y.abs() <= CORNER_HALF + 1.5
            }
        }
    }
}

/// The gizmo as drawn for one camera orientation.
#[derive(Clone, Copy, Debug)]
pub struct GizmoView {
    center: Pos2,
    right: DVec3,
    up: DVec3,
    forward: DVec3,
}

impl GizmoView {
    /// The gizmo turned by the camera `rotation`, centred at `center`.
    pub fn new(rotation: DQuat, center: Pos2) -> Self {
        Self {
            center,
            right: rotation * DVec3::X,
            up: rotation * DVec3::Y,
            forward: rotation * DVec3::NEG_Z,
        }
    }

    /// Where an end in direction `d` sits on the screen.
    fn project(&self, d: DVec3) -> Pos2 {
        self.center + vec2(d.dot(self.right) as f32, -d.dot(self.up) as f32) * AXIS
    }

    /// One end as drawn.
    pub fn end(&self, end: AxisEnd) -> EndShape {
        let d = end.direction();
        EndShape {
            end,
            at: self.project(d),
            radius: if end.is_positive() {
                END_RADIUS
            } else {
                NEG_RADIUS
            },
            depth: d.dot(self.forward),
        }
    }

    /// The six ends, farthest first.
    #[cfg(test)]
    pub fn ends(&self) -> [EndShape; 6] {
        let mut ends = AxisEnd::ALL.map(|e| self.end(e));
        ends.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        ends
    }

    /// One corner patch as drawn.
    pub fn corner(&self, corner: Corner) -> CornerShape {
        CornerShape {
            corner,
            at: self.project(corner.vector() * CORNER_AT as f64),
            depth: corner.vector().dot(self.forward) * CORNER_AT as f64,
        }
    }

    /// The ends and the corner patches, farthest first: the order they are
    /// painted in (the nearest is picked first).
    pub fn items(&self) -> Vec<Item> {
        let mut items: Vec<Item> = AxisEnd::ALL
            .into_iter()
            .map(|e| Item::End(self.end(e)))
            .chain(
                Corner::ALL
                    .into_iter()
                    .map(|c| Item::Corner(self.corner(c))),
            )
            .collect();
        items.sort_by(|a, b| b.depth().total_cmp(&a.depth()));
        items
    }

    /// The middle of `arrow` on the screen.
    pub fn arrow_point(&self, arrow: Arrow) -> Pos2 {
        match (arrow.screen_dir(), arrow.arc()) {
            (Some(d), _) => self.center + d * ARROW_AT,
            (_, Some((a, b))) => self.on_arc((a + b) / 2.0),
            _ => self.center,
        }
    }

    /// The point of the curved arrows' arc at `degrees`.
    fn on_arc(&self, degrees: f32) -> Pos2 {
        let a = degrees.to_radians();
        self.center + vec2(a.cos(), a.sin()) * ROLL_AT
    }

    /// Is `pos` on `arrow`?
    fn on_arrow(&self, arrow: Arrow, pos: Pos2) -> bool {
        if arrow.screen_dir().is_some() {
            return pos.distance(self.arrow_point(arrow)) <= ARROW_PICK;
        }
        let Some((a, b)) = arrow.arc() else {
            return false;
        };
        let d = pos - self.center;
        let angle = d.y.atan2(d.x).to_degrees();
        let slack = 3.0;
        (d.length() - ROLL_AT).abs() <= ARROW_PICK * 0.8
            && angle >= a.min(b) - slack
            && angle <= a.max(b) + slack
    }

    /// What is under `pos`: the front-most end or corner patch that holds
    /// it, else an arrow.
    pub fn pick(&self, pos: Pos2) -> Option<Pick> {
        if let Some(i) = self.items().iter().rev().find(|i| i.holds(pos)) {
            return Some(i.pick());
        }
        Arrow::ALL
            .into_iter()
            .find(|a| self.on_arrow(*a, pos))
            .map(Pick::Arrow)
    }

    /// A screen point over `end` that no nearer end or patch covers, when
    /// there is one.
    #[cfg(test)]
    pub fn point_of(&self, end: AxisEnd) -> Option<Pos2> {
        let e = self.end(end);
        self.point_near(e.at, e.radius, Pick::End(end))
    }

    /// A screen point over `corner`'s patch that nothing nearer covers, when
    /// there is one.
    #[cfg(test)]
    pub fn point_of_corner(&self, corner: Corner) -> Option<Pos2> {
        let c = self.corner(corner);
        self.point_near(c.at, CORNER_HALF, Pick::Corner(corner))
    }

    #[cfg(test)]
    fn point_near(&self, at: Pos2, radius: f32, want: Pick) -> Option<Pos2> {
        let mut candidates = vec![at];
        for k in 0..16 {
            let a = k as f32 / 16.0 * std::f32::consts::TAU;
            for r in [0.4, 0.75] {
                candidates.push(at + vec2(a.cos(), a.sin()) * radius * r);
            }
        }
        candidates.into_iter().find(|p| self.pick(*p) == Some(want))
    }
}

// ---------------------------------------------------------------------
// State and view changes
// ---------------------------------------------------------------------

/// The gizmo's state between frames.
#[derive(Clone, Debug, Default)]
pub struct ViewGizmoState {
    /// The home view set from the menu; `None` is the default: the
    /// isometric view, fitted to the model.
    pub home: Option<Home>,
    /// The end or arrow under the pointer, highlighted.
    pub hover: Option<Pick>,
}

/// A home view set with "Set current view as Home".
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Home {
    /// Fit to View: going home turns to this orientation and fits the model.
    Fit(DQuat),
    /// Fixed Distance: going home returns to this camera placement.
    Fixed(Pose),
}

/// Turns the camera to `rotation` with an animation, keeping the target and
/// distance it is heading for.
pub fn turn_to(app: &mut CadApp, rotation: DQuat) {
    let goal = app.camera.goal();
    app.camera.animate_to(Pose { rotation, ..goal });
}

/// Turns to a standard view; [`StandardView::Iso`] is the home view.
pub fn standard_view(app: &mut CadApp, view: StandardView) {
    match view {
        StandardView::Iso => go_home(app, true),
        v => turn_to(app, v.rotation()),
    }
}

/// The target and distance that frame the model with the camera's
/// projection, or where the camera is heading when there is nothing to fit.
fn fitted(app: &mut CadApp) -> (DVec3, f64) {
    let (min, max) = app.fit_box();
    let goal = app.camera.goal();
    app.camera
        .framing(min, max)
        .unwrap_or((goal.target, goal.distance))
}

/// Frames the model (Fit), animated or at once.
pub fn fit(app: &mut CadApp, animate: bool) {
    let (target, distance) = fitted(app);
    let pose = Pose {
        target,
        distance,
        ..app.camera.goal()
    };
    if animate {
        app.camera.animate_to(pose);
    } else {
        app.camera.set_pose(pose);
    }
}

/// The home view: the one set from the menu, or the isometric view fitted
/// to the model.
pub fn home_pose(app: &mut CadApp) -> Pose {
    let rotation = match app.view_gizmo.home {
        Some(Home::Fixed(pose)) => return pose,
        Some(Home::Fit(rotation)) => rotation,
        None => StandardView::Iso.rotation(),
    };
    let (target, distance) = fitted(app);
    Pose {
        target,
        distance,
        rotation,
    }
}

/// Goes to the home view, animated or at once.
pub fn go_home(app: &mut CadApp, animate: bool) {
    let pose = home_pose(app);
    if animate {
        app.camera.animate_to(pose);
    } else {
        app.camera.set_pose(pose);
    }
}

/// "Set current view as Home": `fit` keeps only the orientation (going home
/// fits the model), otherwise the whole camera placement is kept.
pub fn set_home(app: &mut CadApp, fit: bool) {
    let pose = app.camera.goal();
    app.view_gizmo.home = Some(if fit {
        Home::Fit(pose.rotation)
    } else {
        Home::Fixed(pose)
    });
    app.status = if fit {
        "Home view set (fit to view)"
    } else {
        "Home view set (fixed distance)"
    }
    .into();
}

/// "Reset Home": back to the isometric view, fitted.
pub fn reset_home(app: &mut CadApp) {
    app.view_gizmo.home = None;
    app.status = "Home view reset".into();
}

/// Is the camera (where it is heading) looking from the side of `end`?
pub fn looks_at(pose: &Pose, end: AxisEnd) -> bool {
    pose.forward().dot(-end.direction()) > 0.5f64.to_radians().cos()
}

/// A click on the gizmo.
pub fn click(app: &mut CadApp, pick: Pick) {
    match pick {
        Pick::End(end) => click_end(app, end),
        Pick::Corner(corner) => click_corner(app, corner),
        Pick::Arrow(arrow) => click_arrow(app, arrow),
    }
}

/// A click on an end: turns to the view from its side, or from the
/// opposite side when that is the side looked from already.
pub fn click_end(app: &mut CadApp, end: AxisEnd) {
    let end = if looks_at(&app.camera.goal(), end) {
        end.opposite()
    } else {
        end
    };
    turn_to(app, end.view().rotation());
    app.status = format!("{} view", end.name());
}

/// Is the camera (where it is heading) looking from `corner`?
pub fn looks_from_corner(pose: &Pose, corner: Corner) -> bool {
    pose.forward().dot(-corner.direction()) > 0.5f64.to_radians().cos()
}

/// A click on a corner patch: turns to the isometric view from that corner,
/// or from the opposite one when that is the corner looked from already.
pub fn click_corner(app: &mut CadApp, corner: Corner) {
    let corner = if looks_from_corner(&app.camera.goal(), corner) {
        corner.opposite()
    } else {
        corner
    };
    turn_to(app, corner.rotation());
    app.status = format!("{} isometric view", corner.name());
}

/// A click on an arrow: turns the view where the camera is heading by 90°
/// (see [`Arrow::turn`]).
pub fn click_arrow(app: &mut CadApp, arrow: Arrow) {
    let rotation = arrow.turn(app.camera.goal().rotation);
    turn_to(app, rotation);
    app.status = describe(rotation).unwrap_or_else(|| arrow.name().into());
}

/// "Top view" for an orientation looking from a side, "Back view, rolled
/// 180°" when it is turned away from that view's up direction; `None` when
/// it looks from no side.
fn describe(rotation: DQuat) -> Option<String> {
    let pose = Pose {
        target: DVec3::ZERO,
        distance: 1.0,
        rotation,
    };
    let end = AxisEnd::ALL.into_iter().find(|e| looks_at(&pose, *e))?;
    let (_, up) = end.view().axes();
    let roll = (rotation * DVec3::Y).angle_between(up).to_degrees().round();
    Some(if roll < 1.0 {
        format!("{} view", end.name())
    } else {
        format!("{} view, rolled {roll}°", end.name())
    })
}

// ---------------------------------------------------------------------
// The widget
// ---------------------------------------------------------------------

/// Id of the gizmo's widget (its response holds hover and drags).
pub fn gizmo_id() -> Id {
    Id::new("view_gizmo_widget")
}

/// Shows the gizmo pinned by its top-right corner `VIEWPORT_MARGIN` inside
/// `viewport`, and stores its rectangle in `app.view_gizmo_rect` for the
/// windows that dock under it.
pub fn show(app: &mut CadApp, ui: &mut egui::Ui, viewport: Rect) {
    let ctx = ui.ctx().clone();
    // Always there: no fade-in when the application starts. With the
    // windows (Middle), as the navigation bar is: a window over the gizmo
    // (Configurations opens there) takes its clicks; in front of them the
    // gizmo took the clicks meant for the window's buttons.
    let shown = egui::Area::new(Id::new("view_gizmo"))
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(viewport.right_top() + vec2(-VIEWPORT_MARGIN, VIEWPORT_MARGIN))
        .order(egui::Order::Middle)
        .fade_in(false)
        .show(&ctx, |ui| gizmo_ui(app, ui));
    app.view_gizmo_rect = shown.response.rect;
}

/// The colours the gizmo takes from the theme.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The canvas colour: the faint fill of the negative ends and the ink
    /// of the letters are mixed from it.
    pub canvas: Color32,
}

impl Look {
    /// The look for the application's theme.
    pub fn of(app: &CadApp) -> Self {
        let [r, g, b] = app.appearance.theme.viewport();
        let c = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        Self {
            canvas: Color32::from_rgb(c(r), c(g), c(b)),
        }
    }

    /// The letters on the circles: the canvas colour, much darker.
    fn ink(self) -> Color32 {
        self.canvas.lerp_to_gamma(Color32::BLACK, 0.62)
    }

    /// The thin rim around the positive ends, which keeps circles apart
    /// where they overlap.
    fn rim(self) -> Color32 {
        self.canvas.lerp_to_gamma(Color32::BLACK, 0.35)
    }
}

fn gizmo_ui(app: &mut CadApp, ui: &mut egui::Ui) {
    let rect = Rect::from_min_size(ui.cursor().min, Vec2::splat(BOX));
    let gizmo = ui.interact(rect, gizmo_id(), Sense::click_and_drag());
    ui.advance_cursor_after_rect(rect);
    let home_rect = Rect::from_min_size(rect.min, Vec2::splat(BUTTON));
    let menu_rect = Rect::from_min_size(rect.max - Vec2::splat(BUTTON), Vec2::splat(BUTTON));
    let home = ui
        .interact(home_rect, gizmo_id().with("home"), Sense::click())
        .on_hover_text("Home: back to the home view (Home)");
    let menu = ui
        .interact(menu_rect, gizmo_id().with("menu"), Sense::click())
        .on_hover_text("View menu: home, camera, standard views");
    ui::mark(ui, ("view_gizmo", "gizmo"), rect);
    ui::mark(ui, ("view_gizmo", "home"), home_rect);
    ui::mark(ui, ("view_gizmo", "menu"), menu_rect);

    // Dragging the gizmo navigates like dragging the viewport.
    let ppp = ui.ctx().pixels_per_point();
    if gizmo.dragged() {
        let d = gizmo.drag_delta() * ppp;
        let d = DVec2::new(d.x as f64, d.y as f64);
        let shift = ui.input(|i| i.modifiers.shift);
        if gizmo.dragged_by(egui::PointerButton::Middle) && !shift {
            app.camera.pan(d);
        } else {
            app.orbit_view(d);
        }
    }
    if gizmo.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            app.camera.zoom((scroll as f64 * 0.0025).exp(), None);
        }
    }
    // Clicks and the menu only start transitions, which move the camera from
    // the next frame on: this is the gizmo both picked and painted.
    let view = GizmoView::new(app.camera.rotation, rect.center());
    let over_button = home.hovered() || menu.hovered();
    let busy = gizmo.dragged() || egui::Popup::is_any_open(ui.ctx());
    app.view_gizmo.hover = if over_button || busy {
        None
    } else {
        gizmo.hover_pos().and_then(|p| view.pick(p))
    };
    // The backdrop and the arrows show while the pointer is over the gizmo.
    let over = gizmo.hovered() || gizmo.dragged() || over_button;
    let fade = ui
        .ctx()
        .animate_bool_with_time(gizmo_id().with("fade"), over, FADE_SECONDS);
    if gizmo.clicked()
        && let Some(pick) = gizmo
            .interact_pointer_pos()
            .or(gizmo.hover_pos())
            .and_then(|p| view.pick(p))
    {
        click(app, pick);
    }
    if home.clicked() {
        go_home(app, true);
    }
    egui::Popup::menu(&menu)
        .align(egui::RectAlign::BOTTOM_END)
        .show(|ui| menu_contents(app, ui));
    egui::Popup::context_menu(&gizmo).show(|ui| menu_contents(app, ui));

    for e in AxisEnd::ALL {
        let s = view.end(e);
        ui::mark(
            ui,
            ("view_gizmo", e.label()),
            Rect::from_center_size(s.at, Vec2::splat(s.radius * 2.0)),
        );
    }
    for c in Corner::ALL {
        let s = view.corner(c);
        ui::mark(
            ui,
            ("view_gizmo_corner", c.label()),
            Rect::from_center_size(s.at, Vec2::splat(CORNER_HALF * 2.0)),
        );
    }
    let painter = ui.painter();
    paint_gizmo(painter, &view, app.view_gizmo.hover, fade, Look::of(app));
    paint_home(painter, home_rect, home.hovered());
    paint_menu_button(painter, menu_rect, menu.hovered());
}

/// One row of the view menu, remembered for the tests under its text.
fn item(ui: &mut egui::Ui, text: &str, shortcut: &str) -> egui::Response {
    let r = ui.add(egui::Button::new(text).shortcut_text(shortcut));
    ui::mark(ui, ("view_menu", text), r.rect);
    r
}

/// The view menu (the ▾ button and a right-click on the gizmo).
fn menu_contents(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.set_min_width(210.0);
    if item(ui, "Go Home", "Home").clicked() {
        go_home(app, true);
        ui.close();
    }
    let fit_key = app.keymap.label("view.fit");
    if item(ui, "Fit", &fit_key).clicked() {
        fit(app, true);
        ui.close();
    }
    ui.separator();
    for (ortho, faces, text) in [
        (true, false, "Orthographic"),
        (false, false, "Perspective"),
        (false, true, "Perspective with Ortho Faces"),
    ] {
        let on = app.camera.ortho == ortho && app.camera.ortho_faces == faces;
        let r = ui.radio(on, text);
        ui::mark(ui, ("view_menu", text), r.rect);
        if r.clicked() {
            app.camera.ortho = ortho;
            app.camera.ortho_faces = faces;
            ui.close();
        }
    }
    ui.separator();
    let r = ui.menu_button("Set current view as Home", |ui| {
        ui.set_min_width(150.0);
        if item(ui, "Fit to View", "").clicked() {
            set_home(app, true);
            ui.close();
        }
        if item(ui, "Fixed Distance", "").clicked() {
            set_home(app, false);
            ui.close();
        }
    });
    ui::mark(
        ui,
        ("view_menu", "Set current view as Home"),
        r.response.rect,
    );
    let r = ui.add_enabled(
        app.view_gizmo.home.is_some(),
        egui::Button::new("Reset Home"),
    );
    ui::mark(ui, ("view_menu", "Reset Home"), r.rect);
    if r.clicked() {
        reset_home(app);
        ui.close();
    }
    ui.separator();
    for (text, view) in [
        ("Top", StandardView::Top),
        ("Front", StandardView::Front),
        ("Right", StandardView::Right),
        ("Back", StandardView::Back),
        ("Bottom", StandardView::Bottom),
        ("Left", StandardView::Left),
    ] {
        if item(ui, text, "").clicked() {
            standard_view(app, view);
            ui.close();
        }
    }
}

// ---------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------

/// Paints the gizmo: the backdrop and the arrows faded in by `fade` (0..1),
/// then the axes back to front, `hover` lit.
pub fn paint_gizmo(
    painter: &Painter,
    view: &GizmoView,
    hover: Option<Pick>,
    fade: f32,
    look: Look,
) {
    if fade > 0.0 {
        painter.circle_filled(
            view.center,
            BACKDROP,
            Color32::from_white_alpha((20.0 * fade).round() as u8),
        );
        for a in Arrow::ALL {
            paint_arrow(painter, view, a, hover == Some(Pick::Arrow(a)), fade);
        }
    }
    for item in view.items() {
        match item {
            Item::End(e) => paint_end(painter, view, &e, hover == Some(Pick::End(e.end)), look),
            Item::Corner(c) => paint_corner(
                painter,
                &c,
                hover == Some(Pick::Corner(c.corner)),
                fade,
                look,
            ),
        }
    }
}

/// Paints one corner patch: a small rounded square, quiet until the
/// pointer is over the gizmo (`fade`), lit under the pointer; patches
/// turned away from the viewer are fainter.
fn paint_corner(painter: &Painter, c: &CornerShape, hot: bool, fade: f32, look: Look) {
    let rect = Rect::from_center_size(c.at, Vec2::splat(CORNER_HALF * 2.0));
    if hot {
        painter.rect_filled(rect.expand(1.0), 2.0, BUTTON_HOT);
        painter.rect_stroke(
            rect.expand(1.0),
            2.0,
            Stroke::new(1.0, Color32::WHITE),
            egui::StrokeKind::Outside,
        );
        return;
    }
    let away = (c.depth / (CORNER_AT as f64 * 3f64.sqrt())).max(0.0) as f32 * 0.55;
    let strength = (0.55 + 0.3 * fade) * (1.0 - away);
    let fill = look.canvas.lerp_to_gamma(BUTTON_INK, strength);
    painter.rect_filled(rect, 1.5, fill);
    painter.rect_stroke(
        rect,
        1.5,
        Stroke::new(1.0, look.rim()),
        egui::StrokeKind::Inside,
    );
}

/// Paints one end: its spoke (positive ends), its circle and its label.
fn paint_end(painter: &Painter, view: &GizmoView, e: &EndShape, hot: bool, look: Look) {
    let color = e.end.color();
    // Ends turned away from the viewer are a little darker.
    let away = e.depth.max(0.0) as f32 * 0.3;
    let lit = color.lerp_to_gamma(Color32::WHITE, 0.3);
    if e.end.is_positive() {
        let d = e.at - view.center;
        let len = d.length();
        if len > e.radius {
            let edge = e.at - d / len * e.radius;
            painter.line_segment(
                [view.center, edge],
                Stroke::new(2.0, color.lerp_to_gamma(look.canvas, away)),
            );
        }
        let fill = if hot {
            lit
        } else {
            color.lerp_to_gamma(look.canvas, away)
        };
        painter.circle_filled(e.at, e.radius, fill);
        let rim = if hot {
            Stroke::new(1.5, Color32::WHITE)
        } else {
            Stroke::new(1.0, look.rim())
        };
        painter.circle_stroke(e.at, e.radius, rim);
        paint_letter(painter, e.at, e.end.label(), 11.0, look.ink());
    } else if hot {
        painter.circle_filled(e.at, END_RADIUS, lit);
        painter.circle_stroke(e.at, END_RADIUS, Stroke::new(1.5, Color32::WHITE));
        paint_letter(painter, e.at, e.end.label(), 9.5, look.ink());
    } else {
        let fill = look.canvas.lerp_to_gamma(color, 0.38 - away * 0.4);
        painter.circle_filled(e.at, e.radius, fill);
        painter.circle_stroke(
            e.at,
            e.radius - 0.6,
            Stroke::new(1.2, color.lerp_to_gamma(look.canvas, 0.2 + away)),
        );
    }
}

/// Paints `text` centred on `at` (by its ink, not its line box), laid twice
/// a fraction of a pixel apart to thicken the light default font's strokes.
fn paint_letter(painter: &Painter, at: Pos2, text: &str, size: f32, ink: Color32) {
    let galley = painter.layout_no_wrap(text.into(), FontId::proportional(size), ink);
    let origin = at - galley.mesh_bounds.center().to_vec2();
    let [w, h] = painter.ctx().fonts(|f| f.font_image_size());
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let bold = 0.5 / painter.pixels_per_point().max(0.5);
    // A mesh rather than a text shape: text shapes are snapped to whole
    // pixels, which would lay both copies on the same pixels.
    let mut mesh = Mesh::with_texture(TextureId::default());
    for dx in [-bold / 2.0, bold / 2.0] {
        for row in &galley.rows {
            let base = mesh.vertices.len() as u32;
            let rm = &row.visuals.mesh;
            mesh.vertices.extend(rm.vertices.iter().map(|v| Vertex {
                pos: origin + row.pos.to_vec2() + v.pos.to_vec2() + vec2(dx, 0.0),
                uv: pos2(v.uv.x / w, v.uv.y / h),
                color: ink,
            }));
            mesh.indices.extend(rm.indices.iter().map(|i| base + i));
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Paints one arrow, `fade` (0..1) of the way in.
fn paint_arrow(painter: &Painter, view: &GizmoView, arrow: Arrow, hot: bool, fade: f32) {
    let ink = if hot { BUTTON_HOT } else { BUTTON_INK }.gamma_multiply(fade);
    if let Some(d) = arrow.screen_dir() {
        let mid = view.center + d * ARROW_AT;
        let n = vec2(-d.y, d.x);
        let tip = mid + d * (ARROW_LEN / 2.0);
        let base = mid - d * (ARROW_LEN / 2.0);
        painter.add(Shape::convex_polygon(
            vec![tip, base + n * ARROW_HALF, base - n * ARROW_HALF],
            ink,
            Stroke::NONE,
        ));
        return;
    }
    let Some((from, to)) = arrow.arc() else {
        return;
    };
    // The shaft along the arc up to the head's base, then the head.
    let head = (HEAD_LEN / ROLL_AT).to_degrees() * (to - from).signum();
    let base = to - head;
    let steps = 10;
    let shaft: Vec<Pos2> = (0..=steps)
        .map(|i| view.on_arc(from + (base - from) * i as f32 / steps as f32))
        .collect();
    painter.add(Shape::line(shaft, Stroke::new(2.0, ink)));
    let (b, t) = (view.on_arc(base), view.on_arc(to));
    let radial = (b - view.center).normalized();
    painter.add(Shape::convex_polygon(
        vec![t, b + radial * HEAD_HALF, b - radial * HEAD_HALF],
        ink,
        Stroke::NONE,
    ));
}

/// Background of a corner button under the pointer.
fn button_backdrop(painter: &Painter, rect: Rect, hot: bool) {
    if hot {
        painter.rect_filled(rect, 4.0, Color32::from_white_alpha(28));
    }
}

/// The home button: a house.
fn paint_home(painter: &Painter, rect: Rect, hot: bool) {
    button_backdrop(painter, rect, hot);
    let ink = if hot { BUTTON_HOT } else { BUTTON_INK };
    let s = rect.width() / 18.0;
    let p = |x: f32, y: f32| rect.center() + vec2(x, y) * s;
    let stroke = Stroke::new(1.5, ink);
    painter.add(Shape::line(
        vec![p(-6.5, -0.5), p(0.0, -6.5), p(6.5, -0.5)],
        stroke,
    ));
    painter.add(Shape::line(
        vec![p(-4.5, -2.0), p(-4.5, 6.0), p(4.5, 6.0), p(4.5, -2.0)],
        stroke,
    ));
    painter.rect_filled(Rect::from_min_max(p(-1.4, 2.0), p(1.4, 6.0)), 0.0, ink);
}

/// The menu button: a ▾.
fn paint_menu_button(painter: &Painter, rect: Rect, hot: bool) {
    button_backdrop(painter, rect, hot);
    let ink = if hot { BUTTON_HOT } else { BUTTON_INK };
    let c = rect.center();
    painter.add(Shape::convex_polygon(
        vec![
            c + vec2(-4.5, -2.2),
            c + vec2(4.5, -2.2),
            c + vec2(0.0, 2.8),
        ],
        ink,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests;
