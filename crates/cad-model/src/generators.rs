//! Mechanical geometry generators: involute spur gears, ISO metric hex
//! bolts, nuts and washers, coil springs, and the sphere and torus
//! primitives. Each builds a sketch in the generator's frame and runs the
//! ordinary extrude / revolve / sweep, so the results carry the same
//! persistent names and validate like modelled bodies.

use crate::extrude::{ExtrudeParams, extrude};
use crate::revolve::{RevolveParams, revolve};
use crate::sweep::{SweepParams, sweep_along_curves};
use crate::{BoolOp, ModelError, ModelResult, boolean};
use cad_brep::Body;
use cad_geom::{Curve3, Nurbs};
use cad_math::{Frame, Point3, Tolerance, Vec2, Vec3};
use cad_sketch::{Profile, Sketch, extract_profiles};
use std::f64::consts::{PI, TAU};

/// The largest profile of a sketch (with its holes).
fn main_profile(sk: &Sketch, tol: &Tolerance) -> ModelResult<Profile> {
    extract_profiles(sk, tol)
        .into_iter()
        .max_by(|a, b| {
            let outer = |p: &Profile| cad_math::predicates::polygon_area(p.outer_polygon()).abs();
            outer(a).total_cmp(&outer(b))
        })
        .ok_or_else(|| ModelError::InvalidProfile("the generated sketch has no profile".into()))
}

// ---------------------------------------------------------------------
// Spur gear
// ---------------------------------------------------------------------

/// An involute spur gear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GearParams {
    /// Module (pitch diameter / teeth), mm.
    pub module: f64,
    /// Number of teeth.
    pub teeth: usize,
    /// Pressure angle, radians (20° is standard).
    pub pressure_angle: f64,
    /// Face width, mm.
    pub thickness: f64,
    /// Bore diameter, mm (0: none).
    pub bore: f64,
}

impl GearParams {
    /// Pitch radius.
    pub fn pitch_radius(&self) -> f64 {
        self.module * self.teeth as f64 / 2.0
    }
    /// Outside (addendum) radius.
    pub fn outside_radius(&self) -> f64 {
        self.pitch_radius() + self.module
    }
    /// Root (dedendum) radius.
    pub fn root_radius(&self) -> f64 {
        self.pitch_radius() - 1.25 * self.module
    }
    /// Base circle radius.
    pub fn base_radius(&self) -> f64 {
        self.pitch_radius() * self.pressure_angle.cos()
    }
}

/// `x > 0` (false for NaN).
fn positive(x: f64) -> bool {
    x > 0.0
}

fn inv(a: f64) -> f64 {
    a.tan() - a
}

