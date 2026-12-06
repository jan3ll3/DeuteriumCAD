//! Rib and Web (SOLID > CREATE): thin walls grown from open sketch lines
//! to the nearest faces of a body and joined to it.
//!
//! A Web is the line thickened in the sketch plane and grown along the
//! sketch normal; a Rib is the line thickened along the sketch normal and
//! grown in the sketch plane, away from the line. Either way the wall is
//! built long (or to a depth), the body is taken out of it and the piece
//! touching the line is kept: that piece stops at the first faces it meets
//! ("To Next").

use crate::builder::build_shells;
use crate::extrude::{ExtrudeParams, extrude};
use crate::{BoolOp, ModelError, ModelResult, boolean};
use cad_brep::{Body, PointClass, classify_point};
use cad_geom::TessTol;
use cad_geom::curve2::Curve2;
use cad_math::{Frame, Point3, Tolerance, Vec2};
use cad_sketch::{ProfileSegment, Sketch, extract_profiles};

/// Rib or Web.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThinKind {
    /// Thickness across the sketch plane, growth in it.
    Rib,
    /// Thickness in the sketch plane, growth across it.
    Web,
}

/// How a rib or web is shaped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThinParams {
    /// Wall thickness.
    pub thickness: f64,
    /// Half the thickness each side of the line (else all on one side).
    pub symmetric: bool,
    /// One side: the other side.
    pub flip_side: bool,
    /// Growth: `None` to the next faces, else this far.
    pub depth: Option<f64>,
    /// Grow the other way.
    pub flip: bool,
    /// The lines run on to the next faces past their ends.
    pub extend: bool,
}

fn straight(seg: &ProfileSegment) -> ModelResult<(Vec2, Vec2)> {
    let Curve2::Line(_) = seg.curve else {
        return Err(ModelError::Unsupported(
            "ribs and webs are drawn with straight lines".into(),
        ));
    };
    let iv = seg.interval;
    let (a, b) = (seg.curve.eval(iv.t0), seg.curve.eval(iv.t1));
    Ok(if seg.reversed { (b, a) } else { (a, b) })
}

/// Does the chain end where it starts?
pub fn is_closed(chain: &[ProfileSegment]) -> bool {
    let (Some(first), Some(last)) = (chain.first(), chain.last()) else {
        return false;
    };
    let at = |s: &ProfileSegment, end: bool| {
        let iv = s.interval;
        s.curve.eval(if s.reversed ^ end { iv.t1 } else { iv.t0 })
    };
    at(first, false).distance(at(last, true)) < 1e-9
}

fn rectangle(corners: [Vec2; 4], tol: &Tolerance) -> ModelResult<cad_sketch::Profile> {
    let mut sk = Sketch::new();
    sk.add_polyline(&corners, true);
    extract_profiles(&sk, tol)
        .into_iter()
        .next()
        .ok_or_else(|| ModelError::Degenerate("an empty wall".into()))
}

