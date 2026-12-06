use super::*;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn close(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-9
}

fn lk(field: FieldId, value: f64) -> Lock {
    Lock {
        field,
        value,
        text: format!("{value}"),
    }
}

fn rc(locks: &[Lock]) -> ResolveCtx<'_> {
    ResolveCtx {
        locks,
        ..Default::default()
    }
}

fn live(d: &Draft, id: FieldId) -> f64 {
    d.fields
        .iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("no {id:?} field"))
        .live
}

fn shoelace(p: &[Vec2]) -> f64 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let q = p[(i + 1) % p.len()];
        a += p[i].x * q.y - q.x * p[i].y;
    }
    a * 0.5
}

const ALL_TOOLS: &[SketchTool] = &[
    SketchTool::Select,
    SketchTool::Line(LineMode::TwoPoint),
    SketchTool::Rectangle(RectangleMode::TwoPoint),
    SketchTool::Rectangle(RectangleMode::ThreePoint),
    SketchTool::Rectangle(RectangleMode::Center),
    SketchTool::Circle(CircleMode::CenterDiameter),
    SketchTool::Circle(CircleMode::TwoPoint),
    SketchTool::Circle(CircleMode::ThreePoint),
    SketchTool::Circle(CircleMode::TwoTangent),
    SketchTool::Circle(CircleMode::ThreeTangent),
    SketchTool::Arc(ArcMode::ThreePoint),
    SketchTool::Arc(ArcMode::CenterPoint),
    SketchTool::Arc(ArcMode::Tangent),
    SketchTool::Spline(SplineMode::FitPoint),
    SketchTool::Point,
    SketchTool::Polygon(PolygonMode::Inscribed),
    SketchTool::Polygon(PolygonMode::Circumscribed),
    SketchTool::Polygon(PolygonMode::Edge),
    SketchTool::Slot(SlotMode::CenterToCenter),
    SketchTool::Slot(SlotMode::Overall),
    SketchTool::Slot(SlotMode::CenterPoint),
    SketchTool::Slot(SlotMode::ThreePointArc),
    SketchTool::Slot(SlotMode::CenterPointArc),
    SketchTool::Ellipse,
    SketchTool::Dimension,
    SketchTool::Fillet,
    SketchTool::Trim,
    SketchTool::Extend,
    SketchTool::Break,
    SketchTool::Offset,
    SketchTool::Mirror,
    SketchTool::RectangularPattern,
    SketchTool::CircularPattern,
    SketchTool::Chamfer,
    SketchTool::Scale,
    SketchTool::Move,
    SketchTool::Project(ProjectMode::Project),
    SketchTool::Project(ProjectMode::Intersect),
    SketchTool::Project(ProjectMode::Include),
];

#[test]
fn the_projection_tools_are_described() {
    for (t, name, cmd, key) in [
        (ProjectMode::Project, "Project", "sketch.project", "P"),
        (ProjectMode::Intersect, "Intersect", "sketch.intersect", ""),
        (
            ProjectMode::Include,
            "Include 3D Geometry",
            "sketch.include",
            "",
        ),
    ] {
        let t = SketchTool::Project(t);
        assert_eq!(t.name(), name);
        assert_eq!(t.command(), Some((cmd, None)));
        assert_eq!(SketchTool::from_command(cmd), Some(t));
        assert_eq!(t.shortcut(), key);
        assert!(t.is_wired(), "{t:?}");
        // They pick model geometry, not points in the plane or curves of
        // the sketch.
        assert!(!t.is_drawing() && !t.picks_curves() && !t.is_modify());
        assert!(t.same_family(SketchTool::Project(ProjectMode::default())));
    }
    // Point has no key.
    assert_eq!(SketchTool::Point.shortcut(), "");
}

#[test]
fn tool_metadata_is_consistent() {
    for t in ALL_TOOLS {
        assert!(!t.steps().is_empty(), "{t:?}");
        assert!(!t.hint().is_empty());
        assert!(!t.name().is_empty());
        // Out-of-range stages fall back to the last hint.
        assert_eq!(t.stage_hint(99), *t.steps().last().unwrap());
        if let Some(n) = t.clicks_needed() {
            assert!(n >= 1);
        }
    }
    // Families.
    let c = SketchTool::Circle(CircleMode::ThreePoint);
    assert!(c.same_family(SketchTool::Circle(CircleMode::TwoPoint)));
    assert!(!c.same_family(SketchTool::Arc(ArcMode::ThreePoint)));
    assert_eq!(c.family(), SketchTool::Circle(CircleMode::CenterDiameter));
    assert_eq!(
        SketchTool::Line(LineMode::TwoPoint).family(),
        SketchTool::Line(LineMode::TwoPoint)
    );
    // Every mode button selects a tool of its family.
    for t in ALL_TOOLS {
        for m in t.modes() {
            assert!(m.tool.same_family(*t));
            assert!(!m.label.is_empty() && !m.tip.is_empty());
            assert_eq!(m.wired, m.tool.is_wired(), "{:?}", m.tool);
        }
    }
    assert_eq!(
        SketchTool::Rectangle(RectangleMode::default())
            .modes()
            .len(),
        3
    );
    assert_eq!(SketchTool::Circle(CircleMode::default()).modes().len(), 5);
    assert_eq!(SketchTool::Slot(SlotMode::default()).modes().len(), 5);
    assert_eq!(SketchTool::Line(LineMode::default()).modes().len(), 2);
    assert_eq!(SketchTool::Spline(SplineMode::default()).modes().len(), 2);
    assert!(SketchTool::Point.modes().is_empty());
}

#[test]
fn commands_map_to_tools_and_back() {
    assert_eq!(
        SketchTool::from_command("sketch.circle"),
        Some(SketchTool::Circle(CircleMode::CenterDiameter))
    );
    assert_eq!(
        SketchTool::from_command("sketch.set_dimension"),
        Some(SketchTool::Dimension)
    );
    assert_eq!(
        SketchTool::from_command("sketch.trim"),
        Some(SketchTool::Trim)
    );
    assert_eq!(SketchTool::from_command("sketch.info"), None);
    assert_eq!(SketchTool::from_command("model.extrude"), None);
    // The command a tool maps to selects a tool of the same family.
    for t in ALL_TOOLS {
        if let Some((cmd, _)) = t.command() {
            let back = SketchTool::from_command(cmd).expect(cmd);
            assert!(back.same_family(*t), "{t:?} -> {cmd} -> {back:?}");
        }
    }
    assert_eq!(
        SketchTool::Slot(SlotMode::ThreePointArc).command(),
        Some(("sketch.slot", Some("three_point_arc")))
    );
    assert_eq!(
        SketchTool::Rectangle(RectangleMode::Center).command(),
        Some(("sketch.rectangle", Some("center")))
    );
    assert_eq!(SketchTool::Select.command(), None);
}

#[test]
fn wired_flags_follow_the_command_registry() {
    // Every tool whose command is registered is wired, and the answer is the
    // registry's: a command that lands later turns its tool on by itself.
    for t in ALL_TOOLS {
        let expect = match t.command() {
            None => true,
            Some((name, _)) => cad_api::find_command(name).is_some(),
        };
        assert_eq!(t.is_wired(), expect, "{t:?}");
    }
    // The commands of the creation modes and of the first modify tools exist.
    for t in [
        SketchTool::Circle(CircleMode::TwoTangent),
        SketchTool::Circle(CircleMode::ThreeTangent),
        SketchTool::Arc(ArcMode::Tangent),
        SketchTool::Ellipse,
        SketchTool::Slot(SlotMode::ThreePointArc),
        SketchTool::Slot(SlotMode::CenterPointArc),
        SketchTool::Slot(SlotMode::Overall),
        SketchTool::Slot(SlotMode::CenterPoint),
        SketchTool::Rectangle(RectangleMode::Center),
        SketchTool::Rectangle(RectangleMode::ThreePoint),
        SketchTool::Circle(CircleMode::ThreePoint),
        SketchTool::Polygon(PolygonMode::Edge),
        SketchTool::Fillet,
        SketchTool::Trim,
        SketchTool::Extend,
        SketchTool::Break,
        SketchTool::Offset,
        SketchTool::Mirror,
        SketchTool::RectangularPattern,
        SketchTool::CircularPattern,
    ] {
        assert!(t.is_wired(), "{t:?}");
    }
    assert!(SketchTool::Select.is_wired() && SketchTool::Dimension.is_wired());
}

#[test]
fn the_new_modify_tools_are_described() {
    for (t, name, cmd) in [
        (SketchTool::Chamfer, "Chamfer", "sketch.chamfer"),
        (SketchTool::Scale, "Scale", "sketch.scale"),
        (SketchTool::Move, "Move/Copy", "sketch.move"),
    ] {
        assert_eq!(t.name(), name);
        assert_eq!(t.command(), Some((cmd, None)));
        assert_eq!(SketchTool::from_command(cmd), Some(t));
        assert!(t.is_modify() && t.picks_curves() && !t.is_drawing());
        assert!(!t.steps().is_empty());
    }
    // Which tools carry settings of their own.
    assert!(SketchTool::Chamfer.has_options());
    assert!(SketchTool::Offset.has_options());
    // Move/Copy keeps its settings in its dialog.
    assert!(!SketchTool::Move.has_options());
    assert!(!SketchTool::Fillet.has_options() && !SketchTool::Scale.has_options());
    assert!(!SketchTool::Line(LineMode::TwoPoint).has_options());
    // Classification.
    for t in [
        SketchTool::Fillet,
        SketchTool::Trim,
        SketchTool::Extend,
        SketchTool::Break,
        SketchTool::Offset,
        SketchTool::Mirror,
        SketchTool::RectangularPattern,
        SketchTool::CircularPattern,
    ] {
        assert!(
            t.is_modify() && t.picks_curves() && !t.is_drawing(),
            "{t:?}"
        );
    }
    assert!(!SketchTool::Circle(CircleMode::TwoTangent).is_modify());
    assert!(SketchTool::Circle(CircleMode::TwoTangent).is_tangent_circle());
    assert!(SketchTool::Circle(CircleMode::ThreeTangent).picks_curves());
    assert!(!SketchTool::Circle(CircleMode::ThreePoint).picks_curves());
}

