//! Sweep: a profile moved along a path (Sweep, single path).
//! The profile is carried by rotation-minimising frames along the path
//! (Perpendicular orientation) or only translated (Parallel), optionally
//! twisting about the path and scaling towards its end. The result is
//! skinned through stations along the path like a loft.

use crate::builder::build_shells;
use crate::surface::{Piece, cap, chain_is_closed, make_outward, skin};
use crate::{ModelError, ModelResult};
use cad_brep::Body;
use cad_math::{Frame, Point3, Tolerance, Vec3};
use cad_sketch::ProfileSegment;
use std::f64::consts::PI;

/// How the profile turns along the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SweepOrientation {
    /// Stays perpendicular to the path (rotation-minimising frames).
    #[default]
    Perpendicular,
    /// Keeps its orientation (translated only).
    Parallel,
}

/// Sweep options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepParams {
    /// Total twist about the path, radians.
    pub twist: f64,
    /// Scale of the profile at the path's end (1: none), linear along it.
    pub scale: f64,
    /// Orientation.
    pub orientation: SweepOrientation,
}

impl Default for SweepParams {
    fn default() -> Self {
        Self {
            twist: 0.0,
            scale: 1.0,
            orientation: SweepOrientation::Perpendicular,
        }
    }
}

/// A path: pieces in order with their arc-length tables.
struct Path {
    pieces: Vec<Piece>,
    /// Per piece: `(s, length from the path start)` samples.
    tables: Vec<Vec<(f64, f64)>>,
    length: f64,
    turning: f64,
}

impl Path {
    fn new(pieces: Vec<Piece>, corners: bool) -> ModelResult<Self> {
        if pieces.is_empty() {
            return Err(ModelError::Degenerate("the path has no curves".into()));
        }
        for w in pieces.windows(2).filter(|_| !corners) {
            let (a, b) = (w[0].tangent(1.0), w[1].tangent(0.0));
            if a.dot(b) < (2f64.to_radians()).cos() {
                return Err(ModelError::InvalidProfile(
                    "the path has a sharp corner; sweep along tangent-continuous curves \
                     (fillet the corner)"
                        .into(),
                ));
            }
        }
        let mut tables = Vec::with_capacity(pieces.len());
        let mut length = 0.0;
        let mut turning = 0.0;
        for p in &pieces {
            let n = if p.is_line() { 2 } else { 257 };
            let mut table = Vec::with_capacity(n);
            let mut prev = p.at(0.0);
            let mut prev_t = p.tangent(0.0);
            for i in 0..n {
                let s = i as f64 / (n - 1) as f64;
                let q = p.at(s);
                length += q.distance(prev);
                let t = p.tangent(s);
                turning += prev_t.angle_between(t);
                prev = q;
                prev_t = t;
                table.push((s, length));
            }
            tables.push(table);
        }
        if length <= 1e-9 {
            return Err(ModelError::Degenerate("the path has no length".into()));
        }
        Ok(Self {
            pieces,
            tables,
            length,
            turning,
        })
    }

    /// Point and unit tangent at a fraction of the arc length.
    fn at(&self, f: f64) -> (Point3, Vec3) {
        let target = f.clamp(0.0, 1.0) * self.length;
        for (p, table) in self.pieces.iter().zip(&self.tables) {
            let last = table[table.len() - 1].1;
            if target <= last + 1e-12 || std::ptr::eq(p, self.pieces.last().unwrap()) {
                let j = table
                    .partition_point(|(_, l)| *l < target)
                    .clamp(1, table.len() - 1);
                let (s0, l0) = table[j - 1];
                let (s1, l1) = table[j];
                let s = if l1 > l0 {
                    s0 + (s1 - s0) * ((target - l0) / (l1 - l0)).clamp(0.0, 1.0)
                } else {
                    s1
                };
                return (p.at(s), p.tangent(s));
            }
        }
        unreachable!("the last piece takes the rest")
    }

