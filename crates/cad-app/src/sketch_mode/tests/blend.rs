//! Blend Curve (spec 4.8, BLD-01) driven through the headless application:
//! the ribbon button, the palette's Tangent / Curvature choice, the picks
//! near the curve ends with the live preview, the command it runs (one undo
//! step) and the continuity of the result, measured on the curves.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::modify::GhostKind;
use crate::ui;
use cad_math::Vec2;
use cad_sketch::modify::Continuity;
use cad_sketch::{ConstraintKind, Entity, EntityId};
use egui::Key;
use serde_json::json;

fn sketch() -> Harness {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.panels = true;
    h.frame(vec![]);
    h.frame(vec![]);
    h
}

fn first(r: &serde_json::Value) -> EntityId {
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    first(
        &h.app
            .run(
                "sketch.line",
                json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
            )
            .unwrap(),
    )
}

/// The splines of the sketch, in creation order.
fn splines(h: &Harness) -> Vec<EntityId> {
    h.sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Spline { .. }))
        .map(|(id, _)| *id)
        .collect()
}

fn markers(h: &Harness) -> Vec<Vec2> {
    h.app
        .sketch
        .modify
        .ghosts
        .iter()
        .filter(|g| g.kind == GhostKind::Marker)
        .map(|g| g.pts[0])
        .collect()
}

fn notice(h: &Harness) -> String {
    h.app
        .sketch
        .notice
        .as_ref()
        .map(|(t, _)| t.clone())
        .unwrap_or_default()
}

/// The outward unit tangent and the curvature vector of `curve` at its end
/// point `end`, measured on the evaluated curve.
fn end_frame(h: &Harness, curve: EntityId, end: EntityId) -> (Vec2, Vec2) {
    let sk = h.sk();
    let (first, _) = sk.curve_ends(curve).unwrap();
    let g = sk.curve(curve).unwrap();
    let at_start = first == end;
    let t = if at_start {
        g.interval.t0
    } else {
        g.interval.t1
    };
    let tangent = g.curve.deriv(t).normalize();
    let k = match &g.curve {
        cad_geom::Curve2::Circle(c) => {
            let p = g.curve.eval(t);
            (c.center - p) / (c.radius * c.radius)
        }
        cad_geom::Curve2::BSpline(n) => {
            let d = n.derivs(t, 2);
            let (d1, d2) = (d[1].truncate(), d[2].truncate());
            (d2 - tangent * d2.dot(tangent)) / d1.length_squared()
        }
        _ => Vec2::ZERO,
    };
    (if at_start { -tangent } else { tangent }, k)
}

/// The blend `spline` leaves `curve` at the curve's end `end` smoothly:
/// tangent, and with `g2` with the curve's curvature.
fn assert_joint(h: &Harness, spline: EntityId, curve: EntityId, end: EntityId, g2: bool) {
    let sk = h.sk();
    let at = sk.point(end).unwrap();
    let pts = sk.spline_points(spline);
    let mine = *[pts[0], *pts.last().unwrap()]
        .iter()
        .find(|p| sk.point(**p).unwrap().distance(at) < 1e-9)
        .expect("the blend ends at the curve's end");
    let (tc, kc) = end_frame(h, curve, end);
    let (tb, kb) = end_frame(h, spline, mine);
    assert!((tc + tb).length() < 1e-6, "not tangent: {tc:?} {tb:?}");
    if g2 {
        let scale = kc.length().max(kb.length()).max(1e-3);
        assert!(
            (kc - kb).length() < 1e-6 * scale,
            "curvature {kc:?} vs {kb:?}"
        );
    }
}

