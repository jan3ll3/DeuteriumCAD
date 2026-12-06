//! Shell of revolved bodies and of bodies extruded from splines, against
//! analytic or numerically integrated volumes.

use super::*;
use crate::revolve::{RevolveParams, revolve};
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate_with_cache;
use cad_brep::validate;
use cad_geom::TessTol;
use cad_math::{Tolerance, Vec2};
use cad_sketch::{Profile, Sketch, extract_profiles};
use std::f64::consts::{PI, TAU};

const T: f64 = 2.2;

fn profile(sk: &Sketch) -> Profile {
    let mut profiles = extract_profiles(sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1, "one region");
    profiles.remove(0)
}

fn revolved(p: &Profile, axis_dir: Vec2) -> Body {
    revolve(
        p,
        &Frame::IDENTITY,
        &RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir,
            angle: TAU,
        },
        1,
        Tolerance::default(),
    )
    .unwrap()
}

/// The valid body's volume from a fine tessellation.
fn volume(b: &Body) -> f64 {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    let size = b.bbox().size().max_element();
    let tess = TessTol {
        chord: (size * 2e-5).max(1e-4),
        angle: 2f64.to_radians(),
        max_len: 0.0,
    };
    let (mesh, _) = tessellate_with_cache(b, &tess);
    let v = mass_props(&mesh).volume;
    assert!(v > 0.0, "volume {v}");
    v
}

fn close(what: &str, a: f64, b: f64, rel: f64) {
    assert!(
        (a - b).abs() <= rel * b.abs(),
        "{what}: {a} vs {b} ({:.2e})",
        (a - b).abs() / b.abs()
    );
}

/// The planar face whose outward normal is `n`.
fn plane_face(b: &Body, n: Vec3) -> FaceId {
    b.faces
        .iter()
        .find(|(f, face)| {
            let Surface::Plane(pl) = &face.surface else {
                return false;
            };
            let (u, v) = face.surface.closest_point(pl.frame.origin);
            b.face_normal_at(*f, Vec2::new(u, v)).dot(n) > 0.999
        })
        .map(|(f, _)| f)
        .unwrap_or_else(|| panic!("no planar face along {n:?}"))
}

/// Shells `b` every way (inside and outside, open at `open` and closed)
/// and compares with `want(direction, open)`.
fn check_all(
    what: &str,
    b: &Body,
    open: &[FaceId],
    rel: f64,
    want: impl Fn(ShellDirection, bool) -> f64,
) {
    for dir in [ShellDirection::Inside, ShellDirection::Outside] {
        for faces in [open, &[]] {
            let label = format!("{what} {dir:?} open {}", faces.len());
            let s = shell(b, faces, T, dir, 2).unwrap_or_else(|e| panic!("{label}: {e}"));
            close(&label, volume(&s), want(dir, !faces.is_empty()), rel);
        }
    }
}

// ---------------------------------------------------------------------
// Analytic revolutions
// ---------------------------------------------------------------------

/// The body of revolution of the region under `r(y)` for `y` in `[a, b]`
/// about the `y` axis: `π ∫ r² dy` (Simpson).
fn turned(r: impl Fn(f64) -> f64, a: f64, b: f64) -> f64 {
    let n = 20_000;
    let h = (b - a) / n as f64;
    let mut s = 0.0;
    for i in 0..=n {
        let y = a + h * i as f64;
        let w = if i == 0 || i == n {
            1.0
        } else if i % 2 == 1 {
            4.0
        } else {
            2.0
        };
        s += w * r(y).powi(2);
    }
    PI * s * h / 3.0
}