#[test]
fn drawing_and_picking_classification() {
    assert!(SketchTool::Line(LineMode::TwoPoint).is_drawing());
    assert!(SketchTool::Rectangle(RectangleMode::Center).is_drawing());
    assert!(SketchTool::Arc(ArcMode::Tangent).is_drawing());
    assert!(!SketchTool::Select.is_drawing());
    assert!(!SketchTool::Dimension.is_drawing());
    assert!(!SketchTool::Circle(CircleMode::TwoTangent).is_drawing());
    assert!(SketchTool::Circle(CircleMode::TwoTangent).picks_curves());
    assert!(!SketchTool::Circle(CircleMode::TwoPoint).picks_curves());
    assert_eq!(SketchTool::Line(LineMode::TwoPoint).clicks_needed(), None);
    assert_eq!(
        SketchTool::Spline(SplineMode::FitPoint).clicks_needed(),
        None
    );
    assert_eq!(SketchTool::Point.clicks_needed(), Some(1));
    assert_eq!(
        SketchTool::Rectangle(RectangleMode::ThreePoint).clicks_needed(),
        Some(3)
    );
    assert_eq!(
        SketchTool::Slot(SlotMode::CenterPointArc).clicks_needed(),
        Some(4)
    );
}

#[test]
fn mode_memory_recalls_last_mode_per_family() {
    let mut m = ModeMemory::default();
    m.remember(SketchTool::Circle(CircleMode::ThreePoint));
    m.remember(SketchTool::Rectangle(RectangleMode::Center));
    m.remember(SketchTool::Line(LineMode::TwoPoint)); // ignored
    assert_eq!(
        m.recall(SketchTool::Circle(CircleMode::CenterDiameter)),
        SketchTool::Circle(CircleMode::ThreePoint)
    );
    assert_eq!(
        m.recall(SketchTool::Rectangle(RectangleMode::TwoPoint)),
        SketchTool::Rectangle(RectangleMode::Center)
    );
    assert_eq!(
        m.recall(SketchTool::Arc(ArcMode::ThreePoint)),
        SketchTool::Arc(ArcMode::ThreePoint)
    );
    assert_eq!(
        m.recall(SketchTool::Spline(SplineMode::FitPoint)),
        SketchTool::Spline(SplineMode::FitPoint)
    );
}

fn params() -> Parameters {
    let mut p = Parameters::new();
    p.set("width", "20 mm").unwrap();
    p.set("half", "width / 2").unwrap();
    p.set("tilt", "30 deg").unwrap();
    let (_, errors) = p.evaluate();
    assert!(errors.is_empty());
    p
}

#[test]
fn field_text_is_evaluated_with_units_and_parameters() {
    let p = params();
    assert_eq!(parse_field(FieldId::Length, "12.5", &p), Ok(12.5));
    assert_eq!(parse_field(FieldId::Length, " 3 ", &p), Ok(3.0));
    assert_eq!(parse_field(FieldId::Length, "-4", &p), Ok(-4.0));
    assert_eq!(parse_field(FieldId::Length, "", &p), Err(FieldError::Empty));
    assert_eq!(
        parse_field(FieldId::Length, "   ", &p),
        Err(FieldError::Empty)
    );
    let half = parse_field(FieldId::Length, "width/2", &p).unwrap();
    assert!((half - 10.0).abs() < 1e-12);
    let named = parse_field(FieldId::Length, "half", &p).unwrap();
    assert!((named - 10.0).abs() < 1e-12);
    let inch = parse_field(FieldId::Diameter, "1 in", &p).unwrap();
    assert!((inch - 25.4).abs() < 1e-12);
    let a = parse_field(FieldId::Angle, "45 deg", &p).unwrap();
    assert!((a - 45.0).abs() < 1e-9);
    let a = parse_field(FieldId::Angle, "tilt * 2", &p).unwrap();
    assert!((a - 60.0).abs() < 1e-9);
    let a = parse_field(FieldId::Sweep, "90", &p).unwrap();
    assert!((a - 90.0).abs() < 1e-12);
    let a = parse_field(FieldId::Angle, "2 rad", &p).unwrap();
    assert!((a - 2.0f64.to_degrees()).abs() < 1e-9);
    let a = parse_field(FieldId::Angle, "pi * 20", &p).unwrap();
    assert!((a - PI * 20.0).abs() < 1e-9);
}

#[test]
fn field_text_rejects_nonsense() {
    let p = params();
    for (id, t) in [
        (FieldId::Length, "abc"),
        (FieldId::Length, "0"),
        (FieldId::Length, "45 deg"),
        (FieldId::Angle, "5 mm"),
        (FieldId::Width, "1/0"),
        (FieldId::Sides, "2"),
        (FieldId::Sides, "100"),
        (FieldId::Sweep, "0"),
        (FieldId::Sweep, "360"),
        (FieldId::Length, "5 +"),
    ] {
        assert!(
            matches!(parse_field(id, t, &p), Err(FieldError::Invalid(_))),
            "{id:?} {t:?}: {:?}",
            parse_field(id, t, &p)
        );
    }
    assert_eq!(parse_field(FieldId::Sides, "6.4", &p), Ok(6.0));
    // The angle field accepts zero.
    assert_eq!(parse_field(FieldId::Angle, "0", &p), Ok(0.0));
}

#[test]
fn lock_becomes_a_constraint_value() {
    let numeric = Lock {
        field: FieldId::Length,
        value: -12.5,
        text: " -12.5 ".into(),
    };
    // Sizes are unsigned in dimension constraints.
    assert_eq!(numeric.constraint_value(), json!(12.5));
    let angle = Lock {
        field: FieldId::Angle,
        value: -30.0,
        text: "-30".into(),
    };
    assert_eq!(angle.constraint_value(), json!(-30.0));
    let expr = Lock {
        field: FieldId::Length,
        value: 10.0,
        text: " width/2 ".into(),
    };
    assert_eq!(expr.constraint_value(), json!("width/2"));
    assert_eq!(expr.operand(), "(width/2)");
    assert_eq!(numeric.operand(), "12.5");
    assert_eq!(lock_value(&[numeric, angle], FieldId::Angle), Some(-30.0));
    assert_eq!(lock_value(&[], FieldId::Angle), None);
}

#[test]
fn values_are_formatted_for_the_boxes() {
    assert_eq!(format_value(FieldUnit::Length, 12.5), "12.5");
    assert_eq!(format_value(FieldUnit::Length, 12.0), "12");
    assert_eq!(format_value(FieldUnit::Length, -0.00001), "0");
    assert_eq!(format_value(FieldUnit::Angle, 33.333_333), "33.3333");
    assert_eq!(format_value(FieldUnit::Count, 6.0), "6");
}

#[test]
fn line_follows_the_cursor_and_locks() {
    let s = v(10.0, 5.0);
    let c = v(40.0, 45.0);
    let d = resolve(SketchTool::Line(LineMode::TwoPoint), &[s], c, &rc(&[]));
    assert_eq!(d.end, c);
    assert!(d.complete);
    assert_eq!(d.spec, Some(Spec::Line { a: s, b: c }));
    assert!((live(&d, FieldId::Length) - 50.0).abs() < 1e-9);
    assert!((live(&d, FieldId::Angle) - 53.130_102_354_156).abs() < 1e-9);
    assert_eq!(d.solid, vec![Shape::Line(vec![s, c])]);
    // Length lock keeps the direction.
    let d = resolve(
        SketchTool::Line(LineMode::TwoPoint),
        &[s],
        c,
        &rc(&[lk(FieldId::Length, 25.0)]),
    );
    assert!(close(d.end, s + v(30.0, 40.0) / 50.0 * 25.0));
    assert!((live(&d, FieldId::Length) - 25.0).abs() < 1e-9);
    // Angle lock projects the cursor onto the ray.
    let d = resolve(
        SketchTool::Line(LineMode::TwoPoint),
        &[s],
        c,
        &rc(&[lk(FieldId::Angle, 0.0)]),
    );
    assert!(close(d.end, v(40.0, 5.0)));
    let d = resolve(
        SketchTool::Line(LineMode::TwoPoint),
        &[s],
        c,
        &rc(&[lk(FieldId::Angle, 90.0)]),
    );
    assert!(close(d.end, v(10.0, 45.0)));
    // Both locked: independent of the cursor.
    let both = [lk(FieldId::Length, 10.0), lk(FieldId::Angle, 90.0)];
    for cursor in [c, v(-5.0, -5.0), s] {
        let d = resolve(
            SketchTool::Line(LineMode::TwoPoint),
            &[s],
            cursor,
            &rc(&both),
        );
        assert!(close(d.end, v(10.0, 15.0)));
        assert_eq!(d.spec, Some(Spec::Line { a: s, b: d.end }));
    }
    // Behind an angle-locked ray the line collapses.
    let d = resolve(
        SketchTool::Line(LineMode::TwoPoint),
        &[s],
        v(-20.0, 5.0),
        &rc(&[lk(FieldId::Angle, 0.0)]),
    );
    assert!(d.spec.is_none());
    // Before the first click there is nothing to show.
    let d = resolve(SketchTool::Line(LineMode::TwoPoint), &[], c, &rc(&[]));
    assert!(d.spec.is_none() && d.solid.is_empty() && d.fields.is_empty());
    assert_eq!(d.end, c);
    // Zero-length segments are not created.
    let d = resolve(SketchTool::Line(LineMode::TwoPoint), &[s], s, &rc(&[]));
    assert!(d.spec.is_none());
}

