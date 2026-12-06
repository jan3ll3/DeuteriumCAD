//! A path tracer for photographic renders on the CPU: physically based
//! materials (GGX microfacet specular with Schlick Fresnel over a
//! Lambertian base, metallic/roughness like the viewport), a sky with a sun
//! sampled directly for soft shadows, an optional ground that catches
//! shadows, and a filmic tone curve. Each pixel draws its own random
//! numbers from its coordinates, so the image is the same on any number of
//! threads.

use crate::{Image, View};
use cad_brep::tess::BodyMesh;
use cad_math::{Point3, Vec3};
use rayon::prelude::*;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A surface's look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Base colour (linear 0..1).
    pub color: [f32; 3],
    /// 0 dielectric, 1 metal.
    pub metallic: f32,
    /// Microfacet roughness.
    pub roughness: f32,
    /// 1 opaque; less lets light pass straight through.
    pub opacity: f32,
}

/// Something to render.
pub struct TraceItem<'a> {
    /// Triangles.
    pub mesh: &'a BodyMesh,
    /// Its material.
    pub material: Material,
}

/// Render settings.
#[derive(Clone, Copy, Debug)]
pub struct TraceOptions {
    /// Size in pixels.
    pub width: usize,
    /// Size in pixels.
    pub height: usize,
    /// Viewing direction.
    pub view: View,
    /// Vertical field of view, degrees.
    pub fov: f64,
    /// Samples per pixel.
    pub samples: usize,
    /// Bounces per path.
    pub bounces: usize,
    /// A ground plane under the bodies that catches shadows.
    pub ground: bool,
    /// Direction the sunlight comes from.
    pub sun: Vec3,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            width: 800,
            height: 600,
            view: View::home(),
            fov: 30.0,
            samples: 64,
            bounces: 4,
            ground: true,
            sun: Vec3::new(0.4, -0.3, 0.85).normalize(),
        }
    }
}

struct Tri {
    p: [Point3; 3],
    n: [Vec3; 3],
    item: u32,
}

#[derive(Clone, Copy)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    /// Leaf: first triangle and count; inner: left child (right is
    /// `left + 1`) and 0.
    first: u32,
    count: u32,
}

struct Scene {
    tris: Vec<Tri>,
    nodes: Vec<Node>,
    mats: Vec<Material>,
}

impl Scene {
    fn build(items: &[TraceItem]) -> Self {
        let mut tris = Vec::new();
        for (k, it) in items.iter().enumerate() {
            for f in &it.mesh.faces {
                for t in f.indices.as_chunks::<3>().0 {
                    let p = [0, 1, 2].map(|i| f.positions[t[i] as usize]);
                    let face_n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                    let n = [0, 1, 2].map(|i| {
                        f.normals
                            .get(t[i] as usize)
                            .copied()
                            .filter(|n| n.length_squared() > 0.5)
                            .unwrap_or(face_n)
                    });
                    tris.push(Tri {
                        p,
                        n,
                        item: k as u32,
                    });
                }
            }
        }
        let mut nodes = Vec::with_capacity(tris.len() / 2 + 1);
        if !tris.is_empty() {
            nodes.push(Node {
                lo: Vec3::ZERO,
                hi: Vec3::ZERO,
                first: 0,
                count: 0,
            });
            let n = tris.len();
            Self::split(&mut tris, &mut nodes, 0, 0, n);
        }
        Scene {
            tris,
            nodes,
            mats: items.iter().map(|i| i.material).collect(),
        }
    }

