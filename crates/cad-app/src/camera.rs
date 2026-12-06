//! Orbit camera with perspective/orthographic projection, Z up, and the
//! animated view transitions of the navigation gizmo and the navigation bar.
//!
//! Every setter (`orbit`, `pan`, `zoom`, `fit`, `look_along`, ...) moves the
//! camera at once. [`Camera::animate_to`] instead starts a [`Transition`] of
//! [`TRANSITION_SECONDS`] that [`Camera::tick`] advances from the frame loop:
//! the rotation is slerped, the target moves in a straight line and the
//! distance changes geometrically, with an ease-in-out profile. Moving the
//! camera any other way during a transition ends it where the camera is.

use cad_math::{DMat4, DQuat, DVec2, DVec3, DVec4, Ray3};

/// How long an animated view change takes, in seconds.
pub const TRANSITION_SECONDS: f64 = 0.25;

/// Standard views.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandardView {
    /// Front-right-top isometric ("home").
    Iso,
    /// Looking down −Z.
    Top,
    /// Looking up +Z.
    Bottom,
    /// Looking along +Y.
    Front,
    /// Looking along −Y.
    Back,
    /// Looking along −X.
    Right,
    /// Looking along +X.
    Left,
}

impl StandardView {
    /// View direction and screen-up direction of the view.
    ///
    /// The side views keep +Z up. The top view has the front (−Y) at the
    /// bottom of the screen; the bottom view has it at the top, so +X points
    /// right in both, as when the model is tipped over towards the viewer.
    pub fn axes(self) -> (DVec3, DVec3) {
        match self {
            StandardView::Iso => (DVec3::new(-1.0, 1.0, -0.8).normalize(), DVec3::Z),
            StandardView::Top => (DVec3::NEG_Z, DVec3::Y),
            StandardView::Bottom => (DVec3::Z, DVec3::NEG_Y),
            StandardView::Front => (DVec3::Y, DVec3::Z),
            StandardView::Back => (DVec3::NEG_Y, DVec3::Z),
            StandardView::Right => (DVec3::NEG_X, DVec3::Z),
            StandardView::Left => (DVec3::X, DVec3::Z),
        }
    }

    /// The camera orientation of the view.
    pub fn rotation(self) -> DQuat {
        let (forward, up) = self.axes();
        view_rotation(forward, up)
    }
}

/// Orientation that looks along `forward` with `up` (projected onto the
/// screen plane) pointing up; a `up` parallel to `forward` is replaced by +Z,
/// or +Y when looking along Z.
pub fn view_rotation(forward: DVec3, up: DVec3) -> DQuat {
    let f = forward.normalize();
    let mut u = up - f * up.dot(f);
    if u.length_squared() < 1e-12 {
        u = if f.z.abs() < 0.9 { DVec3::Z } else { DVec3::Y };
        u -= f * u.dot(f);
    }
    let u = u.normalize();
    let r = f.cross(u).normalize();
    // Camera axes: x = r, y = u, z = -f.
    let m = cad_math::DMat3::from_cols(r, u, -f);
    DQuat::from_mat3(&m).normalize()
}

/// Where the camera is: the part of its state view transitions animate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Point the camera orbits about.
    pub target: DVec3,
    /// Distance from the target.
    pub distance: f64,
    /// Orientation (see [`Camera::rotation`]).
    pub rotation: DQuat,
}

impl Pose {
    /// The pose a fraction `s` (0..=1) of the way from `self` to `to`.
    pub fn lerp(&self, to: &Pose, s: f64) -> Pose {
        let distance = if self.distance > 0.0 && to.distance > 0.0 {
            self.distance * (to.distance / self.distance).powf(s)
        } else {
            self.distance + (to.distance - self.distance) * s
        };
        Pose {
            target: self.target.lerp(to.target, s),
            distance,
            rotation: self.rotation.slerp(to.rotation, s).normalize(),
        }
    }

    /// The direction the camera looks in.
    pub fn forward(&self) -> DVec3 {
        self.rotation * DVec3::NEG_Z
    }
}

/// An animated move of the camera from one pose to another.
#[derive(Clone, Copy, Debug)]
struct Transition {
    from: Pose,
    to: Pose,
    /// Clock time the move started at, in seconds.
    start: f64,
    /// The pose the transition set last: finding another one means someone
    /// else moved the camera, which ends the transition.
    written: Pose,
}

