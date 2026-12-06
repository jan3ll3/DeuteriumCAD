//! Mesh bodies to B-rep.
//!
//! - [`faceted_body`]: one planar face per triangle. Exact, and enough to
//!   cut, join or sketch on a small mesh.
//! - [`prismatic_body`]: flat regions of the mesh become single planar faces
//!   (with holes where the region has them), their corners moved onto the
//!   planes they share, so a printed or exported hard-surface part comes
//!   back as a CAD body with a face per flat side. Curved regions stay
//!   faceted for now; recognising cylinders, cones and freeform patches is
//!   the next step of the mesh-to-CAD work.

use crate::{ModelError, ModelResult};
use cad_brep::{Body, EdgeId, TopoName, VertexId};
use cad_geom::curve2::Line2;
use cad_geom::{Curve2, Curve3, Line3, Surface};
use cad_math::{DMat3, Frame, Interval, Point3, SpatialHash3, Tolerance, Vec3};
use cad_mesh::Mesh;
use std::collections::HashMap;

/// The mesh with vertices closer than the linear tolerance merged and the
/// triangles that collapse dropped.
/// Also returns, per kept triangle, its index in `mesh`.
#[allow(clippy::type_complexity)]
pub(crate) fn welded(
    mesh: &Mesh,
    tol: Tolerance,
) -> ModelResult<(Vec<Point3>, Vec<[usize; 3]>, Vec<usize>)> {
    if mesh.is_empty() {
        return Err(ModelError::Degenerate("the mesh has no triangles".into()));
    }
    let weld = tol.linear;
    let mut hash: SpatialHash3<u32> = SpatialHash3::new((weld * 4.0).max(1e-9));
    let mut points: Vec<Point3> = Vec::new();
    let remap: Vec<u32> = (0..mesh.vertex_count() as u32)
        .map(|i| {
            let p = mesh.point(i);
            hash.find_or_insert(p, weld, || {
                points.push(p);
                (points.len() - 1) as u32
            })
        })
        .collect();
    let mut kept: Vec<(usize, [u32; 3])> = mesh
        .triangles
        .iter()
        .map(|t| t.map(|i| remap[i as usize]))
        .enumerate()
        .filter(|(_, [a, b, c])| a != b && b != c && a != c)
        .collect();
    // Flat: no area, or so little for its size that its normal is noise.
    let flat = |t: &[u32; 3]| {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let longest = (b - a)
            .length_squared()
            .max((c - b).length_squared())
            .max((a - c).length_squared());
        (b - a).cross(c - a).length() <= (weld * weld).max(longest * 1e-10)
    };
    split_t_junctions(&mut kept, &points, &flat);
    kept.retain(|(_, t)| !flat(t));
    let original: Vec<usize> = kept.iter().map(|k| k.0).collect();
    let mut tris: Vec<[u32; 3]> = kept.into_iter().map(|k| k.1).collect();
    // Files often have a few triangles facing the wrong way; B-rep faces
    // must agree.
    cad_mesh::orient_triangles(&mut tris, |i| points[i as usize]);
    let tris: Vec<[usize; 3]> = tris.iter().map(|t| t.map(|i| i as usize)).collect();
    if tris.is_empty() {
        return Err(ModelError::Degenerate(
            "every triangle of the mesh is degenerate".into(),
        ));
    }
    Ok((points, tris, original))
}

