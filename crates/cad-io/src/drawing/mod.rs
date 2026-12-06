//! 2D drawings read from vector files (SVG, DXF) for insertion into a
//! sketch.
//!
//! Every reader produces the same exact, format-neutral [`Drawing`]: shapes
//! made of contours of [`Seg`]ments (lines, circular and elliptical arcs,
//! quadratic and cubic Béziers, NURBS) in the file's own units with the y
//! axis pointing up, plus layers, styles, the units the file declares and
//! everything the reader had to skip or guess ([`Drawing::notes`]). Nothing
//! is approximated on the way in: an elliptical arc stays an elliptical arc
//! and keeps being one under any affine placement ([`Affine2`]), including
//! non-uniform scaling and skew (a circle stretched becomes an ellipse).
//!
//! Turning a drawing into sketch geometry (closing gaps, reporting open
//! contours, choosing exact or simplified entities) happens afterwards, on
//! this representation, so every format gets the same healing and
//! diagnostics.
//!
//! Entry points take strings or bytes (`read_*_str`, `read_*_bytes`) so they
//! work without a file system (the browser build).

pub mod dxf;
pub mod heal;
pub mod place;
pub mod svg;
pub mod to_sketch;

pub use dxf::{DxfError, DxfOptions, read_dxf_bytes, read_dxf_str};
pub use svg::{SvgError, SvgOptions, read_svg_bytes, read_svg_str};

use cad_math::{Point2, Vec2};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

// ---------------------------------------------------------------------
// Affine transforms
// ---------------------------------------------------------------------

/// A 2D affine transform `p ↦ L·p + t` with `L = [[a, c], [b, d]]`, in
/// SVG's `matrix(a b c d e f)` order (`t = (e, f)`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Affine2 {
    /// `[a, b, c, d, e, f]`.
    pub m: [f64; 6],
}

impl Default for Affine2 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2 {
    /// The identity.
    pub const IDENTITY: Affine2 = Affine2 {
        m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    };

    /// `matrix(a b c d e f)`.
    pub fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Self {
        Affine2 {
            m: [a, b, c, d, e, f],
        }
    }

    /// A translation.
    pub fn translate(t: Vec2) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, t.x, t.y)
    }

    /// A scale about the origin (non-uniform when `sx != sy`; negative
    /// mirrors).
    pub fn scale(sx: f64, sy: f64) -> Self {
        Self::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
    }

    /// A rotation about the origin by `angle` radians (counter-clockwise).
    pub fn rotate(angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        Self::new(c, s, -s, c, 0.0, 0.0)
    }

    /// A skew: `x += tan(ax)·y`, `y += tan(ay)·x` (SVG's `skewX`/`skewY`
    /// combined; angles in radians).
    pub fn skew(ax: f64, ay: f64) -> Self {
        Self::new(1.0, ay.tan(), ax.tan(), 1.0, 0.0, 0.0)
    }

    /// `self` after `first`: `(self ∘ first)(p) = self(first(p))`.
    pub fn then_after(&self, first: &Affine2) -> Affine2 {
        let [a, b, c, d, e, f] = self.m;
        let [a2, b2, c2, d2, e2, f2] = first.m;
        Affine2::new(
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        )
    }

    /// `first`, then `self`: the transform applied when an SVG element with
    /// transform `self` contains one with transform `first`.
    pub fn compose(&self, inner: &Affine2) -> Affine2 {
        self.then_after(inner)
    }

    /// Applies the transform to a point.
    pub fn apply(&self, p: Point2) -> Point2 {
        let [a, b, c, d, e, f] = self.m;
        Point2::new(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }

    /// Applies the linear part to a vector.
    pub fn apply_vec(&self, v: Vec2) -> Vec2 {
        let [a, b, c, d, ..] = self.m;
        Vec2::new(a * v.x + c * v.y, b * v.x + d * v.y)
    }

    /// Determinant of the linear part (negative: the transform mirrors).
    pub fn det(&self) -> f64 {
        let [a, b, c, d, ..] = self.m;
        a * d - b * c
    }

    /// Is the linear part a rotation times a uniform scale (possibly
    /// mirrored)? Circles stay circles under such transforms.
    pub fn is_similarity(&self, rel_tol: f64) -> bool {
        let [a, b, c, d, ..] = self.m;
        let s = (a * a + b * b).max(c * c + d * d).max(f64::MIN_POSITIVE);
        let ortho = (a * c + b * d).abs() / s;
        let equal = ((a * a + b * b) - (c * c + d * d)).abs() / s;
        ortho <= rel_tol && equal <= rel_tol
    }

    /// The inverse (`None` when the transform is singular).
    pub fn inverse(&self) -> Option<Affine2> {
        let [a, b, c, d, e, f] = self.m;
        let det = self.det();
        if !det.is_finite() || det.abs() <= f64::MIN_POSITIVE {
            return None;
        }
        let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
        Some(Affine2::new(
            ia,
            ib,
            ic,
            id,
            -(ia * e + ic * f),
            -(ib * e + id * f),
        ))
    }

    /// Is every coefficient finite?
    pub fn is_finite(&self) -> bool {
        self.m.iter().all(|x| x.is_finite())
    }
}

