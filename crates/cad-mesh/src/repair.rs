//! Mesh repair.

use crate::Mesh;
use cad_math::Point3;
use std::collections::HashMap;

/// Makes neighbouring triangles agree on which side is out (an edge shared
/// by two triangles runs opposite ways in them), walking each connected
/// piece from its first triangle. A closed piece is then turned so that it
/// encloses positive volume; an open piece keeps the way most of its area
/// faced in the file. Returns how many triangles were turned.
pub fn orient_triangles(tris: &mut [[u32; 3]], point: impl Fn(u32) -> Point3) -> usize {
    let n = tris.len();
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity(n * 3 / 2);
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    let runs_forward =
        |tri: &[u32; 3], a: u32, b: u32| (0..3).any(|k| tri[k] == a && tri[(k + 1) % 3] == b);
    let area = |tri: &[u32; 3]| {
        let [a, b, c] = tri.map(&point);
        0.5 * (b - a).cross(c - a).length()
    };
    let mut seen = vec![false; n];
    let mut flipped = vec![false; n];
    let mut turned = 0;
    for seed in 0..n {
        if seen[seed] {
            continue;
        }
        seen[seed] = true;
        let mut piece = vec![seed];
        let mut stack = vec![seed];
        let mut closed = true;
        while let Some(t) = stack.pop() {
            let tri = tris[t];
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                let users = &by_edge[&(a.min(b), a.max(b))];
                if users.len() != 2 {
                    closed = false;
                    continue;
                }
                let u = if users[0] == t { users[1] } else { users[0] };
                if seen[u] {
                    continue;
                }
                seen[u] = true;
                if runs_forward(&tris[u], a, b) {
                    tris[u].swap(1, 2);
                    flipped[u] = true;
                }
                piece.push(u);
                stack.push(u);
            }
        }
        let flip_all = if closed {
            let volume: f64 = piece
                .iter()
                .map(|&t| {
                    let [a, b, c] = tris[t].map(&point);
                    a.dot(b.cross(c))
                })
                .sum();
            volume < 0.0
        } else {
            let (mut kept, mut changed) = (0.0, 0.0);
            for &t in &piece {
                if flipped[t] {
                    changed += area(&tris[t]);
                } else {
                    kept += area(&tris[t]);
                }
            }
            changed > kept
        };
        for &t in &piece {
            if flip_all {
                tris[t].swap(1, 2);
                flipped[t] = !flipped[t];
            }
            if flipped[t] {
                turned += 1;
            }
        }
    }
    turned
}

impl Mesh {
    /// Orients the triangles consistently (see [`orient_triangles`]);
    /// returns how many were turned.
    pub fn orient(&mut self) -> usize {
        let positions = &self.positions;
        orient_triangles(&mut self.triangles, |i| {
            let p = positions[i as usize];
            Point3::new(p[0] as f64, p[1] as f64, p[2] as f64)
        })
    }
}
