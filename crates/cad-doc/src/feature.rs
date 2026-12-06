//! Feature definitions: the serializable description of the timeline.

use cad_brep::TopoName;
use cad_math::{Point3, Vec2, Vec3};
use cad_sketch::Sketch;
use serde::{Deserialize, Serialize};

/// Identifier of a feature (stable within a document).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FeatureId(pub u32);

impl FeatureId {
    /// No feature: ids are handed out from 1, so 0 never names one (an
    /// extrude of planar faces only has no sketch).
    pub const NONE: FeatureId = FeatureId(0);

    /// Is this [`FeatureId::NONE`]?
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Identifier of a body: the feature that created it and the index of the
/// body among that feature's outputs. Later features modify the body in
/// place, so the id stays valid along the whole timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BodyId {
    /// Creating feature.
    pub feature: FeatureId,
    /// Output index within the feature.
    pub index: u32,
}

impl BodyId {
    /// Body `index` created by `feature`.
    pub const fn new(feature: FeatureId, index: u32) -> Self {
        Self { feature, index }
    }
}

/// Reference to a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BodyRef(pub BodyId);

/// Reference to a plane to sketch on or offset from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PlaneRef {
    /// World XY plane.
    XY,
    /// World YZ plane.
    YZ,
    /// World ZX plane.
    ZX,
    /// A construction plane feature.
    Plane(FeatureId),
    /// A planar face of a body, by persistent name with a geometric hint
    /// used when the name cannot be found.
    Face {
        /// Body.
        body: BodyRef,
        /// Persistent face name.
        name: TopoName,
        /// A point on the face and its normal at creation time.
        hint: Option<(Point3, Vec3)>,
    },
}

/// Selects a closed profile of a sketch by a point inside it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileSelector {
    /// A point inside the region, in sketch coordinates.
    pub point: Vec2,
}

/// How an operation combines with existing bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    /// Create a new body.
    NewBody,
    /// Union with the target bodies.
    Join,
    /// Subtract from the target bodies.
    Cut,
    /// Intersect with the target bodies.
    Intersect,
}

/// Extrusion direction relative to the sketch normal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    /// Along the normal.
    Normal,
    /// Against the normal.
    Reverse,
    /// Both ways, half the distance each.
    Symmetric,
}

/// A sketch on a plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchFeature {
    /// Plane the sketch lies on.
    pub plane: PlaneRef,
    /// The sketch.
    pub sketch: Sketch,
    /// Expressions driving dimensional constraints, by constraint id.
    #[serde(default)]
    pub dimension_expressions: Vec<(cad_sketch::ConstraintId, String)>,
    /// Model geometry projected into the sketch (Project / Include).
    #[serde(default)]
    pub projections: Vec<Projection>,
    /// Model parameter names of the dimensional constraints (`d1`, `d2`, …
    /// or a name given by the user), by constraint id. Every dimension gets
    /// one when the document regenerates (see [`crate::model_params`]).
    #[serde(default)]
    pub dimension_names: Vec<(cad_sketch::ConstraintId, String)>,
    /// Where the labels of placed or dragged dimensions sit, by constraint
    /// id: an offset in sketch coordinates from the dimension's anchor
    /// ([`cad_sketch::ConstraintKind::label_anchor`]), so a label follows its
    /// geometry. Dimensions without an entry are laid out automatically.
    #[serde(default)]
    pub dimension_labels: Vec<(cad_sketch::ConstraintId, Vec2)>,
    /// Expressions driving the heights of texts, by text id (a text made
    /// by `sketch.text` gets a user parameter `TextHeight<n>`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_expressions: Vec<(cad_sketch::TextId, String)>,
    /// Expressions driving the quantities, distances and angles of the
    /// sketch's patterns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pattern_expressions: Vec<(cad_sketch::PatternId, cad_sketch::PatternValue, String)>,
}

impl SketchFeature {
    /// Label offset of a dimension (from its anchor), if it was placed.
    pub fn dimension_label(&self, constraint: cad_sketch::ConstraintId) -> Option<Vec2> {
        self.dimension_labels
            .iter()
            .find(|(c, _)| *c == constraint)
            .map(|(_, v)| *v)
    }

    /// Model parameter name of a dimension.
    pub fn dimension_name(&self, constraint: cad_sketch::ConstraintId) -> Option<&str> {
        self.dimension_names
            .iter()
            .find(|(c, _)| *c == constraint)
            .map(|(_, n)| n.as_str())
    }

    /// Expression driving a dimension.
    pub fn dimension_expression(&self, constraint: cad_sketch::ConstraintId) -> Option<&str> {
        self.dimension_expressions
            .iter()
            .find(|(c, _)| *c == constraint)
            .map(|(_, e)| e.as_str())
    }

    /// The dimension with the given model parameter name.
    pub fn dimension_named(&self, name: &str) -> Option<cad_sketch::ConstraintId> {
        self.dimension_names
            .iter()
            .find(|(_, n)| n == name)
            .map(|(c, _)| *c)
    }
}

/// Geometry outside a sketch that is projected into it (Project / Include).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ProjectionSource {
    /// An edge of a body, projected along the sketch normal.
    Edge {
        /// Body.
        body: BodyRef,
        /// Persistent edge name.
        name: TopoName,
        /// Mid point at creation, used when the name cannot be found.
        #[serde(default)]
        hint: Option<Point3>,
    },
    /// A vertex of a body.
    Vertex {
        /// Body.
        body: BodyRef,
        /// Persistent vertex name.
        name: TopoName,
        /// Position at creation, used when the name cannot be found.
        #[serde(default)]
        hint: Option<Point3>,
    },
    /// An entity of another sketch.
    SketchEntity {
        /// Source sketch feature.
        sketch: FeatureId,
        /// Entity in that sketch.
        entity: cad_sketch::EntityId,
    },
    /// One curve where the sketch plane cuts a body (Intersect): the body
    /// as it is before the sketch is sectioned again on every
    /// regeneration and the curve is found by its face and position.
    Intersect {
        /// Body.
        body: BodyRef,
        /// Persistent name of the face the curve lies on (for a curve along
        /// an edge in the plane, one of the faces at that edge).
        #[serde(default)]
        face: Option<TopoName>,
        /// A point on the curve at creation: picks the curve among several
        /// on the face, and finds it again when the face is lost.
        #[serde(default)]
        hint: Option<Point3>,
    },
}

/// A projection and the reference entities it maintains in the sketch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Projection {
    /// What is projected.
    pub source: ProjectionSource,
    /// The projected curve or point entity.
    pub entity: cad_sketch::EntityId,
    /// Point entities the curve is built on, in the order the projection
    /// code expects.
    pub points: Vec<cad_sketch::EntityId>,
}

/// Extrude profiles of a sketch, planar faces of bodies, or both (the
/// Profiles input takes either).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtrudeFeature {
    /// Source sketch ([`FeatureId::NONE`] when only `faces` are extruded).
    pub sketch: FeatureId,
    /// Profiles to extrude (empty = all; ignored without a sketch).
    pub profiles: Vec<ProfileSelector>,
    /// Distance expression.
    pub distance: String,
    /// Direction.
    pub direction: Direction,
    /// Operation.
    pub operation: Operation,
    /// Target bodies for join/cut/intersect (empty = every existing body
    /// whose bounding box overlaps the result).
    pub targets: Vec<BodyRef>,
    /// Planar faces extruded as profiles: each face's outline and holes,
    /// along the face's outward normal ("normal" points out of the body).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<FaceSel>,
}

impl ExtrudeFeature {
    /// The sketch whose profiles it extrudes, if any.
    pub fn sketch(&self) -> Option<FeatureId> {
        (!self.sketch.is_none()).then_some(self.sketch)
    }
}

/// Revolve profiles of a sketch about an axis in the sketch plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RevolveFeature {
    /// Source sketch.
    pub sketch: FeatureId,
    /// Profiles (empty = all).
    pub profiles: Vec<ProfileSelector>,
    /// Axis origin in sketch coordinates.
    pub axis_origin: Vec2,
    /// Axis direction in sketch coordinates.
    pub axis_dir: Vec2,
    /// Angle expression.
    pub angle: String,
    /// Operation.
    pub operation: Operation,
    /// Targets.
    pub targets: Vec<BodyRef>,
}

/// Boolean between existing bodies. A `Cut` with no tools removes the
/// target body (the "delete body" feature).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BooleanFeature {
    /// Target body (modified in place).
    pub target: BodyRef,
    /// Tool bodies (consumed unless `keep_tools`).
    pub tools: Vec<BodyRef>,
    /// Operation (`NewBody` is treated as `Join`).
    pub operation: Operation,
    /// Keep the tool bodies.
    pub keep_tools: bool,
}

/// A geometric input of a construction feature: origin geometry, a
/// construction feature, topology of a body by persistent name, a sketch
/// entity, or a fixed location.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GeomRef {
    /// The origin point.
    Origin,
    /// An origin axis: 0 X, 1 Y, 2 Z.
    Axis(u8),
    /// A plane: origin plane, construction plane or planar face.
    Plane(PlaneRef),
    /// A construction plane, axis or point.
    Construction(FeatureId),
    /// A face of a body.
    Face {
        /// Body.
        body: BodyRef,
        /// Persistent face name.
        name: TopoName,
    },
    /// An edge of a body.
    Edge {
        /// Body.
        body: BodyRef,
        /// Persistent edge name.
        name: TopoName,
    },
    /// A vertex of a body.
    Vertex {
        /// Body.
        body: BodyRef,
        /// Persistent vertex name.
        name: TopoName,
    },
    /// A point or curve of a sketch.
    Sketch {
        /// The sketch feature.
        sketch: FeatureId,
        /// The entity.
        entity: cad_sketch::EntityId,
    },
    /// A fixed location (a picked point).
    At(Point3),
}

impl GeomRef {
    /// The feature it depends on (a construction feature or a sketch).
    pub fn feature_dep(&self) -> Option<FeatureId> {
        match self {
            GeomRef::Construction(f) | GeomRef::Plane(PlaneRef::Plane(f)) => Some(*f),
            GeomRef::Sketch { sketch, .. } => Some(*sketch),
            _ => None,
        }
    }

    /// The body it reads.
    pub fn body_dep(&self) -> Option<BodyRef> {
        match self {
            GeomRef::Face { body, .. }
            | GeomRef::Edge { body, .. }
            | GeomRef::Vertex { body, .. }
            | GeomRef::Plane(PlaneRef::Face { body, .. }) => Some(*body),
            _ => None,
        }
    }
}

/// Construction plane (CONSTRUCT > planes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PlaneFeature {
    /// Offset from another plane along its normal; with `to`, through that
    /// object and then `distance` further (Extent To Object).
    Offset {
        /// Base plane.
        base: PlaneRef,
        /// Offset expression.
        distance: String,
        /// The object the plane passes through.
        #[serde(default)]
        to: Option<GeomRef>,
    },
    /// Rotated about an axis lying in the base plane.
    Angled {
        /// Base plane.
        base: PlaneRef,
        /// Axis origin (sketch coordinates of the base plane).
        axis_origin: Vec2,
        /// Axis direction.
        axis_dir: Vec2,
        /// Angle expression.
        angle: String,
    },
    /// Plane at Angle about a line (edge, sketch line or axis), 0° in the
    /// line's reference plane.
    AtAngle {
        /// The line.
        line: GeomRef,
        /// Angle expression.
        angle: String,
    },
    /// Tangent Plane to a cylinder, cone, sphere or torus.
    Tangent {
        /// The face.
        face: GeomRef,
        /// Angle about the face's axis.
        angle: String,
        /// A point it touches through, or a plane it is parallel to at 0°.
        reference: Option<GeomRef>,
    },
    /// Midplane of two planes or planar faces.
    Midplane {
        /// First plane.
        a: GeomRef,
        /// Second plane.
        b: GeomRef,
    },
    /// Perpendicular Plane: square to a face or plane at a location.
    Perpendicular {
        /// The face or plane.
        face: GeomRef,
        /// The location (projected onto the face).
        at: GeomRef,
        /// Contain the face's V direction rather than U.
        along_v: bool,
        /// Offset along the new plane's normal.
        distance: String,
    },
    /// Plane Through Two Edges.
    TwoEdges {
        /// First line.
        a: GeomRef,
        /// Second line.
        b: GeomRef,
    },
    /// Plane Through Three Points.
    ThreePoints {
        /// The points; the first is the origin.
        points: [GeomRef; 3],
    },
    /// Plane Along Path: normal to a path at a distance along it.
    AlongPath {
        /// The path.
        path: GeomRef,
        /// Distance expression (a fraction when `proportional`).
        distance: String,
        /// Proportional (0..1) rather than a length.
        proportional: bool,
    },
    /// User Coordinate System: a frame (its XY plane is the plane) at a
    /// point, aligned to optional Z and X inputs, turned and moved.
    Ucs {
        /// The origin.
        origin: GeomRef,
        /// What Z follows (an edge, axis, face or plane).
        z_axis: Option<GeomRef>,
        /// What X follows.
        x_axis: Option<GeomRef>,
        /// Angles about the X, Y and Z axes.
        angles: [String; 3],
        /// Offsets along X, Y and Z.
        offsets: [String; 3],
    },
}