/// Closed-form SVD of a 2×2 matrix `[[a, c], [b, d]]` (columns `(a, b)` and
/// `(c, d)`) into rotations: `M = R(phi)·diag(s1, s2)·R(theta)` with
/// `s1 >= |s2|` (`s2 < 0` when `M` mirrors).
fn svd2(a: f64, b: f64, c: f64, d: f64) -> (f64, f64, f64, f64) {
    // Row-major [[m00, m01], [m10, m11]] = [[a, c], [b, d]].
    let e = (a + d) * 0.5;
    let f = (a - d) * 0.5;
    let g = (b + c) * 0.5;
    let h = (b - c) * 0.5;
    let q = (e * e + h * h).sqrt();
    let r = (f * f + g * g).sqrt();
    let (s1, s2) = (q + r, q - r);
    let a1 = g.atan2(f);
    let a2 = h.atan2(e);
    let theta = (a2 - a1) * 0.5;
    let phi = (a2 + a1) * 0.5;
    (phi, s1, s2, theta)
}

// ---------------------------------------------------------------------
// Segments
// ---------------------------------------------------------------------

/// A piece of a contour. Points are in drawing units, y up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Seg {
    /// A straight line.
    Line {
        /// Start.
        a: Point2,
        /// End.
        b: Point2,
    },
    /// An elliptical arc (circular when `rx == ry`): the points
    /// `c + R(rot)·(rx·cos t, ry·sin t)` for `t` from `t0` to `t0 + sweep`
    /// (`sweep` negative runs clockwise in the ellipse's frame; `|sweep|`
    /// up to a full turn).
    Arc {
        /// Centre.
        c: Point2,
        /// Semi-axis along the rotated x axis.
        rx: f64,
        /// Semi-axis along the rotated y axis.
        ry: f64,
        /// Rotation of the ellipse's x axis (radians).
        rot: f64,
        /// Parameter at the start (radians).
        t0: f64,
        /// Signed parameter sweep (radians).
        sweep: f64,
    },
    /// A quadratic Bézier.
    Quad([Point2; 3]),
    /// A cubic Bézier.
    Cubic([Point2; 4]),
    /// A NURBS curve (DXF splines): clamped or not, rational when `weights`
    /// is not empty (one per control point).
    Nurbs {
        /// Degree.
        degree: usize,
        /// Knot vector (`ctrl.len() + degree + 1` values).
        knots: Vec<f64>,
        /// Control points.
        ctrl: Vec<Point2>,
        /// Weights, empty for a non-rational curve.
        weights: Vec<f64>,
    },
}

