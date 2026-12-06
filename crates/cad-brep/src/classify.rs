//! Point classification against a solid body.

use crate::tess::{TessCache, UvContainment};
use crate::topo::Body;
use cad_geom::intersect3::line_surface;
use cad_geom::{Line3, Surface};
use cad_math::{Point3, Vec2, Vec3};

/// Position of a point relative to a solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointClass {
    /// Inside the material.
    Inside,
    /// Outside.
    Outside,
    /// On a face.
    OnBoundary,
}

const DIRS: [[f64; 3]; 6] = [
    [0.317, 0.521, 0.792],
    [0.874, 0.113, 0.473],
    [0.205, 0.912, 0.351],
    [0.711, 0.623, 0.233],
    [0.133, 0.247, 0.961],
    [0.577, 0.577, 0.577],
];

/// Classifies `p` against the solid using exact ray/surface intersections
/// and parameter-space containment. The cache must have been built for
/// the same body (see [`crate::tess::tessellate_with_cache`]).
pub fn classify_point(body: &Body, cache: &TessCache, p: Point3) -> PointClass {
    let tol = body.tol;
    // Boundary test.
    for (fid, face) in body.faces.iter() {
        if face.surface.distance(p) <= tol.linear {
            let (u, v) = face.surface.closest_point(p);
            if let Some(loops) = cache.faces.get(&fid)
                && loops.contains(Vec2::new(u, v), uv_eps(&face.surface, &tol))
                    != UvContainment::Outside
            {
                return PointClass::OnBoundary;
            }
        }
    }
    let mut last = PointClass::Outside;
    for d in DIRS {
        let dir = Vec3::new(d[0], d[1], d[2]).normalize();
        let line = Line3 { origin: p, dir };
        let mut count = 0;
        let mut ok = true;
        'faces: for (fid, face) in body.faces.iter() {
            let Some(loops) = cache.faces.get(&fid) else {
                continue;
            };
            for t in line_surface(&line, &face.surface, &tol) {
                if t <= tol.linear {
                    continue;
                }
                let hp = line.at(t);
                let (u, v) = face.surface.closest_point(hp);
                let n = face.surface.normal(u, v);
                if n.dot(dir).abs() < 1e-6 {
                    ok = false;
                    break 'faces;
                }
                match loops.contains(Vec2::new(u, v), uv_eps(&face.surface, &tol) * 10.0) {
                    UvContainment::Inside => count += 1,
                    UvContainment::Outside => {}
                    UvContainment::Boundary => {
                        ok = false;
                        break 'faces;
                    }
                }
            }
        }
        last = if count % 2 == 1 {
            PointClass::Inside
        } else {
            PointClass::Outside
        };
        if ok {
            return last;
        }
    }
    last
}

/// Parameter-space epsilon equivalent to the linear tolerance.
fn uv_eps(surface: &Surface, tol: &cad_math::Tolerance) -> f64 {
    let (du, dv) = surface.domain();
    let u = if du.t0.is_finite() { du.t0 } else { 0.0 };
    let v = if dv.t0.is_finite() { dv.t0 } else { 0.0 };
    let d = surface.derivs(u, v);
    let m = d.du.length().max(d.dv.length()).max(1e-9);
    tol.linear / m
}
