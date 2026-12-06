//! Persistent topological names.
//!
//! Every face, edge and vertex carries a [`TopoName`] that records which
//! feature created it and a tag that is stable across regenerations
//! (for example the sketch curve that swept into a face). Downstream
//! features reference topology by name rather than by arena handle, so
//! that edits upstream do not break them.

use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Kind of topological entity a name refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NameKind {
    /// A vertex.
    Vertex,
    /// An edge.
    Edge,
    /// A face.
    Face,
}

/// A persistent name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TopoName {
    /// Id of the feature that generated the entity (0 = none).
    pub feature: u32,
    /// Feature-specific stable tag (e.g. a sketch curve id, a cap index).
    pub tag: u64,
}

impl TopoName {
    /// The anonymous name.
    pub const NONE: TopoName = TopoName { feature: 0, tag: 0 };

    /// Creates a name.
    pub const fn new(feature: u32, tag: u64) -> Self {
        Self { feature, tag }
    }

    /// Is the name anonymous?
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }

    /// A name derived deterministically from several parent names and a
    /// role (used for entities created by an operation on existing ones,
    /// such as the edge where two named faces meet).
    pub fn derived(feature: u32, role: &str, parents: &[TopoName]) -> Self {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        role.hash(&mut h);
        let mut sorted: Vec<TopoName> = parents.to_vec();
        sorted.sort();
        for p in sorted {
            p.hash(&mut h);
        }
        Self {
            feature,
            tag: h.finish(),
        }
    }

    /// A name for the `n`-th piece of a split entity.
    pub fn split(&self, feature: u32, n: u32) -> Self {
        Self::derived(feature, "split", &[*self, TopoName::new(0, n as u64)])
    }
}

impl std::fmt::Display for TopoName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "f{}:{:x}", self.feature, self.tag)
    }
}
