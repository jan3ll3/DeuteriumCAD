//! Feature-aligned quad remeshing.
//!
//! [`quad_remesh`] turns a consistently oriented triangle mesh into a
//! quad-dominant polygon mesh whose edges are about a target length long,
//! follow the surface's feature lines exactly and its principal curvature
//! directions where those are well defined, and (optionally) into an
//! all-quad mesh by one Catmull-Clark split, ready to serve as a
//! subdivision cage.
//!
//! The method combines three published ideas:
//!
//! - **Instant Meshes** (Jakob, Tarini, Panozzo, Sorkine-Hornung, "Instant
//!   Field-Aligned Meshes", SIGGRAPH Asia 2015): an orientation field
//!   (a 4-RoSy cross per vertex) and a position field (a local quad lattice
//!   of spacing `h` per vertex), both smoothed by extrinsic Gauss-Seidel
//!   sweeps over a multi-resolution hierarchy of the vertex graph. It is
//!   fast (linear work per sweep, a few dozen sweeps per level) and
//!   parallel; the sweeps here run colour by colour so the result does not
//!   depend on the thread count. See `field.rs`.
//! - **Globally optimal direction fields** (Knöppel, Crane, Pinkall,
//!   Schröder, SIGGRAPH 2013): the smoothest cross field with a soft
//!   alignment to the principal curvature directions, weighted by how
//!   anisotropic the curvature is (none on a sphere or a plane, full on a
//!   cylinder). The alignment term enters the Gauss-Seidel sweep as an
//!   extra neighbour.
//! - **QuadWild** (Pietroni, Nuvoli, Alderighi, Cignoni, Tarini, "Reliable
//!   Feature-Line Driven Quad-Remeshing", SIGGRAPH 2021): feature lines are
//!   patch boundaries by construction. Here the cross is fixed to the
//!   feature tangent on feature lines and boundaries, the lattice is
//!   snapped so a lattice line runs along every feature line, and feature
//!   corners are lattice points; the extraction only merges feature
//!   vertices along their line, so every feature line comes out as a chain
//!   of output edges (listed in [`PolyMesh::creases`]).
//!
//! Pipeline:
//!
//! 1. feature edges ([`QuadFeatures`]; open edges always) are pruned to
//!    what the layout can follow at edge length `h`: dangling spurs and
//!    stretches between junctions shorter than `h`, pieces shorter than
//!    `2 h` (a scan's or a sliver tessellation's feature network is mostly
//!    such noise);
//! 2. a working mesh: an isotropic remesh ([`crate::remesh`]) to edges of
//!    about `h / 4`, the feature lines kept as lines and their corners in
//!    place, so every lattice cell holds a dozen well-shaped triangles
//!    whatever the input's tessellation (CAD exports are fans and slivers);
//! 3. normals, areas, feature tangents and corners (line ends, junctions,
//!    turns sharper than [`QuadRemeshOptions::corner_angle`]), curvature
//!    directions;
//! 4. the hierarchy and both fields (`field.rs`): the hierarchy never
//!    merges across a feature, and the position field starts from the
//!    lattice carried outward from the corners, so on a box the lattice is
//!    exact;
//! 5. extraction by link-condition edge collapse and diagonal dissolve on
//!    the triangle mesh itself, so the output is always a 2-manifold with
//!    the input's topology (`extract.rs`);
//! 6. projection of the vertices onto the input surface (feature vertices
//!    onto the feature lines; a vertex only lands on triangles facing its
//!    way, so thin walls are not crossed) and tangential relaxation (as
//!    Instant Meshes ends with);
//! 7. pairs of leftover triangles (dislocations, singularities inside a
//!    cell) are cancelled by moving one through the quads to the other
//!    (`cleanup.rs`), and the result relaxed again;
//! 8. optionally one Catmull-Clark split (centroids and edge midpoints,
//!    projected back onto the surface): every face becomes quads.
//!
//! Where the extraction folds faces against the surface (walls or handles
//! thinner than about `h`), the edge length is reduced and the remesh
//! repeated, up to [`QuadRemeshOptions::refine_attempts`] times; what is
//! left is reported in [`QuadRemeshStats::warnings`].
//!
//! Everything is deterministic: the output does not depend on the number of
//! threads.

mod cleanup;
mod extract;
mod field;
mod poly;
#[cfg(test)]
mod tests;

pub use poly::{PolyMesh, PolyStats};