/// Exporters close T-junctions (a vertex lying on the edge of the next
/// triangle) with flat triangles. Those are dropped, so first the triangle
/// across each one's long side is split at its middle vertex: the mesh stays
/// closed. `flat` tells the zero-area triangles.
fn split_t_junctions(
    tris: &mut Vec<(usize, [u32; 3])>,
    points: &[Point3],
    flat: &dyn Fn(&[u32; 3]) -> bool,
) {
    for _pass in 0..8 {
        let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (i, (_, t)) in tris.iter().enumerate() {
            if flat(t) {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                by_edge.entry((a.min(b), a.max(b))).or_default().push(i);
            }
        }
        let mut touched = vec![false; tris.len()];
        let mut added: Vec<(usize, [u32; 3])> = Vec::new();
        for d in 0..tris.len() {
            let t = tris[d].1;
            if !flat(&t) {
                continue;
            }
            // The middle vertex is the one opposite the longest side.
            let side = |k: usize| {
                points[t[(k + 1) % 3] as usize].distance(points[t[(k + 2) % 3] as usize])
            };
            let k = (0..3)
                .max_by(|&i, &j| side(i).total_cmp(&side(j)))
                .unwrap_or(0);
            let (m, a, b) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let Some(list) = by_edge.get(&(a.min(b), a.max(b))) else {
                continue;
            };
            let Some(&o) = list
                .iter()
                .find(|&&o| !touched[o] && !tris[o].1.contains(&m))
            else {
                continue;
            };
            let (orig, ot) = tris[o];
            let Some(j) = (0..3).find(|&j| {
                let (p, q) = (ot[j], ot[(j + 1) % 3]);
                (p == a && q == b) || (p == b && q == a)
            }) else {
                continue;
            };
            let (p, q, r) = (ot[j], ot[(j + 1) % 3], ot[(j + 2) % 3]);
            tris[o].1 = [p, m, r];
            added.push((orig, [m, q, r]));
            touched[o] = true;
        }
        if added.is_empty() {
            break;
        }
        tris.extend(added);
    }
}

/// A polyhedral body with a face per triangle of `mesh`. Vertices closer
/// than the linear tolerance are merged and the triangles that collapse
/// are dropped.
pub fn faceted_body(mesh: &Mesh, feature: u32, tol: Tolerance) -> ModelResult<Body> {
    let (points, tris, _) = welded(mesh, tol)?;
    let regions: Vec<Region> = tris
        .iter()
        .enumerate()
        .map(|(t, tri)| Region {
            tris: vec![t],
            normal: Vec3::Z,
            origin: points[tri[0]],
        })
        .collect();
    let faces: Vec<(usize, Vec<Vec<usize>>)> = tris
        .iter()
        .enumerate()
        .map(|(t, tri)| (t, vec![tri.to_vec()]))
        .collect();
    build(&points, &regions, &faces, feature, tol)
}

/// Settings of [`prismatic_body`].
#[derive(Clone, Copy, Debug)]
pub struct PrismaticOptions {
    /// Largest angle (radians) between a triangle and the plane of the
    /// region it joins.
    pub angle: f64,
    /// Largest distance (mm) of a region's vertices from its plane; `None`
    /// takes a small fraction of the mesh size.
    pub distance: Option<f64>,
}

impl Default for PrismaticOptions {
    fn default() -> Self {
        Self {
            angle: 1.0f64.to_radians(),
            distance: None,
        }
    }
}

/// What a prismatic conversion found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrismaticReport {
    /// Planar faces made from more than one triangle.
    pub planes: usize,
    /// Faces left as single triangles (curved regions).
    pub triangles: usize,
}

/// A flat region of the mesh.
struct Region {
    tris: Vec<usize>,
    normal: Vec3,
    origin: Point3,
}

impl Region {
    fn merged(&self) -> bool {
        self.tris.len() > 1
    }
}

