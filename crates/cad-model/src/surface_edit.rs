//! SURFACE tab tools that build on surface bodies (sheets): Ruled (strips
//! from edges), Trim (cut a sheet with a plane or a solid and keep a side),
//! Extend (a strip on boundary edges, stitched on), Untrim (fill a face's
//! holes) and Fill (a flat face across an open loop of edges).

use crate::surface::{interp, stitch, wall};
use crate::{ModelError, ModelResult};
use cad_brep::{Body, EdgeId, FaceId, PointClass, TopoName, classify_point};
use cad_geom::{Curve3, Surface, TessTol};
use cad_math::{Frame, Plane, Point3, Vec3};

/// Which way a ruled strip leaves its edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RuledMode {
    /// Along the face's normal.
    Normal,
    /// Along the face, away from it, square to the edge.
    Tangent,
    /// Along a fixed direction.
    Direction(Vec3),
}

/// One strip from edge `e` of `body`, `distance` along `mode`.
fn strip(
    body: &Body,
    e: EdgeId,
    distance: f64,
    mode: RuledMode,
    name: TopoName,
) -> ModelResult<Body> {
    let edge = &body.edges[e];
    if edge.degenerate {
        return Err(ModelError::Degenerate("a pole has no strip".into()));
    }
    let c = edge
        .coedges
        .first()
        .copied()
        .ok_or_else(|| ModelError::Degenerate("a free edge".into()))?;
    let ce = &body.coedges[c];
    let f = body.coedge_face(c);
    let iv = edge.interval;
    let n = 33;
    let ts: Vec<f64> = (0..n).map(|i| iv.lerp(i as f64 / (n - 1) as f64)).collect();
    let dir_at = |t: f64| -> Vec3 {
        let uv = ce.pcurve.eval(t);
        let normal = body.face_normal_at(f, uv);
        match mode {
            RuledMode::Normal => normal,
            RuledMode::Tangent => {
                // The face lies left of the coedge's run (seen from the
                // normal side): away from it is run × normal.
                let run = edge.curve.tangent(t) * if ce.forward { 1.0 } else { -1.0 };
                run.cross(normal).normalize_or_zero()
            }
            RuledMode::Direction(d) => d.normalize_or_zero(),
        }
    };
    let a_pts: Vec<Point3> = ts.iter().map(|&t| edge.curve.eval(t)).collect();
    let b_pts: Vec<Point3> = ts
        .iter()
        .zip(&a_pts)
        .map(|(&t, p)| *p + dir_at(t) * distance)
        .collect();
    // A strip needs width across the edge: the offset must not lie along it.
    let across = |t: f64| {
        let tan = edge.curve.tangent(t).normalize_or_zero();
        let d = dir_at(t) * distance;
        (d - tan * d.dot(tan)).length()
    };
    if ts.iter().any(|&t| across(t) < body.tol.linear * 10.0) {
        return Err(ModelError::Degenerate(
            "the strip has no width there (a direction along the edge?)".into(),
        ));
    }
    let mut out = Body {
        tol: body.tol,
        ..Default::default()
    };
    let va0 = out.add_vertex(
        a_pts[0],
        TopoName::derived(name.feature, "ruled_v0", &[name]),
    );
    let va1 = out.add_vertex(
        a_pts[n - 1],
        TopoName::derived(name.feature, "ruled_v1", &[name]),
    );
    let vb0 = out.add_vertex(
        b_pts[0],
        TopoName::derived(name.feature, "ruled_v2", &[name]),
    );
    let vb1 = out.add_vertex(
        b_pts[n - 1],
        TopoName::derived(name.feature, "ruled_v3", &[name]),
    );
    let ea = out.add_edge(
        edge.curve.clone(),
        iv,
        va0,
        va1,
        TopoName::derived(name.feature, "ruled_a", &[name]),
    );
    let cb = Curve3::BSpline(interp(&b_pts, &ts)?);
    let eb = out.add_edge(
        cb,
        iv,
        vb0,
        vb1,
        TopoName::derived(name.feature, "ruled_b", &[name]),
    );
    let link = |out: &mut Body, a: Point3, b: Point3, va, vb, tag: &str| -> ModelResult<EdgeId> {
        let l = Curve3::line_through(a, b)
            .ok_or_else(|| ModelError::Degenerate("a strip side of no length".into()))?;
        Ok(out.add_edge(
            l,
            cad_math::Interval::new(0.0, a.distance(b)),
            va,
            vb,
            TopoName::derived(name.feature, tag, &[name]),
        ))
    };
    let ls = link(&mut out, a_pts[0], b_pts[0], va0, vb0, "ruled_s")?;
    let le = link(&mut out, a_pts[n - 1], b_pts[n - 1], va1, vb1, "ruled_e")?;
    wall(&mut out, ea, eb, true, ls, le, name)?;
    crate::builder::build_shells(&mut out);
    Ok(out)
}