use crate::Mesh;
use crate::bvh::{Bvh, closest_on_segment, closest_on_triangle};
use crate::curvature::{CurvatureOptions, curvature, to_vec3, vertex_normals};
use crate::features::{FeatureOptions, feature_lines, sharp_edges};
use crate::remesh::{RemeshOptions, remesh_with};
use crate::topology::{MeshTopology, NONE};
use cad_math::Vec3;
use field::{FieldInput, FieldSettings, Graph, Pin};
use rayon::prelude::*;
use std::collections::HashMap;

/// Most faces [`quad_remesh`] makes (the working mesh has about 40
/// triangles per face).
pub const MAX_FACES: usize = 250_000;

/// Which input edges are feature lines (boundaries always are).
#[derive(Clone, Debug, PartialEq)]
pub enum QuadFeatures {
    /// None but the boundaries.
    None,
    /// Edges sharper than this dihedral angle, radians
    /// ([`sharp_edges`]).
    Sharp(f64),
    /// Feature lines ([`feature_lines`]: sharp edges with gaps closed and
    /// stray bits dropped).
    Lines(FeatureOptions),
    /// These edges, one flag per edge of the input's [`MeshTopology`].
    Edges(Vec<bool>),
}

/// Settings for [`quad_remesh`].
#[derive(Clone, Debug, PartialEq)]
pub struct QuadRemeshOptions {
    /// Target edge length of the quad-dominant mesh, mm; 0 derives it from
    /// [`Self::target_faces`]. The all-quad split halves it.
    pub target_length: f64,
    /// About how many faces the quad-dominant mesh should have (used when
    /// `target_length` is 0).
    pub target_faces: usize,
    /// Feature lines to follow.
    pub features: QuadFeatures,
    /// A feature line turning by more than this angle (radians) at a vertex
    /// makes that vertex a corner (a lattice point).
    pub corner_angle: f64,
    /// Strength of the pull toward principal curvature directions (0
    /// disables it; 1 weighs it like all the neighbours together).
    pub alignment: f64,
    /// Gauss-Seidel sweeps per hierarchy level (twice as many on the
    /// finest).
    pub iterations: u32,
    /// Also make the all-quad mesh by one Catmull-Clark split.
    pub split_to_quads: bool,
    /// Retries with a 25 % shorter edge length when faces come out folded.
    pub refine_attempts: u32,
    /// Relaxation steps on the result (each vertex toward the centre of
    /// its faces, feature vertices along their line, then back onto the
    /// surface).
    pub smoothing: u32,
}

impl Default for QuadRemeshOptions {
    fn default() -> Self {
        Self {
            target_length: 0.0,
            target_faces: 2000,
            features: QuadFeatures::Lines(FeatureOptions::default()),
            corner_angle: 35f64.to_radians(),
            alignment: 0.1,
            iterations: 12,
            split_to_quads: true,
            refine_attempts: 2,
            smoothing: 3,
        }
    }
}

impl QuadRemeshOptions {
    /// Edges about `length` mm long.
    pub fn with_length(length: f64) -> Self {
        Self {
            target_length: length,
            ..Self::default()
        }
    }

    /// About `faces` faces.
    pub fn with_faces(faces: usize) -> Self {
        Self {
            target_length: 0.0,
            target_faces: faces,
            ..Self::default()
        }
    }
}

/// Why [`quad_remesh`] failed.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum QuadRemeshError {
    /// No triangles.
    #[error("the mesh is empty")]
    Empty,
    /// Bad indices or coordinates.
    #[error("invalid mesh: {0}")]
    Invalid(String),
    /// Edges with more than two triangles, pinched vertices or triangles
    /// facing different ways.
    #[error(
        "the mesh is not a consistently oriented manifold ({edges} non-manifold edges, \
         {vertices} pinched vertices, {inconsistent} inconsistent edges); repair it first"
    )]
    NotManifold {
        /// Non-manifold edges.
        edges: usize,
        /// Non-manifold vertices.
        vertices: usize,
        /// Edges whose triangles disagree on orientation.
        inconsistent: usize,
    },
    /// The edge length is not usable.
    #[error("invalid target edge length {0} mm")]
    Length(f64),
    /// The edge length is so short the result would have more than
    /// [`MAX_FACES`] faces.
    #[error(
        "edge length {length} mm is too short for a surface of {area} mm² (about {faces} faces)"
    )]
    TooFine {
        /// The edge length.
        length: f64,
        /// Surface area.
        area: f64,
        /// Faces it would make.
        faces: f64,
    },
    /// Feature edge flags do not match the mesh.
    #[error("{given} feature flags for {edges} edges")]
    Features {
        /// Flags given.
        given: usize,
        /// Edges of the mesh.
        edges: usize,
    },
    /// Nothing usable came out.
    #[error("quad extraction failed: {0}")]
    Failed(String),
}

