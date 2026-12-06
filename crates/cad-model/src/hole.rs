//! Hole (SOLID > CREATE > Hole): simple, counterbore and countersink holes
//! with a flat or angled drill point, to a depth or through everything.
//! Each hole is the revolution of its half section about its axis, cut
//! from the body.

use crate::revolve::{RevolveParams, revolve};
use crate::{BoolOp, ModelError, ModelResult, boolean};
use cad_brep::Body;
use cad_math::{Frame, Point3, Tolerance, Vec2, Vec3};
use cad_sketch::{Sketch, extract_profiles};

/// The head of a hole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HoleHead {
    /// A plain bore.
    Simple,
    /// A wider bore at the top: its diameter and depth.
    Counterbore {
        /// Diameter.
        diameter: f64,
        /// Depth.
        depth: f64,
    },
    /// A cone at the top: its diameter at the face and its full angle.
    Countersink {
        /// Diameter at the face.
        diameter: f64,
        /// Included angle, radians.
        angle: f64,
    },
}

/// A hole's shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoleSpec {
    /// Bore diameter.
    pub diameter: f64,
    /// Depth to the shoulder; `None`: through everything.
    pub depth: Option<f64>,
    /// Drill point included angle (radians); `None`: flat bottom.
    pub tip_angle: Option<f64>,
    /// The head.
    pub head: HoleHead,
}

impl HoleSpec {
    fn check(&self, tol: f64) -> ModelResult<()> {
        let bad = |m: &str| Err(ModelError::Degenerate(m.into()));
        if self.diameter <= tol {
            return bad("the hole diameter must be positive");
        }
        if self.depth.is_some_and(|d| d <= tol) {
            return bad("the hole depth must be positive");
        }
        if let Some(a) = self.tip_angle
            && !(a > 0.0 && a < std::f64::consts::PI)
        {
            return bad("the tip angle must be between 0 and 180°");
        }
        match self.head {
            HoleHead::Simple => {}
            HoleHead::Counterbore { diameter, depth } => {
                if diameter <= self.diameter + tol {
                    return bad("the counterbore must be wider than the hole");
                }
                if depth <= tol || self.depth.is_some_and(|d| depth >= d) {
                    return bad("the counterbore depth must be between 0 and the hole depth");
                }
            }
            HoleHead::Countersink { diameter, angle } => {
                if diameter <= self.diameter + tol {
                    return bad("the countersink must be wider than the hole");
                }
                if !(angle > 0.0 && angle < std::f64::consts::PI) {
                    return bad("the countersink angle must be between 0 and 180°");
                }
            }
        }
        Ok(())
    }

    /// The half section: (radius, depth below the face) from the axis at
    /// the top, `above` over the face, down to the axis at the bottom.
    fn section(&self, above: f64, through: f64) -> Vec<(f64, f64)> {
        let r = self.diameter / 2.0;
        let mut pts = vec![(0.0, -above)];
        match self.head {
            HoleHead::Simple => pts.push((r, -above)),
            HoleHead::Counterbore { diameter, depth } => {
                pts.push((diameter / 2.0, -above));
                pts.push((diameter / 2.0, depth));
                pts.push((r, depth));
            }
            HoleHead::Countersink { diameter, angle } => {
                // The cone carries on over the face so it crosses the face
                // cleanly at the countersink diameter.
                let big = diameter / 2.0;
                let t = (angle / 2.0).tan();
                pts.push((big + above * t, -above));
                pts.push((r, (big - r) / t));
            }
        }
        let depth = self.depth.unwrap_or(through);
        pts.push((r, depth));
        match self.tip_angle {
            Some(a) if self.depth.is_some() => pts.push((0.0, depth + r / (a / 2.0).tan())),
            _ => pts.push((0.0, depth)),
        }
        pts
    }
}

/// The solid a hole removes: its top at `at` on the face, going along
/// `dir` into the material.
pub fn hole_tool(
    spec: &HoleSpec,
    at: Point3,
    dir: Vec3,
    through: f64,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    spec.check(tol.linear)?;
    let dir = dir
        .try_normalize()
        .ok_or_else(|| ModelError::Degenerate("no hole direction".into()))?;
    // A little over the face so the cut starts clear of it.
    let above = (spec.diameter * 0.25).min(1.0);
    let pts = spec.section(above, through);
    // Sketch: x the radius, y down the hole.
    let x = if dir.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let x = (x - dir * x.dot(dir)).normalize();
    let frame =
        Frame::new(at, x, dir).ok_or_else(|| ModelError::Degenerate("no hole frame".into()))?;
    let mut sk = Sketch::new();
    let p2: Vec<Vec2> = pts.iter().map(|(r, t)| Vec2::new(*r, *t)).collect();
    sk.add_polyline(&p2, true);
    let profiles = extract_profiles(&sk, &tol);
    let profile = profiles
        .first()
        .ok_or_else(|| ModelError::Degenerate("no hole section".into()))?;
    revolve(
        profile,
        &frame,
        &RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: std::f64::consts::TAU,
        },
        feature,
        tol,
    )
}

