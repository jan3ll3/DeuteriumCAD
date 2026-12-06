//! Topological entities and the [`Body`] container.

use crate::arena::{Arena, Id};
use crate::name::TopoName;
use cad_geom::pcurve::fit_pcurve_in;
use cad_geom::{Curve2, Curve3, SeedGrid, Surface, TessTol};
use cad_math::{Aabb3, Interval, Point3, Tolerance, Transform, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// Handle to a vertex.
pub type VertexId = Id<Vertex>;
/// Handle to an edge.
pub type EdgeId = Id<Edge>;
/// Handle to a coedge.
pub type CoedgeId = Id<Coedge>;
/// Handle to a loop.
pub type LoopId = Id<Loop>;
/// Handle to a face.
pub type FaceId = Id<Face>;
/// Handle to a shell.
pub type ShellId = Id<Shell>;

/// A point of the model where edges meet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vertex {
    /// Position.
    pub point: Point3,
    /// Edges incident to the vertex.
    pub edges: SmallVec<[EdgeId; 4]>,
    /// Persistent name.
    pub name: TopoName,
    /// Positional tolerance of this vertex (tolerant topology): curve ends
    /// may deviate from `point` by up to this distance.
    #[serde(default = "default_tol")]
    pub tolerance: f64,
}

fn default_tol() -> f64 {
    cad_math::LINEAR_TOL
}

/// A bounded piece of a curve between two vertices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    /// Underlying curve.
    pub curve: Curve3,
    /// Parameter range on the curve (`t0 < t1`, or equal for degenerate edges).
    pub interval: Interval,
    /// Vertex at `interval.t0`.
    pub start: VertexId,
    /// Vertex at `interval.t1`.
    pub end: VertexId,
    /// Coedges using this edge (two for a manifold edge).
    pub coedges: SmallVec<[CoedgeId; 2]>,
    /// A degenerate edge collapses to a single point (cone apex, sphere
    /// pole) while its pcurve spans a parameter range.
    pub degenerate: bool,
    /// Persistent name.
    pub name: TopoName,
    /// Geometric tolerance of this edge: pcurves may deviate from the
    /// curve by up to this distance (tolerant topology).
    #[serde(default = "default_tol")]
    pub tolerance: f64,
}

/// The use of an edge by a loop, with its pcurve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Coedge {
    /// The edge.
    pub edge: EdgeId,
    /// `true` when the loop traverses the edge from `start` to `end`.
    pub forward: bool,
    /// Image of the edge in the face's parameter space, parameterised by
    /// the edge's curve parameter (independent of `forward`).
    pub pcurve: Curve2,
    /// Owning loop.
    pub owner: LoopId,
}

/// A closed ring of coedges bounding a face.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Loop {
    /// Coedges in traversal order.
    pub coedges: Vec<CoedgeId>,
    /// Owning face.
    pub face: FaceId,
    /// Is this the outer boundary (as opposed to a hole)?
    pub outer: bool,
}

/// A bounded region of a surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Face {
    /// Underlying surface.
    pub surface: Surface,
    /// `true` when the face normal equals the surface normal.
    pub same_sense: bool,
    /// Loops; the outer loop comes first.
    pub loops: Vec<LoopId>,
    /// Persistent name.
    pub name: TopoName,
    /// Owning shell.
    pub shell: Option<ShellId>,
}

/// A connected set of faces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shell {
    /// Faces of the shell.
    pub faces: Vec<FaceId>,
    /// Does the shell enclose a volume?
    pub closed: bool,
}