impl Seg {
    /// A full circle as one arc.
    pub fn circle(c: Point2, r: f64) -> Seg {
        Seg::Arc {
            c,
            rx: r,
            ry: r,
            rot: 0.0,
            t0: 0.0,
            sweep: TAU,
        }
    }

    /// A circular arc from angle `a0` sweeping `sweep` (signed) radians.
    pub fn circular_arc(c: Point2, r: f64, a0: f64, sweep: f64) -> Seg {
        Seg::Arc {
            c,
            rx: r,
            ry: r,
            rot: 0.0,
            t0: a0,
            sweep,
        }
    }

    /// The point at parameter `u` in `[0, 1]` along the segment.
    pub fn at(&self, u: f64) -> Point2 {
        match self {
            Seg::Line { a, b } => *a + (*b - *a) * u,
            Seg::Arc {
                c,
                rx,
                ry,
                rot,
                t0,
                sweep,
            } => {
                let t = t0 + sweep * u;
                *c + Vec2::from_angle(*rot).rotate(Vec2::new(rx * t.cos(), ry * t.sin()))
            }
            Seg::Quad([p0, p1, p2]) => {
                let v = 1.0 - u;
                *p0 * (v * v) + *p1 * (2.0 * v * u) + *p2 * (u * u)
            }
            Seg::Cubic([p0, p1, p2, p3]) => {
                let v = 1.0 - u;
                *p0 * (v * v * v)
                    + *p1 * (3.0 * v * v * u)
                    + *p2 * (3.0 * v * u * u)
                    + *p3 * (u * u * u)
            }
            Seg::Nurbs {
                degree,
                knots,
                ctrl,
                weights,
            } => nurbs_at(*degree, knots, ctrl, weights, u),
        }
    }

    /// Start point.
    pub fn start(&self) -> Point2 {
        match self {
            Seg::Line { a, .. } => *a,
            Seg::Quad([p, ..]) => *p,
            Seg::Cubic([p, ..]) => *p,
            _ => self.at(0.0),
        }
    }

    /// End point.
    pub fn end(&self) -> Point2 {
        match self {
            Seg::Line { b, .. } => *b,
            Seg::Quad([.., p]) => *p,
            Seg::Cubic([.., p]) => *p,
            _ => self.at(1.0),
        }
    }

    /// Is it a full (closed) ellipse or circle?
    pub fn is_full_ellipse(&self) -> bool {
        matches!(self, Seg::Arc { sweep, .. } if sweep.abs() >= TAU - 1e-12)
    }

    /// The same curve run the other way.
    pub fn reversed(&self) -> Seg {
        match self {
            Seg::Line { a, b } => Seg::Line { a: *b, b: *a },
            Seg::Arc {
                c,
                rx,
                ry,
                rot,
                t0,
                sweep,
            } => Seg::Arc {
                c: *c,
                rx: *rx,
                ry: *ry,
                rot: *rot,
                t0: t0 + sweep,
                sweep: -sweep,
            },
            Seg::Quad([a, b, c]) => Seg::Quad([*c, *b, *a]),
            Seg::Cubic([a, b, c, d]) => Seg::Cubic([*d, *c, *b, *a]),
            Seg::Nurbs {
                degree,
                knots,
                ctrl,
                weights,
            } => {
                let (k0, k1) = (knots[0], knots[knots.len() - 1]);
                Seg::Nurbs {
                    degree: *degree,
                    knots: knots.iter().rev().map(|k| k0 + k1 - k).collect(),
                    ctrl: ctrl.iter().rev().copied().collect(),
                    weights: weights.iter().rev().copied().collect(),
                }
            }
        }
    }

