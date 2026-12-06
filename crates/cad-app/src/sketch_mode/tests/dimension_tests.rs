//! The Sketch Dimension tool and the dimensions on the canvas
//! (`docs/behaviour/sketch.md` §6, acceptance statements DIM-01 to
//! DIM-19): what the picks make, the placement, the value box, the labels,
//! the right-click entries, the over-constraint question and Scale entire
//! sketch at first dimension, driven through the headless application.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::dimension::{
    self, OVER_CONSTRAINED, Orientation, PlaceOpts, Radial, check_value, label_text, layout,
    orientation_at, pending,
};
use crate::sketch_tools::{FieldError, FieldId, parse_field};
use cad_math::Vec2;
use cad_sketch::{ConstraintId, ConstraintKind, EntityId, Sketch};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use serde_json::json;
use std::f64::consts::PI;

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
        )
        .unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn point(h: &mut Harness, x: f64, y: f64) -> EntityId {
    let r = h.app.run("sketch.point", json!({"at": [x, y]})).unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn circle(h: &mut Harness, c: (f64, f64), r: f64) -> EntityId {
    let res = h
        .app
        .run("sketch.circle", json!({"center": [c.0, c.1], "radius": r}))
        .unwrap();
    EntityId(res["entities"][0].as_u64().unwrap() as u32)
}

/// A dimension made by command, its label placed at `at`.
fn dim(h: &mut Harness, kind: &str, entities: &[EntityId], at: (f64, f64)) -> ConstraintId {
    let ids: Vec<u32> = entities.iter().map(|e| e.0).collect();
    let r = h
        .app
        .run(
            "sketch.constrain",
            json!({"kind": kind, "entities": ids, "label_at": [at.0, at.1]}),
        )
        .unwrap();
    h.frame(vec![]);
    ConstraintId(r["constraint"].as_u64().unwrap() as u32)
}

/// The dimensions of the sketch, in creation order.
fn dims(h: &Harness) -> Vec<(ConstraintId, cad_sketch::Constraint)> {
    h.sk()
        .constraints
        .iter()
        .filter(|(_, c)| c.kind.is_dimension())
        .map(|(id, c)| (*id, c.clone()))
        .collect()
}

fn length_of(h: &Harness, l: EntityId) -> f64 {
    let (a, b) = h.sk().endpoints(l).unwrap();
    h.sk().point(a).unwrap().distance(h.sk().point(b).unwrap())
}

/// Where the label of `cid` was drawn in the last frame.
fn label_pos(h: &Harness, cid: ConstraintId) -> Pos2 {
    h.app
        .sketch
        .dim_labels
        .iter()
        .find(|(c, _)| *c == cid)
        .map(|(_, r)| r.center())
        .unwrap_or_else(|| panic!("no label of {cid:?}: {:?}", h.app.sketch.dim_labels))
}

fn click_at(h: &mut Harness, p: Pos2) {
    h.time += 0.6;
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    h.button(p, false);
    h.frame(vec![]);
}

fn double_click_at(h: &mut Harness, p: Pos2) {
    h.time += 0.6;
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    h.button(p, false);
    h.button(p, true);
    h.button(p, false);
    h.frame(vec![]);
}

fn right_click_label(h: &mut Harness, cid: ConstraintId) {
    let p = label_pos(h, cid);
    right_click_at(h, p);
}

fn right_click_at(h: &mut Harness, p: Pos2) {
    h.time += 0.6;
    h.frame(vec![Event::PointerMoved(p)]);
    for pressed in [true, false] {
        h.frame(vec![Event::PointerButton {
            pos: p,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    h.frame(vec![]);
    h.frame(vec![]);
}

/// Types into the focused text box and presses Enter.
fn type_and_enter(h: &mut Harness, text: &str) {
    h.frame(vec![]);
    h.frame(vec![]);
    h.frame(vec![Event::Text(text.into())]);
    h.frame(vec![Harness::key_event(Key::Enter, true)]);
    h.frame(vec![Harness::key_event(Key::Enter, false)]);
    h.frame(vec![]);
}

/// Picks the entities under `picks` with the Dimension tool and places the
/// dimension at `at`.
fn dimension_of(h: &mut Harness, picks: &[(f64, f64)], at: (f64, f64)) {
    h.tool(SketchTool::Dimension);
    for p in picks {
        h.click(v(p.0, p.1));
    }
    h.click(v(at.0, at.1));
}

fn label_of(h: &Harness, cid: ConstraintId) -> Option<Vec2> {
    h.app
        .session
        .document
        .sketch(h.sketch)
        .unwrap()
        .dimension_label(cid)
}

// ---------------------------------------------------------------------
// What the picks make (pure)
// ---------------------------------------------------------------------

#[test]
fn the_cursor_chooses_the_orientation_of_a_linear_dimension() {
    let (a, b) = (v(0.0, 0.0), v(30.0, 20.0));
    assert_eq!(orientation_at(a, b, v(15.0, 35.0)), Orientation::Horizontal);
    assert_eq!(orientation_at(a, b, v(15.0, -5.0)), Orientation::Horizontal);
    assert_eq!(orientation_at(a, b, v(45.0, 10.0)), Orientation::Vertical);
    assert_eq!(orientation_at(a, b, v(-8.0, 10.0)), Orientation::Vertical);
    assert_eq!(orientation_at(a, b, v(-10.0, 30.0)), Orientation::Aligned);
    assert_eq!(orientation_at(a, b, v(20.0, 5.0)), Orientation::Aligned);
    // A span along an axis has one natural dimension.
    let (c, d) = (v(0.0, 0.0), v(40.0, 0.0));
    for cursor in [v(20.0, 10.0), v(60.0, 5.0), v(-5.0, 0.0)] {
        assert_eq!(orientation_at(c, d, cursor), Orientation::Aligned);
    }
    assert_eq!(
        orientation_at(v(5.0, 0.0), v(5.0, 30.0), v(30.0, 10.0)),
        Orientation::Aligned
    );
}

#[test]
fn every_selection_makes_its_dimension() {
    use ConstraintKind::*;
    let mut sk = Sketch::with_origin();
    let la = sk.add_line(v(0.0, 0.0), v(40.0, 0.0));
    let lb = sk.add_line(v(0.0, 10.0), v(40.0, 10.0));
    let diag = sk.add_line(v(50.0, 0.0), v(80.0, 30.0));
    let p = sk.add_point(v(10.0, 25.0));
    let q = sk.add_point(v(40.0, 45.0));
    let c = sk.add_circle(v(0.0, 60.0), 10.0);
    let inner = sk.add_circle(v(0.0, 60.0), 4.0);
    let arc = sk.add_arc(v(60.0, 60.0), v(68.0, 60.0), v(60.0, 68.0));
    let spline = sk.add_spline(&[v(0.0, -20.0), v(10.0, -25.0), v(20.0, -20.0)], false);
    let on = sk.add_point(v(20.0, 0.0));
    let collinear = sk.add_line(v(50.0, 0.0), v(70.0, 0.0));
    let o = PlaceOpts::default();
    let kind = |first, second: Option<EntityId>, at: Vec2| pending(&sk, first, second, at, o);
    // One line: its length (DIM-02).
    assert_eq!(
        kind(la, None, v(20.0, -8.0)).unwrap().kind,
        Length(la, 40.0)
    );
    // Two points by the cursor (DIM-03).
    let (pa, pb) = (sk.point(p).unwrap(), sk.point(q).unwrap());
    let h = kind(p, Some(q), v(25.0, 60.0)).unwrap();
    assert_eq!(h.kind, HorizontalDistance(p, q, pb.x - pa.x));
    assert_eq!(h.args["orientation"], "horizontal");
    assert!(matches!(
        kind(p, Some(q), v(60.0, 35.0)).unwrap().kind,
        VerticalDistance(..)
    ));
    assert!(matches!(
        kind(p, Some(q), v(0.0, 60.0)).unwrap().kind,
        Distance(..)
    ));
    // A forced orientation wins; the points are ordered so the value is a size.
    let forced = PlaceOpts {
        orientation: Some(Orientation::Horizontal),
        ..o
    };
    let r = pending(&sk, q, Some(p), v(0.0, 0.0), forced).unwrap();
    assert_eq!(r.kind, HorizontalDistance(p, q, 30.0));
    // Parallel lines: their distance (DIM-05); a point and a line (DIM-06).
    let r = kind(la, Some(lb), v(50.0, 5.0)).unwrap();
    assert!(matches!(r.kind, PointLineDistance(_, l, d) if l == la && (d - 10.0).abs() < 1e-12));
    let r = kind(p, Some(la), v(10.0, 10.0)).unwrap();
    assert_eq!(r.kind, PointLineDistance(p, la, 25.0));
    assert_eq!(kind(la, Some(p), v(10.0, 10.0)).unwrap().kind, r.kind);
    // Two lines that meet: one angle, of the sector of the cursor (DIM-04).
    let r = kind(la, Some(diag), v(70.0, 5.0)).unwrap();
    assert!(
        matches!(r.kind, Angle(a, b, t) if a == la && b == diag && (t - PI / 4.0).abs() < 1e-12)
    );
    assert!((r.args["value"].as_f64().unwrap() - 45.0).abs() < 1e-9);
    let r = kind(la, Some(diag), v(40.0, 20.0)).unwrap();
    assert!(
        matches!(r.kind, Angle(a, b, t) if a == diag && b == la && (t - 3.0 * PI / 4.0).abs() < 1e-12)
    );
    // Circles and arcs (DIM-07); the menu switches.
    assert_eq!(
        kind(c, None, v(20.0, 80.0)).unwrap().kind,
        Diameter(c, 20.0)
    );
    assert_eq!(
        kind(arc, None, v(80.0, 80.0)).unwrap().kind,
        Radius(arc, 8.0)
    );
    let radius = PlaceOpts {
        radial: Some(Radial::Radius),
        ..o
    };
    assert_eq!(
        pending(&sk, c, None, v(0.0, 0.0), radius).unwrap().kind,
        Radius(c, 10.0)
    );
    // Concentric circles: the radial distance, from the smaller one out.
    let r = kind(c, Some(inner), v(0.0, 40.0)).unwrap();
    assert_eq!(r.kind, ConcentricDistance(inner, c, 6.0));
    assert_eq!(r.args["kind"], "concentric_distance");
    // A circle with a point or a line: distances to the centre.
    let centre = sk.center_of(arc).unwrap();
    assert!(matches!(
        kind(arc, Some(q), v(90.0, 90.0)).unwrap().kind,
        Distance(a, b, _) if a == centre && b == q
    ));
    assert!(matches!(
        kind(arc, Some(q), v(90.0, 50.0)).unwrap().kind,
        VerticalDistance(..)
    ));
    let r = kind(c, Some(la), v(-20.0, 30.0)).unwrap();
    assert!(matches!(r.kind, PointLineDistance(_, l, d) if l == la && (d - 60.0).abs() < 1e-12));
    // What makes nothing (DIM-19: no arc length).
    assert!(kind(p, None, v(0.0, 0.0)).is_err(), "one point alone");
    assert!(kind(spline, None, v(0.0, 0.0)).is_err());
    let (a0, _) = sk.endpoints(la).unwrap();
    assert!(
        kind(la, Some(a0), v(0.0, 5.0)).is_err(),
        "an end of the line"
    );
    assert!(kind(on, Some(la), v(0.0, 5.0)).is_err(), "on the line");
    assert!(kind(la, Some(collinear), v(0.0, 5.0)).is_err());
}

#[test]
fn layouts_put_the_dimension_line_through_the_label() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(40.0, 0.0));
    let px = 0.1;
    let close2 = |a: Vec2, b: Vec2| (a - b).length() < 1e-9;
    // Aligned: the dimension line at the label's height, arrows outwards,
    // extension lines from the ends with a gap.
    let g = layout(&sk, &ConstraintKind::Length(l, 40.0), v(20.0, 12.0), px).unwrap();
    assert!(
        g.lines
            .iter()
            .any(|s| close2(s[0], v(0.0, 12.0)) && close2(s[1], v(40.0, 12.0)))
    );
    assert_eq!(g.arrows.len(), 2);
    assert!(close2(g.arrows[0].tip, v(0.0, 12.0)) && close2(g.arrows[0].dir, v(-1.0, 0.0)));
    assert!(
        g.lines
            .iter()
            .any(|s| close2(s[0], v(0.0, 0.3)) && s[1].y > 12.0)
    );
    // Below works the same; a label beyond the end extends the line.
    let g = layout(&sk, &ConstraintKind::Length(l, 40.0), v(55.0, -6.0), px).unwrap();
    assert!(
        g.lines
            .iter()
            .any(|s| close2(s[0], v(40.0, -6.0)) && close2(s[1], v(55.0, -6.0)))
    );
    // Horizontal and vertical distances stay on their axis.
    let a = sk.add_point(v(0.0, 0.0));
    let b = sk.add_point(v(30.0, 20.0));
    let g = layout(
        &sk,
        &ConstraintKind::HorizontalDistance(a, b, 30.0),
        v(15.0, 40.0),
        px,
    )
    .unwrap();
    assert!(
        g.lines
            .iter()
            .any(|s| close2(s[0], v(0.0, 40.0)) && close2(s[1], v(30.0, 40.0)))
    );
    let g = layout(
        &sk,
        &ConstraintKind::VerticalDistance(a, b, 20.0),
        v(50.0, 10.0),
        px,
    )
    .unwrap();
    assert!(
        g.lines
            .iter()
            .any(|s| close2(s[0], v(50.0, 0.0)) && close2(s[1], v(50.0, 20.0)))
    );
    // A diameter crosses the circle towards the label, a radius starts at
    // the centre.
    let c = sk.add_circle(v(100.0, 0.0), 10.0);
    let g = layout(&sk, &ConstraintKind::Diameter(c, 20.0), v(100.0, 30.0), px).unwrap();
    assert!(close2(g.arrows[0].tip, v(100.0, 10.0)) && close2(g.arrows[1].tip, v(100.0, -10.0)));
    assert!(g.lines.iter().any(|s| close2(s[1], v(100.0, 30.0))));
    let g = layout(&sk, &ConstraintKind::Radius(c, 10.0), v(100.0, 5.0), px).unwrap();
    assert_eq!(g.arrows.len(), 1);
    assert!(close2(g.lines[0][0], v(100.0, 0.0)) && close2(g.lines[0][1], v(100.0, 10.0)));
    // An angle: the arc through the label in the sector of the value.
    let d = sk.add_line(v(0.0, 0.0), v(30.0, 30.0));
    let g = layout(
        &sk,
        &ConstraintKind::Angle(l, d, PI / 4.0),
        v(20.0, 5.0),
        px,
    )
    .unwrap();
    let arc = g.arcs[0];
    assert!(close2(arc.center, Vec2::ZERO));
    assert!((arc.radius - v(20.0, 5.0).length()).abs() < 1e-9);
    assert!(arc.start.abs() < 1e-9 && (arc.sweep - PI / 4.0).abs() < 1e-9);
    assert_eq!(g.arcs.len(), 1, "the label is inside the sector");
    // The opposite sector has the same angle; outside both the arc reaches
    // the label.
    let g = layout(
        &sk,
        &ConstraintKind::Angle(l, d, PI / 4.0),
        v(-20.0, -5.0),
        px,
    )
    .unwrap();
    assert!((g.arcs[0].start - PI).abs() < 1e-9);
    let g = layout(
        &sk,
        &ConstraintKind::Angle(l, d, PI / 4.0),
        v(0.0, 20.0),
        px,
    )
    .unwrap();
    assert_eq!(g.arcs.len(), 2);
    // Parallel lines have no angle to draw.
    let e = sk.add_line(v(0.0, 5.0), v(40.0, 5.0));
    assert!(layout(&sk, &ConstraintKind::Angle(l, e, 0.0), v(0.0, 0.0), px).is_none());
    // A point and a line: across the line, moved along it to the label.
    let p = sk.add_point(v(10.0, 15.0));
    let g = layout(
        &sk,
        &ConstraintKind::PointLineDistance(p, l, 15.0),
        v(60.0, 8.0),
        px,
    )
    .unwrap();
    assert!(
        g.lines
            .iter()
            .any(|s| close2(s[0], v(60.0, 15.0)) && close2(s[1], v(60.0, 0.0)))
    );
    // The line is extended to it.
    assert!(g.lines.iter().any(|s| close2(s[0], v(40.3, 0.0))));
}

#[test]
fn labels_read_like_the_specified_wording() {
    use ConstraintKind::*;
    let e = EntityId(1);
    assert_eq!(label_text(&Length(e, 40.0), 40.0, None, false, false), "40");
    assert_eq!(
        label_text(&Length(e, 40.0), 40.0, Some("d3"), false, false),
        "d3 = 40"
    );
    assert_eq!(
        label_text(&Length(e, 20.0), 20.0, None, true, false),
        "fx: 20"
    );
    assert_eq!(
        label_text(&Diameter(e, 8.0), 8.0, None, false, true),
        "(\u{d8}8)"
    );
    assert_eq!(
        label_text(&Angle(e, e, 0.5), PI / 6.0, Some("a"), true, false),
        "fx: a = 30\u{b0}"
    );
}

#[test]
fn values_and_expressions_are_checked_before_they_apply() {
    let mut values = std::collections::HashMap::new();
    values.insert("w".to_string(), cad_doc::Value::mm(40.0));
    let params = cad_doc::expr::map_env(&values);
    let used = |n: &str| n == "w" || n == "d1";
    let check = |t: &str, angle: bool| check_value(t, angle, false, Some("d2"), &used, &params);
    assert_eq!(check("25", false), Ok(25.0));
    assert_eq!(check("w/2", false), Ok(20.0));
    assert_eq!(check("1 in", false), Ok(25.4));
    assert_eq!(check("Width=50", false), Ok(50.0));
    assert_eq!(check("Tilt = 30", true), Ok(30.0));
    assert!((check("0.5 rad", true).unwrap() - 0.5f64.to_degrees()).abs() < 1e-9);
    assert!((check("pi * 10", false).unwrap() - 10.0 * PI).abs() < 1e-9);
    for bad in [
        "", "w/", "foo + 1", "w=3", "2x=3", "d2*2", "30 deg", "-5", "0", "a=",
    ] {
        assert!(check(bad, false).is_err(), "{bad:?}");
    }
    assert!(check("10 mm", true).is_err(), "an angle needs an angle");
    // Horizontal and vertical distances may be negative.
    assert_eq!(
        check_value("-5", false, true, None, &used, &params),
        Ok(-5.0)
    );
}

#[test]
fn value_boxes_accept_an_inline_parameter() {
    let mut p = cad_doc::Parameters::new();
    p.set("w", "20 mm").unwrap();
    p.evaluate();
    assert_eq!(parse_field(FieldId::Length, "L=30", &p), Ok(30.0));
    assert_eq!(parse_field(FieldId::Length, "L = w*2", &p), Ok(40.0));
    assert_eq!(parse_field(FieldId::Angle, "A=45", &p), Ok(45.0));
    for bad in ["w=3", "1L=3", "L=", "L=w/", "mm=3"] {
        assert!(
            matches!(
                parse_field(FieldId::Length, bad, &p),
                Err(FieldError::Invalid(_))
            ),
            "{bad}"
        );
    }
    // Boxes that make no dimension cannot define one.
    for f in [
        FieldId::Sides,
        FieldId::Sweep,
        FieldId::DeltaX,
        FieldId::DeltaY,
    ] {
        assert!(parse_field(f, "N=5", &p).is_err(), "{f:?}");
    }
    // As an operand of a longer expression the definition is just its value.
    let lock = crate::sketch_tools::Lock {
        field: FieldId::Length,
        value: 30.0,
        text: "L=30".into(),
    };
    assert_eq!(lock.constraint_value(), json!("L=30"));
    assert_eq!(lock.operand(), "30");
}

// ---------------------------------------------------------------------
// Picking and placing
// ---------------------------------------------------------------------

#[test]
fn a_picked_line_is_dimensioned_where_the_placement_click_is() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    h.tool(SketchTool::Dimension);
    assert!(
        h.app
            .sketch
            .status()
            .starts_with("Click a line, circle, arc or point")
    );
    // DIM-02: the first click picks, nothing is made yet.
    h.click(v(20.0, 0.0));
    assert_eq!(h.app.sketch.dim_first, Some(l));
    assert!(dims(&h).is_empty() && h.app.sketch.dim_edit.is_none());
    assert!(
        h.app.sketch.status().starts_with("Click a second entity"),
        "{}",
        h.app.sketch.status()
    );
    // The dimension previews at the cursor.
    h.move_to(v(20.0, 12.0));
    assert!(h.shows("40"), "{:?}", h.texts);
    let before = h.undo_depth();
    h.click(v(20.0, 12.0));
    let d = dims(&h);
    assert_eq!(d.len(), 1);
    let (cid, c) = d[0].clone();
    assert_eq!(c.kind, ConstraintKind::Length(l, 40.0));
    // The label stays where the click was, relative to the middle of the
    // line.
    assert!(close(label_of(&h, cid).unwrap(), v(0.0, 12.0)));
    // The value box opens with the value selected; typing replaces it.
    let de = h.app.sketch.dim_edit.clone().expect("value box");
    assert_eq!((de.constraint, de.text.as_str()), (cid, "40"));
    type_and_enter(&mut h, "55");
    assert!(h.app.sketch.dim_edit.is_none());
    assert!((length_of(&h, l) - 55.0).abs() < 1e-6);
    // The dimension and its value are one undo step, and the tool stays
    // (DIM-01).
    assert_eq!(h.undo_depth(), before + 1);
    assert_eq!(h.app.sketch.tool, SketchTool::Dimension);
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(dims(&h).is_empty());
    assert!((length_of(&h, l) - 40.0).abs() < 1e-9);
}

#[test]
fn esc_before_the_placement_cancels_the_pick_then_the_tool() {
    let mut h = Harness::new();
    let a = point(&mut h, 10.0, 10.0);
    let b = point(&mut h, 40.0, 30.0);
    h.tool(SketchTool::Dimension);
    h.click(v(10.0, 10.0));
    h.click(v(40.0, 30.0));
    assert_eq!(
        (h.app.sketch.dim_first, h.app.sketch.dim.second),
        (Some(a), Some(b))
    );
    assert!(h.app.sketch.status().starts_with("Click where"));
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.dim_first, None);
    assert_eq!(h.app.sketch.dim.second, None);
    assert_eq!(h.app.sketch.tool, SketchTool::Dimension);
    assert!(dims(&h).is_empty());
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn two_points_measure_as_the_cursor_says_and_a_redundant_one_asks_to_be_driven() {
    let mut h = Harness::new();
    let a = point(&mut h, 10.0, 10.0);
    let b = point(&mut h, 40.0, 30.0);
    let ab = [(10.0, 10.0), (40.0, 30.0)];
    // DIM-03: above the span a horizontal distance, beside it a vertical one.
    dimension_of(&mut h, &ab, (25.0, 42.0));
    h.key(Key::Escape);
    dimension_of(&mut h, &ab, (52.0, 20.0));
    h.key(Key::Escape);
    let kinds: Vec<ConstraintKind> = dims(&h).into_iter().map(|(_, c)| c.kind).collect();
    assert_eq!(
        kinds,
        vec![
            ConstraintKind::HorizontalDistance(a, b, 30.0),
            ConstraintKind::VerticalDistance(a, b, 20.0)
        ]
    );
    // DIM-13: an aligned distance as well over-constrains the points: the
    // question comes up, the dimension is driven meanwhile.
    let before = h.undo_depth();
    dimension_of(&mut h, &ab, (4.0, 36.0));
    assert!(h.app.sketch.dim.prompt.is_some());
    assert!(
        h.app.sketch.dim_edit.is_none(),
        "no value box for a driven dimension"
    );
    h.frame(vec![]);
    assert!(h.shows(OVER_CONSTRAINED), "{:?}", h.texts);
    // Cancel: it goes, and does not come back with a redo.
    h.click_text("Cancel");
    assert!(h.app.sketch.dim.prompt.is_none());
    assert_eq!(dims(&h).len(), 2);
    assert_eq!(h.undo_depth(), before);
    assert!(!h.app.session.document.can_redo());
    // OK keeps it as a driven dimension, drawn in parentheses.
    dimension_of(&mut h, &ab, (4.0, 36.0));
    h.frame(vec![]);
    h.click_text("OK");
    let d = dims(&h);
    assert_eq!(d.len(), 3);
    assert!(d[2].1.driven && matches!(d[2].1.kind, ConstraintKind::Distance(..)));
    h.frame(vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
    // Driven labels use the document's default three decimal places.
    assert!(h.shows("(36.056)"), "{:?}", h.texts);
    assert_eq!(h.undo_depth(), before + 1);
    // Esc answers the question with Cancel too.
    h.app
        .run("document.undo", json!({}))
        .expect("undo the driven one");
    dimension_of(&mut h, &ab, (4.0, 36.0));
    assert!(h.app.sketch.dim.prompt.is_some());
    h.key(Key::Escape);
    assert!(h.app.sketch.dim.prompt.is_none());
    assert_eq!(dims(&h).len(), 2);
}

#[test]
fn two_lines_make_one_angle_measured_in_the_sector_of_the_placement() {
    let mut h = Harness::new();
    let a = line(&mut h, (6.0, 0.0), (40.0, 0.0));
    let b = line(&mut h, (5.0, 5.0), (30.0, 30.0));
    // DIM-04: the 45° sector...
    dimension_of(&mut h, &[(25.0, 0.0), (20.0, 20.0)], (30.0, 9.0));
    let d = dims(&h);
    assert_eq!(d.len(), 1, "one angle, no length");
    assert!(
        matches!(d[0].1.kind, ConstraintKind::Angle(x, y, t) if x == a && y == b && (t.to_degrees() - 45.0).abs() < 1e-6),
        "{:?}",
        d[0].1.kind
    );
    assert_eq!(h.app.sketch.dim_edit.as_ref().unwrap().text, "45");
    h.key(Key::Escape);
    // ...or its neighbour: 135°, measured from the second line.
    let c = line(&mut h, (106.0, 0.0), (140.0, 0.0));
    let e = line(&mut h, (105.0, 5.0), (130.0, 30.0));
    dimension_of(&mut h, &[(125.0, 0.0), (120.0, 20.0)], (90.0, 12.0));
    let d = dims(&h);
    assert!(
        matches!(d[1].1.kind, ConstraintKind::Angle(x, y, t) if x == e && y == c && (t.to_degrees() - 135.0).abs() < 1e-6),
        "{:?}",
        d[1].1.kind
    );
    // A new value turns the lines: 120° from the second line to the first.
    type_and_enter(&mut h, "120");
    let dir = |l: EntityId| {
        let (p0, p1) = h.sk().endpoints(l).unwrap();
        h.sk().point(p1).unwrap() - h.sk().point(p0).unwrap()
    };
    let (de, dc) = (dir(e), dir(c));
    let ang = de.perp_dot(dc).atan2(de.dot(dc)).to_degrees();
    assert!(
        ((ang - 120.0).rem_euclid(180.0)).min((120.0 - ang).rem_euclid(180.0)) < 1e-4,
        "{ang}"
    );
}

#[test]
fn parallel_lines_points_and_circles_give_their_distances() {
    let mut h = Harness::new();
    let l1 = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    line(&mut h, (0.0, 10.0), (40.0, 10.0));
    // DIM-05: two parallel lines.
    dimension_of(&mut h, &[(20.0, 0.0), (20.0, 10.0)], (55.0, 5.0));
    h.key(Key::Escape);
    // DIM-06: a point and a line.
    let p = point(&mut h, 10.0, 30.0);
    dimension_of(&mut h, &[(10.0, 30.0), (30.0, 0.0)], (-12.0, 15.0));
    h.key(Key::Escape);
    let d = dims(&h);
    assert!(
        matches!(d[0].1.kind, ConstraintKind::PointLineDistance(_, l, x) if l == l1 && (x - 10.0).abs() < 1e-6)
    );
    assert!(
        matches!(d[1].1.kind, ConstraintKind::PointLineDistance(q, l, x) if q == p && l == l1 && (x - 30.0).abs() < 1e-6)
    );
    // Two circles: the distance of their centres; concentric ones: the
    // radial distance.
    let outer = circle(&mut h, (0.0, 80.0), 10.0);
    let inner = circle(&mut h, (0.0, 80.0), 6.0);
    let far = circle(&mut h, (50.0, 80.0), 5.0);
    dimension_of(&mut h, &[(10.0, 80.0), (0.0, 86.0)], (0.0, 100.0));
    h.key(Key::Escape);
    dimension_of(&mut h, &[(-10.0, 80.0), (55.0, 80.0)], (25.0, 105.0));
    h.key(Key::Escape);
    let d = dims(&h);
    assert_eq!(
        d[2].1.kind,
        ConstraintKind::ConcentricDistance(inner, outer, 4.0)
    );
    let (co, cf) = (
        h.sk().center_of(outer).unwrap(),
        h.sk().center_of(far).unwrap(),
    );
    assert!(
        matches!(d[3].1.kind, ConstraintKind::Distance(x, y, z) if x == co && y == cf && (z - 50.0).abs() < 1e-6),
        "{:?}",
        d[3].1.kind
    );
}

#[test]
fn circles_get_a_diameter_arcs_a_radius_and_the_menu_switches_before_placing() {
    let mut h = Harness::new();
    let c = circle(&mut h, (0.0, 0.0), 10.0);
    let arc = {
        let r = h
            .app
            .run(
                "sketch.arc",
                json!({"center": [60.0, 0.0], "start": [68.0, 0.0], "end": [60.0, 8.0]}),
            )
            .unwrap();
        EntityId(r["entities"][0].as_u64().unwrap() as u32)
    };
    // DIM-07.
    dimension_of(&mut h, &[(10.0, 0.0)], (18.0, 18.0));
    h.key(Key::Escape);
    let m = 8.0 * std::f64::consts::FRAC_1_SQRT_2;
    dimension_of(&mut h, &[(60.0 + m, m)], (75.0, 15.0));
    h.key(Key::Escape);
    let d = dims(&h);
    assert_eq!(d[0].1.kind, ConstraintKind::Diameter(c, 20.0));
    assert_eq!(d[1].1.kind, ConstraintKind::Radius(arc, 8.0));
    h.frame(vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
    assert!(h.shows("\u{d8}20") && h.shows("R8"), "{:?}", h.texts);
    // Right-click before placing: Radius instead of Diameter.
    let c2 = circle(&mut h, (0.0, 60.0), 5.0);
    h.tool(SketchTool::Dimension);
    h.click(v(5.0, 60.0));
    h.right_click(v(15.0, 70.0));
    assert!(h.shows("Radius") && h.shows("Diameter") && h.shows("Place as Driven"));
    h.click_text("Radius");
    h.click(v(15.0, 70.0));
    h.key(Key::Escape);
    assert_eq!(dims(&h)[2].1.kind, ConstraintKind::Radius(c2, 5.0));
    // DIM-03: the orientation from the menu, and a driven placement.
    let a = point(&mut h, 100.0, 0.0);
    let b = point(&mut h, 130.0, 20.0);
    h.click(v(100.0, 0.0));
    h.click(v(130.0, 20.0));
    h.right_click(v(115.0, 40.0));
    assert!(h.shows("Aligned Dimension"), "{:?}", h.texts);
    h.click_text("Aligned Dimension");
    h.right_click(v(115.0, 40.0));
    h.click_text("Place as Driven");
    h.click(v(115.0, 40.0));
    let (_, last) = dims(&h).pop().unwrap();
    assert!(matches!(last.kind, ConstraintKind::Distance(x, y, _) if x == a && y == b));
    assert!(last.driven);
    assert!(
        h.app.sketch.dim_edit.is_none(),
        "a driven dimension takes no value"
    );
}

// ---------------------------------------------------------------------
// Labels, selection, editing
// ---------------------------------------------------------------------

#[test]
fn dimensions_show_fx_for_expressions_parentheses_when_driven_and_names() {
    let mut h = Harness::new();
    h.app
        .run("parameter.set", json!({"name": "w", "expression": "40 mm"}))
        .unwrap();
    let a = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    let b = line(&mut h, (0.0, 30.0), (20.0, 30.0));
    let c = line(&mut h, (60.0, 0.0), (60.0, 25.0));
    dim(&mut h, "length", &[a], (20.0, -10.0));
    let fx = dim(&mut h, "length", &[b], (10.0, 40.0));
    h.app
        .run(
            "sketch.set_dimension",
            json!({"constraint": fx.0, "value": "w/2"}),
        )
        .unwrap();
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "length", "entities": [c.0], "driven": true}),
        )
        .unwrap();
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    for t in ["40", "fx: 20", "(25)"] {
        assert!(h.shows(t), "{t}: {:?}", h.texts);
    }
    // The name shows on hover...
    let p = label_pos(&h, fx);
    h.frame(vec![Event::PointerMoved(p)]);
    h.frame(vec![Event::PointerMoved(p)]);
    assert_eq!(h.app.sketch.dim.hover, Some(fx));
    assert!(h.shows("fx: d2 = 20"), "{:?}", h.texts);
    assert!(
        h.shows("d2 \u{b7} Length\nw/2 = 20 mm"),
        "tooltip: {:?}",
        h.texts
    );
    // ...and everywhere with Show Dimension Names.
    h.frame(vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
    h.app.sketch.options.show_dimension_names = true;
    h.frame(vec![]);
    for t in ["d1 = 40", "fx: d2 = 20", "(d3 = 25)"] {
        assert!(h.shows(t), "{t}: {:?}", h.texts);
    }
}

#[test]
fn a_click_selects_a_dimension_and_a_double_click_edits_it() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    let cid = dim(&mut h, "length", &[l], (20.0, 10.0));
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    let p = label_pos(&h, cid);
    click_at(&mut h, p);
    assert_eq!(h.app.session.selection.sketch_constraints, vec![cid]);
    assert!(h.app.session.selection.sketch_entities.is_empty());
    assert!(
        h.app.sketch.dim_edit.is_none(),
        "a single click only selects"
    );
    // DIM-15.
    double_click_at(&mut h, p);
    let de = h.app.sketch.dim_edit.clone().expect("value box");
    assert_eq!((de.constraint, de.text.as_str()), (cid, "40"));
    type_and_enter(&mut h, "30");
    assert!((length_of(&h, l) - 30.0).abs() < 1e-6);
    // With the Dimension tool one click opens the box (no pick made).
    h.tool(SketchTool::Dimension);
    h.frame(vec![]);
    let p = label_pos(&h, cid);
    click_at(&mut h, p);
    assert_eq!(
        h.app.sketch.dim_edit.as_ref().map(|d| d.constraint),
        Some(cid)
    );
    assert!(h.app.sketch.dim_first.is_none());
}

#[test]
fn dragging_the_text_moves_only_the_label() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    let cid = dim(&mut h, "length", &[l], (20.0, 10.0));
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    let ends = |h: &Harness| {
        let (a, b) = h.sk().endpoints(l).unwrap();
        (h.sk().point(a).unwrap(), h.sk().point(b).unwrap())
    };
    let geometry = ends(&h);
    let before = h.undo_depth();
    // DIM-16.
    let from = label_pos(&h, cid);
    let to = h.pos(v(30.0, 25.0));
    h.drag_px(from, to);
    assert!(h.app.sketch.dim.drag.is_none());
    let off = label_of(&h, cid).unwrap();
    assert!(close(off, v(10.0, 25.0)), "{off:?}");
    assert_eq!(ends(&h), geometry, "the geometry did not move");
    assert_eq!(h.undo_depth(), before + 1, "one undo step");
    assert!(
        h.app.session.selection.sketch_entities.is_empty(),
        "nothing was dragged or selected under it"
    );
    // The label follows its line when the line moves.
    let (a, _) = h.sk().endpoints(l).unwrap();
    h.app
        .run(
            "sketch.move_point",
            json!({"point": a.0, "to": [-20.0, 0.0]}),
        )
        .unwrap();
    h.frame(vec![]);
    let p = label_pos(&h, cid);
    assert!(close(h.uv(p), v(20.0, 25.0)), "{:?}", h.uv(p));
    // Undo puts it back.
    h.app.run("document.undo", json!({})).unwrap();
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(close(label_of(&h, cid).unwrap(), v(0.0, 10.0)));
}

