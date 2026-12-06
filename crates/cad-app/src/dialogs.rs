//! Feature dialogs with live preview, the parameters table, generic
//! command forms and the spacebar command palette.

use crate::app::{CadApp, PlanePick};
use crate::pick::Hit;
use cad_api::{CommandSpec, Context, Session, body_id_to_string, matching_commands};
use cad_doc::{
    BodyId, Direction, FeatureId, FeatureKind, Operation, PlaneFeature, PrimitiveFeature,
    TransformFeature,
};
use cad_math::DVec2;
use serde_json::{Value, json};

/// One row of the parameters table, from `parameter.list`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamRow {
    /// Name.
    pub name: String,
    /// Expression (for a model parameter its bound expression, or its value
    /// with the unit).
    pub expression: String,
    /// Value with its unit, as shown.
    pub value: String,
    /// Unit (`mm`, `deg`, or empty).
    pub unit: String,
    /// Comment (user parameters).
    pub comment: String,
    /// Why the expression cannot be evaluated.
    pub error: Option<String>,
    /// Name of the sketch of a model parameter.
    pub sketch: String,
    /// A driven dimension (its value is a measurement).
    pub driven: bool,
}

impl ParamRow {
    fn of(v: &Value) -> Self {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        Self {
            name: text("name"),
            expression: match &v["expression"] {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            },
            value: text("display"),
            unit: if v["display_unit"].is_string() {
                text("display_unit")
            } else {
                text("unit")
            },
            comment: text("comment"),
            error: v["error"].as_str().map(str::to_string),
            sketch: text("sketch_name"),
            driven: v["driven"] == true,
        }
    }
}

/// The user and the model parameters of `parameter.list`.
pub fn param_rows(app: &mut CadApp) -> (Vec<ParamRow>, Vec<ParamRow>) {
    let list = cad_api::execute(&mut app.session, "parameter.list", &json!({}))
        .map(|v| v["parameters"].as_array().cloned().unwrap_or_default())
        .unwrap_or_default();
    let (model, user): (Vec<&Value>, Vec<&Value>) = list.iter().partition(|p| p["kind"] == "model");
    (
        user.into_iter().map(ParamRow::of).collect(),
        model.into_iter().map(ParamRow::of).collect(),
    )
}

/// What a model parameter's expression field sends to `parameter.set`: a
/// plain number, or a number with the dimension's own unit, sets the value
/// (`50`, `50 mm`, `30 deg`); anything else binds the expression.
#[cfg(test)]
pub fn model_value(text: &str, unit: &str) -> Value {
    let t = text.trim();
    let number = t
        .strip_suffix(unit)
        .filter(|_| !unit.is_empty())
        .unwrap_or(t)
        .trim();
    match number.parse::<f64>() {
        Ok(v) if v.is_finite() => json!(v),
        _ => json!(t),
    }
}

/// Kinds of editable fields.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    /// Expression (string or number).
    Expr,
    /// Plain text (a list, a name): sent as typed.
    Text,
    /// Extrude direction.
    Direction,
    /// Boolean operation.
    Operation,
    /// Boolean flag.
    Bool,
    /// Two numbers.
    Vec2,
    /// Three numbers.
    Vec3,
    /// Three expressions.
    Size3,
    /// A plain number with its unit (degrees, percent); sent as a number.
    Number(&'static str),
    /// A mesh body of the document, chosen from a list (sent as
    /// `targets`).
    MeshBody,
    /// A solid body that exists before the feature, chosen from a list
    /// (sent as its id): Combine's target.
    Body,
    /// Solid bodies that exist before the feature, ticked in a list (the
    /// value is their ids, comma-separated; sent as a list): Combine's
    /// tools.
    Bodies,
    /// One of a few named choices.
    Choice(&'static [&'static str]),
    /// Draft's pull direction: an origin plane chosen from a list, or a
    /// plane or planar face picked in the viewport (Select).
    PullDirection,
}

/// One editable field of a feature.
#[derive(Clone, Debug)]
pub struct Field {
    /// Key in the `feature.edit` changes object.
    pub key: &'static str,
    /// Label.
    pub label: &'static str,
    /// Kind.
    pub kind: FieldKind,
    /// Text value (expressions, vectors as comma-separated).
    pub value: String,
    /// Flag value.
    pub flag: bool,
}

/// An open dialog.
#[derive(Clone, Debug)]
pub enum Dialog {
    /// Change between parametric, direct and suspended history capture.
    ModelingMode,
    /// Editing a feature (created by this dialog when `created`).
    FeatureEdit {
        /// Feature.
        id: FeatureId,
        /// Fields.
        fields: Vec<Field>,
        /// Created by this dialog (cancel deletes it).
        created: bool,
        /// Undo depth before the dialog's edits.
        undo_depth: usize,
        /// Profile picking active (extrude/revolve): clicks inside the
        /// sketch's profiles add or remove them.
        picking_profiles: bool,
        /// No profile is picked: the feature is suppressed until one is
        /// (a profile is pre-selected only when the sketch has exactly
        /// one), and OK waits for it. The same for a selection field whose
        /// last face or edge was clicked away.
        awaiting_profiles: bool,
        /// Error from the last apply.
        error: Option<String>,
        /// The selection fields (`crate::selector`): edges, faces, planes.
        selectors: Vec<crate::selector::Selector>,
        /// The field taking the viewport's clicks.
        active: Option<usize>,
        /// The selection fields emptied with their × (or their last pick
        /// clicked away): they show Select while the feature waits.
        cleared: Vec<&'static str>,
        /// The tool run the dialog came from (`crate::tool_dialog`): the
        /// fields the feature cannot change by itself, which run the tool's
        /// command again when they change.
        tool: Option<Box<crate::tool_dialog::ToolRun>>,
    },
    /// A tool dialog whose feature does not exist yet: its fields wait to
    /// be filled (`crate::tool_dialog`), or for OK when the tool runs on OK.
    Pending(Box<crate::selector::Pending>),
    /// The parameters table: user parameters, then the model parameters
    /// (every sketch dimension), as `parameter.list` gives them.
    Parameters {
        /// User parameters.
        rows: Vec<ParamRow>,
        /// Model parameters.
        model: Vec<ParamRow>,
        /// The rows need reading again from `parameter.list`.
        stale: bool,
        /// New parameter name.
        new_name: String,
        /// New parameter expression.
        new_expr: String,
        /// A parameter being renamed: its name and the new name typed.
        rename: Option<(String, String)>,
        /// Error of the last change.
        error: Option<String>,
    },
    /// Renaming a feature or body.
    Rename {
        /// Feature.
        feature: Option<FeatureId>,
        /// Body.
        body: Option<BodyId>,
        /// Text.
        text: String,
    },
    /// Generic parameter form for a command.
    CommandForm {
        /// Command.
        spec: &'static CommandSpec,
        /// Values by parameter name.
        values: Vec<(String, String)>,
        /// Error.
        error: Option<String>,
    },
    /// Keyboard shortcuts.
    Shortcuts,
    /// About.
    About,
    /// Delete asks before deleting features that others depend on: what
    /// `edit.delete` said, and whether it ran on the SURFACE tab.
    ConfirmDelete {
        /// The question (the features and their dependents).
        message: String,
        /// The SURFACE tab's Delete.
        surface: bool,
    },
    /// A dialog of the library: Save, Save Version, Save As Latest,
    /// Promote, Milestone, Move / Copy To ([`crate::data_panel::dialogs`]).
    Library(Box<crate::data_panel::dialogs::LibraryDialog>),
    /// Edit > Preferences.
    Preferences {
        /// The page shown.
        page: PrefsPage,
        /// Name of a hub to add.
        hub_name: String,
        /// Folder of a hub to add.
        hub_path: String,
        /// The Add Google Drive form, when open.
        drive: Option<crate::data_panel::DriveForm>,
        /// Error of the last change.
        error: Option<String>,
        /// The marking menu wedge being assigned (General page).
        slot: Option<usize>,
        /// Filter of the commands offered for that wedge.
        slot_filter: String,
    },
}

/// Pages of Edit > Preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefsPage {
    /// General preferences.
    General,
    /// Theme presets and toolbar docking.
    Appearance,
    /// The library hubs.
    Library,
}

/// The dialog fields of a deformation.
fn deform_fields(d: &cad_doc::Deformation, fields: &mut Vec<Field>) {
    use cad_doc::Deformation as D;
    match d {
        D::Bend { angle, length, .. }
        | D::Twist { angle, length, .. }
        | D::Shear { angle, length, .. } => {
            fields.push(expr_field("angle", "Angle", angle));
            fields.push(expr_field("length", "Length", length));
        }
        D::Taper { scale, length, .. } => {
            fields.push(expr_field("scale", "End scale", scale));
            fields.push(expr_field("length", "Length", length));
        }
        D::Lattice { .. } => {}
    }
}

/// The dialog fields of the generator primitives.
fn primitive_fields(p: &PrimitiveFeature, fields: &mut Vec<Field>) {
    match p {
        PrimitiveFeature::Box { .. } | PrimitiveFeature::Cylinder { .. } => {}
        PrimitiveFeature::Sphere { radius, .. } => {
            fields.push(expr_field("radius", "Radius", radius))
        }
        PrimitiveFeature::Torus { major, minor, .. } => {
            fields.push(expr_field("major", "Major radius", major));
            fields.push(expr_field("minor", "Minor radius", minor));
        }
        PrimitiveFeature::Coil {
            diameter,
            pitch,
            turns,
            section,
            ..
        } => {
            fields.push(expr_field("diameter", "Diameter", diameter));
            fields.push(expr_field("pitch", "Pitch", pitch));
            fields.push(expr_field("turns", "Revolutions", turns));
            fields.push(expr_field("section", "Section size", section));
        }
        PrimitiveFeature::SpurGear {
            module,
            teeth,
            pressure_angle,
            thickness,
            bore,
            ..
        } => {
            fields.push(expr_field("module", "Module", module));
            fields.push(expr_field("teeth", "Number of teeth", teeth));
            fields.push(expr_field(
                "pressure_angle",
                "Pressure angle",
                pressure_angle,
            ));
            fields.push(expr_field("thickness", "Gear thickness", thickness));
            fields.push(expr_field("bore", "Bore diameter", bore));
        }
        PrimitiveFeature::Fastener {
            kind, size, length, ..
        } => {
            fields.push(choice_field(
                "size",
                "Size",
                &[
                    "M3", "M4", "M5", "M6", "M8", "M10", "M12", "M16", "M20", "M24",
                ],
                size,
            ));
            if *kind == cad_doc::FastenerKind::Bolt {
                fields.push(expr_field("length", "Length", length));
            }
        }
    }
}

/// The dialog of a Hole, in the specified order.
fn hole_fields(h: &cad_doc::HoleFeature, fields: &mut Vec<Field>) {
    use cad_doc::HoleHeadDef as H;
    let flag = |key: &'static str, label: &'static str, on: bool| Field {
        key,
        label,
        kind: FieldKind::Bool,
        value: String::new(),
        flag: on,
    };
    fields.push(choice_field(
        "extent",
        "Extents",
        &["distance", "through"],
        if h.depth.is_some() {
            "distance"
        } else {
            "through"
        },
    ));
    fields.push(flag("flip", "Flip Direction", h.flip));
    fields.push(choice_field(
        "type",
        "Hole Type",
        &["simple", "counterbore", "countersink"],
        match h.head {
            H::Simple => "simple",
            H::Counterbore { .. } => "counterbore",
            H::Countersink { .. } => "countersink",
        },
    ));
    fields.push(choice_field(
        "tap",
        "Tapped (thread)",
        &[
            "none", "M3", "M4", "M5", "M6", "M8", "M10", "M12", "M16", "M20", "M24",
        ],
        h.tap.as_deref().unwrap_or("none"),
    ));
    fields.push(choice_field(
        "drill_point",
        "Drill Point",
        &["angle", "flat"],
        if h.tip_angle.is_some() {
            "angle"
        } else {
            "flat"
        },
    ));
    if h.tap.is_none() {
        fields.push(expr_field("diameter", "Diameter", &h.diameter));
    }
    if let Some(d) = &h.depth {
        fields.push(expr_field("depth", "Depth", d));
    }
    if let Some(a) = &h.tip_angle {
        fields.push(expr_field("tip_angle", "Tip Angle", a));
    }
    match &h.head {
        H::Simple => {}
        H::Counterbore { diameter, depth } => {
            fields.push(expr_field(
                "cbore_diameter",
                "Counterbore Diameter",
                diameter,
            ));
            fields.push(expr_field("cbore_depth", "Counterbore Depth", depth));
        }
        H::Countersink { diameter, angle } => {
            fields.push(expr_field("csk_diameter", "Countersink Diameter", diameter));
            fields.push(expr_field("csk_angle", "Countersink Angle", angle));
        }
    }
}

/// Draft from faces, the way the dialog reads a selection: a planar
/// face square to the others is the pull direction, the others are
/// drafted; with none, the origin plane square to the faces.
pub(crate) fn draft_args_for(
    app: &CadApp,
    selected: &[cad_api::FaceRef],
) -> Option<serde_json::Value> {
    let normal = |f: &cad_api::FaceRef| -> Option<cad_math::Vec3> {
        let body = app.session.document.body(f.body)?;
        let fid = body.face_by_name(f.name)?;
        let face = &body.faces[fid];
        match &face.surface {
            cad_geom::Surface::Plane(p) => Some(if face.same_sense {
                p.frame.z
            } else {
                -p.frame.z
            }),
            cad_geom::Surface::Cylinder(c) => Some(c.frame.z.cross(c.frame.x)),
            _ => None,
        }
    };
    let refs = |faces: &[&cad_api::FaceRef]| -> Vec<String> {
        faces
            .iter()
            .map(|f| {
                format!(
                    "{}/{}",
                    cad_api::body_id_to_string(f.body),
                    cad_api::name_to_string(f.name)
                )
            })
            .collect()
    };
    let faces: Vec<&cad_api::FaceRef> = selected.iter().collect();
    // A planar face square to every other one: the neutral plane, when
    // only one face is (two side walls at a corner are square to each
    // other: neither is the pull direction, both are drafted).
    let mut candidates = Vec::new();
    if faces.len() >= 2 {
        for (i, f) in faces.iter().enumerate() {
            let Some(n) = normal(f) else { continue };
            let planar = app
                .session
                .document
                .body(f.body)
                .and_then(|b| {
                    b.face_by_name(f.name)
                        .map(|id| b.faces[id].surface.as_plane())
                })
                .flatten()
                .is_some();
            let rest: Vec<&cad_api::FaceRef> = faces
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, f)| *f)
                .collect();
            let square = rest
                .iter()
                .all(|o| normal(o).is_some_and(|m| m.dot(n).abs() < 1e-6));
            if planar && square {
                candidates.push((rest, *f));
            }
        }
    }
    if let [(rest, f)] = &candidates[..] {
        return Some(json!({
            "angle": "3 deg",
            "faces": refs(rest),
            "neutral": {"face": refs(&[*f])[0]},
        }));
    }
    // The origin plane most square to the faces (XY first).
    let normals: Vec<cad_math::Vec3> = faces.iter().filter_map(|f| normal(f)).collect();
    if normals.is_empty() {
        return None;
    }
    let plane = [
        ("XY", cad_math::Vec3::Z),
        ("XZ", cad_math::Vec3::Y),
        ("YZ", cad_math::Vec3::X),
    ]
    .into_iter()
    .min_by(|a, b| {
        let worst = |d: cad_math::Vec3| normals.iter().map(|n| n.dot(d).abs()).fold(0.0, f64::max);
        worst(a.1).total_cmp(&worst(b.1))
    })?;
    Some(json!({"angle": "3 deg", "faces": refs(&faces), "neutral": plane.0}))
}

/// How the Draft dialog shows a pull direction: the origin plane's name,
/// "plane" for a construction plane, "face" for a planar face.
pub fn pull_label(p: &cad_doc::PlaneRef) -> String {
    use cad_doc::PlaneRef;
    match p {
        PlaneRef::XY => "XY".into(),
        PlaneRef::ZX => "XZ".into(),
        PlaneRef::YZ => "YZ".into(),
        PlaneRef::Plane(_) => "plane".into(),
        PlaneRef::Face { .. } => "face".into(),
    }
}

/// The dialog fields of Offset Face, Shell, Draft, Replace Face and Split
/// Face.
fn face_edit_fields(
    doc: &cad_doc::Document,
    fe: &cad_doc::FaceEditFeature,
    fields: &mut Vec<Field>,
) {
    use cad_doc::{FaceEditKind as K, GeomRef};
    match &fe.kind {
        K::Offset { distance } => fields.push(expr_field("distance", "Distance", distance)),
        K::Shell { thickness, outside } => {
            fields.push(expr_field("thickness", "Inside Thickness", thickness));
            fields.push(choice_field(
                "direction",
                "Direction",
                &["inside", "outside"],
                if *outside { "outside" } else { "inside" },
            ));
        }
        K::Draft {
            angle,
            neutral,
            flip,
        } => {
            fields.push(expr_field("angle", "Angle", angle));
            // Pull Direction: always shown, an origin plane from
            // the list or a plane or face picked in the viewport.
            let shown = match neutral {
                GeomRef::Plane(p) => pull_label(p),
                GeomRef::Face { .. } => "face".to_string(),
                _ => "picked".to_string(),
            };
            fields.push(Field {
                key: "neutral",
                label: "Pull Direction",
                kind: FieldKind::PullDirection,
                value: shown,
                flag: false,
            });
            fields.push(Field {
                key: "flip",
                label: "Flip Pull Direction",
                kind: FieldKind::Bool,
                value: String::new(),
                flag: *flip,
            });
        }
        K::Silhouette { view } => {
            if let GeomRef::Axis(i) = view {
                fields.push(choice_field(
                    "direction",
                    "View Direction",
                    &["X", "Y", "Z"],
                    ["X", "Y", "Z"][(*i as usize).min(2)],
                ));
            }
        }
        K::Emboss { depth, deboss, .. } => {
            fields.push(choice_field(
                "type",
                "Type",
                &["emboss", "deboss"],
                if *deboss { "deboss" } else { "emboss" },
            ));
            fields.push(expr_field("depth", "Depth", depth));
        }
        K::Split {
            tool,
            offset,
            angle,
        } => {
            fields.push(expr_field(
                "offset",
                "Offset",
                offset.as_deref().unwrap_or("0 mm"),
            ));
            // An angle turns the cut about a line tool.
            if split_tool_is_line(doc, tool) {
                fields.push(expr_field(
                    "angle",
                    "Angle",
                    angle.as_deref().unwrap_or("0 deg"),
                ));
            }
        }
        K::Replace { .. } => {}
    }
}

/// Is the splitting tool of a Split Face a line (an axis, a straight edge,
/// a sketch line), which the cut turns about by its Angle? A construction
/// plane is not, though it is referred to as a construction feature too.
fn split_tool_is_line(doc: &cad_doc::Document, tool: &cad_doc::GeomRef) -> bool {
    use cad_doc::GeomRef;
    match tool {
        GeomRef::Plane(_) | GeomRef::Face { .. } => false,
        GeomRef::Construction(id) => matches!(
            doc.feature(*id).map(|f| &f.kind),
            Some(FeatureKind::Axis(_))
        ),
        _ => true,
    }
}

/// The joint types in the dialog, by command name.
const JOINT_TYPES: &[&str] = &[
    "rigid",
    "revolute",
    "slider",
    "cylindrical",
    "pin_slot",
    "planar",
    "ball",
];

/// The dialog fields of a joint: its type, then the values its type moves.
fn joint_fields(j: &cad_doc::JointFeature, fields: &mut Vec<Field>) {
    use cad_doc::JointType as T;
    let name = JOINT_TYPES[j.kind as usize];
    fields.push(choice_field("type", "Motion Type", JOINT_TYPES, name));
    let turns = !matches!(j.kind, T::Slider);
    let slides = matches!(j.kind, T::Slider | T::Cylindrical | T::PinSlot | T::Planar);
    if turns {
        fields.push(expr_field("angle", "Angle", &j.angle));
    }
    if j.kind == T::Ball {
        fields.push(expr_field("angle2", "Pitch", &j.angle2));
    }
    if slides {
        fields.push(expr_field("slide", "Distance", &j.slide));
    }
    if j.kind == T::Planar {
        fields.push(expr_field("slide2", "Distance 2", &j.slide2));
    }
    if !j.as_built {
        fields.push(expr_field("offset", "Offset Z", &j.offset));
        fields.push(Field {
            key: "flip",
            label: "Flip",
            kind: FieldKind::Bool,
            value: String::new(),
            flag: j.flip,
        });
    }
    if j.kind != T::Rigid {
        fields.push(Field {
            key: "limits",
            label: "Limits (min, max)",
            kind: FieldKind::Text,
            value: j
                .limits
                .as_ref()
                .map(|[a, b]| format!("{a}, {b}"))
                .unwrap_or_default(),
            flag: false,
        });
    }
}