#[test]
fn two_point_rectangle() {
    let t = SketchTool::Rectangle(RectangleMode::TwoPoint);
    let a = v(0.0, 0.0);
    let d = resolve(t, &[a], v(30.0, -20.0), &rc(&[]));
    assert_eq!(d.end, v(30.0, -20.0));
    assert_eq!(
        d.spec,
        Some(Spec::Rect {
            a,
            b: v(30.0, -20.0)
        })
    );
    assert!((live(&d, FieldId::Width) - 30.0).abs() < 1e-12);
    assert!((live(&d, FieldId::Height) - 20.0).abs() < 1e-12);
    // Locks keep the quadrant of the cursor.
    let locks = [lk(FieldId::Width, 50.0)];
    let d = resolve(t, &[a], v(30.0, -20.0), &rc(&locks));
    assert!(close(d.end, v(50.0, -20.0)));
    let locks = [lk(FieldId::Width, 50.0), lk(FieldId::Height, 10.0)];
    let d = resolve(t, &[a], v(-3.0, -2.0), &rc(&locks));
    assert!(close(d.end, v(-50.0, -10.0)));
    // A negative lock flips to the other side of the cursor.
    let locks = [lk(FieldId::Width, -50.0)];
    let d = resolve(t, &[a], v(3.0, 2.0), &rc(&locks));
    assert!(close(d.end, v(-50.0, 2.0)));
    // Degenerate rectangles are not created.
    let d = resolve(t, &[a], v(0.0, 9.0), &rc(&[]));
    assert!(d.spec.is_none());
    assert!(d.complete);
}

#[test]
fn center_rectangle() {
    let c = v(10.0, 10.0);
    let t = SketchTool::Rectangle(RectangleMode::Center);
    let d = resolve(t, &[c], v(15.0, 18.0), &rc(&[]));
    assert_eq!(
        d.spec,
        Some(Spec::CenterRect {
            center: c,
            corner: v(15.0, 18.0)
        })
    );
    assert!((live(&d, FieldId::Width) - 10.0).abs() < 1e-12);
    assert!((live(&d, FieldId::Height) - 16.0).abs() < 1e-12);
    let locks = [lk(FieldId::Width, 40.0)];
    let d = resolve(t, &[c], v(15.0, 18.0), &rc(&locks));
    assert!(close(d.end, v(30.0, 18.0)));
    assert!((live(&d, FieldId::Width) - 40.0).abs() < 1e-12);
    // The outline is symmetric about the centre.
    let Shape::Loop(p) = &d.solid[0] else {
        panic!("expected a loop")
    };
    let mid = p.iter().fold(Vec2::ZERO, |a, q| a + *q) / 4.0;
    assert!(close(mid, c));
}

#[test]
fn three_point_rectangle() {
    let t = SketchTool::Rectangle(RectangleMode::ThreePoint);
    let a = v(0.0, 0.0);
    // First edge: length and angle.
    let d = resolve(t, &[a], v(10.0, 10.0), &rc(&[]));
    assert!(!d.complete && d.spec.is_none());
    assert!((live(&d, FieldId::Width) - 200f64.sqrt()).abs() < 1e-9);
    assert!((live(&d, FieldId::Angle) - 45.0).abs() < 1e-9);
    // Second stage.
    let b = v(10.0, 0.0);
    let d = resolve(t, &[a, b], v(5.0, 7.0), &rc(&[]));
    assert!(d.complete);
    assert_eq!(
        d.spec,
        Some(Spec::Quad {
            p: [a, b, v(10.0, 7.0), v(0.0, 7.0)]
        })
    );
    assert!((live(&d, FieldId::Height) - 7.0).abs() < 1e-12);
    // Other side of the edge.
    let d = resolve(t, &[a, b], v(5.0, -3.0), &rc(&[]));
    assert_eq!(
        d.spec,
        Some(Spec::Quad {
            p: [a, b, v(10.0, -3.0), v(0.0, -3.0)]
        })
    );
    // Locked height keeps the side.
    let d = resolve(t, &[a, b], v(5.0, -3.0), &rc(&[lk(FieldId::Height, 4.0)]));
    assert!(matches!(&d.spec, Some(Spec::Quad { p }) if close(p[2], v(10.0, -4.0))));
    // A rotated edge gives a rotated rectangle with right angles.
    let b = v(6.0, 8.0);
    let d = resolve(t, &[a, b], v(0.0, 10.0), &rc(&[]));
    let Some(Spec::Quad { p }) = d.spec else {
        panic!("no quad")
    };
    for i in 0..4 {
        let e1 = p[(i + 1) % 4] - p[i];
        let e2 = p[(i + 2) % 4] - p[(i + 1) % 4];
        assert!(e1.dot(e2).abs() < 1e-9);
    }
}

#[test]
fn circles() {
    // Centre-diameter.
    let c = v(0.0, 0.0);
    let t = SketchTool::Circle(CircleMode::CenterDiameter);
    let d = resolve(t, &[c], v(3.0, 4.0), &rc(&[]));
    assert_eq!(
        d.spec,
        Some(Spec::Circle {
            center: c,
            radius: 5.0
        })
    );
    assert_eq!(d.end, v(3.0, 4.0));
    assert!((live(&d, FieldId::Diameter) - 10.0).abs() < 1e-12);
    let d = resolve(t, &[c], v(3.0, 4.0), &rc(&[lk(FieldId::Diameter, 8.0)]));
    assert!(close(d.end, v(2.4, 3.2)));
    assert_eq!(
        d.spec,
        Some(Spec::Circle {
            center: c,
            radius: 4.0
        })
    );
    assert!(resolve(t, &[c], c, &rc(&[])).spec.is_none());
    // Two-point.
    let t = SketchTool::Circle(CircleMode::TwoPoint);
    let a = v(0.0, 0.0);
    let d = resolve(t, &[a], v(6.0, 8.0), &rc(&[]));
    assert_eq!(
        d.spec,
        Some(Spec::CircleThrough {
            through: vec![a, v(6.0, 8.0)],
            center: v(3.0, 4.0),
            radius: 5.0
        })
    );
    let d = resolve(t, &[a], v(6.0, 8.0), &rc(&[lk(FieldId::Diameter, 20.0)]));
    let Some(Spec::CircleThrough {
        through,
        center,
        radius,
    }) = d.spec
    else {
        panic!("no circle")
    };
    assert!(close(center, v(6.0, 8.0)) && (radius - 10.0).abs() < 1e-9);
    assert!(close(through[1], v(12.0, 16.0)));
    // Three-point.
    let t = SketchTool::Circle(CircleMode::ThreePoint);
    let d = resolve(t, &[v(1.0, 0.0)], v(0.0, 1.0), &rc(&[]));
    assert!(d.spec.is_none() && !d.aux.is_empty() && !d.complete);
    let d = resolve(t, &[v(1.0, 0.0), v(0.0, 1.0)], v(-1.0, 0.0), &rc(&[]));
    let Some(Spec::CircleThrough { center, radius, .. }) = d.spec else {
        panic!("no circle")
    };
    assert!(close(center, Vec2::ZERO) && (radius - 1.0).abs() < 1e-9);
    assert!((live(&d, FieldId::Diameter) - 2.0).abs() < 1e-9);
    // Locked diameter: still through the two points, on the cursor's side.
    let d = resolve(
        t,
        &[v(1.0, 0.0), v(0.0, 1.0)],
        v(-1.0, 0.0),
        &rc(&[lk(FieldId::Diameter, 4.0)]),
    );
    let Some(Spec::CircleThrough { center, radius, .. }) = d.spec else {
        panic!("no circle")
    };
    assert!((radius - 2.0).abs() < 1e-9);
    assert!((center.distance(v(1.0, 0.0)) - 2.0).abs() < 1e-9);
    assert!((center.distance(v(0.0, 1.0)) - 2.0).abs() < 1e-9);
    assert!(center.x < 0.0 && center.y < 0.0);
    // Collinear points have no circle.
    let d = resolve(t, &[v(0.0, 0.0), v(1.0, 0.0)], v(2.0, 0.0), &rc(&[]));
    assert!(d.spec.is_none());
    // A diameter smaller than the chord is clamped to the chord.
    let (c, r) = circle_through_two(v(0.0, 0.0), v(4.0, 0.0), 1.0, v(2.0, 5.0)).unwrap();
    assert!(close(c, v(2.0, 0.0)) && (r - 2.0).abs() < 1e-12);
}