#[test]
fn shell_a_revolved_rectangle() {
    // A cylinder r 20, 50 high, turned about y from the rectangle.
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(20.0, 50.0));
    let b = revolved(&profile(&sk), Vec2::Y);
    // The profile edges of the end discs and of the axis are on no face.
    assert!(b.edges.iter().all(|(_, e)| !e.coedges.is_empty()));
    let top = plane_face(&b, Vec3::Y);
    let cyl = |r: f64, h: f64| PI * r * r * h;
    let solid = cyl(20.0, 50.0);
    check_all(
        "revolved rectangle",
        &b,
        &[top],
        1e-3,
        |dir, open| match dir {
            ShellDirection::Inside => {
                solid - cyl(20.0 - T, 50.0 - T * if open { 1.0 } else { 2.0 })
            }
            ShellDirection::Outside => {
                cyl(20.0 + T, 50.0 + T * if open { 1.0 } else { 2.0 }) - solid
            }
        },
    );
}

/// The revolved rectangle as Revolve made it before: the profile edge of
/// the bottom disc left on no face. Shell (through Tweak) trimmed that
/// wire again on its old line while its rim vertex moved 2.2 up with the
/// disc (`VertexOffCurve`, 2.2); a wire is not part of the solid and is
/// dropped.
#[test]
fn shell_drops_a_wire_edge_left_on_the_solid() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(20.0, 50.0));
    let mut b = revolved(&profile(&sk), Vec2::Y);
    let rim_at = Point3::new(20.0, 0.0, 0.0);
    let rim = b
        .vertices
        .iter()
        .find(|(_, v)| v.point.distance(rim_at) < 1e-9)
        .map(|(id, _)| id)
        .unwrap();
    let axis = b.add_vertex(Point3::ZERO, cad_brep::TopoName::new(1, 900));
    b.add_edge(
        Curve3::line_through(Point3::ZERO, rim_at).unwrap(),
        Interval::new(0.0, 20.0),
        axis,
        rim,
        cad_brep::TopoName::new(1, 901),
    );
    assert!(validate(&b).is_empty());
    let top = plane_face(&b, Vec3::Y);
    for dir in [ShellDirection::Inside, ShellDirection::Outside] {
        let s = shell(&b, &[top], T, dir, 2).unwrap();
        assert!(s.edges.iter().all(|(_, e)| !e.coedges.is_empty()));
        let want = match dir {
            ShellDirection::Inside => PI * (400.0 * 50.0 - (20.0 - T).powi(2) * (50.0 - T)),
            ShellDirection::Outside => PI * ((20.0 + T).powi(2) * (50.0 + T) - 400.0 * 50.0),
        };
        close(&format!("wire {dir:?}"), volume(&s), want, 1e-3);
    }
}

#[test]
fn shell_a_revolved_frustum_and_cone() {
    // A frustum: r 20 at y = 0 to r 10 at y = 40.
    let mut sk = Sketch::new();
    let p = [
        Vec2::new(0.0, 0.0),
        Vec2::new(20.0, 0.0),
        Vec2::new(10.0, 40.0),
        Vec2::new(0.0, 40.0),
    ];
    for i in 0..4 {
        sk.add_line(p[i], p[(i + 1) % 4]);
    }
    let b = revolved(&profile(&sk), Vec2::Y);
    let top = plane_face(&b, Vec3::Y);
    // The side moved by d along its normal: r(y) - d·√(1 + 1/16).
    let r = |y: f64, d: f64| 20.0 - y / 4.0 + d * (1.0 + 1.0 / 16.0f64).sqrt();
    let solid = turned(|y| r(y, 0.0), 0.0, 40.0);
    check_all(
        "revolved frustum",
        &b,
        &[top],
        1e-3,
        |dir, open| match dir {
            ShellDirection::Inside => {
                solid - turned(|y| r(y, -T), T, if open { 40.0 } else { 40.0 - T })
            }
            ShellDirection::Outside => {
                turned(|y| r(y, T), -T, if open { 40.0 } else { 40.0 + T }) - solid
            }
        },
    );
    // A cone to a point on the axis (a pole): r 20 at y = 0, apex at y = 40.
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0));
    sk.add_line(Vec2::new(20.0, 0.0), Vec2::new(0.0, 40.0));
    sk.add_line(Vec2::new(0.0, 40.0), Vec2::new(0.0, 0.0));
    let b = revolved(&profile(&sk), Vec2::Y);
    let bottom = plane_face(&b, -Vec3::Y);
    // The side offset by d: the same cone with its apex d / sin α further
    // along the axis (tan α = 1/2, α between the axis and the side).
    let sin_a = 1.0 / 5f64.sqrt();
    let cone = |d: f64, y0: f64| {
        let apex = 40.0 + d / sin_a;
        let h = apex - y0;
        PI * (h / 2.0).powi(2) * h / 3.0
    };
    let solid = cone(0.0, 0.0);
    check_all(
        "revolved cone",
        &b,
        &[bottom],
        1e-3,
        |dir, open| match dir {
            ShellDirection::Inside => solid - cone(-T, if open { 0.0 } else { T }),
            ShellDirection::Outside => cone(T, if open { 0.0 } else { -T }) - solid,
        },
    );
}

