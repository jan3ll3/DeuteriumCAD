//! Analytic surface fitting: the best plane, sphere, cylinder, cone or
//! torus through a set of oriented point samples.
//!
//! This is the core of mesh to CAD conversion (face groups by the Accurate
//! method and the Hybrid conversion, `docs/behaviour/mesh-to-cad.md`):
//! a face group's triangles become samples (centroid, normal, area) and each
//! group gets the simplest analytic surface that stays within tolerance.
//!
//! Every fit follows the same pattern:
//!
//! 1. **Initial estimate from the normals.** A cylinder's axis is the
//!    direction most perpendicular to all normals (smallest eigenvector of
//!    the normal covariance); a sphere's centre is the point nearest to all
//!    normal lines; a cone's or torus's axis is the line that meets all
//!    normal lines (every normal of a surface of revolution crosses its
//!    axis), found as a linear line complex in Plücker coordinates; the
//!    profile (radius, half angle, tube) then follows from a 2D fit in the
//!    meridian plane.
//! 2. **Levenberg-Marquardt refinement** of the true geometric distance
//!    (not an algebraic one), first on a deterministic subsample, then on
//!    all samples.
//! 3. **Deviation statistics** with [`Surface::distance`], so `rms`, `mean`
//!    and `max` are geometric distances to the returned surface.
//!
//! Degenerate input (too few samples, coincident or collinear points,
//! normals that do not determine the model) gives `None` rather than a
//! meaningless surface. Results are deterministic: sums are accumulated in
//! fixed chunks (in parallel) and combined in order, so they do not depend
//! on the thread count; no randomness is used.

use crate::surface::{Surface, SurfaceKind};
use cad_math::{Frame, Point3, Vec2, Vec3};
use rayon::prelude::*;
use std::borrow::Cow;

/// An oriented sample: a point on the surface, the surface normal there and
/// a weight (for mesh triangles, the triangle area).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FitSample {
    /// Point on the surface.
    pub point: Point3,
    /// Surface normal at the point (need not be unit length; a zero normal
    /// only counts for the distance, not for the initial estimates).
    pub normal: Vec3,
    /// Non-negative weight.
    pub weight: f64,
}

impl FitSample {
    /// Sample with weight 1.
    pub fn new(point: Point3, normal: Vec3) -> Self {
        Self {
            point,
            normal,
            weight: 1.0,
        }
    }

    /// Sample with a weight (for example a triangle's area).
    pub fn weighted(point: Point3, normal: Vec3, weight: f64) -> Self {
        Self {
            point,
            normal,
            weight,
        }
    }
}

/// A fitted analytic surface and its deviation from the samples.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceFit {
    /// The fitted surface (plane, sphere, cylinder, cone or torus).
    pub surface: Surface,
    /// Its kind.
    pub kind: SurfaceKind,
    /// Weighted root mean square distance of the samples to the surface.
    pub rms: f64,
    /// Weighted mean distance.
    pub mean: f64,
    /// Largest distance of any sample.
    pub max: f64,
    /// True when the sample normals mostly point against the surface's
    /// geometric normal (a hole for a cylinder, the inside of a sphere): a
    /// face on this surface needs the reversed orientation.
    pub reversed: bool,
}

/// Settings of [`fit_best_with`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FitOptions {
    /// Deviation tolerance (mm).
    pub tol: f64,
    /// Fraction of samples that must lie within `tol`: 1 checks the maximum
    /// deviation, 0.95 ignores the worst 5 % (scan data with outliers).
    pub quantile: f64,
}

impl FitOptions {
    /// Every sample within `tol`.
    pub fn new(tol: f64) -> Self {
        Self { tol, quantile: 1.0 }
    }
}

/// The analytic kinds in order of simplicity (number of parameters), the
/// order in which [`fit_best`] tries them.
pub const FIT_ORDER: [SurfaceKind; 5] = [
    SurfaceKind::Plane,
    SurfaceKind::Sphere,
    SurfaceKind::Cylinder,
    SurfaceKind::Cone,
    SurfaceKind::Torus,
];

/// Best plane (total least squares).
pub fn fit_plane(samples: &[FitSample]) -> Option<SurfaceFit> {
    fit_kind(samples, SurfaceKind::Plane)
}

/// Best sphere.
pub fn fit_sphere(samples: &[FitSample]) -> Option<SurfaceFit> {
    fit_kind(samples, SurfaceKind::Sphere)
}

/// Best cylinder.
pub fn fit_cylinder(samples: &[FitSample]) -> Option<SurfaceFit> {
    fit_kind(samples, SurfaceKind::Cylinder)
}

/// Best cone.
pub fn fit_cone(samples: &[FitSample]) -> Option<SurfaceFit> {
    fit_kind(samples, SurfaceKind::Cone)
}

/// Best torus.
pub fn fit_torus(samples: &[FitSample]) -> Option<SurfaceFit> {
    fit_kind(samples, SurfaceKind::Torus)
}

/// Best surface of one kind (`None` for [`SurfaceKind::BSpline`], for
/// degenerate input, or when the model does not converge to a valid
/// surface).
pub fn fit_kind(samples: &[FitSample], kind: SurfaceKind) -> Option<SurfaceFit> {
    let prep = Prep::new(samples)?;
    fit_prepped(&prep, kind)
}

/// Every analytic kind that fits, in [`FIT_ORDER`].
pub fn fit_all(samples: &[FitSample]) -> Vec<SurfaceFit> {
    let Some(prep) = Prep::new(samples) else {
        return Vec::new();
    };
    FIT_ORDER
        .iter()
        .filter_map(|&k| fit_prepped(&prep, k))
        .collect()
}

