//! Sketch tools, their modes and the live geometry of the entity being drawn.
//!
//! Everything here is pure: given the clicks placed so far, the (snapped)
//! cursor and the values the user locked in the on-screen value boxes,
//! [`resolve`] computes the preview shapes, the boxes to show, the position
//! the next click would place and, when that click completes the tool, the
//! [`Spec`] of the entity to create. [`crate::sketch_commit`] turns a
//! [`Spec`] into `cad-api` commands.

use cad_doc::Parameters;
use cad_math::{ANGULAR_TOL, LINEAR_TOL, Tolerance, Vec2};
use cad_sketch::entity::circumcircle;
use cad_sketch::{ConstraintTool, EntityId};
use serde_json::{Value, json};
use std::f64::consts::{PI, TAU};

// ---------------------------------------------------------------------
// Tools and modes
// ---------------------------------------------------------------------

/// Line variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineMode {
    /// Chained segments between picked points.
    #[default]
    TwoPoint,
    /// The midpoint of the line, then one end.
    Midpoint,
}

/// Spline variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplineMode {
    /// A curve through the picked points.
    #[default]
    FitPoint,
    /// The picked points are the control polygon of the curve.
    ControlPoint,
}

/// Rectangle variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RectangleMode {
    /// Two opposite corners (axis aligned).
    #[default]
    TwoPoint,
    /// Two points for one edge, a third for the other side.
    ThreePoint,
    /// Centre and a corner.
    Center,
}

/// Circle variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CircleMode {
    /// Centre and a point on the circle.
    #[default]
    CenterDiameter,
    /// Both ends of a diameter.
    TwoPoint,
    /// Three points on the circle.
    ThreePoint,
    /// Tangent to two curves, with a radius.
    TwoTangent,
    /// Tangent to three curves.
    ThreeTangent,
}

/// Arc variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArcMode {
    /// Start, end and a point on the arc.
    #[default]
    ThreePoint,
    /// Centre, start and end.
    CenterPoint,
    /// Tangent to the end of an existing curve.
    Tangent,
}

/// Polygon variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PolygonMode {
    /// Vertices on a circle (the circle is the circumscribed circle).
    #[default]
    Inscribed,
    /// Edges tangent to a circle.
    Circumscribed,
    /// Both ends of one edge.
    Edge,
}

/// Slot variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlotMode {
    /// Both arc centres, then the width.
    #[default]
    CenterToCenter,
    /// Both extreme ends, then the width.
    Overall,
    /// Slot centre and one arc centre, then the width.
    CenterPoint,
    /// Curved slot through three points.
    ThreePointArc,
    /// Curved slot about a centre.
    CenterPointArc,
}

/// The Project / Include tools that bring outside geometry into a sketch
/// (spec 3.16); each has a small dialog, see
/// `crate::sketch_mode::project`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjectMode {
    /// Model edges, vertices, faces, body outlines and other sketches'
    /// curves flattened onto the sketch plane (`sketch.project`).
    #[default]
    Project,
    /// Where the sketch plane cuts faces or bodies (`sketch.intersect`).
    Intersect,
    /// Model geometry at its true position (`sketch.include`).
    Include,
}

/// Sketch tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SketchTool {
    /// Select and drag.
    #[default]
    Select,
    /// Line (chained), or midpoint line.
    Line(LineMode),
    /// Rectangle.
    Rectangle(RectangleMode),
    /// Circle.
    Circle(CircleMode),
    /// Arc.
    Arc(ArcMode),
    /// Spline: fit point or control point.
    Spline(SplineMode),
    /// Point.
    Point,
    /// Regular polygon.
    Polygon(PolygonMode),
    /// Slot.
    Slot(SlotMode),
    /// Ellipse.
    Ellipse,
    /// Conic curve: both ends, the apex, the rho value.
    Conic,
    /// Text: the Text dialog, with the frame corners or the path picked on
    /// the canvas (`crate::sketch_mode::text`).
    Text,
    /// Dimension.
    Dimension,
    /// Sketch fillet.
    Fillet,
    /// Trim a curve at its intersections.
    Trim,
    /// Extend a curve to the next one.
    Extend,
    /// Break a curve at a point.
    Break,
    /// Offset curves.
    Offset,
    /// Mirror about a line.
    Mirror,
    /// Rectangular pattern.
    RectangularPattern,
    /// Circular pattern.
    CircularPattern,
    /// Sketch chamfer (the type lives in [`crate::sketch_mode::ModifyState`]).
    Chamfer,
    /// Scale geometry about a point.
    Scale,
    /// Move, rotate or copy geometry (the mode lives in the modify state).
    Move,
    /// Blend Curve: join the ends of two curves with a smooth spline (the
    /// continuity, G1 or G2, lives in the modify options).
    Blend,
    /// Project, Intersect or Include 3D Geometry: a dialog plus picks of
    /// model and other sketches' geometry.
    Project(ProjectMode),
    /// A constraint tool of the CONSTRAINTS panel: pick the geometry, the
    /// constraint is applied once the picks are complete, the tool stays
    /// (`crate::sketch_mode::constrain`).
    Constraint(ConstraintTool),
}

/// A mode button: the tool it selects and how to present it.
#[derive(Clone, Copy, Debug)]
pub struct ModeInfo {
    /// Tool (with mode) selected by the button.
    pub tool: SketchTool,
    /// Button label.
    pub label: &'static str,
    /// Tooltip.
    pub tip: &'static str,
    /// Does the command layer provide this mode already?
    pub wired: bool,
}

const fn mi(tool: SketchTool, label: &'static str, tip: &'static str, wired: bool) -> ModeInfo {
    ModeInfo {
        tool,
        label,
        tip,
        wired,
    }
}

const LINE_MODES: &[ModeInfo] = &[
    mi(
        SketchTool::Line(LineMode::TwoPoint),
        "Line",
        "Line: click the start, then each end point",
        true,
    ),
    mi(
        SketchTool::Line(LineMode::Midpoint),
        "Midpoint",
        "Midpoint line: click the midpoint, then an end point",
        true,
    ),
];

const SPLINE_MODES: &[ModeInfo] = &[
    mi(
        SketchTool::Spline(SplineMode::FitPoint),
        "Fit point",
        "Fit point spline: the curve passes through the points",
        true,
    ),
    mi(
        SketchTool::Spline(SplineMode::ControlPoint),
        "Control point",
        "Control point spline: the points form the control polygon",
        true,
    ),
];

const RECT_MODES: &[ModeInfo] = &[
    mi(
        SketchTool::Rectangle(RectangleMode::TwoPoint),
        "2-point",
        "Two-point rectangle: opposite corners",
        true,
    ),
    mi(
        SketchTool::Rectangle(RectangleMode::ThreePoint),
        "3-point",
        "Three-point rectangle: one edge, then the width",
        true,
    ),
    mi(
        SketchTool::Rectangle(RectangleMode::Center),
        "Center",
        "Center rectangle: centre and a corner",
        true,
    ),
];

const CIRCLE_MODES: &[ModeInfo] = &[
    mi(
        SketchTool::Circle(CircleMode::CenterDiameter),
        "Center",
        "Center-diameter circle",
        true,
    ),
    mi(
        SketchTool::Circle(CircleMode::TwoPoint),
        "2-point",
        "Two-point circle: both ends of a diameter",
        true,
    ),
    mi(
        SketchTool::Circle(CircleMode::ThreePoint),
        "3-point",
        "Three-point circle",
        true,
    ),
    mi(
        SketchTool::Circle(CircleMode::TwoTangent),
        "2-tangent",
        "Two-tangent circle: click two lines, then the radius and side",
        true,
    ),
    mi(
        SketchTool::Circle(CircleMode::ThreeTangent),
        "3-tangent",
        "Three-tangent circle: click three lines",
        true,
    ),
];

const ARC_MODES: &[ModeInfo] = &[
    mi(
        SketchTool::Arc(ArcMode::ThreePoint),
        "3-point",
        "Three-point arc: start, end, point on the arc",
        true,
    ),
    mi(
        SketchTool::Arc(ArcMode::CenterPoint),
        "Center",
        "Center-point arc: centre, start, end",
        true,
    ),
    mi(
        SketchTool::Arc(ArcMode::Tangent),
        "Tangent",
        "Tangent arc: click the end of a line or arc, then the end of the arc",
        true,
    ),
];

const POLYGON_MODES: &[ModeInfo] = &[
    mi(
        SketchTool::Polygon(PolygonMode::Inscribed),
        "Inscribed",
        "Polygon inscribed in a circle (vertex on the circle)",
        true,
    ),
    mi(
        SketchTool::Polygon(PolygonMode::Circumscribed),
        "Circumscribed",
        "Polygon circumscribed about a circle (edge on the circle)",
        true,
    ),
    mi(
        SketchTool::Polygon(PolygonMode::Edge),
        "Edge",
        "Polygon from one edge",
        true,
    ),
];

const SLOT_MODES: &[ModeInfo] = &[
    mi(
        SketchTool::Slot(SlotMode::CenterToCenter),
        "Center to center",
        "Slot from arc centre to arc centre",
        true,
    ),
    mi(
        SketchTool::Slot(SlotMode::Overall),
        "Overall",
        "Slot from end to end (overall length)",
        true,
    ),
    mi(
        SketchTool::Slot(SlotMode::CenterPoint),
        "Center point",
        "Slot from its centre and one arc centre",
        true,
    ),
    mi(
        SketchTool::Slot(SlotMode::ThreePointArc),
        "3-point arc",
        "Curved slot through three points on its centre arc",
        true,
    ),
    mi(
        SketchTool::Slot(SlotMode::CenterPointArc),
        "Center arc",
        "Curved slot about a centre: centre, start, end",
        true,
    ),
];

impl SketchTool {
    /// The tool with its mode replaced by the family default; used to
    /// compare tools regardless of mode.
    pub fn family(self) -> SketchTool {
        match self {
            SketchTool::Line(_) => SketchTool::Line(LineMode::default()),
            SketchTool::Spline(_) => SketchTool::Spline(SplineMode::default()),
            SketchTool::Rectangle(_) => SketchTool::Rectangle(RectangleMode::default()),
            SketchTool::Circle(_) => SketchTool::Circle(CircleMode::default()),
            SketchTool::Arc(_) => SketchTool::Arc(ArcMode::default()),
            SketchTool::Polygon(_) => SketchTool::Polygon(PolygonMode::default()),
            SketchTool::Slot(_) => SketchTool::Slot(SlotMode::default()),
            SketchTool::Project(_) => SketchTool::Project(ProjectMode::default()),
            other => other,
        }
    }

    /// Are both tools of the same family (mode ignored)?
    pub fn same_family(self, other: SketchTool) -> bool {
        self.family() == other.family()
    }