/// Ruled: a surface strip from each edge, `distance` along `mode`; strips
/// that meet are stitched into one body.
pub fn ruled(
    body: &Body,
    edges: &[EdgeId],
    distance: f64,
    mode: RuledMode,
    feature: u32,
) -> ModelResult<Body> {
    if edges.is_empty() {
        return Err(ModelError::Degenerate("select edges".into()));
    }
    if distance.abs() <= body.tol.linear * 10.0 {
        return Err(ModelError::Degenerate("the distance is zero".into()));
    }
    let strips: Vec<Body> = edges
        .iter()
        .enumerate()
        .map(|(i, &e)| {
            strip(
                body,
                e,
                distance,
                mode,
                TopoName::new(feature, 0x7275_6c00 + i as u64),
            )
        })
        .collect::<ModelResult<_>>()?;
    let refs: Vec<&Body> = strips.iter().collect();
    if refs.len() == 1 {
        return Ok(strips[0].clone());
    }
    // Strips that meet are stitched; ones that do not (tangent strips at
    // a corner) stay apart in the one body.
    stitch(&refs, body.tol.linear * 100.0, feature).or_else(|_| {
        let mut out = strips[0].clone();
        for s in &strips[1..] {
            out.absorb(s.clone());
        }
        crate::builder::build_shells(&mut out);
        Ok(out)
    })
}

/// Extend: the sheet carried on past boundary edges by `distance`, along
/// the face (tangent) or square to it (perpendicular), stitched on.
pub fn extend(
    sheet: &Body,
    edges: &[EdgeId],
    distance: f64,
    tangent: bool,
    feature: u32,
) -> ModelResult<Body> {
    if !sheet.is_sheet() {
        return Err(ModelError::Unsupported(
            "Extend works on surface bodies".into(),
        ));
    }
    if edges.iter().any(|e| sheet.edges[*e].coedges.len() != 1) {
        return Err(ModelError::InvalidProfile(
            "extend boundary edges (used by one face)".into(),
        ));
    }
    let mode = if tangent {
        RuledMode::Tangent
    } else {
        RuledMode::Normal
    };
    let strips = ruled(sheet, edges, distance, mode, feature)?;
    stitch(&[sheet, &strips], sheet.tol.linear * 100.0, feature)
}

/// What Trim cuts with.
#[derive(Clone, Debug)]
pub enum TrimTool<'a> {
    /// A plane; `keep_above` keeps the side its normal points to.
    Plane(Plane),
    /// A solid; `keep_above` keeps what is inside it.
    Solid(&'a Body),
}