/// Ribs or webs from the lines of `chains` (in `frame`) joined to `body`.
pub fn thin_feature(
    body: &Body,
    kind: ThinKind,
    chains: &[Vec<ProfileSegment>],
    frame: &Frame,
    p: &ThinParams,
    feature: u32,
) -> ModelResult<Body> {
    let tol = body.tol;
    if p.thickness <= tol.linear * 10.0 {
        return Err(ModelError::Degenerate(
            "the thickness must be positive".into(),
        ));
    }
    if p.depth.is_some_and(|d| d <= tol.linear * 10.0) {
        return Err(ModelError::Degenerate("the depth must be positive".into()));
    }
    if body.is_mesh() {
        return Err(ModelError::MeshBody);
    }
    // Open chains only: a closed outline is a profile, not a wall.
    let segs: Vec<&ProfileSegment> = chains.iter().filter(|c| !is_closed(c)).flatten().collect();
    if segs.is_empty() {
        return Err(ModelError::InvalidProfile(
            "ribs and webs need open lines (a closed outline is a profile)".into(),
        ));
    }
    // Far enough to leave the body anywhere.
    let far = body.bbox().diagonal() * 2.0 + 10.0;
    let reach = p.depth.unwrap_or(far);
    let grow = if p.flip { -1.0 } else { 1.0 };
    // The thickness band across a line: [lo, hi] along its side normal.
    let (lo, hi) = if p.symmetric {
        (-p.thickness / 2.0, p.thickness / 2.0)
    } else if p.flip_side {
        (-p.thickness, 0.0)
    } else {
        (0.0, p.thickness)
    };
    let step = (p.thickness / 4.0).min(0.1);
    let mut out = body.clone();
    for seg in segs {
        let (a, b) = straight(seg)?;
        let len = a.distance(b);
        if len <= tol.linear * 10.0 {
            continue;
        }
        let u = (b - a) / len;
        let n = u.perp();
        let ext = if p.extend || kind == ThinKind::Rib {
            far
        } else {
            0.0
        };
        let (a2, b2) = (a - u * ext, b + u * ext);
        let mid = (a + b) * 0.5;
        // The wall and a point of it next to the line.
        let (tool, seed): (Body, Point3) = match kind {
            ThinKind::Web => {
                let prof = rectangle([a2 + n * lo, b2 + n * lo, b2 + n * hi, a2 + n * hi], &tol)?;
                let params = if grow > 0.0 {
                    ExtrudeParams {
                        start: 0.0,
                        end: reach,
                    }
                } else {
                    ExtrudeParams {
                        start: -reach,
                        end: 0.0,
                    }
                };
                let t = extrude(&prof, frame, &params, feature, tol)?;
                let s = frame.uv_to_world(mid + n * ((lo + hi) / 2.0)) + frame.z * (grow * step);
                (t, s)
            }
            ThinKind::Rib => {
                // Growth in the plane, to the line's chosen side.
                let g = n * grow;
                let prof = rectangle([a2, b2, b2 + g * reach, a2 + g * reach], &tol)?;
                let params = ExtrudeParams { start: lo, end: hi };
                let t = extrude(&prof, frame, &params, feature, tol)?;
                let s = frame.uv_to_world(mid + g * step) + frame.z * ((lo + hi) / 2.0);
                (t, s)
            }
        };
        let piece = piece_at(&tool, &out, seed, feature)?;
        // The extended line ends always reach the tool's ends; only the
        // growth side matters for "To Next".
        let far_side = match kind {
            ThinKind::Web => frame.z * grow,
            ThinKind::Rib => frame.vec_to_world(n.extend(0.0)) * grow,
        };
        let open = p.depth.is_none() && {
            let probe = |b: &Body| b.bbox();
            let (pb, tb) = (probe(&piece), probe(&tool));
            let along = |bb: &cad_math::Aabb3| {
                bb.corners()
                    .iter()
                    .map(|c| c.dot(far_side))
                    .fold(f64::NEG_INFINITY, f64::max)
            };
            (along(&pb) - along(&tb)).abs() < tol.linear * 1000.0
        };
        if open {
            return Err(ModelError::InvalidProfile(
                "the wall meets no face in its direction; flip it or give a depth".into(),
            ));
        }
        out = boolean(&out, &piece, BoolOp::Union, feature)?;
    }
    Ok(out)
}