    /// Mode buttons of the tool's family (empty for tools without modes).
    pub fn modes(self) -> &'static [ModeInfo] {
        match self {
            SketchTool::Line(_) => LINE_MODES,
            SketchTool::Spline(_) => SPLINE_MODES,
            SketchTool::Rectangle(_) => RECT_MODES,
            SketchTool::Circle(_) => CIRCLE_MODES,
            SketchTool::Arc(_) => ARC_MODES,
            SketchTool::Polygon(_) => POLYGON_MODES,
            SketchTool::Slot(_) => SLOT_MODES,
            _ => &[],
        }
    }

    /// Does the command layer provide the tool's command right now? The
    /// answer comes from the command registry, so a tool whose command lands
    /// later (the chamfer, scale and move commands were added separately)
    /// turns on by itself.
    pub fn is_wired(self) -> bool {
        match self.command() {
            None => true,
            Some((name, _)) => cad_api::find_command(name).is_some(),
        }
    }

    /// Does the tool have settings beyond its modes that live in the option
    /// row (a type selector, a toggle)? `sketch_mode::mode_row` draws them,
    /// so a toolbar shows the row for tools with modes or options.
    pub fn has_options(self) -> bool {
        matches!(
            self,
            SketchTool::Chamfer | SketchTool::Offset | SketchTool::Blend
        )
    }

    /// Does the tool edit existing geometry (the modify and pattern tools)?
    pub fn is_modify(self) -> bool {
        matches!(
            self,
            SketchTool::Fillet
                | SketchTool::Chamfer
                | SketchTool::Trim
                | SketchTool::Extend
                | SketchTool::Break
                | SketchTool::Offset
                | SketchTool::Mirror
                | SketchTool::RectangularPattern
                | SketchTool::CircularPattern
                | SketchTool::Scale
                | SketchTool::Move
                | SketchTool::Blend
        )
    }

    /// Is the tool one of the two tangent-circle modes?
    pub fn is_tangent_circle(self) -> bool {
        matches!(
            self,
            SketchTool::Circle(CircleMode::TwoTangent | CircleMode::ThreeTangent)
        )
    }

    /// Is the tool a Create tool that draws a shape (spec 3.1 to 3.11,
    /// the tangent circles included)? `Enter` with no typed value and `Esc`
    /// end these at once, keeping what they made (spec 2.1).
    pub fn is_create(self) -> bool {
        self.is_drawing() || self.is_tangent_circle()
    }

    /// Command name and `mode` argument a finished entity of this tool maps
    /// to once the command exists (`None` for the modes the existing
    /// commands cover without a `mode` argument).
    pub fn command(self) -> Option<(&'static str, Option<&'static str>)> {
        Some(match self {
            SketchTool::Select | SketchTool::Dimension => return None,
            SketchTool::Line(LineMode::TwoPoint) => ("sketch.line", None),
            SketchTool::Line(LineMode::Midpoint) => ("sketch.line", Some("midpoint")),
            SketchTool::Rectangle(RectangleMode::TwoPoint) => ("sketch.rectangle", None),
            SketchTool::Rectangle(RectangleMode::ThreePoint) => {
                ("sketch.rectangle", Some("three_point"))
            }
            SketchTool::Rectangle(RectangleMode::Center) => ("sketch.rectangle", Some("center")),
            SketchTool::Circle(CircleMode::CenterDiameter) => ("sketch.circle", None),
            SketchTool::Circle(CircleMode::TwoPoint) => ("sketch.circle", Some("two_point")),
            SketchTool::Circle(CircleMode::ThreePoint) => ("sketch.circle", Some("three_point")),
            SketchTool::Circle(CircleMode::TwoTangent) => ("sketch.circle", Some("two_tangent")),
            SketchTool::Circle(CircleMode::ThreeTangent) => {
                ("sketch.circle", Some("three_tangent"))
            }
            SketchTool::Arc(ArcMode::ThreePoint | ArcMode::CenterPoint) => ("sketch.arc", None),
            SketchTool::Arc(ArcMode::Tangent) => ("sketch.arc", Some("tangent")),
            SketchTool::Spline(SplineMode::FitPoint) => ("sketch.spline", None),
            SketchTool::Spline(SplineMode::ControlPoint) => {
                ("sketch.spline", Some("control_point"))
            }
            SketchTool::Point => ("sketch.point", None),
            SketchTool::Polygon(PolygonMode::Edge) => ("sketch.polygon", Some("edge")),
            SketchTool::Polygon(_) => ("sketch.polygon", None),
            SketchTool::Slot(SlotMode::CenterToCenter) => ("sketch.slot", None),
            SketchTool::Slot(SlotMode::Overall) => ("sketch.slot", Some("overall")),
            SketchTool::Slot(SlotMode::CenterPoint) => ("sketch.slot", Some("center_point")),
            SketchTool::Slot(SlotMode::ThreePointArc) => ("sketch.slot", Some("three_point_arc")),
            SketchTool::Slot(SlotMode::CenterPointArc) => ("sketch.slot", Some("center_point_arc")),
            SketchTool::Ellipse => ("sketch.ellipse", None),
            SketchTool::Conic => ("sketch.conic", None),
            SketchTool::Text => ("sketch.text", None),
            SketchTool::Fillet => ("sketch.fillet", None),
            SketchTool::Trim => ("sketch.trim", None),
            SketchTool::Extend => ("sketch.extend", None),
            SketchTool::Break => ("sketch.break", None),
            SketchTool::Offset => ("sketch.offset", None),
            SketchTool::Mirror => ("sketch.mirror", None),
            SketchTool::RectangularPattern => ("sketch.pattern_rectangular", None),
            SketchTool::CircularPattern => ("sketch.pattern_circular", None),
            SketchTool::Chamfer => ("sketch.chamfer", None),
            SketchTool::Scale => ("sketch.scale", None),
            SketchTool::Move => ("sketch.move", None),
            SketchTool::Blend => ("sketch.blend", None),
            SketchTool::Project(ProjectMode::Project) => ("sketch.project", None),
            SketchTool::Project(ProjectMode::Intersect) => ("sketch.intersect", None),
            SketchTool::Project(ProjectMode::Include) => ("sketch.include", None),
            SketchTool::Constraint(_) => ("sketch.constrain", None),
        })
    }

    /// The tool a palette command activates.
    pub fn from_command(name: &str) -> Option<SketchTool> {
        Some(match name {
            "sketch.line" => SketchTool::Line(LineMode::default()),
            "sketch.rectangle" => SketchTool::Rectangle(RectangleMode::default()),
            "sketch.circle" => SketchTool::Circle(CircleMode::default()),
            "sketch.arc" => SketchTool::Arc(ArcMode::default()),
            "sketch.spline" => SketchTool::Spline(SplineMode::default()),
            "sketch.point" => SketchTool::Point,
            "sketch.polygon" => SketchTool::Polygon(PolygonMode::default()),
            "sketch.slot" => SketchTool::Slot(SlotMode::default()),
            "sketch.ellipse" => SketchTool::Ellipse,
            "sketch.conic" => SketchTool::Conic,
            "sketch.text" => SketchTool::Text,
            "sketch.set_dimension" => SketchTool::Dimension,
            "sketch.fillet" => SketchTool::Fillet,
            "sketch.trim" => SketchTool::Trim,
            "sketch.extend" => SketchTool::Extend,
            "sketch.break" => SketchTool::Break,
            "sketch.offset" => SketchTool::Offset,
            "sketch.mirror" => SketchTool::Mirror,
            "sketch.pattern_rectangular" => SketchTool::RectangularPattern,
            "sketch.pattern_circular" => SketchTool::CircularPattern,
            "sketch.chamfer" => SketchTool::Chamfer,
            "sketch.scale" => SketchTool::Scale,
            "sketch.move" => SketchTool::Move,
            "sketch.blend" => SketchTool::Blend,
            "sketch.project" => SketchTool::Project(ProjectMode::Project),
            "sketch.intersect" => SketchTool::Project(ProjectMode::Intersect),
            "sketch.include" => SketchTool::Project(ProjectMode::Include),
            _ => return None,
        })
    }

    /// Does the tool create geometry from clicks in the plane (so the
    /// cursor snaps and a preview is drawn)?
    pub fn is_drawing(self) -> bool {
        !matches!(
            self,
            SketchTool::Select
                | SketchTool::Dimension
                | SketchTool::Project(_)
                | SketchTool::Constraint(_)
                | SketchTool::Text
        ) && !self.picks_curves()
    }

    /// Is the tool driven by clicking existing curves (tangent circles and
    /// the modify tools) instead of placing points? Such tools highlight the
    /// curve under the cursor.
    pub fn picks_curves(self) -> bool {
        self.is_tangent_circle() || self.is_modify()
    }

    /// Clicks that complete one entity; `None` for tools that end on
    /// Enter / double-click (line chains, splines).
    pub fn clicks_needed(self) -> Option<usize> {
        match self {
            SketchTool::Line(LineMode::TwoPoint)
            | SketchTool::Spline(_)
            | SketchTool::Constraint(_) => None,
            SketchTool::Line(LineMode::Midpoint) => Some(2),
            SketchTool::Point => Some(1),
            SketchTool::Rectangle(RectangleMode::ThreePoint) => Some(3),
            SketchTool::Rectangle(_) => Some(2),
            SketchTool::Circle(
                CircleMode::ThreePoint | CircleMode::TwoTangent | CircleMode::ThreeTangent,
            ) => Some(3),
            SketchTool::Circle(_) => Some(2),
            SketchTool::Arc(ArcMode::Tangent) => Some(2),
            SketchTool::Arc(_) => Some(3),
            SketchTool::Polygon(PolygonMode::Edge) => Some(3),
            SketchTool::Polygon(_) => Some(2),
            SketchTool::Slot(SlotMode::ThreePointArc | SlotMode::CenterPointArc) => Some(4),
            SketchTool::Slot(_) => Some(3),
            SketchTool::Ellipse | SketchTool::Conic => Some(3),
            SketchTool::Fillet | SketchTool::Chamfer | SketchTool::Scale => Some(3),
            SketchTool::Offset
            | SketchTool::Mirror
            | SketchTool::Break
            | SketchTool::Move
            | SketchTool::Blend
            | SketchTool::RectangularPattern
            | SketchTool::CircularPattern => Some(2),
            _ => Some(1),
        }
    }

    /// The key that starts the tool in sketch mode (`""` when it has none):
    /// what tooltips, the menu and the palette show. `CadApp::handle_shortcuts`
    /// binds the keys. `P` is Project, and Point, Arc and
    /// Spline have no key (`A` is Appearance and `Q` Press Pull).
    pub fn shortcut(self) -> &'static str {
        match self {
            SketchTool::Line(_) => "L",
            SketchTool::Rectangle(_) => "R",
            SketchTool::Circle(_) => "C",
            SketchTool::Project(ProjectMode::Project) => "P",
            SketchTool::Dimension => "D",
            SketchTool::Trim => "T",
            SketchTool::Offset => "O",
            SketchTool::Move => "M",
            _ => "",
        }
    }

    /// Short name for the status bar and the mode row.
    pub fn name(self) -> &'static str {
        match self {
            SketchTool::Select => "Select",
            SketchTool::Line(LineMode::TwoPoint) => "Line",
            SketchTool::Line(LineMode::Midpoint) => "Midpoint Line",
            SketchTool::Rectangle(_) => "Rectangle",
            SketchTool::Circle(_) => "Circle",
            SketchTool::Arc(_) => "Arc",
            SketchTool::Spline(SplineMode::FitPoint) => "Spline",
            SketchTool::Spline(SplineMode::ControlPoint) => "Control Point Spline",
            SketchTool::Point => "Point",
            SketchTool::Polygon(_) => "Polygon",
            SketchTool::Slot(_) => "Slot",
            SketchTool::Ellipse => "Ellipse",
            SketchTool::Conic => "Conic Curve",
            SketchTool::Text => "Text",
            SketchTool::Dimension => "Dimension",
            SketchTool::Fillet => "Fillet",
            SketchTool::Trim => "Trim",
            SketchTool::Extend => "Extend",
            SketchTool::Break => "Break",
            SketchTool::Offset => "Offset",
            SketchTool::Mirror => "Mirror",
            SketchTool::RectangularPattern => "Rectangular pattern",
            SketchTool::CircularPattern => "Circular pattern",
            SketchTool::Chamfer => "Chamfer",
            SketchTool::Scale => "Scale",
            SketchTool::Move => "Move/Copy",
            SketchTool::Blend => "Blend Curve",
            SketchTool::Project(ProjectMode::Project) => "Project",
            SketchTool::Project(ProjectMode::Intersect) => "Intersect",
            SketchTool::Project(ProjectMode::Include) => "Include 3D Geometry",
            SketchTool::Constraint(t) => t.name(),
        }
    }

    /// Hint for each click of the tool, in order.
    pub fn steps(self) -> &'static [&'static str] {
        match self {
            SketchTool::Select => &[
                "Click to select (Ctrl toggles, Shift adds), drag empty space to box-select, drag a point or curve to move it, right-click for constraints",
            ],
            SketchTool::Line(LineMode::TwoPoint) => &[
                "Click the start point",
                "Click the next point; click the start to close, a double-click or the check mark ends the chain, Enter ends the tool (drag from the last point for a tangent arc, type a value and Tab for length and angle)",
            ],
            SketchTool::Line(LineMode::Midpoint) => &[
                "Click the midpoint of the line",
                "Click an end point (the other end mirrors it through the midpoint); type a value and Tab for length and angle",
            ],
            SketchTool::Rectangle(RectangleMode::TwoPoint) => {
                &["Click the first corner", "Click the opposite corner"]
            }
            SketchTool::Rectangle(RectangleMode::ThreePoint) => &[
                "Click the first corner",
                "Click the second corner of the first edge",
                "Click a point for the other side",
            ],
            SketchTool::Rectangle(RectangleMode::Center) => &["Click the centre", "Click a corner"],
            SketchTool::Circle(CircleMode::CenterDiameter) => {
                &["Click the centre", "Click a point on the circle"]
            }
            SketchTool::Circle(CircleMode::TwoPoint) => {
                &["Click the first end of a diameter", "Click the other end"]
            }
            SketchTool::Circle(CircleMode::ThreePoint) => &[
                "Click the first point on the circle",
                "Click the second point",
                "Click the third point",
            ],
            SketchTool::Circle(CircleMode::TwoTangent) => &[
                "Click the first line",
                "Click the second line",
                "Click for the radius and side; type a radius to lock it",
            ],
            SketchTool::Circle(CircleMode::ThreeTangent) => &[
                "Click the first line",
                "Click the second line",
                "Click the third line",
            ],
            SketchTool::Arc(ArcMode::ThreePoint) => &[
                "Click the start",
                "Click the end",
                "Click a point on the arc",
            ],
            SketchTool::Arc(ArcMode::CenterPoint) => {
                &["Click the centre", "Click the start", "Click the end"]
            }
            SketchTool::Arc(ArcMode::Tangent) => &[
                "Click the end point of a line or arc",
                "Click the end of the arc",
            ],
            SketchTool::Spline(SplineMode::FitPoint) => &[
                "Click the first fit point",
                "Click fit points; click the first point to close the spline, a double-click or the check mark finishes it, Enter finishes it and ends the tool",
            ],
            SketchTool::Spline(SplineMode::ControlPoint) => &[
                "Click the first control point",
                "Click control points; a double-click or the check mark finishes the spline, Enter finishes it and ends the tool",
            ],
            SketchTool::Point => &["Click to place a point"],
            SketchTool::Polygon(PolygonMode::Inscribed) => &["Click the centre", "Click a vertex"],
            SketchTool::Polygon(PolygonMode::Circumscribed) => {
                &["Click the centre", "Click the middle of an edge"]
            }
            SketchTool::Polygon(PolygonMode::Edge) => &[
                "Click the first end of an edge",
                "Click the other end; type a value and Tab for length and angle",
                "Click the side of the edge the polygon goes on; type the number of sides",
            ],
            SketchTool::Slot(SlotMode::CenterToCenter) => &[
                "Click the first centre",
                "Click the second centre",
                "Click for the width",
            ],
            SketchTool::Slot(SlotMode::Overall) => &[
                "Click one end",
                "Click the other end",
                "Click for the width",
            ],
            SketchTool::Slot(SlotMode::CenterPoint) => &[
                "Click the centre of the slot",
                "Click an arc centre",
                "Click for the width",
            ],
            SketchTool::Slot(SlotMode::ThreePointArc) => &[
                "Click the start of the slot",
                "Click the end of the slot",
                "Click a point on the slot arc",
                "Click for the width",
            ],
            SketchTool::Slot(SlotMode::CenterPointArc) => &[
                "Click the centre of the arc",
                "Click the start of the slot",
                "Click the end of the slot",
                "Click for the width",
            ],
            SketchTool::Ellipse => &[
                "Click the centre",
                "Click the end of the major axis",
                "Click a point on the ellipse; type a minor radius to lock it",
            ],
            SketchTool::Conic => &[
                "Click the start of the conic",
                "Click the end",
                "Click the apex, where the end tangents meet; Tab to type rho (0 to 1, 0.5 is a parabola)",
            ],
            SketchTool::Text => &[
                "Click a corner of the text frame (or pick the path for Text On Path)",
                "Click the opposite corner, type the text and press OK",
            ],
            SketchTool::Dimension => &[
                "Click a line, circle, arc or point to dimension",
                "Click a second entity, or click where the dimension goes",
                "Click where the dimension goes",
            ],
            SketchTool::Fillet => &[
                "Click the first line or arc, or a corner point",
                "Click the second line or arc",
                "Type a radius or click to create the fillet",
            ],
            SketchTool::Chamfer => &[
                "Click the first line, or a corner point",
                "Click the second line",
                "Type the distances or click to create the chamfer",
            ],
            SketchTool::Trim => {
                &["Click the part of a curve to remove; drag across several curves"]
            }
            SketchTool::Extend => {
                &["Click near the end of a curve to extend it; drag across several curves"]
            }
            SketchTool::Break => &[
                "Click where a curve should be split",
                "Click the second break point of the circle or closed spline; Enter or Esc uses the opposite point",
            ],
            SketchTool::Offset => &[
                "Click a curve to offset (its chain follows when Chain selection is on)",
                "Move to a side, type a distance, then click or press Enter; Shift+click adds curves",
            ],
            SketchTool::Mirror => &[
                "Click the curves to mirror (Shift+click adds more), then the mirror line",
                "Click the mirror line",
            ],
            SketchTool::RectangularPattern => &[
                "Select the curves to pattern",
                "Set the pattern in the dialog and press OK",
            ],
            SketchTool::CircularPattern => &[
                "Select the curves to pattern",
                "Click the centre, set the pattern in the dialog and press OK",
            ],
            SketchTool::Scale => &[
                "Select the curves to scale",
                "Click the point to scale from",
                "Move the cursor or type a factor, then click",
            ],
            SketchTool::Move => &[
                "Click the curves and points to move",
                "Drag the manipulator or the selection, or type the values; OK or Enter applies",
            ],
            SketchTool::Blend => &[
                "Click a curve near the end to blend from (Tangent or Curvature in the palette)",
                "Click a second curve near the end to blend to; click the first again to drop it",
            ],
            SketchTool::Project(ProjectMode::Project) => &[
                "Click model edges, vertices, faces or curves of other sketches (bodies with the \
                 Bodies filter), then OK or Enter",
            ],
            SketchTool::Project(ProjectMode::Intersect) => &[
                "Click the faces (bodies with the Bodies filter) the sketch plane cuts, then OK \
                 or Enter",
            ],
            SketchTool::Project(ProjectMode::Include) => &[
                "Click model edges, vertices or faces lying in the sketch plane, then OK or Enter",
            ],
            // What the picks so far ask for comes from the tool itself (see
            // `stage_hint`).
            SketchTool::Constraint(_) => &["Click the geometry to constrain"],
        }
    }

    /// Hint for the next click when `placed` clicks (or picks) are in. (A
    /// constraint tool's hint for its first pick; the later ones depend on
    /// what was picked, see `crate::sketch_mode::constrain`.)
    pub fn stage_hint(self, placed: usize) -> &'static str {
        if let SketchTool::Constraint(t) = self {
            return t.first_hint();
        }
        let steps = self.steps();
        steps[placed.min(steps.len() - 1)]
    }

    /// Generic hint (the first step).
    pub fn hint(self) -> &'static str {
        self.stage_hint(0)
    }
}

