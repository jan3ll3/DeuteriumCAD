//! A healed drawing as sketch geometry.
//!
//! Every node of the [`Healed`] network becomes one point entity that all
//! the curves ending there share, so the imported outlines are connected
//! without a single constraint and cost the solver nothing until the user
//! constrains them. The curves are exact:
//!
//! - lines are lines;
//! - circular arcs are arcs, full circles circles;
//! - a full ellipse is an ellipse; a part of an ellipse is a run of conics
//!   of at most a quarter turn each (a conic is an exact rational
//!   quadratic: the ellipse's image of a circular arc of parameter sweep
//!   `θ` has middle weight `cos(θ/2)`, so `rho = w / (1 + w)`);
//! - quadratic and cubic Béziers are control point splines of degree 2
//!   and 3 (one Bézier span, so the same curve);
//! - clamped non-rational NURBS of degree 1 to 5 keep their control points
//!   and knots; other NURBS (rational, unclamped, higher degree) become fit
//!   point splines through points of the curve, which is noted.

use super::Seg;
use super::heal::Healed;
use cad_math::{Point2, Vec2};
use cad_sketch::{Entity, EntityId, Sketch};
use std::f64::consts::FRAC_PI_2;

/// How the curves are made.
#[derive(Clone, Debug, PartialEq)]
pub struct ToSketchOptions {
    /// Make everything construction geometry.
    pub construction: bool,
    /// Relative difference of the two radii below which an elliptical arc
    /// counts as circular.
    pub circle_tolerance: f64,
}

impl Default for ToSketchOptions {
    fn default() -> Self {
        ToSketchOptions {
            construction: false,
            circle_tolerance: 1e-9,
        }
    }
}

/// What was added to the sketch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inserted {
    /// The new curves, in the order of the healed curves (a partial
    /// ellipse gives several conics).
    pub curves: Vec<EntityId>,
    /// Every new entity (points included).
    pub entities: Vec<EntityId>,
    /// Counts by kind: lines, arcs, circles, ellipses, conics, splines.
    pub counts: Counts,
    /// What had to be approximated.
    pub notes: Vec<String>,
}

/// Counts of the curves made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Lines.
    pub lines: usize,
    /// Circular arcs.
    pub arcs: usize,
    /// Circles.
    pub circles: usize,
    /// Ellipses.
    pub ellipses: usize,
    /// Conics (pieces of ellipses).
    pub conics: usize,
    /// Splines.
    pub splines: usize,
    /// Loose points.
    pub points: usize,
}

struct Builder<'a> {
    sk: &'a mut Sketch,
    nodes: Vec<Option<EntityId>>,
    positions: &'a [Point2],
    out: Inserted,
    construction: bool,
}

impl Builder<'_> {
    fn point(&mut self, p: Point2) -> EntityId {
        let id = self.sk.add_point(p);
        self.out.entities.push(id);
        id
    }

    fn node(&mut self, n: usize) -> EntityId {
        if let Some(id) = self.nodes[n] {
            return id;
        }
        let id = self.point(self.positions[n]);
        self.nodes[n] = Some(id);
        id
    }

    fn curve(&mut self, e: Entity) -> EntityId {
        let id = self.sk.add_entity(e);
        if self.construction {
            self.sk.set_construction(id, true);
        }
        self.out.entities.push(id);
        self.out.curves.push(id);
        id
    }
}

