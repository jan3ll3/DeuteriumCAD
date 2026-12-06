//! Hybrid mesh to B-rep conversion (`docs/behaviour/mesh-to-cad.md`
//! §2.1): the Prismatic method done with exact edges.
//!
//! 1. **Groups.** The mesh body's face groups, or Fast groups. Each
//!    connected piece of a group is a region.
//! 2. **Fit.** Each region's vertices (with area-weighted vertex normals)
//!    get the simplest analytic surface within the tolerance (from
//!    [`fit_all`]) whose normals follow the mesh's and from which the
//!    midpoints of the mesh edges do not bulge away (see [`best_fit`]).
//!    Nearly coaxial neighbours (a cylinder and the plane it stands on, a
//!    cone on a cylinder) are made exactly coaxial and their radii
//!    refitted, so their edges are exact circles; every frame is made
//!    canonical, so circles, planes and surfaces about one axis share their
//!    `x` (exact pcurves, seams in line).
//! 3. **Topology from the mesh.** Boundary chains between regions (runs of
//!    mesh edges between corners where three or more regions meet, or
//!    closed runs), each region's loops of chains.
//! 4. **Geometry.** Corners are the points on all incident surfaces nearest
//!    the mesh corner (Gauss-Newton); an edge is the intersection of its two
//!    surfaces near the chain: a line or a circle when one lies on both,
//!    otherwise a B-spline through chain points projected onto both
//!    surfaces. Nearly tangent neighbours get an edge on one surface with a
//!    tolerance (the gap to the other).
//! 5. **Faces.** A face per region on its surface: discs as traced; on
//!    periodic surfaces a band (two loops winding round the axis) gets a
//!    seam, and a cap round a sphere's pole or a cone's apex gets a seam to
//!    the pole and a degenerate edge there.
//! 6. **Fallback.** A region without an analytic fit (freeform) stays
//!    faceted the way Prismatic does it: its flat pieces become planar
//!    faces and the rest a planar face per triangle, with their vertices on
//!    the shared boundary moved onto the analytic neighbours so those edges
//!    stay exact (plane/surface intersections). A region whose build fails
//!    (unsupported topology, an edge that cannot be made, validation) drops
//!    a level (fitted surface, flat pieces, triangles) and the build runs
//!    again; if nothing works the whole mesh is faceted. Never panics;
//!    deterministic.
//!
//! Before all that the welded mesh's T-junctions (vertices on another
//! triangle's edge, closed by zero-area triangles in many exported files)
//! are split, so the mesh stays closed.

mod geom;
mod topo;

use self::geom::{
    GeoCtx, axis_of, canonical_surface, edge_geometry, into_span, residual, solve_vertex,
    span_start,
};
use self::topo::{Chain, NONE, Use, boundary, loop_segments};
use crate::ModelResult;
use crate::mesh::{faceted_body, welded};
use cad_brep::validate::{ValidationIssue, validate};
use cad_brep::{Body, EdgeId, FaceId, TopoName, VertexId};
use cad_geom::fit_surface::{FitSample, fit_all};
use cad_geom::surface::SurfaceKind;
use cad_geom::{Curve3, Surface};
use cad_math::{DMat3, Frame, Interval, Point3, Tolerance, Vec2, Vec3};
use cad_mesh::{FaceGroups, FastOptions, Mesh};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{FRAC_PI_2, TAU};

/// Settings of [`hybrid_body`].
#[derive(Clone, Copy, Debug, Default)]
pub struct HybridOptions {
    /// Largest distance (mm) of a group's vertices from its fitted surface;
    /// `None` takes 0.1 % of the mesh diagonal, but no more than 0.2 % of
    /// the group's own size, and at least 0.001 mm.
    pub tolerance: Option<f64>,
    /// Face groups made when the mesh body has none.
    pub groups: FastOptions,
}

/// What a hybrid conversion made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HybridReport {
    /// Regions considered (connected pieces of face groups).
    pub groups: usize,
    /// Planar faces.
    pub planes: usize,
    /// Cylindrical faces.
    pub cylinders: usize,
    /// Conical faces.
    pub cones: usize,
    /// Spherical faces.
    pub spheres: usize,
    /// Toroidal faces.
    pub tori: usize,
    /// Regions with no analytic surface within the tolerance, left faceted.
    pub freeform: usize,
    /// Face group ids whose analytic build failed and were left faceted.
    pub fallback: Vec<u32>,
    /// Planar faces made from flat pieces of freeform and fallback
    /// regions (as Prismatic makes them).
    pub flat: usize,
    /// Planar triangle faces (what is left of freeform and fallback
    /// regions).
    pub facets: usize,
    /// Fitting tolerance used (mm).
    pub tolerance: f64,
    /// Largest edge or vertex tolerance in the body (mm; 0 when every edge
    /// lies on its faces within the modelling resolution).
    pub max_gap: f64,
    /// Nothing could be built analytically: the faceted body.
    pub faceted: bool,
}

impl HybridReport {
    /// Analytic faces.
    pub fn analytic(&self) -> usize {
        self.planes + self.cylinders + self.cones + self.spheres + self.tori
    }
}

/// A connected piece of a face group.
struct Base {
    tris: Vec<usize>,
    group: u32,
    comp: u32,
    area: f64,
}

struct Fitted {
    surface: Surface,
    samples: Vec<FitSample>,
    tol: f64,
}

/// The simplest analytic surface within `tol` of every sample and facing
/// the way the mesh does, unless a later kind (in
/// [`cad_geom::fit_surface::FIT_ORDER`]) is several times closer: then that
/// one (a short cylinder band also fits a sphere within a loose tolerance,
/// but the cylinder fits it exactly).
///
/// The mesh's edges are chords of the surface: their midpoints (`mids`)
/// must stay within a few tolerances of it too, or a surface through the
/// vertices of a coarse group (two flat strips meeting at a crease fit a
/// sphere through their six corners) would bulge away from its triangles.
fn best_fit(samples: &[FitSample], mids: &[Point3], tol: f64) -> Option<Surface> {
    let mut best: Option<cad_geom::fit_surface::SurfaceFit> = None;
    for f in fit_all(samples) {
        if f.kind == SurfaceKind::BSpline
            || f.max.is_nan()
            || f.max > tol
            || !normals_agree(&f.surface, samples)
            || mids
                .iter()
                .map(|&m| f.surface.distance(m))
                .any(|d| d.is_nan() || d > tol * 3.0)
        {
            continue;
        }
        match &best {
            None => best = Some(f),
            Some(b) if f.max < b.max * 0.25 => best = Some(f),
            _ => {}
        }
    }
    best.map(|f| f.surface)
}

/// A face to be: an analytic region or a single triangle (facet).
struct Region {
    tris: Vec<usize>,
    base: usize,
    surface: Option<Surface>,
    same_sense: bool,
    area: f64,
    name: TopoName,
    /// A flat piece of a region without its own surface.
    piece: bool,
}

/// How a face's loops sit on its surface.
enum Topo {
    /// Loops as traced, the outer one first.
    Disc(Vec<usize>),
    /// Two loops winding round the period of `u` (or `v`), joined by a seam
    /// at `val`.
    Band {
        in_v: bool,
        val: f64,
        loops: [usize; 2],
        splits: [usize; 2],
        holes: Vec<usize>,
    },
    /// One loop round a pole (sphere) or apex (cone), a seam at `u = val`.
    Pole {
        val: f64,
        lp: usize,
        split: usize,
        winding: i64,
        pole: Point3,
        holes: Vec<usize>,
    },
}

/// A vertex where a seam crosses a chain.
struct Split {
    chain: usize,
    pos: f64,
    point: Point3,
    seam: Surface,
}

/// A piece of a chain between two vertices: one B-rep edge.
struct SubEdge {
    chain: usize,
    start: usize,
    end: usize,
    from: f64,
    to: f64,
    closed: bool,
}

/// A B-rep vertex to be.
enum VKind {
    Mesh(usize),
    Split(usize),
}

/// Why an attempt failed: the regions (by base index) to facet next time.
type Blame = Vec<usize>;