/// The last mode used in each tool family; shortcuts re-activate it
/// (the toolbar button keeps the last flyout choice).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeMemory {
    /// Line mode.
    pub line: LineMode,
    /// Spline mode.
    pub spline: SplineMode,
    /// Rectangle mode.
    pub rectangle: RectangleMode,
    /// Circle mode.
    pub circle: CircleMode,
    /// Arc mode.
    pub arc: ArcMode,
    /// Polygon mode.
    pub polygon: PolygonMode,
    /// Slot mode.
    pub slot: SlotMode,
}

impl ModeMemory {
    /// Records the mode of a tool. Modes the command layer cannot create
    /// yet are never remembered: the shortcuts and the tool buttons would
    /// bring the inert mode back in every later sketch.
    pub fn remember(&mut self, tool: SketchTool) {
        if !tool.is_wired() {
            return;
        }
        match tool {
            SketchTool::Line(m) => self.line = m,
            SketchTool::Spline(m) => self.spline = m,
            SketchTool::Rectangle(m) => self.rectangle = m,
            SketchTool::Circle(m) => self.circle = m,
            SketchTool::Arc(m) => self.arc = m,
            SketchTool::Polygon(m) => self.polygon = m,
            SketchTool::Slot(m) => self.slot = m,
            _ => {}
        }
    }

    /// The tool of the same family with the remembered mode (the family
    /// default when the remembered mode is not wired).
    pub fn recall(&self, tool: SketchTool) -> SketchTool {
        let recalled = match tool {
            SketchTool::Line(_) => SketchTool::Line(self.line),
            SketchTool::Spline(_) => SketchTool::Spline(self.spline),
            SketchTool::Rectangle(_) => SketchTool::Rectangle(self.rectangle),
            SketchTool::Circle(_) => SketchTool::Circle(self.circle),
            SketchTool::Arc(_) => SketchTool::Arc(self.arc),
            SketchTool::Polygon(_) => SketchTool::Polygon(self.polygon),
            SketchTool::Slot(_) => SketchTool::Slot(self.slot),
            other => other,
        };
        if recalled.is_wired() {
            recalled
        } else {
            recalled.family()
        }
    }
}

// ---------------------------------------------------------------------
// Value fields
// ---------------------------------------------------------------------

/// A value shown in an on-screen box while drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FieldId {
    /// Length of a segment.
    Length,
    /// Angle of a segment from the sketch X axis, degrees.
    Angle,
    /// Width of a rectangle / slot.
    Width,
    /// Height of a rectangle.
    Height,
    /// Diameter of a circle.
    Diameter,
    /// Radius.
    Radius,
    /// Sweep angle of an arc, degrees.
    Sweep,
    /// Number of polygon sides.
    Sides,
    /// Semi-major radius of an ellipse.
    Major,
    /// Semi-minor radius of an ellipse.
    Minor,
    /// Fillet / chamfer / offset distance.
    Distance,
    /// Second distance of a two-distance chamfer.
    Distance2,
    /// Movement along the sketch X axis (signed).
    DeltaX,
    /// Movement along the sketch Y axis (signed).
    DeltaY,
    /// Scale factor.
    Factor,
    /// Shape of a conic (0 < rho < 1).
    Rho,
}

/// Unit of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldUnit {
    /// Millimetres.
    Length,
    /// Degrees.
    Angle,
    /// A whole number.
    Count,
    /// A plain positive number (a scale factor).
    Ratio,
}

impl FieldId {
    /// Label shown in the box.
    pub fn label(self) -> &'static str {
        match self {
            FieldId::Length => "Length",
            FieldId::Angle => "Angle",
            FieldId::Width => "Width",
            FieldId::Height => "Height",
            FieldId::Diameter => "Diameter",
            FieldId::Radius => "Radius",
            FieldId::Sweep => "Sweep",
            FieldId::Sides => "Sides",
            FieldId::Major => "Major",
            FieldId::Minor => "Minor",
            FieldId::Distance => "Distance",
            FieldId::Distance2 => "Distance 2",
            FieldId::DeltaX => "X",
            FieldId::DeltaY => "Y",
            FieldId::Factor => "Factor",
            FieldId::Rho => "Rho",
        }
    }

    /// Unit of the value.
    pub fn unit(self) -> FieldUnit {
        match self {
            FieldId::Angle | FieldId::Sweep => FieldUnit::Angle,
            FieldId::Sides => FieldUnit::Count,
            FieldId::Factor | FieldId::Rho => FieldUnit::Ratio,
            _ => FieldUnit::Length,
        }
    }

    /// Is the value an unsigned size (dimension constraints use its
    /// magnitude)? The movement along an axis is signed.
    pub fn is_size(self) -> bool {
        self.unit() == FieldUnit::Length && !matches!(self, FieldId::DeltaX | FieldId::DeltaY)
    }
}

