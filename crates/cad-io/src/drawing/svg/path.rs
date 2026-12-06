//! SVG path data (`<path d>`) and number lists, parsed byte by byte.
//!
//! Geometry comes out in the element's own coordinates (SVG's y-down user
//! space); the reader transforms it afterwards. Elliptical arcs are
//! converted from SVG's endpoint form to the centre form of [`Seg::Arc`]
//! exactly as the SVG specification's implementation notes describe
//! (appendix F.6.5/F.6.6), never approximated by Béziers.

use super::super::{Contour, Seg};
use cad_math::{Point2, Vec2};
use std::f64::consts::TAU;

/// A cursor over number lists: SVG's `comma-wsp` separated numbers.
pub(super) struct Scanner<'a> {
    s: &'a [u8],
    pub(super) pos: usize,
}

/// Why a number could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NumError {
    /// Not a number here.
    Syntax,
    /// A number too large for `f64` (or otherwise not finite).
    NonFinite,
}

impl<'a> Scanner<'a> {
    pub(super) fn new(s: &'a str) -> Self {
        Scanner {
            s: s.as_bytes(),
            pos: 0,
        }
    }

    pub(super) fn at_end(&self) -> bool {
        self.pos >= self.s.len()
    }

    pub(super) fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    pub(super) fn skip_ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0C') = self.peek() {
            self.pos += 1;
        }
    }

    /// Whitespace, at most one comma, whitespace.
    pub(super) fn skip_sep(&mut self) {
        self.skip_ws();
        if self.peek() == Some(b',') {
            self.pos += 1;
            self.skip_ws();
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        self.pos - start
    }

    /// A number (`-.5e-3`, `1.5.5` reads `1.5` then `.5`), then separators.
    pub(super) fn number(&mut self) -> Result<f64, NumError> {
        self.skip_ws();
        let start = self.pos;
        if let Some(b'+' | b'-') = self.peek() {
            self.pos += 1;
        }
        let mut n = self.digits();
        if self.peek() == Some(b'.') {
            self.pos += 1;
            n += self.digits();
        }
        if n == 0 {
            self.pos = start;
            return Err(NumError::Syntax);
        }
        if let Some(b'e' | b'E') = self.peek() {
            let save = self.pos;
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            if self.digits() == 0 {
                // `1em`, `2ex`: the `e` is not an exponent.
                self.pos = save;
            }
        }
        let text = std::str::from_utf8(&self.s[start..self.pos]).map_err(|_| NumError::Syntax)?;
        let v: f64 = text.parse().map_err(|_| NumError::Syntax)?;
        if !v.is_finite() {
            return Err(NumError::NonFinite);
        }
        self.skip_sep();
        Ok(v)
    }

    /// An arc flag: a single `0` or `1`, separators optional.
    fn flag(&mut self) -> Result<bool, NumError> {
        self.skip_ws();
        let f = match self.peek() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err(NumError::Syntax),
        };
        self.pos += 1;
        self.skip_sep();
        Ok(f)
    }

    /// The rest of the input from the cursor (for unit suffixes).
    pub(super) fn rest(&self) -> &'a [u8] {
        &self.s[self.pos.min(self.s.len())..]
    }
}

/// All the numbers of a list (`points`, `viewBox`); `Err` at the first
/// thing that is not one.
pub(super) fn number_list(s: &str) -> Result<Vec<f64>, NumError> {
    let mut sc = Scanner::new(s);
    let mut out = Vec::new();
    sc.skip_ws();
    while !sc.at_end() {
        out.push(sc.number()?);
    }
    Ok(out)
}

/// The numbers of a list up to the first error, and whether there was one.
pub(super) fn numbers_until_error(s: &str) -> (Vec<f64>, bool) {
    let mut sc = Scanner::new(s);
    let mut out = Vec::new();
    sc.skip_ws();
    while !sc.at_end() {
        match sc.number() {
            Ok(v) => out.push(v),
            Err(_) => return (out, true),
        }
    }
    (out, false)
}

/// Are two points the same up to rounding of coordinates of this size?
pub(super) fn same_point(a: Point2, b: Point2) -> bool {
    let scale = 1.0f64.max(a.x.abs()).max(a.y.abs());
    (a - b).abs().max_element() <= 1e-12 * scale
}

