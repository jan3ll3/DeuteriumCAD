//! The tools with a dialog of the `crate::tool_dialog` contract: for each,
//! its command, title, selection fields (in the specified order) and values, and
//! when it runs. The few tools whose command needs more than its fields
//! (Move's pivot, Silhouette Split's direction, Remove's one feature per
//! body) are handled here too, so the dialog itself stays generic.

use super::{Field, Input, Item, Run};
use crate::app::CadApp;
use crate::selector::{BodyKind as K, Pending, Takes};
use cad_api::body_id_to_string;
use cad_doc::{BodyId, FeatureId};
use serde_json::{Value, json};

/// A tool of the table.
#[derive(Clone, Debug)]
pub struct ToolSpec {
    /// The command it runs.
    pub command: &'static str,
    /// The dialog's title.
    pub title: &'static str,
    /// Its selection fields, in dialog order.
    pub inputs: Vec<Input>,
    /// Its values (argument, label, default).
    pub values: Vec<(&'static str, &'static str, String)>,
    /// Its flags (argument, label, default).
    pub flags: Vec<(&'static str, &'static str, bool)>,
    /// When the command runs.
    pub run: Run,
    /// The inputs move with the preview.
    pub moves: bool,
}

impl ToolSpec {
    fn new(command: &'static str, title: &'static str, inputs: Vec<Input>) -> ToolSpec {
        ToolSpec {
            command,
            title,
            inputs,
            values: Vec::new(),
            flags: Vec::new(),
            run: Run::Preview,
            moves: false,
        }
    }

    fn value(mut self, key: &'static str, label: &'static str, v: &str) -> ToolSpec {
        self.values.push((key, label, v.to_string()));
        self
    }

    fn flag(mut self, key: &'static str, label: &'static str, on: bool) -> ToolSpec {
        self.flags.push((key, label, on));
        self
    }

    fn on_ok(mut self) -> ToolSpec {
        self.run = Run::OnOk;
        self
    }

    fn moves(mut self) -> ToolSpec {
        self.moves = true;
        self
    }

    /// The waiting dialog of the tool, its fields empty. A tool that makes
    /// bodies names them (blank: the default name, shown as a hint).
    pub fn pending(mut self, app: &CadApp) -> Pending {
        if cad_api::makes_bodies(self.command) {
            self.values.push(("body_name", "Body Name", String::new()));
            if self.command == "model.split_body" {
                self.values
                    .push(("split_name", "Split Body Name", String::new()));
            }
        }
        Pending {
            command: self.command,
            title: self.title,
            fields: self.values,
            flags: self.flags,
            inputs: self.inputs.into_iter().map(Field::new).collect(),
            active: None,
            error: None,
            run: self.run,
            moves: self.moves,
            deferred: false,
            note: None,
            selection: app.session.selection.clone(),
            extra: serde_json::Map::new(),
        }
    }
}

use Input as I;

const fn bodies(prompt: &'static str) -> Input {
    I::many("bodies", "Objects", Takes::Bodies(K::Any), prompt)
}

/// Every tool of the table (for the audits).
#[cfg(test)]
pub fn names() -> Vec<&'static str> {
    let mut out = vec![
        "component.create",
        "model.base_feature",
        "model.revolve",
        "model.sweep",
        "surface.sweep",
        "model.loft",
        "surface.loft",
        "model.pipe",
        "surface.pipe",
        "model.rib",
        "model.web",
        "model.emboss",
        "model.hole",
        "model.thread",
        "generate.lattice",
        "generate.texture",
        "model.pattern_linear",
        "model.pattern_circular",
        "model.pattern_path",
        "model.pattern_variable",
        "model.mirror",
        "surface.thicken",
        "model.boundary_fill",
        "model.fillet",
        "model.chamfer",
        "model.press_pull",
        "model.shell",
        "model.draft",
        "model.offset_face",
        "model.scale",
        "model.combine",
        "model.replace_face",
        "model.split_face",
        "model.split_body",
        "model.silhouette_split",
        "deform.bend",
        "deform.twist",
        "deform.taper",
        "deform.shear",
        "model.lattice",
        "model.move",
        "model.align",
        "edit.delete",
        "body.delete",
        "surface.extrude",
        "surface.revolve",
        "surface.patch",
        "surface.offset",
        "surface.ruled",
        "surface.extend",
        "surface.trim",
        "surface.untrim",
        "surface.fill",
        "surface.stitch",
        "surface.unstitch",
        "surface.reverse_normal",
        "model.plane_offset",
        "assemble.rigid_group",
        "inspect.interference",
        "inspect.curvature_comb",
        "inspect.deviation",
        "inspect.compare",
        "sensor.add",
        "insert.decal",
        "insert.canvas",
        "mesh.face_groups",
        "mesh.convert",
        "mesh.reduce",
        "mesh.remesh",
        "mesh.smooth",
    ];
    for c in CONSTRUCT {
        out.push(c);
    }
    out
}