/// A B-rep body whose flat regions are single planar faces. See the module
/// documentation.
pub fn prismatic_body(
    mesh: &Mesh,
    feature: u32,
    tol: Tolerance,
    opts: &PrismaticOptions,
    groups: Option<&cad_mesh::FaceGroups>,
) -> ModelResult<(Body, PrismaticReport)> {
    let (mut points, tris, original) = welded(mesh, tol)?;
    // Face groups bound the flat regions: a region never crosses one.
    let group_of = |t: usize| {
        groups
            .and_then(|g| g.of_triangle.get(original[t]).copied())
            .unwrap_or(0)
    };
    let nt = tris.len();
    let diag = {
        let bb = mesh.bbox();
        (bb.max - bb.min).length()
    };
    let dist = opts
        .distance
        .unwrap_or((diag * 2e-5).max(tol.linear * 100.0));
    let cos_a = opts.angle.cos();
    let normal_of =
        |pts: &[Point3], t: &[usize; 3]| (pts[t[1]] - pts[t[0]]).cross(pts[t[2]] - pts[t[0]]);
    // Neighbours across each edge (manifold edges only).
    let mut by_edge: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(nt * 3 / 2);
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    let nbr: Vec<[Option<usize>; 3]> = tris
        .iter()
        .enumerate()
        .map(|(t, tri)| {
            [0, 1, 2].map(|k| {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                match by_edge[&(a.min(b), a.max(b))].as_slice() {
                    [x, y] => Some(if *x == t { *y } else { *x }),
                    _ => None,
                }
            })
        })
        .collect();
    let border: Vec<bool> = {
        let mut b = vec![false; points.len()];
        for ((a, c), ts) in &by_edge {
            if ts.len() != 2 {
                b[*a] = true;
                b[*c] = true;
            }
        }
        b
    };
    // Grow flat regions from the largest triangles.
    let mut order: Vec<usize> = (0..nt).collect();
    let areas: Vec<f64> = tris
        .iter()
        .map(|t| normal_of(&points, t).length())
        .collect();
    order.sort_by(|a, b| areas[*b].total_cmp(&areas[*a]).then(a.cmp(b)));
    let mut region_of = vec![usize::MAX; nt];
    let mut regions: Vec<Region> = Vec::new();
    for &seed in &order {
        if region_of[seed] != usize::MAX {
            continue;
        }
        let r = regions.len();
        region_of[seed] = r;
        let mut nsum = normal_of(&points, &tris[seed]);
        let centroid = |t: &[usize; 3]| (points[t[0]] + points[t[1]] + points[t[2]]) / 3.0;
        let mut csum = centroid(&tris[seed]) * areas[seed];
        let mut asum = areas[seed];
        let mut members = vec![seed];
        let mut queue = vec![seed];
        while let Some(t) = queue.pop() {
            for u in nbr[t].into_iter().flatten() {
                if region_of[u] != usize::MAX || areas[u] <= 0.0 || group_of(u) != group_of(seed) {
                    continue;
                }
                let n = nsum.normalize();
                let c = csum / asum;
                let nu = normal_of(&points, &tris[u]) / areas[u];
                if nu.dot(n) < cos_a || tris[u].iter().any(|&v| (points[v] - c).dot(n).abs() > dist)
                {
                    continue;
                }
                region_of[u] = r;
                nsum += normal_of(&points, &tris[u]);
                csum += centroid(&tris[u]) * areas[u];
                asum += areas[u];
                members.push(u);
                queue.push(u);
            }
        }
        regions.push(Region {
            tris: members,
            normal: nsum.normalize(),
            origin: csum / asum,
        });
    }
    // Snap, trace boundaries; a region whose boundary cannot be traced is
    // split back into triangles and the rest is done again.
    let original = points.clone();
    for _round in 0..6 {
        points.clone_from(&original);
        snap(&mut points, &tris, &region_of, &regions, dist);
        let removable = removable_vertices(&points, &tris, &region_of, &regions, &border);
        let mut faces: Vec<(usize, Vec<Vec<usize>>)> = Vec::with_capacity(regions.len());
        let mut bad: Vec<usize> = Vec::new();
        for (r, reg) in regions.iter().enumerate() {
            match region_loops(r, reg, &points, &tris, &region_of, &nbr, &removable, dist) {
                Some(loops) => faces.push((r, loops)),
                None => bad.push(r),
            }
        }
        if bad.is_empty() {
            let body = build(&points, &regions, &faces, feature, tol)?;
            let planes = regions.iter().filter(|r| r.merged()).count();
            return Ok((
                body,
                PrismaticReport {
                    planes,
                    triangles: regions.len() - planes,
                },
            ));
        }
        for r in bad {
            let tris_of = std::mem::take(&mut regions[r].tris);
            let mut it = tris_of.into_iter();
            if let Some(first) = it.next() {
                regions[r].tris = vec![first];
            }
            for t in it {
                let n = normal_of(&original, &tris[t]).normalize_or_zero();
                region_of[t] = regions.len();
                regions.push(Region {
                    tris: vec![t],
                    normal: n,
                    origin: original[tris[t][0]],
                });
            }
        }
    }
    // Could not trace cleanly: the faceted body.
    faceted_body(mesh, feature, tol).map(|b| {
        let n = b.faces.len();
        (
            b,
            PrismaticReport {
                planes: 0,
                triangles: n,
            },
        )
    })
}