/// A solid or sheet body.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    /// Vertices.
    pub vertices: Arena<Vertex>,
    /// Edges.
    pub edges: Arena<Edge>,
    /// Coedges.
    pub coedges: Arena<Coedge>,
    /// Loops.
    pub loops: Arena<Loop>,
    /// Faces.
    pub faces: Arena<Face>,
    /// Shells.
    pub shells: Arena<Shell>,
    /// Modelling tolerance the body was built with.
    pub tol: Tolerance,
    /// A mesh body (an imported STL, OBJ or 3MF): the triangles, and no
    /// faces. Mesh bodies take part in naming, visibility, transforms and
    /// patterns like any body; modelling operations that need B-rep
    /// faces refuse them (see [`Body::is_mesh`]).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "mesh_serde")]
    pub mesh: Option<std::sync::Arc<cad_mesh::Mesh>>,
    /// Face groups of a mesh body (set by a Face Groups feature; computed,
    /// never stored).
    #[serde(skip)]
    pub mesh_groups: Option<std::sync::Arc<cad_mesh::FaceGroups>>,
    /// Faces merged into others (`cad_model::merge_faces`): `(the name a
    /// face had, the name of the face it is part of now)`, in the order
    /// the merges happened, carried over by booleans; a reference saved
    /// under the old name resolves through it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dissolved: Vec<(TopoName, TopoName)>,
}

/// Serde for the shared mesh of a body (by value).
mod mesh_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(
        m: &Option<Arc<cad_mesh::Mesh>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        m.as_deref().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Arc<cad_mesh::Mesh>>, D::Error> {
        Ok(Option::<cad_mesh::Mesh>::deserialize(d)?.map(Arc::new))
    }
}

impl Body {
    /// An empty body.
    pub fn new() -> Self {
        Self::default()
    }

