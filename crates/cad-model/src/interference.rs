//! Interference (INSPECT > Interference): which bodies overlap, and
//! the volume each overlapping pair shares.
//!
//! Every body is tessellated once, in parallel; only pairs whose boxes meet
//! are intersected (a boolean intersect per pair, also in parallel). The
//! groups come back in `(a, b)` order whatever the number of threads. Pairs
//! the kernel cannot intersect (a mesh body, a failed boolean) are listed in
//! [`Report::failed`] with the reason instead of being passed over as if
//! they did not overlap.

use crate::ModelError;
use crate::boolean::{BoolOp, boolean};
use cad_brep::measure::{Shape, body_shape, min_distance};
use cad_brep::tess::TessCache;
use cad_brep::{
    Body, BodyMesh, PointClass, classify_point, mass_props, tessellate, tessellate_with_cache,
};
use cad_geom::TessTol;
use cad_math::{Point3, Transform, Vec3};
use rayon::prelude::*;

/// What to check and how finely.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Tessellation of the volumes (the shared volume is measured on it).
    pub tess: TessTol,
    /// Also list pairs that touch without sharing volume (faces, edges or
    /// points in contact) as zero-volume groups: the Include
    /// Coincident Faces option.
    pub include_touching: bool,
    /// Pairs whose shared volume is at most this (mm³) do not overlap.
    pub min_volume: f64,
    /// Bodies this close (mm) touch.
    pub touch_tolerance: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tess: TessTol {
                chord: 0.02,
                angle: 6f64.to_radians(),
                max_len: 0.0,
            },
            include_touching: false,
            min_volume: 1e-9,
            touch_tolerance: 1e-6,
        }
    }
}

/// Two bodies that overlap (or touch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    /// Index of the first body in the list checked.
    pub a: usize,
    /// Index of the second body.
    pub b: usize,
    /// Volume they share (mm³); 0 for a touching pair.
    pub volume: f64,
    /// They touch without sharing volume.
    pub touching: bool,
}

/// A pair that could not be checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    /// Index of the first body.
    pub a: usize,
    /// Index of the second body.
    pub b: usize,
    /// Why.
    pub reason: String,
}

/// The result of a check.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The pairs that overlap, in `(a, b)` order.
    pub groups: Vec<Group>,
    /// The pairs that could not be checked.
    pub failed: Vec<Failed>,
    /// How many pairs had boxes that meet and were intersected.
    pub candidates: usize,
}

/// The volume `a` and `b` share, by the kernel's boolean. A boolean that
/// finds nothing in common says so as an error ("empty result") where the
/// surfaces meet (bodies side by side, a block on part of a face); that is
/// a volume of zero, not a failure.
fn common_volume(a: &Body, b: &Body, opts: &Options) -> Result<f64, ModelError> {
    match boolean(a, b, BoolOp::Intersect, 0) {
        Ok(c) if c.faces.is_empty() => Ok(0.0),
        Ok(c) => Ok(mass_props(&tessellate(&c, &opts.tess)).volume),
        Err(ModelError::Boolean(m)) if m == "empty result" => Ok(0.0),
        Err(e) => Err(e),
    }
}

/// How far (mm) the second body is moved when the kernel refuses a pair.
const NUDGE: f64 = 1e-3;

/// The shared volume of a pair the boolean refused, from six hair-moves of
/// the second body (along each axis, both ways): bodies that only touch
/// share, at most, a sliver the hair deep, whichever way they are moved;
/// overlapping ones share their volume, give or take that sliver, which the
/// mean of the opposite moves cancels. `Some(None)`: they only touch (or
/// overlap by less than 20 hairs); `Some(Some(v))`: they overlap by `v`;
/// `None`: the kernel refused the moved pairs too.
fn nudged_common(a: &Body, b: &Body, opts: &Options) -> Option<Option<f64>> {
    let mut volumes = Vec::with_capacity(6);
    for d in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
        let mut moved = b.clone();
        moved.transform(&Transform::translation(d * NUDGE));
        if let Ok(v) = common_volume(a, &moved, opts) {
            volumes.push(v);
        }
    }
    if volumes.len() < 4 {
        return None;
    }
    // The contact cannot be larger than a face of the smaller box.
    let size = |body: &Body| {
        let s = body.bbox().max - body.bbox().min;
        2.0 * (s.x * s.y + s.y * s.z + s.z * s.x)
    };
    let sliver = NUDGE * size(a).min(size(b));
    let least = volumes.iter().copied().fold(f64::INFINITY, f64::min);
    if least <= 20.0 * sliver + opts.min_volume {
        return Some(None);
    }
    Some(Some(volumes.iter().sum::<f64>() / volumes.len() as f64))
}

/// Samples taken from a body's mesh to see whether it sinks into another.
const INSIDE_SAMPLES: usize = 64;