/// The dialog fields of a Canvas or Decal.
fn image_fields(im: &cad_doc::ImageFeature, fields: &mut Vec<Field>) {
    let flag = |key: &'static str, label: &'static str, on: bool| Field {
        key,
        label,
        kind: FieldKind::Bool,
        value: String::new(),
        flag: on,
    };
    fields.push(expr_field("width", "Width", &im.width));
    fields.push(expr_field("offset_x", "Offset X", &im.offset[0]));
    fields.push(expr_field("offset_y", "Offset Y", &im.offset[1]));
    fields.push(expr_field("angle", "Angle", &im.angle));
    fields.push(Field {
        key: "opacity_percent",
        label: "Opacity",
        kind: FieldKind::Number("%"),
        value: trim(im.opacity * 100.0),
        flag: false,
    });
    fields.push(flag("flip", "Flip Horizontal", im.flip));
    if im.kind == cad_doc::ImageKind::Canvas {
        fields.push(flag("through", "Display Through", im.through));
    }
}

/// The dialog fields of Ruled, Extend, Trim, Untrim and Fill.
fn surface_edit_fields(se: &cad_doc::SurfaceEditFeature, fields: &mut Vec<Field>) {
    use cad_doc::{GeomRef, SurfaceEditKind as K};
    match &se.kind {
        K::Ruled {
            distance,
            mode,
            direction,
        } => {
            fields.push(expr_field("distance", "Distance", distance));
            // Direction needs a picked direction; offer it once there is one.
            let modes: &[&str] = if direction.is_some() {
                &["normal", "tangent", "direction"]
            } else {
                &["normal", "tangent"]
            };
            fields.push(choice_field("type", "Type", modes, mode));
            if let Some(GeomRef::Axis(i)) = direction {
                fields.push(choice_field(
                    "direction",
                    "Direction",
                    &["X", "Y", "Z"],
                    ["X", "Y", "Z"][(*i as usize).min(2)],
                ));
            }
        }
        K::Extend { distance, tangent } => {
            fields.push(expr_field("distance", "Distance", distance));
            fields.push(choice_field(
                "type",
                "Extend Type",
                &["tangent", "perpendicular"],
                if *tangent { "tangent" } else { "perpendicular" },
            ));
        }
        K::Trim { flip, .. } => fields.push(Field {
            key: "flip",
            label: "Keep Other Side",
            kind: FieldKind::Bool,
            value: String::new(),
            flag: *flip,
        }),
        K::Untrim | K::Fill | K::DeleteFaces => {}
    }
}

/// The dialog fields of a SURFACE tab feature.
fn surface_fields(sf: &cad_doc::SurfaceFeature, fields: &mut Vec<Field>) {
    use cad_doc::SurfaceFeature as S;
    let flag = |key: &'static str, label: &'static str, on: bool| Field {
        key,
        label,
        kind: FieldKind::Bool,
        value: String::new(),
        flag: on,
    };
    match sf {
        S::Extrude {
            distance,
            direction,
            ..
        } => {
            fields.push(expr_field("distance", "Distance", distance));
            fields.push(Field {
                key: "direction",
                label: "Direction",
                kind: FieldKind::Direction,
                value: dir_str(*direction).into(),
                flag: false,
            });
        }
        S::Revolve {
            angle,
            axis_origin,
            axis_dir,
            ..
        } => {
            fields.push(expr_field("angle", "Angle", angle));
            fields.push(Field {
                key: "axis_origin",
                label: "Axis point",
                kind: FieldKind::Vec2,
                value: v2(*axis_origin),
                flag: false,
            });
            fields.push(Field {
                key: "axis_dir",
                label: "Axis direction",
                kind: FieldKind::Vec2,
                value: v2(*axis_dir),
                flag: false,
            });
        }
        S::Loft { solid, .. } => fields.push(flag("solid", "Solid (cap the ends)", *solid)),
        S::Sweep {
            twist,
            scale,
            orientation,
            ..
        } => {
            fields.push(choice_field(
                "orientation",
                "Orientation",
                &["perpendicular", "parallel"],
                match orientation {
                    cad_doc::SweepOrientation::Perpendicular => "perpendicular",
                    cad_doc::SweepOrientation::Parallel => "parallel",
                },
            ));
            fields.push(expr_field("twist", "Twist angle", twist));
            fields.push(expr_field("scale", "End scale", scale));
        }
        S::Pipe {
            section,
            size,
            hollow,
            solid,
            ..
        } => {
            let section: &'static str = match section.as_str() {
                "square" => "square",
                "triangular" => "triangular",
                _ => "circular",
            };
            fields.push(choice_field(
                "section",
                "Section",
                &["circular", "square", "triangular"],
                section,
            ));
            fields.push(expr_field("size", "Section Size", size));
            if *solid {
                fields.push(flag("hollow", "Hollow", hollow.is_some()));
                if let Some(w) = hollow {
                    fields.push(expr_field("hollow", "Section Thickness", w));
                }
            }
        }
        S::Offset { distance, .. } => fields.push(expr_field("distance", "Distance", distance)),
        S::Thicken {
            thickness,
            symmetric,
            ..
        } => {
            fields.push(expr_field("thickness", "Thickness", thickness));
            fields.push(flag("symmetric", "Symmetric", *symmetric));
        }
        S::Stitch { tolerance, .. } => fields.push(expr_field("tolerance", "Tolerance", tolerance)),
        S::Patch { .. } | S::Unstitch { .. } | S::ReverseNormal { .. } => {}
    }
}

fn expr_field(key: &'static str, label: &'static str, value: &str) -> Field {
    Field {
        key,
        label,
        kind: FieldKind::Expr,
        value: value.to_string(),
        flag: false,
    }
}

/// The names of the bodies feature `id` made (`cad_api::result_bodies`),
/// editable in its dialog: Body Name for the first (a split's body), and
/// Split Body Name for the piece a split cut off.
fn name_fields(session: &Session, id: FeatureId, fields: &mut Vec<Field>) {
    let doc = &session.document;
    let bodies = cad_api::result_bodies(doc, id);
    let mut push = |key, label, body: Option<&BodyId>| {
        if let Some(b) = body {
            fields.push(Field {
                key,
                label,
                kind: FieldKind::Text,
                value: doc.body_name(*b),
                flag: false,
            });
        }
    };
    push("body_name", "Body Name", bodies.first());
    if doc.def().split_source(id).is_some() {
        push("split_name", "Split Body Name", bodies.get(1));
    }
}

/// Display applied literal sizes after limiting. Parameter references and
/// expressions remain visible and retain their parametric meaning.
pub(crate) fn sync_blend_limit_fields(session: &Session, id: FeatureId, fields: &mut [Field]) {
    let Some(FeatureKind::Blend(b)) = session.document.feature(id).map(|f| &f.kind) else {
        return;
    };
    if b.deform_beyond_limit
        || !session
            .document
            .result(id)
            .is_some_and(|r| r.metrics.iter().any(|(key, _)| key == "blend_limit"))
    {
        return;
    }
    for h in cad_api::feature_handles(session, id) {
        let source = match &b.kind {
            cad_doc::BlendKind::Fillet {
                radius,
                length2,
                radii,
                ..
            } if radii.is_empty() => match h.key {
                "radius" => Some(radius.as_str()),
                "length2" => length2.as_deref(),
                _ => None,
            },
            cad_doc::BlendKind::Chamfer {
                distance,
                distance2,
                ..
            } => match h.key {
                "distance" => Some(distance.as_str()),
                "distance2" => distance2.as_deref(),
                _ => None,
            },
            _ => None,
        };
        if source
            .is_some_and(|text| matches!(cad_doc::Expr::parse(text), Ok(cad_doc::Expr::Literal(_))))
            && let Some(field) = fields.iter_mut().find(|f| f.key == h.key)
        {
            field.value = session.document.settings().format(cad_doc::Value {
                value: h.value,
                unit: cad_doc::Unit::Length,
            });
        }
    }
}

fn number_field(key: &'static str, label: &'static str, unit: &'static str, v: f64) -> Field {
    Field {
        key,
        label,
        kind: FieldKind::Number(unit),
        value: trim(v),
        flag: false,
    }
}

fn choice_field(
    key: &'static str,
    label: &'static str,
    options: &'static [&'static str],
    value: &str,
) -> Field {
    Field {
        key,
        label,
        kind: FieldKind::Choice(options),
        value: value.to_string(),
        flag: false,
    }
}

fn vec3_field(key: &'static str, label: &'static str, v: cad_math::DVec3) -> Field {
    Field {
        key,
        label,
        kind: FieldKind::Vec3,
        value: v3(v),
        flag: false,
    }
}

fn mesh_body_field(body: BodyId) -> Field {
    Field {
        key: "targets",
        label: "Mesh body",
        kind: FieldKind::MeshBody,
        value: body_id_to_string(body),
        flag: false,
    }
}

/// The dialog of Reduce, Remesh and Smooth, in the specified order
/// (`docs/behaviour/mesh-to-cad.md` 1.5).
fn mesh_edit_fields(e: &cad_doc::MeshEdit, fields: &mut Vec<Field>) {
    use cad_doc::{MeshEdit as E, MeshReduceTarget as T};
    let flag = |key: &'static str, label: &'static str, on: bool| Field {
        key,
        label,
        kind: FieldKind::Bool,
        value: String::new(),
        flag: on,
    };
    match *e {
        E::Reduce {
            target,
            uniform,
            preserve_sharp,
            preserve_boundaries,
        } => {
            let kind = match target {
                T::FaceCount(_) => "face_count",
                T::Proportion(_) => "proportion",
                T::Tolerance(_) => "tolerance",
            };
            fields.push(choice_field(
                "type",
                "Type",
                &["face_count", "proportion", "tolerance"],
                kind,
            ));
            match target {
                T::FaceCount(n) => fields.push(number_field("faces", "Face Count", "", n as f64)),
                T::Proportion(p) => {
                    fields.push(number_field("proportion", "Proportion", "%", p * 100.0))
                }
                T::Tolerance(t) => fields.push(number_field("tolerance", "Tolerance", "mm", t)),
            }
            if !matches!(target, T::Tolerance(_)) {
                fields.push(choice_field(
                    "remesh_type",
                    "Remesh Type",
                    &["adaptive", "uniform"],
                    if uniform { "uniform" } else { "adaptive" },
                ));
            }
            fields.push(flag(
                "preserve_sharp",
                "Preserve Sharp Edges",
                preserve_sharp,
            ));
            fields.push(flag(
                "preserve_boundaries",
                "Preserve Boundaries",
                preserve_boundaries,
            ));
        }
        E::Remesh {
            adaptive,
            density,
            length,
            preserve_sharp,
        } => {
            fields.push(choice_field(
                "type",
                "Type",
                &["uniform", "adaptive"],
                if adaptive { "adaptive" } else { "uniform" },
            ));
            fields.push(number_field("density", "Density", "0-1", density));
            fields.push(Field {
                key: "length",
                label: "Edge Length",
                kind: FieldKind::Number("mm"),
                value: length.map(trim).unwrap_or_default(),
                flag: false,
            });
            fields.push(flag(
                "preserve_sharp",
                "Preserve Sharp Edges",
                preserve_sharp,
            ));
        }
        E::Smooth {
            smoothness,
            preserve_sharp,
            preserve_boundaries,
        } => {
            fields.push(number_field("smoothness", "Smoothness", "0-1", smoothness));
            fields.push(flag(
                "preserve_sharp",
                "Preserve Sharp Edges",
                preserve_sharp,
            ));
            fields.push(flag(
                "preserve_boundaries",
                "Preserve Boundaries",
                preserve_boundaries,
            ));
        }
    }
}

fn dir_str(d: Direction) -> &'static str {
    match d {
        Direction::Normal => "normal",
        Direction::Reverse => "reverse",
        Direction::Symmetric => "symmetric",
    }
}

fn op_str(o: Operation) -> &'static str {
    match o {
        Operation::NewBody => "new",
        Operation::Join => "join",
        Operation::Cut => "cut",
        Operation::Intersect => "intersect",
    }
}

fn v3(v: cad_math::DVec3) -> String {
    format!("{}, {}, {}", trim(v.x), trim(v.y), trim(v.z))
}

fn v2(v: DVec2) -> String {
    format!("{}, {}", trim(v.x), trim(v.y))
}