#[test]
fn the_menu_of_a_dimension_toggles_driven_switches_radius_and_renames() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    let cid = dim(&mut h, "length", &[l], (20.0, 10.0));
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    // DIM-14: right-click selects it and offers Toggle Driven.
    right_click_label(&mut h, cid);
    assert_eq!(h.app.session.selection.sketch_constraints, vec![cid]);
    for t in [
        "Dimension d1",
        "Edit Dimension",
        "Toggle Driven",
        "Rename",
        "Delete",
    ] {
        assert!(h.shows(t), "{t}: {:?}", h.texts);
    }
    h.click_text("Toggle Driven");
    assert!(h.sk().constraints[&cid].driven);
    assert!(h.shows("(40)"), "{:?}", h.texts);
    right_click_label(&mut h, cid);
    h.click_text("Toggle Driving");
    assert!(!h.sk().constraints[&cid].driven);
    // Rename opens a small input; Enter renames the parameter.
    right_click_label(&mut h, cid);
    h.click_text("Rename");
    assert!(h.app.sketch.dim.rename.is_some());
    type_and_enter(&mut h, "Width");
    assert!(h.app.sketch.dim.rename.is_none());
    assert_eq!(
        h.app.session.document.dimension_name(h.sketch, cid),
        Some("Width")
    );
    // A name in use is refused and the input stays.
    h.app
        .run("parameter.set", json!({"name": "taken", "expression": "1"}))
        .unwrap();
    right_click_label(&mut h, cid);
    h.click_text("Rename");
    type_and_enter(&mut h, "taken");
    let r = h.app.sketch.dim.rename.clone().expect("still open");
    assert!(r.error.is_some());
    h.key(Key::Escape);
    assert!(h.app.sketch.dim.rename.is_none());
    // Radius / Diameter for circles.
    let c = circle(&mut h, (0.0, 60.0), 8.0);
    let dia = dim(&mut h, "diameter", &[c], (15.0, 75.0));
    right_click_label(&mut h, dia);
    assert!(!h.shows("Diameter"), "only the other kind is offered");
    h.click_text("Radius");
    assert_eq!(
        h.sk().constraints[&dia].kind,
        ConstraintKind::Radius(c, 8.0)
    );
    // Delete removes the dimension (and its label).
    right_click_label(&mut h, dia);
    h.click_text("Delete");
    assert!(!h.sk().constraints.contains_key(&dia));
}

