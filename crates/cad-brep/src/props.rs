//! Mass properties from tessellation.

use crate::tess::BodyMesh;
use cad_math::tri::{tet_volume, tri_area};
use cad_math::{Point3, Vec3};

/// Volume, surface area and centroid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassProps {
    /// Enclosed volume (signed; positive for outward-oriented shells).
    pub volume: f64,
    /// Surface area.
    pub area: f64,
    /// Centroid of the volume (or of the surface for sheets).
    pub centroid: Point3,
}

/// Computes mass properties of a tessellated body.
pub fn mass_props(mesh: &BodyMesh) -> MassProps {
    let mut volume = 0.0;
    let mut area = 0.0;
    let mut moment = Vec3::ZERO;
    let mut area_moment = Vec3::ZERO;
    for f in &mesh.faces {
        for t in f.indices.as_chunks::<3>().0 {
            let a = f.positions[t[0] as usize];
            let b = f.positions[t[1] as usize];
            let c = f.positions[t[2] as usize];
            let v = tet_volume(a, b, c);
            volume += v;
            moment += (a + b + c) / 4.0 * v;
            let ar = tri_area(a, b, c);
            area += ar;
            area_moment += (a + b + c) / 3.0 * ar;
        }
    }
    let centroid = if volume.abs() > 1e-12 {
        moment / volume
    } else if area > 0.0 {
        area_moment / area
    } else {
        Vec3::ZERO
    };
    MassProps {
        volume,
        area,
        centroid,
    }
}