/// The simplest analytic surface whose maximum deviation is within `tol`:
/// a plane wins over a huge cylinder, a sphere over a torus with a zero
/// tube offset, a cylinder over a cone with a tiny angle.
pub fn fit_best(samples: &[FitSample], tol: f64) -> Option<SurfaceFit> {
    fit_best_with(samples, &FitOptions::new(tol))
}

/// [`fit_best`] with a quantile criterion.
pub fn fit_best_with(samples: &[FitSample], opts: &FitOptions) -> Option<SurfaceFit> {
    let mut prep = Prep::new(samples)?;
    if opts.quantile >= 1.0 {
        // The maximum is at least the RMS: a model far off on the
        // subsample cannot pass after the full refinement.
        prep.reject_rms = 2.0 * opts.tol;
    }
    for kind in FIT_ORDER {
        let Some(fit) = fit_prepped(&prep, kind) else {
            continue;
        };
        let dev = if opts.quantile >= 1.0 {
            fit.max
        } else {
            deviation_quantile(&fit.surface, samples, opts.quantile)
        };
        if dev <= opts.tol {
            return Some(fit);
        }
    }
    None
}

/// The `q`-quantile (0..=1) of the sample distances to `surface`
/// (unweighted; `q = 1` is the maximum).
pub fn deviation_quantile(surface: &Surface, samples: &[FitSample], q: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut d: Vec<f64> = if samples.len() > CHUNK {
        samples
            .par_iter()
            .map(|s| surface.distance(s.point))
            .collect()
    } else {
        samples.iter().map(|s| surface.distance(s.point)).collect()
    };
    let k = ((q.clamp(0.0, 1.0) * (d.len() - 1) as f64).ceil() as usize).min(d.len() - 1);
    *d.select_nth_unstable_by(k, f64::total_cmp).1
}

// ---------------------------------------------------------------------------
// Shared preparation
// ---------------------------------------------------------------------------

/// Samples per chunk of a parallel sum (fixed so sums are deterministic).
const CHUNK: usize = 4096;
/// Size of the subsample used for initial estimates and the first
/// refinement.
const SEED_SAMPLES: usize = 4096;
/// Radii beyond this multiple of the patch size are treated as degenerate
/// (a plane fits better).
const MAX_RADIUS_RATIO: f64 = 1e5;

/// Sums `f` over the samples in fixed chunks (in parallel) and combines the
/// chunk results in order, so the result does not depend on thread count.
fn fold_chunks<T, Z, F, C>(samples: &[FitSample], zero: Z, f: F, combine: C) -> T
where
    T: Send,
    Z: Fn() -> T + Sync,
    F: Fn(&mut T, &FitSample) + Sync,
    C: Fn(&mut T, &T),
{
    let run = |chunk: &[FitSample]| {
        let mut t = zero();
        for s in chunk {
            f(&mut t, s);
        }
        t
    };
    if samples.len() <= CHUNK {
        return run(samples);
    }
    let parts: Vec<T> = samples.par_chunks(CHUNK).map(run).collect();
    let mut it = parts.into_iter();
    let mut acc = it.next().unwrap_or_else(&zero);
    for p in it {
        combine(&mut acc, &p);
    }
    acc
}

fn add_arr<const K: usize>(a: &mut [f64; K], b: &[f64; K]) {
    for i in 0..K {
        a[i] += b[i];
    }
}

/// Weighted sums over the samples' points.
struct Prep<'a> {
    samples: &'a [FitSample],
    /// Deterministic subsample for seeds (all samples when few).
    sub: Cow<'a, [FitSample]>,
    /// Total weight of the samples and of the subsample.
    weight: f64,
    sub_weight: f64,
    centroid: Point3,
    /// RMS distance of the samples to the centroid.
    scale: f64,
    /// Point covariance eigenvectors (ascending eigenvalues).
    evec: [Vec3; 3],
    /// A model whose RMS on the subsample exceeds this is abandoned before
    /// the full refinement ([`fit_best`] sets it from the tolerance).
    reject_rms: f64,
}

impl<'a> Prep<'a> {
    fn new(samples: &'a [FitSample]) -> Option<Self> {
        if samples.len() < 3 {
            return None;
        }
        let ok = samples.iter().all(|s| {
            s.point.is_finite() && s.normal.is_finite() && s.weight.is_finite() && s.weight >= 0.0
        });
        if !ok {
            return None;
        }
        let m = fold_chunks(
            samples,
            || [0.0; 4],
            |a, s| {
                a[0] += s.weight;
                a[1] += s.weight * s.point.x;
                a[2] += s.weight * s.point.y;
                a[3] += s.weight * s.point.z;
            },
            add_arr,
        );
        if m[0] <= 0.0 || !m[0].is_finite() {
            return None;
        }
        let w = m[0];
        let centroid = Vec3::new(m[1], m[2], m[3]) / w;
        let c = fold_chunks(
            samples,
            || [0.0; 6],
            |a, s| {
                let d = s.point - centroid;
                let w = s.weight;
                a[0] += w * d.x * d.x;
                a[1] += w * d.x * d.y;
                a[2] += w * d.x * d.z;
                a[3] += w * d.y * d.y;
                a[4] += w * d.y * d.z;
                a[5] += w * d.z * d.z;
            },
            add_arr,
        );
        let cov = sym3(&c).map(|r| r.map(|v| v / w));
        let (eval, ev) = jacobi_eigen(cov);
        let evec = ev.map(|v| Vec3::new(v[0], v[1], v[2]));
        let scale = (eval[0] + eval[1] + eval[2]).max(0.0).sqrt();
        // Coincident or collinear points determine no surface.
        if (scale.is_nan() || scale <= 0.0) || eval[1] <= 1e-12 * eval[2] {
            return None;
        }
        let mut sub = Cow::Borrowed(samples);
        let mut sub_weight = w;
        if samples.len() > SEED_SAMPLES {
            let stride = samples.len().div_ceil(SEED_SAMPLES);
            let picked: Vec<FitSample> = samples.iter().step_by(stride).copied().collect();
            let pw: f64 = picked.iter().map(|s| s.weight).sum();
            if pw > 0.0 {
                sub = Cow::Owned(picked);
                sub_weight = pw;
            }
        }
        Some(Self {
            samples,
            sub,
            weight: w,
            sub_weight,
            centroid,
            scale,
            evec,
            reject_rms: f64::INFINITY,
        })
    }