/// A value the user locked in a box.
#[derive(Clone, Debug, PartialEq)]
pub struct Lock {
    /// Which field.
    pub field: FieldId,
    /// Evaluated value (millimetres or degrees).
    pub value: f64,
    /// What the user typed (a number or an expression).
    pub text: String,
}

impl Lock {
    /// The `value` argument of the dimension constraint this lock becomes:
    /// the typed number or the expression text.
    pub fn constraint_value(&self) -> Value {
        let t = self.text.trim();
        if t.parse::<f64>().is_ok() {
            let v = if self.field.is_size() {
                self.value.abs()
            } else {
                self.value
            };
            json!(v)
        } else {
            json!(t)
        }
    }

    /// The text as an expression operand (of `Name=expr`, the expression:
    /// an operand cannot define a parameter).
    pub fn operand(&self) -> String {
        let t = self.text.trim();
        let t = inline_definition(t).map_or(t, |(_, rhs)| rhs);
        if t.parse::<f64>().is_ok() {
            let v = if self.field.is_size() {
                self.value.abs()
            } else {
                self.value
            };
            format!("{v}")
        } else {
            format!("({t})")
        }
    }
}

/// Value of a lock.
pub fn lock_value(locks: &[Lock], field: FieldId) -> Option<f64> {
    locks.iter().find(|l| l.field == field).map(|l| l.value)
}

/// Why a typed value was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldError {
    /// Nothing typed: the field is unlocked.
    Empty,
    /// Not a valid value for the field.
    Invalid(String),
}

/// An inline parameter definition `Name=expression` (6.4): the name
/// and the expression when `text` is one (`=` appears nowhere else in an
/// expression).
pub fn inline_definition(text: &str) -> Option<(&str, &str)> {
    let (name, rhs) = text.split_once('=')?;
    Some((name.trim(), rhs.trim()))
}

/// Evaluates what the user typed into a box. Plain numbers, parameter
/// names and expressions with units are accepted; a plain number is
/// millimetres for lengths and degrees for angles. `Name=expression`
/// (a way to create a user parameter while typing a value) has the
/// value of the expression; the name must be new, and the side count,
/// sweep and move boxes, which make no dimension, refuse it.
#[cfg(test)]
pub fn parse_field(id: FieldId, text: &str, params: &Parameters) -> Result<f64, FieldError> {
    parse_field_with_settings(id, text, params, cad_doc::DocumentSettings::default())
}

/// Parse a drawing value using this document's input defaults.
pub fn parse_field_with_settings(
    id: FieldId,
    text: &str,
    params: &Parameters,
    settings: cad_doc::DocumentSettings,
) -> Result<f64, FieldError> {
    let t = text.trim();
    if t.is_empty() {
        return Err(FieldError::Empty);
    }
    if let Some((name, rhs)) = inline_definition(t) {
        if matches!(
            id,
            FieldId::Sides | FieldId::Sweep | FieldId::DeltaX | FieldId::DeltaY
        ) {
            return Err(FieldError::Invalid(
                "this value cannot define a parameter".into(),
            ));
        }
        if !cad_doc::model_params::is_valid_name(name) {
            return Err(FieldError::Invalid(format!(
                "'{name}' cannot name a parameter"
            )));
        }
        if params.items.contains_key(name) {
            return Err(FieldError::Invalid(format!(
                "'{name}' already exists: type {name} to use it"
            )));
        }
        return match parse_field_with_settings(id, rhs, params, settings) {
            Err(FieldError::Empty) => Err(FieldError::Invalid("type a value after '='".into())),
            other => other,
        };
    }
    let unit = match id.unit() {
        FieldUnit::Length => cad_doc::Unit::Length,
        FieldUnit::Angle => cad_doc::Unit::Angle,
        FieldUnit::Count | FieldUnit::Ratio => cad_doc::Unit::None,
    };
    let env = |name: &str| params.items.get(name).and_then(|p| p.value);
    let val = settings
        .parse_input(t, unit, &env)
        .map_err(|e| FieldError::Invalid(e.to_string()))?;
    let v = if unit == cad_doc::Unit::Angle {
        crate::document_settings::degrees(val.value)
    } else {
        val.value
    };
    if !v.is_finite() {
        return Err(FieldError::Invalid("not a finite number".into()));
    }
    let tol = Tolerance::default();
    match id {
        FieldId::Sides => {
            let n = v.round();
            if !(3.0..=64.0).contains(&n) {
                return Err(FieldError::Invalid("3 to 64 sides".into()));
            }
            Ok(n)
        }
        FieldId::Sweep => {
            if v.to_radians().abs() <= tol.angular || v.abs() >= 360.0 {
                Err(FieldError::Invalid("0 to 360 degrees".into()))
            } else {
                Ok(v)
            }
        }
        _ if v.abs() >= MAX_TYPED => Err(FieldError::Invalid(format!(
            "must be smaller than {MAX_TYPED:e}"
        ))),
        FieldId::Angle | FieldId::DeltaX | FieldId::DeltaY => Ok(v),
        FieldId::Rho => {
            if v > 0.0 && v < 1.0 {
                Ok(v)
            } else {
                Err(FieldError::Invalid(
                    "between 0 and 1 (0.5 is a parabola)".into(),
                ))
            }
        }
        FieldId::Factor => {
            if v < 0.0 || tol.zero(v) {
                Err(FieldError::Invalid("must be positive".into()))
            } else {
                Ok(v)
            }
        }
        _ => {
            if tol.zero(v) {
                Err(FieldError::Invalid("must not be zero".into()))
            } else {
                Ok(v)
            }
        }
    }
}

/// Largest magnitude accepted for a typed length or angle (millimetres or
/// degrees). Larger values only overflow on their way to the screen.
pub const MAX_TYPED: f64 = 1e12;

/// Formats a live value for a box.
pub fn format_value(unit: FieldUnit, v: f64) -> String {
    match unit {
        FieldUnit::Count => format!("{}", v.round() as i64),
        _ => {
            let s = format!("{v:.4}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s.is_empty() || s == "-0" {
                "0".into()
            } else {
                s.to_string()
            }
        }
    }
}

// ---------------------------------------------------------------------
// Preview shapes and drafts
// ---------------------------------------------------------------------

/// Preview geometry in sketch coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Open polyline.
    Line(Vec<Vec2>),
    /// Closed outline.
    Loop(Vec<Vec2>),
    /// Full circle.
    Circle {
        /// Centre.
        center: Vec2,
        /// Radius.
        radius: f64,
    },
    /// Circular arc; `sweep` is signed (positive counter-clockwise).
    Arc {
        /// Centre.
        center: Vec2,
        /// Radius.
        radius: f64,
        /// Start angle in radians.
        start: f64,
        /// Signed sweep in radians.
        sweep: f64,
    },
}

impl Shape {
    /// Polyline approximation and whether it is closed. `per_turn` is the
    /// number of segments of a full circle.
    pub fn sample(&self, per_turn: usize) -> (Vec<Vec2>, bool) {
        match self {
            Shape::Line(p) => (p.clone(), false),
            Shape::Loop(p) => (p.clone(), true),
            Shape::Circle { center, radius } => {
                let n = per_turn.max(8);
                let pts = (0..n)
                    .map(|i| *center + polar(TAU * i as f64 / n as f64) * *radius)
                    .collect();
                (pts, true)
            }
            Shape::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let n = ((sweep.abs() / TAU * per_turn.max(8) as f64).ceil() as usize).max(2);
                let pts = (0..=n)
                    .map(|i| *center + polar(start + sweep * i as f64 / n as f64) * *radius)
                    .collect();
                (pts, false)
            }
        }
    }
}

/// Where and how a value box is placed relative to the geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldSpec {
    /// Which value.
    pub id: FieldId,
    /// Live value (millimetres, degrees or a count).
    pub live: f64,
    /// Anchor in sketch coordinates.
    pub at: Vec2,
    /// Direction (sketch coordinates) pointing away from the geometry.
    pub dir: Vec2,
    /// Smallest magnitude a typed (locked) value may have in the current
    /// state of the shape, and why: a radius cannot be below half the chord
    /// it spans. The box turns red and the click is refused below it.
    pub min: Option<(f64, &'static str)>,
}

impl FieldSpec {
    /// The spec with a lower bound for a typed value.
    pub fn with_min(mut self, value: f64, why: &'static str) -> Self {
        self.min = Some((value, why));
        self
    }
}

/// Kinds of straight slot (they share the commit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    /// Clicks are the arc centres.
    CenterToCenter,
    /// Clicks are the extreme ends.
    Overall,
    /// Clicks are the slot centre and one arc centre.
    CenterPoint,
}

/// How a regular polygon was drawn: which circle a typed radius sizes and
/// which clicks are vertices (`sketch.polygon` modes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PolygonKind {
    /// The second click is a vertex; the radius is the circumradius.
    Inscribed,
    /// The second click is the middle of a side; the radius is the inradius
    /// (half the size across flats).
    Circumscribed,
    /// The first two clicks are the ends of one side; the third chose the
    /// side of that edge the polygon lies on.
    Edge {
        /// First click.
        a: Vec2,
        /// Second click.
        b: Vec2,
        /// Does the polygon lie to the right of `a`→`b`?
        right: bool,
    },
}

/// The entity a finished tool creates.
#[derive(Clone, Debug, PartialEq)]
pub enum Spec {
    /// A point.
    Point {
        /// Position.
        at: Vec2,
    },
    /// One line segment.
    Line {
        /// Start.
        a: Vec2,
        /// End.
        b: Vec2,
    },
    /// Axis aligned rectangle from two corners.
    Rect {
        /// First corner.
        a: Vec2,
        /// Opposite corner.
        b: Vec2,
    },
    /// Axis aligned rectangle from its centre and a corner.
    CenterRect {
        /// Centre.
        center: Vec2,
        /// A corner.
        corner: Vec2,
    },
    /// Rotated rectangle, corners in order.
    Quad {
        /// Corners.
        p: [Vec2; 4],
    },
    /// Circle by centre and radius (centre-diameter mode).
    Circle {
        /// Centre.
        center: Vec2,
        /// Radius.
        radius: f64,
    },
    /// Circle by two diameter ends or three points on it.
    CircleThrough {
        /// The clicked points that lie on the circle.
        through: Vec<Vec2>,
        /// Centre.
        center: Vec2,
        /// Radius.
        radius: f64,
    },
    /// Arc through three points.
    Arc3 {
        /// Start.
        start: Vec2,
        /// A point on the arc.
        mid: Vec2,
        /// End.
        end: Vec2,
    },
    /// Arc about a centre from the start towards the end.
    ArcCenter {
        /// Centre.
        center: Vec2,
        /// Where the user clicked the start.
        start: Vec2,
        /// End point.
        end: Vec2,
        /// Counter-clockwise from start to end?
        ccw: bool,
    },
    /// Regular polygon.
    Polygon {
        /// Centre.
        center: Vec2,
        /// Circumradius.
        radius: f64,
        /// Number of sides.
        sides: u32,
        /// Angle of the first vertex in degrees.
        rotation_deg: f64,
        /// How it was drawn.
        kind: PolygonKind,
    },
    /// Straight slot between two arc centres.
    Slot {
        /// First arc centre.
        a: Vec2,
        /// Second arc centre.
        b: Vec2,
        /// Width.
        width: f64,
        /// How the user specified it.
        kind: SlotKind,
    },
    /// One line segment given by its midpoint and one end (`sketch.line`
    /// mode `midpoint`); the other end mirrors the first through the middle.
    MidpointLine {
        /// The middle of the line.
        mid: Vec2,
        /// One end.
        end: Vec2,
    },
    /// Spline through the points (fit point), or with the points as its
    /// control polygon (`control`: the degree).
    Spline {
        /// Fit points or control points.
        points: Vec<Vec2>,
        /// `Some(degree)` for a control point spline.
        control: Option<usize>,
        /// Closed (the fit point spline was finished on its first point).
        closed: bool,
    },
    /// Tangent arc (`sketch.arc` mode `tangent`): it starts on the end of a
    /// line or arc and leaves it tangentially.
    TangentArc {
        /// Start (an end point of a curve).
        start: Vec2,
        /// Direction of the curve beyond the start.
        tangent: Vec2,
        /// End.
        end: Vec2,
    },
    /// Curved slot (`sketch.slot` modes `three_point_arc` /
    /// `center_point_arc`).
    ArcSlot {
        /// The clicks: start, end and a point on the arc for the three-point
        /// variant; centre, start and end for the centre-point variant.
        points: Vec<Vec2>,
        /// Width.
        width: f64,
        /// Centre-point (true) or three-point (false) variant.
        center_point: bool,
        /// Does the centre arc of a centre-point slot run counter-clockwise
        /// from the second click to the third?
        ccw: bool,
    },
    /// Conic curve (`sketch.conic`).
    Conic {
        /// Start.
        start: Vec2,
        /// End.
        end: Vec2,
        /// Where the end tangents meet.
        apex: Vec2,
        /// Shape (0 < rho < 1).
        rho: f64,
    },
    /// Ellipse (`sketch.ellipse`).
    Ellipse {
        /// Centre.
        center: Vec2,
        /// End of the major axis.
        major: Vec2,
        /// A point on the ellipse (the third click).
        through: Vec2,
        /// A locked semi-minor radius: it replaces the third click.
        minor: Option<f64>,
    },
    /// Circle tangent to two or three lines (`sketch.circle` modes
    /// `two_tangent` / `three_tangent`).
    TangentCircle {
        /// The lines, in the order they were picked.
        lines: Vec<EntityId>,
        /// The radius of a two-tangent circle (`None` for parallel lines and
        /// for three lines).
        radius: Option<f64>,
        /// Points that choose among the solutions: the cursor, or the points
        /// the lines were picked at.
        hints: Vec<Vec2>,
    },
    /// A command with ready-made arguments: the modify tools build theirs
    /// from their picks and the values in the boxes.
    Command {
        /// Command name.
        command: &'static str,
        /// Arguments.
        args: Value,
    },
}

