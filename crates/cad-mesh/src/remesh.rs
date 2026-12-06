//! Isotropic remeshing (Botsch and Kobbelt, "A remeshing approach to
//! multiresolution modeling", 2004), following the rules of the PMP
//! library's `uniform_remeshing` / `adaptive_remeshing`.
//!
//! Each iteration splits edges longer than 4/3 of the target length,
//! collapses edges shorter than 4/5 of it, flips edges to bring valences
//! toward 6 (4 on boundaries), moves vertices toward the centroid of their
//! neighbours within the tangent plane, and projects them back onto the
//! original surface. Sharp feature lines (dihedral angle) and boundaries
//! are kept: their edges are split but never flipped, their vertices only
//! merge and slide along the line and are projected back onto it, and the
//! corners where lines meet never move. With [`RemeshOptions::adaptive`]
//! the target length follows the curvature of the original surface.
//!
//! Splits, collapses and flips run in a fixed order; smoothing and
//! projection run in parallel but read only the previous state, so the
//! result does not depend on the number of threads.

use crate::Mesh;
use crate::bvh::{Bvh, closest_on_segment, closest_on_triangle};
use crate::curvature::{CurvatureOptions, curvature, to_f32};
use crate::features::sharp_edges;
use crate::topology::{MeshTopology, NONE, next, prev};
use cad_math::Vec3;
use rayon::prelude::*;

/// Settings for [`remesh`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemeshOptions {
    /// Target edge length, mm (the largest length when adaptive).
    pub target_length: f64,
    /// Split / collapse / flip / smooth rounds.
    pub iterations: u32,
    /// Edges sharper than this (radians) are kept as feature lines; `None`
    /// treats every edge as smooth.
    pub feature_angle: Option<f64>,
    /// `Some(tolerance)`: edge lengths follow the curvature so that an edge
    /// deviates from the surface by about `tolerance` mm, between
    /// `min_length` and `target_length`.
    pub adaptive: Option<f64>,
    /// Shortest target length when adaptive, mm.
    pub min_length: f64,
    /// Tangential smoothing steps per iteration.
    pub smoothing_steps: u32,
    /// Project vertices back onto the original surface.
    pub project: bool,
}

impl RemeshOptions {
    /// Uniform edges of length `length`.
    pub fn uniform(length: f64) -> Self {
        Self {
            target_length: length,
            iterations: 10,
            feature_angle: Some(40f64.to_radians()),
            adaptive: None,
            min_length: length,
            smoothing_steps: 3,
            project: true,
        }
    }

    /// Edges between `min` and `max` long, shorter where the surface curves
    /// so that each deviates from it by about `tolerance`.
    pub fn adaptive(min: f64, max: f64, tolerance: f64) -> Self {
        Self {
            target_length: max,
            adaptive: Some(tolerance),
            min_length: min,
            ..Self::uniform(max)
        }
    }
}

/// The original surface vertices are projected onto.
struct Reference {
    tri_pts: Vec<[Vec3; 3]>,
    tri_size: Vec<[f64; 3]>,
    tris: Bvh,
    feature_segs: Vec<[Vec3; 2]>,
    feature_size: Vec<[f64; 2]>,
    features: Bvh,
    boundary_segs: Vec<[Vec3; 2]>,
    boundary_size: Vec<[f64; 2]>,
    boundaries: Bvh,
}

impl Reference {
    fn segments(
        mesh: &Mesh,
        topo: &MeshTopology,
        size: &[f64],
        pick: impl Fn(u32) -> bool,
    ) -> (Vec<[Vec3; 2]>, Vec<[f64; 2]>, Bvh) {
        let mut segs = Vec::new();
        let mut sizes = Vec::new();
        for e in 0..topo.edge_count() as u32 {
            if pick(e) {
                let [a, b] = topo.edge(e);
                segs.push([mesh.point(a), mesh.point(b)]);
                sizes.push([size[a as usize], size[b as usize]]);
            }
        }
        let boxes: Vec<_> = segs
            .iter()
            .map(|s| (s[0].min(s[1]), s[0].max(s[1])))
            .collect();
        let bvh = Bvh::new(&boxes);
        (segs, sizes, bvh)
    }

    fn new(mesh: &Mesh, topo: &MeshTopology, sharp: &[bool], size: &[f64]) -> Self {
        let tri_pts: Vec<[Vec3; 3]> = (0..mesh.triangle_count())
            .map(|t| mesh.corners(t))
            .collect();
        let tri_size = mesh
            .triangles
            .iter()
            .map(|t| t.map(|v| size[v as usize]))
            .collect();
        let boxes: Vec<_> = tri_pts
            .iter()
            .map(|t| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2])))
            .collect();
        let tris = Bvh::new(&boxes);
        let (feature_segs, feature_size, features) =
            Self::segments(mesh, topo, size, |e| sharp[e as usize]);
        let (boundary_segs, boundary_size, boundaries) =
            Self::segments(mesh, topo, size, |e| topo.is_boundary_edge(e));
        Reference {
            tri_pts,
            tri_size,
            tris,
            feature_segs,
            feature_size,
            features,
            boundary_segs,
            boundary_size,
            boundaries,
        }
    }

    /// Nearest point on the surface and the target size there.
    fn on_surface(&self, p: Vec3) -> Option<(Vec3, f64)> {
        self.tris
            .closest(p, |i| {
                let [a, b, c] = self.tri_pts[i as usize];
                let (q, w) = closest_on_triangle(p, a, b, c);
                ((q - p).length_squared(), (q, w))
            })
            .map(|(i, _, (q, w))| {
                let s = self.tri_size[i as usize];
                (q, s[0] * w[0] + s[1] * w[1] + s[2] * w[2])
            })
    }

    /// Nearest point on a set of segments and the target size there.
    fn on_segments(
        segs: &[[Vec3; 2]],
        sizes: &[[f64; 2]],
        bvh: &Bvh,
        p: Vec3,
    ) -> Option<(Vec3, f64)> {
        bvh.closest(p, |i| {
            let [a, b] = segs[i as usize];
            let (q, t) = closest_on_segment(p, a, b);
            ((q - p).length_squared(), (q, t))
        })
        .map(|(i, _, (q, t))| {
            let s = sizes[i as usize];
            (q, s[0] * (1.0 - t) + s[1] * t)
        })
    }
}

