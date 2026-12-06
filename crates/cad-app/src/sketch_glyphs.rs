//! On-screen display of constraints and dimensions.
//!
//! The layout functions are pure (sketch coordinates in, sketch coordinates
//! out) so they can be tested; the `paint_*` functions draw the result with
//! egui painter primitives only (no font glyphs, which the default fonts may
//! lack).

use crate::sketch_tools::left;
use cad_math::Vec2;
use cad_sketch::{ConstraintId, ConstraintKind, Entity, EntityId, Sketch};
use egui::{Color32, Painter, Pos2, Stroke, vec2};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

// ---------------------------------------------------------------------
// Constraint glyphs
// ---------------------------------------------------------------------

/// The picture drawn for a constraint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphKind {
    /// Horizontal line or aligned points.
    Horizontal,
    /// Vertical line or aligned points.
    Vertical,
    /// Perpendicular lines.
    Perpendicular,
    /// Parallel lines.
    Parallel,
    /// Equal length or radius.
    Equal,
    /// Tangent curves.
    Tangent,
    /// Concentric circles/arcs.
    Concentric,
    /// A point on a curve (the coincident badge).
    Coincident,
    /// Midpoint of a line or arc.
    Midpoint,
    /// Fixed geometry.
    Fix,
    /// Symmetric points, lines or arcs/circles.
    Symmetric,
    /// Collinear lines.
    Collinear,
    /// Curvature (G2) continuity at a joint.
    Curvature,
    /// An offset curve (the glyph shows on the offset curves;
    /// the distance is the offset's dimension).
    Offset,
    /// A rectangular sketch pattern (not a constraint: see
    /// [`pattern_glyph_specs`]).
    RectangularPattern,
    /// A circular sketch pattern.
    CircularPattern,
}

/// Where the glyph of each pattern goes: next to its original (the first
/// source) for a rectangular pattern, at its centre for a circular one.
pub fn pattern_glyph_specs(sk: &Sketch) -> Vec<(cad_sketch::PatternId, Vec2, GlyphKind)> {
    use cad_sketch::PatternLayout;
    sk.patterns
        .iter()
        .filter_map(|(pid, p)| match p.layout {
            PatternLayout::Circular { center, .. } => {
                Some((*pid, center.position(sk)?, GlyphKind::CircularPattern))
            }
            PatternLayout::Rectangular { .. } => {
                let first = *p.sources.first()?;
                let (at, _) = entity_anchor(sk, first)?;
                Some((*pid, at, GlyphKind::RectangularPattern))
            }
        })
        .collect()
}

/// The glyph for a geometric (non-dimensional) constraint. (A coincidence
/// of two points has the coincident picture but is not drawn, see
/// [`glyph_specs`].)
pub fn glyph_kind(k: &ConstraintKind) -> Option<GlyphKind> {
    use ConstraintKind::*;
    Some(match k {
        Coincident(..) | PointOnCurve(..) => GlyphKind::Coincident,
        Fix(..) => GlyphKind::Fix,
        Horizontal(..) | HorizontalPoints(..) => GlyphKind::Horizontal,
        Vertical(..) | VerticalPoints(..) => GlyphKind::Vertical,
        Parallel(..) => GlyphKind::Parallel,
        Perpendicular(..) => GlyphKind::Perpendicular,
        Equal(..) => GlyphKind::Equal,
        Tangent(..) => GlyphKind::Tangent,
        Concentric(..) => GlyphKind::Concentric,
        Midpoint(..) => GlyphKind::Midpoint,
        Symmetric(..) => GlyphKind::Symmetric,
        Collinear(..) => GlyphKind::Collinear,
        Offset(..) => GlyphKind::Offset,
        Curvature(..) => GlyphKind::Curvature,
        Distance(..)
        | PointLineDistance(..)
        | LinearDiameter(..)
        | HorizontalDistance(..)
        | VerticalDistance(..)
        | Length(..)
        | Angle(..)
        | Radius(..)
        | Diameter(..)
        | ConcentricDistance(..) => return None,
    })
}