    fn bounds(tris: &[Tri]) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f64::INFINITY);
        let mut hi = Vec3::splat(f64::NEG_INFINITY);
        for t in tris {
            for p in t.p {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        (lo, hi)
    }

    fn split(tris: &mut [Tri], nodes: &mut Vec<Node>, at: usize, start: usize, end: usize) {
        let (lo, hi) = Self::bounds(&tris[start..end]);
        if end - start <= 4 {
            nodes[at] = Node {
                lo,
                hi,
                first: start as u32,
                count: (end - start) as u32,
            };
            return;
        }
        let ext = hi - lo;
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let key = |t: &Tri| (t.p[0][axis] + t.p[1][axis] + t.p[2][axis]) / 3.0;
        let mid = (start + end) / 2;
        tris[start..end].select_nth_unstable_by(mid - start, |a, b| key(a).total_cmp(&key(b)));
        let left = nodes.len();
        nodes.push(Node {
            lo: Vec3::ZERO,
            hi: Vec3::ZERO,
            first: 0,
            count: 0,
        });
        nodes.push(Node {
            lo: Vec3::ZERO,
            hi: Vec3::ZERO,
            first: 0,
            count: 0,
        });
        nodes[at] = Node {
            lo,
            hi,
            first: left as u32,
            count: 0,
        };
        Self::split(tris, nodes, left, start, mid);
        Self::split(tris, nodes, left + 1, mid, end);
    }

    /// Nearest hit: distance, triangle, barycentrics.
    fn hit(&self, o: Point3, d: Vec3, tmax: f64) -> Option<(f64, usize, f64, f64)> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = Vec3::new(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let slab = |n: &Node, best: f64| -> bool {
            let t0 = (n.lo - o) * inv;
            let t1 = (n.hi - o) * inv;
            let tmin = t0.min(t1).max_element().max(0.0);
            let tmax = t0.max(t1).min_element().min(best);
            tmin <= tmax
        };
        let mut best: Option<(f64, usize, f64, f64)> = None;
        let mut limit = tmax;
        let mut stack = [0u32; 64];
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let n = self.nodes[stack[sp] as usize];
            if !slab(&n, limit) {
                continue;
            }
            if n.count > 0 {
                for i in n.first as usize..(n.first + n.count) as usize {
                    if let Some((t, u, v)) = intersect(&self.tris[i], o, d)
                        && t < limit
                    {
                        limit = t;
                        best = Some((t, i, u, v));
                    }
                }
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.first;
                stack[sp + 1] = n.first + 1;
                sp += 2;
            }
        }
        best
    }
}

/// Möller–Trumbore.
fn intersect(t: &Tri, o: Point3, d: Vec3) -> Option<(f64, f64, f64)> {
    let e1 = t.p[1] - t.p[0];
    let e2 = t.p[2] - t.p[0];
    let pv = d.cross(e2);
    let det = e1.dot(pv);
    if det.abs() < 1e-14 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = o - t.p[0];
    let u = tv.dot(pv) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qv = tv.cross(e1);
    let v = d.dot(qv) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let dist = e2.dot(qv) * inv;
    (dist > 1e-7).then_some((dist, u, v))
}

/// A pixel of a render in progress: the sum of its samples and its random
/// stream.
struct Pixel {
    acc: [f32; 3],
    rng: Rng,
}

/// A small deterministic random number stream.
struct Rng(u64);

