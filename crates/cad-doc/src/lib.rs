//! The parametric document: named parameters with an expression language,
//! a feature timeline (sketches, extrudes, revolves, booleans, planes,
//! primitives, transforms), persistent references into bodies, a
//! dependency-graph regeneration engine with per-feature caching and
//! parallel evaluation of independent branches, rollback, suppression and
//! undo/redo.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod analysis;
pub mod blob;
pub mod document;
pub mod expr;
pub mod feature;
pub mod form;
mod hash_ser;
pub mod material;
pub mod model_params;
pub mod params;
pub mod project;
pub mod regen;
pub mod units;

pub use analysis::{Analysis, AnalysisId, AnalysisKind};
pub use blob::{Blob, BlobId, BlobKind, Blobs, image_size};
pub use document::{DocError, DocResult, Document, DocumentDef, ModelingMode};
pub use expr::{Expr, Unit, Value, eval_expr};
pub use feature::{
    AxisFeature, BlendFeature, BlendKind, BodyId, BodyRef, BooleanFeature, BoundaryFillFeature,
    Component, ComponentOwners, Configuration, Contact, ConvertMeshFeature, ConvertMethod,
    CurveSelection, Deformation, Direction, ExtrudeFeature, FaceEditFeature, FaceEditKind,
    FaceGroupsFeature, FaceSel, FastenerKind, Feature, FeatureId, FeatureKind, FormCage,
    FormFeature, FormSymmetry, GenerativeFeature, GenerativeLoad, GeomRef, GroupMethod,
    HoleFeature, HoleHeadDef, HolePlacement, ImageFeature, ImageKind, ImportFeature, ImportedMesh,
    JointFeature, JointOriginFeature, JointType, LatticeMove, LoadAlong, LoadDirection, MeshEdit,
    MeshEditFeature, MeshReduceTarget, MotionLink, Operation, PlaneFeature, PlaneRef, PointFeature,
    PrimitiveFeature, ProfileSelector, Projection, ProjectionSource, RadiusStop, RevolveFeature,
    RigidGroupFeature, Sensor, SensorQuantity, SketchFeature, SurfaceEditFeature, SurfaceEditKind,
    SurfaceFeature, SweepOrientation, ThinFeature, ThreadFeature, TransformFeature, TrimToolDef,
    sketch_hole_points,
};
pub use model_params::ModelParameter;
pub use params::{Parameter, Parameters};
pub use regen::{BodyCheck, FeatureResult, FeatureStatus, RegenReport, SolvedSketch};
pub use units::{AngleUnit, DocumentSettings, LengthUnit};

#[cfg(test)]
mod tests;