    /// Is the body empty (no faces and no mesh)?
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty() && self.mesh.as_ref().is_none_or(|m| m.is_empty())
    }

    /// A body made of a triangle mesh.
    pub fn from_mesh(mesh: cad_mesh::Mesh) -> Self {
        Self {
            mesh: Some(std::sync::Arc::new(mesh)),
            ..Self::default()
        }
    }

    /// Is this a mesh body (triangles, no B-rep faces)?
    pub fn is_mesh(&self) -> bool {
        self.mesh.is_some()
    }

    /// Is this a surface body: B-rep faces with an open shell (edges used
    /// by one face only)?
    pub fn is_sheet(&self) -> bool {
        !self.is_mesh() && self.shells.iter().any(|(_, s)| !s.closed)
    }

    // ----- construction -------------------------------------------------

    /// Adds a vertex.
    pub fn add_vertex(&mut self, point: Point3, name: TopoName) -> VertexId {
        self.vertices.insert(Vertex {
            point,
            edges: SmallVec::new(),
            name,
            tolerance: self.tol.linear,
        })
    }

    /// Adds an edge between two vertices along `curve` over `interval`.
    pub fn add_edge(
        &mut self,
        curve: Curve3,
        interval: Interval,
        start: VertexId,
        end: VertexId,
        name: TopoName,
    ) -> EdgeId {
        let id = self.edges.insert(Edge {
            curve,
            interval,
            start,
            end,
            coedges: SmallVec::new(),
            degenerate: false,
            name,
            tolerance: self.tol.linear,
        });
        self.vertices[start].edges.push(id);
        if end != start {
            self.vertices[end].edges.push(id);
        }
        id
    }

    /// Adds a degenerate (zero-length) edge at a vertex whose pcurve spans
    /// `interval` in parameter space.
    pub fn add_degenerate_edge(
        &mut self,
        vertex: VertexId,
        interval: Interval,
        name: TopoName,
    ) -> EdgeId {
        let p = self.vertices[vertex].point;
        let curve = Curve3::Polyline(cad_geom::Polyline3 { points: vec![p, p] });
        let id = self.edges.insert(Edge {
            curve,
            interval,
            start: vertex,
            end: vertex,
            coedges: SmallVec::new(),
            degenerate: true,
            name,
            tolerance: self.tol.linear,
        });
        self.vertices[vertex].edges.push(id);
        id
    }

    /// Adds a face without loops.
    pub fn add_face(&mut self, surface: Surface, same_sense: bool, name: TopoName) -> FaceId {
        self.faces.insert(Face {
            surface,
            same_sense,
            loops: Vec::new(),
            name,
            shell: None,
        })
    }

    /// Adds a loop to a face (outer loops are placed first).
    pub fn add_loop(&mut self, face: FaceId, outer: bool) -> LoopId {
        let id = self.loops.insert(Loop {
            coedges: Vec::new(),
            face,
            outer,
        });
        let f = &mut self.faces[face];
        if outer {
            f.loops.insert(0, id);
        } else {
            f.loops.push(id);
        }
        id
    }

    /// Appends a coedge to a loop with an explicit pcurve.
    pub fn add_coedge(
        &mut self,
        owner: LoopId,
        edge: EdgeId,
        forward: bool,
        pcurve: Curve2,
    ) -> CoedgeId {
        let id = self.coedges.insert(Coedge {
            edge,
            forward,
            pcurve,
            owner,
        });
        self.loops[owner].coedges.push(id);
        self.edges[edge].coedges.push(id);
        id
    }

    /// Appends a coedge to a loop, computing the pcurve from the face's
    /// surface. The periodic branch is chosen to continue from the
    /// previous coedge's end point in parameter space.
    pub fn add_coedge_auto(&mut self, owner: LoopId, edge: EdgeId, forward: bool) -> CoedgeId {
        let face = self.loops[owner].face;
        let hint = self.loops[owner]
            .coedges
            .last()
            .map(|&c| self.coedge_uv_end(c));
        let pc = self.coedge_pcurve(&self.faces[face].surface, edge, forward, hint);
        self.add_coedge(owner, edge, forward, pc)
    }

    /// The pcurve [`Body::add_coedge_auto`] computes for `edge` on
    /// `surface`, traversal starting at `hint` in parameter space. Reads
    /// the body only, so faces can be fitted in parallel.
    pub fn coedge_pcurve(
        &self,
        surface: &Surface,
        edge: EdgeId,
        forward: bool,
        hint: Option<Vec2>,
    ) -> Curve2 {
        self.coedge_pcurve_in(surface, edge, forward, hint, &SeedGrid::default())
    }

    fn coedge_pcurve_in(
        &self,
        surface: &Surface,
        edge: EdgeId,
        forward: bool,
        hint: Option<Vec2>,
        grid: &SeedGrid,
    ) -> Curve2 {
        let e = &self.edges[edge];
        if e.degenerate {
            degenerate_pcurve(surface, e, forward, hint)
        } else {
            // The hint is the parameter-space point where traversal starts:
            // the curve's end for a reversed coedge.
            fit_pcurve_in(
                &e.curve,
                e.interval,
                surface,
                &self.tol,
                self.tol.linear * 10.0,
                hint,
                !forward,
                grid,
            )
        }
    }

    /// Pcurves of a loop of `(edge, forward)` coedges on `surface`, each
    /// continuing from the previous one's end as [`Body::add_coedge_auto`]
    /// does when the coedges are appended in order.
    pub fn loop_pcurves(&self, surface: &Surface, coedges: &[(EdgeId, bool)]) -> Vec<Curve2> {
        self.loop_pcurves_in(surface, coedges, &SeedGrid::default())
    }

    /// [`Body::loop_pcurves`] of every loop of a face, sharing the surface's
    /// seed grid (it depends on the surface only).
    pub fn face_pcurves(
        &self,
        surface: &Surface,
        loops: &[Vec<(EdgeId, bool)>],
    ) -> Vec<Vec<Curve2>> {
        let grid = SeedGrid::default();
        loops
            .iter()
            .map(|l| self.loop_pcurves_in(surface, l, &grid))
            .collect()
    }

    fn loop_pcurves_in(
        &self,
        surface: &Surface,
        coedges: &[(EdgeId, bool)],
        grid: &SeedGrid,
    ) -> Vec<Curve2> {
        let mut out: Vec<Curve2> = Vec::with_capacity(coedges.len());
        let mut hint = None;
        for &(edge, forward) in coedges {
            let pc = self.coedge_pcurve_in(surface, edge, forward, hint, grid);
            let iv = self.edges[edge].interval;
            hint = Some(pc.eval(if forward { iv.t1 } else { iv.t0 }));
            out.push(pc);
        }
        out
    }

    /// Adds a shell over faces.
    pub fn add_shell(&mut self, faces: Vec<FaceId>, closed: bool) -> ShellId {
        let id = self.shells.insert(Shell {
            faces: faces.clone(),
            closed,
        });
        for f in faces {
            self.faces[f].shell = Some(id);
        }
        id
    }

    // ----- queries ------------------------------------------------------

    /// Vertex where traversal of the coedge starts.
    #[inline]
    pub fn coedge_start(&self, c: CoedgeId) -> VertexId {
        let ce = &self.coedges[c];
        let e = &self.edges[ce.edge];
        if ce.forward { e.start } else { e.end }
    }

    /// Vertex where traversal of the coedge ends.
    #[inline]
    pub fn coedge_end(&self, c: CoedgeId) -> VertexId {
        let ce = &self.coedges[c];
        let e = &self.edges[ce.edge];
        if ce.forward { e.end } else { e.start }
    }

    /// Face owning the coedge.
    #[inline]
    pub fn coedge_face(&self, c: CoedgeId) -> FaceId {
        self.loops[self.coedges[c].owner].face
    }

    /// Edge parameter at the start of the coedge's traversal.
    #[inline]
    pub fn coedge_t_start(&self, c: CoedgeId) -> f64 {
        let ce = &self.coedges[c];
        let iv = self.edges[ce.edge].interval;
        if ce.forward { iv.t0 } else { iv.t1 }
    }

    /// Edge parameter at the end of the coedge's traversal.
    #[inline]
    pub fn coedge_t_end(&self, c: CoedgeId) -> f64 {
        let ce = &self.coedges[c];
        let iv = self.edges[ce.edge].interval;
        if ce.forward { iv.t1 } else { iv.t0 }
    }

    /// Parameter-space point at the start of the coedge's traversal.
    pub fn coedge_uv_start(&self, c: CoedgeId) -> Vec2 {
        self.coedges[c].pcurve.eval(self.coedge_t_start(c))
    }

    /// Parameter-space point at the end of the coedge's traversal.
    pub fn coedge_uv_end(&self, c: CoedgeId) -> Vec2 {
        self.coedges[c].pcurve.eval(self.coedge_t_end(c))
    }

    /// 3D point on the coedge at fraction `s ∈ [0, 1]` of its traversal.
    pub fn coedge_point(&self, c: CoedgeId, s: f64) -> Point3 {
        let ce = &self.coedges[c];
        let e = &self.edges[ce.edge];
        let t = if ce.forward {
            e.interval.lerp(s)
        } else {
            e.interval.lerp(1.0 - s)
        };
        e.curve.eval(t)
    }

    /// Unit tangent of the coedge's traversal at fraction `s`.
    pub fn coedge_tangent(&self, c: CoedgeId, s: f64) -> Vec3 {
        let ce = &self.coedges[c];
        let e = &self.edges[ce.edge];
        let t = if ce.forward {
            e.interval.lerp(s)
        } else {
            e.interval.lerp(1.0 - s)
        };
        let d = e.curve.tangent(t);
        if ce.forward { d } else { -d }
    }

    /// The other coedge on the same (manifold) edge.
    pub fn partner(&self, c: CoedgeId) -> Option<CoedgeId> {
        let e = &self.edges[self.coedges[c].edge];
        e.coedges.iter().copied().find(|&o| o != c)
    }

    /// Faces adjacent to an edge.
    pub fn edge_faces(&self, e: EdgeId) -> SmallVec<[FaceId; 2]> {
        self.edges[e]
            .coedges
            .iter()
            .map(|&c| self.coedge_face(c))
            .collect()
    }

    /// The coedge of edge `e` in face `f` (the first one, on a seam).
    pub fn coedge_on(&self, e: EdgeId, f: FaceId) -> Option<CoedgeId> {
        self.edges[e]
            .coedges
            .iter()
            .copied()
            .find(|&c| self.coedge_face(c) == f)
    }

    /// The parameters on face `f` of the point of edge `e` at its curve
    /// parameter `t`, from the edge's pcurve there: exact where the
    /// surface's closest point is ambiguous (a wall that passes through
    /// one line twice, at the crossing of a figure-8).
    pub fn edge_uv(&self, e: EdgeId, f: FaceId, t: f64) -> Option<Vec2> {
        self.coedge_on(e, f)
            .map(|c| self.coedges[c].pcurve.eval(self.edges[e].interval.clamp(t)))
    }

    /// The outward normal of face `f` along edge `e` at parameter `t` (see
    /// [`Body::edge_uv`]).
    pub fn edge_normal(&self, e: EdgeId, f: FaceId, t: f64) -> Option<Vec3> {
        self.edge_uv(e, f, t).map(|uv| self.face_normal_at(f, uv))
    }

    /// Edges of a face (unique, in loop order).
    pub fn face_edges(&self, f: FaceId) -> Vec<EdgeId> {
        let mut out = Vec::new();
        // A set once the face is big (the cap of an imported drawing has
        // tens of thousands of edges); a scan is faster for small faces.
        let mut seen: Option<std::collections::HashSet<EdgeId>> = None;
        for &l in &self.faces[f].loops {
            for &c in &self.loops[l].coedges {
                let e = self.coedges[c].edge;
                let new = match &mut seen {
                    Some(set) => set.insert(e),
                    None => !out.contains(&e),
                };
                if new {
                    out.push(e);
                    if seen.is_none() && out.len() > 32 {
                        seen = Some(out.iter().copied().collect());
                    }
                }
            }
        }
        out
    }

    /// Coedges of a face in loop order.
    pub fn face_coedges(&self, f: FaceId) -> Vec<CoedgeId> {
        self.faces[f]
            .loops
            .iter()
            .flat_map(|&l| self.loops[l].coedges.iter().copied())
            .collect()
    }

    /// Vertices of a face (unique).
    pub fn face_vertices(&self, f: FaceId) -> Vec<VertexId> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for c in self.face_coedges(f) {
            let v = self.coedge_start(c);
            if seen.insert(v) {
                out.push(v);
            }
        }
        out
    }

    /// Faces adjacent to a vertex.
    pub fn vertex_faces(&self, v: VertexId) -> Vec<FaceId> {
        let mut out = Vec::new();
        for &e in &self.vertices[v].edges {
            for f in self.edge_faces(e) {
                if !out.contains(&f) {
                    out.push(f);
                }
            }
        }
        out
    }

    /// Face normal at surface parameters (accounts for `same_sense`).
    pub fn face_normal_at(&self, f: FaceId, uv: Vec2) -> Vec3 {
        let face = &self.faces[f];
        let n = face.surface.normal(uv.x, uv.y);
        if face.same_sense { n } else { -n }
    }

    /// Bounding box of all vertices and edges.
    pub fn bbox(&self) -> Aabb3 {
        let mut b = match &self.mesh {
            Some(m) => m.bbox(),
            None => Aabb3::EMPTY,
        };
        for (_, v) in self.vertices.iter() {
            b.add_point(v.point);
        }
        for (_, e) in self.edges.iter() {
            if !e.degenerate {
                b.add_box(&e.curve.bbox(e.interval));
            }
        }
        b
    }

    /// Finds the face with a given name.
    pub fn face_by_name(&self, name: TopoName) -> Option<FaceId> {
        self.faces
            .iter()
            .find(|(_, f)| f.name == name)
            .map(|(id, _)| id)
    }

    /// Finds the edge with a given name.
    pub fn edge_by_name(&self, name: TopoName) -> Option<EdgeId> {
        self.edges
            .iter()
            .find(|(_, e)| e.name == name)
            .map(|(id, _)| id)
    }

    /// Finds the vertex with a given name.
    pub fn vertex_by_name(&self, name: TopoName) -> Option<VertexId> {
        self.vertices
            .iter()
            .find(|(_, v)| v.name == name)
            .map(|(id, _)| id)
    }

    /// Tessellation parameters of an edge.
    pub fn edge_params(&self, e: EdgeId, tol: &TessTol) -> Vec<f64> {
        let edge = &self.edges[e];
        if edge.degenerate {
            return edge.interval.samples(8).collect();
        }
        edge.curve.tessellate(edge.interval, tol)
    }

    /// Length of an edge.
    pub fn edge_length(&self, e: EdgeId) -> f64 {
        let edge = &self.edges[e];
        if edge.degenerate {
            0.0
        } else {
            edge.curve.length(edge.interval)
        }
    }

    /// Midpoint of an edge.
    pub fn edge_midpoint(&self, e: EdgeId) -> Point3 {
        let edge = &self.edges[e];
        edge.curve.eval(edge.interval.mid())
    }

    // ----- edits --------------------------------------------------------

    /// Flips a face: its normal reverses and every loop is reversed so that
    /// the material stays on the left of each coedge.
    pub fn reverse_face(&mut self, f: FaceId) {
        let loops = self.faces[f].loops.clone();
        self.faces[f].same_sense = !self.faces[f].same_sense;
        for l in loops {
            let mut cs = self.loops[l].coedges.clone();
            cs.reverse();
            for &c in &cs {
                let ce = &mut self.coedges[c];
                ce.forward = !ce.forward;
            }
            self.loops[l].coedges = cs;
        }
    }

    /// Reverses every face of the body (turns a solid inside out).
    pub fn reverse_all(&mut self) {
        for f in self.faces.ids() {
            self.reverse_face(f);
        }
    }

    /// Splits an edge at curve parameter `t`, returning the new vertex and
    /// the new edge covering `[t, t1]`. Coedges are split accordingly.
    pub fn split_edge(
        &mut self,
        e: EdgeId,
        t: f64,
        vertex_name: TopoName,
        edge_name: TopoName,
    ) -> (VertexId, EdgeId) {
        let (curve, interval, end, coedges) = {
            let edge = &self.edges[e];
            (
                edge.curve.clone(),
                edge.interval,
                edge.end,
                edge.coedges.clone(),
            )
        };
        let t = interval.clamp(t);
        let p = curve.eval(t);
        let v = self.add_vertex(p, vertex_name);
        let edge_tol = self.edges[e].tolerance;
        self.vertices[v].tolerance = edge_tol.max(self.tol.linear);
        // Shrink the original edge.
        self.edges[e].interval = Interval::raw(interval.t0, t);
        self.edges[e].end = v;
        let old_end = &mut self.vertices[end];
        if let Some(pos) = old_end.edges.iter().position(|&x| x == e) {
            old_end.edges.remove(pos);
        }
        self.vertices[v].edges.push(e);
        let e2 = self.add_edge(curve, Interval::raw(t, interval.t1), v, end, edge_name);
        self.edges[e2].tolerance = edge_tol;
        for c in coedges {
            let (owner, forward, pcurve) = {
                let ce = &self.coedges[c];
                (ce.owner, ce.forward, ce.pcurve.clone())
            };
            let c2 = self.coedges.insert(Coedge {
                edge: e2,
                forward,
                pcurve,
                owner,
            });
            self.edges[e2].coedges.push(c2);
            let lp = &mut self.loops[owner];
            let pos = lp
                .coedges
                .iter()
                .position(|&x| x == c)
                .expect("coedge in loop");
            if forward {
                lp.coedges.insert(pos + 1, c2);
            } else {
                lp.coedges.insert(pos, c2);
            }
        }
        (v, e2)
    }

    /// Removes a face with its loops and coedges, detaching from edges.
    /// Edges and vertices left unused are removed too.
    pub fn remove_face(&mut self, f: FaceId) {
        let Some(face) = self.faces.remove(f) else {
            return;
        };
        if let Some(s) = face.shell
            && let Some(shell) = self.shells.get_mut(s)
        {
            shell.faces.retain(|&x| x != f);
        }
        for l in face.loops {
            if let Some(lp) = self.loops.remove(l) {
                for c in lp.coedges {
                    if let Some(ce) = self.coedges.remove(c)
                        && let Some(edge) = self.edges.get_mut(ce.edge)
                    {
                        edge.coedges.retain(|x| *x != c);
                        if edge.coedges.is_empty() {
                            self.remove_edge(ce.edge);
                        }
                    }
                }
            }
        }
    }

    /// Removes an unused edge (and vertices that become isolated).
    pub fn remove_edge(&mut self, e: EdgeId) {
        let Some(edge) = self.edges.remove(e) else {
            return;
        };
        for v in [edge.start, edge.end] {
            if let Some(vertex) = self.vertices.get_mut(v) {
                vertex.edges.retain(|x| *x != e);
                if vertex.edges.is_empty() {
                    self.vertices.remove(v);
                }
            }
        }
    }

    /// Applies a transform to the whole body (rigid, uniform scale or
    /// mirror). Pcurves are remapped and faces re-oriented as needed.
    pub fn transform(&mut self, t: &Transform) {
        if let Some(m) = &self.mesh {
            self.mesh = Some(std::sync::Arc::new(m.transformed(t)));
        }
        let mirror = t.is_mirroring();
        for (_, v) in self.vertices.iter_mut() {
            v.point = t.point(v.point);
        }
        let scale = t.scale_factor();
        for (_, e) in self.edges.iter_mut() {
            e.curve = e.curve.transformed(t);
            // Line parameters are arc length: rescale intervals.
            if let Curve3::Line(_) = e.curve
                && (scale - 1.0).abs() > 1e-15
            {
                e.interval = Interval::raw(e.interval.t0 * scale, e.interval.t1 * scale);
            }
        }
        let face_ids = self.faces.ids();
        for f in face_ids {
            let ts = self.faces[f].surface.transformed(t);
            self.faces[f].surface = ts.surface;
            if ts.normal_flipped {
                self.faces[f].same_sense = !self.faces[f].same_sense;
            }
            let uv_map = ts.uv_map;
            let loops = self.faces[f].loops.clone();
            for l in loops {
                let cs = self.loops[l].coedges.clone();
                for c in cs {
                    let edge = self.coedges[c].edge;
                    let (is_line, line_scaled) = match &self.edges[edge].curve {
                        Curve3::Line(_) => (true, (scale - 1.0).abs() > 1e-15),
                        _ => (false, false),
                    };
                    let pc = self.coedges[c].pcurve.transformed(&uv_map);
                    // Reparameterise pcurves of lines whose interval was scaled.
                    let pc = if is_line && line_scaled {
                        reparam_pcurve(pc, scale)
                    } else {
                        pc
                    };
                    self.coedges[c].pcurve = pc;
                }
            }
            if mirror {
                // Mirroring reverses loop orientation in space.
                let loops = self.faces[f].loops.clone();
                for l in loops {
                    let mut cs = self.loops[l].coedges.clone();
                    cs.reverse();
                    for &c in &cs {
                        let ce = &mut self.coedges[c];
                        ce.forward = !ce.forward;
                    }
                    self.loops[l].coedges = cs;
                }
            }
        }
        self.tol = self.tol.scaled(scale);
    }

    /// Appends another body's entities into this one, returning a map from
    /// the other body's face ids to the new ids.
    pub fn absorb(&mut self, other: Body) -> std::collections::HashMap<FaceId, FaceId> {
        use std::collections::HashMap;
        let mut vmap: HashMap<VertexId, VertexId> = HashMap::new();
        let mut emap: HashMap<EdgeId, EdgeId> = HashMap::new();
        let mut fmap: HashMap<FaceId, FaceId> = HashMap::new();
        for (id, v) in other.vertices.iter() {
            let nv = self.add_vertex(v.point, v.name);
            self.vertices[nv].tolerance = v.tolerance;
            vmap.insert(id, nv);
        }
        for (id, e) in other.edges.iter() {
            let ne = if e.degenerate {
                self.add_degenerate_edge(vmap[&e.start], e.interval, e.name)
            } else {
                self.add_edge(
                    e.curve.clone(),
                    e.interval,
                    vmap[&e.start],
                    vmap[&e.end],
                    e.name,
                )
            };
            self.edges[ne].tolerance = e.tolerance;
            emap.insert(id, ne);
        }
        let mut shell_faces: HashMap<ShellId, Vec<FaceId>> = HashMap::new();
        for (id, f) in other.faces.iter() {
            let nf = self.add_face(f.surface.clone(), f.same_sense, f.name);
            fmap.insert(id, nf);
            for &l in &f.loops {
                let lp = &other.loops[l];
                let nl = self.add_loop(nf, lp.outer);
                for &c in &lp.coedges {
                    let ce = &other.coedges[c];
                    self.add_coedge(nl, emap[&ce.edge], ce.forward, ce.pcurve.clone());
                }
            }
            if let Some(s) = f.shell {
                shell_faces.entry(s).or_default().push(nf);
            }
        }
        for (s, faces) in shell_faces {
            let closed = other.shells.get(s).map(|x| x.closed).unwrap_or(true);
            self.add_shell(faces, closed);
        }
        self.dissolved.extend(other.dissolved);
        fmap
    }

    /// The face named `name`, or, when a face of that name was merged into
    /// another ([`Body::dissolved`]), the face it is part of now.
    pub fn face_by_name_or_dissolved(&self, name: TopoName) -> Option<FaceId> {
        if let Some(f) = self.face_by_name(name) {
            return Some(f);
        }
        let mut n = name;
        for _ in 0..self.dissolved.len() {
            let &(_, into) = self.dissolved.iter().find(|(old, _)| *old == n)?;
            if let Some(f) = self.face_by_name(into) {
                return Some(f);
            }
            n = into;
        }
        None
    }

    /// Counts of entities `(vertices, edges, faces)`.
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.vertices.len(), self.edges.len(), self.faces.len())
    }
}