fn trim(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

impl Dialog {
    /// Dialog for editing a feature.
    pub fn feature_edit(session: &Session, id: FeatureId, created: bool) -> Dialog {
        let mut fields = Vec::new();
        if let Some(f) = session.document.feature(id) {
            match &f.kind {
                FeatureKind::Extrude(e) => {
                    fields.push(expr_field("distance", "Distance", &e.distance));
                    fields.push(Field {
                        key: "direction",
                        label: "Direction",
                        kind: FieldKind::Direction,
                        value: dir_str(e.direction).into(),
                        flag: false,
                    });
                    fields.push(Field {
                        key: "operation",
                        label: "Operation",
                        kind: FieldKind::Operation,
                        value: op_str(e.operation).into(),
                        flag: false,
                    });
                }
                FeatureKind::Revolve(r) => {
                    fields.push(expr_field("angle", "Angle", &r.angle));
                    fields.push(Field {
                        key: "axis_origin",
                        label: "Axis point",
                        kind: FieldKind::Vec2,
                        value: v2(r.axis_origin),
                        flag: false,
                    });
                    fields.push(Field {
                        key: "axis_dir",
                        label: "Axis direction",
                        kind: FieldKind::Vec2,
                        value: v2(r.axis_dir),
                        flag: false,
                    });
                    fields.push(Field {
                        key: "operation",
                        label: "Operation",
                        kind: FieldKind::Operation,
                        value: op_str(r.operation).into(),
                        flag: false,
                    });
                }
                // Remove: a cut with no tools, nothing to set.
                FeatureKind::Boolean(b) if b.tools.is_empty() && b.operation == Operation::Cut => {}
                FeatureKind::Boolean(b) => {
                    // Target Body and Tool Bodies, then the
                    // operation (no New Body) and Keep Tools.
                    fields.push(Field {
                        key: "target",
                        label: "Target Body",
                        kind: FieldKind::Body,
                        value: body_id_to_string(b.target.0),
                        flag: false,
                    });
                    fields.push(Field {
                        key: "tools",
                        label: "Tool Bodies",
                        kind: FieldKind::Bodies,
                        value: b
                            .tools
                            .iter()
                            .map(|t| body_id_to_string(t.0))
                            .collect::<Vec<_>>()
                            .join(","),
                        flag: false,
                    });
                    fields.push(choice_field(
                        "operation",
                        "Operation",
                        &["join", "cut", "intersect"],
                        match b.operation {
                            Operation::Cut => "cut",
                            Operation::Intersect => "intersect",
                            Operation::Join | Operation::NewBody => "join",
                        },
                    ));
                    fields.push(Field {
                        key: "keep_tools",
                        label: "Keep tools",
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: b.keep_tools,
                    });
                }
                FeatureKind::Plane(PlaneFeature::Offset { distance, .. }) => {
                    fields.push(expr_field("distance", "Offset", distance))
                }
                FeatureKind::Plane(
                    PlaneFeature::AtAngle { angle, .. } | PlaneFeature::Tangent { angle, .. },
                ) => fields.push(expr_field("angle", "Angle", angle)),
                FeatureKind::Plane(PlaneFeature::Ucs {
                    angles, offsets, ..
                }) => {
                    for (k, l, e) in [
                        ("x_angle", "X Angle", &angles[0]),
                        ("y_angle", "Y Angle", &angles[1]),
                        ("z_angle", "Z Angle", &angles[2]),
                        ("offset_x", "Offset X", &offsets[0]),
                        ("offset_y", "Offset Y", &offsets[1]),
                        ("offset_z", "Offset Z", &offsets[2]),
                    ] {
                        fields.push(expr_field(k, l, e));
                    }
                }
                FeatureKind::Plane(PlaneFeature::Perpendicular {
                    along_v, distance, ..
                }) => {
                    fields.push(choice_field(
                        "plane_direction",
                        "Plane Direction",
                        &["u", "v"],
                        if *along_v { "v" } else { "u" },
                    ));
                    fields.push(expr_field("distance", "Distance", distance));
                }
                FeatureKind::Plane(PlaneFeature::AlongPath {
                    distance,
                    proportional,
                    ..
                })
                | FeatureKind::Point(cad_doc::PointFeature::AlongPath {
                    distance,
                    proportional,
                    ..
                }) => {
                    fields.push(choice_field(
                        "type",
                        "Extent Type",
                        &["proportional", "physical"],
                        if *proportional {
                            "proportional"
                        } else {
                            "physical"
                        },
                    ));
                    fields.push(expr_field("distance", "Distance", distance));
                }
                FeatureKind::Plane(PlaneFeature::Angled {
                    angle,
                    axis_origin,
                    axis_dir,
                    ..
                }) => {
                    fields.push(expr_field("angle", "Angle", angle));
                    fields.push(Field {
                        key: "axis_origin",
                        label: "Axis point",
                        kind: FieldKind::Vec2,
                        value: v2(*axis_origin),
                        flag: false,
                    });
                    fields.push(Field {
                        key: "axis_dir",
                        label: "Axis direction",
                        kind: FieldKind::Vec2,
                        value: v2(*axis_dir),
                        flag: false,
                    });
                }
                FeatureKind::Plane(_) | FeatureKind::Axis(_) | FeatureKind::Point(_) => {}
                FeatureKind::Generative(g) => {
                    fields.push(expr_field(
                        "volume_fraction",
                        "Volume Fraction",
                        &g.volume_fraction,
                    ));
                    fields.push(expr_field("margin", "Design Space Margin", &g.margin));
                    fields.push(number_field(
                        "resolution",
                        "Resolution",
                        "",
                        g.resolution as f64,
                    ));
                    fields.push(number_field(
                        "iterations",
                        "Iterations",
                        "",
                        g.iterations as f64,
                    ));
                }
                FeatureKind::Primitive(PrimitiveFeature::Box { corner, size }) => {
                    fields.push(Field {
                        key: "corner",
                        label: "Corner",
                        kind: FieldKind::Vec3,
                        value: v3(*corner),
                        flag: false,
                    });
                    fields.push(Field {
                        key: "size",
                        label: "Size",
                        kind: FieldKind::Size3,
                        value: format!("{}, {}, {}", size[0], size[1], size[2]),
                        flag: false,
                    });
                }
                FeatureKind::Primitive(PrimitiveFeature::Cylinder { radius, height, .. }) => {
                    fields.push(expr_field("radius", "Radius", radius));
                    fields.push(expr_field("height", "Height", height));
                }
                FeatureKind::Primitive(p) => primitive_fields(p, &mut fields),
                FeatureKind::Transform(t) => match t {
                    TransformFeature::Move {
                        translation,
                        angle,
                        copy,
                        axis,
                        axis_origin,
                        ..
                    } => {
                        fields.push(Field {
                            key: "translation",
                            label: "Translation",
                            kind: FieldKind::Vec3,
                            value: v3(*translation),
                            flag: false,
                        });
                        fields.push(expr_field("angle", "Rotation (about the axis)", angle));
                        fields.push(vec3_field("axis_origin", "Axis Point", *axis_origin));
                        fields.push(vec3_field("axis", "Axis Direction", *axis));
                        fields.push(Field {
                            key: "copy",
                            label: "Create Copy",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: *copy,
                        });
                    }
                    TransformFeature::Scale { factor, point, .. } => {
                        fields.push(expr_field("factor", "Scale Factor", factor));
                        fields.push(Field {
                            key: "point",
                            label: "Point",
                            kind: FieldKind::Vec3,
                            value: v3(*point),
                            flag: false,
                        });
                    }
                    TransformFeature::Split {
                        line,
                        offset,
                        angle,
                        ..
                    } => {
                        fields.push(expr_field(
                            "offset",
                            "Offset",
                            offset.as_deref().unwrap_or("0 mm"),
                        ));
                        if line
                            .as_ref()
                            .is_some_and(|l| split_tool_is_line(&session.document, l))
                        {
                            fields.push(expr_field(
                                "angle",
                                "Angle",
                                angle.as_deref().unwrap_or("0 deg"),
                            ));
                        }
                    }
                    TransformFeature::Align { flip, .. } => fields.push(Field {
                        key: "flip",
                        label: "Flip",
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: *flip,
                    }),
                    TransformFeature::Deform { deformation, .. } => {
                        deform_fields(deformation, &mut fields)
                    }
                    TransformFeature::PatternPath {
                        count,
                        spacing,
                        aligned,
                        join,
                        ..
                    } => {
                        fields.push(expr_field("count", "Quantity", count));
                        fields.push(expr_field("spacing", "Spacing (empty: full path)", spacing));
                        fields.push(Field {
                            key: "aligned",
                            label: "Turn with the path",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: *aligned,
                        });
                        fields.push(Field {
                            key: "join",
                            label: "Join instances",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: *join,
                        });
                    }
                    TransformFeature::PatternVariable {
                        count,
                        translation,
                        angle,
                        scale,
                        join,
                        ..
                    } => {
                        fields.push(expr_field("count", "Quantity", count));
                        fields.push(expr_field("tx", "X (in i, n)", &translation[0]));
                        fields.push(expr_field("ty", "Y (in i, n)", &translation[1]));
                        fields.push(expr_field("tz", "Z (in i, n)", &translation[2]));
                        fields.push(expr_field("angle", "Angle (in i, n)", angle));
                        fields.push(expr_field("scale", "Scale (in i, n)", scale));
                        fields.push(Field {
                            key: "join",
                            label: "Join instances",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: *join,
                        });
                    }
                    TransformFeature::Mirror { join, .. } => {
                        fields.push(Field {
                            key: "join",
                            label: "Join with source",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: *join,
                        });
                    }
                    TransformFeature::PatternLinear {
                        spacing,
                        count,
                        join,
                        direction,
                        ..
                    } => {
                        fields.push(expr_field("spacing", "Spacing", spacing));
                        fields.push(expr_field("count", "Count", count));
                        fields.push(vec3_field("direction", "Direction", *direction));
                        fields.push(Field {
                            key: "join",
                            label: "Join instances",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: *join,
                        });
                    }
                    TransformFeature::PatternCircular {
                        count,
                        total_angle,
                        join,
                        axis_origin,
                        axis,
                        ..
                    } => {
                        fields.push(expr_field("count", "Count", count));
                        fields.push(expr_field("total_angle", "Total angle", total_angle));
                        fields.push(vec3_field("axis_origin", "Axis Point", *axis_origin));
                        fields.push(vec3_field("axis", "Axis Direction", *axis));
                        fields.push(Field {
                            key: "join",
                            label: "Join instances",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: *join,
                        });
                    }
                },
                FeatureKind::FaceGroups(g) => {
                    fields.push(mesh_body_field(g.body.0));
                    let cad_doc::GroupMethod::Fast { angle, min_area } = &g.method;
                    fields.push(choice_field("method", "Method", &["fast"], "fast"));
                    fields.push(number_field(
                        "angle",
                        "Angle Threshold",
                        "deg",
                        angle.to_degrees(),
                    ));
                    fields.push(number_field(
                        "min_size",
                        "Minimum Face Group Size",
                        "%",
                        min_area * 100.0,
                    ));
                }
                FeatureKind::ConvertMesh(c) => {
                    fields.push(mesh_body_field(c.body.0));
                    let method = match c.method {
                        cad_doc::ConvertMethod::Prismatic => "prismatic",
                        cad_doc::ConvertMethod::Faceted => "faceted",
                        cad_doc::ConvertMethod::Hybrid => "hybrid",
                        cad_doc::ConvertMethod::Organic { controls: 4, .. } => "subdivision",
                        cad_doc::ConvertMethod::Organic { .. } => "patches",
                        cad_doc::ConvertMethod::AutoSurface { .. } => "auto_surface",
                    };
                    fields.push(choice_field(
                        "method",
                        "Method",
                        &[
                            "prismatic",
                            "hybrid",
                            "faceted",
                            "subdivision",
                            "patches",
                            "auto_surface",
                        ],
                        method,
                    ));
                    if let cad_doc::ConvertMethod::Organic { patches, controls }
                    | cad_doc::ConvertMethod::AutoSurface { patches, controls } = c.method
                    {
                        fields.push(number_field("patches", "Patches", "", patches as f64));
                        if controls > 4 {
                            fields.push(number_field(
                                "controls",
                                "Control Points per Side",
                                "",
                                controls as f64,
                            ));
                        }
                    }
                }
                FeatureKind::MeshEdit(m) => {
                    fields.push(mesh_body_field(m.body.0));
                    mesh_edit_fields(&m.edit, &mut fields);
                }
                FeatureKind::Surface(sf) => surface_fields(sf, &mut fields),
                FeatureKind::Blend(b) => {
                    match &b.kind {
                        cad_doc::BlendKind::Fillet {
                            radius,
                            length2,
                            chord,
                            radii,
                            smooth,
                        } => {
                            fields.push(choice_field(
                                "type",
                                "Fillet Type",
                                &["radius", "two_lengths"],
                                if length2.is_some() {
                                    "two_lengths"
                                } else {
                                    "radius"
                                },
                            ));
                            fields.push(expr_field(
                                "radius",
                                if length2.is_some() {
                                    "Length 1"
                                } else if b.deform_beyond_limit {
                                    "Blend Size"
                                } else {
                                    "Radius"
                                },
                                radius,
                            ));
                            if let Some(second) = length2 {
                                fields.push(expr_field("length2", "Length 2", second));
                                fields.push(Field {
                                    key: "flip",
                                    label: "Flip",
                                    kind: FieldKind::Bool,
                                    value: String::new(),
                                    flag: b.flip,
                                });
                            } else {
                                fields.push(Field {
                                    key: "chord",
                                    label: "Chord Length",
                                    kind: FieldKind::Bool,
                                    value: String::new(),
                                    flag: *chord,
                                });
                                // Variable radius stops as "position: radius, ...".
                                let text: Vec<String> = radii
                                    .iter()
                                    .map(|s| format!("{}: {}", s.position, s.radius))
                                    .collect();
                                fields.push(Field {
                                    key: "radii",
                                    label: "Radius Points",
                                    kind: FieldKind::Text,
                                    value: text.join(", "),
                                    flag: false,
                                });
                                fields.push(choice_field(
                                    "transition",
                                    "Transition",
                                    &["linear", "smooth"],
                                    if *smooth { "smooth" } else { "linear" },
                                ));
                            }
                        }
                        cad_doc::BlendKind::Chamfer {
                            distance,
                            distance2,
                            angle,
                        } => {
                            fields.push(choice_field(
                                "type",
                                "Chamfer Type",
                                &["equal_distance", "two_distances", "distance_angle"],
                                if angle.is_some() {
                                    "distance_angle"
                                } else if distance2.is_some() {
                                    "two_distances"
                                } else {
                                    "equal_distance"
                                },
                            ));
                            fields.push(expr_field("distance", "Distance", distance));
                            fields.push(expr_field(
                                "distance2",
                                "Distance 2",
                                distance2.as_deref().unwrap_or(distance),
                            ));
                            fields.push(expr_field(
                                "angle",
                                "Angle",
                                angle.as_deref().unwrap_or("45 deg"),
                            ));
                            fields.push(Field {
                                key: "flip",
                                label: "Flip",
                                kind: FieldKind::Bool,
                                value: String::new(),
                                flag: b.flip,
                            });
                        }
                    }
                    fields.push(Field {
                        key: "tangent_chain",
                        label: "Tangent Chain",
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: b.tangent_chain,
                    });
                    fields.push(Field {
                        key: "resolve_overlaps",
                        label: "Resolve Overlaps",
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: b.resolve_overlaps,
                    });
                    fields.push(Field {
                        key: "auto_limit",
                        label: "Auto Limit",
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: b.auto_limit,
                    });
                    if matches!(b.kind, cad_doc::BlendKind::Fillet { length2: None, .. }) {
                        fields.push(Field {
                            key: "deform_beyond_limit",
                            label: "Deform Beyond Limit",
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: b.deform_beyond_limit,
                        });
                    }
                }
                FeatureKind::FaceEdit(fe) => face_edit_fields(&session.document, fe, &mut fields),
                FeatureKind::SurfaceEdit(se) => surface_edit_fields(se, &mut fields),
                FeatureKind::Image(im) => image_fields(im, &mut fields),
                FeatureKind::Joint(j) => joint_fields(j, &mut fields),
                FeatureKind::JointOrigin(o) => {
                    fields.push(expr_field("offset", "Offset", &o.offset));
                    fields.push(expr_field("angle", "Angle", &o.angle));
                    fields.push(Field {
                        key: "flip",
                        label: "Flip",
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: o.flip,
                    });
                }
                FeatureKind::RigidGroup(_) | FeatureKind::Form(_) => {}
                FeatureKind::Hole(h) => hole_fields(h, &mut fields),
                FeatureKind::BoundaryFill(b) => {
                    let cells = if b.cells.is_empty() {
                        "all".to_string()
                    } else {
                        b.cells
                            .iter()
                            .map(|c| c.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    fields.push(Field {
                        key: "cells",
                        label: "Cells (numbers, or all)",
                        kind: FieldKind::Text,
                        value: cells,
                        flag: false,
                    });
                    for (key, label, on) in [
                        ("merge", "One Body", b.merge),
                        ("remove_tools", "Remove Tools", b.remove_tools),
                    ] {
                        fields.push(Field {
                            key,
                            label,
                            kind: FieldKind::Bool,
                            value: String::new(),
                            flag: on,
                        });
                    }
                }
                FeatureKind::Thin(t) => {
                    let flag = |key: &'static str, label: &'static str, on: bool| Field {
                        key,
                        label,
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: on,
                    };
                    fields.push(choice_field(
                        "thickness_direction",
                        "Thickness Direction",
                        &["symmetric", "one_side"],
                        if t.symmetric { "symmetric" } else { "one_side" },
                    ));
                    if !t.symmetric {
                        fields.push(flag("flip_side", "Other Side", t.flip_side));
                    }
                    fields.push(expr_field("thickness", "Thickness", &t.thickness));
                    fields.push(choice_field(
                        "extent",
                        "Extent Type",
                        &["to_next", "depth"],
                        if t.depth.is_some() {
                            "depth"
                        } else {
                            "to_next"
                        },
                    ));
                    if let Some(d) = &t.depth {
                        fields.push(expr_field("depth", "Depth", d));
                    }
                    fields.push(flag("flip", "Flip Direction", t.flip));
                    if t.web {
                        fields.push(flag("extend", "Extend Curves", t.extend));
                    }
                }
                FeatureKind::Thread(t) => {
                    fields.push(choice_field(
                        "size",
                        "Size",
                        &[
                            "auto", "M3", "M4", "M5", "M6", "M8", "M10", "M12", "M16", "M20", "M24",
                        ],
                        t.size.as_deref().unwrap_or("auto"),
                    ));
                    fields.push(Field {
                        key: "full_length",
                        label: "Full Length",
                        kind: FieldKind::Bool,
                        value: String::new(),
                        flag: t.length.is_none(),
                    });
                    if let Some(l) = &t.length {
                        fields.push(expr_field("length", "Length", l));
                    }
                    fields.push(expr_field("offset", "Offset", &t.offset));
                }
                FeatureKind::Sketch(_) | FeatureKind::Import(_) => {}
            }
        }
        for field in &mut fields {
            match field.kind {
                FieldKind::Expr => {
                    let unit = if matches!(
                        field.key,
                        "count"
                            | "count2"
                            | "factor"
                            | "scale"
                            | "turns"
                            | "teeth"
                            | "volume_fraction"
                    ) {
                        cad_doc::Unit::None
                    } else if field.key.ends_with("_angle")
                        || matches!(field.key, "angle" | "angle2" | "twist")
                    {
                        cad_doc::Unit::Angle
                    } else {
                        cad_doc::Unit::Length
                    };
                    if session.document.settings() != cad_doc::DocumentSettings::default() {
                        field.value = crate::document_settings::stored_expression(
                            &field.value,
                            unit,
                            &session.document,
                        );
                    }
                }
                FieldKind::Size3
                    if session.document.settings() != cad_doc::DocumentSettings::default() =>
                {
                    field.value = field
                        .value
                        .split(',')
                        .map(|text| {
                            crate::document_settings::stored_expression(
                                text.trim(),
                                cad_doc::Unit::Length,
                                &session.document,
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                }
                FieldKind::Vec2 | FieldKind::Vec3
                    if !matches!(field.key, "axis" | "axis_dir" | "direction") =>
                {
                    field.value = field
                        .value
                        .split(',')
                        .map(|v| {
                            v.trim()
                                .parse::<f64>()
                                .map_or_else(|_| v.trim().to_string(), |value| format!("{value}mm"))
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                }
                FieldKind::Number("deg")
                    if session.document.settings().angle_unit != cad_doc::AngleUnit::Degree =>
                {
                    if let Ok(value) = field.value.parse::<f64>() {
                        field.value = format!("{value}deg");
                    }
                }
                _ => {}
            }
        }
        sync_blend_limit_fields(session, id, &mut fields);
        name_fields(session, id, &mut fields);
        let undo_depth = session
            .document
            .undo_depth()
            .saturating_sub(usize::from(created));
        let feature = session.document.feature(id);
        let profiled = feature
            .is_some_and(|f| matches!(f.kind, FeatureKind::Extrude(_) | FeatureKind::Revolve(_)));
        let selectors = feature.map_or_else(Vec::new, |f| crate::selector::selectors_for(&f.kind));
        // The first field takes the clicks: more edges for a
        // fillet, more faces for a shell.
        let active = (!selectors.is_empty()).then_some(0);
        Dialog::FeatureEdit {
            id,
            fields,
            created,
            undo_depth,
            picking_profiles: profiled,
            awaiting_profiles: profiled && created && feature.is_some_and(|f| f.suppressed),
            error: None,
            selectors,
            active,
            cleared: Vec::new(),
            tool: None,
        }
    }

    /// The parameters dialog (its rows are read when it is first shown).
    pub fn parameters(_session: &Session) -> Dialog {
        Dialog::Parameters {
            rows: Vec::new(),
            model: Vec::new(),
            stale: true,
            new_name: String::new(),
            new_expr: String::new(),
            rename: None,
            error: None,
        }
    }

    /// Edit > Preferences at `page`.
    pub fn preferences(page: PrefsPage) -> Dialog {
        Dialog::Preferences {
            page,
            hub_name: String::new(),
            hub_path: String::new(),
            drive: None,
            error: None,
            slot: None,
            slot_filter: String::new(),
        }
    }

    /// Does the dialog consume viewport clicks? A tool dialog takes every
    /// click in the viewport for its active field (none goes to the
    /// selection while it is open).
    pub fn wants_viewport_clicks(&self) -> bool {
        matches!(self, Dialog::FeatureEdit { .. } | Dialog::Pending(_))
    }

    /// Handles a viewport click: profile picking, the active selection
    /// field, a pending tool's first pick.
    pub fn viewport_click(&mut self, app: &mut CadApp, hit: Option<Hit>, px: Option<DVec2>) {
        // Shift held is a selection mode: the pick waits, with the others
        // made meanwhile, for Shift to come up (`selector::shift`).
        let (shift, ctrl) = app.click_mods;
        if shift && !ctrl && crate::selector::shift::defer(app, self, hit, px) {
            return;
        }
        if let Dialog::Pending(p) = self {
            // The active field takes the pick; filled, the tool runs and
            // the feature's dialog takes its place.
            if let Some(d) = crate::tool_dialog::pending_click(app, p, hit, px) {
                *self = d;
                crate::tool_dialog::say(app);
            }
            return;
        }
        if let Dialog::FeatureEdit {
            tool: Some(t),
            active: None,
            picking_profiles: false,
            ..
        } = self
            && t.pending.active.is_some()
        {
            crate::tool_dialog::feature_click(app, self, hit, px);
            return;
        }
        if let Dialog::FeatureEdit {
            id,
            awaiting_profiles,
            error,
            selectors,
            active: Some(i),
            cleared,
            tool,
            ..
        } = self
            && let Some(s) = selectors.get(*i).copied()
        {
            let mods = app.click_mods;
            // The field waits for a pick when it was emptied (or, before the
            // fields kept track, whenever the feature waits).
            let was = *awaiting_profiles && (cleared.is_empty() || cleared.contains(&s.key));
            let mut waiting = was;
            let plane = (s.takes == crate::selector::Takes::Plane)
                .then(|| px.and_then(|p| app.pick_plane(p)).map(|(p, _)| p))
                .flatten();
            *error = crate::selector::click(app, *id, s, &mut waiting, hit, px, mods);
            if was && !waiting {
                cleared.retain(|k| *k != s.key);
                if cleared.is_empty() {
                    *awaiting_profiles = false;
                } else {
                    // Another field still waits: the feature stays aside.
                    let depth = app.session.document.undo_depth();
                    let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": true}));
                    app.session.document.collapse_undo(depth);
                }
            } else if !was && waiting {
                cleared.push(s.key);
                *awaiting_profiles = true;
            }
            // A plane the feature took is the tool run's too.
            if let (Some(t), Some(p)) = (tool, plane)
                && error.is_none()
                && let Some(f) = t.pending.inputs.iter_mut().find(|f| f.input.key == s.key)
            {
                f.held = vec![crate::tool_dialog::Item::Plane(p)];
            }
            return;
        }
        let Dialog::FeatureEdit {
            id,
            awaiting_profiles,
            undo_depth,
            created,
            ..
        } = self
        else {
            return;
        };
        let Some(px) = px else { return };
        let Some(f) = app.session.document.feature(*id) else {
            return;
        };
        let (sketch, mut selectors) = match &f.kind {
            FeatureKind::Extrude(e) => (e.sketch, e.profiles.clone()),
            FeatureKind::Revolve(r) => (r.sketch, r.profiles.clone()),
            _ => return,
        };
        let is_extrude = matches!(f.kind, FeatureKind::Extrude(_));
        // The profile under the pointer, on the sketch's plane.
        let profile = app
            .session
            .document
            .plane_of(sketch)
            .zip(app.session.document.solved_sketch(sketch).cloned())
            .and_then(|(frame, solved)| {
                let ray = app.camera.ray(px);
                let p = crate::pick::ray_plane(&ray, frame.origin, frame.z)?;
                let uv = frame.world_to_uv(p);
                solved
                    .profiles
                    .iter()
                    .rev()
                    .find(|pr| pr.contains(uv))
                    .cloned()
            });
        let Some(profile) = profile else {
            // Not in a profile: a planar face of a body is a profile of an
            // Extrude too.
            if is_extrude {
                let (id, depth, created) = (*id, *undo_depth, *created);
                if let Some(d) = crate::selector::extrude_face_click(
                    app,
                    id,
                    depth,
                    created,
                    awaiting_profiles,
                    Some(px),
                ) {
                    *self = d;
                }
            }
            return;
        };
        let point = profile.interior_point;
        let was_waiting = *awaiting_profiles;
        if selectors.is_empty() {
            // "All" (or nothing yet) → just this one.
            selectors = vec![cad_doc::ProfileSelector { point }];
        } else if let Some(i) = selectors.iter().position(|s| profile.contains(s.point)) {
            selectors.remove(i);
        } else {
            selectors.push(cad_doc::ProfileSelector { point });
        }
        // The last profile clicked away leaves nothing picked: the feature
        // waits for a profile again (an empty list would mean all of them).
        let waiting = selectors.is_empty();
        let pts: Vec<[f64; 2]> = selectors.iter().map(|s| [s.point.x, s.point.y]).collect();
        let depth = app.session.document.undo_depth();
        let _ = app.run(
            "feature.edit",
            json!({"id": id.0, "changes": {"profiles": pts}}),
        );
        if waiting != was_waiting {
            let _ = app.run(
                "feature.suppress",
                json!({"id": id.0, "suppressed": waiting}),
            );
        }
        // One click, one undo step.
        app.session.document.collapse_undo(depth);
        *awaiting_profiles = waiting;
    }

    /// Handles a viewport double-click while the active selection field
    /// takes clicks: the loop of an edge, the tangent faces of a face
    /// ([`crate::selector::double_click`]).
    pub fn viewport_double_click(&mut self, app: &mut CadApp, hit: Option<Hit>, px: Option<DVec2>) {
        if let Dialog::FeatureEdit {
            id,
            awaiting_profiles,
            error,
            selectors,
            active: Some(i),
            cleared,
            ..
        } = self
            && let Some(s) = selectors.get(*i).copied()
        {
            let was = *awaiting_profiles && (cleared.is_empty() || cleared.contains(&s.key));
            let mut waiting = was;
            *error = crate::selector::double_click(app, *id, s, &mut waiting, hit, px);
            if was && !waiting {
                cleared.retain(|k| *k != s.key);
                *awaiting_profiles = !cleared.is_empty();
            }
        }
    }

    /// Confirms the dialog (OK): the feature it created and every change
    /// made in it become one undo step, like one command.
    pub fn ok(mut self, app: &mut CadApp) {
        app.last_pick_pos = None;
        // Picks still waiting for Shift to come up count.
        crate::selector::shift::apply(app, &mut self);
        crate::tool_dialog::apply_deferred(app, &mut self);
        match self {
            Dialog::FeatureEdit {
                undo_depth, tool, ..
            } => {
                if app.session.document.undo_depth() > undo_depth + 1 {
                    app.session.document.collapse_undo(undo_depth);
                }
                app.plane_pick = None;
                if let Some(t) = tool {
                    crate::tool_dialog::settle_selection(app, &t.pending.selection, &t.made);
                }
            }
            // A tool that runs on OK runs now; one still waiting for its
            // fields has nothing to keep.
            Dialog::Pending(mut p)
                if p.run == crate::tool_dialog::Run::OnOk && crate::tool_dialog::complete(&p) =>
            {
                crate::tool_dialog::run_on_ok(app, &mut p);
            }
            _ => {}
        }
    }

    /// Closes an open feature dialog as OK when another feature tool takes
    /// its place: its feature stays (as it always did when replaced) and
    /// is one undo step with its edits, as OK makes it, before the next
    /// tool records anything.
    pub fn commit_open(app: &mut CadApp) {
        if matches!(app.dialog, Some(Dialog::FeatureEdit { .. }))
            && let Some(d) = app.dialog.take()
        {
            d.ok(app);
        } else if matches!(app.dialog, Some(Dialog::Pending(_))) {
            // A tool still waiting for its fields made nothing: it closes.
            app.dialog = None;
        }
    }

    /// A sketch picked in the browser while an Extrude or Revolve dialog is
    /// open (PRO-04): every profile of that sketch is picked at
    /// once, one undo step, and a feature waiting for a profile goes live.
    /// An Extrude takes another sketch's profiles too (its sketch changes);
    /// a Revolve, whose axis lies in its own sketch, only its sketch's.
    /// Returns whether the dialog took the pick (otherwise the browser
    /// selects the sketch as usual).
    pub fn sketch_picked(&mut self, app: &mut CadApp, sketch: FeatureId) -> bool {
        let Dialog::FeatureEdit {
            id,
            awaiting_profiles,
            error,
            ..
        } = self
        else {
            return false;
        };
        let Some(f) = app.session.document.feature(*id) else {
            return false;
        };
        let (own, extrude) = match &f.kind {
            FeatureKind::Extrude(e) => (e.sketch, true),
            FeatureKind::Revolve(r) => (r.sketch, false),
            _ => return false,
        };
        let what = f.name.clone();
        if sketch != own && !extrude {
            app.status = format!("{what}: the profiles must come from its own sketch");
            return true;
        }
        let Some(solved) = app.session.document.solved_sketch(sketch).cloned() else {
            return false;
        };
        let name = app
            .session
            .document
            .feature(sketch)
            .map(|f| f.name.clone())
            .unwrap_or_default();
        if solved.profiles.is_empty() {
            app.status = format!("{what}: {name} has no closed profile");
            return true;
        }
        let pts: Vec<[f64; 2]> = solved
            .profiles
            .iter()
            .map(|p| [p.interior_point.x, p.interior_point.y])
            .collect();
        let mut changes = json!({"profiles": pts});
        if sketch != own {
            changes["sketch"] = json!(sketch.0);
        }
        let depth = app.session.document.undo_depth();
        match app.run("feature.edit", json!({"id": id.0, "changes": changes})) {
            Ok(_) => *error = None,
            Err(e) => {
                *error = Some(crate::wording::sentence(&e.to_string()));
                return true;
            }
        }
        if *awaiting_profiles {
            let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": false}));
            *awaiting_profiles = false;
        }
        // One pick, one undo step.
        app.session.document.collapse_undo(depth);
        app.status = format!("{what}: all {} profiles of {name}", pts.len());
        true
    }

    /// Cancels the dialog, rolling back its edits (and the feature it
    /// created). They are forgotten rather than undone, so a redo cannot
    /// bring them back.
    pub fn cancel(self, app: &mut CadApp) {
        app.last_pick_pos = None;
        match self {
            Dialog::FeatureEdit {
                undo_depth, tool, ..
            } => {
                app.session.document.rollback_to(undo_depth);
                app.session.regenerate();
                // The selection the tool started with comes back.
                if let Some(t) = tool {
                    app.session.selection = t.pending.selection.clone();
                }
                app.status = "Cancelled".into();
            }
            Dialog::Pending(p) => crate::tool_dialog::cancel_pending(app, &p),
            _ => {}
        }
    }
}

/// A sketch picked in the browser or the timeline: an open Extrude or
/// Revolve dialog takes all its profiles ([`Dialog::sketch_picked`]).
/// Returns whether it did (otherwise the pick is a plain selection).
pub fn sketch_pick(app: &mut CadApp, sketch: FeatureId) -> bool {
    if !matches!(
        app.session.document.feature(sketch).map(|f| &f.kind),
        Some(FeatureKind::Sketch(_))
    ) {
        return false;
    }
    let mut dialog = app.dialog.take();
    // A tool dialog's sketch field takes it; else an Extrude's profiles.
    let taken = dialog.as_mut().is_some_and(|d| {
        crate::tool_dialog::sketch_picked(app, d, sketch) || d.sketch_picked(app, sketch)
    });
    if app.dialog.is_none() {
        app.dialog = dialog;
    }
    taken
}

/// Shows the open dialog, if any.
pub fn show_dialog(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut dialog) = app.dialog.take() else {
        app.shift_picks = Default::default();
        return;
    };
    // Shift came up: the picks made while it was held apply as one change
    // (one preview for the set, `selector::shift`).
    if !ctx.input(|i| i.modifiers.shift) {
        crate::selector::shift::apply(app, &mut dialog);
        crate::tool_dialog::apply_deferred(app, &mut dialog);
    }
    let mut keep = true;
    // The centred dialogs count for Esc as the docked ones do (`crate::dock`).
    if matches!(
        dialog,
        Dialog::Preferences { .. }
            | Dialog::Library(_)
            | Dialog::ConfirmDelete { .. }
            | Dialog::About
    ) {
        crate::dock::track(app, crate::dock::Slot::Dialog, "centred_dialog");
    }
    match &mut dialog {
        Dialog::FeatureEdit { .. } => keep = feature_edit_window(app, ctx, &mut dialog),
        Dialog::Pending(p) => keep = crate::tool_dialog::pending_window(app, ctx, p),
        Dialog::Parameters { .. } => keep = parameters_window(app, ctx, &mut dialog),
        Dialog::Library(d) => keep = crate::data_panel::dialogs::show(app, ctx, d),
        Dialog::Preferences { .. } => keep = preferences_window(app, ctx, &mut dialog),
        Dialog::Rename {
            feature,
            body,
            text,
        } => {
            let mut open = true;
            let mut done = false;
            let mut cancelled = false;
            let corner = crate::dock::place(app, ctx, crate::dock::Slot::Dialog, "rename");
            egui::Window::new("Rename")
                .id(egui::Id::new("rename"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .pivot(egui::Align2::RIGHT_TOP)
                .fixed_pos(corner)
                .show(ctx, |ui| {
                    let r = ui.text_edit_singleline(text);
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    // The box keeps the keyboard, so Esc is read here.
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        cancelled = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || enter {
                            done = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancelled = true;
                        }
                    });
                });
            if cancelled {
                open = false;
            }
            if done {
                if let Some(f) = feature {
                    let _ = app.run("feature.rename", json!({"id": f.0, "name": text.trim()}));
                }
                if let Some(b) = body {
                    let _ = app.run(
                        "body.rename",
                        json!({"body": body_id_to_string(*b), "name": text.trim()}),
                    );
                }
                keep = false;
            } else {
                keep = open;
            }
        }
        Dialog::CommandForm {
            spec,
            values,
            error,
        } => {
            let mut open = true;
            let mut run = false;
            let mut cancelled = false;
            let corner = crate::dock::place(app, ctx, crate::dock::Slot::Dialog, "command_form");
            egui::Window::new(spec.title)
                .id(egui::Id::new("command_form"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .pivot(egui::Align2::RIGHT_TOP)
                .fixed_pos(corner)
                .default_width(360.0)
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new(form_description(spec)).weak());
                    ui.separator();
                    egui::Grid::new("form")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            for (i, p) in spec.params.iter().enumerate() {
                                // The parameter's words, not its name
                                // (`crate::wording::parameter`).
                                let label = crate::wording::parameter(spec.name, p.name);
                                ui.label(if p.required {
                                    format!("{label}*")
                                } else {
                                    label
                                })
                                .on_hover_text(p.desc);
                                let hint = match p.ty {
                                    "vec2" | "points" => "x, y",
                                    "label" => "x, y or auto",
                                    "vec3" => "x, y, z",
                                    "edges" => "a-b, c-d",
                                    "points3" => "x, y, z; x, y, z; ...",
                                    "ids" | "bodies" => "comma separated",
                                    "sketch_refs" => "sketch ids, comma separated",
                                    "sketch_ref" => "sketch id",
                                    "boolean" => "true / false",
                                    _ => p.desc,
                                };
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut values[i].1)
                                        .hint_text(hint)
                                        .desired_width(220.0),
                                );
                                if i == 0 && values.iter().all(|v| v.1.is_empty()) {
                                    r.request_focus();
                                }
                                // That focus comes back every frame, so a
                                // field's Esc is the form's Cancel.
                                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape))
                                {
                                    cancelled = true;
                                }
                                ui.end_row();
                            }
                        });
                    if let Some(e) = error {
                        ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e.as_str());
                    }
                    // OK waits for the required values (marked *); Enter is
                    // OK then, Esc Cancel.
                    let filled = spec
                        .params
                        .iter()
                        .zip(values.iter())
                        .all(|(p, (_, v))| !p.required || !v.trim().is_empty());
                    ui.horizontal(|ui| {
                        let r = ui
                            .add_enabled(filled, egui::Button::new("OK"))
                            .on_disabled_hover_text("Type the values marked * first");
                        crate::ui::mark(ui, ("dialog", "ok"), r.rect);
                        if r.clicked() || filled && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            run = true;
                        }
                        let r = ui.button("Cancel");
                        crate::ui::mark(ui, ("dialog", "cancel"), r.rect);
                        if r.clicked() {
                            cancelled = true;
                        }
                    });
                });
            if cancelled {
                open = false;
            }
            if run {
                let args = form_args(spec, values);
                match app.run(spec.name, args) {
                    Ok(v) => {
                        crate::form::after_command(app, spec.name, &v);
                        crate::assemble_ui::after_command(app, spec.name, &v);
                        keep = false;
                    }
                    // The command's message, as the status bar words it.
                    Err(e) => {
                        let full = crate::app::status_for_error(spec.name, &e);
                        let text = full
                            .strip_prefix(spec.title)
                            .and_then(|r| r.strip_prefix(": "))
                            .map_or(full.clone(), crate::wording::sentence);
                        *error = Some(text);
                    }
                }
            } else {
                keep = open;
            }
        }
        Dialog::Shortcuts => keep = crate::keymap::shortcuts_window(app, ctx),
        Dialog::ConfirmDelete { message, surface } => {
            let mut open = true;
            let (mut yes, mut no) = (false, false);
            egui::Window::new("Delete")
                .id(egui::Id::new("confirm_delete"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .pivot(egui::Align2::CENTER_CENTER)
                .default_pos(ctx.content_rect().center())
                .show(ctx, |ui| {
                    ui.label(message.as_str());
                    ui.separator();
                    ui.horizontal(|ui| {
                        let r = ui.button("Delete All");
                        crate::ui::mark(ui, ("confirm_delete", "yes"), r.rect);
                        yes = r.clicked();
                        let r = ui.button("Cancel");
                        crate::ui::mark(ui, ("confirm_delete", "no"), r.rect);
                        no = r.clicked();
                    });
                });
            if yes {
                let surface = *surface;
                app.delete_confirmed(surface);
                keep = false;
            } else {
                keep = open && !no;
            }
        }
        Dialog::About => {
            let mut open = true;
            egui::Window::new(format!("About {}", crate::branding::APP_NAME)).open(&mut open).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    crate::branding::logo(ui, 64.0);
                    ui.heading(crate::branding::APP_NAME);
                });
                ui.label(format!("Parametric CAD · version {}", env!("CARGO_PKG_VERSION")));
                ui.label("Pure-Rust B-rep kernel, constraint sketcher, feature timeline, STEP/STL/OBJ, MCP server.");
                if let Some(r) = &app.remote {
                    ui.label(format!("MCP bridge: {}", r.addr()));
                }
                crate::licences::section(ui);
            });
            keep = open;
        }
        Dialog::ModelingMode => {
            let mut open = true;
            let mut chosen = None;
            egui::Window::new("Modeling Mode").open(&mut open).collapsible(false).resizable(false).default_width(440.0).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.label(format!("Current mode: {}", app.session.document.modeling_mode().name()));
                if app.session.active_sketch.is_some() { ui.label("Finish the active sketch to change modeling mode."); }
                for (mode, label, description) in [
                    ("direct", "Change to direct modeling", "Discard the feature history and edit the current solid. Undo restores the previous history."),
                    ("suspend", "Suspend parametric", "Keep the original history and collect direct edits in one replacement block. Earlier features are held while suspended."),
                    ("parametric", "Resume parametric", "Capture new features after the current solid. The direct-edit block interrupts the earlier history; earlier edits do not reshape its solid."),
                ] {
                    let enabled = app.session.active_sketch.is_none() && app.session.document.modeling_mode().name() != if mode == "suspend" { "suspended" } else { mode }
                        && (mode != "suspend" || app.session.document.modeling_mode().is_parametric());
                    let r = ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(description);
                    crate::ui::mark(ui, ("modeling_mode", mode), r.rect);
                    ui.label(description);
                    if r.clicked() { chosen = Some(mode); }
                    ui.add_space(6.0);
                }
            });
            if let Some(mode) = chosen
                && app
                    .run("document.modeling_mode", json!({"mode": mode}))
                    .is_ok()
            {
                keep = false;
                app.status = format!(
                    "Modeling mode: {}",
                    app.session.document.modeling_mode().name()
                );
            } else {
                keep = open;
            }
        }
    }
    if keep {
        app.dialog = Some(dialog);
    }
}