/// Trim: the sheet cut by the tool, one side kept.
pub fn trim(sheet: &Body, tool: TrimTool<'_>, keep_above: bool, feature: u32) -> ModelResult<Body> {
    if !sheet.is_sheet() {
        return Err(ModelError::Unsupported(
            "Trim works on surface bodies".into(),
        ));
    }
    let split = match &tool {
        TrimTool::Plane(p) => crate::split_faces_by_plane(sheet, &[], p, feature)?,
        TrimTool::Solid(b) => crate::boolean::imprint(sheet, b, None, feature)?,
    };
    let tess = TessTol {
        chord: sheet.tol.linear * 100.0,
        angle: 10f64.to_radians(),
        max_len: 0.0,
    };
    let cache = match &tool {
        TrimTool::Solid(b) => Some(cad_brep::tess::tessellate_with_cache(b, &tess).1),
        TrimTool::Plane(_) => None,
    };
    // Which side each face lies on: a point inside it.
    let (_, fc) = cad_brep::tess::tessellate_with_cache(&split, &tess);
    let mut drop: Vec<FaceId> = Vec::new();
    for (f, _) in split.faces.iter() {
        let Some(p) = fc.faces.get(&f).and_then(|l| face_point(&split, f, l)) else {
            continue;
        };
        let above = match (&tool, &cache) {
            (TrimTool::Plane(pl), _) => (p - pl.origin).dot(pl.normal) > 0.0,
            (TrimTool::Solid(b), Some(c)) => classify_point(b, c, p) == PointClass::Inside,
            _ => true,
        };
        if above != keep_above {
            drop.push(f);
        }
    }
    if drop.len() == split.faces.len() {
        return Err(ModelError::InvalidProfile(
            "the trim removes everything".into(),
        ));
    }
    if drop.is_empty() {
        return Err(ModelError::InvalidProfile(
            "the tool does not cut the surface".into(),
        ));
    }
    let mut out = split;
    for f in drop {
        out.remove_face(f);
    }
    crate::builder::build_shells(&mut out);
    Ok(out)
}

/// A point inside a face: the middle of its outer loop's parameter box,
/// moved onto the face.
fn face_point(body: &Body, f: FaceId, loops: &cad_brep::FaceUvLoops) -> Option<Point3> {
    let face = &body.faces[f];
    let outer = loops.loops.first()?;
    // The centroid of the outer loop polygon (fine for convex pieces), else
    // a vertex nudged in.
    let n = outer.len() as f64;
    let c = outer.iter().fold(cad_math::Vec2::ZERO, |a, p| a + *p) / n;
    if loops.contains(c, 1e-9) == cad_brep::tess::UvContainment::Inside {
        return Some(face.surface.eval(c.x, c.y));
    }
    // Midpoint of a triangle of the loop.
    let a = outer[0];
    for w in outer.windows(2).skip(1) {
        let m = (a + w[0] + w[1]) / 3.0;
        if loops.contains(m, 1e-9) == cad_brep::tess::UvContainment::Inside {
            return Some(face.surface.eval(m.x, m.y));
        }
    }
    None
}

/// Delete Face without healing (surface Delete Face, the Delete key
/// on the SURFACE tab): the faces are unstitched from their neighbours and
/// removed, with the edges and vertices only they used. The rest stays one
/// body (its shells found again); a solid becomes a surface body. Refused
/// for a mesh, for no faces, and when every face would go (that is Remove).
pub fn delete_faces(body: &Body, faces: &[FaceId]) -> ModelResult<Body> {
    if body.is_mesh() {
        return Err(ModelError::Unsupported(
            "a mesh body has no faces to delete".into(),
        ));
    }
    if faces.is_empty() {
        return Err(ModelError::InvalidProfile("select faces to delete".into()));
    }
    let mut out = body.clone();
    for &f in faces {
        if out.faces.get(f).is_none() {
            return Err(ModelError::InvalidProfile(
                "a face to delete is not on the body".into(),
            ));
        }
    }
    if faces.iter().collect::<std::collections::HashSet<_>>().len() >= out.faces.len() {
        return Err(ModelError::InvalidProfile(
            "deleting every face leaves nothing: remove the body instead".into(),
        ));
    }
    for &f in faces {
        out.remove_face(f);
    }
    crate::builder::build_shells(&mut out);
    Ok(out)
}

