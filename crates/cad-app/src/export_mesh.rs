//! UTILITIES > MAKE > Export Mesh: the bodies as an STL, OBJ or 3MF file for
//! a slicer or other software.
//!
//! A tool dialog of the `crate::tool_dialog` contract over `io.export`: a
//! Bodies field (the selected bodies, else every visible body; clicks in the
//! viewport, the × and Clear All work as in every tool dialog), the
//! **Format** (STL binary or ASCII, OBJ, 3MF), the **Units** (mm, cm, in)
//! and the **Refinement** (Low, Medium, High, or Custom, which shows the
//! surface and normal deviation), and the number of triangles the result
//! has, counted again whenever a value changes (`io.export` with `dry_run`).
//! **OK** opens the native Save dialog with the format's extension and then
//! runs `io.export`; with native dialogs off (tests, scripted sessions) it
//! says so in the status bar and the dialog stays open.
//!
//! The dialog's values are the command's arguments (`format`, `units`,
//! `refinement`, `chord`, `angle`), so what the dialog does an agent does
//! with `io.export`.

use crate::app::CadApp;
use crate::selector::{BodyKind, Pending, Takes};
use crate::tool_dialog::table::ToolSpec;
use crate::tool_dialog::{Input, Item, Run};
use cad_api::{ApiError, Refinement};
use cad_io::{MeshFormat, MeshUnit};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The tool's name in the tool table (its command is `io.export`).
pub const TOOL: &str = "export.mesh";

/// The command the dialog runs.
pub const COMMAND: &str = "io.export";

/// The units the dialog offers (the command also knows metres).
const UNITS: [MeshUnit; 3] = [MeshUnit::Millimeter, MeshUnit::Centimeter, MeshUnit::Inch];

fn unit_label(u: MeshUnit) -> &'static str {
    match u {
        MeshUnit::Millimeter => "Millimeters",
        MeshUnit::Centimeter => "Centimeters",
        MeshUnit::Meter => "Meters",
        MeshUnit::Inch => "Inches",
    }
}

/// The tool: a Bodies field and the values, running on OK.
pub fn spec() -> ToolSpec {
    let (chord, angle) = Refinement::Medium.tolerance();
    ToolSpec {
        command: COMMAND,
        title: "Export Mesh",
        inputs: vec![Input::many(
            "bodies",
            "Bodies",
            Takes::Bodies(BodyKind::All),
            "select the bodies to export",
        )],
        values: vec![
            ("format", "Format", MeshFormat::StlBinary.name().to_string()),
            ("units", "Units", MeshUnit::Millimeter.short().to_string()),
            (
                "refinement",
                "Refinement",
                Refinement::Medium.name().to_string(),
            ),
            ("chord", "Surface Deviation (mm)", number(chord)),
            ("angle", "Normal Deviation (°)", number(angle)),
        ],
        flags: Vec::new(),
        run: Run::OnOk,
        moves: false,
    }
}

/// Starts the dialog (UTILITIES > MAKE > Export Mesh).
pub fn start(app: &mut CadApp) {
    crate::tool_dialog::start(app, TOOL);
}

/// A number as the dialog's boxes show it.
fn number(v: f64) -> String {
    format!("{v}")
}

/// Is the dialog's tool `p` the Export Mesh one?
pub fn is_export(p: &Pending) -> bool {
    p.command == COMMAND
}

/// The text of value `key` of the dialog.
fn value<'a>(p: &'a Pending, key: &str) -> &'a str {
    p.fields
        .iter()
        .find(|f| f.0 == key)
        .map_or("", |f| f.2.as_str())
}

/// The refinement the dialog is set to.
fn refinement(p: &Pending) -> Refinement {
    Refinement::parse(value(p, "refinement")).unwrap_or(Refinement::Medium)
}

/// With the selection in, an empty Bodies field holds every visible body
/// (the selected ones when there are any).
pub fn after_prefill(app: &CadApp, p: &mut Pending) {
    if !is_export(p) || !p.inputs[0].held.is_empty() {
        return;
    }
    let doc = &app.session.document;
    p.inputs[0].held = doc
        .bodies()
        .keys()
        .filter(|b| !doc.is_body_hidden(**b))
        .map(|b| Item::Body(*b))
        .collect();
}

/// The values a preset stands for are in the boxes, so Custom starts from
/// the preset that was set last.
pub fn sync(p: &mut Pending) {
    if !is_export(p) {
        return;
    }
    let r = refinement(p);
    if r == Refinement::Custom {
        return;
    }
    let (chord, angle) = r.tolerance();
    for (key, _, v) in &mut p.fields {
        match *key {
            "chord" => *v = number(chord),
            "angle" => *v = number(angle),
            _ => {}
        }
    }
}

/// The values not shown now: the deviations belong to Custom.
pub fn hidden_values(p: &Pending) -> &'static [&'static str] {
    if is_export(p) && refinement(p) != Refinement::Custom {
        &["chord", "angle"]
    } else {
        &[]
    }
}

/// What a value of the dialog is chosen from (value, label), if it is
/// chosen rather than typed.
pub fn choices(key: &str) -> Option<Vec<(&'static str, &'static str)>> {
    Some(match key {
        "format" => MeshFormat::ALL
            .iter()
            .map(|f| (f.name(), f.label()))
            .collect(),
        "units" => UNITS.iter().map(|u| (u.short(), unit_label(*u))).collect(),
        "refinement" => Refinement::ALL
            .iter()
            .map(|r| (r.name(), r.label()))
            .collect(),
        _ => return None,
    })
}

