//! Picking a text by its glyphs (hover, click, double-click, right-click,
//! Delete), copying it with its frame, and the Bold and Font fields of the
//! Text dialog.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use cad_math::Vec2;
use cad_sketch::text::{TextFont, TextId, TextPlacement};
use cad_sketch::{EntityId, Sketch};
use egui::{Event, Key, Modifiers};
use serde_json::{Value, json};

/// A text "I" centred in a 100 x 60 frame: its stem is far from the frame.
fn centered_i(h: &mut Harness) -> (TextId, Value) {
    let r = h
        .app
        .run(
            "sketch.text",
            json!({"content": "I", "corner": [0, 0], "corner2": [100, 60], "height": 40,
                   "align": "center", "valign": "middle"}),
        )
        .unwrap();
    h.frame(vec![]);
    (TextId(r["text"].as_u64().unwrap() as u32), r)
}

/// A point inside a glyph of the text that `avoid` does not rule out.
fn glyph_point(h: &Harness, tid: TextId, avoid: impl Fn(Vec2) -> bool) -> Vec2 {
    let sk = h.sk();
    let mut lo = Vec2::splat(f64::MAX);
    let mut hi = Vec2::splat(f64::MIN);
    for l in sk.text_loops(tid) {
        for g in l {
            for i in 0..=8 {
                let p = g.curve.eval(g.interval.lerp(i as f64 / 8.0));
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
    }
    let mut y = lo.y;
    while y <= hi.y {
        let mut x = lo.x;
        while x <= hi.x {
            let p = Vec2::new(x, y);
            if sk.text_hit(tid, p, 0.0) && !avoid(p) {
                return p;
            }
            x += 0.25;
        }
        y += 0.25;
    }
    panic!("no glyph point in {lo:?} {hi:?}");
}

fn frame_lines(sk: &Sketch, tid: TextId) -> Vec<EntityId> {
    match &sk.texts[&tid].placement {
        TextPlacement::Frame { lines, .. } => lines.to_vec(),
        TextPlacement::Path { curve, .. } => vec![*curve],
    }
}

fn double_click(h: &mut Harness, uv: Vec2) {
    h.time += 0.6;
    let p = h.pos(uv);
    h.frame(vec![Event::PointerMoved(p)]);
    for _ in 0..2 {
        h.button(p, true);
        h.button(p, false);
    }
    h.frame(vec![]);
}

#[test]
fn txt_06_hovering_a_glyph_highlights_the_text_and_a_click_selects_it_as_a_unit() {
    let mut h = Harness::new();
    let (tid, _) = centered_i(&mut h);
    let lines = frame_lines(h.sk(), tid);
    let inside = glyph_point(&h, tid, |_| false);
    // Over the glyph: the text is hovered, no point or curve is.
    h.move_to(inside);
    assert_eq!(h.app.sketch.hover_text, Some(tid));
    assert_eq!(h.app.sketch.hover_entity, None);
    assert_eq!(h.app.sketch.hover_point, None);
    // Over the empty canvas it is not.
    h.move_to(v(-80.0, -80.0));
    assert_eq!(h.app.sketch.hover_text, None);
    // A click selects the text and its frame lines, nothing else.
    h.click(inside);
    assert_eq!(h.app.session.selected_texts(), vec![tid]);
    let mut sel = h.selected();
    sel.sort();
    let mut want = lines.clone();
    want.sort();
    assert_eq!(sel, want);
    // Ctrl-click takes it out again.
    h.click_with(inside, Modifiers::COMMAND);
    assert!(h.app.session.selected_texts().is_empty());
    assert!(h.selected().is_empty());
    // Shift-click adds it; a click on the empty canvas clears.
    h.click_with(inside, Modifiers::SHIFT);
    assert_eq!(h.app.session.selected_texts(), vec![tid]);
    h.click(v(-80.0, -80.0));
    assert!(h.app.session.selected_texts().is_empty());
    assert!(h.selected().is_empty());
    // A click on the frame line still selects the line, not the text.
    let line = lines[0];
    let (a, b) = {
        let sk = h.sk();
        let (s, e) = sk.endpoints(line).unwrap();
        (sk.point(s).unwrap(), sk.point(e).unwrap())
    };
    h.click((a + b) * 0.5);
    assert_eq!(h.selected(), vec![line]);
    assert!(h.app.session.selected_texts().is_empty());
}

#[test]
fn a_glyph_is_only_picked_with_the_select_tool() {
    let mut h = Harness::new();
    let (tid, _) = centered_i(&mut h);
    let inside = glyph_point(&h, tid, |_| false);
    h.tool(SketchTool::Line(crate::sketch_mode::LineMode::TwoPoint));
    h.move_to(inside);
    assert_eq!(h.app.sketch.hover_text, None);
}

#[test]
fn txt_07_double_click_on_a_glyph_edits_the_text_and_right_click_offers_the_text_menu() {
    let mut h = Harness::new();
    let (tid, _) = centered_i(&mut h);
    let inside = glyph_point(&h, tid, |_| false);
    double_click(&mut h, inside);
    assert_eq!(h.app.sketch.tool, SketchTool::Text);
    let d = h.app.sketch.text.clone().expect("the Edit Text dialog");
    assert_eq!(d.editing, Some(tid));
    assert_eq!(d.content, "I");
    assert!(h.shows("Edit Text"));
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    // Right-click on a glyph picks the text and opens the menu.
    h.app.run("select.clear", json!({})).unwrap();
    h.right_click(inside);
    assert_eq!(h.app.session.selected_texts(), vec![tid]);
    assert!(h.shows("Edit Text"), "{:?}", h.texts);
    assert!(h.shows("Explode Text"));
    h.click_text("Edit Text");
    assert_eq!(h.app.sketch.text.as_ref().unwrap().editing, Some(tid));
    h.key(Key::Escape);
    // Explode Text from the same menu.
    h.right_click(inside);
    h.click_text("Explode Text");
    assert!(h.sk().texts.is_empty());
}

#[test]
fn txt_08_delete_takes_the_text_and_its_frame_in_one_undo_step() {
    let mut h = Harness::new();
    let (tid, _) = centered_i(&mut h);
    let inside = glyph_point(&h, tid, |_| false);
    h.click(inside);
    let depth = h.undo_depth();
    h.key(Key::Delete);
    assert!(h.sk().texts.is_empty());
    assert!(h.no_user_entities(), "the frame went too");
    assert_eq!(h.undo_depth(), depth + 1, "one undo step");
    assert!(
        !h.app
            .session
            .document
            .def()
            .parameters
            .items
            .contains_key("TextHeight1")
    );
    h.ctrl(Key::Z);
    assert_eq!(h.sk().texts.len(), 1);
    assert!(
        h.app
            .session
            .document
            .def()
            .parameters
            .items
            .contains_key("TextHeight1")
    );
}

#[test]
fn a_text_on_a_path_is_picked_by_its_glyphs_and_deleting_it_keeps_the_path() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.arc",
            json!({"mode": "center_point", "center": [0, 0], "start": [60, 0], "end": [-60, 0]}),
        )
        .unwrap();
    let arc = EntityId(r["entities"][0].as_u64().unwrap() as u32);
    let r = h
        .app
        .run(
            "sketch.text",
            json!({"content": "ARCH", "path": arc.0, "height": 12, "align": "center"}),
        )
        .unwrap();
    h.frame(vec![]);
    let tid = TextId(r["text"].as_u64().unwrap() as u32);
    // A point inside a glyph that is not near the arc itself.
    let inside = glyph_point(&h, tid, |p| (p.length() - 60.0).abs() < 4.0);
    h.click(inside);
    assert_eq!(h.app.session.selected_texts(), vec![tid]);
    h.key(Key::Delete);
    assert!(h.sk().texts.is_empty());
    assert!(h.sk().entities.contains_key(&arc), "the path stays");
}

