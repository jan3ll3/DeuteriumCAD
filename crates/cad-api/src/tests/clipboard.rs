//! Cut, copy and paste of sketch geometry through the commands: the
//! clipboard of the session, constraints and dimensions carried along (never
//! a fix), pasting into another sketch, undo steps, errors and the
//! serialised clip.

use super::*;
use crate::{Clip, Context};

fn lines(s: &mut Session) -> Vec<Value> {
    modify_of_kind(s, "line")
}

fn line_ids(s: &mut Session) -> Vec<u64> {
    lines(s).iter().map(|l| l["id"].as_u64().unwrap()).collect()
}

fn select(s: &mut Session, entities: &[u64]) {
    run(s, "select.set", json!({"entities": entities}));
}

fn selection(s: &mut Session) -> Vec<u64> {
    ids(&run(s, "select.get", json!({}))["sketch_entities"])
}

fn err(s: &mut Session, name: &str, args: Value) -> String {
    match execute(s, name, &args) {
        Ok(v) => panic!("{name} {args} should fail, it returned {v}"),
        Err(e) => e.to_string(),
    }
}

/// A 30 x 20 rectangle at (10, 5) with its first corner fixed and both sizes
/// dimensioned; returns its line ids.
fn pinned_rectangle(s: &mut Session) -> Vec<u64> {
    let r = run(
        s,
        "sketch.rectangle",
        json!({"corner1": [10, 5], "corner2": [40, 25]}),
    );
    modify_pin_rectangle(s, r["entities"].as_array().unwrap());
    ids(&r["entities"])
}

/// The bounding box of the lines listed by `sketch.info`: `(min, max)`.
fn line_bounds(s: &mut Session, only: &[u64]) -> ([f64; 2], [f64; 2]) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for l in lines(s) {
        if !only.is_empty() && !only.contains(&l["id"].as_u64().unwrap()) {
            continue;
        }
        for end in ["from", "to"] {
            for i in 0..2 {
                let x = l[end][i].as_f64().unwrap();
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x);
            }
        }
    }
    (lo, hi)
}

fn close2(a: [f64; 2], x: f64, y: f64) -> bool {
    (a[0] - x).abs() < 1e-6 && (a[1] - y).abs() < 1e-6
}

fn new_ids(v: &Value) -> Vec<u64> {
    ids(&v["entities"])
}

#[test]
fn the_edit_commands_are_registered() {
    for name in ["edit.copy", "edit.cut", "edit.paste", "edit.clipboard"] {
        let spec = find_command(name).unwrap_or_else(|| panic!("{name} is not registered"));
        assert!(!spec.ui_only, "{name}");
        assert_eq!(spec.category, "Edit");
        assert_eq!(spec.schema()["type"], "object");
        assert!(!spec.description.is_empty());
    }
    // Copy and cut are offered when sketch entities are selected, paste in
    // a sketch, the clipboard summary everywhere.
    let sel = [Context::Sketch, Context::SketchEntitySelected];
    for (name, ctx, wanted) in [
        ("edit.copy", &sel[..], true),
        ("edit.cut", &sel[..], true),
        ("edit.copy", &[Context::Always, Context::Model][..], false),
        ("edit.paste", &[Context::Always, Context::Sketch][..], true),
        ("edit.paste", &[Context::Always, Context::Model][..], false),
        (
            "edit.clipboard",
            &[Context::Always, Context::Model][..],
            true,
        ),
        (
            "edit.clipboard",
            &[Context::Always, Context::Sketch][..],
            true,
        ),
    ] {
        let spec = find_command(name).unwrap();
        assert_eq!(spec.applies(ctx), wanted, "{name} in {ctx:?}");
    }
    let found = |q: &str, ctx: &[Context]| -> Vec<&'static str> {
        matching_commands(q, ctx)
            .iter()
            .map(|m| m.spec.name)
            .collect()
    };
    assert!(found("paste", &[Context::Sketch]).contains(&"edit.paste"));
    assert!(found("cut", &sel).contains(&"edit.cut"));
    assert!(found("copy", &sel).contains(&"edit.copy"));
    assert_eq!(find_command("edit_paste").unwrap().name, "edit.paste");
    let schema = find_command("edit.paste").unwrap().schema();
    for key in ["sketch", "offset", "at", "clip"] {
        assert!(schema["properties"][key].is_object(), "{key}");
    }
    assert!(schema["required"].as_array().unwrap().is_empty());
}