/// Where a constraint glyph sits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphSpec {
    /// The constraint.
    pub constraint: ConstraintId,
    /// Which picture.
    pub kind: GlyphKind,
    /// Entity the glyph is attached to; glyphs of one entity are laid out
    /// side by side.
    pub owner: EntityId,
    /// Anchor in sketch coordinates.
    pub at: Vec2,
    /// Direction away from the entity (sketch coordinates).
    pub side: Vec2,
}

/// Anchor of an entity for a glyph: a point on it and the direction away
/// from it.
pub fn entity_anchor(sk: &Sketch, id: EntityId) -> Option<(Vec2, Vec2)> {
    match sk.entities.get(&id)? {
        Entity::Point { pos } => Some((*pos, Vec2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2))),
        Entity::Line { start, end } => {
            let (a, b) = (sk.point(*start).ok()?, sk.point(*end).ok()?);
            let u = (b - a).try_normalize().unwrap_or(Vec2::X);
            Some(((a + b) * 0.5, left(u)))
        }
        Entity::Circle { center, radius } => {
            let c = sk.point(*center).ok()?;
            let d = Vec2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2);
            Some((c + d * *radius, d))
        }
        Entity::Arc { center, .. } => {
            let c = sk.point(*center).ok()?;
            let g = sk.curve(id)?;
            let p = g.curve.eval((g.interval.t0 + g.interval.t1) * 0.5);
            Some((p, (p - c).try_normalize().unwrap_or(Vec2::X)))
        }
        Entity::Spline { points, .. } => {
            let p = sk.point(*points.first()?).ok()?;
            Some((p, Vec2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2)))
        }
        Entity::Ellipse { center, major, .. } => {
            let (c, m) = (sk.point(*center).ok()?, sk.point(*major).ok()?);
            Some((m, (m - c).try_normalize().unwrap_or(Vec2::X)))
        }
        Entity::Conic { apex, .. } => {
            // The shoulder, on the side away from the apex.
            let g = sk.curve(id)?;
            let p = g.curve.eval(0.5);
            let a = sk.point(*apex).ok()?;
            Some((p, (p - a).try_normalize().unwrap_or(Vec2::X)))
        }
    }
}

fn point_anchor(sk: &Sketch, id: EntityId) -> Option<(Vec2, Vec2)> {
    entity_anchor(sk, id)
}

/// Glyphs for every geometric constraint, in constraint order. Per
/// spec 1.9 and 5.4, two coincident points show neither a dot nor a badge
/// (right-click a point > Delete Coincident separates them), while a point
/// on a curve shows the coincident badge.
pub fn glyph_specs(sk: &Sketch) -> Vec<GlyphSpec> {
    use ConstraintKind::*;
    let mut out = Vec::new();
    for (cid, c) in &sk.constraints {
        let Some(kind) = glyph_kind(&c.kind) else {
            continue;
        };
        let mut push = |owner: EntityId, anchor: Option<(Vec2, Vec2)>| {
            if let Some((at, side)) = anchor {
                out.push(GlyphSpec {
                    constraint: *cid,
                    kind,
                    owner,
                    at,
                    side,
                });
            }
        };
        match &c.kind {
            Horizontal(l) | Vertical(l) => push(*l, entity_anchor(sk, *l)),
            HorizontalPoints(a, b) | VerticalPoints(a, b) => {
                let anchor = match (sk.point(*a), sk.point(*b)) {
                    (Ok(pa), Ok(pb)) => {
                        let u = (pb - pa).try_normalize().unwrap_or(Vec2::X);
                        Some(((pa + pb) * 0.5, left(u)))
                    }
                    _ => None,
                };
                push(*a, anchor);
            }
            Parallel(a, b)
            | Perpendicular(a, b)
            | Equal(a, b)
            | Collinear(a, b)
            | Tangent(a, b)
            | Curvature(a, b)
            | Concentric(a, b) => {
                push(*a, entity_anchor(sk, *a));
                push(*b, entity_anchor(sk, *b));
            }
            Coincident(..) => {}
            PointOnCurve(p, _) | Midpoint(p, _) | Fix(p) => push(*p, point_anchor(sk, *p)),
            Symmetric(a, b, _) => {
                push(*a, point_anchor(sk, *a));
                push(*b, point_anchor(sk, *b));
            }
            Offset(pairs, _) => {
                // On the offset curves and on their originals (a rounded
                // corner's original is a vertex, which carries none).
                let mut done: Vec<EntityId> = Vec::new();
                for id in pairs.iter().flat_map(|p| [p.child, p.parent]) {
                    if done.contains(&id) || !sk.is_curve(id) {
                        continue;
                    }
                    done.push(id);
                    push(id, entity_anchor(sk, id));
                }
            }
            _ => {}
        }
    }
    out
}