/// A triangle mesh as a corner table: half-edge `h = 3 t + k` runs from
/// corner `k` of triangle `t` to corner `k + 1`.
pub(crate) struct Hm {
    pub(crate) vtx: Vec<u32>,
    pub(crate) twin: Vec<u32>,
    pub(crate) feat: Vec<bool>,
    pub(crate) tri_alive: Vec<bool>,
    pos: Vec<Vec3>,
    /// One outgoing half-edge per vertex; the open one on a boundary.
    pub(crate) vout: Vec<u32>,
    vfeat: Vec<bool>,
    vlock: Vec<bool>,
    /// Several fans meet at the vertex: never touched.
    pub(crate) vpinch: Vec<bool>,
    size: Vec<f64>,
}

impl Hm {
    pub(crate) fn from_mesh(
        mesh: &Mesh,
        topo: &MeshTopology,
        sharp: &[bool],
        corner_cos: f64,
    ) -> Self {
        let nt = mesh.triangles.len();
        let nv = mesh.positions.len();
        let mut vtx = Vec::with_capacity(nt * 3);
        for t in &mesh.triangles {
            vtx.extend_from_slice(t);
        }
        let mut tri_alive: Vec<bool> = mesh
            .triangles
            .iter()
            .map(|&[a, b, c]| a != b && b != c && a != c)
            .collect();
        let mut twin = vec![NONE; nt * 3];
        let mut feat = vec![false; nt * 3];
        for h in 0..nt * 3 {
            let tw = topo.twin(h as u32);
            // Only consistently oriented manifold edges are glued.
            if tw != NONE
                && vtx[h] != vtx[tw as usize]
                && tri_alive[h / 3]
                && tri_alive[tw as usize / 3]
            {
                twin[h] = tw;
            }
            let e = topo.half_edge_edge(h as u32);
            if e != NONE {
                feat[h] = sharp[e as usize];
            }
        }
        // Zero-area triangles would break the local operations; they are
        // dropped (the surface keeps no hole since they have no area, but
        // their edges become open).
        for t in 0..nt {
            if tri_alive[t] {
                let [a, b, c] = mesh.corners(t);
                if (b - a).cross(c - a).length_squared() == 0.0 {
                    tri_alive[t] = false;
                    for h in t * 3..t * 3 + 3 {
                        let tw = twin[h];
                        if tw != NONE {
                            twin[tw as usize] = NONE;
                            twin[h] = NONE;
                        }
                    }
                }
            }
        }
        let mut hm = Hm {
            vtx,
            twin,
            feat,
            tri_alive,
            pos: (0..nv as u32).map(|v| mesh.point(v)).collect(),
            vout: vec![NONE; nv],
            vfeat: vec![false; nv],
            vlock: vec![false; nv],
            vpinch: vec![false; nv],
            size: vec![0.0; nv],
        };
        let mut corners = vec![0u32; nv];
        for h in 0..nt * 3 {
            if hm.tri_alive[h / 3] {
                let v = hm.vtx[h] as usize;
                corners[v] += 1;
                if hm.vout[v] == NONE {
                    hm.vout[v] = h as u32;
                }
            }
        }
        let mut buf = Vec::new();
        let mut fdeg = vec![0u32; nv];
        for h in 0..nt * 3 {
            if hm.tri_alive[h / 3] && hm.feat[h] && (hm.twin[h] == NONE || h < hm.twin[h] as usize)
            {
                fdeg[hm.vtx[h] as usize] += 1;
                fdeg[hm.vtx[next(h as u32) as usize] as usize] += 1;
            }
        }
        for v in 0..nv as u32 {
            if hm.vout[v as usize] == NONE {
                continue;
            }
            hm.adjust_outgoing(v);
            hm.outgoing_into(v, &mut buf);
            if buf.len() != corners[v as usize] as usize || topo.is_nonmanifold_vertex(v) {
                hm.vpinch[v as usize] = true;
                hm.vlock[v as usize] = true;
            }
            let d = fdeg[v as usize];
            hm.vfeat[v as usize] = d > 0;
            if d > 0 && d != 2 {
                hm.vlock[v as usize] = true;
            }
            if hm.is_boundary(v) {
                // A boundary corner.
                let h0 = hm.vout[v as usize];
                let last = *buf.last().unwrap();
                let a = hm.pos[hm.vtx[next(h0) as usize] as usize];
                let b = hm.pos[hm.vtx[prev(last) as usize] as usize];
                let p = hm.pos[v as usize];
                let (da, db) = ((p - b).normalize_or_zero(), (a - p).normalize_or_zero());
                if da.dot(db) < corner_cos || d > 0 {
                    hm.vlock[v as usize] = true;
                }
            }
        }
        hm
    }