#[test]
fn copy_paste_within_a_sketch_carries_constraints_and_selects_the_copies() {
    let mut s = Session::new();
    let sketch = new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    assert_eq!(modify_constraints(&mut s, "Fix"), 1);
    assert_eq!(info(&mut s)["constraints"].as_array().unwrap().len(), 7);
    select(&mut s, &rect);

    // Copy: the selection is the default, the document does not change.
    let depth = s.document.undo_depth();
    let before = info(&mut s);
    let r = run(&mut s, "edit.copy", json!({}));
    assert_eq!(s.document.undo_depth(), depth, "a copy is no edit");
    assert_eq!(info(&mut s)["entities"], before["entities"]);
    assert_eq!(r["copied"], 4);
    assert_eq!(ids(&r["entities"]), rect);
    let c = &r["clipboard"];
    assert_eq!(
        (
            &c["lines"],
            &c["constraints"],
            &c["dimensions"],
            &c["empty"]
        ),
        (&json!(4), &json!(6), &json!(2), &json!(false)),
        "{c}"
    );
    assert_eq!(c["cut"], false);
    assert_eq!(c["source"]["sketch"], sketch);
    assert!(close2(
        [
            c["bounds"]["size"][0].as_f64().unwrap(),
            c["bounds"]["size"][1].as_f64().unwrap()
        ],
        30.0,
        20.0
    ));
    assert!(
        r["notes"].to_string().contains("fix"),
        "the fix constraint that stayed behind is reported: {r}"
    );
    let summary = run(&mut s, "edit.clipboard", json!({}));
    assert_eq!(summary["lines"], 4);
    assert_eq!(summary["text"], "4 lines; 6 constraints (2 dimensions)");
    assert!(s.clipboard.is_some());

    // Paste moved by (50, 0): one undo step, new entities, the copies are
    // the selection.
    let depth = s.document.undo_depth();
    let r = run(&mut s, "edit.paste", json!({"offset": [50, 0]}));
    assert_eq!(
        s.document.undo_depth(),
        depth + 1,
        "a paste is one undo step"
    );
    let pasted = new_ids(&r);
    assert_eq!(pasted.len(), 4);
    assert_eq!(r["pasted"], 4);
    assert!(pasted.iter().all(|p| !rect.contains(p)));
    assert_eq!(r["selected"], true);
    assert_eq!(selection(&mut s), pasted);
    assert_eq!(line_ids(&mut s).len(), 8);
    let (lo, hi) = line_bounds(&mut s, &pasted);
    assert!(
        close2(lo, 60.0, 5.0) && close2(hi, 90.0, 25.0),
        "{lo:?} {hi:?}"
    );
    let (lo, hi) = line_bounds(&mut s, &rect);
    assert!(
        close2(lo, 10.0, 5.0) && close2(hi, 40.0, 25.0),
        "the source stays"
    );
    assert_eq!(r["offset"], json!([50.0, 0.0]));
    // The mapping relates the copied lines to the pasted ones, points
    // included; the constraints are reported.
    let mapping = r["mapping"].as_array().unwrap();
    assert_eq!(mapping.len(), 8, "four lines and four corners");
    for (i, line) in rect.iter().enumerate() {
        assert!(
            mapping.contains(&json!([line, pasted[i]])),
            "{line} -> {}: {mapping:?}",
            pasted[i]
        );
    }
    assert_eq!(ids(&r["constraints"]).len(), 6);
    assert_eq!(r["constraint_mapping"].as_array().unwrap().len(), 6);
    // Horizontal / vertical / lengths came along, the fix did not.
    assert_eq!(modify_constraints(&mut s, "Fix"), 1);
    assert_eq!(modify_constraints(&mut s, "Length"), 4);
    assert_eq!(modify_constraints(&mut s, "Horizontal"), 4);
    assert_eq!(modify_constraints(&mut s, "Vertical"), 4);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    assert_eq!(dof(&mut s), 2, "the pasted rectangle is free to move");
    assert_eq!(info(&mut s)["profiles"].as_array().unwrap().len(), 2);

    // One undo removes the whole paste.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(line_ids(&mut s), rect);
    assert_eq!(info(&mut s)["constraints"].as_array().unwrap().len(), 7);
    assert!(s.clipboard.is_some(), "undo leaves the clipboard alone");
    run(&mut s, "document.redo", json!({}));
    assert_eq!(line_ids(&mut s).len(), 8);
}

#[test]
fn a_paste_with_no_placement_lands_on_the_original_and_says_so() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    run(&mut s, "edit.copy", json!({"entities": rect}));
    let r = run(&mut s, "edit.paste", json!({}));
    assert!(
        r["notes"].to_string().contains("exactly on top"),
        "{}",
        r["notes"]
    );
    assert_eq!(r["offset"], json!([0.0, 0.0]));
    assert_eq!(line_ids(&mut s).len(), 8);
    let (lo, hi) = line_bounds(&mut s, &new_ids(&r));
    assert!(close2(lo, 10.0, 5.0) && close2(hi, 40.0, 25.0));
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
}