/// Adds `healed` to `sk`.
pub fn add_to_sketch(sk: &mut Sketch, healed: &Healed, opts: &ToSketchOptions) -> Inserted {
    let mut b = Builder {
        sk,
        nodes: vec![None; healed.nodes.len()],
        positions: &healed.nodes,
        out: Inserted::default(),
        construction: opts.construction,
    };
    let mut approximated = 0usize;
    for c in &healed.curves {
        match &c.seg {
            Seg::Line { .. } => {
                let (s, e) = (b.node(c.start), b.node(c.end));
                b.curve(Entity::Line { start: s, end: e });
                b.out.counts.lines += 1;
            }
            Seg::Arc {
                c: center,
                rx,
                ry,
                rot,
                t0,
                sweep,
            } => {
                let circular = (rx - ry).abs() <= opts.circle_tolerance * rx.max(*ry);
                let full = c.seg.is_full_ellipse();
                match (circular, full) {
                    (true, true) => {
                        let cp = b.point(*center);
                        b.curve(Entity::Circle {
                            center: cp,
                            radius: (rx + ry) * 0.5,
                        });
                        b.out.counts.circles += 1;
                    }
                    (true, false) => {
                        let cp = b.point(*center);
                        let (s, e) = (b.node(c.start), b.node(c.end));
                        // Arcs run counter-clockwise from start to end.
                        let (start, end) = if *sweep > 0.0 { (s, e) } else { (e, s) };
                        b.curve(Entity::Arc {
                            center: cp,
                            start,
                            end,
                        });
                        b.out.counts.arcs += 1;
                    }
                    (false, true) => {
                        let cp = b.point(*center);
                        let major = b.point(*center + Vec2::from_angle(*rot) * *rx);
                        b.curve(Entity::Ellipse {
                            center: cp,
                            major,
                            minor: *ry,
                        });
                        b.out.counts.ellipses += 1;
                    }
                    (false, false) => {
                        let pieces = ((sweep.abs() / FRAC_PI_2) - 1e-9).ceil().max(1.0) as usize;
                        let theta = sweep / pieces as f64;
                        let half = (theta * 0.5).cos();
                        let rho = half / (1.0 + half);
                        let frame = Vec2::from_angle(*rot);
                        let at = |t: f64, scale: f64| {
                            *center + frame.rotate(Vec2::new(rx * t.cos(), ry * t.sin())) * scale
                        };
                        let mut prev = b.node(c.start);
                        for k in 0..pieces {
                            let ta = t0 + theta * k as f64;
                            let next = if k + 1 == pieces {
                                b.node(c.end)
                            } else {
                                b.point(at(ta + theta, 1.0))
                            };
                            let apex = b.point(at(ta + theta * 0.5, 1.0 / half));
                            b.curve(Entity::Conic {
                                start: prev,
                                end: next,
                                apex,
                                rho,
                            });
                            b.out.counts.conics += 1;
                            prev = next;
                        }
                    }
                }
            }
            Seg::Quad([_, p1, _]) => {
                let s = b.node(c.start);
                let m = b.point(*p1);
                let e = b.node(c.end);
                b.curve(spline(vec![s, m, e], 2, None));
                b.out.counts.splines += 1;
            }
            Seg::Cubic([_, p1, p2, _]) => {
                let s = b.node(c.start);
                let m1 = b.point(*p1);
                let m2 = b.point(*p2);
                let e = b.node(c.end);
                b.curve(spline(vec![s, m1, m2, e], 3, None));
                b.out.counts.splines += 1;
            }
            Seg::Nurbs {
                degree,
                knots,
                ctrl,
                weights,
            } => {
                let p = *degree;
                let clamped = knots.len() == ctrl.len() + p + 1
                    && ctrl.len() > p
                    && knots[..=p].iter().all(|k| *k == knots[0])
                    && knots[knots.len() - p - 1..]
                        .iter()
                        .all(|k| *k == knots[knots.len() - 1]);
                let rational = weights.iter().any(|w| (w - 1.0).abs() > 1e-12);
                let closed = c.start == c.end;
                if clamped && !rational && (1..=5).contains(&p) && !closed {
                    let mut pts = vec![b.node(c.start)];
                    for q in &ctrl[1..ctrl.len() - 1] {
                        pts.push(b.point(*q));
                    }
                    pts.push(b.node(c.end));
                    let uniform = is_clamped_uniform(knots, p, ctrl.len());
                    b.curve(spline(pts, p, (!uniform).then(|| knots.clone())));
                } else {
                    // Through points of the curve (an interpolating cubic).
                    approximated += 1;
                    let n = (ctrl.len() * 3).clamp(8, 400);
                    let mut pts = vec![b.node(c.start)];
                    let last = if closed { n } else { n - 1 };
                    for i in 1..last {
                        pts.push(b.point(c.seg.at(i as f64 / (n - 1) as f64)));
                    }
                    if !closed {
                        pts.push(b.node(c.end));
                    }
                    b.curve(Entity::Spline {
                        points: pts,
                        degree: 3,
                        closed,
                        fit: true,
                        handles: Vec::new(),
                        curvature: Vec::new(),
                        knots: None,
                    });
                }
                b.out.counts.splines += 1;
            }
        }
    }
    for p in &healed.points {
        b.point(*p);
        b.out.counts.points += 1;
    }
    if approximated > 0 {
        b.out.notes.push(format!(
            "{approximated} spline(s) that are rational, unclamped or above degree 5 were \
             made as fit point splines through points of the curve"
        ));
    }
    b.out
}

fn spline(points: Vec<EntityId>, degree: usize, knots: Option<Vec<f64>>) -> Entity {
    Entity::Spline {
        points,
        degree,
        closed: false,
        fit: false,
        handles: Vec::new(),
        curvature: Vec::new(),
        knots,
    }
}

/// Is `knots` the clamped uniform vector the sketch assumes when a spline
/// has no knots of its own (up to an affine change of parameter)?
fn is_clamped_uniform(knots: &[f64], p: usize, n: usize) -> bool {
    let (a, b) = (knots[0], knots[knots.len() - 1]);
    if b <= a {
        return false;
    }
    let spans = n - p;
    (0..=spans).all(|i| {
        let want = a + (b - a) * i as f64 / spans as f64;
        (knots[p + i] - want).abs() <= 1e-12 * (b - a)
    })
}

#[cfg(test)]
mod tests;