/// Result of resolving the tool state against the cursor.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    /// The point the next click would place (locks applied).
    pub end: Vec2,
    /// Preview geometry drawn solid.
    pub solid: Vec<Shape>,
    /// Reference geometry drawn dashed (radii, centre lines).
    pub aux: Vec<Shape>,
    /// Value boxes to show.
    pub fields: Vec<FieldSpec>,
    /// Entity created when the next click completes the tool (valid only).
    pub spec: Option<Spec>,
    /// Does the next click complete the tool?
    pub complete: bool,
    /// Signed sweep to remember for continuity (center-point arcs).
    pub sweep: Option<f64>,
    /// Why the shape cannot be made yet (shown in the status line while the
    /// cursor is over it).
    pub note: Option<String>,
}

/// Inputs of [`resolve`] other than the clicks and the cursor.
#[derive(Clone, Copy, Debug)]
pub struct ResolveCtx<'a> {
    /// Polygon side count.
    pub sides: u32,
    /// Previous signed sweep of a center-point arc (continuity).
    pub sweep_prev: f64,
    /// Values locked in the boxes of the current entity.
    pub locks: &'a [Lock],
    /// Direction of the curve at the start point of a tangent arc.
    pub tangent: Option<Vec2>,
    /// Degree of a control point spline.
    pub degree: usize,
    /// The cursor is on the first point of a fit point spline that a click
    /// there would close: the preview is the closed spline.
    pub closing: bool,
}

impl Default for ResolveCtx<'_> {
    fn default() -> Self {
        Self {
            sides: 6,
            sweep_prev: 0.0,
            locks: &[],
            tangent: None,
            degree: DEFAULT_CONTROL_DEGREE,
            closing: false,
        }
    }
}

/// Degree of a new control point spline (the default; degree 3 is the
/// other choice in the palette).
pub const DEFAULT_CONTROL_DEGREE: usize = 5;

impl ResolveCtx<'_> {
    fn lock(&self, f: FieldId) -> Option<f64> {
        lock_value(self.locks, f)
    }
}

// ---------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------

/// Unit vector at an angle in radians.
pub fn polar(a: f64) -> Vec2 {
    Vec2::new(a.cos(), a.sin())
}

/// 90 degrees counter-clockwise.
pub fn left(v: Vec2) -> Vec2 {
    Vec2::new(-v.y, v.x)
}

fn unit_or(v: Vec2, fallback: Vec2) -> Vec2 {
    v.try_normalize().unwrap_or(fallback)
}

fn angle_deg(v: Vec2) -> f64 {
    if v.length() <= EPS {
        0.0
    } else {
        v.y.atan2(v.x).to_degrees()
    }
}

/// A locked magnitude with the sign of the live value; a negative lock
/// flips the side.
fn signed_lock(live: f64, lock: f64) -> f64 {
    let s = if live < 0.0 { -1.0 } else { 1.0 };
    lock.abs() * s * if lock < 0.0 { -1.0 } else { 1.0 }
}

/// Shortest length the tools treat as a real distance: the kernel's linear
/// resolution.
const EPS: f64 = LINEAR_TOL;

/// A segment from `start` towards the cursor with length and angle
/// optionally locked.
#[derive(Clone, Copy, Debug)]
struct Seg {
    end: Vec2,
    length: f64,
    angle: f64,
    dir: Vec2,
}

fn segment(start: Vec2, cursor: Vec2, len: Option<f64>, angle: Option<f64>) -> Seg {
    let d = cursor - start;
    let live_len = d.length();
    let dir = match angle {
        Some(a) => polar(a.to_radians()),
        None => unit_or(d, Vec2::X),
    };
    let length = match (len, angle) {
        (Some(l), _) => l.abs(),
        (None, Some(_)) => d.dot(dir).max(0.0),
        (None, None) => live_len,
    };
    let end = if len.is_none() && angle.is_none() {
        cursor
    } else {
        start + dir * length
    };
    Seg {
        end,
        length,
        angle: angle_deg(end - start),
        dir,
    }
}

fn length_angle_fields(start: Vec2, seg: &Seg, length_id: FieldId) -> Vec<FieldSpec> {
    let mid = (start + seg.end) * 0.5;
    vec![
        field(length_id, seg.length, mid, left(seg.dir)),
        field(
            FieldId::Angle,
            seg.angle,
            start,
            -seg.dir + left(seg.dir) * 0.5,
        ),
    ]
}

/// Circle centre for a circle of radius `r` through `a` and `b`, on the
/// side that passes closest to `near`. The radius is clamped to half the
/// chord.
pub fn circle_through_two(a: Vec2, b: Vec2, r: f64, near: Vec2) -> Option<(Vec2, f64)> {
    let chord = b - a;
    let len = chord.length();
    if len < EPS {
        return None;
    }
    let r = r.abs().max(len * 0.5);
    let h = (r * r - len * len * 0.25).max(0.0).sqrt();
    let n = left(chord / len);
    let mid = (a + b) * 0.5;
    let c1 = mid + n * h;
    let c2 = mid - n * h;
    let miss = |c: Vec2| ((near - c).length() - r).abs();
    Some(if miss(c1) <= miss(c2) {
        (c1, r)
    } else {
        (c2, r)
    })
}

/// Arc from `start` to `end` through the point of the circle (centre `c`,
/// radius `r`) nearest to `near`: returns the mid point and the signed
/// sweep from `start`.
fn arc_on_circle(start: Vec2, end: Vec2, c: Vec2, r: f64, near: Vec2) -> (Vec2, f64, f64) {
    let q = c + unit_or(near - c, Vec2::X) * r;
    let a0 = (start - c).to_angle();
    let a1 = (end - c).to_angle();
    let am = (q - c).to_angle();
    let ccw_end = wrap_tau(a1 - a0);
    let ccw_mid = wrap_tau(am - a0);
    let sweep = if ccw_mid <= ccw_end {
        ccw_end
    } else {
        ccw_end - TAU
    };
    (q, a0, sweep)
}

fn wrap_tau(a: f64) -> f64 {
    let r = a.rem_euclid(TAU);
    if r.is_finite() { r } else { 0.0 }
}

/// Picks the sweep branch (counter-clockwise `raw` in `[0, 2π)` or the
/// clockwise equivalent) closest to the previous sweep so dragging past
/// 180 degrees continues smoothly.
pub fn pick_sweep(raw_ccw: f64, prev: f64) -> f64 {
    let cw = raw_ccw - TAU;
    if (raw_ccw - prev).abs() <= (cw - prev).abs() {
        raw_ccw
    } else {
        cw
    }
}

/// Vertices of a regular polygon.
pub fn polygon_vertices(center: Vec2, radius: f64, sides: u32, rotation: f64) -> Vec<Vec2> {
    let n = sides.max(3) as usize;
    (0..n)
        .map(|i| center + polar(rotation + TAU * i as f64 / n as f64) * radius)
        .collect()
}

/// Outline of a straight slot (counter-clockwise loop).
pub fn slot_outline(a: Vec2, b: Vec2, width: f64, per_turn: usize) -> Vec<Vec2> {
    let dir = unit_or(b - a, Vec2::X);
    let n = left(dir);
    let h = width * 0.5;
    let th = n.y.atan2(n.x);
    let seg = (per_turn / 2).max(4);
    let mut out = vec![a - n * h, b - n * h];
    // Cap about b: from -n counter-clockwise through +dir to +n.
    for i in 1..seg {
        out.push(b + polar(th - PI + PI * i as f64 / seg as f64) * h);
    }
    out.push(b + n * h);
    out.push(a + n * h);
    // Cap about a: from +n counter-clockwise through -dir to -n.
    for i in 1..seg {
        out.push(a + polar(th + PI * i as f64 / seg as f64) * h);
    }
    out
}

/// Straight-slot arc centres for the clicks of a slot mode and the width.
pub fn slot_centers(kind: SlotKind, p0: Vec2, p1: Vec2, width: f64) -> Option<(Vec2, Vec2)> {
    match kind {
        SlotKind::CenterToCenter => (p0.distance(p1) > EPS).then_some((p0, p1)),
        SlotKind::CenterPoint => (p0.distance(p1) > EPS).then_some((p0 * 2.0 - p1, p1)),
        SlotKind::Overall => {
            let len = p0.distance(p1);
            if len <= width + EPS {
                return None;
            }
            let u = (p1 - p0) / len;
            Some((p0 + u * (width * 0.5), p1 - u * (width * 0.5)))
        }
    }
}

/// Points of an ellipse.
pub fn ellipse_points(center: Vec2, major: Vec2, minor_len: f64, per_turn: usize) -> Vec<Vec2> {
    let a = major.length();
    let u = unit_or(major, Vec2::X);
    let v = left(u);
    let n = per_turn.max(16);
    (0..n)
        .map(|i| {
            let t = TAU * i as f64 / n as f64;
            center + u * (a * t.cos()) + v * (minor_len * t.sin())
        })
        .collect()
}

/// Circular arc from `start` leaving in direction `tangent` and reaching
/// `end`: `(centre, signed radius, signed sweep)`. `None` when `end` lies
/// on the tangent line (a straight line) or coincides with `start`.
pub fn tangent_arc(start: Vec2, tangent: Vec2, end: Vec2) -> Option<(Vec2, f64, f64)> {
    let t = tangent.try_normalize()?;
    let n = left(t);
    let w = end - start;
    let wn = w.dot(n);
    if w.length_squared() < EPS * EPS || wn.abs() < ANGULAR_TOL * w.length() {
        return None;
    }
    let rho = w.length_squared() / (2.0 * wn);
    let c = start + n * rho;
    let a_s = (start - c).to_angle();
    let a_e = (end - c).to_angle();
    let sweep = if rho > 0.0 {
        wrap_tau(a_e - a_s)
    } else {
        -wrap_tau(a_s - a_e)
    };
    Some((c, rho, sweep))
}