impl Rng {
    fn new(a: u64, b: u64) -> Self {
        let mut r =
            Rng(a.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ b.wrapping_mul(0xbf58_476d_1ce4_e5b9));
        r.next();
        r
    }
    fn next(&mut self) -> f64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn basis(n: Vec3) -> (Vec3, Vec3) {
    let a = n.any_orthonormal_vector();
    (a, n.cross(a))
}

fn sky(d: Vec3, sun: Vec3) -> Vec3 {
    let h = d.z;
    let base = if h >= 0.0 {
        Vec3::new(0.85, 0.89, 0.95).lerp(Vec3::new(0.35, 0.55, 0.9), h.powf(0.5))
    } else {
        Vec3::new(0.5, 0.48, 0.45).lerp(Vec3::new(0.25, 0.24, 0.22), (-h).powf(0.5))
    };
    // A soft glow round the sun (the sun itself is sampled directly).
    base * 0.9 + Vec3::splat(0.6) * d.dot(sun).max(0.0).powi(64)
}

const SUN_RADIANCE: f64 = 2.8;
const SUN_COS: f64 = 0.9995;

fn lum(c: Vec3) -> f64 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

fn v3(c: [f32; 3]) -> Vec3 {
    Vec3::new(c[0] as f64, c[1] as f64, c[2] as f64)
}

/// Lets a render be watched and stopped from another thread: the thread
/// that renders holds a reference, so does the one that shows a progress
/// bar or cancels.
#[derive(Debug, Default)]
pub struct Control {
    cancelled: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}

impl Control {
    /// A control for a render that has not started.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the render to stop. It does so within a pixel's work and
    /// returns without a picture.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Has the render been asked to stop?
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// How much of the work is done, 0 to 1 (0 until the render has set up
    /// its scene).
    pub fn progress(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        (self.done.load(Ordering::Relaxed) as f64 / total as f64).min(1.0) as f32
    }
}

/// Splits `total` samples per pixel into passes of doubling size (1, 2, 4,
/// 8 … and what is left), so a progressive render shows a rough picture
/// at once and refines it.
pub fn pass_schedule(total: usize) -> Vec<usize> {
    let total = total.max(1);
    let mut passes = Vec::new();
    let (mut taken, mut step) = (0, 1);
    while taken < total {
        let n = step.min(total - taken);
        passes.push(n);
        taken += n;
        step *= 2;
    }
    passes
}

/// Renders the items in one pass of `o.samples` samples per pixel.
pub fn path_trace(items: &[TraceItem], o: &TraceOptions) -> Image {
    let mut image = None;
    path_trace_progressive(items, o, &[o.samples.max(1)], &Control::new(), |img, _| {
        image = Some(img)
    });
    image.expect("a render nobody cancels finishes")
}

/// Renders the items in passes of `passes[i]` samples per pixel (see
/// [`pass_schedule`]; `o.samples` is not used). After each pass
/// `on_pass` gets the picture so far and the samples per pixel it holds;
/// the last picture is the one [`path_trace`] gives for the same total.
/// Returns false when `control` cancelled the render before the last pass
/// (the pictures already given stand). The pixels do not depend on the
/// number of threads or on how the samples are split into passes.
pub fn path_trace_progressive(
    items: &[TraceItem],
    o: &TraceOptions,
    passes: &[usize],
    control: &Control,
    mut on_pass: impl FnMut(Image, usize),
) -> bool {
    let scene = Scene::build(items);
    let (lo, hi) = if scene.tris.is_empty() {
        (Vec3::splat(-1.0), Vec3::splat(1.0))
    } else {
        Scene::bounds(&scene.tris)
    };
    let centre = (lo + hi) * 0.5;
    let radius = ((hi - lo).length() * 0.5).max(1e-6);
    let fwd = o.view.forward.normalize();
    let right = fwd.cross(o.view.up).normalize_or(Vec3::X);
    let up = right.cross(fwd);
    let half = (o.fov.to_radians() * 0.5).tan();
    let aspect = o.width as f64 / o.height.max(1) as f64;
    // Back off until every vertex is in the frame, then centre the
    // projected extent and fit again.
    let fit_from = |centre: Vec3| -> (f64, f64, f64) {
        let mut fit: f64 = 0.0;
        for t in &scene.tris {
            for p in t.p {
                let c = p - centre;
                let (x, y, z) = (c.dot(right), c.dot(up), c.dot(fwd));
                fit = fit
                    .max(x.abs() / (half * aspect) - z)
                    .max(y.abs() / half - z);
            }
        }
        let fit = fit.max(radius * 0.5);
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for t in &scene.tris {
            for p in t.p {
                let c = p - centre;
                let d = (fit + c.dot(fwd)).max(1e-9);
                let (x, y) = (c.dot(right) / d, c.dot(up) / d);
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
        (fit, 0.5 * (x0 + x1) * fit, 0.5 * (y0 + y1) * fit)
    };
    let (_, dx, dy) = fit_from(centre);
    let centre = centre + right * dx + up * dy;
    let (fit, _, _) = fit_from(centre);
    let fit = fit * 1.18;
    let eye = centre - fwd * fit;
    let ground_z = lo.z;
    let sun = o.sun.normalize();
    let shade = |mut org: Point3, mut dir: Vec3, rng: &mut Rng| -> Vec3 {
        let mut through = Vec3::ONE;
        let mut col = Vec3::ZERO;
        for bounce in 0..=o.bounces {
            let hit = scene.hit(org, dir, f64::INFINITY);
            let ground_t = if o.ground && dir.z < -1e-9 {
                Some((ground_z - org.z) / dir.z).filter(|t| *t > 1e-6)
            } else {
                None
            };
            let (p, n, mat) = match (hit, ground_t) {
                (Some((t, i, u, v)), g) if g.is_none_or(|gt| t < gt) => {
                    let tri = &scene.tris[i];
                    let mut n = (tri.n[0] * (1.0 - u - v) + tri.n[1] * u + tri.n[2] * v)
                        .normalize_or_zero();
                    let face_n = (tri.p[1] - tri.p[0]).cross(tri.p[2] - tri.p[0]);
                    if n.dot(face_n) < 0.0 {
                        n = -n;
                    }
                    if n.dot(dir) > 0.0 {
                        n = -n;
                    }
                    (org + dir * t, n, scene.mats[tri.item as usize])
                }
                (_, Some(gt)) => (
                    org + dir * gt,
                    Vec3::Z,
                    Material {
                        color: [0.42, 0.42, 0.41],
                        metallic: 0.0,
                        roughness: 0.9,
                        opacity: 1.0,
                    },
                ),
                _ => {
                    let mut c = sky(dir, sun);
                    if bounce == 0 || dir.dot(sun) > SUN_COS {
                        // Seen straight on: the sun disc only for camera rays.
                        if bounce == 0 && dir.dot(sun) > SUN_COS {
                            c += Vec3::splat(SUN_RADIANCE * 4.0);
                        }
                    }
                    col += through * c;
                    break;
                }
            };
            // Transparency: pass straight through.
            if mat.opacity < 1.0 && rng.next() > mat.opacity as f64 {
                org = p + dir * 1e-4;
                continue;
            }
            let base = v3(mat.color);
            let metal = mat.metallic as f64;
            let rough = (mat.roughness as f64).clamp(0.04, 1.0);
            let v = -dir;
            let f0 = Vec3::splat(0.04).lerp(base, metal);
            let nv = n.dot(v).max(1e-4);
            let fres = f0 + (Vec3::ONE - f0) * (1.0 - nv).powi(5);
            let diffuse = base * (1.0 - metal);
            let p_spec = if metal > 0.5 {
                1.0
            } else {
                lum(fres).clamp(0.1, 0.9)
            };
            let org_off = p + n * 1e-4 * radius.max(1.0);
            // Sun, sampled directly, for the diffuse part.
            if metal < 1.0 && n.dot(sun) > 0.0 {
                let (a, b) = basis(sun);
                let (r1, r2) = (rng.next(), rng.next());
                let spread = (1.0 - SUN_COS) * 2.0;
                let s = (sun + a * ((r1 - 0.5) * spread.sqrt()) + b * ((r2 - 0.5) * spread.sqrt()))
                    .normalize();
                let shadowed = scene.hit(org_off, s, f64::INFINITY).is_some();
                if !shadowed {
                    col += through * diffuse * (SUN_RADIANCE * n.dot(s) * (1.0 - p_spec).max(0.1));
                }
            }
            if bounce == o.bounces {
                break;
            }
            let (t, b) = basis(n);
            if rng.next() < p_spec {
                // GGX: sample a half vector.
                let a2 = rough.powi(4);
                let (u1, u2) = (rng.next(), rng.next());
                let cos_t = ((1.0 - u1) / (1.0 + (a2 - 1.0) * u1)).sqrt();
                let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
                let phi = 2.0 * PI * u2;
                let h = (t * (sin_t * phi.cos()) + b * (sin_t * phi.sin()) + n * cos_t).normalize();
                let l = h * (2.0 * v.dot(h)) - v;
                let nl = n.dot(l);
                if nl <= 0.0 {
                    break;
                }
                let vh = v.dot(h).max(1e-4);
                let nh = n.dot(h).max(1e-4);
                let k = rough * rough / 2.0;
                let g = (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k));
                let f = f0 + (Vec3::ONE - f0) * (1.0 - vh).powi(5);
                through *= f * (g * vh / (nh * nv)) / p_spec;
                dir = l;
            } else {
                // Cosine-weighted diffuse.
                let (u1, u2) = (rng.next(), rng.next());
                let r = u1.sqrt();
                let phi = 2.0 * PI * u2;
                dir =
                    (t * (r * phi.cos()) + b * (r * phi.sin()) + n * (1.0 - u1).sqrt()).normalize();
                through *= diffuse / (1.0 - p_spec);
            }
            org = org_off;
            // Russian roulette after a few bounces.
            if bounce >= 2 {
                let q = lum(through).clamp(0.05, 1.0);
                if rng.next() > q {
                    break;
                }
                through /= q;
            }
        }
        col
    };
    let (w, h) = (o.width.max(1), o.height.max(1));
    let passes: Vec<usize> = passes.iter().copied().filter(|n| *n > 0).collect();
    let passes = if passes.is_empty() { vec![1] } else { passes };
    control.done.store(0, Ordering::Relaxed);
    control.total.store(
        passes.iter().sum::<usize>() as u64 * (w * h) as u64,
        Ordering::Relaxed,
    );
    // Every pixel keeps its own random stream across the passes, so the
    // picture after the last pass is the one a single pass of all the
    // samples would give, whatever the schedule and the thread count.
    let mut px: Vec<Pixel> = (0..w * h)
        .into_par_iter()
        .map(|i| Pixel {
            acc: [0.0; 3],
            rng: Rng::new((i % w) as u64 + 1, (i / w) as u64 + 7),
        })
        .collect();
    let mut taken = 0usize;
    for n in passes {
        if control.is_cancelled() {
            return false;
        }
        px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, p) in row.iter_mut().enumerate() {
                if control.is_cancelled() {
                    return;
                }
                for _ in 0..n {
                    let sx = ((x as f64 + p.rng.next()) / w as f64 * 2.0 - 1.0) * half * aspect;
                    let sy = (1.0 - (y as f64 + p.rng.next()) / h as f64 * 2.0) * half;
                    let d = (fwd + right * sx + up * sy).normalize();
                    let c = shade(eye, d, &mut p.rng);
                    p.acc[0] += c.x as f32;
                    p.acc[1] += c.y as f32;
                    p.acc[2] += c.z as f32;
                }
            }
            control.done.fetch_add((w * n) as u64, Ordering::Relaxed);
        });
        if control.is_cancelled() {
            return false;
        }
        taken += n;
        let mut rgba = vec![0u8; w * h * 4];
        rgba.par_chunks_mut(w * 4)
            .zip(px.par_chunks(w))
            .for_each(|(out, row)| {
                for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(row) {
                    let k = 1.0 / taken as f64;
                    for (ch, a) in p.acc.iter().enumerate() {
                        o[ch] = (tone(*a as f64 * k).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
                    }
                    o[3] = 255;
                }
            });
        on_pass(
            Image {
                width: w,
                height: h,
                rgba,
            },
            taken,
        );
    }
    true
}