/// Ease-in-out profile of transitions.
fn ease(s: f64) -> f64 {
    let s = s.clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// Camera state.
#[derive(Clone, Debug)]
pub struct Camera {
    /// Point the camera orbits about.
    pub target: DVec3,
    /// Distance from the target.
    pub distance: f64,
    /// Orientation: rotates camera-local axes (x right, y up, −z forward)
    /// into world space.
    pub rotation: DQuat,
    /// Vertical field of view in radians (perspective).
    pub fov_y: f64,
    /// Orthographic projection?
    pub ortho: bool,
    /// Perspective with Ortho Faces: perspective, but orthographic while
    /// looking straight along an axis (a standard view).
    pub ortho_faces: bool,
    /// Viewport size in pixels.
    pub viewport: DVec2,
    /// Time of the last [`Camera::tick`], in seconds.
    clock: f64,
    /// Animated view change in progress.
    transition: Option<Transition>,
}

impl Default for Camera {
    fn default() -> Self {
        let mut c = Self {
            target: DVec3::ZERO,
            distance: 300.0,
            rotation: DQuat::IDENTITY,
            fov_y: 40f64.to_radians(),
            ortho: false,
            ortho_faces: false,
            viewport: DVec2::new(800.0, 600.0),
            clock: 0.0,
            transition: None,
        };
        c.set_standard_view(StandardView::Iso);
        c
    }
}

impl Camera {
    /// Where the camera is now.
    pub fn pose(&self) -> Pose {
        Pose {
            target: self.target,
            distance: self.distance,
            rotation: self.rotation,
        }
    }

    /// Moves the camera to `pose` at once, ending any transition.
    pub fn set_pose(&mut self, pose: Pose) {
        self.transition = None;
        self.write(pose);
    }

    fn write(&mut self, pose: Pose) {
        self.target = pose.target;
        self.distance = pose.distance;
        self.rotation = pose.rotation;
    }

    /// Where the camera is heading: the end of the running transition, or
    /// where it is.
    pub fn goal(&self) -> Pose {
        self.transition.map_or_else(|| self.pose(), |t| t.to)
    }

    /// Is a transition running?
    pub fn is_animating(&self) -> bool {
        self.transition.is_some()
    }

    /// Moves the camera smoothly to `to` over [`TRANSITION_SECONDS`],
    /// starting at the time of the last [`Self::tick`]. A transition already
    /// running continues from where the camera is.
    pub fn animate_to(&mut self, to: Pose) {
        let from = self.pose();
        let turn = from.rotation.dot(to.rotation).abs();
        if from.target.distance(to.target) <= 1e-9 * from.distance.max(1.0)
            && (from.distance - to.distance).abs() <= 1e-9 * from.distance.max(1.0)
            && turn >= 1.0 - 1e-12
        {
            self.set_pose(to);
            return;
        }
        self.transition = Some(Transition {
            from,
            to,
            start: self.clock,
            written: from,
        });
    }

    /// Advances the clock to `now` (seconds) and a running transition with
    /// it. Returns whether a transition is still running, i.e. whether
    /// another frame is needed.
    pub fn tick(&mut self, now: f64) -> bool {
        self.clock = now;
        let Some(t) = self.transition else {
            return false;
        };
        if self.pose() != t.written {
            // Moved by something else (a drag, a command): stay there.
            self.transition = None;
            return false;
        }
        let s = (now - t.start) / TRANSITION_SECONDS;
        if s >= 1.0 {
            self.set_pose(t.to);
            return false;
        }
        let pose = t.from.lerp(&t.to, ease(s));
        self.write(pose);
        self.transition = Some(Transition { written: pose, ..t });
        true
    }

    /// Ends a running transition at its goal.
    pub fn finish_transition(&mut self) {
        if let Some(t) = self.transition {
            self.set_pose(t.to);
        }
    }

    /// Camera position.
    pub fn eye(&self) -> DVec3 {
        self.target + self.rotation * DVec3::new(0.0, 0.0, self.distance)
    }

    /// Unit view direction (where the camera looks).
    pub fn forward(&self) -> DVec3 {
        self.rotation * DVec3::NEG_Z
    }

    /// Camera right vector.
    pub fn right(&self) -> DVec3 {
        self.rotation * DVec3::X
    }

    /// Camera up vector.
    pub fn up(&self) -> DVec3 {
        self.rotation * DVec3::Y
    }

    fn aspect(&self) -> f64 {
        (self.viewport.x / self.viewport.y.max(1.0)).max(1e-3)
    }

    /// Visible half-height at the target distance.
    pub fn half_height(&self) -> f64 {
        self.distance * (self.fov_y / 2.0).tan()
    }

    /// Near and far planes bracketing the scene.
    fn near_far(&self) -> (f64, f64) {
        let d = self.distance.max(1e-3);
        if self.is_ortho() {
            (-d * 50.0, d * 50.0)
        } else {
            ((d * 0.002).max(1e-3), d * 50.0)
        }
    }

    /// View matrix (world → camera).
    pub fn view(&self) -> DMat4 {
        let r = self.rotation.inverse();
        let m = DMat4::from_quat(r);
        m * DMat4::from_translation(-self.eye())
    }

    /// Projection matrix (camera → clip, wgpu depth range 0..1).
    pub fn projection(&self) -> DMat4 {
        let (n, f) = self.near_far();
        if self.is_ortho() {
            let h = self.half_height();
            let w = h * self.aspect();
            ortho_rh_zo(-w, w, -h, h, n, f)
        } else {
            perspective_rh_zo(self.fov_y, self.aspect(), n, f)
        }
    }

    /// View-projection matrix.
    pub fn view_proj(&self) -> DMat4 {
        self.projection() * self.view()
    }

    /// Projects a world point to viewport pixels (origin top-left) and
    /// depth; `None` when behind the camera.
    pub fn project(&self, p: DVec3) -> Option<(DVec2, f64)> {
        self.projector().project(p)
    }

    /// The projection of this view, computed once, for projecting many
    /// points (building the matrix per point dominated drawing large
    /// sketches).
    pub fn projector(&self) -> Projector {
        Projector {
            view_proj: self.view_proj(),
            viewport: self.viewport,
        }
    }
}

/// A camera's projection frozen for one frame (see [`Camera::projector`]).
#[derive(Clone, Copy, Debug)]
pub struct Projector {
    view_proj: DMat4,
    viewport: DVec2,
}

impl Projector {
    /// A number that changes whenever the projection does (to cache what
    /// was projected with it).
    pub fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for x in self.view_proj.to_cols_array() {
            x.to_bits().hash(&mut h);
        }
        self.viewport.x.to_bits().hash(&mut h);
        self.viewport.y.to_bits().hash(&mut h);
        h.finish()
    }

    /// Projects a world point to viewport pixels (origin top-left) and
    /// depth; `None` when behind the camera.
    #[inline]
    pub fn project(&self, p: DVec3) -> Option<(DVec2, f64)> {
        let c = self.view_proj * DVec4::new(p.x, p.y, p.z, 1.0);
        if c.w <= 1e-9 {
            return None;
        }
        let ndc = DVec3::new(c.x / c.w, c.y / c.w, c.z / c.w);
        let x = (ndc.x * 0.5 + 0.5) * self.viewport.x;
        let y = (1.0 - (ndc.y * 0.5 + 0.5)) * self.viewport.y;
        Some((DVec2::new(x, y), ndc.z))
    }
}