#[test]
fn at_puts_the_middle_of_the_copied_geometry_at_a_position() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    run(&mut s, "edit.copy", json!({"entities": rect}));
    let r = run(&mut s, "edit.paste", json!({"at": [100, -40]}));
    // The rectangle is 30 x 20: its middle goes to (100, -40).
    let (lo, hi) = line_bounds(&mut s, &new_ids(&r));
    assert!(
        close2(lo, 85.0, -50.0) && close2(hi, 115.0, -30.0),
        "{lo:?} {hi:?}"
    );
    assert_eq!(
        r["offset"],
        json!([75.0, -55.0]),
        "from (25, 15) to (100, -40)"
    );
    assert!(!r["notes"].to_string().contains("exactly on top"));
    // Both at once is a mistake; so is something that is not a position.
    let msg = err(
        &mut s,
        "edit.paste",
        json!({"at": [0, 0], "offset": [1, 1]}),
    );
    assert!(msg.contains("not both"), "{msg}");
    assert_eq!(line_ids(&mut s).len(), 8, "the refusals changed nothing");
    for bad in [
        json!({"at": "x"}),
        json!({"offset": [1]}),
        json!({"offset": ["NaN", 0]}),
        json!({"at": [1e300, 0]}),
        json!({"offset": [1e12, 0]}),
    ] {
        let depth = s.document.undo_depth();
        let _ = execute(&mut s, "edit.paste", &bad);
        assert_eq!(s.document.undo_depth(), depth, "{bad}");
        assert_eq!(line_ids(&mut s).len(), 8, "{bad}");
        assert_eq!(info(&mut s)["solve"]["status"], "Ok", "{bad}");
    }
}

#[test]
fn pasting_into_another_sketch_keeps_the_clipboard_and_the_source_alone() {
    let mut s = Session::new();
    let a = new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [70, 15], "radius": 6}),
    );
    let circle = ids(&c["entities"])[0];
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [circle], "value": 6}),
    );
    let all: Vec<u64> = rect.iter().copied().chain([circle]).collect();
    select(&mut s, &all);
    let r = run(&mut s, "edit.copy", json!({}));
    assert_eq!(r["copied"], 5);

    let b = new_sketch(&mut s);
    assert_ne!(a, b);
    assert!(
        selection(&mut s).is_empty(),
        "a new sketch starts with no selection"
    );
    let depth = s.document.undo_depth();
    let r = run(&mut s, "edit.paste", json!({}));
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(r["sketch"], b);
    assert!(
        !r["notes"].to_string().contains("exactly on top"),
        "another sketch is no source: {}",
        r["notes"]
    );
    assert_eq!(lines(&mut s).len(), 4);
    assert_eq!(modify_of_kind(&mut s, "circle").len(), 1);
    assert_eq!(modify_constraints(&mut s, "Fix"), 0);
    assert_eq!(modify_constraints(&mut s, "Radius"), 1);
    assert_eq!(modify_constraints(&mut s, "Length"), 2);
    assert_eq!(
        selection(&mut s).len(),
        5,
        "the pasted entities are selected"
    );
    // In place: the same coordinates in the other sketch.
    let (lo, hi) = line_bounds(&mut s, &[]);
    assert!(
        close2(lo, 10.0, 5.0) && close2(hi, 40.0, 25.0),
        "{lo:?} {hi:?}"
    );
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    // The source sketch was not touched.
    let a_info = run(&mut s, "sketch.info", json!({"sketch": a}));
    // The origin, the rectangle with its corners, the circle with its centre.
    let a_entities = a_info["entities"].as_array().unwrap().len();
    assert_eq!(a_entities, 1 + 8 + 2);
    assert_eq!(a_info["constraints"].as_array().unwrap().len(), 7 + 1);
    // The clipboard keeps its contents for the next paste, which is placed
    // elsewhere on request.
    let r = run(&mut s, "edit.paste", json!({"at": [0, 0]}));
    assert_eq!(new_ids(&r).len(), 5);
    assert_eq!(lines(&mut s).len(), 8);

    // An explicit sketch may be pasted into without activating it.
    let r = run(
        &mut s,
        "edit.paste",
        json!({"sketch": a, "offset": [0, 100]}),
    );
    assert_eq!(r["sketch"], a);
    assert_eq!(
        r["selected"], false,
        "only the active sketch has a selection"
    );
    assert_eq!(
        run(&mut s, "sketch.info", json!({"sketch": a}))["entities"]
            .as_array()
            .unwrap()
            .len(),
        a_entities + 10,
        "the rectangle and the circle with their points"
    );
    assert_eq!(lines(&mut s).len(), 8, "the active sketch got nothing");
}