/// The SVG elliptical arc from `p1` to `p2` (endpoint parameterisation)
/// as a centre-form arc: `None` when the endpoints coincide (the arc is
/// omitted), a line when a radius is zero. Radii too small to span the
/// endpoints are scaled up uniformly. `phi_deg` is the x-axis rotation in
/// degrees, in the same (y-down) frame as the points.
pub(super) fn arc_seg(
    p1: Point2,
    rx: f64,
    ry: f64,
    phi_deg: f64,
    large: bool,
    sweep: bool,
    p2: Point2,
) -> Option<Seg> {
    if p1 == p2 {
        return None;
    }
    let line = Seg::Line { a: p1, b: p2 };
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || !rx.is_finite() || !ry.is_finite() {
        return Some(line);
    }
    let phi = (phi_deg % 360.0).to_radians();
    let (s, c) = phi.sin_cos();
    // Step 1: the midpoint-relative start in the ellipse's frame.
    let dx2 = (p1.x - p2.x) * 0.5;
    let dy2 = (p1.y - p2.y) * 0.5;
    let x1p = c * dx2 + s * dy2;
    let y1p = -s * dx2 + c * dy2;
    // Radii correction (F.6.6): scale up when the ellipse cannot reach.
    let (a, b) = (x1p / rx, y1p / ry);
    let lambda = a * a + b * b;
    if !lambda.is_finite() || lambda <= 0.0 {
        return Some(line);
    }
    let coef_sq = if lambda >= 1.0 {
        let k = lambda.sqrt();
        rx *= k;
        ry *= k;
        0.0
    } else {
        // (rx²ry² − rx²y1'² − ry²x1'²) / (rx²y1'² + ry²x1'²), divided
        // through by rx²ry² so huge radii do not overflow.
        (1.0 - lambda) / lambda
    };
    let mut coef = coef_sq.max(0.0).sqrt();
    if large == sweep {
        coef = -coef;
    }
    // Step 2: the centre in the ellipse's frame, step 3: in the user frame.
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = c * cxp - s * cyp + (p1.x + p2.x) * 0.5;
    let cy = s * cxp + c * cyp + (p1.y + p2.y) * 0.5;
    // Step 4: the start angle and the sweep.
    let (ux, uy) = ((x1p - cxp) / rx, (y1p - cyp) / ry);
    let (vx, vy) = ((-x1p - cxp) / rx, (-y1p - cyp) / ry);
    let t0 = uy.atan2(ux);
    let mut dt = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    if !sweep && dt > 0.0 {
        dt -= TAU;
    } else if sweep && dt < 0.0 {
        dt += TAU;
    }
    let seg = Seg::Arc {
        c: Point2::new(cx, cy),
        rx,
        ry,
        rot: phi,
        t0,
        sweep: dt,
    };
    let finite = [cx, cy, rx, ry, t0, dt].iter().all(|v| v.is_finite());
    Some(if finite { seg } else { line })
}

/// A parsed `d` attribute: its sub-paths and the first error, if any (the
/// geometry before the error is kept, as SVG renderers do).
pub(super) struct PathData {
    pub(super) contours: Vec<Contour>,
    pub(super) error: Option<String>,
}

/// Which kind of control point the previous command left (for `S`/`T`).
#[derive(Clone, Copy)]
enum LastCtrl {
    None,
    Cubic(Point2),
    Quad(Point2),
}

struct Builder {
    contours: Vec<Contour>,
    cur: Contour,
}

impl Builder {
    fn push(&mut self, seg: Seg) {
        self.cur.segs.push(seg);
    }

    fn line(&mut self, a: Point2, b: Point2) {
        if a != b {
            self.push(Seg::Line { a, b });
        }
    }

    fn finish(&mut self, closed: bool) {
        if self.cur.segs.is_empty() {
            self.cur.closed = false;
            return;
        }
        self.cur.closed = closed;
        self.contours.push(std::mem::take(&mut self.cur));
    }
}