    #[inline]
    pub(crate) fn is_boundary(&self, v: u32) -> bool {
        let h = self.vout[v as usize];
        h != NONE && self.twin[h as usize] == NONE
    }

    /// Makes `vout[v]` the open half-edge if `v` is on a boundary.
    fn adjust_outgoing(&mut self, v: u32) {
        let h0 = self.vout[v as usize];
        if h0 == NONE {
            return;
        }
        let mut h = h0;
        let mut steps = 0;
        loop {
            let t = self.twin[h as usize];
            if t == NONE {
                break;
            }
            h = next(t);
            steps += 1;
            if h == h0 || steps > 4096 {
                break;
            }
        }
        self.vout[v as usize] = h;
    }

    /// Outgoing half-edges of `v` in order around it.
    pub(crate) fn outgoing_into(&self, v: u32, out: &mut Vec<u32>) {
        out.clear();
        let h0 = self.vout[v as usize];
        if h0 == NONE {
            return;
        }
        let mut h = h0;
        loop {
            out.push(h);
            let t = self.twin[prev(h) as usize];
            if t == NONE || t == h0 || out.len() > 4096 {
                break;
            }
            h = t;
        }
    }

    /// Neighbours of `v` in order around it.
    fn neighbors_into(&self, v: u32, hes: &mut Vec<u32>, out: &mut Vec<u32>) {
        self.outgoing_into(v, hes);
        out.clear();
        out.extend(hes.iter().map(|&h| self.vtx[next(h) as usize]));
        if self.is_boundary(v)
            && let Some(&last) = hes.last()
        {
            out.push(self.vtx[prev(last) as usize]);
        }
    }

    fn valence(&self, v: u32, hes: &mut Vec<u32>) -> i32 {
        self.outgoing_into(v, hes);
        hes.len() as i32 + self.is_boundary(v) as i32
    }

    fn tri_normal(&self, t: u32) -> Vec3 {
        let [a, b, c] = [0, 1, 2].map(|k| self.pos[self.vtx[(t * 3 + k) as usize] as usize]);
        (b - a).cross(c - a)
    }

    fn new_tri(&mut self, a: u32, b: u32, c: u32) -> u32 {
        let t = self.tri_alive.len() as u32;
        self.vtx.extend_from_slice(&[a, b, c]);
        self.twin.extend_from_slice(&[NONE; 3]);
        self.feat.extend_from_slice(&[false; 3]);
        self.tri_alive.push(true);
        t
    }

    fn link(&mut self, a: u32, b: u32) {
        if a != NONE {
            self.twin[a as usize] = b;
        }
        if b != NONE {
            self.twin[b as usize] = a;
        }
    }

    /// Splits the edge of half-edge `h` at its midpoint.
    fn split(&mut self, h: u32) {
        let a = self.vtx[h as usize];
        let b = self.vtx[next(h) as usize];
        let m = self.pos.len() as u32;
        self.pos
            .push((self.pos[a as usize] + self.pos[b as usize]) * 0.5);
        self.size
            .push(0.5 * (self.size[a as usize] + self.size[b as usize]));
        let edge_feat = self.feat[h as usize];
        self.vfeat.push(edge_feat);
        self.vlock.push(false);
        self.vpinch.push(false);
        self.vout.push(NONE);
        let g = self.twin[h as usize];
        // Side of h: (a, b, c) becomes (a, m, c) + (m, b, c).
        let (n, p) = (next(h), prev(h));
        let c = self.vtx[p as usize];
        let tn = self.twin[n as usize];
        let fn_ = self.feat[n as usize];
        let t2 = self.new_tri(m, b, c);
        let (q0, q1, q2) = (t2 * 3, t2 * 3 + 1, t2 * 3 + 2);
        self.vtx[n as usize] = m;
        self.link(q1, tn);
        self.link(q2, n);
        self.feat[q1 as usize] = fn_;
        self.feat[n as usize] = false;
        self.feat[q2 as usize] = false;
        self.feat[q0 as usize] = edge_feat;
        if self.vout[b as usize] == n {
            self.vout[b as usize] = q1;
        }
        if g == NONE {
            self.twin[h as usize] = NONE;
            self.twin[q0 as usize] = NONE;
            self.vout[m as usize] = q0;
            // a's open half-edge is still h (now a -> m).
        } else {
            // Side of g: (b, a, d) becomes (b, m, d) + (m, a, d).
            let (gn, gp) = (next(g), prev(g));
            let d = self.vtx[gp as usize];
            let tgn = self.twin[gn as usize];
            let fgn = self.feat[gn as usize];
            let s2 = self.new_tri(m, a, d);
            let (r0, r1, r2) = (s2 * 3, s2 * 3 + 1, s2 * 3 + 2);
            self.vtx[gn as usize] = m;
            self.link(r1, tgn);
            self.link(r2, gn);
            self.feat[r1 as usize] = fgn;
            self.feat[gn as usize] = false;
            self.feat[r2 as usize] = false;
            self.feat[r0 as usize] = edge_feat;
            self.link(h, r0);
            self.link(g, q0);
            if self.vout[a as usize] == gn {
                self.vout[a as usize] = r1;
            }
            self.vout[m as usize] = q0;
            self.adjust_outgoing(a);
            self.adjust_outgoing(b);
        }
    }