/// Holes drilled into `body` at `points` along `dir` (into the material).
/// Fails when a hole misses the body.
pub fn drill(
    body: &Body,
    spec: &HoleSpec,
    points: &[Point3],
    dir: Vec3,
    feature: u32,
) -> ModelResult<Body> {
    if points.is_empty() {
        return Err(ModelError::Degenerate("no hole positions".into()));
    }
    let through = body.bbox().diagonal() * 2.0 + 1.0;
    let mut out = body.clone();
    for (i, p) in points.iter().enumerate() {
        let tool = hole_tool(spec, *p, dir, through, feature, body.tol)?;
        if !tool.bbox().intersects(&out.bbox(), body.tol.linear) {
            return Err(ModelError::Degenerate(format!(
                "hole {} misses the body",
                i + 1
            )));
        }
        let next = boolean(&out, &tool, BoolOp::Subtract, feature)?;
        if next.faces.len() == out.faces.len() && next.vertices.len() == out.vertices.len() {
            return Err(ModelError::Degenerate(format!(
                "hole {} misses the body",
                i + 1
            )));
        }
        out = next;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_brep::primitives::box_body;
    use cad_brep::props::mass_props;
    use cad_brep::tess::tessellate_with_cache;
    use cad_geom::TessTol;
    use std::f64::consts::PI;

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

    fn block() -> Body {
        box_body(
            Point3::ZERO,
            Point3::new(40.0, 40.0, 20.0),
            1,
            Tolerance::default(),
        )
        .unwrap()
    }

    const TOP: Point3 = Point3::new(20.0, 20.0, 20.0);

    #[test]
    fn a_simple_flat_hole_removes_its_cylinder() {
        let spec = HoleSpec {
            diameter: 5.0,
            depth: Some(10.0),
            tip_angle: None,
            head: HoleHead::Simple,
        };
        let r = drill(&block(), &spec, &[TOP], -Vec3::Z, 2).unwrap();
        close(32000.0 - volume(&r), 196.35);
    }

    #[test]
    fn an_angled_tip_adds_its_cone() {
        let tip = 118f64.to_radians();
        let spec = HoleSpec {
            diameter: 6.0,
            depth: Some(10.0),
            tip_angle: Some(tip),
            head: HoleHead::Simple,
        };
        let r = drill(&block(), &spec, &[TOP], -Vec3::Z, 2).unwrap();
        let h = 3.0 / (tip / 2.0).tan();
        close(32000.0 - volume(&r), PI * 9.0 * 10.0 + PI * 9.0 * h / 3.0);
    }

    #[test]
    fn counterbore_countersink_and_through_holes() {
        let cb = HoleSpec {
            diameter: 5.0,
            depth: Some(10.0),
            tip_angle: None,
            head: HoleHead::Counterbore {
                diameter: 10.0,
                depth: 3.0,
            },
        };
        let r = drill(&block(), &cb, &[TOP], -Vec3::Z, 2).unwrap();
        close(32000.0 - volume(&r), PI * 25.0 * 3.0 + PI * 6.25 * 7.0);
        let cs = HoleSpec {
            head: HoleHead::Countersink {
                diameter: 10.0,
                angle: 90f64.to_radians(),
            },
            ..cb
        };
        let r = drill(&block(), &cs, &[TOP], -Vec3::Z, 2).unwrap();
        // The cone from r 5 to 2.5 over 2.5 deep, then the bore.
        let cone = PI * 2.5 / 3.0 * (25.0 + 12.5 + 6.25);
        close(32000.0 - volume(&r), cone + PI * 6.25 * 7.5);
        let through = HoleSpec {
            depth: None,
            head: HoleHead::Simple,
            ..cb
        };
        let pts = [TOP, Point3::new(8.0, 8.0, 20.0)];
        let r = drill(&block(), &through, &pts, -Vec3::Z, 2).unwrap();
        close(32000.0 - volume(&r), 2.0 * PI * 6.25 * 20.0);
    }

    #[test]
    fn bad_holes_are_refused() {
        let spec = HoleSpec {
            diameter: 5.0,
            depth: Some(10.0),
            tip_angle: None,
            head: HoleHead::Counterbore {
                diameter: 4.0,
                depth: 3.0,
            },
        };
        assert!(drill(&block(), &spec, &[TOP], -Vec3::Z, 2).is_err());
        let spec = HoleSpec {
            head: HoleHead::Simple,
            ..spec
        };
        let away = Point3::new(200.0, 0.0, 20.0);
        assert!(drill(&block(), &spec, &[away], -Vec3::Z, 2).is_err());
    }
}
