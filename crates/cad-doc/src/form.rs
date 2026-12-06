//! Form cages in the document ([`FormCage`]) and the kernel's
//! [`cad_subd::Cage`], both ways.

use crate::feature::FormCage;
use cad_math::Point3;

/// The kernel cage of a document cage.
pub fn to_cage(c: &FormCage) -> cad_subd::Cage {
    cad_subd::Cage {
        positions: c.positions.iter().map(|p| Point3::from_array(*p)).collect(),
        quads: c.quads.clone(),
        creases: c.creases.clone(),
        corners: c.corners.clone(),
    }
}

/// A document cage from a kernel cage, keeping `old`'s frozen vertices
/// (those still in range) and symmetry.
pub fn from_cage(c: &cad_subd::Cage, old: Option<&FormCage>) -> FormCage {
    let n = c.positions.len() as u32;
    FormCage {
        positions: c.positions.iter().map(|p| p.to_array()).collect(),
        quads: c.quads.clone(),
        creases: c.creases.clone(),
        corners: c.corners.clone(),
        frozen: old
            .map(|o| o.frozen.iter().copied().filter(|v| *v < n).collect())
            .unwrap_or_default(),
        symmetry: old.and_then(|o| o.symmetry.clone()),
    }
}