#[test]
fn width_equals_50_creates_a_parameter_in_the_value_box_and_while_drawing() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    // DIM-11.
    dimension_of(&mut h, &[(20.0, 0.0)], (20.0, 12.0));
    type_and_enter(&mut h, "Width=50");
    assert!(
        h.app.sketch.dim_edit.is_none(),
        "{:?}",
        h.app.sketch.dim_edit
    );
    let p = h
        .app
        .session
        .document
        .parameters()
        .items
        .get("Width")
        .cloned();
    assert_eq!(p.map(|p| p.expression).as_deref(), Some("50 mm"));
    let (cid, _) = dims(&h)[0];
    assert_eq!(
        h.app
            .session
            .document
            .sketch(h.sketch)
            .unwrap()
            .dimension_expression(cid),
        Some("Width")
    );
    assert!((length_of(&h, l) - 50.0).abs() < 1e-6);
    h.frame(vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
    assert!(h.shows("fx: 50"), "{:?}", h.texts);
    // In a value box while drawing: Tab, then the definition.
    h.tool(SketchTool::Line(Default::default()));
    h.click(v(0.0, 40.0));
    h.move_to(v(30.0, 40.0));
    h.frame(vec![Harness::key_event(Key::Tab, true)]);
    h.frame(vec![Harness::key_event(Key::Tab, false)]);
    h.frame(vec![]);
    h.frame(vec![Event::Text("L=30".into())]);
    h.frame(vec![]);
    let f = &h.app.sketch.boxes.fields[0];
    assert_eq!((f.text.as_str(), f.lock), ("L=30", Some(30.0)), "{f:?}");
    h.click(v(30.0, 40.0));
    let new = h
        .lines()
        .into_iter()
        .find(|(id, _, _)| *id != l)
        .expect("the new line");
    assert!(((new.2 - new.1).length() - 30.0).abs() < 1e-6);
    let p = h.app.session.document.parameters().items.get("L").cloned();
    assert_eq!(p.map(|p| p.expression).as_deref(), Some("30 mm"));
}

