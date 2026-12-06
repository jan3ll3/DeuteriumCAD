//! Pipe (SOLID > CREATE > Pipe, SURFACE > CREATE > Pipe): a circular,
//! square or triangular section swept along a path, solid or hollow, or as
//! a surface tube.

use crate::sweep::{SweepParams, sweep};
use crate::{ModelError, ModelResult};
use cad_brep::Body;
use cad_math::{Frame, Tolerance, Vec2};
use cad_sketch::{ProfileSegment, Sketch, extract_profiles};

/// The section of a pipe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PipeSection {
    /// A circle; the size is its diameter.
    #[default]
    Circular,
    /// A square; the size is its side.
    Square,
    /// An equilateral triangle; the size is its side.
    Triangular,
}

/// The section outline, centred on the origin.
fn outline(sk: &mut Sketch, section: PipeSection, size: f64) {
    match section {
        PipeSection::Circular => {
            sk.add_circle(Vec2::ZERO, size / 2.0);
        }
        PipeSection::Square => {
            let h = size / 2.0;
            sk.add_rectangle(Vec2::new(-h, -h), Vec2::new(h, h));
        }
        PipeSection::Triangular => {
            // Centroid at the origin.
            let r = size / 3f64.sqrt();
            let pts: Vec<Vec2> = (0..3)
                .map(|i| {
                    let a = std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * i as f64 / 3.0;
                    Vec2::new(r * a.cos(), r * a.sin())
                })
                .collect();
            sk.add_polyline(&pts, true);
        }
    }
}

/// A pipe along `path` (one chain in `path_frame`): `size` across the
/// section, `hollow` its wall thickness (solid when `None`); `solid` false
/// gives the surface tube.
#[allow(clippy::too_many_arguments)]
pub fn pipe(
    path: &[ProfileSegment],
    path_frame: &Frame,
    section: PipeSection,
    size: f64,
    hollow: Option<f64>,
    solid: bool,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    if size <= tol.linear * 10.0 {
        return Err(ModelError::Degenerate(
            "the section size must be positive".into(),
        ));
    }
    let stations = crate::sweep::path_stations(path, path_frame, 1, None)?;
    let (p0, t0) = stations
        .first()
        .copied()
        .ok_or_else(|| ModelError::Degenerate("no path".into()))?;
    let frame = Frame::from_normal(p0, t0);
    let mut sk = Sketch::new();
    outline(&mut sk, section, size);
    if let Some(w) = hollow.filter(|_| solid) {
        // The bore: the same section, smaller by the wall all round.
        let inner = match section {
            PipeSection::Circular | PipeSection::Square => size - 2.0 * w,
            // An equilateral triangle's inradius is side / (2√3).
            PipeSection::Triangular => size - 2.0 * w * 3f64.sqrt(),
        };
        if w <= tol.linear * 10.0 || inner <= tol.linear * 10.0 {
            return Err(ModelError::Degenerate(
                "the wall must be thinner than half the section".into(),
            ));
        }
        outline(&mut sk, section, inner);
    }
    // Bent at sharp corners like tube: a bend radius of the section size,
    // tighter where the lines are short.
    let min_bend = match section {
        PipeSection::Triangular => size / 3f64.sqrt(),
        _ => size / 2.0,
    };
    let rounded = round_corners(path, size, min_bend);
    let path = rounded.as_slice();
    let params = SweepParams::default();
    if solid {
        let profiles = extract_profiles(&sk, &tol);
        // The wall region (the outer outline with the bore as its hole)
        // when hollow, else the section.
        let profile = if hollow.is_some() {
            profiles.iter().find(|p| !p.holes.is_empty())
        } else {
            profiles.first()
        }
        .ok_or_else(|| ModelError::Degenerate("no pipe section".into()))?;
        let loops: Vec<&[ProfileSegment]> = profile.loops().map(|l| l.as_slice()).collect();
        sweep(
            &loops, &frame, path, path_frame, &params, true, feature, tol,
        )
    } else {
        let profiles = extract_profiles(&sk, &tol);
        let profile = profiles
            .first()
            .ok_or_else(|| ModelError::Degenerate("no pipe section".into()))?;
        let loops: Vec<&[ProfileSegment]> = profile.loops().take(1).map(|l| l.as_slice()).collect();
        sweep(
            &loops, &frame, path, path_frame, &params, false, feature, tol,
        )
    }
}