impl PlaneFeature {
    /// Its geometric inputs.
    pub fn inputs(&self) -> Vec<&GeomRef> {
        match self {
            PlaneFeature::Offset { to, .. } => to.iter().collect(),
            PlaneFeature::Angled { .. } => vec![],
            PlaneFeature::AtAngle { line, .. } => vec![line],
            PlaneFeature::Tangent {
                face, reference, ..
            } => std::iter::once(face).chain(reference.iter()).collect(),
            PlaneFeature::Midplane { a, b } | PlaneFeature::TwoEdges { a, b } => vec![a, b],
            PlaneFeature::Perpendicular { face, at, .. } => vec![face, at],
            PlaneFeature::ThreePoints { points } => points.iter().collect(),
            PlaneFeature::AlongPath { path, .. } => vec![path],
            PlaneFeature::Ucs {
                origin,
                z_axis,
                x_axis,
                ..
            } => std::iter::once(origin)
                .chain(z_axis.iter())
                .chain(x_axis.iter())
                .collect(),
        }
    }

    /// The plane it is built on, if any.
    pub fn base(&self) -> Option<&PlaneRef> {
        match self {
            PlaneFeature::Offset { base, .. } | PlaneFeature::Angled { base, .. } => Some(base),
            _ => None,
        }
    }

    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        match self {
            PlaneFeature::Offset { distance, .. }
            | PlaneFeature::Perpendicular { distance, .. }
            | PlaneFeature::AlongPath { distance, .. } => vec![distance.as_str()],
            PlaneFeature::Angled { angle, .. }
            | PlaneFeature::AtAngle { angle, .. }
            | PlaneFeature::Tangent { angle, .. } => vec![angle.as_str()],
            PlaneFeature::Ucs {
                angles, offsets, ..
            } => angles.iter().chain(offsets).map(String::as_str).collect(),
            _ => vec![],
        }
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        match self {
            PlaneFeature::Offset { distance, .. }
            | PlaneFeature::Perpendicular { distance, .. }
            | PlaneFeature::AlongPath { distance, .. } => vec![distance],
            PlaneFeature::Angled { angle, .. }
            | PlaneFeature::AtAngle { angle, .. }
            | PlaneFeature::Tangent { angle, .. } => vec![angle],
            PlaneFeature::Ucs {
                angles, offsets, ..
            } => angles.iter_mut().chain(offsets.iter_mut()).collect(),
            _ => vec![],
        }
    }
}

/// Construction axis (CONSTRUCT > axes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AxisFeature {
    /// Axis Through Cylinder/Cone/Torus (or a circular edge).
    ThroughFace {
        /// The face.
        face: GeomRef,
    },
    /// Axis Perpendicular To Face at a location.
    NormalToFace {
        /// The face or plane.
        face: GeomRef,
        /// The location.
        at: GeomRef,
    },
    /// Axis Through Two Planes.
    TwoPlanes {
        /// First plane.
        a: GeomRef,
        /// Second plane.
        b: GeomRef,
    },
    /// Axis Through Two Points.
    TwoPoints {
        /// First point.
        a: GeomRef,
        /// Second point.
        b: GeomRef,
    },
    /// Axis Through Edge.
    ThroughEdge {
        /// The edge, sketch line or axis.
        edge: GeomRef,
    },
}

impl AxisFeature {
    /// Its geometric inputs.
    pub fn inputs(&self) -> Vec<&GeomRef> {
        match self {
            AxisFeature::ThroughFace { face } => vec![face],
            AxisFeature::NormalToFace { face, at } => vec![face, at],
            AxisFeature::TwoPlanes { a, b } | AxisFeature::TwoPoints { a, b } => vec![a, b],
            AxisFeature::ThroughEdge { edge } => vec![edge],
        }
    }
}

/// Construction point (CONSTRUCT > points).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PointFeature {
    /// Point at Vertex (a vertex, sketch point or any point).
    AtVertex {
        /// The point.
        point: GeomRef,
    },
    /// Point Through Two Edges.
    TwoEdges {
        /// First line.
        a: GeomRef,
        /// Second line.
        b: GeomRef,
    },
    /// Point Through Three Planes.
    ThreePlanes {
        /// The planes.
        planes: [GeomRef; 3],
    },
    /// Point at Center of Circle/Sphere/Torus.
    Center {
        /// A circular edge or sketch curve, a sphere or torus face.
        entity: GeomRef,
    },
    /// Point at Edge and Plane.
    EdgeAndPlane {
        /// The line.
        edge: GeomRef,
        /// The plane.
        plane: GeomRef,
    },
    /// Point Along Path.
    AlongPath {
        /// The path.
        path: GeomRef,
        /// Distance expression (a fraction when `proportional`).
        distance: String,
        /// Proportional (0..1) rather than a length.
        proportional: bool,
    },
}

impl PointFeature {
    /// Its geometric inputs.
    pub fn inputs(&self) -> Vec<&GeomRef> {
        match self {
            PointFeature::AtVertex { point } => vec![point],
            PointFeature::TwoEdges { a, b } => vec![a, b],
            PointFeature::ThreePlanes { planes } => planes.iter().collect(),
            PointFeature::Center { entity } => vec![entity],
            PointFeature::EdgeAndPlane { edge, plane } => vec![edge, plane],
            PointFeature::AlongPath { path, .. } => vec![path],
        }
    }
}

/// Analytic primitives created directly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PrimitiveFeature {
    /// Axis-aligned box.
    Box {
        /// Corner.
        corner: Point3,
        /// Size expressions (x, y, z).
        size: [String; 3],
    },
    /// Cylinder.
    Cylinder {
        /// Base centre.
        base: Point3,
        /// Axis.
        axis: Vec3,
        /// Radius expression.
        radius: String,
        /// Height expression.
        height: String,
    },
    /// Sphere.
    Sphere {
        /// Centre.
        center: Point3,
        /// Radius expression.
        radius: String,
    },
    /// Torus.
    Torus {
        /// Centre.
        center: Point3,
        /// Axis.
        axis: Vec3,
        /// Major radius expression.
        major: String,
        /// Minor radius expression.
        minor: String,
    },
    /// Coil (helical spring of round section).
    Coil {
        /// Start of the axis.
        base: Point3,
        /// Axis.
        axis: Vec3,
        /// Coil diameter expression.
        diameter: String,
        /// Pitch (rise per turn) expression.
        pitch: String,
        /// Number of turns expression.
        turns: String,
        /// Section (wire) diameter expression.
        section: String,
    },
    /// Involute spur gear.
    SpurGear {
        /// Centre of the gear's bottom face.
        center: Point3,
        /// Axis.
        axis: Vec3,
        /// Module expression (mm).
        module: String,
        /// Number of teeth expression.
        teeth: String,
        /// Pressure angle expression (degrees).
        pressure_angle: String,
        /// Face width expression.
        thickness: String,
        /// Bore diameter expression (0: none).
        bore: String,
    },
    /// ISO metric hex bolt, hex nut or plain washer.
    Fastener {
        /// Centre of the bearing face.
        base: Point3,
        /// Axis (the shank's direction).
        axis: Vec3,
        /// Bolt, nut or washer.
        kind: FastenerKind,
        /// ISO size ("M8").
        size: String,
        /// Bolt shank length expression.
        length: String,
    },
}

/// What a fastener primitive makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FastenerKind {
    /// Hex head bolt (ISO 4017).
    Bolt,
    /// Hex nut (ISO 4032).
    Nut,
    /// Plain washer (ISO 7089).
    Washer,
}

impl PrimitiveFeature {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        match self {
            PrimitiveFeature::Box { size, .. } => size.iter().map(|s| s.as_str()).collect(),
            PrimitiveFeature::Cylinder { radius, height, .. } => {
                vec![radius.as_str(), height.as_str()]
            }
            PrimitiveFeature::Sphere { radius, .. } => vec![radius.as_str()],
            PrimitiveFeature::Torus { major, minor, .. } => vec![major.as_str(), minor.as_str()],
            PrimitiveFeature::Coil {
                diameter,
                pitch,
                turns,
                section,
                ..
            } => vec![
                diameter.as_str(),
                pitch.as_str(),
                turns.as_str(),
                section.as_str(),
            ],
            PrimitiveFeature::SpurGear {
                module,
                teeth,
                pressure_angle,
                thickness,
                bore,
                ..
            } => vec![
                module.as_str(),
                teeth.as_str(),
                pressure_angle.as_str(),
                thickness.as_str(),
                bore.as_str(),
            ],
            PrimitiveFeature::Fastener { length, .. } => vec![length.as_str()],
        }
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        match self {
            PrimitiveFeature::Box { size, .. } => size.iter_mut().collect(),
            PrimitiveFeature::Cylinder { radius, height, .. } => vec![radius, height],
            PrimitiveFeature::Sphere { radius, .. } => vec![radius],
            PrimitiveFeature::Torus { major, minor, .. } => vec![major, minor],
            PrimitiveFeature::Coil {
                diameter,
                pitch,
                turns,
                section,
                ..
            } => vec![diameter, pitch, turns, section],
            PrimitiveFeature::SpurGear {
                module,
                teeth,
                pressure_angle,
                thickness,
                bore,
                ..
            } => vec![module, teeth, pressure_angle, thickness, bore],
            PrimitiveFeature::Fastener { length, .. } => vec![length],
        }
    }

    /// The timeline label (also the base of the feature's name).
    pub fn label(&self) -> &'static str {
        match self {
            PrimitiveFeature::Box { .. } => "Box",
            PrimitiveFeature::Cylinder { .. } => "Cylinder",
            PrimitiveFeature::Sphere { .. } => "Sphere",
            PrimitiveFeature::Torus { .. } => "Torus",
            PrimitiveFeature::Coil { .. } => "Coil",
            PrimitiveFeature::SpurGear { .. } => "Spur Gear",
            PrimitiveFeature::Fastener {
                kind: FastenerKind::Bolt,
                ..
            } => "Bolt",
            PrimitiveFeature::Fastener {
                kind: FastenerKind::Nut,
                ..
            } => "Nut",
            PrimitiveFeature::Fastener {
                kind: FastenerKind::Washer,
                ..
            } => "Washer",
        }
    }
}