#[test]
fn an_invalid_value_turns_red_and_cannot_be_applied() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    dimension_of(&mut h, &[(20.0, 0.0)], (20.0, 12.0));
    // DIM-12.
    type_and_enter(&mut h, "nothing+");
    let de = h.app.sketch.dim_edit.clone().expect("still open");
    assert!(de.error.is_some(), "{de:?}");
    assert!((length_of(&h, l) - 40.0).abs() < 1e-9, "nothing applied");
    // A dimension cannot follow itself.
    h.frame(vec![Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    type_and_enter(&mut h, "d1*2");
    assert!(h.app.sketch.dim_edit.as_ref().unwrap().error.is_some());
    // A valid value goes through.
    h.frame(vec![Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    type_and_enter(&mut h, "35");
    assert!(h.app.sketch.dim_edit.is_none());
    assert!((length_of(&h, l) - 35.0).abs() < 1e-6);
}

#[test]
fn clicking_another_dimension_while_typing_uses_its_name() {
    let mut h = Harness::new();
    let a = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    let b = line(&mut h, (0.0, 30.0), (25.0, 30.0));
    let first = dim(&mut h, "length", &[a], (20.0, -10.0));
    dimension_of(&mut h, &[(10.0, 30.0)], (10.0, 42.0));
    assert!(h.app.sketch.dim_edit.is_some());
    // The selected value is replaced by the name of the clicked dimension.
    h.frame(vec![]);
    let p = label_pos(&h, first);
    click_at(&mut h, p);
    assert_eq!(h.app.sketch.dim_edit.as_ref().unwrap().text, "d1");
    h.frame(vec![Harness::key_event(Key::Enter, true)]);
    h.frame(vec![]);
    assert!(h.app.sketch.dim_edit.is_none());
    assert!((length_of(&h, b) - 40.0).abs() < 1e-6);
    // DIM-10: it follows d1 (with fx:).
    h.app
        .run(
            "sketch.set_dimension",
            json!({"constraint": first.0, "value": 50}),
        )
        .unwrap();
    assert!((length_of(&h, b) - 50.0).abs() < 1e-6);
}

// ---------------------------------------------------------------------
// Scale entire sketch at first dimension, locked values
// ---------------------------------------------------------------------

fn sketch_with_a_rectangle_and_a_circle(h: &mut Harness) -> (Vec<EntityId>, EntityId) {
    let r = h
        .app
        .run(
            "sketch.rectangle",
            json!({"corner1": [10.0, 10.0], "corner2": [30.0, 20.0]}),
        )
        .unwrap();
    let lines: Vec<EntityId> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .collect();
    let c = circle(h, (50.0, 15.0), 5.0);
    (lines, c)
}

#[test]
fn the_first_dimension_scales_the_whole_sketch_when_the_option_is_on() {
    let mut h = Harness::new();
    h.app.sketch.options.scale_first_dimension = true;
    let (lines, c) = sketch_with_a_rectangle_and_a_circle(&mut h);
    let before = h.undo_depth();
    // DIM-18: the bottom edge is set to twice its length.
    dimension_of(&mut h, &[(20.0, 10.0)], (20.0, 4.0));
    assert!(h.app.sketch.dim_edit.as_ref().unwrap().scale_sketch);
    type_and_enter(&mut h, "40");
    assert!(h.app.sketch.dim_edit.is_none());
    assert!((length_of(&h, lines[0]) - 40.0).abs() < 1e-6);
    assert!(
        (length_of(&h, lines[1]) - 20.0).abs() < 1e-6,
        "height doubled"
    );
    let centre = h.sk().point(h.sk().center_of(c).unwrap()).unwrap();
    assert!(close(centre, v(100.0, 30.0)), "{centre:?}");
    assert!((h.sk().radius(c).unwrap() - 10.0).abs() < 1e-6);
    let (p0, _) = h.sk().endpoints(lines[0]).unwrap();
    assert!(close(h.sk().point(p0).unwrap(), v(20.0, 20.0)));
    // One undo step for the dimension and the scale.
    assert_eq!(h.undo_depth(), before + 1);
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(dims(&h).is_empty());
    assert!((h.sk().radius(c).unwrap() - 5.0).abs() < 1e-9);
    // Only the first dimension scales: the left edge after it does not.
    dimension_of(&mut h, &[(20.0, 10.0)], (20.0, 4.0));
    type_and_enter(&mut h, "40");
    dimension_of(&mut h, &[(20.0, 30.0)], (8.0, 30.0));
    assert!(!h.app.sketch.dim_edit.as_ref().unwrap().scale_sketch);
}

#[test]
fn a_sketch_scaled_off_the_screen_brings_the_view_along() {
    let mut h = Harness::new();
    h.app.sketch.options.scale_first_dimension = true;
    let (lines, c) = sketch_with_a_rectangle_and_a_circle(&mut h);
    let distance = h.app.camera.distance;
    dimension_of(&mut h, &[(20.0, 10.0)], (20.0, 4.0));
    type_and_enter(&mut h, "200");
    assert!((length_of(&h, lines[0]) - 200.0).abs() < 1e-6);
    assert!((h.sk().radius(c).unwrap() - 50.0).abs() < 1e-6);
    // DIM-18: the view fits the result that left the screen.
    assert!(
        h.app.camera.distance > distance * 2.0,
        "{}",
        h.app.camera.distance
    );
    let centre = h.sk().point(h.sk().center_of(c).unwrap()).unwrap();
    let (_, frame) = crate::sketch_mode::active_frame(&h.app).unwrap();
    let (px, _) = h.app.camera.project(frame.uv_to_world(centre)).unwrap();
    let vp = h.app.camera.viewport;
    assert!(px.x >= 0.0 && px.x <= vp.x && px.y >= 0.0 && px.y <= vp.y);
}

#[test]
fn without_the_option_only_the_dimensioned_entity_changes() {
    let mut h = Harness::new();
    let (lines, c) = sketch_with_a_rectangle_and_a_circle(&mut h);
    // PREF-03.
    dimension_of(&mut h, &[(20.0, 10.0)], (20.0, 4.0));
    assert!(!h.app.sketch.dim_edit.as_ref().unwrap().scale_sketch);
    type_and_enter(&mut h, "40");
    assert!((length_of(&h, lines[0]) - 40.0).abs() < 1e-6);
    assert!((length_of(&h, lines[1]) - 10.0).abs() < 1e-6);
    assert!((h.sk().radius(c).unwrap() - 5.0).abs() < 1e-9);
    let centre = h.sk().point(h.sk().center_of(c).unwrap()).unwrap();
    assert!(close(centre, v(50.0, 15.0)));
}

#[test]
fn a_typed_value_that_over_constrains_becomes_a_driven_dimension_with_a_notice() {
    let mut h = Harness::new();
    let p1 = point(&mut h, 0.0, 20.0);
    let p2 = point(&mut h, 40.0, 20.0);
    for p in [p1, p2] {
        h.app
            .run(
                "sketch.constrain",
                json!({"kind": "fix", "entities": [p.0]}),
            )
            .unwrap();
    }
    // A line between two fixed points with its length typed: the length
    // is already defined.
    h.tool(SketchTool::Line(Default::default()));
    h.click(v(0.0, 20.0));
    h.move_to(v(40.0, 20.0));
    h.type_digits("40");
    h.click(v(40.0, 20.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 1, "{:?}", h.app.sketch.notice);
    let d = dims(&h);
    assert_eq!(d.len(), 1, "the typed length was not dropped");
    assert!(d[0].1.driven, "{:?}", d[0].1);
    let notice = h.app.sketch.notice.clone().map(|n| n.0).unwrap_or_default();
    assert!(
        notice.contains("Length 40 would over-constrain the sketch"),
        "{notice}"
    );
}

#[test]
fn stale_picks_and_prompts_are_dropped_after_an_undo() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    let q = point(&mut h, 20.0, 30.0);
    h.tool(SketchTool::Dimension);
    h.click(v(20.0, 30.0));
    h.click(v(20.0, 0.0));
    assert_eq!(
        (h.app.sketch.dim_first, h.app.sketch.dim.second),
        (Some(q), Some(l))
    );
    // The line goes: its pick goes with it.
    h.app.run("document.undo", json!({})).unwrap();
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(h.app.sketch.dim_first.is_none() && h.app.sketch.dim.second.is_none());
    let mut st = dimension::DimState {
        second: Some(EntityId(999)),
        hover: Some(ConstraintId(77)),
        prompt: Some(dimension::Prompt {
            constraint: ConstraintId(77),
            undo_depth: 0,
        }),
        ..Default::default()
    };
    st.sanitize(h.sk());
    assert_eq!(st, dimension::DimState::default());
}

// ---------------------------------------------------------------------
// Parameters dialog (the whole application, headless)
// ---------------------------------------------------------------------

mod parameters_dialog {
    use super::*;
    use crate::app::CadApp;
    use crate::dialogs::{Dialog, model_value, param_rows};
    use crate::headless::{Headless, enter_sketch, new_app, pointer_button, pointer_move};
    use crate::ui::marked;

    fn click(h: &mut Headless, app: &mut CadApp, at: Pos2) {
        h.app_frame_with(app, vec![pointer_move(at.x, at.y)]);
        h.app_frame_with(app, vec![pointer_button(at.x, at.y, true)]);
        h.app_frame_with(app, vec![pointer_button(at.x, at.y, false)]);
        h.settle(app, 2);
    }

    /// Replaces the text of the focused box and presses Enter.
    fn retype(h: &mut Headless, app: &mut CadApp, text: &str) {
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        h.app_frame_with(app, vec![key(Key::A, Modifiers::COMMAND)]);
        h.app_frame_with(app, vec![Event::Text(text.into())]);
        h.app_frame_with(app, vec![key(Key::Enter, Modifiers::NONE)]);
        h.settle(app, 2);
    }

    fn mark(h: &Headless, kind: &str, name: &str) -> Pos2 {
        marked(&h.ctx, (kind, name))
            .unwrap_or_else(|| panic!("no {kind} for {name}"))
            .center()
    }

    fn line(app: &mut CadApp, a: [f64; 2], b: [f64; 2]) -> u64 {
        app.run("sketch.line", json!({"start": a, "end": b}))
            .unwrap()["entities"][0]
            .as_u64()
            .unwrap()
    }

    fn length(app: &CadApp, l: u64) -> f64 {
        let sk = app.sketch_ref().unwrap();
        let (a, b) = sk.endpoints(EntityId(l as u32)).unwrap();
        sk.point(a).unwrap().distance(sk.point(b).unwrap())
    }

    #[test]
    fn model_parameters_are_listed_edited_and_renamed() {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        app.run("parameter.set", json!({"name": "w", "expression": "40 mm"}))
            .unwrap();
        let a = line(&mut app, [0.0, 0.0], [30.0, 0.0]);
        let b = line(&mut app, [0.0, 20.0], [25.0, 20.0]);
        let c = line(&mut app, [50.0, 0.0], [50.0, 15.0]);
        for (l, extra) in [
            (a, json!({"value": "w"})),
            (b, json!({})),
            (c, json!({"driven": true})),
        ] {
            let mut args = json!({"kind": "length", "entities": [l]});
            for (k, v) in extra.as_object().unwrap() {
                args[k] = v.clone();
            }
            app.run("sketch.constrain", args).unwrap();
        }
        // The rows of parameter.list: the user parameter, then one model
        // parameter per dimension.
        let (user, model) = param_rows(&mut app);
        assert_eq!(user.len(), 1);
        assert_eq!(
            (user[0].name.as_str(), user[0].expression.as_str()),
            ("w", "40 mm")
        );
        let names: Vec<&str> = model.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["d1", "d2", "d3"]);
        assert_eq!(model[0].expression, "w");
        assert_eq!(model[1].expression, "25 mm");
        assert_eq!(
            (model[1].unit.as_str(), model[1].value.as_str()),
            ("mm", "25 mm")
        );
        assert!(model[2].driven && !model[1].driven);
        assert!(!model[0].sketch.is_empty());
        // What a model parameter's field sends.
        assert_eq!(model_value("30 mm", "mm"), json!(30.0));
        assert_eq!(model_value(" 12 ", "deg"), json!(12.0));
        assert_eq!(model_value("w/2", "mm"), json!("w/2"));
        assert_eq!(model_value("1 in", "mm"), json!("1 in"));
        // The window shows both sections.
        app.dialog = Some(Dialog::parameters(&app.session));
        h.settle(&mut app, 3);
        for name in ["w", "d1", "d2", "d3"] {
            mark(&h, "param_expr", name);
        }
        // Removing w, which d1 uses, is refused with the reason.
        let at = mark(&h, "param_remove", "w");
        click(&mut h, &mut app, at);
        match &app.dialog {
            Some(Dialog::Parameters { error: Some(e), .. }) => {
                assert!(e.contains("d1"), "{e}")
            }
            other => panic!("no error shown: {other:?}"),
        }
        assert!(app.session.document.parameters().items.contains_key("w"));
        // d2 takes a new value from its field.
        let at = mark(&h, "param_expr", "d2");
        click(&mut h, &mut app, at);
        retype(&mut h, &mut app, "30");
        assert!((length(&app, b) - 30.0).abs() < 1e-6, "{}", length(&app, b));
        // ✎ renames it, with every reference.
        let at = mark(&h, "param_rename", "d2");
        click(&mut h, &mut app, at);
        retype(&mut h, &mut app, "Height");
        assert!(app.session.document.find_dimension("Height").is_some());
        let (_, model) = param_rows(&mut app);
        assert_eq!(model[1].name, "Height");
        // Setting w moves d1.
        let at = mark(&h, "param_expr", "w");
        click(&mut h, &mut app, at);
        retype(&mut h, &mut app, "44 mm");
        assert!((length(&app, a) - 44.0).abs() < 1e-6);
    }
}