#[test]
fn shell_a_revolved_arc_profile_and_a_torus() {
    // A barrel: discs r 20 at y = 0 and 40 and the arc through (30, 20),
    // centre (5, 20), radius 25 (a torus).
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0));
    sk.add_arc_through(
        Vec2::new(20.0, 0.0),
        Vec2::new(30.0, 20.0),
        Vec2::new(20.0, 40.0),
    )
    .unwrap();
    sk.add_line(Vec2::new(20.0, 40.0), Vec2::new(0.0, 40.0));
    sk.add_line(Vec2::new(0.0, 40.0), Vec2::new(0.0, 0.0));
    let b = revolved(&profile(&sk), Vec2::Y);
    assert!(
        b.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Torus(_)))
    );
    let top = plane_face(&b, Vec3::Y);
    let r = |y: f64, d: f64| 5.0 + ((25.0 + d).powi(2) - (y - 20.0).powi(2)).sqrt();
    let solid = turned(|y| r(y, 0.0), 0.0, 40.0);
    check_all("revolved arc", &b, &[top], 1e-3, |dir, open| match dir {
        ShellDirection::Inside => {
            solid - turned(|y| r(y, -T), T, if open { 40.0 } else { 40.0 - T })
        }
        ShellDirection::Outside => {
            turned(|y| r(y, T), -T, if open { 40.0 } else { 40.0 + T }) - solid
        }
    });
    // A ring torus from a circle: major radius 30, minor 6; closed only
    // (it has one face).
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::new(30.0, 0.0), 6.0);
    let b = revolved(&profile(&sk), Vec2::Y);
    let torus = |r: f64| 2.0 * PI * PI * 30.0 * r * r;
    for (dir, want) in [
        (ShellDirection::Inside, torus(6.0) - torus(6.0 - T)),
        (ShellDirection::Outside, torus(6.0 + T) - torus(6.0)),
    ] {
        let s = shell(&b, &[], T, dir, 2).unwrap_or_else(|e| panic!("torus {dir:?}: {e}"));
        close(&format!("torus {dir:?}"), volume(&s), want, 1e-3);
    }
}

// ---------------------------------------------------------------------
// Profiles turned about x with a wall of lines, arcs or a spline
// ---------------------------------------------------------------------