    /// Scaled local coordinates of a point.
    fn local(&self, p: Point3) -> Vec3 {
        (p - self.centroid) / self.scale
    }

    fn world(&self, q: Vec3) -> Point3 {
        self.centroid + q * self.scale
    }
}

fn fit_prepped(prep: &Prep<'_>, kind: SurfaceKind) -> Option<SurfaceFit> {
    let surface = match kind {
        SurfaceKind::Plane => plane_surface(prep),
        SurfaceKind::Sphere => sphere_surface(prep),
        SurfaceKind::Cylinder => cylinder_model(prep).and_then(|m| m.surface(prep)),
        SurfaceKind::Cone => cone_surface(prep),
        SurfaceKind::Torus => torus_surface(prep),
        SurfaceKind::BSpline => None,
    }?;
    Some(finish(surface, prep.samples))
}

/// Deviation statistics and orientation of a fitted surface.
fn finish(surface: Surface, samples: &[FitSample]) -> SurfaceFit {
    let a = fold_chunks(
        samples,
        || [0.0; 5],
        |a, s| {
            let d = surface.distance(s.point);
            a[0] += s.weight;
            a[1] += s.weight * d;
            a[2] += s.weight * d * d;
            a[3] = a[3].max(d);
            let (u, v) = surface.closest_point(s.point);
            a[4] += s.weight * s.normal.dot(surface.normal(u, v));
        },
        |a, b| {
            a[0] += b[0];
            a[1] += b[1];
            a[2] += b[2];
            a[3] = a[3].max(b[3]);
            a[4] += b[4];
        },
    );
    SurfaceFit {
        kind: surface.kind(),
        surface,
        rms: (a[2] / a[0]).sqrt(),
        mean: a[1] / a[0],
        max: a[3],
        reversed: a[4] < 0.0,
    }
}

/// Unit normal of a sample, if it has one.
fn unit_normal(s: &FitSample) -> Option<Vec3> {
    s.normal.try_normalize()
}

/// Flips a direction so its largest component is positive (a deterministic
/// sign for axes whose sign is arbitrary).
fn canonical_dir(a: Vec3) -> Vec3 {
    let m = a.abs();
    let c = if m.x >= m.y && m.x >= m.z {
        a.x
    } else if m.y >= m.z {
        a.y
    } else {
        a.z
    };
    if c < 0.0 { -a } else { a }
}

/// Two unit vectors completing `a` to an orthonormal basis.
fn perp_basis(a: Vec3) -> (Vec3, Vec3) {
    let f = Frame::from_normal(Vec3::ZERO, a);
    (f.x, f.y)
}

fn radius_ok(r: f64, prep: &Prep<'_>) -> bool {
    r.is_finite() && r > 0.0 && r < MAX_RADIUS_RATIO * prep.scale
}

// ---------------------------------------------------------------------------
// Plane
// ---------------------------------------------------------------------------

fn plane_surface(prep: &Prep<'_>) -> Option<Surface> {
    let mut n = prep.evec[0].try_normalize()?;
    let along = fold_chunks(
        prep.samples,
        || 0.0,
        |a, s| *a += s.weight * s.normal.dot(n),
        |a, b| *a += *b,
    );
    if along < 0.0 {
        n = -n;
    }
    // In-plane x along the principal direction, so the frame follows the
    // patch.
    let x = prep.evec[2] - n * n.dot(prep.evec[2]);
    Some(Surface::plane(Frame::from_normal_x(prep.centroid, n, x)))
}

// ---------------------------------------------------------------------------
// Sphere
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct SphereModel {
    c: Point3,
    r: f64,
}

impl LmModel<4> for SphereModel {
    fn residual(&self, p: Point3) -> (f64, [f64; 4]) {
        let d = p - self.c;
        let len = d.length();
        let u = if len > 0.0 { d / len } else { Vec3::X };
        (len - self.r, [-u.x, -u.y, -u.z, -1.0])
    }
    fn step(&self, d: &[f64; 4]) -> Option<Self> {
        Some(Self {
            c: self.c + Vec3::new(d[0], d[1], d[2]),
            r: self.r + d[3],
        })
    }
}

