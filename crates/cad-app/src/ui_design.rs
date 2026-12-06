//! The Design workspace ribbon in model mode, organised as specified
//! (`docs/behaviour/design-workspace.md`): tabs (SOLID,
//! SURFACE, MESH, UTILITIES, and the contextual FORM tab), each with its
//! panels in the specified order (CREATE, MODIFY, ASSEMBLE, CONSTRUCT, INSPECT,
//! INSERT, SELECT; MESH has CREATE, PREPARE and MODIFY,
//! `docs/behaviour/mesh-to-cad.md` 1.4). A panel shows its pinned tools as buttons and lists
//! every specified tool of the panel in its ▾ menu; tools DeuteriumCAD does not have
//! yet are listed disabled with "(not available yet)", so the layout is
//! the specified one and the gaps are visible.
//!
//! The tables are data: each entry is a [`ToolEntry`] whose action runs a
//! `cad-api` command ([`Action::Command`]), an application action
//! ([`Action::App`]) or nothing ([`Action::Unavailable`]).

use crate::app::{CadApp, PlanePick};
use crate::icons::Icon;
use crate::ui::{Action, MenuEntry, ToolEntry};

/// What an application-level ribbon entry does (not a plain command).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppAction {
    /// Create Sketch: pick the plane.
    NewSketch,
    /// Extrude (profiles of the active or selected sketch).
    Extrude,
    /// Offset Plane: pick the base plane.
    OffsetPlane,
    /// Measure (toggles the Measure window).
    Measure,
    /// File import.
    Import,
    /// Insert Mesh.
    InsertMesh,
    /// Insert SVG.
    InsertSvg,
    /// Insert DXF.
    InsertDxf,
    /// Delete the selection.
    Delete,
    /// Create Form: the FORM environment.
    CreateForm,
    /// Finish Form: back to the tab the form was started from.
    FinishForm,
    /// MODIFY > Physical Material (and Manage Materials).
    PhysicalMaterial,
    /// MODIFY > Appearance.
    Appearance,
    /// MODIFY > Deform > Bend, Twist, Taper, Shear.
    Deform(&'static str),
    /// MODIFY > Deform > Lattice.
    Lattice,
    /// SIMULATION > STUDY.
    Simulate(crate::sim_ui::Study),
    /// UTILITIES > MAKE > Render.
    Render,
    /// UTILITIES > MAKE > Export Mesh: the bodies as an STL, OBJ or 3MF
    /// file for a slicer or other software (a tool dialog over `io.export`).
    ExportMesh,
    /// Agent: how to drive DeuteriumCAD from an agent (the MCP bridge).
    Agent,
    /// Preferences.
    Preferences,
    /// Invert Selection: select the bodies that are not selected.
    InvertSelection,
    /// Window, Freeform or Paint selection.
    SelectMode(crate::sketch_mode::SelectMode),
    /// Selection Priority.
    SelectionPriority,
    /// Selection Filters.
    SelectionFilters,
    /// INSPECT > Display Component Colors.
    ComponentColors,
    /// INSPECT > Display Mesh Face Groups.
    FaceGroupDisplay,
    /// INSERT > Canvas.
    InsertCanvas,
    /// ASSEMBLE > Enable Contact Sets.
    ContactSets,
    /// ASSEMBLE > Enable All Contact.
    AllContact,
    /// ASSEMBLE > Motion Study.
    MotionStudy,
    /// INSPECT > Feature Statistics.
    FeatureStats,
    /// MODIFY > Configurations.
    Configurations,
    /// INSERT > Decal.
    InsertDecal,
}

/// Is the entry's tool running (its button is shown pressed)?
pub fn app_active(app: &CadApp, a: AppAction) -> bool {
    match a {
        AppAction::NewSketch => app.plane_pick == Some(PlanePick::NewSketch),
        AppAction::OffsetPlane => {
            crate::tool_dialog::open_command(app) == Some("model.plane_offset")
        }
        AppAction::Delete => crate::tool_dialog::open_command(app) == Some("edit.delete"),
        AppAction::ExportMesh => crate::tool_dialog::open_command(app) == Some("io.export"),
        AppAction::InsertDecal => crate::tool_dialog::open_command(app) == Some("insert.decal"),
        AppAction::Measure => app.measure.is_some(),
        AppAction::SelectMode(m) => app.model_select.mode == m,
        AppAction::SelectionPriority => app.model_select.show_priority,
        AppAction::SelectionFilters => app.model_select.show_filters,
        AppAction::ComponentColors => app.component_colors,
        AppAction::InsertCanvas => crate::tool_dialog::open_command(app) == Some("insert.canvas"),
        AppAction::ContactSets => matches!(
            crate::assemble_ui::contact_mode(app),
            Some(cad_doc::Contact::Sets(_))
        ),
        AppAction::AllContact => {
            matches!(
                crate::assemble_ui::contact_mode(app),
                Some(cad_doc::Contact::All)
            )
        }
        AppAction::MotionStudy => app.motion_study.is_some(),
        AppAction::FeatureStats => app.show_feature_stats,
        AppAction::Configurations => app.config_window.is_some(),
        AppAction::FaceGroupDisplay => app.show_face_groups,
        AppAction::InsertSvg => app
            .insert
            .as_ref()
            .is_some_and(|s| s.format == cad_io::drawing::Format::Svg),
        AppAction::InsertDxf => app
            .insert
            .as_ref()
            .is_some_and(|s| s.format == cad_io::drawing::Format::Dxf),
        _ => false,
    }
}

/// Is a command's tool running (its tool dialog open)?
pub fn command_active(app: &CadApp, name: &str) -> bool {
    if crate::tool_dialog::open_command(app) == Some(name) {
        return true;
    }
    match name {
        "mesh.face_groups" | "mesh.convert" | "mesh.reduce" | "mesh.remesh" | "mesh.smooth" => {
            mesh_dialog_open(app, name)
        }
        "inspect.deviation" => app.analysis_dialog.as_ref().is_some_and(|d| {
            app.session
                .document
                .analysis(d.id)
                .is_some_and(|a| matches!(a.kind, cad_doc::AnalysisKind::Deviation { .. }))
        }),
        _ => false,
    }
}

/// Is the open feature dialog the one of the mesh command `name`?
fn mesh_dialog_open(app: &CadApp, name: &str) -> bool {
    use cad_doc::{FeatureKind as K, MeshEdit as E};
    let Some(crate::dialogs::Dialog::FeatureEdit { id, .. }) = &app.dialog else {
        return false;
    };
    app.session
        .document
        .feature(*id)
        .is_some_and(|f| match (&f.kind, name) {
            (K::FaceGroups(_), "mesh.face_groups") | (K::ConvertMesh(_), "mesh.convert") => true,
            (K::MeshEdit(m), _) => matches!(
                (m.edit, name),
                (E::Reduce { .. }, "mesh.reduce")
                    | (E::Remesh { .. }, "mesh.remesh")
                    | (E::Smooth { .. }, "mesh.smooth")
            ),
            _ => false,
        })
}

/// Runs an application action.
pub fn run_app(app: &mut CadApp, a: AppAction) {
    match a {
        AppAction::NewSketch => app.begin_plane_pick(PlanePick::NewSketch),
        AppAction::Extrude => app.start_extrude(),
        AppAction::OffsetPlane => {
            crate::tool_dialog::start(app, "model.plane_offset");
        }
        AppAction::Measure => crate::measure::toggle(app),
        AppAction::Import => app.import_dialog(),
        AppAction::InsertMesh => app.insert_mesh_dialog(),
        AppAction::InsertSvg => {
            crate::insert_drawing::start(app, Some(cad_io::drawing::Format::Svg))
        }
        AppAction::InsertDxf => {
            crate::insert_drawing::start(app, Some(cad_io::drawing::Format::Dxf))
        }
        // Delete in a sketch deletes the sketch selection; in the model its
        // dialog holds what to delete (the Del key deletes at once).
        AppAction::Delete if app.session.active_sketch.is_some() => app.delete_selection(),
        AppAction::Delete => {
            crate::tool_dialog::start(app, "edit.delete");
        }
        AppAction::CreateForm => crate::form::enter(app),
        AppAction::FinishForm => crate::form::finish(app),
        AppAction::ExportMesh => crate::export_mesh::start(app),
        AppAction::PhysicalMaterial => crate::materials_ui::open(app, false),
        AppAction::Appearance => crate::materials_ui::open(app, true),
        AppAction::Deform(kind) => {
            let name = match kind {
                "bend" => "deform.bend",
                "twist" => "deform.twist",
                "taper" => "deform.taper",
                _ => "deform.shear",
            };
            crate::tool_dialog::start(app, name);
        }
        AppAction::Lattice => {
            crate::tool_dialog::start(app, "model.lattice");
        }
        AppAction::Simulate(study) => crate::sim_ui::open(app, study),
        AppAction::Render => crate::render_ui::open(app),
        AppAction::Agent => {
            app.status =
                "Agents drive DeuteriumCAD through deuteriumcad-mcp: it attaches to this app on \
                          127.0.0.1:7391 and offers every command as an MCP tool"
                    .into();
        }
        AppAction::Preferences => {
            app.dialog = Some(crate::dialogs::Dialog::preferences(
                crate::dialogs::PrefsPage::General,
            ));
        }
        // In a tool dialog's body field: the bodies it does not hold.
        AppAction::InvertSelection => {
            if !crate::tool_dialog::invert_field(app) {
                app.invert_body_selection();
            }
        }
        AppAction::SelectMode(m) => {
            app.model_select.mode = m;
            if app.session.active_sketch.is_some() {
                app.sketch.set_select_mode(m);
            }
            app.status = match m {
                crate::sketch_mode::SelectMode::Window => {
                    "Window Selection: drag a box (left to right encloses, right to left crosses)"
                }
                crate::sketch_mode::SelectMode::Freeform => {
                    "Freeform Selection: draw around what to select"
                }
                crate::sketch_mode::SelectMode::Paint => {
                    "Paint Selection: drag over what to select"
                }
            }
            .into();
        }
        AppAction::SelectionPriority => {
            app.model_select.show_priority = !app.model_select.show_priority
        }
        AppAction::SelectionFilters => {
            app.model_select.show_filters = !app.model_select.show_filters
        }
        AppAction::InsertCanvas => {
            crate::tool_dialog::start(app, "insert.canvas");
        }
        AppAction::ContactSets => crate::assemble_ui::toggle_contact_sets(app),
        AppAction::AllContact => crate::assemble_ui::toggle_all_contact(app),
        AppAction::MotionStudy => crate::assemble_ui::open_study(app),
        AppAction::FeatureStats => app.show_feature_stats = !app.show_feature_stats,
        AppAction::Configurations => {
            app.config_window = match app.config_window.take() {
                Some(_) => None,
                None => Some(Default::default()),
            }
        }
        AppAction::InsertDecal => {
            crate::tool_dialog::start(app, "insert.decal");
        }
        AppAction::ComponentColors => {
            app.component_colors = !app.component_colors;
            app.status = if app.component_colors {
                "Display Component Colors: on (a colour per component)"
            } else {
                "Display Component Colors: off"
            }
            .into();
        }
        AppAction::FaceGroupDisplay => {
            app.show_face_groups = !app.show_face_groups;
            app.status = if app.show_face_groups {
                "Display Mesh Face Groups: on"
            } else {
                "Display Mesh Face Groups: off"
            }
            .into();
        }
    }
}

