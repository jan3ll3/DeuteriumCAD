//! Cancelling pairs of triangles in a quad-dominant mesh.
//!
//! A lattice dislocation (a row of quads that ends) or an orientation
//! singularity inside a lattice cell leaves a triangle, and a closed mesh
//! has an even number of them. A triangle can travel through a quad: the
//! pentagon the two make is cut again into a quad and a triangle that sits
//! on another side of it. Moving a triangle along the shortest path of
//! quads to another triangle and merging the two into a quad removes both,
//! leaving at most a valence 3 / valence 5 vertex pair. Each move is checked
//! (no edge made twice, every vertex keeps three edges, the new quads
//! convex and reasonably shaped) and a path is applied only if every step
//! passes. Feature edges are never crossed, so creases are untouched.

use super::extract::quad_quality;
use cad_math::Vec3;
use std::collections::{HashMap, HashSet};

/// Longest path of quads a triangle travels.
const MAX_PATH: usize = 4;
/// Worst quad shape a move may make.
const MIN_QUALITY: f64 = 0.3;

struct Mesh<'a> {
    faces: Vec<Vec<u32>>,
    alive: Vec<bool>,
    /// Directed edge -> face.
    he: HashMap<(u32, u32), u32>,
    valence: Vec<i32>,
    boundary: Vec<bool>,
    pos: &'a [Vec3],
    creases: &'a HashSet<(u32, u32)>,
}

/// A planned path: the faces it removes and the faces it adds.
#[derive(Default)]
struct Plan {
    remove: Vec<usize>,
    add: Vec<Vec<u32>>,
}

impl Mesh<'_> {
    fn is_crease(&self, a: u32, b: u32) -> bool {
        self.creases.contains(&(a.min(b), a.max(b)))
    }

    /// Fewest edges a vertex may be left with.
    fn min_valence(&self, v: u32) -> i32 {
        if self.boundary[v as usize] { 2 } else { 3 }
    }

    fn quality(&self, f: &[u32; 4]) -> f64 {
        let p = |i: usize| self.pos[f[i] as usize];
        quad_quality(&[p(0), p(1), p(2), p(3)])
    }

    /// Searches breadth first for a sequence of moves taking triangle `t`
    /// next to another triangle it can merge with; the faces to remove and
    /// add.
    fn search(&self, t: usize, max: usize) -> Option<Plan> {
        #[derive(Clone)]
        struct Node {
            tri: [u32; 3],
            parent: usize,
            /// The quad consumed, the quad made, the edge removed and the
            /// chord added.
            face: usize,
            quad: [u32; 4],
            removed: (u32, u32),
            chord: (u32, u32),
            depth: usize,
        }
        let key = |a: u32, b: u32| (a.min(b), a.max(b));
        let t0 = &self.faces[t];
        let mut nodes = vec![Node {
            tri: [t0[0], t0[1], t0[2]],
            parent: usize::MAX,
            face: t,
            quad: [0; 4],
            removed: (0, 0),
            chord: (0, 0),
            depth: 0,
        }];
        let mut seen: HashSet<[u32; 3]> = HashSet::new();
        let sorted = |tri: [u32; 3]| {
            let mut s = tri;
            s.sort_unstable();
            s
        };
        seen.insert(sorted(nodes[0].tri));
        let mut head = 0;
        while head < nodes.len() && nodes.len() < 4000 {
            let n = nodes[head].clone();
            let ni = head;
            head += 1;
            // The chain's state: faces used, edges removed and added,
            // valence changes.
            let mut used: Vec<usize> = Vec::new();
            let mut added: HashSet<(u32, u32)> = HashSet::new();
            let mut removed: HashSet<(u32, u32)> = HashSet::new();
            let mut dval: HashMap<u32, i32> = HashMap::new();
            let mut chain: Vec<usize> = Vec::new();
            let mut i = ni;
            while i != usize::MAX {
                chain.push(i);
                i = nodes[i].parent;
            }
            chain.reverse();
            for &c in &chain {
                let c = &nodes[c];
                used.push(c.face);
                if c.parent != usize::MAX {
                    let (r, ch) = (key(c.removed.0, c.removed.1), key(c.chord.0, c.chord.1));
                    added.remove(&r);
                    removed.insert(r);
                    added.insert(ch);
                    removed.remove(&ch);
                    for v in [r.0, r.1] {
                        *dval.entry(v).or_default() -= 1;
                    }
                    for v in [ch.0, ch.1] {
                        *dval.entry(v).or_default() += 1;
                    }
                }
            }
            let exists = |a: u32, b: u32| {
                let k = key(a, b);
                added.contains(&k)
                    || (!removed.contains(&k)
                        && (self.he.contains_key(&(a, b)) || self.he.contains_key(&(b, a))))
            };
            for k in 0..3 {
                let (x, y, z) = (n.tri[k], n.tri[(k + 1) % 3], n.tri[(k + 2) % 3]);
                if self.is_crease(x, y) {
                    continue;
                }
                let Some(&g) = self.he.get(&(y, x)) else {
                    continue;
                };
                let g = g as usize;
                if !self.alive[g] || used.contains(&g) {
                    continue;
                }
                let face = &self.faces[g];
                let Some(j) = face.iter().position(|&v| v == y) else {
                    continue;
                };
                if face.len() == 3 {
                    // Merge with this triangle.
                    let d = face[(j + 2) % 3];
                    if d == z {
                        continue;
                    }
                    let quad = [x, d, y, z];
                    if self.quality(&quad) < MIN_QUALITY {
                        continue;
                    }
                    let mut dv = dval.clone();
                    *dv.entry(x).or_default() -= 1;
                    *dv.entry(y).or_default() -= 1;
                    if dv
                        .iter()
                        .any(|(&v, &d)| self.valence[v as usize] + d < self.min_valence(v))
                    {
                        continue;
                    }
                    let mut plan = Plan::default();
                    plan.remove.extend(&used);
                    plan.remove.push(g);
                    for &c in &chain[1..] {
                        plan.add.push(nodes[c].quad.to_vec());
                    }
                    plan.add.push(quad.to_vec());
                    return Some(plan);
                }
                if face.len() != 4 || n.depth >= max {
                    continue;
                }
                // face = (y, x, p, q); the pentagon is (x, p, q, y, z).
                let (p, q) = (face[(j + 2) % 4], face[(j + 3) % 4]);
                if p == z || q == z {
                    continue;
                }
                let options: [([u32; 3], [u32; 4], (u32, u32)); 4] = [
                    ([z, x, p], [p, q, y, z], (z, p)),
                    ([q, y, z], [z, x, p, q], (q, z)),
                    ([x, p, q], [q, y, z, x], (x, q)),
                    ([p, q, y], [y, z, x, p], (p, y)),
                ];
                for (tri, quad, chord) in options {
                    if exists(chord.0, chord.1) || self.quality(&quad) < MIN_QUALITY {
                        continue;
                    }
                    if !seen.insert(sorted(tri)) {
                        continue;
                    }
                    nodes.push(Node {
                        tri,
                        parent: ni,
                        face: g,
                        quad,
                        removed: (x, y),
                        chord,
                        depth: n.depth + 1,
                    });
                }
            }
        }
        None
    }

    fn apply(&mut self, plan: Plan) {
        let key = |a: u32, b: u32| (a.min(b), a.max(b));
        let edges = |faces: &mut dyn Iterator<Item = &Vec<u32>>| {
            let mut e = HashSet::new();
            for f in faces {
                let n = f.len();
                for k in 0..n {
                    e.insert(key(f[k], f[(k + 1) % n]));
                }
            }
            e
        };
        let old = edges(&mut plan.remove.iter().map(|&f| &self.faces[f]));
        let new = edges(&mut plan.add.iter());
        for &(a, b) in old.difference(&new) {
            self.valence[a as usize] -= 1;
            self.valence[b as usize] -= 1;
        }
        for &(a, b) in new.difference(&old) {
            self.valence[a as usize] += 1;
            self.valence[b as usize] += 1;
        }
        for &f in &plan.remove {
            self.alive[f] = false;
            let face = &self.faces[f];
            let n = face.len();
            for k in 0..n {
                self.he.remove(&(face[k], face[(k + 1) % n]));
            }
        }
        for face in plan.add {
            let f = self.faces.len() as u32;
            let n = face.len();
            for k in 0..n {
                self.he.insert((face[k], face[(k + 1) % n]), f);
            }
            self.faces.push(face);
            self.alive.push(true);
        }
    }
}