fn sphere_surface(prep: &Prep<'_>) -> Option<Surface> {
    if prep.samples.len() < 4 {
        return None;
    }
    let sub = &prep.sub[..];
    // Centre nearest to all normal lines: Σ w (I - n nᵀ)(c - q) = 0.
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    for s in sub {
        let Some(n) = unit_normal(s) else { continue };
        let q = prep.local(s.point);
        let nq = n.dot(q);
        let na = n.to_array();
        let qa = q.to_array();
        for i in 0..3 {
            for j in 0..3 {
                let e = if i == j { 1.0 } else { 0.0 };
                a[i][j] += s.weight * (e - na[i] * na[j]);
            }
            b[i] += s.weight * (qa[i] - na[i] * nq);
        }
    }
    let centre = solve_checked(a, b, 1e-8).or_else(|| {
        // Algebraic (Kåsa) fit: |q|² + D·q + E = 0.
        let mut m = [[0.0; 4]; 4];
        let mut r = [0.0; 4];
        for s in sub {
            let q = prep.local(s.point);
            let row = [q.x, q.y, q.z, 1.0];
            let rhs = -q.length_squared();
            for i in 0..4 {
                for j in 0..4 {
                    m[i][j] += s.weight * row[i] * row[j];
                }
                r[i] += s.weight * row[i] * rhs;
            }
        }
        let x = solve_checked(m, r, 1e-12)?;
        Some([-0.5 * x[0], -0.5 * x[1], -0.5 * x[2]])
    })?;
    let c = Vec3::from_array(centre);
    let r = mean_by(sub, |s| (prep.local(s.point) - c).length())?;
    let seed = SphereModel {
        c: prep.world(c),
        r: r * prep.scale,
    };
    let m = refine(prep, seed)?;
    if !m.c.is_finite() || !radius_ok(m.r, prep) {
        return None;
    }
    Some(Surface::sphere(Frame::IDENTITY.translated(m.c), m.r))
}

/// Weighted mean of `f` over samples.
fn mean_by(samples: &[FitSample], f: impl Fn(&FitSample) -> f64) -> Option<f64> {
    let (mut sw, mut sv) = (0.0, 0.0);
    for s in samples {
        sw += s.weight;
        sv += s.weight * f(s);
    }
    (sw > 0.0).then(|| sv / sw)
}

// ---------------------------------------------------------------------------
// Cylinder
// ---------------------------------------------------------------------------

/// Axis through `c` with direction `a`; `e1`, `e2` complete the basis.
#[derive(Clone, Copy, Debug)]
struct Axis {
    c: Point3,
    a: Vec3,
    e1: Vec3,
    e2: Vec3,
}

impl Axis {
    fn new(c: Point3, a: Vec3) -> Option<Self> {
        let a = a.try_normalize()?;
        let (e1, e2) = perp_basis(a);
        c.is_finite().then_some(Self { c, a, e1, e2 })
    }

    /// Moves the point across the axis by `(d0, d1)` and tilts the axis by
    /// `(d2, d3)`.
    fn step(&self, d0: f64, d1: f64, d2: f64, d3: f64) -> Option<Self> {
        Self::new(
            self.c + self.e1 * d0 + self.e2 * d1,
            self.a + self.e1 * d2 + self.e2 * d3,
        )
    }

    /// Axial coordinate `h`, offset `d`, radial distance `ρ` and radial unit
    /// vector of a point.
    fn split(&self, p: Point3) -> (f64, Vec3, f64, Vec3) {
        let d = p - self.c;
        let h = d.dot(self.a);
        let w = d - self.a * h;
        let rho = w.length();
        let u = if rho > 0.0 { w / rho } else { self.e1 };
        (h, d, rho, u)
    }

    /// The axis moved along itself to the axial position of `p`.
    fn origin_near(&self, p: Point3) -> Point3 {
        self.c + self.a * (p - self.c).dot(self.a)
    }
}

#[derive(Clone, Copy, Debug)]
struct CylinderModel {
    axis: Axis,
    r: f64,
}

impl LmModel<5> for CylinderModel {
    fn residual(&self, p: Point3) -> (f64, [f64; 5]) {
        let ax = &self.axis;
        let (h, _, rho, u) = ax.split(p);
        let (u1, u2) = (u.dot(ax.e1), u.dot(ax.e2));
        (rho - self.r, [-u1, -u2, -h * u1, -h * u2, -1.0])
    }
    fn step(&self, d: &[f64; 5]) -> Option<Self> {
        Some(Self {
            axis: self.axis.step(d[0], d[1], d[2], d[3])?,
            r: self.r + d[4],
        })
    }
}

impl CylinderModel {
    fn surface(&self, prep: &Prep<'_>) -> Option<Surface> {
        if !radius_ok(self.r, prep) {
            return None;
        }
        let a = canonical_dir(self.axis.a);
        let o = self.axis.origin_near(prep.centroid);
        Some(Surface::cylinder(Frame::from_normal(o, a), self.r))
    }
}

/// Smallest-eigenvalue direction of the (uncentred) normal covariance: the
/// direction most perpendicular to all normals. `None` when the normals
/// are all parallel (a plane).
fn cylinder_axis_dir(sub: &[FitSample]) -> Option<Vec3> {
    let mut m = [[0.0; 3]; 3];
    for s in sub {
        let Some(n) = unit_normal(s) else { continue };
        let na = n.to_array();
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += s.weight * na[i] * na[j];
            }
        }
    }
    let (ev, vec) = jacobi_eigen(m);
    if (ev[2].is_nan() || ev[2] <= 0.0) || ev[1] <= 1e-14 * ev[2] {
        return None;
    }
    Some(Vec3::from_array(vec[0]))
}

/// Point of the axis (direction `a`, scaled local coordinates) nearest to
/// the projections of all normal lines onto the plane across the axis
/// (every normal of a surface of revolution meets its axis). Falls back to
/// an algebraic circle fit of the projected points.
fn axis_point(prep: &Prep<'_>, a: Vec3) -> Option<Vec3> {
    let (e1, e2) = perp_basis(a);
    let mut m = [[0.0; 2]; 2];
    let mut b = [0.0; 2];
    for s in prep.sub.iter() {
        let Some(n) = unit_normal(s) else { continue };
        let Some(nu) = Vec2::new(n.dot(e1), n.dot(e2)).try_normalize() else {
            continue;
        };
        if n.dot(e1).hypot(n.dot(e2)) < 0.1 {
            continue;
        }
        let q = prep.local(s.point);
        let z = Vec2::new(q.dot(e1), q.dot(e2));
        let nz = nu.dot(z);
        let (na, za) = (nu.to_array(), z.to_array());
        for i in 0..2 {
            for j in 0..2 {
                let e = if i == j { 1.0 } else { 0.0 };
                m[i][j] += s.weight * (e - na[i] * na[j]);
            }
            b[i] += s.weight * (za[i] - na[i] * nz);
        }
    }
    let c = solve_checked(m, b, 1e-8).or_else(|| {
        let pts: Vec<(Vec2, f64)> = prep
            .sub
            .iter()
            .map(|s| {
                let q = prep.local(s.point);
                (Vec2::new(q.dot(e1), q.dot(e2)), s.weight)
            })
            .collect();
        kasa_circle(&pts).map(|(c, _)| c.to_array())
    })?;
    Some(e1 * c[0] + e2 * c[1])
}