/// Parses path data into contours (in the path's own coordinates).
pub(super) fn parse_path(d: &str) -> PathData {
    let mut sc = Scanner::new(d);
    let mut b = Builder {
        contours: Vec::new(),
        cur: Contour::default(),
    };
    let mut cur = Point2::ZERO;
    let mut start = Point2::ZERO;
    let mut last = LastCtrl::None;
    let mut prev: Option<u8> = None;
    let mut error = None;

    sc.skip_ws();
    while !sc.at_end() {
        let at = sc.pos;
        let next = sc.peek().unwrap_or(0);
        let cmd = if next.is_ascii_alphabetic() {
            sc.pos += 1;
            next
        } else {
            match prev {
                Some(b'M') => b'L',
                Some(b'm') => b'l',
                Some(b'Z' | b'z') | None => {
                    error = Some(format!(
                        "unexpected '{}' at offset {at}",
                        char::from(next).escape_default()
                    ));
                    break;
                }
                Some(p) => p,
            }
        };
        if prev.is_none() && !matches!(cmd, b'M' | b'm') {
            error = Some("path data must start with a moveto (M)".to_string());
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { cur } else { Vec2::ZERO };
        let result: Result<(), NumError> = (|| {
            let pt = |sc: &mut Scanner| -> Result<Point2, NumError> {
                let x = sc.number()?;
                let y = sc.number()?;
                Ok(Point2::new(x, y) + base)
            };
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    let p = pt(&mut sc)?;
                    b.finish(false);
                    cur = p;
                    start = p;
                    last = LastCtrl::None;
                }
                b'Z' => {
                    if !same_point(cur, start) {
                        b.line(cur, start);
                    }
                    b.finish(true);
                    cur = start;
                    last = LastCtrl::None;
                }
                b'L' => {
                    let p = pt(&mut sc)?;
                    b.line(cur, p);
                    cur = p;
                    last = LastCtrl::None;
                }
                b'H' => {
                    let x = sc.number()? + base.x;
                    let p = Point2::new(x, cur.y);
                    b.line(cur, p);
                    cur = p;
                    last = LastCtrl::None;
                }
                b'V' => {
                    let y = sc.number()? + base.y;
                    let p = Point2::new(cur.x, y);
                    b.line(cur, p);
                    cur = p;
                    last = LastCtrl::None;
                }
                b'C' | b'S' => {
                    let c1 = if cmd.eq_ignore_ascii_case(&b'C') {
                        pt(&mut sc)?
                    } else {
                        match last {
                            LastCtrl::Cubic(c2) => cur + (cur - c2),
                            _ => cur,
                        }
                    };
                    let c2 = pt(&mut sc)?;
                    let p = pt(&mut sc)?;
                    if !(cur == c1 && c1 == c2 && c2 == p) {
                        b.push(Seg::Cubic([cur, c1, c2, p]));
                    }
                    cur = p;
                    last = LastCtrl::Cubic(c2);
                }
                b'Q' | b'T' => {
                    let q = if cmd.eq_ignore_ascii_case(&b'Q') {
                        pt(&mut sc)?
                    } else {
                        match last {
                            LastCtrl::Quad(q) => cur + (cur - q),
                            _ => cur,
                        }
                    };
                    let p = pt(&mut sc)?;
                    if !(cur == q && q == p) {
                        b.push(Seg::Quad([cur, q, p]));
                    }
                    cur = p;
                    last = LastCtrl::Quad(q);
                }
                b'A' => {
                    let rx = sc.number()?;
                    let ry = sc.number()?;
                    let phi = sc.number()?;
                    let large = sc.flag()?;
                    let sweep = sc.flag()?;
                    let p = pt(&mut sc)?;
                    if let Some(seg) = arc_seg(cur, rx, ry, phi, large, sweep, p) {
                        b.push(seg);
                    }
                    cur = p;
                    last = LastCtrl::None;
                }
                _ => return Err(NumError::Syntax),
            }
            Ok(())
        })();
        if let Err(e) = result {
            error = Some(match e {
                NumError::NonFinite => format!("number out of range near offset {}", sc.pos),
                NumError::Syntax
                    if !cmd.is_ascii_alphabetic() || !b"MmZzLlHhVvCcSsQqTtAa".contains(&cmd) =>
                {
                    format!(
                        "unknown command '{}' at offset {at}",
                        char::from(cmd).escape_default()
                    )
                }
                NumError::Syntax => format!(
                    "bad or missing argument for '{}' near offset {}",
                    char::from(cmd),
                    sc.pos
                ),
            });
            break;
        }
        prev = Some(cmd);
        sc.skip_ws();
    }
    b.finish(false);
    PathData {
        contours: b.contours,
        error,
    }
}