// ---------------------------------------------------------------------
// Entry constructors
// ---------------------------------------------------------------------

const fn cmd(
    name: &'static str,
    icon: Icon,
    label: &'static str,
    caption: &'static str,
    tip: &'static str,
) -> ToolEntry {
    ToolEntry {
        action: Action::Command(name),
        icon,
        name: label,
        caption,
        tip,
        key: "",
    }
}

const fn act(
    a: AppAction,
    icon: Icon,
    label: &'static str,
    caption: &'static str,
    tip: &'static str,
) -> ToolEntry {
    ToolEntry {
        action: Action::App(a),
        icon,
        name: label,
        caption,
        tip,
        key: "",
    }
}

const fn params() -> ToolEntry {
    ToolEntry {
        action: Action::Parameters,
        icon: Icon::Parameters,
        name: "Change Parameters",
        caption: "Parameters",
        tip: "named values that drive dimensions and features",
        key: "",
    }
}

// ---------------------------------------------------------------------
// Shared entries
// ---------------------------------------------------------------------

pub const NEW_COMPONENT: ToolEntry = cmd(
    "component.create",
    Icon::NewComponent,
    "New Component",
    "Component",
    "a component to hold bodies, sketches and joints",
);
pub const CREATE_SKETCH: ToolEntry = act(
    AppAction::NewSketch,
    Icon::Sketch,
    "Create Sketch",
    "Sketch",
    "pick an origin plane, construction plane or planar face",
);
pub const CREATE_FORM: ToolEntry = act(
    AppAction::CreateForm,
    Icon::Form,
    "Create Form",
    "Form",
    "open the FORM environment to shape a smooth body from a control cage",
);
pub const BASE_FEATURE: ToolEntry = cmd(
    "model.base_feature",
    Icon::BaseFeature,
    "Create Base Feature",
    "Base Feature",
    "capture the selected bodies as they are, free of the history that made them",
);
pub const MODELING_MODE: ToolEntry = cmd(
    "document.modeling_mode",
    Icon::BaseFeature,
    "Modeling Mode",
    "History",
    "change to direct modeling, suspend parametric history, or resume capture",
);
pub const DERIVE: ToolEntry = cmd(
    "model.derive",
    Icon::Derive,
    "Derive",
    "Derive",
    "bring the bodies of another DeuteriumCAD design into this one",
);
pub const EXTRUDE: ToolEntry = act(
    AppAction::Extrude,
    Icon::Extrude,
    "Extrude",
    "Extrude",
    "push or pull sketch profiles into a solid",
)
.with_key("E");
pub const REVOLVE: ToolEntry = cmd(
    "model.revolve",
    Icon::Revolve,
    "Revolve",
    "Revolve",
    "spin sketch profiles about an axis",
);
pub const SWEEP: ToolEntry = cmd(
    "model.sweep",
    Icon::Sweep,
    "Sweep",
    "Sweep",
    "move a profile along a path (select the profile sketch, then the path sketch)",
);
pub const LOFT: ToolEntry = cmd(
    "model.loft",
    Icon::Loft,
    "Loft",
    "Loft",
    "a solid through two or more closed sections (select the sketches in order)",
);
pub const RECT_PATTERN: ToolEntry = cmd(
    "model.pattern_linear",
    Icon::Pattern,
    "Rectangular Pattern",
    "Pattern",
    "repeat the selected bodies along a direction",
);
pub const CIRC_PATTERN: ToolEntry = cmd(
    "model.pattern_circular",
    Icon::CircularPattern,
    "Circular Pattern",
    "Circular",
    "repeat the selected bodies about an axis",
);
pub static PATTERN: &[ToolEntry] = &[
    RECT_PATTERN,
    CIRC_PATTERN,
    cmd(
        "model.pattern_path",
        Icon::PatternPath,
        "Pattern on Path",
        "On Path",
        "repeat the selected bodies along a sketch path (select the bodies and the path's sketch)",
    ),
    cmd(
        "model.pattern_variable",
        Icon::Pattern,
        "Variable Pattern",
        "Variable",
        "copies placed, turned and scaled by expressions in i and n",
    ),
];
pub const SURFACE_TEXTURE: ToolEntry = cmd(
    "generate.texture",
    Icon::Thread,
    "Surface Texture",
    "Texture",
    "emboss knurling, ribs, hex or Voronoi cells or noise into the selected solid body; makes a \
     mesh body (for printing and rendering)",
);
pub const LATTICE_INFILL: ToolEntry = cmd(
    "generate.lattice",
    Icon::Lattice,
    "Lattice Infill",
    "Lattice",
    "fill the selected solid body with a gyroid, Schwarz, diamond or strut lattice; makes a mesh \
     body (for printing)",
);
pub const MIRROR: ToolEntry = cmd(
    "model.mirror",
    Icon::Mirror,
    "Mirror",
    "Mirror",
    "reflect the selected bodies through a plane",
);
pub const THICKEN: ToolEntry = cmd(
    "surface.thicken",
    Icon::Thicken,
    "Thicken",
    "Thicken",
    "give a surface body a thickness",
);
pub const BOUNDARY_FILL: ToolEntry = cmd(
    "model.boundary_fill",
    Icon::BoundaryFill,
    "Boundary Fill",
    "Boundary Fill",
    "make bodies from the cells that bodies and planes enclose",
);
pub const SPHERE: ToolEntry = cmd(
    "model.sphere",
    Icon::Sphere,
    "Sphere",
    "Sphere",
    "a sphere primitive",
);
pub const TORUS: ToolEntry = cmd(
    "model.torus",
    Icon::Torus,
    "Torus",
    "Torus",
    "a torus primitive",
);
pub const COIL: ToolEntry = cmd(
    "model.coil",
    Icon::Coil,
    "Coil",
    "Coil",
    "a helical spring of round section",
);
pub const SPUR_GEAR: ToolEntry = cmd(
    "generate.spur_gear",
    Icon::Gear,
    "Spur Gear",
    "Gear",
    "an involute spur gear from module, teeth and pressure angle",
);
/// Mechanical generators (CREATE > Mechanical ▸).
pub static MECHANICAL: &[ToolEntry] = &[
    SPUR_GEAR,
    cmd(
        "generate.bolt",
        Icon::Bolt,
        "Hex Bolt (ISO 4017)",
        "Bolt",
        "a metric hex head bolt, M3 to M24",
    ),
    cmd(
        "generate.nut",
        Icon::Nut,
        "Hex Nut (ISO 4032)",
        "Nut",
        "a metric hex nut, M3 to M24",
    ),
    cmd(
        "generate.washer",
        Icon::Washer,
        "Washer (ISO 7089)",
        "Washer",
        "a metric plain washer, M3 to M24",
    ),
];
pub const BOX: ToolEntry = cmd("model.box", Icon::Box, "Box", "Box", "a box primitive");
pub const CYLINDER: ToolEntry = cmd(
    "model.cylinder",
    Icon::Cylinder,
    "Cylinder",
    "Cylinder",
    "a cylinder primitive",
);

pub const PRESS_PULL: ToolEntry = cmd(
    "model.press_pull",
    Icon::PressPull,
    "Press Pull",
    "Press Pull",
    "offset a face, fillet an edge or extrude a profile by dragging",
);
pub const FILLET: ToolEntry = cmd(
    "model.fillet",
    Icon::Fillet,
    "Fillet",
    "Fillet",
    "round the selected edges",
);
pub const CHAMFER: ToolEntry = cmd(
    "model.chamfer",
    Icon::Chamfer,
    "Chamfer",
    "Chamfer",
    "bevel the selected edges",
);
pub const SHELL: ToolEntry = cmd(
    "model.shell",
    Icon::Shell,
    "Shell",
    "Shell",
    "hollow a body, removing the selected faces",
);
pub const COMBINE: ToolEntry = cmd(
    "model.combine",
    Icon::Combine,
    "Combine",
    "Combine",
    "join, cut or intersect the selected bodies",
);
pub const MOVE_COPY: ToolEntry = cmd(
    "model.move",
    Icon::Move,
    "Move/Copy",
    "Move",
    "translate or rotate the selected bodies",
)
.with_key("M");
pub const DELETE: ToolEntry = act(
    AppAction::Delete,
    Icon::Delete,
    "Delete",
    "Delete",
    "delete the selection",
)
.with_key("Del");
pub const COMPUTE_ALL: ToolEntry = cmd(
    "document.regenerate",
    Icon::ComputeAll,
    "Compute All",
    "Compute",
    "recompute every feature of the timeline",
)
.with_key("Ctrl+B");
pub const PARAMETERS: ToolEntry = params();
pub const CONFIGURATIONS: ToolEntry = act(
    AppAction::Configurations,
    Icon::Parameters,
    "Configurations",
    "Configurations",
    "named sets of parameter values and suppressed features",
);
pub const SENSOR: ToolEntry = cmd(
    "sensor.add",
    Icon::Measure,
    "Sensor",
    "Sensor",
    "watch a body's mass, volume, area or a distance against limits",
);

