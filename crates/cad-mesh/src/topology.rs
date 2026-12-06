//! Connectivity of a triangle mesh.
//!
//! [`MeshTopology`] is built once from a [`Mesh`] in near-linear time and
//! answers the questions every mesh algorithm asks: which triangles meet at a
//! vertex, which triangle lies across an edge, which edges are open (holes)
//! or shared by more than two triangles, how the open edges chain into
//! boundary loops, which triangles form one connected piece, and the
//! neighbours of a vertex in order around it.
//!
//! Everything is stored in flat `u32` arrays (compressed rows where a list
//! per item is needed). Half-edges are triangle corners: half-edge
//! `h = 3 t + k` runs from corner `k` of triangle `t` to corner `k + 1`. The
//! output does not depend on the number of threads.

use crate::Mesh;
use rayon::prelude::*;

/// "No such element" in the `u32` index arrays.
pub const NONE: u32 = u32::MAX;

/// Vertex is on an open edge.
const V_BOUNDARY: u8 = 1;
/// Vertex is pinched (its triangles form several fans) or on an edge with
/// more than two triangles.
const V_NONMANIFOLD: u8 = 2;

/// The next corner of the same triangle.
#[inline]
pub fn next(h: u32) -> u32 {
    if h % 3 == 2 { h - 2 } else { h + 1 }
}

/// The previous corner of the same triangle.
#[inline]
pub fn prev(h: u32) -> u32 {
    if h.is_multiple_of(3) { h + 2 } else { h - 1 }
}

/// The neighbours of a vertex in order around it (see
/// [`MeshTopology::one_ring`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OneRing {
    /// Neighbouring vertices in order. For a vertex inside the surface each
    /// neighbour appears once; for a vertex on a boundary the list runs from
    /// one boundary neighbour to the other (one more vertex than triangles).
    pub vertices: Vec<u32>,
    /// The triangles between consecutive neighbours.
    pub triangles: Vec<u32>,
    /// The fan closes around the vertex (an interior vertex).
    pub closed: bool,
}

/// Connectivity of a [`Mesh`]; rebuild it after the mesh changes.
#[derive(Clone, Debug, Default)]
pub struct MeshTopology {
    triangles: Vec<[u32; 3]>,
    /// Vertex -> corners (compressed rows, corners in triangle order).
    vc_offsets: Vec<u32>,
    vc_corners: Vec<u32>,
    /// Half-edge -> edge (NONE for a half-edge whose ends are the same
    /// vertex).
    he_edge: Vec<u32>,
    /// Half-edge -> the other half-edge of a two-triangle edge.
    he_twin: Vec<u32>,
    /// Edge -> its two vertices, smaller index first.
    edges: Vec<[u32; 2]>,
    /// Edge -> half-edges (compressed rows).
    edge_offsets: Vec<u32>,
    edge_hes: Vec<u32>,
    /// Vertex -> neighbouring vertices and the edges to them (compressed
    /// rows, neighbours ascending).
    vv_offsets: Vec<u32>,
    vv_vertices: Vec<u32>,
    vv_edges: Vec<u32>,
    vertex_flags: Vec<u8>,
    /// Boundary loops (compressed rows of vertices).
    loop_offsets: Vec<u32>,
    loop_vertices: Vec<u32>,
    component_of: Vec<u32>,
    component_count: u32,
    inconsistent_edges: usize,
}

/// Splits `data` into the row ranges of consecutive blocks of `block`
/// rows: `(first row, rows' data)`.
pub(crate) fn split_rows_mut<'a, T>(
    offsets: &[u32],
    data: &'a mut [T],
    block: usize,
) -> Vec<(usize, &'a mut [T])> {
    let rows = offsets.len() - 1;
    let mut out = Vec::with_capacity(rows / block + 1);
    let mut rest = data;
    let mut r0 = 0;
    while r0 < rows {
        let r1 = (r0 + block).min(rows);
        let len = (offsets[r1] - offsets[r0]) as usize;
        let (head, tail) = rest.split_at_mut(len);
        out.push((r0, head));
        rest = tail;
        r0 = r1;
    }
    out
}

/// Rows per parallel block.
const BLOCK: usize = 4096;