/// A command form's description with its parameters named as the form's
/// rows label them ("A box cage 'size' …" reads "A box cage Size …").
fn form_description(spec: &CommandSpec) -> String {
    let mut d = spec.description.to_string();
    for p in spec.params {
        d = d.replace(
            &format!("'{}'", p.name),
            &crate::wording::parameter(spec.name, p.name),
        );
    }
    d
}

/// Edit > Preferences: the General page (Auto hide sketch) and the Library
/// page (the hubs, each a tab of the Data Panel: Add Folder…, Remove).
fn preferences_window(app: &mut CadApp, ctx: &egui::Context, dialog: &mut Dialog) -> bool {
    let Dialog::Preferences {
        page,
        hub_name,
        hub_path,
        drive,
        error,
        slot,
        slot_filter,
    } = dialog
    else {
        return false;
    };
    let mut open = true;
    egui::Window::new("Preferences")
        .id(egui::Id::new("preferences"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(460.0)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(page, PrefsPage::General, "General");
                ui.selectable_value(page, PrefsPage::Appearance, "Appearance");
                let r = ui.selectable_value(page, PrefsPage::Library, "Library");
                crate::ui::mark(ui, ("preferences", "library"), r.rect);
            });
            ui.separator();
            match page {
                PrefsPage::General => {
                    let mut hide = app.session.prefs.auto_hide_sketch;
                    if ui
                        .checkbox(&mut hide, "Auto hide sketch on feature creation")
                        .changed()
                    {
                        let _ = app.run("preferences.set", json!({"auto_hide_sketch": hide}));
                    }
                    crate::autosave::settings(app, ui);
                    marking_menu_section(app, ui, slot, slot_filter);
                }
                PrefsPage::Appearance => crate::appearance::settings(app, ui),
                PrefsPage::Library => {
                    library_page(app, ui, hub_name, hub_path, error);
                    drive_section(app, ui, drive, error);
                }
            }
        });
    open
}

/// Names of the marking menu's wedges, clockwise from the top.
const WEDGE_NAMES: [&str; 8] = [
    "Top",
    "Top right",
    "Right",
    "Bottom right",
    "Bottom",
    "Bottom left",
    "Left",
    "Top left",
];

/// The marking menu on the General page: the gestures switch and the eight
/// wedges of the first ring, each assignable to a built-in item or any
/// command (the commands of the spacebar search), with a reset to the defaults.
fn marking_menu_section(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    slot: &mut Option<usize>,
    filter: &mut String,
) {
    use egui::RichText;
    ui.separator();
    ui.strong("Marking menu");
    let mut gestures = app.session.prefs.marking_gestures;
    let r = ui
        .checkbox(&mut gestures, "Marking menu gestures")
        .on_hover_text(
            "Press the right button and flick towards a wedge to run it. A slower right-drag still orbits.",
        );
    crate::ui::mark(ui, ("preferences", "gestures"), r.rect);
    if r.changed() {
        let _ = app.run("preferences.set", json!({"marking_gestures": gestures}));
    }
    ui.label(
        RichText::new(
            "Off: a right-drag always orbits. On: a right-drag that covers 24 points within 0.3 s \
             runs the wedge it points to; start slower to orbit.",
        )
        .weak(),
    );
    ui.add_space(4.0);
    ui.label("Wedges of the first ring (a click in the ring or a flick runs them):");
    let ids = crate::marking_menu::slot_ids(app);
    let mut assign: Option<(usize, String)> = None;
    egui::Grid::new("preferences_slots")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            for (i, id) in ids.iter().enumerate() {
                ui.label(WEDGE_NAMES[i]);
                let text = crate::marking_menu::slot_label(id);
                let r = ui.selectable_label(*slot == Some(i), text);
                crate::ui::mark(ui, ("preferences_slot", WEDGE_NAMES[i]), r.rect);
                if r.on_hover_text("Choose what this wedge runs").clicked() {
                    *slot = if *slot == Some(i) { None } else { Some(i) };
                    filter.clear();
                }
                ui.end_row();
            }
        });
    if let Some(i) = *slot {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!("{}:", WEDGE_NAMES[i]));
            let r = ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text("Search commands")
                    .desired_width(220.0),
            );
            crate::ui::mark(ui, ("preferences", "slot_filter"), r.rect);
        });
        let all = [
            cad_api::Context::Always,
            cad_api::Context::Model,
            cad_api::Context::Sketch,
            cad_api::Context::BodySelected,
            cad_api::Context::FaceSelected,
            cad_api::Context::EdgeSelected,
            cad_api::Context::FeatureSelected,
            cad_api::Context::SketchEntitySelected,
            cad_api::Context::CanUndo,
            cad_api::Context::CanRedo,
            cad_api::Context::HasBodies,
            cad_api::Context::HasMeshBodies,
            cad_api::Context::Form,
        ];
        egui::ScrollArea::vertical()
            .id_salt("preferences_slot_list")
            .max_height(180.0)
            .show(ui, |ui| {
                let q = filter.trim().to_ascii_lowercase();
                if q.is_empty() {
                    for b in cad_api::MARKING_BUILTINS {
                        let r = ui.selectable_label(false, crate::marking_menu::slot_label(b));
                        crate::ui::mark(ui, ("preferences_slot_pick", b), r.rect);
                        if r.clicked() {
                            assign = Some((i, b.to_string()));
                        }
                    }
                } else {
                    for b in cad_api::MARKING_BUILTINS {
                        let label = crate::marking_menu::slot_label(b);
                        if label.to_ascii_lowercase().contains(&q) {
                            let r = ui.selectable_label(false, label);
                            crate::ui::mark(ui, ("preferences_slot_pick", b), r.rect);
                            if r.clicked() {
                                assign = Some((i, b.to_string()));
                            }
                        }
                    }
                }
                for m in cad_api::matching_commands(filter, &all) {
                    let r =
                        ui.selectable_label(false, format!("{} ({})", m.spec.title, m.spec.name));
                    crate::ui::mark(ui, ("preferences_slot_pick", m.spec.name), r.rect);
                    if r.clicked() {
                        assign = Some((i, m.spec.name.to_string()));
                    }
                }
            });
    }
    if let Some((i, id)) = assign {
        let mut ids = crate::marking_menu::slot_ids(app).to_vec();
        ids[i] = id;
        let _ = app.run("preferences.set", json!({"marking_slots": ids}));
        *slot = None;
    }
    ui.add_space(4.0);
    let r = ui
        .button("Reset to defaults")
        .on_hover_text("Repeat, PressPull, Redo, Hole, Sketch, Move/Copy, Undo, Delete");
    crate::ui::mark(ui, ("preferences", "slots_reset"), r.rect);
    if r.clicked() {
        let _ = app.run("preferences.set", json!({"marking_slots": []}));
        *slot = None;
    }
}