/// The wall of a profile turned about x: the segments off the axis that
/// are not end discs, sampled in order of x, each point with the wall's
/// normal away from the axis.
fn wall(p: &Profile) -> Vec<(Vec2, Vec2)> {
    let mut segs: Vec<_> = p
        .outer
        .iter()
        .filter(|s| {
            let (a, b) = (s.start(), s.end());
            (a.x - b.x).abs() > 1e-9 && (a.y.abs() > 1e-9 || b.y.abs() > 1e-9)
        })
        .collect();
    segs.sort_by(|a, b| {
        let x = |s: &&cad_sketch::ProfileSegment| s.start().x.min(s.end().x);
        x(a).total_cmp(&x(b))
    });
    let mut out = Vec::new();
    for s in segs {
        let n = 4000;
        let mut pts: Vec<(Vec2, Vec2)> = (0..=n)
            .map(|k| {
                let t = s.interval.lerp(k as f64 / n as f64);
                let d = s.curve.deriv(t).normalize();
                let nrm = Vec2::new(-d.y, d.x);
                (s.curve.eval(t), if nrm.y < 0.0 { -nrm } else { nrm })
            })
            .collect();
        if pts[0].0.x > pts[n].0.x {
            pts.reverse();
        }
        out.extend(pts);
    }
    out
}

/// `π ∫ r² dx` over `[a, b]` under the wall moved `d` along its normal
/// (continued along its end tangents past its ends).
fn turned_wall(wall: &[(Vec2, Vec2)], d: f64, a: f64, b: f64) -> f64 {
    let mut q: Vec<Vec2> = wall.iter().map(|(p, n)| *p + *n * d).collect();
    let n = q.len();
    let reach =
        |p: Vec2, towards: Vec2, x: f64| p + (towards - p) * ((x - p.x) / (towards.x - p.x));
    let (first, last) = (
        reach(q[0], q[1], a - 10.0),
        reach(q[n - 1], q[n - 2], b + 10.0),
    );
    q.insert(0, first);
    q.push(last);
    let mut v = 0.0;
    for w in q.windows(2) {
        let (p0, p1) = (w[0], w[1]);
        let (x0, x1) = (p0.x.max(a), p1.x.min(b));
        if x1 <= x0 || p1.x <= p0.x {
            continue;
        }
        let r = |x: f64| p0.y + (p1.y - p0.y) * (x - p0.x) / (p1.x - p0.x);
        let (r0, r1) = (r(x0), r(x1));
        v += (x1 - x0) * (r0 * r0 + r0 * r1 + r1 * r1) / 3.0;
    }
    PI * v
}

/// Shells a profile turned about x with end discs at `x = a` and `x = b`
/// every way (open at none, either or both ends, inside and outside) and
/// compares with the wall's offsets turned.
fn check_turned_about_x(what: &str, sk: &Sketch, a: f64, b: f64, rel: f64) {
    let p = profile(sk);
    let body = revolved(&p, Vec2::X);
    let w = wall(&p);
    let ends = [plane_face(&body, -Vec3::X), plane_face(&body, Vec3::X)];
    let solid = turned_wall(&w, 0.0, a, b);
    close(&format!("{what} solid"), volume(&body), solid, rel);
    for dir in [ShellDirection::Inside, ShellDirection::Outside] {
        for (open_a, open_b) in [(true, true), (true, false), (false, true), (false, false)] {
            let open: Vec<FaceId> = [(open_a, ends[0]), (open_b, ends[1])]
                .into_iter()
                .filter_map(|(o, f)| o.then_some(f))
                .collect();
            let label = format!("{what} {dir:?} open {open_a} {open_b}");
            let s = shell(&body, &open, T, dir, 2).unwrap_or_else(|e| panic!("{label}: {e}"));
            let end = |open: bool, x: f64, inward: f64| if open { x } else { x + inward };
            let want = match dir {
                ShellDirection::Inside => {
                    solid - turned_wall(&w, -T, end(open_a, a, T), end(open_b, b, -T))
                }
                ShellDirection::Outside => {
                    turned_wall(&w, T, end(open_a, a, -T), end(open_b, b, T)) - solid
                }
            };
            close(&label, volume(&s), want, rel);
        }
    }
}