/// The construction and joint tools (their fields come from
/// `crate::construct_ui::slots`).
const CONSTRUCT: [&str; 22] = [
    "model.plane_angled",
    "model.plane_tangent",
    "model.plane_midplane",
    "model.plane_perpendicular",
    "model.plane_two_edges",
    "model.plane_three_points",
    "model.plane_along_path",
    "model.axis_cylinder",
    "model.axis_perpendicular",
    "model.axis_two_planes",
    "model.axis_two_points",
    "model.axis_edge",
    "model.point_vertex",
    "model.point_two_edges",
    "model.point_three_planes",
    "model.point_center",
    "model.point_edge_plane",
    "model.point_along_path",
    "model.ucs",
    "assemble.joint",
    "assemble.as_built_joint",
    "assemble.joint_origin",
];

/// The tool `name` (a command, or `deform.<kind>`).
pub fn spec(name: &str) -> Option<ToolSpec> {
    use Takes::*;
    let t = ToolSpec::new;
    let sketch = |key, label, prompt| I::one(key, label, Sketch, prompt);
    Some(match name {
        // ----- SOLID > CREATE -----
        "component.create" => t(
            "component.create",
            "New Component",
            vec![
                I::many(
                    "bodies",
                    "Bodies",
                    Bodies(K::All),
                    "select the bodies to put in the component (none: an empty component)",
                )
                .optional(),
            ],
        )
        .value("name", "Name", "")
        .on_ok(),
        "model.base_feature" => t(
            "model.base_feature",
            "Create Base Feature",
            vec![bodies("select the bodies to capture")],
        )
        .on_ok(),
        // Revolve with no sketch to revolve: the profile picked makes it.
        "model.revolve" => t(
            "model.revolve",
            "Revolve",
            vec![I::many(
                "profiles",
                "Profile",
                SketchProfile,
                "select a sketch profile to revolve",
            )],
        )
        .value("angle", "Angle", "360"),
        "model.sweep" | "surface.sweep" => t(
            if name == "model.sweep" {
                "model.sweep"
            } else {
                "surface.sweep"
            },
            "Sweep",
            vec![
                sketch("sketch", "Profile", "select the profile sketch"),
                sketch("path", "Path", "select the path sketch"),
            ],
        ),
        "model.loft" | "surface.loft" => t(
            if name == "model.loft" {
                "model.loft"
            } else {
                "surface.loft"
            },
            "Loft",
            vec![
                I::many(
                    "sections",
                    "Profiles",
                    Sketch,
                    "select two or more section sketches, in order",
                )
                .min(2),
            ],
        ),
        "model.pipe" | "surface.pipe" => t(
            if name == "model.pipe" {
                "model.pipe"
            } else {
                "surface.pipe"
            },
            "Pipe",
            vec![sketch("path", "Path", "select the path sketch")],
        ),
        "model.rib" | "model.web" => t(
            if name == "model.rib" {
                "model.rib"
            } else {
                "model.web"
            },
            if name == "model.rib" { "Rib" } else { "Web" },
            vec![sketch(
                "sketch",
                "Curves",
                "select the sketch with the open lines where the wall goes",
            )],
        )
        // What a first run that finds no face needs (the feature's dialog
        // has them too): the other way, or a depth.
        .value("thickness", "Thickness", "2 mm")
        .value("extent", "Extent Type", "to_next")
        .value("depth", "Depth", "5 mm")
        .flag("flip", "Flip Direction", false),
        "model.emboss" => t(
            "model.emboss",
            "Emboss",
            vec![
                sketch(
                    "sketch",
                    "Sketch Profiles",
                    "select the sketch with the profiles or text",
                ),
                I::many("faces", "Faces", Faces, "select the faces to emboss on"),
            ],
        ),
        "model.hole" => t(
            "model.hole",
            "Hole",
            vec![
                I::one(
                    "face",
                    "Position",
                    FacePoint,
                    "select the face where the hole goes (where you click)",
                )
                .or("sketch"),
                I::one(
                    "sketch",
                    "Sketch Points",
                    Sketch,
                    "or select a sketch with points or circles",
                )
                .or("face"),
            ],
        )
        // A hole that misses the body drills the other way.
        .flag("flip", "Flip Direction", false),
        "model.thread" => t(
            "model.thread",
            "Thread",
            vec![I::many(
                "faces",
                "Faces",
                Faces,
                "select cylindrical faces (a shaft or a hole)",
            )],
        ),
        "generate.lattice" => t(
            "generate.lattice",
            "Lattice Infill",
            vec![I::one(
                "body",
                "Body",
                Bodies(K::Solid),
                "select the body to fill",
            )],
        )
        .value("type", "Type", "")
        .on_ok(),
        "generate.texture" => t(
            "generate.texture",
            "Surface Texture",
            vec![I::one(
                "body",
                "Body",
                Bodies(K::Solid),
                "select the body to texture",
            )],
        )
        .value("pattern", "Pattern", "")
        .on_ok(),
        "model.pattern_linear" => t(
            "model.pattern_linear",
            "Rectangular Pattern",
            vec![bodies("select the bodies to pattern")],
        )
        .value("count", "Quantity", "3")
        .value("spacing", "Distance", "30"),
        "model.pattern_circular" => t(
            "model.pattern_circular",
            "Circular Pattern",
            vec![bodies("select the bodies to pattern")],
        )
        .value("count", "Quantity", "6"),
        "model.pattern_path" => t(
            "model.pattern_path",
            "Pattern on Path",
            vec![
                bodies("select the bodies to pattern"),
                sketch("path", "Path", "select the path sketch"),
            ],
        )
        .value("count", "Quantity", "5"),
        "model.pattern_variable" => t(
            "model.pattern_variable",
            "Variable Pattern",
            vec![bodies("select the bodies to pattern")],
        )
        .value("count", "Quantity", "5"),
        "model.mirror" => t(
            "model.mirror",
            "Mirror",
            vec![
                bodies("select the bodies to mirror"),
                I::one(
                    "plane",
                    "Mirror Plane",
                    Plane,
                    "select the mirror plane or a planar face",
                ),
            ],
        ),
        "surface.thicken" => t(
            "surface.thicken",
            "Thicken",
            vec![I::many(
                "bodies",
                "Faces",
                Bodies(K::Sheet),
                "select surface bodies to thicken",
            )],
        )
        .value("thickness", "Thickness", "1"),
        "model.boundary_fill" => t(
            "model.boundary_fill",
            "Boundary Fill",
            vec![
                I::many(
                    "tools",
                    "Tools",
                    Bodies(K::Any),
                    "select the tool bodies that close in the space",
                ),
                I::many(
                    "planes",
                    "Planes",
                    Plane,
                    "and the construction planes that close it (optional)",
                )
                .optional(),
            ],
        ),
        // ----- SOLID > MODIFY -----
        "model.fillet" => t(
            "model.fillet",
            "Fillet",
            vec![I::many(
                "edges",
                "Edges",
                BlendEdges,
                "select the edges or faces to round",
            )],
        )
        .value("radius", "Radius", "1 mm")
        .value("length2", "Length 2", "1 mm")
        .flag("two_lengths", "Two Lengths", false)
        .flag("flip", "Flip", false)
        .flag("tangent_chain", "Tangent Chain", true)
        // Off by default: trimming touching tools against each other can
        // take minutes on a prism's top, and Auto Limit repeats it for
        // every size it tries.
        .flag("resolve_overlaps", "Resolve Overlaps", false)
        .flag("auto_limit", "Auto Limit", true)
        .flag("deform_beyond_limit", "Deform Beyond Limit", false),
        "model.chamfer" => t(
            "model.chamfer",
            "Chamfer",
            vec![I::many(
                "edges",
                "Edges",
                BlendEdges,
                "select the edges or faces to chamfer",
            )],
        )
        .value("distance", "Distance", "1 mm")
        .flag("tangent_chain", "Tangent Chain", true)
        .flag("resolve_overlaps", "Resolve Overlaps", false)
        .flag("auto_limit", "Auto Limit", true),
        "model.shell" => t(
            "model.shell",
            "Shell",
            vec![
                I::many("faces", "Faces", Faces, "select the faces to open").or("body"),
                I::one(
                    "body",
                    "Body",
                    Bodies(K::Solid),
                    "or select a body to hollow closed",
                )
                .or("faces"),
            ],
        )
        .value("thickness", "Inside Thickness", "1 mm"),
        "model.draft" => t(
            "model.draft",
            "Draft",
            vec![I::many("faces", "Faces", Faces, "select the faces to tilt")],
        )
        .value("angle", "Angle", "3 deg"),
        // Press Pull of faces (its first pick decides when nothing is
        // selected, `dialogs::press_pull`): an Offset Face.
        "model.press_pull" => t(
            "model.press_pull",
            "Press Pull",
            vec![I::many(
                "faces",
                "Faces",
                Faces,
                "select the faces to offset",
            )],
        )
        .value("distance", "Distance", "1 mm"),
        "model.offset_face" => t(
            "model.offset_face",
            "Offset Face",
            vec![I::many("faces", "Faces", Faces, "select the faces to move")],
        )
        .value("distance", "Distance", "1 mm"),
        "model.scale" => t(
            "model.scale",
            "Scale",
            vec![I::many(
                "bodies",
                "Entities",
                Bodies(K::Any),
                "select the bodies to scale",
            )],
        )
        .value("factor", "Scale Factor", "1")
        .moves(),
        "model.combine" => t(
            "model.combine",
            "Combine",
            vec![
                I::one(
                    "target",
                    "Target Body",
                    Bodies(K::Solid),
                    "select the target body",
                ),
                I::many(
                    "tools",
                    "Tool Bodies",
                    Bodies(K::Solid),
                    "select the tool bodies",
                ),
            ],
        )
        .value("operation", "Operation", "join")
        .flag("keep_tools", "Keep Tools", false),
        "model.replace_face" => t(
            "model.replace_face",
            "Replace Face",
            vec![
                I::many(
                    "faces",
                    "Source Faces",
                    Faces,
                    "select the faces to replace",
                ),
                I::one(
                    "target",
                    "Target Face",
                    Plane,
                    "select the target face or plane",
                ),
            ],
        ),
        "model.split_face" => t(
            "model.split_face",
            "Split Face",
            vec![
                I::many(
                    "faces",
                    "Faces to Split",
                    Faces,
                    "select the faces to split",
                ),
                I::one(
                    "tool",
                    "Splitting Tool",
                    PlaneOrLine,
                    "select the splitting plane, a planar face or a straight edge",
                ),
            ],
        )
        // DeuteriumCAD's own: the cut moved along the plane's normal, or turned
        // about a line tool (`shows_value`).
        .value("offset", "Offset", "0 mm")
        .value("angle", "Angle", "0 deg"),
        "model.split_body" => t(
            "model.split_body",
            "Split Body",
            vec![
                I::one(
                    "body",
                    "Body to Split",
                    Bodies(K::Any),
                    "select the body to split",
                ),
                I::one(
                    "tool",
                    "Splitting Tool",
                    PlaneOrLine,
                    "select the splitting plane, a planar face or a straight edge",
                ),
            ],
        )
        .value("offset", "Offset", "0 mm")
        .value("angle", "Angle", "0 deg"),
        "model.silhouette_split" => t(
            "model.silhouette_split",
            "Silhouette Split",
            vec![
                I::many("faces", "Faces", Faces, "select the round faces to split").or("body"),
                I::one("body", "Body", Bodies(K::Any), "or select the body").or("faces"),
            ],
        )
        // Where the outline is seen from: the camera's axis at first
        // (`after_prefill`), any axis when that one fails.
        .value("direction", "View Direction", "Z"),
        "deform.bend" | "deform.twist" | "deform.taper" | "deform.shear" => t(
            "model.deform",
            match name {
                "deform.bend" => "Bend",
                "deform.twist" => "Twist",
                "deform.taper" => "Taper",
                _ => "Shear",
            },
            vec![bodies("select the bodies to deform")],
        )
        .moves(),
        "model.lattice" => t(
            "model.lattice",
            "Lattice",
            vec![bodies("select the bodies to deform")],
        )
        .moves(),
        "model.move" => t(
            "model.move",
            "Move/Copy",
            vec![bodies("select the bodies to move")],
        )
        .moves(),
        "model.align" => t(
            "model.align",
            "Align",
            vec![
                I::one(
                    "from",
                    "From",
                    FaceOrEdge,
                    "select a face or an edge of the body to move",
                ),
                I::one(
                    "to",
                    "To",
                    FaceEdgeOrPlane,
                    "select the face, edge or plane to align it to",
                ),
            ],
        )
        .moves(),
        "edit.delete" => t(
            "edit.delete",
            "Delete",
            vec![I::many(
                "objects",
                "Objects to Delete",
                Objects,
                "select what to delete",
            )],
        )
        .on_ok(),
        "body.delete" => t(
            "body.delete",
            "Remove",
            vec![I::many(
                "bodies",
                "Bodies",
                Bodies(K::All),
                "select the bodies to remove",
            )],
        )
        .on_ok(),
        // ----- SURFACE -----
        "surface.extrude" => t(
            "surface.extrude",
            "Extrude",
            vec![sketch(
                "sketch",
                "Profiles",
                "select the sketch whose curves to extrude",
            )],
        )
        .value("distance", "Distance", "10"),
        "surface.revolve" => t(
            "surface.revolve",
            "Revolve",
            vec![sketch("sketch", "Profile", "select the sketch to revolve")],
        ),
        "surface.patch" => t(
            "surface.patch",
            "Patch",
            vec![sketch(
                "sketch",
                "Boundary",
                "select the sketch whose closed profiles to fill",
            )],
        ),
        "surface.offset" => t(
            "surface.offset",
            "Offset",
            vec![
                I::many("faces", "Faces", Faces, "select the faces to offset").or("body"),
                I::one("body", "Body", Bodies(K::Any), "or select a body").or("faces"),
            ],
        )
        .value("distance", "Distance", "2"),
        "surface.ruled" => t(
            "surface.ruled",
            "Ruled",
            vec![I::many(
                "edges",
                "Edges",
                Edges,
                "select the edges to rule from",
            )],
        )
        .value("distance", "Distance", "5"),
        "surface.extend" => t(
            "surface.extend",
            "Extend",
            vec![I::many(
                "edges",
                "Edges",
                Edges,
                "select open edges of a surface body",
            )],
        )
        .value("distance", "Distance", "5"),
        "surface.trim" => t(
            "surface.trim",
            "Trim",
            vec![
                I::one(
                    "body",
                    "Surface",
                    Bodies(K::Sheet),
                    "select the surface to trim",
                ),
                I::one(
                    "tool",
                    "Trimming Tool",
                    PlaneOrBody,
                    "select the trimming plane, a planar face or a solid",
                ),
            ],
        ),
        "surface.untrim" => t(
            "surface.untrim",
            "Untrim",
            vec![
                I::many(
                    "faces",
                    "Faces",
                    Faces,
                    "select the faces whose holes to fill",
                )
                .or("body"),
                I::one(
                    "body",
                    "Surface",
                    Bodies(K::Sheet),
                    "or select a surface body",
                )
                .or("faces"),
            ],
        ),
        "surface.fill" => t(
            "surface.fill",
            "Fill",
            vec![I::one(
                "body",
                "Surface",
                Bodies(K::Sheet),
                "select the surface whose opening to close",
            )],
        ),
        "surface.stitch" => t(
            "surface.stitch",
            "Stitch",
            vec![
                I::many(
                    "bodies",
                    "Stitch Surfaces",
                    Bodies(K::Sheet),
                    "select two or more surface bodies",
                )
                .min(2),
            ],
        )
        // Surfaces further apart than the default need it raised first.
        .value("tolerance", "Tolerance", "0.01 mm"),
        "surface.unstitch" => t(
            "surface.unstitch",
            "Unstitch",
            vec![I::many(
                "bodies",
                "Faces/Bodies",
                Bodies(K::Any),
                "select the bodies to unstitch",
            )],
        ),
        "surface.reverse_normal" => t(
            "surface.reverse_normal",
            "Reverse Normal",
            vec![I::many(
                "bodies",
                "Surface Bodies",
                Bodies(K::Sheet),
                "select the surface bodies to flip",
            )],
        ),
        // ----- CONSTRUCT -----
        "model.plane_offset" => t(
            "model.plane_offset",
            "Offset Plane",
            vec![I::one(
                "base",
                "Plane",
                Plane,
                "select a plane or a planar face",
            )],
        )
        .value("distance", "Distance", "10"),
        n if CONSTRUCT.contains(&n) => {
            let (title, slots) = crate::construct_ui::slots(n)?;
            let command = CONSTRUCT.iter().copied().find(|c| *c == n)?;
            let mut inputs: Vec<Input> = slots
                .into_iter()
                .map(|s| I::one(s.key, s.label, Construct(s.want), ""))
                .collect();
            if command == "assemble.as_built_joint" {
                inputs.insert(
                    0,
                    I::one(
                        "component",
                        "Component",
                        Bodies(K::All),
                        "select a body of the component to move",
                    ),
                );
            }
            t(command, title, inputs)
        }
        // ----- ASSEMBLE -----
        "assemble.rigid_group" => t(
            "assemble.rigid_group",
            "Rigid Group",
            vec![
                I::many(
                    "bodies",
                    "Components",
                    Bodies(K::All),
                    "select bodies of two or more components",
                )
                .min(2),
            ],
        ),
        // ----- INSPECT, UTILITIES -----
        "inspect.interference" => t(
            "inspect.interference",
            "Interference",
            vec![
                I::many(
                    "bodies",
                    "Objects",
                    Bodies(K::All),
                    "select the bodies to check (none: every visible body)",
                )
                .optional(),
            ],
        )
        .flag("coincident", "Include Coincident Faces", false)
        .on_ok(),
        // An analysis whose input the selection did not give (the comb's
        // edges, the deviation's mesh): OK makes it and opens its dialog
        // (`crate::analysis_ui::create`).
        "inspect.curvature_comb" => t(
            "inspect.curvature_comb",
            "Curvature Comb Analysis",
            vec![I::many("edges", "Edges", Edges, "select the edges to comb")],
        )
        .on_ok(),
        "inspect.deviation" => t(
            "inspect.deviation",
            "Deviation Analysis",
            vec![
                I::one(
                    "reference",
                    "Reference",
                    Bodies(K::Mesh),
                    "select the mesh to measure from",
                ),
                I::many(
                    "bodies",
                    "Bodies",
                    Bodies(K::Any),
                    "select the bodies to colour (none: every body)",
                )
                .optional(),
            ],
        )
        .on_ok(),
        "inspect.compare" => t(
            "inspect.compare",
            "Compare",
            vec![
                I::one("a", "First Body", Bodies(K::All), "select the first body"),
                I::one(
                    "b",
                    "Second Body",
                    Bodies(K::All),
                    "select the body to compare it with",
                ),
            ],
        )
        .on_ok(),
        "sensor.add" => t(
            "sensor.add",
            "Sensor",
            vec![I::many(
                "bodies",
                "Bodies",
                Bodies(K::All),
                "select the body (two for a distance)",
            )],
        )
        .value("quantity", "Quantity", "")
        .value("name", "Name", "")
        .value("min", "Minimum", "")
        .value("max", "Maximum", "")
        .on_ok(),
        // ----- INSERT -----
        "insert.decal" => t(
            "insert.decal",
            "Decal",
            vec![I::one(
                "face",
                "Face",
                Faces,
                "select the face to put the image on",
            )],
        )
        .value("path", "Image", ""),
        "insert.canvas" => t(
            "insert.canvas",
            "Canvas",
            vec![I::one(
                "plane",
                "Plane",
                Plane,
                "select the plane or planar face for the image",
            )],
        )
        .value("path", "Image", ""),
        // ----- MESH -----
        "mesh.face_groups" | "mesh.convert" | "mesh.reduce" | "mesh.remesh" | "mesh.smooth" => {
            let (command, title) = match name {
                "mesh.face_groups" => ("mesh.face_groups", "Generate Face Groups"),
                "mesh.convert" => ("mesh.convert", "Convert Mesh"),
                "mesh.reduce" => ("mesh.reduce", "Reduce"),
                "mesh.remesh" => ("mesh.remesh", "Remesh"),
                _ => ("mesh.smooth", "Smooth"),
            };
            t(
                command,
                title,
                vec![I::one(
                    "body",
                    "Mesh body",
                    Bodies(K::Mesh),
                    "select the mesh body",
                )],
            )
        }
        // ----- UTILITIES > MAKE -----
        crate::export_mesh::TOOL => crate::export_mesh::spec(),
        _ => return None,
    })
}