/// The Library page of the preferences.
fn library_page(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    hub_name: &mut String,
    hub_path: &mut String,
    error: &mut Option<String>,
) {
    use egui::RichText;
    ui.label(
        RichText::new(
            "Each hub is a folder (on this computer or a networked drive) shown as a tab of the Data Panel.",
        )
        .weak(),
    );
    let hubs = crate::data_panel::hub_rows(app);
    let mut remove = None;
    egui::Grid::new("preferences_hubs")
        .num_columns(4)
        .striped(true)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            ui.strong("Name");
            ui.strong("Kind");
            ui.strong("Path");
            ui.label("");
            ui.end_row();
            for h in &hubs {
                ui.label(&h.name);
                let drive = h.kind == "gdrive";
                ui.label(if drive { "Google Drive" } else { "Folder" });
                let shown = match (&h.account, drive) {
                    (Some(a), true) => format!("{} ({a})", h.path),
                    _ => h.path.clone(),
                };
                let path = RichText::new(shown).small();
                if h.ok {
                    ui.label(path);
                } else {
                    ui.label(path.color(crate::data_panel::WARN))
                        .on_hover_text(h.error.clone().unwrap_or_default());
                }
                let r = ui.small_button("Remove");
                crate::ui::mark(ui, ("preferences_remove", h.name.clone()), r.rect);
                if r.on_hover_text("Forget this hub (its files stay)")
                    .clicked()
                {
                    remove = Some(h.name.clone());
                }
                ui.end_row();
            }
        });
    if hubs.is_empty() {
        ui.label(RichText::new("No hub yet.").color(crate::data_panel::WARN));
    }
    if let Some(name) = remove {
        match app.run("library.remove_hub", json!({"name": name})) {
            Ok(_) => *error = None,
            Err(e) => *error = Some(crate::wording::sentence(&e.to_string())),
        }
        app.data_panel.mark_stale();
    }
    ui.separator();
    ui.strong("Add a hub");
    egui::Grid::new("preferences_add_hub")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label("Name");
            let r = ui.add(egui::TextEdit::singleline(hub_name).desired_width(260.0));
            crate::ui::mark(ui, ("preferences", "hub_name"), r.rect);
            ui.end_row();
            ui.label("Folder");
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(hub_path).desired_width(200.0));
                crate::ui::mark(ui, ("preferences", "hub_path"), r.rect);
                if ui
                    .button("Add Folder…")
                    .on_hover_text("Choose the folder")
                    .clicked()
                    && app.native_dialog_allowed("Add Folder")
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    *hub_path = dir.display().to_string();
                    if hub_name.trim().is_empty() {
                        *hub_name = dir
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                    }
                }
            });
            ui.end_row();
        });
    let ready = !hub_name.trim().is_empty() && !hub_path.trim().is_empty();
    let r = ui.add_enabled(ready, egui::Button::new("Add"));
    crate::ui::mark(ui, ("preferences", "add"), r.rect);
    if r.on_hover_text("Add the folder as a hub (it is created when missing)")
        .clicked()
    {
        match app.run(
            "library.add_hub",
            json!({"name": hub_name.trim(), "path": hub_path.trim(), "create": true}),
        ) {
            Ok(_) => {
                *error = None;
                hub_name.clear();
                hub_path.clear();
            }
            Err(e) => *error = Some(crate::wording::sentence(&e.to_string())),
        }
        app.data_panel.mark_stale();
    }
    if let Some(e) = error {
        ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e.as_str());
    }
}

/// The Add Google Drive… form of the Library page, and the sign-in in
/// progress.
fn drive_section(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    form: &mut Option<crate::data_panel::DriveForm>,
    error: &mut Option<String>,
) {
    use crate::data_panel::{DEFAULT_DRIVE_ROOT, DriveCreds, DriveForm};
    if let Some(login) = &app.data_panel.login {
        let (name, url) = (login.name.clone(), login.url.clone());
        ui.separator();
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Waiting for the browser… ({name})"));
            let r = ui.button("Cancel");
            crate::ui::mark(ui, ("preferences", "drive_cancel"), r.rect);
            if r.clicked() {
                crate::data_panel::cancel_drive_login(app);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Sign-in page:").weak().small());
            ui.label(egui::RichText::new(url).weak().small())
                .on_hover_text("Open it in a browser if none appeared");
        });
        return;
    }
    let Some(f) = form else {
        let r = ui
            .button("Add Google Drive…")
            .on_hover_text("A folder of your Google Drive as a hub, through Google's API");
        crate::ui::mark(ui, ("preferences", "add_drive"), r.rect);
        if r.clicked() {
            *form = Some(DriveForm {
                root_name: DEFAULT_DRIVE_ROOT.into(),
                ..Default::default()
            });
        }
        return;
    };
    ui.separator();
    ui.strong("Add Google Drive");
    ui.label(
        egui::RichText::new(
            "The client id and secret are those of an OAuth client (Desktop app) of a Google Cloud project; DeuteriumCAD sees only the files it creates.",
        )
        .weak()
        .small(),
    );
    egui::Grid::new("preferences_drive")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            for (label, key, text) in [
                ("Tab name", "drive_name", &mut f.name),
                ("Client id", "drive_client_id", &mut f.client_id),
                ("Client secret", "drive_client_secret", &mut f.client_secret),
                ("Root folder name", "drive_root", &mut f.root_name),
            ] {
                ui.label(label);
                let r = ui.add(
                    egui::TextEdit::singleline(text)
                        .desired_width(260.0)
                        .password(key == "drive_client_secret"),
                );
                crate::ui::mark(ui, ("preferences", key), r.rect);
                ui.end_row();
            }
        });
    let ready = !f.name.trim().is_empty() && !f.client_id.trim().is_empty();
    let mut close = false;
    ui.horizontal(|ui| {
        let r = ui.add_enabled(ready, egui::Button::new("Sign in"));
        crate::ui::mark(ui, ("preferences", "drive_sign_in"), r.rect);
        if r.on_hover_text("Opens Google's sign-in page in the browser")
            .clicked()
        {
            let name = f.name.trim().to_string();
            let creds = DriveCreds {
                client_id: f.client_id.trim().into(),
                client_secret: f.client_secret.trim().into(),
                root_name: if f.root_name.trim().is_empty() {
                    DEFAULT_DRIVE_ROOT.into()
                } else {
                    f.root_name.trim().into()
                },
                ..Default::default()
            };
            match crate::data_panel::start_drive_login(app, &name, creds) {
                Ok(()) => {
                    *error = None;
                    close = true;
                }
                Err(e) => *error = Some(e),
            }
        }
        if ui.button("Cancel").clicked() {
            close = true;
        }
    });
    if close {
        *form = None;
    }
}

/// The name cell of a parameter row: the name with a rename button, or the
/// rename field while it is renamed (Enter applies, Esc cancels).
fn param_name_cell(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    name: &str,
    rename: &mut Option<(String, String)>,
    error: &mut Option<String>,
    refresh: &mut bool,
) {
    match rename {
        Some((old, text)) if old == name => {
            let id = egui::Id::new(("param_rename_text", name));
            let r = ui.add(egui::TextEdit::singleline(text).id(id).desired_width(90.0));
            crate::ui::mark(ui, ("param_rename_text", name), r.rect);
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if r.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let new = text.trim().to_string();
                    match app.run("parameter.rename", json!({"old": name, "new": new})) {
                        Ok(_) => {
                            *error = None;
                            *refresh = true;
                        }
                        Err(e) => *error = Some(crate::wording::sentence(&e.to_string())),
                    }
                }
                *rename = None;
            }
        }
        _ => {
            ui.horizontal(|ui| {
                ui.label(name);
                let b = ui
                    .small_button("\u{270f}")
                    .on_hover_text("Rename (every reference follows)");
                crate::ui::mark(ui, ("param_rename", name), b.rect);
                if b.clicked() {
                    *rename = Some((name.to_string(), name.to_string()));
                }
            });
        }
    }
}

/// The Parameters window (Change Parameters): the user parameters
/// with their comments, then the model parameters, one per sketch
/// dimension, with their sketch and whether they are driven. Expressions are
/// edited in place (`parameter.set`; a model parameter takes a value or an
/// expression, a driven one neither), names with ✏ (`parameter.rename`),
/// and 🗑 removes a user parameter (`parameter.remove` refuses one that
/// something references, and the window says why).
fn parameters_window(app: &mut CadApp, ctx: &egui::Context, dialog: &mut Dialog) -> bool {
    let Dialog::Parameters {
        rows,
        model,
        stale,
        new_name,
        new_expr,
        rename,
        error,
    } = dialog
    else {
        return false;
    };
    if *stale {
        (*rows, *model) = param_rows(app);
        *stale = false;
    }
    let red = egui::Color32::from_rgb(255, 120, 100);
    let mut open = true;
    let mut refresh = false;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Dialog, "parameters");
    egui::Window::new("Parameters")
        .id(egui::Id::new("parameters"))
        .open(&mut open)
        .default_width(640.0)
        .resizable(true)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .show(ctx, |ui| {
            ui.strong("User Parameters");
            egui::Grid::new("params")
                .num_columns(5)
                .striped(true)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for h in ["Name", "Expression", "Value", "Comment"] {
                        ui.strong(h);
                    }
                    ui.label("");
                    ui.end_row();
                    for row in rows.iter_mut() {
                        param_name_cell(app, ui, &row.name, rename, error, &mut refresh);
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut row.expression).desired_width(160.0),
                        );
                        crate::ui::mark(ui, ("param_expr", row.name.as_str()), r.rect);
                        if r.lost_focus() {
                            match app.run(
                                "parameter.set",
                                json!({"name": row.name, "expression": row.expression}),
                            ) {
                                Ok(_) => refresh = true,
                                Err(e) => row.error = Some(crate::wording::sentence(&e.to_string())),
                            }
                        }
                        match &row.error {
                            Some(e) => {
                                ui.colored_label(red, e.as_str());
                            }
                            None => {
                                ui.label(row.value.as_str());
                            }
                        }
                        let c = ui
                            .add(egui::TextEdit::singleline(&mut row.comment).desired_width(140.0));
                        if c.lost_focus() {
                            let _ = app.run(
                                "parameter.set",
                                json!({"name": row.name, "expression": row.expression, "comment": row.comment}),
                            );
                        }
                        let b = ui.small_button("\u{1f5d1}").on_hover_text("Delete");
                        crate::ui::mark(ui, ("param_remove", row.name.as_str()), b.rect);
                        if b.clicked() {
                            // A parameter something references stays, with
                            // the reason (DIM-17 / Change
                            // Parameters).
                            match app.run("parameter.remove", json!({"name": row.name})) {
                                Ok(_) => {
                                    *error = None;
                                    refresh = true;
                                }
                                Err(e) => *error = Some(crate::wording::sentence(&e.to_string())),
                            }
                        }
                        ui.end_row();
                    }
                    ui.add(
                        egui::TextEdit::singleline(new_name)
                            .hint_text("name")
                            .desired_width(100.0),
                    );
                    let r = ui.add(
                        egui::TextEdit::singleline(new_expr)
                            .hint_text("expression, e.g. 10 mm")
                            .desired_width(160.0),
                    );
                    let add = ui.button("Add").clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    ui.label("");
                    ui.label("");
                    ui.end_row();
                    if add && !new_name.trim().is_empty() {
                        match app.run(
                            "parameter.set",
                            json!({"name": new_name.trim(), "expression": new_expr.trim()}),
                        ) {
                            Ok(_) => {
                                new_name.clear();
                                new_expr.clear();
                                *error = None;
                                refresh = true;
                            }
                            Err(e) => *error = Some(crate::wording::sentence(&e.to_string())),
                        }
                    }
                });
            if let Some(e) = error {
                ui.colored_label(red, e.as_str());
            }
            ui.separator();
            ui.strong("Model Parameters");
            if model.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "Every sketch dimension is a model parameter (d1, d2, …) listed here",
                    )
                    .weak(),
                );
            } else {
                egui::Grid::new("model_params")
                    .num_columns(6)
                    .striped(true)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for h in ["Name", "Expression", "Value", "Unit", "Sketch", "Driven"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for row in model.iter_mut() {
                            param_name_cell(app, ui, &row.name, rename, error, &mut refresh);
                            let r = ui
                                .add_enabled(
                                    !row.driven,
                                    egui::TextEdit::singleline(&mut row.expression)
                                        .desired_width(160.0),
                                )
                                .on_disabled_hover_text(
                                    "A driven dimension measures the geometry: make it driving to \
                                     give it a value",
                                );
                            crate::ui::mark(ui, ("param_expr", row.name.as_str()), r.rect);
                            if r.lost_focus() {
                                let value = json!(row.expression.trim());
                                match app.run(
                                    "parameter.set",
                                    json!({"name": row.name, "expression": value}),
                                ) {
                                    Ok(_) => refresh = true,
                                    Err(e) => row.error = Some(crate::wording::sentence(&e.to_string())),
                                }
                            }
                            match &row.error {
                                Some(e) => {
                                    ui.colored_label(red, e.as_str());
                                }
                                None => {
                                    ui.label(row.value.as_str());
                                }
                            }
                            ui.label(row.unit.as_str());
                            ui.label(row.sketch.as_str());
                            ui.label(if row.driven { "driven" } else { "" });
                            ui.end_row();
                        }
                    });
            }
            ui.separator();
            ui.label(egui::RichText::new("Units: nm, um, mm, cm, dm, m, km, thou, in, ft, yd, mi, nmi; deg, rad, grad, turn, arcmin, arcsec · functions: sin cos tan sqrt abs min max floor ceil round pow · reference other parameters and dimensions by name").weak().small());
        });
    if refresh {
        *stale = true;
    }
    open
}