/// Transform or pattern of bodies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TransformFeature {
    /// Align: the bodies move rigidly so `from` (geometry on them) meets
    /// `to`: planes coplanar and facing, lines collinear, points together.
    Align {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// Geometry on the bodies.
        from: GeomRef,
        /// Where it goes.
        to: GeomRef,
        /// Planes face the same way; lines run the other way.
        flip: bool,
    },
    /// Scale bodies uniformly about a point, in place.
    Scale {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// The point that stays put.
        point: Point3,
        /// Scale factor expression.
        factor: String,
    },
    /// Split Body by a plane: the body keeps the part on the side the
    /// plane's normal points to; the other part is a new body.
    Split {
        /// Body.
        body: BodyRef,
        /// Splitting plane (origin, construction plane or planar face).
        plane: PlaneRef,
        /// Instead of the plane: a line the splitting plane goes through,
        /// at `angle` from the line's reference plane.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<GeomRef>,
        /// The splitting plane moved along its normal (length expression).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<String>,
        /// The splitting plane turned about the line (angle expression).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        angle: Option<String>,
    },
    /// Move/Copy (rotate about an axis, then translate). With `copy` the
    /// bodies stay and moved copies are new bodies (Create Copy).
    Move {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// Translation.
        translation: Vec3,
        /// Rotation axis origin.
        axis_origin: Point3,
        /// Rotation axis.
        axis: Vec3,
        /// Angle expression.
        angle: String,
        /// Create Copy: leave the bodies and add moved copies.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        copy: bool,
    },
    /// Mirror through a plane, producing new bodies (joined when `join`).
    Mirror {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// Mirror plane.
        plane: PlaneRef,
        /// Union the mirror image with the source.
        join: bool,
    },
    /// Rectangular pattern.
    PatternLinear {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// Direction.
        direction: Vec3,
        /// Spacing expression.
        spacing: String,
        /// Count expression.
        count: String,
        /// Union the instances with the source.
        join: bool,
    },
    /// Circular pattern.
    PatternCircular {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// Axis origin.
        axis_origin: Point3,
        /// Axis.
        axis: Vec3,
        /// Count expression.
        count: String,
        /// Total angle expression.
        total_angle: String,
        /// Union the instances with the source.
        join: bool,
    },
    /// Pattern along a path of sketch curves.
    PatternPath {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// The path (one chain of curves).
        path: CurveSelection,
        /// Number of instances (including the original) expression.
        count: String,
        /// Spacing along the path expression (empty: spread end to end).
        #[serde(default)]
        spacing: String,
        /// Turn the instances with the path.
        aligned: bool,
        /// Union the instances with the source.
        join: bool,
    },
    /// A pattern whose instance `i` (1 to `count` − 1; the original is 0)
    /// is moved, turned and scaled by expressions in `i` and `n` (the
    /// count): variable patterns.
    PatternVariable {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// Number of instances expression.
        count: String,
        /// Translation expressions (x, y, z), lengths.
        translation: [String; 3],
        /// Rotation axis origin.
        axis_origin: Point3,
        /// Rotation axis.
        axis: Vec3,
        /// Rotation angle expression.
        angle: String,
        /// Uniform scale expression (about the axis origin).
        scale: String,
        /// Union the instances with the source.
        join: bool,
    },
    /// Deform bodies in place (bend, twist, taper, shear, lattice).
    Deform {
        /// Bodies.
        bodies: Vec<BodyRef>,
        /// The deformation.
        deformation: Deformation,
    },
}

/// A deformation of bodies (Simple Deform and Lattice). Axis
/// deformations act along `axis` from `origin` over `length`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Deformation {
    /// Bend towards `direction` by `angle` over `length`.
    Bend {
        /// Start of the range on the axis.
        origin: Point3,
        /// Axis.
        axis: Vec3,
        /// Bend direction (perpendicular to the axis).
        direction: Vec3,
        /// Angle expression.
        angle: String,
        /// Length expression.
        length: String,
    },
    /// Twist about the axis.
    Twist {
        /// Start of the range on the axis.
        origin: Point3,
        /// Axis.
        axis: Vec3,
        /// Angle expression.
        angle: String,
        /// Length expression.
        length: String,
    },
    /// Scale across the axis towards `scale` at the end of the range.
    Taper {
        /// Start of the range on the axis.
        origin: Point3,
        /// Axis.
        axis: Vec3,
        /// End scale expression (plain number).
        scale: String,
        /// Length expression.
        length: String,
    },
    /// Shear along `direction`.
    Shear {
        /// Start of the range on the axis.
        origin: Point3,
        /// Axis.
        axis: Vec3,
        /// Shear direction (perpendicular to the axis).
        direction: Vec3,
        /// Shear angle expression.
        angle: String,
        /// Length expression.
        length: String,
    },
    /// Free-form deformation by a control lattice over a box.
    Lattice {
        /// Box corner.
        min: Point3,
        /// Opposite corner.
        max: Point3,
        /// Divisions per direction.
        divisions: [u32; 3],
        /// Moved control points.
        #[serde(default)]
        moves: Vec<LatticeMove>,
    },
}

/// A moved control point of a deformation lattice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatticeMove {
    /// Control point `(i, j, k)`.
    pub index: [u32; 3],
    /// Offset from its rest position.
    pub offset: Vec3,
}

impl Deformation {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        match self {
            Deformation::Bend { angle, length, .. }
            | Deformation::Twist { angle, length, .. }
            | Deformation::Shear { angle, length, .. } => vec![angle.as_str(), length.as_str()],
            Deformation::Taper { scale, length, .. } => vec![scale.as_str(), length.as_str()],
            Deformation::Lattice { .. } => vec![],
        }
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        match self {
            Deformation::Bend { angle, length, .. }
            | Deformation::Twist { angle, length, .. }
            | Deformation::Shear { angle, length, .. } => vec![angle, length],
            Deformation::Taper { scale, length, .. } => vec![scale, length],
            Deformation::Lattice { .. } => vec![],
        }
    }

    /// Its label.
    pub fn label(&self) -> &'static str {
        match self {
            Deformation::Bend { .. } => "Bend",
            Deformation::Twist { .. } => "Twist",
            Deformation::Taper { .. } => "Taper",
            Deformation::Shear { .. } => "Shear",
            Deformation::Lattice { .. } => "Lattice",
        }
    }
}

/// Bodies imported from a file: B-rep bodies (STEP) and mesh bodies (STL,
/// OBJ, 3MF). The data lives in the document's blob table; the feature
/// names it. Output order: the B-rep bodies, then the meshes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportFeature {
    /// Where the bodies came from (file name), for display.
    pub source: String,
    /// Bodies stored inline (documents written before blobs existed;
    /// [`crate::Document::from_def`] moves them into a blob).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<cad_brep::Body>,
    /// The B-rep bodies ([`crate::Blob::Brep`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brep: Option<crate::BlobId>,
    /// The mesh bodies ([`crate::Blob::Mesh`]), one body each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<ImportedMesh>,
    /// A replacement snapshot: output body ids, in B-rep then mesh order.
    /// `Some` clears the earlier solid state before inserting these bodies,
    /// preserving their identities and topology names across direct edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_ids: Option<Vec<BodyId>>,
}

/// A mesh body of an import.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedMesh {
    /// Name from the source file (the body's default name).
    pub name: String,
    /// The mesh.
    pub blob: crate::BlobId,
}

impl ImportFeature {
    /// The blobs it refers to.
    pub fn blobs(&self) -> impl Iterator<Item = crate::BlobId> + '_ {
        self.brep
            .into_iter()
            .chain(self.meshes.iter().map(|m| m.blob))
    }
}

/// Sketch curves a surface feature builds on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurveSelection {
    /// The sketch.
    pub sketch: FeatureId,
    /// Curve entities (empty: every curve that is neither construction
    /// geometry nor a centerline).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<cad_sketch::EntityId>,
}

impl CurveSelection {
    /// Every curve of a sketch.
    pub fn all(sketch: FeatureId) -> Self {
        Self {
            sketch,
            curves: Vec::new(),
        }
    }
}

/// How a swept profile turns along its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SweepOrientation {
    /// Perpendicular to the path (rotation-minimising frames).
    #[default]
    Perpendicular,
    /// Kept as drawn (translated only).
    Parallel,
}

/// The operations of the SURFACE tab. Surface bodies are open shells;
/// Thicken, Stitch (when it closes) and a solid Loft make solids.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SurfaceFeature {
    /// Extrude open or closed sketch curves into a surface: a body per
    /// chain of curves.
    Extrude {
        /// Curves.
        curves: CurveSelection,
        /// Distance expression.
        distance: String,
        /// Direction.
        direction: Direction,
    },
    /// Revolve sketch curves about an axis in the sketch plane.
    Revolve {
        /// Curves.
        curves: CurveSelection,
        /// Axis origin in sketch coordinates.
        axis_origin: Vec2,
        /// Axis direction in sketch coordinates.
        axis_dir: Vec2,
        /// Angle expression.
        angle: String,
    },
    /// Patch: a planar surface filling closed profiles.
    Patch {
        /// Sketch.
        sketch: FeatureId,
        /// Profiles (empty = all).
        profiles: Vec<ProfileSelector>,
    },
    /// Loft through sections of sketch curves (each one chain), in order.
    Loft {
        /// Sections.
        sections: Vec<CurveSelection>,
        /// Cap closed sections into a solid (SOLID > Loft).
        #[serde(default)]
        solid: bool,
    },
    /// Sweep a profile along a path: closed profile regions into solids
    /// (SOLID > Sweep), or sketch curves into surfaces.
    Sweep {
        /// Sketch of the profile.
        sketch: FeatureId,
        /// Solid: the profile regions (empty = all).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        profiles: Vec<ProfileSelector>,
        /// Surface: the profile curves (empty = every non-construction
        /// curve).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        curves: Vec<cad_sketch::EntityId>,
        /// The path: one tangent-continuous chain of curves.
        path: CurveSelection,
        /// Twist over the path (angle expression).
        twist: String,
        /// Profile scale at the path's end (plain number expression).
        scale: String,
        /// Orientation.
        #[serde(default)]
        orientation: SweepOrientation,
        /// Solid (regions) or surface (curves).
        solid: bool,
    },
    /// Pipe: a circular, square or triangular section swept along a path,
    /// hollow when `hollow` names the wall; `solid` false: the tube surface.
    Pipe {
        /// The path: one chain of sketch curves.
        path: CurveSelection,
        /// Section shape: "circular", "square" or "triangular".
        section: String,
        /// Section size expression (diameter or side).
        size: String,
        /// Wall thickness expression; `None`: solid.
        #[serde(default)]
        hollow: Option<String>,
        /// Solid or surface.
        solid: bool,
    },
    /// Offset: a new surface body from faces of a body moved along their
    /// normals.
    Offset {
        /// Source body.
        body: BodyRef,
        /// Faces by persistent name (empty = all).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        faces: Vec<TopoName>,
        /// Distance expression (negative: against the normals).
        distance: String,
    },
    /// Thicken: solids from surface bodies (the surfaces are consumed).
    Thicken {
        /// Surface bodies.
        bodies: Vec<BodyRef>,
        /// Thickness expression (negative: against the normals).
        thickness: String,
        /// Half the thickness each way.
        #[serde(default)]
        symmetric: bool,
    },
    /// Stitch surface bodies along shared edges into the first one; a
    /// closed result is a solid.
    Stitch {
        /// Bodies (the first keeps the result).
        bodies: Vec<BodyRef>,
        /// Gap tolerance expression.
        tolerance: String,
    },
    /// Unstitch: every face of a body becomes a surface body.
    Unstitch {
        /// The body.
        body: BodyRef,
    },
    /// Reverse Normal: flips the faces of surface bodies.
    ReverseNormal {
        /// Bodies.
        bodies: Vec<BodyRef>,
    },
}

impl SurfaceFeature {
    /// The sketches it reads.
    pub fn sketches(&self) -> Vec<FeatureId> {
        match self {
            SurfaceFeature::Extrude { curves, .. } | SurfaceFeature::Revolve { curves, .. } => {
                vec![curves.sketch]
            }
            SurfaceFeature::Patch { sketch, .. } => vec![*sketch],
            SurfaceFeature::Loft { sections, .. } => sections.iter().map(|s| s.sketch).collect(),
            SurfaceFeature::Sweep { sketch, path, .. } => vec![*sketch, path.sketch],
            SurfaceFeature::Pipe { path, .. } => vec![path.sketch],
            _ => vec![],
        }
    }

    /// The bodies it reads.
    pub fn bodies(&self) -> Vec<BodyRef> {
        match self {
            SurfaceFeature::Offset { body, .. } | SurfaceFeature::Unstitch { body } => vec![*body],
            SurfaceFeature::Thicken { bodies, .. }
            | SurfaceFeature::Stitch { bodies, .. }
            | SurfaceFeature::ReverseNormal { bodies } => bodies.clone(),
            _ => vec![],
        }
    }

    /// The bodies it modifies or consumes.
    pub fn modified(&self) -> Vec<BodyRef> {
        match self {
            SurfaceFeature::Offset { .. } => vec![],
            _ => self.bodies(),
        }
    }

