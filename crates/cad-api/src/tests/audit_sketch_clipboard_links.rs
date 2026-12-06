//! Second part of the audit of the sketch modify tools and constraints
//! (`docs/audits/audit-sketch-modify-constrain.md`): the commands the first
//! part (`audit_sketch_modify_constrain`) left out, through the command API.
//!
//! * `edit.copy`, `edit.cut`, `edit.paste` and `edit.clipboard` (cut, copy
//!   and paste of sketch geometry, the constraints and dimensions with it),
//! * `sketch.break_link` (projected, included and intersected geometry made
//!   ordinary), and
//! * the two ways to break an offset link: `sketch.delete` of the `Offset`
//!   constraint, and `sketch.delete` with `free` (the offset stays, its
//!   dimension becomes driven) with `sketch.set_dimension` `driven: false`
//!   to put the dimension back.
//!
//! The same rules as the first part: invalid arguments fail with a message,
//! change nothing and leave neither an undo step nor a lost redo; a valid
//! run is exactly one undo step that undo and redo restore exactly, leaves
//! every body valid and the sketches solved, and survives a save and reopen.
//!
//! `cargo test -p cad-api audit_sketch_clipboard -- --nocapture` prints the
//! time of each command on the realistic model.

use super::run;
use crate::{Clip, Session, execute};
use cad_doc::DocumentDef;
use cad_sketch::{EntityId, Sketch};
use serde_json::{Value, json};
use std::time::Instant;

/// What the realistic model made.
struct Model {
    /// The working sketch, active when the model is returned.
    work: u64,
    /// A second, finished sketch on the XZ plane.
    other: u64,
    /// The plate.
    body: String,
    /// The feature that extruded the plate.
    extrude: u64,
}

/// The realistic model: a 60 x 40 plate extruded 10 from a fully dimensioned
/// sketch (its width the user parameter `W`), a finished sketch `Other` on
/// the XZ plane with a dimensioned circle, and an active working sketch with
/// a dimensioned slot, a bolt circle of holes, a construction centreline and
/// a free spline.
fn model() -> (Session, Model) {
    let mut s = Session::new();
    for (name, expression) in [("W", "60 mm"), ("T", "4 mm"), ("K", "2")] {
        run(
            &mut s,
            "parameter.set",
            json!({"name": name, "expression": expression}),
        );
    }
    let base = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [60, 40]}),
    );
    let lines = created(&r);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[0]], "value": "W"}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[1]], "value": 40}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let plate = run(
        &mut s,
        "model.extrude",
        json!({"sketch": base, "distance": 10}),
    );
    let body = plate["feature"]["created"][0].as_str().unwrap().to_string();
    let extrude = plate["feature"]["id"].as_u64().unwrap();
    let other = run(
        &mut s,
        "sketch.create",
        json!({"plane": "XZ", "name": "Other"}),
    )["sketch"]
        .as_u64()
        .unwrap();
    let c = circle(&mut s, [20.0, 10.0], 4.0);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "diameter", "entities": [c], "value": 8}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let work = run(
        &mut s,
        "sketch.create",
        json!({"plane": "XY", "name": "Work"}),
    )["sketch"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.slot",
        json!({"start": [-80, -40], "end": [-60, -40], "width": 8}),
    );
    for k in 0..6 {
        let a = k as f64 * std::f64::consts::TAU / 6.0;
        let c = circle(&mut s, [-70.0 + 15.0 * a.cos(), 30.0 + 15.0 * a.sin()], 2.5);
        run(
            &mut s,
            "sketch.constrain",
            json!({"kind": "diameter", "entities": [c], "value": 5}),
        );
    }
    let cl = line(&mut s, [-100.0, 0.0], [-100.0, 60.0]);
    run(
        &mut s,
        "sketch.construction",
        json!({"entities": [cl], "construction": true}),
    );
    run(
        &mut s,
        "sketch.spline",
        json!({"points": [[-120, -60], [-110, -50], [-100, -62], [-90, -48]]}),
    );
    (
        s,
        Model {
            work,
            other,
            body,
            extrude,
        },
    )
}

fn info(s: &mut Session, sketch: u64) -> Value {
    run(s, "sketch.info", json!({ "sketch": sketch }))
}

fn created(r: &Value) -> Vec<u64> {
    ids(&r["entities"])
}

fn ids(v: &Value) -> Vec<u64> {
    v.as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default()
}

fn sorted(mut v: Vec<u64>) -> Vec<u64> {
    v.sort_unstable();
    v
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) -> u64 {
    created(&run(s, "sketch.line", json!({"start": a, "end": b})))[0]
}

fn circle(s: &mut Session, c: [f64; 2], r: f64) -> u64 {
    created(&run(s, "sketch.circle", json!({"center": c, "radius": r})))[0]
}

/// The entity `id` as `sketch.info` lists it.
fn ent(i: &Value, id: u64) -> Option<&Value> {
    i["entities"].as_array()?.iter().find(|e| e["id"] == id)
}

fn constraints(i: &Value) -> &[Value] {
    i["constraints"].as_array().map_or(&[], Vec::as_slice)
}

/// How many of the sketch's constraints are dimensions.
fn dimensions(i: &Value) -> usize {
    constraints(i)
        .iter()
        .filter(|c| c["name"].is_string())
        .count()
}

fn xy(v: &Value) -> [f64; 2] {
    [
        v[0].as_f64().unwrap_or(f64::NAN),
        v[1].as_f64().unwrap_or(f64::NAN),
    ]
}

/// The length of a line of `sketch.info`.
fn length(e: &Value) -> f64 {
    let (a, b) = (xy(&e["from"]), xy(&e["to"]));
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The bounding box of the end points of the lines among `of`.
fn bounds(i: &Value, of: &[u64]) -> ([f64; 2], [f64; 2]) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for e in of.iter().filter_map(|id| ent(i, *id)) {
        for end in ["from", "to"] {
            let p = xy(&e[end]);
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    (lo, hi)
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
}

/// Equal, numbers within 1e-6 (a regenerated sketch may differ in the last
/// bits).
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() < 1e-6
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| close(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w)))
        }
        _ => a == b,
    }
}

fn selection(s: &Session) -> Vec<u64> {
    sorted(
        s.selection
            .sketch_entities
            .iter()
            .map(|e| e.0 as u64)
            .collect(),
    )
}

/// A dimensioned closed polyline in the working sketch.
struct Poly {
    lines: Vec<u64>,
    /// The constraints it brought, dimensions included.
    constraints: usize,
}

/// A 30 x 20 closed polyline at (100, 100) with horizontal and vertical
/// constraints and two dimensions, one defined by the expression `W/2`.
fn dimensioned_polyline(s: &mut Session, work: u64) -> Poly {
    let before = constraints(&info(s, work)).len();
    let lines = created(&run(
        s,
        "sketch.polyline",
        json!({"points": [[100, 100], [130, 100], [130, 120], [100, 120]], "closed": true}),
    ));
    assert_eq!(lines.len(), 4, "a closed polyline of four points");
    for (kind, l) in [
        ("horizontal", lines[0]),
        ("vertical", lines[1]),
        ("horizontal", lines[2]),
        ("vertical", lines[3]),
    ] {
        run(
            s,
            "sketch.constrain",
            json!({"kind": kind, "entities": [l]}),
        );
    }
    run(
        s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[0]], "value": "W/2"}),
    );
    run(
        s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[1]], "value": 20}),
    );
    let after = constraints(&info(s, work)).len();
    Poly {
        lines,
        constraints: after - before,
    }
}

/// The names (`body/edge`) of the four edges of the plate that lie in the
/// plane z = 0: the front (lowest y) and back (highest y) ones along x, the
/// left (lowest x) and right (highest x) ones along y.
fn bottom_edges(s: &mut Session, body: &str) -> [String; 4] {
    let r = run(s, "body.edges", json!({ "body": body }));
    let mut flat: Vec<(String, [f64; 3], [f64; 3], [f64; 3])> = Vec::new();
    for e in r["edges"].as_array().unwrap() {
        let v3 = |k: &str| -> [f64; 3] {
            let a = &e[k];
            [
                a[0].as_f64().unwrap(),
                a[1].as_f64().unwrap(),
                a[2].as_f64().unwrap(),
            ]
        };
        let (start, end, mid) = (v3("start"), v3("end"), v3("mid"));
        if start[2].abs() < 1e-6 && end[2].abs() < 1e-6 {
            flat.push((
                format!("{body}/{}", e["name"].as_str().unwrap()),
                start,
                end,
                mid,
            ));
        }
    }
    assert_eq!(flat.len(), 4, "the four edges of the bottom face: {r}");
    let pick = |horizontal: bool, key: usize, highest: bool| -> String {
        let mut c: Vec<_> = flat
            .iter()
            .filter(|(_, a, b, _)| {
                if horizontal {
                    (a[1] - b[1]).abs() < 1e-6
                } else {
                    (a[0] - b[0]).abs() < 1e-6
                }
            })
            .collect();
        c.sort_by(|p, q| p.3[key].total_cmp(&q.3[key]));
        let e = if highest { c.last() } else { c.first() };
        e.expect("an edge").0.clone()
    };
    [
        pick(true, 1, false),
        pick(true, 1, true),
        pick(false, 0, false),
        pick(false, 0, true),
    ]
}