/// Untrim: the holes of the faces (all faces when none) filled: inner loops
/// made of boundary edges are dropped.
pub fn untrim(sheet: &Body, faces: &[FaceId]) -> ModelResult<Body> {
    if !sheet.is_sheet() {
        return Err(ModelError::Unsupported(
            "Untrim works on surface bodies".into(),
        ));
    }
    let mut out = sheet.clone();
    let targets: Vec<FaceId> = if faces.is_empty() {
        out.faces.ids()
    } else {
        faces.to_vec()
    };
    let mut changed = false;
    for f in targets {
        let inner: Vec<cad_brep::LoopId> = out.faces[f]
            .loops
            .iter()
            .copied()
            .filter(|l| !out.loops[*l].outer)
            .collect();
        for l in inner {
            let free = out.loops[l]
                .coedges
                .iter()
                .all(|c| out.edges[out.coedges[*c].edge].coedges.len() == 1);
            if !free {
                continue;
            }
            let coedges = out.loops[l].coedges.clone();
            for c in coedges {
                let e = out.coedges[c].edge;
                out.coedges.remove(c);
                out.edges[e].coedges.retain(|x| *x != c);
                out.remove_edge(e);
            }
            out.loops.remove(l);
            out.faces[f].loops.retain(|x| *x != l);
            changed = true;
        }
    }
    if !changed {
        return Err(ModelError::InvalidProfile(
            "the faces have no holes to fill".into(),
        ));
    }
    crate::builder::build_shells(&mut out);
    Ok(out)
}

/// Fill: a flat face across each open loop of the sheet's boundary edges
/// that lies in a plane, stitched on (a closed result is a solid).
pub fn fill(sheet: &Body, feature: u32) -> ModelResult<Body> {
    if !sheet.is_sheet() {
        return Err(ModelError::Unsupported(
            "Fill works on surface bodies".into(),
        ));
    }
    // The boundary edges as loops.
    let free: Vec<EdgeId> = sheet
        .edges
        .iter()
        .filter(|(_, e)| e.coedges.len() == 1 && !e.degenerate)
        .map(|(id, _)| id)
        .collect();
    if free.is_empty() {
        return Err(ModelError::InvalidProfile(
            "the surface has no open edges".into(),
        ));
    }
    let mut patches: Vec<Body> = Vec::new();
    let mut used = std::collections::HashSet::new();
    for &start in &free {
        if used.contains(&start) {
            continue;
        }
        // Walk the loop through vertices of free edges.
        let mut lp = vec![start];
        used.insert(start);
        let mut v = sheet.edges[start].end;
        let first = sheet.edges[start].start;
        while v != first {
            let next = sheet.vertices[v]
                .edges
                .iter()
                .copied()
                .find(|e| free.contains(e) && !used.contains(e));
            let Some(e) = next else { break };
            used.insert(e);
            lp.push(e);
            let edge = &sheet.edges[e];
            v = if edge.start == v {
                edge.end
            } else {
                edge.start
            };
        }
        if v != first {
            continue;
        }
        // Points around it in the loop's order (an edge walked against its
        // own direction is sampled backwards, or the polygon folds over and
        // its normal cancels); flat?
        let mut pts: Vec<Point3> = Vec::with_capacity(lp.len() * LOOP_SAMPLES);
        let mut at = first;
        for e in &lp {
            let ed = &sheet.edges[*e];
            let forward = ed.start == at;
            pts.extend((0..LOOP_SAMPLES).map(|k| {
                let s = k as f64 / LOOP_SAMPLES as f64;
                ed.curve
                    .eval(ed.interval.lerp(if forward { s } else { 1.0 - s }))
            }));
            at = if forward { ed.end } else { ed.start };
        }
        let Some(frame) = plane_of(&pts, sheet.tol.linear * 100.0) else {
            return Err(ModelError::Unsupported(
                "Fill closes flat openings only (this one is not planar)".into(),
            ));
        };
        // The outline of a flat sheet is no opening: a face across it would
        // lie on the sheet itself.
        if covers_sheet(sheet, &lp, &pts, &frame) {
            continue;
        }
        let mut patch = Body {
            tol: sheet.tol,
            ..Default::default()
        };
        let mut vmap = std::collections::HashMap::new();
        let mut vertex = |patch: &mut Body, v: cad_brep::VertexId| -> cad_brep::VertexId {
            *vmap.entry(v).or_insert_with(|| {
                patch.add_vertex(sheet.vertices[v].point, sheet.vertices[v].name)
            })
        };
        let face = patch.add_face(
            Surface::plane(frame),
            true,
            TopoName::new(feature, 0x6669_6c00 + patches.len() as u64),
        );
        let l = patch.add_loop(face, true);
        let mut at = first;
        for e in &lp {
            let ed = &sheet.edges[*e];
            let (s, t) = (vertex(&mut patch, ed.start), vertex(&mut patch, ed.end));
            let ne = patch.add_edge(ed.curve.clone(), ed.interval, s, t, ed.name);
            let forward = ed.start == at;
            patch.add_coedge_auto(l, ne, forward);
            at = if forward { ed.end } else { ed.start };
        }
        crate::surface::fit_sense(&mut patch, face, l);
        crate::builder::build_shells(&mut patch);
        patches.push(patch);
    }
    if patches.is_empty() {
        return Err(ModelError::InvalidProfile(
            "no closed opening to fill".into(),
        ));
    }
    let mut all: Vec<&Body> = vec![sheet];
    all.extend(patches.iter());
    stitch(&all, sheet.tol.linear * 100.0, feature)
}