impl Camera {
    /// World-space ray through a viewport pixel.
    pub fn ray(&self, px: DVec2) -> Ray3 {
        let ndc = DVec2::new(
            px.x / self.viewport.x * 2.0 - 1.0,
            1.0 - px.y / self.viewport.y * 2.0,
        );
        if self.is_ortho() {
            let h = self.half_height();
            let w = h * self.aspect();
            let origin = self.eye() + self.right() * (ndc.x * w) + self.up() * (ndc.y * h)
                - self.forward() * self.distance * 10.0;
            Ray3::new(origin, self.forward())
        } else {
            let h = (self.fov_y / 2.0).tan();
            let dir = (self.forward()
                + self.right() * (ndc.x * h * self.aspect())
                + self.up() * (ndc.y * h))
                .normalize();
            Ray3::new(self.eye(), dir)
        }
    }

    /// World size of one pixel at the target distance.
    pub fn pixel_size(&self) -> f64 {
        2.0 * self.half_height() / self.viewport.y.max(1.0)
    }

    /// World size of one pixel at a given point.
    pub fn pixel_size_at(&self, p: DVec3) -> f64 {
        if self.is_ortho() {
            return self.pixel_size();
        }
        let depth = (p - self.eye()).dot(self.forward()).max(1e-6);
        2.0 * depth * (self.fov_y / 2.0).tan() / self.viewport.y.max(1.0)
    }