/// A B-rep body from a mesh by the Hybrid method (see the module
/// documentation). `groups` are the mesh body's face groups (Fast groups
/// with `opts.groups` are made when `None` or not matching the mesh).
pub fn hybrid_body(
    mesh: &Mesh,
    groups: Option<&FaceGroups>,
    feature: u32,
    tol: Tolerance,
    opts: &HybridOptions,
) -> ModelResult<(Body, HybridReport)> {
    let (points, tris, original) = welded(mesh, tol)?;
    let computed;
    let groups = match groups {
        Some(g) if g.of_triangle.len() == mesh.triangle_count() => g,
        _ => {
            computed = cad_mesh::fast_groups(mesh, &opts.groups);
            &computed
        }
    };
    let group_of: Vec<u32> = original.iter().map(|&o| groups.of_triangle[o]).collect();
    let nbr = neighbours(&tris);
    let bases = components(&points, &tris, &nbr, &group_of);
    let diag = {
        let bb = mesh.bbox();
        (bb.max - bb.min).length()
    };
    let fit_tol = opts
        .tolerance
        .filter(|t| *t > 0.0)
        .unwrap_or((diag * 1e-3).max(1e-3));
    let ctx = GeoCtx {
        linear: tol.linear,
        fit_tol,
        near: fit_tol * 10.0,
        exact: (tol.linear * 0.1).max(diag * 1e-11),
        curve_tol: (fit_tol * 1e-2).clamp(tol.linear, 1e-4),
    };
    let fits: Vec<Option<Fitted>> = bases
        .par_iter()
        .map(|b| {
            let samples = vertex_samples(&points, &tris, &b.tris);
            if samples.len() < 4 {
                return None;
            }
            // By default the tolerance also stays below a small share of
            // the region's own size, so a short cylinder is not taken for a
            // sphere, nor a thin tube for some other surface.
            let tol = match opts.tolerance.filter(|t| *t > 0.0) {
                Some(t) => t,
                None => {
                    let bb = cad_math::Aabb3::from_points(samples.iter().map(|s| s.point));
                    fit_tol.min(((bb.max - bb.min).length() * 2e-3).max(1e-3))
                }
            };
            let mids: Vec<Point3> = b
                .tris
                .iter()
                .flat_map(|&t| {
                    let [p, q, r] = tris[t].map(|v| points[v]);
                    [(p + q) * 0.5, (q + r) * 0.5, (r + p) * 0.5]
                })
                .collect();
            let surface = best_fit(&samples, &mids, tol)?;
            Some(Fitted {
                surface,
                samples,
                tol,
            })
        })
        .collect();
    // Flat pieces of every region, for those that end up without an
    // analytic surface.
    let flat_dist = (diag * 2e-5).max(tol.linear * 100.0);
    let pieces: Vec<Vec<Piece>> = bases
        .par_iter()
        .map(|b| flat_pieces(&points, &tris, &nbr, &b.tris, flat_dist))
        .collect();
    let mesh_in = MeshIn {
        points: &points,
        tris: &tris,
        original: &original,
        nbr: &nbr,
        bases: &bases,
        fits: &fits,
        pieces: &pieces,
    };
    // 0: the fitted surface, 1: flat pieces, 2: a face per triangle.
    let mut level: Vec<u8> = fits.iter().map(|f| u8::from(f.is_none())).collect();
    for _round in 0..16 {
        match attempt(&mesh_in, &level, feature, tol, &ctx) {
            Ok((body, mut report)) => {
                report.groups = bases.len();
                report.tolerance = fit_tol;
                report.freeform = fits.iter().filter(|f| f.is_none()).count();
                let mut fb: Vec<u32> = (0..bases.len())
                    .filter(|&b| fits[b].is_some() && level[b] > 0)
                    .map(|b| bases[b].group)
                    .collect();
                fb.sort_unstable();
                fb.dedup();
                report.fallback = fb;
                return Ok((body, report));
            }
            Err(mut blame) => {
                blame.sort_unstable();
                blame.dedup();
                blame.retain(|&b| level[b] < 2);
                if blame.is_empty() {
                    break;
                }
                for b in blame {
                    level[b] += 1;
                }
            }
        }
    }
    let body = faceted_body(mesh, feature, tol)?;
    let report = HybridReport {
        groups: bases.len(),
        facets: body.faces.len(),
        tolerance: fit_tol,
        faceted: true,
        ..Default::default()
    };
    Ok((body, report))
}

/// The welded mesh and what is computed once.
struct MeshIn<'a> {
    points: &'a [Point3],
    tris: &'a [[usize; 3]],
    original: &'a [usize],
    nbr: &'a [[Option<usize>; 3]],
    bases: &'a [Base],
    fits: &'a [Option<Fitted>],
    pieces: &'a [Vec<Piece>],
}

/// A flat piece of a region: its triangles and, for more than one, the
/// plane they lie on.
struct Piece {
    tris: Vec<usize>,
    plane: Option<Surface>,
}

/// A region's triangles grown into flat pieces (as the Prismatic method
/// does): from the largest triangle, neighbours within a degree of the
/// piece's normal and `dist` of its plane join.
fn flat_pieces(
    points: &[Point3],
    tris: &[[usize; 3]],
    nbr: &[[Option<usize>; 3]],
    members: &[usize],
    dist: f64,
) -> Vec<Piece> {
    let cos_a = 1f64.to_radians().cos();
    let local: HashMap<usize, usize> = members.iter().enumerate().map(|(i, &t)| (t, i)).collect();
    let normal = |t: usize| {
        let [a, b, c] = tris[t].map(|v| points[v]);
        (b - a).cross(c - a)
    };
    let centroid = |t: usize| (points[tris[t][0]] + points[tris[t][1]] + points[tris[t][2]]) / 3.0;
    let mut order: Vec<usize> = members.to_vec();
    order.sort_by(|&a, &b| {
        normal(b)
            .length()
            .total_cmp(&normal(a).length())
            .then(a.cmp(&b))
    });
    let mut taken = vec![false; members.len()];
    let mut out = Vec::new();
    for seed in order {
        if taken[local[&seed]] {
            continue;
        }
        taken[local[&seed]] = true;
        let mut nsum = normal(seed);
        let mut csum = centroid(seed) * nsum.length();
        let mut asum = nsum.length();
        let mut piece = vec![seed];
        let mut stack = vec![seed];
        while let Some(t) = stack.pop() {
            for u in nbr[t].into_iter().flatten() {
                let Some(&lu) = local.get(&u) else {
                    continue;
                };
                if taken[lu] || asum <= 0.0 {
                    continue;
                }
                let nu = normal(u);
                let au = nu.length();
                let n = nsum.normalize_or_zero();
                let c = csum / asum;
                if au <= 0.0
                    || nu.dot(n) < cos_a * au
                    || tris[u].iter().any(|&v| (points[v] - c).dot(n).abs() > dist)
                {
                    continue;
                }
                taken[lu] = true;
                nsum += nu;
                csum += centroid(u) * au;
                asum += au;
                piece.push(u);
                stack.push(u);
            }
        }
        piece.sort_unstable();
        let plane = (piece.len() > 1 && asum > 0.0)
            .then(|| Surface::plane(Frame::from_normal(csum / asum, nsum.normalize())));
        out.push(Piece { tris: piece, plane });
    }
    out
}

/// Neighbour across each edge of each triangle (manifold edges only).
fn neighbours(tris: &[[usize; 3]]) -> Vec<[Option<usize>; 3]> {
    let mut by_edge: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(tris.len() * 2);
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    tris.iter()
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
        .collect()
}

fn tri_area(points: &[Point3], t: &[usize; 3]) -> f64 {
    0.5 * (points[t[1]] - points[t[0]])
        .cross(points[t[2]] - points[t[0]])
        .length()
}

/// Connected pieces of the face groups, in order of first triangle.
fn components(
    points: &[Point3],
    tris: &[[usize; 3]],
    nbr: &[[Option<usize>; 3]],
    group_of: &[u32],
) -> Vec<Base> {
    let mut seen = vec![false; tris.len()];
    let mut comps: HashMap<u32, u32> = HashMap::new();
    let mut out = Vec::new();
    for seed in 0..tris.len() {
        if seen[seed] {
            continue;
        }
        seen[seed] = true;
        let g = group_of[seed];
        let mut members = vec![seed];
        let mut stack = vec![seed];
        while let Some(t) = stack.pop() {
            for u in nbr[t].into_iter().flatten() {
                if !seen[u] && group_of[u] == g {
                    seen[u] = true;
                    members.push(u);
                    stack.push(u);
                }
            }
        }
        members.sort_unstable();
        let comp = comps.entry(g).or_insert(0);
        let area = members.iter().map(|&t| tri_area(points, &tris[t])).sum();
        out.push(Base {
            tris: members,
            group: g,
            comp: *comp,
            area,
        });
        *comp += 1;
    }
    out
}