    /// Does it create bodies?
    pub fn creates(&self) -> bool {
        !matches!(
            self,
            SurfaceFeature::Stitch { .. } | SurfaceFeature::ReverseNormal { .. }
        )
    }

    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        match self {
            SurfaceFeature::Extrude { distance, .. } | SurfaceFeature::Offset { distance, .. } => {
                vec![distance.as_str()]
            }
            SurfaceFeature::Revolve { angle, .. } => vec![angle.as_str()],
            SurfaceFeature::Sweep { twist, scale, .. } => vec![twist.as_str(), scale.as_str()],
            SurfaceFeature::Pipe { size, hollow, .. } => std::iter::once(size.as_str())
                .chain(hollow.as_deref())
                .collect(),
            SurfaceFeature::Thicken { thickness, .. } => vec![thickness.as_str()],
            SurfaceFeature::Stitch { tolerance, .. } => vec![tolerance.as_str()],
            _ => vec![],
        }
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        match self {
            SurfaceFeature::Extrude { distance, .. } | SurfaceFeature::Offset { distance, .. } => {
                vec![distance]
            }
            SurfaceFeature::Revolve { angle, .. } => vec![angle],
            SurfaceFeature::Sweep { twist, scale, .. } => vec![twist, scale],
            SurfaceFeature::Pipe { size, hollow, .. } => {
                std::iter::once(size).chain(hollow.as_mut()).collect()
            }
            SurfaceFeature::Thicken { thickness, .. } => vec![thickness],
            SurfaceFeature::Stitch { tolerance, .. } => vec![tolerance],
            _ => vec![],
        }
    }

    /// The timeline label (also the base of the feature's name).
    pub fn label(&self) -> &'static str {
        match self {
            SurfaceFeature::Extrude { .. } => "Extrude",
            SurfaceFeature::Revolve { .. } => "Revolve",
            SurfaceFeature::Patch { .. } => "Patch",
            SurfaceFeature::Loft { .. } => "Loft",
            SurfaceFeature::Sweep { .. } => "Sweep",
            SurfaceFeature::Pipe { .. } => "Pipe",
            SurfaceFeature::Offset { .. } => "Offset",
            SurfaceFeature::Thicken { .. } => "Thicken",
            SurfaceFeature::Stitch { .. } => "Stitch",
            SurfaceFeature::Unstitch { .. } => "Unstitch",
            SurfaceFeature::ReverseNormal { .. } => "Reverse Normal",
        }
    }
}

/// Fillet and Chamfer (SOLID > MODIFY): edges of one body rounded with a
/// constant radius or cut back by constant distances.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlendFeature {
    /// The body.
    pub body: BodyRef,
    /// Its edges, by persistent name.
    pub edges: Vec<TopoName>,
    /// Round or cut.
    pub kind: BlendKind,
    /// Tangent Chain: every edge extends over the edges that
    /// continue it smoothly, blended as one (designs saved before the
    /// option read as off).
    #[serde(default)]
    pub tangent_chain: bool,
    /// Swap the sides a chamfer's distances (or distance and angle) apply
    /// to.
    #[serde(default)]
    pub flip: bool,
    /// Trim oversized, overlapping rounds/cuts with solid tools where
    /// supported, preserving the requested size. Older designs stay strict.
    #[serde(default)]
    pub resolve_overlaps: bool,
    /// Keep a valid blend when its requested size exceeds the fit limit.
    /// New blends turn it on (`model.fillet`, `model.chamfer`); designs
    /// saved before it existed stay strict, so a blend that failed there
    /// still fails instead of coming back smaller.
    #[serde(default)]
    pub auto_limit: bool,
    /// Beyond the circular limit, optionally deform into a tangent conic.
    #[serde(default)]
    pub deform_beyond_limit: bool,
    /// Last applied size used as a revalidated fit seed. Persisted so a
    /// bounded spline search is stable across save/regeneration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_seed: Option<f64>,
}

/// The shape of a [`BlendFeature`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BlendKind {
    /// A round: of constant `radius`; of constant chord (`chord`: the
    /// radius follows the angle between the faces so the contact curves
    /// stay `radius` apart); or variable (`radii` set: the radius at
    /// positions along the chain, 0 to 1 by arc length, interpolated
    /// linearly or `smooth`ly).
    Fillet {
        /// Radius expression (the chord when `chord`).
        radius: String,
        /// Second contact length: when set, `radius` is the first length
        /// and the section is a tangent conic instead of a circular round.
        #[serde(default)]
        length2: Option<String>,
        /// Keep the chord constant instead of the radius.
        #[serde(default)]
        chord: bool,
        /// Radius stops along the chain (empty: constant).
        #[serde(default)]
        radii: Vec<RadiusStop>,
        /// Smooth transition between the stops (else linear).
        #[serde(default)]
        smooth: bool,
    },
    /// A flat cut; `distance2` set gives the "two distances" type (the
    /// second along the edge's second face), `angle` set its "distance and
    /// angle" type (the cut leaves the first face at that angle), neither
    /// an equal distance.
    Chamfer {
        /// Distance expression.
        distance: String,
        /// Second distance expression.
        distance2: Option<String>,
        /// Angle expression (degrees when plain).
        #[serde(default)]
        angle: Option<String>,
    },
}

/// A radius at a position along a variable fillet's chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadiusStop {
    /// Position along the chain by arc length, 0 to 1.
    pub position: f64,
    /// Radius expression.
    pub radius: String,
}

impl BlendFeature {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        match &self.kind {
            BlendKind::Fillet {
                radius,
                length2,
                radii,
                ..
            } => std::iter::once(radius.as_str())
                .chain(length2.as_deref())
                .chain(radii.iter().map(|s| s.radius.as_str()))
                .collect(),
            BlendKind::Chamfer {
                distance,
                distance2,
                angle,
            } => std::iter::once(distance.as_str())
                .chain(distance2.as_deref())
                .chain(angle.as_deref())
                .collect(),
        }
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        match &mut self.kind {
            BlendKind::Fillet {
                radius,
                length2,
                radii,
                ..
            } => std::iter::once(radius)
                .chain(length2.as_mut())
                .chain(radii.iter_mut().map(|s| &mut s.radius))
                .collect(),
            BlendKind::Chamfer {
                distance,
                distance2,
                angle,
            } => std::iter::once(distance)
                .chain(distance2.as_mut())
                .chain(angle.as_mut())
                .collect(),
        }
    }

    /// The timeline label.
    pub fn label(&self) -> &'static str {
        match self.kind {
            BlendKind::Fillet { .. } => "Fillet",
            BlendKind::Chamfer { .. } => "Chamfer",
        }
    }
}

/// Hole (SOLID > CREATE > Hole): simple, counterbore or countersink holes
/// drilled into a body at points on a face or at a sketch's points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleFeature {
    /// The body drilled.
    pub body: BodyRef,
    /// Where the holes go.
    pub placement: HolePlacement,
    /// Bore diameter expression (ignored when `tap` names a thread).
    pub diameter: String,
    /// Depth expression to the shoulder; `None`: through all.
    pub depth: Option<String>,
    /// Drill point angle expression; `None`: flat bottom.
    pub tip_angle: Option<String>,
    /// The head.
    pub head: HoleHeadDef,
    /// Drill the other way.
    pub flip: bool,
    /// A tapped hole's thread ("M6"): the bore is its tap drill, the
    /// thread is cosmetic.
    #[serde(default)]
    pub tap: Option<String>,
}

/// Thread (SOLID > CREATE > Thread): an ISO metric thread on cylindrical
/// faces, cosmetic (drawn, not modelled): shafts get external threads,
/// holes internal ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadFeature {
    /// The body.
    pub body: BodyRef,
    /// Its cylindrical faces, by persistent name.
    pub faces: Vec<TopoName>,
    /// The size ("M6"); `None`: the size that fits the face.
    pub size: Option<String>,
    /// Thread length expression; `None`: the full face.
    pub length: Option<String>,
    /// Offset of the thread's start from the face's end (expression).
    pub offset: String,
}

/// Rib or Web (SOLID > CREATE): thin walls grown from open sketch lines
/// to the nearest faces of a body, joined to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThinFeature {
    /// The body they join.
    pub body: BodyRef,
    /// Web (grows across the sketch plane) or Rib (grows in it).
    pub web: bool,
    /// The lines.
    pub curves: CurveSelection,
    /// Thickness expression.
    pub thickness: String,
    /// Half the thickness each side of the line.
    pub symmetric: bool,
    /// One side: the other side.
    #[serde(default)]
    pub flip_side: bool,
    /// Depth expression; `None`: to the next faces.
    pub depth: Option<String>,
    /// Grow the other way.
    pub flip: bool,
    /// Web: run on past the line ends to the next faces.
    pub extend: bool,
}

/// Boundary Fill (SOLID > CREATE): bodies from the cells of space that
/// tool bodies and planes enclose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoundaryFillFeature {
    /// Tool bodies.
    pub tools: Vec<BodyRef>,
    /// Tool planes.
    #[serde(default)]
    pub planes: Vec<PlaneRef>,
    /// The cells kept, numbered from 1 in centroid order; empty: all.
    pub cells: Vec<u32>,
    /// One body of all the kept cells (else one body each).
    pub merge: bool,
    /// The tool bodies leave the model.
    pub remove_tools: bool,
}

/// Where a [`HoleFeature`] drills.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HolePlacement {
    /// At points on a planar face or plane (projected onto it), into the
    /// material (against the face normal).
    Points {
        /// The face or plane.
        face: GeomRef,
        /// The positions.
        points: Vec<Point3>,
    },
    /// At a sketch's points (all free points and circle centres when
    /// `points` is empty), against the sketch normal.
    Sketch {
        /// The sketch.
        sketch: FeatureId,
        /// The points (entities).
        points: Vec<cad_sketch::EntityId>,
    },
}

/// The head of a [`HoleFeature`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HoleHeadDef {
    /// A plain bore.
    Simple,
    /// A wider bore at the top.
    Counterbore {
        /// Diameter expression.
        diameter: String,
        /// Depth expression.
        depth: String,
    },
    /// A cone at the top.
    Countersink {
        /// Diameter at the face.
        diameter: String,
        /// Included angle expression.
        angle: String,
    },
}

impl HoleFeature {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        let mut v = vec![self.diameter.as_str()];
        v.extend(self.depth.as_deref());
        v.extend(self.tip_angle.as_deref());
        match &self.head {
            HoleHeadDef::Simple => {}
            HoleHeadDef::Counterbore { diameter, depth } => {
                v.extend([diameter.as_str(), depth.as_str()])
            }
            HoleHeadDef::Countersink { diameter, angle } => {
                v.extend([diameter.as_str(), angle.as_str()])
            }
        }
        v
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        let mut v = vec![&mut self.diameter];
        v.extend(self.depth.as_mut());
        v.extend(self.tip_angle.as_mut());
        match &mut self.head {
            HoleHeadDef::Simple => {}
            HoleHeadDef::Counterbore { diameter, depth } => v.extend([diameter, depth]),
            HoleHeadDef::Countersink { diameter, angle } => v.extend([diameter, angle]),
        }
        v
    }

    /// The feature it reads (a sketch or a construction plane).
    pub fn feature_dep(&self) -> Option<FeatureId> {
        match &self.placement {
            HolePlacement::Points { face, .. } => face.feature_dep(),
            HolePlacement::Sketch { sketch, .. } => Some(*sketch),
        }
    }
}

/// A sketch's hole positions: its free points (not the origin, not ends or
/// centres of curves) and the centres of its circles.
pub fn sketch_hole_points(sk: &cad_sketch::Sketch) -> Vec<cad_sketch::EntityId> {
    use cad_sketch::Entity;
    let mut used = std::collections::HashSet::new();
    let mut centres = Vec::new();
    for (&id, e) in &sk.entities {
        if !sk.is_curve(id) {
            continue;
        }
        if let Some((a, b)) = sk.curve_ends(id) {
            used.insert(a);
            used.insert(b);
        }
        if let Some(c) = sk.center_of(id) {
            used.insert(c);
            if matches!(e, Entity::Circle { .. }) && !sk.is_construction(id) {
                centres.push(c);
            }
        }
        used.extend(sk.spline_points(id));
    }
    let mut out: Vec<cad_sketch::EntityId> = sk
        .entities
        .iter()
        .filter(|(id, e)| {
            matches!(e, Entity::Point { .. })
                && **id != cad_sketch::Sketch::ORIGIN
                && !sk.is_reference(**id)
                && !used.contains(*id)
        })
        .map(|(id, _)| *id)
        .collect();
    out.extend(centres);
    out
}

/// Faces of a solid changed in place (SOLID > MODIFY): Offset Face (Press
/// Pull on a face), Shell, Draft and Replace Face. The faces around the
/// changed ones extend or shrink to meet them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceEditFeature {
    /// The body.
    pub body: BodyRef,
    /// The faces, by persistent name (Shell: the faces to open, may be
    /// empty).
    pub faces: Vec<TopoName>,
    /// What happens to them.
    pub kind: FaceEditKind,
}