/// Does a vertex of `other`'s mesh lie inside `body` (not on its boundary)?
/// Two samples of at most [`INSIDE_SAMPLES`] vertices are tried: one spread
/// over the mesh and one of the vertices nearest to the middle of `body`. A
/// body that dips into another does so with the part of its surface that
/// faces it, which a spread sample misses when the dip is small (two spheres
/// sharing a thin lens).
fn surface_point_inside(body: &Body, cache: &TessCache, other: &BodyMesh) -> bool {
    let points: Vec<Point3> = other
        .faces
        .iter()
        .flat_map(|f| f.positions.iter().copied())
        .collect();
    if points.is_empty() {
        return false;
    }
    let inside = |p: &Point3| classify_point(body, cache, *p) == PointClass::Inside;
    let step = points.len().div_ceil(INSIDE_SAMPLES).max(1);
    if points.iter().step_by(step).any(inside) {
        return true;
    }
    let middle = body.bbox().center();
    let mut order: Vec<usize> = (0..points.len()).collect();
    let k = INSIDE_SAMPLES.min(order.len());
    order.select_nth_unstable_by(k - 1, |&i, &j| {
        points[i]
            .distance_squared(middle)
            .total_cmp(&points[j].distance_squared(middle))
    });
    order[..k].iter().any(|&i| inside(&points[i]))
}

