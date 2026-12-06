//! A bounding volume hierarchy for closest-point queries (triangles and
//! segments of a reference mesh).

use cad_math::Vec3;

/// A node: a box and either two children (`count == 0`, children at
/// `first` and `first + 1`) or a run of items.
#[derive(Clone, Copy, Debug)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    first: u32,
    count: u32,
}

/// A static tree over items given by their bounding boxes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bvh {
    nodes: Vec<Node>,
    items: Vec<u32>,
}

const LEAF: usize = 4;

impl Bvh {
    /// Builds the tree over boxes `(lo, hi)`, one per item.
    pub fn new(boxes: &[(Vec3, Vec3)]) -> Self {
        let mut items: Vec<u32> = (0..boxes.len() as u32).collect();
        let centres: Vec<Vec3> = boxes.iter().map(|(a, b)| (*a + *b) * 0.5).collect();
        let mut bvh = Bvh {
            nodes: Vec::with_capacity(boxes.len() / 2 + 1),
            items: Vec::new(),
        };
        if boxes.is_empty() {
            return bvh;
        }
        bvh.nodes.push(Node {
            lo: Vec3::ZERO,
            hi: Vec3::ZERO,
            first: 0,
            count: 0,
        });
        // (node, range start, range end)
        let mut stack = vec![(0usize, 0usize, items.len())];
        while let Some((node, s, e)) = stack.pop() {
            let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            let (mut clo, mut chi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            for &i in &items[s..e] {
                let (a, b) = boxes[i as usize];
                lo = lo.min(a);
                hi = hi.max(b);
                clo = clo.min(centres[i as usize]);
                chi = chi.max(centres[i as usize]);
            }
            bvh.nodes[node].lo = lo;
            bvh.nodes[node].hi = hi;
            if e - s <= LEAF {
                bvh.nodes[node].first = s as u32;
                bvh.nodes[node].count = (e - s) as u32;
                continue;
            }
            let ext = chi - clo;
            let axis = if ext.x >= ext.y && ext.x >= ext.z {
                0
            } else if ext.y >= ext.z {
                1
            } else {
                2
            };
            let mid = (s + e) / 2;
            items[s..e].select_nth_unstable_by(mid - s, |&a, &b| {
                centres[a as usize][axis]
                    .total_cmp(&centres[b as usize][axis])
                    .then(a.cmp(&b))
            });
            let left = bvh.nodes.len();
            let blank = Node {
                lo: Vec3::ZERO,
                hi: Vec3::ZERO,
                first: 0,
                count: 0,
            };
            bvh.nodes.push(blank);
            bvh.nodes.push(blank);
            bvh.nodes[node].first = left as u32;
            stack.push((left, s, mid));
            stack.push((left + 1, mid, e));
        }
        bvh.items = items;
        bvh
    }

    /// Is the tree empty?
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The item nearest to `p`: `dist(item)` returns the squared distance
    /// and a payload. Ties go to the lower item index.
    pub fn closest<T>(
        &self,
        p: Vec3,
        mut dist: impl FnMut(u32) -> (f64, T),
    ) -> Option<(u32, f64, T)> {
        if self.nodes.is_empty() {
            return None;
        }
        let box_d2 = |n: &Node| {
            let d = (n.lo - p).max(p - n.hi).max(Vec3::ZERO);
            d.length_squared()
        };
        let mut best: Option<(u32, f64, T)> = None;
        let mut best_d2 = f64::INFINITY;
        let mut stack: Vec<(u32, f64)> = Vec::with_capacity(64);
        stack.push((0, box_d2(&self.nodes[0])));
        while let Some((ni, d2)) = stack.pop() {
            if d2 > best_d2 {
                continue;
            }
            let n = self.nodes[ni as usize];
            if n.count > 0 {
                for &i in &self.items[n.first as usize..(n.first + n.count) as usize] {
                    let (d, payload) = dist(i);
                    let better = match &best {
                        None => true,
                        Some((bi, bd, _)) => d < *bd || d == *bd && i < *bi,
                    };
                    if better {
                        best_d2 = d;
                        best = Some((i, d, payload));
                    }
                }
            } else {
                let (a, b) = (n.first, n.first + 1);
                let (da, db) = (
                    box_d2(&self.nodes[a as usize]),
                    box_d2(&self.nodes[b as usize]),
                );
                // Nearer child on top.
                if da <= db {
                    stack.push((b, db));
                    stack.push((a, da));
                } else {
                    stack.push((a, da));
                    stack.push((b, db));
                }
            }
        }
        best
    }
}

/// The point of triangle `abc` nearest to `p` and its barycentric
/// coordinates (Ericson, "Real-Time Collision Detection", 5.1.5).
pub(crate) fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

/// The point of segment `ab` nearest to `p` and its parameter in [0, 1].
pub(crate) fn closest_on_segment(p: Vec3, a: Vec3, b: Vec3) -> (Vec3, f64) {
    let d = b - a;
    let l2 = d.length_squared();
    let t = if l2 > 0.0 {
        ((p - a).dot(d) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + d * t, t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Lcg, icosphere};

    #[test]
    fn closest_triangle_matches_brute_force() {
        let m = icosphere(5.0, 3);
        let tris: Vec<[Vec3; 3]> = (0..m.triangle_count()).map(|t| m.corners(t)).collect();
        let boxes: Vec<_> = tris
            .iter()
            .map(|t| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2])))
            .collect();
        let bvh = Bvh::new(&boxes);
        let mut rng = Lcg(11);
        for _ in 0..200 {
            let p = Vec3::new(rng.next_f64(), rng.next_f64(), rng.next_f64()) * 16.0 - 8.0;
            let d = |i: u32| {
                let t = tris[i as usize];
                let (q, _) = closest_on_triangle(p, t[0], t[1], t[2]);
                ((q - p).length_squared(), q)
            };
            let (_, bd, _) = bvh.closest(p, d).unwrap();
            let brute = (0..tris.len() as u32)
                .map(|i| d(i).0)
                .fold(f64::INFINITY, f64::min);
            assert!((bd - brute).abs() < 1e-12, "{bd} vs {brute}");
        }
    }

    #[test]
    fn barycentrics_rebuild_the_closest_point() {
        let (a, b, c) = (Vec3::ZERO, Vec3::X * 2.0, Vec3::Y * 3.0);
        for p in [
            Vec3::new(0.5, 0.5, 1.0),
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(3.0, 0.5, 0.0),
            Vec3::new(1.5, 2.5, -2.0),
        ] {
            let (q, w) = closest_on_triangle(p, a, b, c);
            assert!((a * w[0] + b * w[1] + c * w[2] - q).length() < 1e-12);
            assert!(w.iter().all(|&x| x >= -1e-12) && (w.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        }
    }
}