impl MeshTopology {
    /// Builds the connectivity of `mesh`. Indices must be valid
    /// ([`Mesh::check`]).
    pub fn new(mesh: &Mesh) -> Self {
        let nv = mesh.positions.len();
        let tris = mesh.triangles.clone();
        let nh = tris.len() * 3;
        assert!(nh < NONE as usize, "too many triangles");
        let corner_vertex = |h: usize| tris[h / 3][h % 3];

        // Vertex -> corners.
        let mut vc_offsets = vec![0u32; nv + 1];
        for t in &tris {
            for &i in t {
                vc_offsets[i as usize + 1] += 1;
            }
        }
        for v in 0..nv {
            vc_offsets[v + 1] += vc_offsets[v];
        }
        let mut vc_corners = vec![0u32; nh];
        {
            let mut fill = vc_offsets.clone();
            for h in 0..nh {
                let v = corner_vertex(h) as usize;
                vc_corners[fill[v] as usize] = h as u32;
                fill[v] += 1;
            }
        }

        // Half-edges bucketed by their smaller vertex, sorted by the larger
        // one inside each bucket: runs of equal (lo, hi) are the edges.
        let mut lo_offsets = vec![0u32; nv + 1];
        for h in 0..nh {
            let (a, b) = (corner_vertex(h), corner_vertex(next(h as u32) as usize));
            if a != b {
                lo_offsets[a.min(b) as usize + 1] += 1;
            }
        }
        for v in 0..nv {
            lo_offsets[v + 1] += lo_offsets[v];
        }
        let mut bucket = vec![(0u32, 0u32); lo_offsets[nv] as usize];
        {
            let mut fill = lo_offsets.clone();
            for h in 0..nh {
                let (a, b) = (corner_vertex(h), corner_vertex(next(h as u32) as usize));
                if a != b {
                    let lo = a.min(b) as usize;
                    bucket[fill[lo] as usize] = (a.max(b), h as u32);
                    fill[lo] += 1;
                }
            }
        }
        split_rows_mut(&lo_offsets, &mut bucket, BLOCK)
            .into_par_iter()
            .for_each(|(v0, rows)| {
                let mut s = 0;
                for v in v0..(v0 + BLOCK).min(nv) {
                    let len = (lo_offsets[v + 1] - lo_offsets[v]) as usize;
                    rows[s..s + len].sort_unstable();
                    s += len;
                }
            });
        let mut edges = Vec::with_capacity(nh / 2 + 1);
        let mut edge_offsets = Vec::with_capacity(nh / 2 + 2);
        let mut edge_hes = Vec::with_capacity(bucket.len());
        let mut he_edge = vec![NONE; nh];
        let mut he_twin = vec![NONE; nh];
        let mut inconsistent_edges = 0;
        edge_offsets.push(0u32);
        for lo in 0..nv {
            let row = &bucket[lo_offsets[lo] as usize..lo_offsets[lo + 1] as usize];
            let mut i = 0;
            while i < row.len() {
                let mut j = i + 1;
                while j < row.len() && row[j].0 == row[i].0 {
                    j += 1;
                }
                let e = edges.len() as u32;
                edges.push([lo as u32, row[i].0]);
                for &(_, h) in &row[i..j] {
                    he_edge[h as usize] = e;
                    edge_hes.push(h);
                }
                if j - i == 2 {
                    let (h0, h1) = (row[i].1, row[i + 1].1);
                    he_twin[h0 as usize] = h1;
                    he_twin[h1 as usize] = h0;
                    if corner_vertex(h0 as usize) == corner_vertex(h1 as usize) {
                        inconsistent_edges += 1;
                    }
                }
                edge_offsets.push(edge_hes.len() as u32);
                i = j;
            }
        }
        drop(bucket);

        // Vertex -> neighbours (ascending, since edges are sorted).
        let mut vv_offsets = vec![0u32; nv + 1];
        for &[a, b] in &edges {
            vv_offsets[a as usize + 1] += 1;
            vv_offsets[b as usize + 1] += 1;
        }
        for v in 0..nv {
            vv_offsets[v + 1] += vv_offsets[v];
        }
        let mut vv_vertices = vec![0u32; vv_offsets[nv] as usize];
        let mut vv_edges = vec![0u32; vv_offsets[nv] as usize];
        {
            let mut fill = vv_offsets.clone();
            for (e, &[a, b]) in edges.iter().enumerate() {
                for (x, y) in [(a, b), (b, a)] {
                    let s = fill[x as usize] as usize;
                    vv_vertices[s] = y;
                    vv_edges[s] = e as u32;
                    fill[x as usize] += 1;
                }
            }
        }

        let mut topo = MeshTopology {
            triangles: tris,
            vc_offsets,
            vc_corners,
            he_edge,
            he_twin,
            edges,
            edge_offsets,
            edge_hes,
            vv_offsets,
            vv_vertices,
            vv_edges,
            vertex_flags: Vec::new(),
            loop_offsets: vec![0],
            loop_vertices: Vec::new(),
            component_of: Vec::new(),
            component_count: 0,
            inconsistent_edges,
        };
        topo.vertex_flags = (0..nv as u32)
            .into_par_iter()
            .map(|v| topo.classify_vertex(v))
            .collect();
        topo.build_loops();
        topo.build_components();
        topo
    }

