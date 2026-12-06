//! CPU-side scene cache: tessellated bodies keyed by body id and body
//! version (Arc identity), ready for picking and GPU upload.

use crate::render::{LineVertex, MeshUpload, MeshVertex};
use cad_brep::{Body, BodyMesh, FaceId, tessellate_with_cache};
use cad_doc::BodyId;
use cad_geom::TessTol;
use cad_math::{Aabb3, DVec3};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// A tessellated body.
pub struct CachedBody {
    /// Identity of the `Arc<Body>` this mesh was built from.
    pub ptr: usize,
    /// The body.
    pub body: Arc<Body>,
    /// GPU mesh key.
    pub key: u64,
    /// Mesh.
    pub mesh: BodyMesh,
    /// Index ranges per face (into the concatenated index buffer).
    pub faces: Vec<(FaceId, Range<u32>)>,
    /// Index ranges of triangles without a face (a mesh body), in chunks
    /// with their boxes so picking skips most of a big mesh.
    pub loose: Vec<(Aabb3, Range<u32>)>,
    /// Index ranges of the face groups of a mesh body (`mesh_groups`), one
    /// per group in group order; empty without face groups. The triangles
    /// of a grouped mesh are ordered by group so each group is one range.
    pub groups: Vec<Range<u32>>,
    /// Concatenated positions (for picking).
    pub positions: Vec<DVec3>,
    /// Concatenated triangle indices.
    pub indices: Vec<u32>,
    /// Edge polylines in world space.
    pub edges: Vec<(cad_brep::EdgeId, Vec<DVec3>)>,
    /// Bounding box.
    pub bbox: Aabb3,
    /// Upload pending?
    pub dirty: bool,
    /// Is this the mesh of the document's body now? While a big body is
    /// re-tessellated in the background its last mesh stays on screen but
    /// is not picked (its faces are those of the old body).
    pub current: bool,
}

/// A body tessellated on another thread.
type Built = (BodyId, Arc<Body>, BodyMesh, cad_brep::tess::TessCache);

/// Bodies with more faces than this are re-tessellated on another thread,
/// so a frame never waits for them (the extrusion of an imported drawing
/// has tens of thousands of faces).
const BACKGROUND_FACES: usize = 1500;

/// Mesh triangles that weigh as much as one face for that decision.
const TRIANGLES_PER_FACE: usize = 100;

/// Triangles per picking chunk of a mesh body.
const PICK_CHUNK: usize = 2048;

/// Orders the triangles `indices[start..]` of a mesh body by face group
/// (stable, linear) and returns each group's index range. A grouping that
/// does not match the mesh (another triangle count) is ignored.
fn order_by_group(
    indices: &mut [u32],
    start: u32,
    groups: &cad_mesh::FaceGroups,
) -> Vec<Range<u32>> {
    let seg = &mut indices[start as usize..];
    let n = groups.count as usize;
    if seg.len() != groups.of_triangle.len() * 3
        || groups.of_triangle.iter().any(|&g| g as usize >= n)
    {
        return Vec::new();
    }
    let mut offset = vec![0usize; n + 1];
    for &g in &groups.of_triangle {
        offset[g as usize + 1] += 1;
    }
    for g in 0..n {
        offset[g + 1] += offset[g];
    }
    let src = seg.to_vec();
    let mut fill = offset.clone();
    for (t, &g) in groups.of_triangle.iter().enumerate() {
        let at = fill[g as usize];
        fill[g as usize] += 1;
        seg[3 * at..3 * at + 3].copy_from_slice(&src[3 * t..3 * t + 3]);
    }
    (0..n)
        .map(|g| start + 3 * offset[g] as u32..start + 3 * offset[g + 1] as u32)
        .collect()
}

/// The display colour of face group `i`: hues in golden-ratio steps (so
/// neighbouring numbers are far apart and any run of groups is spread over
/// the wheel), pale enough to keep the shading readable.
pub fn group_color(i: u32) -> [f32; 4] {
    let h = (i as f32 * 0.618_034).fract() * 6.0;
    let (s, v) = (0.42f32, 0.86f32);
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m, 1.0]
}

/// Cache of all displayed bodies.
#[derive(Default)]
pub struct Scene {
    /// Bodies by id.
    pub bodies: HashMap<BodyId, CachedBody>,
    next_key: u64,
    /// Tessellation tolerance used.
    pub tess: TessTol,
    /// Bodies being tessellated in the background, by the identity of the
    /// body version.
    pending: HashMap<BodyId, (usize, std::sync::mpsc::Receiver<Built>)>,
}