/// The command's arguments for the dialog's values: the deviations only
/// with Custom, and as the plain numbers (mm, degrees) the boxes say.
fn sanitize(mut args: Value) -> Result<Value, String> {
    let custom = args["refinement"] == Refinement::Custom.name();
    for (key, label) in [
        ("chord", "Surface Deviation"),
        ("angle", "Normal Deviation"),
    ] {
        if !custom {
            if let Value::Object(m) = &mut args {
                m.remove(key);
            }
            continue;
        }
        let Some(text) = args.get(key).and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        match text.trim().parse::<f64>() {
            Ok(v) if v.is_finite() => args[key] = json!(v),
            _ => return Err(format!("{label}: '{text}' is not a number")),
        }
    }
    Ok(args)
}

/// What the triangle count line says.
pub type Count = Result<usize, String>;

/// How many triangles the export would have, counted again when a value or
/// the model changes (not while a box has the keyboard, so typing a number
/// does not tessellate at every key). `None` while no body is held.
pub fn count(app: &mut CadApp, ctx: &egui::Context, p: &Pending) -> Option<Count> {
    if !is_export(p) || p.inputs[0].held.is_empty() {
        return None;
    }
    let args = match sanitize(crate::tool_dialog::args_of(app, p).1) {
        Ok(a) => a,
        Err(e) => return Some(Err(e)),
    };
    let key = format!("{}|{args}", app.session.revision);
    let id = egui::Id::new("export_mesh_count");
    let cached: Option<(String, Count)> = ctx.data_mut(|d| d.get_temp(id));
    let typing = ctx.memory(|m| m.focused().is_some());
    if let Some((k, r)) = cached
        && (k == key || typing)
    {
        return Some(r);
    }
    let mut dry = args;
    dry["dry_run"] = json!(true);
    let r = cad_api::execute(&mut app.session, COMMAND, &dry)
        .map_err(|e| e.to_string())
        .map(|v| v["triangles"].as_u64().unwrap_or(0) as usize);
    ctx.data_mut(|d| d.insert_temp(id, (key, r.clone())));
    Some(r)
}

/// 12480 as "12,480".
pub fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The line under the values: the triangles of the result.
pub fn show_count(ui: &mut egui::Ui, count: &Option<Count>) {
    match count {
        Some(Ok(n)) => {
            let r = ui.label(format!("Triangles: {}", grouped(*n)));
            crate::ui::mark(ui, ("export_mesh", "triangles"), r.rect);
        }
        Some(Err(e)) => {
            ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e.as_str());
        }
        None => {}
    }
}

/// The file the user saves to: the format's extension, a name from the
/// design.
fn default_name(app: &CadApp, format: MeshFormat) -> String {
    let stem = app
        .session
        .path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.session.document.name().to_string());
    let stem = if stem.trim().is_empty() {
        "model".to_string()
    } else {
        stem
    };
    format!("{stem}.{}", format.extension())
}

#[cfg(test)]
thread_local! {
    /// The path a test "types" into the Save dialog, for the next OK.
    pub(crate) static TEST_PATH: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// The Save dialog of the format. `Err` says why there is no file: the
/// application may not open dialogs, or none was chosen.
fn choose_path(app: &mut CadApp, format: MeshFormat) -> Result<PathBuf, ApiError> {
    #[cfg(test)]
    if let Some(p) = TEST_PATH.with(|c| c.borrow_mut().take()) {
        return Ok(p);
    }
    if !app.native_dialog_allowed("Export Mesh") {
        return Err(ApiError::State(
            "file dialogs are off in this session".into(),
        ));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let name = default_name(app, format);
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Export Mesh")
            .add_filter(format.label(), &[format.extension()])
            .set_file_name(name)
            .save_file()
        {
            return Ok(path);
        }
    }
    Err(ApiError::State("no file chosen".into()))
}

/// OK: the Save dialog, then `io.export` with the dialog's values.
pub fn run(app: &mut CadApp, args: Value) -> Result<Value, ApiError> {
    let mut args = sanitize(args).map_err(ApiError::InvalidParam)?;
    let format = args
        .get("format")
        .and_then(Value::as_str)
        .and_then(MeshFormat::parse)
        .unwrap_or_default();
    let mut path = choose_path(app, format)?;
    // The file has the extension of its format whatever was typed.
    let ext_ok = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(format.extension()));
    if !ext_ok {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{}", format.extension()));
        path = PathBuf::from(name);
    }
    args["path"] = json!(path.display().to_string());
    app.run(COMMAND, args)
}

/// What the status bar says once the file is written.
pub fn after_ok(app: &mut CadApp, v: &Value) {
    let format = v["format"]
        .as_str()
        .and_then(MeshFormat::parse)
        .map_or("mesh", |f| f.label());
    app.status = format!(
        "Export Mesh: {} triangles of {} bod{} written to {} ({format}, {})",
        grouped(v["triangles"].as_u64().unwrap_or(0) as usize),
        v["bodies"],
        if v["bodies"] == 1 { "y" } else { "ies" },
        v["path"].as_str().unwrap_or("the file"),
        v["units"].as_str().unwrap_or("mm"),
    );
}

#[cfg(test)]
mod tests;