/// The tools of MODIFY after the tab-specific ones (in the specified order).
macro_rules! modify_tail {
    () => {
        [
            MenuEntry::Item(&SCALE),
            MenuEntry::Item(&COMBINE),
            MenuEntry::Item(&OFFSET_FACE),
            MenuEntry::Item(&REPLACE_FACE),
            MenuEntry::Item(&SPLIT_FACE),
            MenuEntry::Item(&SPLIT_BODY),
            MenuEntry::Item(&SILHOUETTE_SPLIT),
            MenuEntry::Group(Icon::Twist, "Deform", DEFORM),
            MenuEntry::Separator,
            MenuEntry::Item(&MOVE_COPY),
            MenuEntry::Item(&ALIGN),
            MenuEntry::Item(&DELETE),
            MenuEntry::Item(&REMOVE),
            MenuEntry::Separator,
            MenuEntry::Item(&MATERIAL),
            MenuEntry::Item(&APPEARANCE),
            MenuEntry::Item(&MANAGE_MATERIALS),
            MenuEntry::Separator,
            MenuEntry::Item(&PARAMETERS),
            MenuEntry::Item(&CONFIGURATIONS),
            MenuEntry::Item(&COMPUTE_ALL),
        ]
    };
}

/// MODIFY > Deform ▸ (DeuteriumCAD's own: Simple Deform and
/// Lattice).
pub static DEFORM: &[ToolEntry] = &[
    act(
        AppAction::Deform("bend"),
        Icon::Bend,
        "Bend",
        "Bend",
        "bend the selected bodies about an axis",
    ),
    act(
        AppAction::Deform("twist"),
        Icon::Twist,
        "Twist",
        "Twist",
        "twist the selected bodies about an axis",
    ),
    act(
        AppAction::Deform("taper"),
        Icon::Taper,
        "Taper",
        "Taper",
        "scale the selected bodies along an axis",
    ),
    act(
        AppAction::Deform("shear"),
        Icon::Shear,
        "Shear",
        "Shear",
        "slant the selected bodies along an axis",
    ),
    act(
        AppAction::Lattice,
        Icon::Lattice,
        "Lattice",
        "Lattice",
        "free-form deform the selected bodies with a control lattice",
    ),
];

pub const SCALE: ToolEntry = cmd(
    "model.scale",
    Icon::Scale,
    "Scale",
    "Scale",
    "scale the selected bodies uniformly about a point",
);
pub const OFFSET_FACE: ToolEntry = cmd(
    "model.offset_face",
    Icon::OffsetFace,
    "Offset Face",
    "Offset Face",
    "move faces along their normals",
);
pub const REPLACE_FACE: ToolEntry = cmd(
    "model.replace_face",
    Icon::ReplaceFace,
    "Replace Face",
    "Replace Face",
    "replace faces with a surface or plane",
);
pub const SPLIT_FACE: ToolEntry = cmd(
    "model.split_face",
    Icon::SplitFace,
    "Split Face",
    "Split Face",
    "split faces with a sketch, plane or surface",
);
pub const SPLIT_BODY: ToolEntry = cmd(
    "model.split_body",
    Icon::SplitBody,
    "Split Body",
    "Split Body",
    "split the selected body with a plane or planar face",
);
pub const SILHOUETTE_SPLIT: ToolEntry = cmd(
    "model.silhouette_split",
    Icon::SilhouetteSplit,
    "Silhouette Split",
    "Silhouette",
    "split faces at their silhouette seen along a direction",
);
pub const ALIGN: ToolEntry = cmd(
    "model.align",
    Icon::Align,
    "Align",
    "Align",
    "align a body to another by points, edges or planes",
);
pub const REMOVE: ToolEntry = cmd(
    "body.delete",
    Icon::Delete,
    "Remove",
    "Remove",
    "take the selected bodies out of the design with a feature in the timeline",
);
pub const MATERIAL: ToolEntry = act(
    AppAction::PhysicalMaterial,
    Icon::Material,
    "Physical Material",
    "Material",
    "density and mechanical properties of a body",
);
pub const APPEARANCE: ToolEntry = act(
    AppAction::Appearance,
    Icon::Appearance,
    "Appearance",
    "Appearance",
    "colour and texture of bodies and faces",
);
pub const MANAGE_MATERIALS: ToolEntry = act(
    AppAction::PhysicalMaterial,
    Icon::Material,
    "Manage Materials",
    "Materials",
    "the material libraries",
);

// ----- ASSEMBLE -----

pub const ASSEMBLE_MENU_RIGID: ToolEntry = cmd(
    "assemble.rigid_group",
    Icon::Combine,
    "Rigid Group",
    "Rigid Group",
    "lock components together",
);
pub const CONTACT_SETS: ToolEntry = act(
    AppAction::ContactSets,
    Icon::Interference,
    "Enable Contact Sets",
    "Contact Sets",
    "keep the selected components from passing through each other",
);
pub const ALL_CONTACT: ToolEntry = act(
    AppAction::AllContact,
    Icon::Interference,
    "Enable All Contact",
    "All Contact",
    "contact between every component",
);

pub static ASSEMBLE_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&NEW_COMPONENT),
    MenuEntry::Item(&JOINT),
    MenuEntry::Item(&cmd(
        "assemble.as_built_joint",
        Icon::Joint,
        "As-built Joint",
        "As-built",
        "a joint between components where they are",
    )),
    MenuEntry::Item(&cmd(
        "assemble.joint_origin",
        Icon::ConstructionPoint,
        "Joint Origin",
        "Joint Origin",
        "a point and orientation joints can snap to",
    )),
    MenuEntry::Item(&ASSEMBLE_MENU_RIGID),
    MenuEntry::Separator,
    MenuEntry::Item(&cmd(
        "assemble.drive",
        Icon::Revolve,
        "Drive Joints",
        "Drive",
        "move a joint to a value",
    )),
    MenuEntry::Item(&cmd(
        "assemble.motion_link",
        Icon::Joint,
        "Motion Link",
        "Motion Link",
        "tie the motion of joints together",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&CONTACT_SETS),
    MenuEntry::Item(&ALL_CONTACT),
    MenuEntry::Separator,
    MenuEntry::Item(&act(
        AppAction::MotionStudy,
        Icon::Revolve,
        "Motion Study",
        "Motion Study",
        "animate joints over time",
    )),
];
pub const JOINT: ToolEntry = cmd(
    "assemble.joint",
    Icon::Joint,
    "Joint",
    "Joint",
    "position components relative to each other and define how they move",
);

// ----- CONSTRUCT -----

pub const OFFSET_PLANE: ToolEntry = act(
    AppAction::OffsetPlane,
    Icon::OffsetPlane,
    "Offset Plane",
    "Offset Plane",
    "a construction plane parallel to a plane or face",
);
pub const PLANE_ANGLE: ToolEntry = cmd(
    "model.plane_angled",
    Icon::PlaneAngle,
    "Plane at Angle",
    "At Angle",
    "a construction plane turned about an edge or axis",
);
pub const TANGENT_PLANE: ToolEntry = cmd(
    "model.plane_tangent",
    Icon::PlaneTangent,
    "Tangent Plane",
    "Tangent Plane",
    "a plane tangent to a cylinder, cone, sphere or torus",
);
pub const MIDPLANE: ToolEntry = cmd(
    "model.plane_midplane",
    Icon::Midplane,
    "Midplane",
    "Midplane",
    "a plane halfway between two planes or faces",
);
pub const PERPENDICULAR_PLANE: ToolEntry = cmd(
    "model.plane_perpendicular",
    Icon::PlaneAngle,
    "Perpendicular Plane",
    "Perpendicular",
    "a plane square to a face at a point",
);
pub const PLANE_TWO_EDGES: ToolEntry = cmd(
    "model.plane_two_edges",
    Icon::PlanePoints,
    "Plane Through Two Edges",
    "Two Edges",
    "a plane through two coplanar edges",
);
pub const PLANE_THREE_POINTS: ToolEntry = cmd(
    "model.plane_three_points",
    Icon::PlanePoints,
    "Plane Through Three Points",
    "Three Points",
    "a plane through three points",
);
pub const PLANE_ALONG_PATH: ToolEntry = cmd(
    "model.plane_along_path",
    Icon::PlaneTangent,
    "Plane Along Path",
    "Along Path",
    "a plane square to a path at a distance along it",
);
pub const AXIS_CYLINDER: ToolEntry = cmd(
    "model.axis_cylinder",
    Icon::Axis,
    "Axis Through Cylinder/Cone/Torus",
    "Axis",
    "the axis of a round face",
);
pub const AXIS_PERPENDICULAR: ToolEntry = cmd(
    "model.axis_perpendicular",
    Icon::Axis,
    "Axis Perpendicular to Face",
    "Axis",
    "an axis square to a face at a point",
);
pub const AXIS_TWO_PLANES: ToolEntry = cmd(
    "model.axis_two_planes",
    Icon::Axis,
    "Axis Through Two Planes",
    "Axis",
    "where two planes meet",
);
pub const AXIS_TWO_POINTS: ToolEntry = cmd(
    "model.axis_two_points",
    Icon::Axis,
    "Axis Through Two Points",
    "Axis",
    "an axis through two points",
);
pub const AXIS_EDGE: ToolEntry = cmd(
    "model.axis_edge",
    Icon::Axis,
    "Axis Through Edge",
    "Axis",
    "an axis along a straight edge",
);
pub const POINT_VERTEX: ToolEntry = cmd(
    "model.point_vertex",
    Icon::ConstructionPoint,
    "Point at Vertex",
    "Point",
    "a point at a vertex",
);
pub const POINT_TWO_EDGES: ToolEntry = cmd(
    "model.point_two_edges",
    Icon::ConstructionPoint,
    "Point Through Two Edges",
    "Point",
    "where two edges cross",
);
pub const POINT_THREE_PLANES: ToolEntry = cmd(
    "model.point_three_planes",
    Icon::ConstructionPoint,
    "Point Through Three Planes",
    "Point",
    "where three planes meet",
);
pub const POINT_CENTER: ToolEntry = cmd(
    "model.point_center",
    Icon::ConstructionPoint,
    "Point at Center of Circle/Sphere/Torus",
    "Point",
    "the centre of a round edge or face",
);
pub const POINT_EDGE_PLANE: ToolEntry = cmd(
    "model.point_edge_plane",
    Icon::ConstructionPoint,
    "Point at Edge and Plane",
    "Point",
    "where an edge crosses a plane",
);
pub const POINT_ALONG_PATH: ToolEntry = cmd(
    "model.point_along_path",
    Icon::ConstructionPoint,
    "Point Along Path",
    "Point",
    "a point at a distance along a path",
);