impl Scene {
    /// Synchronises with the document's live bodies, re-tessellating
    /// changed ones. Returns true when anything changed.
    pub fn sync(&mut self, live: &indexmap::IndexMap<BodyId, Arc<Body>>, tess: &TessTol) -> bool {
        let mut changed = false;
        if self.tess != *tess {
            self.tess = *tess;
            self.bodies.clear();
            changed = true;
        }
        self.bodies.retain(|id, _| {
            let keep = live.contains_key(id);
            changed |= !keep;
            keep
        });
        self.pending.retain(|id, (ptr, _)| {
            live.get(id)
                .is_some_and(|b| Arc::as_ptr(b) as usize == *ptr)
        });
        let mut todo: Vec<(BodyId, Arc<Body>)> = Vec::new();
        let mut built: Vec<Built> = Vec::new();
        for (id, body) in live {
            let ptr = Arc::as_ptr(body) as usize;
            if self.bodies.get(id).is_some_and(|c| c.ptr == ptr) {
                continue;
            }
            // A background tessellation of this version: take it when done.
            if let Some((_, rx)) = self.pending.get(id) {
                if let Ok(b) = rx.try_recv() {
                    built.push(b);
                    self.pending.remove(id);
                }
                continue;
            }
            let weight = body.faces.len()
                + body
                    .mesh
                    .as_ref()
                    .map_or(0, |m| m.triangle_count() / TRIANGLES_PER_FACE);
            let background = cfg!(not(target_arch = "wasm32")) && weight > BACKGROUND_FACES;
            if background {
                let (tx, rx) = std::sync::mpsc::channel();
                let (bid, b, tess) = (*id, body.clone(), *tess);
                std::thread::spawn(move || {
                    let (mesh, cache) = tessellate_with_cache(&b, &tess);
                    let _ = tx.send((bid, b, mesh, cache));
                });
                self.pending.insert(*id, (ptr, rx));
                // The last mesh stays, but not pickable.
                if let Some(c) = self.bodies.get_mut(id) {
                    c.current = false;
                }
            } else {
                todo.push((*id, body.clone()));
            }
        }
        if todo.is_empty() && built.is_empty() {
            return changed;
        }
        use rayon::prelude::*;
        let tess = *tess;
        built.extend(
            todo.into_par_iter()
                .map(|(id, body)| {
                    let (mesh, cache) = tessellate_with_cache(&body, &tess);
                    (id, body, mesh, cache)
                })
                .collect::<Vec<_>>(),
        );
        for (id, body, mesh, cache) in built {
            self.next_key += 1;
            let mut positions = Vec::new();
            let mut indices = Vec::new();
            let mut faces = Vec::new();
            let mut loose = Vec::new();
            let mut groups = Vec::new();
            for f in &mesh.faces {
                let base = positions.len() as u32;
                let start = indices.len() as u32;
                positions.extend(f.positions.iter().copied());
                indices.extend(f.indices.iter().map(|i| i + base));
                if let Some(fid) = f.face {
                    faces.push((fid, start..indices.len() as u32));
                } else {
                    let end = indices.len() as u32;
                    if let Some(g) = body.mesh_groups.as_deref() {
                        groups = order_by_group(&mut indices, start, g);
                    }
                    let mut at = start;
                    while at < end {
                        let to = (at + 3 * PICK_CHUNK as u32).min(end);
                        let bb = Aabb3::from_points(
                            indices[at as usize..to as usize]
                                .iter()
                                .map(|&i| positions[i as usize]),
                        );
                        loose.push((bb, at..to));
                        at = to;
                    }
                }
            }
            let edges: Vec<(cad_brep::EdgeId, Vec<DVec3>)> = cache
                .edges
                .iter()
                .map(|(e, pl)| (*e, pl.points.clone()))
                .collect();
            let bbox = mesh.bbox;
            self.bodies.insert(
                id,
                CachedBody {
                    ptr: Arc::as_ptr(&body) as usize,
                    body,
                    key: self.next_key,
                    mesh,
                    faces,
                    loose,
                    groups,
                    positions,
                    indices,
                    edges,
                    bbox,
                    dirty: true,
                    current: true,
                },
            );
            changed = true;
        }
        changed
    }

    /// Are bodies being tessellated in the background (the caller keeps
    /// polling [`Scene::sync`])?
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Takes pending uploads.
    pub fn take_uploads(&mut self) -> Vec<MeshUpload> {
        let mut out = Vec::new();
        for c in self.bodies.values_mut() {
            if !c.dirty {
                continue;
            }
            c.dirty = false;
            let mut vertices = Vec::with_capacity(c.positions.len());
            for f in &c.mesh.faces {
                for (i, p) in f.positions.iter().enumerate() {
                    let n = f.normals.get(i).copied().unwrap_or(DVec3::Z);
                    vertices.push(MeshVertex {
                        pos: [p.x as f32, p.y as f32, p.z as f32],
                        normal: [n.x as f32, n.y as f32, n.z as f32],
                        color: [0.0; 4],
                    });
                }
            }
            let edge_color = [0.07, 0.08, 0.1, 1.0];
            let mut edges = Vec::new();
            for (_, pl) in &c.edges {
                for w in pl.windows(2) {
                    edges.push(LineVertex {
                        pos: [w[0].x as f32, w[0].y as f32, w[0].z as f32],
                        color: edge_color,
                        clip: 1.0,
                    });
                    edges.push(LineVertex {
                        pos: [w[1].x as f32, w[1].y as f32, w[1].z as f32],
                        color: edge_color,
                        clip: 1.0,
                    });
                }
            }
            out.push(MeshUpload {
                key: c.key,
                vertices,
                indices: c.indices.clone(),
                edges,
            });
        }
        out
    }

    /// Bounding box of all bodies.
    pub fn bbox(&self) -> Option<Aabb3> {
        let mut bb: Option<Aabb3> = None;
        for c in self.bodies.values() {
            if c.bbox.is_empty() {
                continue;
            }
            bb = Some(match bb {
                None => c.bbox,
                Some(b) => b.union(&c.bbox),
            });
        }
        bb
    }
}