pub(crate) fn form_args(spec: &CommandSpec, values: &[(String, String)]) -> Value {
    let mut obj = serde_json::Map::new();
    for (p, (_, v)) in spec.params.iter().zip(values) {
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        let parsed: Value = match p.ty {
            // Whole numbers stay integers ("3", not 3.0: ids must be).
            "integer" | "id" => v
                .parse::<i64>()
                .map(|n| json!(n))
                .or_else(|_| v.parse::<f64>().map(|n| json!(n)))
                .unwrap_or(json!(v)),
            "number" => json!(v),
            "expr" => json!(v),
            "boolean" => json!(matches!(v, "true" | "yes" | "1")),
            "label" if v.eq_ignore_ascii_case("auto") => json!("auto"),
            "vec2" | "vec3" | "label" => json!(
                v.split(',')
                    .map(|t| t.trim().to_string())
                    .collect::<Vec<_>>()
            ),
            "points" => json!(
                v.split(';')
                    .map(|pt| pt
                        .split(',')
                        .map(|t| t.trim().to_string())
                        .collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            ),
            "ids" => json!(
                v.split(',')
                    .filter_map(|t| t.trim().parse::<u64>().ok())
                    .collect::<Vec<_>>()
            ),
            "bodies" | "strings" => json!(
                v.split(',')
                    .map(|t| t.trim().to_string())
                    .collect::<Vec<_>>()
            ),
            "object" | "sketch_ref" => serde_json::from_str(v).unwrap_or(json!(v)),
            // A JSON list, else sketch ids separated by commas. A token
            // that is not a number is passed on as typed, so the command
            // says what is wrong instead of a section silently going.
            "sketch_refs" => serde_json::from_str::<Value>(v)
                .ok()
                .filter(Value::is_array)
                .unwrap_or_else(|| {
                    Value::Array(
                        v.split(',')
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                            .map(|t| t.parse::<u64>().map_or_else(|_| json!(t), |n| json!(n)))
                            .collect(),
                    )
                }),
            // Vertex pairs: "1-2, 3-4" (or JSON).
            "edges" => serde_json::from_str(v).unwrap_or_else(|_| {
                json!(
                    v.split([',', ';'])
                        .filter_map(|pair| {
                            let (a, b) = pair.trim().split_once(['-', ' '])?;
                            Some([a.trim().parse::<u64>().ok()?, b.trim().parse::<u64>().ok()?])
                        })
                        .collect::<Vec<_>>()
                )
            }),
            // Points: "x, y, z; x, y, z" (or JSON); each coordinate may carry
            // units, which the command layer converts.
            "points3" => serde_json::from_str(v).unwrap_or_else(|_| {
                json!(
                    v.split(';')
                        .map(|pt| pt
                            .split(',')
                            .map(|t| t.trim().to_string())
                            .collect::<Vec<_>>())
                        .collect::<Vec<_>>()
                )
            }),
            "array" => serde_json::from_str(v).unwrap_or(json!(v)),
            _ => json!(v),
        };
        obj.insert(p.name.to_string(), parsed);
    }
    Value::Object(obj)
}

/// Feature edit window (right side). Returns false when closed.
fn feature_edit_window(app: &mut CadApp, ctx: &egui::Context, dialog: &mut Dialog) -> bool {
    let has_picks = crate::tool_dialog::feature_has_picks(dialog);
    let Dialog::FeatureEdit {
        id,
        fields,
        created,
        undo_depth,
        picking_profiles,
        awaiting_profiles,
        error,
        selectors,
        active,
        cleared,
        tool,
    } = dialog
    else {
        return false;
    };
    let id = *id;
    let undo_depth = *undo_depth;
    let document_settings = app.session.document.settings();
    let Some(feature) = app.session.document.feature(id).cloned() else {
        return false;
    };
    if let FeatureKind::Blend(b) = &feature.kind {
        for field in fields.iter_mut() {
            match field.key {
                "radius" => {
                    field.label = if matches!(
                        b.kind,
                        cad_doc::BlendKind::Fillet {
                            length2: Some(_),
                            ..
                        }
                    ) {
                        "Length 1"
                    } else if b.deform_beyond_limit {
                        "Blend Size"
                    } else {
                        "Radius"
                    }
                }
                "auto_limit" => field.flag = b.auto_limit,
                "deform_beyond_limit" => field.flag = b.deform_beyond_limit,
                _ => {}
            }
        }
    }
    let title = format!("{} · {}", feature.kind_label(), feature.name);
    let mut keep = true;
    // Enter is OK unless a value box has the keyboard: there Enter
    // applies the value, and the next Enter is OK. Not while a pick is
    // pending (a plane being picked, picks waiting for Shift to come up)
    // nor while a field waits to be filled: Enter there would commit the
    // defaults.
    let enter_ok = app.session.active_sketch.is_none()
        && app.plane_pick.is_none()
        && app.shift_picks.is_empty()
        && !tool.as_ref().is_some_and(|t| t.pending.deferred)
        && !ctx.memory(|m| m.focused().is_some())
        && ctx.input(|i| i.key_pressed(egui::Key::Enter));
    // A row of the selection fields clicked (made active) or cleared, and
    // Clear All.
    let mut row_click: Option<(crate::tool_dialog::RowRef, bool)> = None;
    let mut clear_all = false;
    // The All button: every profile, and nothing to wait for.
    let mut take_all = false;
    let mut apply: Option<Value> = None;
    let mut ok = false;
    let mut cancel = false;
    let status = app.session.document.status(id);
    // The feature's messages as the user reads them ("invalid profile:" and
    // the like are words for an agent).
    let messages: Vec<String> = app
        .session
        .document
        .result(id)
        .map(|r| {
            r.messages
                .iter()
                .map(|m| crate::wording::for_user(m))
                .collect()
        })
        .unwrap_or_default();
    // The mesh bodies a mesh feature can take: (id, name).
    let meshes: Vec<(String, String)> = app
        .session
        .document
        .bodies()
        .iter()
        .filter(|(_, b)| b.is_mesh())
        .map(|(id, _)| (body_id_to_string(*id), app.session.body_name(*id)))
        .collect();
    // The solid bodies a Combine can take: those that exist just before it
    // (id, name).
    let solids: Vec<(String, String)> = {
        let doc = &app.session.document;
        let at = doc.def().index_of(id).unwrap_or(0);
        let before = if at <= doc.def().active_count() {
            doc.bodies_at(at)
        } else {
            doc.bodies().clone()
        };
        before
            .iter()
            .filter(|(_, b)| !b.is_mesh())
            .map(|(id, _)| (body_id_to_string(*id), app.session.body_name(*id)))
            .collect()
    };
    // What Generate Face Groups made of the body, shown as the preview.
    let group_count = match &feature.kind {
        FeatureKind::FaceGroups(g) => app
            .session
            .document
            .body(g.body.0)
            .map(|b| b.mesh_groups.as_ref().map_or(0, |m| m.count)),
        _ => None,
    };
    let is_profile_feature = matches!(
        feature.kind,
        FeatureKind::Extrude(_) | FeatureKind::Revolve(_)
    );
    let profile_count = match &feature.kind {
        FeatureKind::Extrude(e) => e.profiles.len(),
        FeatureKind::Revolve(r) => r.profiles.len(),
        _ => 0,
    };
    // An extrude's planar faces (an extrude of faces has no sketch).
    let (face_count, sketchless) = match &feature.kind {
        FeatureKind::Extrude(e) => (e.faces.len(), e.sketch().is_none()),
        _ => (0, false),
    };
    // What each selection field shows ("Select", "3 edges"): a field
    // emptied with its × shows Select while the feature waits.
    let selector_texts: Vec<String> = selectors
        .iter()
        .map(|s| {
            let waiting = *awaiting_profiles && (cleared.is_empty() || cleared.contains(&s.key));
            crate::selector::field_text(app, id, *s, waiting)
        })
        .collect();
    // The tool's fields pick on the bodies before the feature.
    crate::selector::sync_pick_scene(app, id);
    let tool_texts: Vec<String> = tool.as_ref().map_or_else(Vec::new, |t| {
        t.pending
            .inputs
            .iter()
            .map(|f| crate::tool_dialog::field_text_in(app, &t.pending, f, true))
            .collect()
    });
    let order = crate::tool_dialog::rows(selectors, tool.as_deref(), is_profile_feature);
    // What the active field wants, for the line under the fields.
    let ask: Option<String> = if *picking_profiles {
        Some("select a profile or a planar face".into())
    } else if let Some(i) = *active {
        selectors
            .get(i)
            .map(|s| format!("select {}", s.takes.noun()))
    } else {
        tool.as_ref().and_then(|t| {
            t.pending
                .active
                .and_then(|i| t.pending.inputs.get(i))
                .map(|f| f.input.ask())
        })
    };
    // Inside the viewport, top-right, just below the view buttons: clear of the
    // properties panel and of the view buttons themselves (`crate::dock`). The
    // right edge is the window's pivot, so egui keeps it there whatever width
    // the window measures.
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Dialog, "feature_dialog");
    egui::Window::new(title)
        .id(egui::Id::new("feature_dialog"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(320.0)
        .show(ctx, |ui| {
            let mut changes = serde_json::Map::new();
            egui::Grid::new("feature_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    // The selection fields, in the tool's order: the active
                    // one takes the clicks in the viewport until OK or
                    // Cancel; clicking a field makes it the active one
                    // (clicking the active one again keeps it so);
                    // its × empties it.
                    for (n, row) in order.iter().enumerate() {
                        use crate::tool_dialog::RowRef;
                        match *row {
                            RowRef::Native(i) => {
                                let s = selectors[i];
                                let text = selector_texts.get(i).cloned().unwrap_or_default();
                                let tip = format!(
                                    "Click here, then {} in the viewport: a click adds, a click \
                                     on a picked one removes it, Shift adds, Ctrl toggles",
                                    s.takes.noun()
                                );
                                let filled = text != "Select";
                                let c = crate::tool_dialog::selection_row(
                                    ui,
                                    s.key,
                                    n,
                                    s.label,
                                    &text,
                                    *active == Some(i),
                                    filled,
                                    &tip,
                                );
                                if c.clear || c.activate {
                                    row_click = Some((*row, c.clear));
                                }
                            }
                            RowRef::Tool(i) => {
                                let Some(t) = tool.as_ref() else { continue };
                                let f = &t.pending.inputs[i];
                                let tip =
                                    format!("Click here, then {} in the viewport", f.input.ask());
                                let c = crate::tool_dialog::selection_row(
                                    ui,
                                    f.input.key,
                                    n,
                                    f.input.label,
                                    tool_texts.get(i).map_or("Select", String::as_str),
                                    active.is_none()
                                        && !*picking_profiles
                                        && t.pending.active == Some(i),
                                    !f.held.is_empty(),
                                    &tip,
                                );
                                if c.clear || c.activate {
                                    row_click = Some((*row, c.clear));
                                }
                            }
                            RowRef::Profiles => {}
                        }
                    }
                    if is_profile_feature {
                        ui.label("Profiles");
                        ui.horizontal(|ui| {
                            let faces = match face_count {
                                0 => String::new(),
                                1 => "1 face".to_string(),
                                n => format!("{n} faces"),
                            };
                            let txt = if *awaiting_profiles {
                                egui::RichText::new("Select").strong()
                            } else if sketchless {
                                egui::RichText::new(faces)
                            } else if profile_count == 0 && face_count == 0 {
                                egui::RichText::new("All")
                            } else if face_count == 0 {
                                egui::RichText::new(format!("{profile_count} selected"))
                            } else if profile_count == 0 {
                                egui::RichText::new(format!("all profiles, {faces}"))
                            } else {
                                egui::RichText::new(format!("{profile_count} selected, {faces}"))
                            };
                            let r = ui.selectable_label(*picking_profiles, txt).on_hover_text(
                                "Click inside profiles or on planar faces in the viewport to add \
                                 them; click a picked one again to remove it",
                            );
                            crate::ui::mark(ui, ("selector", "profiles"), r.rect);
                            if r.clicked() {
                                row_click = Some((crate::tool_dialog::RowRef::Profiles, false));
                            }
                            if !*awaiting_profiles {
                                let x = ui
                                    .small_button("×")
                                    .on_hover_text("Clear the profiles and planar faces");
                                crate::ui::mark(ui, ("selector_clear", "profiles"), x.rect);
                                if x.clicked() {
                                    row_click = Some((crate::tool_dialog::RowRef::Profiles, true));
                                }
                            }
                            if (profile_count > 0 || *awaiting_profiles)
                                && ui
                                    .small_button("All")
                                    .on_hover_text("Use every profile of the sketch")
                                    .clicked()
                            {
                                changes.insert("profiles".into(), json!([]));
                                take_all = true;
                            }
                        });
                        ui.end_row();
                    }
                    // Combine's target as the dialog shows it (its tools
                    // list leaves it out).
                    let fields_target: Option<String> = fields
                        .iter()
                        .find(|f| f.kind == FieldKind::Body)
                        .map(|f| f.value.clone());
                    for f in fields.iter_mut() {
                        ui.label(f.label);
                        match f.kind {
                            FieldKind::Expr
                            | FieldKind::Text
                            | FieldKind::Vec2
                            | FieldKind::Vec3
                            | FieldKind::Size3 => {
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut f.value).desired_width(170.0),
                                );
                                crate::ui::mark(ui, ("field", f.key), r.rect);
                                if r.lost_focus() {
                                    let v: Value = match f.kind {
                                        FieldKind::Expr | FieldKind::Text => json!(f.value.trim()),
                                        FieldKind::Vec2 | FieldKind::Vec3 => json!(
                                            f.value
                                                .split(',')
                                                .map(|t| t.trim().to_string())
                                                .collect::<Vec<_>>()
                                        ),
                                        FieldKind::Size3 => json!(
                                            f.value
                                                .split(',')
                                                .map(|t| t.trim().to_string())
                                                .collect::<Vec<_>>()
                                        ),
                                        _ => Value::Null,
                                    };
                                    changes.insert(f.key.into(), v);
                                }
                            }
                            FieldKind::Direction => {
                                let before = f.value.clone();
                                let key = f.key;
                                let r = egui::ComboBox::from_id_salt(f.key)
                                    .selected_text(crate::wording::choice(f.key, &f.value))
                                    .show_ui(ui, |ui| {
                                        for d in ["normal", "reverse", "symmetric"] {
                                            let r = ui.selectable_value(
                                                &mut f.value,
                                                d.to_string(),
                                                crate::wording::choice(key, d),
                                            );
                                            crate::ui::mark(ui, ("option", key, d), r.rect);
                                        }
                                    });
                                crate::ui::mark(ui, ("field", key), r.response.rect);
                                if f.value != before {
                                    changes.insert(f.key.into(), json!(f.value));
                                }
                            }
                            FieldKind::Operation => {
                                let before = f.value.clone();
                                let key = f.key;
                                let r = egui::ComboBox::from_id_salt(f.key)
                                    .selected_text(crate::wording::choice(f.key, &f.value))
                                    .show_ui(ui, |ui| {
                                        for d in ["new", "join", "cut", "intersect"] {
                                            let r = ui.selectable_value(
                                                &mut f.value,
                                                d.to_string(),
                                                crate::wording::choice(key, d),
                                            );
                                            crate::ui::mark(ui, ("option", key, d), r.rect);
                                        }
                                    });
                                crate::ui::mark(ui, ("field", key), r.response.rect);
                                if f.value != before {
                                    changes.insert(f.key.into(), json!(f.value));
                                }
                            }
                            FieldKind::Bool => {
                                let mut r = ui.checkbox(&mut f.flag, "");
                                if f.key == "deform_beyond_limit" {
                                    r = r.on_hover_text("Continue past the fitted radius with a tangent non-circular curve. Enables Auto Limit; geometry that cannot form a valid solid retains the capped round.");
                                } else if f.key == "auto_limit" {
                                    r = r.on_hover_text("Keep a valid blend and show the applied size when the requested size is too large.");
                                }
                                crate::ui::mark(ui, ("field", f.key), r.rect);
                                if r.changed() {
                                    changes.insert(f.key.into(), json!(f.flag));
                                }
                            }
                            FieldKind::Number(unit) => {
                                let unit = match unit {
                                    "deg" => document_settings.angle_unit.symbol(),
                                    "mm" => document_settings.length_unit.symbol(),
                                    other => other,
                                };
                                ui.horizontal(|ui| {
                                    let r = ui.add(
                                        egui::TextEdit::singleline(&mut f.value)
                                            .desired_width(80.0),
                                    );
                                    ui.label(egui::RichText::new(unit).weak());
                                    if r.lost_focus() {
                                        changes.insert(f.key.into(), json!(f.value.trim()));
                                    }
                                });
                            }
                            FieldKind::Choice(options) => {
                                let before = f.value.clone();
                                let key = f.key;
                                // The specified words, not the command's (`crate::wording`).
                                let choice_label = |value: &str| crate::wording::choice(key, value);
                                let r = egui::ComboBox::from_id_salt(f.key)
                                    .selected_text(choice_label(&f.value))
                                    .show_ui(ui, |ui| {
                                        for d in options {
                                            let r = ui.selectable_value(
                                                &mut f.value,
                                                d.to_string(),
                                                choice_label(d),
                                            );
                                            crate::ui::mark(ui, ("option", key, *d), r.rect);
                                        }
                                    });
                                crate::ui::mark(ui, ("field", f.key), r.response.rect);
                                if f.value != before {
                                    changes.insert(f.key.into(), json!(f.value));
                                }
                            }
                            FieldKind::PullDirection => {
                                let before = f.value.clone();
                                let key = f.key;
                                ui.horizontal(|ui| {
                                    let r = egui::ComboBox::from_id_salt(f.key)
                                        .selected_text(f.value.as_str())
                                        .show_ui(ui, |ui| {
                                            for d in ["XY", "XZ", "YZ"] {
                                                let r = ui.selectable_value(
                                                    &mut f.value,
                                                    d.to_string(),
                                                    d,
                                                );
                                                crate::ui::mark(ui, ("option", key, d), r.rect);
                                            }
                                        });
                                    crate::ui::mark(ui, ("field", key), r.response.rect);
                                    let picking = app.plane_pick == Some(PlanePick::DraftPull);
                                    let r = ui.selectable_label(picking, "Select").on_hover_text(
                                        "Pick a plane or planar face in the viewport as the \
                                             pull direction",
                                    );
                                    crate::ui::mark(ui, ("pick", key), r.rect);
                                    if r.clicked() {
                                        if picking {
                                            app.plane_pick = None;
                                            app.reset_status();
                                        } else {
                                            app.plane_pick = Some(PlanePick::DraftPull);
                                            app.status = "Draft: select a plane or planar face \
                                                          for the pull direction"
                                                .into();
                                        }
                                    }
                                });
                                if f.value != before {
                                    changes.insert(f.key.into(), json!(f.value));
                                }
                            }
                            FieldKind::Body => {
                                let before = f.value.clone();
                                let key = f.key;
                                let shown = solids
                                    .iter()
                                    .find(|(b, _)| *b == f.value)
                                    .map_or(f.value.clone(), |(_, n)| n.clone());
                                let r = egui::ComboBox::from_id_salt(f.key)
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        for (b, n) in &solids {
                                            let r = ui.selectable_value(&mut f.value, b.clone(), n);
                                            crate::ui::mark(
                                                ui,
                                                ("option", key, b.as_str()),
                                                r.rect,
                                            );
                                        }
                                    });
                                crate::ui::mark(ui, ("field", f.key), r.response.rect);
                                if f.value != before {
                                    changes.insert(f.key.into(), json!(f.value));
                                }
                            }
                            FieldKind::Bodies => {
                                // Every body before the feature but the
                                // target, ticked when it is a tool.
                                let target = fields_target.clone();
                                let mut chosen: Vec<String> = f
                                    .value
                                    .split(',')
                                    .map(str::trim)
                                    .filter(|t| !t.is_empty())
                                    .map(str::to_string)
                                    .collect();
                                let mut changed = false;
                                ui.vertical(|ui| {
                                    for (b, n) in
                                        solids.iter().filter(|(b, _)| Some(b) != target.as_ref())
                                    {
                                        let mut on = chosen.contains(b);
                                        let r = ui.checkbox(&mut on, n);
                                        crate::ui::mark(ui, ("option", f.key, b.as_str()), r.rect);
                                        if r.changed() {
                                            if on {
                                                chosen.push(b.clone());
                                            } else {
                                                chosen.retain(|c| c != b);
                                            }
                                            changed = true;
                                        }
                                    }
                                });
                                if changed {
                                    f.value = chosen.join(",");
                                    changes.insert(f.key.into(), json!(chosen));
                                }
                            }
                            FieldKind::MeshBody => {
                                let before = f.value.clone();
                                let shown = meshes
                                    .iter()
                                    .find(|(b, _)| *b == f.value)
                                    .map_or(f.value.clone(), |(_, n)| n.clone());
                                egui::ComboBox::from_id_salt(f.key)
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        for (b, n) in &meshes {
                                            ui.selectable_value(&mut f.value, b.clone(), n);
                                        }
                                    });
                                if f.value != before {
                                    changes.insert(f.key.into(), json!([f.value]));
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
            if fields.is_empty() && !is_profile_feature {
                ui.label(egui::RichText::new("No editable parameters").weak());
            }
            if let FeatureKind::Sketch(_) = feature.kind
                && ui.button("Edit sketch").clicked()
            {
                let _ = app.run("sketch.activate", json!({"id": id.0}));
                app.enter_sketch_view();
                keep = false;
            }
            if let Some(n) = group_count {
                ui.label(
                    egui::RichText::new(format!("{n} face group{}", if n == 1 { "" } else { "s" }))
                        .weak(),
                );
            }
            match status {
                cad_doc::FeatureStatus::Error => {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 120, 100),
                        crate::wording::sentence(messages.first().map_or("failed", |m| m.as_str())),
                    );
                }
                cad_doc::FeatureStatus::Warning => {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 200, 100),
                        messages
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "warning".into()),
                    );
                }
                _ => {}
            }
            // What a mesh feature made of the body, live: the triangle
            // counts of an edit, the deviation of a conversion.
            if matches!(
                feature.kind,
                FeatureKind::MeshEdit(_) | FeatureKind::ConvertMesh(_)
            ) {
                let skip = usize::from(matches!(
                    status,
                    cad_doc::FeatureStatus::Error | cad_doc::FeatureStatus::Warning
                ));
                for m in messages.iter().skip(skip).take(3) {
                    ui.label(egui::RichText::new(m).weak());
                }
            }
            if let Some(e) = error {
                ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e.as_str());
            }
            ui.separator();
            if let Some(what) = &ask {
                let mut c = what.chars();
                let first: String = c
                    .next()
                    .map(|x| x.to_uppercase().collect())
                    .unwrap_or_default();
                ui.label(
                    egui::RichText::new(format!("{first}{} in the viewport", c.as_str())).weak(),
                );
            }
            let foot = crate::tool_dialog::footer(
                ui,
                has_picks || is_profile_feature && !*awaiting_profiles,
                !*awaiting_profiles,
                "Select first: a field is empty",
                if *created { "live preview" } else { "editing" },
            );
            ok |= foot.ok;
            cancel |= foot.cancel;
            clear_all |= foot.clear_all;
            if !changes.is_empty() {
                apply = Some(Value::Object(changes));
            }
        });
    if let Some(changes) = apply {
        let depth = app.session.document.undo_depth();
        // A new choice (a type, a method) can bring other fields.
        let chose = changes.as_object().is_some_and(|c| {
            fields
                .iter()
                .any(|f| matches!(f.kind, FieldKind::Choice(_)) && c.contains_key(f.key))
                || c.contains_key("deform_beyond_limit")
                || c.contains_key("auto_limit")
        });
        match app.run(
            "feature.edit",
            json!({"id": id.0, "changes": changes.clone()}),
        ) {
            Ok(_) => {
                *error = None;
                // The tool run keeps what was typed, for a run of its
                // command again.
                if let (Some(t), Value::Object(c)) = (tool.as_mut(), &changes) {
                    if matches!(&feature.kind, FeatureKind::Blend(b) if matches!(b.kind, cad_doc::BlendKind::Fillet { .. }))
                    {
                        let obsolete: &[&str] = match c.get("type").and_then(Value::as_str) {
                            Some("two_lengths") => {
                                &["chord", "radii", "transition", "deform_beyond_limit"]
                            }
                            Some("radius") => &["length2"],
                            _ => &[],
                        };
                        for key in obsolete {
                            t.edits.remove(*key);
                        }
                    }
                    for (k, v) in c {
                        t.edits.insert(k.clone(), v.clone());
                    }
                }
                if chose
                    && let Dialog::FeatureEdit { fields: fresh, .. } =
                        Dialog::feature_edit(&app.session, id, *created)
                {
                    *fields = fresh;
                }
                sync_blend_limit_fields(&app.session, id, fields);
            }
            Err(e) => *error = Some(crate::wording::sentence(&e.to_string())),
        }
        if take_all && *awaiting_profiles {
            let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": false}));
            app.session.document.collapse_undo(depth);
            *awaiting_profiles = false;
        }
    }
    if enter_ok && !*awaiting_profiles {
        ok = true;
    }
    // A selection row clicked: the field becomes the active one, or its ×
    // empties it; Clear All empties them all.
    if let Some((row, clear)) = row_click {
        use crate::tool_dialog::RowRef;
        if clear {
            crate::tool_dialog::clear_feature_row(app, dialog, row);
            return true;
        }
        if let Dialog::FeatureEdit {
            active,
            picking_profiles,
            tool,
            ..
        } = dialog
        {
            match row {
                RowRef::Native(i) => {
                    *active = Some(i);
                    *picking_profiles = false;
                    if let Some(t) = tool {
                        t.pending.active = None;
                    }
                }
                RowRef::Tool(i) => {
                    *active = None;
                    *picking_profiles = false;
                    if let Some(t) = tool {
                        t.pending.active = Some(i);
                    }
                }
                RowRef::Profiles => {
                    *active = None;
                    *picking_profiles = true;
                    if let Some(t) = tool {
                        t.pending.active = None;
                    }
                }
            }
        }
        crate::tool_dialog::say(app);
        return true;
    }
    if clear_all {
        crate::tool_dialog::clear_all_feature(app, dialog);
        return true;
    }
    if ok {
        keep = false;
        app.plane_pick = None;
        // Picks still waiting for Shift to come up count.
        crate::selector::shift::apply(app, dialog);
        crate::tool_dialog::apply_deferred(app, dialog);
        // The command and every change made in its dialog are one undo
        // step (OK commits one step), as `Dialog::ok` makes them.
        app.session.document.collapse_undo(undo_depth);
        if let Dialog::FeatureEdit { tool: Some(t), .. } = dialog {
            let (start, made) = (t.pending.selection.clone(), t.made.clone());
            crate::tool_dialog::settle_selection(app, &start, &made);
        }
    }
    if cancel {
        let d = dialog.clone();
        d.cancel(app);
        keep = false;
    }
    keep
}