#[test]
fn bld_01_blend_curve_joins_two_curves_tangent_or_curvature_continuous() {
    let mut h = sketch();
    let a = line(&mut h, (-60.0, 0.0), (-20.0, 0.0));
    let b = line(&mut h, (20.0, 30.0), (60.0, 30.0));
    let (_, a1) = h.sk().endpoints(a).unwrap();
    let (b0, b1) = h.sk().endpoints(b).unwrap();
    // MODIFY > Blend Curve on the ribbon.
    let r = ui::marked(&h.ctx, ("ribbon", "Blend Curve")).expect("Blend Curve button");
    h.click_px(r.center());
    assert_eq!(h.app.sketch.tool, SketchTool::Blend);
    assert_eq!(h.app.sketch.modify.opts.blend, Continuity::Tangent);
    // Hovering a line marks the end the blend would start from.
    h.move_to(v(-25.0, 0.0));
    assert_eq!(markers(&h), vec![v(-20.0, 0.0)]);
    h.click(v(-25.0, 0.0));
    assert_eq!(h.app.sketch.curves, vec![a]);
    // Over the second curve near its start: the blend is previewed and both
    // ends are marked; nothing is made yet.
    h.move_to(v(25.0, 30.0));
    assert_eq!(h.app.sketch.draft.solid.len(), 1, "a preview");
    let m = markers(&h);
    assert!(
        m.contains(&v(-20.0, 0.0)) && m.contains(&v(20.0, 30.0)),
        "{m:?}"
    );
    assert!(splines(&h).is_empty());
    let depth = h.undo_depth();
    h.click(v(25.0, 30.0));
    let made = splines(&h);
    assert_eq!(made.len(), 1);
    let g1 = made[0];
    assert_eq!(h.undo_depth(), depth + 1, "one undo step");
    let kinds = h.kinds();
    for k in [
        ConstraintKind::Tangent(g1, a),
        ConstraintKind::Tangent(g1, b),
    ] {
        assert!(kinds.contains(&k), "{k:?} in {kinds:?}");
    }
    assert_joint(&h, g1, a, a1, false);
    assert_joint(&h, g1, b, b0, false);
    // The tool waits for the next pair.
    assert_eq!(h.app.sketch.tool, SketchTool::Blend);
    assert!(h.app.sketch.curves.is_empty());

    // Curvature Blend Curve (G2) from the palette, between an arc and the
    // far end of the second line.
    let row = ui::marked(&h.ctx, ("palette", "Curvature Blend Curve (G2)"))
        .expect("the palette offers the continuity");
    h.click_px(row.center());
    assert_eq!(h.app.sketch.modify.opts.blend, Continuity::Curvature);
    let arc = first(
        &h.app
            .run(
                "sketch.arc",
                json!({"center": [80.0, -20.0], "start": [100.0, -20.0], "end": [80.0, 0.0]}),
            )
            .unwrap(),
    );
    let (_, arc_end) = h.sk().endpoints(arc).unwrap();
    // The arc picked near its end (80, 0), the line near (60, 30).
    let on_arc = v(
        80.0 + 20.0 * 80f64.to_radians().cos(),
        -20.0 + 20.0 * 80f64.to_radians().sin(),
    );
    h.click(on_arc);
    assert_eq!(h.app.sketch.curves, vec![arc]);
    h.click(v(57.0, 30.0));
    let made = splines(&h);
    assert_eq!(made.len(), 2);
    let g2 = made[1];
    match &h.sk().entities[&g2] {
        Entity::Spline { degree, fit, .. } => assert!(*degree == 5 && !*fit),
        other => panic!("{other:?}"),
    }
    let kinds = h.kinds();
    for k in [
        ConstraintKind::Curvature(g2, arc),
        ConstraintKind::Curvature(g2, b),
    ] {
        assert!(kinds.contains(&k), "{k:?} in {kinds:?}");
    }
    assert_joint(&h, g2, arc, arc_end, true);
    assert_joint(&h, g2, b, b1, true);
    // The first blend still holds after the second (they share line b).
    assert_joint(&h, g1, b, b0, false);
}

#[test]
fn picks_that_cannot_blend_and_enter_and_esc() {
    let mut h = sketch();
    let a = line(&mut h, (-60.0, 0.0), (-20.0, 0.0));
    h.app
        .run(
            "sketch.circle",
            json!({"center": [30.0, 0.0], "radius": 10.0}),
        )
        .unwrap();
    h.tool(SketchTool::Blend);
    // A circle has no end.
    h.click(v(40.0, 0.0));
    assert!(h.app.sketch.curves.is_empty());
    assert!(notice(&h).contains("not circles"), "{}", notice(&h));
    // Clicking the first curve again drops it.
    h.click(v(-30.0, 0.0));
    assert_eq!(h.app.sketch.curves, vec![a]);
    h.click(v(-35.0, 0.0));
    assert!(h.app.sketch.curves.is_empty());
    // Esc drops a first pick, the next Esc leaves the tool.
    h.click(v(-30.0, 0.0));
    h.key(Key::Escape);
    assert!(h.app.sketch.curves.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Blend);
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    // Enter with nothing picked ends the tool too.
    h.tool(SketchTool::Blend);
    h.key(Key::Enter);
    h.frame(vec![]);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(splines(&h).is_empty());
}