/// Outline of a curved slot about `center` with centre-line radius
/// `radius`, from angle `start` over the signed `sweep`.
pub fn arc_slot_outline(
    center: Vec2,
    radius: f64,
    start: f64,
    sweep: f64,
    width: f64,
    per_turn: usize,
) -> Vec<Vec2> {
    let h = width * 0.5;
    let ro = radius + h;
    let ri = (radius - h).max(0.0);
    let steps = ((sweep.abs() / TAU * per_turn.max(8) as f64).ceil() as usize).max(2);
    let cap = (per_turn / 2).max(4);
    let s = sweep.signum();
    let mut out = Vec::new();
    for i in 0..=steps {
        out.push(center + polar(start + sweep * i as f64 / steps as f64) * ro);
    }
    // Cap at the end: semicircle about the centre-line end, from the outer
    // to the inner side, bulging forward along the sweep direction.
    let a1 = start + sweep;
    let c1 = center + polar(a1) * radius;
    for i in 1..cap {
        let t = PI * i as f64 / cap as f64;
        out.push(c1 + polar(a1 + s * t) * h);
    }
    for i in (0..=steps).rev() {
        out.push(center + polar(start + sweep * i as f64 / steps as f64) * ri);
    }
    let c0 = center + polar(start) * radius;
    for i in 1..cap {
        let t = PI * i as f64 / cap as f64;
        out.push(c0 + polar(start + PI * s + s * t) * h);
    }
    out
}

// ---------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------

fn field(id: FieldId, live: f64, at: Vec2, dir: Vec2) -> FieldSpec {
    FieldSpec {
        id,
        live,
        at,
        dir,
        min: None,
    }
}

/// Resolves the tool against the cursor. `placed` are the clicks already
/// made (the resolved positions), `cursor` the snapped cursor.
pub fn resolve(tool: SketchTool, placed: &[Vec2], cursor: Vec2, ctx: &ResolveCtx) -> Draft {
    let mut d = Draft {
        end: cursor,
        ..Default::default()
    };
    match (tool, placed) {
        (SketchTool::Point, []) => {
            d.spec = Some(Spec::Point { at: cursor });
            d.complete = true;
        }
        (SketchTool::Line(LineMode::TwoPoint), [s]) => line(&mut d, *s, cursor, ctx),
        (SketchTool::Line(LineMode::Midpoint), [m]) => midpoint_line(&mut d, *m, cursor, ctx),
        (SketchTool::Spline(mode), pts) if !pts.is_empty() => {
            spline(&mut d, mode, pts, cursor, ctx)
        }
        (SketchTool::Rectangle(RectangleMode::TwoPoint), [a]) => rect_two(&mut d, *a, cursor, ctx),
        (SketchTool::Rectangle(RectangleMode::Center), [c]) => rect_center(&mut d, *c, cursor, ctx),
        (SketchTool::Rectangle(RectangleMode::ThreePoint), [a]) => {
            let seg = segment(
                *a,
                cursor,
                ctx.lock(FieldId::Width),
                ctx.lock(FieldId::Angle),
            );
            d.end = seg.end;
            d.solid.push(Shape::Line(vec![*a, seg.end]));
            d.fields = length_angle_fields(*a, &seg, FieldId::Width);
        }
        (SketchTool::Rectangle(RectangleMode::ThreePoint), [a, b]) => {
            rect_three(&mut d, *a, *b, cursor, ctx)
        }
        (SketchTool::Circle(CircleMode::CenterDiameter), [c]) => {
            circle_center(&mut d, *c, cursor, ctx)
        }
        (SketchTool::Circle(CircleMode::TwoPoint), [a]) => circle_two(&mut d, *a, cursor, ctx),
        (SketchTool::Circle(CircleMode::ThreePoint), [a]) => {
            d.aux.push(Shape::Line(vec![*a, cursor]));
        }
        (SketchTool::Circle(CircleMode::ThreePoint), [a, b]) => {
            circle_three(&mut d, *a, *b, cursor, ctx)
        }
        (SketchTool::Arc(ArcMode::ThreePoint), [a]) => {
            d.aux.push(Shape::Line(vec![*a, cursor]));
        }
        (SketchTool::Arc(ArcMode::ThreePoint), [a, b]) => arc_three(&mut d, *a, *b, cursor, ctx),
        (SketchTool::Arc(ArcMode::CenterPoint), [c]) => arc_radius(&mut d, *c, cursor, ctx),
        (SketchTool::Arc(ArcMode::CenterPoint), [c, s]) => arc_sweep(&mut d, *c, *s, cursor, ctx),
        (SketchTool::Arc(ArcMode::Tangent), [s]) => {
            if let Some(t) = ctx.tangent {
                arc_tangent(&mut d, *s, t, cursor, ctx);
            }
        }
        (SketchTool::Polygon(PolygonMode::Edge), [a]) => polygon_edge(&mut d, *a, cursor, ctx),
        (SketchTool::Polygon(PolygonMode::Edge), [a, b]) => {
            polygon_edge_side(&mut d, *a, *b, cursor, ctx)
        }
        (SketchTool::Polygon(mode), [c]) => polygon_radius(&mut d, mode, *c, cursor, ctx),
        (SketchTool::Slot(m @ (SlotMode::CenterToCenter | SlotMode::Overall)), [a]) => {
            let kind = slot_kind(m);
            slot_first(&mut d, kind, *a, cursor, ctx)
        }
        (SketchTool::Slot(SlotMode::CenterPoint), [a]) => {
            slot_first(&mut d, SlotKind::CenterPoint, *a, cursor, ctx)
        }
        (SketchTool::Slot(m @ (SlotMode::CenterToCenter | SlotMode::Overall)), [a, b]) => {
            slot_width(&mut d, slot_kind(m), *a, *b, cursor, ctx)
        }
        (SketchTool::Slot(SlotMode::CenterPoint), [a, b]) => {
            slot_width(&mut d, SlotKind::CenterPoint, *a, *b, cursor, ctx)
        }
        (SketchTool::Slot(m @ (SlotMode::ThreePointArc | SlotMode::CenterPointArc)), pts)
            if (1..=3).contains(&pts.len()) =>
        {
            arc_slot(&mut d, m, pts, cursor, ctx)
        }
        (SketchTool::Ellipse, [c]) => ellipse_axis(&mut d, *c, cursor, ctx),
        (SketchTool::Ellipse, [c, m]) => ellipse(&mut d, *c, *m, cursor, ctx),
        (SketchTool::Conic, [s]) => {
            d.aux.push(Shape::Line(vec![*s, cursor]));
        }
        (SketchTool::Conic, [s, e]) => conic(&mut d, *s, *e, cursor, ctx),
        _ => {}
    }
    d
}

/// Why a click that does not finish `tool`'s shape cannot be taken at
/// `end`: a pick on top of an earlier pick leaves a shape without a chord,
/// radius or axis, which no later click can repair (every further click
/// would only report that the shape is undefined). Splines only need
/// distinct neighbouring fit points. `None` when the click is fine.
pub fn invalid_pick(tool: SketchTool, placed: &[Vec2], end: Vec2) -> Option<&'static str> {
    let tol = Tolerance::default();
    let clash = match tool {
        SketchTool::Spline(_) => placed.last().is_some_and(|p| tol.pt2_eq(*p, end)),
        SketchTool::Line(_) | SketchTool::Point => false,
        _ => placed.iter().any(|p| tol.pt2_eq(*p, end)),
    };
    clash.then_some("That point coincides with an earlier click of this shape; click elsewhere")
}

fn slot_kind(m: SlotMode) -> SlotKind {
    match m {
        SlotMode::Overall => SlotKind::Overall,
        SlotMode::CenterPoint => SlotKind::CenterPoint,
        _ => SlotKind::CenterToCenter,
    }
}

fn line(d: &mut Draft, s: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let seg = segment(
        s,
        cursor,
        ctx.lock(FieldId::Length),
        ctx.lock(FieldId::Angle),
    );
    d.end = seg.end;
    d.solid.push(Shape::Line(vec![s, seg.end]));
    d.fields = length_angle_fields(s, &seg, FieldId::Length);
    d.complete = true;
    if seg.length > EPS {
        d.spec = Some(Spec::Line { a: s, b: seg.end });
    }
}

/// The midpoint line from the middle `m` to the cursor: the line runs from
/// the cursor mirrored through `m` to the cursor. The length box shows the
/// whole length (the typed length is the length of the line, which is what
/// the dimension it becomes measures).
fn midpoint_line(d: &mut Draft, m: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let half = ctx.lock(FieldId::Length).map(|l| l * 0.5);
    let seg = segment(m, cursor, half, ctx.lock(FieldId::Angle));
    d.end = seg.end;
    d.solid.push(Shape::Line(vec![m * 2.0 - seg.end, seg.end]));
    d.fields = length_angle_fields(m, &seg, FieldId::Length);
    d.fields[0].live = seg.length * 2.0;
    d.complete = true;
    if seg.length > EPS {
        d.spec = Some(Spec::MidpointLine {
            mid: m,
            end: seg.end,
        });
    }
}

/// The spline through (fit point) or controlled by (control point) the
/// clicks and the cursor, drawn with the code the command runs. With the
/// cursor on the first fit point ([`ResolveCtx::closing`]) it is the closed
/// spline a click there makes.
fn spline(d: &mut Draft, mode: SplineMode, pts: &[Vec2], cursor: Vec2, ctx: &ResolveCtx) {
    let closing = ctx.closing && mode == SplineMode::FitPoint && pts.len() >= 3;
    let mut all = pts.to_vec();
    if closing {
        d.end = pts[0];
        d.aux.push(Shape::Loop(all.clone()));
    } else {
        all.push(cursor);
        d.aux.push(Shape::Line(all.clone()));
    }
    if all.len() < 3 {
        // Two points: a straight segment either way.
        d.solid.push(Shape::Line(all));
        return;
    }
    let mut tmp = cad_sketch::Sketch::new();
    let made = match mode {
        SplineMode::FitPoint => tmp.add_spline_fit(&all, closing, 3),
        SplineMode::ControlPoint => tmp.add_spline_control(&all, false, ctx.degree),
    };
    let curve = made
        .ok()
        .and_then(|m| m.curves.first().copied())
        .map(|id| tmp.polyline(id, &cad_geom::TessTol::coarse()))
        .filter(|c| c.len() >= 2);
    d.solid.push(Shape::Line(curve.unwrap_or(all)));
}

fn rect_two(d: &mut Draft, a: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let dx = cursor.x - a.x;
    let dy = cursor.y - a.y;
    let w = ctx.lock(FieldId::Width).map_or(dx, |l| signed_lock(dx, l));
    let h = ctx.lock(FieldId::Height).map_or(dy, |l| signed_lock(dy, l));
    let b = if ctx.lock(FieldId::Width).is_none() && ctx.lock(FieldId::Height).is_none() {
        cursor
    } else {
        a + Vec2::new(w, h)
    };
    d.end = b;
    d.solid.push(Shape::Loop(vec![
        a,
        Vec2::new(b.x, a.y),
        b,
        Vec2::new(a.x, b.y),
    ]));
    let sx = if h < 0.0 { 1.0 } else { -1.0 };
    let sy = if w < 0.0 { -1.0 } else { 1.0 };
    d.fields = vec![
        field(
            FieldId::Width,
            w.abs(),
            Vec2::new((a.x + b.x) * 0.5, a.y),
            Vec2::new(0.0, sx),
        ),
        field(
            FieldId::Height,
            h.abs(),
            Vec2::new(b.x, (a.y + b.y) * 0.5),
            Vec2::new(sy, 0.0),
        ),
    ];
    d.complete = true;
    if w.abs() > EPS && h.abs() > EPS {
        d.spec = Some(Spec::Rect { a, b });
    }
}