#[test]
fn cut_removes_and_copies_in_one_undo_step() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    let other = run(
        &mut s,
        "sketch.line",
        json!({"start": [100, 0], "end": [120, 10]}),
    );
    let keep = ids(&other["entities"])[0];
    select(&mut s, &rect);
    let depth = s.document.undo_depth();
    let r = run(&mut s, "edit.cut", json!({}));
    assert_eq!(s.document.undo_depth(), depth + 1, "a cut is one undo step");
    assert_eq!(r["cut"], 4);
    assert_eq!(ids(&r["entities"]), rect);
    assert_eq!(r["clipboard"]["cut"], true);
    assert_eq!(line_ids(&mut s), vec![keep], "only the other line is left");
    assert_eq!(info(&mut s)["constraints"].as_array().unwrap().len(), 0);
    assert!(selection(&mut s).is_empty());
    assert_eq!(s.clipboard.as_ref().unwrap().counts().lines, 4);

    // Paste brings it back where it was (it was cut, so nothing lies there).
    let r = run(&mut s, "edit.paste", json!({}));
    assert!(!r["notes"].to_string().contains("exactly on top"));
    let pasted = new_ids(&r);
    let (lo, hi) = line_bounds(&mut s, &pasted);
    assert!(close2(lo, 10.0, 5.0) && close2(hi, 40.0, 25.0));
    assert_eq!(modify_constraints(&mut s, "Length"), 2);
    assert_eq!(
        modify_constraints(&mut s, "Fix"),
        0,
        "a cut rectangle comes back unpinned"
    );
    assert_eq!(selection(&mut s), pasted);

    // Undo the paste, then the cut: the original rectangle is back with its
    // fix constraint.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(line_ids(&mut s), vec![keep]);
    run(&mut s, "document.undo", json!({}));
    let mut got = line_ids(&mut s);
    got.sort();
    let mut want = rect.clone();
    want.push(keep);
    want.sort();
    assert_eq!(got, want);
    assert_eq!(modify_constraints(&mut s, "Fix"), 1);
    assert_eq!(info(&mut s)["constraints"].as_array().unwrap().len(), 7);
    assert_eq!(dof(&mut s), 4, "the line is free, the rectangle pinned");
}

#[test]
fn expressions_and_label_places_follow_the_pasted_dimensions() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "30 mm"}),
    );
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [30, 10]}),
    );
    let rect = ids(&r["entities"]);
    let width = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [rect[0]], "value": "w"}),
    );
    let width = width["constraint"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": width, "label": [2.0, -3.0]}),
    );
    run(&mut s, "edit.copy", json!({"entities": rect}));
    run(&mut s, "edit.paste", json!({"offset": [0, 40]}));
    let i = info(&mut s);
    let exprs: Vec<&Value> = i["dimension_expressions"]
        .as_array()
        .unwrap()
        .iter()
        .collect();
    assert_eq!(exprs.len(), 2, "{exprs:?}");
    assert!(exprs.iter().all(|e| e["expression"] == "w"));
    let labelled: Vec<&Value> = i["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["label"] == json!([2.0, -3.0]))
        .collect();
    assert_eq!(labelled.len(), 2, "the copy keeps the place of its text");
    // Both widths follow the parameter.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "45 mm"}),
    );
    let areas = modify_profile_areas(&mut s);
    assert_eq!(areas.len(), 2);
    assert!(areas.iter().all(|a| (a - 450.0).abs() < 1e-5), "{areas:?}");
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
}