/// The hair dryer's barrel profile: lines with R15 tangent arcs at the two
/// upper corners (cones, tori and a cylinder meeting smoothly, turned
/// about x).
fn barrel_sketch() -> Sketch {
    let mut sk = Sketch::new();
    let pts = [
        Vec2::new(-75.0, 0.0),
        Vec2::new(-75.0, 33.0),
        Vec2::new(-50.0, 38.0),
        Vec2::new(60.0, 38.0),
        Vec2::new(95.0, 35.0),
        Vec2::new(95.0, 0.0),
    ];
    let lines: Vec<_> = (0..6)
        .map(|i| sk.add_line(pts[i], pts[(i + 1) % 6]))
        .collect();
    for (a, b) in [(1, 2), (2, 3)] {
        cad_sketch::modify::fillet(
            &mut sk,
            lines[a],
            lines[b],
            15.0,
            &[],
            &Tolerance::default(),
        )
        .unwrap();
    }
    sk
}

/// The hair dryer's first barrel profile: a spline wall between two discs
/// (a B-spline surface of revolution with a seam, turned about x).
fn spline_barrel_sketch() -> Sketch {
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(-75.0, 0.0), Vec2::new(-75.0, 33.0));
    let fit = [
        Vec2::new(-75.0, 33.0),
        Vec2::new(-55.0, 36.5),
        Vec2::new(0.0, 38.0),
        Vec2::new(60.0, 37.5),
        Vec2::new(95.0, 35.0),
    ];
    sk.add_spline_fit(&fit, false, 3).unwrap();
    sk.add_line(Vec2::new(95.0, 35.0), Vec2::new(95.0, 0.0));
    sk.add_line(Vec2::new(95.0, 0.0), Vec2::new(-75.0, 0.0));
    sk
}

#[test]
fn shell_the_hair_dryer_barrel() {
    check_turned_about_x("barrel", &barrel_sketch(), -75.0, 95.0, 1e-3);
}

#[test]
fn shell_a_revolved_spline() {
    check_turned_about_x(
        "revolved spline",
        &spline_barrel_sketch(),
        -75.0,
        95.0,
        5e-3,
    );
}

// ---------------------------------------------------------------------
// A closed spline extruded
// ---------------------------------------------------------------------

/// The area inside the profile's outline moved `d` along its outward
/// normal (Green's theorem on dense samples).
fn offset_area(p: &Profile, d: f64) -> f64 {
    let mut q: Vec<Vec2> = Vec::new();
    for s in &p.outer {
        let n = 8000;
        for k in 0..n {
            let mut f = k as f64 / n as f64;
            if s.reversed {
                f = 1.0 - f;
            }
            let t = s.interval.lerp(f);
            let mut tan = s.curve.deriv(t).normalize();
            if s.reversed {
                tan = -tan;
            }
            q.push(s.curve.eval(t) + Vec2::new(tan.y, -tan.x) * d);
        }
    }
    let n = q.len();
    let twice: f64 = (0..n).map(|i| q[i].perp_dot(q[(i + 1) % n])).sum();
    // Counter-clockwise: the right of the tangent is outward.
    assert!(twice > 0.0, "the outline runs clockwise");
    twice / 2.0
}