    /// The vertex across the edge of `h` in its triangle, and in the twin's
    /// (NONE on a boundary).
    fn wings(&self, h: u32) -> (u32, u32) {
        let g = self.twin[h as usize];
        (
            self.vtx[prev(h) as usize],
            if g == NONE {
                NONE
            } else {
                self.vtx[prev(g) as usize]
            },
        )
    }

    /// Topological check for merging the ends of `h` (PMP
    /// `is_collapse_ok`, symmetric in the two ends).
    pub(crate) fn collapse_topology_ok(
        &self,
        h: u32,
        hes: &mut Vec<u32>,
        n0: &mut Vec<u32>,
        n1: &mut Vec<u32>,
    ) -> bool {
        self.collapse_check(h, hes, n0, n1, false)
    }

    /// [`Self::collapse_topology_ok`], but the "no smaller than a
    /// tetrahedron" rule only applies where both ends are inside: next to an
    /// open corner a collapse may leave the corner a single triangle.
    pub(crate) fn collapse_topology_ok_open(
        &self,
        h: u32,
        hes: &mut Vec<u32>,
        n0: &mut Vec<u32>,
        n1: &mut Vec<u32>,
    ) -> bool {
        self.collapse_check(h, hes, n0, n1, true)
    }

    fn collapse_check(
        &self,
        h: u32,
        hes: &mut Vec<u32>,
        n0: &mut Vec<u32>,
        n1: &mut Vec<u32>,
        open_corners: bool,
    ) -> bool {
        let (v0, v1) = (self.vtx[h as usize], self.vtx[next(h) as usize]);
        let g = self.twin[h as usize];
        if self.twin[next(h) as usize] == NONE && self.twin[prev(h) as usize] == NONE {
            return false;
        }
        if g != NONE && self.twin[next(g) as usize] == NONE && self.twin[prev(g) as usize] == NONE {
            return false;
        }
        let (vl, vr) = self.wings(h);
        if vl == vr {
            return false;
        }
        if g != NONE && self.is_boundary(v0) && self.is_boundary(v1) {
            return false;
        }
        self.neighbors_into(v0, hes, n0);
        self.neighbors_into(v1, hes, n1);
        for x in n0.iter() {
            if *x != vl && *x != vr && n1.contains(x) {
                return false;
            }
        }
        // A closed piece must not shrink below a tetrahedron.
        let inside = !(open_corners && (self.is_boundary(v0) || self.is_boundary(v1)));
        if g != NONE && inside && n0.len() + n1.len() <= 6 {
            return false;
        }
        true
    }

    /// Geometric check for moving `remove` onto `keep`: no triangle flips
    /// or degenerates, and no edge at `keep` grows past `max_len`.
    pub(crate) fn collapse_geometry_ok(
        &self,
        remove: u32,
        keep: u32,
        max_len: f64,
        hes: &mut Vec<u32>,
    ) -> bool {
        let pk = self.pos[keep as usize];
        self.outgoing_into(remove, hes);
        for &h in hes.iter() {
            let t = h / 3;
            let (b, c) = (self.vtx[next(h) as usize], self.vtx[prev(h) as usize]);
            if b == keep || c == keep {
                continue;
            }
            let (pb, pc) = (self.pos[b as usize], self.pos[c as usize]);
            if (pb - pk).length() > max_len {
                return false;
            }
            let old = self.tri_normal(t);
            let new = (pb - pk).cross(pc - pk);
            if old.dot(new) <= 0.0 || new.length_squared() <= 1e-24 {
                return false;
            }
        }
        if self.is_boundary(remove)
            && let Some(&last) = hes.last()
        {
            let c = self.vtx[prev(last) as usize];
            if c != keep && (self.pos[c as usize] - pk).length() > max_len {
                return false;
            }
        }
        true
    }

    /// Merges `remove` into the other end of `h` (which keeps its place).
    pub(crate) fn collapse(&mut self, h: u32, remove: u32, hes: &mut Vec<u32>) {
        let (a, b) = (self.vtx[h as usize], self.vtx[next(h) as usize]);
        let keep = if a == remove { b } else { a };
        let g = self.twin[h as usize];
        self.outgoing_into(remove, hes);
        for &x in hes.iter() {
            self.vtx[x as usize] = keep;
        }
        let mut fix = vec![keep];
        for e in [h, g] {
            if e == NONE {
                continue;
            }
            let (x, y) = (next(e), prev(e));
            let w = self.vtx[y as usize];
            let (tx, ty) = (self.twin[x as usize], self.twin[y as usize]);
            let f = self.feat[x as usize] || self.feat[y as usize];
            self.link(tx, ty);
            if tx != NONE {
                self.feat[tx as usize] = f;
            }
            if ty != NONE {
                self.feat[ty as usize] = f;
            }
            self.tri_alive[(e / 3) as usize] = false;
            // Valid outgoing half-edges for the third vertex and `keep`.
            self.vout[w as usize] = if tx != NONE { tx } else { next(ty) };
            self.vout[keep as usize] = if ty != NONE { ty } else { next(tx) };
            fix.push(w);
        }
        self.vout[remove as usize] = NONE;
        for v in fix {
            self.adjust_outgoing(v);
        }
    }