#[test]
fn an_expression_naming_a_dimension_that_was_cut_is_left_out() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let a = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"])[0];
    let b = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 20], "end": [20, 20]}),
    )["entities"])[0];
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [a], "value": 10}),
    );
    let name_of = |s: &mut Session, line: u64| -> String {
        info(s)["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["kind"] == "Length" && c["entities"] == json!([line]))
            .map(|c| c["name"].as_str().unwrap().to_string())
            .unwrap()
    };
    let da = name_of(&mut s, a);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [b], "value": format!("{da} * 2")}),
    );
    assert_eq!(
        info(&mut s)["dimension_expressions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Copied together with its source dimension and pasted while that is
    // still there: the copy keeps following it.
    run(&mut s, "edit.copy", json!({"entities": [a, b]}));
    let r = run(&mut s, "edit.paste", json!({"offset": [0, 50]}));
    assert!(
        !r["notes"].to_string().contains("keeps its value"),
        "{}",
        r["notes"]
    );
    assert_eq!(
        info(&mut s)["dimension_expressions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    run(&mut s, "document.undo", json!({}));

    // Cut together with its source: the dimension it named is gone when the
    // geometry comes back, so the expression is dropped (a note says so) and
    // the dimension keeps its value instead of breaking the sketch.
    run(&mut s, "edit.cut", json!({"entities": [a, b]}));
    let r = run(&mut s, "edit.paste", json!({}));
    assert!(
        r["notes"].to_string().contains("keeps its value"),
        "{}",
        r["notes"]
    );
    assert!(
        info(&mut s)["dimension_expressions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    let lens: Vec<f64> = modify_of_kind(&mut s, "line")
        .iter()
        .map(|l| {
            let (f, t) = (&l["from"], &l["to"]);
            (f[0].as_f64().unwrap() - t[0].as_f64().unwrap())
                .hypot(f[1].as_f64().unwrap() - t[1].as_f64().unwrap())
        })
        .collect();
    assert!(
        lens.iter().any(|l| (l - 10.0).abs() < 1e-6)
            && lens.iter().any(|l| (l - 20.0).abs() < 1e-6),
        "{lens:?}"
    );
    assert!(s.document.parameter_errors().is_empty());
}

#[test]
fn errors_say_what_is_missing_and_change_nothing() {
    let mut s = Session::new();
    // No sketch, nothing selected, nothing on the clipboard.
    let msg = err(&mut s, "edit.copy", json!({}));
    assert!(msg.contains("none selected"), "{msg}");
    let msg = err(&mut s, "edit.paste", json!({}));
    assert!(msg.contains("clipboard is empty"), "{msg}");
    let empty = run(&mut s, "edit.clipboard", json!({}));
    assert_eq!(empty["empty"], true);
    assert_eq!(empty["entities"], 0);
    assert!(empty["text"].as_str().unwrap().contains("empty"));
    assert!(s.clipboard.is_none());

    // Bodies cannot be copied yet.
    run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["10", "10", "10"]}),
    );
    let body = s.document.bodies().keys().next().copied().unwrap();
    s.selection.bodies = vec![body];
    let msg = err(&mut s, "edit.copy", json!({}));
    assert!(
        msg.contains("only sketch geometry can be copied yet"),
        "{msg}"
    );
    let msg = err(&mut s, "edit.cut", json!({}));
    assert!(
        msg.contains("only sketch geometry can be copied yet"),
        "{msg}"
    );
    assert_eq!(s.document.bodies().len(), 1, "the body stays");
    s.selection.clear();
    // Nor a feature of the timeline.
    let feature = s.document.features().last().map(|f| f.id).unwrap();
    s.selection.features = vec![feature];
    let msg = err(&mut s, "edit.copy", json!({}));
    assert!(
        msg.contains("only sketch geometry can be copied yet"),
        "{msg}"
    );
    s.selection.clear();

    // With entity ids but no sketch.
    let msg = err(&mut s, "edit.copy", json!({"entities": [1]}));
    assert!(msg.contains("no sketch"), "{msg}");

    let sketch = new_sketch(&mut s);
    let a = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"])[0];
    // Unknown entities, the origin, an empty clipboard still.
    let msg = err(&mut s, "edit.copy", json!({"entities": [9999]}));
    assert!(msg.contains("9999"), "{msg}");
    let msg = err(&mut s, "edit.copy", json!({"entities": [4294967295u64]}));
    assert!(msg.contains("origin"), "{msg}");
    let depth = s.document.undo_depth();
    let msg = err(&mut s, "edit.cut", json!({"entities": [4294967295u64]}));
    assert!(msg.contains("origin"), "{msg}");
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(line_ids(&mut s), vec![a]);
    assert!(s.clipboard.is_none(), "a failed copy leaves no clip");
    let msg = err(&mut s, "edit.paste", json!({}));
    assert!(msg.contains("clipboard is empty"), "{msg}");

    // A clipboard without an active sketch cannot be pasted.
    run(&mut s, "edit.copy", json!({"entities": [a]}));
    run(&mut s, "sketch.finish", json!({}));
    let msg = err(&mut s, "edit.paste", json!({}));
    assert!(msg.contains("needs an active sketch"), "{msg}");
    // ... unless the sketch is named.
    let r = run(
        &mut s,
        "edit.paste",
        json!({"sketch": sketch, "offset": [0, 5]}),
    );
    assert_eq!(r["sketch"], sketch);
    assert_eq!(r["selected"], false);
    let r = run(&mut s, "sketch.info", json!({"sketch": sketch}));
    assert_eq!(
        r["entities"].as_array().unwrap().len(),
        1 + 3 + 3,
        "the origin and two lines with their end points"
    );
    // A failed copy keeps the previous clip.
    let _ = execute(
        &mut s,
        "edit.copy",
        &json!({"entities": [9999], "sketch": sketch}),
    );
    assert_eq!(s.clipboard.as_ref().unwrap().counts().lines, 1);
    let msg = err(&mut s, "edit.copy", json!({"entities": "x"}));
    assert!(msg.contains("entities"), "{msg}");
}

#[test]
fn copying_everything_leaves_the_origin_behind() {
    let mut s = Session::new();
    new_sketch(&mut s);
    pinned_rectangle(&mut s);
    // Ctrl+A selects every entity of the sketch, the origin point included.
    let everything: Vec<u64> = info(&mut s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    assert!(everything.contains(&4294967295));
    select(&mut s, &everything);
    let r = run(&mut s, "edit.copy", json!({}));
    assert_eq!(r["copied"], 4, "{r}");
    let r = run(&mut s, "edit.cut", json!({}));
    assert_eq!(r["cut"], 4);
    assert!(line_ids(&mut s).is_empty());
    // The origin point is still there: it cannot be deleted.
    assert!(
        info(&mut s)["entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == 4294967295u64)
    );
    run(&mut s, "edit.paste", json!({}));
    assert_eq!(line_ids(&mut s).len(), 4);
}

#[test]
fn every_kind_of_entity_goes_through_the_clipboard() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let add = |s: &mut Session, name: &str, args: Value| {
        run(s, name, args);
    };
    add(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 5]}),
    );
    add(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 0], "radius": 4}),
    );
    add(
        &mut s,
        "sketch.arc",
        json!({"start": [50, 0], "end": [50, 10], "mid": [55, 5]}),
    );
    add(
        &mut s,
        "sketch.ellipse",
        json!({"center": [80, 0], "major": [90, 0], "minor": 3}),
    );
    add(
        &mut s,
        "sketch.spline",
        json!({"points": [[0, 20], [5, 30], [10, 20], [15, 30]]}),
    );
    add(&mut s, "sketch.point", json!({"at": [100, 100]}));
    add(
        &mut s,
        "sketch.polygon",
        json!({"center": [30, 40], "radius": 6, "sides": 5, "mode": "inscribed"}),
    );
    add(
        &mut s,
        "sketch.slot",
        json!({"start": [60, 40], "end": [80, 40], "width": 6}),
    );
    let before = info(&mut s);
    let entity_total = before["entities"].as_array().unwrap().len();
    let constraint_total = before["constraints"].as_array().unwrap().len();
    // Everything but the origin point, as Ctrl+A selects it.
    let made: Vec<u64> = before["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .filter(|id| *id != 4294967295)
        .collect();
    run(&mut s, "edit.copy", json!({"entities": made}));
    let summary = run(&mut s, "edit.clipboard", json!({}));
    assert!(summary["circles"].as_u64().unwrap() >= 1);
    assert_eq!(summary["ellipses"], 1);
    assert_eq!(summary["splines"], 1);
    assert!(summary["points"].as_u64().unwrap() >= 1);
    let r = run(&mut s, "edit.paste", json!({"offset": [0, -200]}));
    let after = info(&mut s);
    assert_eq!(
        after["entities"].as_array().unwrap().len(),
        2 * entity_total - 1,
        "everything but the origin point is doubled"
    );
    assert_eq!(
        after["constraints"].as_array().unwrap().len(),
        2 * constraint_total,
        "and so are the constraints (the slot, the polygon and the circle among them)"
    );
    assert_eq!(after["solve"]["status"], "Ok");
    assert_eq!(
        new_ids(&r).len() as u64,
        summary["entities"].as_u64().unwrap()
    );
    // The pasted copy of the ellipse has the same radii.
    let ellipses = modify_of_kind(&mut s, "ellipse");
    assert_eq!(ellipses.len(), 2);
    assert_eq!(ellipses[0]["minor_radius"], ellipses[1]["minor_radius"]);
    assert_eq!(ellipses[0]["major_radius"], ellipses[1]["major_radius"]);
}