/// Everything a refused command must leave as it was.
struct Mark {
    def: DocumentDef,
    depth: usize,
    can_redo: bool,
    clip: Option<Clip>,
    selection: Vec<EntityId>,
}

fn mark(s: &Session) -> Mark {
    Mark {
        def: s.document.def().clone(),
        depth: s.document.undo_depth(),
        can_redo: s.document.can_redo(),
        clip: s.clipboard.clone(),
        selection: s.selection.sketch_entities.clone(),
    }
}

/// What differs from `m`.
fn drift(s: &Session, m: &Mark) -> Vec<&'static str> {
    let mut out = Vec::new();
    if *s.document.def() != m.def {
        out.push("the document");
    }
    if s.document.undo_depth() != m.depth {
        out.push("the undo steps");
    }
    if s.document.can_redo() != m.can_redo {
        out.push("the redo steps");
    }
    if s.clipboard != m.clip {
        out.push("the clipboard");
    }
    if s.selection.sketch_entities != m.selection {
        out.push("the selection");
    }
    out
}

/// The problems of a document after a command: failed features, invalid
/// bodies, sketches that no longer solve.
fn health(s: &mut Session, sketches: &[u64]) -> Vec<String> {
    let mut out = Vec::new();
    let d = run(s, "document.info", json!({}));
    for p in d["problems"].as_array().unwrap() {
        if p["status"] == "error" {
            out.push(format!("feature {} failed: {}", p["name"], p["messages"]));
        }
    }
    for b in d["bodies"].as_array().unwrap() {
        let id = b["id"].as_str().unwrap().to_string();
        let v = run(s, "body.info", json!({ "body": id }));
        if v["validation_issues"] != json!([]) {
            out.push(format!("body {id}: {}", v["validation_issues"]));
        }
    }
    for sketch in sketches {
        let i = info(s, *sketch);
        if i["solve"]["status"] != "Ok" {
            out.push(format!("sketch {sketch} solve {}", i["solve"]));
        }
        if i["solve"]["dof"] != i["degrees_of_freedom"] {
            out.push(format!(
                "sketch {sketch}: dof {} vs degrees_of_freedom {}",
                i["solve"]["dof"], i["degrees_of_freedom"]
            ));
        }
    }
    out
}

/// What a save and reopen must keep of a sketch.
fn summary(i: &Value) -> Value {
    json!({
        "entities": i["entities"],
        "constraints": i["constraints"],
        "expressions": i["dimension_expressions"],
        "projections": i["projections"],
        "patterns": i["patterns"].as_array().map(Vec::len),
        "dof": i["solve"]["dof"],
        "profiles": i["profiles"].as_array().map(Vec::len),
    })
}

fn ensure(found: &mut Vec<String>, ok: bool, what: impl FnOnce() -> String) {
    if !ok {
        found.push(what());
    }
}

/// The problems found so far and the time each command took.
#[derive(Default)]
struct Audit {
    problems: Vec<String>,
    rows: Vec<String>,
}

impl Audit {
    fn expect(&mut self, ok: bool, what: impl FnOnce() -> String) {
        ensure(&mut self.problems, ok, what);
    }

    fn row(&mut self, command: &str, what: &str, since: Instant) {
        self.rows.push(format!(
            "| {command} | {what} | {:.1} |",
            since.elapsed().as_secs_f64() * 1e3
        ));
    }

    /// A call that must fail with a message that contains `needle`, change
    /// nothing, leave no undo step and not lose the redo steps. Returns the
    /// message.
    fn refuse(&mut self, s: &mut Session, name: &str, args: Value, needle: &str) -> String {
        let before = mark(s);
        let message = match execute(s, name, &args) {
            Ok(v) => {
                self.problems
                    .push(format!("{name} {args} was accepted: {v}"));
                String::new()
            }
            Err(e) => {
                let m = e.to_string();
                if m.trim().is_empty() {
                    self.problems.push(format!("{name} {args}: empty message"));
                } else if !m.contains(needle) {
                    self.problems.push(format!(
                        "{name} {args}: the message '{m}' does not say '{needle}'"
                    ));
                }
                m
            }
        };
        let moved = drift(s, &before);
        if !moved.is_empty() {
            self.problems.push(format!(
                "{name} {args} was refused but changed {}",
                moved.join(", ")
            ));
        }
        message
    }

    /// Redoes the last undone step; a problem when there is none.
    fn redo(&mut self, s: &mut Session, label: &str) -> bool {
        match execute(s, "document.redo", &json!({})) {
            Ok(_) => true,
            Err(e) => {
                self.problems.push(format!("{label}: redo failed: {e}"));
                false
            }
        }
    }

    /// Runs `refusals` with a redo step waiting (a change of the unused
    /// parameter `K`, undone): refused commands must not lose it. Leaves the
    /// session where it was, with the change undone.
    fn with_redo_step(&mut self, s: &mut Session, refusals: impl FnOnce(&mut Audit, &mut Session)) {
        run(s, "parameter.set", json!({"name": "K", "expression": "3"}));
        let changed = s.document.def().clone();
        run(s, "document.undo", json!({}));
        self.expect(s.document.can_redo(), || "a redo step to protect".into());
        refusals(self, s);
        if self.redo(s, "after the refusals") {
            self.expect(*s.document.def() == changed, || {
                "redo after the refusals did not bring the change back".into()
            });
            run(s, "document.undo", json!({}));
        }
    }

    /// [`Audit::step_with`] without a check of the result.
    fn step(
        &mut self,
        s: &mut Session,
        label: &str,
        name: &str,
        args: Value,
        sketches: &[u64],
    ) -> Value {
        self.step_with(s, label, name, args, sketches, |_, _, _| {})
    }

    /// A valid call: one undo step, a healthy document, undo and redo that
    /// restore the document exactly, and a save and reopen that keep the
    /// sketches. `check` looks at the state right after the call and adds
    /// the problems it finds. Leaves the session after the call.
    fn step_with(
        &mut self,
        s: &mut Session,
        label: &str,
        name: &str,
        args: Value,
        sketches: &[u64],
        check: impl FnOnce(&mut Session, &Value, &mut Vec<String>),
    ) -> Value {
        let before = mark(s);
        let t = Instant::now();
        let r = match execute(s, name, &args) {
            Ok(r) => r,
            Err(e) => {
                self.problems
                    .push(format!("{label}: {name} {args} failed: {e}"));
                return Value::Null;
            }
        };
        self.row(name, label, t);
        let mut found = Vec::new();
        ensure(
            &mut found,
            s.document.undo_depth() == before.depth + 1,
            || {
                format!(
                    "{} undo steps, not one",
                    s.document.undo_depth() as i64 - before.depth as i64
                )
            },
        );
        check(s, &r, &mut found);
        found.extend(health(s, sketches));
        let after = s.document.def().clone();
        let after_info: Vec<Value> = sketches.iter().map(|k| summary(&info(s, *k))).collect();
        // Undo restores the document exactly, redo brings the edit back.
        run(s, "document.undo", json!({}));
        ensure(&mut found, *s.document.def() == before.def, || {
            "undo did not restore the document".into()
        });
        ensure(&mut found, s.document.can_redo(), || {
            "nothing to redo after the undo".into()
        });
        run(s, "document.redo", json!({}));
        ensure(&mut found, *s.document.def() == after, || {
            "redo did not bring the edit back".into()
        });
        ensure(&mut found, !s.document.can_redo(), || {
            "redo steps left after the redo".into()
        });
        // Save and reopen.
        let bytes = cad_io::native::document_to_bytes(&s.document).expect("save");
        let mut reopened = Session::new();
        reopened.document = cad_io::native::document_from_bytes(&bytes).expect("reopen");
        reopened.regenerate();
        for (k, want) in sketches.iter().zip(&after_info) {
            let got = summary(&info(&mut reopened, *k));
            ensure(&mut found, close(want, &got), || {
                format!("reopened sketch {k} differs:\n  saved {want}\n  reopened {got}")
            });
        }
        found.extend(
            health(&mut reopened, sketches)
                .into_iter()
                .map(|p| format!("after reopening: {p}")),
        );
        self.problems
            .extend(found.into_iter().map(|p| format!("{label}: {p}")));
        r
    }

    fn finish(self) {
        eprintln!(
            "| command | case | ms |\n|---|---|---|\n{}",
            self.rows.join("\n")
        );
        assert!(
            self.problems.is_empty(),
            "{} problems:\n{}",
            self.problems.len(),
            self.problems.join("\n")
        );
    }
}