/// Moves triangles together through the quads and merges them in pairs
/// (see the module documentation). `creases` holds feature edges (smaller
/// vertex first).
pub(crate) fn cancel_triangle_pairs(
    faces: &mut Vec<Vec<u32>>,
    positions: &[Vec3],
    creases: &HashSet<(u32, u32)>,
) {
    let nv = positions.len();
    let mut m = Mesh {
        faces: std::mem::take(faces),
        alive: Vec::new(),
        he: HashMap::new(),
        valence: vec![0; nv],
        boundary: vec![false; nv],
        pos: positions,
        creases,
    };
    m.alive = vec![true; m.faces.len()];
    for (f, face) in m.faces.iter().enumerate() {
        let n = face.len();
        for k in 0..n {
            m.he.insert((face[k], face[(k + 1) % n]), f as u32);
        }
    }
    recount(&mut m);
    for max in 0..=MAX_PATH {
        let mut t = 0;
        while t < m.faces.len() {
            if !m.alive[t] || m.faces[t].len() != 3 {
                t += 1;
                continue;
            }
            match m.search(t, max) {
                Some(plan) => m.apply(plan),
                None => t += 1,
            }
        }
    }
    *faces = m
        .faces
        .into_iter()
        .zip(m.alive)
        .filter_map(|(f, a)| a.then_some(f))
        .collect();
}

/// Valences and open vertices from the directed edges.
fn recount(m: &mut Mesh) {
    m.valence.iter_mut().for_each(|v| *v = 0);
    m.boundary.iter_mut().for_each(|b| *b = false);
    let mut keys: Vec<(u32, u32)> = m.he.keys().copied().collect();
    keys.sort_unstable();
    for (a, b) in keys {
        if !m.he.contains_key(&(b, a)) {
            m.valence[a as usize] += 1;
            m.valence[b as usize] += 1;
            m.boundary[a as usize] = true;
            m.boundary[b as usize] = true;
        } else if a < b {
            m.valence[a as usize] += 1;
            m.valence[b as usize] += 1;
        }
    }
}