/// The part of `tool` outside `body` that holds `seed`.
fn piece_at(tool: &Body, body: &Body, seed: Point3, feature: u32) -> ModelResult<Body> {
    let mut rest = boolean(tool, body, BoolOp::Subtract, feature)?;
    if rest.faces.is_empty() {
        return Err(ModelError::InvalidProfile(
            "the line lies inside the body: nothing to fill".into(),
        ));
    }
    build_shells(&mut rest);
    let tess = TessTol {
        chord: rest.tol.linear * 100.0,
        angle: 10f64.to_radians(),
        max_len: 0.0,
    };
    // Shells that bound a volume, one piece each (a cavity's shell goes
    // with the piece around it).
    let shells: Vec<Vec<cad_brep::FaceId>> =
        rest.shells.iter().map(|(_, s)| s.faces.clone()).collect();
    for faces in shells {
        let piece = crate::surface::extract_faces(&rest, &faces);
        let mut piece = piece;
        build_shells(&mut piece);
        let (_, cache) = cad_brep::tess::tessellate_with_cache(&piece, &tess);
        if classify_point(&piece, &cache, seed) == PointClass::Inside {
            return Ok(piece);
        }
    }
    Err(ModelError::InvalidProfile(
        "the line is not next to the body's space: draw it where the wall goes".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_brep::props::mass_props;
    use cad_brep::tess::tessellate_with_cache;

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
        assert!((a - b).abs() / b < 2e-3, "{a} vs {b}");
    }

    /// A U channel: floor 40 × 20 × 2, walls 2 thick and 10 high along x.
    fn channel() -> Body {
        let tol = Tolerance::default();
        let mut sk = Sketch::new();
        sk.add_polyline(
            &[
                Vec2::new(0.0, 0.0),
                Vec2::new(20.0, 0.0),
                Vec2::new(20.0, 12.0),
                Vec2::new(18.0, 12.0),
                Vec2::new(18.0, 2.0),
                Vec2::new(2.0, 2.0),
                Vec2::new(2.0, 12.0),
                Vec2::new(0.0, 12.0),
            ],
            true,
        );
        let prof = extract_profiles(&sk, &tol).into_iter().next().unwrap();
        // Section in YZ (x of the sketch along world y, y along z), along x.
        let frame = Frame::new(Point3::ZERO, cad_math::Vec3::Y, cad_math::Vec3::Z).unwrap();
        extrude(&prof, &frame, &ExtrudeParams::distance(40.0), 1, tol).unwrap()
    }

    fn line(a: Vec2, b: Vec2) -> Vec<Vec<ProfileSegment>> {
        let mut sk = Sketch::new();
        sk.add_line(a, b);
        let segs = crate::surface::sketch_segments(&sk, &[]);
        crate::chain_segments(segs, &Tolerance::default()).unwrap()
    }

    #[test]
    fn a_web_across_a_channel_fills_to_the_walls_and_floor() {
        let c = channel();
        let v0 = volume(&c);
        // Sketch on the plane z = 12 (the top), a short line across the
        // gap at x = 20; the web grows down (flip) to the floor.
        let frame = Frame::from_normal(Point3::new(0.0, 0.0, 12.0), cad_math::Vec3::Z);
        let chains = line(Vec2::new(20.0, 6.0), Vec2::new(20.0, 14.0));
        let p = ThinParams {
            thickness: 2.0,
            symmetric: true,
            flip_side: false,
            depth: None,
            flip: true,
            extend: true,
        };
        let r = thin_feature(&c, ThinKind::Web, &chains, &frame, &p, 2).unwrap();
        // Between the walls (y 2..18) and down to the floor (z 2..12).
        close(volume(&r) - v0, 2.0 * 16.0 * 10.0);
        // Without extending, the web stops at the line's ends (y 6..14).
        let p2 = ThinParams { extend: false, ..p };
        let r = thin_feature(&c, ThinKind::Web, &chains, &frame, &p2, 2).unwrap();
        close(volume(&r) - v0, 2.0 * 8.0 * 10.0);
        // A depth of 4.
        let p3 = ThinParams {
            depth: Some(4.0),
            ..p
        };
        let r = thin_feature(&c, ThinKind::Web, &chains, &frame, &p3, 2).unwrap();
        close(volume(&r) - v0, 2.0 * 16.0 * 4.0);
        // Growing up there is nothing to meet.
        let p4 = ThinParams { flip: false, ..p };
        assert!(thin_feature(&c, ThinKind::Web, &chains, &frame, &p4, 2).is_err());
    }

    #[test]
    fn a_rib_on_the_mid_plane_fills_the_gap_below_its_line() {
        let c = channel();
        let v0 = volume(&c);
        // Sketch on the plane x = 20 (normal +x): u along y, v along z.
        let frame = Frame::new(
            Point3::new(20.0, 0.0, 0.0),
            cad_math::Vec3::Y,
            cad_math::Vec3::Z,
        )
        .unwrap();
        // A line across the gap at z = 8, the rib grows down to the floor.
        let chains = line(Vec2::new(4.0, 8.0), Vec2::new(16.0, 8.0));
        let p = ThinParams {
            thickness: 2.0,
            symmetric: true,
            flip_side: false,
            depth: None,
            flip: true,
            extend: false,
        };
        // The line's side normal points up (+z), flip grows it down.
        let r = thin_feature(&c, ThinKind::Rib, &chains, &frame, &p, 2).unwrap();
        // y 2..18 (the line runs on to the walls), z 2..8, 2 thick.
        close(volume(&r) - v0, 16.0 * 6.0 * 2.0);
        // Up there is nothing to meet.
        let p2 = ThinParams { flip: false, ..p };
        assert!(thin_feature(&c, ThinKind::Rib, &chains, &frame, &p2, 2).is_err());
    }
}