    /// The segment under the affine transform `xf`, exactly: lines and
    /// Béziers through their points, NURBS through their control points
    /// (affine maps keep weights), arcs as elliptical arcs of the
    /// transformed ellipse (a mirrored transform reverses their parameter).
    pub fn transformed(&self, xf: &Affine2) -> Seg {
        let p = |q: &Point2| xf.apply(*q);
        match self {
            Seg::Line { a, b } => Seg::Line { a: p(a), b: p(b) },
            Seg::Quad(q) => Seg::Quad(q.map(|x| xf.apply(x))),
            Seg::Cubic(q) => Seg::Cubic(q.map(|x| xf.apply(x))),
            Seg::Nurbs {
                degree,
                knots,
                ctrl,
                weights,
            } => Seg::Nurbs {
                degree: *degree,
                knots: knots.clone(),
                ctrl: ctrl.iter().map(p).collect(),
                weights: weights.clone(),
            },
            Seg::Arc {
                c,
                rx,
                ry,
                rot,
                t0,
                sweep,
            } => {
                // The ellipse's matrix A = R(rot)·diag(rx, ry); under L it is
                // L·A = R(phi)·diag(s1, s2)·R(theta), so the parameter turns
                // by theta and a negative s2 reflects it.
                let u = Vec2::from_angle(*rot);
                let col0 = xf.apply_vec(u * *rx);
                let col1 = xf.apply_vec(u.perp() * *ry);
                let (phi, s1, s2, theta) = svd2(col0.x, col0.y, col1.x, col1.y);
                let (t0n, sweepn) = if s2 < 0.0 {
                    (-(t0 + theta), -sweep)
                } else {
                    (t0 + theta, *sweep)
                };
                Seg::Arc {
                    c: xf.apply(*c),
                    rx: s1,
                    ry: s2.abs(),
                    rot: phi,
                    t0: t0n,
                    sweep: sweepn,
                }
            }
        }
    }

    /// Points along the segment, within `tol` of it (chordal deviation),
    /// from the start to the end inclusive. At most `max` points.
    pub fn flatten(&self, tol: f64, max: usize) -> Vec<Point2> {
        let n = match self {
            Seg::Line { .. } => 1,
            Seg::Arc { rx, ry, sweep, .. } => {
                let r = rx.max(*ry).max(f64::MIN_POSITIVE);
                let step = if tol >= r {
                    PI / 2.0
                } else {
                    2.0 * (1.0 - tol / r).acos()
                };
                (sweep.abs() / step.max(1e-6)).ceil() as usize
            }
            Seg::Quad([a, b, c]) => {
                let dd = (*a - *b * 2.0 + *c).length();
                ((dd / (8.0 * tol.max(1e-12))).sqrt()).ceil() as usize
            }
            Seg::Cubic([a, b, c, d]) => {
                let dd = (*a - *b * 2.0 + *c)
                    .length()
                    .max((*b - *c * 2.0 + *d).length());
                ((3.0 * dd / (4.0 * tol.max(1e-12))).sqrt()).ceil() as usize
            }
            Seg::Nurbs { .. } => return self.flatten_adaptive(tol, max),
        };
        let n = n.clamp(1, max.max(1));
        (0..=n).map(|i| self.at(i as f64 / n as f64)).collect()
    }

    /// Flattening by recursive halving until the curve at the quarter,
    /// middle and three-quarter points of every piece lies within `tol` of
    /// its chord (NURBS, whose rational form has no simple bound).
    fn flatten_adaptive(&self, tol: f64, max: usize) -> Vec<Point2> {
        fn chord_dist(p: Point2, a: Point2, b: Point2) -> f64 {
            let d = b - a;
            let l2 = d.length_squared();
            if l2 <= f64::MIN_POSITIVE {
                return p.distance(a);
            }
            let t = ((p - a).dot(d) / l2).clamp(0.0, 1.0);
            p.distance(a + d * t)
        }
        // Start from enough pieces that no span is skipped.
        let start = match self {
            Seg::Nurbs { ctrl, degree, .. } => (ctrl.len() * (*degree).max(1)).max(4),
            _ => 4,
        };
        let mut out = vec![self.at(0.0)];
        let mut stack: Vec<(f64, f64, u32)> = (0..start)
            .rev()
            .map(|i| (i as f64 / start as f64, (i + 1) as f64 / start as f64, 0))
            .collect();
        while let Some((u0, u1, depth)) = stack.pop() {
            let (a, b) = (self.at(u0), self.at(u1));
            let flat = [0.25, 0.5, 0.75]
                .iter()
                .all(|f| chord_dist(self.at(u0 + (u1 - u0) * f), a, b) <= tol);
            if flat || depth >= 24 || out.len() + stack.len() >= max {
                out.push(b);
            } else {
                let m = (u0 + u1) * 0.5;
                stack.push((m, u1, depth + 1));
                stack.push((u0, m, depth + 1));
            }
        }
        out
    }