fn rect_center(d: &mut Draft, c: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let dx = cursor.x - c.x;
    let dy = cursor.y - c.y;
    let hx = ctx
        .lock(FieldId::Width)
        .map_or(dx, |l| signed_lock(dx, l) * 0.5);
    let hy = ctx
        .lock(FieldId::Height)
        .map_or(dy, |l| signed_lock(dy, l) * 0.5);
    let corner = if ctx.lock(FieldId::Width).is_none() && ctx.lock(FieldId::Height).is_none() {
        cursor
    } else {
        c + Vec2::new(hx, hy)
    };
    d.end = corner;
    let (ax, ay) = (hx.abs(), hy.abs());
    d.solid.push(Shape::Loop(vec![
        c + Vec2::new(-ax, -ay),
        c + Vec2::new(ax, -ay),
        c + Vec2::new(ax, ay),
        c + Vec2::new(-ax, ay),
    ]));
    d.aux.push(Shape::Line(vec![c * 2.0 - corner, corner]));
    d.fields = vec![
        field(
            FieldId::Width,
            ax * 2.0,
            c + Vec2::new(0.0, -ay),
            Vec2::new(0.0, -1.0),
        ),
        field(
            FieldId::Height,
            ay * 2.0,
            c + Vec2::new(ax, 0.0),
            Vec2::new(1.0, 0.0),
        ),
    ];
    d.complete = true;
    if ax > EPS && ay > EPS {
        d.spec = Some(Spec::CenterRect { center: c, corner });
    }
}

fn rect_three(d: &mut Draft, a: Vec2, b: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let u = unit_or(b - a, Vec2::X);
    let n = left(u);
    let live = (cursor - a).dot(n);
    let h = ctx
        .lock(FieldId::Height)
        .map_or(live, |l| signed_lock(live, l));
    let p2 = b + n * h;
    let p3 = a + n * h;
    d.end = if ctx.lock(FieldId::Height).is_none() && (p2 - cursor).length() < EPS {
        cursor
    } else {
        p2
    };
    d.solid.push(Shape::Loop(vec![a, b, p2, p3]));
    d.fields = vec![field(FieldId::Height, h.abs(), (b + p2) * 0.5, u)];
    d.complete = true;
    if h.abs() > EPS && a.distance(b) > EPS {
        d.spec = Some(Spec::Quad { p: [a, b, p2, p3] });
    }
}

fn circle_center(d: &mut Draft, c: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let live = cursor - c;
    let dir = unit_or(live, Vec2::X);
    let r = ctx
        .lock(FieldId::Diameter)
        .map_or(live.length(), |l| l.abs() * 0.5);
    let end = if ctx.lock(FieldId::Diameter).is_none() {
        cursor
    } else {
        c + dir * r
    };
    d.end = end;
    d.solid.push(Shape::Circle {
        center: c,
        radius: r,
    });
    d.aux.push(Shape::Line(vec![c, end]));
    d.fields = vec![field(FieldId::Diameter, r * 2.0, end, dir)];
    d.complete = true;
    if r > EPS {
        d.spec = Some(Spec::Circle {
            center: c,
            radius: r,
        });
    }
}

fn circle_two(d: &mut Draft, a: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let seg = segment(a, cursor, ctx.lock(FieldId::Diameter), None);
    let b = seg.end;
    let center = (a + b) * 0.5;
    let r = seg.length * 0.5;
    d.end = b;
    d.solid.push(Shape::Circle { center, radius: r });
    d.aux.push(Shape::Line(vec![a, b]));
    d.fields = vec![field(FieldId::Diameter, seg.length, b, seg.dir)];
    d.complete = true;
    if r > EPS {
        d.spec = Some(Spec::CircleThrough {
            through: vec![a, b],
            center,
            radius: r,
        });
    }
}

fn circle_three(d: &mut Draft, a: Vec2, b: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    d.complete = true;
    let circle = match ctx.lock(FieldId::Diameter) {
        Some(dia) => circle_through_two(a, b, dia * 0.5, cursor),
        None => circumcircle(a, cursor, b),
    };
    let Some((center, r)) = circle else {
        d.aux.push(Shape::Line(vec![a, b]));
        return;
    };
    let dir = unit_or(cursor - center, Vec2::X);
    let third = if ctx.lock(FieldId::Diameter).is_none() {
        cursor
    } else {
        center + dir * r
    };
    d.end = third;
    d.solid.push(Shape::Circle { center, radius: r });
    // The circle passes through both clicks, so its diameter cannot be
    // shorter than the chord between them. The preview shows the smallest
    // circle that fits; the click is refused until the value is valid.
    let chord = a.distance(b);
    d.fields = vec![
        field(FieldId::Diameter, r * 2.0, center + dir * r, dir)
            .with_min(chord, "the distance between the first two points"),
    ];
    let fits = ctx
        .lock(FieldId::Diameter)
        .is_none_or(|dia| !below(dia.abs(), chord));
    if r > EPS && fits {
        d.spec = Some(Spec::CircleThrough {
            through: vec![a, b, third],
            center,
            radius: r,
        });
    }
}

/// Is `value` smaller than `bound` by more than the linear tolerance?
pub fn below(value: f64, bound: f64) -> bool {
    value < bound - LINEAR_TOL
}

fn arc_three(d: &mut Draft, a: Vec2, b: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    d.complete = true;
    let circle = match ctx.lock(FieldId::Radius) {
        Some(r) => circle_through_two(a, b, r, cursor),
        None => circumcircle(a, cursor, b),
    };
    let Some((c, r)) = circle else {
        d.aux.push(Shape::Line(vec![a, b]));
        return;
    };
    let (mid, a0, sweep) = arc_on_circle(a, b, c, r, cursor);
    d.end = if ctx.lock(FieldId::Radius).is_none() {
        cursor
    } else {
        mid
    };
    d.solid.push(Shape::Arc {
        center: c,
        radius: r,
        start: a0,
        sweep,
    });
    d.aux.push(Shape::Line(vec![a, b]));
    let dir = unit_or(mid - c, Vec2::X);
    // The arc spans the chord between its ends, so a radius below half of
    // it does not exist: the preview shows the semicircle, the click is
    // refused until the value is valid.
    let half_chord = a.distance(b) * 0.5;
    d.fields = vec![field(FieldId::Radius, r, mid, dir).with_min(half_chord, "half the chord")];
    let fits = ctx
        .lock(FieldId::Radius)
        .is_none_or(|lock| !below(lock.abs(), half_chord));
    if r > EPS && sweep.abs() > ANGULAR_TOL && fits {
        d.spec = Some(Spec::Arc3 {
            start: a,
            mid,
            end: b,
        });
    }
}

fn arc_radius(d: &mut Draft, c: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let live = cursor - c;
    let dir = unit_or(live, Vec2::X);
    let r = ctx.lock(FieldId::Radius).map_or(live.length(), f64::abs);
    let end = if ctx.lock(FieldId::Radius).is_none() {
        cursor
    } else {
        c + dir * r
    };
    d.end = end;
    d.aux.push(Shape::Circle {
        center: c,
        radius: r,
    });
    d.solid.push(Shape::Line(vec![c, end]));
    d.fields = vec![field(FieldId::Radius, r, (c + end) * 0.5, left(dir))];
}

fn arc_sweep(d: &mut Draft, c: Vec2, s: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    d.complete = true;
    let radius = s.distance(c);
    if radius < EPS {
        return;
    }
    let a0 = (s - c).to_angle();
    let raw = wrap_tau(((cursor - c).to_angle()) - a0);
    let live = pick_sweep(raw, ctx.sweep_prev);
    let sweep = match ctx.lock(FieldId::Sweep) {
        Some(l) => {
            // Short of a full turn by at least the linear resolution along
            // the arc: a full turn has no distinct end vertex.
            let mag = l.abs().to_radians().min(TAU - LINEAR_TOL / radius);
            let sign = if live < 0.0 { -1.0 } else { 1.0 } * if l < 0.0 { -1.0 } else { 1.0 };
            mag * sign
        }
        None => live,
    };
    d.sweep = Some(sweep);
    let ang_end = a0 + sweep;
    let e = c + polar(ang_end) * radius;
    // The arc ends on its circle, not under the cursor: the click is the
    // end vertex (and may bind its snap) only where the cursor already lies
    // on the circle.
    d.end = if ctx.lock(FieldId::Sweep).is_none() && Tolerance::default().pt2_eq(e, cursor) {
        cursor
    } else {
        e
    };
    d.solid.push(Shape::Arc {
        center: c,
        radius,
        start: a0,
        sweep,
    });
    d.aux.push(Shape::Line(vec![c, s]));
    d.aux.push(Shape::Line(vec![c, e]));
    d.fields = vec![field(
        FieldId::Sweep,
        sweep.abs().to_degrees(),
        c + polar(a0 + sweep * 0.5) * (radius * 0.6),
        polar(a0 + sweep * 0.5),
    )];
    if sweep.abs() > ANGULAR_TOL {
        d.spec = Some(Spec::ArcCenter {
            center: c,
            start: s,
            end: e,
            ccw: sweep > 0.0,
        });
    }
}

/// Tangent arc from the end `s` of a curve (leaving along `tangent`). The
/// cursor decides the side, and the radius and end unless the radius or the
/// sweep is locked: a locked radius puts the centre that far from `s` on the
/// cursor's side (the end follows the cursor's direction from the centre), a
/// locked sweep ends the arc that many degrees from `s` (a negative value
/// takes the other side).
fn arc_tangent(d: &mut Draft, s: Vec2, tangent: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    d.complete = true;
    d.end = cursor;
    let lock_r = ctx.lock(FieldId::Radius).map(f64::abs);
    let lock_s = ctx.lock(FieldId::Sweep);
    let Some(t) = tangent.try_normalize() else {
        return;
    };
    let w = cursor - s;
    let n = left(t);
    let (c, radius, sweep, end) = if lock_r.is_none() && lock_s.is_none() {
        let Some((c, rho, sweep)) = tangent_arc(s, t, cursor) else {
            d.solid.push(Shape::Line(vec![s, cursor]));
            return;
        };
        (c, rho.abs(), sweep, cursor)
    } else {
        let mut side = if w.dot(n) < 0.0 { -1.0 } else { 1.0 };
        if lock_s.is_some_and(|l| l < 0.0) {
            side = -side;
        }
        let radius = match lock_r {
            Some(r) => r,
            None => {
                let wn = w.dot(n).abs();
                if wn < ANGULAR_TOL * w.length().max(1.0) {
                    d.solid.push(Shape::Line(vec![s, cursor]));
                    return;
                }
                w.length_squared() / (2.0 * wn)
            }
        };
        if !radius.is_finite() || radius <= EPS {
            return;
        }
        let c = s + n * (side * radius);
        let a_s = (s - c).to_angle();
        let sweep = match lock_s {
            Some(l) => side * l.abs().to_radians().min(TAU - LINEAR_TOL / radius),
            None => {
                let a_e = (cursor - c).to_angle();
                if side > 0.0 {
                    wrap_tau(a_e - a_s)
                } else {
                    -wrap_tau(a_s - a_e)
                }
            }
        };
        (c, radius, sweep, c + polar(a_s + sweep) * radius)
    };
    let a_s = (s - c).to_angle();
    d.end = end;
    d.solid.push(Shape::Arc {
        center: c,
        radius,
        start: a_s,
        sweep,
    });
    d.aux.push(Shape::Line(vec![c, s]));
    d.aux.push(Shape::Line(vec![c, end]));
    let mid = a_s + sweep * 0.5;
    d.fields = vec![
        field(
            FieldId::Radius,
            radius,
            (c + end) * 0.5,
            left(unit_or(end - c, Vec2::X)),
        ),
        field(
            FieldId::Sweep,
            sweep.abs().to_degrees(),
            c + polar(mid) * (radius * 0.6),
            polar(mid),
        ),
    ];
    if sweep.abs() > ANGULAR_TOL && end.distance(s) > EPS {
        d.spec = Some(Spec::TangentArc {
            start: s,
            tangent: t,
            end,
        });
    }
}