    fn is_line(&self) -> bool {
        self.pieces.len() == 1 && self.pieces[0].is_line()
    }
}

/// An orthonormal frame `(r, b, t)` at a station.
#[derive(Clone, Copy)]
struct Station {
    origin: Point3,
    r: Vec3,
    b: Vec3,
    t: Vec3,
}

fn stations(path: &Path, start_x: Vec3, params: &SweepParams) -> ModelResult<Vec<Station>> {
    let exact = path.is_line() && params.twist == 0.0;
    let step = PI / 24.0;
    let n = if exact {
        2
    } else {
        ((path.turning / step).ceil() as usize + (params.twist.abs() / step).ceil() as usize + 9)
            .clamp(9, 513)
    };
    let (x0, t0) = path.at(0.0);
    let r0 = (start_x - t0 * start_x.dot(t0))
        .try_normalize()
        .or_else(|| t0.any_orthonormal_vector().try_normalize())
        .ok_or_else(|| ModelError::Degenerate("no frame at the path start".into()))?;
    let mut out = vec![Station {
        origin: x0,
        r: r0,
        b: t0.cross(r0),
        t: t0,
    }];
    for i in 1..n {
        let (x, t) = path.at(i as f64 / (n - 1) as f64);
        let prev = out[i - 1];
        let r = match params.orientation {
            SweepOrientation::Parallel => r0,
            SweepOrientation::Perpendicular => {
                // Double reflection (Wang, Jüttler, Zheng, Liu 2008).
                let v1 = x - prev.origin;
                let c1 = v1.length_squared();
                let (rl, tl) = if c1 > 1e-24 {
                    (
                        prev.r - v1 * (2.0 / c1 * v1.dot(prev.r)),
                        prev.t - v1 * (2.0 / c1 * v1.dot(prev.t)),
                    )
                } else {
                    (prev.r, prev.t)
                };
                let v2 = t - tl;
                let c2 = v2.length_squared();
                let r = if c2 > 1e-24 {
                    rl - v2 * (2.0 / c2 * v2.dot(rl))
                } else {
                    rl
                };
                (r - t * r.dot(t)).normalize_or(prev.r)
            }
        };
        let (r, b, t) = match params.orientation {
            SweepOrientation::Parallel => (out[0].r, out[0].b, out[0].t),
            SweepOrientation::Perpendicular => (r, t.cross(r), t),
        };
        out.push(Station { origin: x, r, b, t });
    }
    Ok(out)
}

/// Where a point of the profile (placed at the path start) goes at
/// station `i` of `n`.
fn carry(p: Point3, s0: &Station, si: &Station, f: f64, params: &SweepParams) -> Point3 {
    let d = p - s0.origin;
    let (a, b, c) = (d.dot(s0.r), d.dot(s0.b), d.dot(s0.t));
    let (sin, cos) = (params.twist * f).sin_cos();
    let k = 1.0 + (params.scale - 1.0) * f;
    let (a2, b2) = ((a * cos - b * sin) * k, (a * sin + b * cos) * k);
    si.origin + si.r * a2 + si.b * b2 + si.t * c
}

fn carry_frame(fr: &Frame, s0: &Station, si: &Station, params: &SweepParams) -> Frame {
    let o = carry(fr.origin, s0, si, 1.0, params);
    let x = (carry(fr.origin + fr.x, s0, si, 1.0, params) - o).normalize();
    let y0 = carry(fr.origin + fr.y, s0, si, 1.0, params) - o;
    let y = (y0 - x * y0.dot(x)).normalize();
    Frame {
        origin: o,
        x,
        y,
        z: x.cross(y),
    }
}