/// Checks every pair of `bodies`.
pub fn interference(bodies: &[&Body], opts: &Options) -> Report {
    // Mesh bodies are not tessellated B-reps: they only get their box.
    let tessellated: Vec<Option<(BodyMesh, TessCache)>> = bodies
        .par_iter()
        .map(|b| (!b.is_mesh()).then(|| tessellate_with_cache(b, &opts.tess)))
        .collect();
    let meshes: Vec<Option<&BodyMesh>> = tessellated
        .iter()
        .map(|t| t.as_ref().map(|(m, _)| m))
        .collect();
    let boxes: Vec<_> = bodies
        .iter()
        .zip(&meshes)
        .map(|(b, m)| m.map_or_else(|| b.bbox(), |m| m.bbox))
        .collect();
    let mut pairs = Vec::new();
    for i in 0..bodies.len() {
        for j in i + 1..bodies.len() {
            if boxes[i].intersects(&boxes[j], opts.touch_tolerance) {
                pairs.push((i, j));
            }
        }
    }
    enum Outcome {
        Overlap(f64),
        Touch,
        Apart,
        Failed(String),
    }
    let outcomes: Vec<Outcome> = pairs
        .par_iter()
        .map(|&(i, j)| {
            match common_volume(bodies[i], bodies[j], opts) {
                Ok(v) if v > opts.min_volume => return Outcome::Overlap(v),
                Ok(_) => {}
                // The kernel refused the pair: see whether it really
                // overlaps (a hair's move either way) before giving up.
                Err(e) => match nudged_common(bodies[i], bodies[j], opts) {
                    Some(Some(v)) => return Outcome::Overlap(v),
                    Some(None) => {}
                    None => return Outcome::Failed(e.to_string()),
                },
            }
            // The kernel found nothing in common. If a point of one body's
            // surface lies well inside the other, that cannot be: say so
            // rather than report the bodies as clear of each other.
            if let (Some((ma, ca)), Some((mb, cb))) = (&tessellated[i], &tessellated[j]) {
                if surface_point_inside(bodies[i], ca, mb) {
                    return Outcome::Failed(
                        "the bodies overlap (a point of the second lies inside the first) \
                         but the kernel's intersection came out empty"
                            .into(),
                    );
                }
                if surface_point_inside(bodies[j], cb, ma) {
                    return Outcome::Failed(
                        "the bodies overlap (a point of the first lies inside the second) \
                         but the kernel's intersection came out empty"
                            .into(),
                    );
                }
            }
            if opts.include_touching
                && let (Some(a), Some(b)) = (meshes[i], meshes[j])
            {
                let (sa, sb): (Shape, Shape) = (body_shape(a), body_shape(b));
                if min_distance(&sa, &sb).is_some_and(|c| c.distance <= opts.touch_tolerance) {
                    return Outcome::Touch;
                }
            }
            Outcome::Apart
        })
        .collect();
    let mut report = Report {
        candidates: pairs.len(),
        ..Report::default()
    };
    for ((a, b), o) in pairs.into_iter().zip(outcomes) {
        match o {
            Outcome::Overlap(volume) => report.groups.push(Group {
                a,
                b,
                volume,
                touching: false,
            }),
            Outcome::Touch => report.groups.push(Group {
                a,
                b,
                volume: 0.0,
                touching: true,
            }),
            Outcome::Apart => {}
            Outcome::Failed(reason) => report.failed.push(Failed { a, b, reason }),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_math::{Frame, Point3, Tolerance};

    fn block(x: f64, y: f64, z: f64, size: f64) -> Body {
        box_body(
            Point3::new(x, y, z),
            Point3::new(x + size, y + size, z + size),
            0,
            Tolerance::default(),
        )
        .unwrap()
    }

    #[test]
    fn two_boxes_share_a_cube() {
        // IN-8: boxes overlapping in a 10 mm cube share 1000 mm³.
        let (a, b) = (block(0.0, 0.0, 0.0, 20.0), block(10.0, 10.0, 10.0, 20.0));
        let r = interference(&[&a, &b], &Options::default());
        assert_eq!(r.groups.len(), 1, "{r:?}");
        assert_eq!((r.groups[0].a, r.groups[0].b), (0, 1));
        assert!((r.groups[0].volume - 1000.0).abs() < 1e-6, "{r:?}");
        assert!(r.failed.is_empty());
    }

    #[test]
    fn touching_boxes_are_listed_only_on_request() {
        // IN-9: two boxes sharing a face.
        let (a, b) = (block(0.0, 0.0, 0.0, 10.0), block(10.0, 0.0, 0.0, 10.0));
        let off = interference(&[&a, &b], &Options::default());
        assert!(off.groups.is_empty() && off.failed.is_empty(), "{off:?}");
        let on = interference(
            &[&a, &b],
            &Options {
                include_touching: true,
                ..Options::default()
            },
        );
        assert_eq!(on.groups.len(), 1, "{on:?}");
        assert!(on.groups[0].touching && on.groups[0].volume == 0.0);
        // Apart is apart.
        let far = block(25.0, 0.0, 0.0, 10.0);
        let r = interference(
            &[&a, &far],
            &Options {
                include_touching: true,
                ..Options::default()
            },
        );
        assert!(r.groups.is_empty());
    }

    #[test]
    fn a_grid_of_overlapping_blocks_gives_the_same_groups_for_any_thread_count() {
        // 6 x 6 blocks of 10 mm at a pitch of 8: neighbours share 2 mm slabs
        // (and corners), so edge neighbours overlap by 2 x 10 x 10.
        let mut blocks = Vec::new();
        for i in 0..6 {
            for j in 0..6 {
                blocks.push(block(8.0 * i as f64, 8.0 * j as f64, 0.0, 10.0));
            }
        }
        let refs: Vec<&Body> = blocks.iter().collect();
        let run = |threads: usize| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| interference(&refs, &Options::default()))
        };
        let one = run(1);
        // Neighbours along a row or column overlap by 2 x 10 x 10 (60 such
        // pairs); diagonal neighbours by 2 x 2 x 10 (50 pairs).
        assert_eq!(one.groups.len(), 110, "{:?}", one.groups.len());
        let side = one
            .groups
            .iter()
            .filter(|g| (g.volume - 200.0).abs() < 1e-6)
            .count();
        let corner = one
            .groups
            .iter()
            .filter(|g| (g.volume - 40.0).abs() < 1e-6)
            .count();
        assert_eq!((side, corner), (60, 50));
        assert_eq!(run(4), one);
        // In order.
        assert!(
            one.groups
                .windows(2)
                .all(|w| (w[0].a, w[0].b) < (w[1].a, w[1].b))
        );
    }

    #[test]
    fn bodies_sharing_part_of_a_face_touch_but_do_not_overlap() {
        // The kernel's boolean answers "empty result" for these; the pair is
        // not an overlap and not a failure either.
        let a = block(0.0, 0.0, 0.0, 20.0);
        let small = box_body(
            Point3::new(20.0, 5.0, 5.0),
            Point3::new(25.0, 10.0, 8.0),
            0,
            Tolerance::default(),
        )
        .unwrap();
        let r = interference(&[&a, &small], &Options::default());
        assert!(r.groups.is_empty() && r.failed.is_empty(), "{r:?}");
        let r = interference(
            &[&a, &small],
            &Options {
                include_touching: true,
                ..Options::default()
            },
        );
        assert_eq!(r.groups.len(), 1, "{r:?}");
        assert!(r.groups[0].touching);
        // The same block sunk 2 mm into the face overlaps by its 5 x 5 x 3
        // minus nothing: 2 x 5 x 3 = 30 mm3.
        let sunk = box_body(
            Point3::new(18.0, 5.0, 5.0),
            Point3::new(25.0, 10.0, 8.0),
            0,
            Tolerance::default(),
        )
        .unwrap();
        let r = interference(&[&a, &sunk], &Options::default());
        assert_eq!(r.groups.len(), 1, "{r:?}");
        assert!((r.groups[0].volume - 30.0).abs() < 1e-6, "{r:?}");
    }

    #[test]
    fn a_surface_point_inside_the_other_body_is_found_but_a_touch_is_not() {
        let o = Options::default();
        let a = block(0.0, 0.0, 0.0, 20.0);
        let (_, ca) = tessellate_with_cache(&a, &o.tess);
        let mesh_of = |b: &Body| tessellate(b, &o.tess);
        // Overlapping, touching along a face, a gap, and wholly inside.
        assert!(surface_point_inside(
            &a,
            &ca,
            &mesh_of(&block(10.0, 10.0, 10.0, 20.0))
        ));
        assert!(!surface_point_inside(
            &a,
            &ca,
            &mesh_of(&block(20.0, 0.0, 0.0, 10.0))
        ));
        assert!(!surface_point_inside(
            &a,
            &ca,
            &mesh_of(&block(25.0, 0.0, 0.0, 10.0))
        ));
        assert!(surface_point_inside(
            &a,
            &ca,
            &mesh_of(&block(5.0, 5.0, 5.0, 5.0))
        ));
    }

    #[test]
    fn two_spheres_sharing_a_thin_lens_are_not_reported_as_clear() {
        use crate::generators::sphere;
        // Radius 10, centres 18 apart: a lens 2 mm thick,
        // pi (4r + d)(2r - d)^2 / 12 = 60.7 mm3. The kernel's boolean does
        // not intersect two spheres, so the answer is that overlap or "could
        // not be checked", never "clear".
        let a = sphere(Point3::new(0.0, 0.0, 0.0), 10.0, 0, Tolerance::default()).unwrap();
        let b = sphere(Point3::new(18.0, 0.0, 0.0), 10.0, 1, Tolerance::default()).unwrap();
        let r = interference(&[&a, &b], &Options::default());
        match (r.groups.as_slice(), r.failed.as_slice()) {
            ([g], []) => assert!((g.volume - 60.7).abs() < 3.0, "{r:?}"),
            ([], [_]) => {}
            _ => panic!("overlapping spheres reported as {r:?}"),
        }
        // Half a millimetre apart on a diagonal (their boxes still meet):
        // clear, and nothing to report.
        let c = sphere(Point3::new(14.5, 14.5, 0.0), 10.0, 2, Tolerance::default()).unwrap();
        let r = interference(&[&a, &c], &Options::default());
        assert_eq!(r.candidates, 1, "{r:?}");
        assert!(r.groups.is_empty() && r.failed.is_empty(), "{r:?}");
    }

    /// Where the time of one pair goes (`--ignored --nocapture`).
    #[test]
    #[ignore = "timing"]
    fn timing_of_the_stages_of_one_pair() {
        use crate::generators::sphere;
        use cad_brep::primitives::cylinder_body;
        let t = |label: &str, f: &mut dyn FnMut()| {
            let s = std::time::Instant::now();
            f();
            eprintln!("{label:<44} {:?}", s.elapsed());
        };
        let b = block(0.0, 0.0, 0.0, 20.0);
        let cyl = cylinder_body(
            Frame::IDENTITY.translated(Point3::new(28.0, 10.0, 0.0)),
            10.0,
            20.0,
            0,
            Tolerance::default(),
        )
        .unwrap();
        let sph = sphere(Point3::new(28.0, 10.0, 10.0), 10.0, 0, Tolerance::default()).unwrap();
        let o = Options::default();
        for (name, other) in [("cylinder", &cyl), ("sphere", &sph)] {
            eprintln!("-- box x {name}");
            t("tessellate box", &mut || {
                let _ = tessellate(&b, &o.tess);
            });
            t(&format!("tessellate {name}"), &mut || {
                let _ = tessellate(other, &o.tess);
            });
            let mut common = None;
            t("boolean intersect", &mut || {
                common = Some(boolean(&b, other, BoolOp::Intersect, 0));
            });
            if let Some(Ok(c)) = &common {
                t("tessellate + mass of the common part", &mut || {
                    let _ = mass_props(&tessellate(c, &o.tess));
                });
                eprintln!("common faces {}", c.faces.len());
            } else {
                eprintln!("boolean: {:?}", common.map(|r| r.err()));
            }
        }
    }

    #[test]
    fn a_cylinder_through_a_block_shares_its_volume() {
        let b = block(-10.0, -10.0, 0.0, 20.0);
        let c = cylinder_body(Frame::IDENTITY, 5.0, 40.0, 0, Tolerance::default()).unwrap();
        let r = interference(&[&b, &c], &Options::default());
        assert_eq!(r.groups.len(), 1, "{r:?}");
        // pi r^2 h inside the block (h = 20).
        let want = std::f64::consts::PI * 25.0 * 20.0;
        assert!((r.groups[0].volume - want).abs() / want < 5e-3, "{r:?}");
    }
}
