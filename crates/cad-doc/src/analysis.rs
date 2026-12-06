//! Analyses (INSPECT > Zebra, Draft, Curvature Map, Section, …):
//! display aids kept in the design's Analysis folder, not in the timeline.
//! They are associative: what they show is recomputed from the current
//! bodies (`cad_brep::analysis`), so an analysis follows the model.

use crate::feature::BodyId;
use serde::{Deserialize, Serialize};

/// Identifier of an analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AnalysisId(pub u32);

/// What Curvature Map shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurvatureMode {
    /// Product of the principal curvatures: positive domes, negative
    /// saddles, zero where one direction is flat.
    #[default]
    Gaussian,
    /// The smaller principal curvature against a limit.
    PrincipalMinimum,
    /// The larger principal curvature against a limit.
    PrincipalMaximum,
}

/// Which parameter lines Isocurve Analysis draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IsoLines {
    /// U and V.
    #[default]
    Both,
    /// U only.
    U,
    /// V only.
    V,
}

/// An analysis and its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AnalysisKind {
    /// Reflected stripes.
    Zebra {
        /// Horizontal stripes (else vertical).
        horizontal: bool,
        /// Number of stripes (1-100).
        repeats: u32,
        /// 0-1.
        opacity: f64,
        /// The stripes stay on the body as the view turns.
        locked: bool,
    },
    /// Draft to a pull direction: green at or above `high`, blue at or
    /// below `low`, red between (degrees).
    Draft {
        /// Pull direction.
        direction: [f64; 3],
        /// Low angle, degrees.
        low: f64,
        /// High angle, degrees.
        high: f64,
        /// 0-1.
        opacity: f64,
    },
    /// Curvature colours.
    CurvatureMap {
        /// What is shown.
        mode: CurvatureMode,
        /// Gaussian: the curvature (1/mm²) at the ends of the colour ramp;
        /// principal: the limit (1/mm).
        scale: f64,
        /// 0-1.
        opacity: f64,
    },
    /// Parameter lines of the faces.
    Isocurve {
        /// Which lines.
        lines: IsoLines,
        /// Lines per direction and face.
        count: u32,
    },
    /// Curvature combs on edges.
    CurvatureComb {
        /// Edges as `"body/name"` references.
        edges: Vec<String>,
        /// Teeth per edge (2-100).
        density: u32,
        /// Tooth length per unit curvature (mm²).
        scale: f64,
    },
    /// Faces a tool reaches from a direction (green) or not (red).
    Accessibility {
        /// The direction the tool comes from.
        direction: [f64; 3],
        /// Also from the opposite direction.
        both: bool,
        /// 0-1.
        opacity: f64,
    },
    /// Concave places tighter than a radius (red).
    MinimumRadius {
        /// The radius (mm).
        radius: f64,
        /// 0-1.
        opacity: f64,
    },
    /// A cutting plane: the side the normal points to is hidden.
    Section {
        /// A point on the plane.
        origin: [f64; 3],
        /// Normal of the plane.
        normal: [f64; 3],
        /// Show the hatch on the cut.
        hatch: bool,
    },
    /// The centre of mass of the bodies.
    CenterOfMass,
    /// Distance from another body (a mesh and the body converted from it):
    /// green within `tolerance`, warm outside the reference, cold inside,
    /// saturated at three tolerances.
    Deviation {
        /// The body distances are measured to (a mesh body or a B-rep
        /// body).
        reference: BodyId,
        /// Distance shown green, mm.
        tolerance: f64,
        /// 0-1.
        opacity: f64,
    },
    /// A chrome look reflecting a sky and ground.
    EnvironmentMap,
}

impl AnalysisKind {
    /// The name of the analysis kind shown to the user.
    pub fn title(&self) -> &'static str {
        match self {
            AnalysisKind::Zebra { .. } => "Zebra",
            AnalysisKind::Draft { .. } => "Draft",
            AnalysisKind::CurvatureMap { .. } => "Curvature Map",
            AnalysisKind::Isocurve { .. } => "Isocurve",
            AnalysisKind::CurvatureComb { .. } => "Curvature Comb",
            AnalysisKind::Accessibility { .. } => "Accessibility",
            AnalysisKind::MinimumRadius { .. } => "Minimum Radius",
            AnalysisKind::Section { .. } => "Section",
            AnalysisKind::CenterOfMass => "Center of Mass",
            AnalysisKind::Deviation { .. } => "Deviation",
            AnalysisKind::EnvironmentMap => "Environment Map",
        }
    }

    /// Does the analysis colour the faces (a colour map)?
    pub fn colours_faces(&self) -> bool {
        matches!(
            self,
            AnalysisKind::Draft { .. }
                | AnalysisKind::CurvatureMap { .. }
                | AnalysisKind::Accessibility { .. }
                | AnalysisKind::MinimumRadius { .. }
                | AnalysisKind::Deviation { .. }
        )
    }
}

/// An item of the Analysis folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    /// Id.
    pub id: AnalysisId,
    /// Name in the browser ("Zebra1", …).
    pub name: String,
    /// Light bulb.
    pub visible: bool,
    /// The bodies analysed (empty: every visible body).
    pub bodies: Vec<BodyId>,
    /// What it shows.
    pub kind: AnalysisKind,
}

impl Analysis {
    /// Does the analysis apply to body `b`?
    pub fn covers(&self, b: BodyId) -> bool {
        self.bodies.is_empty() || self.bodies.contains(&b)
    }
}
