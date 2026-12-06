//! Triangles for the light fill of closed sketch profiles ("Show Profile").

use cad_geom::TessTol;
use cad_math::Vec2;
use cad_math::predicates::point_in_polygon;
use cad_sketch::{Profile, ProfileSegment};
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

/// Polygon approximation of one profile loop (end points not repeated).
fn loop_polygon(segments: &[ProfileSegment], tol: &TessTol) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::new();
    for s in segments {
        let pts = s.polyline(tol);
        for p in pts.iter().take(pts.len().saturating_sub(1)) {
            if out.last().is_none_or(|q| q.distance(*p) > 1e-12) {
                out.push(*p);
            }
        }
    }
    if out.len() > 1 && out[0].distance(*out.last().unwrap()) <= 1e-12 {
        out.pop();
    }
    out
}

/// Triangles covering the profile (outer loop minus holes).
pub fn triangulate(profile: &Profile, tol: &TessTol) -> Vec<[Vec2; 3]> {
    let outer = loop_polygon(&profile.outer, tol);
    if outer.len() < 3 {
        return Vec::new();
    }
    let holes: Vec<Vec<Vec2>> = profile
        .holes
        .iter()
        .map(|h| loop_polygon(h, tol))
        .filter(|h| h.len() >= 3)
        .collect();
    fill(&outer, &holes)
}