#[test]
fn shell_an_extruded_closed_spline() {
    let mut sk = Sketch::new();
    let fit = [
        Vec2::new(0.0, 0.0),
        Vec2::new(30.0, 5.0),
        Vec2::new(40.0, 30.0),
        Vec2::new(10.0, 40.0),
        Vec2::new(-10.0, 20.0),
    ];
    sk.add_spline_fit(&fit, true, 3).unwrap();
    let p = profile(&sk);
    let h = 30.0;
    let b = crate::extrude(
        &p,
        &Frame::IDENTITY,
        &crate::ExtrudeParams::distance(h),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let top = plane_face(&b, Vec3::Z);
    let solid = offset_area(&p, 0.0) * h;
    close("extruded spline solid", volume(&b), solid, 1e-3);
    let (inner, outer) = (offset_area(&p, -T), offset_area(&p, T));
    check_all("extruded spline", &b, &[top], 5e-3, |dir, open| {
        let ends = if open { 1.0 } else { 2.0 };
        match dir {
            ShellDirection::Inside => solid - inner * (h - T * ends),
            ShellDirection::Outside => outer * (h + T * ends) - solid,
        }
    });
}

// ---------------------------------------------------------------------
// The hair dryer's housing: the barrel joined to a handle
// ---------------------------------------------------------------------

/// A handle outline given in world `(x, z)` on the ZX plane (the sketch's
/// x is world z, its y world x, the normal +y), 30 thick about it.
fn handle_from(sk: impl FnOnce(&[Vec2]) -> Sketch, xz: &[(f64, f64)]) -> Body {
    let frame = Frame {
        origin: Point3::ZERO,
        x: Vec3::Z,
        y: Vec3::X,
        z: Vec3::Y,
    };
    let pts: Vec<Vec2> = xz.iter().map(|&(x, z)| Vec2::new(z, x)).collect();
    crate::extrude(
        &profile(&sk(&pts)),
        &frame,
        &crate::ExtrudeParams::symmetric(30.0),
        3,
        Tolerance::default(),
    )
    .unwrap()
}

/// The hair dryer's handle: a tapered outline with R12 lower corners, its
/// top inside the barrel.
fn handle() -> Body {
    let xz = [(2.0, -5.0), (-26.0, -150.0), (-66.0, -150.0), (-42.0, -5.0)];
    handle_from(
        |pts| {
            let mut sk = Sketch::new();
            let lines: Vec<_> = (0..4)
                .map(|i| sk.add_line(pts[i], pts[(i + 1) % 4]))
                .collect();
            for (a, b) in [(0, 1), (1, 2)] {
                cad_sketch::modify::fillet(
                    &mut sk,
                    lines[a],
                    lines[b],
                    12.0,
                    &[],
                    &Tolerance::default(),
                )
                .unwrap();
            }
            sk
        },
        &xz,
    )
}

/// `b` with every face but `keep` moved `d` along its outward normal.
fn offset_all_but(b: &Body, keep: &[FaceId], d: f64) -> Body {
    let mut map = BTreeMap::new();
    for f in b.faces.ids() {
        if !keep.contains(&f) {
            map.insert(f, (offset_surface(b, f, d).unwrap(), b.faces[f].same_sense));
        }
    }
    tweak(b, &map, 9).unwrap()
}

/// The barrel and handle joined (the junction runs over the barrel's
/// cylinder next to a tangent torus), shelled with the barrel's ends open
/// and closed, inside and outside. The wall's other side is the union of
/// the barrel's and the handle's own offsets (the junction is a concave
/// edge from outside, where the offset faces of the union cross just as
/// those of the two bodies do), joined by a boolean here.
///
/// Outside by 2.2 the rear junction moves 1.5 past the cylinder's edge
/// onto the torus: the faces would have to be rearranged, which Shell
/// refuses rather than make a wall that overlaps itself. 0.5 stays on the
/// cylinder.
#[test]
fn shell_the_hair_dryer_barrel_joined_to_its_handle() {
    let (barrel, handle) = (revolved(&profile(&barrel_sketch()), Vec2::X), handle());
    let housing = boolean(&barrel, &handle, BoolOp::Union, 4).unwrap();
    let solid = volume(&housing);
    let ends = |b: &Body| [plane_face(b, -Vec3::X), plane_face(b, Vec3::X)];
    let (barrel_ends, housing_ends) = (ends(&barrel), ends(&housing));
    for (dir, t) in [(ShellDirection::Inside, T), (ShellDirection::Outside, 0.5)] {
        for open in [true, false] {
            let label = format!("housing {dir:?} {t} open {open}");
            let (keep_barrel, keep_housing): (&[FaceId], &[FaceId]) = if open {
                (&barrel_ends, &housing_ends)
            } else {
                (&[], &[])
            };
            let d = match dir {
                ShellDirection::Inside => -t,
                ShellDirection::Outside => t,
            };
            let other = boolean(
                &offset_all_but(&barrel, keep_barrel, d),
                &offset_all_but(&handle, &[], d),
                BoolOp::Union,
                8,
            )
            .unwrap();
            let want = match dir {
                ShellDirection::Inside => solid - volume(&other),
                ShellDirection::Outside => volume(&other) - solid,
            };
            let s =
                shell(&housing, keep_housing, t, dir, 5).unwrap_or_else(|e| panic!("{label}: {e}"));
            close(&label, volume(&s), want, 1e-3);
            // The wall's inner faces are named apart from the outer ones.
            let mut names: Vec<_> = s.faces.iter().map(|(_, f)| f.name).collect();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), s.faces.len(), "{label}: face names repeat");
        }
    }
    for open in [&housing_ends[..], &[]] {
        let e = shell(&housing, open, T, ShellDirection::Outside, 5).unwrap_err();
        assert!(e.to_string().contains("opening"), "{e}");
    }
}