#[test]
fn a_clip_serialises_and_can_be_pasted_from_its_json() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    let circle = ids(&run(
        &mut s,
        "sketch.circle",
        json!({"center": [60, 10], "radius": 5}),
    )["entities"])[0];
    let width = info(&mut s)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "Length")
        .map(|c| c["id"].as_u64().unwrap())
        .unwrap();
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": width, "label": [1.0, 2.0]}),
    );
    let all: Vec<u64> = rect.iter().copied().chain([circle]).collect();
    run(&mut s, "edit.copy", json!({"entities": all}));
    let full = run(&mut s, "edit.clipboard", json!({"json": true}));
    let json_clip = full["clip"].clone();
    assert_eq!(json_clip["format"], "deuteriumcad.sketch-clip");
    assert_eq!(json_clip["version"], 1);
    assert!(json_clip["geometry"]["sketch"]["entities"].is_object());
    assert!(
        !run(&mut s, "edit.clipboard", json!({}))
            .as_object()
            .unwrap()
            .contains_key("clip")
    );

    // Text round trip through serde.
    let clip = s.clipboard.clone().unwrap();
    let text = clip.to_json();
    let back = Clip::from_json(&text).unwrap();
    assert_eq!(back, clip);
    assert_eq!(Clip::from_json(&back.to_json()).unwrap(), clip);
    assert_eq!(serde_json::to_value(&clip).unwrap(), json_clip);

    // A session that never saw the geometry pastes it from the JSON.
    let mut other = Session::new();
    new_sketch(&mut other);
    let msg = err(&mut other, "edit.paste", json!({}));
    assert!(msg.contains("clipboard is empty"));
    let r = run(
        &mut other,
        "edit.paste",
        json!({"clip": json_clip, "offset": [5, 5]}),
    );
    assert_eq!(r["pasted"], 5);
    assert_eq!(lines(&mut other).len(), 4);
    assert_eq!(modify_of_kind(&mut other, "circle").len(), 1);
    assert_eq!(modify_constraints(&mut other, "Length"), 2);
    assert_eq!(info(&mut other)["solve"]["status"], "Ok");
    assert!(
        other.clipboard.is_some(),
        "the pasted clip becomes the clipboard"
    );
    // ... and the text of the label place came along with the dimension.
    assert!(
        info(&mut other)["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["label"] == json!([1.0, 2.0]))
    );

    // Things that are not clips are refused and change nothing.
    let depth = other.document.undo_depth();
    let had = other.clipboard.clone();
    for bad in [
        json!("text"),
        json!({}),
        json!({"format": "something else", "version": 1}),
        json!({"format": "deuteriumcad.sketch-clip", "version": 99, "geometry": {}}),
        json!({"format": "deuteriumcad.sketch-clip", "version": 1}),
        json!({"format": "deuteriumcad.sketch-clip", "version": 1, "geometry": {"sketch": {}}}),
    ] {
        let _ = execute(&mut other, "edit.paste", &json!({"clip": bad.clone()}));
        assert_eq!(other.document.undo_depth(), depth, "{bad}");
        assert_eq!(other.clipboard, had, "{bad}");
    }
    assert!(Clip::from_json("not json").is_err());
    assert!(Clip::from_json("{\"format\": \"deuteriumcad.sketch-clip\"}").is_err());
    let mut empty = clip.clone();
    empty.geometry.sketch = cad_sketch::Sketch::new();
    assert!(
        Clip::from_json(&empty.to_json()).is_err(),
        "no geometry, no clip"
    );
}