#[test]
fn three_point_arc() {
    let t = SketchTool::Arc(ArcMode::ThreePoint);
    let (a, b) = (v(0.0, 0.0), v(2.0, 0.0));
    let d = resolve(t, &[a], v(1.0, 1.0), &rc(&[]));
    assert!(d.spec.is_none() && !d.complete);
    let d = resolve(t, &[a, b], v(1.0, 1.0), &rc(&[]));
    assert_eq!(
        d.spec,
        Some(Spec::Arc3 {
            start: a,
            mid: v(1.0, 1.0),
            end: b
        })
    );
    assert!((live(&d, FieldId::Radius) - 1.0).abs() < 1e-9);
    let Shape::Arc {
        center,
        radius,
        start,
        sweep,
    } = d.solid[0].clone()
    else {
        panic!("no arc")
    };
    assert!(close(center, v(1.0, 0.0)) && (radius - 1.0).abs() < 1e-9);
    // Clockwise from (0,0) over the top to (2,0).
    assert!((start - PI).abs() < 1e-9 && (sweep + PI).abs() < 1e-9);
    // Locked radius: the arc bulges towards the cursor with radius 2.
    let d = resolve(t, &[a, b], v(1.0, 1.0), &rc(&[lk(FieldId::Radius, 2.0)]));
    let Some(Spec::Arc3 { mid, .. }) = d.spec else {
        panic!("no arc")
    };
    assert!(close(mid, v(1.0, 2.0 - 3f64.sqrt())), "{mid:?}");
    assert!((live(&d, FieldId::Radius) - 2.0).abs() < 1e-9);
    // Below the chord the arc flips.
    let d = resolve(t, &[a, b], v(1.0, -1.0), &rc(&[lk(FieldId::Radius, 2.0)]));
    let Some(Spec::Arc3 { mid, .. }) = d.spec else {
        panic!("no arc")
    };
    assert!(close(mid, v(1.0, 3f64.sqrt() - 2.0)), "{mid:?}");
    // Collinear: only the chord.
    let d = resolve(t, &[a, b], v(1.0, 0.0), &rc(&[]));
    assert!(d.spec.is_none());
}

#[test]
fn sweep_continuity() {
    assert!((pick_sweep(1.0, 0.0) - 1.0).abs() < 1e-12);
    // Just past half a turn from rest goes clockwise.
    assert!((pick_sweep(4.0, 0.0) - (4.0 - TAU)).abs() < 1e-12);
    // Once past 180 degrees counter-clockwise it stays on that branch.
    assert!((pick_sweep(4.0, 3.0) - 4.0).abs() < 1e-12);
    assert!((pick_sweep(5.5, 4.0) - 5.5).abs() < 1e-12);
    // Crossing the start ray after a full turn wraps to zero.
    assert!((pick_sweep(0.05, 6.2) - 0.05).abs() < 1e-12);
    // Clockwise continuity.
    assert!((pick_sweep(5.0, -2.0) - (5.0 - TAU)).abs() < 1e-12);
}

#[test]
fn center_point_arc() {
    let t = SketchTool::Arc(ArcMode::CenterPoint);
    let c = v(0.0, 0.0);
    let d = resolve(t, &[c], v(3.0, 4.0), &rc(&[]));
    assert!(d.spec.is_none() && !d.complete);
    assert_eq!(d.end, v(3.0, 4.0));
    assert!((live(&d, FieldId::Radius) - 5.0).abs() < 1e-12);
    let d = resolve(t, &[c], v(3.0, 4.0), &rc(&[lk(FieldId::Radius, 10.0)]));
    assert!(close(d.end, v(6.0, 8.0)));
    // Second stage: counter-clockwise quarter.
    let s = v(5.0, 0.0);
    let d = resolve(t, &[c, s], v(0.0, 5.0), &rc(&[]));
    assert!(d.complete);
    assert!((d.sweep.unwrap() - PI / 2.0).abs() < 1e-9);
    assert!((live(&d, FieldId::Sweep) - 90.0).abs() < 1e-9);
    assert!(matches!(
        d.spec,
        Some(Spec::ArcCenter { ccw: true, end, .. }) if close(end, v(0.0, 5.0))
    ));
    // Below the start ray: clockwise from rest, continuing past it.
    let d = resolve(t, &[c, s], v(0.0, -5.0), &rc(&[]));
    assert!((d.sweep.unwrap() + PI / 2.0).abs() < 1e-9);
    assert!(matches!(d.spec, Some(Spec::ArcCenter { ccw: false, .. })));
    let ctx = ResolveCtx {
        sweep_prev: 4.0,
        ..Default::default()
    };
    let d = resolve(t, &[c, s], v(0.0, -5.0), &ctx);
    assert!((d.sweep.unwrap() - 1.5 * PI).abs() < 1e-9);
    // Locked sweep keeps the direction.
    let d = resolve(t, &[c, s], v(0.0, 5.0), &rc(&[lk(FieldId::Sweep, 180.0)]));
    assert!(matches!(
        d.spec,
        Some(Spec::ArcCenter { ccw: true, end, .. }) if close(end, v(-5.0, 0.0))
    ));
    let d = resolve(t, &[c, s], v(0.0, 5.0), &rc(&[lk(FieldId::Sweep, -90.0)]));
    assert!(matches!(
        d.spec,
        Some(Spec::ArcCenter { ccw: false, end, .. }) if close(end, v(0.0, -5.0))
    ));
}

#[test]
fn tangent_arc_geometry() {
    // Quarter circle left turn.
    let (c, rho, sweep) = tangent_arc(v(0.0, 0.0), v(1.0, 0.0), v(3.0, 3.0)).unwrap();
    assert!(close(c, v(0.0, 3.0)) && (rho - 3.0).abs() < 1e-12);
    assert!((sweep - PI / 2.0).abs() < 1e-12);
    // Right turn.
    let (c, rho, sweep) = tangent_arc(v(0.0, 0.0), v(1.0, 0.0), v(3.0, -3.0)).unwrap();
    assert!(close(c, v(0.0, -3.0)) && (rho + 3.0).abs() < 1e-12);
    assert!((sweep + PI / 2.0).abs() < 1e-12);
    // Straight ahead and coincident points have no arc.
    assert!(tangent_arc(v(0.0, 0.0), v(1.0, 0.0), v(5.0, 0.0)).is_none());
    assert!(tangent_arc(v(0.0, 0.0), v(1.0, 0.0), v(0.0, 0.0)).is_none());
    assert!(tangent_arc(v(0.0, 0.0), Vec2::ZERO, v(1.0, 1.0)).is_none());
    // Through the tool.
    let ctx = ResolveCtx {
        tangent: Some(v(1.0, 0.0)),
        ..Default::default()
    };
    let d = resolve(
        SketchTool::Arc(ArcMode::Tangent),
        &[v(0.0, 0.0)],
        v(3.0, 3.0),
        &ctx,
    );
    assert!(d.complete);
    assert!(matches!(d.spec, Some(Spec::TangentArc { .. })));
    // Without a tangent nothing is previewed.
    let d = resolve(
        SketchTool::Arc(ArcMode::Tangent),
        &[v(0.0, 0.0)],
        v(3.0, 3.0),
        &rc(&[]),
    );
    assert!(d.spec.is_none() && d.solid.is_empty());
}

#[test]
fn polygons() {
    let c = v(0.0, 0.0);
    let inscribed = SketchTool::Polygon(PolygonMode::Inscribed);
    let ctx = ResolveCtx {
        sides: 6,
        ..Default::default()
    };
    let d = resolve(inscribed, &[c], v(10.0, 0.0), &ctx);
    assert!(d.complete);
    let Some(Spec::Polygon {
        radius,
        sides,
        rotation_deg,
        kind,
        ..
    }) = d.spec
    else {
        panic!("no polygon")
    };
    assert!((radius - 10.0).abs() < 1e-9 && sides == 6 && rotation_deg.abs() < 1e-9);
    assert_eq!(kind, PolygonKind::Inscribed);
    let Shape::Loop(pts) = &d.solid[0] else {
        panic!("no loop")
    };
    assert_eq!(pts.len(), 6);
    assert!(close(pts[0], v(10.0, 0.0)));
    assert!((live(&d, FieldId::Sides) - 6.0).abs() < 1e-12);
    assert!((live(&d, FieldId::Radius) - 10.0).abs() < 1e-12);
    // Circumscribed: the cursor is the middle of an edge.
    let circ = SketchTool::Polygon(PolygonMode::Circumscribed);
    let d = resolve(circ, &[c], v(10.0, 0.0), &ctx);
    let Shape::Loop(pts) = &d.solid[0] else {
        panic!("no loop")
    };
    let mid = (pts[0] + pts[1]) * 0.5;
    assert!(close(mid, v(10.0, 0.0)), "{mid:?}");
    let Some(Spec::Polygon { radius, kind, .. }) = d.spec else {
        panic!("no polygon")
    };
    assert!((radius - 10.0 / (PI / 6.0).cos()).abs() < 1e-9);
    assert_eq!(kind, PolygonKind::Circumscribed);
    // Locked radius.
    let locks = [lk(FieldId::Radius, 20.0)];
    let with_lock = ResolveCtx {
        locks: &locks,
        ..ctx
    };
    let d = resolve(inscribed, &[c], v(1.0, 1.0), &with_lock);
    assert!(close(d.end, polar(PI / 4.0) * 20.0));
    // Side count is clamped.
    let few = ResolveCtx { sides: 1, ..ctx };
    let d = resolve(inscribed, &[c], v(10.0, 0.0), &few);
    assert!(matches!(d.spec, Some(Spec::Polygon { sides: 3, .. })));
}