// ---------------------------------------------------------------------
// A revolved spline that comes to a point on the axis
// ---------------------------------------------------------------------

/// `π ∫ x² dy` over `[y0, y1]` under a polyline that is a graph over `y`
/// (continued along its end tangents), counting only `x ≥ 0`.
fn turned_about_y(q: &[Vec2], y0: f64, y1: f64) -> f64 {
    let mut q = q.to_vec();
    if q[0].y > q[q.len() - 1].y {
        q.reverse();
    }
    let n = q.len();
    let run = |p: Vec2, from: Vec2| p + (p - from).normalize() * 50.0;
    let (lo, hi) = (run(q[0], q[1]), run(q[n - 1], q[n - 2]));
    q.insert(0, lo);
    q.push(hi);
    let mut v = 0.0;
    for w in q.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (ya, yb) = (a.y.max(y0), b.y.min(y1));
        if yb <= ya || b.y <= a.y {
            continue;
        }
        let x = |y: f64| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
        // The part of [ya, yb] where x ≥ 0.
        let (mut s, mut e) = (ya, yb);
        let (xs, xe) = (x(s), x(e));
        if xs < 0.0 && xe < 0.0 {
            continue;
        }
        if xs < 0.0 || xe < 0.0 {
            let root = a.y + (b.y - a.y) * (0.0 - a.x) / (b.x - a.x);
            if xs < 0.0 {
                s = root;
            } else {
                e = root;
            }
        }
        let (x0, x1) = (x(s).max(0.0), x(e).max(0.0));
        v += (e - s) * (x0 * x0 + x0 * x1 + x1 * x1) / 3.0;
    }
    PI * v
}