/// A region's vertices with area-weighted vertex normals (from its own
/// triangles) and a third of the incident area as weight.
fn vertex_samples(points: &[Point3], tris: &[[usize; 3]], members: &[usize]) -> Vec<FitSample> {
    let mut acc: BTreeMap<usize, (Vec3, f64)> = BTreeMap::new();
    for &t in members {
        let tri = &tris[t];
        let n = (points[tri[1]] - points[tri[0]]).cross(points[tri[2]] - points[tri[0]]);
        let a = 0.5 * n.length();
        for &v in tri {
            let e = acc.entry(v).or_insert((Vec3::ZERO, 0.0));
            e.0 += n;
            e.1 += a / 3.0;
        }
    }
    acc.into_iter()
        .map(|(v, (n, w))| FitSample::weighted(points[v], n.normalize_or_zero(), w))
        .collect()
}

/// One try at the body, each region at its `level` (see [`hybrid_body`]).
fn attempt(
    m: &MeshIn,
    level: &[u8],
    feature: u32,
    tol: Tolerance,
    ctx: &GeoCtx,
) -> Result<(Body, HybridReport), Blame> {
    let (points, tris) = (m.points, m.tris);
    // Regions.
    let mut regions: Vec<Region> = Vec::new();
    let mut region_of = vec![0usize; tris.len()];
    for (bi, b) in m.bases.iter().enumerate() {
        match (&m.fits[bi], level[bi]) {
            (Some(f), 0) => {
                for &t in &b.tris {
                    region_of[t] = regions.len();
                }
                regions.push(Region {
                    tris: b.tris.clone(),
                    base: bi,
                    surface: Some(f.surface.clone()),
                    same_sense: true,
                    area: b.area,
                    name: TopoName::new(feature, ((b.group as u64) << 24) | b.comp as u64),
                    piece: false,
                });
            }
            (_, 1) => {
                for (k, p) in m.pieces[bi].iter().enumerate() {
                    for &t in &p.tris {
                        region_of[t] = regions.len();
                    }
                    let name = match &p.plane {
                        Some(_) => TopoName::derived(
                            feature,
                            "flat",
                            &[
                                TopoName::new(0, b.group as u64),
                                TopoName::new(1, b.comp as u64),
                                TopoName::new(2, k as u64),
                            ],
                        ),
                        None => TopoName::new(feature, (1u64 << 56) | m.original[p.tris[0]] as u64),
                    };
                    regions.push(Region {
                        tris: p.tris.clone(),
                        base: bi,
                        surface: p.plane.clone(),
                        same_sense: true,
                        area: p.tris.iter().map(|&t| tri_area(points, &tris[t])).sum(),
                        name,
                        piece: true,
                    });
                }
            }
            _ => {
                for &t in &b.tris {
                    region_of[t] = regions.len();
                    regions.push(Region {
                        tris: vec![t],
                        base: bi,
                        surface: None,
                        same_sense: true,
                        area: tri_area(points, &tris[t]),
                        name: TopoName::new(feature, (1u64 << 56) | m.original[t] as u64),
                        piece: false,
                    });
                }
            }
        }
    }
    let nr = regions.len();
    // Analytic neighbours.
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nr];
    for (t, ns) in m.nbr.iter().enumerate() {
        for u in ns.iter().flatten() {
            let (a, b) = (region_of[t], region_of[*u]);
            if a != b {
                adj[a].push(b);
            }
        }
    }
    for a in &mut adj {
        a.sort_unstable();
        a.dedup();
    }
    // Coaxial alignment and canonical frames.
    {
        let mut surfs: Vec<Option<Surface>> = regions.iter().map(|r| r.surface.clone()).collect();
        let samples: Vec<&[FitSample]> = regions
            .iter()
            .map(|r| match (&r.surface, &m.fits[r.base]) {
                (Some(_), Some(f)) if !r.piece => f.samples.as_slice(),
                _ => &[][..],
            })
            .collect();
        let areas: Vec<f64> = regions.iter().map(|r| r.area).collect();
        let tols: Vec<f64> = regions
            .iter()
            .map(|r| m.fits[r.base].as_ref().map_or(ctx.fit_tol, |f| f.tol))
            .collect();
        let sphere_axis = align(&mut surfs, &areas, &adj, &samples, &tols, ctx.fit_tol);
        for (r, s) in surfs.into_iter().enumerate() {
            regions[r].surface = s.map(|s| canonical_surface(&s, sphere_axis[r]));
        }
    }
    // Orientation: the surface normal against the mesh's.
    for reg in regions.iter_mut() {
        if let Some(s) = &reg.surface {
            let mut dot = 0.0;
            for &t in &reg.tris {
                let tri = &tris[t];
                let n = (points[tri[1]] - points[tri[0]]).cross(points[tri[2]] - points[tri[0]]);
                let c = (points[tri[0]] + points[tri[1]] + points[tri[2]]) / 3.0;
                let (u, v) = s.closest_point(c);
                dot += n.dot(s.normal(u, v));
            }
            reg.same_sense = dot >= 0.0;
        }
    }
    // Boundary.
    let bd = boundary(tris, m.nbr, &region_of, nr, points.len()).map_err(|bad| {
        bad.into_iter()
            .flat_map(|r| blame(r, &regions, &adj))
            .collect::<Vec<_>>()
    })?;
    let chains = &bd.chains;
    // Face topology and seams.
    let mut splits: Vec<Split> = Vec::new();
    let mut topos: Vec<Topo> = Vec::with_capacity(nr);
    let mut bad: Blame = Vec::new();
    for (r, reg) in regions.iter().enumerate() {
        match face_topology(reg, &bd.loops[r], chains, &bd.corner, points, tris, ctx) {
            Some((t, mut s)) => {
                // Split ids are local to the face; make them global.
                let base = splits.len();
                let t = match t {
                    Topo::Band {
                        in_v,
                        val,
                        loops,
                        splits: sp,
                        holes,
                    } => Topo::Band {
                        in_v,
                        val,
                        loops,
                        splits: [sp[0] + base, sp[1] + base],
                        holes,
                    },
                    Topo::Pole {
                        val,
                        lp,
                        split,
                        winding,
                        pole,
                        holes,
                    } => Topo::Pole {
                        val,
                        lp,
                        split: split + base,
                        winding,
                        pole,
                        holes,
                    },
                    d => d,
                };
                splits.append(&mut s);
                topos.push(t);
            }
            None => {
                bad.extend(blame(r, &regions, &adj));
                topos.push(Topo::Disc(Vec::new()));
            }
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    // Mesh vertices on the boundary, moved onto their analytic surfaces.
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); points.len()];
    for (t, tri) in tris.iter().enumerate() {
        for &v in tri {
            let r = region_of[t];
            if regions[r].surface.is_some() && !incident[v].contains(&r) {
                incident[v].push(r);
            }
        }
    }
    let on_boundary: Vec<bool> = {
        let mut b = vec![false; points.len()];
        for c in chains {
            for &v in &c.verts {
                b[v] = true;
            }
        }
        b
    };
    let limit = ctx.fit_tol * 50.0;
    let snapped: Vec<(Point3, f64)> = (0..points.len())
        .into_par_iter()
        .map(|v| {
            if !on_boundary[v] || incident[v].is_empty() {
                return (points[v], 0.0);
            }
            let surfs: Vec<&Surface> = incident[v]
                .iter()
                .filter_map(|&r| regions[r].surface.as_ref())
                .collect();
            solve_vertex(points[v], &surfs, limit)
        })
        .collect();
    // Facet planes through their moved corners.
    let mut planes: Vec<Option<Surface>> = vec![None; nr];
    for (r, reg) in regions.iter().enumerate() {
        if reg.surface.is_some() {
            continue;
        }
        let tri = tris[reg.tris[0]];
        match facet_plane(tri.map(|v| snapped[v].0)) {
            Some(s) => planes[r] = Some(s),
            None => bad.extend(blame(r, &regions, &adj)),
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    let surface_of = |r: usize| -> Option<&Surface> {
        if r == NONE {
            None
        } else {
            regions[r].surface.as_ref().or(planes[r].as_ref())
        }
    };
    // Vertices and edges along the chains.
    let mut vkinds: Vec<VKind> = Vec::new();
    let mut mesh_vid: HashMap<usize, usize> = HashMap::new();
    let mut split_vid: Vec<usize> = vec![usize::MAX; splits.len()];
    let mut by_chain: Vec<Vec<usize>> = vec![Vec::new(); chains.len()];
    for (i, s) in splits.iter().enumerate() {
        by_chain[s.chain].push(i);
    }
    let mut subs: Vec<SubEdge> = Vec::new();
    let mut chain_edges: Vec<Vec<usize>> = vec![Vec::new(); chains.len()];
    let mut mesh_vertex = |v: usize, vk: &mut Vec<VKind>| -> usize {
        *mesh_vid.entry(v).or_insert_with(|| {
            vk.push(VKind::Mesh(v));
            vk.len() - 1
        })
    };
    // Split vertices with the seams through them.
    let mut split_seams: Vec<Vec<usize>> = Vec::new();
    for (c, ch) in chains.iter().enumerate() {
        let mut list = std::mem::take(&mut by_chain[c]);
        list.sort_by(|&a, &b| splits[a].pos.total_cmp(&splits[b].pos).then(a.cmp(&b)));
        // Vertex per distinct split (a seam shared by coaxial faces is one).
        let mut stops: Vec<(f64, usize)> = Vec::new();
        for &s in &list {
            // Seams crossing at the same place (coaxial faces with one seam
            // plane) share a vertex.
            if let Some(&(pos, vid)) = stops.last()
                && let VKind::Split(first) = vkinds[vid]
                && ((splits[s].pos - pos).abs() < 1e-6
                    || splits[first].point.distance(splits[s].point) <= ctx.linear)
            {
                split_vid[s] = vid;
                if let Some(seams) = split_seams.get_mut(vid) {
                    seams.push(s);
                }
                continue;
            }
            vkinds.push(VKind::Split(s));
            let vid = vkinds.len() - 1;
            if split_seams.len() < vkinds.len() {
                split_seams.resize(vkinds.len(), Vec::new());
            }
            split_seams[vid].push(s);
            split_vid[s] = vid;
            stops.push((splits[s].pos, vid));
        }
        let n = (ch.verts.len() - 1) as f64;
        let mut push = |subs: &mut Vec<SubEdge>, start: usize, end: usize, from, to| {
            chain_edges[c].push(subs.len());
            subs.push(SubEdge {
                chain: c,
                start,
                end,
                from,
                to,
                // One vertex on a loop: a closed curve.
                closed: start == end,
            });
        };
        if ch.closed {
            if stops.is_empty() {
                let v = mesh_vertex(ch.verts[0], &mut vkinds);
                push(&mut subs, v, v, 0.0, n);
            } else {
                for i in 0..stops.len() {
                    let (a, va) = stops[i];
                    let (b, vb) = if i + 1 < stops.len() {
                        stops[i + 1]
                    } else {
                        (stops[0].0 + n, stops[0].1)
                    };
                    push(&mut subs, va, vb, a, b);
                }
            }
        } else {
            let first = mesh_vertex(ch.verts[0], &mut vkinds);
            let last = mesh_vertex(*ch.verts.last().unwrap(), &mut vkinds);
            let mut prev = (0.0, first);
            for &(pos, vid) in &stops {
                push(&mut subs, prev.1, vid, prev.0, pos);
                prev = (pos, vid);
            }
            push(&mut subs, prev.1, last, prev.0, n);
        }
    }
    split_seams.resize(vkinds.len(), Vec::new());
    // Vertex positions.
    let vertex_pos: Vec<(Point3, f64)> = vkinds
        .par_iter()
        .enumerate()
        .map(|(vid, k)| match k {
            VKind::Mesh(v) => snapped[*v],
            VKind::Split(s) => {
                let sp = &splits[*s];
                let ch = &chains[sp.chain];
                let mut surfs: Vec<&Surface> = Vec::new();
                surfs.extend(surface_of(ch.left));
                surfs.extend(surface_of(ch.right));
                for &o in &split_seams[vid] {
                    surfs.push(&splits[o].seam);
                }
                solve_vertex(sp.point, &surfs, limit)
            }
        })
        .collect();
    // Edge geometry.
    let chain_point = |c: &Chain, i: usize| snapped[c.verts[i % (c.verts.len() - 1)]].0;
    let geoms: Vec<Result<geom::EdgeGeom, Blame>> = subs
        .par_iter()
        .map(|e| {
            let ch = &chains[e.chain];
            let mut pts = vec![vertex_pos[e.start].0];
            let lo = e.from.floor() as usize + 1;
            let hi = e.to.ceil() as usize;
            for i in lo..hi {
                pts.push(chain_point(ch, i));
            }
            pts.push(vertex_pos[e.end].0);
            pts.dedup_by(|a, b| a.distance(*b) <= ctx.linear * 0.1);
            if pts.len() < 2 || (pts.len() == 2 && e.closed) {
                return Err(edge_blame(ch, &regions, &adj));
            }
            let sa = surface_of(ch.left);
            let sb = surface_of(ch.right);
            let surfs: Vec<&Surface> = sa.into_iter().chain(sb).collect();
            let axes: Vec<Vec3> = surfs
                .iter()
                .filter_map(|s| s.frame().map(|f| f.z))
                .collect();
            if let Some(g) = edge_geometry(&pts, e.closed, &surfs, &axes, ctx) {
                return Ok(g);
            }
            // Nearly tangent faces: the edge on the larger analytic one,
            // with the gap to the other as its tolerance.
            if surfs.len() == 2 {
                let (pl, pr) = (ch.left, ch.right);
                let key = |r: usize| {
                    (
                        regions[r].surface.is_some(),
                        regions[r].area,
                        std::cmp::Reverse(r),
                    )
                };
                let (primary, other) = if key(pl)
                    .partial_cmp(&key(pr))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    == std::cmp::Ordering::Less
                {
                    (sb.unwrap(), sa.unwrap())
                } else {
                    (sa.unwrap(), sb.unwrap())
                };
                if let Some(mut g) = edge_geometry(&pts, e.closed, &[primary], &axes, ctx) {
                    let n = 64;
                    let gap = (0..=n)
                        .map(|k| {
                            let t = g.interval.lerp(k as f64 / n as f64);
                            residual(g.curve.eval(t), &[other])
                        })
                        .fold(0.0, f64::max);
                    if gap <= ctx.fit_tol * 2.0 {
                        g.deviation = g.deviation.max(gap);
                        return Ok(g);
                    }
                }
            }
            Err(edge_blame(ch, &regions, &adj))
        })
        .collect();
    let mut gs: Vec<geom::EdgeGeom> = Vec::with_capacity(geoms.len());
    for g in geoms {
        match g {
            Ok(g) => gs.push(g),
            Err(b) => bad.extend(b),
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    // The body.
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let mut max_gap: f64 = 0.0;
    let side = |r: usize| {
        if r == NONE {
            TopoName::NONE
        } else {
            regions[r].name
        }
    };
    // Names from the mesh vertices and the faces: stable for a given mesh.
    let vnames: Vec<TopoName> = vkinds
        .iter()
        .map(|k| match k {
            VKind::Mesh(v) => TopoName::new(feature, (2u64 << 56) | *v as u64),
            VKind::Split(s) => {
                let sp = &splits[*s];
                let ch = &chains[sp.chain];
                TopoName::derived(
                    feature,
                    "seam vertex",
                    &[
                        side(ch.left),
                        side(ch.right),
                        TopoName::new(0, ch.verts[sp.pos.floor() as usize] as u64),
                    ],
                )
            }
        })
        .collect();
    let vids: Vec<VertexId> = vnames
        .iter()
        .enumerate()
        .map(|(i, &name)| {
            let (p, res) = vertex_pos[i];
            let id = body.add_vertex(p, name);
            if res > tol.linear * 0.5 {
                body.vertices[id].tolerance = (res * 2.0).max(tol.linear);
                max_gap = max_gap.max(res);
            }
            id
        })
        .collect();
    let eids: Vec<EdgeId> = subs
        .iter()
        .zip(&gs)
        .map(|(e, g)| {
            let ch = &chains[e.chain];
            let (s, t) = if g.reversed {
                (e.end, e.start)
            } else {
                (e.start, e.end)
            };
            // The first mesh vertex past the start tells apart edges with
            // the same faces and ends (a circle cut by two seams).
            let past = ch.verts[(e.from.floor() as usize + 1) % ch.verts.len()];
            let name = TopoName::derived(
                feature,
                "edge",
                &[
                    side(ch.left),
                    side(ch.right),
                    vnames[s],
                    vnames[t],
                    TopoName::new(0, past as u64),
                ],
            );
            let id = body.add_edge(g.curve.clone(), g.interval, vids[s], vids[t], name);
            if g.deviation > tol.linear * 0.5 {
                body.edges[id].tolerance = (g.deviation * 2.0).max(tol.linear);
                max_gap = max_gap.max(g.deviation);
            }
            id
        })
        .collect();
    // A use of a chain as (sub-edge, coedge forward) in traversal order.
    let expand = |u: Use| -> Vec<(usize, bool)> {
        let list = &chain_edges[u.chain];
        let seq: Vec<usize> = if u.along {
            list.clone()
        } else {
            list.iter().rev().copied().collect()
        };
        seq.into_iter()
            .map(|e| (e, u.along != gs[e].reversed))
            .collect()
    };
    let start_vid = |(e, fwd): (usize, bool)| {
        let (s, t) = if gs[e].reversed {
            (subs[e].end, subs[e].start)
        } else {
            (subs[e].start, subs[e].end)
        };
        vids[if fwd { s } else { t }]
    };
    let mut face_region: HashMap<FaceId, usize> = HashMap::new();
    let mut face_ids = Vec::with_capacity(nr);
    let mut report = HybridReport::default();
    for (r, reg) in regions.iter().enumerate() {
        let surface = match (&reg.surface, &planes[r]) {
            (Some(s), _) => s.clone(),
            (None, Some(p)) => p.clone(),
            _ => return Err(blame(r, &regions, &adj)),
        };
        let lps = &bd.loops[r];
        let mut plan: Vec<(bool, Vec<Step>)> = Vec::new();
        let rotated = |lp: &[Use], v: VertexId| -> Option<Vec<(usize, bool)>> {
            let mut seq: Vec<(usize, bool)> = lp.iter().flat_map(|&u| expand(u)).collect();
            let k = seq.iter().position(|&c| start_vid(c) == v)?;
            seq.rotate_left(k);
            Some(seq)
        };
        let plain = |lp: &[Use]| -> Vec<Step> {
            lp.iter()
                .flat_map(|&u| expand(u))
                .map(|(e, f)| (eids[e], f))
                .collect()
        };
        match &topos[r] {
            Topo::Disc(order) => {
                for (i, &l) in order.iter().enumerate() {
                    plan.push((i == 0, plain(&lps[l])));
                }
            }
            Topo::Band {
                in_v,
                val,
                loops,
                splits: sp,
                holes,
            } => {
                let (v1, v2) = (vids[split_vid[sp[0]]], vids[split_vid[sp[1]]]);
                let (Some(l1), Some(l2)) =
                    (rotated(&lps[loops[0]], v1), rotated(&lps[loops[1]], v2))
                else {
                    return Err(blame(r, &regions, &adj));
                };
                let (p1, p2) = (body.vertices[v1].point, body.vertices[v2].point);
                let Some((curve, t1, t2)) =
                    band_seam(&surface, *in_v, *val, p1, p2, reg, points, tris)
                else {
                    return Err(blame(r, &regions, &adj));
                };
                let (a, b, iv) = if t1 <= t2 {
                    (v1, v2, Interval::raw(t1, t2))
                } else {
                    (v2, v1, Interval::raw(t2, t1))
                };
                if iv.length() <= tol.linear {
                    return Err(blame(r, &regions, &adj));
                }
                let seam = body.add_edge(
                    curve,
                    iv,
                    a,
                    b,
                    TopoName::derived(feature, "seam", &[reg.name]),
                );
                let up = a == v1;
                let mut steps: Vec<Step> = l1.iter().map(|&(e, f)| (eids[e], f)).collect();
                steps.push((seam, up));
                steps.extend(l2.iter().map(|&(e, f)| (eids[e], f)));
                steps.push((seam, !up));
                plan.push((true, steps));
                for &h in holes {
                    plan.push((false, plain(&lps[h])));
                }
            }
            Topo::Pole {
                val,
                lp,
                split,
                winding,
                pole,
                holes,
            } => {
                let v1 = vids[split_vid[*split]];
                let Some(l1) = rotated(&lps[*lp], v1) else {
                    return Err(blame(r, &regions, &adj));
                };
                let p1 = body.vertices[v1].point;
                let Some((curve, t1, t2)) = pole_seam(&surface, *val, p1, *pole) else {
                    return Err(blame(r, &regions, &adj));
                };
                let pv = body.add_vertex(*pole, TopoName::derived(feature, "pole", &[reg.name]));
                let (a, b, iv) = if t1 <= t2 {
                    (v1, pv, Interval::raw(t1, t2))
                } else {
                    (pv, v1, Interval::raw(t2, t1))
                };
                if iv.length() <= tol.linear {
                    return Err(blame(r, &regions, &adj));
                }
                let seam = body.add_edge(
                    curve,
                    iv,
                    a,
                    b,
                    TopoName::derived(feature, "seam", &[reg.name]),
                );
                let degenerate = body.add_degenerate_edge(
                    pv,
                    Interval::raw(0.0, TAU),
                    TopoName::derived(feature, "apex", &[reg.name]),
                );
                let up = a == v1;
                let mut steps: Vec<Step> = l1.iter().map(|&(e, f)| (eids[e], f)).collect();
                steps.push((seam, up));
                steps.push((degenerate, *winding < 0));
                steps.push((seam, !up));
                plan.push((true, steps));
                for &h in holes {
                    plan.push((false, plain(&lps[h])));
                }
            }
        }
        let fid = body.add_face(surface.clone(), reg.same_sense, reg.name);
        for (outer, steps) in plan {
            let lid = body.add_loop(fid, outer);
            for (e, f) in steps {
                body.add_coedge_auto(lid, e, f);
            }
        }
        // The outer loop must run counter-clockwise about the face normal.
        if reg.surface.is_some()
            && let Some(&outer) = body.faces[fid].loops.first()
        {
            let area = crate::builder::loop_uv_area(&body, outer);
            if (area > 0.0) != reg.same_sense {
                return Err(blame(r, &regions, &adj));
            }
        }
        match reg.surface.as_ref().map(Surface::kind) {
            Some(_) if reg.piece => report.flat += 1,
            Some(SurfaceKind::Plane) => report.planes += 1,
            Some(SurfaceKind::Cylinder) => report.cylinders += 1,
            Some(SurfaceKind::Cone) => report.cones += 1,
            Some(SurfaceKind::Sphere) => report.spheres += 1,
            Some(SurfaceKind::Torus) => report.tori += 1,
            _ => report.facets += 1,
        }
        face_region.insert(fid, r);
        face_ids.push(fid);
    }
    let closed = chains.iter().all(|c| c.right != NONE);
    body.add_shell(face_ids, closed);
    let issues = validate(&body);
    if !issues.is_empty() {
        let mut blamed: Blame = Vec::new();
        let edge_regions = |e: EdgeId| -> Vec<usize> {
            body.edge_faces(e)
                .iter()
                .filter_map(|f| face_region.get(f).copied())
                .collect()
        };
        for i in &issues {
            let rs: Vec<usize> = match i {
                ValidationIssue::PcurveMismatch { face, .. }
                | ValidationIssue::NoOuterLoop(face) => {
                    face_region.get(face).copied().into_iter().collect()
                }
                ValidationIssue::EmptyLoop(l) | ValidationIssue::OpenLoop { loop_id: l, .. } => {
                    face_region
                        .get(&body.loops[*l].face)
                        .copied()
                        .into_iter()
                        .collect()
                }
                ValidationIssue::VertexOffCurve { edge, .. }
                | ValidationIssue::NonManifoldEdge { edge, .. }
                | ValidationIssue::InconsistentOrientation(edge)
                | ValidationIssue::ZeroLengthEdge(edge) => edge_regions(*edge),
                // Geometric issues need a mesh: `validate` never gives them.
                _ => Vec::new(),
            };
            for r in rs {
                blamed.extend(blame(r, &regions, &adj));
            }
        }
        log::debug!("hybrid conversion: {} validation issues", issues.len());
        return Err(blamed);
    }
    report.max_gap = max_gap;
    Ok((body, report))
}

/// A coedge to add: the edge and whether it runs forward.
type Step = (EdgeId, bool);

/// The regions to facet when region `r` fails: itself when analytic, its
/// analytic neighbours when a facet (their surfaces moved its corners).
fn blame(r: usize, regions: &[Region], adj: &[Vec<usize>]) -> Blame {
    if regions[r].surface.is_some() {
        vec![regions[r].base]
    } else {
        adj[r]
            .iter()
            .filter(|&&q| regions[q].surface.is_some())
            .map(|&q| regions[q].base)
            .collect()
    }
}

/// Regions to blame for an edge that cannot be made: both sides.
fn edge_blame(ch: &Chain, regions: &[Region], adj: &[Vec<usize>]) -> Blame {
    [ch.left, ch.right]
        .into_iter()
        .filter(|&r| r != NONE)
        .flat_map(|r| blame(r, regions, adj))
        .collect()
}

/// The plane of a triangle (from the corner facing its longest side, so
/// slivers keep an accurate normal).
fn facet_plane(p: [Point3; 3]) -> Option<Surface> {
    let k = (0..3)
        .max_by(|&i, &j| {
            let side = |i: usize| p[(i + 1) % 3].distance(p[(i + 2) % 3]);
            side(i).total_cmp(&side(j))
        })
        .unwrap_or(0);
    let (a, b, c) = (p[k], p[(k + 1) % 3], p[(k + 2) % 3]);
    let n = (b - a).cross(c - a);
    let longest = (b - a).length().max((c - a).length()).max((c - b).length());
    if n.length() <= 1e-12 * longest * longest || longest == 0.0 {
        return None;
    }
    Some(Surface::plane(Frame::from_normal(
        (a + b + c) / 3.0,
        n.normalize(),
    )))
}

/// Coaxial alignment (see the module documentation). Returns the axis
/// chosen for each sphere.
fn align(
    surfs: &mut [Option<Surface>],
    areas: &[f64],
    adj: &[Vec<usize>],
    samples: &[&[FitSample]],
    tols: &[f64],
    fit_tol: f64,
) -> Vec<Option<Vec3>> {
    let n = surfs.len();
    let (cos_par, sin_par) = (1f64.to_radians().cos(), 1f64.to_radians().sin());
    let mut locked = vec![false; n];
    // Axes along the normal of a plane they meet (or in a plane, for a
    // cylinder lying on it).
    for r in 0..n {
        let Some((o, d)) = surfs[r].as_ref().and_then(axis_of) else {
            continue;
        };
        let mut par: Option<(f64, Vec3)> = None;
        let mut perp: Option<(f64, Vec3)> = None;
        for &q in &adj[r] {
            if let Some(Surface::Plane(p)) = &surfs[q] {
                let nz = p.frame.z;
                let c = d.dot(nz);
                if c.abs() >= cos_par {
                    if par.is_none_or(|b| areas[q] > b.0) {
                        par = Some((areas[q], nz * c.signum()));
                    }
                } else if c.abs() <= sin_par
                    && matches!(surfs[r], Some(Surface::Cylinder(_)))
                    && perp.is_none_or(|b| areas[q] > b.0)
                {
                    perp = Some((areas[q], (d - nz * c).normalize()));
                }
            }
        }
        let new_dir = par.or(perp).map(|x| x.1);
        if let Some(nd) = new_dir
            && let Some(s) = surfs[r]
                .as_ref()
                .and_then(|s| with_axis(s, o, nd, samples[r], tols[r]))
        {
            surfs[r] = Some(s);
            locked[r] = par.is_some();
        }
    }
    // Coaxial clusters.
    let dtol = fit_tol * 5.0;
    let mut root: Vec<usize> = (0..n).collect();
    fn find(root: &mut [usize], mut x: usize) -> usize {
        while root[x] != x {
            root[x] = root[root[x]];
            x = root[x];
        }
        x
    }
    let centre = |s: &Option<Surface>| match s {
        Some(Surface::Sphere(sp)) => Some(sp.frame.origin),
        _ => None,
    };
    for r in 0..n {
        for &q in &adj[r] {
            if q <= r {
                continue;
            }
            let (sr, sq) = (&surfs[r], &surfs[q]);
            let join = match (
                sr.as_ref().and_then(axis_of),
                sq.as_ref().and_then(axis_of),
                centre(sr),
                centre(sq),
            ) {
                (Some((o1, d1)), Some((o2, d2)), _, _) => {
                    d1.dot(d2).abs() >= cos_par && (o2 - o1).cross(d1).length() <= dtol
                }
                (Some((o, d)), None, _, Some(c)) | (None, Some((o, d)), Some(c), _) => {
                    (c - o).cross(d).length() <= dtol
                }
                _ => false,
            };
            if join {
                let (a, b) = (find(&mut root, r), find(&mut root, q));
                if a != b {
                    root[a.max(b)] = a.min(b);
                }
            }
        }
    }
    let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for r in 0..n {
        if surfs[r].is_some() {
            let k = find(&mut root, r);
            clusters.entry(k).or_default().push(r);
        }
    }
    let mut sphere_axis: Vec<Option<Vec3>> = vec![None; n];
    for members in clusters.values() {
        if members.len() < 2 {
            continue;
        }
        let master = members
            .iter()
            .copied()
            .filter(|&r| surfs[r].as_ref().and_then(axis_of).is_some())
            .max_by(|&a, &b| {
                (locked[a], areas[a])
                    .partial_cmp(&(locked[b], areas[b]))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(b.cmp(&a))
            });
        let Some(master) = master else {
            continue;
        };
        let Some((mo, md)) = surfs[master].as_ref().and_then(axis_of) else {
            continue;
        };
        for &r in members {
            if r == master {
                continue;
            }
            let Some(s) = surfs[r].clone() else {
                continue;
            };
            let new = match &s {
                Surface::Sphere(sp) => {
                    let c = sp.frame.origin;
                    let c = mo + md * (c - mo).dot(md);
                    sphere_axis[r] = Some(md);
                    with_axis(&s, c, md, samples[r], tols[r])
                }
                _ => {
                    let Some((o, d)) = axis_of(&s) else {
                        continue;
                    };
                    let o = mo + md * (o - mo).dot(md);
                    with_axis(&s, o, md * d.dot(md).signum(), samples[r], tols[r])
                }
            };
            if let Some(new) = new {
                surfs[r] = Some(new);
            }
        }
    }
    // Spheres not in a cluster: the axis through the middle of the face (a
    // neighbouring plane's normal when nearly that), or the axis of a band.
    for r in 0..n {
        let Some(Surface::Sphere(sp)) = &surfs[r] else {
            continue;
        };
        if sphere_axis[r].is_some() {
            continue;
        }
        let c = sp.frame.origin;
        let mut mean = Vec3::ZERO;
        let mut w = 0.0;
        let mut cov = DMat3::ZERO;
        for s in samples[r] {
            let d = (s.point - c).normalize_or_zero();
            mean += d * s.weight;
            w += s.weight;
            cov += DMat3::from_cols(d * d.x, d * d.y, d * d.z) * s.weight;
        }
        if w <= 0.0 {
            continue;
        }
        let axis = if mean.length() > 0.3 * w {
            let d = mean.normalize();
            let mut best: Option<(f64, Vec3)> = None;
            for &q in &adj[r] {
                if let Some(Surface::Plane(p)) = &surfs[q] {
                    let c = p.frame.z.dot(d);
                    if c.abs() >= 2f64.to_radians().cos() && best.is_none_or(|b| areas[q] > b.0) {
                        best = Some((areas[q], p.frame.z * c.signum()));
                    }
                }
            }
            best.map_or(d, |b| b.1)
        } else {
            smallest_eigenvector(cov / w)
        };
        sphere_axis[r] = Some(axis);
    }
    sphere_axis
}

/// Eigenvector of the smallest eigenvalue of a symmetric matrix (inverse
/// iteration).
fn smallest_eigenvector(m: DMat3) -> Vec3 {
    let shift = DMat3::from_diagonal(Vec3::splat(1e-9));
    let inv = (m + shift).inverse();
    let mut x = Vec3::new(0.577, 0.578, 0.579);
    for _ in 0..60 {
        let y = inv * x;
        match y.try_normalize() {
            Some(y) => x = y,
            None => break,
        }
    }
    x
}

/// A surface of revolution with its axis (or a sphere with its centre) set
/// to `o`, `d`, and its other parameters refitted to the samples; `None`
/// when it then misses the samples by more than twice the tolerance.
fn with_axis(
    s: &Surface,
    o: Point3,
    d: Vec3,
    samples: &[FitSample],
    fit_tol: f64,
) -> Option<Surface> {
    if samples.is_empty() {
        return None;
    }
    let d = d.normalize();
    let w: f64 = samples.iter().map(|s| s.weight).sum();
    if w <= 0.0 {
        return None;
    }
    let meridian = |p: Point3| {
        let l = p - o;
        let h = l.dot(d);
        ((l - d * h).length(), h)
    };
    let new = match s {
        Surface::Cylinder(_) => {
            let r = samples
                .iter()
                .map(|s| meridian(s.point).0 * s.weight)
                .sum::<f64>()
                / w;
            Surface::cylinder(Frame::from_normal(o, d), r)
        }
        Surface::Cone(_) => {
            let hm = samples
                .iter()
                .map(|s| meridian(s.point).1 * s.weight)
                .sum::<f64>()
                / w;
            let (mut shh, mut shr, mut sr) = (0.0, 0.0, 0.0);
            for s in samples {
                let (rho, h) = meridian(s.point);
                let h = h - hm;
                shh += s.weight * h * h;
                shr += s.weight * h * rho;
                sr += s.weight * rho;
            }
            if shh <= 0.0 {
                return None;
            }
            let b = shr / shh;
            let a = sr / w;
            Surface::cone(Frame::from_normal(o + d * hm, d), a, b.atan())
        }
        Surface::Torus(_) => {
            let mut a = DMat3::ZERO;
            let mut rhs = Vec3::ZERO;
            for s in samples {
                let (rho, h) = meridian(s.point);
                let row = Vec3::new(2.0 * rho, 2.0 * h, 1.0);
                a += DMat3::from_cols(row * row.x, row * row.y, row * row.z) * s.weight;
                rhs += row * ((rho * rho + h * h) * s.weight);
            }
            if a.determinant().abs() < 1e-300 {
                return None;
            }
            let x = a.inverse() * rhs;
            let (major, h0) = (x.x, x.y);
            let minor2 = x.z + major * major + h0 * h0;
            if minor2 <= 0.0 || major <= 0.0 {
                return None;
            }
            Surface::torus(Frame::from_normal(o + d * h0, d), major, minor2.sqrt())
        }
        Surface::Sphere(_) => {
            let r = samples
                .iter()
                .map(|s| s.point.distance(o) * s.weight)
                .sum::<f64>()
                / w;
            Surface::sphere(Frame::from_normal(o, d), r)
        }
        _ => return None,
    };
    let dev = samples
        .iter()
        .map(|s| new.distance(s.point))
        .fold(0.0, f64::max);
    (dev.is_finite() && dev <= fit_tol * 2.0).then_some(new)
}

/// Do the sample normals follow the surface's (on average within 12
/// degrees, either way round)? A mesh whose only vertices are the two end
/// circles of a long cylinder fits a sphere through both circles exactly;
/// the normals tell them apart.
fn normals_agree(s: &Surface, samples: &[FitSample]) -> bool {
    let (mut sum, mut w) = (0.0, 0.0);
    for x in samples {
        if x.normal == Vec3::ZERO {
            continue;
        }
        let (u, v) = s.closest_point(x.point);
        let c = s.normal(u, v).dot(x.normal.normalize()).abs().min(1.0);
        sum += c.acos() * x.weight;
        w += x.weight;
    }
    w <= 0.0 || sum / w <= 12f64.to_radians()
}

/// Parameters of points along a loop, continuous across the periods.
fn loop_uv(surface: &Surface, pts: &[Point3]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &p in pts {
        let uv = match out.last() {
            None => {
                let (u, v) = surface.closest_point(p);
                Vec2::new(u, v)
            }
            Some(&h) => surface.closest_point_near(p, h),
        };
        out.push(uv);
    }
    out
}

fn shoelace(uv: &[Vec2]) -> f64 {
    let n = uv.len();
    (0..n)
        .map(|i| {
            let (a, b) = (uv[i], uv[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        * 0.5
}

/// How a region's loops sit on its surface, and the seam vertices to add
/// (split ids local to the region). `None`: not supported.
#[allow(clippy::too_many_arguments)]
fn face_topology(
    reg: &Region,
    loops: &[Vec<Use>],
    chains: &[Chain],
    corner: &[bool],
    points: &[Point3],
    tris: &[[usize; 3]],
    ctx: &GeoCtx,
) -> Option<(Topo, Vec<Split>)> {
    if loops.is_empty() {
        return None;
    }
    let Some(surface) = &reg.surface else {
        // A facet: one loop.
        return (loops.len() == 1).then(|| (Topo::Disc(vec![0]), Vec::new()));
    };
    // Points of each loop (segment starts plus the closing point).
    let segs: Vec<Vec<(usize, usize, usize)>> =
        loops.iter().map(|l| loop_segments(l, chains)).collect();
    let pts: Vec<Vec<Point3>> = segs
        .iter()
        .map(|s| {
            let mut p: Vec<Point3> = s
                .iter()
                .map(|&(c, a, _)| points[chains[c].verts[a]])
                .collect();
            if let Some(&(c, _, b)) = s.last() {
                p.push(points[chains[c].verts[b]]);
            }
            p
        })
        .collect();
    let want = if reg.same_sense { 1.0 } else { -1.0 };
    if let Surface::Plane(ps) = surface {
        let areas: Vec<f64> = pts
            .iter()
            .map(|p| {
                shoelace(
                    &p.iter()
                        .map(|&q| ps.frame.world_to_uv(q))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        return disc(&areas, want).map(|t| (t, Vec::new()));
    }
    let uvs: Vec<Vec<Vec2>> = pts.iter().map(|p| loop_uv(surface, p)).collect();
    let (pu, pv) = (surface.period_u().is_some(), surface.period_v().is_some());
    let winding: Vec<(i64, i64)> = uvs
        .iter()
        .map(|uv| {
            let d = *uv.last().unwrap() - uv[0];
            (
                if pu { (d.x / TAU).round() as i64 } else { 0 },
                if pv { (d.y / TAU).round() as i64 } else { 0 },
            )
        })
        .collect();
    let areas: Vec<f64> = uvs.iter().map(|uv| shoelace(uv)).collect();
    let winds: Vec<usize> = (0..loops.len()).filter(|&l| winding[l] != (0, 0)).collect();
    let holes: Vec<usize> = (0..loops.len()).filter(|&l| winding[l] == (0, 0)).collect();
    // Holes must run clockwise (seen from the face's outside).
    let holes_ok = || holes.iter().all(|&h| areas[h] * want < 0.0);
    match winds.len() {
        0 => disc(&areas, want).map(|t| (t, Vec::new())),
        2 => {
            let (a, b) = (winding[winds[0]], winding[winds[1]]);
            if a.0 + b.0 != 0 || a.1 + b.1 != 0 || !holes_ok() {
                return None;
            }
            let in_v = match a {
                (1 | -1, 0) => false,
                (0, 1 | -1) => true,
                _ => return None,
            };
            let (val, cross) = choose_seam(
                in_v,
                &[winds[0], winds[1]],
                &holes,
                &uvs,
                &pts,
                &segs,
                chains,
                corner,
                ctx,
            )?;
            let splits: Vec<Split> = cross
                .into_iter()
                .map(|(chain, pos, point)| Split {
                    chain,
                    pos,
                    point,
                    seam: seam_surface(surface, in_v, val),
                })
                .collect();
            Some((
                Topo::Band {
                    in_v,
                    val,
                    loops: [winds[0], winds[1]],
                    splits: [0, 1],
                    holes,
                },
                splits,
            ))
        }
        1 => {
            let lp = winds[0];
            let w = winding[lp];
            if w.1 != 0 || w.0.abs() != 1 || !holes_ok() {
                return None;
            }
            // The pole on the face's side of the loop.
            let mut region_v = 0.0;
            let mut count = 0.0;
            for &t in &reg.tris {
                for &v in &tris[t] {
                    region_v += surface.closest_point(points[v]).1;
                    count += 1.0;
                }
            }
            region_v /= count;
            let loop_v = uvs[lp].iter().map(|uv| uv.y).sum::<f64>() / uvs[lp].len() as f64;
            let pole = match surface {
                Surface::Sphere(sp) => {
                    let north = region_v > loop_v;
                    sp.frame.origin + sp.frame.z * sp.radius * if north { 1.0 } else { -1.0 }
                }
                Surface::Cone(co) => {
                    let ta = co.half_angle.tan();
                    if ta.abs() < 1e-12 {
                        return None;
                    }
                    let apex = -co.radius / ta;
                    // The apex must be on the face's side.
                    if (region_v - loop_v) * (apex - loop_v) <= 0.0 {
                        return None;
                    }
                    co.frame.origin + co.frame.z * apex
                }
                _ => return None,
            };
            let (val, cross) =
                choose_seam(false, &[lp], &holes, &uvs, &pts, &segs, chains, corner, ctx)?;
            let splits: Vec<Split> = cross
                .into_iter()
                .map(|(chain, pos, point)| Split {
                    chain,
                    pos,
                    point,
                    seam: seam_surface(surface, false, val),
                })
                .collect();
            Some((
                Topo::Pole {
                    val,
                    lp,
                    split: 0,
                    winding: w.0,
                    pole,
                    holes,
                },
                splits,
            ))
        }
        _ => None,
    }
}

/// Loops of a face that does not wrap: the one running counter-clockwise
/// (in parameter space, by the face's sense) is the outer one.
fn disc(areas: &[f64], want: f64) -> Option<Topo> {
    let outer: Vec<usize> = (0..areas.len())
        .filter(|&l| areas[l] * want > 0.0)
        .collect();
    if outer.len() != 1 {
        return None;
    }
    let mut order = vec![outer[0]];
    order.extend((0..areas.len()).filter(|&l| l != outer[0]));
    Some(Topo::Disc(order))
}

/// A seam position (angle `val` in `u`, or in `v` for `in_v`) crossing each
/// winding loop once, away from corners and clear of the holes, and the
/// crossings `(chain, position, point)`.
#[allow(clippy::too_many_arguments)]
fn choose_seam(
    in_v: bool,
    winds: &[usize],
    holes: &[usize],
    uvs: &[Vec<Vec2>],
    pts: &[Vec<Point3>],
    segs: &[Vec<(usize, usize, usize)>],
    chains: &[Chain],
    corner: &[bool],
    ctx: &GeoCtx,
) -> Option<(f64, Vec<(usize, f64, Point3)>)> {
    let coord = |uv: Vec2| if in_v { uv.y } else { uv.x };
    let margin = 2f64.to_radians();
    let clear = ctx.fit_tol * 2.0;
    'candidates: for k in 0..48 {
        let val = TAU * k as f64 / 48.0;
        for &h in holes {
            let (lo, hi) = uvs[h]
                .iter()
                .map(|&uv| coord(uv))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                    (a.min(x), b.max(x))
                });
            let m = ((lo - margin - val) / TAU).ceil();
            if val + m * TAU <= hi + margin {
                continue 'candidates;
            }
        }
        let mut found = Vec::new();
        for &l in winds {
            let uv = &uvs[l];
            let mut hits = Vec::new();
            for (j, &(c, a, b)) in segs[l].iter().enumerate() {
                let (x0, x1) = (coord(uv[j]), coord(uv[j + 1]));
                let (lo, hi) = (x0.min(x1), x0.max(x1));
                let m = ((lo - val) / TAU).ceil();
                let target = val + m * TAU;
                if target > lo && target <= hi && hi > lo {
                    let f = (target - x0) / (x1 - x0);
                    let p = pts[l][j].lerp(pts[l][j + 1], f);
                    let pos = a as f64 + (b as f64 - a as f64) * f;
                    hits.push((c, pos, p));
                }
            }
            if hits.len() != 1 {
                continue 'candidates;
            }
            let (c, _, p) = hits[0];
            // Away from the corners of this loop.
            for (j, &(cc, a, _)) in segs[l].iter().enumerate() {
                let v = chains[cc].verts[a];
                if corner[v] && pts[l][j].distance(p) < clear {
                    continue 'candidates;
                }
            }
            if chains[c].verts.len() < 2 {
                continue 'candidates;
            }
            found.push(hits[0]);
        }
        return Some((val, found));
    }
    None
}

/// The surface of points whose `u` (or a torus's `v`) is `val`: a plane
/// through the axis, or for a torus's `v` a cone (a plane or cylinder at
/// the extremes) through the tube's centre circle.
fn seam_surface(s: &Surface, in_v: bool, val: f64) -> Surface {
    let f = *s.frame().unwrap_or(&Frame::IDENTITY);
    if !in_v {
        let n = -f.x * val.sin() + f.y * val.cos();
        return Surface::plane(Frame::from_normal(f.origin, n));
    }
    let Surface::Torus(t) = s else {
        return Surface::plane(Frame::from_normal(f.origin, f.z));
    };
    let (sv, cv) = val.sin_cos();
    if sv.abs() < 1e-3 {
        return Surface::plane(Frame::from_normal(f.origin, f.z));
    }
    Surface::cone(f, t.major, (cv / sv).atan())
}

/// The seam of a band from `p1` to `p2`: the iso-curve at `val` and the
/// parameters of the two ends along it.
#[allow(clippy::too_many_arguments)]
fn band_seam(
    s: &Surface,
    in_v: bool,
    val: f64,
    p1: Point3,
    p2: Point3,
    reg: &Region,
    points: &[Point3],
    tris: &[[usize; 3]],
) -> Option<(Curve3, f64, f64)> {
    // The face's span in the other (periodic) parameter, if any.
    let other_span = |use_v: bool| {
        let vals: Vec<f64> = reg
            .tris
            .iter()
            .flat_map(|&t| tris[t])
            .map(|v| {
                let (u, w) = s.closest_point(points[v]);
                if use_v { w } else { u }
            })
            .collect();
        span_start(&vals)
    };
    if in_v {
        let curve = s.iso_v(val);
        let start = other_span(false);
        let t = |p: Point3| into_span(s.closest_point(p).0, start);
        return Some((curve, t(p1), t(p2)));
    }
    let curve = s.iso_u(val);
    let param = |p: Point3, start: Option<f64>| -> f64 {
        let (_, v) = s.closest_point(p);
        match s {
            Surface::Cone(c) => v / c.half_angle.cos(),
            Surface::Torus(_) => into_span(v, start.unwrap_or(0.0)),
            _ => v,
        }
    };
    let start = matches!(s, Surface::Torus(_)).then(|| other_span(true));
    Some((curve, param(p1, start), param(p2, start)))
}

/// The seam of a cap from `p1` to the pole (sphere) or apex (cone).
fn pole_seam(s: &Surface, val: f64, p1: Point3, pole: Point3) -> Option<(Curve3, f64, f64)> {
    let curve = s.iso_u(val);
    match s {
        Surface::Sphere(sp) => {
            let v = |p: Point3| {
                ((p - sp.frame.origin).dot(sp.frame.z) / sp.radius)
                    .clamp(-1.0, 1.0)
                    .asin()
            };
            let vp = if v(pole) > 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 };
            Some((curve, v(p1), vp))
        }
        Surface::Cone(c) => {
            let ca = c.half_angle.cos();
            let t = |p: Point3| (p - c.frame.origin).dot(c.frame.z) / ca;
            Some((curve, t(p1), t(pole)))
        }
        _ => None,
    }
}