/// Points [`fill`] samples along each edge of a loop (from the edge's
/// start, the end left to the next edge). Even, so that every edge's
/// midpoint is a vertex of the sampled polygon: [`covers_sheet`] probes
/// next to it, where the polygon cannot lie inside a curved edge by the
/// chord's sagitta (a round outline would read as an opening).
const LOOP_SAMPLES: usize = 8;
const _: () = assert!(LOOP_SAMPLES.is_multiple_of(2));

/// Would a flat face across the loop `lp` (points `pts`, in `frame`) lie on
/// the sheet? True when a face along the loop lies in the loop's plane on
/// the loop's inside, as the outline of a flat sheet does (a hole's face
/// lies outside the hole).
fn covers_sheet(sheet: &Body, lp: &[EdgeId], pts: &[Point3], frame: &Frame) -> bool {
    let tol = sheet.tol.linear * 100.0;
    let poly: Vec<cad_math::Vec2> = pts.iter().map(|p| frame.world_to_uv(*p)).collect();
    let step = (sheet.bbox().diagonal() * 1e-4).max(tol);
    for &e in lp {
        let ed = &sheet.edges[e];
        let Some(&c) = ed.coedges.first() else {
            continue;
        };
        let ce = &sheet.coedges[c];
        let f = sheet.coedge_face(c);
        // The edge's middle sample (`LOOP_SAMPLES / 2`, either way round):
        // a vertex of `pts`.
        let t = ed.interval.lerp(0.5);
        debug_assert!(
            pts.iter()
                .any(|q| q.distance(ed.curve.eval(t)) <= sheet.tol.linear),
            "the probe's edge midpoint is not a sample of the loop"
        );
        let n = sheet.face_normal_at(f, ce.pcurve.eval(t));
        let p = ed.curve.eval(t);
        if n.cross(frame.z).length() > 1e-6 || (p - frame.origin).dot(frame.z).abs() > tol {
            continue;
        }
        // The face lies left of its coedge's run, seen from its normal.
        let run = ed.curve.tangent(t).normalize_or_zero() * if ce.forward { 1.0 } else { -1.0 };
        let q = frame.world_to_uv(p + n.cross(run) * step);
        return inside_polygon(&poly, q);
    }
    false
}

/// Even-odd point in polygon.
fn inside_polygon(poly: &[cad_math::Vec2], q: cad_math::Vec2) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.y > q.y) != (b.y > q.y) {
            let x = a.x + (q.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if q.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// The plane through points, if they all lie in one.
fn plane_of(pts: &[Point3], tol: f64) -> Option<Frame> {
    let c = pts.iter().fold(Vec3::ZERO, |a, p| a + *p) / pts.len() as f64;
    // Newell's normal.
    let mut n = Vec3::ZERO;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        n += Vec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    let n = n.try_normalize()?;
    pts.iter()
        .all(|p| (*p - c).dot(n).abs() < tol)
        .then(|| Frame::from_normal(c, n))
}

#[cfg(test)]
mod tests;