/// What value `key` of `command`'s dialog is chosen from (value, label), when
/// it is chosen from a list rather than typed (Export Mesh's Format, Units
/// and Refinement; Combine's Operation, a Sensor's Quantity, a Rib's
/// Extent Type, Silhouette Split's View Direction). The labels are the
/// feature dialog's (`crate::wording`).
pub fn choices(command: &str, key: &str) -> Option<Vec<(&'static str, &'static str)>> {
    if command == crate::export_mesh::COMMAND {
        return crate::export_mesh::choices(key);
    }
    Some(match (command, key) {
        ("model.combine", "operation") => {
            vec![("join", "Join"), ("cut", "Cut"), ("intersect", "Intersect")]
        }
        ("sensor.add", "quantity") => vec![
            ("mass", "Mass"),
            ("volume", "Volume"),
            ("area", "Area"),
            ("distance", "Distance"),
        ],
        ("model.rib" | "model.web", "extent") => vec![("to_next", "To Next"), ("depth", "Depth")],
        ("model.silhouette_split", "direction") => vec![("X", "X"), ("Y", "Y"), ("Z", "Z")],
        _ => return None,
    })
}

/// The values of a waiting dialog not shown now (a Rib's Depth while its
/// Extent Type is To Next).
pub fn hidden_values(p: &Pending) -> &'static [&'static str] {
    let to_next = p
        .fields
        .iter()
        .any(|(k, _, v)| *k == "extent" && v == "to_next");
    if matches!(p.command, "model.rib" | "model.web") && to_next {
        &["depth"]
    } else {
        &[]
    }
}