    /// A box around the segment (its control polygon for curves, so it may
    /// be loose but always contains the curve; the exact box of an arc).
    pub fn bounds(&self) -> (Point2, Point2) {
        let mut lo = Point2::splat(f64::INFINITY);
        let mut hi = Point2::splat(f64::NEG_INFINITY);
        let mut add = |p: Point2| {
            lo = lo.min(p);
            hi = hi.max(p);
        };
        match self {
            Seg::Line { a, b } => {
                add(*a);
                add(*b);
            }
            Seg::Quad(q) => q.iter().for_each(|p| add(*p)),
            Seg::Cubic(q) => q.iter().for_each(|p| add(*p)),
            Seg::Nurbs { ctrl, .. } => ctrl.iter().for_each(|p| add(*p)),
            Seg::Arc { .. } => {
                for p in self.flatten(f64::INFINITY, 64) {
                    add(p);
                }
                // The extremes of the ellipse that fall inside the sweep.
                if let Seg::Arc {
                    rx,
                    ry,
                    rot,
                    t0,
                    sweep,
                    ..
                } = self
                {
                    let (s, c) = rot.sin_cos();
                    let tx = (-ry * s).atan2(rx * c);
                    let ty = (ry * c).atan2(rx * s);
                    for base in [tx, ty] {
                        for k in -4..=4 {
                            let t = base + k as f64 * PI;
                            let u = (t - t0) / sweep;
                            if (0.0..=1.0).contains(&u) {
                                add(self.at(u));
                            }
                        }
                    }
                }
            }
        }
        (lo, hi)
    }
}

/// De Boor evaluation at the fraction `u` of the knot span between the
/// first and the last usable knots.
fn nurbs_at(degree: usize, knots: &[f64], ctrl: &[Point2], weights: &[f64], u: f64) -> Point2 {
    let n = ctrl.len();
    if n == 0 {
        return Point2::ZERO;
    }
    let p = degree.min(n - 1);
    if knots.len() < n + p + 1 {
        return ctrl[0];
    }
    let (lo, hi) = (knots[p], knots[n]);
    let t = lo + (hi - lo) * u.clamp(0.0, 1.0);
    // Span index k with knots[k] <= t < knots[k + 1], within [p, n − 1].
    let mut k = p;
    while k + 1 < n && knots[k + 1] <= t {
        k += 1;
    }
    let w = |i: usize| if weights.is_empty() { 1.0 } else { weights[i] };
    let mut d: Vec<(Point2, f64)> = (0..=p)
        .map(|j| {
            let i = j + k - p;
            (ctrl[i] * w(i), w(i))
        })
        .collect();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = j + k - p;
            let den = knots[i + p + 1 - r] - knots[i];
            let alpha = if den.abs() > 0.0 {
                (t - knots[i]) / den
            } else {
                0.0
            };
            d[j] = (
                d[j - 1].0 * (1.0 - alpha) + d[j].0 * alpha,
                d[j - 1].1 * (1.0 - alpha) + d[j].1 * alpha,
            );
        }
    }
    let (pt, wt) = d[p];
    if wt.abs() > f64::MIN_POSITIVE {
        pt / wt
    } else {
        pt
    }
}