/// A dome: a spline from a point on the y axis down to (20, 0), turned
/// about y. Its B-spline face closes at the tip with a collapsed edge;
/// the offset profile no longer reaches the axis at its end (inwards it
/// crosses before it, outwards it stops short), so the offset is cut or
/// run on to where it meets the axis and still comes to a point there.
#[test]
fn shell_a_revolved_spline_to_a_point_on_the_axis() {
    let mut sk = Sketch::new();
    let fit = [
        Vec2::new(0.0, 40.0),
        Vec2::new(12.0, 34.0),
        Vec2::new(18.0, 20.0),
        Vec2::new(20.0, 0.0),
    ];
    sk.add_spline_fit(&fit, false, 3).unwrap();
    sk.add_line(Vec2::new(20.0, 0.0), Vec2::new(0.0, 0.0));
    sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(0.0, 40.0));
    let p = profile(&sk);
    let b = revolved(&p, Vec2::Y);
    assert!(
        b.edges.iter().any(|(_, e)| e.degenerate),
        "a pole at the tip"
    );
    let bottom = plane_face(&b, -Vec3::Y);
    // The dome's profile and its normal away from the axis side.
    let seg = p
        .outer
        .iter()
        .find(|s| matches!(s.curve, cad_geom::Curve2::BSpline(_)))
        .unwrap();
    let side: Vec<(Vec2, Vec2)> = (0..=8000)
        .map(|k| {
            let t = seg.interval.lerp(k as f64 / 8000.0);
            let d = seg.curve.deriv(t).normalize();
            let n = Vec2::new(-d.y, d.x);
            // Away from the region: the side of the point (5, 5) is in.
            let inside = Vec2::new(5.0, 5.0) - seg.curve.eval(t);
            (seg.curve.eval(t), if n.dot(inside) > 0.0 { -n } else { n })
        })
        .collect();
    let moved = |d: f64| -> Vec<Vec2> { side.iter().map(|(p, n)| *p + *n * d).collect() };
    let solid = turned_about_y(&moved(0.0), 0.0, 100.0);
    close("dome solid", volume(&b), solid, 5e-3);
    check_all("dome", &b, &[bottom], 5e-3, |dir, open| match dir {
        ShellDirection::Inside => {
            solid - turned_about_y(&moved(-T), if open { 0.0 } else { T }, 100.0)
        }
        ShellDirection::Outside => {
            turned_about_y(&moved(T), if open { 0.0 } else { -T }, 100.0) - solid
        }
    });
    // The cavity still closes at a point on the axis.
    let s = shell(&b, &[bottom], T, ShellDirection::Inside, 2).unwrap();
    assert!(
        s.vertices
            .iter()
            .filter(|(_, v)| v.point.x.abs() < 1e-6 && v.point.z.abs() < 1e-6)
            .count()
            >= 2,
        "both tips on the axis"
    );
}

/// The hair dryer's first housing: the spline barrel of
/// [`shell_a_revolved_spline`] joined to a handle extruded 30 thick from a
/// closed spline (one B-spline face against another along the junction),
/// shelled 2.2 inside with the barrel's ends open and closed. As for the
/// housing of lines and arcs, the wall's other side is the union of the
/// two bodies' own offsets.
#[test]
fn shell_a_spline_barrel_joined_to_a_spline_handle() {
    let barrel = revolved(&profile(&spline_barrel_sketch()), Vec2::X);
    let xz = [
        (2.0, -5.0),
        (-2.0, -45.0),
        (-12.0, -90.0),
        (-22.0, -130.0),
        (-30.0, -150.0),
        (-45.0, -158.0),
        (-62.0, -150.0),
        (-63.0, -110.0),
        (-53.0, -70.0),
        (-45.0, -35.0),
        (-41.0, -5.0),
        (-20.0, 8.0),
    ];
    let handle = handle_from(
        |pts| {
            let mut sk = Sketch::new();
            sk.add_spline_fit(pts, true, 3).unwrap();
            sk
        },
        &xz,
    );
    let housing = boolean(&barrel, &handle, BoolOp::Union, 4).unwrap();
    let solid = volume(&housing);
    let ends = |b: &Body| [plane_face(b, -Vec3::X), plane_face(b, Vec3::X)];
    let (barrel_ends, housing_ends) = (ends(&barrel), ends(&housing));
    for open in [true, false] {
        let (keep_barrel, keep_housing): (&[FaceId], &[FaceId]) = if open {
            (&barrel_ends, &housing_ends)
        } else {
            (&[], &[])
        };
        let label = format!("spline housing open {open}");
        let s = shell(&housing, keep_housing, T, ShellDirection::Inside, 5)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
        let inner = boolean(
            &offset_all_but(&barrel, keep_barrel, -T),
            &offset_all_but(&handle, &[], -T),
            BoolOp::Union,
            8,
        )
        .unwrap();
        close(&label, volume(&s), solid - volume(&inner), 5e-3);
    }
}