/// What [`quad_remesh`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuadRemeshStats {
    /// The edge length asked for (or derived from the face count), mm.
    pub requested_length: f64,
    /// The edge length of the result, mm.
    pub length: f64,
    /// Remeshes run (more than 1 when the length was reduced).
    pub attempts: u32,
    /// Triangles of the working mesh the fields were solved on.
    pub working_triangles: usize,
    /// Levels of the field hierarchy.
    pub levels: usize,
    /// Triangles of the working mesh around which the cross field turns
    /// (orientation singularities), not counting feature corners.
    pub singularities: usize,
    /// Input edges followed as features (after dropping the bits shorter
    /// than the edge length; open edges included).
    pub feature_edges: usize,
    /// The quad-dominant mesh.
    pub mesh: PolyStats,
    /// The all-quad mesh, when made.
    pub quads: Option<PolyStats>,
    /// Problems the result still has (folded faces after the last
    /// attempt).
    pub warnings: Vec<String>,
}

/// The result of [`quad_remesh`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuadRemesh {
    /// Quad-dominant mesh at the target edge length.
    pub mesh: PolyMesh,
    /// All-quad mesh (one Catmull-Clark split of `mesh`, half the edge
    /// length), when asked for.
    pub quads: Option<PolyMesh>,
    /// Statistics.
    pub stats: QuadRemeshStats,
}

/// What a working-mesh vertex is to the feature network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Off the features.
    Interior,
    /// On a feature line or boundary (direction fixed, slides along it).
    Feature,
    /// A line end, junction or sharp turn (a lattice point).
    Corner,
}

/// The input surface vertices are projected onto.
struct Surface {
    tri: Vec<[Vec3; 3]>,
    tri_n: Vec<Vec3>,
    vn: Vec<[Vec3; 3]>,
    tris: Bvh,
    segs: Vec<[Vec3; 2]>,
    seg_bvh: Bvh,
    /// Penalty (squared) for landing on a triangle facing away.
    penalty: f64,
}

impl Surface {
    fn new(mesh: &Mesh, topo: &MeshTopology, feat: &[bool], normals: &[Vec3], h: f64) -> Self {
        let tri: Vec<[Vec3; 3]> = (0..mesh.triangle_count())
            .map(|t| mesh.corners(t))
            .collect();
        let tri_n = tri
            .iter()
            .map(|[a, b, c]| (*b - *a).cross(*c - *a).normalize_or_zero())
            .collect();
        let vn = mesh
            .triangles
            .iter()
            .map(|t| t.map(|v| normals[v as usize]))
            .collect();
        let boxes: Vec<_> = tri
            .iter()
            .map(|t| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2])))
            .collect();
        let tris = Bvh::new(&boxes);
        let segs: Vec<[Vec3; 2]> = (0..topo.edge_count() as u32)
            .filter(|&e| feat[e as usize])
            .map(|e| {
                let [a, b] = topo.edge(e);
                [mesh.point(a), mesh.point(b)]
            })
            .collect();
        let sboxes: Vec<_> = segs
            .iter()
            .map(|s| (s[0].min(s[1]), s[0].max(s[1])))
            .collect();
        let seg_bvh = Bvh::new(&sboxes);
        Surface {
            tri,
            tri_n,
            vn,
            tris,
            segs,
            seg_bvh,
            penalty: (4.0 * h) * (4.0 * h),
        }
    }

    /// The nearest point on a triangle facing the way of `hint` (any
    /// triangle if none is near) and the interpolated normal there.
    fn on_surface(&self, p: Vec3, hint: Vec3) -> (Vec3, Vec3) {
        let hit = self.tris.closest(p, |i| {
            let [a, b, c] = self.tri[i as usize];
            let (q, w) = closest_on_triangle(p, a, b, c);
            let mut d = (q - p).length_squared();
            if self.tri_n[i as usize].dot(hint) < 0.0 {
                d += self.penalty;
            }
            (d, (q, w))
        });
        match hit {
            Some((i, _, (q, w))) => {
                let [a, b, c] = self.vn[i as usize];
                let n = (a * w[0] + b * w[1] + c * w[2])
                    .try_normalize()
                    .unwrap_or(self.tri_n[i as usize]);
                (q, n)
            }
            None => (p, hint),
        }
    }

    /// The nearest point on a feature line.
    fn on_features(&self, p: Vec3) -> Option<Vec3> {
        self.seg_bvh
            .closest(p, |i| {
                let [a, b] = self.segs[i as usize];
                let (q, _) = closest_on_segment(p, a, b);
                ((q - p).length_squared(), q)
            })
            .map(|(_, _, q)| q)
    }
}