/// The gear's profile: involute flanks (fit splines), tip and root arcs,
/// radial lines below the base circle, and the bore.
pub fn gear_sketch(p: &GearParams) -> ModelResult<Sketch> {
    if p.teeth < 6 || p.teeth > 400 {
        return Err(ModelError::Degenerate("a gear has 6 to 400 teeth".into()));
    }
    if !positive(p.module) || !(positive(p.pressure_angle) && p.pressure_angle < 0.6) {
        return Err(ModelError::Degenerate(
            "the module must be positive and the pressure angle below 34°".into(),
        ));
    }
    let z = p.teeth as f64;
    let (rp, rb, rf) = (p.pitch_radius(), p.base_radius(), p.root_radius());
    // Half the tooth's angular width at radius r (measured at the centre).
    let half =
        |r: f64| PI / (2.0 * z) + inv(p.pressure_angle) - inv((rb / r).clamp(-1.0, 1.0).acos());
    // A pointed tooth stops where its flanks meet.
    let mut ra = p.outside_radius();
    while half(ra) <= 1e-3 && ra > rp {
        ra -= p.module * 0.01;
    }
    let r0 = rb.max(rf);
    if half(r0) >= PI / z {
        return Err(ModelError::Degenerate(
            "the teeth overlap at the root; use fewer teeth or a smaller pressure angle".into(),
        ));
    }
    if p.bore > 0.0 && p.bore / 2.0 >= rf - 0.5 * p.module {
        return Err(ModelError::Degenerate(
            "the bore cuts into the teeth".into(),
        ));
    }
    let polar = |r: f64, a: f64| Vec2::new(r * a.cos(), r * a.sin());
    let mut sk = Sketch::new();
    let n = 9;
    let radii: Vec<f64> = (0..n)
        .map(|i| r0 + (ra - r0) * (i as f64 / (n - 1) as f64))
        .collect();
    for k in 0..p.teeth {
        let c = TAU * k as f64 / z;
        // Right flank (below the tooth's centre line) outwards, tip arc,
        // left flank inwards.
        let right: Vec<Vec2> = radii.iter().map(|&r| polar(r, c - half(r))).collect();
        let left: Vec<Vec2> = radii.iter().map(|&r| polar(r, c + half(r))).collect();
        sk.add_spline(&right, false);
        sk.add_spline(&left, false);
        sk.add_arc(Vec2::ZERO, polar(ra, c - half(ra)), polar(ra, c + half(ra)));
        if rf < r0 {
            sk.add_line(polar(rf, c - half(r0)), polar(r0, c - half(r0)));
            sk.add_line(polar(rf, c + half(r0)), polar(r0, c + half(r0)));
        }
        // Root arc to the next tooth.
        let next = TAU * (k + 1) as f64 / z;
        let root = if rf < r0 { rf } else { r0 };
        sk.add_arc(
            Vec2::ZERO,
            polar(root, c + half(r0)),
            polar(root, next - half(r0)),
        );
    }
    if p.bore > 0.0 {
        sk.add_circle(Vec2::ZERO, p.bore / 2.0);
    }
    Ok(sk)
}

/// A spur gear in `frame` (axis along `frame.z`, face width along it).
pub fn spur_gear(frame: &Frame, p: &GearParams, feature: u32, tol: Tolerance) -> ModelResult<Body> {
    if !positive(p.thickness) {
        return Err(ModelError::Degenerate("the gear needs a thickness".into()));
    }
    let sk = gear_sketch(p)?;
    let profile = main_profile(&sk, &tol)?;
    extrude(
        &profile,
        frame,
        &ExtrudeParams::distance(p.thickness),
        feature,
        tol,
    )
}

// ---------------------------------------------------------------------
// ISO metric fasteners
// ---------------------------------------------------------------------

/// Dimensions of an ISO metric coarse size (ISO 4017 bolts, ISO 4032 nuts,
/// ISO 7089 washers), mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoSize {
    /// Name ("M8").
    pub name: &'static str,
    /// Nominal diameter.
    pub d: f64,
    /// Thread pitch.
    pub pitch: f64,
    /// Width across flats.
    pub across_flats: f64,
    /// Bolt head height.
    pub head: f64,
    /// Nut height.
    pub nut: f64,
    /// Washer inner diameter.
    pub washer_inner: f64,
    /// Washer outer diameter.
    pub washer_outer: f64,
    /// Washer thickness.
    pub washer_thickness: f64,
}

/// The ISO metric sizes DeuteriumCAD knows.
pub const ISO_SIZES: &[IsoSize] = &[
    iso("M3", 3.0, 0.5, 5.5, 2.0, 2.4, 3.2, 7.0, 0.5),
    iso("M4", 4.0, 0.7, 7.0, 2.8, 3.2, 4.3, 9.0, 0.8),
    iso("M5", 5.0, 0.8, 8.0, 3.5, 4.7, 5.3, 10.0, 1.0),
    iso("M6", 6.0, 1.0, 10.0, 4.0, 5.2, 6.4, 12.0, 1.6),
    iso("M8", 8.0, 1.25, 13.0, 5.3, 6.8, 8.4, 16.0, 1.6),
    iso("M10", 10.0, 1.5, 16.0, 6.4, 8.4, 10.5, 20.0, 2.0),
    iso("M12", 12.0, 1.75, 18.0, 7.5, 10.8, 13.0, 24.0, 2.5),
    iso("M16", 16.0, 2.0, 24.0, 10.0, 14.8, 17.0, 30.0, 3.0),
    iso("M20", 20.0, 2.5, 30.0, 12.5, 18.0, 21.0, 37.0, 3.0),
    iso("M24", 24.0, 3.0, 36.0, 15.0, 21.5, 25.0, 44.0, 4.0),
];