fn set_w(s: &mut Session, expression: &str) {
    run(
        s,
        "parameter.set",
        json!({"name": "W", "expression": expression}),
    );
}

// ---------------------------------------------------------------------
// edit.copy and edit.clipboard
// ---------------------------------------------------------------------

#[test]
fn audit_sketch_clipboard_copy() {
    let mut a = Audit::default();
    let (mut s, m) = model();
    // Nothing was copied yet.
    let e = run(&mut s, "edit.clipboard", json!({}));
    a.expect(e["empty"] == true && e["entities"] == 0, || {
        format!("fresh clipboard: {e}")
    });
    let e = run(&mut s, "edit.clipboard", json!({"json": true}));
    a.expect(e.get("clip").is_none(), || {
        format!("an empty clipboard has no clip: {e}")
    });
    let poly = dimensioned_polyline(&mut s, m.work);
    let start = mark(&s);

    // Copy by id: no undo step, the sketch is as it was, only the
    // clipboard changed.
    let t = Instant::now();
    let r = run(&mut s, "edit.copy", json!({"entities": poly.lines}));
    a.row("edit.copy", "a dimensioned closed polyline", t);
    a.expect(drift(&s, &start) == ["the clipboard"], || {
        format!("a copy changed {:?}", drift(&s, &start))
    });
    a.expect(r["copied"] == 4, || format!("copied: {r}"));
    a.expect(
        sorted(ids(&r["entities"])) == sorted(poly.lines.clone()),
        || format!("entities: {r}"),
    );
    let c = r["clipboard"].clone();
    a.expect(
        c["lines"] == 4
            && c["points"] == 0
            && c["circles"] == 0
            && c["entities"] == 4
            && c["constraints"] == poly.constraints
            && c["dimensions"] == 2
            && c["expressions"] == 1
            && c["cut"] == false
            && c["empty"] == false
            && c["source"] == json!({"sketch": m.work, "name": "Work"}),
        || {
            format!(
                "clipboard summary (expected {} constraints): {c}",
                poly.constraints
            )
        },
    );
    a.expect(
        close(&c["bounds"]["size"], &json!([30.0, 20.0]))
            && close(&c["bounds"]["center"], &json!([115.0, 110.0])),
        || format!("bounds: {}", c["bounds"]),
    );
    a.expect(
        c["text"]
            .as_str()
            .is_some_and(|t| t.starts_with("4 lines; ") && t.contains("2 dimensions")),
        || format!("text: {}", c["text"]),
    );

    // edit.clipboard says the same, with the clip on request.
    let summary_only = run(&mut s, "edit.clipboard", json!({}));
    a.expect(
        summary_only == c && summary_only.get("clip").is_none(),
        || format!("edit.clipboard: {summary_only}"),
    );
    let with_clip = run(&mut s, "edit.clipboard", json!({"json": true}));
    let clip = with_clip["clip"].clone();
    a.expect(
        clip["format"] == "deuteriumcad.sketch-clip"
            && clip["version"] == 1
            && clip["cut"] == false
            && clip["expressions"].as_array().map(Vec::len) == Some(1)
            && clip["geometry"].is_object(),
        || format!("clip: {clip}"),
    );
    a.expect(Clip::from_value(&clip).ok() == s.clipboard, || {
        "the clip returned by json: true does not read back as the clipboard".into()
    });
    a.expect(drift(&s, &start) == ["the clipboard"], || {
        "edit.clipboard changed something".into()
    });
    a.expect(clip["expressions"][0][1] == "W/2", || {
        format!(
            "the expression travels with the clip: {}",
            clip["expressions"]
        )
    });

    // The selection is the default; copying leaves it as it was.
    run(&mut s, "select.set", json!({"entities": poly.lines}));
    let selected = mark(&s);
    let r = run(&mut s, "edit.copy", json!({}));
    a.expect(drift(&s, &selected).is_empty(), || {
        format!("copying the selection changed {:?}", drift(&s, &selected))
    });
    a.expect(r["copied"] == 4 && r["clipboard"] == c, || {
        format!("copy of the selection: {r}")
    });
    run(&mut s, "select.clear", json!({}));

    // Everything of the working sketch at once (the origin stays out): the
    // counts are the sketch's own.
    let i = info(&mut s, m.work);
    let all: Vec<u64> = i["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .filter(|id| *id != u64::from(Sketch::ORIGIN.0))
        .collect();
    let count = |kind: &str| {
        i["entities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == kind)
            .count()
    };
    let r = run(&mut s, "edit.copy", json!({"entities": all}));
    let c = &r["clipboard"];
    a.expect(
        c["circles"] == count("circle")
            && c["lines"] == count("line")
            && c["arcs"] == count("arc")
            && c["splines"] == count("spline")
            && c["construction"].as_u64().unwrap_or(0) >= 1
            && c["dimensions"].as_u64().unwrap_or(0) >= 8,
        || format!("copy of the whole sketch: {c}"),
    );
    a.expect(
        c["constraints"].as_u64().unwrap_or(0) as usize <= constraints(&i).len(),
        || format!("more constraints than the sketch has: {c}"),
    );

    // A copy from a sketch that is not the active one, by `sketch`.
    let oi = info(&mut s, m.other);
    let circle_of_other = oi["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "circle")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "edit.copy",
        json!({"entities": [circle_of_other], "sketch": m.other}),
    );
    a.expect(
        r["sketch"] == m.other
            && r["clipboard"]["source"] == json!({"sketch": m.other, "name": "Other"})
            && r["clipboard"]["circles"] == 1
            && r["clipboard"]["dimensions"] == 1,
        || format!("copy from the Other sketch: {r}"),
    );
    // The polyline is on the clipboard again for the refusals.
    run(&mut s, "edit.copy", json!({"entities": poly.lines}));

    // Invalid copies: refused with a message, nothing changed, the clipboard
    // keeps what it held.
    let l0 = poly.lines[0];
    let origin = u64::from(Sketch::ORIGIN.0);
    a.refuse(&mut s, "edit.copy", json!({"entities": [999_999]}), "");
    a.refuse(&mut s, "edit.copy", json!({"entities": [l0, 999_999]}), "");
    a.refuse(
        &mut s,
        "edit.copy",
        json!({}),
        "no 'entities' given and none selected",
    );
    a.refuse(
        &mut s,
        "edit.copy",
        json!({"entities": []}),
        "none selected",
    );
    a.refuse(&mut s, "edit.copy", json!({"entities": [origin]}), "origin");
    a.refuse(&mut s, "edit.copy", json!({"entities": "x"}), "");
    a.refuse(
        &mut s,
        "edit.copy",
        json!({"entities": [l0], "sketch": 999_999}),
        "",
    );
    a.refuse(
        &mut s,
        "edit.copy",
        json!({"entities": [l0], "sketch": m.extrude}),
        "",
    );
    // A line of the working sketch is no entity of the other one.
    a.refuse(
        &mut s,
        "edit.copy",
        json!({"entities": [l0], "sketch": m.other}),
        "",
    );
    a.refuse(
        &mut s,
        "edit.clipboard",
        json!({"json": "maybe"}),
        "boolean",
    );
    // Only sketch geometry can be copied: a body is no geometry.
    run(&mut s, "select.set", json!({"bodies": [m.body]}));
    a.refuse(
        &mut s,
        "edit.copy",
        json!({}),
        "only sketch geometry can be copied yet",
    );
    a.refuse(
        &mut s,
        "edit.cut",
        json!({}),
        "only sketch geometry can be copied yet",
    );
    run(&mut s, "select.clear", json!({}));

    // No active sketch: refused (the polyline is still on the clipboard).
    run(&mut s, "sketch.finish", json!({}));
    a.refuse(&mut s, "edit.copy", json!({"entities": [l0]}), "sketch");
    a.refuse(&mut s, "edit.cut", json!({"entities": [l0]}), "sketch");
    // ... but `sketch` names one.
    let r = run(
        &mut s,
        "edit.copy",
        json!({"entities": [l0], "sketch": m.work}),
    );
    a.expect(r["copied"] == 1 && r["sketch"] == m.work, || {
        format!("copy with a named sketch: {r}")
    });

    a.problems.extend(
        health(&mut s, &[m.work, m.other])
            .into_iter()
            .map(|p| format!("end: {p}")),
    );
    a.finish();
}

// ---------------------------------------------------------------------
// edit.paste
// ---------------------------------------------------------------------

#[test]
fn audit_sketch_clipboard_paste() {
    let mut a = Audit::default();
    let (mut s, m) = model();
    let poly = dimensioned_polyline(&mut s, m.work);
    run(&mut s, "edit.copy", json!({"entities": poly.lines}));
    let clip = run(&mut s, "edit.clipboard", json!({"json": true}))["clip"].clone();
    let n_map = clip["geometry"]["sources"].as_array().unwrap().len();
    let n_con = clip["geometry"]["constraint_sources"]
        .as_array()
        .unwrap()
        .len();
    a.expect(n_map == 8 && n_con == poly.constraints, || {
        format!(
            "the clip holds {n_map} entities and {n_con} constraints, expected 8 and {}",
            poly.constraints
        )
    });
    let original = info(&mut s, m.work);
    let original_points: Vec<u64> = poly
        .lines
        .iter()
        .flat_map(|l| {
            let e = ent(&original, *l).unwrap();
            [e["start"].as_u64().unwrap(), e["end"].as_u64().unwrap()]
        })
        .collect();
    let (constraints0, dimensions0, entities0) = (
        constraints(&original).len(),
        dimensions(&original),
        original["entities"].as_array().unwrap().len(),
    );
    let copy_of_original = |i: &Value| -> bool {
        poly.lines.iter().all(|l| {
            ent(i, *l)
                .zip(ent(&original, *l))
                .is_some_and(|(x, y)| close(x, y))
        })
    };

    // ---- offset ----
    let before_paste = s.document.def().clone();
    let r = a.step_with(
        &mut s,
        "paste with offset",
        "edit.paste",
        json!({"offset": [0, 30]}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            let pasted = ids(&r["entities"]);
            ensure(found, r["pasted"] == 4 && pasted.len() == 4, || {
                format!("pasted: {r}")
            });
            ensure(
                found,
                r["mapping"].as_array().map(Vec::len) == Some(n_map),
                || format!("mapping: {}", r["mapping"]),
            );
            ensure(
                found,
                r["constraint_mapping"].as_array().map(Vec::len) == Some(n_con),
                || format!("constraint mapping: {}", r["constraint_mapping"]),
            );
            ensure(found, close(&r["offset"], &json!([0.0, 30.0])), || {
                format!("offset: {}", r["offset"])
            });
            ensure(found, r["selected"] == true, || format!("selected: {r}"));
            ensure(found, selection(s) == sorted(pasted.clone()), || {
                format!("the pasted lines are not the selection: {:?}", selection(s))
            });
            ensure(
                found,
                i["entities"].as_array().unwrap().len() == entities0 + n_map,
                || format!("{} entities", i["entities"].as_array().unwrap().len()),
            );
            ensure(
                found,
                constraints(&i).len() == constraints0 + poly.constraints
                    && dimensions(&i) == dimensions0 + 2,
                || {
                    format!(
                        "{} constraints, {} dimensions",
                        constraints(&i).len(),
                        dimensions(&i)
                    )
                },
            );
            // The copies have points of their own.
            let new_points: Vec<u64> = pasted
                .iter()
                .flat_map(|l| {
                    ent(&i, *l).map_or(vec![], |e| {
                        vec![
                            e["start"].as_u64().unwrap_or(0),
                            e["end"].as_u64().unwrap_or(0),
                        ]
                    })
                })
                .collect();
            ensure(
                found,
                pasted.iter().all(|p| !poly.lines.contains(p))
                    && new_points.iter().all(|p| !original_points.contains(p))
                    && {
                        let mut u = sorted(new_points.clone());
                        u.dedup();
                        u.len() == 4
                    },
                || format!("copies share points with the original: {new_points:?}"),
            );
            let (lo, hi) = bounds(&i, &pasted);
            ensure(
                found,
                near(lo, [100.0, 130.0]) && near(hi, [130.0, 150.0]),
                || format!("pasted at {lo:?} {hi:?}"),
            );
            ensure(found, copy_of_original(&i), || {
                "the original polyline moved".into()
            });
            // The dimensions and the expression came along.
            let exprs = constraints(&i)
                .iter()
                .filter(|c| c["expression"] == "W/2")
                .count();
            ensure(found, exprs == 2, || {
                format!("{exprs} dimensions defined by W/2, expected 2")
            });
        },
    );
    a.expect(r["clipboard"]["lines"] == 4, || {
        format!("the clipboard is kept: {r}")
    });
    // Undo, and the refusals with a redo step waiting: they leave it alone.
    run(&mut s, "document.undo", json!({}));
    a.expect(
        *s.document.def() == before_paste && s.document.can_redo(),
        || "undo of the paste".into(),
    );
    let clip_with = |f: &dyn Fn(&mut Value)| -> Value {
        let mut c = clip.clone();
        f(&mut c);
        c
    };
    let refusals: Vec<(Value, &str)> = vec![
        (json!({"offset": "abc"}), ""),
        (json!({"offset": [1]}), "offset"),
        (json!({"offset": [1, "x"]}), "x"),
        (json!({"offset": {"x": 1, "y": 2}}), "offset"),
        (json!({"offset": [null, 0]}), "offset"),
        (json!({"offset": ["NaN", 0]}), "finite"),
        (json!({"at": [5]}), "at"),
        (json!({"at": "middle"}), ""),
        (json!({"at": [5, 5], "offset": [1, 1]}), "not both"),
        (json!({"offset": [1e300, 0]}), ""),
        (json!({"offset": [0, 0], "sketch": 999_999}), ""),
        (json!({"offset": [0, 0], "sketch": m.extrude}), ""),
        (json!({"clip": "text"}), "not a clip"),
        (json!({"clip": {}}), "not a clip"),
        (json!({"clip": {"format": "something else"}}), "not a clip"),
        (
            json!({"clip": {"format": "deuteriumcad.sketch-clip"}}),
            "not a readable clip",
        ),
        (
            json!({"clip": clip_with(&|c| c["version"] = json!(99))}),
            "version",
        ),
        (
            json!({"clip": clip_with(&|c| c["version"] = json!(0))}),
            "version",
        ),
        (
            json!({"clip": clip_with(&|c| c["geometry"] = json!(null))}),
            "not a readable clip",
        ),
        (
            json!({"clip": clip_with(&|c| c["geometry"]["sketch"]["entities"] = json!({}))}),
            "",
        ),
        (
            json!({"clip": clip_with(&|c| c["geometry"]["sketch"]["entities"] = json!([]))}),
            "",
        ),
    ];
    for (args, needle) in refusals {
        a.refuse(&mut s, "edit.paste", args, needle);
    }
    if a.redo(&mut s, "after the refusals of edit.paste") {
        let after_paste = info(&mut s, m.work);
        a.expect(
            constraints(&after_paste).len() == constraints0 + poly.constraints,
            || "redo after the refusals did not bring the paste back".into(),
        );
    }

    // ---- at ----
    a.step_with(
        &mut s,
        "paste with at",
        "edit.paste",
        json!({"at": [200, 200]}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            let pasted = ids(&r["entities"]);
            let (lo, hi) = bounds(&i, &pasted);
            ensure(
                found,
                near(
                    [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0],
                    [200.0, 200.0],
                ),
                || format!("middle of the copies at {lo:?} {hi:?}"),
            );
            ensure(found, close(&r["offset"], &json!([85.0, 90.0])), || {
                format!("offset: {}", r["offset"])
            });
            ensure(found, selection(s) == sorted(pasted), || {
                "the copies are not the selection".into()
            });
        },
    );

    // ---- in place: a note says the copies lie on top of the original ----
    a.step_with(
        &mut s,
        "paste in place",
        "edit.paste",
        json!({}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            let pasted = ids(&r["entities"]);
            let (lo, hi) = bounds(&i, &pasted);
            ensure(
                found,
                near(lo, [100.0, 100.0]) && near(hi, [130.0, 120.0]),
                || format!("pasted at {lo:?} {hi:?}"),
            );
            ensure(found, r["notes"].to_string().contains("on top"), || {
                format!("no note about the stacked copies: {}", r["notes"])
            });
        },
    );

    // ---- into another sketch ----
    let work_before = summary(&info(&mut s, m.work));
    let other_before = info(&mut s, m.other);
    a.step_with(
        &mut s,
        "paste into the Other sketch",
        "edit.paste",
        json!({"sketch": m.other, "offset": [5, 5]}),
        &[m.work, m.other],
        |s, r, found| {
            let work_now = summary(&info(s, m.work));
            ensure(found, work_now == work_before, || {
                "the working sketch changed".into()
            });
            let i = info(s, m.other);
            ensure(found, r["pasted"] == 4 && r["selected"] == false, || {
                format!("result: {r}")
            });
            ensure(
                found,
                i["entities"].as_array().unwrap().len()
                    == other_before["entities"].as_array().unwrap().len() + n_map
                    && constraints(&i).len() == constraints(&other_before).len() + n_con
                    && dimensions(&i) == dimensions(&other_before) + 2,
                || format!("the Other sketch has {} constraints", constraints(&i).len()),
            );
            let (lo, hi) = bounds(&i, &ids(&r["entities"]));
            ensure(
                found,
                near(lo, [105.0, 105.0]) && near(hi, [135.0, 125.0]),
                || format!("pasted at {lo:?} {hi:?}"),
            );
        },
    );

    // ---- the parameter the dimensions follow ----
    a.step_with(
        &mut s,
        "W = 70 mm",
        "parameter.set",
        json!({"name": "W", "expression": "70 mm"}),
        &[m.work, m.other],
        |s, _, found| {
            let i = info(s, m.work);
            let v: Vec<f64> = constraints(&i)
                .iter()
                .filter(|c| c["expression"] == "W/2")
                .map(|c| c["value"].as_f64().unwrap())
                .collect();
            ensure(
                found,
                v.len() == 4 && v.iter().all(|x| (x - 35.0).abs() < 1e-6),
                || format!("the original and its three copies should follow W/2: {v:?}"),
            );
        },
    );
    set_w(&mut s, "60 mm");

    // ---- a clip from another instance, into a session of its own ----
    let (mut s2, m2) = model();
    a.expect(
        run(&mut s2, "edit.clipboard", json!({}))["empty"] == true,
        || "a new session has an empty clipboard".into(),
    );
    a.refuse(
        &mut s2,
        "edit.paste",
        json!({"offset": [1, 1]}),
        "the clipboard is empty",
    );
    a.step_with(
        &mut s2,
        "paste a clip",
        "edit.paste",
        json!({"clip": clip, "offset": [0, 30]}),
        &[m2.work],
        |s, r, found| {
            ensure(found, r["pasted"] == 4, || format!("result: {r}"));
            let c = run(s, "edit.clipboard", json!({}));
            ensure(found, c["lines"] == 4 && c["dimensions"] == 2, || {
                format!("the clip became the clipboard: {c}")
            });
            let i = info(s, m2.work);
            let exprs = constraints(&i)
                .iter()
                .filter(|c| c["expression"] == "W/2")
                .count();
            ensure(found, exprs == 1, || {
                format!("{exprs} dimensions defined by W/2 after pasting a clip")
            });
        },
    );
    // An expression that cannot be read here is dropped with a note and the
    // dimension keeps its value.
    let unreadable = clip_with(&|c| c["expressions"][0][1] = json!("Nope*2"));
    a.step_with(
        &mut s2,
        "paste a clip whose expression is unknown here",
        "edit.paste",
        json!({"clip": unreadable, "offset": [0, 60]}),
        &[m2.work],
        |s, r, found| {
            ensure(
                found,
                r["notes"].to_string().contains("keeps its value"),
                || format!("notes: {}", r["notes"]),
            );
            let i = info(s, m2.work);
            let nope = constraints(&i)
                .iter()
                .filter(|c| c["expression"].as_str().is_some_and(|e| e.contains("Nope")))
                .count();
            ensure(found, nope == 0, || {
                "the unreadable expression was kept".into()
            });
        },
    );

    // ---- no active sketch ----
    run(&mut s, "sketch.finish", json!({}));
    a.refuse(
        &mut s,
        "edit.paste",
        json!({"offset": [1, 1]}),
        "active sketch",
    );
    let r = run(
        &mut s,
        "edit.paste",
        json!({"sketch": m.work, "offset": [0, -60]}),
    );
    a.expect(r["pasted"] == 4 && r["selected"] == false, || {
        format!("a paste into a named sketch without an active one: {r}")
    });
    a.problems.extend(
        health(&mut s, &[m.work, m.other])
            .into_iter()
            .map(|p| format!("end: {p}")),
    );
    a.finish();
}

// ---------------------------------------------------------------------
// edit.cut
// ---------------------------------------------------------------------

#[test]
fn audit_sketch_clipboard_cut() {
    let mut a = Audit::default();
    let (mut s, m) = model();
    let poly = dimensioned_polyline(&mut s, m.work);
    let original = info(&mut s, m.work);
    let count_now = (
        constraints(&original).len(),
        dimensions(&original),
        original["entities"].as_array().unwrap().len(),
    );
    // Something is on the clipboard already: refused cuts keep it.
    let hole = original["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "circle")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    run(&mut s, "edit.copy", json!({"entities": [hole]}));
    let origin = u64::from(Sketch::ORIGIN.0);

    // ---- refusals, with a redo step waiting ----
    let l0 = poly.lines[0];
    a.with_redo_step(&mut s, |a, s| {
        a.refuse(s, "edit.cut", json!({"entities": [999_999]}), "");
        a.refuse(s, "edit.cut", json!({"entities": [l0, 999_999]}), "");
        a.refuse(s, "edit.cut", json!({}), "none selected");
        a.refuse(s, "edit.cut", json!({"entities": [origin]}), "origin");
        a.refuse(s, "edit.cut", json!({"entities": "x"}), "");
        a.refuse(
            s,
            "edit.cut",
            json!({"entities": [hole], "sketch": 999_999}),
            "",
        );
        a.refuse(
            s,
            "edit.cut",
            json!({"entities": [hole], "sketch": m.extrude}),
            "",
        );
        a.refuse(
            s,
            "edit.cut",
            json!({"entities": [hole], "sketch": m.other}),
            "",
        );
    });

    // ---- cut by id ----
    a.step_with(
        &mut s,
        "cut the polyline",
        "edit.cut",
        json!({"entities": poly.lines}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            ensure(found, r["cut"] == 4, || format!("cut: {r}"));
            ensure(
                found,
                sorted(ids(&r["entities"])) == sorted(poly.lines.clone()),
                || format!("entities: {}", r["entities"]),
            );
            ensure(
                found,
                poly.lines.iter().all(|l| ent(&i, *l).is_none()),
                || "a line of the polyline is still there".into(),
            );
            ensure(
                found,
                i["entities"].as_array().unwrap().len() == count_now.2 - 8
                    && constraints(&i).len() == count_now.0 - poly.constraints
                    && dimensions(&i) == count_now.1 - 2,
                || {
                    format!(
                        "{} entities, {} constraints left",
                        i["entities"].as_array().unwrap().len(),
                        constraints(&i).len()
                    )
                },
            );
            let c = &r["clipboard"];
            ensure(
                found,
                c["cut"] == true
                    && c["lines"] == 4
                    && c["constraints"] == poly.constraints
                    && c["dimensions"] == 2
                    && c["source"] == json!({"sketch": m.work, "name": "Work"}),
                || format!("clipboard: {c}"),
            );
            ensure(found, s.clipboard.as_ref().is_some_and(|c| c.cut), || {
                "the clipboard did not take the cut".into()
            });
            ensure(found, s.selection.sketch_entities.is_empty(), || {
                "the selection still holds deleted lines".into()
            });
        },
    );
    // The undo (done by the step) left the clipboard alone: the cut clip.
    a.expect(s.clipboard.as_ref().is_some_and(|c| c.cut), || {
        "undo and redo of a cut touched the clipboard".into()
    });

    // ---- paste the cut geometry back ----
    // (the step left the document after the cut)
    a.step_with(
        &mut s,
        "paste what was cut",
        "edit.paste",
        json!({}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            let pasted = ids(&r["entities"]);
            let (lo, hi) = bounds(&i, &pasted);
            ensure(
                found,
                near(lo, [100.0, 100.0]) && near(hi, [130.0, 120.0]),
                || format!("pasted at {lo:?} {hi:?}"),
            );
            ensure(
                found,
                constraints(&i).len() == count_now.0
                    && dimensions(&i) == count_now.1
                    && i["entities"].as_array().unwrap().len() == count_now.2,
                || {
                    format!(
                        "{} constraints, {} entities after the paste",
                        constraints(&i).len(),
                        i["entities"].as_array().unwrap().len()
                    )
                },
            );
            ensure(found, !r["notes"].to_string().contains("on top"), || {
                "the geometry was gone, nothing lies on top".into()
            });
            let exprs = constraints(&i)
                .iter()
                .filter(|c| c["expression"] == "W/2")
                .count();
            ensure(found, exprs == 1, || {
                format!("{exprs} dimensions defined by W/2 after cut and paste")
            });
        },
    );

    // ---- cut the selection: a dimensioned hole of the bolt circle ----
    let before_hole = ent(&info(&mut s, m.work), hole).cloned().unwrap();
    run(&mut s, "select.set", json!({"entities": [hole]}));
    let dims_before = dimensions(&info(&mut s, m.work));
    a.step_with(
        &mut s,
        "cut the selected hole",
        "edit.cut",
        json!({}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            ensure(found, ent(&i, hole).is_none(), || {
                "the hole is still there".into()
            });
            ensure(
                found,
                r["cut"] == 1
                    && r["clipboard"]["dimensions"] == 1
                    && dimensions(&i) == dims_before - 1,
                || format!("result: {r}"),
            );
        },
    );
    let r = a.step(&mut s, "paste the hole", "edit.paste", json!({}), &[m.work]);
    let new_hole = ids(&r["entities"])[0];
    let i = info(&mut s, m.work);
    a.expect(
        ent(&i, new_hole).is_some_and(|e| {
            e["kind"] == "circle"
                && close(&e["at"], &before_hole["at"])
                && close(&e["radius"], &before_hole["radius"])
        }) && dimensions(&i) == dims_before,
        || format!("the pasted hole: {:?}", ent(&i, new_hole)),
    );
    a.problems.extend(
        health(&mut s, &[m.work, m.other])
            .into_iter()
            .map(|p| format!("end: {p}")),
    );
    a.finish();
}

// ---------------------------------------------------------------------
// sketch.break_link
// ---------------------------------------------------------------------

#[test]
fn audit_sketch_break_link() {
    let mut a = Audit::default();
    let (mut s, m) = model();
    let [front, back, _left, right] = bottom_edges(&mut s, &m.body);

    // Project the two edges along x into the working sketch.
    let r = a.step_with(
        &mut s,
        "project two edges",
        "sketch.project",
        json!({"edges": [front, back]}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            let made = ids(&r["entities"]);
            ensure(found, made.len() == 2, || format!("entities: {r}"));
            ensure(
                found,
                made.iter()
                    .all(|e| ent(&i, *e).is_some_and(|e| e["reference"] == true)),
                || "projected lines are not reference geometry".into(),
            );
            ensure(
                found,
                i["projections"].as_array().map(Vec::len) == Some(2),
                || format!("projections: {}", i["projections"]),
            );
        },
    );
    let (ea, eb) = (ids(&r["entities"])[0], ids(&r["entities"])[1]);
    let w = |s: &mut Session, id: u64| length(&ent(&info(s, m.work), id).cloned().unwrap());
    a.expect(
        (w(&mut s, ea) - 60.0).abs() < 1e-6 && (w(&mut s, eb) - 60.0).abs() < 1e-6,
        || "the projected edges are as long as the plate is wide".into(),
    );

    // The model changes: the projections follow while they are linked, and
    // the definition still holds the old geometry (the break must keep what
    // the model projects now).
    a.step_with(
        &mut s,
        "W = 70 mm (both linked)",
        "parameter.set",
        json!({"name": "W", "expression": "70 mm"}),
        &[m.work],
        |s, _, found| {
            let i = info(s, m.work);
            let (la, lb) = (length(ent(&i, ea).unwrap()), length(ent(&i, eb).unwrap()));
            ensure(
                found,
                (la - 70.0).abs() < 1e-6 && (lb - 70.0).abs() < 1e-6,
                || format!("the projections do not follow W: {la} {lb}"),
            );
        },
    );
    let linked = info(&mut s, m.work);
    let line_a = ent(&linked, ea).cloned().unwrap();
    let after_w = s.document.def().clone();
    let bolt = linked["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "circle")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let origin = u64::from(Sketch::ORIGIN.0);

    // ---- refusals, with a redo step waiting ----
    run(&mut s, "document.undo", json!({}));
    a.expect(s.document.can_redo(), || "a redo step to protect".into());
    let none = "none of the entities is projected geometry";
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({"entities": [bolt]}),
        none,
    );
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({"entities": [999_999]}),
        none,
    );
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({"entities": [origin]}),
        none,
    );
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({}),
        "give the projected 'entities'",
    );
    a.refuse(&mut s, "sketch.break_link", json!({"entities": "x"}), "");
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({"entities": [ea], "sketch": 999_999}),
        "",
    );
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({"entities": [ea], "sketch": m.extrude}),
        "",
    );
    // The other sketch has projections of nothing.
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({"entities": [ea], "sketch": m.other}),
        none,
    );
    if a.redo(&mut s, "after the refusals of sketch.break_link") {
        a.expect(*s.document.def() == after_w, || {
            "redo after the refusals did not bring W = 70 back".into()
        });
    }

    // ---- break one link ----
    a.step_with(
        &mut s,
        "break the link of one edge",
        "sketch.break_link",
        json!({"entities": [ea]}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            ensure(found, ids(&r["entities"]) == [ea], || {
                format!("result: {r}")
            });
            ensure(
                found,
                ent(&i, ea).is_some_and(|e| e["reference"] == false),
                || "the edge is still reference geometry".into(),
            );
            ensure(
                found,
                ent(&i, eb).is_some_and(|e| e["reference"] == true),
                || "the other edge lost its link".into(),
            );
            ensure(
                found,
                i["projections"].as_array().map(Vec::len) == Some(1),
                || format!("projections: {}", i["projections"]),
            );
            // It keeps what the model projected when the link was broken.
            ensure(
                found,
                ent(&i, ea).is_some_and(|e| {
                    close(&e["from"], &line_a["from"]) && close(&e["to"], &line_a["to"])
                }),
                || format!("the unlinked edge moved: {:?} was {line_a}", ent(&i, ea)),
            );
            // Its end points are ordinary points too.
            for end in ["start", "end"] {
                let p = ent(&i, ea).unwrap()[end].as_u64().unwrap();
                ensure(
                    found,
                    ent(&i, p).is_some_and(|e| e["reference"] == false),
                    || format!("the {end} point of the edge is still reference geometry"),
                );
            }
        },
    );
    // ... and stays put when the model changes, while the linked one follows.
    a.step_with(
        &mut s,
        "W = 80 mm (one linked, one free)",
        "parameter.set",
        json!({"name": "W", "expression": "80 mm"}),
        &[m.work],
        |s, _, found| {
            let i = info(s, m.work);
            let (lb, a_now) = (length(ent(&i, eb).unwrap()), ent(&i, ea).unwrap());
            ensure(found, (lb - 80.0).abs() < 1e-6, || {
                format!("the linked edge: {lb}")
            });
            ensure(
                found,
                close(&a_now["from"], &line_a["from"]) && close(&a_now["to"], &line_a["to"]),
                || format!("the unlinked edge followed the model: {a_now}"),
            );
        },
    );
    // A link that is broken cannot be broken again.
    a.refuse(&mut s, "sketch.break_link", json!({"entities": [ea]}), none);

    // ---- by selection ----
    run(&mut s, "select.set", json!({"entities": [eb]}));
    // (the origin point of a sketch is reference geometry of its own)
    a.step_with(
        &mut s,
        "break the link of the selected edge",
        "sketch.break_link",
        json!({}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            ensure(found, ids(&r["entities"]) == [eb], || {
                format!("result: {r}")
            });
            ensure(
                found,
                i["projections"].as_array().map(Vec::len) == Some(0)
                    && i["entities"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|e| e["reference"] == false || e["id"] == origin),
                || "reference geometry is left".into(),
            );
        },
    );
    set_w(&mut s, "90 mm");
    let i = info(&mut s, m.work);
    a.expect(
        (length(ent(&i, ea).unwrap()) - 70.0).abs() < 1e-6
            && (length(ent(&i, eb).unwrap()) - 80.0).abs() < 1e-6,
        || "both edges are ordinary now, W changed them".into(),
    );

    // ---- included geometry (the right edge lies in the sketch plane) ----
    let r = a.step(
        &mut s,
        "include an edge in the plane",
        "sketch.include",
        json!({"edges": [right]}),
        &[m.work],
    );
    let inc = created(&r);
    a.expect(inc.len() == 1, || format!("include: {r}"));
    if let Some(inc) = inc.first().copied() {
        a.expect(
            ent(&info(&mut s, m.work), inc).is_some_and(|e| e["reference"] == true),
            || "included geometry is reference geometry".into(),
        );
        a.step_with(
            &mut s,
            "break the link of an included edge",
            "sketch.break_link",
            json!({"entities": [inc]}),
            &[m.work],
            |s, _, found| {
                let i = info(s, m.work);
                ensure(
                    found,
                    ent(&i, inc).is_some_and(|e| e["reference"] == false)
                        && i["projections"].as_array().map(Vec::len) == Some(0),
                    || "the included edge is still linked".into(),
                );
            },
        );
    }

    a.problems.extend(
        health(&mut s, &[m.work, m.other])
            .into_iter()
            .map(|p| format!("end: {p}")),
    );
    a.finish();
}