/// Pcurve for a degenerate edge: a straight segment in parameter space at
/// the singular point of the surface, sweeping the parameter direction
/// along which the surface collapses (cone apex, sphere pole, NURBS pole).
fn degenerate_pcurve(surface: &Surface, e: &Edge, forward: bool, hint: Option<Vec2>) -> Curve2 {
    let p = e.curve.eval(e.interval.t0);
    let (u, v) = surface.closest_point(p);
    let (ud, vd) = surface.domain();
    let d = surface.derivs(u, v);
    let span = e.interval.length();
    let mut uv0 = Vec2::new(u, v);
    let mut uv1 = Vec2::new(u, v);
    if d.du.length() <= d.dv.length() {
        let base = hint
            .map(|h| h.x)
            .unwrap_or(if ud.t0.is_finite() { ud.t0 } else { u });
        uv0.x = base;
        uv1.x = pole_end(base, span, forward, ud, surface.period_u().is_none());
    } else {
        let base = hint
            .map(|h| h.y)
            .unwrap_or(if vd.t0.is_finite() { vd.t0 } else { v });
        uv0.y = base;
        uv1.y = pole_end(base, span, forward, vd, surface.period_v().is_none());
    }
    if !forward {
        std::mem::swap(&mut uv0, &mut uv1);
    }
    cad_geom::pcurve::linear_uv(uv0, uv1, e.interval)
}