#[test]
fn txt_09_copy_and_paste_of_a_picked_text_make_a_text_with_a_frame_of_its_own() {
    let mut h = Harness::new();
    let (tid, _) = centered_i(&mut h);
    let inside = glyph_point(&h, tid, |_| false);
    h.click(inside);
    h.ctrl(Key::C);
    assert_eq!(h.app.session.clipboard.as_ref().unwrap().counts().texts, 1);
    h.ctrl(Key::V);
    assert_eq!(h.sk().texts.len(), 2);
    let new = *h.sk().texts.keys().last().unwrap();
    assert_ne!(new, tid);
    assert_eq!(h.sk().texts[&new].content, "I");
    assert_ne!(frame_lines(h.sk(), new), frame_lines(h.sk(), tid));
    // Its height has a parameter of its own.
    let params = &h.app.session.document.def().parameters.items;
    assert!(params.contains_key("TextHeight1") && params.contains_key("TextHeight2"));
    // The pasted frame is selected (Move/Copy is running on it).
    let mut sel = h.selected();
    sel.sort();
    let mut want = frame_lines(h.sk(), new);
    want.sort();
    assert_eq!(sel, want);
}

#[test]
fn bold_and_the_font_list_in_the_text_dialog() {
    struct Alias;
    impl cad_sketch::text::FontProvider for Alias {
        fn families(&self) -> Vec<String> {
            vec!["Gui Test Alias".into()]
        }
        fn load(&self, family: &str) -> Option<(std::sync::Arc<[u8]>, u32)> {
            family
                .eq_ignore_ascii_case("gui test alias")
                .then(|| (std::sync::Arc::from(epaint_default_fonts::HACK_REGULAR), 0))
        }
    }
    cad_sketch::text::add_font_provider(std::sync::Arc::new(Alias));
    let mut h = Harness::new();
    let (tid, _) = centered_i(&mut h);
    let inside = glyph_point(&h, tid, |_| false);
    double_click(&mut h, inside);
    h.frame(vec![]);
    assert!(h.shows("Typeface"));
    // Bold is a toggle now.
    assert!(!h.app.sketch.text.as_ref().unwrap().bold);
    h.click_text("B");
    assert!(h.app.sketch.text.as_ref().unwrap().bold);
    // The Font list shows the bundled fonts and the installed ones.
    h.click_text("Ubuntu Light");
    h.frame(vec![]);
    assert!(h.shows("Hack"), "{:?}", h.texts);
    assert!(h.shows("Gui Test Alias"), "{:?}", h.texts);
    h.click_text("Gui Test Alias");
    assert_eq!(
        h.app.sketch.text.as_ref().unwrap().font,
        TextFont::System("Gui Test Alias".into())
    );
    h.click_text("OK");
    let t = &h.sk().texts[&tid];
    assert!(t.bold);
    assert_eq!(t.font, TextFont::System("Gui Test Alias".into()));
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn a_missing_font_shows_as_not_installed_in_the_dialog() {
    let mut h = Harness::new();
    let (tid, _) = centered_i(&mut h);
    h.app
        .run(
            "sketch.text_edit",
            json!({"text": tid.0, "font": "Missing Font 77"}),
        )
        .unwrap();
    let inside = glyph_point(&h, tid, |_| false);
    double_click(&mut h, inside);
    h.frame(vec![]);
    assert!(h.shows("Missing Font 77 (not installed)"), "{:?}", h.texts);
}