    fn flip_ok(&self, h: u32, hes: &mut Vec<u32>, buf: &mut Vec<u32>) -> bool {
        let g = self.twin[h as usize];
        if g == NONE || self.feat[h as usize] {
            return false;
        }
        let (a, b) = (self.vtx[h as usize], self.vtx[next(h) as usize]);
        let (c, d) = self.wings(h);
        if c == d || [a, b, c, d].iter().any(|&v| self.vpinch[v as usize]) {
            return false;
        }
        self.neighbors_into(c, hes, buf);
        if buf.contains(&d) {
            return false;
        }
        // The new triangles (a, d, c) and (d, b, c) must face the same way
        // as the old ones.
        let [pa, pb, pc, pd] = [a, b, c, d].map(|v| self.pos[v as usize]);
        let old = self.tri_normal(h / 3) + self.tri_normal(g / 3);
        let n1 = (pd - pa).cross(pc - pa);
        let n2 = (pb - pd).cross(pc - pd);
        n1.dot(old) > 0.0 && n2.dot(old) > 0.0 && n1.dot(n2) > 0.0
    }

    fn flip(&mut self, h: u32) {
        let g = self.twin[h as usize];
        let (n, p) = (next(h), prev(h));
        let (gn, gp) = (next(g), prev(g));
        let (a, b, c, d) = (
            self.vtx[h as usize],
            self.vtx[n as usize],
            self.vtx[p as usize],
            self.vtx[gp as usize],
        );
        let (tn, tp, tgn, tgp) = (
            self.twin[n as usize],
            self.twin[p as usize],
            self.twin[gn as usize],
            self.twin[gp as usize],
        );
        let (fn_, fp, fgn, fgp) = (
            self.feat[n as usize],
            self.feat[p as usize],
            self.feat[gn as usize],
            self.feat[gp as usize],
        );
        // (h, n, p) = (d, c, a); (g, gn, gp) = (c, d, b).
        self.vtx[h as usize] = d;
        self.vtx[n as usize] = c;
        self.vtx[p as usize] = a;
        self.vtx[g as usize] = c;
        self.vtx[gn as usize] = d;
        self.vtx[gp as usize] = b;
        self.link(h, g);
        self.link(n, tp);
        self.link(p, tgn);
        self.link(gn, tgp);
        self.link(gp, tn);
        self.feat[h as usize] = false;
        self.feat[g as usize] = false;
        self.feat[n as usize] = fp;
        self.feat[p as usize] = fgn;
        self.feat[gn as usize] = fgp;
        self.feat[gp as usize] = fn_;
        self.vout[a as usize] = p;
        self.vout[b as usize] = gp;
        self.vout[c as usize] = n;
        self.vout[d as usize] = gn;
        for v in [a, b, c, d] {
            self.adjust_outgoing(v);
        }
    }

    /// The length of the edge of `h` if it is longer than 4/3 of its
    /// target and may be split.
    fn too_long(&self, h: u32) -> Option<f64> {
        let tw = self.twin[h as usize];
        if !self.tri_alive[(h / 3) as usize] || !(tw == NONE || h < tw) {
            return None;
        }
        let (a, b) = (self.vtx[h as usize], self.vtx[next(h) as usize]);
        if self.vpinch[a as usize] || self.vpinch[b as usize] {
            return None;
        }
        let len = (self.pos[a as usize] - self.pos[b as usize]).length();
        let target = 0.5 * (self.size[a as usize] + self.size[b as usize]);
        (len > 4.0 / 3.0 * target).then_some(len)
    }

    /// Splits long edges, longest first in each pass (close to longest-edge
    /// bisection, which keeps the triangles from degenerating), until none
    /// is left.
    fn split_long_edges(&mut self) {
        for _ in 0..64 {
            let mut long: Vec<(f64, u32)> = (0..self.vtx.len() as u32)
                .filter_map(|h| self.too_long(h).map(|l| (l, h)))
                .collect();
            if long.is_empty() {
                break;
            }
            long.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            for (_, h) in long {
                if self.too_long(h).is_some() {
                    self.split(h);
                }
            }
        }
    }

    fn collapse_short_edges(&mut self) {
        let (mut hes, mut n0, mut n1) = (Vec::new(), Vec::new(), Vec::new());
        let end = self.vtx.len() as u32;
        for h in 0..end {
            let tw = self.twin[h as usize];
            if !self.tri_alive[(h / 3) as usize] || !(tw == NONE || h < tw) {
                continue;
            }
            let (v0, v1) = (self.vtx[h as usize], self.vtx[next(h) as usize]);
            if v0 == v1 {
                continue;
            }
            let target = 0.5 * (self.size[v0 as usize] + self.size[v1 as usize]);
            let len = (self.pos[v0 as usize] - self.pos[v1 as usize]).length();
            if len >= 0.8 * target || self.vpinch[v0 as usize] || self.vpinch[v1 as usize] {
                continue;
            }
            // Which end may go (PMP rules).
            let (mut rm0, mut rm1) = (true, true);
            let (b0, b1) = (self.is_boundary(v0), self.is_boundary(v1));
            if b0 && b1 {
                if tw != NONE {
                    continue;
                }
            } else if b0 {
                rm0 = false;
            } else if b1 {
                rm1 = false;
            }
            let (f0, f1) = (self.vfeat[v0 as usize], self.vfeat[v1 as usize]);
            if f0 && f1 {
                if !self.feat[h as usize] {
                    continue;
                }
            } else if f0 {
                rm0 = false;
            } else if f1 {
                rm1 = false;
            }
            if self.vlock[v0 as usize] {
                rm0 = false;
            }
            if self.vlock[v1 as usize] {
                rm1 = false;
            }
            if !(rm0 || rm1) || !self.collapse_topology_ok(h, &mut hes, &mut n0, &mut n1) {
                continue;
            }
            let max_len = 4.0 / 3.0 * target;
            rm0 = rm0 && self.collapse_geometry_ok(v0, v1, max_len, &mut hes);
            rm1 = rm1 && self.collapse_geometry_ok(v1, v0, max_len, &mut hes);
            let remove = match (rm0, rm1) {
                (true, true) => {
                    // Remove the end with the lower valence.
                    if self.valence(v0, &mut hes) <= self.valence(v1, &mut hes) {
                        v0
                    } else {
                        v1
                    }
                }
                (true, false) => v0,
                (false, true) => v1,
                _ => continue,
            };
            self.collapse(h, remove, &mut hes);
        }
    }