    /// Orbits by pixel deltas (turntable about world Z).
    pub fn orbit(&mut self, delta: DVec2) {
        self.transition = None;
        let yaw = DQuat::from_axis_angle(DVec3::Z, -delta.x * 0.008);
        let pitch = DQuat::from_axis_angle(self.right(), -delta.y * 0.008);
        self.rotation = (yaw * pitch * self.rotation).normalize();
    }

    /// Is the projection orthographic now (Orthographic, or Perspective
    /// with Ortho Faces looking along an axis)?
    pub fn is_ortho(&self) -> bool {
        self.ortho
            || (self.ortho_faces && {
                let f = self.forward();
                f.x.abs().max(f.y.abs()).max(f.z.abs()) > 1.0 - 1e-6
            })
    }

    /// Free Orbit: turns about the screen's own axes (the view can roll
    /// away from Z up), where [`Camera::orbit`] keeps Z up.
    pub fn orbit_free(&mut self, delta: DVec2) {
        self.transition = None;
        let yaw = DQuat::from_axis_angle(self.up(), -delta.x * 0.008);
        let pitch = DQuat::from_axis_angle(self.right(), -delta.y * 0.008);
        self.rotation = (yaw * pitch * self.rotation).normalize();
    }

    /// Zoom Window: frames the pixel rectangle `a`..`b` of the viewport.
    pub fn zoom_window(&mut self, a: DVec2, b: DVec2) {
        let (lo, hi) = (a.min(b), a.max(b));
        let size = hi - lo;
        if size.x < 4.0 || size.y < 4.0 {
            return;
        }
        self.transition = None;
        // Bring the window's centre to the middle, then zoom so the window
        // fills the view.
        let c = (lo + hi) * 0.5;
        let mid = self.viewport * 0.5;
        self.pan(mid - c);
        let factor = (self.viewport.x / size.x).min(self.viewport.y / size.y);
        self.zoom(factor, None);
    }

    /// Pans by pixel deltas.
    pub fn pan(&mut self, delta: DVec2) {
        self.transition = None;
        let s = self.pixel_size();
        self.target -= self.right() * (delta.x * s);
        self.target += self.up() * (delta.y * s);
    }

    /// Zooms by a factor (> 1 zooms in) keeping the point under `px` fixed.
    pub fn zoom(&mut self, factor: f64, px: Option<DVec2>) {
        self.transition = None;
        let factor = factor.clamp(0.05, 20.0);
        let before = px.map(|p| self.ray(p));
        let before_hit = before.map(|r| r.origin + r.dir * self.hit_distance(&r));
        self.distance = (self.distance / factor).clamp(1e-3, 1e7);
        if let (Some(p), Some(hit)) = (px, before_hit) {
            let after = self.ray(p);
            let after_hit = after.origin + after.dir * self.hit_distance(&after);
            self.target += hit - after_hit;
        }
    }

    /// Distance along a ray to the focal plane through the target.
    fn hit_distance(&self, r: &Ray3) -> f64 {
        let denom = r.dir.dot(self.forward());
        if denom.abs() < 1e-9 {
            return self.distance;
        }
        ((self.target - r.origin).dot(self.forward()) / denom).max(1e-6)
    }

    /// Target and distance that frame a bounding box whatever the
    /// orientation (see [`Self::fit`]); `None` for an empty box.
    pub fn framing(&self, min: DVec3, max: DVec3) -> Option<(DVec3, f64)> {
        if min.x > max.x || min.x.is_nan() || max.x.is_nan() {
            return None;
        }
        let center = (min + max) * 0.5;
        let radius = ((max - min).length() * 0.5).max(1.0);
        let h = (self.fov_y / 2.0).tan();
        let fit_h = radius / h;
        let fit_w = radius / (h * self.aspect());
        Some((center, fit_h.max(fit_w) * 1.1))
    }