/// Undo of a break gives the link back, functionally: the geometry follows
/// the model again.
#[test]
fn audit_sketch_break_link_undo_restores_the_link() {
    let mut a = Audit::default();
    let (mut s, m) = model();
    let [front, ..] = bottom_edges(&mut s, &m.body);
    let r = run(&mut s, "sketch.project", json!({"edges": [front]}));
    let e = created(&r)[0];
    let depth = s.document.undo_depth();
    run(&mut s, "sketch.break_link", json!({"entities": [e]}));
    a.expect(s.document.undo_depth() == depth + 1, || {
        "one undo step".into()
    });
    let broken = s.document.def().clone();
    let linked = |s: &mut Session| {
        let i = info(s, m.work);
        ent(&i, e).is_some_and(|x| x["reference"] == true)
            && i["projections"].as_array().map(Vec::len) == Some(1)
    };
    run(&mut s, "document.undo", json!({}));
    a.expect(linked(&mut s), || "undo: the link is not back".into());
    // Redo breaks it again, exactly.
    if a.redo(&mut s, "redo of the break") {
        a.expect(*s.document.def() == broken && !linked(&mut s), || {
            "redo of the break".into()
        });
        run(&mut s, "document.undo", json!({}));
    }
    // The restored link follows the model again.
    set_w(&mut s, "75 mm");
    let i = info(&mut s, m.work);
    a.expect(
        linked(&mut s) && (length(ent(&i, e).unwrap()) - 75.0).abs() < 1e-6,
        || "the restored link does not follow the model".into(),
    );
    a.problems.extend(
        health(&mut s, &[m.work])
            .into_iter()
            .map(|p| format!("end: {p}")),
    );
    a.finish();
}