    /// Boundary / non-manifold flags of a vertex.
    fn classify_vertex(&self, v: u32) -> u8 {
        let mut flags = 0;
        for &e in self.vertex_edges(v) {
            match self.edge_valence(e) {
                1 => flags |= V_BOUNDARY,
                2 => {}
                _ => flags |= V_NONMANIFOLD,
            }
        }
        let corners = self.vertex_corners(v);
        if flags & V_NONMANIFOLD == 0 && !corners.is_empty() {
            // One fan must reach every triangle at the vertex.
            let (mut ring, mut tris) = (Vec::new(), Vec::new());
            self.walk_fan(v, corners[0], &mut ring, &mut tris);
            // Triangles with the vertex twice are counted once per corner.
            let distinct = corners
                .iter()
                .enumerate()
                .filter(|&(i, &c)| i == 0 || corners[i - 1] / 3 != c / 3)
                .count();
            if tris.len() < distinct {
                flags |= V_NONMANIFOLD;
            }
        }
        flags
    }

    /// Chains the open edges into loops.
    fn build_loops(&mut self) {
        let ne = self.edges.len();
        let mut used = vec![false; ne];
        let mut ring = Vec::new();
        let mut tris = Vec::new();
        for e0 in 0..ne {
            if used[e0] || self.edge_valence(e0 as u32) != 1 {
                continue;
            }
            used[e0] = true;
            let h0 = self.edge_hes[self.edge_offsets[e0] as usize];
            let start = self.corner_vertex(h0);
            let mut prev_v = start;
            let mut cur = self.corner_vertex(next(h0));
            let mut cur_h = h0;
            let mut verts = vec![start];
            // Follow the boundary until it returns to the start.
            loop {
                if cur == start {
                    break;
                }
                verts.push(cur);
                // Preferred: walk the fan at `cur` from the triangle of the
                // edge we arrived along to the next open edge.
                let mut next_e = NONE;
                let corner = self.corner_of(cur_h / 3, cur);
                if corner != NONE {
                    self.walk_fan(cur, corner, &mut ring, &mut tris);
                    if ring.len() > tris.len() {
                        // An open fan: its two ends are open edges.
                        let (first, last) = (ring[0], ring[ring.len() - 1]);
                        for cand in [first, last] {
                            if cand == prev_v && first != last {
                                continue;
                            }
                            let e = self.edge_between(cur, cand);
                            if e != NONE && !used[e as usize] && self.edge_valence(e) == 1 {
                                next_e = e;
                                break;
                            }
                        }
                    }
                }
                if next_e == NONE {
                    // Fall back to any unused open edge at `cur`.
                    for &e in self.vertex_edges(cur) {
                        if !used[e as usize] && self.edge_valence(e) == 1 {
                            next_e = e;
                            break;
                        }
                    }
                }
                if next_e == NONE {
                    break;
                }
                used[next_e as usize] = true;
                let [a, b] = self.edges[next_e as usize];
                prev_v = cur;
                cur = if a == cur { b } else { a };
                cur_h = self.edge_hes[self.edge_offsets[next_e as usize] as usize];
            }
            self.loop_vertices.extend_from_slice(&verts);
            self.loop_offsets.push(self.loop_vertices.len() as u32);
        }
    }