pub const UCS: ToolEntry = cmd(
    "model.ucs",
    Icon::Ucs,
    "User Coordinate System",
    "UCS",
    "a coordinate system for sketches and transforms",
);

pub static CONSTRUCT_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&OFFSET_PLANE),
    MenuEntry::Item(&PLANE_ANGLE),
    MenuEntry::Item(&TANGENT_PLANE),
    MenuEntry::Item(&MIDPLANE),
    MenuEntry::Item(&PERPENDICULAR_PLANE),
    MenuEntry::Item(&PLANE_TWO_EDGES),
    MenuEntry::Item(&PLANE_THREE_POINTS),
    MenuEntry::Item(&PLANE_ALONG_PATH),
    MenuEntry::Separator,
    MenuEntry::Item(&AXIS_CYLINDER),
    MenuEntry::Item(&AXIS_PERPENDICULAR),
    MenuEntry::Item(&AXIS_TWO_PLANES),
    MenuEntry::Item(&AXIS_TWO_POINTS),
    MenuEntry::Item(&AXIS_EDGE),
    MenuEntry::Separator,
    MenuEntry::Item(&POINT_VERTEX),
    MenuEntry::Item(&POINT_TWO_EDGES),
    MenuEntry::Item(&POINT_THREE_PLANES),
    MenuEntry::Item(&POINT_CENTER),
    MenuEntry::Item(&POINT_EDGE_PLANE),
    MenuEntry::Item(&POINT_ALONG_PATH),
    MenuEntry::Separator,
    MenuEntry::Item(&UCS),
];

// ----- INSPECT -----

pub const MEASURE: ToolEntry = act(
    AppAction::Measure,
    Icon::Measure,
    "Measure",
    "Measure",
    "distance, angle, length, radius, area between and of the objects you click",
)
.with_key("I");
pub const SECTION_ANALYSIS: ToolEntry = cmd(
    "inspect.section",
    Icon::SectionAnalysis,
    "Section Analysis",
    "Section",
    "cut the view with a plane to look inside",
);
pub const INTERFERENCE: ToolEntry = cmd(
    "inspect.interference",
    Icon::Interference,
    "Interference",
    "Interference",
    "find where bodies overlap, and how much",
);
pub const CENTER_OF_MASS: ToolEntry = cmd(
    "inspect.center_of_mass",
    Icon::CenterOfMass,
    "Center of Mass",
    "Center of Mass",
    "show the centre of mass of the selected bodies",
);
pub const CURVATURE_COMB: ToolEntry = cmd(
    "inspect.curvature_comb",
    Icon::CurvatureComb,
    "Curvature Comb Analysis",
    "Comb",
    "curvature combs on the selected edges",
);
pub const CURVATURE_MAP: ToolEntry = cmd(
    "inspect.curvature_map",
    Icon::CurvatureMap,
    "Curvature Map Analysis",
    "Curvature Map",
    "colour faces by their curvature",
);
pub const DRAFT_ANALYSIS: ToolEntry = cmd(
    "inspect.draft",
    Icon::DraftAnalysis,
    "Draft Analysis",
    "Draft",
    "colour faces by their draft angle to a pull direction",
);
pub const ENVIRONMENT_MAP: ToolEntry = cmd(
    "inspect.environment_map",
    Icon::EnvironmentMap,
    "Environment Map Analysis",
    "Environment",
    "reflect a surrounding image on the faces",
);
pub const ISOCURVE: ToolEntry = cmd(
    "inspect.isocurve",
    Icon::Isocurve,
    "Isocurve Analysis",
    "Isocurve",
    "draw the u and v parameter lines of faces",
);
pub const ZEBRA: ToolEntry = cmd(
    "inspect.zebra",
    Icon::Zebra,
    "Zebra Analysis",
    "Zebra",
    "reflect stripes on faces to judge continuity",
);
pub const ACCESSIBILITY: ToolEntry = cmd(
    "inspect.accessibility",
    Icon::Accessibility,
    "Accessibility Analysis",
    "Accessibility",
    "colour faces a tool can reach from a direction",
);
pub const MIN_RADIUS: ToolEntry = cmd(
    "inspect.minimum_radius",
    Icon::MinRadius,
    "Minimum Radius Analysis",
    "Min Radius",
    "show where faces curve tighter than a radius",
);

pub const FEATURE_STATS: ToolEntry = act(
    AppAction::FeatureStats,
    Icon::Validate,
    "Feature Statistics",
    "Statistics",
    "how long each feature takes to regenerate, slowest first",
);
pub const COMPONENT_COLORS: ToolEntry = act(
    AppAction::ComponentColors,
    Icon::ComponentColors,
    "Display Component Colors",
    "Colors",
    "a colour per component",
);
pub const FACE_GROUP_DISPLAY: ToolEntry = act(
    AppAction::FaceGroupDisplay,
    Icon::FaceGroups,
    "Display Mesh Face Groups",
    "Face Groups",
    "colour mesh bodies by face group",
);

pub static INSPECT_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&MEASURE),
    MenuEntry::Item(&INTERFERENCE),
    MenuEntry::Item(&CURVATURE_COMB),
    MenuEntry::Item(&ZEBRA),
    MenuEntry::Item(&DRAFT_ANALYSIS),
    MenuEntry::Item(&CURVATURE_MAP),
    MenuEntry::Item(&ISOCURVE),
    MenuEntry::Item(&ENVIRONMENT_MAP),
    MenuEntry::Item(&ACCESSIBILITY),
    MenuEntry::Item(&MIN_RADIUS),
    MenuEntry::Item(&SECTION_ANALYSIS),
    MenuEntry::Item(&CENTER_OF_MASS),
    MenuEntry::Separator,
    MenuEntry::Item(&FEATURE_STATS),
    MenuEntry::Item(&SENSOR),
    MenuEntry::Separator,
    MenuEntry::Item(&COMPONENT_COLORS),
    MenuEntry::Item(&FACE_GROUP_DISPLAY),
];

// ----- INSERT -----

pub const INSERT_MESH: ToolEntry = act(
    AppAction::InsertMesh,
    Icon::InsertMesh,
    "Insert Mesh",
    "Insert Mesh",
    "an STL, OBJ or 3MF file as a mesh body",
);
pub const INSERT_SVG: ToolEntry = act(
    AppAction::InsertSvg,
    Icon::InsertSvg,
    "Insert SVG",
    "Insert SVG",
    "place an SVG drawing's curves in a sketch",
);
pub const INSERT_DXF: ToolEntry = act(
    AppAction::InsertDxf,
    Icon::InsertDxf,
    "Insert DXF",
    "Insert DXF",
    "place a DXF drawing's curves in a sketch, by layer",
);
pub const IMPORT: ToolEntry = act(
    AppAction::Import,
    Icon::Import,
    "Import",
    "Import",
    "bring in a STEP, STL, OBJ or 3MF file",
);

pub const DECAL: ToolEntry = act(
    AppAction::InsertDecal,
    Icon::Decal,
    "Decal",
    "Decal",
    "an image on a face",
);
pub const CANVAS: ToolEntry = act(
    AppAction::InsertCanvas,
    Icon::Canvas,
    "Canvas",
    "Canvas",
    "a reference image on a plane",
);

pub static INSERT_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&cmd(
        "model.derive",
        Icon::Derive,
        "Insert Derive",
        "Derive",
        "the bodies of another DeuteriumCAD design",
    )),
    MenuEntry::Item(&DECAL),
    MenuEntry::Item(&CANVAS),
    MenuEntry::Item(&INSERT_MESH),
    MenuEntry::Item(&INSERT_SVG),
    MenuEntry::Item(&INSERT_DXF),
    MenuEntry::Separator,
    MenuEntry::Item(&IMPORT),
];

// ----- SELECT -----