/// Feature flags per edge of the input.
fn input_features(
    mesh: &Mesh,
    topo: &MeshTopology,
    features: &QuadFeatures,
) -> Result<Vec<bool>, QuadRemeshError> {
    let ne = topo.edge_count();
    let mut f = match features {
        QuadFeatures::None => vec![false; ne],
        QuadFeatures::Sharp(a) => sharp_edges(mesh, topo, *a),
        QuadFeatures::Lines(o) => feature_lines(mesh, topo, o).edges,
        QuadFeatures::Edges(e) => {
            if e.len() != ne {
                return Err(QuadRemeshError::Features {
                    given: e.len(),
                    edges: ne,
                });
            }
            e.clone()
        }
    };
    for (e, x) in f.iter_mut().enumerate() {
        if topo.is_boundary_edge(e as u32) {
            *x = true;
        }
    }
    Ok(f)
}

/// Drops feature bits the layout cannot follow at edge length `h`:
/// dangling spurs shorter than `h`, then stretches between junctions
/// shorter than `h` (a scan's or a sliver tessellation's feature network is
/// full of them), repeatedly, and finally pieces of the network shorter
/// than `2 h` in all. Open edges always stay.
fn prune_features(mesh: &Mesh, topo: &MeshTopology, feat: &[bool], h: f64) -> Vec<bool> {
    let mut f = feat.to_vec();
    let len = |e: u32| {
        let [a, b] = topo.edge(e);
        (mesh.point(a) - mesh.point(b)).length()
    };
    let fixed = |e: u32| topo.is_boundary_edge(e);
    let nv = mesh.vertex_count();
    for round in 0..8 {
        let mut deg = vec![0u32; nv];
        for (e, &x) in f.iter().enumerate() {
            if x {
                for v in topo.edge(e as u32) {
                    deg[v as usize] += 1;
                }
            }
        }
        // Chains between vertices of degree other than 2.
        let mut seen = vec![false; f.len()];
        let mut changed = false;
        for e0 in 0..f.len() as u32 {
            if !f[e0 as usize] || seen[e0 as usize] {
                continue;
            }
            seen[e0 as usize] = true;
            let mut chain = vec![e0];
            let mut ends = [0u32; 2];
            for (side, start) in topo.edge(e0).into_iter().enumerate() {
                let (mut at, mut e) = (start, e0);
                while deg[at as usize] == 2 {
                    let Some(&next) = topo
                        .vertex_edges(at)
                        .iter()
                        .find(|&&x| x != e && f[x as usize])
                    else {
                        break;
                    };
                    if seen[next as usize] {
                        break;
                    }
                    seen[next as usize] = true;
                    chain.push(next);
                    let [a, b] = topo.edge(next);
                    at = if a == at { b } else { a };
                    e = next;
                }
                ends[side] = at;
            }
            if chain.iter().any(|&e| fixed(e)) {
                continue;
            }
            let length: f64 = chain.iter().map(|&e| len(e)).sum();
            let dangling = ends.iter().any(|&v| deg[v as usize] == 1);
            // First rounds: spurs only, so lines broken by spurs rejoin.
            let drop = length < h && (dangling || round >= 2);
            if drop {
                for e in chain {
                    f[e as usize] = false;
                }
                changed = true;
            }
        }
        if !changed && round >= 2 {
            break;
        }
    }
    // Small pieces.
    let ne = topo.edge_count();
    let mut seen = vec![false; ne];
    for e0 in 0..ne as u32 {
        if !f[e0 as usize] || seen[e0 as usize] {
            continue;
        }
        let mut piece = vec![e0];
        seen[e0 as usize] = true;
        let mut i = 0;
        while i < piece.len() {
            for v in topo.edge(piece[i]) {
                for &e in topo.vertex_edges(v) {
                    if f[e as usize] && !seen[e as usize] {
                        seen[e as usize] = true;
                        piece.push(e);
                    }
                }
            }
            i += 1;
        }
        let total: f64 = piece.iter().map(|&e| len(e)).sum();
        if total < 2.0 * h && !piece.iter().any(|&e| fixed(e)) {
            for e in piece {
                f[e as usize] = false;
            }
        }
    }
    f
}