/// The values chosen from lists, to tell when one changed.
pub fn chosen(p: &Pending) -> Vec<String> {
    p.fields
        .iter()
        .filter(|(k, _, _)| choices(p.command, k).is_some())
        .map(|(_, _, v)| v.clone())
        .collect()
}

/// After the selection went into the fields: what a tool takes from it in
/// its own way (Draft's pull direction among the faces, the quantity a
/// Sensor watches), and the sketch being edited for a sketch field.
pub fn after_prefill(app: &CadApp, p: &mut Pending) {
    crate::export_mesh::after_prefill(app, p);
    if p.command == "model.silhouette_split" {
        let axis = camera_axis(app);
        for (k, _, v) in &mut p.fields {
            if *k == "direction" {
                *v = axis.into();
            }
        }
    }
    if p.command == "model.draft" {
        let faces: Vec<cad_api::FaceRef> = p.inputs[0]
            .held
            .iter()
            .filter_map(|i| match i {
                Item::Face(b, n) => Some(cad_api::FaceRef { body: *b, name: *n }),
                _ => None,
            })
            .collect();
        if let Some(a) = crate::dialogs::draft_args_for(app, &faces)
            && let Some(neutral) = a.get("neutral").filter(|n| n.is_object())
        {
            // A face square to the others: the pull direction.
            let rest: Vec<&str> = a["faces"]
                .as_array()
                .map(|l| l.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            p.inputs[0].held.retain(|i| match i {
                Item::Face(b, n) => rest.contains(&super::reference(*b, *n).as_str()),
                _ => false,
            });
            p.extra.insert("neutral".into(), neutral.clone());
        }
    }
    if p.command == "sensor.add" {
        let two = held_bodies(p).len() >= 2;
        for (k, _, v) in &mut p.fields {
            if *k == "quantity" && v.is_empty() {
                *v = if two { "distance" } else { "mass" }.into();
            }
        }
    }
    for f in &mut p.inputs {
        if !f.held.is_empty() {
            continue;
        }
        match f.input.takes {
            Takes::Sketch if f.input.required => {
                if let Some(s) = app.session.active_sketch
                    && f.input.key != "path"
                {
                    f.held.push(Item::Sketch(s));
                }
            }
            _ => {}
        }
    }
}

/// Does the waiting dialog `p` show its value `key` (and pass it to its
/// command)? A split's Angle only once its splitting tool is a line (a
/// straight edge or an axis), as the feature's dialog shows it.
pub fn shows_value(p: &Pending, key: &str) -> bool {
    match (p.command, key) {
        ("model.split_face" | "model.split_body", "angle") => p.inputs.iter().any(|f| {
            f.input.key == "tool" && f.held.first().is_some_and(|i| !matches!(i, Item::Plane(_)))
        }),
        _ => true,
    }
}

/// The values changed in the feature's dialog that still apply once a field
/// of the tool changed (`super::rerun`): a split's Angle is dropped when its
/// splitting tool is no longer a line (a plane takes no angle).
pub fn keep_edits(p: &Pending, edits: &mut serde_json::Map<String, Value>) {
    edits.retain(|k, _| shows_value(p, k));
}

/// Are the values a tool needs typed (Decal's and Canvas's image)?
pub fn values_ready(p: &Pending) -> bool {
    p.fields
        .iter()
        .all(|(k, _, v)| !is_file(p.command, k) || !v.trim().is_empty())
}

/// Is value `key` of `command` a file (chosen, not typed)?
pub fn is_file(command: &str, key: &str) -> bool {
    matches!(command, "insert.decal" | "insert.canvas") && key == "path"
}

/// Choose… of a file value: the native file chooser, when the application
/// may open one. Returns whether a file was chosen.
pub fn choose_file(app: &mut CadApp, p: &mut Pending) -> bool {
    if !app.native_dialog_allowed(p.title) {
        return false;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = rfd::FileDialog::new()
        .set_title(p.title)
        .add_filter("Image (PNG, JPEG)", &["png", "jpg", "jpeg"])
        .pick_file()
    {
        for (k, _, v) in &mut p.fields {
            if is_file(p.command, k) {
                *v = path.display().to_string();
            }
        }
        return true;
    }
    false
}

/// The fields of the feature's dialog a tool's own fields stand for (they
/// are left out of it).
pub fn hidden_fields(command: &str) -> &'static [&'static str] {
    match command {
        "mesh.face_groups" | "mesh.convert" | "mesh.reduce" | "mesh.remesh" | "mesh.smooth" => {
            &["targets"]
        }
        _ => &[],
    }
}

/// The middle of the boxes of bodies.
fn middle(app: &CadApp, bodies: &[BodyId]) -> cad_math::DVec3 {
    let mut bb = cad_math::Aabb3::EMPTY;
    for b in bodies {
        if let Some(body) = app.session.document.body(*b) {
            bb.add_box(&body.bbox());
        }
    }
    if bb.is_empty() {
        cad_math::DVec3::ZERO
    } else {
        bb.center()
    }
}

fn held_bodies(p: &Pending) -> Vec<BodyId> {
    p.inputs
        .iter()
        .flat_map(|f| f.held.iter())
        .filter_map(|i| match i {
            Item::Body(b) => Some(*b),
            _ => None,
        })
        .collect()
}

/// The arguments a tool's command takes besides its fields and values:
/// Move's pivot (the middle of the bodies, where the manipulator's triad
/// stands), a pattern's direction, the type of a deformation, Silhouette
/// Split's direction (where the camera looks from), Delete's tab, a
/// Revolve's axis (the sketch's centerline, else its Y axis).
pub fn hidden_args(app: &CadApp, p: &Pending) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = p
        .extra
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    match p.command {
        "model.move" => {
            let c = middle(app, &held_bodies(p));
            out.push(("translation".into(), json!([0.0, 0.0, 0.0])));
            out.push(("axis_origin".into(), json!([c.x, c.y, c.z])));
        }
        "model.pattern_linear" => out.push(("direction".into(), json!([1.0, 0.0, 0.0]))),
        "model.pattern_variable" => {
            out.push(("translation".into(), json!(["i*20", "0", "0"])));
        }
        "model.deform" => out.push(("type".into(), json!(p.title.to_lowercase()))),
        "model.silhouette_split" => out.push(("direction".into(), json!(camera_axis(app)))),
        "sensor.add"
            if p.fields
                .iter()
                .any(|(k, _, v)| *k == "quantity" && v.trim().is_empty()) =>
        {
            let q = if held_bodies(p).len() >= 2 {
                "distance"
            } else {
                "mass"
            };
            out.push(("quantity".into(), json!(q)));
        }
        "model.draft" if !p.extra.contains_key("neutral") => {
            let faces: Vec<cad_api::FaceRef> = p.inputs[0]
                .held
                .iter()
                .filter_map(|i| match i {
                    Item::Face(b, n) => Some(cad_api::FaceRef { body: *b, name: *n }),
                    _ => None,
                })
                .collect();
            if let Some(a) = crate::dialogs::draft_args_for(app, &faces)
                && let Some(n) = a.get("neutral")
            {
                out.push(("neutral".into(), n.clone()));
            }
        }
        "model.revolve" => {
            let sketch = p.inputs[0].held.iter().find_map(|i| match i {
                Item::Profile(s, _) => Some(*s),
                _ => None,
            });
            if let Some(s) = sketch {
                let (o, d) = revolve_axis(app, s);
                out.push(("axis_origin".into(), json!(o)));
                out.push(("axis_dir".into(), json!(d)));
            }
        }
        _ => {}
    }
    out
}