    fn equalize_valences(&mut self) {
        let (mut hes, mut buf) = (Vec::new(), Vec::new());
        let end = self.vtx.len() as u32;
        for h in 0..end {
            let g = self.twin[h as usize];
            if !self.tri_alive[(h / 3) as usize] || g == NONE || h > g || self.feat[h as usize] {
                continue;
            }
            let (a, b) = (self.vtx[h as usize], self.vtx[next(h) as usize]);
            let (c, d) = self.wings(h);
            if self.vlock[a as usize] || self.vlock[b as usize] {
                continue;
            }
            let target = |v: u32| if self.is_boundary(v) { 4 } else { 6 };
            let val = [a, b, c, d].map(|v| self.valence(v, &mut hes));
            let tgt = [a, b, c, d].map(target);
            let before: i32 = (0..4).map(|i| (val[i] - tgt[i]).abs()).sum();
            let after = (val[0] - 1 - tgt[0]).abs()
                + (val[1] - 1 - tgt[1]).abs()
                + (val[2] + 1 - tgt[2]).abs()
                + (val[3] + 1 - tgt[3]).abs();
            if after < before && val[0] > 3 && val[1] > 3 && self.flip_ok(h, &mut hes, &mut buf) {
                self.flip(h);
            }
        }
    }

    /// Flips edges facing an angle over 170° where that makes it smaller.
    fn remove_caps(&mut self) {
        let (mut hes, mut buf) = (Vec::new(), Vec::new());
        let lim = 170f64.to_radians().cos();
        let angle_cos = |p: Vec3, a: Vec3, b: Vec3| {
            let (u, v) = (a - p, b - p);
            u.dot(v) / (u.length() * v.length()).max(1e-300)
        };
        for h in 0..self.vtx.len() as u32 {
            let g = self.twin[h as usize];
            if !self.tri_alive[(h / 3) as usize] || g == NONE || h > g || self.feat[h as usize] {
                continue;
            }
            let (a, b) = (self.vtx[h as usize], self.vtx[next(h) as usize]);
            let (c, d) = self.wings(h);
            let [pa, pb, pc, pd] = [a, b, c, d].map(|v| self.pos[v as usize]);
            let before = angle_cos(pc, pa, pb).min(angle_cos(pd, pa, pb));
            if before > lim {
                continue;
            }
            let after = angle_cos(pa, pc, pd).min(angle_cos(pb, pc, pd));
            if after > before && self.flip_ok(h, &mut hes, &mut buf) {
                self.flip(h);
            }
        }
    }

    /// Area-weighted vertex normal.
    fn vertex_normal(&self, v: u32, hes: &mut Vec<u32>) -> Vec3 {
        self.outgoing_into(v, hes);
        hes.iter()
            .map(|&h| self.tri_normal(h / 3))
            .sum::<Vec3>()
            .normalize_or_zero()
    }

    fn tangential_smoothing(&mut self) {
        let nv = self.pos.len();
        let new: Vec<Vec3> = (0..nv as u32)
            .into_par_iter()
            .map_init(
                || (Vec::new(), Vec::new()),
                |(hes, nb), v| {
                    let p = self.pos[v as usize];
                    let i = v as usize;
                    if self.vout[i] == NONE
                        || self.vlock[i]
                        || self.vpinch[i]
                        || self.is_boundary(v)
                    {
                        return p;
                    }
                    if self.vfeat[i] {
                        // Slide along the feature line.
                        self.outgoing_into(v, hes);
                        let ends: Vec<Vec3> = hes
                            .iter()
                            .filter(|&&h| self.feat[h as usize])
                            .map(|&h| self.pos[self.vtx[next(h) as usize] as usize])
                            .collect();
                        if ends.len() != 2 {
                            return p;
                        }
                        let t = (ends[0] - ends[1]).normalize_or_zero();
                        let u = (ends[0] + ends[1]) * 0.5 - p;
                        return p + t * u.dot(t);
                    }
                    self.neighbors_into(v, hes, nb);
                    if nb.is_empty() {
                        return p;
                    }
                    let c =
                        nb.iter().map(|&o| self.pos[o as usize]).sum::<Vec3>() / nb.len() as f64;
                    let n = self.vertex_normal(v, hes);
                    let u = c - p;
                    p + (u - n * n.dot(u))
                },
            )
            .collect();
        self.pos = new;
    }