/// Algebraic circle fit `|z|² + D·z + E = 0`: centre and radius.
fn kasa_circle(pts: &[(Vec2, f64)]) -> Option<(Vec2, f64)> {
    let mut m = [[0.0; 3]; 3];
    let mut r = [0.0; 3];
    for &(z, w) in pts {
        let row = [z.x, z.y, 1.0];
        let rhs = -z.length_squared();
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += w * row[i] * row[j];
            }
            r[i] += w * row[i] * rhs;
        }
    }
    let x = solve_checked(m, r, 1e-12)?;
    let c = Vec2::new(-0.5 * x[0], -0.5 * x[1]);
    let r2 = c.length_squared() - x[2];
    (r2 > 0.0).then(|| (c, r2.sqrt()))
}

fn cylinder_model(prep: &Prep<'_>) -> Option<CylinderModel> {
    if prep.samples.len() < 5 {
        return None;
    }
    let a = cylinder_axis_dir(&prep.sub)?;
    let c = axis_point(prep, a)?;
    let axis = Axis::new(prep.world(c), a)?;
    let r = mean_by(&prep.sub, |s| axis.split(s.point).2)?;
    let m = refine(prep, CylinderModel { axis, r })?;
    radius_ok(m.r, prep).then_some(m)
}

// ---------------------------------------------------------------------------
// Cone
// ---------------------------------------------------------------------------

/// Cone about `axis` with radius `r` at `axis.c` and half angle `alpha`.
#[derive(Clone, Copy, Debug)]
struct ConeModel {
    axis: Axis,
    r: f64,
    alpha: f64,
}

impl LmModel<6> for ConeModel {
    fn residual(&self, p: Point3) -> (f64, [f64; 6]) {
        let ax = &self.axis;
        let (h, d, rho, u) = ax.split(p);
        let (sa, ca) = self.alpha.sin_cos();
        let (u1, u2) = (u.dot(ax.e1), u.dot(ax.e2));
        let res = (rho - self.r) * ca - h * sa;
        (
            res,
            [
                -ca * u1,
                -ca * u2,
                -ca * h * u1 - sa * d.dot(ax.e1),
                -ca * h * u2 - sa * d.dot(ax.e2),
                -ca,
                -(rho - self.r) * sa - h * ca,
            ],
        )
    }
    fn step(&self, d: &[f64; 6]) -> Option<Self> {
        let alpha = self.alpha + d[5];
        (alpha.abs() < 1.55).then_some(())?;
        Some(Self {
            axis: self.axis.step(d[0], d[1], d[2], d[3])?,
            r: self.r + d[4],
            alpha,
        })
    }
}

/// Cone seed from an axis: a 2D line fit of the meridian profile
/// `(ρ, h)`.
fn cone_from_axis(prep: &Prep<'_>, axis: Axis) -> Option<ConeModel> {
    let mut sw = 0.0;
    let mut m = Vec2::ZERO;
    let prof: Vec<(Vec2, f64)> = prep
        .sub
        .iter()
        .map(|s| {
            let (h, _, rho, _) = axis.split(s.point);
            let z = Vec2::new(rho, h);
            sw += s.weight;
            m += z * s.weight;
            (z, s.weight)
        })
        .collect();
    if sw.is_nan() || sw <= 0.0 {
        return None;
    }
    let m = m / sw;
    let mut cov = [[0.0; 2]; 2];
    for &(z, w) in &prof {
        let d = z - m;
        cov[0][0] += w * d.x * d.x;
        cov[0][1] += w * d.x * d.y;
        cov[1][1] += w * d.y * d.y;
    }
    cov[1][0] = cov[0][1];
    let (_, v) = jacobi_eigen(cov);
    let mut t = Vec2::from_array(v[1]);
    if t.y < 0.0 {
        t = -t;
    }
    let alpha = t.x.atan2(t.y);
    if alpha.abs() >= 1.55 || m.x <= 0.0 {
        return None;
    }
    Some(ConeModel {
        axis: Axis::new(axis.c + axis.a * m.y, axis.a)?,
        r: m.x,
        alpha,
    })
}