/// Vertices where feature lines end, meet or turn by more than
/// `corner_angle`.
fn feature_corners(
    mesh: &Mesh,
    topo: &MeshTopology,
    feat: &[bool],
    corner_angle: f64,
) -> Vec<bool> {
    let corner_cos = corner_angle.cos();
    (0..mesh.vertex_count() as u32)
        .map(|v| {
            let ends: Vec<u32> = topo
                .vertex_neighbors(v)
                .iter()
                .zip(topo.vertex_edges(v))
                .filter(|&(_, &e)| feat[e as usize])
                .map(|(&w, _)| w)
                .collect();
            match ends.len() {
                0 => false,
                2 => {
                    let p = mesh.point(v);
                    let d0 = (p - mesh.point(ends[0])).normalize_or_zero();
                    let d1 = (mesh.point(ends[1]) - p).normalize_or_zero();
                    d0.dot(d1) < corner_cos
                }
                _ => true,
            }
        })
        .collect()
}

/// Remeshes `mesh` into quads (see the module documentation).
pub fn quad_remesh(mesh: &Mesh, opts: &QuadRemeshOptions) -> Result<QuadRemesh, QuadRemeshError> {
    if mesh.is_empty() {
        return Err(QuadRemeshError::Empty);
    }
    mesh.check().map_err(QuadRemeshError::Invalid)?;
    let topo = mesh.topology();
    let (edges, vertices, inconsistent) = (
        topo.nonmanifold_edge_count(),
        topo.nonmanifold_vertices().len(),
        topo.inconsistent_edge_count(),
    );
    if edges + vertices + inconsistent > 0 {
        return Err(QuadRemeshError::NotManifold {
            edges,
            vertices,
            inconsistent,
        });
    }
    let raw = input_features(mesh, &topo, &opts.features)?;
    let area = mesh.props().area;
    let mut h = if opts.target_length > 0.0 {
        opts.target_length
    } else if opts.target_faces > 0 {
        (area / opts.target_faces as f64).sqrt()
    } else {
        0.0
    };
    if !(h.is_finite() && h > 0.0) {
        return Err(QuadRemeshError::Length(h));
    }
    let faces = area / (h * h);
    if faces > MAX_FACES as f64 {
        return Err(QuadRemeshError::TooFine {
            length: h,
            area,
            faces,
        });
    }
    let requested = h;
    let mut attempt = 0;
    loop {
        attempt += 1;
        let feat = match opts.features {
            QuadFeatures::Edges(_) => raw.clone(),
            _ => prune_features(mesh, &topo, &raw, h),
        };
        let mut out = remesh_at(mesh, &topo, &feat, h, opts)?;
        out.stats.requested_length = requested;
        out.stats.attempts = attempt;
        out.stats.feature_edges = feat.iter().filter(|&&x| x).count();
        let s = out.stats.mesh;
        let bad = s.flipped > 2.max(s.faces / 100);
        let next_faces = area / (0.5625 * h * h);
        if bad && attempt <= opts.refine_attempts && next_faces <= MAX_FACES as f64 {
            h *= 0.75;
            continue;
        }
        if s.flipped > 0 {
            out.stats.warnings.push(format!(
                "{} of {} faces fold against the surface at edge length {:.3} mm \
                 (features thinner than the edge length); use a shorter length",
                s.flipped, s.faces, h
            ));
        }
        return Ok(out);
    }
}