/// The world axis the camera looks along most (Silhouette Split's first
/// view direction).
fn camera_axis(app: &CadApp) -> &'static str {
    let d = app.camera.forward();
    if d.z.abs() >= d.x.abs().max(d.y.abs()) {
        "Z"
    } else if d.y.abs() >= d.x.abs() {
        "Y"
    } else {
        "X"
    }
}

/// A sketch's centerline is pre-picked as a Revolve's axis; without a
/// single one the sketch's Y axis stands in.
pub fn revolve_axis(app: &CadApp, sketch: FeatureId) -> ([f64; 2], [f64; 2]) {
    app.session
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
        .unwrap_or(([0.0, 0.0], [0.0, 1.0]))
}

/// Runs the tool's command (one undo step for what it does): most tools
/// run it as it is; Remove runs one per body, Delete deletes what its field
/// holds as the Delete key does, Rigid Group takes the components of its
/// bodies, As-built Joint the component of its body, Decal its face.
pub fn run_command(
    app: &mut CadApp,
    p: &Pending,
    command: &str,
    mut args: Value,
) -> Result<Value, cad_api::ApiError> {
    match command {
        // To Next: the depth row is hidden and not sent.
        "model.rib" | "model.web" if args["extent"] == "to_next" => {
            if let Some(a) = args.as_object_mut() {
                a.remove("depth");
            }
            app.run(command, args)
        }
        "body.delete" => {
            let depth = app.session.document.undo_depth();
            let mut last = Ok(json!({}));
            for b in held_bodies(p) {
                last = app.run("body.delete", json!({"body": body_id_to_string(b)}));
                if last.is_err() {
                    break;
                }
            }
            app.session.document.collapse_undo(depth);
            last
        }
        "edit.delete" => {
            let sel = &mut app.session.selection;
            sel.clear();
            for f in &p.inputs {
                for i in &f.held {
                    match i {
                        Item::Body(b) => sel.bodies.push(*b),
                        Item::Face(b, n) => sel.faces.push(cad_api::FaceRef { body: *b, name: *n }),
                        Item::Feature(id) | Item::Sketch(id) => sel.features.push(*id),
                        _ => {}
                    }
                }
            }
            app.delete_selection();
            Ok(json!({}))
        }
        "assemble.rigid_group" => {
            let mut comps: Vec<u32> = Vec::new();
            for b in held_bodies(p) {
                if let Some(c) = app.session.document.component_of(b)
                    && !comps.contains(&c.id)
                {
                    comps.push(c.id);
                }
            }
            app.run("assemble.rigid_group", json!({"components": comps}))
        }
        "assemble.as_built_joint" => {
            if let Some(b) = args
                .get("component")
                .and_then(|v| cad_api::parse_body_id(v).ok())
                && let Some(c) = app.session.document.component_of(b)
            {
                args["component"] = json!(c.id);
            }
            app.run(command, args)
        }
        "insert.decal" => {
            if let Some(f) = args
                .get("face")
                .and_then(|v| v.as_array())
                .and_then(|l| l.first())
                .cloned()
            {
                args["face"] = f;
            }
            app.run(command, args)
        }
        "inspect.compare" => {
            if let (Some(a), Some(b)) = (args.get("a").cloned(), args.get("b").cloned()) {
                app.session.selection.bodies = [a, b]
                    .iter()
                    .filter_map(|v| cad_api::parse_body_id(v).ok())
                    .collect();
            }
            app.run(command, json!({}))
        }
        // Export Mesh: the Save dialog first.
        crate::export_mesh::COMMAND => crate::export_mesh::run(app, args),
        _ => app.run(command, args),
    }
}