#[test]
fn edge_polygon_lies_on_the_side_of_the_cursor() {
    let t = SketchTool::Polygon(PolygonMode::Edge);
    let ctx = ResolveCtx {
        sides: 4,
        ..Default::default()
    };
    // The second click places the end of the edge: no polygon yet.
    let d = resolve(t, &[v(0.0, 0.0)], v(10.0, 0.0), &ctx);
    assert!(!d.complete && d.spec.is_none());
    assert!(close(d.end, v(10.0, 0.0)));
    assert!((live(&d, FieldId::Length) - 10.0).abs() < 1e-12);
    let ids: Vec<FieldId> = d.fields.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![FieldId::Length, FieldId::Angle, FieldId::Sides]);
    // The third picks the side: the left of the edge, ...
    let d = resolve(t, &[v(0.0, 0.0), v(10.0, 0.0)], v(4.0, 3.0), &ctx);
    assert!(d.complete);
    let Some(Spec::Polygon {
        center,
        radius,
        sides,
        rotation_deg,
        kind,
    }) = d.spec
    else {
        panic!("no polygon")
    };
    assert!(close(center, v(5.0, 5.0)) && sides == 4);
    assert_eq!(
        kind,
        PolygonKind::Edge {
            a: v(0.0, 0.0),
            b: v(10.0, 0.0),
            right: false
        }
    );
    assert!((radius - 50f64.sqrt()).abs() < 1e-9);
    assert!((rotation_deg + 135.0).abs() < 1e-9);
    let pts = polygon_vertices(center, radius, sides, rotation_deg.to_radians());
    assert!(close(pts[0], v(0.0, 0.0)) && close(pts[1], v(10.0, 0.0)));
    assert!(close(pts[2], v(10.0, 10.0)) && close(pts[3], v(0.0, 10.0)));
    assert_eq!(
        d.fields.iter().map(|f| f.id).collect::<Vec<_>>(),
        vec![FieldId::Sides]
    );
    // ... or the right of it.
    let d = resolve(t, &[v(0.0, 0.0), v(10.0, 0.0)], v(4.0, -3.0), &ctx);
    let Some(Spec::Polygon { center, kind, .. }) = d.spec else {
        panic!("no polygon")
    };
    assert!(close(center, v(5.0, -5.0)), "{center:?}");
    assert!(matches!(kind, PolygonKind::Edge { right: true, .. }));
    // Locked length and angle place the end of the edge.
    let locks = [lk(FieldId::Length, 4.0), lk(FieldId::Angle, 90.0)];
    let locked = ResolveCtx {
        locks: &locks,
        ..ctx
    };
    let d = resolve(t, &[v(0.0, 0.0)], v(10.0, 0.0), &locked);
    assert!(close(d.end, v(0.0, 4.0)));
    let d = resolve(t, &[v(0.0, 0.0), v(0.0, 4.0)], v(-3.0, 1.0), &locked);
    assert!(matches!(d.spec, Some(Spec::Polygon { center, .. }) if close(center, v(-2.0, 2.0))));
    // A hexagon's edge equals its circumradius.
    let hex = ResolveCtx {
        sides: 6,
        ..Default::default()
    };
    let d = resolve(t, &[v(0.0, 0.0), v(7.0, 0.0)], v(3.0, 2.0), &hex);
    assert!(matches!(d.spec, Some(Spec::Polygon { radius, .. }) if (radius - 7.0).abs() < 1e-9));
}

#[test]
fn straight_slots() {
    let ccs = SketchTool::Slot(SlotMode::CenterToCenter);
    let (a, b) = (v(0.0, 0.0), v(10.0, 0.0));
    let d = resolve(ccs, &[a], b, &rc(&[]));
    assert!(!d.complete && d.spec.is_none());
    assert!((live(&d, FieldId::Length) - 10.0).abs() < 1e-12);
    let d = resolve(ccs, &[a, b], v(5.0, 2.0), &rc(&[]));
    assert!(d.complete);
    assert_eq!(
        d.spec,
        Some(Spec::Slot {
            a,
            b,
            width: 4.0,
            kind: SlotKind::CenterToCenter
        })
    );
    assert!((live(&d, FieldId::Width) - 4.0).abs() < 1e-12);
    let Shape::Loop(outline) = &d.solid[0] else {
        panic!("no loop")
    };
    let area = shoelace(outline);
    assert!((area - (40.0 + PI * 4.0)).abs() < 0.2, "area {area}");
    // The outline is a counter-clockwise loop.
    assert!(area > 0.0);
    // Locked width.
    let d = resolve(ccs, &[a, b], v(5.0, 2.0), &rc(&[lk(FieldId::Width, 6.0)]));
    assert!(matches!(d.spec, Some(Spec::Slot { width, .. }) if (width - 6.0).abs() < 1e-12));
    assert!(close(d.end, v(5.0, 3.0)));
    // Overall: the clicks are the extreme ends.
    let ov = SketchTool::Slot(SlotMode::Overall);
    let d = resolve(ov, &[a, v(14.0, 0.0)], v(7.0, 2.0), &rc(&[]));
    assert_eq!(
        d.spec,
        Some(Spec::Slot {
            a: v(2.0, 0.0),
            b: v(12.0, 0.0),
            width: 4.0,
            kind: SlotKind::Overall
        })
    );
    // Too wide for its length: nothing to create.
    let d = resolve(ov, &[a, v(3.0, 0.0)], v(1.5, 2.0), &rc(&[]));
    assert!(d.spec.is_none());
    // Centre point: the first click is the middle of the slot.
    let cp = SketchTool::Slot(SlotMode::CenterPoint);
    let d = resolve(cp, &[v(10.0, 0.0)], v(14.0, 0.0), &rc(&[]));
    assert!((live(&d, FieldId::Length) - 8.0).abs() < 1e-12);
    let d = resolve(cp, &[v(10.0, 0.0), v(14.0, 0.0)], v(10.0, 1.0), &rc(&[]));
    assert_eq!(
        d.spec,
        Some(Spec::Slot {
            a: v(6.0, 0.0),
            b: v(14.0, 0.0),
            width: 2.0,
            kind: SlotKind::CenterPoint
        })
    );
    // Locked length is the centre-to-centre distance.
    let d = resolve(
        cp,
        &[v(10.0, 0.0)],
        v(14.0, 0.0),
        &rc(&[lk(FieldId::Length, 20.0)]),
    );
    assert!(close(d.end, v(20.0, 0.0)));
}

#[test]
fn slot_centers_per_kind() {
    let (p0, p1) = (v(0.0, 0.0), v(10.0, 0.0));
    assert_eq!(
        slot_centers(SlotKind::CenterToCenter, p0, p1, 3.0),
        Some((p0, p1))
    );
    assert_eq!(
        slot_centers(SlotKind::CenterPoint, p1, v(14.0, 0.0), 3.0),
        Some((v(6.0, 0.0), v(14.0, 0.0)))
    );
    assert_eq!(
        slot_centers(SlotKind::Overall, p0, p1, 4.0),
        Some((v(2.0, 0.0), v(8.0, 0.0)))
    );
    assert_eq!(slot_centers(SlotKind::Overall, p0, p1, 10.0), None);
    assert_eq!(slot_centers(SlotKind::CenterToCenter, p0, p0, 1.0), None);
}

#[test]
fn arc_slots_preview_and_complete_on_the_last_click() {
    let t3 = SketchTool::Slot(SlotMode::ThreePointArc);
    let pts = [v(0.0, 0.0), v(10.0, 0.0), v(5.0, 5.0)];
    let d = resolve(t3, &pts[..1], v(10.0, 0.0), &rc(&[]));
    assert!(!d.complete && d.spec.is_none());
    let d = resolve(t3, &pts[..2], v(5.0, 5.0), &rc(&[]));
    assert!(!d.complete && !d.solid.is_empty());
    let d = resolve(t3, &pts, v(5.0, 7.0), &rc(&[]));
    assert!(d.complete);
    assert!((live(&d, FieldId::Width) - 4.0).abs() < 1e-9);
    assert!(matches!(
        d.spec,
        Some(Spec::ArcSlot {
            center_point: false,
            ..
        })
    ));
    let Shape::Loop(outline) = &d.solid[0] else {
        panic!("no loop")
    };
    // Half-annulus plus two caps.
    let expect = 0.5 * PI * (7.0f64.powi(2) - 3.0f64.powi(2)) + PI * 4.0;
    assert!(
        (shoelace(outline).abs() - expect).abs() < 0.5,
        "{}",
        shoelace(outline)
    );
    let tc = SketchTool::Slot(SlotMode::CenterPointArc);
    let pts = [v(0.0, 0.0), v(5.0, 0.0), v(0.0, 5.0)];
    let d = resolve(tc, &pts, v(0.0, 7.0), &rc(&[]));
    assert!((live(&d, FieldId::Width) - 4.0).abs() < 1e-9);
    assert!(matches!(
        d.spec,
        Some(Spec::ArcSlot {
            center_point: true,
            ..
        })
    ));
    let d = resolve(tc, &pts[..2], v(0.0, 7.0), &rc(&[]));
    assert!(d.sweep.is_some() && d.spec.is_none());
    // Locked width.
    let d = resolve(tc, &pts, v(0.0, 7.0), &rc(&[lk(FieldId::Width, 2.0)]));
    assert!(matches!(d.spec, Some(Spec::ArcSlot { width, .. }) if (width - 2.0).abs() < 1e-12));
}

#[test]
fn ellipse_preview() {
    let c = v(0.0, 0.0);
    let d = resolve(SketchTool::Ellipse, &[c], v(4.0, 0.0), &rc(&[]));
    assert!(!d.complete && d.spec.is_none());
    let d = resolve(
        SketchTool::Ellipse,
        &[c, v(4.0, 0.0)],
        v(0.0, -2.0),
        &rc(&[]),
    );
    assert!(d.complete);
    assert!(matches!(d.spec, Some(Spec::Ellipse { .. })));
    let Shape::Loop(p) = &d.solid[0] else {
        panic!("no loop")
    };
    let max_x = p.iter().map(|q| q.x).fold(f64::MIN, f64::max);
    let max_y = p.iter().map(|q| q.y).fold(f64::MIN, f64::max);
    assert!((max_x - 4.0).abs() < 1e-9 && (max_y - 2.0).abs() < 1e-9);
    // Degenerate axis.
    let d = resolve(SketchTool::Ellipse, &[c, c], v(0.0, 1.0), &rc(&[]));
    assert!(d.spec.is_none());
}