// ---------------------------------------------------------------------
// Shapes and drawings
// ---------------------------------------------------------------------

/// A chain of segments, each starting where the previous one ends (up to
/// the file's precision; healing joins what is close).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Contour {
    /// The segments in order.
    pub segs: Vec<Seg>,
    /// The file closes it (SVG `Z`, a closed DXF polyline): the last
    /// segment is followed by the first.
    pub closed: bool,
}

/// How a filled shape decides what is inside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FillRule {
    /// SVG's default.
    #[default]
    NonZero,
    /// SVG `evenodd`; DXF hatches.
    EvenOdd,
}

/// What a shape looks like in its file (used to pick what to import and,
/// for fills, how contours nest).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Style {
    /// Filled, with its rule.
    pub fill: Option<FillRule>,
    /// Stroked (an outline is drawn).
    pub stroke: bool,
    /// Display colour (fill, else stroke), RGB.
    pub color: Option<[u8; 3]>,
}

/// A shape of the drawing: one SVG element or DXF entity (an `INSERT`
/// expands into the shapes of its block).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    /// Its contours (an SVG path with several sub-paths has several).
    pub contours: Vec<Contour>,
    /// Index into [`Drawing::layers`].
    pub layer: usize,
    /// Fill and stroke.
    pub style: Style,
    /// Where it came from, for diagnostics: an element id or tag and line
    /// (SVG), an entity type and handle (DXF).
    pub source: String,
}

/// A layer (DXF layer, SVG top-level group or Inkscape layer).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// Name.
    pub name: String,
    /// Colour, RGB.
    pub color: Option<[u8; 3]>,
    /// Visible in the file (off / frozen DXF layers, hidden SVG groups).
    pub visible: bool,
}

/// How sure the reader is of the units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UnitSource {
    /// The file says so (DXF `$INSUNITS`, SVG `width="210mm"`).
    Declared(String),
    /// Nothing in the file says; this is a guess (named).
    Assumed(String),
}

/// The size of one drawing unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Units {
    /// Millimetres per drawing unit.
    pub mm_per_unit: f64,
    /// Where that came from.
    pub source: UnitSource,
}

impl Default for Units {
    fn default() -> Self {
        Units {
            mm_per_unit: 1.0,
            source: UnitSource::Assumed("millimetres".into()),
        }
    }
}

/// The file format of a drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// Scalable Vector Graphics.
    #[default]
    Svg,
    /// Drawing Exchange Format (ASCII or binary).
    Dxf,
}

/// Something a reader skipped, guessed or could not read, with where.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// What happened, for the user.
    pub message: String,
    /// The element or entity it is about.
    pub source: String,
    /// How many times it happened (the same message is counted, not
    /// repeated).
    pub count: usize,
}

/// A drawing read from a file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// The format it was read from.
    pub format: Format,
    /// Shapes, in file order.
    pub shapes: Vec<Shape>,
    /// Layers (at least one).
    pub layers: Vec<Layer>,
    /// Loose points (DXF `POINT`).
    pub points: Vec<(Point2, usize)>,
    /// The units of the coordinates.
    pub units: Units,
    /// Skipped, guessed or unreadable content.
    pub notes: Vec<Note>,
}

impl Drawing {
    /// Adds a note, counting repeats of the same message.
    pub fn note(&mut self, message: impl Into<String>, source: impl Into<String>) {
        let message = message.into();
        if let Some(n) = self.notes.iter_mut().find(|n| n.message == message) {
            n.count += 1;
            return;
        }
        self.notes.push(Note {
            message,
            source: source.into(),
            count: 1,
        });
    }

    /// The index of layer `name`, added (visible) when new.
    pub fn layer(&mut self, name: &str) -> usize {
        if let Some(i) = self.layers.iter().position(|l| l.name == name) {
            return i;
        }
        self.layers.push(Layer {
            name: name.to_string(),
            color: None,
            visible: true,
        });
        self.layers.len() - 1
    }