/// What the status bar says once a tool that runs on OK has run.
pub fn after_ok(app: &mut CadApp, p: &Pending, v: &Value) {
    match p.command {
        "inspect.interference" => app.interference = Some(v.clone()),
        "inspect.curvature_comb" | "inspect.deviation" => crate::analysis_ui::adopt(app, v),
        "inspect.compare" => {
            app.status = if v["same"] == true {
                "Compare: the bodies match".into()
            } else {
                format!(
                    "Compare: the second body adds {:.3} mm³ and lacks {:.3} mm³",
                    v["added"].as_f64().unwrap_or(0.0),
                    v["removed"].as_f64().unwrap_or(0.0)
                )
            };
        }
        "component.create" => {
            let n = v["component"]["name"].as_str().unwrap_or("Component");
            let empty = p.inputs.iter().all(|f| f.held.is_empty());
            app.status = if empty {
                format!("{n}: a new empty component, active (new bodies go into it)")
            } else {
                format!("{n}: a new component of the selected bodies")
            };
        }
        "body.delete" => {
            let n = held_bodies(p).len();
            app.status = format!("Remove: {n} bod{}", if n == 1 { "y" } else { "ies" });
        }
        "model.base_feature" => {
            app.status =
                "Base Feature: the bodies no longer depend on the features before it".into();
        }
        crate::export_mesh::COMMAND => crate::export_mesh::after_ok(app, v),
        _ => {}
    }
}