/// Moves each vertex onto the planes of the merged regions around it (the
/// least-squares point nearest to where it was: on one plane, on the line
/// of two, at the corner of three or more). A vertex that would move far
/// (planes nearly parallel) stays.
fn snap(
    points: &mut [Point3],
    tris: &[[usize; 3]],
    region_of: &[usize],
    regions: &[Region],
    dist: f64,
) {
    let mut planes: Vec<Vec<usize>> = vec![Vec::new(); points.len()];
    for (t, tri) in tris.iter().enumerate() {
        let r = region_of[t];
        if !regions[r].merged() {
            continue;
        }
        for &v in tri {
            if !planes[v].contains(&r) {
                planes[v].push(r);
            }
        }
    }
    let lambda = 1e-6;
    for (v, rs) in planes.iter().enumerate() {
        if rs.is_empty() {
            continue;
        }
        let p = points[v];
        let mut a = DMat3::from_diagonal(Vec3::splat(lambda));
        let mut b = p * lambda;
        for &r in rs {
            let n = regions[r].normal;
            a += DMat3::from_cols(n * n.x, n * n.y, n * n.z);
            b += n * n.dot(regions[r].origin);
        }
        if a.determinant().abs() < 1e-18 {
            continue;
        }
        let x = a.inverse() * b;
        if x.is_finite() && (x - p).length() <= 50.0 * dist {
            points[v] = x;
        }
    }
}

/// Vertices that only join two merged regions away from the mesh border:
/// they lie on the straight line where the two planes meet, so the edge
/// runs through them.
fn removable_vertices(
    points: &[Point3],
    tris: &[[usize; 3]],
    region_of: &[usize],
    regions: &[Region],
    border: &[bool],
) -> Vec<bool> {
    let mut around: Vec<[usize; 3]> = vec![[usize::MAX; 3]; points.len()];
    let mut count = vec![0u8; points.len()];
    for (t, tri) in tris.iter().enumerate() {
        let r = region_of[t];
        for &v in tri {
            if count[v] > 2 || around[v][..count[v] as usize].contains(&r) {
                continue;
            }
            if count[v] < 3 {
                around[v][count[v] as usize] = r;
            }
            count[v] += 1;
        }
    }
    (0..points.len())
        .map(|v| {
            count[v] == 2
                && !border[v]
                && regions[around[v][0]].merged()
                && regions[around[v][1]].merged()
        })
        .collect()
}