/// Tooltip text of a glyph's constraint.
pub fn glyph_tooltip(k: &ConstraintKind) -> String {
    use ConstraintKind::*;
    match k {
        Coincident(..) => "Coincident: the points are at the same place".into(),
        PointOnCurve(..) => "Coincident: the point lies on the curve".into(),
        Fix(..) => "Fixed: it cannot move".into(),
        Horizontal(..) => "Horizontal".into(),
        HorizontalPoints(..) => "Horizontal: the points share a height".into(),
        Vertical(..) => "Vertical".into(),
        VerticalPoints(..) => "Vertical: the points share a position".into(),
        Parallel(..) => "Parallel".into(),
        Perpendicular(..) => "Perpendicular".into(),
        Equal(..) => "Equal length or radius".into(),
        Tangent(..) => "Tangent".into(),
        Concentric(..) => "Concentric: the circles share a centre".into(),
        Midpoint(..) => "Midpoint of the line or arc".into(),
        Symmetric(..) => "Symmetric about the line".into(),
        Collinear(..) => "Collinear".into(),
        Offset(..) => {
            "Offset: the curves keep the offset distance from their originals (delete this glyph to break the link)"
                .into()
        }
        Curvature(..) => "Curvature (G2): tangent with the same curvature".into(),
        other => other.name().to_string(),
    }
}