    /// Labels the connected pieces (triangles sharing an edge), numbered in
    /// order of their first triangle.
    fn build_components(&mut self) {
        let nt = self.triangles.len();
        let mut parent: Vec<u32> = (0..nt as u32).collect();
        fn find(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let p = parent[x as usize];
                parent[x as usize] = parent[p as usize];
                x = p;
            }
            x
        }
        for e in 0..self.edges.len() {
            let hes = self.edge_half_edges(e as u32);
            for w in hes.windows(2) {
                let (a, b) = (find(&mut parent, w[0] / 3), find(&mut parent, w[1] / 3));
                if a != b {
                    let (lo, hi) = (a.min(b), a.max(b));
                    parent[hi as usize] = lo;
                }
            }
        }
        let mut label = vec![NONE; nt];
        let mut component_of = vec![0u32; nt];
        let mut count = 0;
        for t in 0..nt {
            let r = find(&mut parent, t as u32) as usize;
            if label[r] == NONE {
                label[r] = count;
                count += 1;
            }
            component_of[t] = label[r];
        }
        self.component_of = component_of;
        self.component_count = count;
    }

    /// Walks the fan of triangles around `v` that contains `corner`,
    /// crossing two-triangle edges. `ring` receives the neighbours in order
    /// and `tris` the triangles. An open fan starts at one of its open
    /// edges; a closed one at `corner`, entering through its outgoing side
    /// (so a consistently oriented fan runs counter-clockwise).
    fn walk_fan(&self, v: u32, corner: u32, ring: &mut Vec<u32>, tris: &mut Vec<u32>) {
        ring.clear();
        tris.clear();
        let limit = self.vertex_corners(v).len() + 1;
        // The other side at v of the triangle of corner `c`.
        let exit_of = |c: u32, came: u32| {
            if self.same_edge(c, came) { prev(c) } else { c }
        };
        // Backwards (out through the outgoing side) to an open edge, if any.
        let (mut c, mut came) = (corner, prev(corner));
        let mut steps = 0;
        let (start, entry) = loop {
            let exit = exit_of(c, came);
            let tw = self.he_twin[exit as usize];
            if tw == NONE {
                break (c, exit);
            }
            let cv = self.corner_of(tw / 3, v);
            steps += 1;
            if cv == NONE || tw / 3 == corner / 3 || steps > limit {
                break (corner, corner);
            }
            c = cv;
            came = tw;
        };
        // Forwards.
        let (mut c, mut came) = (start, entry);
        ring.push(self.other_end(came, v));
        loop {
            tris.push(c / 3);
            let exit = exit_of(c, came);
            let far = self.other_end(exit, v);
            let tw = self.he_twin[exit as usize];
            if tw == NONE {
                ring.push(far);
                break;
            }
            if tw / 3 == start / 3 || tris.len() > limit {
                break;
            }
            let cv = self.corner_of(tw / 3, v);
            if cv == NONE {
                ring.push(far);
                break;
            }
            ring.push(far);
            c = cv;
            came = tw;
        }
    }

    /// The corner of triangle `t` at vertex `v` (NONE if `v` is not in it).
    fn corner_of(&self, t: u32, v: u32) -> u32 {
        let tri = self.triangles[t as usize];
        (0..3)
            .find(|&k| tri[k] == v)
            .map_or(NONE, |k| t * 3 + k as u32)
    }

    /// Do half-edges `a` and `b` lie on the same edge?
    fn same_edge(&self, a: u32, b: u32) -> bool {
        let e = self.he_edge[a as usize];
        e != NONE && e == self.he_edge[b as usize]
    }

    /// The end of half-edge `h` that is not `v`.
    fn other_end(&self, h: u32, v: u32) -> u32 {
        let (a, b) = (self.corner_vertex(h), self.corner_vertex(next(h)));
        if a == v { b } else { a }
    }

    /// Number of vertices.
    pub fn vertex_count(&self) -> usize {
        self.vc_offsets.len() - 1
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// The triangles the topology was built from.
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// The vertex at corner (half-edge origin) `h`.
    #[inline]
    pub fn corner_vertex(&self, h: u32) -> u32 {
        self.triangles[(h / 3) as usize][(h % 3) as usize]
    }

    /// The corners at vertex `v` (`corner / 3` is the triangle, `corner % 3`
    /// the position in it), in triangle order.
    #[inline]
    pub fn vertex_corners(&self, v: u32) -> &[u32] {
        &self.vc_corners
            [self.vc_offsets[v as usize] as usize..self.vc_offsets[v as usize + 1] as usize]
    }

    /// The triangles at vertex `v`, in triangle order.
    pub fn vertex_triangles(&self, v: u32) -> impl Iterator<Item = u32> + '_ {
        self.vertex_corners(v).iter().map(|c| c / 3)
    }

    /// The neighbouring vertices of `v`, ascending.
    #[inline]
    pub fn vertex_neighbors(&self, v: u32) -> &[u32] {
        &self.vv_vertices
            [self.vv_offsets[v as usize] as usize..self.vv_offsets[v as usize + 1] as usize]
    }

    /// The edges at `v`, in the order of [`Self::vertex_neighbors`].
    #[inline]
    pub fn vertex_edges(&self, v: u32) -> &[u32] {
        &self.vv_edges
            [self.vv_offsets[v as usize] as usize..self.vv_offsets[v as usize + 1] as usize]
    }

    /// Number of neighbouring vertices.
    pub fn valence(&self, v: u32) -> usize {
        (self.vv_offsets[v as usize + 1] - self.vv_offsets[v as usize]) as usize
    }

    /// The edge between `a` and `b`, or [`NONE`].
    pub fn edge_between(&self, a: u32, b: u32) -> u32 {
        let n = self.vertex_neighbors(a);
        match n.binary_search(&b) {
            Ok(i) => self.vertex_edges(a)[i],
            Err(_) => NONE,
        }
    }

    /// Number of edges.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// All edges as vertex pairs (smaller index first), sorted.
    pub fn edges(&self) -> &[[u32; 2]] {
        &self.edges
    }

    /// The two vertices of edge `e`, smaller index first.
    #[inline]
    pub fn edge(&self, e: u32) -> [u32; 2] {
        self.edges[e as usize]
    }

    /// The half-edges on edge `e` (one per triangle side using it).
    #[inline]
    pub fn edge_half_edges(&self, e: u32) -> &[u32] {
        &self.edge_hes
            [self.edge_offsets[e as usize] as usize..self.edge_offsets[e as usize + 1] as usize]
    }

    /// The triangles using edge `e`.
    pub fn edge_triangles(&self, e: u32) -> impl Iterator<Item = u32> + '_ {
        self.edge_half_edges(e).iter().map(|h| h / 3)
    }

    /// How many triangle sides use edge `e` (1: open, 2: manifold, more:
    /// non-manifold).
    #[inline]
    pub fn edge_valence(&self, e: u32) -> u32 {
        self.edge_offsets[e as usize + 1] - self.edge_offsets[e as usize]
    }

    /// Is edge `e` open (used by one triangle)?
    pub fn is_boundary_edge(&self, e: u32) -> bool {
        self.edge_valence(e) == 1
    }

    /// The edge of half-edge `h` ([`NONE`] when its ends coincide).
    #[inline]
    pub fn half_edge_edge(&self, h: u32) -> u32 {
        self.he_edge[h as usize]
    }

    /// The other half-edge of a two-triangle edge, or [`NONE`] on an open
    /// or non-manifold edge. It runs the opposite way unless the two
    /// triangles disagree about orientation.
    #[inline]
    pub fn twin(&self, h: u32) -> u32 {
        self.he_twin[h as usize]
    }

    /// The triangle across side `k` (from corner `k` to corner `k + 1`) of
    /// triangle `t`; `None` on open and non-manifold edges.
    #[inline]
    pub fn neighbor(&self, t: u32, k: usize) -> Option<u32> {
        let tw = self.he_twin[(t * 3) as usize + k];
        (tw != NONE).then_some(tw / 3)
    }

    /// The three neighbours of triangle `t` ([`NONE`] where there is none).
    pub fn triangle_neighbors(&self, t: u32) -> [u32; 3] {
        std::array::from_fn(|k| {
            let tw = self.he_twin[(t * 3) as usize + k];
            if tw == NONE { NONE } else { tw / 3 }
        })
    }

    /// Is `v` on an open edge?
    pub fn is_boundary_vertex(&self, v: u32) -> bool {
        self.vertex_flags[v as usize] & V_BOUNDARY != 0
    }

    /// Is `v` non-manifold: on an edge with more than two triangles, or a
    /// pinch where several fans of triangles meet?
    pub fn is_nonmanifold_vertex(&self, v: u32) -> bool {
        self.vertex_flags[v as usize] & V_NONMANIFOLD != 0
    }

    /// The non-manifold vertices, ascending.
    pub fn nonmanifold_vertices(&self) -> Vec<u32> {
        (0..self.vertex_count() as u32)
            .filter(|&v| self.is_nonmanifold_vertex(v))
            .collect()
    }

    /// Number of edges with more than two triangles.
    pub fn nonmanifold_edge_count(&self) -> usize {
        (0..self.edges.len() as u32)
            .filter(|&e| self.edge_valence(e) > 2)
            .count()
    }

    /// Number of open edges.
    pub fn boundary_edge_count(&self) -> usize {
        (0..self.edges.len() as u32)
            .filter(|&e| self.edge_valence(e) == 1)
            .count()
    }

    /// Number of two-triangle edges whose triangles disagree about which
    /// side is out.
    pub fn inconsistent_edge_count(&self) -> usize {
        self.inconsistent_edges
    }

    /// Every edge has two triangles, consistently oriented, and no vertex is
    /// pinched.
    pub fn is_closed_manifold(&self) -> bool {
        self.inconsistent_edges == 0
            && self.vertex_flags.iter().all(|&f| f == 0)
            && self.loop_vertices.is_empty()
    }

    /// Number of boundary loops.
    pub fn boundary_loop_count(&self) -> usize {
        self.loop_offsets.len() - 1
    }

    /// Boundary loop `i`: its vertices in order. A loop of a consistently
    /// oriented mesh runs the way its triangles' open sides do (the surface
    /// on the left seen from outside); the edge from the last vertex back to
    /// the first closes it.
    pub fn boundary_loop(&self, i: usize) -> &[u32] {
        &self.loop_vertices[self.loop_offsets[i] as usize..self.loop_offsets[i + 1] as usize]
    }

    /// All boundary loops.
    pub fn boundary_loops(&self) -> impl Iterator<Item = &[u32]> + '_ {
        (0..self.boundary_loop_count()).map(|i| self.boundary_loop(i))
    }

    /// Number of connected pieces (triangles joined through edges).
    pub fn component_count(&self) -> usize {
        self.component_count as usize
    }

    /// The piece of each triangle, numbered in order of the pieces' first
    /// triangles.
    pub fn components(&self) -> &[u32] {
        &self.component_of
    }

    /// The neighbours of `v` in order around it, with the triangles between
    /// them. On a consistently oriented mesh the order is counter-clockwise
    /// seen from outside; a boundary vertex's list starts at the open edge
    /// that leaves `v` in triangle order. For a non-manifold vertex this is
    /// the fan of its first triangle only (`closed` is then false unless that
    /// fan closes).
    pub fn one_ring(&self, v: u32) -> OneRing {
        let mut r = OneRing::default();
        r.closed = self.one_ring_into(v, &mut r.vertices, &mut r.triangles);
        r
    }

    /// [`Self::one_ring`] into reusable buffers; returns whether the fan
    /// closes.
    pub fn one_ring_into(&self, v: u32, vertices: &mut Vec<u32>, triangles: &mut Vec<u32>) -> bool {
        vertices.clear();
        triangles.clear();
        let Some(&first) = self.vertex_corners(v).first() else {
            return false;
        };
        self.walk_fan(v, first, vertices, triangles);
        vertices.len() == triangles.len()
    }
}

