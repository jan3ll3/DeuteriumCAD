//! Boundary Fill (SOLID > CREATE > Boundary Fill): the cells of space the
//! tools enclose. Tool bodies and planes cut a box around the tools into
//! pieces; the pieces that do not reach the box's sides are the cells, in
//! a fixed order (by centroid), and the chosen ones become bodies.

use crate::builder::build_shells;
use crate::{BoolOp, ModelError, ModelResult, boolean};
use cad_brep::Body;
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate_with_cache;
use cad_geom::TessTol;
use cad_math::{Aabb3, Plane, Point3, Tolerance, Vec3};

/// A cell: its body, volume and centroid.
#[derive(Clone, Debug)]
pub struct Cell {
    /// The solid.
    pub body: Body,
    /// Volume, mm³.
    pub volume: f64,
    /// Centroid.
    pub centroid: Point3,
}

fn props(b: &Body) -> (f64, Point3) {
    let tess = TessTol {
        chord: b.tol.linear * 100.0,
        angle: 10f64.to_radians(),
        max_len: 0.0,
    };
    let (mesh, _) = tessellate_with_cache(b, &tess);
    let p = mass_props(&mesh);
    (p.volume, p.centroid)
}

/// The closed pieces of a body: one per outward shell, with the cavities
/// inside it.
fn lumps(b: &Body) -> Vec<Body> {
    let mut b = b.clone();
    build_shells(&mut b);
    let shells: Vec<Vec<cad_brep::FaceId>> =
        b.shells.iter().map(|(_, s)| s.faces.clone()).collect();
    if shells.len() <= 1 {
        return vec![b];
    }
    let parts: Vec<(Body, f64, Aabb3)> = shells
        .iter()
        .map(|f| {
            let mut p = crate::surface::extract_faces(&b, f);
            build_shells(&mut p);
            let (v, _) = props(&p);
            let bb = p.bbox();
            (p, v, bb)
        })
        .collect();
    let mut outer: Vec<(Body, Aabb3)> = parts
        .iter()
        .filter(|(_, v, _)| *v > 0.0)
        .map(|(p, _, bb)| (p.clone(), *bb))
        .collect();
    for (cavity, v, bb) in parts.iter().filter(|(_, v, _)| *v <= 0.0) {
        let _ = v;
        if let Some((host, _)) = outer
            .iter_mut()
            .filter(|(_, ob)| ob.contains(bb.min, 1e-9) && ob.contains(bb.max, 1e-9))
            .min_by(|a, b| a.1.diagonal().total_cmp(&b.1.diagonal()))
        {
            host.absorb(cavity.clone());
            build_shells(host);
        }
    }
    outer.into_iter().map(|(p, _)| p).collect()
}

/// The cells `tools` and `planes` enclose, ordered by centroid (x, then y,
/// then z).
pub fn boundary_cells(
    tools: &[&Body],
    planes: &[Plane],
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Vec<Cell>> {
    if tools.is_empty() {
        return Err(ModelError::Degenerate("select the tool bodies".into()));
    }
    if tools.iter().any(|t| t.is_mesh()) {
        return Err(ModelError::MeshBody);
    }
    let mut bb = tools[0].bbox();
    for t in &tools[1..] {
        bb = bb.union(&t.bbox());
    }
    let pad = bb.diagonal() * 0.1 + 1.0;
    let lo = bb.min - Vec3::splat(pad);
    let hi = bb.max + Vec3::splat(pad);
    let universe = cad_brep::primitives::box_body(lo, hi, feature, tol)?;
    let mut pieces = vec![universe.clone()];
    // Planes first, then the bodies.
    for p in planes {
        let mut next = Vec::new();
        for piece in pieces {
            match crate::split_by_plane(&piece, p, feature) {
                Ok((a, b)) => {
                    next.extend(lumps(&a));
                    next.extend(lumps(&b));
                }
                // The plane misses this piece.
                Err(_) => next.push(piece),
            }
        }
        pieces = next;
    }
    for t in tools {
        let mut next = Vec::new();
        for piece in pieces {
            if !piece.bbox().intersects(&t.bbox(), tol.linear) {
                next.push(piece);
                continue;
            }
            let inside = boolean(&piece, t, BoolOp::Intersect, feature)?;
            let outside = boolean(&piece, t, BoolOp::Subtract, feature)?;
            for part in [inside, outside] {
                if !part.faces.is_empty() {
                    next.extend(lumps(&part));
                }
            }
        }
        pieces = next;
    }
    // The cells: pieces clear of the box's sides.
    let ub = universe.bbox();
    let eps = tol.linear * 1000.0;
    let clear = |b: &Aabb3| {
        b.min.x > ub.min.x + eps
            && b.min.y > ub.min.y + eps
            && b.min.z > ub.min.z + eps
            && b.max.x < ub.max.x - eps
            && b.max.y < ub.max.y - eps
            && b.max.z < ub.max.z - eps
    };
    let mut cells: Vec<Cell> = pieces
        .into_iter()
        .filter(|p| clear(&p.bbox()))
        .filter_map(|body| {
            let (volume, centroid) = props(&body);
            (volume > tol.linear).then_some(Cell {
                body,
                volume,
                centroid,
            })
        })
        .collect();
    cells.sort_by(|a, b| {
        let k = |c: &Cell| [c.centroid.x, c.centroid.y, c.centroid.z];
        let (ka, kb) = (k(a), k(b));
        ka[0]
            .total_cmp(&kb[0])
            .then(ka[1].total_cmp(&kb[1]))
            .then(ka[2].total_cmp(&kb[2]))
    });
    if cells.is_empty() {
        return Err(ModelError::InvalidProfile(
            "the tools enclose no space: add bodies or planes that close it in".into(),
        ));
    }
    Ok(cells)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_math::Frame;
    use std::f64::consts::PI;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() / b < 1e-2, "{a} vs {b}");
    }

    #[test]
    fn a_box_cut_by_two_planes_gives_three_cells() {
        let t = Tolerance::default();
        let b = box_body(Point3::ZERO, Point3::new(30.0, 10.0, 10.0), 1, t).unwrap();
        let planes = [
            Plane::new(Point3::new(10.0, 0.0, 0.0), Vec3::X),
            Plane::new(Point3::new(20.0, 0.0, 0.0), Vec3::X),
        ];
        let cells = boundary_cells(&[&b], &planes, 2, t).unwrap();
        assert_eq!(cells.len(), 3);
        for c in &cells {
            close(c.volume, 1000.0);
        }
        // In x order.
        assert!(cells[0].centroid.x < cells[1].centroid.x);
    }

    #[test]
    fn the_space_between_two_overlapping_bodies() {
        let t = Tolerance::default();
        let a = box_body(Point3::ZERO, Point3::new(20.0, 20.0, 20.0), 1, t).unwrap();
        let c = cylinder_body(
            Frame::from_normal(Point3::new(20.0, 10.0, -5.0), Vec3::Z),
            5.0,
            30.0,
            2,
            t,
        )
        .unwrap();
        let cells = boundary_cells(&[&a, &c], &[], 3, t).unwrap();
        // The box less the cylinder, the overlap, the cylinder's two ends
        // and its outer half: ordered by x.
        let total: f64 = cells.iter().map(|c| c.volume).sum();
        close(total, 8000.0 + PI * 25.0 * 30.0 - PI * 25.0 * 20.0 / 2.0);
        assert!(cells.len() >= 3, "{} cells", cells.len());
    }

    #[test]
    fn open_tools_enclose_nothing() {
        let t = Tolerance::default();
        assert!(boundary_cells(&[], &[], 1, t).is_err());
    }
}