/// The unit direction a segment leaves its start (or reaches its end).
fn seg_dir(s: &ProfileSegment, at_end: bool) -> Vec2 {
    let iv = s.interval;
    let t = match (s.reversed, at_end) {
        (false, false) | (true, true) => iv.t0,
        (false, true) | (true, false) => iv.t1,
    };
    let d = s.curve.tangent(t);
    if s.reversed { -d } else { d }
}

/// The path with its sharp corners between straight segments rounded to
/// `bend` (centre-line radius), as bent tube: each corner is cut back
/// along both lines and joined by an arc. A corner too tight for the
/// segments around it, or at a curve, is left (the sweep then says so).
fn round_corners(path: &[ProfileSegment], bend: f64, min_bend: f64) -> Vec<ProfileSegment> {
    use cad_geom::curve2::{Circle2, Curve2};
    let n = path.len();
    let start_of = |s: &ProfileSegment| {
        let iv = s.interval;
        s.curve.eval(if s.reversed { iv.t1 } else { iv.t0 })
    };
    let end_of = |s: &ProfileSegment| {
        let iv = s.interval;
        s.curve.eval(if s.reversed { iv.t0 } else { iv.t1 })
    };
    let closed = n > 1 && start_of(&path[0]).distance(end_of(&path[n - 1])) < 1e-9;
    let mut segs: Vec<ProfileSegment> = path.to_vec();
    // Per corner (between i and i+1): the cut back and the arc.
    let mut arcs: Vec<Option<ProfileSegment>> = vec![None; n];
    let corners = if closed { n } else { n - 1 };
    for i in 0..corners {
        let j = (i + 1) % n;
        let (a, b) = (&segs[i], &segs[j]);
        let (Curve2::Line(_), Curve2::Line(_)) = (&a.curve, &b.curve) else {
            continue;
        };
        let (da, db) = (seg_dir(a, true), seg_dir(b, false));
        let cos = da.dot(db).clamp(-1.0, 1.0);
        if cos > 0.9998 {
            continue;
        }
        let turn = cos.acos();
        let half = (turn / 2.0).tan();
        // A tighter bend where the lines are short (they keep a little
        // straight run), never tighter than the section allows.
        let room = 0.45 * a.interval.length().min(b.interval.length());
        let bend = bend.min(room / half);
        if bend <= min_bend * 1.02 {
            continue;
        }
        let cut = bend * half;
        let corner = end_of(a);
        let ta = corner - da * cut;
        let tb = corner + db * cut;
        let left = da.perp_dot(db) > 0.0;
        let normal = if left { da.perp() } else { -da.perp() };
        let circle = Circle2 {
            center: ta + normal * bend,
            radius: bend,
            cw: !left,
        };
        let t0 = circle.param(ta);
        let mut t1 = circle.param(tb);
        if t1 <= t0 {
            t1 += std::f64::consts::TAU;
        }
        // Cut the lines back.
        let trim_end = |s: &mut ProfileSegment| {
            if s.reversed {
                s.interval.t0 += cut;
            } else {
                s.interval.t1 -= cut;
            }
        };
        let trim_start = |s: &mut ProfileSegment| {
            if s.reversed {
                s.interval.t1 -= cut;
            } else {
                s.interval.t0 += cut;
            }
        };
        trim_end(&mut segs[i]);
        trim_start(&mut segs[j]);
        arcs[i] = Some(ProfileSegment {
            entity: segs[i].entity,
            curve: Curve2::Circle(circle),
            interval: cad_math::Interval::new(t0, t1),
            reversed: false,
        });
    }
    let mut out = Vec::with_capacity(2 * n);
    for (seg, arc) in segs.into_iter().zip(arcs) {
        out.push(seg);
        out.extend(arc);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_brep::props::mass_props;
    use cad_brep::tess::tessellate_with_cache;
    use cad_geom::TessTol;
    use std::f64::consts::PI;

    fn path_line() -> (Vec<ProfileSegment>, Frame) {
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(30.0, 0.0));
        let segs = crate::surface::sketch_segments(&sk, &[]);
        let chains = crate::chain_segments(segs, &Tolerance::default()).unwrap();
        (chains.into_iter().next().unwrap(), Frame::IDENTITY)
    }

    fn volume(b: &Body) -> f64 {
        let issues = cad_brep::validate(b);
        assert!(issues.is_empty(), "{issues:?}");
        let tol = TessTol {
            chord: 0.002,
            angle: 3f64.to_radians(),
            max_len: 0.0,
        };
        mass_props(&tessellate_with_cache(b, &tol).0).volume
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() / b < 3e-3, "{a} vs {b}");
    }

    #[test]
    fn solid_hollow_and_square_pipes_along_a_line() {
        let (path, frame) = path_line();
        let t = Tolerance::default();
        let p = pipe(&path, &frame, PipeSection::Circular, 4.0, None, true, 1, t).unwrap();
        close(volume(&p), PI * 4.0 * 30.0);
        let p = pipe(
            &path,
            &frame,
            PipeSection::Circular,
            4.0,
            Some(0.5),
            true,
            1,
            t,
        )
        .unwrap();
        close(volume(&p), PI * (4.0 - 2.25) * 30.0);
        let p = pipe(&path, &frame, PipeSection::Square, 4.0, None, true, 1, t).unwrap();
        close(volume(&p), 16.0 * 30.0);
        let p = pipe(
            &path,
            &frame,
            PipeSection::Triangular,
            4.0,
            None,
            true,
            1,
            t,
        )
        .unwrap();
        close(volume(&p), 3f64.sqrt() / 4.0 * 16.0 * 30.0);
        assert!(
            pipe(
                &path,
                &frame,
                PipeSection::Circular,
                4.0,
                Some(2.5),
                true,
                1,
                t
            )
            .is_err()
        );
        // The surface tube.
        let s = pipe(&path, &frame, PipeSection::Circular, 4.0, None, false, 1, t).unwrap();
        assert!(!s.faces.is_empty());
    }

    #[test]
    fn a_pipe_along_a_line_and_an_arc() {
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
        sk.add_arc(
            Vec2::new(10.0, 20.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(30.0, 20.0),
        );
        let segs = crate::surface::sketch_segments(&sk, &[]);
        let chains = crate::chain_segments(segs, &Tolerance::default()).unwrap();
        assert_eq!(chains.len(), 1);
        let t = Tolerance::default();
        let p = pipe(
            &chains[0],
            &Frame::IDENTITY,
            PipeSection::Circular,
            4.0,
            None,
            true,
            1,
            t,
        )
        .unwrap();
        // Pappus: the section area times the path length.
        let len = 10.0 + 20.0 * PI / 2.0;
        close(volume(&p), PI * 4.0 * len);
    }

    #[test]
    fn a_pipe_round_a_corner_gets_an_elbow() {
        let mut sk = Sketch::new();
        sk.add_line(Vec2::ZERO, Vec2::new(20.0, 0.0));
        sk.add_line(Vec2::new(20.0, 0.0), Vec2::new(20.0, 10.0));
        let segs = crate::surface::sketch_segments(&sk, &[]);
        let chains = crate::chain_segments(segs, &Tolerance::default()).unwrap();
        let t = Tolerance::default();
        let p = pipe(
            &chains[0],
            &Frame::IDENTITY,
            PipeSection::Circular,
            2.0,
            None,
            true,
            1,
            t,
        )
        .unwrap();
        // Bent with a 2 mm centre-line radius: each straight loses 2 mm at
        // the corner, the bend is a quarter turn of radius 2 (Pappus: the
        // section area times the centre-line length).
        let want = PI * (18.0 + 8.0 + 2.0 * PI / 2.0);
        close(volume(&p), want);
        // A closed rectangle of square bar.
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(20.0, 10.0));
        let segs = crate::surface::sketch_segments(&sk, &[]);
        let chains = crate::chain_segments(segs, &Tolerance::default()).unwrap();
        let p = pipe(
            &chains[0],
            &Frame::IDENTITY,
            PipeSection::Square,
            2.0,
            None,
            true,
            1,
            t,
        );
        assert!(p.is_ok(), "{p:?}");
    }
}