#[allow(clippy::too_many_arguments)]
const fn iso(
    name: &'static str,
    d: f64,
    pitch: f64,
    across_flats: f64,
    head: f64,
    nut: f64,
    washer_inner: f64,
    washer_outer: f64,
    washer_thickness: f64,
) -> IsoSize {
    IsoSize {
        name,
        d,
        pitch,
        across_flats,
        head,
        nut,
        washer_inner,
        washer_outer,
        washer_thickness,
    }
}

/// An ISO size by name ("M8", case-insensitive).
pub fn iso_size(name: &str) -> Option<&'static IsoSize> {
    ISO_SIZES
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name.trim()))
}

/// What fastener to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FastenerKind {
    /// Hex head bolt (ISO 4017), shank `length` along the axis.
    Bolt,
    /// Hex nut (ISO 4032), bore at the thread's minor diameter.
    Nut,
    /// Plain washer (ISO 7089).
    Washer,
}

fn hexagon(sk: &mut Sketch, across_flats: f64) {
    let r = across_flats / 3f64.sqrt();
    let pts: Vec<Vec2> = (0..6)
        .map(|i| {
            let a = PI / 6.0 + TAU * i as f64 / 6.0;
            Vec2::new(r * a.cos(), r * a.sin())
        })
        .collect();
    sk.add_polyline(&pts, true);
}

/// A fastener in `frame`: its bearing face (under the head, under the nut,
/// the washer's underside) on the frame's plane, the shank along +z.
pub fn fastener(
    frame: &Frame,
    kind: FastenerKind,
    size: &IsoSize,
    length: f64,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    match kind {
        FastenerKind::Bolt => {
            if !positive(length) {
                return Err(ModelError::Degenerate("the bolt needs a length".into()));
            }
            let mut head = Sketch::new();
            hexagon(&mut head, size.across_flats);
            let head = extrude(
                &main_profile(&head, &tol)?,
                frame,
                &ExtrudeParams {
                    start: -size.head,
                    end: 0.0,
                },
                feature,
                tol,
            )?;
            let mut shank = Sketch::new();
            shank.add_circle(Vec2::ZERO, size.d / 2.0);
            let shank = extrude(
                &main_profile(&shank, &tol)?,
                frame,
                &ExtrudeParams::distance(length),
                feature,
                tol,
            )?;
            boolean(&head, &shank, BoolOp::Union, feature)
        }
        FastenerKind::Nut => {
            let mut sk = Sketch::new();
            hexagon(&mut sk, size.across_flats);
            sk.add_circle(Vec2::ZERO, (size.d - 1.0825 * size.pitch) / 2.0);
            extrude(
                &main_profile(&sk, &tol)?,
                frame,
                &ExtrudeParams::distance(size.nut),
                feature,
                tol,
            )
        }
        FastenerKind::Washer => {
            let mut sk = Sketch::new();
            sk.add_circle(Vec2::ZERO, size.washer_outer / 2.0);
            sk.add_circle(Vec2::ZERO, size.washer_inner / 2.0);
            extrude(
                &main_profile(&sk, &tol)?,
                frame,
                &ExtrudeParams::distance(size.washer_thickness),
                feature,
                tol,
            )
        }
    }
}

// ---------------------------------------------------------------------
// Coil, sphere, torus
// ---------------------------------------------------------------------

