//! Command registry and dispatcher.

use crate::{
    ApiError, ApiResult, FaceRef, Session, body_id_to_string, name_to_string, parse_body_id,
    parse_name,
};
use cad_brep::{Body, mass_props, tessellate, tessellate_with_cache};
use cad_doc::{
    BodyId, BodyRef, Direction, FeatureId, FeatureKind, FeatureStatus, Operation, PlaneFeature,
    PlaneRef, PrimitiveFeature, ProfileSelector, TransformFeature,
};
use cad_geom::Surface;
use cad_math::{Point3, Vec2, Vec3};
use cad_sketch::{ConstraintId, ConstraintKind, Entity, EntityId};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// A size argument of the sketch creation commands: a number in mm, or
/// text the document's unit input converts (`unit_input`). One wording for
/// every such argument's description.
macro_rules! size_arg {
    ($d:literal) => {
        concat!(
            $d,
            " (mm, or text with units or parameters: '10 mm', 'W/2')"
        )
    };
}

mod analysis;
mod assemble;
mod blend;
mod construct;
mod deform;
mod delete;
mod derive;
mod design;
mod dimensions;
mod edit;
pub mod export;
mod face_edit;
mod form;
pub use form::preview_edit as form_preview_edit;
pub use naming::{makes_bodies, result_bodies};
pub mod generative;
mod generators;
pub mod handles;
mod hole;
mod image;
mod import_drawing;
mod inspect;
mod library;
mod materials;
mod mesh;
mod naming;
mod optimize;
mod patterns;
mod procedural;
mod render;
mod select;
mod simulate;
mod sketch_auto;
mod sketch_create;
mod sketch_modify;
mod sketch_project;
mod sketch_text;
mod surface;
mod surface_edit;
mod texture;
pub(crate) mod unit_input;
mod utility;
mod visibility;

/// Situations in which a command makes sense (used to filter the palette).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    /// Everywhere.
    Always,
    /// Model mode (no active sketch).
    Model,
    /// Sketch mode.
    Sketch,
    /// At least one body selected.
    BodySelected,
    /// At least one face selected.
    FaceSelected,
    /// At least one edge selected.
    EdgeSelected,
    /// At least one timeline feature selected.
    FeatureSelected,
    /// Sketch entities selected.
    SketchEntitySelected,
    /// Undo available.
    CanUndo,
    /// Redo available.
    CanRedo,
    /// The document has bodies.
    HasBodies,
    /// The document has mesh bodies (the MESH tab's tools).
    HasMeshBodies,
    /// Model mode with a Form feature in the document (the FORM tools).
    Form,
}

/// A parameter description (also used to build the JSON schema).
#[derive(Clone, Copy, Debug)]
pub struct Param {
    /// Parameter name.
    pub name: &'static str,
    /// Type: `number`, `integer`, `string`, `boolean`, `expr` (string or
    /// number), `flag` (boolean or a keyword string such as `"auto"`),
    /// `vec2`, `vec3`, `points` (array of vec2), `id` (feature), `ids`,
    /// `body`, `bodies`, `plane`, `object`, `strings`, `label` (a vec2 or
    /// the keyword `"auto"`), `geometry3` (a list of exactly three geometry
    /// references), `edges` (vertex pairs `[a, b]`), `points3` (array of
    /// vec3).
    pub ty: &'static str,
    /// Description.
    pub desc: &'static str,
    /// Required?
    pub required: bool,
}

const fn p(name: &'static str, ty: &'static str, desc: &'static str) -> Param {
    Param {
        name,
        ty,
        desc,
        required: true,
    }
}

/// The name of a new body, offered by every command that makes bodies
/// (see [`makes_bodies`]); the dispatcher applies it ([`name_bodies`]).
const BODY_NAME: Param = opt(
    "body_name",
    "string",
    "Name of the new body (default Body1, Body2, …; a split keeps the body's name); \
     further new bodies are named 'name (2)', 'name (3)', …",
);

/// The name of the piece Split Body cuts off.
const SPLIT_NAME: Param = opt(
    "split_name",
    "string",
    "Name of the piece cut off (default: the body's name with -split1, -split2, …)",
);

const fn opt(name: &'static str, ty: &'static str, desc: &'static str) -> Param {
    Param {
        name,
        ty,
        desc,
        required: false,
    }
}

/// A registered command.
#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    /// Dotted name, e.g. `model.extrude`.
    pub name: &'static str,
    /// Short title for menus.
    pub title: &'static str,
    /// What it does.
    pub description: &'static str,
    /// Palette category.
    pub category: &'static str,
    /// Parameters.
    pub params: &'static [Param],
    /// Contexts in which the palette offers it (any match).
    pub contexts: &'static [Context],
    /// Only the desktop application can run it.
    pub ui_only: bool,
    /// Extra search keywords.
    pub keywords: &'static str,
}

impl CommandSpec {
    /// MCP-style tool name (`model_extrude`).
    pub fn tool_name(&self) -> String {
        self.name.replace('.', "_")
    }

    /// JSON schema of the parameters.
    pub fn schema(&self) -> Value {
        let mut props = Map::new();
        let mut required = Vec::new();
        for prm in self.params {
            let mut s = match prm.ty {
                "number" => json!({"type": ["number", "string"]}),
                "integer" | "int" | "id" => json!({"type": "integer"}),
                "string" | "body" | "name" => json!({"type": "string"}),
                // A name, a construction plane id or {feature} / {face}.
                "plane" => json!({"type": ["string", "integer", "object"]}),
                // A reference: a name, a construction feature id, 'body/name',
                // [x, y, z] or {face | edge | vertex | sketch+entity | point}.
                "geometry" => json!({"type": ["string", "integer", "array", "object"]}),
                // A sketch id or {sketch, curves}.
                "path" => json!({"type": ["integer", "object"]}),
                "boolean" | "bool" => json!({"type": "boolean"}),
                "flag" => json!({"type": ["boolean", "string"]}),
                "expr" => json!({"type": ["string", "number"]}),
                "vec2" => {
                    json!({"type": "array", "items": {"type": ["number", "string"]}, "minItems": 2, "maxItems": 2})
                }
                // An offset [x, y] or the keyword "auto".
                "label" => {
                    json!({"type": ["array", "string"], "items": {"type": ["number", "string"]}, "minItems": 2, "maxItems": 2})
                }
                "vec3" => {
                    json!({"type": "array", "items": {"type": ["number", "string"]}, "minItems": 3, "maxItems": 3})
                }
                "points" => {
                    json!({"type": "array", "items": {"type": "array", "items": {"type": ["number", "string"]}, "minItems": 2, "maxItems": 2}})
                }
                "ids" => json!({"type": "array", "items": {"type": "integer"}}),
                // A list whose items are numbers or expressions ([x, y]).
                "array" => json!({"type": "array"}),
                // Exactly three geometry references (points, planes).
                "geometry3" => json!({"type": "array", "items": {}, "minItems": 3, "maxItems": 3}),
                "objects" => json!({"type": "array", "items": {"type": "object"}}),
                // A sketch id (every curve) or {sketch, curves}.
                "sketch_ref" => json!({"type": ["integer", "string", "object"]}),
                "sketch_refs" => {
                    json!({"type": "array", "items": {"type": ["integer", "string", "object"]}})
                }
                // Cage edges of a form: vertex index pairs [a, b].
                "edges" => json!({
                    "type": "array",
                    "items": {"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 2, "maxItems": 2}
                }),
                "points3" => json!({
                    "type": "array",
                    "items": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}
                }),
                "bodies" | "strings" => json!({"type": "array", "items": {"type": "string"}}),
                "object" => json!({"type": "object"}),
                _ => json!({}),
            };
            let desc = match prm.ty {
                "body" | "bodies" => format!("{} (body ids look like 'feature:index')", prm.desc),
                "plane" => format!(
                    "{} ('XY', 'YZ', 'ZX', a construction plane id, or a planar face 'body/name' as 'feature:index/feature:tag')",
                    prm.desc
                ),
                "expr" => format!(
                    "{} (number or expression with units, e.g. '10 mm', '2*width')",
                    prm.desc
                ),
                "geometry" => format!(
                    "{} ('XY', 'YZ', 'ZX', 'X', 'Y', 'Z' or 'origin'; a construction feature \
                     id; 'body/name' of a face, edge or vertex; [x, y, z]; or an object \
                     {{\"face\" | \"edge\" | \"vertex\": 'body/name'}}, {{\"sketch\", \
                     \"entity\"}}, {{\"point\"}}, {{\"feature\"}} or {{\"plane\"}})",
                    prm.desc
                ),
                _ => prm.desc.to_string(),
            };
            s["description"] = Value::String(desc);
            props.insert(prm.name.to_string(), s);
            if prm.required {
                required.push(Value::String(prm.name.to_string()));
            }
        }
        json!({"type": "object", "properties": props, "required": required})
    }

    /// Description as JSON (for listings).
    pub fn describe(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "category": self.category,
            "ui_only": self.ui_only,
            "schema": self.schema(),
        })
    }

    /// Does the command apply in any of the given contexts?
    pub fn applies(&self, contexts: &[Context]) -> bool {
        self.contexts.iter().any(|c| contexts.contains(c))
    }
}

const ALWAYS: &[Context] = &[Context::Always];
const MODEL: &[Context] = &[Context::Model];
const SKETCH: &[Context] = &[Context::Sketch];
const MODEL_AND_SKETCH: &[Context] = &[Context::Model, Context::Sketch];
const FORM: &[Context] = &[Context::Form];

static COMMANDS: &[CommandSpec] = &[
    // ----- document -------------------------------------------------
    CommandSpec {
        name: "document.new",
        title: "New Document",
        description: "Starts a new empty document.",
        category: "File",
        params: &[opt("name", "string", "Document name")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "new file reset",
    },
    CommandSpec {
        name: "document.open",
        title: "Open Document",
        description: "Opens a native .cadt document.",
        category: "File",
        params: &[p("path", "string", "File path")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "load file",
    },
    CommandSpec {
        name: "document.save",
        title: "Save Document",
        description: "Saves the document as a native .cadt design file (a ZIP container; text: true writes the version 1 RON text form for diffing).",
        category: "File",
        params: &[
            opt("path", "string", "File path (defaults to the current path)"),
            opt(
                "text",
                "boolean",
                "Write version 1 RON text instead of the container (default false)",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "write file",
    },
    CommandSpec {
        name: "document.settings",
        title: "Document Settings",
        description: "Lists this document's units, display precision, grid and snap settings, and supported units. Numeric API coordinates stay millimetres; typed text uses document units.",
        category: "File",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "document units precision grid snap metric imperial",
    },
    CommandSpec {
        name: "document.set_settings",
        title: "Change Document Settings",
        description: "Changes per-document length_unit, angle_unit, length_precision, angle_precision, grid_spacing_mm and snap_increment_mm as one undoable edit. Display units do not rescale geometry.",
        category: "File",
        params: &[p(
            "settings",
            "object",
            "Settings to change; length_unit: mm/cm/m/in/ft/etc; angle_unit: deg/rad/grad/turn/arcmin/arcsec; precision: 0-9; grid/snap lengths: positive mm or null for automatic",
        )],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "document units precision grid snap",
    },
    CommandSpec {
        name: "document.info",
        title: "Document Info",
        description: "Summarises the document: features, bodies, parameters, selection and problems.",
        category: "File",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "status state summary",
    },
    CommandSpec {
        name: "document.modeling_mode",
        title: "Modeling Mode",
        description: "Reads or changes design history capture. direct discards earlier history and edits the solid in place; suspend preserves earlier history and collects solid edits in one independent replacement block; parametric resumes history after the current solid state. Mode changes and direct edits are undoable and saved in native documents.",
        category: "Edit",
        params: &[opt(
            "mode",
            "string",
            "parametric | direct | suspend; omitted reads the current mode",
        )],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "history capture direct modeling suspend resume parametric base feature",
    },
    CommandSpec {
        name: "document.capture_direct",
        title: "Finish Direct Edits",
        description: "Folds pending solid edits into the current replacement snapshot while history capture is disabled. Headless commands do this automatically; desktop previews wait until their dialog commits.",
        category: "Edit",
        params: &[],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "direct block finish history",
    },
    CommandSpec {
        name: "document.undo",
        title: "Undo",
        description: "Undoes the last edit.",
        category: "Edit",
        params: &[],
        contexts: &[Context::CanUndo],
        ui_only: false,
        keywords: "",
    },
    CommandSpec {
        name: "document.redo",
        title: "Redo",
        description: "Redoes the last undone edit.",
        category: "Edit",
        params: &[],
        contexts: &[Context::CanRedo],
        ui_only: false,
        keywords: "",
    },
    CommandSpec {
        name: "document.regenerate",
        title: "Regenerate",
        description: "Recomputes the model: incrementally (only what changed), or with 'full' \
                      every feature again (Compute All, MODIFY > Compute All, Ctrl+B; \
                      features above the freeze bar keep their results).",
        category: "Edit",
        params: &[opt(
            "full",
            "boolean",
            "Recompute every feature (Compute All)",
        )],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "rebuild compute all update recompute",
    },
    CommandSpec {
        name: "document.rollback",
        title: "Roll Back Timeline",
        description: "Sets the timeline marker: only the first `count` features are active (omit to activate all).",
        category: "Timeline",
        params: &[opt("count", "integer", "Number of active features")],
        contexts: MODEL,
        ui_only: false,
        keywords: "marker history timeline",
    },
    CommandSpec {
        name: "preferences.set",
        title: "Set Preferences",
        description: "Changes session preferences (the desktop application keeps them between runs) and returns them all. auto_hide_sketch (default true): the first extrude or revolve built on a sketch hides it; the sketch comes back with sketch.visibility. marking_gestures (default false): a quick right-button flick towards a wedge of the marking menu runs it instead of orbiting. marking_slots: eight strings, clockwise from the top, for the wedges of the marking menu's first ring: repeat, press_pull, redo, hole, sketch, move, undo, delete (the defaults) or the name of any command; an empty list restores the defaults.",
        category: "Edit",
        params: &[
            opt(
                "auto_hide_sketch",
                "boolean",
                "Hide a sketch when the first extrude or revolve uses it",
            ),
            opt(
                "marking_gestures",
                "boolean",
                "Right-button flicks run marking menu wedges (a slow right-drag still orbits)",
            ),
            opt(
                "marking_slots",
                "strings",
                "The eight wedges of the marking menu's first ring, clockwise from the top; [] resets",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "options settings auto hide sketch marking menu gestures slots",
    },
    // ----- parameters -----------------------------------------------
    CommandSpec {
        name: "parameter.set",
        title: "Set Parameter",
        description: "Creates or updates a named user parameter driven by an expression. On a model parameter (a sketch dimension such as d1) it sets the dimension: a number is its value, text an expression. A value that would bring a driving sketch dimension to zero, or a length dimension below zero, is refused and nothing changes, as the dimension value box refuses it.",
        category: "Parameters",
        params: &[
            p("name", "string", "Parameter name"),
            p("expression", "expr", "Expression"),
            opt("comment", "string", "Comment (user parameters)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "variable dimension equation model",
    },
    CommandSpec {
        name: "parameter.remove",
        title: "Remove Parameter",
        description: "Deletes a user parameter. A parameter that an expression (another parameter, a sketch dimension, a feature value) references cannot be deleted, nor can a model parameter (delete its dimension instead).",
        category: "Parameters",
        params: &[p("name", "string", "Parameter name")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "delete variable",
    },
    CommandSpec {
        name: "parameter.rename",
        title: "Rename Parameter",
        description: "Renames a user parameter or a model parameter (a sketch dimension such as d1), updating every expression that references it. The new name must not be used by another parameter or dimension.",
        category: "Parameters",
        params: &[
            p("old", "string", "Current name"),
            p("new", "string", "New name"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "variable dimension",
    },
    CommandSpec {
        name: "parameter.list",
        title: "List Parameters",
        description: "Lists user parameters and model parameters (every sketch dimension: d1, d2, … or the name given to it) with expressions, values (mm or degrees), units and errors; model parameters also give their sketch, constraint and whether they are driven.",
        category: "Parameters",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "variables model dimensions",
    },
    // ----- features -------------------------------------------------
    CommandSpec {
        name: "feature.list",
        title: "List Features",
        description: "Lists the timeline with status and the bodies each feature produced.",
        category: "Timeline",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "timeline history tree",
    },
    CommandSpec {
        name: "feature.get",
        title: "Feature Details",
        description: "Returns a feature's definition and result.",
        category: "Timeline",
        params: &[p("id", "id", "Feature id")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "inspect",
    },
    CommandSpec {
        name: "feature.rename",
        title: "Rename Feature",
        description: "Renames a feature.",
        category: "Timeline",
        params: &[p("id", "id", "Feature id"), p("name", "string", "New name")],
        contexts: &[Context::FeatureSelected, Context::Always],
        ui_only: false,
        keywords: "",
    },
    CommandSpec {
        name: "feature.suppress",
        title: "Suppress Feature",
        description: "Suppresses or unsuppresses a feature.",
        category: "Timeline",
        params: &[
            p("id", "id", "Feature id"),
            opt("suppressed", "boolean", "Suppress (default true)"),
        ],
        contexts: &[Context::FeatureSelected, Context::Always],
        ui_only: false,
        keywords: "disable enable",
    },
    CommandSpec {
        name: "feature.visibility",
        title: "Show / Hide Feature",
        description: "Shows or hides a sketch or construction plane in the viewport (its light bulb in the browser). A hidden sketch is still part of the model; it is not drawn and not snapped to, unless it is the sketch being edited, which is always shown. Bodies have body.visibility. Display state: saved with the document, no undo step.",
        category: "View",
        params: &[
            p("id", "id", "Feature id (a sketch or construction plane)"),
            p("visible", "boolean", "Visible"),
        ],
        contexts: &[Context::FeatureSelected],
        ui_only: false,
        keywords: "hide show light bulb eye visible",
    },
    CommandSpec {
        name: "feature.delete",
        title: "Delete Feature",
        description: "Deletes a feature from the timeline.",
        category: "Timeline",
        params: &[p("id", "id", "Feature id")],
        contexts: &[Context::FeatureSelected, Context::Always],
        ui_only: false,
        keywords: "remove",
    },
    CommandSpec {
        name: "feature.move",
        title: "Reorder Feature",
        description: "Moves a feature to a new timeline position.",
        category: "Timeline",
        params: &[
            p("id", "id", "Feature id"),
            p("index", "integer", "New zero-based index"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "reorder drag",
    },
    CommandSpec {
        name: "feature.edit",
        title: "Edit Feature",
        description: "Changes fields of a feature: distance, angle, direction, operation, profiles, targets, name (extrude/revolve); distance (offset plane); size/radius/height (primitives); spacing/count/total_angle (patterns); targets (first body), method (prismatic | faceted) for Convert Mesh; targets, angle (degrees), min_size (percent) for Face Groups.",
        category: "Timeline",
        params: &[
            p("id", "id", "Feature id"),
            p("changes", "object", "Fields to change"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "modify change parameters",
    },
    CommandSpec {
        name: "feature.handles",
        title: "Feature Handles",
        description: "The canvas manipulators of a feature's dialog (arrows, knobs, angle arcs and the Move triad, which the desktop application draws and drags): for each, the feature.edit key it sets (component: the axis of a vector such as Move's translation), kind (arrow: a distance along the axis, negative the other way; knob: a radius or diameter pulled along the axis; arc: an angle about the axis, right-handed from reference; triad: one arrow of a translation), unit (length mm, angle degrees), origin (where the value is zero; an arc's centre), axis, value now, scale (the grip is at origin + axis * value * scale; an arc's at the angle value * scale, radius mm out, a radius of 0 drawn at a fixed size on the screen), grip and the allowed min / max. Read-only. Extrude and Press Pull (distance, both ways when symmetric), Revolve (angle), Fillet (radius knob at the middle of the first edge), Chamfer (distance, distance2), Offset Plane, Offset Face, Shell (thickness), Draft (angle about the hinge, from the pull direction), Hole (depth, diameter), Thicken, Move/Copy (translation triad, angle), Rectangular Pattern (spacing, at the last copy) and Circular Pattern (total_angle).",
        category: "Timeline",
        params: &[p("id", "id", "Feature id")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "manipulator handle arrow knob gizmo drag triad",
    },
    // ----- sketch ---------------------------------------------------
    CommandSpec {
        name: "sketch.create",
        title: "Create Sketch",
        description: "Creates a sketch on a plane and makes it active.",
        category: "Sketch",
        params: &[
            opt("plane", "plane", "Sketch plane (default XY)"),
            opt("name", "string", "Sketch name"),
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "new sketch draw",
    },
    CommandSpec {
        name: "sketch.activate",
        title: "Edit Sketch",
        description: "Enters sketch mode on an existing sketch.",
        category: "Sketch",
        params: &[p("id", "id", "Sketch feature id")],
        contexts: &[Context::Model, Context::FeatureSelected],
        ui_only: false,
        keywords: "edit open",
    },
    CommandSpec {
        name: "sketch.finish",
        title: "Finish Sketch",
        description: "Leaves sketch mode.",
        category: "Sketch",
        params: &[],
        contexts: SKETCH,
        ui_only: false,
        keywords: "exit done stop",
    },
    CommandSpec {
        name: "sketch.visibility",
        title: "Show / Hide Sketch",
        description: "Shows or hides a sketch in the viewport (its light bulb in the browser). A hidden sketch is still part of the model (extrudes built on it keep working) but is not drawn and not snapped to; the sketch being edited is always shown. Extrude and revolve hide their sketch when they first use it (preferences.set auto_hide_sketch). Display state: saved with the document, no undo step.",
        category: "View",
        params: &[
            opt(
                "sketch",
                "id",
                "Sketch id (default: the active or selected sketch)",
            ),
            p("visible", "boolean", "Visible"),
        ],
        contexts: &[Context::FeatureSelected],
        ui_only: false,
        keywords: "hide show light bulb eye visible",
    },
    CommandSpec {
        name: "sketch.point",
        title: "Point",
        description: "Adds a point.",
        category: "Sketch",
        params: &[
            p("at", "vec2", "Position"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "",
    },
    CommandSpec {
        name: "sketch.line",
        title: "Line",
        description: "Adds a line segment. mode 'two_point' (default): from start to end. 'midpoint': 'midpoint' is the middle of the line and 'end' one of its ends, the other end is mirrored through the midpoint; a point is created at the middle and tied to the line by a Midpoint constraint, so the line stays centred on it.",
        category: "Sketch",
        params: &[
            opt("mode", "string", "two_point (default) | midpoint"),
            opt("start", "vec2", "two_point: start"),
            opt(
                "end",
                "vec2",
                "two_point: end; midpoint: one end of the line",
            ),
            opt("midpoint", "vec2", "midpoint: the middle of the line"),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "segment midpoint",
    },
    CommandSpec {
        name: "sketch.rectangle",
        title: "Rectangle",
        description: "Adds a rectangle. mode 'two_point' (default): axis-aligned, corner1 and corner2 are opposite corners. 'three_point': corner1 and corner2 are the ends of the first edge and corner3 sets the other edge, in any orientation (parallel and perpendicular constraints). 'center': axis-aligned from its center and one corner (corner1); construction diagonals with the center as their midpoint keep the center when it is resized.",
        category: "Sketch",
        params: &[
            opt(
                "mode",
                "string",
                "two_point (default) | three_point | center",
            ),
            opt(
                "corner1",
                "vec2",
                "two_point: first corner; three_point: first end of the first edge; center: a corner",
            ),
            opt(
                "corner2",
                "vec2",
                "two_point: opposite corner; three_point: second end of the first edge",
            ),
            opt(
                "corner3",
                "vec2",
                "three_point: a point on the far edge (sets the height and the side)",
            ),
            opt("center", "vec2", "center mode: the center"),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "square box rect 3 point three point center centre",
    },
    CommandSpec {
        name: "sketch.circle",
        title: "Circle",
        description: "Adds a circle. mode 'center_diameter' (default): center and radius (or diameter). 'two_point': point1 and point2 are the ends of a diameter. 'three_point': through point1, point2 and point3. 'two_tangent': tangent to the two lines in 'lines' with the given radius (omit the radius for parallel lines). 'three_tangent': tangent to the three lines in 'lines'. Tangent circles get Tangent constraints; of the possible solutions the one nearest to 'hints' is used.",
        category: "Sketch",
        params: &[
            opt(
                "mode",
                "string",
                "center_diameter (default) | two_point | three_point | two_tangent | three_tangent",
            ),
            opt("center", "vec2", "center_diameter: centre"),
            opt(
                "radius",
                "number",
                size_arg!("center_diameter, two_tangent: radius"),
            ),
            opt(
                "diameter",
                "number",
                size_arg!("center_diameter: diameter instead of radius"),
            ),
            opt("point1", "vec2", "two_point, three_point: first point"),
            opt("point2", "vec2", "two_point, three_point: second point"),
            opt("point3", "vec2", "three_point: third point"),
            opt(
                "lines",
                "ids",
                "two_tangent, three_tangent: ids of two or three line entities",
            ),
            opt(
                "hints",
                "points",
                "tangent modes: points the circle centre should be close to (default: the midpoints of the lines)",
            ),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "round hole 2 point 3 point two point three point tangent diameter",
    },
    CommandSpec {
        name: "sketch.arc",
        title: "Arc",
        description: "Adds an arc. mode 'three_point' (default when 'mid' is given): from start through mid to end. 'tangent' (default when 'curve' is given): continues the line or arc 'curve' from its end point nearest to 'start' (or the point entity 'point'), tangent to it, ending at 'end'; adds Coincident and Tangent constraints. 'center_point' (default otherwise): counter-clockwise from start to end about center.",
        category: "Sketch",
        params: &[
            opt(
                "mode",
                "string",
                "three_point | center_point | tangent (default: by 'mid' / 'curve' / 'center')",
            ),
            opt(
                "start",
                "vec2",
                "Start point (tangent: picks the end of 'curve' nearest to it; default the curve's end)",
            ),
            opt("end", "vec2", "End point"),
            opt("center", "vec2", "center_point: centre"),
            opt("mid", "vec2", "three_point: a point on the arc"),
            opt("curve", "id", "tangent: id of the line or arc to continue"),
            opt(
                "point",
                "id",
                "tangent: id of the end point entity of 'curve' to start from",
            ),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "three point 3 point center point tangent",
    },
    CommandSpec {
        name: "sketch.polyline",
        title: "Polyline",
        description: "Adds connected line segments through the points, sharing their end points (closed: back to the first). A point repeated in a row counts once.",
        category: "Sketch",
        params: &[
            p("points", "points", "Vertices"),
            opt("closed", "boolean", "Close the polyline"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "polygon lines",
    },
    CommandSpec {
        name: "sketch.polygon",
        title: "Polygon",
        description: "Adds a regular polygon. Without 'mode' a plain closed polyline with its vertices on the circle of 'radius' (no constraints). mode 'inscribed': vertices on a construction circle of 'radius'; 'circumscribed': sides tangent to a construction circle of 'radius' (the across-flats radius); 'edge': point1 to point2 is one side and the polygon is built on its left (on its right with 'right': true); its first line runs from point1 to point2. The modes add equal-side constraints and keep the polygon regular.",
        category: "Sketch",
        params: &[
            opt(
                "mode",
                "string",
                "inscribed | circumscribed | edge (omit for an unconstrained polygon)",
            ),
            opt("center", "vec2", "Centre (all but edge)"),
            opt(
                "radius",
                "number",
                size_arg!("Circumradius (inscribed, unconstrained) or inradius (circumscribed)"),
            ),
            p("sides", "integer", "Number of sides, 3 to 360"),
            opt(
                "rotation",
                "number",
                "Angle of the first vertex (inscribed) or of the first side's touching point (circumscribed) (degrees, or text with an angle unit or parameters: '45 deg', 'A/2')",
            ),
            opt("point1", "vec2", "edge: start of the edge"),
            opt("point2", "vec2", "edge: end of the edge"),
            opt(
                "right",
                "boolean",
                "edge: build the polygon on the right of point1 to point2 (default: the left)",
            ),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "hexagon pentagon inscribed circumscribed edge",
    },
    CommandSpec {
        name: "sketch.spline",
        title: "Spline",
        description: "Adds a spline. mode 'fit_point' (default): a curve that passes through every one of the points. 'control_point': the points are the control polygon of a B-spline (degree 1 to 5, default 3) that touches only the first and last point. A closed fit point spline runs smoothly through its first point (periodic, a profile); a closed control point spline returns to its first point with a corner there. A fit point given twice in a row counts once.",
        category: "Sketch",
        params: &[
            p("points", "points", "Fit points or control points"),
            opt("mode", "string", "fit_point (default) | control_point"),
            opt("closed", "boolean", "Closed spline"),
            opt("degree", "integer", "Degree 1 to 5 (default 3)"),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "curve fit point control point cv",
    },
    CommandSpec {
        name: "sketch.slot",
        title: "Slot",
        description: "Adds a slot of the given width. mode 'center_to_center' (default): start and end are the centers of the end arcs. 'overall': start and end are the outermost points of the two ends. 'center_point': center is the middle of the slot and end the center of one end arc (adds a construction center line with a midpoint constraint). 'three_point_arc': the slot follows the arc through start, mid and end. 'center_point_arc': the slot follows the arc that runs counter-clockwise from start to end about center. Caps are tangent and of equal radius; the side arcs of arc slots share one center point, with construction lines from it to the cap centers.",
        category: "Sketch",
        params: &[
            opt(
                "mode",
                "string",
                "center_to_center (default) | overall | center_point | three_point_arc | center_point_arc",
            ),
            opt(
                "start",
                "vec2",
                "center_to_center: first end center; overall: first overall end; arc modes: start of the center arc",
            ),
            opt(
                "end",
                "vec2",
                "center_to_center: second end center; overall: second overall end; center_point: center of one end arc; arc modes: end of the center arc",
            ),
            opt("mid", "vec2", "three_point_arc: a point on the center arc"),
            opt(
                "center",
                "vec2",
                "center_point: slot center; center_point_arc: center of the center arc",
            ),
            p(
                "width",
                "number",
                size_arg!("Slot width, the diameter of the end arcs"),
            ),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "obround overall center point arc three point",
    },
    CommandSpec {
        name: "sketch.ellipse",
        title: "Ellipse",
        description: "Adds an ellipse from its center, the end of its major semi-axis ('major') and either a point it passes through ('through', which sets the minor radius) or the minor radius ('minor'). The center and the major-axis end are points of the sketch: constrain them like any point (horizontal/vertical on the ellipse constrain the major axis; point_on_curve and concentric work too) and use radius/diameter constraints for the minor radius. Point-on-ellipse is solved exactly. With 'axis_lines' true it also gets construction lines along both axes (returned as 'construction', major first), which follow the ellipse and take dimensions (an angle on the major axis line turns it).",
        category: "Sketch",
        params: &[
            p("center", "vec2", "Center"),
            p(
                "major",
                "vec2",
                "End of the major semi-axis (fixes its length and direction)",
            ),
            opt(
                "through",
                "vec2",
                "A point on the ellipse, strictly between the ends of the major axis and off the axis",
            ),
            opt(
                "minor",
                "number",
                size_arg!("Minor semi-axis (radius), instead of 'through'"),
            ),
            opt(
                "axis_lines",
                "boolean",
                "Add construction lines along the major and minor axes (default false)",
            ),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "oval conic",
    },
    CommandSpec {
        name: "sketch.conic",
        title: "Conic Curve",
        description: "Adds a conic arc from 'start' to 'end', tangent at its ends to the lines \
                      towards 'apex', shaped by 'rho' (0 < rho < 1, default 0.5): below 0.5 an \
                      elliptical arc, 0.5 a parabola, above a hyperbola; rho is where the curve \
                      crosses the line from the middle of the chord to the apex, as a fraction \
                      of it. The ends and the apex are points of the sketch. With 'guides' \
                      (default true) construction lines run from the ends to the apex. A \
                      tangent constraint with a line or arc ending at either end of the conic \
                      keeps the apex on that tangent.",
        category: "Sketch",
        params: &[
            p("start", "vec2", "Start point"),
            p("end", "vec2", "End point"),
            p("apex", "vec2", "Where the end tangents meet"),
            opt("rho", "number", "Shape, 0 < rho < 1 (default 0.5)"),
            opt(
                "guides",
                "boolean",
                "Construction lines to the apex (default true)",
            ),
            opt("sketch", "id", "Sketch id"),
            opt("construction", "boolean", "Construction geometry"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "conic rho parabola hyperbola curve",
    },
    CommandSpec {
        name: "sketch.conic_rho",
        title: "Conic Rho",
        description: "Changes the rho of a conic (0 < rho < 1; 0.5 is a parabola).",
        category: "Sketch",
        params: &[
            p("entity", "integer", "Conic id"),
            p("rho", "number", "Shape, 0 < rho < 1"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "conic rho shape",
    },
    CommandSpec {
        name: "sketch.text",
        title: "Text",
        description: "Sets text in a frame ('corner' and 'corner2', opposite corners: four \
                      construction lines held square that can be moved, turned and \
                      dimensioned, and the text follows) or along a 'path' curve (it follows \
                      the curve; 'above' or below it, 'fit' spreads it over the whole curve). \
                      'height' is the height of the capitals (mm or an expression; default 5); \
                      a user parameter TextHeight<n> is made for it unless 'parameter' is \
                      false. Fonts: Ubuntu Light (default), Hack and, on a desktop build, any \
                      installed font family by name (a name that is not installed is kept and \
                      the text is set in Ubuntu Light with a warning). 'spacing' is a \
                      percentage added to each character's advance; 'align' left/center/right, \
                      'valign' top/middle/bottom; 'italic', 'bold' (emboldened outlines), \
                      'flip_h', 'flip_v'. Each glyph region is a profile. Returns the text id, \
                      the frame lines and corners, the parameter and 'warnings'.",
        category: "Sketch",
        params: &[
            p("content", "string", "The text; \\n starts a new line"),
            opt("corner", "vec2", "A corner of the frame"),
            opt("corner2", "vec2", "The opposite corner"),
            opt(
                "path",
                "integer",
                "A curve to set the text along, instead of a frame",
            ),
            opt("height", "expr", "Height of the capitals (default 5 mm)"),
            opt(
                "font",
                "string",
                "Ubuntu Light (default), Hack or an installed font family",
            ),
            opt("spacing", "number", "Character spacing, % (default 0)"),
            opt("align", "string", "left (default), center or right"),
            opt(
                "valign",
                "string",
                "top (default), middle or bottom (frame)",
            ),
            opt("italic", "boolean", "Italic"),
            opt("bold", "boolean", "Bold (emboldened outlines)"),
            opt("flip_h", "boolean", "Mirror left to right"),
            opt("flip_v", "boolean", "Mirror top to bottom"),
            opt(
                "above",
                "boolean",
                "Path: above the curve (default) or below",
            ),
            opt("fit", "boolean", "Path: spread over the whole curve"),
            opt(
                "parameter",
                "boolean",
                "Make a TextHeight parameter (default true)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "text letters font engrave label",
    },
    CommandSpec {
        name: "sketch.text_edit",
        title: "Edit Text",
        description: "Changes a text: any of content, height (sets its TextHeight parameter), \
                      font, spacing, align, valign, italic, bold, flip_h, flip_v, above, fit.",
        category: "Sketch",
        params: &[
            p("text", "integer", "Text id"),
            opt("content", "string", "The text"),
            opt("height", "expr", "Height of the capitals"),
            opt(
                "font",
                "string",
                "Ubuntu Light, Hack or an installed font family",
            ),
            opt("spacing", "number", "Character spacing, %"),
            opt("align", "string", "left, center or right"),
            opt("valign", "string", "top, middle or bottom"),
            opt("italic", "boolean", "Italic"),
            opt("bold", "boolean", "Bold (emboldened outlines)"),
            opt("flip_h", "boolean", "Mirror left to right"),
            opt("flip_v", "boolean", "Mirror top to bottom"),
            opt("above", "boolean", "Path: above the curve or below"),
            opt("fit", "boolean", "Path: spread over the whole curve"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "text font change",
    },
    CommandSpec {
        name: "sketch.text_explode",
        title: "Explode Text",
        description: "Turns a text into ordinary sketch curves (lines and control point splines \
                      matching the outlines exactly); the text and its frame go, and its height \
                      parameter too when nothing else references it.",
        category: "Sketch",
        params: &[
            p("text", "integer", "Text id"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "text explode curves outline",
    },
    CommandSpec {
        name: "sketch.constrain",
        title: "Add Constraint",
        description: "Adds a constraint the way the constraint tools take their picks (the first entity is the reference and stays, later ones move; a wrong entity is refused saying what the constraint takes): horizontal_vertical (each line horizontal or vertical, whichever is nearer; of two points the second lines up with the first), horizontal, vertical (lines, ellipse axes, or two points), coincident (two points, or a point and a curve), point_on_curve, tangent (a line, arc or circle and an arc or circle; or a spline or conic and a curve it meets end to end: a fit point spline with a line or arc, a control point spline or conic with a line, arc, conic or control point spline), curvature (alias g2; Curvature: G2 continuity where a control point spline or conic meets a line, arc, conic or control point spline end to end, tangent there with the same curvature), equal (lines, or arcs and circles: the first, then any number), parallel (two lines), perpendicular (two lines, or a line and an arc or circle), fix (any geometry; unfix releases it), midpoint (a point and a line or arc), concentric (circles, arcs, ellipses: the first, then any number), collinear (lines: the first, then any number), symmetric (two points, lines or arcs/circles, then the line of symmetry); and the dimensions distance, point_line_distance, linear_diameter (a point or a parallel line's end and a centerline: twice the distance, as across a part revolved about it), horizontal_distance, vertical_distance, length, angle (degrees), radius, diameter, concentric_distance (radius of the second circle minus the first). A constraint the sketch cannot satisfy is refused; one the others already imply is refused too with redundant \"refuse\". Dimensions become model parameters named d1, d2, …; a value 'Width=50' creates the user parameter Width = 50 mm and binds the dimension to it. A dimension that would over-constrain the sketch is refused unless driven is true (a driven reference dimension that measures the geometry) or \"auto\" (driving when possible, driven otherwise). A driving length, distance, radius, diameter or offset dimension is never zero, and only horizontal, vertical and concentric distances may be negative: such a value (or an expression that comes to one) is refused, and so is a dimension added without a value whose measured value is zero (two points one above the other have no horizontal distance: use Vertical or Coincident). 'label' or 'label_at' place the dimension's text.",
        category: "Sketch",
        params: &[
            p("kind", "string", "Constraint kind (or unfix)"),
            p("entities", "ids", "Entity ids, in pick order"),
            opt(
                "redundant",
                "string",
                "Geometric constraints: \"allow\" (default) adds one that other constraints already imply, \"refuse\" refuses it as over-constraining the sketch",
            ),
            opt(
                "value",
                "expr",
                "Dimension value or expression, or Name=value to create a parameter (degrees for angles; lengths not zero, negative only for horizontal, vertical and concentric distances); without it the dimension takes the measured value",
            ),
            opt(
                "driven",
                "flag",
                "Dimensions: false (default, driving), true (driven, measures the geometry; no value) or \"auto\" (driven only if driving would over-constrain the sketch)",
            ),
            opt(
                "orientation",
                "string",
                "distance / length: aligned (default), horizontal or vertical (two points or one line)",
            ),
            opt(
                "label",
                "label",
                "Dimensions: where the text goes, as an offset in mm from the dimension's anchor (the middle of the measured points, the centre of a circle, the vertex of an angle); default (or \"auto\"): placed automatically",
            ),
            opt(
                "label_at",
                "vec2",
                "Dimensions: where the text goes, as a sketch position (instead of 'label')",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "dimension relation driven reference",
    },
    CommandSpec {
        name: "sketch.set_dimension",
        title: "Set Dimension",
        description: "Changes a dimension: its value or expression (Name=value creates a parameter and binds to it), driven or driving (making it driving fails if it would over-constrain the sketch; making it driven drops its expression), radius or diameter (the geometry stays), and where its text is (label / label_at; only the display changes). A length, distance, radius, diameter or offset that is (or whose expression comes to) zero is refused, and so is a negative one except for horizontal, vertical and concentric distances, also when the change brings another dimension whose expression uses this one to such a value; a change the sketch cannot be solved with is refused too. A refused change leaves nothing changed and no undo step.",
        category: "Sketch",
        params: &[
            p("constraint", "integer", "Constraint id"),
            opt(
                "value",
                "expr",
                "Value (degrees for angles) or expression; lengths not zero, negative only for horizontal, vertical and concentric distances",
            ),
            opt(
                "driven",
                "boolean",
                "true: driven (reference) dimension; false: driving",
            ),
            opt(
                "kind",
                "string",
                "radius | diameter: switch a radius or diameter dimension",
            ),
            opt(
                "label",
                "label",
                "Text position as an offset in mm from the dimension's anchor, or \"auto\" for the automatic placement",
            ),
            opt(
                "label_at",
                "vec2",
                "Text position in sketch coordinates (instead of 'label')",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "edit dimension driven driving toggle radius diameter label text position move",
    },
    CommandSpec {
        name: "sketch.rename_dimension",
        title: "Rename Dimension",
        description: "Renames a dimension's model parameter (d1 → Width), updating every expression that references it.",
        category: "Sketch",
        params: &[
            p("constraint", "integer", "Constraint id"),
            p("name", "string", "New name"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "parameter name model",
    },
    CommandSpec {
        name: "sketch.delete",
        title: "Delete Sketch Entities",
        description: "Deletes entities, constraints and/or texts (without arguments, the selection: a text picked by its glyphs is deleted with its frame, its height parameter goes with it when nothing uses it). Deleting an offset constraint breaks the link between the offset curves and their originals (the parallel, concentric and corner-centre constraints that tie them go too, listed as 'unlinked'; the curves stay where they are); listing it under 'free' instead removes only its dimension: the curves stay offset by one common distance that is no longer driven (the dimension becomes driven). Every id named must exist: an unknown entity, constraint or text id is refused, and so is a request that names only the sketch's origin point (it cannot be deleted) or that names nothing while nothing is selected; nothing changes then and no undo step is left.",
        category: "Sketch",
        params: &[
            opt("entities", "ids", "Entity ids"),
            opt("constraints", "ids", "Constraint ids"),
            opt(
                "texts",
                "ids",
                "Text ids: each text and its frame go (a text on a path leaves the path)",
            ),
            opt(
                "free",
                "ids",
                "Offset constraints whose dimension goes while the offset stays associative",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "remove",
    },
    CommandSpec {
        name: "sketch.construction",
        title: "Toggle Construction",
        description: "Marks entities as construction (ignored by profiles) or normal.",
        category: "Sketch",
        params: &[
            p("entities", "ids", "Entity ids"),
            opt("construction", "boolean", "Construction (default true)"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "reference",
    },
    CommandSpec {
        name: "sketch.centerline",
        title: "Normal/Centerline",
        description: "Makes lines centerlines (they bound profiles, are drawn dash-dot, serve as \
                      revolve and mirror axes and make linear diameter dimensions) or normal \
                      lines again. A centerline is never construction geometry.",
        category: "Sketch",
        params: &[
            p("entities", "ids", "Line ids"),
            opt("centerline", "boolean", "Centerline (default true)"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "axis linetype center line",
    },
    CommandSpec {
        name: "sketch.move_point",
        title: "Move Point",
        description: "Drags a point to a position as the Select tool does: the point goes to 'to' and the solver moves the rest of the sketch by the smallest change that keeps every constraint (fixed and projected geometry stays put). Refused, with nothing changed and no undo step, when 'point' is not a point of the sketch, when the constraints cannot follow it to 'to', and when nothing would move (a fixed, projected or fully constrained point, or one already at 'to'). Returns the solve 'status' and 'dof'.",
        category: "Sketch",
        params: &[
            p(
                "point",
                "integer",
                "Point entity id (a line end, a centre, a spline point or a sketch point)",
            ),
            p("to", "vec2", "Target position (sketch coordinates, mm)"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "drag",
    },
    CommandSpec {
        name: "sketch.info",
        title: "Sketch Info",
        description: "Lists entities, constraints, degrees of freedom, the solver state and the closed profiles of a sketch (largest first; each with its area, integrated over the exact curves, a point inside it and its holes).",
        category: "Sketch",
        params: &[opt("sketch", "id", "Sketch id")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "list profiles dof",
    },
    // ----- modelling ------------------------------------------------
    CommandSpec {
        name: "model.extrude",
        title: "Extrude",
        description: "Extrudes sketch profiles, or planar faces of bodies, into a solid (new body, join, cut or intersect). A face goes along its outward normal and joins its body by default.",
        category: "Create",
        params: &[
            p("distance", "expr", "Distance"),
            opt("sketch", "id", "Sketch id (default: active or selected)"),
            opt(
                "faces",
                "strings",
                "Planar faces as 'body/face' names (default: the selected faces when there is no sketch)",
            ),
            opt(
                "profiles",
                "points",
                "Points inside the profiles to use (default all)",
            ),
            opt("direction", "string", "normal | reverse | symmetric"),
            opt("operation", "string", "new | join | cut | intersect"),
            opt(
                "targets",
                "bodies",
                "Target bodies for join/cut/intersect (default: overlapping bodies)",
            ),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "pad pocket boss",
    },
    CommandSpec {
        name: "model.revolve",
        title: "Revolve",
        description: "Revolves sketch profiles about an axis in the sketch plane.",
        category: "Create",
        params: &[
            p("axis_origin", "vec2", "Axis point (sketch coordinates)"),
            p("axis_dir", "vec2", "Axis direction"),
            opt("angle", "expr", "Angle in degrees (default 360)"),
            opt("sketch", "id", "Sketch id"),
            opt("profiles", "points", "Points inside the profiles"),
            opt("operation", "string", "new | join | cut | intersect"),
            opt("targets", "bodies", "Targets"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "lathe turn",
    },
    CommandSpec {
        name: "model.loft",
        title: "Loft",
        description: "A solid through two or more closed sections, in order (a section is a \
                      sketch id, or {sketch, curves} to use some of its curves; each must be \
                      one closed chain). Sections with the same number of curves are joined \
                      curve by curve (flat faces between lines); otherwise one smooth face.",
        category: "Create",
        params: &[
            p(
                "sections",
                "sketch_refs",
                "Sections: sketch ids or {sketch, curves}",
            ),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "blend skin transition",
    },
    CommandSpec {
        name: "model.sweep",
        title: "Sweep",
        description: "Sweeps closed profiles of a sketch along a path (a sketch id or {sketch, \
                      curves}: one tangent-continuous chain) into solids. 'orientation' \
                      perpendicular (default: the profile turns with the path) or parallel; \
                      'twist' (degrees over the path) and 'scale' (profile scale at the end).",
        category: "Create",
        params: &[
            p("path", "sketch_ref", "Path: sketch id or {sketch, curves}"),
            opt(
                "sketch",
                "id",
                "Profile sketch (default: active or selected)",
            ),
            opt(
                "profiles",
                "points",
                "Points inside the profiles (default all)",
            ),
            opt("orientation", "string", "perpendicular | parallel"),
            opt("twist", "expr", "Twist angle over the path (default 0)"),
            opt("scale", "expr", "Profile scale at the end (default 1)"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "sweep pipe path rail tube spring",
    },
    CommandSpec {
        name: "model.pipe",
        title: "Pipe",
        description: "A pipe along a path (a sketch id or {sketch, curves}: one chain; default \
                      the active or selected sketch): 'section' circular (default) | square | \
                      triangular, 'size' (diameter or side, 5 mm), 'hollow' (wall thickness; \
                      omit for solid). A timeline feature creating a body.",
        category: "Create",
        params: &[
            opt("path", "sketch_ref", "Path: sketch id or {sketch, curves}"),
            opt("section", "string", "circular | square | triangular"),
            opt("size", "expr", "Section size"),
            opt("hollow", "expr", "Wall thickness (hollow pipe)"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "pipe tube wire cable hose path round bar",
    },
    CommandSpec {
        name: "surface.pipe",
        title: "Pipe Surface",
        description: "The tube surface of a pipe along a path; options as model.pipe (no \
                      'hollow').",
        category: "Surface",
        params: &[
            opt("path", "sketch_ref", "Path: sketch id or {sketch, curves}"),
            opt("section", "string", "circular | square | triangular"),
            opt("size", "expr", "Section size"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "surface pipe tube",
    },
    CommandSpec {
        name: "surface.sweep",
        title: "Sweep Surface",
        description: "Sweeps sketch curves (open or closed) along a path into surface bodies; \
                      options as model.sweep.",
        category: "Surface",
        params: &[
            p("path", "sketch_ref", "Path: sketch id or {sketch, curves}"),
            opt("sketch", "id", "Profile sketch"),
            opt("curves", "ids", "Profile curve ids"),
            opt("orientation", "string", "perpendicular | parallel"),
            opt("twist", "expr", "Twist angle over the path"),
            opt("scale", "expr", "Profile scale at the end"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "surface sweep path rail",
    },
    CommandSpec {
        name: "surface.extrude",
        title: "Extrude Surface",
        description: "Extrudes open or closed sketch curves into surface bodies (no caps): a \
                      body per chain of curves. 'curves' picks entities (default: the selected \
                      curves in the sketch, else every curve that is not construction).",
        category: "Surface",
        params: &[
            p("distance", "expr", "Distance"),
            opt("sketch", "id", "Sketch id (default: active or selected)"),
            opt("curves", "ids", "Curve entity ids"),
            opt("direction", "string", "normal | reverse | symmetric"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "surface sheet extrude open curve",
    },
    CommandSpec {
        name: "surface.revolve",
        title: "Revolve Surface",
        description: "Revolves sketch curves about an axis in the sketch plane into surface \
                      bodies. The axis defaults to the sketch's only centerline, else its Y \
                      axis.",
        category: "Surface",
        params: &[
            opt("axis_origin", "vec2", "Axis point (sketch coordinates)"),
            opt("axis_dir", "vec2", "Axis direction"),
            opt("angle", "expr", "Angle in degrees (default 360)"),
            opt("sketch", "id", "Sketch id"),
            opt("curves", "ids", "Curve entity ids"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "surface sheet revolve spin lathe",
    },
    CommandSpec {
        name: "surface.patch",
        title: "Patch",
        description: "Fills closed sketch profiles with planar surface bodies (holes stay open).",
        category: "Surface",
        params: &[
            opt("sketch", "id", "Sketch id"),
            opt(
                "profiles",
                "points",
                "Points inside the profiles (default all)",
            ),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "surface fill cap planar",
    },
    CommandSpec {
        name: "surface.loft",
        title: "Loft Surface",
        description: "A surface through two or more sections, in order (a section is a sketch \
                      id, or {sketch, curves}; each one chain, all open or all closed). Two \
                      sections give a ruled surface. 'solid' caps closed sections.",
        category: "Surface",
        params: &[
            p(
                "sections",
                "sketch_refs",
                "Sections: sketch ids or {sketch, curves}",
            ),
            opt("solid", "boolean", "Cap closed sections into a solid"),
            BODY_NAME,
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "surface loft skin blend ruled",
    },
    CommandSpec {
        name: "surface.offset",
        title: "Offset Surface",
        description: "A new surface body from faces moved along their normals (negative: \
                      against them). Faces meeting smoothly stay joined; at sharp edges they \
                      separate. Default faces: the selected faces, else every face of the \
                      selected body.",
        category: "Surface",
        params: &[
            p("distance", "expr", "Distance"),
            opt("faces", "strings", "Faces as 'body/name'"),
            opt("body", "body", "Body (all its faces)"),
            BODY_NAME,
        ],
        contexts: &[
            Context::BodySelected,
            Context::FaceSelected,
            Context::HasBodies,
        ],
        ui_only: false,
        keywords: "surface offset copy parallel",
    },
    CommandSpec {
        name: "surface.thicken",
        title: "Thicken",
        description: "Turns surface bodies into solids of a thickness along their normals \
                      (negative: against them; 'symmetric': half each way). The faces must \
                      meet smoothly.",
        category: "Surface",
        params: &[
            p("thickness", "expr", "Thickness"),
            opt("bodies", "bodies", "Surface bodies (default: selected)"),
            opt("symmetric", "boolean", "Half the thickness each way"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface thicken solid wall",
    },
    CommandSpec {
        name: "surface.stitch",
        title: "Stitch",
        description: "Joins surface bodies along edges that meet within 'tolerance' into the \
                      first body; a closed result becomes a solid.",
        category: "Surface",
        params: &[
            opt("bodies", "bodies", "Surface bodies (default: selected)"),
            opt("tolerance", "expr", "Gap tolerance (default 0.01 mm)"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface stitch knit sew join close",
    },
    CommandSpec {
        name: "surface.unstitch",
        title: "Unstitch",
        description: "Separates every face of each body into a surface body of its own \
                      (one Unstitch feature per body, one undo step).",
        category: "Surface",
        params: &[
            opt("body", "body", "Body (default: the selected bodies)"),
            opt("bodies", "bodies", "Bodies (default: selected)"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface unstitch explode split faces",
    },
    CommandSpec {
        name: "surface.ruled",
        title: "Ruled Surface",
        description: "A strip of straight lines from each edge, 'distance' long: along the \
                      face normal ('type': normal, the default), along the face away from \
                      it (tangent), or along 'direction' (an axis, straight edge or plane). \
                      Strips that meet are stitched. A new surface body. Edges: 'edges', \
                      else the selected edges.",
        category: "Surface",
        params: &[
            opt("distance", "expr", "Length (default 5 mm)"),
            opt("type", "string", "normal | tangent | direction"),
            opt("direction", "geometry", "Direction for type direction"),
            opt(
                "edges",
                "strings",
                "Edges as 'body/name' (default: selected)",
            ),
            BODY_NAME,
        ],
        contexts: &[Context::EdgeSelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface ruled strip flange fence edge",
    },
    CommandSpec {
        name: "surface.extend",
        title: "Extend",
        description: "Carries a surface body on past boundary edges by 'distance': along the \
                      face ('type': tangent, the default) or square to it (perpendicular). \
                      The extension is stitched on. Edges: 'edges', else the selected edges.",
        category: "Surface",
        params: &[
            opt("distance", "expr", "Distance (default 5 mm)"),
            opt("type", "string", "tangent | perpendicular"),
            opt(
                "edges",
                "strings",
                "Boundary edges as 'body/name' (default: selected)",
            ),
        ],
        contexts: &[Context::EdgeSelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface extend lengthen grow edge",
    },
    CommandSpec {
        name: "surface.trim",
        title: "Trim",
        description: "Cuts a surface body with a plane ('plane': XY/XZ/YZ, a construction \
                      plane or {\"face\": \"body/name\"}) or a solid ('tool') and keeps one \
                      side: the side the plane's normal points to, or what lies inside the \
                      solid; 'flip' keeps the other. Body: 'body', else the selected surface \
                      body; the tool defaults to another selected body or face.",
        category: "Surface",
        params: &[
            opt("body", "body", "Surface body (default: selected)"),
            opt("plane", "geometry", "Trimming plane or planar face"),
            opt("tool", "body", "Trimming solid body"),
            opt("flip", "boolean", "Keep the other side"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface trim cut cutting split remove",
    },
    CommandSpec {
        name: "surface.untrim",
        title: "Untrim",
        description: "Fills the holes of a surface body's faces ('faces', else the selected \
                      faces, else every face of 'body' or the selected body).",
        category: "Surface",
        params: &[
            opt(
                "faces",
                "strings",
                "Faces as 'body/name' (default: selected)",
            ),
            opt("body", "body", "Surface body (every face)"),
        ],
        contexts: &[
            Context::BodySelected,
            Context::FaceSelected,
            Context::HasBodies,
        ],
        ui_only: false,
        keywords: "surface untrim fill holes restore",
    },
    CommandSpec {
        name: "surface.delete_face",
        title: "Delete Face (surface)",
        description: "Unstitches faces from their neighbours and deletes them, without healing (Delete Face, the Delete key on the SURFACE tab): 'faces', else the selected faces; one Delete Face feature per body, one undo step. The rest of each body stays one body with the same id; a solid becomes a surface body.",
        category: "Surface",
        params: &[opt(
            "faces",
            "strings",
            "Faces as 'body/name' (default: selected)",
        )],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface delete face remove unstitch hole",
    },
    CommandSpec {
        name: "surface.fill",
        title: "Fill",
        description: "Closes each flat opening of a surface body (a closed loop of open \
                      edges in one plane) with a planar face stitched on; a closed result \
                      becomes a solid. Body: 'body', else the selected surface body.",
        category: "Surface",
        params: &[opt("body", "body", "Surface body (default: selected)")],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface fill cap close opening patch",
    },
    CommandSpec {
        name: "insert.canvas",
        title: "Canvas",
        description: "Places a reference image (PNG or JPEG: 'path', or 'base64' with \
                      'name') on a plane: 'plane' (XY/XZ/YZ, a construction plane or \
                      {\"face\": \"body/name\"}; default: the selected face, else XY). \
                      'width' (default 100 mm; the height follows the picture), 'offset' \
                      [x, y] of its centre, 'angle', 'opacity' 0..1 (default 0.5), 'flip' \
                      left to right, 'through' (shows through bodies). A timeline feature; \
                      bodies do not change.",
        category: "Insert",
        params: &[
            opt("path", "string", "PNG or JPEG file"),
            opt("base64", "string", "The image's bytes, base64"),
            opt("name", "string", "Name for base64 data"),
            opt(
                "plane",
                "geometry",
                "Plane or planar face: 'XY', a construction plane id, 'body/name' or {\"face\": \"body/name\"}",
            ),
            opt("width", "expr", "Width (default 100 mm)"),
            opt(
                "offset",
                "array",
                "Centre offset [x, y] (numbers or expressions)",
            ),
            opt("angle", "expr", "Rotation"),
            opt(
                "opacity",
                "number",
                "0 to 1 (a value above 1 is a percentage)",
            ),
            opt(
                "opacity_percent",
                "number",
                "Opacity as a percentage, 0 to 100",
            ),
            opt("flip", "boolean", "Mirror left to right"),
            opt("through", "boolean", "Show through bodies"),
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "canvas image picture reference photo sketch trace background",
    },
    CommandSpec {
        name: "insert.decal",
        title: "Decal",
        description: "Places an image (PNG or JPEG: 'path', or 'base64' with 'name') on a \
                      face of a body ('face' as 'body/name', default the selected face), \
                      projected along the face's normal at its middle: 'width' (default \
                      100 mm), 'offset' [x, y], 'angle', 'opacity' (default 1), 'flip'. A \
                      timeline feature that follows the face; bodies do not change.",
        category: "Insert",
        params: &[
            opt("path", "string", "PNG or JPEG file"),
            opt("base64", "string", "The image's bytes, base64"),
            opt("name", "string", "Name for base64 data"),
            opt("face", "string", "Face as 'body/name' (default: selected)"),
            opt("width", "expr", "Width (default 100 mm)"),
            opt(
                "offset",
                "array",
                "Centre offset [x, y] (numbers or expressions)",
            ),
            opt("angle", "expr", "Rotation"),
            opt(
                "opacity",
                "number",
                "0 to 1 (a value above 1 is a percentage)",
            ),
            opt(
                "opacity_percent",
                "number",
                "Opacity as a percentage, 0 to 100",
            ),
            opt("flip", "boolean", "Mirror left to right"),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "decal image label logo sticker picture",
    },
    CommandSpec {
        name: "component.create",
        title: "New Component",
        description: "A component holding 'bodies' (default: the selected bodies, taken out \
                      of any other component); with none, an empty component that becomes \
                      active: the bodies of the features made next go into it. 'name' \
                      (default Component<n>).",
        category: "Assemble",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("name", "string", "Name"),
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "new component part assembly occurrence",
    },
    CommandSpec {
        name: "component.list",
        title: "Components",
        description: "The components: id, name, grounded, active and their bodies.",
        category: "Assemble",
        params: &[],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "components list assembly",
    },
    CommandSpec {
        name: "component.activate",
        title: "Activate Component",
        description: "Makes 'component' (id or name) active: the bodies of the features made \
                      next go into it; null activates the whole design.",
        category: "Assemble",
        params: &[opt("component", "string", "Component (null: none)")],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "activate component edit in place",
    },
    CommandSpec {
        name: "component.edit",
        title: "Edit Component",
        description: "Renames ('name'), grounds ('grounded': joints no longer move it) or \
                      changes the bodies ('add_bodies' leave their component, \
                      'remove_bodies' end up in none) of 'component' (default: the selected \
                      body's).",
        category: "Assemble",
        params: &[
            opt("component", "string", "Component"),
            opt("name", "string", "New name"),
            opt("grounded", "boolean", "Ground it"),
            opt("add_bodies", "bodies", "Bodies to add"),
            opt("remove_bodies", "bodies", "Bodies to take out"),
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "component rename ground fix bodies",
    },
    CommandSpec {
        name: "component.delete",
        title: "Delete Component",
        description: "Removes 'component'; its bodies stay, outside any component, and its \
                      joints keep moving them.",
        category: "Assemble",
        params: &[opt("component", "string", "Component")],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "component delete dissolve",
    },
    CommandSpec {
        name: "assemble.joint",
        title: "Joint",
        description: "Joins two components: the moving one goes so that 'origin' (a face, \
                      edge, vertex or joint origin on it) sits on 'target' (on the other \
                      component, or a plane, axis or point), faces meeting ('flip': the same \
                      way). 'type' rigid (default) | revolute | slider | cylindrical | \
                      pin_slot | planar | ball; values 'angle', 'slide', 'offset', 'angle2', \
                      'slide2' and 'limits' [min, max] of the main value. The moving \
                      component is the origin's ('component' to say); a grounded one is not \
                      moved. A timeline feature.",
        category: "Assemble",
        params: &[
            p("origin", "string", "Origin on the component to move"),
            p("target", "string", "Origin to join to"),
            opt("type", "string", "Joint type"),
            opt("angle", "expr", "Angle"),
            opt("slide", "expr", "Slide"),
            opt("offset", "expr", "Offset"),
            opt("angle2", "expr", "Ball: second angle"),
            opt("slide2", "expr", "Planar: second slide"),
            opt("flip", "boolean", "Flip"),
            opt("limits", "array", "[min, max] of the main value"),
            opt("component", "string", "Moving component"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "joint mate assemble revolute slider rigid connect",
    },
    CommandSpec {
        name: "assemble.as_built_joint",
        title: "As-built Joint",
        description: "A joint between components where they already are: 'component' \
                      (default: the selected body's) moves about 'target' (its z axis is the \
                      joint axis) by the values ('type' default revolute; 'angle', 'slide', \
                      'angle2', 'slide2', 'limits' [min, max] of the main value); nothing \
                      moves at zero. A timeline feature.",
        category: "Assemble",
        params: &[
            p("target", "string", "Joint origin (axis for revolute)"),
            opt("component", "string", "Moving component"),
            opt("type", "string", "Joint type"),
            opt("angle", "expr", "Angle"),
            opt("slide", "expr", "Slide"),
            opt("angle2", "expr", "Ball: second angle"),
            opt("slide2", "expr", "Planar: second slide"),
            opt("limits", "array", "[min, max] of the main value"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "as built joint in place assemble",
    },
    CommandSpec {
        name: "assemble.joint_origin",
        title: "Joint Origin",
        description: "A joint origin on a face, edge, vertex or point ('at', default the \
                      selected face or edge), moved 'offset' along its axis and turned \
                      'angle' about it ('flip' reverses the axis). Joints take it by id.",
        category: "Assemble",
        params: &[
            opt("at", "string", "Where"),
            opt("offset", "expr", "Along the axis"),
            opt("angle", "expr", "About the axis"),
            opt("flip", "boolean", "Reverse the axis"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "joint origin frame snap point",
    },
    CommandSpec {
        name: "assemble.rigid_group",
        title: "Rigid Group",
        description: "Components that move together ('components', default those of the \
                      selected bodies): a joint on one moves them all.",
        category: "Assemble",
        params: &[opt("components", "array", "Components")],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "rigid group lock together",
    },
    CommandSpec {
        name: "assemble.drive",
        title: "Drive Joints",
        description: "Sets a joint's main value ('value': degrees or mm, or an expression); \
                      a limit holds it ('held_at_limit'); with contact on, the motion stops \
                      where contact components would overlap ('stopped_by_contact'). Returns \
                      the value reached ('value', radians or mm). 'joint' default: the \
                      selected joint; a joint that follows another (motion link) is not \
                      driven itself: drive its lead. One undo step.",
        category: "Assemble",
        params: &[
            opt("joint", "id", "Joint"),
            p("value", "expr", "Angle or distance"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "drive joint rotate move animate",
    },
    CommandSpec {
        name: "assemble.motion_link",
        title: "Motion Link",
        description: "'joint' (default: the selected joint) follows 'lead': 'to' of its \
                      main value for every 'from' of the lead's (default 360 deg or 10 mm): \
                      gears, screws, racks. The lead comes first in the timeline; 'lead' null \
                      removes the link.",
        category: "Assemble",
        params: &[
            opt("joint", "id", "Following joint"),
            p("lead", "id", "Leading joint"),
            opt("from", "expr", "Lead's value"),
            p("to", "expr", "This joint's value for it"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "motion link gear ratio couple",
    },
    CommandSpec {
        name: "assemble.contact",
        title: "Contact Sets",
        description: "Which components stop each other when joints are driven: 'mode' off, \
                      all (Enable All Contact: any two components) or sets ('sets': lists of \
                      two or more components, each stopping only the others of its set; \
                      default: one set of the components of the selected bodies).",
        category: "Assemble",
        params: &[
            opt("mode", "string", "off | all | sets"),
            opt("sets", "array", "Lists of components"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "contact sets collision enable all contact",
    },
    CommandSpec {
        name: "assemble.motion_study",
        title: "Motion Study",
        description: "Drives a joint from 'from' to 'to' (degrees or mm; default 0 to 360 \
                      deg or 0 to 10 mm) in 'steps' (1 to 360) and reports each step: the \
                      value, the value the joint takes ('actual', 'held' at a limit) and \
                      whether contact components overlap. The design is left as it was, \
                      with no undo step.",
        category: "Assemble",
        params: &[
            opt("joint", "id", "Joint"),
            opt("from", "number", "Start"),
            opt("to", "number", "End"),
            opt("steps", "number", "Steps (default 12)"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "motion study animate simulate kinematics",
    },
    CommandSpec {
        name: "inspect.feature_stats",
        title: "Feature Statistics",
        description: "How long each timeline feature took to regenerate, slowest first, \
                      with its status and whether it is frozen; the total.",
        category: "Inspect",
        params: &[],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "feature statistics performance regeneration time slow profile",
    },
    CommandSpec {
        name: "timeline.freeze",
        title: "Freeze Bar",
        description: "Moves the freeze bar: the features up to 'feature' (or the first \
                      'count') keep their results and are not regenerated or edited until \
                      thawed; 'off' (or count 0) thaws them all.",
        category: "Timeline",
        params: &[
            opt("feature", "id", "Last feature to freeze"),
            opt("count", "number", "Number of features to freeze"),
            opt("off", "boolean", "Thaw everything"),
        ],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "bar lock timeline performance hold",
    },
    CommandSpec {
        name: "form.box",
        title: "Box (Form)",
        description: "A box cage 'size' [x, y, z] about the plane's origin (or 'center') with 'faces_x', 'faces_y', 'faces_z' faces (1 to 500), added to the form 'form' (default: the one being edited, a new Form feature when there is none or 'new' is set). Its surface is the smooth limit of the cage; 'symmetry' (length, width, height) keeps later edits mirrored.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("plane", "string", "Plane (default XY)"),
            opt("center", "vec3", "Centre / base point"),
            opt("new", "boolean", "In a new Form feature"),
            opt("size", "vec3", "Size (default 20)"),
            opt("faces_x", "number", "Faces along x (default 2)"),
            opt("faces_y", "number", "Faces along y"),
            opt("faces_z", "number", "Faces along z"),
            opt("symmetry", "string", "none | length | width | height"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form box freeform subd",
    },
    CommandSpec {
        name: "form.plane",
        title: "Plane (Form)",
        description: "A flat open cage 'length' × 'width' with 'faces_x' × 'faces_y' faces on 'plane', centred on its origin (or 'center').",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("plane", "string", "Plane (default XY)"),
            opt("center", "vec3", "Centre / base point"),
            opt("new", "boolean", "In a new Form feature"),
            opt("length", "expr", "Length (default 20)"),
            opt("width", "expr", "Width (default 20)"),
            opt("faces_x", "number", "Faces along x"),
            opt("faces_y", "number", "Faces along y"),
            opt("symmetry", "string", "none | length | width"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form plane sheet freeform",
    },
    CommandSpec {
        name: "form.cylinder",
        title: "Cylinder (Form)",
        description: "A cylinder cage: 'diameter' (of the surface), 'height' along the plane's normal from its origin, 'faces_around' (even), 'faces_height'; ends open unless 'capped'.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("plane", "string", "Plane (default XY)"),
            opt("center", "vec3", "Centre / base point"),
            opt("new", "boolean", "In a new Form feature"),
            opt("diameter", "expr", "Diameter (default 20)"),
            opt("height", "expr", "Height (default 20)"),
            opt("faces_around", "number", "Faces around (even, default 8)"),
            opt("faces_height", "number", "Faces along"),
            opt("capped", "boolean", "Close the ends"),
            opt("symmetry", "string", "none | length | width | height"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form cylinder tube freeform",
    },
    CommandSpec {
        name: "form.sphere",
        title: "Sphere (Form)",
        description: "A sphere cage with poles: 'diameter' (mean of the surface), 'faces_around' (even) and 'faces_height'.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("plane", "string", "Plane (default XY)"),
            opt("center", "vec3", "Centre / base point"),
            opt("new", "boolean", "In a new Form feature"),
            opt("diameter", "expr", "Diameter (default 20)"),
            opt("faces_around", "number", "Faces around"),
            opt("faces_height", "number", "Faces pole to pole"),
            opt("symmetry", "string", "none | length | width | height"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form sphere ball freeform",
    },
    CommandSpec {
        name: "form.torus",
        title: "Torus (Form)",
        description: "A torus cage: 'major_diameter', 'minor_diameter' (smaller), 'faces_around', 'faces_tube'.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("plane", "string", "Plane (default XY)"),
            opt("center", "vec3", "Centre / base point"),
            opt("new", "boolean", "In a new Form feature"),
            opt(
                "major_diameter",
                "expr",
                "Diameter of the ring (default 40)",
            ),
            opt(
                "minor_diameter",
                "expr",
                "Diameter of the tube (default 10)",
            ),
            opt("faces_around", "number", "Faces around"),
            opt("faces_tube", "number", "Faces around the tube"),
            opt("symmetry", "string", "none | length | width | height"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form torus ring donut freeform",
    },
    CommandSpec {
        name: "form.quadball",
        title: "Quadball (Form)",
        description: "A sphere cage of quads only (a cube projected): 'diameter', 'faces' per side.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("plane", "string", "Plane (default XY)"),
            opt("center", "vec3", "Centre / base point"),
            opt("new", "boolean", "In a new Form feature"),
            opt("diameter", "expr", "Diameter (default 20)"),
            opt("faces", "number", "Faces per side"),
            opt("symmetry", "string", "none | length | width | height"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form quadball sphere freeform",
    },
    CommandSpec {
        name: "form.pipe",
        title: "Pipe (Form)",
        description: "A round cage along the curves of 'sketch' (each ring square to the path, carried along it without twisting): 'diameter', 'faces' along, 'faces_around' (even).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("sketch", "id", "Path sketch"),
            opt("curves", "ids", "Path curves"),
            opt("diameter", "expr", "Diameter (default 5)"),
            opt("faces", "number", "Faces along"),
            opt("faces_around", "number", "Faces around"),
            opt("new", "boolean", "In a new Form feature"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form pipe tube path freeform",
    },
    CommandSpec {
        name: "form.face",
        title: "Face (Form)",
        description: "A face through four 'points' [[x,y,z] x4], joined to the form's last body where its corners meet it.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            p("points", "points3", "Four corners"),
            opt("new", "boolean", "In a new Form feature"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form face quad draw freeform",
    },
    CommandSpec {
        name: "form.extrude",
        title: "Extrude (Form)",
        description: "An open form surface from sketch curves moved 'distance' along the sketch normal: 'faces' along the curves, 'faces_height' along.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("sketch", "id", "Sketch"),
            opt("curves", "ids", "Curves"),
            opt("distance", "expr", "Distance (default 10)"),
            opt("faces", "number", "Faces along the curves"),
            opt("faces_height", "number", "Faces along the distance"),
            opt("new", "boolean", "In a new Form feature"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form extrude freeform surface",
    },
    CommandSpec {
        name: "form.revolve",
        title: "Revolve (Form)",
        description: "An open form surface from sketch curves turned about an axis ('axis_origin', 'axis'; default the sketch's y axis) by 'angle' (default 360).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("sketch", "id", "Sketch"),
            opt("curves", "ids", "Curves"),
            opt("axis_origin", "vec3", "Axis point"),
            opt("axis", "vec3", "Axis direction"),
            opt("angle", "expr", "Angle"),
            opt("faces", "number", "Faces along the curves"),
            opt("faces_around", "number", "Faces around"),
            opt("new", "boolean", "In a new Form feature"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form revolve freeform surface",
    },
    CommandSpec {
        name: "form.sweep",
        title: "Sweep (Form)",
        description: "An open form surface from the curves of 'sketch' carried along the curves of 'path' (another sketch), turning with the path (the profile keeps its angle to it).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("sketch", "id", "Profile sketch"),
            opt("curves", "ids", "Profile curves"),
            p("path", "id", "Path sketch"),
            opt("faces", "number", "Faces along the profile"),
            opt("faces_along", "number", "Faces along the path"),
            opt("new", "boolean", "In a new Form feature"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form sweep freeform surface",
    },
    CommandSpec {
        name: "form.loft",
        title: "Loft (Form)",
        description: "An open form surface through 'sections' (sketches in order), 'faces' along each.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            p("sections", "ids", "Section sketches in order"),
            opt("faces", "number", "Faces along each section"),
            opt("new", "boolean", "In a new Form feature"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form loft freeform surface",
    },
    CommandSpec {
        name: "form.info",
        title: "Form Info",
        description: "The cages of a form: vertices, faces, creases, corners, frozen vertices, symmetry, open edges and counts. Vertex, edge and face numbers are the ones the FORM tools take.",
        category: "Form",
        params: &[opt("form", "id", "Form feature (default: the last)")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "form cage vertices faces info",
    },
    CommandSpec {
        name: "form.edit",
        title: "Edit Form",
        description: "Moves the selected cage vertices, edges or faces: 'translate' [x,y,z], 'rotate' (degrees) about 'rotate_axis' (default z) through their middle, 'scale' about it; with 'extrude' the faces (or open edges) are extruded instead (Alt-drag in the desktop application). Frozen vertices stay; symmetry is kept.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
            opt("translate", "vec3", "Move"),
            opt("rotate", "number", "Turn (degrees)"),
            opt("rotate_axis", "vec3", "Axis of the turn (default z)"),
            opt("scale", "number", "Scale"),
            opt("extrude", "number", "Extrude distance"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form edit move rotate scale gumball",
    },
    CommandSpec {
        name: "form.insert_edge",
        title: "Insert Edge",
        description: "A new edge loop beside each of 'edges', parallel to it, 'position' (0..1) across the faces next to it ('other_side' for the faces on its other side).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("edges", "edges", "Edges [a, b]"),
            opt("position", "number", "Where across (default 0.5)"),
            opt("other_side", "boolean", "On the faces on the other side"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form insert edge loop",
    },
    CommandSpec {
        name: "form.insert_point",
        title: "Insert Point",
        description: "A point on each of 'edges' at 'position' (0..1 from its first vertex), joined by an edge loop through the faces across it.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("edges", "edges", "Edges [a, b]"),
            opt("position", "number", "Where along (default 0.5)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form insert point",
    },
    CommandSpec {
        name: "form.subdivide",
        title: "Subdivide",
        description: "Every face into four: 'mode' exact (default: Catmull-Clark, the surface keeps its shape) or simple (split at the middles; the shape changes), 'levels' times (1 to 4). With 'faces', those faces are split by edge loops through them.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("faces", "ids", "Faces (default: all)"),
            opt("mode", "string", "exact | simple"),
            opt("levels", "number", "Times (default 1)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form subdivide refine catmull clark",
    },
    CommandSpec {
        name: "form.crease",
        title: "Crease",
        description: "Makes 'edges' sharp.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("edges", "edges", "Edges [a, b]"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form crease sharp",
    },
    CommandSpec {
        name: "form.uncrease",
        title: "UnCrease",
        description: "Makes 'edges' smooth again.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("edges", "edges", "Edges [a, b]"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form uncrease smooth",
    },
    CommandSpec {
        name: "form.delete",
        title: "Delete (Form)",
        description: "Removes 'faces', the faces of 'edges' and the faces of 'vertices'.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form delete remove faces",
    },
    CommandSpec {
        name: "form.fill_hole",
        title: "Fill Hole",
        description: "Closes the opening through the first selected vertex (default: the first opening) with faces around a new centre (Fill Star).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form fill hole close cap",
    },
    CommandSpec {
        name: "form.erase_fill",
        title: "Erase And Fill",
        description: "Removes 'faces' (or the faces around the first of 'vertices', a star point inside the form) and fills the hole they leave.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "The vertex"),
            opt("faces", "ids", "Faces"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form erase fill star",
    },
    CommandSpec {
        name: "form.weld",
        title: "Weld Vertices",
        description: "Joins 'vertices' in pairs ('mode' midpoint, or to_second: the first moves onto the second), or every pair of open-edge vertices closer than 'tolerance'.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Vertices in pairs"),
            opt("mode", "string", "midpoint | to_second"),
            opt("tolerance", "number", "Distance (default 0.1)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form weld join vertices",
    },
    CommandSpec {
        name: "form.merge_edge",
        title: "Merge Edge",
        description: "Joins open edges that meet: their vertices closer than 'tolerance' (or 'vertices' in pairs) welded.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Vertices in pairs"),
            opt("mode", "string", "midpoint | to_second"),
            opt("tolerance", "number", "Distance"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form merge edge join",
    },
    CommandSpec {
        name: "form.unweld",
        title: "UnWeld Edges",
        description: "Separates the faces on either side of 'edges'.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("edges", "edges", "Edges [a, b]"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form unweld split edges",
    },
    CommandSpec {
        name: "form.bridge",
        title: "Bridge",
        description: "Faces joining the openings through two 'vertices' (openings of equal length), 'faces' across.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("vertices", "ids", "A vertex on each opening"),
            opt("faces", "number", "Faces across"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form bridge connect openings",
    },
    CommandSpec {
        name: "form.bevel",
        title: "Bevel Edge",
        description: "Edge loops on both sides of 'edges' at 'position', tightening the surface there.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("edges", "edges", "Edges [a, b]"),
            opt("position", "number", "Where (0.05..0.45)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form bevel edge chamfer",
    },
    CommandSpec {
        name: "form.slide",
        title: "Slide Edge",
        description: "Moves 'edges' along the faces across them by 'amount' (a fraction; negative the other way).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            p("edges", "edges", "Edges [a, b]"),
            opt("amount", "number", "Fraction"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form slide edge",
    },
    CommandSpec {
        name: "form.pull",
        title: "Pull",
        description: "Moves the selected vertices onto the nearest points of 'target' (a body); 'pull_type' surface_points moves the surface there instead (the cage solved so its surface passes through them).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
            p("target", "bodies", "Target body"),
            opt("pull_type", "string", "control_points | surface_points"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form pull project snap",
    },
    CommandSpec {
        name: "form.match",
        title: "Match",
        description: "Moves the selected vertices (an open edge) onto the nearest points of 'target' (position only).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
            p("target", "bodies", "Target body"),
            opt("pull_type", "string", "control_points | surface_points"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form match edge",
    },
    CommandSpec {
        name: "form.flatten",
        title: "Flatten",
        description: "Moves the selected vertices onto 'plane', else their best fitting plane.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
            opt("plane", "string", "Plane"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form flatten planar",
    },
    CommandSpec {
        name: "form.interpolate",
        title: "Interpolate",
        description: "'mode' surface_to_points (default): moves the cage so the surface passes through the selected vertices' positions (all when none); points_to_surface: moves the vertices onto the surface.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
            opt("mode", "string", "surface_to_points | points_to_surface"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form interpolate fit through points",
    },
    CommandSpec {
        name: "form.thicken",
        title: "Thicken (Form)",
        description: "An open form made closed: an offset copy 'thickness' against its normals (negative: along them) joined along the open edges.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("thickness", "expr", "Thickness (default 2)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form thicken shell solid",
    },
    CommandSpec {
        name: "form.freeze",
        title: "Freeze",
        description: "Locks the selected vertices against edits.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form lock pin",
    },
    CommandSpec {
        name: "form.unfreeze",
        title: "UnFreeze",
        description: "Frees frozen vertices.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("vertices", "ids", "Cage vertices"),
            opt("edges", "edges", "Cage edges as [a, b]"),
            opt("faces", "ids", "Cage faces"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form unlock release",
    },
    CommandSpec {
        name: "form.mirror_internal",
        title: "Mirror - Internal",
        description: "Keeps the body mirror symmetric about 'plane' (default YZ): edits to a vertex move its mirror partner.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("plane", "string", "Mirror plane"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form mirror symmetry internal",
    },
    CommandSpec {
        name: "form.circular_internal",
        title: "Circular - Internal",
        description: "Keeps the body 'count'-fold (2 to 64) symmetric about the axis ('origin', 'axis'; default Z).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("origin", "vec3", "Axis point"),
            opt("axis", "vec3", "Axis direction"),
            opt("count", "number", "Copies around"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form circular symmetry internal",
    },
    CommandSpec {
        name: "form.mirror_duplicate",
        title: "Mirror - Duplicate",
        description: "Adds the body's mirror image about 'plane', joined where it meets the plane, and keeps it symmetric.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("plane", "string", "Mirror plane"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form mirror duplicate",
    },
    CommandSpec {
        name: "form.circular_duplicate",
        title: "Circular - Duplicate",
        description: "Adds 'count' − 1 copies (2 to 64 in all) about the axis, joined where they meet, and keeps them symmetric.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("origin", "vec3", "Axis point"),
            opt("axis", "vec3", "Axis direction"),
            opt("count", "number", "Copies around"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form circular duplicate pattern",
    },
    CommandSpec {
        name: "form.clear_symmetry",
        title: "Clear Symmetry",
        description: "Edits no longer mirror or repeat.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form clear symmetry",
    },
    CommandSpec {
        name: "form.isolate_symmetry",
        title: "Isolate Symmetry",
        description: "The body's symmetry is removed so its halves move on their own (the whole body, not only the picked faces).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form isolate symmetry",
    },
    CommandSpec {
        name: "form.repair",
        title: "Repair Body",
        description: "Removes collapsed faces and unused vertices and turns faces to agree with their neighbours.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form repair fix",
    },
    CommandSpec {
        name: "form.make_uniform",
        title: "Make Uniform",
        description: "Evens out the spacing of the cage vertices along the surface ('iterations', 1 to 100); open edges, creases and corners stay.",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("body", "number", "Body of the form (default: the last)"),
            opt("iterations", "number", "Rounds (default 4)"),
        ],
        contexts: FORM,
        ui_only: false,
        keywords: "form make uniform relax",
    },
    CommandSpec {
        name: "form.convert",
        title: "Convert",
        description: "A closed mesh body ('mesh') into a form, or the form's bodies into plain bodies (a Base Feature).",
        category: "Form",
        params: &[
            opt("form", "id", "Form feature (default: the last)"),
            opt("mesh", "bodies", "Mesh body to convert"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "form convert mesh quad brep",
    },
    CommandSpec {
        name: "form.display_mode",
        title: "Display Mode",
        description: "Box (cage only), Control Frame (cage and surface) or Smooth (surface only) display of the form being edited, Ctrl+1 / Ctrl+2 / Ctrl+3 in the application; without 'mode' it cycles (a setting of the desktop application).",
        category: "Form",
        params: &[opt("mode", "string", "box | frame | smooth")],
        contexts: FORM,
        ui_only: false,
        keywords: "form display box control frame smooth",
    },
    CommandSpec {
        name: "form.performance",
        title: "Enable Better Performance",
        description: "Hides the surface of the form being edited while its cage is edited ('on', default: toggle in the application; a setting of the desktop application).",
        category: "Form",
        params: &[opt("on", "boolean", "On")],
        contexts: FORM,
        ui_only: false,
        keywords: "form performance fast display",
    },
    CommandSpec {
        name: "config.create",
        title: "New Configuration",
        description: "A configuration called 'name' holding the current values of the user \
                      parameters and the suppressed features (replaces one of that name); it \
                      becomes the active one.",
        category: "Configurations",
        params: &[p("name", "string", "Name")],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "configuration design table family table variant",
    },
    CommandSpec {
        name: "config.list",
        title: "Configurations",
        description: "The configurations: their parameter values and suppressed features, \
                      and the active one.",
        category: "Configurations",
        params: &[],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "configurations list variants",
    },
    CommandSpec {
        name: "config.activate",
        title: "Activate Configuration",
        description: "Applies configuration 'name': its parameter values and suppressed \
                      features; regenerates and reports the sensors.",
        category: "Configurations",
        params: &[p("name", "string", "Configuration")],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "activate configuration switch variant",
    },
    CommandSpec {
        name: "config.set",
        title: "Set Configuration Value",
        description: "Sets user parameter 'parameter' to 'expression' in configuration 'name'.",
        category: "Configurations",
        params: &[
            p("name", "string", "Configuration"),
            p("parameter", "string", "User parameter"),
            p("expression", "expr", "Value"),
        ],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "configuration parameter value",
    },
    CommandSpec {
        name: "config.suppress",
        title: "Configuration Suppression",
        description: "Suppresses (or not) 'feature' in configuration 'name'.",
        category: "Configurations",
        params: &[
            p("name", "string", "Configuration"),
            p("feature", "id", "Feature"),
            opt("suppressed", "boolean", "Suppressed (default true)"),
        ],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "configuration suppress feature",
    },
    CommandSpec {
        name: "config.delete",
        title: "Delete Configuration",
        description: "Removes configuration 'name'.",
        category: "Configurations",
        params: &[p("name", "string", "Configuration")],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "configuration delete",
    },
    CommandSpec {
        name: "config.table",
        title: "Configuration Table",
        description: "The configurations as CSV: name, a column per user parameter, \
                      suppressed feature ids (separated by ;).",
        category: "Configurations",
        params: &[],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "design table csv spreadsheet configurations",
    },
    CommandSpec {
        name: "config.import",
        title: "Import Configuration Table",
        description: "Configurations from a CSV table ('csv' text or 'path') in the form of \
                      config.table; rows replace configurations of the same name.",
        category: "Configurations",
        params: &[
            opt("csv", "string", "CSV text"),
            opt("path", "string", "CSV file"),
        ],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "design table import csv configurations",
    },
    CommandSpec {
        name: "config.export",
        title: "Export Configurations",
        description: "Exports every configuration to 'directory' as <name>.<format> (step, \
                      stl, obj, 3mf); the design is left as it was.",
        category: "Configurations",
        params: &[
            p("directory", "string", "Folder"),
            opt("format", "string", "step | stl | obj | 3mf"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "export configurations batch variants",
    },
    CommandSpec {
        name: "sensor.add",
        title: "Sensor",
        description: "Watches a quantity after every change: 'quantity' mass (g), volume, area \
                      or distance (between two bodies) of 'bodies' (default the selected), \
                      with 'min' and 'max' limits that raise an alert.",
        category: "Inspect",
        params: &[
            opt("quantity", "string", "mass | volume | area | distance"),
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("name", "string", "Name"),
            opt("min", "number", "Lower limit"),
            opt("max", "number", "Upper limit"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "sensor monitor alert mass limit watch",
    },
    CommandSpec {
        name: "sensor.list",
        title: "Sensors",
        description: "Every sensor's value now and whether it is outside its limits.",
        category: "Inspect",
        params: &[],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "sensors values alerts",
    },
    CommandSpec {
        name: "sensor.delete",
        title: "Delete Sensor",
        description: "Removes sensor 'name'.",
        category: "Inspect",
        params: &[p("name", "string", "Sensor")],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "sensor delete",
    },
    CommandSpec {
        name: "feature.dependencies",
        title: "Feature Dependencies",
        description: "The parents of feature 'id' (what it reads, and why) and its children \
                      (what reads it): what an edit, a delete or a reorder affects.",
        category: "Timeline",
        params: &[p("id", "id", "Feature")],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "dependencies parents children reference viewer graph",
    },
    CommandSpec {
        name: "surface.reverse_normal",
        title: "Reverse Normal",
        description: "Flips which side of surface bodies faces out.",
        category: "Surface",
        params: &[opt(
            "bodies",
            "bodies",
            "Surface bodies (default: selected)",
        )],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "surface flip normal orientation",
    },
    CommandSpec {
        name: "material.list",
        title: "Materials Library",
        description: "Lists the physical materials (density g/cm³, Young's modulus, Poisson's \
                      ratio, yield and tensile strength MPa, conductivity, specific heat, \
                      expansion, appearance), the design's own materials and the appearances \
                      (paints and finishes).",
        category: "Modify",
        params: &[opt("category", "string", "Metal | Plastic | Wood | Other")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "material library physical appearance density",
    },
    CommandSpec {
        name: "material.assign",
        title: "Physical Material",
        description: "Assigns a physical material (key or name; 'default' clears) to bodies \
                      (default: selected). Mass in body.info follows it; the body takes the \
                      material's appearance unless it has its own.",
        category: "Modify",
        params: &[
            p("material", "string", "Material key or name"),
            opt("bodies", "bodies", "Bodies (default: selected)"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "physical material steel aluminum plastic density mass",
    },
    CommandSpec {
        name: "material.appearance",
        title: "Appearance",
        description: "Sets how bodies look (a paint or a material's appearance, by key or \
                      name; 'default' clears) without changing their physical material.",
        category: "Modify",
        params: &[
            p("appearance", "string", "Appearance key or name"),
            opt("bodies", "bodies", "Bodies (default: selected)"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "appearance color colour paint finish render look",
    },
    CommandSpec {
        name: "material.define",
        title: "New Material",
        description: "Defines a material in this design, starting from 'base' (default Steel) \
                      and overriding any of: density (g/cm³), youngs_modulus, yield_strength, \
                      tensile_strength (MPa), poisson, conductivity (W/m·K), specific_heat \
                      (J/kg·K), expansion (1/K), color [r,g,b] 0-1, metallic, roughness, \
                      opacity (0-1).",
        category: "Modify",
        params: &[
            p("name", "string", "Display name"),
            opt("key", "string", "Key (default from the name)"),
            opt("base", "string", "Material to start from"),
            opt("category", "string", "Category"),
            opt("density", "number", "g/cm³"),
            opt("youngs_modulus", "number", "MPa"),
            opt("poisson", "number", "Poisson's ratio"),
            opt("yield_strength", "number", "MPa"),
            opt("tensile_strength", "number", "MPa"),
            opt("conductivity", "number", "W/(m·K)"),
            opt("specific_heat", "number", "J/(kg·K)"),
            opt("expansion", "number", "1/K"),
            opt("color", "vec3", "Base colour [r, g, b], 0-1"),
            opt("metallic", "number", "0-1"),
            opt("roughness", "number", "0-1"),
            opt("opacity", "number", "0-1"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "custom material new define",
    },
    CommandSpec {
        name: "model.sphere",
        title: "Sphere",
        description: "A sphere primitive ('radius' expression, default 10, at 'center').",
        category: "Create",
        params: &[
            opt("radius", "expr", "Radius"),
            opt("center", "vec3", "Centre"),
            BODY_NAME,
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "ball sphere primitive",
    },
    CommandSpec {
        name: "model.torus",
        title: "Torus",
        description: "A torus primitive about 'axis' (default Z): 'major' radius of the ring \
                      (default 20) and 'minor' radius of its section (default 5).",
        category: "Create",
        params: &[
            opt("major", "expr", "Ring radius"),
            opt("minor", "expr", "Section radius"),
            opt("center", "vec3", "Centre"),
            opt("axis", "vec3", "Axis"),
            BODY_NAME,
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "ring donut torus primitive",
    },
    CommandSpec {
        name: "model.coil",
        title: "Coil",
        description: "A helical coil (spring) of round section: 'diameter' of the coil (20), \
                      'pitch' per turn (5), 'turns' (5), 'section' wire diameter (2), from \
                      'base' along 'axis'.",
        category: "Create",
        params: &[
            opt("diameter", "expr", "Coil diameter"),
            opt("pitch", "expr", "Rise per turn"),
            opt("turns", "expr", "Turns"),
            opt("section", "expr", "Wire diameter"),
            opt("base", "vec3", "Start of the axis"),
            opt("axis", "vec3", "Axis"),
            BODY_NAME,
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "spring helix coil thread",
    },
    CommandSpec {
        name: "generate.spur_gear",
        title: "Spur Gear",
        description: "An involute spur gear: 'module' (2), 'teeth' (20), 'pressure_angle' \
                      degrees (20), face width 'thickness' (10), 'bore' diameter (0: none); \
                      pitch diameter = module × teeth.",
        category: "Create",
        params: &[
            opt("module", "expr", "Module, mm"),
            opt("teeth", "expr", "Number of teeth"),
            opt("pressure_angle", "expr", "Pressure angle, degrees"),
            opt("thickness", "expr", "Face width"),
            opt("bore", "expr", "Bore diameter"),
            opt("center", "vec3", "Centre"),
            opt("axis", "vec3", "Axis"),
            BODY_NAME,
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "gear involute spur generator mechanical",
    },
    CommandSpec {
        name: "generate.bolt",
        title: "Hex Bolt",
        description: "An ISO 4017 hex head bolt: 'size' M3 to M24 (M8), shank 'length' (20) \
                      along 'axis' from 'base' (under the head). Threads are not modelled.",
        category: "Create",
        params: &[
            opt("size", "string", "ISO size, e.g. M8"),
            opt("length", "expr", "Shank length"),
            opt("base", "vec3", "Under the head"),
            opt("axis", "vec3", "Shank direction"),
            BODY_NAME,
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "bolt screw fastener hex iso metric",
    },
    CommandSpec {
        name: "generate.nut",
        title: "Hex Nut",
        description: "An ISO 4032 hex nut: 'size' M3 to M24 (M8); the bore is the thread's \
                      minor diameter.",
        category: "Create",
        params: &[
            opt("size", "string", "ISO size"),
            opt("base", "vec3", "Bearing face centre"),
            opt("axis", "vec3", "Axis"),
            BODY_NAME,
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "nut fastener hex iso metric",
    },
    CommandSpec {
        name: "generate.washer",
        title: "Washer",
        description: "An ISO 7089 plain washer: 'size' M3 to M24 (M8).",
        category: "Create",
        params: &[
            opt("size", "string", "ISO size"),
            opt("base", "vec3", "Underside centre"),
            opt("axis", "vec3", "Axis"),
            BODY_NAME,
        ],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "washer fastener iso metric",
    },
    CommandSpec {
        name: "model.fillet",
        title: "Fillet",
        description: "Rounds edges of a body with a constant 'radius' (a timeline feature; \
                      edit it later with feature.edit). Convex edges lose material, concave \
                      edges gain it. Any edge (straight, circular, elliptic, spline, \
                      intersection curve) between any two faces (planes, cylinders, cones, \
                      spheres, tori, NURBS). Edges: 'edges' as 'body/name' and every edge of \
                      the 'faces', else the selected edges and faces, all on one body. \
                      'tangent_chain' (default true) adds the edges that \
                      continue them smoothly, found again whenever the design regenerates. \
                      'check': true adds nothing and reports per edge whether the radius fits, \
                      the largest radius that does ('max_radius') and why a larger one does \
                      not ('reason': leaves_face, nearly_tangent, self_intersecting, \
                      too_short, topology); a failed fillet names the edge and the limit. \
                      'chord': true keeps the chord (the distance between the contact curves) \
                      at 'radius' along the edge; 'radii' gives a variable radius by positions \
                      0..1 along the chain (arc length) with a linear or smooth 'transition'. \
                      'type': 'two_lengths' uses 'radius' as Length 1 and 'length2' as Length 2 \
                      along the adjacent faces, joined by a tangent conic. 'flip' swaps sides. \
                      Supplying length2 alone also selects this mode. It supports single edges \
                      and tangent chains, including rounded hole rims, two/three-way corner \
                      joins and folded spines trimmed at their surface intersections. \
                      Chord/variable radius cannot be combined \
                      with two lengths; Deform Beyond Limit applies to constant radius mode. \
                      'resolve_overlaps': true (default false; it can take minutes on many \
                      touching edges) retains the requested constant radius and \
                      trims consumed faces/overlapping rounds with solid tools where supported \
                      (straight edges between planes and circular edges between coaxial faces). \
                      In that mode 'check' also builds the whole selection to verify it; \
                      per-edge limits still describe strict, non-overlapping blends. \
                      'auto_limit' (default true; designs saved before it stay strict) retains \
                      a valid solid at the largest tested \
                      size when the request fails; feature metrics/messages report requested \
                      and applied sizes ('check' keeps 'fits' for the requested size and \
                      reports the limited 'applied_size'). 'deform_beyond_limit' optionally changes a constant \
                      round into a tangent non-circular conic after its contact-fit limit; \
                      corner joins and folds use the same weighted curves; geometry that \
                      cannot form a validated solid retains the capped round. Set auto_limit:false for \
                      strict size errors.",
        category: "Modify",
        params: &[
            p(
                "radius",
                "expr",
                "Radius, chord, or first contact length with two_lengths",
            ),
            opt(
                "type",
                "string",
                "radius | two_lengths (default radius; length2 also selects two_lengths)",
            ),
            opt(
                "length2",
                "expr",
                "Second contact length for an asymmetric tangent conic fillet",
            ),
            opt(
                "two_lengths",
                "bool",
                "Select two contact lengths (GUI pending tool)",
            ),
            opt(
                "flip",
                "bool",
                "Swap the two fillet contact lengths between faces",
            ),
            opt(
                "chord",
                "bool",
                "Keep the chord constant instead of the radius",
            ),
            opt(
                "radii",
                "list",
                "Variable radius: a list of [position, radius] pairs (position 0..1 along the chain by arc length, the radius an expression)",
            ),
            opt("transition", "string", "linear | smooth (between 'radii')"),
            opt(
                "edges",
                "strings",
                "Edges as 'body/name' (default: selected)",
            ),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name': all their edges (default: selected)",
            ),
            opt(
                "tangent_chain",
                "boolean",
                "Also the edges tangent to the picked ones (default true)",
            ),
            opt(
                "check",
                "bool",
                "Report the fit and the maximum radius only",
            ),
            opt(
                "resolve_overlaps",
                "bool",
                "Trim overlapping rounds with solid tools, retaining the radius (default false; GUI on)",
            ),
            opt(
                "auto_limit",
                "bool",
                "Limit an oversized request to a tested valid size (default true); metrics report the applied size",
            ),
            opt(
                "deform_beyond_limit",
                "bool",
                "Beyond the radius limit, deform into a tangent non-circular conic where supported (default false)",
            ),
        ],
        contexts: &[Context::EdgeSelected, Context::HasBodies],
        ui_only: false,
        keywords: "fillet round blend edge radius",
    },
    CommandSpec {
        name: "model.chamfer",
        title: "Chamfer",
        description: "Cuts edges of a body flat. 'type' equal_distance (default: 'distance' \
                      back on both faces), two_distances ('distance' on the edge's first \
                      face, 'distance2' on the second) or distance_angle ('distance' on the \
                      first face, the cut at 'angle' from it, default 45 deg); 'flip' swaps \
                      the faces. A timeline feature; edges, 'tangent_chain' and 'check' as \
                      for model.fillet ('max_distance' in the report). 'resolve_overlaps': true \
                      trims overlapping cuts and consumed faces with solid tools where supported, \
                      retaining both distances; 'check' verifies the whole selection in that mode. \
                      'auto_limit' (default true) keeps a valid cut at a tested size if the request \
                      is too large, scaling both distances together; metrics report the applied \
                      distance. Set auto_limit:false for strict size errors.",
        category: "Modify",
        params: &[
            p("distance", "expr", "Distance"),
            opt(
                "type",
                "string",
                "equal_distance | two_distances | distance_angle",
            ),
            opt("distance2", "expr", "Second distance (two_distances)"),
            opt(
                "angle",
                "expr",
                "Angle from the first face (distance_angle)",
            ),
            opt("flip", "bool", "Swap the faces the distances apply to"),
            opt(
                "edges",
                "strings",
                "Edges as 'body/name' (default: selected)",
            ),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name': all their edges (default: selected)",
            ),
            opt(
                "tangent_chain",
                "boolean",
                "Also the edges tangent to the picked ones (default true)",
            ),
            opt(
                "check",
                "bool",
                "Report the fit and the maximum distance only",
            ),
            opt(
                "resolve_overlaps",
                "bool",
                "Trim overlapping cuts with solid tools, retaining the distances (default false; GUI on)",
            ),
            opt(
                "auto_limit",
                "bool",
                "Limit oversized chamfer distances to a tested valid size, preserving their ratio (default true)",
            ),
        ],
        contexts: &[Context::EdgeSelected, Context::HasBodies],
        ui_only: false,
        keywords: "chamfer bevel edge cut",
    },
    CommandSpec {
        name: "model.press_pull",
        title: "Press Pull",
        description: "Press Pull: by what is selected (or passed), faces are offset \
                      (model.offset_face), edges filleted (model.fillet with the distance as \
                      radius) or a sketch's profiles extruded (model.extrude), by 'distance'.",
        category: "Modify",
        params: &[
            p("distance", "expr", "Distance"),
            opt("faces", "strings", "Faces as 'body/name'"),
            opt("edges", "strings", "Edges as 'body/name'"),
        ],
        contexts: &[Context::Model, Context::Sketch],
        ui_only: false,
        keywords: "press pull push offset face drag",
    },
    CommandSpec {
        name: "model.base_feature",
        title: "Create Base Feature",
        description: "Captures bodies ('bodies', else the selected bodies) as they are now in a \
                      Base Feature that replaces them: the features before no longer drive \
                      them (direct edits such as Offset Face, Press Pull and Fillet go on \
                      after it). The bodies keep their names.",
        category: "Create",
        params: &[
            opt("bodies", "strings", "Bodies (default: selected)"),
            BODY_NAME,
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "base feature dumb solid freeze history direct edit",
    },
    CommandSpec {
        name: "model.boundary_fill",
        title: "Boundary Fill",
        description: "Bodies from the cells of space that tool bodies ('tools', else the \
                      selected bodies) and planes ('planes', else the selected construction \
                      planes) enclose. The cells are numbered from 1 in centroid order (x, y, \
                      z) and listed in the feature's messages; 'cells' keeps some (default \
                      all), 'merge' makes one body of them, 'remove_tools' removes the tool \
                      bodies.",
        category: "Create",
        params: &[
            opt("tools", "strings", "Tool bodies (default: selected)"),
            opt("planes", "array", "Tool planes"),
            opt("cells", "array", "Cells to keep, from 1 (default all)"),
            opt("merge", "bool", "One body of the kept cells"),
            opt("remove_tools", "bool", "Remove the tool bodies"),
            BODY_NAME,
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "boundary fill cell enclosed volume space between",
    },
    CommandSpec {
        name: "inspect.validate",
        title: "Validate",
        description: "Checks bodies ('bodies', else the selected ones, else all): B-rep \
                      topology and geometry (loops, vertices on curves, pcurves, manifold \
                      edges, closed shells; for closed solids a positive volume, its centroid \
                      inside the body's box and every face pointing out of the material) and \
                      meshes (open, non-manifold edges, degenerate triangles). Returns each \
                      body's problems. Features run these checks on the bodies they make: see \
                      'valid' and 'checks' in their results.",
        category: "Inspect",
        params: &[opt(
            "bodies",
            "strings",
            "Bodies (default: selected, else all)",
        )],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "validate check repair topology errors healthy",
    },
    CommandSpec {
        name: "inspect.compare",
        title: "Compare",
        description: "How body 'b' differs from body 'a' (default the two selected bodies): \
                      the volume only in b (added), only in a (removed) and whether they \
                      match.",
        category: "Inspect",
        params: &[
            opt("a", "string", "First body"),
            opt("b", "string", "Second body"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "compare difference diff versions changed",
    },
    CommandSpec {
        name: "script.run",
        title: "Run Script",
        description: "Runs a script of commands in order: 'text' (or the file at 'path'), one \
                      command per line as `name {json args}` (# comments), or a JSON list of \
                      {\"command\", \"args\"}. Stops at the first error and says which step \
                      failed. Each command is its own undo step.",
        category: "Utilities",
        params: &[
            opt("text", "string", "The script"),
            opt("path", "string", "A script file"),
        ],
        contexts: &[Context::Always],
        ui_only: false,
        keywords: "script macro batch automate add-in run commands",
    },
    CommandSpec {
        name: "model.derive",
        title: "Derive",
        description: "Brings the visible bodies of another DeuteriumCAD design ('path', a .cadt \
                      file) into this one, without their history (an Import-like timeline \
                      feature naming the source).",
        category: "Insert",
        params: &[p("path", "string", "The .cadt design"), BODY_NAME],
        contexts: &[Context::Model],
        ui_only: false,
        keywords: "derive insert design part reuse link",
    },
    CommandSpec {
        name: "model.hole",
        title: "Hole",
        description: "Drills holes into a body (a Hole timeline feature). Placement: 'sketch' \
                      (its free points and circle centres, or 'points' as entity ids; default \
                      the selected sketch), or 'face' (a planar face or plane) with 'points' \
                      [[x, y, z], ...]. Shape: 'diameter' (5 mm), 'depth' (10 mm) or 'extent' \
                      through, 'tip_angle' (118 deg; 'flat'), 'type' simple | counterbore \
                      ('cbore_diameter', 'cbore_depth') | countersink ('csk_diameter', \
                      'csk_angle'), 'flip', 'tap' (M3..M24: the bore is the tap drill, the \
                      thread cosmetic). 'body': the body drilled (default: the face's or the \
                      sketch's body).",
        category: "Create",
        params: &[
            opt("sketch", "int", "Sketch with the hole points"),
            opt("face", "string", "Planar face or plane (with 'points')"),
            opt(
                "points",
                "array",
                "Points: [x, y, z] on the face, or sketch entity ids",
            ),
            opt("diameter", "expr", "Diameter"),
            opt("depth", "expr", "Depth"),
            opt("extent", "string", "distance | through"),
            opt("type", "string", "simple | counterbore | countersink"),
            opt("tip_angle", "expr", "Drill point angle, or 'flat'"),
            opt("cbore_diameter", "expr", "Counterbore diameter"),
            opt("cbore_depth", "expr", "Counterbore depth"),
            opt("csk_diameter", "expr", "Countersink diameter"),
            opt("csk_angle", "expr", "Countersink angle"),
            opt("tap", "string", "Thread size for a tapped hole (M6)"),
            opt("flip", "bool", "Drill the other way"),
            opt("body", "string", "Body to drill"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "hole drill bore counterbore countersink tapped thread",
    },
    CommandSpec {
        name: "model.rib",
        title: "Rib",
        description: "A thin wall from open sketch lines ('sketch', 'curves'; default the active \
                      sketch's selected curves or all), 'thickness' across the sketch plane \
                      ('thickness_direction' symmetric | one_side, 'flip_side'), grown in the \
                      sketch plane from the line ('flip' the other side) to the next faces \
                      ('extent' to_next) or 'depth', and joined to 'body' (default: the \
                      sketch's body, the only body or the selected one).",
        category: "Create",
        params: &[
            opt("sketch", "id", "Sketch of the lines"),
            opt("curves", "ids", "Lines (default all)"),
            opt("thickness", "expr", "Thickness (2 mm)"),
            opt("thickness_direction", "string", "symmetric | one_side"),
            opt("flip_side", "bool", "One side: the other side"),
            opt("extent", "string", "to_next | depth"),
            opt("depth", "expr", "Depth"),
            opt("flip", "bool", "Grow the other way"),
            opt("body", "string", "Body to join"),
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "rib stiffener gusset wall thin",
    },
    CommandSpec {
        name: "model.web",
        title: "Web",
        description: "Thin walls from open sketch lines, 'thickness' in the sketch plane, grown \
                      across it ('flip' the other way) to the next faces or 'depth'; 'extend' \
                      (default true) runs them on past the line ends to the next faces. Options \
                      otherwise as model.rib.",
        category: "Create",
        params: &[
            opt("sketch", "id", "Sketch of the lines"),
            opt("curves", "ids", "Lines (default all)"),
            opt("thickness", "expr", "Thickness (2 mm)"),
            opt("thickness_direction", "string", "symmetric | one_side"),
            opt("flip_side", "bool", "One side: the other side"),
            opt("extent", "string", "to_next | depth"),
            opt("depth", "expr", "Depth"),
            opt("flip", "bool", "Grow the other way"),
            opt("extend", "bool", "Run on past the line ends (default true)"),
            opt("body", "string", "Body to join"),
        ],
        contexts: &[Context::Sketch, Context::Model],
        ui_only: false,
        keywords: "web grid rib wall thin egg crate",
    },
    CommandSpec {
        name: "model.thread",
        title: "Thread",
        description: "An ISO metric thread on cylindrical faces of one body ('faces', else the \
                      selected faces): shafts get external threads, holes internal ones. \
                      'size' M3..M24 or auto (the size that fits), 'length' (default the full \
                      face; 'full'), 'offset' from the face's end. Cosmetic: the helix is \
                      drawn, the geometry is unchanged (modelled threads are not available \
                      yet). A timeline feature.",
        category: "Create",
        params: &[
            opt("faces", "strings", "Cylindrical faces as 'body/name'"),
            opt("size", "string", "M3..M24 or auto"),
            opt("length", "expr", "Thread length (default full)"),
            opt("offset", "expr", "Offset from the face's end"),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "thread tapped screw metric cosmetic bolt",
    },
    CommandSpec {
        name: "model.align",
        title: "Align",
        description: "Moves bodies rigidly so 'from' (a face, edge, vertex or point of them) \
                      meets 'to': planes become coplanar facing each other ('flip': the same \
                      way), lines and circle axes collinear (circle centres meet), points \
                      coincide; a point goes onto a line or plane. References as for the \
                      construction commands ({\"face\": \"body/name\"}, {\"edge\": …}, \
                      {\"vertex\": …}, [x, y, z], XY, a construction feature id). A timeline \
                      feature that follows its references.",
        category: "Modify",
        params: &[
            p("from", "geometry", "Geometry on the bodies"),
            p("to", "geometry", "Where it goes"),
            opt(
                "bodies",
                "strings",
                "Bodies to move (default: the body of 'from')",
            ),
            opt("flip", "boolean", "Face the same way / run the other way"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "align mate snap face to face move position",
    },
    CommandSpec {
        name: "model.emboss",
        title: "Emboss",
        description: "Raises a sketch's profiles (text included; 'profiles' points inside some, \
                      default all) 'depth' off faces of a body ('faces', else the selected \
                      faces), or sinks them ('type' deboss). The profiles are projected along \
                      the sketch normal, so they follow curved faces. A timeline feature.",
        category: "Create",
        params: &[
            opt("sketch", "id", "Sketch of the profiles or text"),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name' (default: selected)",
            ),
            opt("depth", "expr", "Depth (1 mm)"),
            opt("type", "string", "emboss | deboss"),
            opt(
                "profiles",
                "points",
                "Points inside the profiles (default all)",
            ),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "emboss deboss engrave raise text logo label stamp",
    },
    CommandSpec {
        name: "model.silhouette_split",
        title: "Silhouette Split",
        description: "Splits faces along their outline seen along 'direction' (X/Y/Z, an axis, \
                      a straight edge, or a plane's normal; default Z): spheres at the great \
                      circle square to it, cylinders lying across it along their two outline \
                      lines. Faces: 'faces', else the selected faces, else every face of 'body' \
                      or the selected body. A timeline feature.",
        category: "Modify",
        params: &[
            opt("direction", "geometry", "View direction (default Z)"),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name' (default: selected)",
            ),
            opt("body", "body", "Body (every face)"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "silhouette split outline parting line mould",
    },
    CommandSpec {
        name: "model.split_face",
        title: "Split Face",
        description: "Splits faces of a solid where 'plane' (XY/XZ/YZ, a construction plane \
                      or a planar face as {\"face\": \"body/name\"}) crosses them, moved \
                      'offset' along its normal; or with 'line' (an axis or straight edge) \
                      the plane through it at 'angle'. The body keeps its shape and gains \
                      faces (with derived names). Faces: 'faces', else the selected faces, \
                      else every face the plane crosses on 'body' or the selected body. A \
                      timeline feature.",
        category: "Modify",
        params: &[
            opt("plane", "geometry", "Splitting plane"),
            opt(
                "line",
                "geometry",
                "Line the cut goes through (instead of a plane)",
            ),
            opt("offset", "expr", "Offset along the plane's normal"),
            opt("angle", "expr", "Angle about the line"),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name' (default: selected)",
            ),
            opt("body", "body", "Body (every face the plane crosses)"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "split face divide imprint partition",
    },
    CommandSpec {
        name: "model.offset_face",
        title: "Offset Face",
        description: "Moves faces of a solid 'distance' along their normals (negative: into \
                      the body); the faces around them extend or shrink to meet them (a \
                      timeline feature). Faces: 'faces' as 'body/name', else the selected \
                      faces, all on one body. Planes, cylinders, cones, spheres, tori and \
                      B-spline faces.",
        category: "Modify",
        params: &[
            p("distance", "expr", "Distance"),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name' (default: selected)",
            ),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "offset face push pull move face thicken wall",
    },
    CommandSpec {
        name: "model.shell",
        title: "Shell",
        description: "Hollows a solid to walls 'thickness' thick, open at 'faces' (else the \
                      selected faces; none: a closed hollow of 'body' or the selected body). \
                      'direction' inside (default) or outside. A timeline feature.",
        category: "Modify",
        params: &[
            p("thickness", "expr", "Thickness"),
            opt(
                "faces",
                "strings",
                "Faces to open as 'body/name' (default: selected)",
            ),
            opt("body", "body", "Body to hollow closed (no open faces)"),
            opt("direction", "string", "inside | outside"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "shell hollow wall thickness enclosure",
    },
    CommandSpec {
        name: "model.draft",
        title: "Draft",
        description: "Tilts faces by 'angle' (degrees) about where they cross the 'neutral' \
                      plane (default XY), leaning so the part leaves a mould along the plane's \
                      normal ('flip' pulls the other way). Planar faces stay planar; cylinders \
                      along the pull become cones. A timeline feature.",
        category: "Modify",
        params: &[
            p("angle", "expr", "Draft angle"),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name' (default: selected)",
            ),
            opt(
                "neutral",
                "geometry",
                "Neutral plane: XY/XZ/YZ, a construction plane or a planar face",
            ),
            opt("flip", "boolean", "Pull the other way"),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "draft taper mould mold angle pull",
    },
    CommandSpec {
        name: "model.replace_face",
        title: "Replace Face",
        description: "Gives faces of a solid the surface of 'target' (a face of another body \
                      as {\"face\": \"body/name\"}, a construction plane or XY/XZ/YZ); the faces \
                      around them extend or shrink to meet it. A timeline feature.",
        category: "Modify",
        params: &[
            p("target", "geometry", "The face or plane to replace with"),
            opt(
                "faces",
                "strings",
                "Faces as 'body/name' (default: selected)",
            ),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "replace face surface match trim to",
    },
    CommandSpec {
        name: "model.deform",
        title: "Deform",
        description: "Deforms bodies in place (Simple Deform): 'type' bend | twist | \
                      taper | shear along 'axis' (default Z) from 'origin' over 'length' \
                      (defaults: the bodies' extent along the axis); 'angle' (bend, twist, \
                      shear; degrees), 'scale' (taper, at the end), 'direction' (bend and \
                      shear, across the axis). Faces become fitted B-splines.",
        category: "Modify",
        params: &[
            p("type", "string", "bend | twist | taper | shear"),
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("angle", "expr", "Angle, degrees"),
            opt("scale", "expr", "Taper end scale"),
            opt("length", "expr", "Length of the deformed range"),
            opt("axis", "vec3", "Axis"),
            opt("origin", "vec3", "Start of the range on the axis"),
            opt("direction", "vec3", "Bend / shear direction"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "deform bend twist taper shear flex warp simple deform",
    },
    CommandSpec {
        name: "model.lattice",
        title: "Lattice Deform",
        description: "Free-form deformation of bodies by a control lattice around them \
                      ('divisions' [l, m, n], default [2, 2, 2]; 'margin' share of the size, \
                      0.05): 'moves' [{index: [i, j, k], offset: [x, y, z]}] displace control \
                      points; model.lattice_move edits them later.",
        category: "Modify",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("divisions", "ids", "[l, m, n]"),
            opt("margin", "number", "Box margin as a share of the size"),
            opt("moves", "objects", "Moved control points"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "lattice ffd freeform cage deform sculpt",
    },
    CommandSpec {
        name: "model.lattice_move",
        title: "Move Lattice Points",
        description: "Moves control points of a lattice deformation: 'moves' [{index, offset}] \
                      set (or with 'relative' add to) their offsets.",
        category: "Modify",
        params: &[
            p("feature", "id", "Lattice feature"),
            p(
                "moves",
                "objects",
                "[{index: [i, j, k], offset: [x, y, z]}]",
            ),
            opt("relative", "boolean", "Add to the current offsets"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "lattice point move ffd",
    },
    CommandSpec {
        name: "simulate.static",
        title: "Static Stress",
        description: "Linear static stress of a solid body on a voxel finite-element mesh \
                      ('resolution' elements along the longest side, default 32): 'fixed' faces \
                      ['body/name'], 'loads' [{faces, force: [x, y, z] N}, {faces, pressure: \
                      MPa} or {faces, magnitude: N, direction: 'normal' (into the faces, the \
                      default) or [x, y, z], flip}], 'gravity'. Uses the body's physical \
                      material. Answers the largest \
                      von Mises stress, displacement, safety factor and reactions; the stress \
                      (or 'show': 'displacement') is drawn on the body.",
        category: "Simulation",
        params: &[
            p("fixed", "strings", "Fixed faces"),
            opt(
                "loads",
                "objects",
                "[{faces, force} | {faces, pressure} | {faces, magnitude, direction, flip}]",
            ),
            opt("body", "body", "Body (default: selected)"),
            opt("gravity", "boolean", "Add self-weight (-Z)"),
            opt("resolution", "number", "Elements along the longest side"),
            opt("show", "string", "stress | displacement"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "fea stress strain displacement safety factor simulation load",
    },
    CommandSpec {
        name: "simulate.modal",
        title: "Modal Frequencies",
        description: "Natural frequencies (Hz) and mode shapes of a solid body with 'fixed' \
                      faces; 'modes' (6).",
        category: "Simulation",
        params: &[
            p("fixed", "strings", "Fixed faces"),
            opt("modes", "number", "Number of modes"),
            opt("body", "body", "Body (default: selected)"),
            opt("resolution", "number", "Elements along the longest side"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "modal vibration frequency resonance eigen simulation",
    },
    CommandSpec {
        name: "simulate.thermal",
        title: "Thermal",
        description: "Steady-state heat conduction: 'temperatures' [{faces, value}], 'heat' \
                      [{faces, power W}], 'convection' [{faces, coefficient W/m²K, ambient}]; \
                      conductivity from the body's material (or 'conductivity' W/m·K).",
        category: "Simulation",
        params: &[
            opt("temperatures", "objects", "Fixed temperatures"),
            opt("heat", "objects", "Heat inputs"),
            opt("convection", "objects", "Convection"),
            opt("conductivity", "number", "W/(m·K)"),
            opt("body", "body", "Body (default: selected)"),
            opt("resolution", "number", "Elements along the longest side"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "thermal heat temperature conduction convection simulation",
    },
    CommandSpec {
        name: "simulate.topology",
        title: "Shape Optimization",
        description: "Topology optimisation (SIMP, minimum compliance): keeps 'volume_fraction' \
                      (0.4) of the body under 'fixed' faces and 'loads' over 'iterations' (30); \
                      the optimised shape is added as a mesh body (convert it with mesh.convert).",
        category: "Simulation",
        params: &[
            p("fixed", "strings", "Fixed faces"),
            p("loads", "objects", "[{faces, force} | {faces, pressure}]"),
            opt("volume_fraction", "number", "Share of the volume to keep"),
            opt("iterations", "number", "Iterations"),
            opt("body", "body", "Body (default: selected)"),
            opt("resolution", "number", "Elements along the longest side"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "topology optimization generative shape lightweight simp",
    },
    CommandSpec {
        name: "simulate.clear",
        title: "Clear Results",
        description: "Stops showing the last simulation result.",
        category: "Simulation",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "simulation results clear hide",
    },
    CommandSpec {
        name: "optimize.parameters",
        title: "Optimize Parameters",
        description: "Varies user parameters ('parameters' [{name, min, max, unit}]) to minimise \
                      (or 'goal': 'max') an 'objective' {metric, body} — metric mass (g), volume, \
                      area, max_von_mises or max_displacement (these two with 'study': \
                      simulate.static arguments) — under 'constraints' [{metric, body, min, \
                      max, study}], by Nelder–Mead over regenerations ('iterations', 40). The \
                      best values stay in the parameters.",
        category: "Simulation",
        params: &[
            p("parameters", "objects", "[{name, min, max, unit}]"),
            p("objective", "object", "{metric, body, goal}"),
            opt(
                "constraints",
                "objects",
                "[{metric, body, min, max, study}]",
            ),
            opt("iterations", "number", "Nelder–Mead iterations"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "optimize optimise parameter design study lightweight minimize",
    },
    CommandSpec {
        name: "model.pattern_path",
        title: "Pattern on Path",
        description: "Copies bodies along a path of sketch curves ('path': sketch id or \
                      {sketch, curves}): 'count' instances (5) 'spacing' apart, or spread end to \
                      end without it; 'aligned' turns them with the path (default true); 'join' \
                      unites them with the source.",
        category: "Create",
        params: &[
            p("path", "sketch_ref", "Path sketch id or {sketch, curves}"),
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("count", "expr", "Number of instances"),
            opt("spacing", "expr", "Distance between instances"),
            opt("aligned", "boolean", "Turn with the path"),
            opt("join", "boolean", "Join with the source"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "pattern path curve array along",
    },
    CommandSpec {
        name: "model.pattern_variable",
        title: "Variable Pattern",
        description: "Copies bodies with per-instance expressions in i (1 to count−1) and n \
                      (the count): 'translation' [x, y, z], 'angle' about 'axis' through \
                      'axis_origin', uniform 'scale' about the axis origin. E.g. a spiral \
                      staircase: translation ['0', '0', 'i*20'], angle 'i*15'; a growing \
                      row: translation ['i*i*5', '0', '0'], scale '1 + i/n'.",
        category: "Create",
        params: &[
            p("count", "expr", "Number of instances (with the original)"),
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("translation", "strings", "[x, y, z] expressions in i, n"),
            opt("angle", "expr", "Rotation in i, n (degrees)"),
            opt("axis", "vec3", "Rotation axis"),
            opt("axis_origin", "vec3", "Rotation centre"),
            opt("scale", "expr", "Scale in i, n"),
            opt("join", "boolean", "Join with the source"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "pattern variable expression procedural array spiral",
    },
    CommandSpec {
        name: "generate.design",
        title: "Generative Design",
        description: "Grows the lightest stiff shape that connects 'preserves' (bodies to keep: \
                      connectors, bosses, pads; default: the selected bodies) and carries \
                      'loads' to the 'fixed' faces (faces as 'body/name' on the preserves), \
                      keeping out of 'obstacles' (bodies), inside 'space' (a body) or a box \
                      'margin' around the preserves. A load is {faces, force: [x, y, z] N} or \
                      {faces, magnitude N, direction, flip}: direction 'normal' (the default, \
                      pushing into the faces), [x, y, z], or a planar face's normal or a \
                      straight edge as 'body/name'; flip reverses it. \
                      'volume_fraction' (0.2) is the share of the design space to fill \
                      (the margin is a fifteenth of the preserves' size unless given); \
                      'material' defaults to the first preserve's; 'resolution' (32) elements \
                      along the longest side, 'iterations' (25). A timeline feature: the outcome \
                      is a mesh body, designed again when its inputs change; 'metrics' report \
                      mass, maximum stress, displacement and safety factor.",
        category: "Simulation",
        params: &[
            p("fixed", "strings", "Fixed faces 'body/name'"),
            p(
                "loads",
                "objects",
                "[{faces, force: [x, y, z]} or {faces, magnitude, direction, flip}]",
            ),
            opt("preserves", "bodies", "Bodies to keep (default: selected)"),
            opt("obstacles", "bodies", "Bodies to keep out of"),
            opt("space", "body", "Body to design inside"),
            opt("margin", "expr", "Box padding around the preserves"),
            opt("volume_fraction", "expr", "Share of the design space (0.2)"),
            opt("material", "string", "Material key"),
            opt(
                "resolution",
                "number",
                "Elements along the longest side (32)",
            ),
            opt("iterations", "number", "Optimisation iterations (25)"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "generative design topology optimise lightweight organic bracket preserve obstacle",
    },
    CommandSpec {
        name: "generate.lattice",
        title: "Lattice Infill",
        description: "Fills a solid body with a lattice as a new mesh body: 'type' gyroid \
                      (default), schwarz_p, diamond or cubic (struts); 'cell' size (10 mm), wall \
                      or strut 'thickness' (15% of the cell); 'resolution' of the sampling grid.",
        category: "Create",
        params: &[
            opt("body", "body", "Body (default: selected)"),
            opt("type", "string", "gyroid | schwarz_p | diamond | cubic"),
            opt("cell", "number", "Cell size, mm"),
            opt("thickness", "number", "Wall or strut thickness, mm"),
            opt("resolution", "number", "Grid cells along the longest side"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "lattice gyroid tpms infill procedural lightweight schwarz diamond",
    },
    CommandSpec {
        name: "generate.texture",
        title: "Surface Texture",
        description: "Embosses a procedural texture into a solid body as a new mesh body (for \
                      printing and rendering): 'pattern' knurl (default), ribs, hex, voronoi \
                      or noise; 'period' (2 mm), 'depth' (20% of the period; negative carves \
                      in), 'edge' length of the remeshed surface, 'faces' to limit it to \
                      ('body/name'; it fades out towards the others), 'seed'.",
        category: "Create",
        params: &[
            opt("body", "body", "Body (default: selected)"),
            opt("pattern", "string", "knurl | ribs | hex | voronoi | noise"),
            opt("period", "number", "Pattern period, mm"),
            opt("depth", "number", "Relief height, mm"),
            opt("edge", "number", "Mesh edge length, mm"),
            opt("faces", "strings", "Faces to texture"),
            opt("seed", "number", "Random seed (voronoi, noise)"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "texture knurl knurling grip emboss displacement voronoi pattern surface",
    },
    CommandSpec {
        name: "render.image",
        title: "Render",
        description: "Path traces the visible bodies with their appearances (material.appearance) \
                      under a sky and sun, with a ground that catches shadows, to a PNG at \
                      'path': 'width' × 'height' (800 × 600), 'samples' per pixel (64), \
                      'bounces' (4), 'view' home / front / back / left / right / top / bottom \
                      or a direction [x, y, z], 'ground'.",
        category: "Render",
        params: &[
            p("path", "string", "PNG file"),
            opt("width", "number", "Pixels"),
            opt("height", "number", "Pixels"),
            opt("samples", "number", "Samples per pixel"),
            opt("bounces", "number", "Light bounces"),
            opt("view", "string", "Named view or direction"),
            opt("ground", "boolean", "Ground plane with shadows"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "render ray trace path tracing photo image png realistic",
    },
    CommandSpec {
        name: "model.combine",
        title: "Combine",
        description: "Combine: joins the 'tools' to the 'target' body, cuts them out \
                      of it or keeps only the volume they share (operation join, the default, \
                      cut or intersect). The target keeps its id; the tools are consumed \
                      unless 'keep_tools'. A timeline feature.",
        category: "Modify",
        params: &[
            p("target", "body", "Target body"),
            p(
                "tools",
                "bodies",
                "Tool bodies (at least one, not the target)",
            ),
            opt("operation", "string", "join | cut | intersect"),
            opt("keep_tools", "boolean", "Keep the tool bodies"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "boolean union subtract intersect fuse",
    },
    CommandSpec {
        name: "mesh.convert",
        title: "Convert Mesh",
        description: "Makes a B-rep body from a mesh body (a Convert Mesh feature; the mesh body stays; a mesh that is not closed becomes a surface body). prismatic (default): flat regions become single planar faces, curved regions stay faceted; hybrid: each face group becomes a face on its best analytic surface (plane, cylinder, cone, sphere, torus) with exact intersection edges, freeform groups stay faceted; faceted: a planar face per triangle; subdivision / patches: a smooth body fitted to a closed mesh over a cage from decimation; auto_surface: B-spline patches over a feature-aligned quad layout with sharp edges kept as creases. Every method reports how far the mesh is from the result (metrics deviation_max, deviation_mean, deviation_rms, deviation_within, deviation_tolerance).",
        category: "Mesh",
        params: &[
            p("body", "body", "Mesh body"),
            opt(
                "method",
                "string",
                "prismatic (default) | hybrid (analytic faces with exact edges) | faceted | subdivision (smooth cage surface) | patches (denser B-spline patches over the cage layout) | auto_surface (patches over a feature-aligned quad layout)",
            ),
            opt(
                "patches",
                "number",
                "subdivision, patches, auto_surface: about how many patches (default 400; auto_surface 4000)",
            ),
            opt(
                "controls",
                "number",
                "patches: control points per patch side, 5-12 (default 6); auto_surface: 4-12 (default 6)",
            ),
            BODY_NAME,
        ],
        contexts: &[Context::HasMeshBodies],
        ui_only: false,
        keywords: "mesh to brep solid stl faceted prismatic hybrid analytic organic subdivision patches auto surface reverse engineering scan",
    },
    CommandSpec {
        name: "mesh.face_groups",
        title: "Generate Face Groups",
        description: "Divides a mesh body into face groups (a Face Groups feature). fast: a boundary where neighbouring triangles turn by more than angle, groups smaller than min_size percent of the area merged into a neighbour. Convert Mesh follows the groups; the result's 'groups' says how many.",
        category: "Mesh",
        params: &[
            p("body", "body", "Mesh body"),
            opt("method", "string", "fast (default)"),
            opt(
                "angle",
                "number",
                "Angle threshold in degrees, above 0 and at most 180 (default 20)",
            ),
            opt(
                "min_size",
                "number",
                "Smallest group, percent of the area, 0 to 100 (default 0.1)",
            ),
        ],
        contexts: &[Context::HasMeshBodies],
        ui_only: false,
        keywords: "segment regions mesh groups prepare",
    },
    CommandSpec {
        name: "mesh.reduce",
        title: "Reduce",
        description: "Fewer triangles on a mesh body (a Reduce feature; the body keeps its id, its face groups are dropped). type face_count (default: half the triangles), proportion (percent to keep) or tolerance (largest deviation, mm); remesh_type adaptive (default: quadric error decimation, small triangles where the shape has detail) or uniform (even triangles: an isotropic remesh to the count). Sharp edges (over 40 degrees) and boundaries are kept unless preserve_sharp / preserve_boundaries is false.",
        category: "Mesh",
        params: &[
            p("body", "body", "Mesh body"),
            opt(
                "type",
                "string",
                "face_count (default) | proportion | tolerance",
            ),
            opt(
                "faces",
                "number",
                "face_count: triangles to keep (default half)",
            ),
            opt(
                "proportion",
                "number",
                "proportion: percent of the triangles to keep (default 50)",
            ),
            opt(
                "tolerance",
                "number",
                "tolerance: largest deviation from the original, mm (default 0.05)",
            ),
            opt(
                "remesh_type",
                "string",
                "face_count / proportion: adaptive (default) | uniform",
            ),
            opt(
                "preserve_sharp",
                "boolean",
                "Keep sharp edges (default true)",
            ),
            opt(
                "preserve_boundaries",
                "boolean",
                "Boundary vertices stay (default true)",
            ),
        ],
        contexts: &[Context::HasMeshBodies],
        ui_only: false,
        keywords: "decimate simplify fewer triangles polygons mesh reduce lower poly",
    },
    CommandSpec {
        name: "mesh.remesh",
        title: "Remesh",
        description: "Rebuilds a mesh body's triangles at a new size (a Remesh feature; the body keeps its id, its face groups are dropped): edges split, collapsed, flipped and relaxed, vertices kept on the original surface. type uniform (default: even edges) or adaptive (shorter where the surface curves); density 0 to 1 (0.5 keeps the mean edge length, 1 halves it, 0 doubles it) or length (target edge length, mm). Sharp edges (over 40 degrees) stay as lines unless preserve_sharp is false; boundaries always stay.",
        category: "Mesh",
        params: &[
            p("body", "body", "Mesh body"),
            opt("type", "string", "uniform (default) | adaptive"),
            opt("density", "number", "0 (coarser) to 1 (finer), default 0.5"),
            opt(
                "length",
                "number",
                "Target edge length, mm (overrides density)",
            ),
            opt(
                "preserve_sharp",
                "boolean",
                "Keep sharp edges (default true)",
            ),
        ],
        contexts: &[Context::HasMeshBodies],
        ui_only: false,
        keywords: "remesh isotropic triangles refine coarsen density mesh",
    },
    CommandSpec {
        name: "mesh.smooth",
        title: "Smooth",
        description: "Smooths a mesh body (a Smooth feature: Taubin smoothing, which removes noise without shrinking; the triangles stay the same). smoothness 0 (unchanged) to 1 (strongest), default 0.5. Vertices on sharp edges move only along them and boundary vertices stay unless preserve_sharp / preserve_boundaries is false.",
        category: "Mesh",
        params: &[
            p("body", "body", "Mesh body"),
            opt("smoothness", "number", "0 to 1 (default 0.5)"),
            opt(
                "preserve_sharp",
                "boolean",
                "Keep sharp edges (default true)",
            ),
            opt(
                "preserve_boundaries",
                "boolean",
                "Boundary vertices stay (default true)",
            ),
        ],
        contexts: &[Context::HasMeshBodies],
        ui_only: false,
        keywords: "smooth fair denoise noise scan mesh relax taubin",
    },
    CommandSpec {
        name: "mesh.info",
        title: "Mesh Info",
        description: "Triangle and vertex counts, area, volume, whether a mesh body is closed (boundary and non-manifold edges), how many pieces, the mean edge length and the face group count.",
        category: "Inspect",
        params: &[p("body", "body", "Mesh body")],
        contexts: &[Context::HasMeshBodies],
        ui_only: false,
        keywords: "mesh triangles watertight closed holes",
    },
    CommandSpec {
        name: "model.plane_offset",
        title: "Offset Plane",
        description: "Construction plane parallel to a plane or planar face (default: the selected face, else XY) at 'distance'; with 'to' (a point or vertex) it passes through that object and 'distance' moves it further.",
        category: "Construct",
        params: &[
            opt("distance", "expr", "Offset (default 0)"),
            opt("base", "plane", "Base plane"),
            opt("to", "geometry", "Object to pass through"),
        ],
        contexts: &[Context::Model, Context::FaceSelected],
        ui_only: false,
        keywords: "construction plane offset parallel",
    },
    CommandSpec {
        name: "model.plane_angled",
        title: "Plane at Angle",
        description: "Construction plane through a line (straight edge, sketch line or axis; default: the selected edge) turned by 'angle' degrees from the line's reference plane (an edge's planar face, a sketch line's sketch). The older form takes 'axis_origin'/'axis_dir' in a 'base' plane.",
        category: "Construct",
        params: &[
            opt("angle", "expr", "Angle in degrees (default 0)"),
            opt("line", "geometry", "Line to turn about"),
            opt(
                "axis_origin",
                "vec2",
                "Axis point in the base plane (older form)",
            ),
            opt("axis_dir", "vec2", "Axis direction (older form)"),
            opt("base", "plane", "Base plane (older form)"),
        ],
        contexts: &[Context::Model, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction plane angle rotate",
    },
    CommandSpec {
        name: "model.plane_tangent",
        title: "Tangent Plane",
        description: "Construction plane tangent to a cylinder, cone, sphere or torus face (default: the selected face), turned by 'angle' about its axis; 'reference' a point it touches through or a plane it is parallel to at 0°.",
        category: "Construct",
        params: &[
            opt("face", "geometry", "Curved face"),
            opt("angle", "expr", "Angle in degrees (default 0)"),
            opt("reference", "geometry", "Point or plane"),
        ],
        contexts: &[Context::Model, Context::FaceSelected],
        ui_only: false,
        keywords: "construction plane tangent cylinder sphere",
    },
    CommandSpec {
        name: "model.plane_midplane",
        title: "Midplane",
        description: "Construction plane halfway between two planes or planar faces ('a', 'b'; default: the two selected), or bisecting them where they meet.",
        category: "Construct",
        params: &[
            opt("a", "geometry", "First plane"),
            opt("b", "geometry", "Second plane"),
        ],
        contexts: &[Context::Model, Context::FaceSelected],
        ui_only: false,
        keywords: "construction plane midplane middle bisect symmetry",
    },
    CommandSpec {
        name: "model.plane_perpendicular",
        title: "Perpendicular Plane",
        description: "Construction plane square to a face or plane at a location 'at' (a point; default: the selected point, else the middle of the face), containing the face's U or V direction ('plane_direction' u | v), moved 'distance' along its normal.",
        category: "Construct",
        params: &[
            opt("face", "geometry", "Face or plane"),
            opt("at", "geometry", "Location"),
            opt("plane_direction", "string", "u | v"),
            opt("distance", "expr", "Distance (default 0)"),
        ],
        contexts: &[Context::Model, Context::FaceSelected],
        ui_only: false,
        keywords: "construction plane perpendicular normal square",
    },
    CommandSpec {
        name: "model.plane_two_edges",
        title: "Plane Through Two Edges",
        description: "Construction plane holding two coplanar straight edges, sketch lines or axes ('a', 'b'; default: the two selected edges).",
        category: "Construct",
        params: &[
            opt("a", "geometry", "First line"),
            opt("b", "geometry", "Second line"),
        ],
        contexts: &[Context::Model, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction plane two edges lines",
    },
    CommandSpec {
        name: "model.plane_three_points",
        title: "Plane Through Three Points",
        description: "Construction plane through three points or vertices ('points'); the first is its origin, the second sets its X.",
        category: "Construct",
        params: &[opt("points", "geometry3", "Three geometry references")],
        contexts: MODEL,
        ui_only: false,
        keywords: "construction plane three points vertices",
    },
    CommandSpec {
        name: "model.plane_along_path",
        title: "Plane Along Path",
        description: "Construction plane normal to a path (edge, sketch curve or axis; default: the selected edge) at 'distance' along it: a fraction 0..1 with 'type' proportional (default), a length with physical. Past either end it continues along the end tangent.",
        category: "Construct",
        params: &[
            opt("path", "geometry", "Path"),
            opt("distance", "expr", "Distance (default 0)"),
            opt("type", "string", "proportional | physical"),
        ],
        contexts: &[Context::Model, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction plane path sweep profile",
    },
    CommandSpec {
        name: "model.ucs",
        title: "User Coordinate System",
        description: "A UCS: a coordinate system at 'origin' (a point or vertex; default: the selected point, else the origin) whose Z follows 'z_axis' and X follows 'x_axis' (edges, axes, faces or planes; default: the world's), turned by 'angles' [x, y, z] degrees about its own axes and moved by 'offsets' [x, y, z]. Its XY plane works as a plane everywhere (sketches, offsets).",
        category: "Construct",
        params: &[
            opt("origin", "geometry", "Origin point"),
            opt("z_axis", "geometry", "Z alignment"),
            opt("x_axis", "geometry", "X alignment"),
            opt("angles", "vec3", "Angles about X, Y, Z in degrees"),
            opt("offsets", "vec3", "Offsets along X, Y, Z"),
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "ucs user coordinate system frame csys origin",
    },
    CommandSpec {
        name: "model.axis_cylinder",
        title: "Axis Through Cylinder/Cone/Torus",
        description: "Construction axis along the axis of a cylinder, cone, torus or sphere face, or of a circular edge (default: the selection).",
        category: "Construct",
        params: &[opt("face", "geometry", "Face or circular edge")],
        contexts: &[Context::Model, Context::FaceSelected, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction axis cylinder cone torus hole",
    },
    CommandSpec {
        name: "model.axis_perpendicular",
        title: "Axis Perpendicular To Face",
        description: "Construction axis normal to a face or plane through a location 'at' (projected onto it; default: the selected point, else the middle of the face).",
        category: "Construct",
        params: &[
            opt("face", "geometry", "Face or plane"),
            opt("at", "geometry", "Location"),
        ],
        contexts: &[Context::Model, Context::FaceSelected],
        ui_only: false,
        keywords: "construction axis normal perpendicular face point",
    },
    CommandSpec {
        name: "model.axis_two_planes",
        title: "Axis Through Two Planes",
        description: "Construction axis where two planes or planar faces meet ('a', 'b'; default: the two selected).",
        category: "Construct",
        params: &[
            opt("a", "geometry", "First plane"),
            opt("b", "geometry", "Second plane"),
        ],
        contexts: &[Context::Model, Context::FaceSelected],
        ui_only: false,
        keywords: "construction axis two planes intersection",
    },
    CommandSpec {
        name: "model.axis_two_points",
        title: "Axis Through Two Points",
        description: "Construction axis through two points or vertices ('a', 'b').",
        category: "Construct",
        params: &[
            opt("a", "geometry", "First point"),
            opt("b", "geometry", "Second point"),
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "construction axis two points",
    },
    CommandSpec {
        name: "model.axis_edge",
        title: "Axis Through Edge",
        description: "Construction axis along a straight edge, sketch line or axis (default: the selected edge).",
        category: "Construct",
        params: &[opt("edge", "geometry", "Edge")],
        contexts: &[Context::Model, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction axis edge line",
    },
    CommandSpec {
        name: "model.point_vertex",
        title: "Point at Vertex",
        description: "Construction point at a vertex, sketch point or location ('point').",
        category: "Construct",
        params: &[opt("point", "geometry", "Point")],
        contexts: MODEL,
        ui_only: false,
        keywords: "construction point vertex",
    },
    CommandSpec {
        name: "model.point_two_edges",
        title: "Point Through Two Edges",
        description: "Construction point where two straight edges, sketch lines or axes (extended) cross ('a', 'b'; default: the two selected edges).",
        category: "Construct",
        params: &[
            opt("a", "geometry", "First line"),
            opt("b", "geometry", "Second line"),
        ],
        contexts: &[Context::Model, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction point two edges intersection",
    },
    CommandSpec {
        name: "model.point_three_planes",
        title: "Point Through Three Planes",
        description: "Construction point where three planes or planar faces meet ('planes'; default: the three selected).",
        category: "Construct",
        params: &[opt("planes", "geometry3", "Three geometry references")],
        contexts: &[Context::Model, Context::FaceSelected],
        ui_only: false,
        keywords: "construction point three planes corner",
    },
    CommandSpec {
        name: "model.point_center",
        title: "Point at Center of Circle/Sphere/Torus",
        description: "Construction point at the centre of a circular edge or sketch circle or arc, or of a sphere or torus face ('entity'; default: the selection).",
        category: "Construct",
        params: &[opt("entity", "geometry", "Circle, sphere or torus")],
        contexts: &[Context::Model, Context::EdgeSelected, Context::FaceSelected],
        ui_only: false,
        keywords: "construction point center centre circle sphere torus",
    },
    CommandSpec {
        name: "model.point_edge_plane",
        title: "Point at Edge and Plane",
        description: "Construction point where a straight edge, sketch line or axis (extended) pierces a plane or planar face ('edge', 'plane'; default: the selection).",
        category: "Construct",
        params: &[
            opt("edge", "geometry", "Line"),
            opt("plane", "geometry", "Plane"),
        ],
        contexts: &[Context::Model, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction point edge plane intersection",
    },
    CommandSpec {
        name: "model.point_along_path",
        title: "Point Along Path",
        description: "Construction point 'distance' along a path (edge, sketch curve or axis): a fraction 0..1 with 'type' proportional (default), a length with physical.",
        category: "Construct",
        params: &[
            opt("path", "geometry", "Path"),
            opt("distance", "expr", "Distance (default 0)"),
            opt("type", "string", "proportional | physical"),
        ],
        contexts: &[Context::Model, Context::EdgeSelected],
        ui_only: false,
        keywords: "construction point path along",
    },
    CommandSpec {
        name: "model.box",
        title: "Box",
        description: "Creates a box primitive.",
        category: "Create",
        params: &[
            p("corner", "vec3", "Minimum corner"),
            p("size", "vec3", "Size (expressions allowed as strings)"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "cube block primitive",
    },
    CommandSpec {
        name: "model.cylinder",
        title: "Cylinder",
        description: "Creates a cylinder primitive.",
        category: "Create",
        params: &[
            p("base", "vec3", "Base centre"),
            p("radius", "expr", "Radius"),
            p("height", "expr", "Height"),
            opt("axis", "vec3", "Axis (default Z)"),
            BODY_NAME,
        ],
        contexts: MODEL,
        ui_only: false,
        keywords: "primitive rod",
    },
    CommandSpec {
        name: "model.scale",
        title: "Scale",
        description: "Scales bodies uniformly by 'factor' (a plain number or expression \
                      without units, > 0) about 'point' (default: the middle of the bodies), in \
                      place. A timeline feature.",
        category: "Modify",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected)"),
            p("factor", "expr", "Scale factor"),
            opt("point", "vec3", "Point that stays put"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "scale resize grow shrink",
    },
    CommandSpec {
        name: "model.split_body",
        title: "Split Body",
        description: "Splits a body with a plane (origin plane, construction plane or planar face; default: the selected face or plane), moved 'offset' along its normal; or through 'line' (an axis or straight edge) at 'angle' from the line's reference plane. The body keeps the part on the side the plane faces, the other part becomes a new body.",
        category: "Modify",
        params: &[
            opt("body", "body", "Body (default: selected)"),
            opt("plane", "plane", "Splitting plane"),
            opt(
                "line",
                "geometry",
                "Line the cut goes through (instead of a plane)",
            ),
            opt("offset", "expr", "Offset along the plane's normal"),
            opt("angle", "expr", "Angle about the line"),
            BODY_NAME,
            SPLIT_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "split cut divide halves",
    },
    CommandSpec {
        name: "model.move",
        title: "Move Bodies",
        description: "Move/Copy of bodies (a timeline feature): rotates them by \
                      'angle' about 'axis' through 'axis_origin' (default Z through the origin), \
                      then translates them by 'translation' (mm).",
        category: "Modify",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("translation", "vec3", "Translation"),
            opt("axis_origin", "vec3", "Rotation axis point"),
            opt("axis", "vec3", "Rotation axis"),
            opt("angle", "expr", "Rotation angle in degrees"),
            opt(
                "copy",
                "boolean",
                "Create Copy: keep the bodies, add moved copies",
            ),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "translate rotate transform",
    },
    CommandSpec {
        name: "model.mirror",
        title: "Mirror",
        description: "Mirrors bodies through 'plane' (default YZ): new mirrored bodies, or with \
                      'join' each body united with its image. A timeline feature.",
        category: "Create",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected)"),
            opt("plane", "plane", "Mirror plane (default YZ)"),
            opt("join", "boolean", "Join with the source"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "symmetry",
    },
    CommandSpec {
        name: "model.pattern_linear",
        title: "Rectangular Pattern",
        description: "Rectangular Pattern of bodies: 'count' instances (the original \
                      included) 'spacing' apart along 'direction'; new bodies, or with 'join' \
                      united with the source. A timeline feature.",
        category: "Create",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected)"),
            p("direction", "vec3", "Direction"),
            p("spacing", "expr", "Spacing"),
            p("count", "expr", "Instance count"),
            opt("join", "boolean", "Join instances with the source"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "array repeat linear",
    },
    CommandSpec {
        name: "model.pattern_circular",
        title: "Circular Pattern",
        description: "Circular Pattern of bodies: 'count' instances (the original \
                      included) spread over 'total_angle' about 'axis' through 'axis_origin' \
                      (default Z through the origin; a full turn spaces them evenly); new \
                      bodies, or with 'join' united with the source. A timeline feature.",
        category: "Create",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected)"),
            p("count", "expr", "Instance count"),
            opt("axis_origin", "vec3", "Axis point"),
            opt("axis", "vec3", "Axis (default Z)"),
            opt(
                "total_angle",
                "expr",
                "Total angle in degrees (default 360)",
            ),
            opt("join", "boolean", "Join instances"),
            BODY_NAME,
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "array repeat polar",
    },
    // ----- bodies ---------------------------------------------------
    CommandSpec {
        name: "body.list",
        title: "List Bodies",
        description: "Lists bodies with bounding boxes and volumes.",
        category: "Inspect",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "solids",
    },
    CommandSpec {
        name: "inspect.measure",
        title: "Measure",
        description: "Measures one selection (position, length, radius and diameter, centre, \
                      area, loop length, volume) or two (also the minimum distance with the \
                      closest points and their XYZ delta, the angle between lines and planes, \
                      and for two circular selections the centre distance and the minimum and \
                      maximum distances across them). A selection is {entity[, sketch]} for a \
                      sketch entity (the active sketch by default), {vertex|edge|face: \
                      'body/name'}, {body} or {point: [x, y, z]}; lengths in mm, angles in \
                      degrees.",
        category: "Inspect",
        params: &[
            p("a", "object", "First selection"),
            opt("b", "object", "Second selection"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "distance angle length radius area inspect",
    },
    CommandSpec {
        name: "inspect.zebra",
        title: "Zebra Analysis",
        description: "Adds a Zebra analysis to the Analysis folder: stripes reflected on the \
                      bodies to judge continuity (stripes that jump: G0; kink: G1; flow: G2). \
                      'direction' vertical (default) or horizontal, 'repeats' 1-100 (20), \
                      'opacity' 0-100 %, 'locked' keeps the stripes on the body. Bodies: \
                      'bodies', else the selected ones, else all.",
        category: "Inspect",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
            opt("direction", "string", "vertical | horizontal"),
            opt("repeats", "integer", "Stripes, 1-100 (default 20)"),
            opt("opacity", "number", "0-100 %"),
            opt("locked", "boolean", "Stripes fixed on the body"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis continuity reflection stripes inspect",
    },
    CommandSpec {
        name: "inspect.draft",
        title: "Draft Analysis",
        description: "Adds a Draft analysis: faces coloured by their draft to the pull \
                      'direction' (default +Z): green at or above 'high' (2°), blue at or below \
                      'low' (-2°), red between (too little draft). Returns the area of each.",
        category: "Inspect",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
            opt("direction", "vec3", "Pull direction (default [0, 0, 1])"),
            opt("low", "number", "Low draft angle, degrees (default -2)"),
            opt("high", "number", "High draft angle, degrees (default 2)"),
            opt("opacity", "number", "0-100 %"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis mould mold parting undercut inspect",
    },
    CommandSpec {
        name: "inspect.curvature_map",
        title: "Curvature Map Analysis",
        description: "Adds a Curvature Map analysis: 'mode' gaussian (default; red domes, blue \
                      saddles, green flat in a direction; 'scale' is the curvature at the ends \
                      of the colours, 1/mm²), principal_minimum or principal_maximum (green \
                      within the 'scale' limit in 1/mm, red beyond). Returns the curvature range.",
        category: "Inspect",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
            opt(
                "mode",
                "string",
                "gaussian | principal_minimum | principal_maximum",
            ),
            opt("scale", "number", "Colour scale / limit"),
            opt("opacity", "number", "0-100 %"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis gaussian principal curvature inspect",
    },
    CommandSpec {
        name: "inspect.isocurve",
        title: "Isocurve Analysis",
        description: "Adds an Isocurve analysis: the u and v parameter lines of the faces, \
                      'count' per direction (default 8), 'lines' both, u or v.",
        category: "Inspect",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
            opt("lines", "string", "both | u | v"),
            opt("count", "integer", "Lines per direction, 1-100"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis parameter lines uv inspect",
    },
    CommandSpec {
        name: "inspect.curvature_comb",
        title: "Curvature Comb Analysis",
        description: "Adds a Curvature Comb analysis on 'edges' ('body/name'; default the \
                      selected edges): teeth along the curvature, 'density' 2-100 per edge, \
                      'scale' the tooth length per unit curvature. Returns each edge's largest \
                      curvature.",
        category: "Inspect",
        params: &[
            opt(
                "edges",
                "strings",
                "Edges as 'body/name' (default: selected)",
            ),
            opt("density", "integer", "Teeth per edge, 2-100 (default 30)"),
            opt("scale", "number", "Tooth length per curvature (default 50)"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis comb edge curvature inspect",
    },
    CommandSpec {
        name: "inspect.accessibility",
        title: "Accessibility Analysis",
        description: "Adds an Accessibility analysis: green where a tool coming from \
                      'direction' (default +Z; 'both' adds the opposite one) reaches the faces, \
                      red where they face away or are hidden (undercuts). Returns the areas.",
        category: "Inspect",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
            opt("direction", "vec3", "Tool direction (default [0, 0, 1])"),
            opt("both", "boolean", "Both directions"),
            opt("opacity", "number", "0-100 %"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis machining undercut reach inspect",
    },
    CommandSpec {
        name: "inspect.minimum_radius",
        title: "Minimum Radius Analysis",
        description: "Adds a Minimum Radius analysis: concave places tighter than 'radius' \
                      (default 1 mm) in red. Returns the smallest concave radius and the area \
                      tighter than the radius.",
        category: "Inspect",
        params: &[
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
            opt("radius", "number", "Minimum radius, mm (default 1)"),
            opt("opacity", "number", "0-100 %"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis tool radius fillet concave inspect",
    },
    CommandSpec {
        name: "inspect.section",
        title: "Section Analysis",
        description: "Adds a Section analysis: the view is cut by a plane ('plane' XY, XZ or \
                      YZ, or 'origin' and 'normal'; 'offset' along the normal; 'flip'); the \
                      side the normal points to is hidden and the cut is filled and hatched. \
                      Returns the area of the cut.",
        category: "Inspect",
        params: &[
            opt("plane", "string", "XY | XZ | YZ (default XZ)"),
            opt("origin", "vec3", "A point on the plane"),
            opt("normal", "vec3", "Normal of the plane"),
            opt("offset", "number", "Distance along the normal, mm"),
            opt("flip", "boolean", "Show the other side"),
            opt("hatch", "boolean", "Hatch the cut (default true)"),
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis cut clip cross section inspect",
    },
    CommandSpec {
        name: "inspect.center_of_mass",
        title: "Center of Mass",
        description: "Adds a Center of Mass glyph for the bodies and returns the point and the \
                      volume (uniform density).",
        category: "Inspect",
        params: &[opt(
            "bodies",
            "bodies",
            "Bodies (default: selected, else all)",
        )],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis centroid balance inspect",
    },
    CommandSpec {
        name: "inspect.deviation",
        title: "Deviation Analysis",
        description: "Adds a Deviation analysis: the bodies are coloured by their distance from 'reference' (default: the first mesh body): green within 'tolerance', yellow to red outside the reference, cyan to blue inside, saturated at three tolerances (the reference itself is not coloured). Returns the deviation of the bodies from the reference and of the reference from the bodies (max, mean, RMS, share within the tolerance).",
        category: "Inspect",
        params: &[
            opt(
                "reference",
                "body",
                "Body to measure from (default: the first mesh body)",
            ),
            opt("bodies", "bodies", "Bodies (default: selected, else all)"),
            opt(
                "tolerance",
                "number",
                "Distance shown green, mm (default 0.1 % of the reference's size)",
            ),
            opt("opacity", "number", "0-100 %"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis deviation accuracy distance mesh compare scan fit inspect colour map",
    },
    CommandSpec {
        name: "inspect.environment_map",
        title: "Environment Map Analysis",
        description: "Adds an Environment Map analysis: the bodies get a chrome look \
                      reflecting a sky and a ground, to judge surface quality.",
        category: "Inspect",
        params: &[opt(
            "bodies",
            "bodies",
            "Bodies (default: selected, else all)",
        )],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "analysis chrome reflection inspect",
    },
    CommandSpec {
        name: "inspect.interference",
        title: "Interference",
        description: "Finds the pairs of bodies that overlap ('bodies', else the selected ones, \
                      else every visible body) and the volume each pair shares. Replies with \
                      'interferences' (bodies and volume), 'failed' (pairs the kernel could \
                      not intersect, with the reason, e.g. mesh bodies), 'pairs_checked' and \
                      a 'message'. 'coincident' also lists bodies that only touch (faces, \
                      edges or points in contact) as zero-volume groups.",
        category: "Inspect",
        params: &[
            opt(
                "bodies",
                "bodies",
                "Bodies (default: selected, else every visible body)",
            ),
            opt(
                "coincident",
                "boolean",
                "Also list touching bodies as zero-volume groups (default false)",
            ),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "overlap clash collision inspect",
    },
    CommandSpec {
        name: "inspect.analysis_list",
        title: "List Analyses",
        description: "The items of the Analysis folder with their settings.",
        category: "Inspect",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "analysis folder",
    },
    CommandSpec {
        name: "inspect.analysis_edit",
        title: "Edit Analysis",
        description: "Changes an analysis: the arguments of the command that made it, and \
                      'bodies'.",
        category: "Inspect",
        params: &[
            p("analysis", "integer", "Analysis id"),
            opt("bodies", "bodies", "Bodies"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "analysis settings",
    },
    CommandSpec {
        name: "inspect.analysis_delete",
        title: "Delete Analysis",
        description: "Deletes an analysis.",
        category: "Inspect",
        params: &[p("analysis", "integer", "Analysis id")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "analysis remove",
    },
    CommandSpec {
        name: "inspect.analysis_visibility",
        title: "Show/Hide Analysis",
        description: "Shows or hides an analysis (its light bulb).",
        category: "Inspect",
        params: &[
            p("analysis", "integer", "Analysis id"),
            opt("visible", "boolean", "Shown (default true)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "analysis hide show",
    },
    CommandSpec {
        name: "body.info",
        title: "Body Info",
        description: "Mass properties, topology counts and validation of a body.",
        category: "Inspect",
        params: &[p("body", "body", "Body id")],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "volume mass area properties measure",
    },
    CommandSpec {
        name: "body.faces",
        title: "List Faces",
        description: "Lists the faces of a body with surface type, a point on the face and its normal (use the names for sketch planes).",
        category: "Inspect",
        params: &[p("body", "body", "Body id")],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "surfaces",
    },
    CommandSpec {
        name: "body.rename",
        title: "Rename Body",
        description: "Renames a body.",
        category: "Modify",
        params: &[
            p("body", "body", "Body id"),
            p("name", "string", "New name"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "",
    },
    CommandSpec {
        name: "body.visibility",
        title: "Show / Hide Body",
        description: "Shows or hides a body.",
        category: "View",
        params: &[
            p("body", "body", "Body id"),
            p("visible", "boolean", "Visible"),
        ],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "hide show",
    },
    CommandSpec {
        name: "body.delete",
        title: "Remove Body",
        description: "Remove: takes a body out of the design with a Remove feature in \
                      the timeline (undo, roll back or delete the feature to bring it back). \
                      Delete in the application does the same for the selected bodies.",
        category: "Modify",
        params: &[p("body", "body", "Body id")],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "remove",
    },
    // ----- io -------------------------------------------------------
    CommandSpec {
        name: "io.import",
        title: "Import",
        description: "Imports a STEP (.step/.stp) file as B-rep bodies or a mesh file (.stl, .obj, .3mf) as mesh bodies, in an Import feature.",
        category: "File",
        params: &[
            p("path", "string", "File path"),
            opt(
                "as_solid",
                "boolean",
                "Convert meshes to polyhedral solids instead of keeping mesh bodies (default false; mesh.convert does it later)",
            ),
            BODY_NAME,
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "step stl load",
    },
    CommandSpec {
        name: "io.export",
        title: "Export",
        description: "Exports bodies to STEP or to a mesh file for a slicer or other software. \
                      The format comes from the path's extension (.step/.stp, .stl, .obj, .3mf) \
                      or from 'format' (step, stl = binary, stl_ascii, obj, 3mf; 'ascii' makes \
                      an STL ASCII). 'units' (mm, cm, m, in; default mm) scale the mesh \
                      formats (3MF also names its unit; a STEP file is always mm). A mesh is \
                      cut at a 'refinement' preset (low, medium, high: chord deviation 0.1, \
                      0.02, 0.005 mm with normal angle 25, 15, 8 degrees) or at the 'chord' \
                      deviation (mm) and normal 'angle' (degrees) given, which refine \
                      'custom'; without any it uses the session's display tolerance. \
                      'dry_run' counts the triangles without writing a file (no 'path' \
                      needed). Answers with the path, bodies, format, units, triangles and \
                      file size.",
        category: "File",
        params: &[
            opt("path", "string", "File path (not needed with dry_run)"),
            opt("bodies", "bodies", "Bodies (default all visible)"),
            opt(
                "format",
                "string",
                "step | stl | stl_ascii | obj | 3mf (default: by extension)",
            ),
            opt(
                "ascii",
                "boolean",
                "Write an STL as ASCII text instead of binary",
            ),
            opt(
                "units",
                "string",
                "mm (default) | cm | m | in, for STL, OBJ and 3MF",
            ),
            opt("refinement", "string", "low | medium | high | custom"),
            opt(
                "chord",
                "number",
                "Mesh chord deviation, mm (refines custom)",
            ),
            opt(
                "angle",
                "number",
                "Mesh normal angle, degrees (refines custom)",
            ),
            opt("dry_run", "boolean", "Only count the triangles"),
        ],
        contexts: &[Context::HasBodies],
        ui_only: false,
        keywords: "step stl obj 3mf save mesh slicer print units refinement triangles",
    },
    // ----- selection ------------------------------------------------
    CommandSpec {
        name: "select.set",
        title: "Select",
        description: "Replaces the selection with the bodies, features, faces, edges and sketch entities named (mode add, remove or toggle changes it instead, as Shift+click and Ctrl+click do). Everything named must exist: a body, feature, face, edge or entity that is not in the design is refused and the selection stays as it was. Returns the selection.",
        category: "Edit",
        params: &[
            opt("bodies", "bodies", "Bodies"),
            opt("features", "ids", "Features"),
            opt("faces", "strings", "Faces as 'body/face' names"),
            opt("edges", "strings", "Edges as 'body/edge' names"),
            opt("entities", "ids", "Sketch entities"),
            opt(
                "texts",
                "ids",
                "Sketch texts, selected as a unit (their frame lines or path are selected too)",
            ),
            opt(
                "mode",
                "string",
                "replace (default) | add | remove | toggle: what happens to the selection",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "pick choose",
    },
    CommandSpec {
        name: "select.all",
        title: "Select All",
        description: "Selects every visible body (Ctrl+A); with 'kind' faces or edges, every face or edge of the visible B-rep bodies. In an active sketch it selects every sketch entity. Replaces the selection.",
        category: "Edit",
        params: &[opt(
            "kind",
            "string",
            "bodies (default) | faces | edges (model mode); entities (sketch)",
        )],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "everything ctrl a",
    },
    CommandSpec {
        name: "select.invert",
        title: "Invert Selection",
        description: "Selects the visible bodies that are not selected, and only those (the sketch entities that are not selected, in an active sketch).",
        category: "Edit",
        params: &[],
        contexts: &[Context::HasBodies, Context::Sketch],
        ui_only: false,
        keywords: "inverse opposite not selected",
    },
    CommandSpec {
        name: "select.clear",
        title: "Clear Selection",
        description: "Deselects everything.",
        category: "Edit",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "deselect",
    },
    CommandSpec {
        name: "select.get",
        title: "Get Selection",
        description: "Returns the current selection: bodies, features, faces, edges, sketch entities and texts, the active sketch, and a summary for the status bar (\"1 face, 2 edges\").",
        category: "Edit",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "",
    },
    CommandSpec {
        name: "select.chain",
        title: "Select Tangent Chain",
        description: "Selects the tangent chain of edges: the edges given, or the selected edges, and every edge that continues one of them smoothly through a vertex (a line, the arc of a round, the line after it).",
        category: "Edit",
        params: &[
            opt(
                "edges",
                "strings",
                "Edges as 'body/edge' names (default: the selected edges)",
            ),
            opt("mode", "string", "replace (default) | add | remove"),
        ],
        contexts: &[Context::EdgeSelected, Context::HasBodies],
        ui_only: false,
        keywords: "tangent chain edges connected smooth",
    },
    CommandSpec {
        name: "select.loop",
        title: "Select Loop",
        description: "Selects the loop an edge belongs to: the closed ring of edges around a face (the face given, else the first selected face the edge bounds, else the first face it bounds). Double-clicking an edge in the desktop runs it.",
        category: "Edit",
        params: &[
            opt(
                "edge",
                "string",
                "The edge as 'body/edge' (default: the first selected edge)",
            ),
            opt(
                "face",
                "string",
                "The face whose loop to take, as 'body/face'",
            ),
            opt("mode", "string", "replace (default) | add | remove"),
        ],
        contexts: &[Context::EdgeSelected, Context::HasBodies],
        ui_only: false,
        keywords: "loop ring boundary edges",
    },
    CommandSpec {
        name: "select.tangent_faces",
        title: "Select Tangent Faces",
        description: "Selects the faces given (or selected) and every face reached from them across smooth edges, where the faces on both sides have the same normal (a round and the faces it blends into).",
        category: "Edit",
        params: &[
            opt(
                "faces",
                "strings",
                "Faces as 'body/face' names (default: the selected faces)",
            ),
            opt("mode", "string", "replace (default) | add | remove"),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "tangent faces smooth connected",
    },
    CommandSpec {
        name: "select.feature_faces",
        title: "Select Feature Faces",
        description: "Selects every face that the feature which made a face made (on the same body): of the faces given or selected, or of the feature 'feature' on 'body'.",
        category: "Edit",
        params: &[
            opt(
                "faces",
                "strings",
                "Faces as 'body/face' names (default: the selected faces)",
            ),
            opt(
                "feature",
                "id",
                "A feature: its faces on 'body' (or on every body)",
            ),
            opt("body", "body", "The body for 'feature'"),
            opt("mode", "string", "replace (default) | add | remove"),
        ],
        contexts: &[Context::FaceSelected, Context::HasBodies],
        ui_only: false,
        keywords: "feature faces made by",
    },
    CommandSpec {
        name: "select.body_faces",
        title: "Select Body Faces",
        description: "Selects every face of the bodies given, or of the bodies the selected faces, edges and bodies belong to.",
        category: "Edit",
        params: &[
            opt(
                "bodies",
                "bodies",
                "Bodies (default: those of the selection)",
            ),
            opt("mode", "string", "replace (default) | add | remove"),
        ],
        contexts: &[
            Context::FaceSelected,
            Context::BodySelected,
            Context::HasBodies,
        ],
        ui_only: false,
        keywords: "all faces body",
    },
    CommandSpec {
        name: "edit.delete",
        title: "Delete",
        description: "The Delete key, by what is selected: in a sketch the selected sketch geometry (sketch.delete); timeline features with what depends on them (refused naming the dependents unless 'dependents' is true); bodies get Remove features (body.delete); faces of a surface body, or any face with 'surface' (the SURFACE tab), are deleted without healing (a Delete Face feature per body; a solid becomes a surface body); faces of a solid on the SOLID tab are refused (no healing Delete Face yet) with the alternatives; edges cannot be deleted. One undo step.",
        category: "Edit",
        params: &[
            opt(
                "surface",
                "boolean",
                "The SURFACE tab's Delete: faces of solids are deleted without healing too (default false)",
            ),
            opt(
                "dependents",
                "boolean",
                "Delete the features that depend on the selected ones as well (default false: refused when there are some)",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "remove erase del backspace",
    },
    // ----- view (desktop only) --------------------------------------
    CommandSpec {
        name: "view.fit",
        title: "Fit View",
        description: "Zooms to fit the model.",
        category: "View",
        params: &[],
        contexts: ALWAYS,
        ui_only: true,
        keywords: "zoom extents",
    },
    CommandSpec {
        name: "view.orient",
        title: "Orient View",
        description: "Standard view: iso, top, bottom, front, back, left, right, or sketch.",
        category: "View",
        params: &[p("view", "string", "View name")],
        contexts: ALWAYS,
        ui_only: true,
        keywords: "camera iso top front right home",
    },
    CommandSpec {
        name: "view.display",
        title: "Display Mode",
        description: "Shaded, shaded with edges, or wireframe.",
        category: "View",
        params: &[p("mode", "string", "shaded | edges | wireframe")],
        contexts: ALWAYS,
        ui_only: true,
        keywords: "render style",
    },
    CommandSpec {
        name: "view.screenshot",
        title: "Screenshot",
        description: "Saves the viewport to a PNG file.",
        category: "View",
        params: &[p("path", "string", "File path")],
        contexts: ALWAYS,
        ui_only: true,
        keywords: "capture image",
    },
    CommandSpec {
        name: "app.parameters",
        title: "Change Parameters",
        description: "Opens the parameters table.",
        category: "Parameters",
        params: &[],
        contexts: ALWAYS,
        ui_only: true,
        keywords: "variables dialog",
    },
    CommandSpec {
        name: "app.quit",
        title: "Quit",
        description: "Closes the application.",
        category: "File",
        params: &[],
        contexts: ALWAYS,
        ui_only: true,
        keywords: "exit close",
    },
    // ----- sketch modify tools (implemented in commands/sketch_modify.rs) -----
    CommandSpec {
        name: "sketch.fillet",
        title: "Fillet",
        description: "Rounds a sketch corner: inserts a tangent arc of the given radius between two lines/arcs and trims (or extends) both to the tangent points. Adds coincident, tangent and radius constraints. Pass the two curves, or the point entity where exactly two curves meet.",
        category: "Sketch",
        params: &[
            p("radius", "expr", "Fillet radius"),
            opt(
                "entities",
                "ids",
                "Two line/arc ids, or one point id where exactly two lines/arcs end (default: the selection)",
            ),
            opt(
                "picks",
                "points",
                "Where each curve was picked: one point per curve (the parts under them are kept) or one point near the wanted corner; only needed where curves cross",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "round corner radius blend tangent arc",
    },
    CommandSpec {
        name: "sketch.trim",
        title: "Trim",
        description: "Removes the part of a line, arc, circle, spline or conic between the nearest intersections with other curves on either side of a point. A curve nothing crosses is deleted; a circle or closed spline cut twice becomes an arc or open spline; a cut in the middle splits the curve in two. Control point splines and conics are cut exactly (a conic piece is a conic); a fit point spline keeps its fit points and gains one at each cut.",
        category: "Sketch",
        params: &[
            p("at", "vec2", "A point on (or near) the portion to remove"),
            opt(
                "entity",
                "integer",
                "Curve id (default: the curve nearest to 'at')",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "cut remove delete segment clip",
    },
    CommandSpec {
        name: "sketch.extend",
        title: "Extend",
        description: "Extends the end of a line, arc, spline or conic nearest to a point up to the first curve it would meet, and ties the new end to that curve. A spline runs on along the polynomial of its end span (no jump in curvature), a conic along the same conic.",
        category: "Sketch",
        params: &[
            p("at", "vec2", "A point near the end to extend"),
            opt(
                "entity",
                "integer",
                "Curve id (default: the curve nearest to 'at')",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "lengthen stretch grow boundary",
    },
    CommandSpec {
        name: "sketch.spline_close",
        title: "Open/Close Spline Curve",
        description: "Opens a closed spline or closes an open one. A closed fit point spline runs \
                      smoothly through its first point; a closed control point spline returns \
                      to it. Without 'closed' the spline toggles.",
        category: "Sketch",
        params: &[
            opt(
                "entity",
                "integer",
                "Spline id (default: the spline nearest to 'at')",
            ),
            opt("at", "vec2", "A point near the spline"),
            opt("closed", "boolean", "Closed (default: toggle)"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "spline periodic open close loop",
    },
    CommandSpec {
        name: "sketch.spline_insert_point",
        title: "Insert Spline Point",
        description: "Inserts a point into a spline where the curve passes nearest to 'at'. A fit \
                      point spline gains a fit point there (the curve re-fits through it); a \
                      control point spline gains a control point by knot insertion, keeping \
                      its shape exactly. Returns the new point.",
        category: "Sketch",
        params: &[
            p("at", "vec2", "Where on the spline"),
            opt(
                "entity",
                "integer",
                "Spline id (default: the spline nearest to 'at')",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "spline fit control point knot add",
    },
    CommandSpec {
        name: "sketch.spline_handle",
        title: "Activate/Deactivate Tangent Handle",
        description: "Turns the tangent handle of a fit point on or off. The handle is a \
                      construction line centred on the fit point; the spline's tangent there \
                      follows it, so constraining or dragging the line steers the curve, and \
                      its length weights the tangent (the default, a fifth of the chord \
                      length, is the natural weight; a longer handle keeps the curve along \
                      the tangent for longer). Without 'active' the handle toggles. Returns \
                      the handle line.",
        category: "Sketch",
        params: &[
            p("point", "integer", "Fit point id"),
            opt(
                "entity",
                "integer",
                "Spline id (default: the spline of the point)",
            ),
            opt("active", "boolean", "Handle on (default: toggle)"),
            opt(
                "length",
                "length",
                "Handle length (default: a fifth of the chord length)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "spline tangent handle direction",
    },
    CommandSpec {
        name: "sketch.spline_curvature_handle",
        title: "Activate/Deactivate Curvature Handle",
        description: "Turns the curvature handle of a fit point on or off. The handle is a \
                      construction arc ending on the fit point and held tangent to the \
                      point's tangent handle (activated with it); the spline's curvature \
                      there is the arc's, so dragging the arc or dimensioning its radius \
                      bends the curve. Without 'active' the handle toggles. Returns the arc.",
        category: "Sketch",
        params: &[
            p("point", "integer", "Fit point id"),
            opt(
                "entity",
                "integer",
                "Spline id (default: the spline of the point)",
            ),
            opt("active", "boolean", "Handle on (default: toggle)"),
            opt(
                "radius",
                "length",
                "Arc radius (default: the curve's radius of curvature there)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "spline curvature handle g2 bend",
    },
    CommandSpec {
        name: "sketch.spline_degree",
        title: "Change Spline Degree",
        description: "Changes the degree of a control point spline (the desktop application offers 3 and 5). \
                      Raising it is exact: the shape stays and control points are added. \
                      Lowering it removes control points and approximates the curve (least \
                      squares, the end points kept), so the shape can change. Returns the \
                      degree and the number of control points.",
        category: "Sketch",
        params: &[
            p("degree", "integer", "New degree, 1 to 5"),
            opt(
                "entity",
                "integer",
                "Spline id (default: the spline nearest to 'at')",
            ),
            opt("at", "vec2", "A point near the spline"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "spline degree order elevate reduce control point cv",
    },
    CommandSpec {
        name: "sketch.spline_convert",
        title: "Convert Spline",
        description: "Converts a fit point spline into a control point spline or back. Fit \
                      to control is exact (the control points of the interpolating curve; \
                      tangent handles go). Control to fit puts fit points on the curve, one \
                      per control point and more where needed to follow it within a \
                      ten-thousandth of its size. Without 'to' the type toggles.",
        category: "Sketch",
        params: &[
            opt(
                "to",
                "string",
                "'fit' or 'control' (default: the other type)",
            ),
            opt(
                "entity",
                "integer",
                "Spline id (default: the spline nearest to 'at')",
            ),
            opt("at", "vec2", "A point near the spline"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected, Context::Sketch],
        ui_only: false,
        keywords: "spline convert fit control point cv type",
    },
    CommandSpec {
        name: "sketch.break",
        title: "Break",
        description: "Splits a line, arc, circle, spline or conic at a point into two entities joined by a coincident constraint. A circle becomes two arcs and a closed spline two open splines, split at 'at' and 'at2' (default: the opposite point, halfway round a spline). Spline and conic pieces reproduce the original curve.",
        category: "Sketch",
        params: &[
            p("at", "vec2", "Break point (snapped to the curve)"),
            opt(
                "entity",
                "integer",
                "Curve id (default: the curve nearest to 'at')",
            ),
            opt(
                "at2",
                "vec2",
                "Second break point, for circles and closed splines",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "split divide cut point",
    },
    CommandSpec {
        name: "sketch.offset",
        title: "Offset",
        description: "Offsets a chain of connected lines/arcs, a closed loop or a circle by a distance. Convex corners get rounded arcs, concave corners are trimmed. Positive distances go outwards for loops and circles and to the left of the first curve for open chains; 'toward' picks the side explicitly. The offset is associative: one Offset dimension (returned in distance_constraints) holds every offset curve at the distance from its original, so editing it, or the originals, moves the whole offset.",
        category: "Sketch",
        params: &[
            p(
                "distance",
                "expr",
                "Offset distance (a parameter name or expression makes it editable)",
            ),
            opt(
                "entities",
                "ids",
                "Curves to offset (default: the selection)",
            ),
            opt(
                "toward",
                "vec2",
                "Offset towards the side of this point instead of using the sign of 'distance'",
            ),
            opt(
                "chain",
                "boolean",
                "Also offset the curves connected to the selection (default true)",
            ),
            opt(
                "construction",
                "boolean",
                "Make the new curves construction geometry (default: same as the originals)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "parallel copy inset outset",
    },
    CommandSpec {
        name: "sketch.mirror",
        title: "Sketch Mirror",
        description: "Mirrors sketch entities about a line (construction or not). Copies are tied to the originals with symmetric constraints (and equal radius for circles).",
        category: "Sketch",
        params: &[
            p("axis", "integer", "Id of the mirror line"),
            opt(
                "entities",
                "ids",
                "Entities to mirror (default: the selection)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "symmetry reflect flip",
    },
    CommandSpec {
        name: "sketch.pattern_rectangular",
        title: "Sketch Rectangular Pattern",
        description: "Copies sketch entities along one or two directions as an associative pattern: the copies follow the originals and the pattern's quantities and distances, which sketch.pattern_edit changes later (the instances are regenerated). Give the instance count and either the spacing between instances or the total distance from first to last (an extent, kept when the quantity changes); counts and distances may be expressions. A direction may follow a sketch line (direction_line): the pattern turns with it, and without direction2_line the second direction is perpendicular to it. Returns the pattern id.",
        category: "Sketch",
        params: &[
            opt(
                "entities",
                "ids",
                "Entities to copy (default: the selection)",
            ),
            opt("direction", "vec2", "First direction (default [1, 0])"),
            opt(
                "direction_line",
                "id",
                "A sketch line the first direction follows ('direction' then only picks the sense)",
            ),
            opt(
                "count",
                "expr",
                "Instances along the first direction, original included (default 2)",
            ),
            opt(
                "spacing",
                "expr",
                "Distance between instances (negative reverses)",
            ),
            opt(
                "distance",
                "expr",
                "Total distance from the first to the last instance",
            ),
            opt(
                "symmetric",
                "boolean",
                "Spread the first direction's instances on both sides of the original",
            ),
            opt(
                "direction2",
                "vec2",
                "Second direction (default: perpendicular to the first)",
            ),
            opt(
                "direction2_line",
                "id",
                "A sketch line the second direction follows",
            ),
            opt(
                "count2",
                "expr",
                "Instances along the second direction (default 1)",
            ),
            opt(
                "spacing2",
                "expr",
                "Distance between instances along the second direction",
            ),
            opt(
                "distance2",
                "expr",
                "Total distance along the second direction",
            ),
            opt(
                "symmetric2",
                "boolean",
                "Spread the second direction's instances on both sides of the original",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "array repeat grid linear copies",
    },
    CommandSpec {
        name: "sketch.pattern_circular",
        title: "Sketch Circular Pattern",
        description: "Copies sketch entities around a centre as an associative pattern: 'count' instances (original included) spread evenly over 'angle' (a full 360 spreads them round the circle, otherwise the angle runs from the first to the last instance; symmetric spreads them on both sides of the original). The copies follow the originals and the pattern, which sketch.pattern_edit changes later; with center_point the pattern turns about that point of the sketch. Returns the pattern id.",
        category: "Sketch",
        params: &[
            opt("center", "vec2", "Centre of rotation (or center_point)"),
            opt("center_point", "id", "A point of the sketch to turn about"),
            p("count", "expr", "Instances, original included"),
            opt(
                "angle",
                "expr",
                "Angle in degrees (default 360; negative turns clockwise)",
            ),
            opt(
                "symmetric",
                "boolean",
                "Spread the instances over the angle on both sides of the original",
            ),
            opt(
                "entities",
                "ids",
                "Entities to copy (default: the selection)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "array repeat polar rotate copies",
    },
    CommandSpec {
        name: "sketch.pattern_edit",
        title: "Edit Sketch Pattern",
        description: "Changes a sketch pattern (double-click its glyph): quantities, distances (spacing or extent), symmetric directions, the angle and spacing of a circular pattern, and suppressed instances. The instances are regenerated: new ones are copied from the originals, surplus and suppressed ones are deleted. Values may be expressions; a plain number drops a value's expression.",
        category: "Sketch",
        params: &[
            opt("pattern", "integer", "Pattern id (or 'entity')"),
            opt("entity", "id", "An original or a copy of the pattern"),
            opt("count", "expr", "Quantity (first direction)"),
            opt("spacing", "expr", "Spacing of the first direction"),
            opt("distance", "expr", "Extent of the first direction"),
            opt(
                "extent",
                "boolean",
                "Switch the first direction between spacing and extent, keeping the instances where they are",
            ),
            opt(
                "symmetric",
                "boolean",
                "Symmetric first direction, or a symmetric circular pattern",
            ),
            opt("count2", "expr", "Quantity of the second direction"),
            opt("spacing2", "expr", "Spacing of the second direction"),
            opt("distance2", "expr", "Extent of the second direction"),
            opt(
                "extent2",
                "boolean",
                "Switch the second direction between spacing and extent",
            ),
            opt("symmetric2", "boolean", "Symmetric second direction"),
            opt(
                "angle",
                "expr",
                "Total angle of a circular pattern (degrees)",
            ),
            opt(
                "suppress",
                "json",
                "Instances to suppress: [i, j] pairs, or k for a circular pattern",
            ),
            opt("unsuppress", "json", "Instances to bring back"),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "pattern quantity spacing suppress instance array",
    },
    CommandSpec {
        name: "sketch.inspect_drawing",
        title: "Inspect SVG / DXF",
        description: "Reads an SVG or DXF file and reports what inserting it would give, without changing anything: units (declared or assumed), placed size, layers, segment and curve counts, what healing joins and removes, and the problems with their places (open ends, gaps with their size, branch points, crossings), plus what the reader skipped. Takes the same placement and healing options as sketch.import_drawing.",
        category: "Sketch",
        params: &[
            opt("path", "string", "The .svg / .svgz / .dxf file (or 'data')"),
            opt("data", "string", "The file's text instead of a path"),
            opt(
                "format",
                "string",
                "svg or dxf (default: by extension or content)",
            ),
            opt(
                "units",
                "string",
                "Units of a file that declares none (mm, cm, m, in, ft, pt, pc, um, mil); overrides the file's",
            ),
            opt(
                "mm_per_unit",
                "number",
                "Millimetres per drawing unit (instead of 'units')",
            ),
            opt(
                "dpi",
                "number",
                "SVG pixels per inch (default 96; Illustrator files often need 72)",
            ),
            opt("scale", "number", "Uniform scale (default 1)"),
            opt(
                "fit_width",
                "number",
                "Scale so the placed drawing is this wide (mm)",
            ),
            opt(
                "fit_height",
                "number",
                "Scale so it is this high (mm); with fit_width: fit inside both",
            ),
            opt(
                "stretch_x",
                "number",
                "Stretch along x (non-uniform scale, default 1)",
            ),
            opt("stretch_y", "number", "Stretch along y (default 1)"),
            opt(
                "skew_x",
                "number",
                "Skew angle in degrees: x moves by tan(angle)·y",
            ),
            opt(
                "skew_y",
                "number",
                "Skew angle in degrees: y moves by tan(angle)·x",
            ),
            opt(
                "rotate",
                "number",
                "Rotation in degrees (counter-clockwise)",
            ),
            opt("mirror_x", "boolean", "Mirror left-right"),
            opt("mirror_y", "boolean", "Mirror top-bottom"),
            opt(
                "anchor",
                "string",
                "Point of the drawing's box placed at 'at': center (default), origin, bottom_left, bottom_right, top_left, top_right",
            ),
            opt(
                "at",
                "vec2",
                "Where the anchor goes in the sketch (default [0, 0])",
            ),
            opt(
                "join_tolerance",
                "number",
                "Ends closer than this join into one point (mm, default 0.01)",
            ),
            opt(
                "layers",
                "strings",
                "Only these layers (default: the visible ones)",
            ),
            opt("include_hidden", "boolean", "SVG: also hidden elements"),
            opt(
                "remove_duplicates",
                "boolean",
                "Keep a curve drawn twice once (default true)",
            ),
            opt(
                "find_crossings",
                "boolean",
                "Report crossing curves (default true)",
            ),
            opt(
                "max_issues",
                "integer",
                "How many issues to list (default 100)",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "svg dxf insert import preview check gaps",
    },
    CommandSpec {
        name: "sketch.import_drawing",
        title: "Insert SVG / DXF",
        description: "Inserts an SVG or DXF file into the sketch, exactly: lines, arcs and circles, ellipses, exact conics for elliptical arcs, Bezier and NURBS splines. Ends closer than the join tolerance share one point, so outlines are connected without constraints and the solver stays fast on thousands of curves. Placement: units or DPI for files without units, a uniform scale or a fit to a width/height, stretch, skew, rotation, mirroring and an anchor placed at a point. Duplicates (a fill and its outline) are kept once. Returns what was made, the profiles, and every problem with its place (open ends, gaps with their size, crossings) so the drawing can be fixed. One undo step; the new curves become the selection.",
        category: "Sketch",
        params: &[
            opt("path", "string", "The .svg / .svgz / .dxf file (or 'data')"),
            opt("data", "string", "The file's text instead of a path"),
            opt(
                "format",
                "string",
                "svg or dxf (default: by extension or content)",
            ),
            opt(
                "units",
                "string",
                "Units of a file that declares none (mm, cm, m, in, ft, pt, pc, um, mil); overrides the file's",
            ),
            opt(
                "mm_per_unit",
                "number",
                "Millimetres per drawing unit (instead of 'units')",
            ),
            opt(
                "dpi",
                "number",
                "SVG pixels per inch (default 96; Illustrator files often need 72)",
            ),
            opt("scale", "number", "Uniform scale (default 1)"),
            opt(
                "fit_width",
                "number",
                "Scale so the placed drawing is this wide (mm)",
            ),
            opt(
                "fit_height",
                "number",
                "Scale so it is this high (mm); with fit_width: fit inside both",
            ),
            opt(
                "stretch_x",
                "number",
                "Stretch along x (non-uniform scale, default 1)",
            ),
            opt("stretch_y", "number", "Stretch along y (default 1)"),
            opt(
                "skew_x",
                "number",
                "Skew angle in degrees: x moves by tan(angle)·y",
            ),
            opt(
                "skew_y",
                "number",
                "Skew angle in degrees: y moves by tan(angle)·x",
            ),
            opt(
                "rotate",
                "number",
                "Rotation in degrees (counter-clockwise)",
            ),
            opt("mirror_x", "boolean", "Mirror left-right"),
            opt("mirror_y", "boolean", "Mirror top-bottom"),
            opt(
                "anchor",
                "string",
                "Point of the drawing's box placed at 'at': center (default), origin, bottom_left, bottom_right, top_left, top_right",
            ),
            opt(
                "at",
                "vec2",
                "Where the anchor goes in the sketch (default [0, 0])",
            ),
            opt(
                "join_tolerance",
                "number",
                "Ends closer than this join into one point (mm, default 0.01)",
            ),
            opt(
                "layers",
                "strings",
                "Only these layers (default: the visible ones)",
            ),
            opt("include_hidden", "boolean", "SVG: also hidden elements"),
            opt(
                "remove_duplicates",
                "boolean",
                "Keep a curve drawn twice once (default true)",
            ),
            opt(
                "find_crossings",
                "boolean",
                "Report crossing curves (default true)",
            ),
            opt(
                "max_issues",
                "integer",
                "How many issues to list (default 100)",
            ),
            opt("construction", "boolean", "Insert as construction geometry"),
            opt("sketch", "id", "Sketch id (default: the active sketch)"),
            opt(
                "plane",
                "plane",
                "Make a new sketch on this plane or planar face (XY, YZ, ZX, a plane id or body/face) and insert into it, in the same undo step; the new sketch becomes active",
            ),
        ],
        contexts: MODEL_AND_SKETCH,
        ui_only: false,
        keywords: "svg dxf insert import vector drawing laser outline",
    },
    // ----- project / include (implemented in commands/sketch_project.rs) -----
    CommandSpec {
        name: "sketch.project",
        title: "Project / Include",
        description: "Projects model edges, vertices, faces (the edges around them), bodies (their outline seen along the sketch normal: the edges between faces turned towards the sketch and faces turned away or seen edge-on) or entities of other sketches into the active sketch along its normal as linked reference geometry (pinned by the solver and refreshed whenever the model changes). Lines stay lines, circles parallel to the plane stay circles or arcs, tilted circles become ellipses, other curves become splines. For faces and bodies, edges seen end-on and edges whose projection lies on top of another one are left out. Edge, vertex and face references are 'feature:index/feature:tag' strings as listed by body.edges, body.faces and select.get; bodies are 'feature:index'.",
        category: "Sketch",
        params: &[
            opt("edges", "strings", "Edges to project ('body/name')"),
            opt("vertices", "strings", "Vertices to project ('body/name')"),
            opt(
                "faces",
                "strings",
                "Faces whose edges are projected ('body/name')",
            ),
            opt(
                "bodies",
                "bodies",
                "Bodies whose outline (silhouette) is projected",
            ),
            opt(
                "sketch_entities",
                "objects",
                "Entities of other sketches: [{\"sketch\": id, \"entity\": id}, ...]",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "project include reference edge vertex face body silhouette outline link geometry",
    },
    CommandSpec {
        name: "sketch.intersect",
        title: "Intersect",
        description: "Creates linked reference curves where the sketch plane cuts bodies or faces (Project / Include > Intersect). Planar faces give lines; cylinders give circles, ellipses or lines; spheres, and cones and tori cut across their axis, give circles; other surfaces give fitted curves. Open elliptical arcs and fitted curves become fit-point splines. The curves follow the model on every regeneration, found again by the face they lie on; a curve that disappears is reported as a lost projection. Bodies are 'feature:index'; faces are 'feature:index/feature:tag' as listed by body.faces. Without 'bodies' or 'faces' the selected bodies and faces are used.",
        category: "Sketch",
        params: &[
            opt("bodies", "bodies", "Bodies to section"),
            opt(
                "faces",
                "strings",
                "Faces to intersect ('body/name'); only curves on them are created",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "intersect section cut slice plane body faces project include cut edges",
    },
    CommandSpec {
        name: "sketch.include",
        title: "Include 3D Geometry",
        description: "Brings model edges, vertices and faces (the edges around them) into the sketch at their true position as linked reference geometry. 3D sketches are not supported yet, so the geometry must lie in the sketch plane: out-of-plane geometry is refused (sketch.project flattens it onto the plane instead). Included geometry then behaves like projected geometry.",
        category: "Sketch",
        params: &[
            opt("edges", "strings", "Edges to include ('body/name')"),
            opt("vertices", "strings", "Vertices to include ('body/name')"),
            opt(
                "faces",
                "strings",
                "Faces whose edges are included ('body/name')",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "include 3d geometry reference edge vertex face link",
    },
    CommandSpec {
        name: "sketch.break_link",
        title: "Break Link",
        description: "Turns projected (reference) geometry into ordinary sketch geometry that no longer follows the model.",
        category: "Sketch",
        params: &[
            opt(
                "entities",
                "ids",
                "Projected entity ids (default: the selection)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "unlink projection reference break",
    },
    CommandSpec {
        name: "body.edges",
        title: "Body Edges",
        description: "Lists the edges (name, curve kind, end points, mid point) and vertices of a body, for projecting into sketches.",
        category: "Inspect",
        params: &[p("body", "body", "Body id")],
        contexts: &[Context::BodySelected, Context::HasBodies],
        ui_only: false,
        keywords: "edges vertices list topology names",
    },
    // ----- chamfer, scale, move/copy (implemented in commands/sketch_modify.rs) -----
    CommandSpec {
        name: "sketch.chamfer",
        title: "Chamfer",
        description: "Cuts a sketch corner between two lines with a chamfer line: both lines are trimmed (or extended) to the chamfer ends and joined to it by coincident constraints. Types: equal_distance (one distance from the corner, kept equal on both lines), two_distances ('distance' along the first line, 'distance2' along the second), distance_angle ('distance' along the first line and the 'angle' between it and the chamfer). The distances are dimensions from the old corner, which stays as a construction point (virtual sharp) on both lines. Lines only. Pass the two lines, or the point where exactly two lines end.",
        category: "Sketch",
        params: &[
            p(
                "distance",
                "expr",
                "Distance from the corner along the first line (a parameter name or expression makes it editable)",
            ),
            opt(
                "type",
                "string",
                "equal_distance (default), two_distances or distance_angle",
            ),
            opt(
                "distance2",
                "expr",
                "two_distances: distance from the corner along the second line (default: 'distance')",
            ),
            opt(
                "angle",
                "expr",
                "distance_angle: angle between the first line and the chamfer in degrees (default 45)",
            ),
            opt(
                "entities",
                "ids",
                "Two line ids, or one point id where exactly two lines end (default: the selection)",
            ),
            opt(
                "picks",
                "points",
                "Where each line was picked: one point per line (the parts under them are kept) or one point inside the wanted corner; only needed where lines cross",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "bevel corner cut equal distance angle setback",
    },
    CommandSpec {
        name: "sketch.scale",
        title: "Sketch Scale",
        description: "Scales sketch entities about a point by a factor. Curves connected to the selection stretch; dimensions among the scaled geometry are multiplied by the factor (their expressions are dropped, with a note), angles stay. Fixed points do not move, so only a fixed point at the centre keeps the scale exact; constraints to geometry that stays can hold the selection back. Reports 'status' (complete, partial, blocked: nothing changes) and the factor achieved.",
        category: "Sketch",
        params: &[
            p(
                "factor",
                "expr",
                "Scale factor, greater than 0 (a number or a plain-number expression)",
            ),
            opt("point", "vec2", "Centre of the scale [x, y]"),
            opt(
                "point_entity",
                "integer",
                "Id of a point entity to scale about (instead of 'point')",
            ),
            opt(
                "entities",
                "ids",
                "Entities to scale (default: the selection)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "resize enlarge shrink factor grow",
    },
    CommandSpec {
        name: "sketch.move",
        title: "Move/Copy",
        description: "Moves sketch entities, or copies them with 'copy'. Modes: translate ('delta'), free_move (Free Move: a turn by 'angle' in degrees about the pivot 'center', then the shift 'delta'), rotate ('center' and 'angle' in degrees), point_to_point ('from' to 'to'). Moving carries the points of the entities and the points coincident with them, so connected curves stretch (an associative offset of the moved geometry moves with it), then the solver settles the sketch: fixed points stay and constraints to geometry that does not move can hold the selection back; 'status' says whether the move was complete, partial or blocked (nothing changes) and 'achieved' what it came to. Horizontal/vertical constraints of rotated lines become parallel/perpendicular ones. Copies carry the constraints and dimensions among the selection that survive the transform (not fix constraints, nor horizontal/vertical dimensions under rotations other than half turns).",
        category: "Sketch",
        params: &[
            opt(
                "mode",
                "string",
                "translate (default), free_move, rotate or point_to_point",
            ),
            opt(
                "delta",
                "vec2",
                "translate and free_move: the move vector [dx, dy]",
            ),
            opt(
                "center",
                "vec2",
                "rotate: centre of rotation; free_move: the pivot the angle turns about",
            ),
            opt(
                "angle",
                "expr",
                "rotate and free_move: angle in degrees (counter-clockwise; negative turns clockwise)",
            ),
            opt("from", "vec2", "point_to_point: origin point"),
            opt("to", "vec2", "point_to_point: target point"),
            opt(
                "copy",
                "boolean",
                "Create moved copies and leave the entities in place (default false)",
            ),
            opt(
                "entities",
                "ids",
                "Entities to move (default: the selection)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "translate rotate copy duplicate transform drag point to point free move",
    },
    CommandSpec {
        name: "sketch.blend",
        title: "Blend Curve",
        description: "Blend Curve: joins an end of one curve to an end of another with a control point spline. continuity 'g1' (Tangent Blend Curve, default): a cubic tangent to both curves; 'g2' (Curvature Blend Curve): a quintic with the curves' curvature at both joints. The blend's end points are coincident with the curve ends, and Tangent (g1) or Curvature (g2, which includes the tangency) constraints hold the joints when the geometry moves. 'picks' (one point per curve) choose the end of each curve to join: the end nearest to the pick; without picks the two ends closest to each other are joined. Lines, arcs, conics and open control point splines can be blended (not circles, ellipses or fit point splines); the curves are not trimmed. Returns 'spline', 'control_points', 'joined' (the curve ends) and 'joints' (the constraints).",
        category: "Sketch",
        params: &[
            opt(
                "entities",
                "ids",
                "The two curves to join (default: the selection)",
            ),
            opt(
                "picks",
                "points",
                "One point near the end of each curve to join (default: the closest ends)",
            ),
            opt(
                "continuity",
                "string",
                "g1 (tangent, default) or g2 (curvature)",
            ),
            opt(
                "construction",
                "boolean",
                "Make the blend construction geometry",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "blend curve join connect bridge smooth tangent curvature g1 g2 spline transition",
    },
    // ----- cut, copy and paste (implemented in commands/edit.rs) -----
    CommandSpec {
        name: "edit.copy",
        title: "Copy",
        description: "Copies sketch geometry to the clipboard: the given entities, else the selection (curves and points of the active sketch; the points of a curve come with it). The clipboard keeps the geometry, the construction flags and the constraints and dimensions among the copied entities, with their values and expressions (not fix constraints, nor anything that relates to geometry that is not copied). A text goes with its frame lines (or the curve it is set on): copying them copies the text, which a paste binds to the pasted frame with a height parameter of its own. Only sketch geometry can be copied yet. Returns 'copied' (entities), 'entities' (their ids in the sketch), 'notes' and a 'clipboard' summary.",
        category: "Edit",
        params: &[
            opt(
                "entities",
                "ids",
                "Entities to copy (default: the selection)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected],
        ui_only: false,
        keywords: "clipboard duplicate ctrl c",
    },
    CommandSpec {
        name: "edit.cut",
        title: "Cut",
        description: "Copies sketch geometry to the clipboard (see edit.copy) and deletes it from the sketch, as the Delete key does, in one undo step.",
        category: "Edit",
        params: &[
            opt(
                "entities",
                "ids",
                "Entities to cut (default: the selection)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: &[Context::SketchEntitySelected],
        ui_only: false,
        keywords: "clipboard remove move ctrl x",
    },
    CommandSpec {
        name: "edit.paste",
        title: "Paste",
        description: "Pastes the clipboard into the active sketch (or 'sketch', which may be another sketch than the one the geometry came from): new entities with their own points that carry the copied constraints and dimensions (never a fix constraint), and become the selection. Without 'offset' or 'at' the geometry lands where it was copied; 'offset' moves it by [dx, dy], 'at' puts the middle of its bounding box at [x, y]. One undo step. Returns 'entities' (the new curves and loose points), 'mapping' ([copied entity, new entity] pairs, points included), 'constraints', 'constraint_mapping' and 'offset'.",
        category: "Edit",
        params: &[
            opt(
                "sketch",
                "id",
                "Sketch to paste into (default: the active sketch)",
            ),
            opt(
                "offset",
                "vec2",
                "Move the pasted geometry by [dx, dy] (millimetres)",
            ),
            opt(
                "at",
                "vec2",
                "Put the middle of the bounding box of the pasted geometry at [x, y] (instead of 'offset')",
            ),
            opt(
                "clip",
                "object",
                "Paste this clip (as edit.clipboard returns it with json: true) instead of the clipboard, which it replaces",
            ),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "clipboard duplicate place ctrl v",
    },
    CommandSpec {
        name: "edit.clipboard",
        title: "Clipboard",
        description: "Says what is on the clipboard: the number of each kind of entity, constraints and dimensions, where it was copied from, its bounding box and a one-line summary. With json: true also returns the whole clip, which edit.paste accepts as 'clip'.",
        category: "Edit",
        params: &[opt(
            "json",
            "boolean",
            "Include the serialised clip (default false)",
        )],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "paste buffer contents",
    },
    // ----- automatic constraints and dimensions (commands/sketch_auto.rs) -----
    CommandSpec {
        name: "sketch.auto_constrain",
        title: "AutoConstrain",
        description: "AutoConstrain: adds the geometric constraints the geometry already satisfies within a tolerance and closes the small gaps: coincident (points within 'tolerance'), concentric, midpoint, point on curve, tangent (a line and an arc, or two arcs, meeting at a point), collinear, symmetric (about construction lines), horizontal/vertical (within 'angle'), parallel, perpendicular (lines that meet) and equal (lengths or radii within 'tolerance'). Kinds are tried in that order and entities in id order, so the result is deterministic. A constraint the existing ones imply, one the sketch cannot satisfy, or one that would move geometry more than the gap it closes is not added: the sketch never becomes over-constrained. Lists what was added by kind. One undo step; with 'finish' the sketch is finished afterwards (Finish with AutoConstrain), also when nothing could be added.",
        category: "Sketch",
        params: &[
            opt(
                "kinds",
                "strings",
                "Kinds to infer (default all): coincident, concentric, midpoint, point_on_curve, tangent, collinear, symmetric, horizontal, vertical, parallel, perpendicular, equal",
            ),
            opt(
                "tolerance",
                "number",
                "Distance tolerance in mm for gaps and sizes (default 0.01)",
            ),
            opt(
                "angle",
                "number",
                "Angle tolerance in degrees for directions (default 0.5, at most 45)",
            ),
            opt(
                "finish",
                "boolean",
                "Finish the sketch afterwards (Finish with AutoConstrain)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "auto constrain automatic constraints infer relations clean up finish with autoconstrain",
    },
    CommandSpec {
        name: "sketch.auto_dimension",
        title: "Auto Dimension",
        description: "Fully Define Sketch: adds driving dimensions, measured from the geometry so nothing moves, until the sketch has no degree of freedom left (or as few as possible). Sizes first: circle diameters, arc radii, the horizontal/vertical distance of horizontal/vertical lines, the length of other lines and their angle to a line they meet; then the positions of line ends, centres and points as horizontal and vertical distances from the datum (default the sketch origin), every one from the datum ('baseline') or from the previous point along each axis ('chain'). An offset of zero becomes a horizontal/vertical alignment instead. A dimension that would over-constrain the sketch is not added. The dimensions are named d1, d2, ... like any other and can be made driven. Lists the dimensions and the remaining degrees of freedom. One undo step.",
        category: "Sketch",
        params: &[
            opt(
                "entities",
                "ids",
                "Entities to dimension (default: every entity that can still move)",
            ),
            opt(
                "datum",
                "integer",
                "Point the positions are measured from (default the sketch origin)",
            ),
            opt("scheme", "string", "baseline (default) or chain"),
            opt(
                "tolerance",
                "number",
                "Offsets up to this many mm become alignments instead of dimensions (default 0.01)",
            ),
            opt("sketch", "id", "Sketch id"),
        ],
        contexts: SKETCH,
        ui_only: false,
        keywords: "fully define sketch automatic dimensions dimension scheme baseline chain",
    },
    // ----- the design library (commands/library.rs) -----
    CommandSpec {
        name: "library.hubs",
        title: "Library Hubs",
        description: "Lists the configured library hubs (storage locations shown as tabs of the Data Panel) and where the open document lives in them.",
        category: "Library",
        params: &[],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel storage location folder drive",
    },
    CommandSpec {
        name: "library.add_hub",
        title: "Add Library Hub",
        description: "Adds a hub. kind 'folder' (default): a folder (local or on a networked drive) that holds projects; it gets a .deuteriumcad-hub.ron marker, 'create' makes it when missing. kind 'gdrive': a Google Drive signed in with a stored refresh_token (else sign in with library.drive_login).",
        category: "Library",
        params: &[
            opt("name", "string", "Tab name (unique)"),
            opt("kind", "string", "folder (default) or gdrive"),
            opt("path", "string", "The folder (kind folder)"),
            opt(
                "create",
                "boolean",
                "Create the folder if it does not exist (default false)",
            ),
            opt("client_id", "string", "OAuth client id (kind gdrive)"),
            opt(
                "client_secret",
                "string",
                "OAuth client secret (kind gdrive)",
            ),
            opt(
                "refresh_token",
                "string",
                "Stored refresh token (kind gdrive)",
            ),
            opt(
                "root_name",
                "string",
                "Folder under My Drive that holds the projects (default 'DeuteriumCAD Library')",
            ),
            opt("root_id", "string", "Id of a Drive folder to use instead"),
            opt("account", "string", "The Google account, for display"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel storage location folder drive network",
    },
    CommandSpec {
        name: "library.drive_login",
        title: "Sign in to Google Drive",
        description: "Starts the Google sign-in for a Drive hub: returns the consent URL to open in a browser (scope drive.file: only files DeuteriumCAD creates). Then library.drive_finish.",
        category: "Library",
        params: &[
            opt("name", "string", "Hub (tab) name"),
            opt(
                "client_id",
                "string",
                "OAuth client id of this application (Google Cloud console, Desktop app)",
            ),
            opt("client_secret", "string", "Its client secret"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "google drive sign in login oauth cloud",
    },
    CommandSpec {
        name: "library.drive_finish",
        title: "Finish Google Drive Sign-in",
        description: "Waits for the browser to come back from the consent (up to 'timeout' seconds), keeps the tokens, and adds or re-opens the Drive hub; returns the refresh_token to persist.",
        category: "Library",
        params: &[
            opt("name", "string", "Hub (tab) name"),
            opt("timeout", "number", "Seconds to wait (default 180)"),
            opt(
                "root_name",
                "string",
                "Folder under My Drive that holds the projects (default 'DeuteriumCAD Library')",
            ),
            opt("account", "string", "The Google account, for display"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "google drive sign in login oauth cloud",
    },
    CommandSpec {
        name: "library.drive_tokens",
        title: "Google Drive Tokens",
        description: "The refresh token of a signed-in Drive hub, for the application to keep between runs.",
        category: "Library",
        params: &[opt("name", "string", "Hub (tab) name")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "google drive token",
    },
    CommandSpec {
        name: "library.remove_hub",
        title: "Remove Library Hub",
        description: "Forgets a hub (its files stay where they are).",
        category: "Library",
        params: &[opt("name", "string", "The hub")],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel storage",
    },
    CommandSpec {
        name: "library.list",
        title: "List Library",
        description: "Lists a hub's projects (root, pinned first) or the folders and designs of a project or folder, with each design's latest version and milestone flag.",
        category: "Library",
        params: &[
            opt(
                "hub",
                "string",
                "Hub name (default: the open document's hub, else the only hub)",
            ),
            opt("path", "string", "Project/Folder path (default: the root)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel projects folders designs browse",
    },
    CommandSpec {
        name: "library.new_project",
        title: "New Project",
        description: "Creates a project at the root of a hub.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("name", "string", "Project name"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel project create",
    },
    CommandSpec {
        name: "library.new_folder",
        title: "New Folder",
        description: "Creates a folder inside a project or folder.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "Parent project or folder"),
            opt("name", "string", "Folder name"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel folder create",
    },
    CommandSpec {
        name: "library.pin",
        title: "Pin Project",
        description: "Pins (or unpins) a project so it is listed first.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("project", "string", "Project name"),
            opt("pinned", "boolean", "Pinned (default true)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel pin unpin project",
    },
    CommandSpec {
        name: "library.rename",
        title: "Rename in Library",
        description: "Renames a project, folder or design; a design keeps its version history and the open document follows it.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "The item"),
            opt("name", "string", "New name"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel rename",
    },
    CommandSpec {
        name: "library.move",
        title: "Move in Library",
        description: "Moves a folder or design into another project or folder.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "The item"),
            opt("to", "string", "Destination project or folder"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel move",
    },
    CommandSpec {
        name: "library.copy",
        title: "Copy in Library",
        description: "Copies a folder or design into another project or folder (a design copy keeps every version), optionally under a new name.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "The item"),
            opt("to", "string", "Destination project or folder"),
            opt("name", "string", "Name of the copy (default: the same)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel copy duplicate",
    },
    CommandSpec {
        name: "library.trash",
        title: "Move to Trash",
        description: "Moves a folder or design to its project's trash (restorable with library.restore).",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "The item"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel delete trash remove",
    },
    CommandSpec {
        name: "library.trash_list",
        title: "List Trash",
        description: "Lists what is in a project's trash with the original paths.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("project", "string", "Project name"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel trash",
    },
    CommandSpec {
        name: "library.restore",
        title: "Restore from Trash",
        description: "Puts a trashed folder or design back at its original path.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "The original path"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel trash restore undelete",
    },
    CommandSpec {
        name: "library.delete",
        title: "Delete Forever",
        description: "Deletes a trashed folder or design for good.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "The original path"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel trash delete forever",
    },
    CommandSpec {
        name: "library.trash_project",
        title: "Trash Project",
        description: "Moves a whole project to the hub's trash directory.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("project", "string", "Project name"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel archive project delete",
    },
    CommandSpec {
        name: "library.versions",
        title: "Version History",
        description: "A design's versions: number, description, milestone, author, time.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt(
                "path",
                "string",
                "The design (default: the open document's)",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel history versions milestones",
    },
    CommandSpec {
        name: "library.open",
        title: "Open from Library",
        description: "Opens a design from a hub as the document: its latest version, or 'version' (then the document is out of date and Save is refused until library.save_as_latest).",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "The design"),
            opt("version", "integer", "Version number (default: the latest)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "data panel open design version",
    },
    CommandSpec {
        name: "library.save",
        title: "Save to Library",
        description: "Saves the document as the next version of its design (Save with Version Description and Milestone); the first save needs 'path' (Project/Folder/Name) and creates v1 (no milestone on a first save).",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "Project/Folder/Name for a first save"),
            opt("description", "string", "Version description"),
            opt(
                "milestone",
                "string",
                "Milestone name (or true) to flag the version",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "save version description milestone data panel",
    },
    CommandSpec {
        name: "library.save_as",
        title: "Save As to Library",
        description: "Saves the document as a new design (v1) at 'path'; the document now belongs to that design.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "Project/Folder/Name"),
            opt("description", "string", "Version description"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "save as copy new design data panel",
    },
    CommandSpec {
        name: "library.save_as_latest",
        title: "Save As Latest",
        description: "Saves the open (possibly out-of-date) version's document as the newest version of its design; newer versions are kept but their changes are not included.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("description", "string", "Version description"),
            opt("milestone", "string", "Milestone name (or true)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "save as latest promote out of date version",
    },
    CommandSpec {
        name: "library.promote",
        title: "Promote Version",
        description: "Makes an older version the latest by appending a copy of it as a new version (the history keeps every version).",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt(
                "path",
                "string",
                "The design (default: the open document's)",
            ),
            opt("version", "integer", "Version to promote"),
            opt("description", "string", "Version description"),
            opt("milestone", "string", "Milestone name (or true)"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "promote version restore history data panel",
    },
    CommandSpec {
        name: "library.set_milestone",
        title: "Create Milestone",
        description: "Flags a version as a milestone with a name (Create / Edit Milestone), optionally changing its description; 'clear' removes the flag.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt(
                "path",
                "string",
                "The design (default: the open document's)",
            ),
            opt("version", "integer", "Version number"),
            opt("name", "string", "Milestone name"),
            opt("description", "string", "New version description"),
            opt("clear", "boolean", "Remove the milestone flag"),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "milestone create edit version data panel",
    },
    CommandSpec {
        name: "library.upload",
        title: "Upload to Library",
        description: "Copies a .cadt document from disk into a project or folder as a new design at v1.",
        category: "Library",
        params: &[
            opt("hub", "string", "Hub name"),
            opt("path", "string", "Destination project or folder"),
            opt("file", "string", "The .cadt file"),
            opt("name", "string", "Design name (default: the file name)"),
            opt(
                "description",
                "string",
                "Version description (default 'Uploaded')",
            ),
        ],
        contexts: ALWAYS,
        ui_only: false,
        keywords: "upload import file data panel",
    },
];

/// All registered commands.
pub fn commands() -> &'static [CommandSpec] {
    COMMANDS
}

/// Finds a command by name (dotted or underscore form).
pub fn find_command(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS
        .iter()
        .find(|c| c.name == name || c.tool_name() == name)
}

/// A command matched against a palette query.
#[derive(Clone, Debug)]
pub struct CommandMatch {
    /// The command.
    pub spec: &'static CommandSpec,
    /// Match quality (higher is better; 0 for an empty query).
    pub score: i32,
    /// Character indices of the title matched by the query (for
    /// highlighting).
    pub highlight: Vec<usize>,
}

/// Fuzzy match of `query` against `text`, case-insensitive: every query
/// character must occur in `text` in order. Returns a score (word-start
/// and consecutive matches score high, gaps and long texts score low) and
/// the matched character indices of `text`.
pub fn fuzzy_match(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let t: Vec<char> = text.chars().map(|c| c.to_ascii_lowercase()).collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    // Greedy left-to-right matching, preferring word starts when the next
    // character also occurs at a word start further on.
    let mut idx = Vec::with_capacity(q.len());
    let mut pos = 0usize;
    for &qc in &q {
        let first = (pos..t.len()).find(|&i| t[i] == qc)?;
        let word_start =
            (first..t.len()).find(|&i| t[i] == qc && (i == 0 || !t[i - 1].is_alphanumeric()));
        let chosen = match word_start {
            Some(w)
                if w > first
                    && w - first <= 12
                    && !(first == 0 || !t[first - 1].is_alphanumeric()) =>
            {
                // Only jump to the word start when it does not break a run.
                if idx.last().is_some_and(|&p: &usize| p + 1 == first) {
                    first
                } else {
                    w
                }
            }
            _ => first,
        };
        idx.push(chosen);
        pos = chosen + 1;
    }
    let mut score = 0i32;
    let mut prev: Option<usize> = None;
    for &i in &idx {
        let word_start = i == 0 || !t[i - 1].is_alphanumeric();
        if word_start {
            score += 12;
        }
        match prev {
            Some(p) if i == p + 1 => score += 8,
            Some(p) => score -= ((i - p - 1) as i32).min(10),
            None if i == 0 => score += 10,
            None => score -= (i as i32).min(10),
        }
        prev = Some(i);
    }
    if t.starts_with(&q) {
        score += 30;
    }
    score -= (t.len() as i32) / 8;
    Some((score, idx))
}

/// Commands applicable to the given contexts, ranked by a fuzzy match
/// against `query` (empty query = all applicable commands in registry
/// order). Multi-word queries must match every word somewhere in the
/// title, name, keywords, category or description.
pub fn matching_commands(query: &str, contexts: &[Context]) -> Vec<CommandMatch> {
    let q = query.trim();
    let mut out: Vec<CommandMatch> = COMMANDS
        .iter()
        .filter(|c| c.applies(contexts))
        .filter_map(|c| {
            if q.is_empty() {
                return Some(CommandMatch {
                    spec: c,
                    score: 0,
                    highlight: Vec::new(),
                });
            }
            let hay = format!(
                "{} {} {} {} {}",
                c.title, c.name, c.keywords, c.category, c.description
            );
            let mut score = 0;
            let mut highlight = Vec::new();
            for word in q.split_whitespace() {
                match fuzzy_match(word, c.title) {
                    Some((s, idx)) => {
                        score += s + 20;
                        highlight.extend(idx);
                    }
                    None => {
                        let (s, _) = fuzzy_match(word, &hay)?;
                        // Matches outside the title count, but less.
                        score += s / 2 - 10;
                        if !hay
                            .to_ascii_lowercase()
                            .contains(&word.to_ascii_lowercase())
                        {
                            score -= 15;
                        }
                    }
                }
            }
            highlight.sort_unstable();
            highlight.dedup();
            Some(CommandMatch {
                spec: c,
                score,
                highlight,
            })
        })
        .collect();
    if !q.is_empty() {
        out.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.spec.title.cmp(b.spec.title))
        });
    }
    out
}

// ---------------------------------------------------------------------
// Parameter helpers
// ---------------------------------------------------------------------

fn get<'a>(args: &'a Value, key: &str) -> Option<&'a Value> {
    match args.get(key) {
        Some(Value::Null) | None => None,
        Some(v) => Some(v),
    }
}

fn req<'a>(args: &'a Value, key: &str) -> ApiResult<&'a Value> {
    get(args, key).ok_or_else(|| ApiError::InvalidParam(format!("missing '{key}'")))
}

fn as_f64(v: &Value, key: &str) -> ApiResult<f64> {
    let x = match v {
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' is not a number")))?,
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| ApiError::InvalidParam(format!("'{key}' is not a number")))?,
        _ => return Err(ApiError::InvalidParam(format!("'{key}' must be a number"))),
    };
    // Strings such as "NaN" and "inf" parse as numbers; geometry built from
    // them would break the sketch solver and region extraction.
    if x.is_finite() {
        Ok(x)
    } else {
        Err(ApiError::InvalidParam(format!(
            "'{key}' must be a finite number"
        )))
    }
}

fn f64_req(args: &Value, key: &str) -> ApiResult<f64> {
    as_f64(req(args, key)?, key)
}

fn f64_opt(args: &Value, key: &str) -> ApiResult<Option<f64>> {
    get(args, key).map(|v| as_f64(v, key)).transpose()
}

fn expr_req(args: &Value, key: &str) -> ApiResult<String> {
    expr_of(req(args, key)?, key)
}

fn expr_of(v: &Value, key: &str) -> ApiResult<String> {
    match v {
        Value::Number(n) => Ok(n.to_string()),
        Value::String(s) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(ApiError::InvalidParam(format!(
            "'{key}' must be a number or expression string"
        ))),
    }
}

fn expr_opt(args: &Value, key: &str) -> ApiResult<Option<String>> {
    get(args, key).map(|v| expr_of(v, key)).transpose()
}

fn str_req<'a>(args: &'a Value, key: &str) -> ApiResult<&'a str> {
    req(args, key)?
        .as_str()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be a string")))
}

fn str_opt<'a>(args: &'a Value, key: &str) -> ApiResult<Option<&'a str>> {
    get(args, key)
        .map(|v| {
            v.as_str()
                .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be a string")))
        })
        .transpose()
}

fn bool_opt(args: &Value, key: &str, default: bool) -> ApiResult<bool> {
    match get(args, key) {
        None => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        // A word that is not yes or no is a mistake, not a quiet false.
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" | "on" => Ok(true),
            "false" | "no" | "0" | "off" => Ok(false),
            _ => Err(ApiError::InvalidParam(format!(
                "'{key}' must be a boolean (true or false), not \"{s}\""
            ))),
        },
        Some(_) => Err(ApiError::InvalidParam(format!("'{key}' must be a boolean"))),
    }
}

fn int_req(args: &Value, key: &str) -> ApiResult<i64> {
    let v = req(args, key)?;
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f.round() as i64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be an integer")))
}

fn int_opt(args: &Value, key: &str) -> ApiResult<Option<i64>> {
    match get(args, key) {
        None => Ok(None),
        Some(_) => int_req(args, key).map(Some),
    }
}

fn vec2_of(v: &Value, key: &str) -> ApiResult<Vec2> {
    let a = v
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be [x, y]")))?;
    if a.len() < 2 {
        return Err(ApiError::InvalidParam(format!("'{key}' must be [x, y]")));
    }
    Ok(Vec2::new(as_f64(&a[0], key)?, as_f64(&a[1], key)?))
}

fn vec2_req(args: &Value, key: &str) -> ApiResult<Vec2> {
    vec2_of(req(args, key)?, key)
}

fn vec2_opt(args: &Value, key: &str) -> ApiResult<Option<Vec2>> {
    get(args, key).map(|v| vec2_of(v, key)).transpose()
}

fn vec3_of(v: &Value, key: &str) -> ApiResult<Vec3> {
    let a = v
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be [x, y, z]")))?;
    if a.len() < 3 {
        return Err(ApiError::InvalidParam(format!("'{key}' must be [x, y, z]")));
    }
    Ok(Vec3::new(
        as_f64(&a[0], key)?,
        as_f64(&a[1], key)?,
        as_f64(&a[2], key)?,
    ))
}

fn vec3_req(args: &Value, key: &str) -> ApiResult<Vec3> {
    vec3_of(req(args, key)?, key)
}

fn vec3_opt(args: &Value, key: &str) -> ApiResult<Option<Vec3>> {
    get(args, key).map(|v| vec3_of(v, key)).transpose()
}

fn points_req(args: &Value, key: &str) -> ApiResult<Vec<Vec2>> {
    let a = req(args, key)?
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be an array of [x, y]")))?;
    a.iter().map(|v| vec2_of(v, key)).collect()
}

/// The vertices of `sketch.polyline` without repeats: a point given twice in
/// a row (or a closed polyline's last point on its first) would make a line
/// of no length.
pub(super) fn polyline_points(points: Vec<Vec2>, closed: bool) -> ApiResult<Vec<Vec2>> {
    let tol = cad_math::Tolerance::default().linear;
    let mut kept: Vec<Vec2> = Vec::with_capacity(points.len());
    for p in points {
        if kept.last().is_none_or(|q| q.distance(p) > tol) {
            kept.push(p);
        }
    }
    if closed && kept.len() > 1 && kept[0].distance(kept[kept.len() - 1]) <= tol {
        kept.pop();
    }
    let least = if closed { 3 } else { 2 };
    if kept.len() < least {
        return Err(ApiError::InvalidParam(format!(
            "a{} polyline needs at least {least} distinct points",
            if closed { " closed" } else { "n open" }
        )));
    }
    Ok(kept)
}

fn feature_id_of(v: &Value, key: &str) -> ApiResult<FeatureId> {
    v.as_u64()
        // 3.0 is feature 3 (JSON from some clients writes whole numbers so).
        .or_else(|| {
            v.as_f64()
                .filter(|f| *f >= 0.0 && f.fract() == 0.0 && *f <= u32::MAX as f64)
                .map(|f| f as u64)
        })
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .map(|n| FeatureId(n as u32))
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be a feature id")))
}

fn feature_req(args: &Value, key: &str) -> ApiResult<FeatureId> {
    feature_id_of(req(args, key)?, key)
}

fn feature_opt(args: &Value, key: &str) -> ApiResult<Option<FeatureId>> {
    get(args, key).map(|v| feature_id_of(v, key)).transpose()
}

fn ids_req(args: &Value, key: &str) -> ApiResult<Vec<u32>> {
    let a = req(args, key)?
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must be an array of ids")))?;
    a.iter()
        .map(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                .map(|n| n as u32)
                .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' contains a non-integer")))
        })
        .collect()
}

fn ids_opt(args: &Value, key: &str) -> ApiResult<Vec<u32>> {
    if get(args, key).is_none() {
        Ok(vec![])
    } else {
        ids_req(args, key)
    }
}

fn body_req(args: &Value, key: &str) -> ApiResult<BodyId> {
    parse_body_id(req(args, key)?)
}

fn bodies_of(v: &Value) -> ApiResult<Vec<BodyId>> {
    match v {
        Value::Array(a) => a.iter().map(parse_body_id).collect(),
        other => Ok(vec![parse_body_id(other)?]),
    }
}

fn bodies_req(args: &Value, key: &str) -> ApiResult<Vec<BodyId>> {
    bodies_of(req(args, key)?)
}

fn bodies_opt(args: &Value, key: &str) -> ApiResult<Vec<BodyId>> {
    match get(args, key) {
        None => Ok(vec![]),
        Some(v) => bodies_of(v),
    }
}

/// Bodies from a parameter, falling back to the selection.
/// The planar faces an extrude takes as profiles: `faces` ('body/name'),
/// else the selected faces when the call names no sketch and none is
/// active or selected. Each must be a planar face of a body that lives
/// before the extrude `before` (a new extrude: a live body).
fn extrude_faces(
    s: &Session,
    args: &Value,
    before: Option<FeatureId>,
) -> ApiResult<Vec<cad_doc::FaceSel>> {
    let refs: Vec<(BodyId, cad_brep::TopoName)> = match get(args, "faces") {
        Some(Value::Array(a)) => a
            .iter()
            .map(sketch_project::parse_topo_ref)
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'faces' is a list of 'body/name' references".into(),
            ));
        }
        None if get(args, "sketch").is_none() && s.sketch_target(None).is_err() => {
            s.selection.faces.iter().map(|f| (f.body, f.name)).collect()
        }
        None => vec![],
    };
    let mut out: Vec<cad_doc::FaceSel> = Vec::new();
    for (b, n) in refs {
        let body = match before {
            Some(id) => surface::body_before(s, id, b),
            None => s.document.body(b).cloned(),
        }
        .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(b))))?;
        let f = body.face_by_name(n).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "{} has no face {}",
                body_id_to_string(b),
                name_to_string(n)
            ))
        })?;
        if !matches!(body.faces[f].surface, cad_geom::Surface::Plane(_)) {
            return Err(ApiError::InvalidParam(
                "Extrude takes planar faces; that face is curved (sketch on a plane and \
                 project its edges instead)"
                    .into(),
            ));
        }
        let sel = cad_doc::FaceSel {
            body: BodyRef(b),
            name: n,
        };
        if !out.contains(&sel) {
            out.push(sel);
        }
    }
    Ok(out)
}

fn bodies_or_selection(s: &Session, args: &Value, key: &str) -> ApiResult<Vec<BodyId>> {
    let b = bodies_opt(args, key)?;
    if !b.is_empty() {
        return Ok(b);
    }
    if !s.selection.bodies.is_empty() {
        return Ok(s.selection.bodies.clone());
    }
    Err(ApiError::State(format!(
        "select a body first (or pass '{key}')"
    )))
}

fn operation_of(args: &Value, key: &str, default: Operation) -> ApiResult<Operation> {
    match str_opt(args, key)?.map(|s| s.trim().to_ascii_lowercase()) {
        None => Ok(default),
        Some(s) => match s.as_str() {
            "new" | "new_body" | "newbody" | "new body" => Ok(Operation::NewBody),
            "join" | "union" | "add" | "fuse" => Ok(Operation::Join),
            "cut" | "subtract" | "remove" => Ok(Operation::Cut),
            "intersect" | "intersection" | "common" => Ok(Operation::Intersect),
            other => Err(ApiError::InvalidParam(format!(
                "unknown operation '{other}'"
            ))),
        },
    }
}

/// Combine's operation: join, cut or intersect (Combine has no
/// New Body operation). `None` when not given.
fn combine_operation(args: &Value) -> ApiResult<Option<Operation>> {
    if get(args, "operation").is_none() {
        return Ok(None);
    }
    match operation_of(args, "operation", Operation::Join)? {
        Operation::NewBody => Err(ApiError::InvalidParam(
            "Combine's operation is join, cut or intersect (a new body is not a combine)".into(),
        )),
        op => Ok(Some(op)),
    }
}

/// Combine's bodies: existing, at least one tool, the target not among
/// them.
fn combine_bodies_check(s: &Session, target: BodyId, tools: &[BodyRef]) -> ApiResult<()> {
    if tools.is_empty() {
        return Err(ApiError::InvalidParam(
            "Combine needs at least one tool body ('tools')".into(),
        ));
    }
    for b in std::iter::once(target).chain(tools.iter().map(|t| t.0)) {
        if s.document.body(b).is_none() {
            return Err(ApiError::State(format!(
                "body {} does not exist",
                body_id_to_string(b)
            )));
        }
    }
    if tools.iter().any(|t| t.0 == target) {
        return Err(ApiError::InvalidParam(
            "a body cannot be its own tool: pick other bodies as 'tools'".into(),
        ));
    }
    Ok(())
}

/// The target and tools a `feature.edit` gives a Combine must be bodies
/// that exist just before it in the timeline (a body made later, or one
/// an earlier feature consumed, would only fail at regeneration).
fn combine_edit_check(
    s: &Session,
    id: FeatureId,
    target: BodyId,
    tools: &[BodyRef],
) -> ApiResult<()> {
    let Some(at) = s.document.def().index_of(id) else {
        return Ok(());
    };
    // Past the rollback marker the bodies before it are not computed.
    if at > s.document.def().active_count() {
        return Ok(());
    }
    let before = s.document.bodies_at(at);
    for b in std::iter::once(target).chain(tools.iter().map(|t| t.0)) {
        if !before.contains_key(&b) {
            let why = match s.document.def().index_of(b.feature) {
                Some(i) if i >= at => "it is made later in the timeline",
                Some(_) => "an earlier feature consumed it",
                None => "no feature makes it",
            };
            return Err(ApiError::InvalidParam(format!(
                "{} cannot be combined here: {why} (the target and tools must exist before the Combine)",
                body_id_to_string(b)
            )));
        }
    }
    Ok(())
}

fn direction_of(args: &Value, key: &str) -> ApiResult<Direction> {
    match str_opt(args, key)?.map(|s| s.trim().to_ascii_lowercase()) {
        None => Ok(Direction::Normal),
        Some(s) => match s.as_str() {
            "normal" | "positive" | "forward" | "one_side" | "one side" => Ok(Direction::Normal),
            "reverse" | "negative" | "flip" | "backward" => Ok(Direction::Reverse),
            "symmetric" | "both" | "two_sides" | "two sides" | "mid" => Ok(Direction::Symmetric),
            other => Err(ApiError::InvalidParam(format!(
                "unknown direction '{other}'"
            ))),
        },
    }
}

/// Parses a plane reference: `"XY"`, `"YZ"`, `"ZX"`/`"XZ"`, a plane
/// feature id, `"body/face"` names, or an object `{body, face}`. With no
/// value, a selected face is used, else XY.
fn plane_of(s: &Session, v: Option<&Value>) -> ApiResult<PlaneRef> {
    let face_plane = |s: &Session, body: BodyId, name: cad_brep::TopoName| -> ApiResult<PlaneRef> {
        let b = s.document.body(body).ok_or_else(|| {
            ApiError::State(format!("body {} does not exist", body_id_to_string(body)))
        })?;
        let fid = b
            .face_by_name(name)
            .ok_or_else(|| ApiError::State(format!("face {} not found", name_to_string(name))))?;
        let hint = face_point_normal(b, fid);
        Ok(PlaneRef::Face {
            body: BodyRef(body),
            name,
            hint: Some(hint),
        })
    };
    match v {
        None => {
            if let Some(f) = s.selection.faces.first() {
                return face_plane(s, f.body, f.name);
            }
            Ok(PlaneRef::XY)
        }
        Some(Value::String(t)) => {
            let u = t.trim().to_ascii_uppercase();
            match u.as_str() {
                "XY" | "TOP" => Ok(PlaneRef::XY),
                "YZ" | "RIGHT" | "SIDE" => Ok(PlaneRef::YZ),
                "ZX" | "XZ" | "FRONT" => Ok(PlaneRef::ZX),
                _ => {
                    if let Ok(n) = u.parse::<u32>() {
                        return Ok(PlaneRef::Plane(FeatureId(n)));
                    }
                    if let Some((b, f)) = t.split_once('/') {
                        let body = parse_body_id(&Value::String(b.trim().into()))?;
                        let name = parse_name(&Value::String(f.trim().into()))?;
                        return face_plane(s, body, name);
                    }
                    Err(ApiError::InvalidParam(format!("unknown plane '{t}'")))
                }
            }
        }
        Some(Value::Number(n)) => Ok(PlaneRef::Plane(FeatureId(n.as_u64().unwrap_or(0) as u32))),
        Some(Value::Object(o)) => {
            if let Some(f) = o.get("feature") {
                return Ok(PlaneRef::Plane(feature_id_of(f, "plane.feature")?));
            }
            // {"face": "body/name"}, as the construction commands take it.
            if !o.contains_key("body")
                && let Some(Value::String(t)) = o.get("face")
                && let Some((b, f)) = t.split_once('/')
            {
                let body = parse_body_id(&Value::String(b.trim().into()))?;
                let name = parse_name(&Value::String(f.trim().into()))?;
                return face_plane(s, body, name);
            }
            let body = parse_body_id(
                o.get("body")
                    .ok_or_else(|| ApiError::InvalidParam("plane object needs 'body'".into()))?,
            )?;
            let name = parse_name(
                o.get("face")
                    .ok_or_else(|| ApiError::InvalidParam("plane object needs 'face'".into()))?,
            )?;
            face_plane(s, body, name)
        }
        Some(_) => Err(ApiError::InvalidParam(
            "'plane' must be a string, feature id or object".into(),
        )),
    }
}

/// A point on a face and the face normal there.
fn face_point_normal(b: &Body, fid: cad_brep::FaceId) -> (Point3, Vec3) {
    let (_, cache) = tessellate_with_cache(b, &cad_geom::TessTol::coarse());
    let uv = cache
        .faces
        .get(&fid)
        .map(|l| l.outer_bbox().center())
        .unwrap_or(Vec2::ZERO);
    let f = &b.faces[fid];
    // Prefer a point strictly inside the face.
    let uv = match cache.faces.get(&fid) {
        Some(l) if matches!(l.contains(uv, 1e-9), cad_brep::tess::UvContainment::Inside) => uv,
        Some(l) => {
            // Walk the outer loop's centroid.
            let poly = l.loops.first().cloned().unwrap_or_default();
            if poly.is_empty() {
                uv
            } else {
                poly.iter().copied().sum::<Vec2>() / poly.len() as f64
            }
        }
        None => uv,
    };
    (f.surface.eval(uv.x, uv.y), b.face_normal_at(fid, uv))
}

fn profiles_of(args: &Value) -> ApiResult<Vec<ProfileSelector>> {
    match get(args, "profiles") {
        None => Ok(vec![]),
        Some(v) => {
            let a = v.as_array().ok_or_else(|| {
                ApiError::InvalidParam("'profiles' must be an array of [x, y]".into())
            })?;
            a.iter()
                .map(|p| vec2_of(p, "profiles").map(|point| ProfileSelector { point }))
                .collect()
        }
    }
}

fn angle_expr(args: &Value, key: &str, default: &str) -> ApiResult<String> {
    Ok(expr_opt(args, key)?.unwrap_or_else(|| default.to_string()))
}

// ---------------------------------------------------------------------
// JSON views
// ---------------------------------------------------------------------

fn status_str(s: FeatureStatus) -> &'static str {
    match s {
        FeatureStatus::Ok => "ok",
        FeatureStatus::Warning => "warning",
        FeatureStatus::Error => "error",
        FeatureStatus::Suppressed => "suppressed",
        FeatureStatus::RolledBack => "rolled_back",
    }
}

fn feature_json(s: &Session, id: FeatureId, detailed: bool) -> Value {
    let doc = &s.document;
    let Some(f) = doc.feature(id) else {
        return Value::Null;
    };
    let result = doc.result(id);
    let mut v = json!({
        "id": id.0,
        "name": f.name,
        "kind": f.kind_label(),
        "suppressed": f.suppressed,
        "status": status_str(doc.status(id)),
        "index": doc.def().index_of(id),
    });
    if f.has_visibility() {
        v["hidden"] = json!(doc.is_feature_hidden(id));
    }
    if let Some(r) = result {
        v["messages"] = json!(r.messages);
        v["created"] = json!(
            r.created
                .iter()
                .map(|(b, _)| body_id_to_string(*b))
                .collect::<Vec<_>>()
        );
        v["modified"] = json!(
            r.modified
                .iter()
                .map(|(b, _)| body_id_to_string(*b))
                .collect::<Vec<_>>()
        );
        v["consumed"] = json!(
            r.consumed
                .iter()
                .map(|b| body_id_to_string(*b))
                .collect::<Vec<_>>()
        );
        v["elapsed_ms"] = json!((r.elapsed_ms * 100.0).round() / 100.0);
        // What the checks found on the bodies it made (kept when they made
        // the feature fail).
        if !r.checks.is_empty() {
            v["valid"] = json!(r.checks.iter().all(|(_, c)| c.valid()));
            v["checks"] = json!(
                r.checks
                    .iter()
                    .map(|(b, c)| body_check_json(s, *b, c))
                    .collect::<Vec<_>>()
            );
        }
        // Construction geometry.
        if let (
            FeatureKind::Plane(_)
            | FeatureKind::Image(_)
            | FeatureKind::JointOrigin(_)
            | FeatureKind::Joint(_),
            Some(fr),
        ) = (&f.kind, r.plane)
        {
            v["plane"] =
                json!({"origin": v3(fr.origin), "x": v3(fr.x), "y": v3(fr.y), "normal": v3(fr.z)});
        }
        if let Some([a, b]) = r.axis {
            v["axis"] =
                json!({"origin": v3(a), "direction": v3((b - a).normalize()), "end": v3(b)});
        }
        if let Some(p) = r.point {
            v["point"] = v3(p);
        }
        if !r.metrics.is_empty() {
            v["metrics"] = Value::Object(
                r.metrics
                    .iter()
                    .map(|(k, x)| (k.clone(), json!(round6(*x))))
                    .collect(),
            );
        }
    }
    if detailed {
        v["definition"] = serde_json::to_value(&f.kind).unwrap_or(Value::Null);
        if let FeatureKind::Import(im) = &f.kind {
            v["definition"] = json!({"Import": {"source": im.source, "bodies": im.bodies.len()}});
        }
        if let FeatureKind::Sketch(_) = &f.kind {
            v["sketch"] = sketch_info(s, id).unwrap_or(Value::Null);
        }
        if let Some(fr) = doc.plane_of(id) {
            v["plane"] = json!({"origin": [fr.origin.x, fr.origin.y, fr.origin.z], "x": [fr.x.x, fr.x.y, fr.x.z], "y": [fr.y.x, fr.y.y, fr.y.z], "normal": [fr.z.x, fr.z.y, fr.z.z]});
        }
    }
    v
}

/// What the checks after a feature found on one body it created or
/// modified: valid or not, its volume (solids) and the problems in words.
fn body_check_json(s: &Session, id: BodyId, c: &cad_doc::BodyCheck) -> Value {
    let mut v = json!({
        "body": body_id_to_string(id),
        "name": s.body_name(id),
        "valid": c.valid(),
        "solid": c.solid,
        "problems": c.problems,
    });
    if let Some(vol) = c.volume {
        v["volume"] = json!(round6(vol));
    }
    v
}

fn v3(v: Vec3) -> Value {
    json!([round6(v.x), round6(v.y), round6(v.z)])
}

fn v2(v: Vec2) -> Value {
    json!([round6(v.x), round6(v.y)])
}

fn round6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

fn body_summary(s: &Session, id: BodyId, body: &Body, with_props: bool) -> Value {
    let bb = body.bbox();
    let mut v = json!({
        "id": body_id_to_string(id),
        "name": s.body_name(id),
        "hidden": s.document.is_body_hidden(id),
        "faces": body.faces.len(),
        "edges": body.edges.len(),
        "vertices": body.vertices.len(),
        "bbox": {"min": v3(bb.min), "max": v3(bb.max)},
        "kind": if body.is_mesh() { "mesh" } else { "brep" },
        "body_type": if body.is_mesh() {
            "mesh"
        } else if body.is_sheet() {
            "surface"
        } else {
            "solid"
        },
    });
    if let Some(m) = &body.mesh {
        v["triangles"] = json!(m.triangle_count());
        if with_props {
            let mp = m.props();
            v["volume"] = json!(round6(mp.volume));
            v["area"] = json!(round6(mp.area));
            v["centroid"] = v3(mp.centroid);
            v["closed"] = json!(mp.closed());
        }
        return v;
    }
    let material = s.document.body_material(id);
    v["material"] = json!(material.name);
    if let Some(a) = s.document.assigned_appearance(id) {
        v["appearance"] = json!(a);
    }
    if with_props {
        let mesh = tessellate(body, &s.tess);
        let mp = mass_props(&mesh);
        if !body.is_sheet() {
            v["density_g_cm3"] = json!(material.density);
            v["mass_g"] = json!(round6(material.mass_g(mp.volume)));
        }
        v["volume"] = json!(round6(mp.volume));
        v["area"] = json!(round6(mp.area));
        v["centroid"] = v3(mp.centroid);
        v["triangles"] = json!(mesh.triangle_count());
    }
    v
}

fn entity_json(sk: &cad_sketch::Sketch, id: EntityId, e: &Entity) -> Value {
    let mut v = entity_json_inner(sk, id, e);
    if let Value::Object(m) = &mut v {
        m.insert("reference".into(), Value::Bool(sk.is_reference(id)));
    }
    v
}

fn entity_json_inner(sk: &cad_sketch::Sketch, id: EntityId, e: &Entity) -> Value {
    let construction = sk.is_construction(id);
    match e {
        Entity::Point { pos } => {
            json!({"id": id.0, "kind": "point", "at": v2(*pos), "construction": construction})
        }
        Entity::Line { start, end } => {
            json!({"id": id.0, "kind": "line", "start": start.0, "end": end.0, "from": sk.point(*start).ok().map(v2), "to": sk.point(*end).ok().map(v2), "construction": construction})
        }
        Entity::Circle { center, radius } => {
            json!({"id": id.0, "kind": "circle", "center": center.0, "at": sk.point(*center).ok().map(v2), "radius": round6(*radius), "construction": construction})
        }
        Entity::Arc { center, start, end } => {
            json!({"id": id.0, "kind": "arc", "center": center.0, "start": start.0, "end": end.0, "at": sk.point(*center).ok().map(v2), "radius": sk.radius(id).ok().map(round6), "construction": construction})
        }
        Entity::Ellipse {
            center,
            major,
            minor,
        } => {
            let (c, m) = (sk.point(*center).ok(), sk.point(*major).ok());
            json!({"id": id.0, "kind": "ellipse", "center": center.0, "major": major.0, "at": c.map(v2), "major_at": m.map(v2), "major_radius": c.zip(m).map(|(c, m)| round6(c.distance(m))), "minor_radius": round6(*minor), "construction": construction})
        }
        Entity::Spline {
            points,
            degree,
            closed,
            fit,
            handles,
            curvature,
            knots,
        } => {
            let handles: Vec<Value> = handles
                .iter()
                .map(|(i, l)| json!({"index": i, "line": l.0}))
                .collect();
            let curvature: Vec<Value> = curvature
                .iter()
                .map(|(i, a)| json!({"index": i, "arc": a.0}))
                .collect();
            json!({"id": id.0, "kind": "spline", "points": points.iter().map(|p| p.0).collect::<Vec<_>>(), "degree": degree, "closed": closed, "fit": fit, "handles": handles, "curvature_handles": curvature, "knots": knots, "construction": construction})
        }
        Entity::Conic {
            start,
            end,
            apex,
            rho,
        } => {
            json!({"id": id.0, "kind": "conic", "start": start.0, "end": end.0, "apex": apex.0, "rho": round6(*rho), "from": sk.point(*start).ok().map(v2), "to": sk.point(*end).ok().map(v2), "apex_at": sk.point(*apex).ok().map(v2), "construction": construction})
        }
    }
}

fn constraint_json(
    id: ConstraintId,
    c: &cad_sketch::Constraint,
    sf: &cad_doc::SketchFeature,
    sk: &cad_sketch::Sketch,
) -> Value {
    let refs: Vec<u32> = c.kind.references().iter().map(|e| e.0).collect();
    let mut value = c.kind.value();
    if let ConstraintKind::Angle(..) = c.kind {
        value = value.map(f64::to_degrees);
    }
    let mut v = json!({"id": id.0, "kind": c.kind.name(), "entities": refs, "value": value.map(round6), "suppressed": c.suppressed});
    if let ConstraintKind::Offset(pairs, _) = &c.kind {
        v["pairs"] = pairs
            .iter()
            .map(|p| json!({"parent": p.parent.0, "child": p.child.0, "side": p.side}))
            .collect();
    }
    dimensions::dimension_fields(&mut v, sf, sk, id, c);
    v
}

/// The patterns of a sketch for `sketch.info`.
fn patterns_json(sk: &cad_sketch::Sketch, sf: &cad_doc::SketchFeature) -> Vec<Value> {
    use cad_sketch::{PatternCenter, PatternDir, PatternLayout};
    sk.patterns
        .iter()
        .map(|(pid, p)| {
            let mut v = match p.layout {
                PatternLayout::Rectangular { axes } => {
                    let axis = |a: &cad_sketch::PatternAxis| {
                        let dir = match a.dir {
                            PatternDir::Fixed(u) => json!({"vector": v2(u)}),
                            PatternDir::Line { line, flip } => json!({"line": line.0, "flip": flip}),
                            PatternDir::Across { line, flip } => {
                                json!({"across": line.0, "flip": flip})
                            }
                        };
                        json!({"direction": dir, "count": a.quantity, "distance": round6(a.distance), "extent": a.extent, "symmetric": a.symmetric, "spacing": round6(a.step())})
                    };
                    json!({"kind": "rectangular", "directions": [axis(&axes[0]), axis(&axes[1])]})
                }
                PatternLayout::Circular {
                    center,
                    quantity,
                    angle,
                    symmetric,
                } => {
                    let c = match center {
                        PatternCenter::Point(e) => json!({"point": e.0}),
                        PatternCenter::Fixed(at) => json!({"at": v2(at)}),
                    };
                    json!({"kind": "circular", "center": c, "count": quantity, "angle": round6(angle.to_degrees()), "symmetric": symmetric})
                }
            };
            v["id"] = json!(pid.0);
            v["sources"] = json!(p.sources.iter().map(|e| e.0).collect::<Vec<_>>());
            v["instances"] = p
                .instances
                .iter()
                .map(|i| json!({"index": i.index, "suppressed": i.suppressed, "entities": i.map.iter().map(|(_, c)| c.0).collect::<Vec<_>>()}))
                .collect();
            v["expressions"] = sf
                .pattern_expressions
                .iter()
                .filter(|(q, _, _)| q == pid)
                .map(|(_, w, e)| json!({"value": format!("{w:?}"), "expression": e}))
                .collect();
            v
        })
        .collect()
}

/// Did anything of the sketch move by more than `tol` between `a` and `b`:
/// a point, a radius, an ellipse's minor radius or a conic's shape?
fn sketch_moved(a: &cad_sketch::Sketch, b: &cad_sketch::Sketch, tol: f64) -> bool {
    use cad_sketch::Entity as E;
    a.entities.len() != b.entities.len()
        || a.entities.iter().any(|(id, ea)| {
            let Some(eb) = b.entities.get(id) else {
                return true;
            };
            match (ea, eb) {
                (E::Point { pos: p }, E::Point { pos: q }) => p.distance(*q) > tol,
                (E::Circle { radius: r, .. }, E::Circle { radius: s, .. })
                | (E::Ellipse { minor: r, .. }, E::Ellipse { minor: s, .. })
                | (E::Conic { rho: r, .. }, E::Conic { rho: s, .. }) => (r - s).abs() > tol,
                _ => false,
            }
        })
}

fn sketch_info(s: &Session, id: FeatureId) -> ApiResult<Value> {
    let sf = s.document.sketch(id)?;
    let solved = s.document.solved_sketch(id);
    let sk = solved.map(|x| &x.sketch).unwrap_or(&sf.sketch);
    let entities: Vec<Value> = sk
        .entities
        .iter()
        .map(|(eid, e)| entity_json(sk, *eid, e))
        .collect();
    let constraints: Vec<Value> = sk
        .constraints
        .iter()
        .map(|(cid, c)| constraint_json(*cid, c, sf, sk))
        .collect();
    let expressions: Vec<Value> = sf
        .dimension_expressions
        .iter()
        .map(|(c, e)| json!({"constraint": c.0, "expression": e}))
        .collect();
    let profiles: Vec<Value> = solved
        .map(|x| {
            x.profiles
                .iter()
                .enumerate()
                .map(|(i, p)| json!({"index": i, "area": round6(p.area), "interior_point": v2(p.interior_point), "holes": p.holes.len(), "segments": p.outer.len()}))
                .collect()
        })
        .unwrap_or_default();
    let solve = solved.map(|x| json!({"status": format!("{:?}", x.solve.status), "dof": x.solve.dof, "redundant": x.solve.redundant, "violated": x.solve.violated.iter().map(|c| c.0).collect::<Vec<_>>(), "under_constrained": x.solve.under_constrained.iter().map(|e| e.0).collect::<Vec<_>>()}));
    let projections: Vec<Value> = sf
        .projections
        .iter()
        .map(|p| {
            json!({
                "entity": p.entity.0,
                "points": p.points.iter().map(|q| q.0).collect::<Vec<_>>(),
                "source": serde_json::to_value(&p.source).unwrap_or(Value::Null),
            })
        })
        .collect();
    Ok(json!({
        "id": id.0,
        "plane": serde_json::to_value(&sf.plane).unwrap_or(Value::Null),
        "entities": entities,
        "constraints": constraints,
        "dimension_expressions": expressions,
        "projections": projections,
        "texts": sketch_text::texts_json(sk, sf),
        "patterns": patterns_json(sk, sf),
        "profiles": profiles,
        "solve": solve,
        // The solve counted them on the same geometry; only a sketch that
        // was never solved needs its own count.
        "degrees_of_freedom": solved
            .map_or_else(|| cad_sketch::solver::degrees_of_freedom(sk), |x| x.solve.dof),
    }))
}

// ---------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------

/// Executes a command by name.
pub fn execute(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let spec = find_command(name).ok_or_else(|| ApiError::UnknownCommand(name.to_string()))?;
    if spec.ui_only {
        return Err(ApiError::UiOnly(spec.name.to_string()));
    }
    let args = if args.is_null() {
        &Value::Object(Map::new())
    } else {
        args
    };
    let normalized = unit_input::normalize(s, spec, args)?;
    let args = &normalized;
    let undo_depth = s.document.undo_depth();
    // The features there were, to name the bodies of those it makes.
    let before: Option<Vec<FeatureId>> = (spec.name != "feature.edit"
        && naming::requested(args).is_some())
    .then(|| s.document.features().iter().map(|f| f.id).collect());
    let mut r = match spec.name {
        "document.modeling_mode" => {
            if let Some(mode) = str_opt(args, "mode")? {
                if s.active_sketch.is_some() {
                    return Err(ApiError::State(
                        "Finish the active sketch before changing modeling mode".into(),
                    ));
                }
                s.document.set_modeling_mode(mode)?;
                s.regenerate();
                s.selection
                    .features
                    .retain(|f| s.document.feature(*f).is_some());
            }
            Ok(
                json!({"mode": s.document.modeling_mode().name(), "base_feature": s.document.modeling_mode().base().map(|f| f.0)}),
            )
        }
        "document.capture_direct" => {
            let captured = s.document.capture_direct_edits()?;
            if captured {
                s.regenerate();
            }
            Ok(json!({"captured": captured}))
        }
        "document.settings" => Ok(unit_input::settings_json(s)),
        "document.set_settings" => unit_input::set_settings(s, args),
        "document.new" => {
            let name = str_opt(args, "name")?.unwrap_or("Untitled");
            s.document = cad_doc::Document::new(name);
            s.path = None;
            s.library.design = None;
            s.selection.clear();
            s.active_sketch = None;
            // The clipboard travels between documents, but no longer knows
            // which sketch it came from.
            if let Some(c) = &mut s.clipboard {
                c.forget_origin();
            }
            s.regenerate();
            Ok(json!({"name": name}))
        }
        "document.open" => {
            let path = PathBuf::from(str_req(args, "path")?);
            let doc = cad_io::load_document(&path)?;
            s.document = doc;
            s.path = Some(path.clone());
            s.library.design = None;
            s.selection.clear();
            s.active_sketch = None;
            if let Some(c) = &mut s.clipboard {
                c.forget_origin();
            }
            let regen = s.regenerate();
            Ok(
                json!({"path": path.display().to_string(), "features": s.document.features().len(), "regeneration": regen}),
            )
        }
        "document.save" => {
            let path = match str_opt(args, "path")? {
                Some(p) => PathBuf::from(p),
                None => s.path.clone().ok_or_else(|| {
                    ApiError::State("the document has no path; pass 'path'".into())
                })?,
            };
            let path = if path.extension().is_none() {
                path.with_extension(cad_io::NATIVE_EXTENSION)
            } else {
                path
            };
            if bool_opt(args, "text", false)? {
                cad_io::native::save_document_text(&path, &s.document)?;
            } else {
                cad_io::save_document(&path, &s.document)?;
            }
            s.path = Some(path.clone());
            Ok(json!({"path": path.display().to_string()}))
        }
        "document.info" => Ok(document_info(s)),
        "document.undo" => {
            if !s.document.undo() {
                return Err(ApiError::State("nothing to undo".into()));
            }
            let regen = s.regenerate();
            Ok(json!({"regeneration": regen}))
        }
        "document.redo" => {
            if !s.document.redo() {
                return Err(ApiError::State("nothing to redo".into()));
            }
            let regen = s.regenerate();
            Ok(json!({"regeneration": regen}))
        }
        "document.regenerate" => {
            if bool_opt(args, "full", false)? {
                s.document.forget_results();
            }
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "document.rollback" => {
            let count = int_opt(args, "count")?.map(|n| n.max(0) as usize);
            s.document.set_rollback(count)?;
            let regen = s.regenerate();
            Ok(json!({"rollback": s.document.rollback(), "regeneration": regen}))
        }
        // ----- parameters -------------------------------------------
        "parameter.set" => dimensions::parameter_set(s, args),
        "parameter.remove" => {
            s.document.remove_parameter(str_req(args, "name")?)?;
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "parameter.rename" => {
            s.document
                .rename_parameter(str_req(args, "old")?, str_req(args, "new")?)?;
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "parameter.list" => Ok(dimensions::parameter_list(s)),
        // ----- features ---------------------------------------------
        "feature.list" => {
            let ids: Vec<FeatureId> = s.document.features().iter().map(|f| f.id).collect();
            Ok(
                json!({"rollback": s.document.rollback(), "features": ids.iter().map(|id| feature_json(s, *id, false)).collect::<Vec<_>>()}),
            )
        }
        "feature.get" => {
            let id = feature_req(args, "id")?;
            if s.document.feature(id).is_none() {
                return Err(ApiError::State(format!("feature {} does not exist", id.0)));
            }
            Ok(feature_json(s, id, true))
        }
        "feature.rename" => {
            s.document
                .rename_feature(feature_req(args, "id")?, str_req(args, "name")?)?;
            s.revision += 1;
            Ok(json!({"ok": true}))
        }
        "feature.suppress" => {
            let id = feature_req(args, "id")?;
            not_frozen(s, id)?;
            s.document
                .set_suppressed(id, bool_opt(args, "suppressed", true)?)?;
            let regen = s.regenerate();
            Ok(json!({"feature": feature_json(s, id, false), "regeneration": regen}))
        }
        "inspect.measure" => inspect::measure_cmd(s, args),
        "inspect.validate" => utility::validate(s, args),
        "inspect.compare" => utility::compare(s, args),
        "inspect.feature_stats" => utility::feature_stats(s),
        n if n.starts_with("config.")
            || n.starts_with("sensor.")
            || n == "feature.dependencies" =>
        {
            design::run(s, n, args)
        }
        "timeline.freeze" => utility::freeze(s, args),
        n if n.starts_with("inspect.") => analysis::run(s, n, args),
        "surface.ruled" | "surface.extend" | "surface.trim" | "surface.untrim" | "surface.fill" => {
            surface_edit::run(s, spec.name, args)
        }
        "surface.delete_face" => delete::surface_delete_faces(s, args),
        n if n.starts_with("surface.")
            || n == "model.loft"
            || n == "model.sweep"
            || n == "model.pipe" =>
        {
            surface::run(s, n, args)
        }
        n if n.starts_with("material.") => materials::run(s, n, args),
        "model.sphere" | "model.torus" | "model.coil" => generators::run(s, spec.name, args),
        "generate.lattice" => procedural::run(s, args),
        "generate.design" => generative::run(s, args),
        "generate.texture" => texture::run(s, args),
        "render.image" => render::run(s, args),
        n if n.starts_with("generate.") => generators::run(s, n, args),
        "model.deform" | "model.lattice" | "model.lattice_move" => deform::run(s, spec.name, args),
        "model.fillet" | "model.chamfer" => blend::run(s, spec.name, args),
        "model.align" => construct::align(s, args),
        "model.hole" => hole::run(s, args),
        n if n.starts_with("component.") || n.starts_with("assemble.") => assemble::run(s, n, args),
        "insert.canvas" | "insert.decal" => image::run(s, spec.name, args),
        n if n.starts_with("form.") => form::run(s, n, args),
        "model.base_feature" => derive::base_feature(s, args),
        "model.derive" => derive::derive(s, args),
        "model.boundary_fill" => derive::boundary_fill(s, args),
        "script.run" => utility::run_script(s, args),
        "model.thread" => face_edit::thread(s, args),
        "model.rib" | "model.web" => hole::thin(s, spec.name, args),
        "model.press_pull"
        | "model.offset_face"
        | "model.shell"
        | "model.draft"
        | "model.replace_face"
        | "model.split_face"
        | "model.silhouette_split"
        | "model.emboss" => face_edit::run(s, spec.name, args),
        n if n.starts_with("model.plane_")
            || n == "model.ucs"
            || n.starts_with("model.axis_")
            || n.starts_with("model.point_") =>
        {
            construct::run(s, n, args)
        }
        n if n.starts_with("simulate.") => simulate::run(s, n, args),
        "optimize.parameters" => optimize::run(s, args),
        "model.pattern_path" | "model.pattern_variable" => patterns::run(s, spec.name, args),
        "feature.visibility" => visibility::feature_visibility(s, args),
        "sketch.visibility" => visibility::sketch_visibility(s, args),
        "preferences.set" => visibility::preferences_set(s, args),
        "feature.delete" => {
            let id = feature_req(args, "id")?;
            not_frozen(s, id)?;
            s.document.delete_feature(id)?;
            if s.active_sketch == Some(id) {
                s.active_sketch = None;
            }
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "feature.move" => {
            not_frozen(s, feature_req(args, "id")?)?;
            s.document.move_feature(
                feature_req(args, "id")?,
                int_req(args, "index")?.max(0) as usize,
            )?;
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "feature.handles" => handles::run(s, args),
        "feature.edit" => {
            let id = feature_req(args, "id")?;
            not_frozen(s, id)?;
            let changes = req(args, "changes")?.clone();
            // Redefine Sketch Plane refuses a plane the sketch cannot
            // stand on (see `sketch_create::replane_before`).
            let replane = sketch_create::replane_before(s, id, &changes)?;
            let depth = s.document.undo_depth();
            edit_feature(s, id, &changes)?;
            let regen = s.regenerate();
            if let Some(was_failing) = replane {
                sketch_create::check_replane(s, id, was_failing, depth)?;
            }
            Ok(json!({"feature": feature_json(s, id, false), "regeneration": regen}))
        }
        // ----- sketch -----------------------------------------------
        "sketch.create" => {
            let plane = plane_of(s, get(args, "plane"))?;
            let id = s.document.add_sketch(plane);
            if let Some(n) = str_opt(args, "name")? {
                s.document.rename_feature(id, n)?;
            }
            s.active_sketch = Some(id);
            s.selection.clear();
            let regen = s.regenerate();
            Ok(json!({"sketch": id.0, "regeneration": regen}))
        }
        "sketch.activate" => {
            let id = feature_req(args, "id")?;
            s.document.sketch(id)?;
            s.active_sketch = Some(id);
            s.selection.clear();
            s.revision += 1;
            Ok(json!({"sketch": id.0}))
        }
        "sketch.finish" => {
            let was = s.active_sketch.take();
            s.selection.sketch_entities.clear();
            s.selection.sketch_constraints.clear();
            s.revision += 1;
            Ok(json!({"sketch": was.map(|f| f.0)}))
        }
        "sketch.line" | "sketch.rectangle" | "sketch.circle" | "sketch.arc" | "sketch.polygon"
        | "sketch.spline" | "sketch.slot" | "sketch.ellipse" | "sketch.conic" | "sketch.point"
        | "sketch.polyline" => sketch_create::execute(s, spec.name, args),
        "sketch.constrain" => dimensions::constrain(s, args),
        "sketch.set_dimension" => dimensions::set_dimension(s, args),
        "sketch.rename_dimension" => dimensions::rename_dimension(s, args),
        "sketch.delete" => {
            let id = s.sketch_target(feature_opt(args, "sketch")?)?;
            let mut ents: Vec<u32> = ids_opt(args, "entities")?;
            let mut cons: Vec<u32> = ids_opt(args, "constraints")?;
            let free: Vec<ConstraintId> = ids_opt(args, "free")?
                .into_iter()
                .map(ConstraintId)
                .collect();
            let mut texts: Vec<u32> = ids_opt(args, "texts")?;
            let explicit =
                !(ents.is_empty() && cons.is_empty() && texts.is_empty() && free.is_empty());
            if explicit {
                // What is named must exist: a stale or mistyped id is an
                // error, not a silent undo step that changes nothing.
                let sk = &s.document.sketch(id)?.sketch;
                if let Some(e) = ents
                    .iter()
                    .find(|e| !sk.entities.contains_key(&EntityId(**e)))
                {
                    return Err(ApiError::InvalidParam(format!(
                        "entity {e} does not exist in the sketch"
                    )));
                }
                if let Some(c) = cons
                    .iter()
                    .chain(free.iter().map(|c| &c.0))
                    .find(|c| !sk.constraints.contains_key(&ConstraintId(**c)))
                {
                    return Err(ApiError::InvalidParam(format!(
                        "constraint {c} does not exist in the sketch"
                    )));
                }
                if let Some(t) = texts
                    .iter()
                    .find(|t| !sk.texts.contains_key(&cad_sketch::TextId(**t)))
                {
                    return Err(ApiError::InvalidParam(format!(
                        "text {t} does not exist in the sketch"
                    )));
                }
            }
            if !explicit {
                texts = s.selected_texts().iter().map(|t| t.0).collect();
                ents = s.selection.sketch_entities.iter().map(|e| e.0).collect();
                cons = s.selection.sketch_constraints.iter().map(|c| c.0).collect();
                // A text picked as a unit goes (with its frame); the path it
                // is set on stays.
                let paths: Vec<u32> = sketch_text::existing_texts(s, id, &texts)
                    .iter()
                    .filter_map(
                        |t| match &s.document.sketch(id).ok()?.sketch.texts[t].placement {
                            cad_sketch::TextPlacement::Path { curve, .. } => Some(curve.0),
                            cad_sketch::TextPlacement::Frame { .. } => None,
                        },
                    )
                    .collect();
                ents.retain(|e| !paths.contains(e));
                if ents.is_empty() && cons.is_empty() && texts.is_empty() {
                    return Err(ApiError::InvalidParam(
                        "nothing to delete: name 'entities', 'constraints' or 'texts', or \
                         select them"
                            .into(),
                    ));
                }
            }
            if cons.is_empty()
                && texts.is_empty()
                && free.is_empty()
                && ents
                    .iter()
                    .all(|e| EntityId(*e) == cad_sketch::Sketch::ORIGIN)
            {
                return Err(ApiError::InvalidParam(
                    "the origin point of a sketch cannot be deleted".into(),
                ));
            }
            {
                let sk = &s.document.sketch(id)?.sketch;
                if let Some(c) = free.iter().find(|c| {
                    !matches!(
                        sk.constraints.get(*c).map(|c| &c.kind),
                        Some(ConstraintKind::Offset(..))
                    )
                }) {
                    return Err(ApiError::InvalidParam(format!(
                        "constraint {} is not an offset",
                        c.0
                    )));
                }
            }
            // Deleting an offset constraint breaks the link: the constraints
            // that tie the offset curves to their originals (parallel,
            // concentric, a rounded corner's centre on the vertex) go with
            // it, so the curves no longer follow the originals.
            let links: Vec<u32> = {
                let sk = &s.document.sketch(id)?.sketch;
                let mut l: Vec<u32> = cons
                    .iter()
                    .flat_map(|c| cad_sketch::modify::offset_links(sk, ConstraintId(*c)))
                    .map(|c| c.0)
                    .filter(|c| !cons.contains(c))
                    .collect();
                l.sort_unstable();
                l.dedup();
                l
            };
            cons.extend(links.iter().copied());
            let texts = sketch_text::existing_texts(s, id, &texts);
            let before = sketch_text::bindings(s, id);
            s.document.edit_sketch_feature(id, |sf| {
                for c in &free {
                    if let Some(c) = sf.sketch.constraints.get_mut(c) {
                        c.driven = true;
                    }
                }
                sf.dimension_expressions.retain(|(c, _)| !free.contains(c));
                let sk = &mut sf.sketch;
                for c in &cons {
                    sk.remove_constraint(ConstraintId(*c));
                }
                sketch_text::remove_texts(sk, &texts);
                for e in &ents {
                    sk.remove_entity(EntityId(*e));
                }
            })?;
            let released = sketch_text::release_dead(s, id, &before);
            s.selection.sketch_entities.clear();
            s.selection.sketch_constraints.clear();
            s.selection.sketch_texts.clear();
            Ok(
                json!({"removed_parameters": released, "unlinked": links, "regeneration": s.regenerate()}),
            )
        }
        "sketch.construction" => {
            let id = s.sketch_target(feature_opt(args, "sketch")?)?;
            let ents: Vec<u32> = ids_req(args, "entities")?;
            let flag = bool_opt(args, "construction", true)?;
            s.document.edit_sketch(id, |sk| {
                for e in &ents {
                    sk.set_construction(EntityId(*e), flag);
                }
            })?;
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "sketch.centerline" => {
            let id = s.sketch_target(feature_opt(args, "sketch")?)?;
            let ents: Vec<u32> = ids_req(args, "entities")?;
            let flag = bool_opt(args, "centerline", true)?;
            let sk = &s
                .document
                .sketch(id)
                .map_err(|e| ApiError::Failed(e.to_string()))?
                .sketch;
            if flag
                && let Some(bad) = ents.iter().find(|e| {
                    !matches!(
                        sk.entities.get(&EntityId(**e)),
                        Some(cad_sketch::Entity::Line { .. })
                    )
                })
            {
                return Err(ApiError::InvalidParam(format!(
                    "only lines can be centerlines (entity {bad} is not a line)"
                )));
            }
            s.document.edit_sketch(id, |sk| {
                for e in &ents {
                    sk.set_centerline(EntityId(*e), flag);
                }
            })?;
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "sketch.conic_rho" => {
            let id = s.sketch_target(feature_opt(args, "sketch")?)?;
            let e = EntityId(int_req(args, "entity")? as u32);
            let rho = f64_req(args, "rho")?;
            if !(rho > 0.0 && rho < 1.0) {
                return Err(ApiError::InvalidParam(
                    "rho must be between 0 and 1 (0.5 is a parabola)".into(),
                ));
            }
            let sk = &s.document.sketch(id)?.sketch;
            if !matches!(sk.entities.get(&e), Some(Entity::Conic { .. })) {
                return Err(ApiError::InvalidParam(format!(
                    "entity {} is not a conic",
                    e.0
                )));
            }
            s.document.edit_sketch(id, |sk| {
                if let Some(Entity::Conic { rho: r, .. }) = sk.entities.get_mut(&e) {
                    *r = rho;
                }
            })?;
            Ok(json!({"regeneration": s.regenerate()}))
        }
        "sketch.move_point" => {
            let id = s.sketch_target(feature_opt(args, "sketch")?)?;
            let pt = EntityId(int_req(args, "point")? as u32);
            let to = vec2_req(args, "to")?;
            if s.document.sketch(id)?.sketch.point(pt).is_err() {
                return Err(ApiError::InvalidParam(format!(
                    "entity {} is not a point of the sketch",
                    pt.0
                )));
            }
            let solved_before = s.document.solved_sketch(id).cloned();
            let solvable = solved_before
                .as_ref()
                .is_none_or(|x| x.solve.status == cad_sketch::SolveStatus::Ok);
            let depth = s.document.undo_depth();
            let result = s
                .document
                .edit_sketch(id, |sk| cad_sketch::solve_with_drag(sk, pt, to))?;
            if solvable && result.status != cad_sketch::SolveStatus::Ok {
                // As a drag in the application: where the constraints cannot
                // follow, nothing moves.
                s.document.rollback_to(depth);
                s.regenerate();
                return Err(ApiError::State(format!(
                    "the constraints cannot follow point {} to [{}, {}] ({:?}); nothing moved",
                    pt.0, to.x, to.y, result.status
                )));
            }
            let regen = s.regenerate();
            // A drag that moved nothing (a fixed, projected or fully
            // constrained point, or one already at the target) leaves no
            // undo step either, as in the application.
            let tol = s.document.tol().linear;
            if let (Some(before), Some(after)) = (&solved_before, s.document.solved_sketch(id))
                && !sketch_moved(&before.sketch, &after.sketch, tol)
            {
                s.document.rollback_to(depth);
                s.regenerate();
                let why = if before.sketch.point(pt).is_ok_and(|p| p.distance(to) <= tol) {
                    "it is there already"
                } else {
                    "its constraints hold it (fixed, projected or fully constrained geometry)"
                };
                return Err(ApiError::State(format!(
                    "point {} did not move to [{}, {}]: {why}; nothing changed",
                    pt.0, to.x, to.y
                )));
            }
            Ok(
                json!({"status": format!("{:?}", result.status), "dof": result.dof, "regeneration": regen}),
            )
        }
        "sketch.info" => {
            let id = s.sketch_target(feature_opt(args, "sketch")?)?;
            sketch_info(s, id)
        }
        // ----- modelling --------------------------------------------
        "model.extrude" => {
            // Planar faces as profiles: `faces`, else the selected
            // faces when no sketch is named, active or selected.
            let faces = extrude_faces(s, args, None)?;
            let sketch = match s.sketch_target(feature_opt(args, "sketch")?) {
                Ok(sk) => Some(sk),
                Err(_) if !faces.is_empty() => None,
                Err(e) => return Err(e),
            };
            let distance = expr_req(args, "distance")?;
            let direction = direction_of(args, "direction")?;
            // A face of a body grows its body (Join); a sketch's
            // profiles make a new body unless told otherwise.
            let default_op = if sketch.is_none() {
                Operation::Join
            } else {
                Operation::NewBody
            };
            let operation = operation_of(args, "operation", default_op)?;
            let profiles = profiles_of(args)?;
            let targets: Vec<BodyRef> = bodies_opt(args, "targets")?
                .into_iter()
                .map(BodyRef)
                .collect();
            let id = match sketch {
                Some(sk) => s
                    .document
                    .add_extrude(sk, profiles, &distance, direction, operation),
                None => s
                    .document
                    .add_face_extrude(faces.clone(), &distance, direction, operation),
            };
            if sketch.is_some() && !faces.is_empty() {
                s.document.edit_feature(id, |f| {
                    if let FeatureKind::Extrude(e) = &mut f.kind {
                        e.faces = faces.clone();
                    }
                })?;
            }
            let Some(sketch) = sketch else {
                if !targets.is_empty() {
                    s.document.edit_feature(id, |f| {
                        if let FeatureKind::Extrude(e) = &mut f.kind {
                            e.targets = targets;
                        }
                    })?;
                }
                return finish_feature(s, id);
            };
            if !targets.is_empty() {
                s.document.edit_feature(id, |f| {
                    if let FeatureKind::Extrude(e) = &mut f.kind {
                        e.targets = targets;
                    }
                })?;
            }
            s.active_sketch = None;
            // A feature that failed leaves its sketch showing.
            finish_feature(s, id).map(|mut done| {
                visibility::auto_hide_sketch(s, sketch, id, &mut done);
                done
            })
        }
        "model.revolve" => {
            let sketch = s.sketch_target(feature_opt(args, "sketch")?)?;
            let axis_origin = vec2_req(args, "axis_origin")?;
            let axis_dir = vec2_req(args, "axis_dir")?;
            let angle = angle_expr(args, "angle", "360")?;
            let operation = operation_of(args, "operation", Operation::NewBody)?;
            let profiles = profiles_of(args)?;
            let targets: Vec<BodyRef> = bodies_opt(args, "targets")?
                .into_iter()
                .map(BodyRef)
                .collect();
            let id =
                s.document
                    .add_revolve(sketch, profiles, axis_origin, axis_dir, &angle, operation);
            if !targets.is_empty() {
                s.document.edit_feature(id, |f| {
                    if let FeatureKind::Revolve(r) = &mut f.kind {
                        r.targets = targets;
                    }
                })?;
            }
            s.active_sketch = None;
            // A feature that failed leaves its sketch showing.
            finish_feature(s, id).map(|mut done| {
                visibility::auto_hide_sketch(s, sketch, id, &mut done);
                done
            })
        }
        "model.combine" => {
            let target = body_req(args, "target")?;
            let tools: Vec<BodyRef> = bodies_req(args, "tools")?
                .into_iter()
                .map(BodyRef)
                .collect();
            combine_bodies_check(s, target, &tools)?;
            let operation = combine_operation(args)?.unwrap_or(Operation::Join);
            let keep = bool_opt(args, "keep_tools", false)?;
            let id = s
                .document
                .add_boolean(BodyRef(target), tools, operation, keep);
            finish_feature(s, id)
        }
        n if n.starts_with("mesh.") => mesh::run(s, n, args),
        "model.box" => {
            let corner = vec3_req(args, "corner")?;
            let size_v = req(args, "size")?;
            let size_a = size_v
                .as_array()
                .filter(|a| a.len() >= 3)
                .ok_or_else(|| ApiError::InvalidParam("'size' must be [x, y, z]".into()))?;
            let size = [
                expr_of(&size_a[0], "size")?,
                expr_of(&size_a[1], "size")?,
                expr_of(&size_a[2], "size")?,
            ];
            let id = s
                .document
                .add_primitive(PrimitiveFeature::Box { corner, size });
            finish_feature(s, id)
        }
        "model.cylinder" => {
            let base = vec3_req(args, "base")?;
            let axis = vec3_opt(args, "axis")?.unwrap_or(Vec3::Z);
            let id = s.document.add_primitive(PrimitiveFeature::Cylinder {
                base,
                axis,
                radius: expr_req(args, "radius")?,
                height: expr_req(args, "height")?,
            });
            finish_feature(s, id)
        }
        "model.move" => {
            let bodies: Vec<BodyRef> = bodies_or_selection(s, args, "bodies")?
                .into_iter()
                .map(BodyRef)
                .collect();
            let id = s.document.add_transform(TransformFeature::Move {
                bodies,
                translation: vec3_opt(args, "translation")?.unwrap_or(Vec3::ZERO),
                axis_origin: vec3_opt(args, "axis_origin")?.unwrap_or(Vec3::ZERO),
                axis: vec3_opt(args, "axis")?.unwrap_or(Vec3::Z),
                angle: angle_expr(args, "angle", "0")?,
                copy: bool_opt(args, "copy", false)?,
            });
            finish_feature(s, id)
        }
        "model.scale" => {
            let ids = bodies_or_selection(s, args, "bodies")?;
            // The point that stays put: given, else the middle of the
            // bodies (they grow or shrink in place).
            let point = match vec3_opt(args, "point")? {
                Some(p) => p,
                None => {
                    let mut bb = cad_math::Aabb3::EMPTY;
                    for b in &ids {
                        if let Some(body) = s.document.body(*b) {
                            bb.add_box(&body.bbox());
                        }
                    }
                    if bb.is_empty() {
                        Vec3::ZERO
                    } else {
                        bb.center()
                    }
                }
            };
            let id = s.document.add_transform(TransformFeature::Scale {
                bodies: ids.into_iter().map(BodyRef).collect(),
                point,
                factor: expr_opt(args, "factor")?.unwrap_or_else(|| "1".into()),
            });
            finish_feature(s, id)
        }
        "model.split_body" => {
            let body = bodies_or_selection(s, args, "body")?[0];
            // A line instead of a plane: the cut goes through it at 'angle'.
            let line = get(args, "line")
                .map(|v| construct::geom_of(s, v))
                .transpose()?;
            let plane = match (get(args, "plane"), &line) {
                (_, Some(_)) => PlaneRef::XY,
                (Some(v), None) => plane_of(s, Some(v))?,
                (None, None) => match s.selection.faces.first().copied() {
                    Some(f) => plane_of(
                        s,
                        Some(&json!(format!(
                            "{}/{}",
                            body_id_to_string(f.body),
                            name_to_string(f.name)
                        ))),
                    )?,
                    None => {
                        let picked = s.selection.features.iter().copied().find(|f| {
                            matches!(
                                s.document.feature(*f).map(|f| &f.kind),
                                Some(FeatureKind::Plane(_))
                            )
                        });
                        match picked {
                            Some(f) => PlaneRef::Plane(f),
                            None => {
                                return Err(ApiError::InvalidParam(
                                    "select a splitting plane or planar face (or pass 'plane')"
                                        .into(),
                                ));
                            }
                        }
                    }
                },
            };
            let id = s.document.add_transform(TransformFeature::Split {
                body: BodyRef(body),
                plane,
                line,
                offset: split_value(args, "offset")?.flatten(),
                angle: split_value(args, "angle")?.flatten(),
            });
            finish_feature(s, id)
        }
        "model.mirror" => {
            let bodies: Vec<BodyRef> = bodies_or_selection(s, args, "bodies")?
                .into_iter()
                .map(BodyRef)
                .collect();
            let plane = match get(args, "plane") {
                Some(v) => plane_of(s, Some(v))?,
                None => PlaneRef::YZ,
            };
            let id = s.document.add_transform(TransformFeature::Mirror {
                bodies,
                plane,
                join: bool_opt(args, "join", false)?,
            });
            finish_feature(s, id)
        }
        "model.pattern_linear" => {
            let bodies: Vec<BodyRef> = bodies_or_selection(s, args, "bodies")?
                .into_iter()
                .map(BodyRef)
                .collect();
            let id = s.document.add_transform(TransformFeature::PatternLinear {
                bodies,
                direction: vec3_req(args, "direction")?,
                spacing: expr_req(args, "spacing")?,
                count: expr_req(args, "count")?,
                join: bool_opt(args, "join", false)?,
            });
            finish_feature(s, id)
        }
        "model.pattern_circular" => {
            let bodies: Vec<BodyRef> = bodies_or_selection(s, args, "bodies")?
                .into_iter()
                .map(BodyRef)
                .collect();
            let id = s.document.add_transform(TransformFeature::PatternCircular {
                bodies,
                axis_origin: vec3_opt(args, "axis_origin")?.unwrap_or(Vec3::ZERO),
                axis: vec3_opt(args, "axis")?.unwrap_or(Vec3::Z),
                count: expr_req(args, "count")?,
                total_angle: angle_expr(args, "total_angle", "360")?,
                join: bool_opt(args, "join", false)?,
            });
            finish_feature(s, id)
        }
        // ----- bodies -----------------------------------------------
        "body.list" => {
            let ids: Vec<(BodyId, std::sync::Arc<Body>)> = s
                .document
                .bodies()
                .iter()
                .map(|(k, v)| (*k, v.clone()))
                .collect();
            Ok(
                json!({"bodies": ids.iter().map(|(id, b)| body_summary(s, *id, b, true)).collect::<Vec<_>>()}),
            )
        }
        "body.info" => {
            let id = body_req(args, "body")?;
            let body = s.document.body(id).cloned().ok_or_else(|| {
                ApiError::State(format!("body {} does not exist", body_id_to_string(id)))
            })?;
            let mut v = body_summary(s, id, &body, true);
            let issues = cad_brep::validate::validate_solid(&body);
            v["validation_issues"] =
                json!(issues.iter().map(|i| i.message(&body)).collect::<Vec<_>>());
            let (chi, shells) = cad_brep::validate::euler_characteristic(&body);
            v["euler_characteristic"] = json!(chi);
            v["shells"] = json!(shells);
            v["surface_kinds"] = json!(
                body.faces
                    .iter()
                    .map(|(_, f)| format!("{:?}", f.surface.kind()))
                    .fold(
                        std::collections::BTreeMap::<String, usize>::new(),
                        |mut m, k| {
                            *m.entry(k).or_default() += 1;
                            m
                        }
                    )
            );
            Ok(v)
        }
        "body.faces" => {
            let id = body_req(args, "body")?;
            let body = s.document.body(id).cloned().ok_or_else(|| {
                ApiError::State(format!("body {} does not exist", body_id_to_string(id)))
            })?;
            let (mesh, cache) = tessellate_with_cache(&body, &cad_geom::TessTol::coarse());
            let mut faces = Vec::new();
            for (fid, f) in body.faces.iter() {
                let uv = cache
                    .faces
                    .get(&fid)
                    .map(|l| l.outer_bbox().center())
                    .unwrap_or(Vec2::ZERO);
                let (pt, n) = face_point_normal(&body, fid);
                let area: f64 = mesh
                    .faces
                    .iter()
                    .filter(|m| m.face == Some(fid))
                    .map(|m| {
                        (0..m.indices.len() / 3)
                            .map(|t| {
                                cad_math::tri::tri_area(
                                    m.positions[m.indices[3 * t] as usize],
                                    m.positions[m.indices[3 * t + 1] as usize],
                                    m.positions[m.indices[3 * t + 2] as usize],
                                )
                            })
                            .sum::<f64>()
                    })
                    .sum();
                let mut fj = json!({
                    "name": name_to_string(f.name),
                    "surface": format!("{:?}", f.surface.kind()),
                    "point": v3(pt),
                    "normal": v3(n),
                    "area": round6(area),
                    "loops": f.loops.len(),
                    "uv_center": v2(uv),
                });
                match &f.surface {
                    Surface::Plane(p) => {
                        fj["planar"] = json!(true);
                        fj["origin"] = v3(p.frame.origin);
                    }
                    Surface::Cylinder(c) => {
                        fj["radius"] = json!(round6(c.radius));
                        fj["axis"] = v3(c.frame.z);
                        fj["axis_point"] = v3(c.frame.origin);
                    }
                    Surface::Cone(c) => {
                        fj["radius"] = json!(round6(c.radius));
                        fj["half_angle_deg"] = json!(round6(c.half_angle.to_degrees()));
                        fj["axis"] = v3(c.frame.z);
                    }
                    Surface::Sphere(sp) => {
                        fj["radius"] = json!(round6(sp.radius));
                        fj["center"] = v3(sp.frame.origin);
                    }
                    Surface::Torus(t) => {
                        fj["major_radius"] = json!(round6(t.major));
                        fj["minor_radius"] = json!(round6(t.minor));
                        fj["axis"] = v3(t.frame.z);
                    }
                    Surface::BSpline(_) => {}
                }
                faces.push(fj);
            }
            Ok(json!({"body": body_id_to_string(id), "faces": faces}))
        }
        "body.rename" => {
            let id = body_req(args, "body")?;
            s.document.rename_body(id, str_req(args, "name")?);
            s.revision += 1;
            Ok(json!({"ok": true}))
        }
        "body.visibility" => {
            let id = body_req(args, "body")?;
            let visible = bool_opt(args, "visible", true)?;
            s.document.set_body_hidden(id, !visible);
            s.revision += 1;
            Ok(json!({"ok": true}))
        }
        "body.delete" => {
            let id = body_req(args, "body")?;
            if s.document.body(id).is_none() {
                return Err(ApiError::State(format!(
                    "body {} does not exist",
                    body_id_to_string(id)
                )));
            }
            // A cut with no tools consumes the target.
            let name = format!("Remove {}", s.body_name(id));
            let fid = s
                .document
                .add_boolean(BodyRef(id), vec![], Operation::Cut, false);
            s.document.edit_feature(fid, |f| f.name = name)?;
            finish_feature(s, fid)
        }
        // ----- io ---------------------------------------------------
        "io.import" => {
            let path = PathBuf::from(str_req(args, "path")?);
            let as_solid = bool_opt(args, "as_solid", false)?;
            let tol = s.document.tol();
            let result = cad_io::import_file(&path, tol)?;
            let mut bodies: Vec<Body> = result.bodies.iter().map(|b| b.body.clone()).collect();
            let mut names: Vec<String> = result.bodies.iter().map(|b| b.name.clone()).collect();
            let mut meshes_skipped = 0;
            let mut meshes: Vec<(String, cad_mesh::Mesh)> = Vec::new();
            for m in &result.meshes {
                if as_solid {
                    match m.mesh.to_body(0, tol) {
                        Ok(b) => {
                            bodies.push(b);
                            names.push(m.name.clone());
                        }
                        Err(e) => {
                            s.log(format!("mesh '{}' could not be converted: {e}", m.name));
                            meshes_skipped += 1;
                        }
                    }
                } else if m.mesh.triangle_count() == 0 {
                    meshes_skipped += 1;
                } else {
                    meshes.push((m.name.clone(), mesh_body_of(&m.mesh)));
                }
            }
            names.extend(meshes.iter().map(|(n, _)| n.clone()));
            for w in &result.warnings {
                s.log(format!("import: {w}"));
            }
            if bodies.is_empty() && meshes.is_empty() {
                return Err(ApiError::Failed(format!(
                    "no bodies could be imported from {}",
                    path.display()
                )));
            }
            let id = s
                .document
                .add_import(&path.display().to_string(), bodies, meshes);
            for (i, n) in names.iter().enumerate() {
                s.document.rename_body(BodyId::new(id, i as u32), n);
            }
            let mut v = finish_feature(s, id)?;
            v["warnings"] = json!(result.warnings);
            v["meshes_skipped"] = json!(meshes_skipped);
            Ok(v)
        }
        "io.export" => export::run(s, args),
        // ----- selection --------------------------------------------
        "select.set"
        | "select.all"
        | "select.invert"
        | "select.clear"
        | "select.get"
        | "select.chain"
        | "select.loop"
        | "select.tangent_faces"
        | "select.feature_faces"
        | "select.body_faces" => select::run(s, spec.name, args),
        "sketch.fillet"
        | "sketch.trim"
        | "sketch.extend"
        | "sketch.break"
        | "sketch.offset"
        | "sketch.mirror"
        | "sketch.pattern_rectangular"
        | "sketch.pattern_circular"
        | "sketch.pattern_edit" => sketch_modify::run(s, spec.name, args),
        "sketch.chamfer" | "sketch.scale" | "sketch.move" | "sketch.blend" => {
            sketch_modify::run(s, spec.name, args)
        }
        "sketch.spline_close"
        | "sketch.spline_insert_point"
        | "sketch.spline_handle"
        | "sketch.spline_degree"
        | "sketch.spline_convert"
        | "sketch.spline_curvature_handle" => sketch_modify::run(s, spec.name, args),
        "edit.copy" | "edit.cut" | "edit.paste" | "edit.clipboard" => edit::run(s, spec.name, args),
        "edit.delete" => delete::run(s, args),
        "sketch.project" | "sketch.intersect" | "sketch.include" | "sketch.break_link"
        | "body.edges" => sketch_project::run(s, spec.name, args),
        "sketch.auto_constrain" | "sketch.auto_dimension" => sketch_auto::run(s, spec.name, args),
        "sketch.inspect_drawing" | "sketch.import_drawing" => {
            import_drawing::run(s, spec.name, args)
        }
        "sketch.text" | "sketch.text_edit" | "sketch.text_explode" => {
            sketch_text::run(s, spec.name, args)
        }
        n if n.starts_with("library.") => library::run(s, n, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    };
    if r.is_ok() {
        if spec.name == "feature.edit" {
            if let (Ok(id), Some(changes)) = (feature_req(args, "id"), args.get("changes"))
                && let Some((body, split)) = naming::requested(changes)
            {
                naming::name_bodies(s, id, body.as_deref(), split.as_deref());
            }
        } else if let Some(before) = before {
            let new: Vec<FeatureId> = s
                .document
                .features()
                .iter()
                .map(|f| f.id)
                .filter(|f| !before.contains(f))
                .collect();
            naming::after_command(s, &new, args);
        }
    }
    if !s.defer_direct_capture
        && !s.document.modeling_mode().is_parametric()
        && !matches!(
            spec.name,
            "document.undo"
                | "document.redo"
                | "document.modeling_mode"
                | "document.capture_direct"
        )
        && s.document.undo_depth() > undo_depth
    {
        if r.is_ok() && s.document.has_pending_direct_edits() {
            match s.document.capture_direct_edits() {
                Ok(true) => {
                    s.regenerate();
                    s.selection
                        .features
                        .retain(|f| s.document.feature(*f).is_some());
                    if let Ok(value) = &mut r
                        && let Some(id) = value["feature"]["id"].as_u64()
                        && s.document.feature(FeatureId(id as u32)).is_none()
                        && let Some(base) = s.document.modeling_mode().base()
                    {
                        let operation = value["feature"].clone();
                        value["feature"] = feature_json(s, base, false);
                        value["feature"]["created"] = operation["created"].clone();
                        value["operation"] = operation;
                        value["direct_edit"] = json!(true);
                    }
                }
                Ok(false) => {}
                Err(e) => r = Err(e.into()),
            }
        }
        if r.is_err() {
            s.document.rollback_to(undo_depth);
            s.regenerate();
        }
    }
    // A command is one undo step however many edits it made.
    s.document.collapse_undo(undo_depth);
    if let Err(e) = &r {
        s.log(format!("{}: {e}", spec.name));
    }
    r
}

/// An optional offset or angle of a split: absent → `None`; null, empty
/// or zero → `Some(None)` (no offset or angle); else the expression.
pub(super) fn split_value(args: &Value, key: &str) -> ApiResult<Option<Option<String>>> {
    match get(args, key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(t)) if t.trim().is_empty() => Ok(Some(None)),
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => Ok(Some(None)),
        Some(v) => Ok(Some(Some(expr_of(v, key)?))),
    }
}

/// Refuses to change a feature above the freeze bar.
fn not_frozen(s: &Session, id: FeatureId) -> ApiResult<()> {
    if s.document.is_frozen(id) {
        let name = s
            .document
            .feature(id)
            .map_or("the feature", |f| f.name.as_str());
        return Err(ApiError::State(format!(
            "{name} is frozen (above the freeze bar): move the bar below it first \
             (timeline.freeze)"
        )));
    }
    Ok(())
}

fn finish_feature(s: &mut Session, id: FeatureId) -> ApiResult<Value> {
    let regen = s.regenerate();
    let status = s.document.status(id);
    let fj = feature_json(s, id, false);
    let created: Vec<BodyId> = s
        .document
        .result(id)
        .map(|r| r.created.iter().map(|(b, _)| *b).collect())
        .unwrap_or_default();
    if !created.is_empty() {
        s.selection.clear();
        s.selection.bodies = created;
    }
    if status == FeatureStatus::Error {
        let msg = s
            .document
            .result(id)
            .and_then(|r| r.messages.first().cloned())
            .unwrap_or_default();
        return Err(ApiError::Failed(format!(
            "{} failed: {msg} (feature {} kept in the timeline; edit or delete it)",
            fj["name"].as_str().unwrap_or("feature"),
            id.0
        )));
    }
    Ok(json!({"feature": fj, "regeneration": regen}))
}

fn selection_json(s: &Session) -> Value {
    json!({
        "bodies": s.selection.bodies.iter().map(|b| body_id_to_string(*b)).collect::<Vec<_>>(),
        "features": s.selection.features.iter().map(|f| f.0).collect::<Vec<_>>(),
        "faces": s.selection.faces.iter().map(|f| format!("{}/{}", body_id_to_string(f.body), name_to_string(f.name))).collect::<Vec<_>>(),
        "edges": s.selection.edges.iter().map(|e| format!("{}/{}", body_id_to_string(e.body), name_to_string(e.name))).collect::<Vec<_>>(),
        "sketch_entities": s.selection.sketch_entities.iter().map(|e| e.0).collect::<Vec<_>>(),
        "sketch_texts": s.selected_texts().iter().map(|t| t.0).collect::<Vec<_>>(),
        "sketch_profiles": s.selection.sketch_profiles.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
        "active_sketch": s.active_sketch.map(|f| f.0),
        "summary": s.selection.summary(),
    })
}

fn document_info(s: &Session) -> Value {
    let doc = &s.document;
    let features: Vec<Value> = doc
        .features()
        .iter()
        .map(|f| feature_json(s, f.id, false))
        .collect();
    let bodies: Vec<Value> = doc
        .bodies()
        .iter()
        .map(|(id, b)| body_summary(s, *id, b, false))
        .collect();
    let problems: Vec<Value> = doc
        .features()
        .iter()
        .filter_map(|f| doc.result(f.id).filter(|r| !r.messages.is_empty()).map(|r| json!({"feature": f.id.0, "name": f.name, "status": status_str(r.status), "messages": r.messages})))
        .collect();
    json!({
        "library": library::design_json(s),
        "name": doc.name(),
        "modeling_mode": doc.modeling_mode().name(),
        "settings": doc.settings(),
        "path": s.path.as_ref().map(|p| p.display().to_string()),
        "revision": s.revision,
        "features": features,
        "bodies": bodies,
        "parameters": dimensions::parameter_list(s)["parameters"],
        "selection": selection_json(s),
        "active_sketch": s.active_sketch.map(|f| f.0),
        "rollback": doc.rollback(),
        "preferences": visibility::preferences_json(s),
        "problems": problems,
        "can_undo": doc.can_undo(),
        "can_redo": doc.can_redo(),
        "contexts": s.contexts().iter().map(|c| format!("{c:?}")).collect::<Vec<_>>(),
        "log": s.log.iter().rev().take(20).cloned().collect::<Vec<_>>(),
    })
}

/// Orientation of a distance or length dimension (spec 6.2: the cursor
/// position picks horizontal, vertical or aligned).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Orientation {
    Aligned,
    Horizontal,
    Vertical,
}

fn orientation_of(kind: &str, text: Option<&str>) -> ApiResult<Option<Orientation>> {
    let Some(t) = text else {
        return Ok(None);
    };
    let o = match t.trim().to_ascii_lowercase().as_str() {
        "aligned" => Orientation::Aligned,
        "horizontal" => Orientation::Horizontal,
        "vertical" => Orientation::Vertical,
        _ => {
            return Err(ApiError::InvalidParam(
                "'orientation' must be horizontal, vertical or aligned".into(),
            ));
        }
    };
    if !matches!(kind, "distance" | "length") {
        return Err(ApiError::InvalidParam(format!(
            "'orientation' applies to distance and length dimensions, not '{kind}'"
        )));
    }
    Ok(Some(o))
}

fn constraint_kind(
    s: &Session,
    sketch: FeatureId,
    kind: &str,
    e: &[EntityId],
    value: Option<&Value>,
    orientation: Option<&str>,
) -> ApiResult<(ConstraintKind, Option<String>)> {
    let orientation = orientation_of(kind, orientation)?;
    // Measure default values on the solved geometry (the definition keeps
    // the positions from before the last solve).
    let def = &s.document.sketch(sketch)?.sketch;
    let sk = s
        .document
        .solved_sketch(sketch)
        .map(|x| &x.sketch)
        .filter(|x| x.entities.len() == def.entities.len())
        .unwrap_or(def);
    for id in e {
        if !sk.entities.contains_key(id) {
            return Err(ApiError::InvalidParam(format!(
                "entity {} does not exist in the sketch",
                id.0
            )));
        }
    }
    let need = |n: usize| -> ApiResult<()> {
        if e.len() != n {
            Err(ApiError::InvalidParam(format!(
                "'{kind}' needs {n} entities, got {}",
                e.len()
            )))
        } else {
            Ok(())
        }
    };
    let is_point = |id: EntityId| matches!(sk.entities.get(&id), Some(Entity::Point { .. }));
    // Numeric value: expressions are stored on the feature and evaluated at
    // regeneration; a plain number is applied directly.
    let (num, expr): (Option<f64>, Option<String>) = match value {
        None => (None, None),
        Some(Value::Number(n)) => (n.as_f64(), None),
        Some(Value::String(t)) => {
            let t = t.trim();
            match t.parse::<f64>() {
                Ok(v) => (Some(v), None),
                Err(_) => (None, Some(t.to_string())),
            }
        }
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'value' must be a number or expression".into(),
            ));
        }
    };
    let dim = |default: f64| num.unwrap_or(default);
    // (The geometric kinds go through `cad_sketch::constraint_tools`, see
    // `dimensions::constrain`.)
    let ck = match kind {
        "distance" | "length" if orientation.is_some() => {
            let is_line = |id: EntityId| matches!(sk.entities.get(&id), Some(Entity::Line { .. }));
            // Two points, or the end points of one line.
            let (a, b, line) = match e {
                [a, b] if is_point(*a) && is_point(*b) => (*a, *b, None),
                [l] if is_line(*l) => match sk.endpoints(*l) {
                    Some((a, b)) => (a, b, Some(*l)),
                    None => unreachable!("a line has end points"),
                },
                _ => {
                    return Err(ApiError::InvalidParam(format!(
                        "'{kind}' with an orientation needs two points or one line"
                    )));
                }
            };
            let (pa, pb) = (
                sk.point(a).unwrap_or_default(),
                sk.point(b).unwrap_or_default(),
            );
            match orientation {
                Some(o @ (Orientation::Horizontal | Orientation::Vertical)) => {
                    let horizontal = o == Orientation::Horizontal;
                    let d = if horizontal { pb.x - pa.x } else { pb.y - pa.y };
                    // Dimension values are sizes: order the
                    // points so that the measured offset is positive.
                    let (a, b, d) = if d < 0.0 { (b, a, -d) } else { (a, b, d) };
                    if horizontal {
                        ConstraintKind::HorizontalDistance(a, b, dim(d))
                    } else {
                        ConstraintKind::VerticalDistance(a, b, dim(d))
                    }
                }
                _ => match line {
                    Some(l) => ConstraintKind::Length(l, dim(pa.distance(pb))),
                    None => ConstraintKind::Distance(a, b, dim(pa.distance(pb))),
                },
            }
        }
        "distance" => {
            need(2)?;
            let d = match (sk.point(e[0]), sk.point(e[1])) {
                (Ok(a), Ok(b)) => a.distance(b),
                _ => 10.0,
            };
            ConstraintKind::Distance(e[0], e[1], dim(d))
        }
        "point_line_distance" => {
            need(2)?;
            // Without a value the dimension keeps the geometry where it is.
            let measured = ConstraintKind::PointLineDistance(e[0], e[1], 10.0).measure(sk);
            ConstraintKind::PointLineDistance(e[0], e[1], dim(measured.unwrap_or(10.0)))
        }
        "linear_diameter" => {
            need(2)?;
            if !matches!(
                sk.entities.get(&e[1]),
                Some(cad_sketch::Entity::Line { .. })
            ) {
                return Err(ApiError::InvalidParam(
                    "a linear diameter takes a point and then a line (the centerline)".into(),
                ));
            }
            let measured = ConstraintKind::LinearDiameter(e[0], e[1], 10.0).measure(sk);
            ConstraintKind::LinearDiameter(e[0], e[1], dim(measured.unwrap_or(10.0)))
        }
        "horizontal_distance" => {
            need(2)?;
            let d = match (sk.point(e[0]), sk.point(e[1])) {
                (Ok(a), Ok(b)) => b.x - a.x,
                _ => 10.0,
            };
            ConstraintKind::HorizontalDistance(e[0], e[1], dim(d))
        }
        "vertical_distance" => {
            need(2)?;
            let d = match (sk.point(e[0]), sk.point(e[1])) {
                (Ok(a), Ok(b)) => b.y - a.y,
                _ => 10.0,
            };
            ConstraintKind::VerticalDistance(e[0], e[1], dim(d))
        }
        "length" => {
            need(1)?;
            let l = sk
                .endpoints(e[0])
                .and_then(|(a, b)| Some(sk.point(a).ok()?.distance(sk.point(b).ok()?)))
                .unwrap_or(10.0);
            ConstraintKind::Length(e[0], dim(l))
        }
        "angle" => {
            need(2)?;
            // Without a value: the angle between the lines as they are (of
            // the angles the constraint allows, the one nearest 90°).
            let measured = ConstraintKind::Angle(e[0], e[1], 90f64.to_radians())
                .measure(sk)
                .map(f64::to_degrees);
            ConstraintKind::Angle(e[0], e[1], dim(measured.unwrap_or(90.0)).to_radians())
        }
        "radius" => {
            need(1)?;
            let r = sk.radius(e[0]).unwrap_or(5.0);
            ConstraintKind::Radius(e[0], dim(r))
        }
        "diameter" => {
            need(1)?;
            let r = sk.radius(e[0]).unwrap_or(5.0);
            ConstraintKind::Diameter(e[0], dim(2.0 * r))
        }
        "concentric_distance" | "radial_distance" => {
            need(2)?;
            // radius(second) - radius(first), as the geometry has it.
            let (Ok(r0), Ok(r1)) = (sk.radius(e[0]), sk.radius(e[1])) else {
                return Err(ApiError::InvalidParam(
                    "'concentric_distance' needs two circles or arcs".into(),
                ));
            };
            ConstraintKind::ConcentricDistance(e[0], e[1], dim(r1 - r0))
        }
        other => {
            return Err(ApiError::InvalidParam(format!(
                "unknown constraint kind '{other}'"
            )));
        }
    };
    Ok((ck, expr))
}

/// Applies a JSON patch to a feature definition.
fn edit_feature(s: &mut Session, id: FeatureId, changes: &Value) -> ApiResult<()> {
    let obj = changes
        .as_object()
        .ok_or_else(|| ApiError::InvalidParam("'changes' must be an object".into()))?;
    let name = obj.get("name").and_then(Value::as_str).map(str::to_string);
    let suppressed = obj.get("suppressed").and_then(Value::as_bool);
    let distance = obj
        .get("distance")
        .map(|v| expr_of(v, "distance"))
        .transpose()?;
    let angle = obj.get("angle").map(|v| expr_of(v, "angle")).transpose()?;
    // Shell's direction (inside | outside) is its own.
    let shell = matches!(
        s.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::FaceEdit(_) | FeatureKind::SurfaceEdit(_))
    );
    // A pattern's direction is a vector, not normal / reverse / symmetric.
    let direction = if obj.contains_key("direction")
        && !shell
        && !obj.get("direction").is_some_and(Value::is_array)
    {
        Some(direction_of(changes, "direction")?)
    } else {
        None
    };
    let operation = if obj.contains_key("operation") {
        Some(operation_of(changes, "operation", Operation::NewBody)?)
    } else {
        None
    };
    // Combine (and Remove, a cut with no tools): its own operations, the
    // target and the tools ('targets' is the old key for the tools).
    let combine = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Boolean(b)) => {
            let removal = b.tools.is_empty() && b.operation == Operation::Cut;
            if removal
                && ["operation", "tools", "targets", "keep_tools", "target"]
                    .iter()
                    .any(|k| obj.contains_key(*k))
            {
                return Err(ApiError::InvalidParam(
                    "a Remove feature has nothing to change: delete it to bring the body back"
                        .into(),
                ));
            }
            let target = match obj.get("target") {
                Some(v) => parse_body_id(v)?,
                None => b.target.0,
            };
            let tools = match obj.get("tools").or_else(|| obj.get("targets")) {
                Some(v) => bodies_of(v)?.into_iter().map(BodyRef).collect(),
                None => b.tools.clone(),
            };
            if obj.contains_key("tools")
                || obj.contains_key("targets")
                || obj.contains_key("target")
            {
                if tools.is_empty() {
                    return Err(ApiError::InvalidParam(
                        "Combine needs at least one tool body ('tools')".into(),
                    ));
                }
                if tools.iter().any(|t| t.0 == target) {
                    return Err(ApiError::InvalidParam(
                        "a body cannot be its own tool: pick other bodies as 'tools'".into(),
                    ));
                }
                combine_edit_check(s, id, target, &tools)?;
            }
            Some((combine_operation(changes)?, BodyRef(target), tools))
        }
        _ => None,
    };
    let profiles = if obj.contains_key("profiles") {
        Some(profiles_of(changes)?)
    } else {
        None
    };
    let targets = if obj.contains_key("targets") {
        Some(
            bodies_opt(changes, "targets")?
                .into_iter()
                .map(BodyRef)
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };
    let sketch = feature_opt(changes, "sketch")?;
    let axis_origin2 = vec2_opt(changes, "axis_origin")?;
    let axis_dir2 = vec2_opt(changes, "axis_dir")?;
    // The 3D axis, axis point and direction of moves and patterns: for
    // those, anything but three numbers is refused (a revolve's axis point
    // is 2D, read above).
    let three_d = matches!(
        s.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::Transform(
            TransformFeature::Move { .. }
                | TransformFeature::PatternLinear { .. }
                | TransformFeature::PatternCircular { .. }
        ))
    );
    let vec3_change = |key: &str| -> ApiResult<Option<Vec3>> {
        match obj.get(key) {
            Some(v) if v.as_array().is_some_and(|a| a.len() == 3) => Ok(Some(vec3_of(v, key)?)),
            Some(_) if three_d => Err(ApiError::InvalidParam(format!(
                "'{key}' must be three numbers [x, y, z]"
            ))),
            _ => Ok(None),
        }
    };
    let axis3 = vec3_change("axis")?;
    let axis_origin3 = vec3_change("axis_origin")?;
    let direction3 = vec3_change("direction")?;
    // Move's Create Copy.
    let copy = match obj.get("copy") {
        None => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'copy' must be true or false".into(),
            ));
        }
    };
    let size = match obj.get("size") {
        // A fastener's ISO size is text (`generators::edit` reads it).
        Some(Value::String(_)) => None,
        Some(v) => {
            let a = v
                .as_array()
                .filter(|a| a.len() >= 3)
                .ok_or_else(|| ApiError::InvalidParam("'size' must be [x, y, z]".into()))?;
            Some([
                expr_of(&a[0], "size")?,
                expr_of(&a[1], "size")?,
                expr_of(&a[2], "size")?,
            ])
        }
        None => None,
    };
    let corner = vec3_opt(changes, "corner")?;
    let radius = obj
        .get("radius")
        .map(|v| expr_of(v, "radius"))
        .transpose()?;
    let height = obj
        .get("height")
        .map(|v| expr_of(v, "height"))
        .transpose()?;
    let spacing = obj
        .get("spacing")
        .map(|v| expr_of(v, "spacing"))
        .transpose()?;
    let count = obj.get("count").map(|v| expr_of(v, "count")).transpose()?;
    let total_angle = obj
        .get("total_angle")
        .map(|v| expr_of(v, "total_angle"))
        .transpose()?;
    let translation = vec3_opt(changes, "translation")?;
    let join = obj.get("join").and_then(Value::as_bool);
    let keep_tools = obj.get("keep_tools").and_then(Value::as_bool);
    let base = if obj.contains_key("base") {
        Some(plane_of(s, obj.get("base"))?)
    } else {
        None
    };
    // Trim and Split Face read their `plane` as geometry (a face reference
    // object too), in their own reference changes below.
    let geometry_plane = matches!(
        s.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::SurfaceEdit(_) | FeatureKind::FaceEdit(_))
    );
    let plane = if obj.contains_key("plane") && !geometry_plane {
        Some(plane_of(s, obj.get("plane"))?)
    } else {
        None
    };
    let factor = expr_opt(changes, "factor")?;
    // `point` is the centre of a Scale; on a Point at Vertex it is a
    // reference to a vertex or a location (read with the other inputs).
    let scale_point = if matches!(
        s.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::Transform(_))
    ) {
        vec3_opt(changes, "point")?
    } else {
        None
    };
    let construct_refs = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Plane(_) | FeatureKind::Axis(_) | FeatureKind::Point(_)) => {
            Some(construct::ref_changes(s, changes)?)
        }
        _ => None,
    };
    let align_from = get(changes, "from")
        .map(|v| construct::geom_of(s, v))
        .transpose()?;
    let align_to = get(changes, "to")
        .map(|v| construct::geom_of(s, v))
        .transpose()?;
    let align_flip = match get(changes, "flip") {
        Some(_) => Some(bool_opt(changes, "flip", false)?),
        None => None,
    };
    let face_edit_refs = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::FaceEdit(fe)) => Some(face_edit::ref_changes(
            s,
            changes,
            matches!(fe.kind, cad_doc::FaceEditKind::Silhouette { .. }),
        )?),
        _ => None,
    };
    let split_line = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Transform(TransformFeature::Split { .. })) => get(changes, "line")
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
        _ => None,
    };
    let joint_refs = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Joint(_)) => Some(assemble::joint_refs(s, changes)?),
        _ => None,
    };
    let image_target = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Image(_)) => image::ref_changes(s, changes)?,
        _ => None,
    };
    let surface_edit_refs = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::SurfaceEdit(_)) => Some(surface_edit::ref_changes(s, changes)?),
        _ => None,
    };
    // An extrude's planar faces, checked on the bodies before it.
    let extrude_faces_change = match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Extrude(_)) if obj.contains_key("faces") => {
            Some(extrude_faces(s, changes, Some(id))?)
        }
        _ => None,
    };
    // References the feature cannot use are refused before anything
    // changes, as its command refuses them, rather than leaving it failed.
    match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Surface(_)) => surface::check_edit(s, changes)?,
        Some(FeatureKind::Blend(_)) => blend::check_edit(s, id, changes)?,
        Some(FeatureKind::FaceEdit(fe)) => {
            if let Some(r) = &face_edit_refs {
                face_edit::check_refs(s, id, fe, r)?;
            }
        }
        Some(FeatureKind::SurfaceEdit(_)) => {
            if let Some(r) = &surface_edit_refs {
                surface_edit::check_refs(s, id, r)?;
            }
        }
        _ => {}
    }
    let previous_blend_size = s.document.result(id).and_then(|r| {
        r.metrics
            .iter()
            .find(|(k, _)| k == "blend_applied_size")
            .map(|(_, v)| *v)
    });
    let mut unknown: Vec<String> = Vec::new();
    s.document.edit_feature(id, |f| {
        if let Some(n) = name {
            f.name = n;
        }
        if let Some(sup) = suppressed {
            f.suppressed = sup;
        }
        match &mut f.kind {
            FeatureKind::Extrude(e) => {
                if let Some(d) = distance {
                    e.distance = d;
                }
                if let Some(d) = direction {
                    e.direction = d;
                }
                if let Some(o) = operation {
                    e.operation = o;
                }
                if let Some(pr) = profiles {
                    e.profiles = pr;
                }
                if let Some(t) = targets {
                    e.targets = t;
                }
                // `sketch: 0` leaves only the faces.
                if let Some(sk) = sketch {
                    e.sketch = sk;
                }
                if let Some(fc) = &extrude_faces_change {
                    e.faces = fc.clone();
                }
            }
            FeatureKind::Revolve(r) => {
                if let Some(a) = angle {
                    r.angle = a;
                }
                if let Some(o) = operation {
                    r.operation = o;
                }
                if let Some(pr) = profiles {
                    r.profiles = pr;
                }
                if let Some(t) = targets {
                    r.targets = t;
                }
                if let Some(sk) = sketch {
                    r.sketch = sk;
                }
                if let Some(a) = axis_origin2 {
                    r.axis_origin = a;
                }
                if let Some(a) = axis_dir2 {
                    r.axis_dir = a;
                }
            }
            FeatureKind::Boolean(b) => {
                if let Some((op, target, tools)) = &combine {
                    if let Some(o) = op {
                        b.operation = *o;
                    }
                    b.target = *target;
                    b.tools = tools.clone();
                }
                if let Some(k) = keep_tools {
                    b.keep_tools = k;
                }
            }
            FeatureKind::Plane(PlaneFeature::Offset {
                base: b,
                distance: d,
                ..
            }) => {
                if let Some(x) = distance {
                    *d = x;
                }
                if let Some(x) = base {
                    *b = x;
                }
            }
            FeatureKind::Plane(PlaneFeature::Angled {
                base: b,
                angle: a,
                axis_origin,
                axis_dir,
            }) => {
                if let Some(x) = angle {
                    *a = x;
                }
                if let Some(x) = base {
                    *b = x;
                }
                if let Some(x) = axis_origin2 {
                    *axis_origin = x;
                }
                if let Some(x) = axis_dir2 {
                    *axis_dir = x;
                }
            }
            FeatureKind::Primitive(PrimitiveFeature::Box {
                corner: c,
                size: sz,
            }) => {
                if let Some(x) = size {
                    *sz = x;
                }
                if let Some(x) = corner {
                    *c = x;
                }
            }
            FeatureKind::Primitive(PrimitiveFeature::Cylinder {
                radius: r,
                height: h,
                ..
            }) => {
                if let Some(x) = radius {
                    *r = x;
                }
                if let Some(x) = height {
                    *h = x;
                }
            }
            FeatureKind::Primitive(p) => {
                if let Err(e) = generators::edit(p, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Transform(t) => match t {
                TransformFeature::Align {
                    from: fr,
                    to: tt,
                    flip: fl,
                    ..
                } => {
                    if let Some(x) = &align_from {
                        *fr = x.clone();
                    }
                    if let Some(x) = &align_to {
                        *tt = x.clone();
                    }
                    if let Some(x) = align_flip {
                        *fl = x;
                    }
                }
                TransformFeature::Scale {
                    factor: fa,
                    point: pt,
                    ..
                } => {
                    if let Some(x) = factor {
                        *fa = x;
                    }
                    if let Some(x) = scale_point {
                        *pt = x;
                    }
                }
                TransformFeature::Split {
                    plane: pl,
                    line: ln,
                    offset: off,
                    angle: ang,
                    ..
                } => {
                    if let Some(x) = plane {
                        *pl = x;
                        *ln = None;
                    }
                    if let Some(l) = &split_line {
                        *ln = Some(l.clone());
                    }
                    match split_value(changes, "offset") {
                        Ok(Some(v)) => *off = v,
                        Ok(None) => {}
                        Err(e) => unknown.push(e.to_string()),
                    }
                    match split_value(changes, "angle") {
                        Ok(Some(v)) => *ang = v,
                        Ok(None) => {}
                        Err(e) => unknown.push(e.to_string()),
                    }
                }
                TransformFeature::Move {
                    translation: tr,
                    angle: a,
                    axis: ax,
                    axis_origin: ao,
                    copy: cp,
                    ..
                } => {
                    if let Some(x) = copy {
                        *cp = x;
                    }
                    if let Some(x) = translation {
                        *tr = x;
                    }
                    if let Some(x) = angle {
                        *a = x;
                    }
                    if let Some(x) = axis3 {
                        *ax = x;
                    }
                    if let Some(x) = axis_origin3 {
                        *ao = x;
                    }
                }
                TransformFeature::Mirror {
                    plane: pl, join: j, ..
                } => {
                    if let Some(x) = plane {
                        *pl = x;
                    }
                    if let Some(x) = join {
                        *j = x;
                    }
                }
                TransformFeature::PatternLinear {
                    spacing: sp,
                    count: c,
                    join: j,
                    direction: dr,
                    ..
                } => {
                    if let Some(x) = direction3 {
                        *dr = x;
                    }
                    if let Some(x) = spacing {
                        *sp = x;
                    }
                    if let Some(x) = count {
                        *c = x;
                    }
                    if let Some(x) = join {
                        *j = x;
                    }
                }
                TransformFeature::PatternCircular {
                    count: c,
                    total_angle: ta,
                    join: j,
                    axis: ax,
                    axis_origin: ao,
                    ..
                } => {
                    if let Some(x) = axis3 {
                        *ax = x;
                    }
                    if let Some(x) = axis_origin3 {
                        *ao = x;
                    }
                    if let Some(x) = count {
                        *c = x;
                    }
                    if let Some(x) = total_angle {
                        *ta = x;
                    }
                    if let Some(x) = join {
                        *j = x;
                    }
                }
                TransformFeature::Deform { deformation, .. } => {
                    if let Err(e) = deform::edit(deformation, changes) {
                        unknown.push(e.to_string());
                    }
                }
                TransformFeature::PatternPath { .. } | TransformFeature::PatternVariable { .. } => {
                    if let Err(e) = patterns::edit(t, changes) {
                        unknown.push(e.to_string());
                    }
                }
            },
            FeatureKind::Sketch(sk) => {
                if let Some(x) = plane {
                    sk.plane = x;
                }
            }
            FeatureKind::Import(_) => {
                unknown.push("import features have no editable fields".into())
            }
            FeatureKind::ConvertMesh(c) => {
                if let Err(e) = mesh::edit_convert(c, obj) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::MeshEdit(m) => {
                if let Err(e) = mesh::edit_mesh(m, obj) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Surface(sf) => {
                if let Err(e) = surface::edit(sf, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Blend(b) => {
                if previous_blend_size.is_some()
                    && obj.keys().any(|k| {
                        matches!(
                            k.as_str(),
                            "radius"
                                | "length2"
                                | "radii"
                                | "chord"
                                | "distance"
                                | "distance2"
                                | "angle"
                                | "type"
                                | "edges"
                                | "faces"
                                | "auto_limit"
                                | "deform_beyond_limit"
                                | "resolve_overlaps"
                                | "flip"
                                | "tangent_chain"
                        )
                    })
                {
                    b.limit_seed = previous_blend_size;
                }
                if let Err(e) = blend::edit(b, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::BoundaryFill(b) => {
                if let Err(e) = derive::boundary_fill_edit(b, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Thin(t) => {
                if let Err(e) = hole::thin_edit(t, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Thread(t) => {
                if let Err(e) = face_edit::thread_edit(t, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Hole(h) => {
                if let Err(e) = hole::edit(h, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::FaceEdit(fe) => {
                if let Some(r) = &face_edit_refs
                    && let Err(e) = face_edit::edit(fe, r, changes)
                {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Joint(j) => {
                if let Some(r) = &joint_refs
                    && let Err(e) = assemble::joint_edit(j, r, changes)
                {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::JointOrigin(o) => {
                if let Err(e) = assemble::joint_origin_edit(o, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::RigidGroup(_) | FeatureKind::Form(_) => {}
            FeatureKind::Image(im) => {
                if let Err(e) = image::edit(im, image_target.as_ref(), changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::SurfaceEdit(se) => {
                if let Some(r) = &surface_edit_refs
                    && let Err(e) = surface_edit::edit(se, r, changes)
                {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::Plane(_) | FeatureKind::Axis(_) | FeatureKind::Point(_) => {}
            FeatureKind::Generative(g) => {
                if let Err(e) = generative::edit(g, changes) {
                    unknown.push(e.to_string());
                }
            }
            FeatureKind::FaceGroups(g) => {
                if let Err(e) = mesh::edit_groups(g, obj) {
                    unknown.push(e.to_string());
                }
            }
        }
        if let Some(r) = &construct_refs
            && let Err(e) = construct::edit(r, &mut f.kind, changes)
        {
            unknown.push(e.to_string());
        }
    })?;
    if let Some(u) = unknown.first() {
        return Err(ApiError::InvalidParam(u.clone()));
    }
    Ok(())
}

/// Resolves a file path relative to the session's document, if any.
pub fn resolve_path(s: &Session, p: &str) -> PathBuf {
    let path = Path::new(p);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match s.path.as_ref().and_then(|d| d.parent()) {
        Some(dir) => dir.join(path),
        None => path.to_path_buf(),
    }
}

/// A mesh body's mesh from an imported mesh (groups kept).
fn mesh_body_of(m: &cad_io::TriMesh) -> cad_mesh::Mesh {
    let mut out = cad_mesh::Mesh::from_f64(&m.positions, &m.indices);
    out.groups = m
        .groups
        .iter()
        .map(|g| cad_mesh::MeshGroup {
            name: g.name.clone(),
            start: g.start as u32,
            count: g.count as u32,
        })
        .collect();
    out
}