/// One remesh at edge length `h`.
fn remesh_at(
    mesh: &Mesh,
    topo: &MeshTopology,
    feat: &[bool],
    h: f64,
    opts: &QuadRemeshOptions,
) -> Result<QuadRemesh, QuadRemeshError> {
    // 1. Working mesh: isotropic, edges about h / 4, the features kept as
    // lines and their corners in place.
    let (wm, tri_feat) = {
        let corners = feature_corners(mesh, topo, feat, opts.corner_angle);
        let ropts = RemeshOptions {
            iterations: 5,
            ..RemeshOptions::uniform(h / 4.0)
        };
        let hm = remesh_with(
            mesh,
            topo,
            feat,
            opts.corner_angle.cos(),
            Some(&corners),
            &ropts,
        );
        hm.to_mesh_with_features()
    };
    let wt = wm.topology();
    let mut wfeat = vec![false; wt.edge_count()];
    for (t, f) in tri_feat.iter().enumerate() {
        for k in 0..3 {
            if f[k] {
                let e = wt.half_edge_edge((t * 3 + k) as u32);
                if e != NONE {
                    wfeat[e as usize] = true;
                }
            }
        }
    }
    for (e, x) in wfeat.iter_mut().enumerate() {
        if wt.is_boundary_edge(e as u32) {
            *x = true;
        }
    }
    let nv = wm.vertex_count();
    if nv == 0 || wm.triangle_count() == 0 {
        return Err(QuadRemeshError::Failed("no usable triangles".into()));
    }

    // 2. Per-vertex data.
    let p: Vec<Vec3> = (0..nv as u32).map(|v| wm.point(v)).collect();
    let n = vertex_normals(&wm, &wt);
    let mut area = vec![0.0f64; nv];
    for t in 0..wm.triangle_count() {
        let [a, b, c] = wm.corners(t);
        let s = (b - a).cross(c - a).length() / 6.0;
        for &v in &wm.triangles[t] {
            area[v as usize] += s;
        }
    }
    let mut kind = vec![Kind::Interior; nv];
    let mut cq = vec![Vec3::ZERO; nv];
    let mut pin = vec![Pin::Free; nv];
    let corner_cos = opts.corner_angle.cos();
    for v in 0..nv as u32 {
        let ends: Vec<u32> = wt
            .vertex_neighbors(v)
            .iter()
            .zip(wt.vertex_edges(v))
            .filter(|&(_, &e)| wfeat[e as usize])
            .map(|(&w, _)| w)
            .collect();
        let vi = v as usize;
        match ends.len() {
            0 => {}
            2 => {
                let (a, b) = (p[ends[0] as usize], p[ends[1] as usize]);
                let (d0, d1) = (
                    (p[vi] - a).normalize_or_zero(),
                    (b - p[vi]).normalize_or_zero(),
                );
                let t = (b - a) - n[vi] * n[vi].dot(b - a);
                match t.try_normalize() {
                    Some(t) if d0.dot(d1) >= corner_cos => {
                        kind[vi] = Kind::Feature;
                        cq[vi] = t;
                        pin[vi] = Pin::Line(p[vi], t);
                    }
                    _ => {
                        kind[vi] = Kind::Corner;
                        pin[vi] = Pin::Point(p[vi]);
                    }
                }
            }
            _ => {
                kind[vi] = Kind::Corner;
                pin[vi] = Pin::Point(p[vi]);
            }
        }
    }
    let soft = if opts.alignment > 0.0 {
        let c = curvature(&wm, &wt, &CurvatureOptions { smoothing: 2 });
        // Curvature estimates next to a crease see the crease: no alignment
        // within three rings of a feature.
        let mut near = vec![false; nv];
        let mut front: Vec<u32> = (0..nv as u32)
            .filter(|&v| kind[v as usize] != Kind::Interior)
            .collect();
        for &v in &front {
            near[v as usize] = true;
        }
        for _ in 0..3 {
            let mut next_front = Vec::new();
            for &v in &front {
                for &w in wt.vertex_neighbors(v) {
                    if !near[w as usize] {
                        near[w as usize] = true;
                        next_front.push(w);
                    }
                }
            }
            front = next_front;
        }
        (0..nv)
            .map(|v| {
                let (k1, k2) = (c.k_max[v] as f64, c.k_min[v] as f64);
                let diff = (k1 - k2).abs();
                let ratio = diff / (k1.abs() + k2.abs() + 1e-300);
                let strength = ((diff * h - 0.02) / 0.1).clamp(0.0, 1.0);
                let s = ratio * strength;
                if s > 0.0 && !near[v] {
                    to_vec3(c.dir_max[v]) * s
                } else {
                    Vec3::ZERO
                }
            })
            .collect()
    } else {
        vec![Vec3::ZERO; nv]
    };
    let mut graph = Graph {
        offsets: Vec::with_capacity(nv + 1),
        ..Graph::default()
    };
    graph.offsets.push(0);
    for v in 0..nv as u32 {
        for &w in wt.vertex_neighbors(v) {
            if w != v {
                graph.nbrs.push(w);
                graph.weights.push(1.0);
            }
        }
        graph.offsets.push(graph.nbrs.len() as u32);
    }

    // 3. Fields.
    let fields = field::solve(
        FieldInput {
            p: p.clone(),
            n: n.clone(),
            area,
            graph,
            cq,
            pin,
            soft,
        },
        &FieldSettings {
            h,
            iterations: opts.iterations.max(1),
            alignment: opts.alignment,
        },
    );
    let lv = fields.finest();
    let singularities = (0..wm.triangle_count())
        .into_par_iter()
        .filter(|&t| {
            let tri = wm.triangles[t];
            if tri.iter().any(|&v| kind[v as usize] == Kind::Corner) {
                return false;
            }
            let mut index = 0;
            for k in 0..3 {
                let (i, j) = (tri[k] as usize, tri[(k + 1) % 3] as usize);
                let (a, b) = field::compat_orientation_index(lv.q[i], lv.n[i], lv.q[j], lv.n[j]);
                index += b - a;
            }
            index.rem_euclid(4) != 0
        })
        .count();

    // 4. Extraction.
    let ext = extract::extract(&wm, &wt, &wfeat, &kind, lv, h);
    if ext.faces.is_empty() {
        return Err(QuadRemeshError::Failed("no faces came out".into()));
    }

    // 5. Projection.
    let surface = Surface::new(&wm, &wt, &wfeat, &n, h);
    let projected: Vec<(Vec3, Vec3)> = (0..ext.positions.len())
        .into_par_iter()
        .map(|i| {
            let src = ext.source[i] as usize;
            let x = ext.positions[i];
            match ext.kind[i] {
                Kind::Corner => (p[src], n[src]),
                Kind::Feature => {
                    let q = surface.on_features(x).unwrap_or(x);
                    let (_, nn) = surface.on_surface(q, n[src]);
                    (q, nn)
                }
                Kind::Interior => surface.on_surface(x, n[src]),
            }
        })
        .collect();
    let mut poly = PolyMesh {
        positions: projected.iter().map(|x| x.0).collect(),
        normals: projected.iter().map(|x| x.1).collect(),
        faces: ext.faces,
        creases: ext.creases,
    };
    relax(&mut poly, &ext.kind, &surface, opts.smoothing);
    let creases: std::collections::HashSet<(u32, u32)> =
        poly.creases.iter().map(|&[a, b]| (a, b)).collect();
    cleanup::cancel_triangle_pairs(&mut poly.faces, &poly.positions, &creases);
    relax(&mut poly, &ext.kind, &surface, opts.smoothing);
    let mesh_stats = poly.stats();
    if !mesh_stats.manifold {
        return Err(QuadRemeshError::Failed(
            "the extracted mesh is not manifold".into(),
        ));
    }

    // 6. All-quad split.
    let quads = opts.split_to_quads.then(|| split_to_quads(&poly, &surface));
    let quad_stats = quads.as_ref().map(PolyMesh::stats);
    Ok(QuadRemesh {
        mesh: poly,
        quads,
        stats: QuadRemeshStats {
            requested_length: h,
            length: h,
            attempts: 1,
            working_triangles: wm.triangle_count(),
            levels: fields.levels.len(),
            singularities,
            feature_edges: 0,
            mesh: mesh_stats,
            quads: quad_stats,
            warnings: Vec::new(),
        },
    })
}

