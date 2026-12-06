//! The Select tool's selection filters (spec 7.3): Sketch Curves, Sketch
//! Points, Sketch Constraints and Dimensions decide what a click, a hover, a
//! drag or a window takes.

use super::harness::*;
use serde_json::json;

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> cad_sketch::EntityId {
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
        )
        .unwrap();
    cad_sketch::EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

#[test]
fn filters_decide_what_clicks_and_windows_take() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (-40.0, 10.0), (40.0, 10.0));
    let (s, _) = h.sk().endpoints(l).unwrap();
    // Curves off: a click on the line takes nothing, its end point is
    // still taken.
    h.app.sketch.select_filter.curves = false;
    h.click(v(0.0, 10.0));
    assert!(h.selected().is_empty());
    h.click(v(-40.0, 10.0));
    assert_eq!(h.selected(), vec![s]);
    // A window takes only the points.
    h.click(v(0.0, -60.0));
    h.drag(v(-60.0, 40.0), v(60.0, -20.0));
    let sel = h.selected();
    assert!(!sel.contains(&l) && sel.contains(&s), "{sel:?}");
    // Points off too: the window takes nothing, and pressing on the end
    // point starts a window instead of dragging it.
    h.app.sketch.select_filter.points = false;
    h.click(v(0.0, -60.0));
    let before = h.sk().point(s).unwrap();
    h.drag(v(-40.0, 10.0), v(-30.0, 30.0));
    assert!(h.selected().is_empty());
    assert!(close(h.sk().point(s).unwrap(), before), "not dragged");
    // Back on.
    h.app.sketch.select_filter = Default::default();
    h.click(v(0.0, 10.0));
    assert_eq!(h.selected(), vec![l]);
}

#[test]
fn constraint_and_dimension_filters() {
    let mut h = Harness::new();
    let l = line(&mut h, (-40.0, 10.0), (40.0, 10.0));
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "horizontal", "entities": [l.0]}),
        )
        .unwrap();
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "length", "entities": [l.0]}),
        )
        .unwrap();
    h.frame(vec![]);
    h.frame(vec![]);
    let glyph = h
        .app
        .sketch
        .glyphs
        .first()
        .map(|g| g.rect)
        .expect("a glyph");
    let label = h
        .app
        .sketch
        .dim_labels
        .first()
        .map(|(_, r)| *r)
        .expect("a label");
    // Off: neither is taken by a click.
    h.app.sketch.select_filter.constraints = false;
    h.app.sketch.select_filter.dimensions = false;
    h.click_px(glyph.center());
    h.click_px(label.center());
    assert!(h.app.session.selection.sketch_constraints.is_empty());
    // On: a click on the glyph selects its constraint.
    h.app.sketch.select_filter.constraints = true;
    h.click_px(glyph.center());
    assert_eq!(h.app.session.selection.sketch_constraints.len(), 1);
}

#[test]
fn the_palette_lists_the_filters_with_the_select_tool() {
    use crate::headless::{self, new_app};
    let (mut h, mut app) = new_app(1.0);
    headless::enter_sketch(&mut h, &mut app);
    h.settle(&mut app, 2);
    for name in [
        "Sketch Curves",
        "Sketch Points",
        "Sketch Constraints",
        "Dimensions",
    ] {
        assert!(
            crate::ui::marked(&h.ctx, ("palette", name)).is_some(),
            "{name}"
        );
    }
    let r = crate::ui::marked(&h.ctx, ("palette", "Sketch Points")).unwrap();
    for _ in 0..40 {
        h.app_frame_with(
            &mut app,
            vec![headless::pointer_move(r.center().x, r.center().y)],
        );
    }
    h.app_frame_with(
        &mut app,
        vec![headless::pointer_button(r.center().x, r.center().y, true)],
    );
    h.app_frame_with(
        &mut app,
        vec![headless::pointer_button(r.center().x, r.center().y, false)],
    );
    assert!(!app.sketch.select_filter.points);
}
