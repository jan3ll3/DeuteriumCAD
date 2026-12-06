use super::*;
use crate::drawing::{Contour, Drawing, Shape};

fn v(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn line(a: Point2, b: Point2) -> Seg {
    Seg::Line { a, b }
}

/// One shape per segment (as a DXF of separate `LINE`s).
fn loose(segs: Vec<Seg>) -> Drawing {
    let mut d = Drawing::default();
    d.layer("0");
    for s in segs {
        d.shapes.push(Shape {
            contours: vec![Contour {
                segs: vec![s],
                closed: false,
            }],
            ..Default::default()
        });
    }
    d
}

#[test]
fn separate_lines_a_hair_apart_become_one_closed_loop() {
    let e = 0.004;
    let d = loose(vec![
        line(v(0.0, 0.0), v(10.0, 0.0)),
        line(v(10.0 + e, 0.0), v(10.0, 5.0)),
        line(v(10.0, 5.0 + e), v(0.0, 5.0)),
        line(v(0.0, 5.0), v(0.0, e)),
    ]);
    let h = heal(&d, &HealOptions::default());
    assert_eq!(h.curves.len(), 4);
    assert_eq!(h.nodes.len(), 4);
    assert_eq!(h.stats.open_ends, 0);
    assert_eq!(h.stats.closed_loops, 1);
    assert_eq!(h.stats.gaps_closed, 3);
    assert!((h.stats.largest_gap_closed - e).abs() < 1e-12);
    assert!(h.issues.is_empty(), "{:?}", h.issues);
}

#[test]
fn a_gap_too_wide_to_join_is_reported_with_its_size_and_place() {
    let d = loose(vec![
        line(v(0.0, 0.0), v(10.0, 0.0)),
        line(v(10.0, 0.0), v(10.0, 5.0)),
        line(v(10.0, 5.0), v(0.0, 5.0)),
        line(v(0.0, 5.0), v(0.0, 0.3)),
    ]);
    let h = heal(&d, &HealOptions::default());
    assert_eq!(h.stats.open_ends, 2);
    assert_eq!(h.stats.closed_loops, 0);
    let gaps: Vec<_> = h
        .issues
        .iter()
        .filter_map(|i| match i.kind {
            IssueKind::Gap { size } => Some((size, i.at)),
            _ => None,
        })
        .collect();
    assert_eq!(gaps.len(), 1, "{:?}", h.issues);
    assert!((gaps[0].0 - 0.3).abs() < 1e-12);
    assert!(gaps[0].1.distance(v(0.0, 0.15)) < 1e-12);
    // Healing again with a tolerance above the gap closes it.
    let h = heal(
        &d,
        &HealOptions {
            join_tolerance: 0.31,
            ..Default::default()
        },
    );
    assert_eq!(h.stats.open_ends, 0);
    assert_eq!(h.stats.closed_loops, 1);
}

#[test]
fn a_shape_drawn_twice_is_kept_once() {
    let rect = |d: f64| {
        vec![
            line(v(0.0, 0.0), v(10.0, 0.0)),
            line(v(10.0, 0.0), v(10.0, 5.0 + d)),
            line(v(10.0, 5.0 + d), v(0.0, 5.0)),
            line(v(0.0, 5.0), v(0.0, 0.0)),
        ]
    };
    let mut segs = rect(0.0);
    // The outline again, run the other way, a hair off.
    segs.extend(rect(0.001).into_iter().map(|s| s.reversed()));
    let h = heal(&loose(segs), &HealOptions::default());
    assert_eq!(h.curves.len(), 4);
    assert_eq!(h.stats.duplicates_removed, 4);
    assert_eq!(h.stats.closed_loops, 1);
}

#[test]
fn crossings_and_branches_are_found() {
    let d = loose(vec![
        line(v(0.0, 0.0), v(10.0, 10.0)),
        line(v(0.0, 10.0), v(10.0, 0.0)),
        // Three lines from one point.
        line(v(20.0, 0.0), v(25.0, 0.0)),
        line(v(20.0, 0.0), v(20.0, 5.0)),
        line(v(20.0, 0.0), v(15.0, -5.0)),
    ]);
    let h = heal(&d, &HealOptions::default());
    let crossing: Vec<_> = h
        .issues
        .iter()
        .filter(|i| i.kind == IssueKind::Crossing)
        .collect();
    assert_eq!(crossing.len(), 1, "{:?}", h.issues);
    assert!(crossing[0].at.distance(v(5.0, 5.0)) < 1e-9);
    assert_eq!(h.stats.branches, 1);
    assert!(
        h.issues
            .iter()
            .any(|i| i.kind == IssueKind::Branch { ends: 3 } && i.at == v(20.0, 0.0))
    );
}

#[test]
fn closed_curves_tiny_pieces_and_closing_flags() {
    let mut d = Drawing::default();
    d.layer("0");
    d.shapes.push(Shape {
        contours: vec![
            // A full circle is a loop on its own.
            Contour {
                segs: vec![Seg::circle(v(0.0, 0.0), 3.0)],
                closed: true,
            },
            // A closed triangle whose closing side the file leaves implied,
            // with a zero-length piece in it.
            Contour {
                segs: vec![
                    line(v(10.0, 0.0), v(14.0, 0.0)),
                    line(v(14.0, 0.0), v(14.0, 0.0)),
                    line(v(14.0, 0.0), v(12.0, 3.0)),
                ],
                closed: true,
            },
        ],
        ..Default::default()
    });
    let h = heal(&d, &HealOptions::default());
    assert_eq!(h.stats.degenerate_removed, 1);
    assert_eq!(h.curves.len(), 4, "circle + three sides");
    assert_eq!(h.stats.closed_loops, 2);
    assert_eq!(h.stats.open_ends, 0);
    let circle = h.curves.iter().find(|c| c.seg.is_full_ellipse()).unwrap();
    assert_eq!(circle.start, circle.end);
}

#[test]
fn hidden_layers_and_layer_choice() {
    let mut d = loose(vec![line(v(0.0, 0.0), v(1.0, 0.0))]);
    let hidden = d.layer("Hidden");
    d.layers[hidden].visible = false;
    d.shapes.push(Shape {
        contours: vec![Contour {
            segs: vec![line(v(0.0, 2.0), v(1.0, 2.0))],
            closed: false,
        }],
        layer: hidden,
        ..Default::default()
    });
    assert_eq!(heal(&d, &HealOptions::default()).curves.len(), 1);
    let only = HealOptions {
        layers: Some(vec![hidden]),
        ..Default::default()
    };
    let h = heal(&d, &only);
    assert_eq!(h.curves.len(), 1);
    assert_eq!(h.curves[0].shape, 1);
}