fn cone_surface(prep: &Prep<'_>) -> Option<Surface> {
    if prep.samples.len() < 6 {
        return None;
    }
    let mut seeds: Vec<ConeModel> = Vec::new();
    // 1. The axis meeting all normal lines.
    if let Some(axis) = revolution_axis(prep) {
        seeds.extend(cone_from_axis(prep, axis));
    }
    // 2. Normals of a cone lie on a circle of the unit sphere: the plane of
    //    that circle is perpendicular to the axis.
    if let Some(a) = normal_circle_axis(&prep.sub)
        && let Some(c) = axis_point(prep, a)
        && let Some(axis) = Axis::new(prep.world(c), a)
    {
        seeds.extend(cone_from_axis(prep, axis));
    }
    // 3. The best cylinder (a cone with a small angle).
    if let Some(a) = cylinder_axis_dir(&prep.sub)
        && let Some(c) = axis_point(prep, a)
        && let Some(axis) = Axis::new(prep.world(c), a)
        && let Some(r) = mean_by(&prep.sub, |s| axis.split(s.point).2)
    {
        seeds.push(ConeModel {
            axis,
            r,
            alpha: 0.0,
        });
    }
    let m = best_refined(prep, seeds)?;
    // Origin at the axial position of the centroid, angle widening along +z.
    let h = (prep.centroid - m.axis.c).dot(m.axis.a);
    let o = m.axis.c + m.axis.a * h;
    let r = m.r + h * m.alpha.tan();
    let (a, alpha) = if m.alpha < 0.0 {
        (-m.axis.a, -m.alpha)
    } else {
        (m.axis.a, m.alpha)
    };
    if !radius_ok(r, prep) || !o.is_finite() || alpha >= 1.55 {
        return None;
    }
    Some(Surface::cone(Frame::from_normal(o, a), r, alpha))
}

/// The plane through the normals' tips (as points of the unit sphere):
/// its normal is a cone's axis.
fn normal_circle_axis(sub: &[FitSample]) -> Option<Vec3> {
    let mut sw = 0.0;
    let mut mean = Vec3::ZERO;
    for s in sub {
        if let Some(n) = unit_normal(s) {
            sw += s.weight;
            mean += n * s.weight;
        }
    }
    if sw.is_nan() || sw <= 0.0 {
        return None;
    }
    let mean = mean / sw;
    let mut m = [[0.0; 3]; 3];
    for s in sub {
        let Some(n) = unit_normal(s) else { continue };
        let d = (n - mean).to_array();
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += s.weight * d[i] * d[j];
            }
        }
    }
    let (ev, v) = jacobi_eigen(m);
    if (ev[2].is_nan() || ev[2] <= 0.0) || ev[1] <= 1e-14 * ev[2] {
        return None;
    }
    Some(Vec3::from_array(v[0]))
}

/// The line meeting all normal lines in the least-squares sense (Pottmann's
/// linear line complex). A normal line `(n, q × n)` meets the axis
/// `(a, ā)` when `a·(q × n) + ā·n = 0`; minimising the sum of squares with
/// `|a| = 1` gives `ā = -C⁺Bᵀa` and `a` the smallest eigenvector of the
/// Schur complement `A - B C⁺ Bᵀ`.
fn revolution_axis(prep: &Prep<'_>) -> Option<Axis> {
    let mut am = [[0.0; 3]; 3];
    let mut bm = [[0.0; 3]; 3];
    let mut cm = [[0.0; 3]; 3];
    for s in prep.sub.iter() {
        let Some(n) = unit_normal(s) else { continue };
        let q = prep.local(s.point);
        let m = q.cross(n).to_array();
        let na = n.to_array();
        for i in 0..3 {
            for j in 0..3 {
                am[i][j] += s.weight * m[i] * m[j];
                bm[i][j] += s.weight * m[i] * na[j];
                cm[i][j] += s.weight * na[i] * na[j];
            }
        }
    }
    let cp = pseudo_inverse(cm, 1e-9)?;
    // S = A - B C⁺ Bᵀ
    let bc = mat_mul(&bm, &cp);
    let bt = transpose(&bm);
    let bcb = mat_mul(&bc, &bt);
    let mut s = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            s[i][j] = am[i][j] - 0.5 * (bcb[i][j] + bcb[j][i]);
        }
    }
    let (_, v) = jacobi_eigen(s);
    let a = Vec3::from_array(v[0]);
    // ā = -C⁺ Bᵀ a
    let cbt = mat_mul(&cp, &bt);
    let abar = -mat_vec(&cbt, a);
    let x0 = a.cross(abar);
    Axis::new(prep.world(x0), a)
}

// ---------------------------------------------------------------------------
// Torus
// ---------------------------------------------------------------------------

/// Torus centred at `axis.c` with major radius `big` and tube `small`.
#[derive(Clone, Copy, Debug)]
struct TorusModel {
    axis: Axis,
    big: f64,
    small: f64,
}

impl LmModel<7> for TorusModel {
    fn residual(&self, p: Point3) -> (f64, [f64; 7]) {
        let ax = &self.axis;
        let (h, d, rho, u) = ax.split(p);
        let q = (rho - self.big).hypot(h);
        let (s1, s2) = if q > 0.0 {
            ((rho - self.big) / q, h / q)
        } else {
            (1.0, 0.0)
        };
        let (u1, u2) = (u.dot(ax.e1), u.dot(ax.e2));
        (
            q - self.small,
            [
                -s1 * u1,
                -s1 * u2,
                -s2,
                -s1 * h * u1 + s2 * d.dot(ax.e1),
                -s1 * h * u2 + s2 * d.dot(ax.e2),
                -s1,
                -1.0,
            ],
        )
    }
    fn step(&self, d: &[f64; 7]) -> Option<Self> {
        let ax = self.axis.step(d[0], d[1], d[3], d[4])?;
        Some(Self {
            axis: Axis::new(ax.c + self.axis.a * d[2], ax.a)?,
            big: self.big + d[5],
            small: self.small + d[6],
        })
    }
}