    /// Frames a bounding box.
    pub fn fit(&mut self, min: DVec3, max: DVec3) {
        if let Some((target, distance)) = self.framing(min, max) {
            self.transition = None;
            self.target = target;
            self.distance = distance;
        }
    }

    /// Sets a standard view keeping the target and distance.
    pub fn set_standard_view(&mut self, v: StandardView) {
        let (forward, up) = v.axes();
        self.look_along(forward, up);
    }

    /// Orients the camera to look along `forward` with `up` on screen.
    pub fn look_along(&mut self, forward: DVec3, up: DVec3) {
        self.transition = None;
        self.rotation = view_rotation(forward, up);
    }

    /// Looks at a plane from its normal side with the plane's x axis to the
    /// right (sketch view).
    pub fn look_at_plane(&mut self, origin: DVec3, x: DVec3, normal: DVec3) {
        let up = normal.cross(x).normalize();
        let f = -normal.normalize();
        self.look_along(f, up);
        // Keep the current target projected onto the plane.
        let d = (self.target - origin).dot(normal);
        self.target -= normal * d;
    }
}

fn perspective_rh_zo(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let f = 1.0 / (fov_y / 2.0).tan();
    let r = far / (near - far);
    DMat4::from_cols(
        DVec4::new(f / aspect, 0.0, 0.0, 0.0),
        DVec4::new(0.0, f, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, -1.0),
        DVec4::new(0.0, 0.0, r * near, 0.0),
    )
}