// ---------------------------------------------------------------------
// Command palette (operator search)
// ---------------------------------------------------------------------

/// Palette state.
#[derive(Clone, Debug, Default)]
pub struct Palette {
    /// Open?
    pub open: bool,
    /// Query text.
    pub query: String,
    /// Highlighted row.
    pub selected: usize,
    /// Focus the text field on the next frame.
    pub focus: bool,
    /// Contexts when opened.
    pub contexts: Vec<Context>,
    /// Recently run entries (most recent first), by action key.
    pub recent: Vec<String>,
}

/// Extra palette entries that are not registry commands.
struct Extra {
    title: &'static str,
    description: &'static str,
    category: &'static str,
    contexts: &'static [Context],
    action: &'static str,
}

const EXTRAS: &[Extra] = &[
    // Two entries for `sketch.import_drawing` (INSERT panel).
    Extra {
        title: "Insert SVG",
        description: "Place an SVG drawing's curves in a sketch (svg vector logo outline laser import)",
        category: "Insert",
        contexts: &[Context::Model, Context::Sketch],
        action: "insert_svg",
    },
    Extra {
        title: "Insert DXF",
        description: "Place a DXF drawing's curves in a sketch, by layer (dxf cad drawing laser import)",
        category: "Insert",
        contexts: &[Context::Model, Context::Sketch],
        action: "insert_dxf",
    },
    // UTILITIES > MAKE > Export Mesh: the form over `io.export`.
    Extra {
        title: "Export Mesh",
        description: "Save bodies as an STL, OBJ or 3MF mesh for a slicer: format, units and refinement, with the triangle count (3d print slicer stl 3mf obj)",
        category: "File",
        contexts: &[Context::HasBodies],
        action: "export_mesh",
    },
    // The constraint tools: applied to a selection they fit, else started
    // (`sketch_mode::constrain::start`), so they are there in any sketch.
    Extra {
        title: "Horizontal/Vertical constraint",
        description: "Lines horizontal or vertical, whichever is nearer; or two points lined up",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:horizontal_vertical",
    },
    Extra {
        title: "Horizontal constraint",
        description: "Lines horizontal, or two points at one height",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:horizontal",
    },
    Extra {
        title: "Vertical constraint",
        description: "Lines vertical, or two points one above the other",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:vertical",
    },
    Extra {
        title: "Coincident constraint",
        description: "Two points, or a point and a curve",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:coincident",
    },
    Extra {
        title: "Tangent constraint",
        description: "A line, arc or circle and an arc or circle",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:tangent",
    },
    Extra {
        title: "Equal constraint",
        description: "Lengths of lines or radii of arcs and circles, as the first",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:equal",
    },
    Extra {
        title: "Parallel constraint",
        description: "Two lines",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:parallel",
    },
    Extra {
        title: "Perpendicular constraint",
        description: "Two lines, or a line and an arc or circle",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:perpendicular",
    },
    Extra {
        title: "Fix/UnFix",
        description: "Lock geometry where it is, or release it",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:fix",
    },
    Extra {
        title: "Midpoint constraint",
        description: "A point to the middle of a line or arc",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:midpoint",
    },
    Extra {
        title: "Concentric constraint",
        description: "Circles, arcs or ellipses about the centre of the first",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:concentric",
    },
    Extra {
        title: "Collinear constraint",
        description: "Lines onto the line of the first",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:collinear",
    },
    Extra {
        title: "Symmetry constraint",
        description: "Two points, lines or arcs/circles, then the line of symmetry",
        category: "Constrain",
        contexts: &[Context::Sketch],
        action: "constrain:symmetric",
    },
    Extra {
        title: "Save As…",
        description: "Save the document under a new name",
        category: "File",
        contexts: &[Context::Always],
        action: "save_as",
    },
    Extra {
        title: "Toggle data panel",
        description: "Show or hide the Data Panel: the library's projects, folders and designs (Ctrl+Alt+P)",
        category: "View",
        contexts: &[Context::Always],
        action: "data_panel",
    },
    Extra {
        title: "Save to File…",
        description: "Save the document as a plain .cadt file outside the library",
        category: "File",
        contexts: &[Context::Always],
        action: "save_to_file",
    },
    Extra {
        title: "Preferences…",
        description: "Edit > Preferences: general settings and the library hubs",
        category: "Edit",
        contexts: &[Context::Always],
        action: "preferences",
    },
    Extra {
        title: "Toggle grid",
        description: "Show or hide the grid",
        category: "View",
        contexts: &[Context::Always],
        action: "grid",
    },
    Extra {
        title: "Toggle origin planes",
        description: "Show or hide the origin planes and axes",
        category: "View",
        contexts: &[Context::Always],
        action: "origin",
    },
    Extra {
        title: "Show all sketches",
        description: "Turn on the light bulb of every sketch",
        category: "View",
        contexts: &[Context::Model],
        action: "show_all_sketches",
    },
    Extra {
        title: "Hide all sketches",
        description: "Turn off the light bulb of every sketch",
        category: "View",
        contexts: &[Context::Model],
        action: "hide_all_sketches",
    },
    Extra {
        title: "Toggle auto hide sketch",
        description: "Hide a sketch when the first extrude or revolve uses it (Preferences)",
        category: "Edit",
        contexts: &[Context::Always],
        action: "auto_hide_sketch",
    },
    Extra {
        title: "Toggle orthographic",
        description: "Switch projection",
        category: "View",
        contexts: &[Context::Always],
        action: "ortho",
    },
    Extra {
        title: "Toggle browser",
        description: "Show or hide the browser panel",
        category: "View",
        contexts: &[Context::Always],
        action: "browser",
    },
    Extra {
        title: "Toggle messages",
        description: "Show or hide the messages panel",
        category: "View",
        contexts: &[Context::Always],
        action: "messages",
    },
    Extra {
        title: "Toggle properties",
        description: "Show or hide the properties panel",
        category: "View",
        contexts: &[Context::Always],
        action: "properties",
    },
    Extra {
        title: "Toggle timeline",
        description: "Show or hide the timeline",
        category: "View",
        contexts: &[Context::Always],
        action: "timeline",
    },
    Extra {
        title: "Toggle sketch palette",
        description: "Show or hide the floating sketch palette",
        category: "View",
        contexts: &[Context::Sketch],
        action: "sketch_palette",
    },
    Extra {
        title: "Reset layout",
        description: "Show every panel, dock the sketch palette, restore the panel widths",
        category: "View",
        contexts: &[Context::Always],
        action: "reset_layout",
    },
    Extra {
        title: "Toggle object snap",
        description: "Snap to sketch geometry and infer constraints while sketching",
        category: "Sketch",
        contexts: &[Context::Sketch],
        action: "object_snap",
    },
    Extra {
        title: "Toggle snap to grid",
        description: "Snap the cursor to the grid while sketching",
        category: "Sketch",
        contexts: &[Context::Sketch],
        action: "grid_snap",
    },
    Extra {
        title: "Look at sketch",
        description: "View normal to the active sketch plane",
        category: "View",
        contexts: &[Context::Sketch],
        action: "look_at",
    },
    Extra {
        title: "Keyboard shortcuts",
        description: "Show the shortcut list",
        category: "Help",
        contexts: &[Context::Always],
        action: "shortcuts",
    },
];

/// The default keyboard shortcut of a command, when it has one (the keys
/// the user has changed are in [`crate::keymap::Keymap`]).
pub fn shortcut_for(name: &str) -> String {
    crate::keymap::default_label(name)
}

/// The title of a command-search extra.
pub fn extra_title(action: &str) -> Option<&'static str> {
    EXTRAS.iter().find(|e| e.action == action).map(|e| e.title)
}

/// Category display order for the "everything available" listing.
const CATEGORY_ORDER: &[&str] = &[
    "Sketch",
    "Constrain",
    "Create",
    "Modify",
    "Construct",
    "Inspect",
    "Timeline",
    "Parameters",
    "Edit",
    "File",
    "View",
    "Help",
];

fn category_rank(c: &str) -> usize {
    CATEGORY_ORDER
        .iter()
        .position(|x| *x == c)
        .unwrap_or(CATEGORY_ORDER.len())
}

impl Palette {
    /// Opens the palette for the session's current contexts.
    pub fn open_at(&mut self, session: &Session) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
        self.contexts = session.contexts();
    }

    /// Records a run action at the top of the recent list.
    pub fn record(&mut self, key: &str) {
        self.recent.retain(|k| k != key);
        self.recent.insert(0, key.to_string());
        self.recent.truncate(8);
    }
}

#[derive(Clone)]
enum Entry {
    Command(&'static CommandSpec),
    Extra(&'static Extra),
    SetParam { name: String, expr: String },
}

impl Entry {
    fn key(&self) -> String {
        match self {
            Entry::Command(c) => c.name.to_string(),
            Entry::Extra(e) => format!("extra:{}", e.action),
            Entry::SetParam { .. } => "param".into(),
        }
    }

    /// The shortcut id of the entry (`None` for a parameter row).
    fn binding_id(&self) -> Option<String> {
        match self {
            Entry::SetParam { .. } => None,
            e => Some(e.key()),
        }
    }
}

struct Row {
    entry: Entry,
    title: String,
    subtitle: String,
    highlight: Vec<usize>,
    score: i32,
    shortcut: String,
    section: &'static str,
}

fn hidden_in_palette(name: &str) -> bool {
    matches!(
        name,
        "select.get"
            | "select.set"
            | "feature.get"
            // The manipulators' anchors, for agents (the GUI draws them).
            | "feature.handles"
            | "sketch.info"
            | "body.faces"
            | "feature.list"
            | "body.list"
            | "parameter.list"
            | "document.info"
            | "preferences.set"
            // Listed as Insert SVG and Insert DXF (`EXTRAS`).
            | "sketch.import_drawing"
            | "sketch.inspect_drawing"
    )
}

/// Parses `name = expression` into a parameter quick-set.
fn parse_param_set(query: &str) -> Option<(String, String)> {
    let (name, expr) = query.split_once('=')?;
    let name = name.trim();
    let expr = expr.trim();
    let valid = !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    (valid && !expr.is_empty()).then(|| (name.to_string(), expr.to_string()))
}

fn rows(app: &CadApp) -> Vec<Row> {
    let palette = &app.palette;
    let contexts = &palette.contexts;
    let query = palette.query.trim();
    let mut out: Vec<Row> = Vec::new();
    if let Some((name, expr)) = parse_param_set(query) {
        let exists = app.session.document.parameters().items.contains_key(&name);
        out.push(Row {
            title: format!(
                "{} parameter {name} = {expr}",
                if exists { "Set" } else { "Create" }
            ),
            subtitle: "Parameters · press Enter to apply".into(),
            highlight: Vec::new(),
            score: i32::MAX,
            shortcut: String::new(),
            section: "Parameters",
            entry: Entry::SetParam { name, expr },
        });
    }
    if query.is_empty() {
        // Recent first, then everything available grouped by category.
        for key in &palette.recent {
            let entry = if let Some(action) = key.strip_prefix("extra:") {
                EXTRAS
                    .iter()
                    .find(|e| e.action == action && e.contexts.iter().any(|c| contexts.contains(c)))
                    .map(Entry::Extra)
            } else {
                cad_api::find_command(key)
                    .filter(|c| c.applies(contexts))
                    .map(Entry::Command)
            };
            let Some(entry) = entry else { continue };
            out.push(row_for(entry, Vec::new(), 0, "Recent"));
        }
        let mut all: Vec<(usize, Entry)> = matching_commands("", contexts)
            .into_iter()
            .filter(|m| !hidden_in_palette(m.spec.name))
            .map(|m| (category_rank(m.spec.category), Entry::Command(m.spec)))
            .collect();
        for e in EXTRAS {
            if e.contexts.iter().any(|c| contexts.contains(c)) {
                all.push((category_rank(e.category), Entry::Extra(e)));
            }
        }
        all.sort_by_key(|(rank, _)| *rank);
        for (_, entry) in all {
            let section: &'static str = match &entry {
                Entry::Command(c) => c.category,
                Entry::Extra(e) => e.category,
                Entry::SetParam { .. } => "Parameters",
            };
            out.push(row_for(entry, Vec::new(), 0, section));
        }
        return out;
    }
    let mut ranked: Vec<Row> = matching_commands(query, contexts)
        .into_iter()
        .filter(|m| !hidden_in_palette(m.spec.name))
        .map(|m| {
            let recent_bonus = if palette.recent.iter().any(|k| k == m.spec.name) {
                15
            } else {
                0
            };
            row_for(
                Entry::Command(m.spec),
                m.highlight,
                m.score + recent_bonus,
                "",
            )
        })
        .collect();
    for e in EXTRAS {
        if !e.contexts.iter().any(|c| contexts.contains(c)) {
            continue;
        }
        let mut score = 0;
        let mut highlight = Vec::new();
        let mut ok = true;
        for word in query.split_whitespace() {
            match cad_api::fuzzy_match(word, e.title) {
                Some((s, idx)) => {
                    score += s + 20;
                    highlight.extend(idx);
                }
                None => match cad_api::fuzzy_match(
                    word,
                    &format!("{} {} {}", e.title, e.description, e.category),
                ) {
                    Some((s, _)) => score += s / 2 - 10,
                    None => {
                        ok = false;
                        break;
                    }
                },
            }
        }
        if ok {
            highlight.sort_unstable();
            highlight.dedup();
            ranked.push(row_for(Entry::Extra(e), highlight, score, ""));
        }
    }
    ranked.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    ranked.truncate(16);
    out.extend(ranked);
    out
}

fn row_for(entry: Entry, highlight: Vec<usize>, score: i32, section: &'static str) -> Row {
    let (title, subtitle, shortcut) = match &entry {
        Entry::Command(c) => (
            c.title.to_string(),
            format!("{} · {}", c.category, c.description),
            shortcut_for(c.name),
        ),
        Entry::Extra(e) => (
            e.title.to_string(),
            format!("{} · {}", e.category, e.description),
            crate::keymap::default_label(&format!("extra:{}", e.action)),
        ),
        Entry::SetParam { .. } => (String::new(), String::new(), String::new()),
    };
    Row {
        entry,
        title,
        subtitle,
        highlight,
        score,
        shortcut,
        section,
    }
}

fn highlighted_title(
    ui: &egui::Ui,
    title: &str,
    highlight: &[usize],
    selected: bool,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::FontId::proportional(15.0);
    let base = if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    let accent = ui.visuals().hyperlink_color;
    for (i, ch) in title.chars().enumerate() {
        let hit = highlight.contains(&i);
        job.append(
            &ch.to_string(),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: if hit { accent } else { base },
                ..Default::default()
            },
        );
    }
    let _ = ui;
    job
}

/// The titles of the rows the palette lists for its query, in order (Enter
/// runs the first).
#[cfg(test)]
pub fn palette_titles(app: &CadApp) -> Vec<String> {
    rows(app).into_iter().map(|r| r.title).collect()
}

/// Shows the palette.
pub fn show_palette(app: &mut CadApp, ctx: &egui::Context) {
    if !app.palette.open {
        return;
    }
    // The click that opens search from the header is outside the new window.
    let opening = app.palette.focus;
    let mut list = rows(app);
    // The keys as the user set them.
    for r in &mut list {
        if let Some(id) = r.entry.binding_id() {
            r.shortcut = app.keymap.label(&id);
        }
    }
    let (up, down, enter, esc, page_up, page_down) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowUp),
            i.key_pressed(egui::Key::ArrowDown),
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
            i.key_pressed(egui::Key::PageUp),
            i.key_pressed(egui::Key::PageDown),
        )
    });
    if esc {
        app.palette.open = false;
        return;
    }
    if down && !list.is_empty() {
        app.palette.selected = (app.palette.selected + 1).min(list.len() - 1);
    }
    if up {
        app.palette.selected = app.palette.selected.saturating_sub(1);
    }
    if page_down && !list.is_empty() {
        app.palette.selected = (app.palette.selected + 8).min(list.len() - 1);
    }
    if page_up {
        app.palette.selected = app.palette.selected.saturating_sub(8);
    }
    if app.palette.selected >= list.len() {
        app.palette.selected = 0;
    }
    let mut chosen: Option<usize> = None;
    let mut close = false;
    let n_total = list.len();
    let in_sketch = app.palette.contexts.contains(&Context::Sketch);
    egui::Window::new("palette")
        .id(egui::Id::new("command_palette"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .fixed_size([600.0, 460.0])
        .anchor(egui::Align2::CENTER_TOP, [0.0, 80.0])
        .frame(egui::Frame::window(&ctx.global_style()))
        .show(ctx, |ui| {
            let hint = if in_sketch {
                "Search sketch tools, constraints, modelling…  (Esc closes)"
            } else {
                "Search operations…  e.g. extrude, pattern, width = 20  (Esc closes)"
            };
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.palette.query)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Heading),
            );
            if app.palette.focus {
                r.request_focus();
                app.palette.focus = false;
            }
            if r.changed() {
                app.palette.selected = 0;
            }
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{n_total} available in this context"))
                        .weak()
                        .small(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(
                            "⬆⬇ navigate · Enter run · name = value sets a parameter",
                        )
                        .weak()
                        .small(),
                    );
                });
            });
            ui.separator();
            let selected = app.palette.selected;
            egui::ScrollArea::vertical()
                .max_height(370.0)
                .show(ui, |ui| {
                    let mut last_section = "";
                    for (i, row) in list.iter().enumerate() {
                        if !row.section.is_empty() && row.section != last_section {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(row.section.to_ascii_uppercase())
                                    .weak()
                                    .small()
                                    .strong(),
                            );
                            last_section = row.section;
                        }
                        let is_sel = i == selected;
                        let bg = if is_sel {
                            egui::Color32::from_rgb(45, 90, 160)
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let resp = egui::Frame::NONE
                            .fill(bg)
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .corner_radius(4.0)
                            .show(ui, |ui| {
                                ui.set_min_width(560.0);
                                ui.horizontal(|ui| {
                                    let job =
                                        highlighted_title(ui, &row.title, &row.highlight, is_sel);
                                    ui.label(job);
                                    if !row.shortcut.is_empty() {
                                        egui::Frame::NONE
                                            .fill(egui::Color32::from_gray(if is_sel {
                                                70
                                            } else {
                                                52
                                            }))
                                            .inner_margin(egui::Margin::symmetric(5, 1))
                                            .corner_radius(3.0)
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(&row.shortcut)
                                                        .monospace()
                                                        .small(),
                                                );
                                            });
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let sub = if row.subtitle.chars().count() > 70 {
                                                let cut: String =
                                                    row.subtitle.chars().take(67).collect();
                                                format!("{cut}…")
                                            } else {
                                                row.subtitle.clone()
                                            };
                                            ui.label(egui::RichText::new(sub).weak().small());
                                        },
                                    );
                                });
                            });
                        let resp = resp.response.interact(egui::Sense::click());
                        crate::ui::mark(ui, ("palette_row", row.title.as_str()), resp.rect);
                        // Right-click: Change Shortcut… (as on a tool's
                        // right-click menu).
                        if let Some(id) = row.entry.binding_id() {
                            resp.context_menu(|ui| crate::keymap::context_menu(app, ui, &id));
                        }
                        if is_sel && (up || down || page_up || page_down) {
                            resp.scroll_to_me(None);
                        }
                        if resp.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                            app.palette.selected = i;
                        }
                        if resp.clicked() {
                            chosen = Some(i);
                        }
                    }
                    if list.is_empty() {
                        ui.label(
                            egui::RichText::new("No matching operations in this context").weak(),
                        );
                    }
                });
            if !opening && ui.input(|i| i.pointer.any_click()) && !ui.ui_contains_pointer() {
                close = true;
            }
        });
    if enter && !list.is_empty() {
        chosen = Some(app.palette.selected);
    }
    if close {
        app.palette.open = false;
    }
    if let Some(i) = chosen {
        app.palette.open = false;
        let entry = list[i].entry.clone();
        match &entry {
            Entry::SetParam { name, expr } => {
                let _ = app.run("parameter.set", json!({"name": name, "expression": expr}));
            }
            Entry::Command(spec) => {
                app.palette.record(&entry.key());
                run_named(app, spec.name);
            }
            Entry::Extra(e) => {
                app.palette.record(&entry.key());
                run_extra(app, ctx, e.action);
            }
        }
    }
}