fn torus_surface(prep: &Prep<'_>) -> Option<Surface> {
    if prep.samples.len() < 7 {
        return None;
    }
    let axis = revolution_axis(prep)?;
    // Meridian profile (ρ, h): a circle, centred at (R, h₀), radius r.
    let mut m = [[0.0; 2]; 2];
    let mut b = [0.0; 2];
    let mut prof = Vec::with_capacity(prep.sub.len());
    for s in prep.sub.iter() {
        let (h, _, rho, u) = axis.split(s.point);
        let z = Vec2::new(rho, h) / prep.scale;
        prof.push((z, s.weight));
        let Some(n) = unit_normal(s) else { continue };
        let nu = Vec2::new(n.dot(u), n.dot(axis.a));
        if nu.length() < 0.1 {
            continue;
        }
        let nu = nu.normalize();
        let nz = nu.dot(z);
        let (na, za) = (nu.to_array(), z.to_array());
        for i in 0..2 {
            for j in 0..2 {
                let e = if i == j { 1.0 } else { 0.0 };
                m[i][j] += s.weight * (e - na[i] * na[j]);
            }
            b[i] += s.weight * (za[i] - na[i] * nz);
        }
    }
    let c = solve_checked(m, b, 1e-8)
        .map(Vec2::from_array)
        .or_else(|| kasa_circle(&prof).map(|(c, _)| c))?;
    let mut sw = 0.0;
    let mut sr = 0.0;
    for &(z, w) in &prof {
        sw += w;
        sr += w * (z - c).length();
    }
    let seed = TorusModel {
        axis: Axis::new(axis.c + axis.a * (c.y * prep.scale), axis.a)?,
        big: c.x * prep.scale,
        small: sr / sw * prep.scale,
    };
    let t = refine(prep, seed)?;
    if !radius_ok(t.big, prep) || !radius_ok(t.small, prep) {
        return None;
    }
    let a = canonical_dir(t.axis.a);
    Some(Surface::torus(
        Frame::from_normal(t.axis.c, a),
        t.big,
        t.small,
    ))
}

// ---------------------------------------------------------------------------
// Levenberg-Marquardt on geometric distance
// ---------------------------------------------------------------------------

/// A model whose signed geometric distance to a point has a gradient with
/// respect to `N` local step parameters.
trait LmModel<const N: usize>: Sized + Sync {
    /// Signed distance and its gradient.
    fn residual(&self, p: Point3) -> (f64, [f64; N]);
    /// The model after a step (`None` when the step leaves the valid
    /// domain).
    fn step(&self, d: &[f64; N]) -> Option<Self>;
}

/// `JᵀWJ`, `JᵀWr` and the weighted cost `Σ w r²`.
struct NormalEq<const N: usize> {
    jtj: [[f64; N]; N],
    jtr: [f64; N],
    cost: f64,
}

fn normal_eq<const N: usize, M: LmModel<N>>(m: &M, samples: &[FitSample]) -> NormalEq<N> {
    let mut ne = fold_chunks(
        samples,
        || NormalEq {
            jtj: [[0.0; N]; N],
            jtr: [0.0; N],
            cost: 0.0,
        },
        |acc, s| {
            let (r, g) = m.residual(s.point);
            let w = s.weight;
            acc.cost += w * r * r;
            for i in 0..N {
                let wgi = w * g[i];
                acc.jtr[i] += wgi * r;
                for j in i..N {
                    acc.jtj[i][j] += wgi * g[j];
                }
            }
        },
        |a, b| {
            a.cost += b.cost;
            for i in 0..N {
                a.jtr[i] += b.jtr[i];
                for j in i..N {
                    a.jtj[i][j] += b.jtj[i][j];
                }
            }
        },
    );
    for i in 0..N {
        for j in 0..i {
            ne.jtj[i][j] = ne.jtj[j][i];
        }
    }
    ne
}

/// Levenberg-Marquardt with Marquardt's diagonal scaling. Returns the
/// refined model and its cost.
fn levenberg_marquardt<const N: usize, M: LmModel<N>>(
    mut model: M,
    samples: &[FitSample],
    max_iter: usize,
    tiny_cost: f64,
) -> (M, f64) {
    let mut ne = normal_eq(&model, samples);
    if !ne.cost.is_finite() {
        return (model, f64::INFINITY);
    }
    let mut lambda = 1e-3;
    for _ in 0..max_iter {
        if ne.cost <= tiny_cost {
            break;
        }
        let dmax = (0..N).map(|i| ne.jtj[i][i]).fold(0.0, f64::max);
        if dmax.is_nan() || dmax <= 0.0 {
            break;
        }
        let mut accepted = None;
        for _try in 0..12 {
            let mut a = ne.jtj;
            for i in 0..N {
                a[i][i] += lambda * (ne.jtj[i][i] + 1e-12 * dmax);
            }
            let b = ne.jtr.map(|v| -v);
            let Some(cand) = solve_spd(a, b).and_then(|d| model.step(&d)) else {
                lambda *= 8.0;
                continue;
            };
            let cne = normal_eq(&cand, samples);
            if cne.cost.is_finite() && cne.cost < ne.cost {
                accepted = Some((cand, cne));
                break;
            }
            lambda *= 8.0;
        }
        let Some((cand, cne)) = accepted else { break };
        let rel = (ne.cost - cne.cost) / ne.cost;
        model = cand;
        ne = cne;
        lambda = (lambda / 4.0).max(1e-12);
        if rel < 1e-10 {
            break;
        }
    }
    (model, ne.cost)
}

/// Refines a seed on the subsample, then on all samples.
fn refine<const N: usize, M: LmModel<N>>(prep: &Prep<'_>, seed: M) -> Option<M> {
    best_refined(prep, [seed])
}