pub static SELECT_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&act(
        AppAction::SelectMode(crate::sketch_mode::SelectMode::Window),
        Icon::SelectWindow,
        "Window Selection",
        "Window",
        "drag a box around what to select (left to right encloses, right to left crosses)",
    )),
    MenuEntry::Item(&act(
        AppAction::SelectMode(crate::sketch_mode::SelectMode::Freeform),
        Icon::SelectWindow,
        "Freeform Selection",
        "Freeform",
        "draw around what to select",
    )),
    MenuEntry::Item(&act(
        AppAction::SelectMode(crate::sketch_mode::SelectMode::Paint),
        Icon::SelectWindow,
        "Paint Selection",
        "Paint",
        "drag over what to select",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&act(
        AppAction::SelectionPriority,
        Icon::SelectionFilter,
        "Selection Priority",
        "Priority",
        "what a click or a drag takes: bodies, faces or edges",
    )),
    MenuEntry::Item(&act(
        AppAction::SelectionFilters,
        Icon::SelectionFilter,
        "Selection Filters",
        "Filters",
        "which kinds can be selected",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&INVERT_SELECTION),
];
pub const INVERT_SELECTION: ToolEntry = act(
    AppAction::InvertSelection,
    Icon::InvertSelection,
    "Invert Selection",
    "Invert",
    "select the bodies that are not selected, and only those",
);

// ---------------------------------------------------------------------
// SOLID
// ---------------------------------------------------------------------

pub static SOLID_CREATE_PINNED: &[&ToolEntry] = &[
    &CREATE_SKETCH,
    &EXTRUDE,
    &REVOLVE,
    &BOX,
    &CYLINDER,
    &RECT_PATTERN,
    &MIRROR,
];

pub static SOLID_CREATE_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&NEW_COMPONENT),
    MenuEntry::Item(&CREATE_SKETCH),
    MenuEntry::Item(&CREATE_FORM),
    MenuEntry::Item(&BASE_FEATURE),
    MenuEntry::Item(&DERIVE),
    MenuEntry::Separator,
    MenuEntry::Item(&EXTRUDE),
    MenuEntry::Item(&REVOLVE),
    MenuEntry::Item(&SWEEP),
    MenuEntry::Item(&LOFT),
    MenuEntry::Item(&cmd(
        "model.rib",
        Icon::Rib,
        "Rib",
        "Rib",
        "a thin wall from open sketch lines, grown in the sketch plane to the next faces",
    )),
    MenuEntry::Item(&cmd(
        "model.web",
        Icon::Web,
        "Web",
        "Web",
        "thin walls from open sketch lines, grown across the sketch plane to the next faces",
    )),
    MenuEntry::Item(&cmd(
        "model.emboss",
        Icon::Emboss,
        "Emboss",
        "Emboss",
        "raise or recess a sketch's profiles or text on faces, flat or curved",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&cmd(
        "model.hole",
        Icon::Hole,
        "Hole",
        "Hole",
        "simple, counterbore and countersink holes, tapped or not",
    )),
    MenuEntry::Item(&cmd(
        "model.thread",
        Icon::Thread,
        "Thread",
        "Thread",
        "an ISO metric thread on round faces (cosmetic: drawn, not modelled)",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&BOX),
    MenuEntry::Item(&CYLINDER),
    MenuEntry::Item(&SPHERE),
    MenuEntry::Item(&TORUS),
    MenuEntry::Item(&COIL),
    MenuEntry::Item(&cmd(
        "model.pipe",
        Icon::Pipe,
        "Pipe",
        "Pipe",
        "a round, square or triangular tube along a path, solid or hollow",
    )),
    MenuEntry::Separator,
    MenuEntry::Group(Icon::Gear, "Mechanical", MECHANICAL),
    MenuEntry::Separator,
    MenuEntry::Group(Icon::Pattern, "Pattern", PATTERN),
    MenuEntry::Item(&MIRROR),
    MenuEntry::Item(&THICKEN),
    MenuEntry::Item(&BOUNDARY_FILL),
];

pub static SOLID_MODIFY_PINNED: &[&ToolEntry] =
    &[&PRESS_PULL, &FILLET, &CHAMFER, &SHELL, &COMBINE, &MOVE_COPY];

pub const DRAFT: ToolEntry = cmd(
    "model.draft",
    Icon::Draft,
    "Draft",
    "Draft",
    "tilt faces to a pull direction",
);

pub static SOLID_MODIFY_MENU: &[MenuEntry] = &{
    const HEAD: [MenuEntry; 6] = [
        MenuEntry::Item(&PRESS_PULL),
        MenuEntry::Item(&FILLET),
        MenuEntry::Item(&CHAMFER),
        MenuEntry::Item(&SHELL),
        MenuEntry::Item(&DRAFT),
        MenuEntry::Separator,
    ];
    const TAIL: [MenuEntry; 21] = modify_tail!();
    concat_entries::<6, 21, 27>(HEAD, TAIL)
};

// ---------------------------------------------------------------------
// SURFACE
// ---------------------------------------------------------------------

pub const SURFACE_EXTRUDE: ToolEntry = cmd(
    "surface.extrude",
    Icon::Extrude,
    "Extrude",
    "Extrude",
    "a surface from open or closed sketch curves",
);
pub const SURFACE_REVOLVE: ToolEntry = cmd(
    "surface.revolve",
    Icon::Revolve,
    "Revolve",
    "Revolve",
    "a surface spun from sketch curves",
);
pub const SURFACE_SWEEP: ToolEntry = cmd(
    "surface.sweep",
    Icon::Sweep,
    "Sweep",
    "Sweep",
    "a surface swept along a path (select the profile sketch, then the path sketch)",
);
pub const PATCH: ToolEntry = cmd(
    "surface.patch",
    Icon::Patch,
    "Patch",
    "Patch",
    "a flat surface filling closed sketch profiles",
);
pub const SURFACE_OFFSET: ToolEntry = cmd(
    "surface.offset",
    Icon::OffsetSurface,
    "Offset",
    "Offset",
    "a copy of faces at a distance",
);
pub const RULED: ToolEntry = cmd(
    "surface.ruled",
    Icon::Ruled,
    "Ruled",
    "Ruled",
    "a strip of straight lines from edges",
);
pub const SURFACE_LOFT: ToolEntry = cmd(
    "surface.loft",
    Icon::Loft,
    "Loft",
    "Loft",
    "a surface through two or more sections",
);
pub const TRIM: ToolEntry = cmd(
    "surface.trim",
    Icon::Trim,
    "Trim",
    "Trim",
    "cut a surface with a plane, planar face or solid and keep one side",
);
pub const EXTEND: ToolEntry = cmd(
    "surface.extend",
    Icon::Extend,
    "Extend",
    "Extend",
    "lengthen a surface past its edges",
);
pub const FILL: ToolEntry = cmd(
    "surface.fill",
    Icon::FillSurface,
    "Fill",
    "Fill",
    "close a flat opening of a surface with a face",
);
pub const UNTRIM: ToolEntry = cmd(
    "surface.untrim",
    Icon::Untrim,
    "Untrim",
    "Untrim",
    "fill the holes of a surface's faces",
);
pub const STITCH: ToolEntry = cmd(
    "surface.stitch",
    Icon::Stitch,
    "Stitch",
    "Stitch",
    "join surfaces along shared edges; a closed result becomes a solid",
);
pub const UNSTITCH: ToolEntry = cmd(
    "surface.unstitch",
    Icon::Unstitch,
    "Unstitch",
    "Unstitch",
    "separate a body's faces into surfaces",
);
pub const REVERSE_NORMAL: ToolEntry = cmd(
    "surface.reverse_normal",
    Icon::ReverseNormal,
    "Reverse Normal",
    "Reverse",
    "flip which side of a surface faces out",
);
pub const SURFACE_THICKEN: ToolEntry = cmd(
    "surface.thicken",
    Icon::Thicken,
    "Thicken",
    "Thicken",
    "give a surface body a thickness",
);

/// Pinned as `design-workspace.md` §3 lists them (Thicken is in the menu).
pub static SURFACE_CREATE_PINNED: &[&ToolEntry] = &[
    &CREATE_SKETCH,
    &SURFACE_EXTRUDE,
    &SURFACE_REVOLVE,
    &SURFACE_SWEEP,
    &SURFACE_LOFT,
    &PATCH,
    &SURFACE_OFFSET,
];

pub static SURFACE_CREATE_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&NEW_COMPONENT),
    MenuEntry::Item(&CREATE_SKETCH),
    MenuEntry::Item(&CREATE_FORM),
    MenuEntry::Item(&BASE_FEATURE),
    MenuEntry::Item(&DERIVE),
    MenuEntry::Separator,
    MenuEntry::Item(&SURFACE_EXTRUDE),
    MenuEntry::Item(&SURFACE_REVOLVE),
    MenuEntry::Item(&SURFACE_SWEEP),
    MenuEntry::Item(&SURFACE_LOFT),
    MenuEntry::Item(&RULED),
    MenuEntry::Item(&PATCH),
    MenuEntry::Item(&SURFACE_OFFSET),
    MenuEntry::Item(&FILL),
    MenuEntry::Separator,
    MenuEntry::Item(&SURFACE_THICKEN),
    MenuEntry::Item(&BOUNDARY_FILL),
    MenuEntry::Separator,
    MenuEntry::Group(Icon::Pattern, "Pattern", PATTERN),
    MenuEntry::Item(&MIRROR),
];

pub static SURFACE_MODIFY_PINNED: &[&ToolEntry] =
    &[&TRIM, &EXTEND, &STITCH, &UNSTITCH, &REVERSE_NORMAL];

pub static SURFACE_MODIFY_MENU: &[MenuEntry] = &{
    const HEAD: [MenuEntry; 10] = [
        MenuEntry::Item(&PRESS_PULL),
        MenuEntry::Item(&FILLET),
        MenuEntry::Item(&CHAMFER),
        MenuEntry::Item(&TRIM),
        MenuEntry::Item(&EXTEND),
        MenuEntry::Item(&STITCH),
        MenuEntry::Item(&UNSTITCH),
        MenuEntry::Item(&REVERSE_NORMAL),
        MenuEntry::Item(&UNTRIM),
        MenuEntry::Separator,
    ];
    const TAIL: [MenuEntry; 21] = modify_tail!();
    concat_entries::<10, 21, 31>(HEAD, TAIL)
};

// ---------------------------------------------------------------------
// UTILITIES
// ---------------------------------------------------------------------

pub const EXPORT_MESH: ToolEntry = act(
    AppAction::ExportMesh,
    Icon::ExportMesh,
    "Export Mesh",
    "Export Mesh",
    "export bodies as a mesh (STL, OBJ or 3MF) for a slicer or other software",
);
pub const SCRIPTS: ToolEntry = cmd(
    "script.run",
    Icon::Scripts,
    "Scripts and Add-Ins",
    "Scripts",
    "write and run scripts of commands (agents use the same commands through the MCP bridge)",
);
pub const AGENT: ToolEntry = act(
    AppAction::Agent,
    Icon::Agent,
    "Agent",
    "Agent",
    "drive DeuteriumCAD from an AI agent: deuteriumcad-mcp attaches to this app",
);
pub const PREFERENCES: ToolEntry = act(
    AppAction::Preferences,
    Icon::Preferences,
    "Preferences",
    "Preferences",
    "general settings and library hubs",
);
pub const COMPARE: ToolEntry = cmd(
    "inspect.compare",
    Icon::Compare,
    "Compare",
    "Compare",
    "show the differences between two designs or versions",
);
pub const VALIDATE: ToolEntry = cmd(
    "inspect.validate",
    Icon::Validate,
    "Validate",
    "Validate",
    "check bodies for topology problems",
);