fn ortho_rh_zo(left: f64, right: f64, bottom: f64, top: f64, near: f64, far: f64) -> DMat4 {
    let rcp_w = 1.0 / (right - left);
    let rcp_h = 1.0 / (top - bottom);
    let r = 1.0 / (near - far);
    DMat4::from_cols(
        DVec4::new(2.0 * rcp_w, 0.0, 0.0, 0.0),
        DVec4::new(0.0, 2.0 * rcp_h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, 0.0),
        DVec4::new(
            -(left + right) * rcp_w,
            -(top + bottom) * rcp_h,
            r * near,
            1.0,
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_and_unproject_agree() {
        let mut c = Camera {
            viewport: DVec2::new(640.0, 480.0),
            target: DVec3::new(10.0, 5.0, 2.0),
            distance: 100.0,
            ..Default::default()
        };
        for ortho in [false, true] {
            c.ortho = ortho;
            let p = DVec3::new(12.0, 3.0, 4.0);
            let (px, _) = c.project(p).unwrap();
            let ray = c.ray(px);
            // The ray passes through p.
            let t = (p - ray.origin).dot(ray.dir);
            let closest = ray.origin + ray.dir * t;
            assert!(
                closest.distance(p) < 1e-6,
                "ortho={ortho}: {closest:?} vs {p:?}"
            );
        }
    }

    #[test]
    fn standard_views_have_expected_axes() {
        let mut c = Camera::default();
        c.set_standard_view(StandardView::Top);
        assert!((c.forward() - DVec3::NEG_Z).length() < 1e-9);
        assert!((c.up() - DVec3::Y).length() < 1e-9);
        c.set_standard_view(StandardView::Front);
        assert!((c.forward() - DVec3::Y).length() < 1e-9);
        assert!((c.up() - DVec3::Z).length() < 1e-9);
        assert!((c.right() - DVec3::X).length() < 1e-9);
        // The bottom view is the model tipped towards the viewer: the front
        // at the top of the screen and +X still to the right.
        c.set_standard_view(StandardView::Bottom);
        assert!((c.forward() - DVec3::Z).length() < 1e-9);
        assert!((c.up() - DVec3::NEG_Y).length() < 1e-9);
        assert!((c.right() - DVec3::X).length() < 1e-9);
        for v in [StandardView::Right, StandardView::Back, StandardView::Left] {
            c.set_standard_view(v);
            assert!((c.up() - DVec3::Z).length() < 1e-9, "{v:?}");
            assert!((c.rotation.dot(v.rotation()).abs() - 1.0).abs() < 1e-12);
        }
    }

    #[test]
    fn view_rotation_handles_an_up_along_the_view() {
        // Up parallel to the view direction falls back to +Z (or +Y).
        let q = view_rotation(DVec3::X, DVec3::X);
        assert!(((q * DVec3::Y) - DVec3::Z).length() < 1e-9);
        let q = view_rotation(DVec3::NEG_Z, DVec3::Z);
        assert!(((q * DVec3::Y) - DVec3::Y).length() < 1e-9);
        // A slanted up is projected onto the screen plane.
        let q = view_rotation(DVec3::Y, DVec3::new(0.0, 1.0, 1.0));
        assert!(((q * DVec3::Y) - DVec3::Z).length() < 1e-9);
    }

    #[test]
    fn transitions_ease_from_the_start_to_the_goal() {
        let mut c = Camera::default();
        c.tick(10.0);
        let start = c.pose();
        let goal = Pose {
            target: DVec3::new(10.0, 0.0, 0.0),
            distance: start.distance * 4.0,
            rotation: StandardView::Top.rotation(),
        };
        c.animate_to(goal);
        assert!(c.is_animating());
        assert_eq!(c.goal(), goal);
        assert_eq!(c.pose(), start, "nothing moves before the next tick");
        // Halfway: the eased profile is at one half too.
        assert!(c.tick(10.0 + TRANSITION_SECONDS / 2.0));
        assert!((c.target.x - 5.0).abs() < 1e-9, "{:?}", c.target);
        assert!((c.distance - start.distance * 2.0).abs() < 1e-6 * start.distance);
        let half = start.rotation.slerp(goal.rotation, 0.5);
        assert!((c.rotation.dot(half).abs() - 1.0).abs() < 1e-12);
        assert!((c.rotation.length() - 1.0).abs() < 1e-12);
        // Slow at both ends.
        let mut probe = Camera::default();
        probe.tick(0.0);
        probe.animate_to(goal);
        probe.tick(TRANSITION_SECONDS * 0.1);
        assert!(probe.target.x < 10.0 * 0.1, "{:?}", probe.target);
        // Done after the duration, exactly at the goal.
        assert!(!c.tick(10.0 + TRANSITION_SECONDS + 1e-3));
        assert!(!c.is_animating());
        assert_eq!(c.pose(), goal);
    }

    #[test]
    fn moving_the_camera_ends_a_transition_where_it_is() {
        let mut c = Camera::default();
        c.tick(0.0);
        let goal = Pose {
            rotation: StandardView::Front.rotation(),
            ..c.pose()
        };
        // An orbit during the move.
        c.animate_to(goal);
        c.tick(0.1);
        c.orbit(DVec2::new(10.0, 0.0));
        assert!(!c.is_animating());
        let here = c.pose();
        c.tick(0.2);
        assert_eq!(c.pose(), here);
        // A field written directly (a remote command, a test).
        c.animate_to(goal);
        c.tick(0.25);
        c.target = DVec3::new(1.0, 2.0, 3.0);
        assert!(!c.tick(0.3));
        assert_eq!(c.target, DVec3::new(1.0, 2.0, 3.0));
        // An immediate view change.
        c.animate_to(goal);
        c.set_standard_view(StandardView::Top);
        assert!(!c.is_animating());
        assert_eq!(c.goal().rotation, StandardView::Top.rotation());
        // Asking for where the camera already is does not animate.
        c.animate_to(c.pose());
        assert!(!c.is_animating());
        // A finished transition lands on the goal.
        c.animate_to(goal);
        c.finish_transition();
        assert_eq!(c.pose(), goal);
    }

    #[test]
    fn framing_ignores_the_orientation() {
        let mut c = Camera::default();
        let (min, max) = (DVec3::splat(-10.0), DVec3::new(30.0, 10.0, 5.0));
        let a = c.framing(min, max).unwrap();
        c.set_standard_view(StandardView::Top);
        assert_eq!(c.framing(min, max), Some(a));
        c.fit(min, max);
        assert_eq!((c.target, c.distance), a);
        assert_eq!(c.framing(DVec3::ONE, DVec3::ZERO), None);
    }
}