#[test]
fn spline_and_point_tools() {
    let d = resolve(SketchTool::Point, &[], v(1.0, 2.0), &rc(&[]));
    assert!(d.complete);
    assert_eq!(d.spec, Some(Spec::Point { at: v(1.0, 2.0) }));
    // Splines never complete by clicking; they preview the curve.
    let pts = [v(0.0, 0.0), v(5.0, 5.0)];
    let d = resolve(
        SketchTool::Spline(SplineMode::FitPoint),
        &pts,
        v(10.0, 0.0),
        &rc(&[]),
    );
    assert!(!d.complete && d.spec.is_none());
    assert!(!d.solid.is_empty() && !d.aux.is_empty());
    let d = resolve(
        SketchTool::Spline(SplineMode::FitPoint),
        &pts[..1],
        v(10.0, 0.0),
        &rc(&[]),
    );
    assert_eq!(d.solid, vec![Shape::Line(vec![v(0.0, 0.0), v(10.0, 0.0)])]);
    let d = resolve(
        SketchTool::Spline(SplineMode::FitPoint),
        &[],
        v(10.0, 0.0),
        &rc(&[]),
    );
    assert!(d.solid.is_empty());
}

#[test]
fn shapes_sample_into_polylines() {
    let (p, closed) = Shape::Circle {
        center: v(1.0, 2.0),
        radius: 3.0,
    }
    .sample(32);
    assert!(closed && p.len() == 32);
    assert!(
        p.iter()
            .all(|q| ((*q - v(1.0, 2.0)).length() - 3.0).abs() < 1e-9)
    );
    let (p, closed) = Shape::Arc {
        center: Vec2::ZERO,
        radius: 1.0,
        start: 0.0,
        sweep: -PI,
    }
    .sample(64);
    assert!(!closed);
    assert!(close(p[0], v(1.0, 0.0)) && close(*p.last().unwrap(), v(-1.0, 0.0)));
    assert!(p.iter().all(|q| q.y <= 1e-12));
    assert!(p.len() >= 32);
    let (p, closed) = Shape::Line(vec![v(0.0, 0.0), v(1.0, 1.0)]).sample(64);
    assert!(!closed && p.len() == 2);
    let (_, closed) = Shape::Loop(vec![v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0)]).sample(64);
    assert!(closed);
}

#[test]
fn every_tool_resolves_without_panicking() {
    let pts = [v(0.0, 0.0), v(7.0, 1.0), v(3.0, 6.0), v(-2.0, 2.0)];
    let ctx = ResolveCtx {
        tangent: Some(v(1.0, 0.0)),
        ..Default::default()
    };
    for t in ALL_TOOLS {
        for n in 0..=4 {
            for cursor in [v(0.0, 0.0), v(7.0, 1.0), v(1e-12, 0.0), v(-50.0, 30.0)] {
                let d = resolve(*t, &pts[..n], cursor, &ctx);
                assert!(d.end.is_finite(), "{t:?} {n}");
                for f in &d.fields {
                    assert!(f.live.is_finite() && f.at.is_finite() && f.dir.is_finite());
                }
                for s in d.solid.iter().chain(&d.aux) {
                    let (p, _) = s.sample(32);
                    assert!(p.iter().all(|q| q.is_finite()), "{t:?} {n} {s:?}");
                }
                // Complete drafts only exist for the final click.
                if d.complete
                    && let Some(need) = t.clicks_needed()
                {
                    assert_eq!(need, n + 1, "{t:?}");
                }
            }
        }
    }
}

#[test]
fn slot_outline_is_closed_and_oriented() {
    let o = slot_outline(v(0.0, 0.0), v(10.0, 0.0), 4.0, 48);
    assert!(shoelace(&o) > 0.0);
    let min_x = o.iter().map(|q| q.x).fold(f64::MAX, f64::min);
    let max_x = o.iter().map(|q| q.x).fold(f64::MIN, f64::max);
    let max_y = o.iter().map(|q| q.y).fold(f64::MIN, f64::max);
    assert!((min_x + 2.0).abs() < 1e-9 && (max_x - 12.0).abs() < 1e-9);
    assert!((max_y - 2.0).abs() < 1e-9);
    // A vertical slot.
    let o = slot_outline(v(0.0, 0.0), v(0.0, 10.0), 4.0, 48);
    assert!(shoelace(&o) > 0.0);
}

#[test]
fn the_new_fields_parse_and_format() {
    let p = params();
    // Distances along an axis may be zero or negative.
    for id in [FieldId::DeltaX, FieldId::DeltaY] {
        assert_eq!(parse_field(id, "0", &p), Ok(0.0));
        assert_eq!(parse_field(id, "-12.5", &p), Ok(-12.5));
        assert!((parse_field(id, "width * 2", &p).unwrap() - 40.0).abs() < 1e-12);
        assert!(parse_field(id, "5 deg", &p).is_err());
        assert!(!id.is_size());
        assert_eq!(id.unit(), FieldUnit::Length);
    }
    // A scale factor is a positive plain number.
    assert_eq!(parse_field(FieldId::Factor, "1.5", &p), Ok(1.5));
    assert!((parse_field(FieldId::Factor, "half / width", &p).unwrap() - 0.5).abs() < 1e-12);
    for t in ["0", "-2", "3 mm", "2 deg"] {
        assert!(parse_field(FieldId::Factor, t, &p).is_err(), "{t}");
    }
    assert_eq!(FieldId::Factor.unit(), FieldUnit::Ratio);
    assert_eq!(format_value(FieldUnit::Ratio, 1.5), "1.5");
    assert_eq!(format_value(FieldUnit::Ratio, 2.0), "2");
    // Distances and radii are non-zero sizes.
    for id in [
        FieldId::Distance,
        FieldId::Distance2,
        FieldId::Major,
        FieldId::Minor,
    ] {
        assert!(parse_field(id, "0", &p).is_err());
        assert_eq!(parse_field(id, "4", &p), Ok(4.0));
        assert!(id.is_size(), "{id:?}");
    }
    // Labels are short enough for a box.
    for id in [
        FieldId::Major,
        FieldId::Minor,
        FieldId::Distance,
        FieldId::Distance2,
        FieldId::DeltaX,
        FieldId::DeltaY,
        FieldId::Factor,
    ] {
        assert!(!id.label().is_empty() && id.label().len() <= 10, "{id:?}");
    }
    // A signed number keeps its sign as a lock; sizes lose it.
    let lock = Lock {
        field: FieldId::DeltaX,
        value: -3.0,
        text: "-3".into(),
    };
    assert_eq!(lock.constraint_value(), json!(-3.0));
    let lock = Lock {
        field: FieldId::Distance,
        value: -3.0,
        text: "-3".into(),
    };
    assert_eq!(lock.constraint_value(), json!(3.0));
}

#[test]
fn a_tangent_arc_follows_the_cursor_unless_the_radius_or_sweep_is_locked() {
    let tool = SketchTool::Arc(ArcMode::Tangent);
    let ctx = |locks: &'static [Lock]| ResolveCtx {
        tangent: Some(v(1.0, 0.0)),
        locks,
        ..Default::default()
    };
    // Nothing locked: the arc ends at the cursor, the boxes show its values.
    let d = resolve(tool, &[v(0.0, 0.0)], v(3.0, 3.0), &ctx(&[]));
    let Some(Spec::TangentArc { end, .. }) = d.spec else {
        panic!("no arc: {:?}", d.spec)
    };
    assert!(close(end, v(3.0, 3.0)));
    assert!((live(&d, FieldId::Radius) - 3.0).abs() < 1e-9);
    assert!((live(&d, FieldId::Sweep) - 90.0).abs() < 1e-9);
    // A locked radius keeps the side of the cursor and ends on the circle in
    // the direction of the cursor.
    let locks: &'static [Lock] = Box::leak(Box::new([lk(FieldId::Radius, 5.0)]));
    let d = resolve(tool, &[v(0.0, 0.0)], v(3.0, 3.0), &ctx(locks));
    let Some(Spec::TangentArc { end, .. }) = d.spec else {
        panic!("no arc")
    };
    let centre = v(0.0, 5.0);
    assert!((end.distance(centre) - 5.0).abs() < 1e-9, "{end:?}");
    let dir = (v(3.0, 3.0) - centre).normalize();
    assert!(close(end, centre + dir * 5.0), "{end:?}");
    assert!((live(&d, FieldId::Radius) - 5.0).abs() < 1e-9);
    // A locked sweep ends the arc that far round.
    let locks: &'static [Lock] = Box::leak(Box::new([
        lk(FieldId::Radius, 5.0),
        lk(FieldId::Sweep, 90.0),
    ]));
    let d = resolve(tool, &[v(0.0, 0.0)], v(3.0, 3.0), &ctx(locks));
    let Some(Spec::TangentArc { end, .. }) = d.spec else {
        panic!("no arc")
    };
    assert!(close(end, v(5.0, 5.0)), "{end:?}");
    // A negative sweep takes the other side of the line.
    let locks: &'static [Lock] = Box::leak(Box::new([
        lk(FieldId::Radius, 5.0),
        lk(FieldId::Sweep, -90.0),
    ]));
    let d = resolve(tool, &[v(0.0, 0.0)], v(3.0, 3.0), &ctx(locks));
    let Some(Spec::TangentArc { end, .. }) = d.spec else {
        panic!("no arc")
    };
    assert!(close(end, v(5.0, -5.0)), "{end:?}");
    // The cursor below the line turns the arc the other way.
    let d = resolve(tool, &[v(0.0, 0.0)], v(3.0, -3.0), &ctx(&[]));
    assert!(matches!(d.spec, Some(Spec::TangentArc { .. })));
    let Some(Shape::Arc { sweep, .. }) = d.solid.first() else {
        panic!("no arc shape")
    };
    assert!(*sweep < 0.0);
    // Straight ahead is a line, not an arc.
    let d = resolve(tool, &[v(0.0, 0.0)], v(5.0, 0.0), &ctx(&[]));
    assert!(d.spec.is_none());
    let locks: &'static [Lock] = Box::leak(Box::new([lk(FieldId::Radius, 5.0)]));
    let d = resolve(tool, &[v(0.0, 0.0)], v(5.0, 0.0), &ctx(locks));
    assert!(d.complete);
}