// ---------------------------------------------------------------------
// FORM (contextual)
// ---------------------------------------------------------------------

pub static FORM_CREATE_PINNED: &[&ToolEntry] =
    &[&FORM_BOX, &FORM_PLANE, &FORM_CYLINDER, &FORM_SPHERE];
pub const FORM_BOX: ToolEntry = cmd("form.box", Icon::Box, "Box", "Box", "a box cage");
pub const FORM_PLANE: ToolEntry = cmd("form.plane", Icon::Patch, "Plane", "Plane", "a flat cage");
pub const FORM_CYLINDER: ToolEntry = cmd(
    "form.cylinder",
    Icon::Cylinder,
    "Cylinder",
    "Cylinder",
    "a cylinder cage",
);
pub const FORM_SPHERE: ToolEntry = cmd(
    "form.sphere",
    Icon::Sphere,
    "Sphere",
    "Sphere",
    "a sphere cage",
);
pub static FORM_CREATE_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&FORM_BOX),
    MenuEntry::Item(&FORM_PLANE),
    MenuEntry::Item(&FORM_CYLINDER),
    MenuEntry::Item(&FORM_SPHERE),
    MenuEntry::Item(&cmd(
        "form.torus",
        Icon::Torus,
        "Torus",
        "Torus",
        "a torus cage",
    )),
    MenuEntry::Item(&cmd(
        "form.quadball",
        Icon::Sphere,
        "Quadball",
        "Quadball",
        "a sphere cage of quads only",
    )),
    MenuEntry::Item(&cmd(
        "form.pipe",
        Icon::Pipe,
        "Pipe",
        "Pipe",
        "a cage along a path",
    )),
    MenuEntry::Item(&cmd(
        "form.face",
        Icon::Patch,
        "Face",
        "Face",
        "faces drawn point by point",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&cmd(
        "form.extrude",
        Icon::Extrude,
        "Extrude",
        "Extrude",
        "a cage extruded from a sketch",
    )),
    MenuEntry::Item(&cmd(
        "form.revolve",
        Icon::Revolve,
        "Revolve",
        "Revolve",
        "a cage revolved from a sketch",
    )),
    MenuEntry::Item(&cmd(
        "form.sweep",
        Icon::Sweep,
        "Sweep",
        "Sweep",
        "a cage swept along a path",
    )),
    MenuEntry::Item(&cmd(
        "form.loft",
        Icon::Loft,
        "Loft",
        "Loft",
        "a cage lofted through curves",
    )),
];

pub const EDIT_FORM: ToolEntry = cmd(
    "form.edit",
    Icon::EditForm,
    "Edit Form",
    "Edit Form",
    "move, turn and scale vertices, edges and faces with the manipulator",
);
pub const INSERT_EDGE: ToolEntry = cmd(
    "form.insert_edge",
    Icon::InsertEdge,
    "Insert Edge",
    "Insert Edge",
    "a new edge loop beside the selected edges",
);
pub const SUBDIVIDE: ToolEntry = cmd(
    "form.subdivide",
    Icon::Subdivide,
    "Subdivide",
    "Subdivide",
    "split faces into four, keeping the shape",
);
pub const CREASE: ToolEntry = cmd(
    "form.crease",
    Icon::Crease,
    "Crease",
    "Crease",
    "make the selected edges sharp",
);
pub const UNCREASE: ToolEntry = cmd(
    "form.uncrease",
    Icon::Uncrease,
    "UnCrease",
    "UnCrease",
    "make the selected edges smooth again",
);

pub static FORM_MODIFY_PINNED: &[&ToolEntry] = &[&EDIT_FORM, &INSERT_EDGE, &SUBDIVIDE, &CREASE];
pub static FORM_MODIFY_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&EDIT_FORM),
    MenuEntry::Item(&INSERT_EDGE),
    MenuEntry::Item(&SUBDIVIDE),
    MenuEntry::Item(&cmd(
        "form.insert_point",
        Icon::InsertPoint,
        "Insert Point",
        "Insert Point",
        "points on edges, joined into new edges",
    )),
    MenuEntry::Item(&cmd(
        "form.merge_edge",
        Icon::MergeEdge,
        "Merge Edge",
        "Merge Edge",
        "join two open edges",
    )),
    MenuEntry::Item(&cmd(
        "form.bridge",
        Icon::Bridge,
        "Bridge",
        "Bridge",
        "faces between two edge chains",
    )),
    MenuEntry::Item(&cmd(
        "form.fill_hole",
        Icon::FillHole,
        "Fill Hole",
        "Fill Hole",
        "close an opening with faces",
    )),
    MenuEntry::Item(&cmd(
        "form.erase_fill",
        Icon::FillHole,
        "Erase And Fill",
        "Erase And Fill",
        "replace faces with a simpler patch",
    )),
    MenuEntry::Item(&cmd(
        "form.weld",
        Icon::Coincident,
        "Weld Vertices",
        "Weld",
        "merge vertices",
    )),
    MenuEntry::Item(&cmd(
        "form.unweld",
        Icon::Break,
        "UnWeld Edges",
        "UnWeld",
        "split the cage along edges",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&CREASE),
    MenuEntry::Item(&UNCREASE),
    MenuEntry::Item(&cmd(
        "form.bevel",
        Icon::BevelEdge,
        "Bevel Edge",
        "Bevel Edge",
        "replace edges with a strip of faces",
    )),
    MenuEntry::Item(&cmd(
        "form.slide",
        Icon::SlideEdge,
        "Slide Edge",
        "Slide Edge",
        "move edges along the surface",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&cmd(
        "form.pull",
        Icon::Pull,
        "Pull",
        "Pull",
        "pull vertices onto a target body",
    )),
    MenuEntry::Item(&cmd(
        "form.flatten",
        Icon::Flatten,
        "Flatten",
        "Flatten",
        "move vertices onto a plane",
    )),
    MenuEntry::Item(&cmd(
        "form.match",
        Icon::Match,
        "Match",
        "Match",
        "fit a cage edge to an edge or curve",
    )),
    MenuEntry::Item(&cmd(
        "form.interpolate",
        Icon::Interpolate,
        "Interpolate",
        "Interpolate",
        "make the surface pass through its control points",
    )),
    MenuEntry::Item(&cmd(
        "form.thicken",
        Icon::Thicken,
        "Thicken",
        "Thicken",
        "give the form a thickness",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&cmd(
        "form.freeze",
        Icon::Freeze,
        "Freeze",
        "Freeze",
        "lock faces against edits",
    )),
    MenuEntry::Item(&cmd(
        "form.unfreeze",
        Icon::Freeze,
        "UnFreeze",
        "UnFreeze",
        "unlock faces",
    )),
    MenuEntry::Item(&cmd(
        "form.delete",
        Icon::Delete,
        "Delete",
        "Delete",
        "delete vertices, edges or faces of the cage",
    )),
];

pub static FORM_SYMMETRY_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&cmd(
        "form.mirror_internal",
        Icon::MirrorInternal,
        "Mirror - Internal",
        "Mirror",
        "edits on one side repeat on the other",
    )),
    MenuEntry::Item(&cmd(
        "form.circular_internal",
        Icon::CircularPattern,
        "Circular - Internal",
        "Circular",
        "edits repeat around an axis",
    )),
    MenuEntry::Item(&cmd(
        "form.mirror_duplicate",
        Icon::Mirror,
        "Mirror - Duplicate",
        "Mirror Dup",
        "a mirrored copy joined to the body",
    )),
    MenuEntry::Item(&cmd(
        "form.circular_duplicate",
        Icon::CircularPattern,
        "Circular - Duplicate",
        "Circular Dup",
        "copies around an axis joined to the body",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&cmd(
        "form.clear_symmetry",
        Icon::ClearSymmetry,
        "Clear Symmetry",
        "Clear",
        "edits no longer repeat",
    )),
    MenuEntry::Item(&cmd(
        "form.isolate_symmetry",
        Icon::ClearSymmetry,
        "Isolate Symmetry",
        "Isolate",
        "stop repeating edits on this body",
    )),
];

pub static FORM_UTILITIES_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&cmd(
        "form.display_mode",
        Icon::DisplayMode,
        "Display Mode",
        "Display",
        "box, control frame or smooth display",
    )),
    MenuEntry::Item(&cmd(
        "form.repair",
        Icon::RepairBody,
        "Repair Body",
        "Repair",
        "fix problems that stop the form from converting",
    )),
    MenuEntry::Item(&cmd(
        "form.make_uniform",
        Icon::MakeUniform,
        "Make Uniform",
        "Uniform",
        "even out the parameter spacing",
    )),
    MenuEntry::Item(&cmd(
        "form.convert",
        Icon::Convert,
        "Convert",
        "Convert",
        "turn a closed mesh body into a form, or the form into a plain body",
    )),
    MenuEntry::Item(&cmd(
        "form.performance",
        Icon::Preferences,
        "Enable Better Performance",
        "Performance",
        "hide the surface while the cage is edited",
    )),
];

pub const FINISH_FORM: ToolEntry = act(
    AppAction::FinishForm,
    Icon::FinishForm,
    "Finish Form",
    "Finish Form",
    "leave the FORM environment; the form becomes a body",
);

/// Joins two arrays of menu entries (const).
const fn concat_entries<const A: usize, const B: usize, const N: usize>(
    a: [MenuEntry; A],
    b: [MenuEntry; B],
) -> [MenuEntry; N] {
    let mut out = [MenuEntry::Separator; N];
    let mut i = 0;
    while i < A {
        out[i] = a[i];
        i += 1;
    }
    let mut j = 0;
    while j < B {
        out[A + j] = b[j];
        j += 1;
    }
    out
}