/// Regression: `sketch.break_link` of an entity that is not projected used to
/// fail only after the sketch was edited, so the refusal left an undo step
/// behind and dropped the redo steps.
#[test]
fn regression_break_link_refusal_records_nothing() {
    let (mut s, m) = model();
    let c = circle(&mut s, [150.0, 0.0], 3.0);
    run(
        &mut s,
        "parameter.set",
        json!({"name": "K", "expression": "3"}),
    );
    let changed = s.document.def().clone();
    run(&mut s, "document.undo", json!({}));
    let before = mark(&s);
    assert!(before.can_redo);
    for args in [
        json!({"entities": [c]}),
        json!({"entities": [999_999]}),
        json!({"entities": [c], "sketch": m.other}),
    ] {
        let e = execute(&mut s, "sketch.break_link", &args).expect_err("not projected");
        assert!(e.to_string().contains("not projected") || e.to_string().contains("projected"));
        assert_eq!(drift(&s, &before), Vec::<&str>::new(), "{args}");
    }
    run(&mut s, "document.redo", json!({}));
    assert!(*s.document.def() == changed, "the redo step survived");
}

// ---------------------------------------------------------------------
// Breaking an offset link
// ---------------------------------------------------------------------

/// The realistic model with a closed square offset outwards by `T/2`.
/// Returns the square's lines, the Offset dimension, and the offset's curves.
fn offset_model() -> (Session, Model, Vec<u64>, u64, Vec<u64>) {
    let (mut s, m) = model();
    let sq = created(&run(
        &mut s,
        "sketch.polyline",
        json!({"points": [[100, 100], [120, 100], [120, 120], [100, 120]], "closed": true}),
    ));
    let r = run(
        &mut s,
        "sketch.offset",
        json!({"entities": [sq[0]], "distance": "T/2"}),
    );
    let dim = r["distance_constraints"][0].as_u64().unwrap();
    let i = info(&mut s, m.work);
    let children = offset_children(&i, dim);
    (s, m, sq, dim, children)
}