#[test]
fn a_damaged_clip_cannot_break_the_sketch() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    run(&mut s, "edit.copy", json!({"entities": rect}));
    let mut clip = s.clipboard.clone().unwrap();
    // A line whose end point is gone.
    let victim = clip
        .geometry
        .sketch
        .points()
        .last()
        .map(|(id, _)| id)
        .unwrap();
    clip.geometry.sketch.entities.shift_remove(&victim);
    s.clipboard = Some(clip);
    let before = info(&mut s);
    let depth = s.document.undo_depth();
    let _ = err(&mut s, "edit.paste", json!({}));
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(info(&mut s)["entities"], before["entities"]);
    // Non-finite coordinates in a foreign clip.
    run(&mut s, "edit.copy", json!({"entities": rect}));
    let mut clip = s.clipboard.clone().unwrap();
    let first = clip
        .geometry
        .sketch
        .points()
        .next()
        .map(|(id, _)| id)
        .unwrap();
    clip.geometry
        .sketch
        .set_point(first, cad_math::Vec2::new(f64::NAN, 0.0));
    s.clipboard = Some(clip);
    let _ = execute(&mut s, "edit.paste", &json!({}));
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
}

#[test]
fn opening_or_starting_a_document_keeps_the_clipboard_but_forgets_its_source() {
    let mut s = Session::new();
    let sketch = new_sketch(&mut s) as u32;
    let rect = pinned_rectangle(&mut s);
    run(&mut s, "edit.copy", json!({"entities": rect}));
    run(&mut s, "edit.paste", json!({"offset": [0, 40]}));
    assert_eq!(s.clipboard.as_ref().unwrap().source_sketch(), Some(sketch));
    run(&mut s, "document.new", json!({}));
    let clip = s.clipboard.as_ref().expect("the clipboard travels");
    assert_eq!(clip.source_sketch(), None);
    assert_eq!(
        run(&mut s, "edit.clipboard", json!({}))["source"],
        Value::Null
    );
    // It pastes into the new document, in a sketch with the same id.
    new_sketch(&mut s);
    let r = run(&mut s, "edit.paste", json!({}));
    assert!(!r["notes"].to_string().contains("exactly on top"));
    assert_eq!(lines(&mut s).len(), 4);
}

