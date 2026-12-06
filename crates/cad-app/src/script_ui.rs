//! UTILITIES > ADD-INS > Scripts and Add-Ins: a script window. A script is
//! a list of commands, one per line as `name {json}` (the same commands the
//! command search, the dialogs and the MCP bridge run); `script.run` runs
//! it and the window shows how far it got.

use crate::app::CadApp;
use serde_json::{Value, json};

/// The script window.
#[derive(Clone, Debug, Default)]
pub struct ScriptWindow {
    /// The script being edited.
    pub text: String,
    /// What the last run said.
    pub output: Vec<String>,
}

const EXAMPLE: &str = "# One command per line: name {json arguments}\n\
model.box {\"corner\": [0, 0, 0], \"size\": [40, 20, 10]}\n\
model.cylinder {\"base\": [20, 10, 10], \"radius\": 4, \"height\": 6}\n";

/// Opens the window (an example script when it is new).
pub fn open(app: &mut CadApp) {
    if app.script_window.is_none() {
        app.script_window = Some(ScriptWindow {
            text: EXAMPLE.into(),
            output: Vec::new(),
        });
    }
}

/// Runs the window's script and records the outcome.
pub fn run(app: &mut CadApp) {
    let Some(text) = app.script_window.as_ref().map(|w| w.text.clone()) else {
        return;
    };
    let lines = match app.run("script.run", json!({"text": text})) {
        Ok(v) => summary(&v),
        Err(e) => vec![format!("Error: {e}")],
    };
    if let Some(w) = &mut app.script_window {
        w.output = lines;
    }
}

fn summary(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for r in v["results"].as_array().into_iter().flatten() {
        let name = r["command"].as_str().unwrap_or("?");
        let what = r["result"]["feature"]["name"]
            .as_str()
            .map(|f| format!(": {f}"))
            .unwrap_or_default();
        out.push(format!("✔ {name}{what}"));
    }
    if let Some(f) = v.get("failed") {
        out.push(format!(
            "✖ step {} {}: {}",
            f["step"],
            f["command"].as_str().unwrap_or("?"),
            f["error"].as_str().unwrap_or("")
        ));
    } else {
        out.push(format!("Ran {} commands", v["ran"]));
    }
    out
}

/// Draws the window while it is open.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut w) = app.script_window.take() else {
        return;
    };
    let mut open = true;
    let mut run_now = false;
    let mut load = false;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Scripts, "script_window");
    egui::Window::new("Scripts and Add-Ins")
        .id(egui::Id::new("script_window"))
        .open(&mut open)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(460.0)
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(
                    "Commands in order, one per line: name {json arguments}. Agents drive the \
                     same commands through the MCP bridge.",
                )
                .weak(),
            );
            ui.add(
                egui::TextEdit::multiline(&mut w.text)
                    .code_editor()
                    .desired_rows(10)
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                let r = ui.button("Run");
                crate::ui::mark(ui, ("script_window", "run"), r.rect);
                run_now = r.clicked();
                load = ui.button("Open Script…").clicked();
            });
            if !w.output.is_empty() {
                ui.separator();
                for line in &w.output {
                    ui.label(line);
                }
            }
        });
    if open {
        app.script_window = Some(w);
    }
    if load
        && app.native_dialog_allowed("Open Script")
        && let Some(p) = rfd::FileDialog::new()
            .add_filter("Script", &["txt", "json", "cadscript"])
            .pick_file()
        && let Ok(text) = std::fs::read_to_string(&p)
        && let Some(w) = &mut app.script_window
    {
        w.text = text;
    }
    if run_now {
        run(app);
    }
}

#[cfg(test)]
mod tests {
    use crate::headless::{new_app, pointer_button, pointer_move};
    use crate::ui::marked;

    #[test]
    fn the_script_window_runs_its_commands_and_reports() {
        let (mut h, mut app) = new_app(1.0);
        crate::dialogs::run_named(&mut app, "script.run");
        h.settle(&mut app, 3);
        assert!(app.script_window.is_some());
        let at = marked(&h.ctx, ("script_window", "run")).expect("a Run button");
        h.app_frame_with(&mut app, vec![pointer_move(at.center().x, at.center().y)]);
        h.app_frame_with(
            &mut app,
            vec![pointer_button(at.center().x, at.center().y, true)],
        );
        h.app_frame_with(
            &mut app,
            vec![pointer_button(at.center().x, at.center().y, false)],
        );
        h.settle(&mut app, 2);
        // The example makes a box and a cylinder.
        assert_eq!(app.session.document.bodies().len(), 2);
        let out = &app.script_window.as_ref().unwrap().output;
        assert!(out.iter().any(|l| l.contains("Ran 2")), "{out:?}");
        // A broken line is reported with its step.
        app.script_window.as_mut().unwrap().text = "model.box {not json}".into();
        super::run(&mut app);
        let out = &app.script_window.as_ref().unwrap().output;
        assert!(out[0].contains("line 1"), "{out:?}");
    }
}