fn offset_constraint(i: &Value, id: u64) -> Option<&Value> {
    constraints(i).iter().find(|c| c["id"] == id)
}

/// The curves the Offset constraint `dim` holds at its distance.
fn offset_children(i: &Value, dim: u64) -> Vec<u64> {
    offset_constraint(i, dim)
        .and_then(|c| c["pairs"].as_array())
        .map(|p| p.iter().filter_map(|x| x["child"].as_u64()).collect())
        .unwrap_or_default()
}

/// How far the lines `child` lie outside the lines `parent`: left, bottom,
/// right and top.
fn gaps(i: &Value, parent: &[u64], child: &[u64]) -> [f64; 4] {
    let (plo, phi) = bounds(i, parent);
    let (clo, chi) = bounds(i, child);
    [
        plo[0] - clo[0],
        plo[1] - clo[1],
        chi[0] - phi[0],
        chi[1] - phi[1],
    ]
}

fn all_near(g: [f64; 4], d: f64) -> bool {
    g.iter().all(|x| (x - d).abs() < 1e-6)
}

fn offsets(i: &Value) -> usize {
    constraints(i)
        .iter()
        .filter(|c| c["kind"] == "Offset")
        .count()
}

#[test]
fn audit_offset_link_delete_the_constraint() {
    let mut a = Audit::default();
    let (mut s, m, sq, dim, children) = offset_model();
    let i = info(&mut s, m.work);
    a.expect(offsets(&i) == 1 && children.len() >= 4, || {
        format!(
            "an offset of a square: {} offsets, children {children:?}",
            offsets(&i)
        )
    });
    a.expect(
        offset_constraint(&i, dim).is_some_and(|c| {
            c["driven"] == false && c["expression"].as_str().is_some_and(|e| e.contains("T/2"))
        }),
        || format!("the offset dimension: {:?}", offset_constraint(&i, dim)),
    );
    let before = i.clone();
    let dof = i["solve"]["dof"].as_u64().unwrap();
    // The Offset constraint is no parameter once it is gone: note its name.
    let name = offset_constraint(&i, dim).unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    let params = |s: &mut Session| -> Vec<String> {
        run(s, "parameter.list", json!({}))["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap_or("").to_string())
            .collect()
    };
    a.expect(params(&mut s).contains(&name), || {
        format!("the offset dimension {name} is a model parameter")
    });

    // ---- refusals, with a redo step waiting ----
    a.with_redo_step(&mut s, |a, s| {
        a.refuse(
            s,
            "sketch.delete",
            json!({"constraints": [999_999]}),
            "constraint 999999 does not exist",
        );
        a.refuse(
            s,
            "sketch.delete",
            json!({"free": [999_999]}),
            "constraint 999999 does not exist",
        );
        a.refuse(s, "sketch.delete", json!({"free": [sq[0]]}), "");
    });

    // ---- delete the Offset constraint: the link is gone, the curves stay ----
    a.step_with(
        &mut s,
        "delete the Offset constraint",
        "sketch.delete",
        json!({"constraints": [dim]}),
        &[m.work],
        |s, r, found| {
            let i = info(s, m.work);
            // The parallels of the four sides and the centres of the four
            // rounded corners on the square's vertices go with it.
            let unlinked: Vec<u64> = r["unlinked"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_u64).collect())
                .unwrap_or_default();
            ensure(found, unlinked.len() == 8, || {
                format!("unlinked {unlinked:?}: the 4 parallels and 4 corner centres")
            });
            let kinds: Vec<String> = constraints(&before)
                .iter()
                .filter(|c| c["id"].as_u64().is_some_and(|id| unlinked.contains(&id)))
                .map(|c| c["kind"].as_str().unwrap_or("").to_string())
                .collect();
            ensure(
                found,
                kinds.iter().filter(|k| *k == "Parallel").count() == 4
                    && kinds.iter().filter(|k| *k == "Coincident").count() == 4,
                || format!("unlinked kinds {kinds:?}"),
            );
            ensure(
                found,
                offsets(&i) == 0 && offset_constraint(&i, dim).is_none(),
                || "an Offset constraint is left".into(),
            );
            ensure(
                found,
                i["entities"].as_array().unwrap().len()
                    == before["entities"].as_array().unwrap().len()
                    && close(&i["entities"], &before["entities"]),
                || "the curves moved or went".into(),
            );
            ensure(found, i["solve"]["dof"].as_u64().unwrap() > dof, || {
                format!(
                    "dof {} was {dof}: the offset should be free now",
                    i["solve"]["dof"]
                )
            });
            ensure(
                found,
                constraints(&i).len() == constraints(&before).len() - 1 - unlinked.len(),
                || "more than the Offset constraint and its links went".into(),
            );
            ensure(
                found,
                i["dimension_expressions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|e| e["constraint"] != dim),
                || "the expression of the deleted dimension is left".into(),
            );
            let p = params(s);
            ensure(found, !p.contains(&name), || {
                format!("the parameter {name} of the deleted dimension is left: {p:?}")
            });
        },
    );
    // The link is broken: moving the square leaves the former offset curves
    // where they are.
    let held = info(&mut s, m.work);
    run(
        &mut s,
        "sketch.move",
        json!({"entities": sq, "delta": [50, 0]}),
    );
    let moved = info(&mut s, m.work);
    for c in &children {
        a.expect(ent(&moved, *c) == ent(&held, *c), || {
            format!("offset curve {c} followed the square after the link was broken")
        });
    }
    a.problems.extend(
        health(&mut s, &[m.work])
            .into_iter()
            .map(|p| format!("end: {p}")),
    );
    a.finish();
}

#[test]
fn audit_offset_link_free_distance() {
    let mut a = Audit::default();
    let (mut s, m, sq, dim, children) = offset_model();
    let before = info(&mut s, m.work);
    let dof = before["solve"]["dof"].as_u64().unwrap();
    let pairs = offset_constraint(&before, dim).unwrap()["pairs"]
        .as_array()
        .unwrap()
        .len();
    let offset_lines: Vec<u64> = children
        .iter()
        .copied()
        .filter(|c| ent(&before, *c).is_some_and(|e| e["kind"] == "line"))
        .collect();
    a.expect(offset_lines.len() == 4, || {
        format!("four offset lines: {offset_lines:?}")
    });
    a.expect(all_near(gaps(&before, &sq, &offset_lines), 2.0), || {
        format!(
            "the offset is T/2 = 2 mm out: {:?}",
            gaps(&before, &sq, &offset_lines)
        )
    });

    // ---- refusals, with a redo step waiting ----
    let other_dimension = constraints(&before)
        .iter()
        .find(|c| c["name"].is_string() && c["kind"] != "Offset")
        .map(|c| c["id"].as_u64().unwrap());
    a.expect(other_dimension.is_some(), || {
        "a dimension that is no offset".into()
    });
    a.with_redo_step(&mut s, |a, s| {
        a.refuse(
            s,
            "sketch.delete",
            json!({"free": [other_dimension.unwrap_or(0)]}),
            "is not an offset",
        );
        a.refuse(
            s,
            "sketch.delete",
            json!({"free": [999_999]}),
            "does not exist",
        );
        a.refuse(s, "sketch.delete", json!({"free": "x"}), "");
        a.refuse(
            s,
            "sketch.set_dimension",
            json!({"constraint": dim, "driven": "maybe"}),
            "must be a boolean",
        );
    });

    // ---- delete the dimension only ----
    a.step_with(
        &mut s,
        "delete the offset dimension (free)",
        "sketch.delete",
        json!({"free": [dim]}),
        &[m.work],
        |s, _, found| {
            let i = info(s, m.work);
            let c = offset_constraint(&i, dim);
            ensure(
                found,
                c.is_some_and(|c| c["kind"] == "Offset" && c["driven"] == true),
                || format!("the Offset constraint is not driven: {c:?}"),
            );
            ensure(
                found,
                c.and_then(|c| c["pairs"].as_array()).map(Vec::len) == Some(pairs),
                || "the offset lost curves".into(),
            );
            ensure(found, offsets(&i) == 1, || {
                "one Offset constraint stays".into()
            });
            ensure(found, close(&i["entities"], &before["entities"]), || {
                "the curves moved".into()
            });
            ensure(
                found,
                i["solve"]["dof"].as_u64().unwrap() == dof + 1,
                || {
                    format!(
                        "dof {} was {dof}: the distance is free now",
                        i["solve"]["dof"]
                    )
                },
            );
            ensure(
                found,
                i["dimension_expressions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|e| e["constraint"] != dim),
                || "the expression of the freed dimension is left".into(),
            );
        },
    );
    // A driven dimension cannot be set.
    a.refuse(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "value": 3}),
        "driven",
    );
    // ---- put the dimension back ----
    a.step_with(
        &mut s,
        "put the offset dimension back (driven: false)",
        "sketch.set_dimension",
        json!({"constraint": dim, "driven": false}),
        &[m.work],
        |s, _, found| {
            let i = info(s, m.work);
            let c = offset_constraint(&i, dim);
            ensure(
                found,
                c.is_some_and(|c| c["driven"] == false && close(&c["value"], &json!(2.0))),
                || format!("the offset dimension: {c:?}"),
            );
            ensure(found, i["solve"]["dof"].as_u64().unwrap() == dof, || {
                format!("dof {} should be {dof} again", i["solve"]["dof"])
            });
            ensure(found, close(&i["entities"], &before["entities"]), || {
                "the curves moved".into()
            });
        },
    );
    // The dimension drives again: a new value moves the whole offset.
    a.step_with(
        &mut s,
        "set the offset to 3 mm",
        "sketch.set_dimension",
        json!({"constraint": dim, "value": 3}),
        &[m.work],
        |s, _, found| {
            let i = info(s, m.work);
            let g = gaps(&i, &sq, &offset_lines);
            ensure(found, all_near(g, 3.0), || {
                format!("the offset lines are {g:?} out, expected 3 mm all round")
            });
        },
    );
    a.problems.extend(
        health(&mut s, &[m.work])
            .into_iter()
            .map(|p| format!("end: {p}")),
    );
    a.finish();
}