/// The far end of a pole's pcurve from `base`: `span` along the edge's
/// direction. The edge's interval is the pole's sweep in angle, which is
/// the parameter of the primitives but not of a B-spline, whose pole row
/// spans its finite domain exactly: there the end stays inside the domain
/// (a revolved spline's apex edge once ran from u = 1 to 1 − 2π, so the
/// face's parameter box was six times too wide and most of its
/// tessellation grid fell outside the surface).
fn pole_end(base: f64, span: f64, forward: bool, domain: Interval, aperiodic: bool) -> f64 {
    let end = base + if forward { span } else { -span };
    if aperiodic && domain.t0.is_finite() && domain.t1.is_finite() {
        end.clamp(domain.t0, domain.t1)
    } else {
        end
    }
}

/// Reparameterises a pcurve of a line whose arc-length parameter was
/// scaled by `scale` (new t = old t × scale).
fn reparam_pcurve(pc: Curve2, scale: f64) -> Curve2 {
    match pc {
        Curve2::BSpline(mut n) => {
            for k in &mut n.knots {
                *k *= scale;
            }
            Curve2::BSpline(n)
        }
        Curve2::Line(l) => {
            // Line2 param is arc length in uv; uv also scaled by uv_map so the
            // parameterisation remains consistent for planes.
            Curve2::Line(l)
        }
        other => other,
    }
}