#[test]
fn the_free_offset_is_the_first_slot_where_nothing_is_stacked() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    run(&mut s, "edit.copy", json!({"entities": rect}));
    let clip = s.clipboard.clone().unwrap();
    let step = cad_math::Vec2::new(10.0, -10.0);
    let tol = 1e-6;
    let solved = |s: &Session| {
        s.document
            .solved_sketch(s.active_sketch.unwrap())
            .unwrap()
            .sketch
            .clone()
    };
    // On its source the clip is stacked; one step aside it is not.
    let sk = solved(&s);
    assert!(clip.lands_on(&sk, cad_math::Vec2::ZERO, tol));
    assert!(!clip.lands_on(&sk, step, tol));
    assert_eq!(clip.free_offset(&sk, step, tol), step);
    // Pasted there, the next free slot is the second.
    run(&mut s, "edit.paste", json!({"offset": [10, -10]}));
    let sk = solved(&s);
    assert_eq!(clip.free_offset(&sk, step, tol), step * 2.0);
    run(&mut s, "edit.paste", json!({"offset": [20, -20]}));
    assert_eq!(clip.free_offset(&solved(&s), step, tol), step * 3.0);
    // Undo gives the slot back: the count is the geometry, not a counter.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(clip.free_offset(&solved(&s), step, tol), step * 2.0);
    // Cut away the source: the first slot is free again.
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = pinned_rectangle(&mut s);
    run(&mut s, "edit.cut", json!({"entities": rect}));
    let clip = s.clipboard.clone().unwrap();
    assert_eq!(
        clip.free_offset(&solved(&s), step, tol),
        cad_math::Vec2::ZERO
    );
    // Another sketch is empty: in place.
    run(&mut s, "edit.paste", json!({}));
    new_sketch(&mut s);
    assert_eq!(
        clip.free_offset(&solved(&s), step, tol),
        cad_math::Vec2::ZERO
    );
    // A slot too far away is given up on; a clip with no points is never stacked.
    let mut empty = clip.clone();
    empty.geometry.sketch = cad_sketch::Sketch::new();
    assert!(!empty.lands_on(&solved(&s), cad_math::Vec2::ZERO, tol));
}

#[test]
fn the_edit_commands_survive_arbitrary_arguments() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn pick(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }
    let names = ["edit.copy", "edit.cut", "edit.paste", "edit.clipboard"];
    for seed in 1..=40u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut s = Session::new();
        let first = new_sketch(&mut s);
        run(
            &mut s,
            "sketch.polyline",
            json!({"points": [[0, 0], [20, 0], [20, 10], [0, 10]], "closed": true}),
        );
        run(
            &mut s,
            "sketch.circle",
            json!({"center": [10, 5], "radius": 3}),
        );
        run(
            &mut s,
            "sketch.arc",
            json!({"start": [30, 0], "end": [30, 10], "mid": [35, 5]}),
        );
        run(
            &mut s,
            "sketch.constrain",
            json!({"kind": "length", "entities": [4], "value": 20}),
        );
        let second = new_sketch(&mut s);
        run(
            &mut s,
            "sketch.line",
            json!({"start": [0, 0], "end": [5, 5]}),
        );
        run(&mut s, "sketch.activate", json!({"id": first}));
        let setup_depth = s.document.undo_depth();
        for _ in 0..60 {
            let name = names[rng.pick(names.len())];
            let id = |rng: &mut Rng| -> Value {
                match rng.pick(12) {
                    0 => json!(9999),
                    1 => json!(-3),
                    2 => json!("x"),
                    3 => Value::Null,
                    4 => json!(4294967295u64),
                    _ => json!(rng.pick(20)),
                }
            };
            let num = |rng: &mut Rng| -> Value {
                match rng.pick(8) {
                    0 => json!(0),
                    1 => json!("NaN"),
                    2 => json!(1e12),
                    3 => json!("nonsense"),
                    _ => json!(rng.unit() * 80.0 - 20.0),
                }
            };
            let pt = |rng: &mut Rng| match rng.pick(10) {
                0 => json!([1]),
                1 => json!("p"),
                _ => json!([num(rng), num(rng)]),
            };
            let args = match name {
                "edit.paste" => {
                    let mut a = json!({});
                    if rng.pick(2) == 0 {
                        a["offset"] = pt(&mut rng);
                    }
                    if rng.pick(3) == 0 {
                        a["at"] = pt(&mut rng);
                    }
                    if rng.pick(4) == 0 {
                        a["sketch"] = json!([first, second, 99][rng.pick(3)]);
                    }
                    if rng.pick(8) == 0 {
                        a["clip"] = json!({"format": "deuteriumcad.sketch-clip", "version": 1});
                    }
                    a
                }
                "edit.clipboard" => json!({"json": rng.pick(2) == 0}),
                _ => json!({"entities": [id(&mut rng), id(&mut rng), id(&mut rng)]}),
            };
            let depth = s.document.undo_depth();
            let had = s.clipboard.clone();
            match execute(&mut s, name, &args) {
                Ok(v) => assert!(v.is_object(), "{name} {args}: {v}"),
                Err(_) => {
                    assert_eq!(
                        s.document.undo_depth(),
                        depth,
                        "{name} {args}: a failed command must not change the document"
                    );
                    assert_eq!(s.clipboard, had, "{name} {args}: nor the clipboard");
                }
            }
            let info = run(&mut s, "sketch.info", json!({}));
            assert_eq!(info["solve"]["status"], "Ok", "{name} {args}");
            for e in info["entities"].as_array().unwrap() {
                for key in ["at", "from", "to"] {
                    if let Some(p) = e[key].as_array() {
                        assert!(p.iter().all(|x| x.as_f64().is_some_and(f64::is_finite)));
                    }
                }
            }
            if rng.pick(10) == 0 && s.document.undo_depth() > setup_depth {
                run(&mut s, "document.undo", json!({}));
            }
        }
    }
}
