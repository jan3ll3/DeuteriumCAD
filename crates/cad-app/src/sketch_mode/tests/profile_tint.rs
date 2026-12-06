//! Closed profiles ("sketch faces") take the hover and selection tints
//! in the active sketch, and a click inside one selects it
//! (`docs/behaviour/sketch.md` 7.1 and 8, PRO-08 to PRO-10): the
//! tints are the painted meshes in the theme's profile colours.

use super::harness::*;
use cad_doc::FeatureKind;
use egui::{Color32, Key, Modifiers, Rect};
use serde_json::json;

/// Where meshes of colour `c` were painted in the last frame.
fn tinted(h: &Harness, c: Color32) -> Vec<Rect> {
    h.meshes
        .iter()
        .filter(|m| m.color == Some(c) && m.triangles > 0)
        .map(|m| m.rect)
        .collect()
}

/// Two 40 × 30 rectangles side by side: two profiles.
fn two_squares() -> Harness {
    let mut h = Harness::new();
    for x in [0.0, 60.0] {
        h.app
            .run(
                "sketch.rectangle",
                json!({"corner1": [x, 0.0], "corner2": [x + 40.0, 30.0]}),
            )
            .unwrap();
    }
    h.frame(vec![]);
    h
}

/// The screen box of the rectangle from `(x, 0)` to `(x + 40, 30)`.
fn square_box(h: &Harness, x: f64) -> Rect {
    Rect::from_two_pos(h.pos(v(x, 0.0)), h.pos(v(x + 40.0, 30.0))).expand(1.0)
}

#[test]
fn pro_08_the_profile_under_the_pointer_is_tinted_and_a_click_selects_it() {
    let mut h = two_squares();
    let hl = h.app.appearance.theme.highlight();
    h.move_to(v(20.0, 15.0));
    h.frame(vec![]);
    let hover = tinted(&h, hl.profile_hover);
    assert_eq!(hover.len(), 1, "one hover tint: {:?}", h.meshes);
    assert!(square_box(&h, 0.0).contains_rect(hover[0]), "{hover:?}");
    assert!(tinted(&h, hl.profile_selected).is_empty());
    // A click selects it: the selection tint, and the hover tint goes.
    h.click(v(20.0, 15.0));
    assert_eq!(h.app.session.selection.sketch_profiles.len(), 1);
    h.frame(vec![]);
    let picked = tinted(&h, hl.profile_selected);
    assert_eq!(picked.len(), 1);
    assert!(square_box(&h, 0.0).contains_rect(picked[0]));
    assert!(tinted(&h, hl.profile_hover).is_empty());
    assert_eq!(h.app.session.selection.summary(), "1 profile");
    // Shift adds the second; Ctrl takes the first away.
    h.click_with(v(80.0, 15.0), Modifiers::SHIFT);
    assert_eq!(h.app.session.selection.sketch_profiles.len(), 2);
    h.frame(vec![]);
    assert_eq!(tinted(&h, hl.profile_selected).len(), 2);
    h.click_with(v(20.0, 15.0), Modifiers::COMMAND);
    assert_eq!(h.app.session.selection.sketch_profiles.len(), 1);
    h.frame(vec![]);
    let picked = tinted(&h, hl.profile_selected);
    assert_eq!(picked.len(), 1);
    assert!(square_box(&h, 60.0).contains_rect(picked[0]));
    // Under the pointer again, the first takes the hover tint.
    assert_eq!(tinted(&h, hl.profile_hover).len(), 1);
    // A plain click on empty canvas clears the selection.
    h.click(v(-40.0, -40.0));
    assert!(h.app.session.selection.sketch_profiles.is_empty());
    h.frame(vec![]);
    assert!(tinted(&h, hl.profile_selected).is_empty());
}

#[test]
fn pro_09_curves_win_over_the_profile_they_bound() {
    let mut h = two_squares();
    let hl = h.app.appearance.theme.highlight();
    // On the bottom side of the first square: the line, not the profile.
    h.move_to(v(20.0, 0.0));
    h.frame(vec![]);
    assert!(h.app.sketch.hover_entity.is_some());
    assert!(tinted(&h, hl.profile_hover).is_empty());
    h.click(v(20.0, 0.0));
    assert_eq!(h.selected().len(), 1);
    assert!(h.app.session.selection.sketch_profiles.is_empty());
    // A profile then a curve with Shift: both selected; a plain click on a
    // curve leaves the curve alone.
    h.click_with(v(20.0, 15.0), Modifiers::SHIFT);
    assert_eq!(h.app.session.selection.sketch_profiles.len(), 1);
    assert_eq!(h.selected().len(), 1);
    h.click(v(80.0, 0.0));
    assert!(h.app.session.selection.sketch_profiles.is_empty());
    assert_eq!(h.selected().len(), 1);
}

#[test]
fn pro_10_e_extrudes_the_selected_profiles() {
    let mut h = two_squares();
    h.click(v(80.0, 15.0));
    assert_eq!(h.app.session.selection.sketch_profiles.len(), 1);
    h.key(Key::E);
    assert!(h.app.session.active_sketch.is_none(), "left sketch mode");
    let f = h.app.session.document.features().last().unwrap().clone();
    let FeatureKind::Extrude(e) = &f.kind else {
        panic!("not an extrude: {:?}", f.kind);
    };
    assert_eq!(e.profiles.len(), 1);
    assert!((e.profiles[0].point.x - 80.0).abs() < 20.0);
    assert!(!f.suppressed, "it does not wait for a profile");
}