impl Mesh {
    /// The connectivity of the mesh (see [`MeshTopology`]).
    pub fn topology(&self) -> MeshTopology {
        MeshTopology::new(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{cube_soup, grid, uv_sphere};

    #[test]
    fn a_closed_cube_has_no_boundary_and_twelve_triangles_around() {
        let m = Mesh::from_soup(&cube_soup());
        let t = m.topology();
        assert_eq!(t.edge_count(), 18);
        assert_eq!(t.boundary_loop_count(), 0);
        assert_eq!(t.component_count(), 1);
        assert!(t.is_closed_manifold());
        for tri in 0..12 {
            for k in 0..3 {
                let n = t.neighbor(tri, k).unwrap();
                // The neighbour shares the edge.
                let [a, b] = [
                    m.triangles[tri as usize][k],
                    m.triangles[tri as usize][(k + 1) % 3],
                ];
                assert!(m.triangles[n as usize].contains(&a));
                assert!(m.triangles[n as usize].contains(&b));
            }
        }
        // Every vertex of a cube has a closed fan; its ring is ordered: each
        // consecutive pair forms a triangle with the vertex.
        for v in 0..8 {
            let r = t.one_ring(v);
            assert!(r.closed);
            assert_eq!(r.vertices.len(), r.triangles.len());
            for (i, &tri) in r.triangles.iter().enumerate() {
                let a = r.vertices[i];
                let b = r.vertices[(i + 1) % r.vertices.len()];
                let tr = m.triangles[tri as usize];
                assert!(tr.contains(&v) && tr.contains(&a) && tr.contains(&b));
                // Counter-clockwise: v -> a -> b is the triangle's order.
                let k = tr.iter().position(|&x| x == v).unwrap();
                assert_eq!((tr[(k + 1) % 3], tr[(k + 2) % 3]), (a, b));
            }
        }
    }

    #[test]
    fn a_grid_has_one_boundary_loop_in_order() {
        let m = grid(4, 3, 1.0);
        let t = m.topology();
        assert_eq!(t.boundary_loop_count(), 1);
        let l = t.boundary_loop(0);
        assert_eq!(l.len(), 2 * (4 + 3));
        // Consecutive loop vertices share an open edge.
        for i in 0..l.len() {
            let e = t.edge_between(l[i], l[(i + 1) % l.len()]);
            assert!(e != NONE && t.is_boundary_edge(e));
        }
        // It runs the way the triangles' open sides do.
        let e = t.edge_between(l[0], l[1]);
        let h = t.edge_half_edges(e)[0];
        assert_eq!((t.corner_vertex(h), t.corner_vertex(next(h))), (l[0], l[1]));
        // A corner vertex: an open fan from one boundary neighbour to the
        // other.
        let r = t.one_ring(0);
        assert!(!r.closed);
        assert_eq!(r.vertices.len(), r.triangles.len() + 1);
        assert!(t.is_boundary_vertex(0));
        // An inner vertex has six neighbours.
        let inner = 5 + 1;
        let r = t.one_ring(inner);
        assert!(r.closed && r.vertices.len() == 6);
        assert!(!t.is_boundary_vertex(inner));
    }

    #[test]
    fn pieces_pinches_and_fins_are_found() {
        // Two cubes: two components.
        let mut m = Mesh::from_soup(&cube_soup());
        let other = m.transformed(&cad_math::Transform(cad_math::DAffine3::from_translation(
            cad_math::DVec3::new(3.0, 0.0, 0.0),
        )));
        m.append(&other, "b");
        let t = m.topology();
        assert_eq!(t.component_count(), 2);
        assert_eq!(t.components()[0], 0);
        assert_eq!(t.components()[12], 1);

        // Two triangles meeting only at a vertex: a pinch.
        let bow = Mesh::new(
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, -1.0, 0.0],
            ],
            vec![[0, 1, 2], [0, 3, 4]],
        );
        let t = bow.topology();
        assert_eq!(t.nonmanifold_vertices(), vec![0]);
        assert_eq!(t.component_count(), 2);
        assert_eq!(t.boundary_loop_count(), 2);

        // Three triangles on one edge: a fin.
        let fin = Mesh::new(
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.5, 1.0, 0.0],
                [0.5, -1.0, 0.0],
                [0.5, 0.0, 1.0],
            ],
            vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
        );
        let t = fin.topology();
        assert_eq!(t.nonmanifold_edge_count(), 1);
        let e = t.edge_between(0, 1);
        assert_eq!(t.edge_valence(e), 3);
        assert_eq!(t.neighbor(0, 0), None);
        assert!(t.is_nonmanifold_vertex(0) && t.is_nonmanifold_vertex(1));
        assert!(!t.is_nonmanifold_vertex(2));
    }

    #[test]
    fn a_sphere_is_closed_and_euler_characteristic_two() {
        let m = uv_sphere(5.0, 24, 12);
        let t = m.topology();
        assert!(t.is_closed_manifold());
        let chi = t.vertex_count() as i64 - t.edge_count() as i64 + t.triangle_count() as i64;
        assert_eq!(chi, 2);
        // Ring sizes add up: each triangle counted at three vertices.
        let total: usize = (0..t.vertex_count() as u32)
            .map(|v| t.one_ring(v).triangles.len())
            .sum();
        assert_eq!(total, 3 * t.triangle_count());
    }

    #[test]
    fn flipped_triangles_are_counted_but_still_neighbours() {
        let mut m = Mesh::from_soup(&cube_soup());
        m.triangles[0].swap(1, 2);
        let t = m.topology();
        assert_eq!(t.inconsistent_edge_count(), 3);
        assert!(!t.is_closed_manifold());
        assert!(t.neighbor(0, 0).is_some());
        // Rings still go all the way round.
        for v in 0..8 {
            let r = t.one_ring(v);
            assert!(r.closed, "vertex {v}: {r:?}");
        }
    }
}