/// The kind of a [`FaceEditFeature`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FaceEditKind {
    /// The faces move along their normals (negative: into the body).
    Offset {
        /// Distance expression.
        distance: String,
    },
    /// The body is hollowed to walls of this thickness.
    Shell {
        /// Thickness expression.
        thickness: String,
        /// The wall goes outside the body.
        outside: bool,
    },
    /// The faces tilt about where they cross the neutral plane.
    Draft {
        /// Angle expression (degrees by default).
        angle: String,
        /// The neutral plane; its normal is the pull direction.
        neutral: GeomRef,
        /// Pull the other way.
        flip: bool,
    },
    /// The faces take the surface of a target face or plane.
    Replace {
        /// The face or plane.
        target: GeomRef,
    },
    /// The faces (every face the tool crosses when none) are split where
    /// a plane crosses them.
    Split {
        /// The splitting plane, or a line the splitting plane goes through.
        tool: GeomRef,
        /// The splitting plane moved along its normal (length expression).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<String>,
        /// With a line: the plane turned about it from the line's reference
        /// plane (angle expression).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        angle: Option<String>,
    },
    /// Emboss: a sketch's profiles raised off the faces (or sunk into
    /// them), projected along the sketch normal.
    Emboss {
        /// The sketch.
        sketch: FeatureId,
        /// Its profiles (empty: all, text included).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        profiles: Vec<ProfileSelector>,
        /// Depth expression.
        depth: String,
        /// Sink instead of raise.
        deboss: bool,
    },
    /// The faces (every curved face when none) are split along their
    /// outline seen along a direction.
    Silhouette {
        /// The view direction: an axis, edge or plane (its normal).
        view: GeomRef,
    },
}

impl FaceEditFeature {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        match &self.kind {
            FaceEditKind::Offset { distance } => vec![distance.as_str()],
            FaceEditKind::Shell { thickness, .. } => vec![thickness.as_str()],
            FaceEditKind::Draft { angle, .. } => vec![angle.as_str()],
            FaceEditKind::Emboss { depth, .. } => vec![depth.as_str()],
            FaceEditKind::Split { offset, angle, .. } => offset
                .iter()
                .chain(angle.iter())
                .map(|e| e.as_str())
                .collect(),
            FaceEditKind::Replace { .. } | FaceEditKind::Silhouette { .. } => vec![],
        }
    }

    /// The sketch it reads (Emboss).
    pub fn sketch_dep(&self) -> Option<FeatureId> {
        match &self.kind {
            FaceEditKind::Emboss { sketch, .. } => Some(*sketch),
            _ => None,
        }
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        match &mut self.kind {
            FaceEditKind::Offset { distance } => vec![distance],
            FaceEditKind::Shell { thickness, .. } => vec![thickness],
            FaceEditKind::Draft { angle, .. } => vec![angle],
            FaceEditKind::Emboss { depth, .. } => vec![depth],
            FaceEditKind::Split { offset, angle, .. } => {
                offset.iter_mut().chain(angle.iter_mut()).collect()
            }
            FaceEditKind::Replace { .. } | FaceEditKind::Silhouette { .. } => vec![],
        }
    }

    /// The references to other geometry.
    pub fn inputs(&self) -> Vec<&GeomRef> {
        match &self.kind {
            FaceEditKind::Draft { neutral, .. } => vec![neutral],
            FaceEditKind::Replace { target } => vec![target],
            FaceEditKind::Split { tool, .. } => vec![tool],
            FaceEditKind::Silhouette { view } => vec![view],
            _ => vec![],
        }
    }

    /// The timeline label.
    pub fn label(&self) -> &'static str {
        match self.kind {
            FaceEditKind::Offset { .. } => "Offset Face",
            FaceEditKind::Shell { .. } => "Shell",
            FaceEditKind::Draft { .. } => "Draft",
            FaceEditKind::Replace { .. } => "Replace Face",
            FaceEditKind::Split { .. } => "Split Face",
            FaceEditKind::Silhouette { .. } => "Silhouette Split",
            FaceEditKind::Emboss { deboss: false, .. } => "Emboss",
            FaceEditKind::Emboss { deboss: true, .. } => "Deboss",
        }
    }
}

/// A SURFACE tab edit of a surface body: Ruled (a new body), Extend, Trim,
/// Untrim and Fill (the body changed in place).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceEditFeature {
    /// The surface body.
    pub body: BodyRef,
    /// Edges by persistent name (Ruled, Extend).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<TopoName>,
    /// Faces by persistent name (Untrim: empty = all).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<TopoName>,
    /// What happens.
    pub kind: SurfaceEditKind,
}

/// What Trim cuts with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TrimToolDef {
    /// A plane or planar face.
    Plane(GeomRef),
    /// A solid body.
    Body(BodyRef),
}

/// The kind of a [`SurfaceEditFeature`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SurfaceEditKind {
    /// A strip from each edge.
    Ruled {
        /// Distance expression.
        distance: String,
        /// "normal", "tangent" or "direction".
        mode: String,
        /// The direction for "direction": an axis, straight edge or plane
        /// (its normal).
        #[serde(default)]
        direction: Option<GeomRef>,
    },
    /// The sheet carried on past boundary edges.
    Extend {
        /// Distance expression.
        distance: String,
        /// Along the face (true) or square to it.
        tangent: bool,
    },
    /// The sheet cut by a tool, one side kept.
    Trim {
        /// The tool.
        tool: TrimToolDef,
        /// Keep the other side (below the plane, outside the solid).
        flip: bool,
    },
    /// The faces' holes filled.
    Untrim,
    /// Flat faces across the sheet's open loops.
    Fill,
    /// The faces unstitched from their neighbours and deleted, without
    /// healing (surface Delete Face, the Delete key on the SURFACE
    /// tab): the rest of the body stays one body, a solid becomes a sheet.
    DeleteFaces,
}

impl SurfaceEditFeature {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        match &self.kind {
            SurfaceEditKind::Ruled { distance, .. } | SurfaceEditKind::Extend { distance, .. } => {
                vec![distance.as_str()]
            }
            _ => vec![],
        }
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        match &mut self.kind {
            SurfaceEditKind::Ruled { distance, .. } | SurfaceEditKind::Extend { distance, .. } => {
                vec![distance]
            }
            _ => vec![],
        }
    }

    /// The references to other geometry.
    pub fn inputs(&self) -> Vec<&GeomRef> {
        match &self.kind {
            SurfaceEditKind::Ruled {
                direction: Some(d), ..
            } => vec![d],
            SurfaceEditKind::Trim {
                tool: TrimToolDef::Plane(p),
                ..
            } => vec![p],
            _ => vec![],
        }
    }

    /// The bodies it reads.
    pub fn bodies(&self) -> Vec<BodyRef> {
        let mut out = vec![self.body];
        if let SurfaceEditKind::Trim {
            tool: TrimToolDef::Body(b),
            ..
        } = &self.kind
        {
            out.push(*b);
        }
        out.extend(self.inputs().into_iter().filter_map(GeomRef::body_dep));
        out
    }

    /// Does it make a new body (Ruled) rather than change its own?
    pub fn creates(&self) -> bool {
        matches!(self.kind, SurfaceEditKind::Ruled { .. })
    }

    /// The timeline label.
    pub fn label(&self) -> &'static str {
        match self.kind {
            SurfaceEditKind::Ruled { .. } => "Ruled",
            SurfaceEditKind::Extend { .. } => "Extend",
            SurfaceEditKind::Trim { .. } => "Trim",
            SurfaceEditKind::Untrim => "Untrim",
            SurfaceEditKind::Fill => "Fill",
            SurfaceEditKind::DeleteFaces => "Delete Face",
        }
    }
}

/// Canvas or Decal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageKind {
    /// A reference image on a plane (INSERT > Canvas).
    Canvas,
    /// An image on a face of a body (INSERT > Decal).
    Decal,
}

/// An image placed in the model: a Canvas on a plane or a Decal on a face.
/// It shows in the view; it does not change bodies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageFeature {
    /// Canvas or Decal.
    pub kind: ImageKind,
    /// The image file's name, for display.
    pub source: String,
    /// The image ([`crate::Blob::Image`]).
    pub image: crate::BlobId,
    /// Its size in pixels (its aspect ratio sets the height).
    pub pixels: [u32; 2],
    /// The plane or face it is placed on.
    pub target: GeomRef,
    /// The image centre's offset along the target's x and y (length
    /// expressions).
    pub offset: [String; 2],
    /// Width (length expression).
    pub width: String,
    /// Rotation about the target's normal (angle expression).
    pub angle: String,
    /// Opacity, 0 to 1.
    pub opacity: f64,
    /// Mirrored left to right.
    #[serde(default)]
    pub flip: bool,
    /// Canvas: shows through bodies in front of it.
    #[serde(default)]
    pub through: bool,
}

impl ImageFeature {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        vec![
            self.offset[0].as_str(),
            self.offset[1].as_str(),
            self.width.as_str(),
            self.angle.as_str(),
        ]
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        let [a, b] = &mut self.offset;
        vec![a, b, &mut self.width, &mut self.angle]
    }

    /// The timeline label.
    pub fn label(&self) -> &'static str {
        match self.kind {
            ImageKind::Canvas => "Canvas",
            ImageKind::Decal => "Decal",
        }
    }
}

/// A component: a named part of the design made of bodies (ASSEMBLE).
/// Its bodies are the ones placed in it and those made by its features
/// (features added while it was the active component).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Component {
    /// Id (stable; not reused).
    pub id: u32,
    /// Name.
    pub name: String,
    /// Bodies placed in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BodyId>,
    /// Features whose bodies belong to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<FeatureId>,
    /// Bodies its features made that were taken out of it (placed in
    /// another component, or out of every component).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<BodyId>,
    /// Joints do not move a grounded component.
    #[serde(default)]
    pub grounded: bool,
}

impl Component {
    /// Does the body belong to it? A body placed in a component (`bodies`)
    /// belongs there even when another component's feature made it; see
    /// [`ComponentOwners`].
    pub fn contains(&self, b: BodyId) -> bool {
        self.bodies.contains(&b) || self.owns_by_feature(b)
    }

    /// Made by one of its features and not taken out.
    pub fn owns_by_feature(&self, b: BodyId) -> bool {
        self.features.contains(&b.feature) && !self.removed.contains(&b)
    }
}

/// Which component each body belongs to, for many lookups at once: a body
/// placed in a component belongs there, else to the component whose
/// feature made it (unless taken out of it).
#[derive(Clone, Debug, Default)]
pub struct ComponentOwners {
    placed: std::collections::HashMap<BodyId, u32>,
    made: std::collections::HashMap<FeatureId, Vec<u32>>,
    removed: std::collections::HashSet<(u32, BodyId)>,
}

impl ComponentOwners {
    /// The index of `components`.
    pub fn new(components: &[Component]) -> Self {
        let mut o = Self::default();
        for c in components {
            for b in &c.bodies {
                o.placed.entry(*b).or_insert(c.id);
            }
            for f in &c.features {
                o.made.entry(*f).or_default().push(c.id);
            }
            for b in &c.removed {
                o.removed.insert((c.id, *b));
            }
        }
        o
    }

    /// The component of a body.
    pub fn owner(&self, b: BodyId) -> Option<u32> {
        if let Some(c) = self.placed.get(&b) {
            return Some(*c);
        }
        self.made
            .get(&b.feature)?
            .iter()
            .copied()
            .find(|c| !self.removed.contains(&(*c, b)))
    }
}

/// The type of a joint (`cad_model::joint::JointKind` by name).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JointType {
    /// No motion.
    Rigid,
    /// Turns about the axis.
    Revolute,
    /// Slides along the axis.
    Slider,
    /// Turns and slides along the axis.
    Cylindrical,
    /// Turns, and slides across.
    PinSlot,
    /// Slides in a plane and turns.
    Planar,
    /// Turns and tilts.
    Ball,
}

/// A motion link: the joint's main value follows another joint's, `to`
/// for every `from` of it (360 deg to 10 mm: a screw).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionLink {
    /// The leading joint.
    pub joint: FeatureId,
    /// Its value (expression).
    pub from: String,
    /// This joint's value for it (expression).
    pub to: String,
}