/// Sweeps profile loops (in `profile_frame`; the first is the outer one
/// when `solid`) along a path chain (in `path_frame`). `solid` caps closed
/// loops into a solid; otherwise the result is a surface body (loops may
/// be open).
#[allow(clippy::too_many_arguments)]
pub fn sweep(
    loops: &[&[ProfileSegment]],
    profile_frame: &Frame,
    path: &[ProfileSegment],
    path_frame: &Frame,
    params: &SweepParams,
    solid: bool,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    if loops.iter().all(|l| l.is_empty()) {
        return Err(ModelError::Degenerate("nothing to sweep".into()));
    }
    if params.scale.is_nan() || params.scale <= 0.0 {
        return Err(ModelError::Degenerate(
            "the end scale must be positive".into(),
        ));
    }
    let pieces = path.iter().map(|s| Piece::of(s, path_frame)).collect();
    sweep_along(loops, profile_frame, pieces, params, solid, feature, tol)
}

/// Sweeps profile loops along a path in space: curves over parameter
/// intervals, in order, joined head to tail (e.g. a helix).
pub fn sweep_along_curves(
    loops: &[&[ProfileSegment]],
    profile_frame: &Frame,
    path: &[(cad_geom::Curve3, cad_math::Interval)],
    params: &SweepParams,
    solid: bool,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    let pieces = path
        .iter()
        .map(|(c, iv)| Piece {
            curve: c.clone(),
            interval: *iv,
            reversed: false,
        })
        .collect();
    sweep_along(loops, profile_frame, pieces, params, solid, feature, tol)
}

fn sweep_along(
    loops: &[&[ProfileSegment]],
    profile_frame: &Frame,
    pieces: Vec<Piece>,
    params: &SweepParams,
    solid: bool,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    let path = Path::new(pieces, false)?;
    let st = stations(&path, profile_frame.x, params)?;
    let n = st.len();
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let vparams: Vec<f64> = (0..n).map(|i| i as f64 / (n - 1) as f64).collect();
    let mut skins = Vec::with_capacity(loops.len());
    for (li, lp) in loops.iter().enumerate() {
        if lp.is_empty() {
            continue;
        }
        let closed = chain_is_closed(lp, &tol);
        if solid && !closed {
            return Err(ModelError::InvalidProfile(
                "a solid sweep needs closed profiles".into(),
            ));
        }
        let pieces: Vec<Piece> = lp.iter().map(|s| Piece::of(s, profile_frame)).collect();
        let base: Vec<Vec<Point3>> = pieces
            .iter()
            .map(|p| {
                let m = p.sample_count();
                (0..m).map(|j| p.at(j as f64 / (m - 1) as f64)).collect()
            })
            .collect();
        let samples: Vec<Vec<Vec<Point3>>> = st
            .iter()
            .enumerate()
            .map(|(i, si)| {
                let f = vparams[i];
                base.iter()
                    .map(|piece| {
                        piece
                            .iter()
                            .map(|q| carry(*q, &st[0], si, f, params))
                            .collect()
                    })
                    .collect()
            })
            .collect();
        skins.push(skin(
            &mut body, &samples, &vparams, closed, feature, li as u64,
        )?);
    }
    if solid {
        let end = carry_frame(profile_frame, &st[0], &st[n - 1], params);
        cap(&mut body, &skins, (*profile_frame, end), feature);
    }
    build_shells(&mut body);
    if solid {
        make_outward(&mut body);
    }
    Ok(body)
}

/// Points and unit tangents along a chain of sketch curves (in `frame`) at
/// `count` stations: `spacing` apart from the start, or spread evenly from
/// end to end when `spacing` is `None`.
pub fn path_stations(
    chain: &[ProfileSegment],
    frame: &Frame,
    count: usize,
    spacing: Option<f64>,
) -> ModelResult<Vec<(Point3, Vec3)>> {
    let path = Path::new(chain.iter().map(|s| Piece::of(s, frame)).collect(), true)?;
    let n = count.max(1);
    Ok((0..n)
        .map(|i| {
            let f = match spacing {
                Some(d) => d * i as f64 / path.length,
                None if n > 1 => i as f64 / (n - 1) as f64,
                None => 0.0,
            };
            path.at(f.min(1.0))
        })
        .collect())
}