fn polygon_radius(d: &mut Draft, mode: PolygonMode, c: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let n = ctx.sides.clamp(3, 64);
    let live = cursor - c;
    let dir = unit_or(live, Vec2::X);
    let r_in = ctx.lock(FieldId::Radius).map_or(live.length(), f64::abs);
    let end = if ctx.lock(FieldId::Radius).is_none() {
        cursor
    } else {
        c + dir * r_in
    };
    d.end = end;
    let phi = dir.y.atan2(dir.x);
    let (radius, rotation) = match mode {
        PolygonMode::Circumscribed => (r_in / (PI / n as f64).cos(), phi - PI / n as f64),
        _ => (r_in, phi),
    };
    d.solid
        .push(Shape::Loop(polygon_vertices(c, radius, n, rotation)));
    d.aux.push(Shape::Circle {
        center: c,
        radius: r_in,
    });
    d.aux.push(Shape::Line(vec![c, end]));
    d.fields = vec![
        field(FieldId::Radius, r_in, (c + end) * 0.5, left(dir)),
        field(
            FieldId::Sides,
            n as f64,
            c + Vec2::new(0.0, -radius),
            Vec2::new(0.0, -1.0),
        ),
    ];
    d.complete = true;
    if radius > EPS {
        d.spec = Some(Spec::Polygon {
            center: c,
            radius,
            sides: n,
            rotation_deg: rotation.to_degrees(),
            kind: match mode {
                PolygonMode::Circumscribed => PolygonKind::Circumscribed,
                _ => PolygonKind::Inscribed,
            },
        });
    }
}

/// The regular polygon on the edge `a`→`b`, on its left or (`right`) on its
/// right: centre, circumradius and the angle of the vertex `a`.
fn edge_polygon(a: Vec2, b: Vec2, n: u32, right: bool) -> Option<(Vec2, f64, f64)> {
    let e = a.distance(b);
    if e <= EPS {
        return None;
    }
    let half = PI / n as f64;
    let radius = e / (2.0 * half.sin());
    let apothem = e / (2.0 * half.tan());
    let side = if right { -1.0 } else { 1.0 };
    let center = (a + b) * 0.5 + left((b - a) / e) * (apothem * side);
    Some((center, radius, (a - center).to_angle()))
}

/// The edge polygon between its first click and the other end of the edge:
/// the edge's length and angle (and the side count) follow the cursor. The
/// next click places the end of the edge; the one after picks the side.
fn polygon_edge(d: &mut Draft, a: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let n = ctx.sides.clamp(3, 64);
    let seg = segment(
        a,
        cursor,
        ctx.lock(FieldId::Length),
        ctx.lock(FieldId::Angle),
    );
    let b = seg.end;
    d.end = b;
    d.fields = length_angle_fields(a, &seg, FieldId::Length);
    d.fields.push(field(
        FieldId::Sides,
        n as f64,
        (a + b) * 0.5 - left(seg.dir) * (seg.length * 0.5),
        -left(seg.dir),
    ));
    d.solid.push(Shape::Line(vec![a, b]));
    if let Some((center, radius, rotation)) = edge_polygon(a, b, n, false) {
        d.aux
            .push(Shape::Loop(polygon_vertices(center, radius, n, rotation)));
    }
}

/// The last stage of the edge polygon: the edge `a`→`b` is set and the side
/// of it the cursor is on is the side the polygon goes on;
/// the side count can still be typed.
fn polygon_edge_side(d: &mut Draft, a: Vec2, b: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let n = ctx.sides.clamp(3, 64);
    d.complete = true;
    d.end = cursor;
    let right = left(b - a).dot(cursor - a) < 0.0;
    let Some((center, radius, rotation)) = edge_polygon(a, b, n, right) else {
        d.solid.push(Shape::Line(vec![a, b]));
        return;
    };
    d.solid
        .push(Shape::Loop(polygon_vertices(center, radius, n, rotation)));
    let away = unit_or(center - (a + b) * 0.5, Vec2::Y);
    d.fields = vec![field(FieldId::Sides, n as f64, center, away)];
    d.spec = Some(Spec::Polygon {
        center,
        radius,
        sides: n,
        rotation_deg: rotation.to_degrees(),
        kind: PolygonKind::Edge { a, b, right },
    });
}

fn slot_first(d: &mut Draft, kind: SlotKind, p0: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let half = kind == SlotKind::CenterPoint;
    let len_lock = ctx
        .lock(FieldId::Length)
        .map(|l| if half { l * 0.5 } else { l });
    let seg = segment(p0, cursor, len_lock, ctx.lock(FieldId::Angle));
    d.end = seg.end;
    let from = if half { p0 * 2.0 - seg.end } else { p0 };
    d.aux.push(Shape::Line(vec![from, seg.end]));
    let total = if half { seg.length * 2.0 } else { seg.length };
    let mut fields = length_angle_fields(p0, &seg, FieldId::Length);
    fields[0].live = total;
    fields[0].at = (from + seg.end) * 0.5;
    d.fields = fields;
}

fn slot_width(d: &mut Draft, kind: SlotKind, p0: Vec2, p1: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    d.complete = true;
    let axis_a = if kind == SlotKind::CenterPoint {
        p0 * 2.0 - p1
    } else {
        p0
    };
    let dir = unit_or(p1 - axis_a, Vec2::X);
    let n = left(dir);
    let off = (cursor - axis_a).dot(n);
    let w = ctx.lock(FieldId::Width).map_or(off.abs() * 2.0, f64::abs);
    let side = if off < 0.0 { -1.0 } else { 1.0 };
    d.end = if ctx.lock(FieldId::Width).is_none() {
        cursor
    } else {
        // Keep the click on the axis side that was chosen.
        axis_a + dir * (cursor - axis_a).dot(dir) + n * (side * w * 0.5)
    };
    d.aux.push(Shape::Line(vec![axis_a, p1]));
    let anchor = (axis_a + p1) * 0.5 + n * (side * w * 0.5);
    d.fields = vec![field(FieldId::Width, w, anchor, n * side)];
    let Some((a, b)) = slot_centers(kind, p0, p1, w) else {
        return;
    };
    if w <= EPS {
        return;
    }
    d.solid.push(Shape::Loop(slot_outline(a, b, w, 48)));
    d.spec = Some(Spec::Slot {
        a,
        b,
        width: w,
        kind,
    });
}

fn arc_slot(d: &mut Draft, mode: SlotMode, pts: &[Vec2], cursor: Vec2, ctx: &ResolveCtx) {
    let centre_point = mode == SlotMode::CenterPointArc;
    let need = 3;
    if pts.len() < need {
        // Centre line construction.
        let mut all = pts.to_vec();
        all.push(cursor);
        if centre_point && pts.len() == 2 {
            let c = pts[0];
            let s = pts[1];
            let r = s.distance(c);
            let a0 = (s - c).to_angle();
            let raw = wrap_tau((cursor - c).to_angle() - a0);
            let sweep = pick_sweep(raw, ctx.sweep_prev);
            d.sweep = Some(sweep);
            d.solid.push(Shape::Arc {
                center: c,
                radius: r,
                start: a0,
                sweep,
            });
            d.aux.push(Shape::Line(vec![c, s]));
        } else if !centre_point && pts.len() == 2 {
            if let Some((c, r)) = circumcircle(pts[0], cursor, pts[1]) {
                let (_, a0, sweep) = arc_on_circle(pts[0], pts[1], c, r, cursor);
                d.solid.push(Shape::Arc {
                    center: c,
                    radius: r,
                    start: a0,
                    sweep,
                });
            }
            d.aux.push(Shape::Line(vec![pts[0], pts[1]]));
        } else {
            d.aux.push(Shape::Line(all));
        }
        return;
    }
    // Width stage: derive the centre line from the three points.
    d.complete = true;
    let (c, r, a0, sweep) = if centre_point {
        let c = pts[0];
        let r = pts[1].distance(c);
        let a0 = (pts[1] - c).to_angle();
        let end_ang = (pts[2] - c).to_angle();
        let sweep = pick_sweep(wrap_tau(end_ang - a0), ctx.sweep_prev);
        (c, r, a0, sweep)
    } else {
        let Some((c, r)) = circumcircle(pts[0], pts[2], pts[1]) else {
            return;
        };
        let (_, a0, sweep) = arc_on_circle(pts[0], pts[1], c, r, pts[2]);
        (c, r, a0, sweep)
    };
    if r < EPS {
        return;
    }
    let live = ((cursor - c).length() - r).abs() * 2.0;
    let w = ctx.lock(FieldId::Width).map_or(live, f64::abs);
    d.end = if ctx.lock(FieldId::Width).is_none() {
        cursor
    } else {
        c + unit_or(cursor - c, Vec2::X) * (r + w * 0.5)
    };
    d.solid
        .push(Shape::Loop(arc_slot_outline(c, r, a0, sweep, w, 64)));
    d.aux.push(Shape::Arc {
        center: c,
        radius: r,
        start: a0,
        sweep,
    });
    let mid = a0 + sweep * 0.5;
    d.fields = vec![field(
        FieldId::Width,
        w,
        c + polar(mid) * (r + w * 0.5),
        polar(mid),
    )];
    if w > EPS {
        d.spec = Some(Spec::ArcSlot {
            points: pts.to_vec(),
            width: w,
            center_point: centre_point,
            ccw: sweep > 0.0,
        });
    }
}

/// Stage of the ellipse tool between the centre and the end of the major
/// axis: the major radius and the direction of the axis.
fn ellipse_axis(d: &mut Draft, c: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    let seg = segment(
        c,
        cursor,
        ctx.lock(FieldId::Major),
        ctx.lock(FieldId::Angle),
    );
    d.end = seg.end;
    d.aux.push(Shape::Line(vec![c * 2.0 - seg.end, seg.end]));
    d.fields = length_angle_fields(c, &seg, FieldId::Major);
}

/// The ellipse through the cursor (`add_ellipse_through`), or with the
/// locked semi-minor radius.
fn ellipse(d: &mut Draft, c: Vec2, major: Vec2, cursor: Vec2, ctx: &ResolveCtx) {
    d.complete = true;
    d.end = cursor;
    let axis = major - c;
    let a = axis.length();
    if a < EPS {
        return;
    }
    let u = axis / a;
    let (x, y) = ((cursor - c).dot(u), left(u).dot(cursor - c));
    let locked = ctx.lock(FieldId::Minor).map(f64::abs);
    // The ellipse through (x, y): (x/a)^2 + (y/b)^2 = 1.
    let s = 1.0 - (x / a) * (x / a);
    let through = (y.abs() > EPS && s > ANGULAR_TOL).then(|| y.abs() / s.sqrt());
    let minor = locked.or(through);
    let drawn = minor.unwrap_or(y.abs()).max(EPS);
    d.aux.push(Shape::Line(vec![c * 2.0 - major, major]));
    d.solid
        .push(Shape::Loop(ellipse_points(c, axis, drawn, 96)));
    let side = if y < 0.0 { -1.0 } else { 1.0 };
    d.fields = vec![field(
        FieldId::Minor,
        drawn,
        c + left(u) * (side * drawn),
        left(u) * side,
    )];
    match minor {
        Some(m) if m > EPS => {
            d.spec = Some(Spec::Ellipse {
                center: c,
                major,
                through: cursor,
                minor: locked,
            });
        }
        _ => {
            d.note = Some(
                "The point must lie off the major axis and between its ends (or type a minor radius)"
                    .into(),
            );
        }
    }
}

/// The conic from the two ends to the apex under the cursor, shaped by the
/// typed rho (0.5, a parabola, until one is typed).
fn conic(d: &mut Draft, s: Vec2, e: Vec2, apex: Vec2, ctx: &ResolveCtx) {
    d.complete = true;
    d.end = apex;
    let rho = ctx.lock(FieldId::Rho).unwrap_or(0.5);
    d.aux.push(Shape::Line(vec![s, apex, e]));
    let shoulder = cad_sketch::conic_shoulder(s, apex, e, rho);
    let away = (shoulder - (s + e) * 0.5)
        .try_normalize()
        .unwrap_or(Vec2::Y);
    d.fields = vec![field(FieldId::Rho, rho, shoulder, away)];
    match cad_sketch::conic_nurbs(s, apex, e, rho) {
        Some(n) => {
            let pts = (0..=64)
                .map(|i| {
                    let p = n.eval(i as f64 / 64.0);
                    Vec2::new(p.x, p.y)
                })
                .collect();
            d.solid.push(Shape::Line(pts));
            d.spec = Some(Spec::Conic {
                start: s,
                end: e,
                apex,
                rho,
            });
        }
        None => {
            d.note = Some("The apex must lie off the line through the two ends".into());
        }
    }
}

#[cfg(test)]
mod tests;