pub(crate) fn run_extra(app: &mut CadApp, ctx: &egui::Context, action: &str) {
    if let Some(kind) = action.strip_prefix("constrain:") {
        if let Some(tool) = cad_sketch::ConstraintTool::from_kind(kind) {
            crate::sketch_mode::constrain::start(app, tool);
        }
        return;
    }
    match action {
        "insert_svg" => crate::insert_drawing::start(app, Some(cad_io::drawing::Format::Svg)),
        "insert_dxf" => crate::insert_drawing::start(app, Some(cad_io::drawing::Format::Dxf)),
        "export_mesh" => crate::export_mesh::start(app),
        "save_as" => app.save(true),
        "save_to_file" => app.save_to_file(),
        "data_panel" => crate::data_panel::toggle(app),
        "preferences" => app.dialog = Some(Dialog::preferences(PrefsPage::General)),
        "grid" => app.show_grid = !app.show_grid,
        "origin" => app.origin.toggle_all(),
        "show_all_sketches" => app.set_all_sketches_visible(true),
        "hide_all_sketches" => app.set_all_sketches_visible(false),
        "auto_hide_sketch" => {
            let hide = !app.session.prefs.auto_hide_sketch;
            let _ = app.run("preferences.set", json!({"auto_hide_sketch": hide}));
        }
        "ortho" => app.camera.ortho = !app.camera.ortho,
        "browser" => app.show_browser = !app.show_browser,
        "messages" => app.show_messages = !app.show_messages,
        "properties" => app.show_properties = !app.show_properties,
        "timeline" => app.show_timeline = !app.show_timeline,
        "sketch_palette" => app.show_palette = !app.show_palette,
        "object_snap" => {
            let s = &mut app.sketch.options.snaps;
            s.object_snap = !s.object_snap;
        }
        "grid_snap" => {
            let o = &mut app.sketch.options;
            o.snap_to_grid = !o.snap_to_grid;
        }
        "look_at" => app.look_at_sketch(),
        "reset_layout" => crate::ui_layout::reset(app, ctx),
        "shortcuts" => app.dialog = Some(Dialog::Shortcuts),
        _ => {}
    }
}

/// Runs a registry command the way the UI does it: dialogs for feature
/// creation, file pickers for paths, direct execution otherwise.
pub fn run_named(app: &mut CadApp, name: &str) {
    if crate::assemble_ui::run_named(app, name)
        || crate::form::run_named(app, name)
        || crate::design_ui::run_named(app, name)
    {
        return;
    }
    let feature = app.selected_feature();
    // Every tool with a dialog of the tool-dialog contract starts the same
    // way, whichever entry point runs it: the ribbon, a menu, its key, the
    // command search or the right-click menu (`crate::tool_dialog::start`:
    // its dialog opens at once with the selection in its fields). In a
    // sketch Delete deletes the sketch selection (below); a Revolve of a
    // sketch picks its profiles in its own dialog.
    if name == "model.press_pull" {
        press_pull(app);
        return;
    }
    let revolve_own = name == "model.revolve" && app.session.sketch_target(None).is_ok();
    let sketch_delete = name == "edit.delete" && app.session.active_sketch.is_some();
    // The analyses start their own way (`analysis_ui::create`): their tool
    // dialog only when the selection does not give their input.
    let analysis = matches!(name, "inspect.curvature_comb" | "inspect.deviation");
    if !revolve_own && !sketch_delete && !analysis && crate::tool_dialog::start(app, name) {
        return;
    }
    match name {
        "document.modeling_mode" => {
            Dialog::commit_open(app);
            app.dialog = Some(Dialog::ModelingMode);
        }
        // The studies open their window, as the SIMULATION tab does.
        "generate.design" => crate::sim_ui::open(app, crate::sim_ui::Study::Generative),
        "simulate.static" => crate::sim_ui::open(app, crate::sim_ui::Study::Static),
        "simulate.modal" => crate::sim_ui::open(app, crate::sim_ui::Study::Modal),
        "simulate.thermal" => crate::sim_ui::open(app, crate::sim_ui::Study::Thermal),
        "simulate.topology" => crate::sim_ui::open(app, crate::sim_ui::Study::Shape),
        "document.settings" | "document.set_settings" => crate::document_settings::open(app),
        "sketch.create" => app.begin_plane_pick(PlanePick::NewSketch),
        "model.extrude" => app.start_extrude(),
        "inspect.measure" => crate::measure::toggle(app),
        "inspect.zebra"
        | "inspect.draft"
        | "inspect.curvature_map"
        | "inspect.isocurve"
        | "inspect.curvature_comb"
        | "inspect.accessibility"
        | "inspect.minimum_radius"
        | "inspect.section"
        | "inspect.center_of_mass"
        | "inspect.environment_map"
        | "inspect.deviation" => crate::analysis_ui::create(app, name),
        "model.revolve" => {
            let sketch = match app.session.sketch_target(None) {
                Ok(s) => s,
                Err(e) => {
                    app.status = crate::app::status_for_error(name, &e);
                    return;
                }
            };
            let had = app.session.active_sketch.is_some();
            Dialog::commit_open(app);
            let depth = app.session.document.undo_depth();
            // The sketch's centerline is pre-picked as the axis; without
            // a single one the sketch's Y axis stands in.
            let (origin, dir) = app
                .session
                .document
                .solved_sketch(sketch)
                .and_then(|s| {
                    let sk = &s.sketch;
                    match sk.centerlines().as_slice() {
                        [l] => {
                            let (a, b) = sk.endpoints(*l)?;
                            let (a, b) = (sk.point(a).ok()?, sk.point(b).ok()?);
                            Some(([a.x, a.y], [b.x - a.x, b.y - a.y]))
                        }
                        _ => None,
                    }
                })
                .unwrap_or(([0.0, 0.0], [0.0, 1.0]));
            let before = app.session.document.features().len();
            let r = app.run(
                "model.revolve",
                json!({"sketch": sketch.0, "axis_origin": origin, "axis_dir": dir, "angle": "360"}),
            );
            let id = added_feature(app, &r, before);
            if let Some(id) = id {
                app.wait_for_profiles(FeatureId(id as u32), sketch, depth);
                app.dialog = Some(Dialog::feature_edit(
                    &app.session,
                    FeatureId(id as u32),
                    true,
                ));
            }
            if had {
                app.camera
                    .set_standard_view(crate::camera::StandardView::Iso);
                app.fit_view();
            }
        }
        "script.run" => crate::script_ui::open(app),
        // Compute All: every feature again, not only what changed.
        "document.regenerate" => {
            if let Ok(v) = app.run(name, json!({"full": true})) {
                let r = &v["regeneration"];
                app.status = format!(
                    "Compute All: {} features recomputed in {} ms",
                    r["evaluated"].as_u64().unwrap_or(0),
                    r["elapsed_ms"].as_f64().unwrap_or(0.0)
                );
            }
        }
        "inspect.validate" => match app.run(name, json!({})) {
            Ok(v) => {
                let bodies = v["bodies"].as_array().cloned().unwrap_or_default();
                let bad: Vec<String> = bodies
                    .iter()
                    .filter(|b| b["ok"] == false)
                    .map(|b| {
                        let n = b["problems"].as_array().map_or(0, |p| p.len());
                        let first = b["problems"][0].as_str().unwrap_or("");
                        format!(
                            "{}: {n} problems ({first})",
                            b["name"].as_str().unwrap_or("?")
                        )
                    })
                    .collect();
                for line in &bad {
                    app.session.log(format!("Validate: {line}"));
                }
                app.status = if bad.is_empty() {
                    format!("Validate: {} bodies, no problems", bodies.len())
                } else {
                    format!("Validate: {}", bad.join("; "))
                };
            }
            Err(e) => {
                app.status = format!("Validate: {}", crate::wording::for_user(&e.to_string()))
            }
        },
        "model.derive" => app.derive_dialog(),
        "model.sphere" | "model.torus" | "model.coil" | "generate.spur_gear" | "generate.bolt"
        | "generate.nut" | "generate.washer" => created_dialog(app, name, json!({})),
        "model.box" => created_dialog(
            app,
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": ["20", "20", "20"]}),
        ),
        "model.cylinder" => created_dialog(
            app,
            "model.cylinder",
            json!({"base": [0.0, 0.0, 0.0], "radius": "10", "height": "20"}),
        ),
        "document.open" => app.open_dialog(),
        "document.save" | "library.save" | "library.save_as_latest" => app.save(false),
        "library.save_as" => app.save(true),
        "library.upload" => crate::data_panel::upload(app),
        "library.hubs" | "library.list" | "library.open" | "library.versions" => {
            app.data_panel.open = true;
            app.data_panel.mark_stale();
        }
        "library.add_hub" | "library.remove_hub" => {
            app.dialog = Some(Dialog::preferences(PrefsPage::Library))
        }
        "io.import" => app.import_dialog(),
        "mesh.info" => mesh_info(app),
        "sketch.import_drawing" | "sketch.inspect_drawing" => {
            crate::insert_drawing::start(app, None)
        }
        "io.export" => app.export_dialog(),
        "parameter.set" | "parameter.list" | "app.parameters" => {
            app.dialog = Some(Dialog::parameters(&app.session))
        }
        "feature.rename" => {
            if let Some(f) = feature {
                let text = app
                    .session
                    .document
                    .feature(f)
                    .map(|x| x.name.clone())
                    .unwrap_or_default();
                app.dialog = Some(Dialog::Rename {
                    feature: Some(f),
                    body: None,
                    text,
                });
            } else {
                app.status = "Select a feature in the timeline first".into();
            }
        }
        "body.rename" => {
            if let Some(b) = app.session.selection.bodies.first().copied() {
                app.dialog = Some(Dialog::Rename {
                    feature: None,
                    body: Some(b),
                    text: app.session.body_name(b),
                });
            } else {
                app.status = "Select a body first".into();
            }
        }
        "feature.delete" | "feature.suppress" | "feature.edit" => {
            let Some(f) = feature else {
                app.status = "Select a feature in the timeline first".into();
                return;
            };
            match name {
                "feature.delete" => {
                    let _ = app.run("feature.delete", json!({"id": f.0}));
                }
                "feature.suppress" => {
                    let sup = app
                        .session
                        .document
                        .feature(f)
                        .map(|x| !x.suppressed)
                        .unwrap_or(true);
                    let _ = app.run("feature.suppress", json!({"id": f.0, "suppressed": sup}));
                }
                _ => {
                    Dialog::commit_open(app);
                    crate::form::edit_or_dialog(app, f);
                }
            }
        }
        // Show / Hide acts on the selected bodies, sketches and construction
        // planes together, like the V key.
        "body.visibility" | "sketch.visibility" | "feature.visibility" => {
            app.toggle_selection_visibility();
        }
        "body.info" => {
            let Some(b) = app.session.selection.bodies.first().copied() else {
                app.status = "Select a body first".into();
                return;
            };
            match name {
                "body.delete" => {
                    let _ = app.run("body.delete", json!({"body": body_id_to_string(b)}));
                }
                _ => {
                    if let Ok(v) = app.run("body.info", json!({"body": body_id_to_string(b)})) {
                        let msg = format!(
                            "{}: volume {:.3} mm³, area {:.3} mm², {} faces, {} edges, centroid {}",
                            v["name"].as_str().unwrap_or(""),
                            v["volume"].as_f64().unwrap_or(0.0),
                            v["area"].as_f64().unwrap_or(0.0),
                            v["faces"],
                            v["edges"],
                            v["centroid"]
                        );
                        app.session.log(msg.clone());
                        app.status = msg;
                        app.show_messages = true;
                    }
                }
            }
        }
        "sketch.activate" => {
            let target = feature.filter(|f| {
                app.session
                    .document
                    .feature(*f)
                    .is_some_and(|x| matches!(x.kind, FeatureKind::Sketch(_)))
            });
            if let Some(f) = target {
                let _ = app.run("sketch.activate", json!({"id": f.0}));
                app.enter_sketch_view();
            } else {
                app.status = "Select a sketch in the timeline first".into();
            }
        }
        "sketch.finish" => {
            let _ = app.run("sketch.finish", json!({}));
            app.camera
                .set_standard_view(crate::camera::StandardView::Iso);
            app.fit_view();
        }
        // With the palette's AutoConstrain preferences.
        "sketch.auto_constrain" => crate::sketch_settings::auto_constrain(app, false),
        "sketch.auto_dimension" => crate::sketch_settings::auto_dimension(app),
        // Every sketch tool command (create, dimension, modify) activates
        // its tool with the mode used last; see `SketchTool::from_command`.
        n if crate::sketch_mode::SketchTool::from_command(n).is_some() => {
            if let Some(tool) = crate::sketch_mode::SketchTool::from_command(n) {
                app.sketch.activate(tool);
            }
        }
        "sketch.construction" => app.sketch_toggle_construction(),
        "sketch.delete" | "edit.delete" => app.delete_selection(),
        // Cut, copy and paste are the same in the palette as on the keys.
        "edit.cut" => {
            app.sketch_cut();
        }
        "edit.copy" => {
            app.sketch_copy();
        }
        "edit.paste" => {
            app.sketch_paste(None);
        }
        "edit.clipboard" => {
            if let Ok(v) = app.run("edit.clipboard", json!({})) {
                let text = v["text"].as_str().unwrap_or_default();
                app.status = format!("Clipboard: {text}");
            }
        }
        "view.screenshot" => {
            if !app.native_dialog_allowed("Screenshot") {
                return;
            }
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("PNG", &["png"])
                .set_file_name("DeuteriumCAD.png")
                .save_file()
            {
                let _ = app.run("view.screenshot", json!({"path": p.display().to_string()}));
            }
        }
        _ => {
            let Some(spec) = cad_api::find_command(name) else {
                return;
            };
            if spec.params.iter().any(|p| p.required) {
                let values = spec
                    .params
                    .iter()
                    .map(|p| (p.name.to_string(), String::new()))
                    .collect();
                app.dialog = Some(Dialog::CommandForm {
                    spec,
                    values,
                    error: None,
                });
            } else {
                let _ = app.run(spec.name, json!({}));
            }
        }
    }
}

/// Press Pull (`Q`): what is selected decides the tool: faces
/// are an Offset Face, edges a Fillet, a sketch's profiles an Extrude; with
/// nothing selected its dialog waits for the first face or edge, which
/// decides.
fn press_pull(app: &mut CadApp) {
    let sel = &app.session.selection;
    if !sel.faces.is_empty() {
        crate::tool_dialog::start(app, "model.press_pull");
        return;
    }
    if !sel.edges.is_empty() {
        crate::tool_dialog::start(app, "model.fillet");
        return;
    }
    // A sketch's profiles: the active or a selected sketch, not whichever
    // sketch came last (the user picks).
    if app.session.active_sketch.is_some() || !selected_sketches(app).is_empty() {
        app.start_extrude();
        return;
    }
    // The first face (Offset Face) or edge (Fillet) picked decides the
    // tool.
    let mut p = crate::selector::Pending::new(
        "model.press_pull",
        "Press Pull",
        crate::selector::Selector {
            key: "faces",
            label: "Face or Edge",
            takes: crate::selector::Takes::FaceOrEdge,
        },
        vec![("distance", "Distance", "1 mm".into())],
    );
    p.inputs[0].input.prompt = "select a face to offset or an edge to round";
    start_pending(app, p);
}

/// The mesh body a Mesh tab command acts on: the selected mesh body, else
/// the last mesh body of the document.
pub fn default_mesh_body(app: &CadApp) -> Option<BodyId> {
    let doc = &app.session.document;
    let is_mesh = |id: &BodyId| doc.body(*id).is_some_and(|b| b.is_mesh());
    app.session
        .selection
        .bodies
        .iter()
        .find(|b| is_mesh(b))
        .copied()
        .or_else(|| doc.bodies().keys().rev().find(|b| is_mesh(b)).copied())
}

/// Mesh Info: the numbers of `mesh.info` for the default mesh body, in the
/// status bar and the messages panel.
fn mesh_info(app: &mut CadApp) {
    let Some(body) = default_mesh_body(app) else {
        app.status = "Insert a mesh first (Mesh > Insert Mesh)".into();
        return;
    };
    if let Ok(v) = app.run("mesh.info", json!({"body": body_id_to_string(body)})) {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        let msg = format!(
            "{}: {} triangles, {} vertices, area {:.3} mm², volume {:.3} mm³, {}, {} face groups",
            app.session.body_name(body),
            n("triangles"),
            n("vertices"),
            v["area"].as_f64().unwrap_or(0.0),
            v["volume"].as_f64().unwrap_or(0.0),
            if v["closed"].as_bool().unwrap_or(false) {
                "closed".to_string()
            } else {
                format!(
                    "open ({} boundary, {} non-manifold edges)",
                    n("boundary_edges"),
                    n("nonmanifold_edges")
                )
            },
            n("face_groups"),
        );
        app.session.log(msg.clone());
        app.status = msg;
        app.show_messages = true;
    }
}

/// The sketches selected in the browser or timeline, in selection order.
fn selected_sketches(app: &CadApp) -> Vec<u32> {
    let doc = &app.session.document;
    app.session
        .selection
        .features
        .iter()
        .filter(|f| {
            doc.feature(**f)
                .is_some_and(|x| matches!(x.kind, FeatureKind::Sketch(_)))
        })
        .map(|f| f.0)
        .collect()
}

/// The feature a command added: from its answer, or, when it failed but
/// kept the feature in the timeline (in error, to be edited), the feature
/// the timeline grew by. `None` when it added nothing (its message is in
/// the status bar).
pub(crate) fn added_feature(
    app: &CadApp,
    r: &Result<Value, cad_api::ApiError>,
    before: usize,
) -> Option<u64> {
    if let Ok(v) = r
        && let Some(id) = v["feature"]["id"].as_u64()
    {
        return Some(id);
    }
    let features = app.session.document.features();
    (features.len() > before).then(|| features.last().map(|f| f.id.0 as u64))?
}

/// Runs a feature command and opens the dialog of the feature it added.
/// A command that added nothing opens nothing: the dialog's Cancel would
/// delete whatever feature came last.
/// Opens a dialog that waits for its first pick (a tool started with
/// nothing selected), confirming an open feature dialog first.
pub(crate) fn start_pending(app: &mut CadApp, mut p: crate::selector::Pending) {
    Dialog::commit_open(app);
    p.selection = app.session.selection.clone();
    app.status = crate::tool_dialog::pending_status(&p);
    app.dialog = Some(Dialog::Pending(Box::new(p)));
}

pub(crate) fn created_dialog(app: &mut CadApp, name: &str, args: Value) {
    Dialog::commit_open(app);
    let before = app.session.document.features().len();
    let r = app.run(name, args);
    if let Some(id) = added_feature(app, &r, before) {
        app.dialog = Some(Dialog::feature_edit(
            &app.session,
            FeatureId(id as u32),
            true,
        ));
    }
}