/// A joint (ASSEMBLE > Joint, As-built Joint): the moving component's
/// bodies placed by the joint origins and moved by the values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointFeature {
    /// Type.
    pub kind: JointType,
    /// The moving component (`None`: the bodies alone).
    #[serde(default)]
    pub component: Option<u32>,
    /// The bodies it moves: the component's, with those rigidly grouped
    /// with it (kept up to date by the commands that change components).
    pub moving: Vec<BodyRef>,
    /// The origin on the moving component (an as-built joint has none).
    #[serde(default)]
    pub origin: Option<GeomRef>,
    /// The origin it goes onto (on the other component or the world).
    pub target: GeomRef,
    /// Turn about the axis (angle expression).
    pub angle: String,
    /// Ball: tilt (angle expression).
    #[serde(default = "zero_angle")]
    pub angle2: String,
    /// Slide (length expression).
    pub slide: String,
    /// Planar: second slide (length expression).
    #[serde(default = "zero_length")]
    pub slide2: String,
    /// Gap between the origins (length expression).
    pub offset: String,
    /// The origins' axes the same way (faces do not meet).
    #[serde(default)]
    pub flip: bool,
    /// As built: the components stay where they are.
    #[serde(default)]
    pub as_built: bool,
    /// Limits of the main value (expressions).
    #[serde(default)]
    pub limits: Option<[String; 2]>,
    /// The main value follows another joint's.
    #[serde(default)]
    pub link: Option<MotionLink>,
}

fn zero_angle() -> String {
    "0 deg".into()
}

fn zero_length() -> String {
    "0 mm".into()
}

impl JointFeature {
    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        let mut v = vec![
            self.angle.as_str(),
            self.angle2.as_str(),
            self.slide.as_str(),
            self.slide2.as_str(),
            self.offset.as_str(),
        ];
        if let Some([a, b]) = &self.limits {
            v.extend([a.as_str(), b.as_str()]);
        }
        if let Some(l) = &self.link {
            v.extend([l.from.as_str(), l.to.as_str()]);
        }
        v
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        let mut v = vec![
            &mut self.angle,
            &mut self.angle2,
            &mut self.slide,
            &mut self.slide2,
            &mut self.offset,
        ];
        if let Some([a, b]) = &mut self.limits {
            v.extend([a, b]);
        }
        if let Some(l) = &mut self.link {
            v.extend([&mut l.from, &mut l.to]);
        }
        v
    }

    /// The references to other geometry.
    pub fn inputs(&self) -> Vec<&GeomRef> {
        self.origin.iter().chain([&self.target]).collect()
    }
}

/// A joint origin (ASSEMBLE > Joint Origin): a frame on geometry, moved
/// along and turned about its axis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointOriginFeature {
    /// Where.
    pub at: GeomRef,
    /// Along the axis (length expression).
    pub offset: String,
    /// About the axis (angle expression).
    pub angle: String,
    /// Axis reversed.
    #[serde(default)]
    pub flip: bool,
}

/// Which components touch when joints are driven.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Contact {
    /// Every component (Enable All Contact).
    All,
    /// The components of the contact sets (Enable Contact Sets).
    Sets(Vec<Vec<u32>>),
}

/// A rigid group (ASSEMBLE > Rigid Group): components that move together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigidGroupFeature {
    /// The components.
    pub components: Vec<u32>,
}

/// The symmetry a form cage keeps when it is edited.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FormSymmetry {
    /// Mirrored about a plane (origin, normal).
    Mirror {
        /// A point of the plane.
        origin: [f64; 3],
        /// Its normal.
        normal: [f64; 3],
    },
    /// Repeated `count` times about an axis.
    Circular {
        /// A point of the axis.
        origin: [f64; 3],
        /// Its direction.
        axis: [f64; 3],
        /// Copies around.
        count: u32,
    },
}

/// One form body: its control cage (`cad_subd::Cage`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FormCage {
    /// Vertex positions.
    pub positions: Vec<[f64; 3]>,
    /// Quads, counter-clockwise seen from outside.
    pub quads: Vec<[u32; 4]>,
    /// Creased edges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creases: Vec<[u32; 2]>,
    /// Corner vertices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corners: Vec<u32>,
    /// Frozen vertices (edits leave them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frozen: Vec<u32>,
    /// Symmetry kept by edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symmetry: Option<FormSymmetry>,
}

/// A Form feature (CREATE > Create Form): freeform bodies from control
/// cages, edited in the FORM environment without history of their own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FormFeature {
    /// The bodies' cages.
    pub cages: Vec<FormCage>,
}

/// A configuration: values
/// of user parameters and the features it suppresses.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Configuration {
    /// Name.
    pub name: String,
    /// Parameter expressions by name.
    #[serde(default)]
    pub parameters: std::collections::BTreeMap<String, String>,
    /// Features suppressed in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suppressed: Vec<FeatureId>,
}

/// What a sensor measures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SensorQuantity {
    /// Mass of a body (g).
    Mass(BodyRef),
    /// Volume of a body (mm³).
    Volume(BodyRef),
    /// Surface area of a body (mm²).
    Area(BodyRef),
    /// Smallest distance between two bodies (mm).
    Distance(BodyRef, BodyRef),
}

/// A sensor: a measured quantity watched against a
/// limit after every regeneration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sensor {
    /// Name.
    pub name: String,
    /// What it measures.
    pub quantity: SensorQuantity,
    /// Alert when the value is below this.
    #[serde(default)]
    pub min: Option<f64>,
    /// Alert when the value is above this.
    #[serde(default)]
    pub max: Option<f64>,
}

/// A face of a body by persistent name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceSel {
    /// Body.
    pub body: BodyRef,
    /// Persistent face name.
    pub name: TopoName,
}

/// A load of a generative study: a force on faces of a preserve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GenerativeLoad {
    /// The loaded faces.
    pub faces: Vec<FaceSel>,
    /// Force components, N (expressions); not used with a `direction`.
    pub force: [String; 3],
    /// A magnitude and a direction in place of the components (the
    /// Normal and Vectors direction types, or a direction picked on a face
    /// or an edge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<LoadDirection>,
}

/// A generative load's magnitude and direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoadDirection {
    /// Magnitude, N (expression).
    pub magnitude: String,
    /// Which way it acts.
    pub along: LoadAlong,
    /// Reversed (Flip Direction).
    #[serde(default)]
    pub flip: bool,
}

/// Which way a generative load acts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LoadAlong {
    /// Normal to the loaded faces, pushing into them (against their mean
    /// outward normal).
    Normal,
    /// Along a vector (any length).
    Vector([f64; 3]),
    /// Along a planar face's outward normal or a straight edge (start to
    /// end), as the bodies before the study have them.
    Reference(FaceSel),
}

/// Generative Design (one outcome): material grown between preserve
/// bodies to carry the loads to the fixed faces, kept out of obstacle
/// bodies, inside a design space body or a box around the preserves. The
/// outcome is a new mesh body; the inputs stay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GenerativeFeature {
    /// Regions to keep and connect.
    pub preserves: Vec<BodyRef>,
    /// Regions to keep material out of.
    pub obstacles: Vec<BodyRef>,
    /// Body to design inside (`None`: the box around the preserves).
    pub space: Option<BodyRef>,
    /// Box padding around the preserves (expression, length).
    pub margin: String,
    /// Fixed faces.
    pub fixed: Vec<FaceSel>,
    /// Loads.
    pub loads: Vec<GenerativeLoad>,
    /// Physical material key.
    pub material: String,
    /// Share of the free design space to fill (expression, 0.05 to 1).
    pub volume_fraction: String,
    /// Elements along the longest side of the design space.
    pub resolution: u32,
    /// Optimisation iterations.
    pub iterations: u32,
}

impl GenerativeFeature {
    /// Every body it reads.
    pub fn bodies(&self) -> Vec<BodyRef> {
        let mut out: Vec<BodyRef> = self.preserves.clone();
        out.extend(self.obstacles.iter().copied());
        out.extend(self.space);
        let references = self.loads.iter().filter_map(|l| match &l.direction {
            Some(LoadDirection {
                along: LoadAlong::Reference(r),
                ..
            }) => Some(r),
            _ => None,
        });
        for f in self
            .fixed
            .iter()
            .chain(self.loads.iter().flat_map(|l| &l.faces))
            .chain(references)
        {
            if !out.contains(&f.body) {
                out.push(f.body);
            }
        }
        out
    }

    /// Its expression strings.
    pub fn expressions(&self) -> Vec<&str> {
        let mut v = vec![self.margin.as_str(), self.volume_fraction.as_str()];
        for l in &self.loads {
            v.extend(l.force.iter().map(String::as_str));
            v.extend(l.direction.iter().map(|d| d.magnitude.as_str()));
        }
        v
    }

    /// Its expression strings, for renaming parameters.
    pub fn expressions_mut(&mut self) -> Vec<&mut String> {
        let mut v = vec![&mut self.margin, &mut self.volume_fraction];
        for l in &mut self.loads {
            v.extend(l.force.iter_mut());
            v.extend(l.direction.iter_mut().map(|d| &mut d.magnitude));
        }
        v
    }
}

/// Feature kinds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
// Sketches are the common, data-rich variant; a document holds few features,
// so the size difference does not matter.
#[allow(clippy::large_enum_variant)]
pub enum FeatureKind {
    /// Sketch.
    Sketch(SketchFeature),
    /// Extrude.
    Extrude(ExtrudeFeature),
    /// Revolve.
    Revolve(RevolveFeature),
    /// Boolean.
    Boolean(BooleanFeature),
    /// Construction plane.
    Plane(PlaneFeature),
    /// Primitive.
    Primitive(PrimitiveFeature),
    /// Transform / pattern.
    Transform(TransformFeature),
    /// Imported bodies.
    Import(ImportFeature),
    /// A B-rep body made from a mesh body (the mesh stays).
    ConvertMesh(ConvertMeshFeature),
    /// Face groups on a mesh body.
    FaceGroups(FaceGroupsFeature),
    /// Reduce, Remesh or Smooth of a mesh body (the body is replaced).
    MeshEdit(MeshEditFeature),
    /// A SURFACE tab operation (or a solid Loft).
    Surface(SurfaceFeature),
    /// Fillet or Chamfer.
    Blend(BlendFeature),
    /// Offset Face, Shell, Draft, Replace Face.
    FaceEdit(FaceEditFeature),
    /// Ruled, Extend, Trim, Untrim, Fill on a surface body.
    SurfaceEdit(SurfaceEditFeature),
    /// Canvas or Decal.
    Image(ImageFeature),
    /// Joint or As-built Joint.
    Joint(JointFeature),
    /// Joint Origin.
    JointOrigin(JointOriginFeature),
    /// Rigid Group.
    RigidGroup(RigidGroupFeature),
    /// Form (freeform bodies).
    Form(FormFeature),
    /// Hole.
    Hole(HoleFeature),
    /// Thread (cosmetic).
    Thread(ThreadFeature),
    /// Rib or Web.
    Thin(ThinFeature),
    /// Boundary Fill.
    BoundaryFill(BoundaryFillFeature),
    /// Construction axis.
    Axis(AxisFeature),
    /// Construction point.
    Point(PointFeature),
    /// Generative design outcome.
    Generative(GenerativeFeature),
}

/// How face groups are generated.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum GroupMethod {
    /// Boundaries where neighbouring triangles turn by more than `angle`
    /// (radians); groups under `min_area` (share of the mesh area, 0..1)
    /// merge into a neighbour.
    Fast {
        /// Angle threshold, radians.
        angle: f64,
        /// Smallest group as a share of the area.
        min_area: f64,
    },
}

/// Generate Face Groups: divides a mesh body into face groups, which
/// Convert Mesh then follows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceGroupsFeature {
    /// The mesh body.
    pub body: BodyRef,
    /// The method and its settings.
    pub method: GroupMethod,
}

/// What Mesh > Reduce aims for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum MeshReduceTarget {
    /// About this many triangles.
    FaceCount(u32),
    /// This share of the triangles (0 to 1).
    Proportion(f64),
    /// As few triangles as stay within this deviation, mm.
    Tolerance(f64),
}