    /// Number of segments of all shapes.
    pub fn segment_count(&self) -> usize {
        self.shapes
            .iter()
            .flat_map(|s| &s.contours)
            .map(|c| c.segs.len())
            .sum()
    }

    /// Bounding box of everything (`None` when empty).
    pub fn bounds(&self) -> Option<(Point2, Point2)> {
        let mut lo = Point2::splat(f64::INFINITY);
        let mut hi = Point2::splat(f64::NEG_INFINITY);
        for s in self
            .shapes
            .iter()
            .flat_map(|s| &s.contours)
            .flat_map(|c| &c.segs)
        {
            let (a, b) = s.bounds();
            lo = lo.min(a);
            hi = hi.max(b);
        }
        for (p, _) in &self.points {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        lo.x.is_finite().then_some((lo, hi))
    }

    /// Only the shapes and points on `layers` (`None`: the visible layers,
    /// as [`heal::HealOptions::layers`] reads it). The layer list is kept,
    /// so layer indices stay valid. Placement uses this, so the anchor and
    /// a fit to a size are those of what is inserted.
    pub fn on_layers(&self, layers: Option<&[usize]>) -> Drawing {
        let take = |l: usize| match layers {
            Some(list) => list.contains(&l),
            None => self.layers.get(l).is_none_or(|x| x.visible),
        };
        Drawing {
            format: self.format,
            shapes: self
                .shapes
                .iter()
                .filter(|s| take(s.layer))
                .cloned()
                .collect(),
            layers: self.layers.clone(),
            points: self
                .points
                .iter()
                .filter(|(_, l)| take(*l))
                .copied()
                .collect(),
            units: self.units.clone(),
            notes: self.notes.clone(),
        }
    }

    /// The drawing under `xf` (exact, see [`Seg::transformed`]).
    pub fn transformed(&self, xf: &Affine2) -> Drawing {
        let mut d = self.clone();
        for s in &mut d.shapes {
            for c in &mut s.contours {
                for seg in &mut c.segs {
                    *seg = seg.transformed(xf);
                }
            }
        }
        for (p, _) in &mut d.points {
            *p = xf.apply(*p);
        }
        d
    }
}

// ---------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------

/// Reports how far a long read has got and lets the caller cancel it. The
/// callback gets a fraction in `[0, 1]` and returns `false` to cancel.
#[derive(Clone, Copy)]
pub struct Progress<'a> {
    callback: Option<&'a (dyn Fn(f32) -> bool + Sync)>,
}

impl<'a> Progress<'a> {
    /// No reporting.
    pub const NONE: Progress<'static> = Progress { callback: None };

    /// Reports to `callback`.
    pub fn new(callback: &'a (dyn Fn(f32) -> bool + Sync)) -> Self {
        Progress {
            callback: Some(callback),
        }
    }

    /// Reports `fraction`; `Err` when the caller cancelled.
    pub fn report(&self, fraction: f32) -> Result<(), Cancelled> {
        match self.callback {
            Some(f) if !f(fraction.clamp(0.0, 1.0)) => Err(Cancelled),
            _ => Ok(()),
        }
    }

    /// The same callback for the part `[from, to]` of the whole.
    pub fn part<'b>(
        &self,
        from: f32,
        to: f32,
        scratch: &'b mut Option<Box<dyn Fn(f32) -> bool + Sync + 'b>>,
    ) -> Progress<'b>
    where
        'a: 'b,
    {
        match self.callback {
            None => Progress { callback: None },
            Some(f) => {
                *scratch = Some(Box::new(move |x: f32| f(from + (to - from) * x)));
                Progress {
                    callback: scratch.as_deref(),
                }
            }
        }
    }
}

/// The reader was cancelled through its [`Progress`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

#[cfg(test)]
mod tests;