// ---------------------------------------------------------------------
// MESH (docs/behaviour/mesh-to-cad.md 1.4): CREATE, PREPARE,
// MODIFY in the specified order; INSPECT adds DeuteriumCAD's Mesh Info and
// Deviation. The mesh commands wait for a mesh body
// (`crate::ui::availability_in`).
// ---------------------------------------------------------------------

pub const TESSELLATE: ToolEntry = cmd(
    "mesh.tessellate",
    Icon::InsertMesh,
    "Tessellate",
    "Tessellate",
    "a mesh body from a solid or surface body",
);
pub const MESH_SECTION_SKETCH: ToolEntry = cmd(
    "mesh.section_sketch",
    Icon::Sketch,
    "Create Mesh Section Sketch",
    "Section Sketch",
    "a sketch of the curves where a plane cuts a mesh body",
);
// Lattice Infill and Surface Texture take a solid body and make a mesh body
// (there is no B-rep for a lattice or a knurl): DeuteriumCAD's own additions to
// CREATE. They wait for a body, not for a mesh body, so the tab shows them
// enabled in a design that has only solids.
pub static MESH_CREATE_PINNED: &[&ToolEntry] = &[&INSERT_MESH, &LATTICE_INFILL, &SURFACE_TEXTURE];
pub static MESH_CREATE_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&INSERT_MESH),
    MenuEntry::Item(&TESSELLATE),
    MenuEntry::Item(&MESH_SECTION_SKETCH),
    MenuEntry::Separator,
    MenuEntry::Item(&LATTICE_INFILL),
    MenuEntry::Item(&SURFACE_TEXTURE),
];

pub const MESH_REPAIR: ToolEntry = cmd(
    "mesh.repair",
    Icon::MeshInfo,
    "Repair",
    "Repair",
    "close holes, orient the triangles and remove defects of a mesh body",
);
pub const GENERATE_FACE_GROUPS: ToolEntry = cmd(
    "mesh.face_groups",
    Icon::FaceGroups,
    "Generate Face Groups",
    "Face Groups",
    "divide a mesh body into regions by the angle between neighbouring triangles; Convert \
     Mesh follows the groups",
);
pub const COMBINE_FACE_GROUPS: ToolEntry = cmd(
    "mesh.combine_face_groups",
    Icon::FaceGroups,
    "Combine Face Groups",
    "Combine Groups",
    "merge neighbouring face groups of a mesh body",
);
pub static MESH_PREPARE_PINNED: &[&ToolEntry] = &[&GENERATE_FACE_GROUPS];
pub static MESH_PREPARE_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&MESH_REPAIR),
    MenuEntry::Item(&GENERATE_FACE_GROUPS),
    MenuEntry::Item(&COMBINE_FACE_GROUPS),
];

pub const REMESH: ToolEntry = cmd(
    "mesh.remesh",
    Icon::Remesh,
    "Remesh",
    "Remesh",
    "rebuild the triangles of a mesh body evenly (or following the curvature) at a new size",
);
pub const REDUCE: ToolEntry = cmd(
    "mesh.reduce",
    Icon::Reduce,
    "Reduce",
    "Reduce",
    "fewer triangles on a mesh body: to a face count, a proportion or a tolerance",
);
pub const SMOOTH_MESH: ToolEntry = cmd(
    "mesh.smooth",
    Icon::SmoothMesh,
    "Smooth",
    "Smooth",
    "smooth a mesh body (scan noise), keeping its sharp edges and boundaries",
);
pub const CONVERT_MESH: ToolEntry = cmd(
    "mesh.convert",
    Icon::ConvertMesh,
    "Convert Mesh",
    "Convert Mesh",
    "make a B-rep body from a mesh body: prismatic, hybrid (analytic faces), faceted, or a \
     smooth patch surface (subdivision, patches, auto surface)",
);
pub static MESH_MODIFY_PINNED: &[&ToolEntry] = &[&CONVERT_MESH, &REMESH, &REDUCE, &SMOOTH_MESH];
pub static MESH_MODIFY_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&cmd(
        "mesh.direct_edit",
        Icon::Move,
        "Direct Edit",
        "Direct Edit",
        "edit the faces of a mesh body outside the history",
    )),
    MenuEntry::Item(&REMESH),
    MenuEntry::Item(&REDUCE),
    MenuEntry::Item(&cmd(
        "mesh.plane_cut",
        Icon::SplitBody,
        "Plane Cut",
        "Plane Cut",
        "trim or split a mesh body with a plane",
    )),
    MenuEntry::Item(&cmd(
        "mesh.shell",
        Icon::Shell,
        "Shell",
        "Shell",
        "hollow a mesh body",
    )),
    MenuEntry::Item(&cmd(
        "mesh.combine",
        Icon::Combine,
        "Combine",
        "Combine",
        "join, cut or intersect mesh bodies",
    )),
    MenuEntry::Item(&SMOOTH_MESH),
    MenuEntry::Item(&cmd(
        "mesh.reverse_normal",
        Icon::ReverseNormal,
        "Reverse Normal",
        "Reverse Normal",
        "flip the faces of a mesh body",
    )),
    MenuEntry::Item(&cmd(
        "mesh.erase_and_fill",
        Icon::FillSurface,
        "Erase And Fill",
        "Erase And Fill",
        "remove faces of a mesh body and fill the hole",
    )),
    MenuEntry::Item(&cmd(
        "mesh.align",
        Icon::Align,
        "Mesh Align",
        "Mesh Align",
        "align a face of a mesh body to a plane",
    )),
    MenuEntry::Item(&cmd(
        "mesh.texture_extrude",
        Icon::Thread,
        "Texture Extrude",
        "Texture",
        "raise an image's pattern from the faces of a mesh body",
    )),
    MenuEntry::Item(&cmd(
        "mesh.separate",
        Icon::SplitBody,
        "Separate",
        "Separate",
        "make each piece of a mesh body a body of its own",
    )),
    MenuEntry::Separator,
    MenuEntry::Item(&MOVE_COPY),
    MenuEntry::Item(&SCALE),
    MenuEntry::Item(&DELETE),
    MenuEntry::Separator,
    MenuEntry::Item(&CONVERT_MESH),
    MenuEntry::Separator,
    MenuEntry::Item(&MATERIAL),
    MenuEntry::Item(&APPEARANCE),
    MenuEntry::Item(&PARAMETERS),
    MenuEntry::Item(&COMPUTE_ALL),
];

pub const MESH_INFO: ToolEntry = cmd(
    "mesh.info",
    Icon::MeshInfo,
    "Mesh Info",
    "Mesh Info",
    "triangles, vertices, area, volume and whether the mesh is closed",
);
pub const DEVIATION_ANALYSIS: ToolEntry = cmd(
    "inspect.deviation",
    Icon::Deviation,
    "Deviation Analysis",
    "Deviation",
    "colour bodies by their distance from a mesh body (how well a conversion fits)",
);
pub static MESH_INSPECT_PINNED: &[&ToolEntry] = &[&MESH_INFO, &DEVIATION_ANALYSIS, &MEASURE];
pub static MESH_INSPECT_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&MESH_INFO),
    MenuEntry::Item(&DEVIATION_ANALYSIS),
    MenuEntry::Item(&FACE_GROUP_DISPLAY),
    MenuEntry::Separator,
    MenuEntry::Item(&MEASURE),
    MenuEntry::Item(&INTERFERENCE),
    MenuEntry::Item(&ZEBRA),
    MenuEntry::Item(&CURVATURE_MAP),
    MenuEntry::Item(&SECTION_ANALYSIS),
    MenuEntry::Item(&CENTER_OF_MASS),
];

// ---------------------------------------------------------------------
// Ribbons
// ---------------------------------------------------------------------

/// A panel: its pinned tools (the first `big` as large buttons, the rest
/// as small icons in two rows) and its ▾ menu.
fn panel(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    title: &'static str,
    pinned: &'static [&'static ToolEntry],
    big: usize,
    menu: &'static [MenuEntry],
) {
    crate::ui::group_menu(
        app,
        ui,
        title,
        |app, ui| {
            let big = big.min(pinned.len());
            for e in &pinned[..big] {
                crate::ui::entry_button(app, ui, e);
            }
            let rest = &pinned[big..];
            if !rest.is_empty() {
                let first = rest.len().div_ceil(2);
                crate::ui::two_rows(ui, first, rest.len(), |ui, i| {
                    crate::ui::entry_small(app, ui, rest[i]);
                });
            }
        },
        menu,
    );
}

static ASSEMBLE_PINNED: &[&ToolEntry] = &[&NEW_COMPONENT, &JOINT];
static CONSTRUCT_PINNED: &[&ToolEntry] = &[&OFFSET_PLANE, &PLANE_ANGLE, &MIDPLANE];
static INSPECT_PINNED: &[&ToolEntry] = &[
    &MEASURE,
    &SECTION_ANALYSIS,
    &INTERFERENCE,
    &ZEBRA,
    &DRAFT_ANALYSIS,
    &CURVATURE_MAP,
    &CENTER_OF_MASS,
];
static INSERT_PINNED: &[&ToolEntry] = &[&IMPORT, &INSERT_MESH, &INSERT_SVG, &INSERT_DXF];
static SELECT_PINNED: &[&ToolEntry] = &[&INVERT_SELECTION];

/// The panels every modelling tab shares after MODIFY.
fn shared_panels(app: &mut CadApp, ui: &mut egui::Ui) {
    panel(app, ui, "ASSEMBLE", ASSEMBLE_PINNED, 0, ASSEMBLE_MENU);
    panel(app, ui, "CONSTRUCT", CONSTRUCT_PINNED, 1, CONSTRUCT_MENU);
    panel(app, ui, "INSPECT", INSPECT_PINNED, 1, INSPECT_MENU);
    panel(app, ui, "INSERT", INSERT_PINNED, 1, INSERT_MENU);
    panel(app, ui, "SELECT", SELECT_PINNED, 0, SELECT_MENU);
}