/// Mesh > Modify > Reduce, Remesh or Smooth.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum MeshEdit {
    /// Fewer triangles.
    Reduce {
        /// What to aim for.
        target: MeshReduceTarget,
        /// Even faces (an isotropic remesh to the count) instead of
        /// adaptive decimation.
        uniform: bool,
        /// Keep sharp edges as lines.
        preserve_sharp: bool,
        /// Boundary vertices never move.
        preserve_boundaries: bool,
    },
    /// Even (or curvature-following) triangles of a new size.
    Remesh {
        /// Edge lengths follow the curvature.
        adaptive: bool,
        /// 0 to 1: 0.5 keeps the mean edge length, 1 halves it, 0 doubles
        /// it.
        density: f64,
        /// Target edge length, mm (overrides `density`).
        length: Option<f64>,
        /// Keep sharp edges as lines.
        preserve_sharp: bool,
    },
    /// Taubin smoothing.
    Smooth {
        /// 0 (unchanged) to 1 (strongest).
        smoothness: f64,
        /// Vertices on sharp edges move only along them.
        preserve_sharp: bool,
        /// Boundary vertices never move.
        preserve_boundaries: bool,
    },
}

impl MeshEdit {
    /// The name of the edit shown to the user.
    pub fn label(&self) -> &'static str {
        match self {
            MeshEdit::Reduce { .. } => "Reduce",
            MeshEdit::Remesh { .. } => "Remesh",
            MeshEdit::Smooth { .. } => "Smooth",
        }
    }
}

/// A Reduce, Remesh or Smooth of a mesh body: the body keeps its id and
/// gets the new mesh (its face groups are dropped: they number the old
/// triangles).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshEditFeature {
    /// The mesh body.
    pub body: BodyRef,
    /// The edit and its settings.
    pub edit: MeshEdit,
}

/// How a mesh becomes B-rep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConvertMethod {
    /// A planar face per triangle.
    #[default]
    Faceted,
    /// Flat regions become single planar faces; curved regions stay
    /// faceted.
    Prismatic,
    /// Each face group becomes a face on its best analytic surface (plane,
    /// cylinder, cone, sphere, torus) with exact intersection edges;
    /// freeform groups stay faceted.
    Hybrid,
    /// A smooth freeform body: a control cage fitted to the mesh. With
    /// `controls` 4 the faces are the cage's subdivision surface; more
    /// fits a denser B-spline per patch over the same layout.
    Organic {
        /// About how many patches.
        patches: u32,
        /// Control points per patch side (4 to 12).
        controls: u32,
    },
    /// Auto Surface: like `Organic`, but the patch layout is a
    /// feature-aligned quad remesh (even patches following the shape,
    /// sharp feature lines kept as crease boundaries).
    AutoSurface {
        /// About how many patches.
        patches: u32,
        /// Control points per patch side (4 to 12).
        controls: u32,
    },
}

/// Convert Mesh: a new B-rep body from a mesh body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConvertMeshFeature {
    /// The mesh body.
    pub body: BodyRef,
    /// The conversion.
    #[serde(default)]
    pub method: ConvertMethod,
}

/// A feature of the timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    /// Id.
    pub id: FeatureId,
    /// Display name.
    pub name: String,
    /// Definition.
    pub kind: FeatureKind,
    /// Suppressed features are skipped.
    #[serde(default)]
    pub suppressed: bool,
}

impl Feature {
    /// Features this feature reads (sketches, planes, body-producing
    /// features are resolved by the regeneration engine; this lists the
    /// explicit feature references).
    pub fn feature_refs(&self) -> Vec<FeatureId> {
        let mut out = Vec::new();
        let mut plane = |p: &PlaneRef| {
            if let PlaneRef::Plane(f) = p {
                out.push(*f);
            }
        };
        let mut projected: Vec<FeatureId> = Vec::new();
        match &self.kind {
            FeatureKind::Sketch(s) => {
                plane(&s.plane);
                projected.extend(s.projections.iter().filter_map(|p| match &p.source {
                    ProjectionSource::SketchEntity { sketch, .. } => Some(*sketch),
                    _ => None,
                }));
            }
            FeatureKind::Extrude(e) => out.extend(e.sketch()),
            FeatureKind::Revolve(r) => out.push(r.sketch),
            FeatureKind::Surface(sf) => out.extend(sf.sketches()),
            FeatureKind::Boolean(_)
            | FeatureKind::Primitive(_)
            | FeatureKind::Import(_)
            | FeatureKind::ConvertMesh(_)
            | FeatureKind::FaceGroups(_)
            | FeatureKind::MeshEdit(_)
            | FeatureKind::Blend(_)
            | FeatureKind::Generative(_) => {}
            FeatureKind::FaceEdit(fe) => {
                projected.extend(fe.inputs().into_iter().filter_map(GeomRef::feature_dep));
                projected.extend(fe.sketch_dep());
            }
            FeatureKind::SurfaceEdit(se) => {
                projected.extend(se.inputs().into_iter().filter_map(GeomRef::feature_dep));
            }
            FeatureKind::Image(im) => projected.extend(im.target.feature_dep()),
            FeatureKind::Joint(j) => {
                projected.extend(j.inputs().into_iter().filter_map(GeomRef::feature_dep));
                projected.extend(j.link.as_ref().map(|l| l.joint));
            }
            FeatureKind::JointOrigin(o) => projected.extend(o.at.feature_dep()),
            FeatureKind::RigidGroup(_) | FeatureKind::Form(_) => {}
            FeatureKind::Hole(h) => projected.extend(h.feature_dep()),
            FeatureKind::Thread(_) => {}
            FeatureKind::Thin(t) => projected.push(t.curves.sketch),
            FeatureKind::BoundaryFill(b) => {
                for p in &b.planes {
                    plane(p);
                }
            }
            FeatureKind::Plane(p) => {
                if let Some(b) = p.base() {
                    plane(b);
                }
                projected.extend(p.inputs().into_iter().filter_map(GeomRef::feature_dep));
            }
            FeatureKind::Axis(a) => {
                projected.extend(a.inputs().into_iter().filter_map(GeomRef::feature_dep))
            }
            FeatureKind::Point(p) => {
                projected.extend(p.inputs().into_iter().filter_map(GeomRef::feature_dep))
            }
            FeatureKind::Transform(TransformFeature::Mirror { plane: p, .. }) => plane(p),
            FeatureKind::Transform(TransformFeature::Split { plane: p, line, .. }) => {
                plane(p);
                projected.extend(line.as_ref().and_then(GeomRef::feature_dep));
            }
            FeatureKind::Transform(TransformFeature::PatternPath { path, .. }) => {
                out.push(path.sketch)
            }
            FeatureKind::Transform(TransformFeature::Align { from, to, .. }) => {
                projected.extend([from, to].into_iter().filter_map(GeomRef::feature_dep))
            }
            FeatureKind::Transform(_) => {}
        }
        out.extend(projected);
        out
    }

    /// Bodies this feature reads or modifies.
    pub fn body_refs(&self) -> Vec<BodyRef> {
        let mut out = Vec::new();
        let plane_body = |p: &PlaneRef, out: &mut Vec<BodyRef>| {
            if let PlaneRef::Face { body, .. } = p {
                out.push(*body);
            }
        };
        match &self.kind {
            FeatureKind::Sketch(s) => {
                plane_body(&s.plane, &mut out);
                for p in &s.projections {
                    match &p.source {
                        ProjectionSource::Edge { body, .. }
                        | ProjectionSource::Vertex { body, .. }
                        | ProjectionSource::Intersect { body, .. } => out.push(*body),
                        ProjectionSource::SketchEntity { .. } => {}
                    }
                }
            }
            FeatureKind::Extrude(e) => {
                out.extend(e.targets.iter().copied());
                out.extend(e.faces.iter().map(|f| f.body));
            }
            FeatureKind::Revolve(r) => out.extend(r.targets.iter().copied()),
            FeatureKind::Boolean(b) => {
                out.push(b.target);
                out.extend(b.tools.iter().copied());
            }
            FeatureKind::Plane(p) => {
                if let Some(b) = p.base() {
                    plane_body(b, &mut out);
                }
                out.extend(p.inputs().into_iter().filter_map(GeomRef::body_dep));
            }
            FeatureKind::Axis(a) => {
                out.extend(a.inputs().into_iter().filter_map(GeomRef::body_dep))
            }
            FeatureKind::Point(p) => {
                out.extend(p.inputs().into_iter().filter_map(GeomRef::body_dep))
            }
            FeatureKind::Primitive(_) | FeatureKind::Import(_) => {}
            FeatureKind::ConvertMesh(c) => out.push(c.body),
            FeatureKind::FaceGroups(g) => out.push(g.body),
            FeatureKind::MeshEdit(m) => out.push(m.body),
            FeatureKind::Surface(sf) => out.extend(sf.bodies()),
            FeatureKind::Blend(b) => out.push(b.body),
            FeatureKind::FaceEdit(fe) => {
                out.push(fe.body);
                out.extend(fe.inputs().into_iter().filter_map(GeomRef::body_dep));
            }
            FeatureKind::SurfaceEdit(se) => out.extend(se.bodies()),
            FeatureKind::Image(im) => out.extend(im.target.body_dep()),
            FeatureKind::Joint(j) => {
                out.extend(j.moving.iter().copied());
                out.extend(j.inputs().into_iter().filter_map(GeomRef::body_dep));
            }
            FeatureKind::JointOrigin(o) => out.extend(o.at.body_dep()),
            FeatureKind::RigidGroup(_) | FeatureKind::Form(_) => {}
            FeatureKind::Thread(t) => out.push(t.body),
            FeatureKind::Thin(t) => out.push(t.body),
            FeatureKind::BoundaryFill(b) => {
                out.extend(b.tools.iter().copied());
                for p in &b.planes {
                    plane_body(p, &mut out);
                }
            }
            FeatureKind::Hole(h) => {
                out.push(h.body);
                if let HolePlacement::Points { face, .. } = &h.placement {
                    out.extend(face.body_dep());
                }
            }
            FeatureKind::Generative(g) => out.extend(g.bodies()),
            FeatureKind::Transform(t) => match t {
                TransformFeature::Align {
                    bodies, from, to, ..
                } => {
                    out.extend(bodies.iter().copied());
                    out.extend([from, to].into_iter().filter_map(GeomRef::body_dep));
                }
                TransformFeature::Move { bodies, .. }
                | TransformFeature::Scale { bodies, .. }
                | TransformFeature::Deform { bodies, .. }
                | TransformFeature::PatternPath { bodies, .. }
                | TransformFeature::PatternVariable { bodies, .. }
                | TransformFeature::PatternLinear { bodies, .. }
                | TransformFeature::PatternCircular { bodies, .. } => {
                    out.extend(bodies.iter().copied())
                }
                TransformFeature::Mirror { bodies, plane, .. } => {
                    out.extend(bodies.iter().copied());
                    plane_body(plane, &mut out);
                }
                TransformFeature::Split {
                    body, plane, line, ..
                } => {
                    out.push(*body);
                    plane_body(plane, &mut out);
                    out.extend(line.as_ref().and_then(GeomRef::body_dep));
                }
            },
        }
        out
    }

    /// Does the feature modify or consume bodies (as opposed to only
    /// reading them)? Unspecified-target extrudes may touch any body.
    pub fn modifies_all_bodies(&self) -> bool {
        match &self.kind {
            FeatureKind::Extrude(e) => e.operation != Operation::NewBody && e.targets.is_empty(),
            FeatureKind::Revolve(r) => r.operation != Operation::NewBody && r.targets.is_empty(),
            _ => false,
        }
    }