/// Draws a glyph picture inside a square of `size` pixels centred on `c`.
pub fn paint_glyph(p: &Painter, c: Pos2, kind: GlyphKind, color: Color32, size: f32) {
    let k = size / 16.0;
    let pt = |x: f32, y: f32| c + vec2(x * k, y * k);
    let st = Stroke::new(1.3, color);
    let seg = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    };
    match kind {
        GlyphKind::Horizontal => {
            seg((-5.0, 0.0), (5.0, 0.0));
            seg((-5.0, -3.0), (-5.0, 3.0));
            seg((5.0, -3.0), (5.0, 3.0));
        }
        GlyphKind::Vertical => {
            seg((0.0, -5.0), (0.0, 5.0));
            seg((-3.0, -5.0), (3.0, -5.0));
            seg((-3.0, 5.0), (3.0, 5.0));
        }
        GlyphKind::Perpendicular => {
            seg((-5.0, 4.0), (5.0, 4.0));
            seg((0.0, 4.0), (0.0, -5.0));
            seg((0.0, 1.0), (3.0, 1.0));
            seg((3.0, 1.0), (3.0, 4.0));
        }
        GlyphKind::Parallel => {
            seg((-4.0, 5.0), (0.0, -5.0));
            seg((0.0, 5.0), (4.0, -5.0));
        }
        GlyphKind::Equal => {
            seg((-5.0, -2.5), (5.0, -2.5));
            seg((-5.0, 2.5), (5.0, 2.5));
        }
        GlyphKind::Tangent => {
            p.circle_stroke(pt(0.0, 2.0), 4.0 * k, st);
            seg((-6.0, -2.0), (6.0, -2.0));
        }
        GlyphKind::Concentric => {
            p.circle_stroke(c, 2.2 * k, st);
            p.circle_stroke(c, 5.2 * k, st);
        }
        GlyphKind::Coincident => {
            p.circle_stroke(c, 4.5 * k, st);
            p.circle_filled(c, 1.8 * k, color);
        }
        GlyphKind::Midpoint => {
            p.add(egui::Shape::closed_line(
                vec![pt(0.0, -5.0), pt(-5.0, 4.0), pt(5.0, 4.0)],
                st,
            ));
            p.circle_filled(pt(0.0, 1.0), 1.4 * k, color);
        }
        GlyphKind::Fix => {
            p.rect_stroke(
                egui::Rect::from_min_max(pt(-4.0, 0.0), pt(4.0, 5.5)),
                1.0,
                st,
                egui::StrokeKind::Inside,
            );
            let arc: Vec<Pos2> = (0..=8)
                .map(|i| {
                    let a = PI as f32 * i as f32 / 8.0;
                    pt(2.5 * a.cos(), -a.sin() * 3.5)
                })
                .collect();
            p.add(egui::Shape::line(arc, st));
        }
        GlyphKind::Symmetric => {
            p.add(egui::Shape::dashed_line(
                &[pt(0.0, -6.0), pt(0.0, 6.0)],
                Stroke::new(1.0, color),
                2.0 * k,
                1.5 * k,
            ));
            seg((-6.0, 0.0), (-2.0, 0.0));
            seg((-6.0, 0.0), (-4.0, -2.0));
            seg((-6.0, 0.0), (-4.0, 2.0));
            seg((2.0, 0.0), (6.0, 0.0));
            seg((6.0, 0.0), (4.0, -2.0));
            seg((6.0, 0.0), (4.0, 2.0));
        }
        GlyphKind::Collinear => {
            seg((-6.5, 0.0), (-1.5, 0.0));
            seg((1.5, 0.0), (6.5, 0.0));
            p.circle_filled(c, 1.0 * k, color);
        }
        GlyphKind::Offset => {
            // Two nested corners, the outer one offset from the inner.
            seg((-5.5, 5.5), (-5.5, -5.5));
            seg((-5.5, -5.5), (5.5, -5.5));
            seg((-1.5, 5.5), (-1.5, -1.5));
            seg((-1.5, -1.5), (5.5, -1.5));
        }
        GlyphKind::RectangularPattern => {
            // A grid of four squares.
            for (x, y) in [(-5.5, -5.5), (1.0, -5.5), (-5.5, 1.0), (1.0, 1.0)] {
                p.rect_stroke(
                    egui::Rect::from_min_size(pt(x, y), vec2(4.5 * k, 4.5 * k)),
                    0.0,
                    st,
                    egui::StrokeKind::Inside,
                );
            }
        }
        GlyphKind::CircularPattern => {
            // Dots round a centre.
            p.circle_filled(c, 1.2 * k, color);
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                p.circle_stroke(pt(5.0 * a.cos(), 5.0 * a.sin()), 1.4 * k, st);
            }
        }
        GlyphKind::Curvature => {
            // A circle and a curve that leaves it with its bend: the tangent
            // glyph with the line curling round.
            p.circle_stroke(pt(0.0, 2.5), 3.5 * k, st);
            let curl: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let x = -6.5 + 13.0 * i as f32 / 10.0;
                    pt(x, -1.0 + 0.09 * x * x)
                })
                .collect();
            p.add(egui::Shape::line(curl, st));
        }
    }
}

// ---------------------------------------------------------------------
// Dimensions (the pieces shared with the layout in
// `crate::sketch_mode::dimension`)
// ---------------------------------------------------------------------

/// An arrow head.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    /// Tip.
    pub tip: Vec2,
    /// Unit direction the arrow points in.
    pub dir: Vec2,
}