    fn project(&mut self, reference: &Reference, adaptive: bool, min: f64, max: f64) {
        let nv = self.pos.len();
        let out: Vec<(Vec3, f64)> = (0..nv)
            .into_par_iter()
            .map(|i| {
                let p = self.pos[i];
                let s = self.size[i];
                if self.vout[i] == NONE || self.vlock[i] || self.vpinch[i] {
                    return (p, s);
                }
                let hit = if self.is_boundary(i as u32) && !reference.boundaries.is_empty() {
                    Reference::on_segments(
                        &reference.boundary_segs,
                        &reference.boundary_size,
                        &reference.boundaries,
                        p,
                    )
                } else if self.vfeat[i] && !reference.features.is_empty() {
                    Reference::on_segments(
                        &reference.feature_segs,
                        &reference.feature_size,
                        &reference.features,
                        p,
                    )
                } else {
                    reference.on_surface(p)
                };
                match hit {
                    Some((q, sz)) => (q, if adaptive { sz.clamp(min, max) } else { s }),
                    None => (p, s),
                }
            })
            .collect();
        for (i, (p, s)) in out.into_iter().enumerate() {
            self.pos[i] = p;
            self.size[i] = s;
        }
    }

    /// The live triangles as a mesh.
    fn to_mesh(&self) -> Mesh {
        let mut index = vec![NONE; self.pos.len()];
        let mut positions = Vec::new();
        let mut triangles = Vec::new();
        for t in 0..self.tri_alive.len() {
            if !self.tri_alive[t] {
                continue;
            }
            let tri = [0, 1, 2].map(|k| {
                let v = self.vtx[t * 3 + k] as usize;
                if index[v] == NONE {
                    index[v] = positions.len() as u32;
                    positions.push(to_f32(self.pos[v]));
                }
                index[v]
            });
            triangles.push(tri);
        }
        Mesh::new(positions, triangles)
    }

    /// The live triangles as a mesh (positions taken as they are, vertices
    /// numbered in order of first use) and the feature flag of each
    /// triangle side (side `k` runs from corner `k` to corner `k + 1`).
    pub(crate) fn to_mesh_with_features(&self) -> (Mesh, Vec<[bool; 3]>) {
        let mut index = vec![NONE; self.pos.len()];
        let mut positions = Vec::new();
        let mut triangles = Vec::new();
        let mut feats = Vec::new();
        for t in 0..self.tri_alive.len() {
            if !self.tri_alive[t] {
                continue;
            }
            let tri = [0, 1, 2].map(|k| {
                let v = self.vtx[t * 3 + k] as usize;
                if index[v] == NONE {
                    index[v] = positions.len() as u32;
                    positions.push(to_f32(self.pos[v]));
                }
                index[v]
            });
            triangles.push(tri);
            feats.push([0, 1, 2].map(|k| self.feat[t * 3 + k]));
        }
        (Mesh::new(positions, triangles), feats)
    }
}

/// Isotropic remesh of `mesh` (see the module documentation). Groups are
/// not carried over.
pub fn remesh(mesh: &Mesh, topo: &MeshTopology, opts: &RemeshOptions) -> Mesh {
    let sharp = opts
        .feature_angle
        .map(|a| sharp_edges(mesh, topo, a))
        .unwrap_or_else(|| vec![false; topo.edge_count()]);
    let corner_cos = opts.feature_angle.map_or(-1.0, f64::cos);
    remesh_with(mesh, topo, &sharp, corner_cos, None, opts).to_mesh()
}

/// [`remesh`] with the feature edges given (one flag per edge of `topo`;
/// `opts.feature_angle` is not used) and, optionally, vertices that never
/// move or merge (`locked`, one flag per vertex of `mesh`); the result as a
/// corner table, feature flags included.
pub(crate) fn remesh_with(
    mesh: &Mesh,
    topo: &MeshTopology,
    sharp: &[bool],
    corner_cos: f64,
    locked: Option<&[bool]>,
    opts: &RemeshOptions,
) -> Hm {
    let (min, max) = (opts.min_length.min(opts.target_length), opts.target_length);
    let sizes: Vec<f64> = match opts.adaptive {
        None => vec![max; mesh.vertex_count()],
        Some(eps) => {
            let c = curvature(mesh, topo, &CurvatureOptions { smoothing: 1 });
            (0..mesh.vertex_count())
                .map(|v| {
                    let k = (c.k_max[v].abs().max(c.k_min[v].abs())) as f64;
                    let l = if k > 1e-12 {
                        let s = 6.0 * eps / k - 3.0 * eps * eps;
                        if s > 0.0 { s.sqrt() } else { min }
                    } else {
                        max
                    };
                    l.clamp(min, max)
                })
                .collect()
        }
    };
    let reference = Reference::new(mesh, topo, sharp, &sizes);
    let mut hm = Hm::from_mesh(mesh, topo, sharp, corner_cos);
    if let Some(locked) = locked {
        for (v, &l) in locked.iter().enumerate() {
            if l && v < hm.vlock.len() {
                hm.vlock[v] = true;
            }
        }
    }
    hm.size = sizes;
    for _ in 0..opts.iterations {
        hm.split_long_edges();
        hm.collapse_short_edges();
        hm.equalize_valences();
        for _ in 0..opts.smoothing_steps {
            hm.tangential_smoothing();
        }
        if opts.project {
            hm.project(&reference, opts.adaptive.is_some(), min, max);
        }
    }
    hm.remove_caps();
    hm
}