/// A helical coil (spring) of round section about `frame.z`, starting on
/// `frame.x`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoilParams {
    /// Coil diameter (centre line), mm.
    pub diameter: f64,
    /// Rise per turn, mm.
    pub pitch: f64,
    /// Number of turns (fractions allowed).
    pub turns: f64,
    /// Section (wire) diameter, mm.
    pub section: f64,
}

/// The helix of a coil as a cubic B-spline in the frame (parameter: the
/// angle, radians).
pub fn helix(frame: &Frame, radius: f64, pitch: f64, turns: f64) -> ModelResult<Nurbs> {
    let total = TAU * turns;
    let n = ((turns * 32.0).ceil() as usize).max(8) + 1;
    let ts: Vec<f64> = (0..n).map(|i| total * i as f64 / (n - 1) as f64).collect();
    let pts: Vec<Point3> = ts
        .iter()
        .map(|&t| {
            frame.origin
                + frame.x * (radius * t.cos())
                + frame.y * (radius * t.sin())
                + frame.z * (pitch * t / TAU)
        })
        .collect();
    Nurbs::interpolate_with_params(&pts, &ts, 3)
        .map_err(|e| ModelError::Degenerate(format!("cannot build the helix: {e}")))
}

/// A coil spring: a circle swept along a helix.
pub fn coil(frame: &Frame, p: &CoilParams, feature: u32, tol: Tolerance) -> ModelResult<Body> {
    let r = p.diameter / 2.0;
    if !(positive(p.section) && r > p.section / 2.0 && positive(p.turns)) {
        return Err(ModelError::Degenerate(
            "a coil needs turns and a section smaller than its diameter".into(),
        ));
    }
    if p.pitch.abs() < p.section && p.turns > 1.0 {
        return Err(ModelError::Degenerate(
            "the pitch is smaller than the section: the turns would touch".into(),
        ));
    }
    let path = helix(frame, r, p.pitch, p.turns)?;
    let iv = path.domain();
    let start = path.eval(iv.t0);
    let t0 = path.deriv(iv.t0).normalize();
    let x = frame.x;
    let profile_frame = Frame {
        origin: start,
        x,
        y: t0.cross(x),
        z: t0,
    };
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::ZERO, p.section / 2.0);
    let profile = main_profile(&sk, &tol)?;
    let loops: Vec<&[cad_sketch::ProfileSegment]> = profile.loops().map(|l| l.as_slice()).collect();
    sweep_along_curves(
        &loops,
        &profile_frame,
        &[(Curve3::BSpline(path), iv)],
        &SweepParams::default(),
        true,
        feature,
        tol,
    )
}

/// A sphere: a half disc revolved.
pub fn sphere(center: Point3, radius: f64, feature: u32, tol: Tolerance) -> ModelResult<Body> {
    if !positive(radius) {
        return Err(ModelError::Degenerate("the radius must be positive".into()));
    }
    let mut sk = Sketch::new();
    sk.add_arc(Vec2::ZERO, Vec2::new(0.0, -radius), Vec2::new(0.0, radius));
    sk.add_line(Vec2::new(0.0, radius), Vec2::new(0.0, -radius));
    let frame = Frame {
        origin: center,
        x: Vec3::X,
        y: Vec3::Z,
        z: -Vec3::Y,
    };
    revolve(
        &main_profile(&sk, &tol)?,
        &frame,
        &RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: TAU,
        },
        feature,
        tol,
    )
}

/// A torus about `frame.z`.
pub fn torus(
    frame: &Frame,
    major: f64,
    minor: f64,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    if !(positive(minor) && major > minor) {
        return Err(ModelError::Degenerate(
            "the major radius must exceed the minor one".into(),
        ));
    }
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::new(major, 0.0), minor);
    // Sketch plane through the axis: sketch x radial, sketch y the axis.
    let plane = Frame {
        origin: frame.origin,
        x: frame.x,
        y: frame.z,
        z: frame.x.cross(frame.z),
    };
    revolve(
        &main_profile(&sk, &tol)?,
        &plane,
        &RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: TAU,
        },
        feature,
        tol,
    )
}