/// Tangential relaxation: each free vertex moves to the mean of its faces'
/// centroids within its tangent plane, each vertex on a crease or boundary
/// chain to the middle of its two chain neighbours along the chain, corners
/// stay; then everything is projected back (feature vertices onto the
/// feature lines).
fn relax(poly: &mut PolyMesh, kind: &[Kind], surface: &Surface, iterations: u32) {
    if iterations == 0 {
        return;
    }
    let nv = poly.positions.len();
    // Feature chain neighbours: creases and open edges.
    let mut uses: HashMap<(u32, u32), u32> = HashMap::new();
    for f in &poly.faces {
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut chain: Vec<Vec<u32>> = vec![Vec::new(); nv];
    let mut open: Vec<(u32, u32)> = uses
        .iter()
        .filter(|&(_, &n)| n == 1)
        .map(|(&e, _)| e)
        .collect();
    open.sort_unstable();
    for (a, b) in open
        .into_iter()
        .chain(poly.creases.iter().map(|&[a, b]| (a, b)))
    {
        chain[a as usize].push(b);
        chain[b as usize].push(a);
    }
    let mut faces_of: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for (fi, f) in poly.faces.iter().enumerate() {
        for &v in f {
            faces_of[v as usize].push(fi as u32);
        }
    }
    for _ in 0..iterations {
        let centroids: Vec<Vec3> = poly
            .faces
            .par_iter()
            .map(|f| f.iter().map(|&v| poly.positions[v as usize]).sum::<Vec3>() / f.len() as f64)
            .collect();
        let pos = &poly.positions;
        let nrm = &poly.normals;
        let moved: Vec<(Vec3, Vec3)> = (0..nv)
            .into_par_iter()
            .map(|v| {
                let (p, n) = (pos[v], nrm[v]);
                if kind[v] == Kind::Corner || faces_of[v].is_empty() {
                    return (p, n);
                }
                match chain[v].len() {
                    0 => {
                        let c = faces_of[v]
                            .iter()
                            .map(|&f| centroids[f as usize])
                            .sum::<Vec3>()
                            / faces_of[v].len() as f64;
                        let d = c - p;
                        surface.on_surface(p + d - n * n.dot(d), n)
                    }
                    2 => {
                        let (a, b) = (pos[chain[v][0] as usize], pos[chain[v][1] as usize]);
                        let t = (b - a).normalize_or_zero();
                        let d = (a + b) * 0.5 - p;
                        let x = p + t * t.dot(d);
                        let q = surface.on_features(x).unwrap_or(x);
                        let (_, nn) = surface.on_surface(q, n);
                        (q, nn)
                    }
                    _ => (p, n),
                }
            })
            .collect();
        poly.positions = moved.iter().map(|m| m.0).collect();
        poly.normals = moved.iter().map(|m| m.1).collect();
    }
}

/// One Catmull-Clark split: a vertex at each face's centroid and each
/// edge's midpoint, projected onto the surface (crease and boundary
/// midpoints onto the feature lines); each n-sided face becomes n quads.
fn split_to_quads(poly: &PolyMesh, surface: &Surface) -> PolyMesh {
    let nv = poly.positions.len();
    let crease: std::collections::HashSet<(u32, u32)> =
        poly.creases.iter().map(|&[a, b]| (a, b)).collect();
    // Open edges.
    let mut uses: HashMap<(u32, u32), u32> = HashMap::new();
    for f in &poly.faces {
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    // New points: (unprojected position, normal hint, on a feature).
    let mut new: Vec<(Vec3, Vec3, bool)> = Vec::new();
    let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
    let mut faces = Vec::with_capacity(poly.faces.len() * 4);
    let mut creases = Vec::new();
    for f in &poly.faces {
        let m = f.len();
        let c: Vec3 = f.iter().map(|&v| poly.positions[v as usize]).sum::<Vec3>() / m as f64;
        let cn: Vec3 = f.iter().map(|&v| poly.normals[v as usize]).sum();
        let cn = cn
            .try_normalize()
            .unwrap_or(poly.face_normal(f).normalize_or_zero());
        let ci = (nv + new.len()) as u32;
        new.push((c, cn, false));
        let mut mids = Vec::with_capacity(m);
        for k in 0..m {
            let (a, b) = (f[k], f[(k + 1) % m]);
            let key = (a.min(b), a.max(b));
            let id = *mid.entry(key).or_insert_with(|| {
                let (pa, pb) = (poly.positions[a as usize], poly.positions[b as usize]);
                let hint =
                    (poly.normals[a as usize] + poly.normals[b as usize]).normalize_or_zero();
                let on_feature = crease.contains(&key) || uses.get(&key) == Some(&1);
                let id = (nv + new.len()) as u32;
                new.push(((pa + pb) * 0.5, hint, on_feature));
                if crease.contains(&key) {
                    creases.push([key.0, id]);
                    creases.push([key.1, id]);
                }
                id
            });
            mids.push(id);
        }
        for k in 0..m {
            faces.push(vec![f[k], mids[k], ci, mids[(k + m - 1) % m]]);
        }
    }
    let projected: Vec<(Vec3, Vec3)> = new
        .par_iter()
        .map(|&(x, hint, on_feature)| {
            if on_feature && let Some(q) = surface.on_features(x) {
                let (_, nn) = surface.on_surface(q, hint);
                return (q, nn);
            }
            surface.on_surface(x, hint)
        })
        .collect();
    let mut positions = poly.positions.clone();
    let mut normals = poly.normals.clone();
    positions.extend(projected.iter().map(|x| x.0));
    normals.extend(projected.iter().map(|x| x.1));
    for c in &mut creases {
        c.sort_unstable();
    }
    creases.sort_unstable();
    PolyMesh {
        positions,
        normals,
        faces,
        creases,
    }
}

impl Mesh {
    /// Feature-aligned quad remesh (see [`quad_remesh`]).
    pub fn quad_remesh(&self, opts: &QuadRemeshOptions) -> Result<QuadRemesh, QuadRemeshError> {
        quad_remesh(self, opts)
    }
}