    /// Bodies this feature may modify in place or consume (a subset of
    /// [`Feature::body_refs`]; the rest are only read, e.g. a sketch plane
    /// taken from a face).
    pub fn modified_bodies(&self) -> Vec<BodyRef> {
        match &self.kind {
            FeatureKind::Sketch(_)
            | FeatureKind::Plane(_)
            | FeatureKind::Axis(_)
            | FeatureKind::Point(_)
            | FeatureKind::Primitive(_)
            | FeatureKind::Import(_)
            | FeatureKind::ConvertMesh(_)
            | FeatureKind::Generative(_) => {
                vec![]
            }
            FeatureKind::FaceGroups(g) => vec![g.body],
            FeatureKind::MeshEdit(m) => vec![m.body],
            FeatureKind::Surface(sf) => sf.modified(),
            FeatureKind::Blend(b) => vec![b.body],
            FeatureKind::FaceEdit(fe) => vec![fe.body],
            FeatureKind::SurfaceEdit(se) => {
                if se.creates() {
                    vec![]
                } else {
                    vec![se.body]
                }
            }
            FeatureKind::Image(_)
            | FeatureKind::JointOrigin(_)
            | FeatureKind::RigidGroup(_)
            | FeatureKind::Form(_) => vec![],
            FeatureKind::Joint(j) => j.moving.clone(),
            FeatureKind::Hole(h) => vec![h.body],
            FeatureKind::Thread(_) => vec![],
            FeatureKind::Thin(t) => vec![t.body],
            FeatureKind::BoundaryFill(b) => {
                if b.remove_tools {
                    b.tools.clone()
                } else {
                    vec![]
                }
            }
            FeatureKind::Extrude(e) => {
                if e.operation == Operation::NewBody {
                    vec![]
                } else {
                    e.targets.clone()
                }
            }
            FeatureKind::Revolve(r) => {
                if r.operation == Operation::NewBody {
                    vec![]
                } else {
                    r.targets.clone()
                }
            }
            FeatureKind::Boolean(b) => {
                let mut out = vec![b.target];
                out.extend(b.tools.iter().copied());
                out
            }
            FeatureKind::Transform(t) => match t {
                // Create Copy leaves the bodies as they are.
                TransformFeature::Move { copy: true, .. } => vec![],
                TransformFeature::Move { bodies, .. }
                | TransformFeature::Align { bodies, .. }
                | TransformFeature::Scale { bodies, .. }
                | TransformFeature::Deform { bodies, .. } => bodies.clone(),
                TransformFeature::Split { body, .. } => vec![*body],
                TransformFeature::Mirror { bodies, join, .. }
                | TransformFeature::PatternLinear { bodies, join, .. }
                | TransformFeature::PatternPath { bodies, join, .. }
                | TransformFeature::PatternVariable { bodies, join, .. }
                | TransformFeature::PatternCircular { bodies, join, .. } => {
                    if *join {
                        bodies.clone()
                    } else {
                        vec![]
                    }
                }
            },
        }
    }

    /// Can the feature create new bodies?
    pub fn creates_bodies(&self) -> bool {
        match &self.kind {
            FeatureKind::Sketch(_)
            | FeatureKind::Plane(_)
            | FeatureKind::Axis(_)
            | FeatureKind::Point(_)
            | FeatureKind::Boolean(_)
            | FeatureKind::FaceGroups(_)
            | FeatureKind::MeshEdit(_)
            | FeatureKind::Blend(_)
            | FeatureKind::FaceEdit(_)
            | FeatureKind::Hole(_)
            | FeatureKind::Thread(_)
            | FeatureKind::Thin(_) => false,
            FeatureKind::SurfaceEdit(se) => se.creates(),
            FeatureKind::Image(_)
            | FeatureKind::Joint(_)
            | FeatureKind::JointOrigin(_)
            | FeatureKind::RigidGroup(_) => false,
            FeatureKind::Form(_) => true,
            FeatureKind::BoundaryFill(_) => true,
            FeatureKind::Primitive(_)
            | FeatureKind::Import(_)
            | FeatureKind::ConvertMesh(_)
            | FeatureKind::Generative(_) => true,
            FeatureKind::Surface(sf) => sf.creates(),
            // Join with nothing to join to creates a body as well.
            FeatureKind::Extrude(e) => {
                e.operation != Operation::Cut && e.operation != Operation::Intersect
            }
            FeatureKind::Revolve(r) => {
                r.operation != Operation::Cut && r.operation != Operation::Intersect
            }
            FeatureKind::Transform(t) => match t {
                TransformFeature::Move { copy, .. } => *copy,
                TransformFeature::Align { .. }
                | TransformFeature::Scale { .. }
                | TransformFeature::Deform { .. } => false,
                TransformFeature::Split { .. } => true,
                TransformFeature::Mirror { join, .. }
                | TransformFeature::PatternLinear { join, .. }
                | TransformFeature::PatternPath { join, .. }
                | TransformFeature::PatternVariable { join, .. }
                | TransformFeature::PatternCircular { join, .. } => !join,
            },
        }
    }

    /// Does the feature touch bodies at all (create, modify or consume)?
    pub fn affects_bodies(&self) -> bool {
        self.creates_bodies() || self.modifies_all_bodies() || !self.modified_bodies().is_empty()
    }

    /// All expression strings of the feature (for dependency analysis).
    pub fn expressions(&self) -> Vec<&str> {
        match &self.kind {
            FeatureKind::Sketch(s) => s
                .dimension_expressions
                .iter()
                .map(|(_, e)| e.as_str())
                .chain(s.text_expressions.iter().map(|(_, e)| e.as_str()))
                .chain(s.pattern_expressions.iter().map(|(_, _, e)| e.as_str()))
                .collect(),
            FeatureKind::Extrude(e) => vec![e.distance.as_str()],
            FeatureKind::Revolve(r) => vec![r.angle.as_str()],
            FeatureKind::Surface(sf) => sf.expressions(),
            FeatureKind::Blend(b) => b.expressions(),
            FeatureKind::FaceEdit(fe) => fe.expressions(),
            FeatureKind::SurfaceEdit(se) => se.expressions(),
            FeatureKind::Image(im) => im.expressions(),
            FeatureKind::Joint(j) => j.expressions(),
            FeatureKind::JointOrigin(o) => vec![o.offset.as_str(), o.angle.as_str()],
            FeatureKind::RigidGroup(_) | FeatureKind::Form(_) => vec![],
            FeatureKind::Hole(h) => h.expressions(),
            FeatureKind::Thread(t) => std::iter::once(t.offset.as_str())
                .chain(t.length.as_deref())
                .collect(),
            FeatureKind::Thin(t) => std::iter::once(t.thickness.as_str())
                .chain(t.depth.as_deref())
                .collect(),
            FeatureKind::BoundaryFill(_) => vec![],
            FeatureKind::Generative(g) => g.expressions(),
            FeatureKind::Boolean(_)
            | FeatureKind::Import(_)
            | FeatureKind::ConvertMesh(_)
            | FeatureKind::FaceGroups(_)
            | FeatureKind::MeshEdit(_) => vec![],
            FeatureKind::Plane(p) => p.expressions(),
            FeatureKind::Axis(_) => vec![],
            FeatureKind::Point(PointFeature::AlongPath { distance, .. }) => vec![distance.as_str()],
            FeatureKind::Point(_) => vec![],
            FeatureKind::Primitive(p) => p.expressions(),
            FeatureKind::Transform(t) => match t {
                TransformFeature::Move { angle, .. } => vec![angle.as_str()],
                TransformFeature::Scale { factor, .. } => vec![factor.as_str()],
                TransformFeature::Split { offset, angle, .. } => offset
                    .iter()
                    .chain(angle.iter())
                    .map(|e| e.as_str())
                    .collect(),
                TransformFeature::Align { .. } => vec![],
                TransformFeature::Deform { deformation, .. } => deformation.expressions(),
                TransformFeature::PatternPath { count, spacing, .. } => {
                    vec![count.as_str(), spacing.as_str()]
                }
                TransformFeature::PatternVariable {
                    count,
                    translation,
                    angle,
                    scale,
                    ..
                } => {
                    let mut v = vec![count.as_str(), angle.as_str(), scale.as_str()];
                    v.extend(translation.iter().map(|t| t.as_str()));
                    v
                }
                TransformFeature::Mirror { .. } => vec![],
                TransformFeature::PatternLinear { spacing, count, .. } => {
                    vec![spacing.as_str(), count.as_str()]
                }
                TransformFeature::PatternCircular {
                    count, total_angle, ..
                } => vec![count.as_str(), total_angle.as_str()],
            },
        }
    }

    /// Plane references of the feature.
    pub fn plane_refs(&self) -> Vec<&PlaneRef> {
        match &self.kind {
            FeatureKind::Sketch(s) => vec![&s.plane],
            FeatureKind::Plane(PlaneFeature::Offset { base, .. })
            | FeatureKind::Plane(PlaneFeature::Angled { base, .. }) => vec![base],
            FeatureKind::Transform(
                TransformFeature::Mirror { plane, .. } | TransformFeature::Split { plane, .. },
            ) => vec![plane],
            _ => vec![],
        }
    }

    /// Does the feature have a light bulb in the browser, i.e. can it be
    /// shown and hidden in the viewport? Sketches and construction planes
    /// can (construction axes and points will); the bodies a feature makes
    /// have their own bulbs, and the other features draw nothing of their
    /// own.
    pub fn has_visibility(&self) -> bool {
        matches!(
            self.kind,
            FeatureKind::Sketch(_)
                | FeatureKind::Plane(_)
                | FeatureKind::Axis(_)
                | FeatureKind::Point(_)
                | FeatureKind::Image(_)
                | FeatureKind::JointOrigin(_)
        )
    }

    /// The sketch whose profiles this feature builds on: set for extrudes
    /// and revolves (such a sketch is hidden once a feature uses it).
    pub fn consumes_profiles_of(&self) -> Option<FeatureId> {
        match &self.kind {
            FeatureKind::Extrude(e) => e.sketch(),
            FeatureKind::Revolve(r) => Some(r.sketch),
            FeatureKind::Surface(
                SurfaceFeature::Extrude { curves, .. } | SurfaceFeature::Revolve { curves, .. },
            ) => Some(curves.sketch),
            FeatureKind::Surface(
                SurfaceFeature::Patch { sketch, .. } | SurfaceFeature::Sweep { sketch, .. },
            ) => Some(*sketch),
            _ => None,
        }
    }

    /// Short kind label.
    pub fn kind_label(&self) -> &'static str {
        self.kind.label()
    }
}

impl FeatureKind {
    /// Short kind label, as the timeline and dialogs show it (feature
    /// names are it without spaces and a number).
    pub fn label(&self) -> &'static str {
        match self {
            FeatureKind::Sketch(_) => "Sketch",
            FeatureKind::Extrude(_) => "Extrude",
            FeatureKind::Revolve(_) => "Revolve",
            // Remove (MODIFY > Remove): a cut with no tools.
            FeatureKind::Boolean(b) if b.tools.is_empty() && b.operation == Operation::Cut => {
                "Remove"
            }
            FeatureKind::Boolean(_) => "Combine",
            FeatureKind::Plane(PlaneFeature::Ucs { .. }) => "UCS",
            FeatureKind::Plane(_) => "Plane",
            FeatureKind::Axis(_) => "Axis",
            FeatureKind::Point(_) => "Point",
            FeatureKind::Primitive(p) => p.label(),
            FeatureKind::Transform(TransformFeature::Deform { deformation, .. }) => {
                deformation.label()
            }
            FeatureKind::Transform(TransformFeature::Move { .. }) => "Move",
            FeatureKind::Transform(TransformFeature::Scale { .. }) => "Scale",
            FeatureKind::Transform(TransformFeature::Align { .. }) => "Align",
            FeatureKind::Transform(TransformFeature::Split { .. }) => "Split Body",
            FeatureKind::Transform(TransformFeature::Mirror { .. }) => "Mirror",
            FeatureKind::Transform(TransformFeature::PatternLinear { .. }) => "Rectangular Pattern",
            FeatureKind::Transform(TransformFeature::PatternCircular { .. }) => "Circular Pattern",
            FeatureKind::Transform(TransformFeature::PatternPath { .. }) => "Pattern on Path",
            FeatureKind::Transform(TransformFeature::PatternVariable { .. }) => "Variable Pattern",
            FeatureKind::Import(im) if im.snapshot_ids.is_some() => "Base Feature",
            FeatureKind::Import(_) => "Import",
            FeatureKind::ConvertMesh(_) => "Convert Mesh",
            FeatureKind::FaceGroups(_) => "Face Groups",
            FeatureKind::MeshEdit(m) => m.edit.label(),
            FeatureKind::Surface(sf) => sf.label(),
            FeatureKind::Blend(b) => b.label(),
            FeatureKind::FaceEdit(fe) => fe.label(),
            FeatureKind::SurfaceEdit(se) => se.label(),
            FeatureKind::Image(im) => im.label(),
            FeatureKind::Joint(j) => {
                if j.as_built {
                    "As-built Joint"
                } else {
                    "Joint"
                }
            }
            FeatureKind::JointOrigin(_) => "Joint Origin",
            FeatureKind::RigidGroup(_) => "Rigid Group",
            FeatureKind::Form(_) => "Form",
            FeatureKind::Hole(_) => "Hole",
            FeatureKind::Thread(_) => "Thread",
            FeatureKind::Thin(t) => {
                if t.web {
                    "Web"
                } else {
                    "Rib"
                }
            }
            FeatureKind::BoundaryFill(_) => "Boundary Fill",
            FeatureKind::Generative(_) => "Generative",
        }
    }
}