/// An arc drawn for angular dimensions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DimArc {
    /// Centre.
    pub center: Vec2,
    /// Radius.
    pub radius: f64,
    /// Start angle in radians.
    pub start: f64,
    /// Signed sweep in radians.
    pub sweep: f64,
}

/// Middle of the sketch's bounding box (the "inside" side of dimensions).
pub fn sketch_centroid(sk: &Sketch) -> Vec2 {
    let bb = sk.bbox();
    if bb.is_empty() {
        Vec2::ZERO
    } else {
        (bb.min + bb.max) * 0.5
    }
}

/// The formatted value of a dimension.
#[cfg(test)]
pub fn format_dim(kind: &ConstraintKind, value: f64) -> String {
    let num = |v: f64| {
        let s = format!("{v:.4}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s.is_empty() || s == "-0" {
            "0".to_string()
        } else {
            s.to_string()
        }
    };
    match kind {
        ConstraintKind::Angle(..) => format!("{}\u{b0}", num(value.to_degrees())),
        ConstraintKind::Diameter(..) | ConstraintKind::LinearDiameter(..) => {
            format!("\u{d8}{}", num(value))
        }
        ConstraintKind::Radius(..) => format!("R{}", num(value)),
        _ => num(value),
    }
}

/// Draws an arrow head with filled wings.
pub fn paint_arrow(p: &Painter, tip: Pos2, dir: egui::Vec2, color: Color32) {
    let len = 8.0;
    let d = dir.normalized();
    if !d.x.is_finite() || !d.y.is_finite() {
        return;
    }
    let n = vec2(-d.y, d.x);
    let base = tip - d * len;
    p.add(egui::Shape::convex_polygon(
        vec![tip, base + n * (len * 0.3), base - n * (len * 0.3)],
        color,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn close(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn only_geometric_constraints_have_glyphs() {
        use ConstraintKind::*;
        let (a, b, c) = (EntityId(1), EntityId(2), EntityId(3));
        for k in [
            Coincident(a, b),
            PointOnCurve(a, b),
            Fix(a),
            Horizontal(a),
            HorizontalPoints(a, b),
            Vertical(a),
            VerticalPoints(a, b),
            Parallel(a, b),
            Perpendicular(a, b),
            Equal(a, b),
            Tangent(a, b),
            Concentric(a, b),
            Midpoint(a, b),
            Symmetric(a, b, c),
            Collinear(a, b),
            Curvature(a, b),
        ] {
            assert!(glyph_kind(&k).is_some(), "{k:?}");
            assert!(!glyph_tooltip(&k).is_empty());
        }
        for k in [
            Distance(a, b, 1.0),
            PointLineDistance(a, b, 1.0),
            HorizontalDistance(a, b, 1.0),
            VerticalDistance(a, b, 1.0),
            Length(a, 1.0),
            Angle(a, b, 1.0),
            Radius(a, 1.0),
            Diameter(a, 1.0),
        ] {
            assert!(glyph_kind(&k).is_none(), "{k:?}");
            assert!(k.is_dimension());
        }
        assert_eq!(glyph_kind(&Horizontal(a)), Some(GlyphKind::Horizontal));
        assert_eq!(
            glyph_kind(&HorizontalPoints(a, b)),
            Some(GlyphKind::Horizontal)
        );
        assert_eq!(glyph_kind(&VerticalPoints(a, b)), Some(GlyphKind::Vertical));
    }

    #[test]
    fn rectangle_glyphs_sit_on_the_edges() {
        let mut sk = Sketch::new();
        let lines = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
        let specs = glyph_specs(&sk);
        // Horizontal, vertical, horizontal, vertical.
        assert_eq!(specs.len(), 4);
        assert_eq!(specs[0].kind, GlyphKind::Horizontal);
        assert_eq!(specs[1].kind, GlyphKind::Vertical);
        assert_eq!(specs[0].owner, lines[0]);
        assert!(close(specs[0].at, v(5.0, 0.0)));
        assert!(close(specs[1].at, v(10.0, 3.0)));
        // The side direction is perpendicular to the edge.
        for s in &specs {
            assert!((s.side.length() - 1.0).abs() < 1e-9);
        }
        assert!(specs[0].side.x.abs() < 1e-9);
    }

    #[test]
    fn two_entity_constraints_get_two_glyphs() {
        let mut sk = Sketch::new();
        let l1 = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        let l2 = sk.add_line(v(0.0, 5.0), v(10.0, 5.0));
        let c = sk.add_circle(v(20.0, 0.0), 3.0);
        let (s1, e1) = sk.endpoints(l1).unwrap();
        let cid = sk.add_constraint(ConstraintKind::Parallel(l1, l2));
        sk.add_constraint(ConstraintKind::Tangent(l1, c));
        let joined = sk.add_constraint(ConstraintKind::Coincident(s1, e1));
        sk.add_constraint(ConstraintKind::Length(l1, 10.0));
        sk.add_constraint(ConstraintKind::Fix(s1));
        let specs = glyph_specs(&sk);
        assert_eq!(specs.iter().filter(|s| s.constraint == cid).count(), 2);
        // Two coincident points show no glyph (spec 5.4, CST-12).
        assert_eq!(specs.len(), 2 + 2 + 1);
        assert!(specs.iter().all(|s| s.constraint != joined));
        // A point on a curve shows the coincident badge.
        let p = sk.add_point(v(5.0, 5.0));
        let on = sk.add_constraint(ConstraintKind::PointOnCurve(p, l2));
        let specs = glyph_specs(&sk);
        let badge = specs.iter().find(|s| s.constraint == on).expect("a badge");
        assert_eq!((badge.kind, badge.owner), (GlyphKind::Coincident, p));
        let tangent_on_circle = specs
            .iter()
            .find(|s| s.kind == GlyphKind::Tangent && s.owner == c)
            .expect("glyph on the circle");
        // On the circle at 45 degrees.
        assert!(((tangent_on_circle.at - v(20.0, 0.0)).length() - 3.0).abs() < 1e-9);
    }

    #[test]
    fn arc_glyph_sits_on_the_arc() {
        let mut sk = Sketch::new();
        let arc = sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0));
        let (at, side) = entity_anchor(&sk, arc).unwrap();
        assert!((at.length() - 10.0).abs() < 1e-9);
        assert!((at.x - at.y).abs() < 1e-9 && at.x > 0.0);
        assert!(close(side, at / 10.0));
        assert!(entity_anchor(&sk, EntityId(999)).is_none());
    }

    #[test]
    fn dimension_values_are_formatted_by_kind() {
        let a = EntityId(0);
        assert_eq!(format_dim(&ConstraintKind::Length(a, 12.5), 12.5), "12.5");
        assert_eq!(format_dim(&ConstraintKind::Length(a, 12.0), 12.0), "12");
        assert_eq!(
            format_dim(&ConstraintKind::Diameter(a, 8.0), 8.0),
            "\u{d8}8"
        );
        assert_eq!(format_dim(&ConstraintKind::Radius(a, 4.0), 4.0), "R4");
        assert_eq!(
            format_dim(&ConstraintKind::Angle(a, a, 0.5), PI / 6.0),
            "30\u{b0}"
        );
        assert_eq!(
            format_dim(&ConstraintKind::ConcentricDistance(a, a, 2.5), 2.5),
            "2.5"
        );
    }

    #[test]
    fn centroid_is_the_middle_of_the_sketch() {
        let mut sk = Sketch::new();
        assert_eq!(sketch_centroid(&sk), Vec2::ZERO);
        sk.add_rectangle(v(2.0, 4.0), v(12.0, 10.0));
        assert!(close(sketch_centroid(&sk), v(7.0, 7.0)));
    }
}