impl Mesh {
    /// Isotropic remesh (see [`remesh`]).
    pub fn remesh(&self, topo: &MeshTopology, opts: &RemeshOptions) -> Mesh {
        remesh(self, topo, opts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curvature::to_vec3;
    use crate::tests::{grid, icosphere, tube, uv_sphere};

    fn edge_stats(m: &Mesh) -> (f64, f64, f64) {
        let t = m.topology();
        let lens: Vec<f64> = t
            .edges()
            .iter()
            .map(|&[a, b]| (m.point(a) - m.point(b)).length())
            .collect();
        let mean = lens.iter().sum::<f64>() / lens.len() as f64;
        let lo = lens.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = lens.iter().copied().fold(0.0, f64::max);
        (mean, lo, hi)
    }

    #[test]
    fn a_sphere_gets_even_edges_and_stays_on_the_surface() {
        let r = 10.0;
        // A UV sphere: long thin triangles near the poles.
        let m = uv_sphere(r, 48, 24);
        let topo = m.topology();
        let out = remesh(&m, &topo, &RemeshOptions::uniform(1.0));
        let t = out.topology();
        assert!(t.is_closed_manifold());
        let (mean, lo, hi) = edge_stats(&out);
        assert!((mean - 1.0).abs() < 0.15, "mean {mean}");
        assert!(lo > 0.3 && hi < 1.8, "{lo} .. {hi}");
        for p in &out.positions {
            let d = to_vec3(*p).length();
            assert!((d - r).abs() < 0.05, "{d}");
        }
        // Valences close to 6.
        let six = (0..t.vertex_count() as u32)
            .filter(|&v| (5..=7).contains(&t.valence(v)))
            .count();
        assert!(six as f64 > 0.9 * t.vertex_count() as f64);
        let v0 = 4.0 / 3.0 * std::f64::consts::PI * r * r * r;
        assert!((out.props().volume - v0).abs() / v0 < 0.02);
    }

    #[test]
    fn a_box_keeps_its_sharp_edges_and_corners() {
        // A coarse box: 12 triangles, edges 4 x 2 x 1.
        let mut m = crate::Mesh::from_soup(&crate::tests::cube_soup());
        for p in &mut m.positions {
            p[0] *= 4.0;
            p[1] *= 2.0;
        }
        let topo = m.topology();
        let out = remesh(&m, &topo, &RemeshOptions::uniform(0.25));
        let p = out.props();
        assert!(p.closed());
        assert!((p.volume - 8.0).abs() < 1e-3, "{}", p.volume);
        assert!((p.area - 28.0).abs() < 1e-3, "{}", p.area);
        // Every vertex is still on the box.
        for q in &out.positions {
            let on = (0..3).any(|k| {
                let ext = [4.0, 2.0, 1.0][k];
                q[k].abs() < 1e-5 || (q[k] - ext).abs() < 1e-5
            });
            assert!(on, "{q:?}");
        }
        for corner in [[0.0, 0.0, 0.0], [4.0, 2.0, 1.0]] {
            assert!(out.positions.contains(&corner));
        }
        let (mean, _, _) = edge_stats(&out);
        assert!((mean - 0.25).abs() < 0.06, "{mean}");
    }

    #[test]
    fn open_boundaries_stay_put() {
        let m = tube(3.0, 6.0, 24, 6);
        let topo = m.topology();
        let out = remesh(&m, &topo, &RemeshOptions::uniform(0.4));
        let t = out.topology();
        assert_eq!(t.boundary_loop_count(), 2);
        assert_eq!(t.nonmanifold_vertices().len(), 0);
        for l in t.boundary_loops() {
            for &v in l {
                let p = out.positions[v as usize];
                assert!(p[2].abs() < 1e-5 || (p[2] - 6.0).abs() < 1e-5, "{p:?}");
            }
        }
        // A flat grid stays flat and keeps its outline and area.
        let g = grid(4, 4, 1.0);
        let out = remesh(&g, &g.topology(), &RemeshOptions::uniform(0.3));
        assert!(out.positions.iter().all(|p| p[2] == 0.0));
        assert!((out.props().area - 16.0).abs() < 1e-4);
        assert!(out.triangle_count() > 300);
    }

    #[test]
    fn adaptive_lengths_follow_curvature() {
        // A small sphere and a large one: edges shrink with the radius.
        let mut m = icosphere(2.0, 3);
        let big = icosphere(10.0, 4).transformed(&cad_math::Transform(
            cad_math::DAffine3::from_translation(cad_math::DVec3::new(30.0, 0.0, 0.0)),
        ));
        m.append(&big, "big");
        let topo = m.topology();
        let out = remesh(&m, &topo, &RemeshOptions::adaptive(0.1, 3.0, 0.01));
        let t = out.topology();
        assert_eq!(t.component_count(), 2);
        let mut small = (0.0, 0);
        let mut large = (0.0, 0);
        for &[a, b] in t.edges() {
            let l = (out.point(a) - out.point(b)).length();
            if out.point(a).x < 15.0 {
                small = (small.0 + l, small.1 + 1);
            } else {
                large = (large.0 + l, large.1 + 1);
            }
        }
        let (ls, ll) = (small.0 / small.1 as f64, large.0 / large.1 as f64);
        // Expected sqrt(6 eps r): 0.35 and 0.77.
        assert!(ls < 0.6 * ll, "{ls} vs {ll}");
        assert!(
            (ls - 0.35).abs() < 0.12 && (ll - 0.77).abs() < 0.25,
            "{ls} {ll}"
        );
    }

    #[test]
    fn remeshing_is_repeatable() {
        let m = icosphere(5.0, 3);
        let topo = m.topology();
        let opts = RemeshOptions::uniform(0.6);
        let a = remesh(&m, &topo, &opts);
        let b = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap()
            .install(|| remesh(&m, &topo, &opts));
        assert_eq!(a, b);
    }
}
