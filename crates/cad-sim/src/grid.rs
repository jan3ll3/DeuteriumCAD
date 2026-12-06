//! The voxel grid: a body's tessellation filled with cubic elements, and
//! the node sets that boundary conditions act on.

use crate::{SimError, SimResult};
use cad_math::{Point3, Vec3};
use serde::{Deserialize, Serialize};

/// A triangle in space.
pub type Tri = [Point3; 3];

/// A regular grid of cubic elements, some of them solid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    /// Corner of element `(0, 0, 0)`.
    pub origin: Point3,
    /// Element size per axis (the grid spans the body's box exactly).
    pub step: Vec3,
    /// Elements per direction.
    pub dims: [usize; 3],
    /// Solid flag per element, `e = i + nx (j + ny k)`.
    pub solid: Vec<bool>,
}

/// Local corner offsets of an element's nodes (the hexahedron's node
/// order: bottom face counter-clockwise, then the top face).
pub const CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [1, 1, 0],
    [0, 1, 0],
    [0, 0, 1],
    [1, 0, 1],
    [1, 1, 1],
    [0, 1, 1],
];

impl Grid {
    /// Fills a closed triangle mesh with elements: about `resolution`
    /// along the longest side. A column through each element centre is
    /// cast along z and filled between entering and leaving hits.
    pub fn voxelize(tris: &[Tri], resolution: usize) -> SimResult<Self> {
        if tris.is_empty() {
            return Err(SimError::Empty("the body has no faces".into()));
        }
        let (lo, hi) = bounds(tris);
        let mut g = Grid::over(lo, hi, resolution)?;
        g.solid = g.inside(tris);
        if g.solid_count() == 0 {
            return Err(SimError::Empty(
                "no elements inside the body: raise the resolution or check the body is closed"
                    .into(),
            ));
        }
        Ok(g)
    }

    /// A grid spanning the box `lo`..`hi` exactly with about `resolution`
    /// elements along its longest side; no element is solid yet.
    pub fn over(lo: Point3, hi: Point3, resolution: usize) -> SimResult<Self> {
        let resolution = resolution.clamp(4, 160);
        let size = hi - lo;
        let longest = size.max_element();
        if longest.is_nan() || longest <= 0.0 {
            return Err(SimError::Empty("the body has no extent".into()));
        }
        let target = longest / resolution as f64;
        let dims = [
            ((size.x / target).round() as usize).max(1),
            ((size.y / target).round() as usize).max(1),
            ((size.z / target).round() as usize).max(1),
        ];
        // Cells stretched to fit the box exactly (a cube's worth along a
        // flat direction).
        let fit = |len: f64, n: usize| if len > 1e-9 { len / n as f64 } else { target };
        let step = Vec3::new(
            fit(size.x, dims[0]),
            fit(size.y, dims[1]),
            fit(size.z, dims[2]),
        );
        Ok(Grid {
            origin: lo,
            step,
            dims,
            solid: vec![false; dims[0] * dims[1] * dims[2]],
        })
    }

    /// The elements whose centre lies inside a closed triangle mesh: a
    /// column through each element centre is cast along z and filled
    /// between entering and leaving hits.
    pub fn inside(&self, tris: &[Tri]) -> Vec<bool> {
        let (origin, step) = (self.origin, self.step);
        let h = self.h();
        let [nx, ny, nz] = self.dims;
        let mut solid = vec![false; nx * ny * nz];
        // Triangles binned by the columns their xy box covers.
        let mut bins: Vec<Vec<usize>> = vec![Vec::new(); nx * ny];
        for (ti, t) in tris.iter().enumerate() {
            let (a, b) = bounds(std::slice::from_ref(t));
            if b.x < origin.x || b.y < origin.y {
                continue;
            }
            let i0 = (((a.x - origin.x) / step.x - 0.5).floor().max(0.0)) as usize;
            let i1 = ((((b.x - origin.x) / step.x - 0.5).ceil()).max(0.0) as usize).min(nx - 1);
            let j0 = (((a.y - origin.y) / step.y - 0.5).floor().max(0.0)) as usize;
            let j1 = ((((b.y - origin.y) / step.y - 0.5).ceil()).max(0.0) as usize).min(ny - 1);
            for j in j0..=j1.max(j0).min(ny - 1) {
                for i in i0..=i1.max(i0).min(nx - 1) {
                    bins[i + nx * j].push(ti);
                }
            }
        }
        // A slightly irrational offset keeps rays off mesh edges.
        let jitter = Vec3::new(1.234_567e-7, 7.654_321e-8, 0.0) * h;
        for j in 0..ny {
            for i in 0..nx {
                let x = origin.x + (i as f64 + 0.5) * step.x + jitter.x;
                let y = origin.y + (j as f64 + 0.5) * step.y + jitter.y;
                let mut hits: Vec<f64> = bins[i + nx * j]
                    .iter()
                    .filter_map(|&ti| ray_z(&tris[ti], x, y))
                    .collect();
                hits.sort_by(f64::total_cmp);
                hits.dedup_by(|a, b| (*a - *b).abs() < 1e-9 * h);
                for pair in hits.as_chunks::<2>().0 {
                    let (z0, z1) = (pair[0], pair[1]);
                    for k in 0..nz {
                        let z = origin.z + (k as f64 + 0.5) * step.z;
                        if z > z0 && z < z1 {
                            solid[i + nx * (j + ny * k)] = true;
                        }
                    }
                }
            }
        }
        solid
    }