// ---------------------------------------------------------------------
// Without a sketch
// ---------------------------------------------------------------------

/// The commands of this part on an empty document, and on a document whose
/// sketch is finished: a clear refusal, nothing changed.
#[test]
fn audit_sketch_clipboard_commands_without_an_active_sketch() {
    let mut a = Audit::default();
    let calls = [
        ("edit.copy", json!({"entities": [1]}), "sketch"),
        ("edit.cut", json!({"entities": [1]}), "sketch"),
        ("edit.copy", json!({}), "none selected"),
        ("edit.paste", json!({}), "clipboard is empty"),
        (
            "edit.paste",
            json!({"offset": [1, 1]}),
            "clipboard is empty",
        ),
        ("sketch.break_link", json!({"entities": [1]}), "sketch"),
    ];
    for (name, args, needle) in &calls {
        let mut s = Session::new();
        a.refuse(&mut s, name, args.clone(), needle);
        a.expect(
            s.document.undo_depth() == 0 && s.document.features().is_empty(),
            || format!("{name} changed the empty document"),
        );
    }
    // The clipboard command works anywhere.
    let mut s = Session::new();
    let e = run(&mut s, "edit.clipboard", json!({}));
    a.expect(e["empty"] == true, || format!("clipboard: {e}"));
    // A sketch that is finished: nothing to copy from, nowhere to paste.
    let (mut s, m) = model();
    let poly = dimensioned_polyline(&mut s, m.work);
    let l = poly.lines[0];
    run(&mut s, "edit.copy", json!({"entities": poly.lines}));
    run(&mut s, "sketch.finish", json!({}));
    a.refuse(&mut s, "edit.copy", json!({"entities": [l]}), "sketch");
    a.refuse(&mut s, "edit.cut", json!({"entities": [l]}), "sketch");
    a.refuse(&mut s, "edit.paste", json!({}), "active sketch");
    a.refuse(
        &mut s,
        "sketch.break_link",
        json!({"entities": [l]}),
        "sketch",
    );
    // The clipboard travels to a new document but forgets where it came
    // from; the expression W/2 names a parameter the new document lacks, so
    // the pasted dimension keeps its value.
    run(&mut s, "document.new", json!({"name": "Other document"}));
    let c = run(&mut s, "edit.clipboard", json!({}));
    a.expect(
        c["empty"] == false && c["lines"] == 4 && c["source"].is_null() && c["cut"] == false,
        || format!("the clipboard in a new document: {c}"),
    );
    a.refuse(&mut s, "edit.paste", json!({}), "active sketch");
    let fresh = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    a.step_with(
        &mut s,
        "paste into a new document",
        "edit.paste",
        json!({"offset": [5, 5]}),
        &[fresh],
        |s, r, found| {
            ensure(found, r["pasted"] == 4, || format!("result: {r}"));
            ensure(
                found,
                r["notes"].to_string().contains("keeps its value"),
                || format!("notes: {}", r["notes"]),
            );
            let i = info(s, fresh);
            ensure(
                found,
                dimensions(&i) == 2 && i["solve"]["dof"].as_u64().is_some_and(|d| d > 0),
                || format!("{} dimensions", dimensions(&i)),
            );
        },
    );
    a.finish();
}