/// The SOLID tab.
pub fn solid_ribbon(app: &mut CadApp, ui: &mut egui::Ui) {
    panel(app, ui, "CREATE", SOLID_CREATE_PINNED, 3, SOLID_CREATE_MENU);
    panel(app, ui, "MODIFY", SOLID_MODIFY_PINNED, 2, SOLID_MODIFY_MENU);
    shared_panels(app, ui);
}

/// The SURFACE tab.
pub fn surface_ribbon(app: &mut CadApp, ui: &mut egui::Ui) {
    panel(
        app,
        ui,
        "CREATE",
        SURFACE_CREATE_PINNED,
        3,
        SURFACE_CREATE_MENU,
    );
    panel(
        app,
        ui,
        "MODIFY",
        SURFACE_MODIFY_PINNED,
        2,
        SURFACE_MODIFY_MENU,
    );
    shared_panels(app, ui);
}

/// The MESH tab: CREATE, PREPARE and MODIFY as specified, the shared
/// ASSEMBLE and CONSTRUCT panels, INSPECT with the mesh tools first, then
/// INSERT and SELECT.
pub fn mesh_ribbon(app: &mut CadApp, ui: &mut egui::Ui) {
    panel(app, ui, "CREATE", MESH_CREATE_PINNED, 1, MESH_CREATE_MENU);
    panel(
        app,
        ui,
        "PREPARE",
        MESH_PREPARE_PINNED,
        1,
        MESH_PREPARE_MENU,
    );
    panel(app, ui, "MODIFY", MESH_MODIFY_PINNED, 1, MESH_MODIFY_MENU);
    panel(app, ui, "ASSEMBLE", ASSEMBLE_PINNED, 0, ASSEMBLE_MENU);
    panel(app, ui, "CONSTRUCT", CONSTRUCT_PINNED, 1, CONSTRUCT_MENU);
    panel(
        app,
        ui,
        "INSPECT",
        MESH_INSPECT_PINNED,
        1,
        MESH_INSPECT_MENU,
    );
    panel(app, ui, "INSERT", INSERT_PINNED, 1, INSERT_MENU);
    panel(app, ui, "SELECT", SELECT_PINNED, 0, SELECT_MENU);
}

pub const RENDER: ToolEntry = act(
    AppAction::Render,
    Icon::Render,
    "Render",
    "Render",
    "opens the Render window: a path-traced picture of the visible bodies from this view, previewed as it refines, then saved as a PNG",
);
static MAKE_PINNED: &[&ToolEntry] = &[&EXPORT_MESH, &RENDER];
pub(crate) static MAKE_MENU: &[MenuEntry] =
    &[MenuEntry::Item(&EXPORT_MESH), MenuEntry::Item(&RENDER)];
static ADDINS_PINNED: &[&ToolEntry] = &[&AGENT, &SCRIPTS];
pub(crate) static ADDINS_MENU: &[MenuEntry] = &[MenuEntry::Item(&SCRIPTS), MenuEntry::Item(&AGENT)];
static UTILITY_PINNED: &[&ToolEntry] = &[&PARAMETERS, &COMPUTE_ALL, &MODELING_MODE, &PREFERENCES];
pub(crate) static UTILITY_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&COMPARE),
    MenuEntry::Item(&VALIDATE),
    MenuEntry::Separator,
    MenuEntry::Item(&PARAMETERS),
    MenuEntry::Item(&COMPUTE_ALL),
    MenuEntry::Item(&MODELING_MODE),
    MenuEntry::Item(&PREFERENCES),
];

/// The UTILITIES tab.
pub fn utilities_ribbon(app: &mut CadApp, ui: &mut egui::Ui) {
    panel(app, ui, "MAKE", MAKE_PINNED, 2, MAKE_MENU);
    panel(app, ui, "ADD-INS", ADDINS_PINNED, 1, ADDINS_MENU);
    panel(app, ui, "UTILITY", UTILITY_PINNED, 1, UTILITY_MENU);
}

// ---------------------------------------------------------------------
// SIMULATION
// ---------------------------------------------------------------------

pub const STATIC_STRESS: ToolEntry = act(
    AppAction::Simulate(crate::sim_ui::Study::Static),
    Icon::Stress,
    "Static Stress",
    "Static Stress",
    "stresses and displacements under loads, from the body's material",
);
pub const MODAL: ToolEntry = act(
    AppAction::Simulate(crate::sim_ui::Study::Modal),
    Icon::Modal,
    "Modal Frequencies",
    "Modal",
    "natural frequencies and mode shapes",
);
pub const THERMAL: ToolEntry = act(
    AppAction::Simulate(crate::sim_ui::Study::Thermal),
    Icon::Thermal,
    "Thermal",
    "Thermal",
    "steady-state temperatures from fixed temperatures, heat and convection",
);
pub const SHAPE_OPTIMIZATION: ToolEntry = act(
    AppAction::Simulate(crate::sim_ui::Study::Shape),
    Icon::ShapeOptimization,
    "Shape Optimization",
    "Shape",
    "keep only the material the loads need (topology optimisation)",
);
pub const GENERATIVE_DESIGN: ToolEntry = act(
    AppAction::Simulate(crate::sim_ui::Study::Generative),
    Icon::ShapeOptimization,
    "Generative Design",
    "Generative",
    "grow the lightest shape that connects preserve bodies and carries the loads",
);
pub const CLEAR_RESULTS: ToolEntry = cmd(
    "simulate.clear",
    Icon::Delete,
    "Clear Results",
    "Clear",
    "stop showing the result",
);
pub static STUDY_PINNED: &[&ToolEntry] = &[
    &STATIC_STRESS,
    &MODAL,
    &THERMAL,
    &SHAPE_OPTIMIZATION,
    &GENERATIVE_DESIGN,
];
pub static STUDY_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&STATIC_STRESS),
    MenuEntry::Item(&MODAL),
    MenuEntry::Item(&THERMAL),
    MenuEntry::Item(&SHAPE_OPTIMIZATION),
    MenuEntry::Item(&GENERATIVE_DESIGN),
];
pub static RESULTS_PINNED: &[&ToolEntry] = &[&CLEAR_RESULTS];
pub static RESULTS_MENU: &[MenuEntry] =
    &[MenuEntry::Item(&CLEAR_RESULTS), MenuEntry::Item(&MATERIAL)];

/// The SIMULATION tab.
pub fn simulation_ribbon(app: &mut CadApp, ui: &mut egui::Ui) {
    panel(app, ui, "STUDY", STUDY_PINNED, 5, STUDY_MENU);
    panel(app, ui, "RESULTS", RESULTS_PINNED, 1, RESULTS_MENU);
}

static FORM_SYMMETRY_PINNED: &[&ToolEntry] = &[];
static FORM_UTILITIES_PINNED: &[&ToolEntry] = &[];

/// The FORM contextual tab.
pub fn form_ribbon(app: &mut CadApp, ui: &mut egui::Ui) {
    panel(app, ui, "CREATE", FORM_CREATE_PINNED, 2, FORM_CREATE_MENU);
    panel(app, ui, "MODIFY", FORM_MODIFY_PINNED, 1, FORM_MODIFY_MENU);
    panel(
        app,
        ui,
        "SYMMETRY",
        FORM_SYMMETRY_PINNED,
        0,
        FORM_SYMMETRY_MENU,
    );
    panel(
        app,
        ui,
        "UTILITIES",
        FORM_UTILITIES_PINNED,
        0,
        FORM_UTILITIES_MENU,
    );
    panel(app, ui, "CONSTRUCT", CONSTRUCT_PINNED, 1, CONSTRUCT_MENU);
    panel(app, ui, "INSPECT", INSPECT_PINNED, 1, INSPECT_MENU);
    crate::ui::last_group(ui, "FINISH FORM", |ui| {
        let r = ui.add(
            crate::ui::RibbonButton::new(
                FINISH_FORM.icon,
                FINISH_FORM.caption,
                "Finish Form - leave the FORM environment",
            )
            .fill(egui::Color32::from_rgb(45, 110, 60)),
        );
        crate::ui::mark(ui, ("ribbon", "Finish Form"), r.rect);
        if r.clicked() {
            run_app(app, AppAction::FinishForm);
        }
    });
}

/// Every panel menu of the Design workspace ribbon, with the sketch CREATE
/// and MODIFY menus: where the ribbon's tools are listed.
pub fn all_menus() -> [&'static [MenuEntry]; 20] {
    [
        SOLID_CREATE_MENU,
        SOLID_MODIFY_MENU,
        SURFACE_CREATE_MENU,
        SURFACE_MODIFY_MENU,
        ASSEMBLE_MENU,
        CONSTRUCT_MENU,
        INSPECT_MENU,
        INSERT_MENU,
        SELECT_MENU,
        FORM_CREATE_MENU,
        FORM_MODIFY_MENU,
        FORM_SYMMETRY_MENU,
        FORM_UTILITIES_MENU,
        MAKE_MENU,
        ADDINS_MENU,
        UTILITY_MENU,
        STUDY_MENU,
        RESULTS_MENU,
        crate::ui::CREATE_MENU,
        crate::ui::MODIFY_MENU,
    ]
}

/// The tools of a menu, those in families and submenus included.
pub fn menu_tools(menu: &'static [MenuEntry]) -> Vec<&'static ToolEntry> {
    let mut out = Vec::new();
    for e in menu {
        match *e {
            MenuEntry::Item(t) => out.push(t),
            MenuEntry::Inline(f) | MenuEntry::Family(f) => out.extend(f.variants.iter()),
            MenuEntry::Group(_, _, items) => out.extend(items.iter()),
            MenuEntry::Separator => {}
        }
    }
    out
}

/// The ribbon tool of an application action's shortcut id (`app:…`).
pub fn app_entry(id: &str) -> Option<&'static ToolEntry> {
    all_menus()
        .into_iter()
        .flat_map(menu_tools)
        .find(|e| matches!(e.action, Action::App(a) if crate::keymap::app_id(a) == id))
}
