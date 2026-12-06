//! The palette's Show Construction Geometries and Show Projected
//! Geometries switches, and the lock of a fully constrained sketch in the
//! browser.

use super::harness::*;
use crate::sketch_mode::{SketchTool, hidden_entities};
use cad_sketch::EntityId;
use serde_json::json;

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64), construction: bool) -> EntityId {
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [a.0, a.1], "end": [b.0, b.1], "construction": construction}),
        )
        .unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

#[test]
fn hidden_construction_geometry_is_not_drawn_picked_or_snapped_to() {
    let mut h = Harness::new();
    let normal = line(&mut h, (-40.0, -20.0), (40.0, -20.0), false);
    let cons = line(&mut h, (-40.0, 20.0), (40.0, 20.0), true);
    assert!(h.sk().is_construction(cons));
    h.move_to(v(0.0, 20.0));
    assert_eq!(h.app.sketch.hover_entity, Some(cons));
    h.app.sketch.options.show_construction = false;
    h.frame(vec![]);
    // The line and its own end points are hidden; the normal line is not.
    let hidden = hidden_entities(h.sk(), &h.app.sketch.options);
    assert!(hidden.contains(&cons) && !hidden.contains(&normal));
    let (s, e) = h.sk().endpoints(cons).unwrap();
    assert!(hidden.contains(&s) && hidden.contains(&e));
    assert_eq!(*h.app.sketch.hidden, hidden);
    // Not picked by hover, a click or a window.
    h.move_to(v(0.0, 20.0));
    assert_eq!(h.app.sketch.hover_entity, None);
    h.click(v(0.0, 20.0));
    assert!(h.selected().is_empty());
    h.drag(v(-60.0, 40.0), v(60.0, -40.0));
    let sel = h.selected();
    assert!(sel.contains(&normal) && !sel.contains(&cons), "{sel:?}");
    // Not a snap target for a drawing tool.
    h.tool(SketchTool::Line(Default::default()));
    h.app.sketch.options.snap_to_grid = false;
    h.move_to(v(40.3, 20.2));
    let c = h.app.sketch.cursor.clone().expect("a cursor");
    assert!(c.point.is_none_or(|p| p != e), "{c:?}");
    // Switched back on, it is there again.
    h.app.sketch.options.show_construction = true;
    h.tool(SketchTool::Select);
    h.move_to(v(0.0, 20.0));
    assert_eq!(h.app.sketch.hover_entity, Some(cons));
}

#[test]
fn an_end_point_shared_with_shown_geometry_stays() {
    use cad_sketch::Sketch;
    let mut sk = Sketch::with_origin();
    let a = sk.add_point(v(0.0, 0.0));
    let joint = sk.add_point(v(40.0, 0.0));
    let c = sk.add_point(v(40.0, 30.0));
    let normal = sk.add_line_between(a, joint);
    let cons = sk.add_line_between(joint, c);
    sk.set_construction(cons, true);
    let mut o = crate::sketch_mode::SketchOptions::default();
    assert!(hidden_entities(&sk, &o).is_empty());
    o.show_construction = false;
    let hidden = hidden_entities(&sk, &o);
    assert!(hidden.contains(&cons) && hidden.contains(&c));
    assert!(!hidden.contains(&joint), "the shared point stays");
    assert!(!hidden.contains(&normal) && !hidden.contains(&a));
    assert!(!hidden.contains(&Sketch::ORIGIN));
}

#[test]
fn hidden_projected_geometry_is_not_drawn_or_picked() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": [20.0, 10.0, 5.0]}),
        )
        .unwrap();
    let id = r["feature"]["id"].as_u64().unwrap();
    h.app
        .run("feature.move", json!({"id": id, "index": 0}))
        .unwrap();
    let body = *h.app.session.document.bodies().keys().next().unwrap();
    let made = h
        .app
        .run(
            "sketch.project",
            json!({"bodies": [cad_api::body_id_to_string(body)]}),
        )
        .unwrap();
    let projected: Vec<EntityId> = made["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .filter(|e| h.sk().is_curve(*e))
        .collect();
    assert!(!projected.is_empty());
    h.frame(vec![]);
    h.move_to(v(10.0, 0.0));
    assert!(
        h.app
            .sketch
            .hover_entity
            .is_some_and(|e| projected.contains(&e))
    );
    h.app.sketch.options.show_projected = false;
    h.frame(vec![]);
    h.move_to(v(10.0, 0.0));
    assert_eq!(h.app.sketch.hover_entity, None);
    assert!(projected.iter().all(|e| h.app.sketch.hidden.contains(e)));
    // The sketch origin stays, even where a projected corner meets it.
    assert!(!h.app.sketch.hidden.contains(&cad_sketch::Sketch::ORIGIN));
}

#[test]
fn a_fully_constrained_sketch_has_a_lock_in_the_browser() {
    use crate::headless::{self, new_app};
    let (mut h, mut app) = new_app(1.0);
    headless::enter_sketch(&mut h, &mut app);
    let sketch = app.session.active_sketch.unwrap();
    let key = ("lock", format!("sketch:{}", sketch.0));
    // An empty sketch is not "fully constrained".
    h.settle(&mut app, 2);
    assert!(crate::ui::marked(&h.ctx, key.clone()).is_none());
    let r = app
        .run(
            "sketch.line",
            json!({"start": [0.0, 0.0], "end": [30.0, 0.0]}),
        )
        .unwrap();
    let l = r["entities"][0].as_u64().unwrap();
    h.settle(&mut app, 2);
    assert!(crate::ui::marked(&h.ctx, key.clone()).is_none(), "free");
    app.run("sketch.constrain", json!({"kind": "fix", "entities": [l]}))
        .unwrap();
    h.settle(&mut app, 2);
    assert!(crate::browser::fully_constrained(&app, sketch));
    assert!(crate::ui::marked(&h.ctx, key).is_some(), "the lock shows");
}