/// Filmic tone curve (ACES fit) of a linear value; the caller applies the
/// gamma.
fn tone(x: f64) -> f64 {
    let x = x * 0.6;
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_brep::tess::tessellate;
    use cad_geom::TessTol;
    use cad_math::Tolerance;

    fn cube() -> BodyMesh {
        let b = cad_brep::primitives::box_body(
            Point3::ZERO,
            Point3::new(10.0, 10.0, 10.0),
            1,
            Tolerance::default(),
        )
        .unwrap();
        tessellate(&b, &TessTol::default())
    }

    fn material() -> Material {
        Material {
            color: [0.8, 0.2, 0.2],
            metallic: 0.0,
            roughness: 0.5,
            opacity: 1.0,
        }
    }

    fn options(samples: usize) -> TraceOptions {
        TraceOptions {
            width: 24,
            height: 16,
            samples,
            ..Default::default()
        }
    }

    #[test]
    fn passes_double_and_add_up() {
        assert_eq!(pass_schedule(96), vec![1, 2, 4, 8, 16, 32, 33]);
        assert_eq!(pass_schedule(7), vec![1, 2, 4]);
        assert_eq!(pass_schedule(1), vec![1]);
        assert_eq!(pass_schedule(0), vec![1]);
        for total in 1..200 {
            assert_eq!(pass_schedule(total).iter().sum::<usize>(), total);
        }
    }

    #[test]
    fn a_progressive_render_ends_on_the_one_pass_picture() {
        let mesh = cube();
        let items = [TraceItem {
            mesh: &mesh,
            material: material(),
        }];
        let once = path_trace(&items, &options(7));
        let mut seen = Vec::new();
        let control = Control::new();
        let mut last = None;
        let finished = path_trace_progressive(
            &items,
            &options(0),
            &pass_schedule(7),
            &control,
            |img, taken| {
                seen.push(taken);
                last = Some(img);
            },
        );
        assert!(finished);
        assert_eq!(seen, vec![1, 3, 7]);
        assert_eq!(last.unwrap(), once);
        assert_eq!(control.progress(), 1.0);
        // The same on one thread as on many.
        let one = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap()
            .install(|| path_trace(&items, &options(7)));
        assert_eq!(one, once);
    }

    #[test]
    fn a_cancelled_render_stops_without_another_picture() {
        let mesh = cube();
        let items = [TraceItem {
            mesh: &mesh,
            material: material(),
        }];
        // Cancelled after the first picture: no second one.
        let control = Control::new();
        let mut pictures = 0;
        let finished =
            path_trace_progressive(&items, &options(0), &pass_schedule(64), &control, |_, _| {
                pictures += 1;
                control.cancel();
            });
        assert!(!finished);
        assert_eq!(pictures, 1);
        assert!(control.progress() < 1.0);
        // Cancelled before the start: nothing at all.
        let mut pictures = 0;
        let finished =
            path_trace_progressive(&items, &options(0), &pass_schedule(64), &control, |_, _| {
                pictures += 1;
            });
        assert!(!finished);
        assert_eq!(pictures, 0);
    }
}