/// The boundary loops of a region (outer first, then holes), without
/// removable vertices; `None` when they do not make one outer loop with
/// holes.
#[allow(clippy::too_many_arguments)]
fn region_loops(
    r: usize,
    reg: &Region,
    points: &[Point3],
    tris: &[[usize; 3]],
    region_of: &[usize],
    nbr: &[[Option<usize>; 3]],
    removable: &[bool],
    dist: f64,
) -> Option<Vec<Vec<usize>>> {
    // Boundary half-edges, counter-clockwise about the region normal.
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut count = 0;
    for &t in &reg.tris {
        for k in 0..3 {
            let inside = nbr[t][k].is_some_and(|u| region_of[u] == r);
            if !inside {
                next.entry(tris[t][k])
                    .or_default()
                    .push(tris[t][(k + 1) % 3]);
                count += 1;
            }
        }
    }
    let mut loops: Vec<Vec<usize>> = Vec::new();
    let mut starts: Vec<usize> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut used = 0;
    for s in starts {
        while let Some(first) = next.get_mut(&s).and_then(|v| v.pop()) {
            let mut lp = vec![s];
            let mut at = first;
            used += 1;
            while at != s {
                lp.push(at);
                at = next.get_mut(&at)?.pop()?;
                used += 1;
                if lp.len() > count {
                    return None;
                }
            }
            loops.push(lp);
        }
    }
    if used != count {
        return None;
    }
    // Plane coordinates for areas and straightness.
    let frame = Frame::from_normal(reg.origin, reg.normal);
    let mut out: Vec<(f64, Vec<usize>)> = Vec::new();
    for lp in loops {
        let kept: Vec<usize> = if reg.merged() {
            let mut kept: Vec<usize> = lp.iter().copied().filter(|&v| !removable[v]).collect();
            // Straight runs along an open border.
            let mut changed = true;
            while changed && kept.len() > 3 {
                changed = false;
                for i in 0..kept.len() {
                    let (a, b, c) = (
                        points[kept[(i + kept.len() - 1) % kept.len()]],
                        points[kept[i]],
                        points[kept[(i + 1) % kept.len()]],
                    );
                    let ac = c - a;
                    let len = ac.length();
                    if len > 0.0 && (b - a).cross(ac).length() / len <= dist * 0.1 {
                        kept.remove(i);
                        changed = true;
                        break;
                    }
                }
            }
            kept
        } else {
            lp
        };
        if kept.len() < 3 {
            return None;
        }
        let uv: Vec<_> = kept.iter().map(|&v| frame.world_to_uv(points[v])).collect();
        let area: f64 = (0..uv.len())
            .map(|i| {
                let (a, b) = (uv[i], uv[(i + 1) % uv.len()]);
                a.x * b.y - b.x * a.y
            })
            .sum::<f64>()
            * 0.5;
        out.push((area, kept));
    }
    let outer = out.iter().filter(|(a, _)| *a > 0.0).count();
    if outer != 1 {
        return None;
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    Some(out.into_iter().map(|(_, l)| l).collect())
}

/// The body: a planar face per region with its loops.
fn build(
    points: &[Point3],
    regions: &[Region],
    faces: &[(usize, Vec<Vec<usize>>)],
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let mut vids: HashMap<usize, VertexId> = HashMap::new();
    // Edges by their end points: one used once (the other face to come runs
    // it the other way), and those already used twice. A segment whose
    // edge is taken or runs the same way gets an edge of its own (two
    // faces that only touch).
    let mut edge_map: HashMap<(usize, usize), Vec<(EdgeId, usize)>> = HashMap::new();
    let mut face_ids = Vec::with_capacity(faces.len());
    for (r, loops) in faces {
        let reg = &regions[*r];
        let frame = if reg.merged() {
            Frame::from_normal(reg.origin, reg.normal)
        } else {
            // A triangle: its exact plane (a least-squares fit is too loose
            // for slivers), from the corner facing the longest side.
            let l = &loops[0];
            let k = (0..3)
                .max_by(|&i, &j| {
                    let side = |i: usize| points[l[(i + 1) % 3]].distance(points[l[(i + 2) % 3]]);
                    side(i).total_cmp(&side(j))
                })
                .unwrap_or(0);
            let (a, b, c) = (points[l[k]], points[l[(k + 1) % 3]], points[l[(k + 2) % 3]]);
            match (b - a).cross(c - a).try_normalize() {
                Some(n) => Frame::from_normal((a + b + c) / 3.0, n),
                None => continue,
            }
        };
        let fid = body.add_face(
            Surface::plane(frame),
            true,
            TopoName::new(feature, *r as u64),
        );
        for (li, lp) in loops.iter().enumerate() {
            let lid = body.add_loop(fid, li == 0);
            for k in 0..lp.len() {
                let (a, b) = (lp[k], lp[(k + 1) % lp.len()]);
                for v in [a, b] {
                    vids.entry(v).or_insert_with(|| {
                        body.add_vertex(points[v], TopoName::new(feature, 1_000_000 + v as u64))
                    });
                }
                let key = (a.min(b), a.max(b));
                let open = edge_map.get_mut(&key).and_then(|v| {
                    v.iter_mut()
                        .find(|(e, uses)| *uses == 1 && body.edges[*e].start == vids[&b])
                });
                let (eid, forward) = match open {
                    Some((e, uses)) => {
                        *uses += 1;
                        (*e, false)
                    }
                    None => {
                        let (pa, pb) = (points[a], points[b]);
                        let line = Line3::through(pa, pb).ok_or_else(|| {
                            ModelError::Degenerate("zero-length edge in the mesh".into())
                        })?;
                        let name = TopoName::derived(
                            feature,
                            "edge",
                            &[body.vertices[vids[&a]].name, body.vertices[vids[&b]].name],
                        );
                        let e = body.add_edge(
                            Curve3::Line(line),
                            Interval::raw(0.0, pa.distance(pb)),
                            vids[&a],
                            vids[&b],
                            name,
                        );
                        edge_map.entry(key).or_default().push((e, 1));
                        (e, true)
                    }
                };
                let e = &body.edges[eid];
                let start = frame.world_to_uv(body.vertices[e.start].point);
                let end = frame.world_to_uv(body.vertices[e.end].point);
                let pc = Curve2::Line(Line2 {
                    origin: start,
                    dir: (end - start).normalize_or_zero(),
                });
                body.add_coedge(lid, eid, forward, pc);
            }
        }
        face_ids.push(fid);
    }
    let closed = edge_map.values().flatten().all(|(_, uses)| *uses == 2);
    body.add_shell(face_ids, closed);
    Ok(body)
}

/// Closest-point queries against a body: the triangles of a mesh body, the
/// fine tessellation (within 0.005 mm of the faces) of a B-rep body.
pub fn proximity_of(body: &Body) -> cad_mesh::Proximity {
    if let Some(m) = &body.mesh {
        return cad_mesh::Proximity::new(m);
    }
    let tess = cad_brep::tessellate(body, &cad_geom::TessTol::fine());
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for f in &tess.faces {
        let base = positions.len() as u32;
        positions.extend_from_slice(&f.positions);
        triangles.extend(
            f.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| t.map(|i| i + base)),
        );
    }
    cad_mesh::Proximity::from_triangles(&positions, &triangles)
}

/// The default deviation tolerance for a mesh: 0.1 % of its diagonal.
pub fn deviation_tolerance(mesh: &Mesh) -> f64 {
    let bb = mesh.bbox();
    ((bb.max - bb.min).length() * 1e-3).max(1e-6)
}

/// How far the vertices of `mesh` are from the faces of `body`
/// ([`proximity_of`]): signed distances per mesh vertex (positive outside)
/// and their statistics at `tolerance` (`None`: [`deviation_tolerance`]).
pub fn mesh_deviation(
    mesh: &Mesh,
    body: &Body,
    tolerance: Option<f64>,
) -> (Vec<f64>, cad_mesh::Deviation) {
    let tol = tolerance.unwrap_or_else(|| deviation_tolerance(mesh));
    let near = proximity_of(body);
    let points: Vec<Point3> = (0..mesh.vertex_count() as u32)
        .map(|i| mesh.point(i))
        .collect();
    let d = near.distances(&points);
    let stats = cad_mesh::Deviation::of(&d, tol);
    (d, stats)
}