    /// The elements whose centre is within `tol` of any of the triangles.
    pub fn near(&self, tris: &[Tri], tol: f64) -> Vec<bool> {
        let mut mark = vec![false; self.element_count()];
        let [nx, ny, nz] = self.dims;
        for t in tris {
            let (a, b) = bounds(std::slice::from_ref(t));
            let lo = ((a - Vec3::splat(tol) - self.origin) / self.step - Vec3::splat(0.5))
                .floor()
                .max(Vec3::ZERO);
            let hi = (b + Vec3::splat(tol) - self.origin) / self.step;
            if hi.x < 0.0 || hi.y < 0.0 || hi.z < 0.0 {
                continue;
            }
            let (i0, j0, k0) = (lo.x as usize, lo.y as usize, lo.z as usize);
            let (i1, j1, k1) = (
                (hi.x as usize).min(nx - 1),
                (hi.y as usize).min(ny - 1),
                (hi.z as usize).min(nz - 1),
            );
            for k in k0..=k1 {
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let e = self.element(i, j, k);
                        if !mark[e] && point_triangle_distance(self.element_center(e), t) <= tol {
                            mark[e] = true;
                        }
                    }
                }
            }
        }
        mark
    }

    /// The largest element size.
    pub fn h(&self) -> f64 {
        self.step.max_element()
    }

    /// Volume of an element.
    pub fn element_volume(&self) -> f64 {
        self.step.x * self.step.y * self.step.z
    }

    /// Number of elements.
    pub fn element_count(&self) -> usize {
        self.dims[0] * self.dims[1] * self.dims[2]
    }

    /// Number of solid elements.
    pub fn solid_count(&self) -> usize {
        self.solid.iter().filter(|s| **s).count()
    }

    /// Number of nodes.
    pub fn node_count(&self) -> usize {
        (self.dims[0] + 1) * (self.dims[1] + 1) * (self.dims[2] + 1)
    }

    /// Node index of grid point `(i, j, k)`.
    pub fn node(&self, i: usize, j: usize, k: usize) -> usize {
        i + (self.dims[0] + 1) * (j + (self.dims[1] + 1) * k)
    }

    /// Grid point of a node.
    pub fn node_ijk(&self, n: usize) -> [usize; 3] {
        let (nx, ny) = (self.dims[0] + 1, self.dims[1] + 1);
        [n % nx, (n / nx) % ny, n / (nx * ny)]
    }

    /// Position of a node.
    pub fn node_pos(&self, n: usize) -> Point3 {
        let [i, j, k] = self.node_ijk(n);
        self.origin + Vec3::new(i as f64, j as f64, k as f64) * self.step
    }

    /// Element index of `(i, j, k)`.
    pub fn element(&self, i: usize, j: usize, k: usize) -> usize {
        i + self.dims[0] * (j + self.dims[1] * k)
    }

    /// Element grid position.
    pub fn element_ijk(&self, e: usize) -> [usize; 3] {
        let (nx, ny) = (self.dims[0], self.dims[1]);
        [e % nx, (e / nx) % ny, e / (nx * ny)]
    }

    /// The eight nodes of an element, in [`CORNERS`] order.
    pub fn element_nodes(&self, e: usize) -> [usize; 8] {
        let [i, j, k] = self.element_ijk(e);
        CORNERS.map(|c| self.node(i + c[0], j + c[1], k + c[2]))
    }

    /// Centre of an element.
    pub fn element_center(&self, e: usize) -> Point3 {
        let [i, j, k] = self.element_ijk(e);
        self.origin + (Vec3::new(i as f64, j as f64, k as f64) + Vec3::splat(0.5)) * self.step
    }

    /// The solid elements around a node with the node's local index in
    /// each: `(element, corner)`.
    pub fn node_elements(&self, n: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let [i, j, k] = self.node_ijk(n);
        CORNERS.iter().enumerate().filter_map(move |(a, c)| {
            // The element whose corner `a` is this node.
            let (ei, ej, ek) = (
                i.checked_sub(c[0])?,
                j.checked_sub(c[1])?,
                k.checked_sub(c[2])?,
            );
            if ei >= self.dims[0] || ej >= self.dims[1] || ek >= self.dims[2] {
                return None;
            }
            let e = self.element(ei, ej, ek);
            self.solid[e].then_some((e, a))
        })
    }

    /// Does a node belong to a solid element?
    pub fn node_active(&self, n: usize) -> bool {
        self.node_elements(n).next().is_some()
    }

    /// Is a node on the solid's surface (touches a solid and a void
    /// element, or the grid's outside)?
    pub fn node_on_surface(&self, n: usize) -> bool {
        let solid = self.node_elements(n).count();
        solid > 0 && solid < 8
    }

    /// Surface nodes within `tol` of any of the triangles.
    pub fn nodes_near(&self, tris: &[Tri], tol: f64) -> Vec<usize> {
        self.nodes_within(tris, tol, true)
    }

    /// Nodes of solid elements within `tol` of any of the triangles,
    /// inside the solid or on its surface (faces that end up buried, like
    /// a bolt hole filled by the design).
    pub fn active_nodes_near(&self, tris: &[Tri], tol: f64) -> Vec<usize> {
        self.nodes_within(tris, tol, false)
    }

    fn nodes_within(&self, tris: &[Tri], tol: f64, surface: bool) -> Vec<usize> {
        let mut mark = vec![false; self.node_count()];
        let [nx, ny, nz] = self.dims;
        for t in tris {
            let (mut a, mut b) = (
                Point3::splat(f64::INFINITY),
                Point3::splat(f64::NEG_INFINITY),
            );
            for p in t {
                a = a.min(*p);
                b = b.max(*p);
            }
            let lo = ((a - Vec3::splat(tol) - self.origin) / self.step)
                .floor()
                .max(Vec3::ZERO);
            let hi = ((b + Vec3::splat(tol) - self.origin) / self.step).ceil();
            let (i0, j0, k0) = (lo.x as usize, lo.y as usize, lo.z as usize);
            let (i1, j1, k1) = (
                (hi.x.max(0.0) as usize).min(nx),
                (hi.y.max(0.0) as usize).min(ny),
                (hi.z.max(0.0) as usize).min(nz),
            );
            for k in k0..=k1 {
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let n = self.node(i, j, k);
                        if mark[n] {
                            continue;
                        }
                        let p = self.node_pos(n);
                        let keep = if surface {
                            self.node_on_surface(n)
                        } else {
                            self.node_active(n)
                        };
                        if keep && point_triangle_distance(p, t) <= tol {
                            mark[n] = true;
                        }
                    }
                }
            }
        }
        mark.iter()
            .enumerate()
            .filter_map(|(n, m)| m.then_some(n))
            .collect()
    }

    /// The solid element nearest a point (for colouring a body's mesh
    /// from element values).
    pub fn nearest_solid(&self, p: Point3) -> Option<usize> {
        let f = (p - self.origin) / self.step;
        let clampi = |v: f64, n: usize| (v.floor().max(0.0) as usize).min(n - 1);
        let (ci, cj, ck) = (
            clampi(f.x, self.dims[0]),
            clampi(f.y, self.dims[1]),
            clampi(f.z, self.dims[2]),
        );
        for r in 0..4usize {
            let mut best: Option<(f64, usize)> = None;
            let rng = |c: usize, n: usize| c.saturating_sub(r)..=(c + r).min(n - 1);
            for k in rng(ck, self.dims[2]) {
                for j in rng(cj, self.dims[1]) {
                    for i in rng(ci, self.dims[0]) {
                        let e = self.element(i, j, k);
                        if self.solid[e] {
                            let d = self.element_center(e).distance(p);
                            if best.is_none_or(|(bd, _)| d < bd) {
                                best = Some((d, e));
                            }
                        }
                    }
                }
            }
            if let Some((_, e)) = best {
                return Some(e);
            }
        }
        None
    }
}

/// The bounding box of triangles.
pub fn bounds(tris: &[Tri]) -> (Point3, Point3) {
    let mut lo = Point3::splat(f64::INFINITY);
    let mut hi = Point3::splat(f64::NEG_INFINITY);
    for t in tris {
        for p in t {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
    }
    (lo, hi)
}

/// Where the vertical line through `(x, y)` meets a triangle, if it does.
fn ray_z(t: &Tri, x: f64, y: f64) -> Option<f64> {
    let [a, b, c] = *t;
    let d = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
    if d.abs() < 1e-300 {
        return None;
    }
    let u = ((x - a.x) * (c.y - a.y) - (c.x - a.x) * (y - a.y)) / d;
    let v = ((b.x - a.x) * (y - a.y) - (x - a.x) * (b.y - a.y)) / d;
    if u < 0.0 || v < 0.0 || u + v > 1.0 {
        return None;
    }
    Some(a.z + u * (b.z - a.z) + v * (c.z - a.z))
}

/// Distance from a point to a triangle.
pub fn point_triangle_distance(p: Point3, t: &Tri) -> f64 {
    let [a, b, c] = *t;
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    p.distance(a + ab * v + ac * w)
}