#[test]
fn the_ellipse_stages_take_their_values() {
    let tool = SketchTool::Ellipse;
    let c = v(0.0, 0.0);
    // The first stage: major radius and angle, an axis through the centre.
    let d = resolve(tool, &[c], v(3.0, 4.0), &rc(&[]));
    assert!(!d.complete && d.spec.is_none());
    assert!((live(&d, FieldId::Major) - 5.0).abs() < 1e-9);
    assert!((live(&d, FieldId::Angle) - 53.130102354).abs() < 1e-6);
    let d = resolve(
        tool,
        &[c],
        v(3.0, 4.0),
        &rc(&[lk(FieldId::Major, 10.0), lk(FieldId::Angle, 0.0)]),
    );
    assert!(close(d.end, v(10.0, 0.0)), "{:?}", d.end);
    // The second stage passes through the cursor: x^2/25 + y^2/b^2 = 1.
    let major = v(5.0, 0.0);
    let d = resolve(tool, &[c, major], v(3.0, 2.4), &rc(&[]));
    assert!((live(&d, FieldId::Minor) - 3.0).abs() < 1e-9);
    let Some(Spec::Ellipse { through, minor, .. }) = d.spec else {
        panic!("no ellipse")
    };
    assert!(close(through, v(3.0, 2.4)) && minor.is_none());
    assert!(d.note.is_none());
    // A locked minor radius wins, and the cursor needs no valid position.
    let d = resolve(
        tool,
        &[c, major],
        v(9.0, 1.0),
        &rc(&[lk(FieldId::Minor, 2.0)]),
    );
    let Some(Spec::Ellipse { minor, .. }) = d.spec else {
        panic!("no ellipse")
    };
    assert_eq!(minor, Some(2.0));
    // A negative lock is its magnitude.
    let d = resolve(
        tool,
        &[c, major],
        v(1.0, 1.0),
        &rc(&[lk(FieldId::Minor, -2.0)]),
    );
    assert!(matches!(d.spec, Some(Spec::Ellipse { minor: Some(m), .. }) if m == 2.0));
    // Beyond the ends of the major axis, or on it: no ellipse, and a note.
    for cursor in [v(6.0, 1.0), v(5.0, 1.0), v(2.0, 0.0), v(-7.0, 3.0)] {
        let d = resolve(tool, &[c, major], cursor, &rc(&[]));
        assert!(d.spec.is_none(), "{cursor:?}");
        assert!(d.note.is_some(), "{cursor:?}");
        assert!(d.complete);
        // The preview still shows something finite.
        assert!(matches!(d.solid.first(), Some(Shape::Loop(p)) if p.iter().all(|q| q.is_finite())));
    }
}

#[test]
fn arc_slots_remember_which_way_the_sweep_ran() {
    let tc = SketchTool::Slot(SlotMode::CenterPointArc);
    let ccw = [v(0.0, 0.0), v(5.0, 0.0), v(0.0, 5.0)];
    let d = resolve(tc, &ccw, v(0.0, 7.0), &rc(&[]));
    assert!(matches!(d.spec, Some(Spec::ArcSlot { ccw: true, .. })));
    // Clockwise from the start (a previous sweep that was clockwise keeps
    // the branch).
    let cw = [v(0.0, 0.0), v(0.0, 5.0), v(5.0, 0.0)];
    let ctx = ResolveCtx {
        sweep_prev: -1.0,
        ..Default::default()
    };
    let d = resolve(tc, &cw, v(7.0, 0.0), &ctx);
    assert!(
        matches!(d.spec, Some(Spec::ArcSlot { ccw: false, .. })),
        "{:?}",
        d.spec
    );
}

// ---------------------------------------------------------------------
// Regressions found by reviewing the interaction code
// ---------------------------------------------------------------------

#[test]
fn the_end_of_a_center_point_arc_lies_on_its_circle() {
    let t = SketchTool::Arc(ArcMode::CenterPoint);
    let (c, s) = (v(0.0, 0.0), v(10.0, 0.0));
    // A cursor off the circle: the click is the projection, not the cursor,
    // so a snap at the cursor must not be bound to the end vertex.
    let d = resolve(t, &[c, s], v(30.0, 3.0), &rc(&[]));
    assert!(
        close(d.end, polar(3.0f64.atan2(30.0)) * 10.0),
        "{:?}",
        d.end
    );
    assert!((d.end.x - 9.95).abs() < 1e-2 && (d.end.y - 1.0).abs() < 1e-2);
    assert!(matches!(d.spec, Some(Spec::ArcCenter { end, .. }) if close(end, d.end)));
    // A cursor already on the circle is the vertex itself (it may bind).
    let on = polar(1.0) * 10.0;
    let d = resolve(t, &[c, s], on, &rc(&[]));
    assert_eq!(d.end, on);
    // A locked sweep always gives the computed vertex.
    let d = resolve(t, &[c, s], v(0.0, 5.0), &rc(&[lk(FieldId::Sweep, 90.0)]));
    assert!(close(d.end, v(0.0, 10.0)));
}

#[test]
fn a_radius_or_diameter_below_the_chord_makes_no_shape() {
    let (a, b) = (v(0.0, 0.0), v(10.0, 0.0));
    // Three-point arc: the radius is at least half the chord.
    let t = SketchTool::Arc(ArcMode::ThreePoint);
    let d = resolve(t, &[a, b], v(5.0, 20.0), &rc(&[lk(FieldId::Radius, 3.0)]));
    assert!(d.spec.is_none(), "R3 cannot span 10 mm");
    assert!(!d.solid.is_empty(), "the semicircle is still previewed");
    assert!((live(&d, FieldId::Radius) - 5.0).abs() < 1e-9);
    assert_eq!(d.fields[0].min, Some((5.0, "half the chord")));
    for r in [5.0, 6.0, -6.0] {
        let d = resolve(t, &[a, b], v(5.0, 20.0), &rc(&[lk(FieldId::Radius, r)]));
        assert!(d.spec.is_some(), "R{r}");
    }
    // Without a lock the bound is still there for the box to check.
    let d = resolve(t, &[a, b], v(5.0, 5.0), &rc(&[]));
    assert_eq!(d.fields[0].min.map(|m| m.0), Some(5.0));
    assert!(d.spec.is_some());
    // Three-point circle: the diameter reaches at least the chord.
    let t = SketchTool::Circle(CircleMode::ThreePoint);
    let d = resolve(t, &[a, b], v(5.0, 20.0), &rc(&[lk(FieldId::Diameter, 8.0)]));
    assert!(d.spec.is_none());
    assert_eq!(d.fields[0].min.map(|m| m.0), Some(10.0));
    for dia in [10.0, 12.0] {
        let locks = [lk(FieldId::Diameter, dia)];
        let d = resolve(t, &[a, b], v(5.0, 20.0), &rc(&locks));
        assert!(d.spec.is_some(), "D{dia}");
    }
}

#[test]
fn a_pick_on_an_earlier_pick_is_invalid() {
    let (a, b) = (v(0.0, 0.0), v(5.0, 0.0));
    for t in [
        SketchTool::Circle(CircleMode::ThreePoint),
        SketchTool::Arc(ArcMode::ThreePoint),
        SketchTool::Arc(ArcMode::CenterPoint),
        SketchTool::Rectangle(RectangleMode::ThreePoint),
        SketchTool::Slot(SlotMode::CenterToCenter),
        SketchTool::Slot(SlotMode::Overall),
        SketchTool::Slot(SlotMode::CenterPoint),
        SketchTool::Ellipse,
    ] {
        assert!(invalid_pick(t, &[a], a).is_some(), "{t:?}");
        assert!(invalid_pick(t, &[a], v(1e-7, 0.0)).is_some(), "{t:?}");
        assert!(invalid_pick(t, &[a], b).is_none(), "{t:?}");
        assert!(invalid_pick(t, &[a, b], a).is_some(), "{t:?}");
    }
    // Splines only mind their neighbour; lines and points are never refused.
    assert!(invalid_pick(SketchTool::Spline(SplineMode::FitPoint), &[a, b], b).is_some());
    assert!(invalid_pick(SketchTool::Spline(SplineMode::FitPoint), &[a, b], a).is_none());
    assert!(invalid_pick(SketchTool::Line(LineMode::TwoPoint), &[a], a).is_none());
    assert!(invalid_pick(SketchTool::Point, &[], a).is_none());
}

#[test]
fn typed_values_are_checked_against_the_tolerance_and_a_sane_range() {
    let p = params();
    // Below the kernel's linear resolution a length is zero.
    for t in ["1e-8", "1e-6", "-1e-7", "1e12", "-2e12", "1e300"] {
        assert!(
            matches!(
                parse_field(FieldId::Length, t, &p),
                Err(FieldError::Invalid(_))
            ),
            "{t}"
        );
    }
    assert_eq!(parse_field(FieldId::Length, "2e-6", &p), Ok(2e-6));
    assert_eq!(
        parse_field(FieldId::Radius, "999999999999", &p),
        Ok(999_999_999_999.0)
    );
    // Angles may be zero but not absurd; sweeps keep their own range.
    assert_eq!(parse_field(FieldId::Angle, "0", &p), Ok(0.0));
    assert!(parse_field(FieldId::Angle, "1e13", &p).is_err());
    assert!(parse_field(FieldId::Sweep, "1e-12", &p).is_err());
    assert!(parse_field(FieldId::Sweep, "1e-6", &p).is_ok());
}