/// Triangles covering the polygon `outer` minus the polygons `holes`.
///
/// A loop that doubles back on itself (a curve traced there and back with
/// slightly different points) or two loops that cross are no input for a
/// constrained triangulation, and splitting such edges panics inside the
/// triangulation library. An edge that would cross another one is left out
/// instead: a broken profile may be filled a little wrongly, it never takes
/// the application down.
fn fill(outer: &[Vec2], holes: &[Vec<Vec2>]) -> Vec<[Vec2; 3]> {
    let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
    for ring in std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)) {
        let mut handles = Vec::with_capacity(ring.len());
        for p in ring {
            // Coordinates within ~1e-43 of zero are refused unless flushed.
            if let Ok(h) = cdt.insert(spade::mitigate_underflow(Point2::new(p.x, p.y))) {
                handles.push(h);
            }
        }
        let n = handles.len();
        for i in 0..n {
            let (a, b) = (handles[i], handles[(i + 1) % n]);
            if a != b {
                cdt.try_add_constraint(a, b);
            }
        }
    }
    // Inside or outside by parity: walking from the outside, every loop
    // edge crossed flips it (inside the outer loop, back out in a hole).
    // Linear in the triangles, where testing each triangle against every
    // loop was quadratic for the big outlines of imported drawings.
    let mut inside: Vec<Option<bool>> = vec![None; cdt.num_all_faces()];
    let mut queue = std::collections::VecDeque::new();
    for f in cdt.inner_faces() {
        for e in f.adjacent_edges() {
            if e.rev().face().as_inner().is_none() {
                let at = f.fix().index();
                if inside[at].is_none() {
                    inside[at] = Some(cdt.is_constraint_edge(e.as_undirected().fix()));
                    queue.push_back(f);
                }
            }
        }
    }
    while let Some(f) = queue.pop_front() {
        let here = inside[f.fix().index()].unwrap_or(false);
        for e in f.adjacent_edges() {
            let Some(g) = e.rev().face().as_inner() else {
                continue;
            };
            let at = g.fix().index();
            if inside[at].is_none() {
                inside[at] = Some(here ^ cdt.is_constraint_edge(e.as_undirected().fix()));
                queue.push_back(g);
            }
        }
    }
    let mut tris = Vec::new();
    for f in cdt.inner_faces() {
        let v = f.vertices();
        let p = |i: usize| {
            let q = v[i].position();
            Vec2::new(q.x, q.y)
        };
        let tri = [p(0), p(1), p(2)];
        let keep = match inside[f.fix().index()] {
            Some(k) => k,
            // Not reached (cannot happen in a connected triangulation):
            // the old test.
            None => {
                let c = (tri[0] + tri[1] + tri[2]) / 3.0;
                point_in_polygon(c, outer) && !holes.iter().any(|h| point_in_polygon(c, h))
            }
        };
        if keep {
            tris.push(tri);
        }
    }
    tris
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Tolerance;
    use cad_sketch::{Sketch, extract_profiles};

    fn area(tris: &[[Vec2; 3]]) -> f64 {
        tris.iter()
            .map(|t| 0.5 * (t[1] - t[0]).perp_dot(t[2] - t[0]).abs())
            .sum()
    }

    fn fine() -> TessTol {
        TessTol {
            chord: 0.001,
            angle: 2f64.to_radians(),
            max_len: 0.0,
        }
    }

    #[test]
    fn rectangle_is_covered_exactly() {
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(profiles.len(), 1);
        let tris = triangulate(&profiles[0], &fine());
        assert!((area(&tris) - 60.0).abs() < 1e-9, "{}", area(&tris));
        assert_eq!(tris.len(), 2);
    }

    #[test]
    fn holes_are_left_open() {
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
        sk.add_circle(Vec2::new(5.0, 3.0), 1.5);
        let profiles = extract_profiles(&sk, &Tolerance::default());
        let outer = &profiles[0];
        assert_eq!(outer.holes.len(), 1);
        let tris = triangulate(outer, &fine());
        let expect = 60.0 - std::f64::consts::PI * 1.5 * 1.5;
        assert!(
            (area(&tris) - expect).abs() < 0.01,
            "{} vs {expect}",
            area(&tris)
        );
        // No triangle covers the hole.
        for t in &tris {
            let c = (t[0] + t[1] + t[2]) / 3.0;
            assert!(c.distance(Vec2::new(5.0, 3.0)) > 1.4);
        }
        // The disc inside the hole is its own profile.
        let disc = triangulate(&profiles[1], &fine());
        assert!((area(&disc) - std::f64::consts::PI * 2.25).abs() < 0.01);
    }

    #[test]
    fn concave_shapes_are_not_filled_across() {
        // An L shape.
        let mut sk = Sketch::new();
        sk.add_polyline(
            &[
                Vec2::new(0.0, 0.0),
                Vec2::new(10.0, 0.0),
                Vec2::new(10.0, 4.0),
                Vec2::new(4.0, 4.0),
                Vec2::new(4.0, 10.0),
                Vec2::new(0.0, 10.0),
            ],
            true,
        );
        let profiles = extract_profiles(&sk, &Tolerance::default());
        let tris = triangulate(&profiles[0], &fine());
        assert!((area(&tris) - 64.0).abs() < 1e-9, "{}", area(&tris));
        for t in &tris {
            let c = (t[0] + t[1] + t[2]) / 3.0;
            assert!(!(c.x > 4.0 && c.y > 4.0), "triangle in the notch: {c:?}");
        }
    }

    #[test]
    fn slots_with_arcs_are_filled() {
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(0.0, -1.0), Vec2::new(4.0, -1.0));
        sk.add_line(Vec2::new(4.0, 1.0), Vec2::new(0.0, 1.0));
        sk.add_arc(
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, -1.0),
            Vec2::new(4.0, 1.0),
        );
        sk.add_arc(
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, -1.0),
        );
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(profiles.len(), 1);
        let tris = triangulate(&profiles[0], &fine());
        let expect = 8.0 + std::f64::consts::PI;
        assert!((area(&tris) - expect).abs() < 0.01, "{}", area(&tris));
    }

    #[test]
    fn a_loop_that_doubles_back_on_itself_is_filled_without_panicking() {
        // Found by random clicking: a hole that runs along a curve and back
        // with slightly different points. Splitting the edges that cross made
        // the triangulation library panic.
        let v = Vec2::new;
        let outer = [
            v(-24.926270557047474, 1.9186026469459776),
            v(-24.734709459075027, 3.632374977221426),
            v(-24.42546214687913, 5.328864692537675),
        ];
        let hole = vec![
            v(-28.916239884927045, -5.105527269800686),
            v(-28.48697355082296, -5.652105827183914),
            v(-28.096707913423792, -6.227180115647335),
            v(-27.181289368312182, -8.085419145816251),
            v(-28.544450854268355, -5.574239860854296),
            v(-28.979300680303854, -5.0314775525012125),
            v(-28.544450854268355, -5.574239860854296),
            v(-28.148377605690982, -6.145913960611521),
            v(-28.48697355082296, -5.652105827183914),
        ];
        let tris = fill(&outer, &[hole]);
        assert!(tris.iter().flatten().all(|p| p.is_finite()));
        // Valid loops next to it are still filled completely.
        let square = [v(0.0, 0.0), v(4.0, 0.0), v(4.0, 4.0), v(0.0, 4.0)];
        assert!((area(&fill(&square, &[])) - 16.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_for_degenerate_input() {
        let sk = Sketch::new();
        assert!(extract_profiles(&sk, &Tolerance::default()).is_empty());
    }
}