/// Refines several seeds on the subsample and the best on all samples.
/// `None` when the best subsample RMS already exceeds `prep.reject_rms`.
fn best_refined<const N: usize, M: LmModel<N>>(
    prep: &Prep<'_>,
    seeds: impl IntoIterator<Item = M>,
) -> Option<M> {
    let tiny = |w: f64| (1e-12 * prep.scale).powi(2) * w;
    let mut best: Option<(M, f64)> = None;
    for s in seeds {
        let (m, c) = levenberg_marquardt(s, &prep.sub, 60, tiny(prep.sub_weight));
        if c.is_finite() && best.as_ref().is_none_or(|b| c < b.1) {
            best = Some((m, c));
        }
    }
    let (m, c) = best?;
    if (c / prep.sub_weight).sqrt() > prep.reject_rms {
        return None;
    }
    if prep.sub.len() == prep.samples.len() {
        return Some(m);
    }
    Some(levenberg_marquardt(m, prep.samples, 40, tiny(prep.weight)).0)
}

// ---------------------------------------------------------------------------
// Small dense linear algebra
// ---------------------------------------------------------------------------

/// Symmetric 3×3 matrix from its upper triangle `[xx, xy, xz, yy, yz, zz]`.
fn sym3(c: &[f64; 6]) -> [[f64; 3]; 3] {
    [[c[0], c[1], c[2]], [c[1], c[3], c[4]], [c[2], c[4], c[5]]]
}

fn mat_mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

fn transpose(a: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = a[j][i];
        }
    }
    r
}

fn mat_vec(a: &[[f64; 3]; 3], v: Vec3) -> Vec3 {
    let r = |i: usize| a[i][0] * v.x + a[i][1] * v.y + a[i][2] * v.z;
    Vec3::new(r(0), r(1), r(2))
}

/// Eigen decomposition of a symmetric matrix by cyclic Jacobi rotations:
/// eigenvalues ascending, eigenvectors as rows in the same order.
fn jacobi_eigen<const N: usize>(mut a: [[f64; N]; N]) -> ([f64; N], [[f64; N]; N]) {
    let mut v = [[0.0; N]; N];
    for i in 0..N {
        v[i][i] = 1.0;
    }
    for _sweep in 0..64 {
        let mut off = 0.0;
        let mut diag = 0.0;
        for i in 0..N {
            diag += a[i][i] * a[i][i];
            for j in i + 1..N {
                off += a[i][j] * a[i][j];
            }
        }
        if off <= 1e-32 * diag || off == 0.0 {
            break;
        }
        for p in 0..N {
            for q in p + 1..N {
                if a[p][q] == 0.0 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..N {
                    let (akp, akq) = (a[k][p], a[k][q]);
                    a[k][p] = c * akp - s * akq;
                    a[k][q] = s * akp + c * akq;
                }
                for k in 0..N {
                    let (apk, aqk) = (a[p][k], a[q][k]);
                    a[p][k] = c * apk - s * aqk;
                    a[q][k] = s * apk + c * aqk;
                }
                for k in 0..N {
                    let (vkp, vkq) = (v[k][p], v[k][q]);
                    v[k][p] = c * vkp - s * vkq;
                    v[k][q] = s * vkp + c * vkq;
                }
            }
        }
    }
    let mut idx = [0usize; N];
    for (i, x) in idx.iter_mut().enumerate() {
        *x = i;
    }
    idx.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]));
    let mut vals = [0.0; N];
    let mut vecs = [[0.0; N]; N];
    for (r, &i) in idx.iter().enumerate() {
        vals[r] = a[i][i];
        for k in 0..N {
            vecs[r][k] = v[k][i];
        }
    }
    (vals, vecs)
}

/// Solves a symmetric positive semi-definite system through its eigen
/// decomposition; `None` when it is singular relative to `rcond`.
fn solve_checked<const N: usize>(a: [[f64; N]; N], b: [f64; N], rcond: f64) -> Option<[f64; N]> {
    let (ev, vec) = jacobi_eigen(a);
    let top = ev[N - 1];
    if (top.is_nan() || top <= 0.0) || ev[0] <= rcond * top {
        return None;
    }
    let mut x = [0.0; N];
    for k in 0..N {
        let c: f64 = (0..N).map(|i| vec[k][i] * b[i]).sum::<f64>() / ev[k];
        for i in 0..N {
            x[i] += c * vec[k][i];
        }
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Pseudo-inverse of a symmetric positive semi-definite 3×3 matrix,
/// dropping eigenvalues below `rcond` times the largest.
fn pseudo_inverse(a: [[f64; 3]; 3], rcond: f64) -> Option<[[f64; 3]; 3]> {
    let (ev, vec) = jacobi_eigen(a);
    let top = ev[2];
    if top.is_nan() || top <= 0.0 {
        return None;
    }
    let mut r = [[0.0; 3]; 3];
    for k in 0..3 {
        if ev[k] <= rcond * top {
            continue;
        }
        for i in 0..3 {
            for j in 0..3 {
                r[i][j] += vec[k][i] * vec[k][j] / ev[k];
            }
        }
    }
    Some(r)
}

/// Cholesky solve of a symmetric positive definite system.
fn solve_spd<const N: usize>(a: [[f64; N]; N], b: [f64; N]) -> Option<[f64; N]> {
    let mut l = [[0.0; N]; N];
    for i in 0..N {
        for j in 0..=i {
            let mut s = a[i][j];
            for k in 0..j {
                s -= l[i][k] * l[j][k];
            }
            if i == j {
                if s.is_nan() || s <= 0.0 {
                    return None;
                }
                l[i][i] = s.sqrt();
            } else {
                l[i][j] = s / l[j][j];
            }
        }
    }
    let mut y = [0.0; N];
    for i in 0..N {
        let mut s = b[i];
        for k in 0..i {
            s -= l[i][k] * y[k];
        }
        y[i] = s / l[i][i];
    }
    let mut x = [0.0; N];
    for i in (0..N).rev() {
        let mut s = y[i];
        for k in i + 1..N {
            s -= l[k][i] * x[k];
        }
        x[i] = s / l[i][i];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

#[cfg(test)]
mod tests;