#[test]
fn the_last_wired_mode_of_a_family_is_remembered() {
    let mut m = ModeMemory::default();
    m.remember(SketchTool::Circle(CircleMode::ThreePoint));
    assert_eq!(
        m.recall(SketchTool::Circle(CircleMode::CenterDiameter)),
        SketchTool::Circle(CircleMode::ThreePoint)
    );
    // The tangent modes, the tangent arc and the arc slots have their
    // commands (and interactions) now, so they are remembered like the rest.
    m.remember(SketchTool::Circle(CircleMode::TwoTangent));
    m.remember(SketchTool::Arc(ArcMode::Tangent));
    m.remember(SketchTool::Slot(SlotMode::CenterPointArc));
    assert_eq!(
        m.recall(SketchTool::Circle(CircleMode::ThreePoint)),
        SketchTool::Circle(CircleMode::TwoTangent)
    );
    assert_eq!(
        m.recall(SketchTool::Arc(ArcMode::default())),
        SketchTool::Arc(ArcMode::Tangent)
    );
    assert_eq!(
        m.recall(SketchTool::Slot(SlotMode::default())),
        SketchTool::Slot(SlotMode::CenterPointArc)
    );
}

#[test]
fn modes_without_a_command_are_not_remembered() {
    // Every mode has its command now; this keeps holding for a build in
    // which one is missing: the shortcuts and the buttons would bring the
    // inert mode back in every later sketch.
    for t in ALL_TOOLS
        .iter()
        .copied()
        .filter(|t| !t.is_wired() && !t.modes().is_empty())
    {
        let mut m = ModeMemory::default();
        m.remember(t);
        assert_ne!(m.recall(t), t, "{t:?}");
    }
    // A memory filled in by hand with such a mode never recalls it either.
    let mut m = ModeMemory::default();
    for t in ALL_TOOLS.iter().copied().filter(|t| !t.is_wired()) {
        match t {
            SketchTool::Circle(mode) => m.circle = mode,
            SketchTool::Arc(mode) => m.arc = mode,
            SketchTool::Slot(mode) => m.slot = mode,
            _ => {}
        }
        assert!(m.recall(t).is_wired(), "{t:?}");
    }
}

#[test]
fn the_midpoint_line_mirrors_the_cursor_through_the_middle() {
    let tool = SketchTool::Line(LineMode::Midpoint);
    let m = v(10.0, 5.0);
    let c = v(16.0, 13.0);
    let d = resolve(tool, &[m], c, &rc(&[]));
    assert!(d.complete);
    assert_eq!(d.end, c);
    assert_eq!(d.spec, Some(Spec::MidpointLine { mid: m, end: c }));
    // From the mirrored end to the cursor; the box shows the whole length.
    assert_eq!(d.solid, vec![Shape::Line(vec![v(4.0, -3.0), c])]);
    assert!((live(&d, FieldId::Length) - 20.0).abs() < 1e-9);
    assert!((live(&d, FieldId::Angle) - 8.0f64.atan2(6.0).to_degrees()).abs() < 1e-9);
    // A typed length is the whole length: half of it either side of the
    // middle, along the direction of the cursor.
    let d = resolve(tool, &[m], c, &rc(&[lk(FieldId::Length, 10.0)]));
    assert!(close(d.end, v(13.0, 9.0)), "{:?}", d.end);
    assert_eq!(d.solid, vec![Shape::Line(vec![v(7.0, 1.0), v(13.0, 9.0)])]);
    assert!((live(&d, FieldId::Length) - 10.0).abs() < 1e-9);
    // A typed angle turns it about the middle.
    let d = resolve(tool, &[m], c, &rc(&[lk(FieldId::Angle, 90.0)]));
    assert!(close(d.end, v(10.0, 13.0)), "{:?}", d.end);
    // The middle alone, or nothing, makes no line.
    assert!(resolve(tool, &[m], m, &rc(&[])).spec.is_none());
    let d = resolve(tool, &[], c, &rc(&[]));
    assert!(d.solid.is_empty() && d.spec.is_none() && !d.complete);
    // It takes two clicks and is not a chain.
    assert_eq!(tool.clicks_needed(), Some(2));
    assert_eq!(tool.stage_hint(0), "Click the midpoint of the line");
    assert!(tool.is_drawing() && !tool.picks_curves());
}

#[test]
fn line_and_spline_modes_map_to_commands_names_and_shortcuts() {
    let modes = [
        (
            SketchTool::Line(LineMode::TwoPoint),
            "sketch.line",
            None,
            "Line",
        ),
        (
            SketchTool::Line(LineMode::Midpoint),
            "sketch.line",
            Some("midpoint"),
            "Midpoint Line",
        ),
        (
            SketchTool::Spline(SplineMode::FitPoint),
            "sketch.spline",
            None,
            "Spline",
        ),
        (
            SketchTool::Spline(SplineMode::ControlPoint),
            "sketch.spline",
            Some("control_point"),
            "Control Point Spline",
        ),
    ];
    for (tool, cmd, mode, name) in modes {
        assert_eq!(tool.command(), Some((cmd, mode)));
        assert_eq!(tool.name(), name);
        assert!(tool.is_wired(), "{tool:?}");
        // The command opens the family's default mode; the mode button
        // selects the tool.
        assert!(SketchTool::from_command(cmd).unwrap().same_family(tool));
        assert!(tool.modes().iter().any(|m| m.tool == tool));
        assert!(
            tool.modes()
                .iter()
                .all(|m| m.wired && m.tool.same_family(tool))
        );
    }
    assert_eq!(SketchTool::Line(LineMode::Midpoint).shortcut(), "L");
    // Q is Press Pull: the spline has no key.
    assert_eq!(SketchTool::Spline(SplineMode::ControlPoint).shortcut(), "");
    assert_eq!(
        SketchTool::Line(LineMode::Midpoint).family(),
        SketchTool::Line(LineMode::TwoPoint)
    );
    // The mode used last in each family is remembered (and recalled).
    let mut mem = ModeMemory::default();
    mem.remember(SketchTool::Line(LineMode::Midpoint));
    mem.remember(SketchTool::Spline(SplineMode::ControlPoint));
    assert_eq!(
        mem.recall(SketchTool::Line(LineMode::TwoPoint)),
        SketchTool::Line(LineMode::Midpoint)
    );
    assert_eq!(
        mem.recall(SketchTool::Spline(SplineMode::FitPoint)),
        SketchTool::Spline(SplineMode::ControlPoint)
    );
}

#[test]
fn the_control_point_spline_preview_uses_the_degree_it_will_be_made_with() {
    let pts = [v(0.0, 0.0), v(10.0, 30.0), v(30.0, 30.0), v(40.0, 0.0)];
    let end = v(60.0, 10.0);
    let preview = |degree| {
        let rc = ResolveCtx {
            degree,
            ..Default::default()
        };
        let d = resolve(SketchTool::Spline(SplineMode::ControlPoint), &pts, end, &rc);
        match &d.solid[0] {
            Shape::Line(p) => p.clone(),
            s => panic!("{s:?}"),
        }
    };
    // What the command would make from the same points.
    for degree in [3, 5] {
        let mut sk = cad_sketch::Sketch::new();
        let mut all = pts.to_vec();
        all.push(end);
        let made = sk.add_spline_control(&all, false, degree).unwrap();
        let want = sk.polyline(made.curves[0], &cad_geom::TessTol::coarse());
        assert_eq!(preview(degree), want, "degree {degree}");
    }
    assert_ne!(preview(3), preview(5), "the degree shapes the curve");
    // The control polygon is drawn dashed behind it.
    let d = resolve(
        SketchTool::Spline(SplineMode::ControlPoint),
        &pts,
        end,
        &ResolveCtx::default(),
    );
    assert_eq!(d.aux.len(), 1);
    // Two points: the straight segment (either kind).
    for mode in [SplineMode::FitPoint, SplineMode::ControlPoint] {
        let d = resolve(SketchTool::Spline(mode), &pts[..1], end, &rc(&[]));
        assert_eq!(d.solid, vec![Shape::Line(vec![pts[0], end])]);
    }
}

#[test]
fn a_fit_spline_about_to_close_previews_the_closed_curve() {
    let fit = SketchTool::Spline(SplineMode::FitPoint);
    let pts = [v(0.0, 0.0), v(20.0, 0.0), v(10.0, 15.0)];
    let cursor = v(0.6, 0.4);
    let closing = ResolveCtx {
        closing: true,
        ..Default::default()
    };
    let d = resolve(fit, &pts, cursor, &closing);
    assert!(close(d.end, pts[0]), "the click lands on the first point");
    assert!(matches!(&d.aux[0], Shape::Loop(p) if p.len() == 3));
    let Shape::Line(curve) = &d.solid[0] else {
        panic!("{:?}", d.solid)
    };
    // The curve comes back to its first point, as the command makes it.
    let mut sk = cad_sketch::Sketch::new();
    let made = sk.add_spline_fit(&pts, true, 3).unwrap();
    assert_eq!(
        *curve,
        sk.polyline(made.curves[0], &cad_geom::TessTol::coarse())
    );
    assert!((curve[0] - pts[0]).length() < 1e-9);
    assert!((*curve.last().unwrap() - pts[0]).length() < 1e-9);
    // Not with fewer than three points, nor for a control point spline.
    let d = resolve(fit, &pts[..2], cursor, &closing);
    assert!(close(d.end, cursor));
    let d = resolve(
        SketchTool::Spline(SplineMode::ControlPoint),
        &pts,
        cursor,
        &closing,
    );
    assert!(close(d.end, cursor));
}