/// A linked offset follows its original when the original is moved with
/// `sketch.move`: every offset line stays at the offset distance, parallel
/// to its original (horizontal or vertical for a square).
#[test]
fn a_linked_offset_follows_a_moved_original_exactly() {
    let (mut s, m, sq, dim, children) = offset_model();
    let lines: Vec<u64> = {
        let i = info(&mut s, m.work);
        children
            .iter()
            .copied()
            .filter(|c| ent(&i, *c).is_some_and(|e| e["kind"] == "line"))
            .collect()
    };
    for delta in [[50.0, 0.0], [0.0, -30.0], [7.5, 12.25]] {
        let mv = run(
            &mut s,
            "sketch.move",
            json!({"entities": sq, "delta": delta}),
        );
        assert_eq!(mv["status"], "complete", "{mv}");
        let i = info(&mut s, m.work);
        assert_eq!(i["solve"]["status"], "Ok", "{}", i["solve"]);
        let g = gaps(&i, &sq, &lines);
        assert!(all_near(g, 2.0), "after {delta:?}: gaps {g:?}");
        for l in &lines {
            let e = ent(&i, *l).unwrap();
            let (a, b) = (&e["from"], &e["to"]);
            let dx = (b[0].as_f64().unwrap() - a[0].as_f64().unwrap()).abs();
            let dy = (b[1].as_f64().unwrap() - a[1].as_f64().unwrap()).abs();
            assert!(
                dx.min(dy) < 1e-6,
                "after {delta:?}: line {l} tilted ({dx}, {dy})"
            );
        }
    }
    let _ = dim;
}
