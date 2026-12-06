use crate::mesh::TriMesh;
use crate::step::{StepOptions, read_step, write_step};
use crate::stl::{StlFormat, read_stl, write_stl};
use cad_brep::primitives::{box_body, cylinder_body};
use cad_brep::{Body, mass_props, tessellate};
use cad_geom::TessTol;
use cad_math::{Frame, Tolerance, Vec2, Vec3};
use cad_model::{BoolOp, ExtrudeParams, RevolveParams, boolean, extrude, revolve};
use cad_sketch::{Sketch, extract_profiles};
use std::f64::consts::{PI, TAU};

fn fine() -> TessTol {
    TessTol {
        chord: 0.002,
        angle: 3f64.to_radians(),
        max_len: 0.0,
    }
}

fn volume(b: &Body) -> f64 {
    mass_props(&tessellate(b, &fine())).volume
}

fn round_trip(body: &Body, name: &str) -> (Body, Vec<String>) {
    let text = write_step(&[(name.to_string(), body)], &StepOptions::default());
    let r = read_step(&text, Tolerance::default()).expect("read back");
    assert_eq!(r.bodies.len(), 1, "warnings: {:?}", r.warnings);
    assert_eq!(r.bodies[0].name, name);
    let back = r.bodies[0].body.clone();
    let issues = cad_brep::validate::validate(&back);
    assert!(issues.is_empty(), "{issues:?}\nwarnings: {:?}", r.warnings);
    (back, r.warnings)
}

fn assert_volume(b: &Body, expect: f64, rel: f64) {
    let v = volume(b);
    assert!(
        (v - expect).abs() / expect.abs() < rel,
        "volume {v} vs {expect}"
    );
}

#[test]
fn step_round_trip_box() {
    let b = box_body(
        Vec3::new(1.0, 2.0, 3.0),
        Vec3::new(11.0, 12.0, 8.0),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let (back, warnings) = round_trip(&b, "Box");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back.faces.len(), 6);
    assert_eq!(back.edges.len(), 12);
    assert_eq!(back.vertices.len(), 8);
    assert_volume(&back, 500.0, 1e-9);
}

#[test]
fn step_round_trip_cylinder_with_seam() {
    let b = cylinder_body(
        Frame::from_normal(Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 1.0)),
        2.0,
        5.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let (back, _) = round_trip(&b, "Cyl");
    assert_eq!(back.faces.len(), 3);
    assert_volume(&back, PI * 4.0 * 5.0, 2e-3);
}

#[test]
fn step_round_trip_cone_sphere_torus() {
    let t = Tolerance::default();
    let full = RevolveParams {
        axis_origin: Vec2::ZERO,
        axis_dir: Vec2::Y,
        angle: TAU,
    };
    // Cone (apex degenerate edge) rotated to a general orientation.
    let mut sk = Sketch::new();
    sk.add_polyline(
        &[Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(0.0, 4.0)],
        true,
    );
    let p = extract_profiles(&sk, &t);
    let frame = Frame::from_normal(Vec3::new(2.0, -1.0, 0.5), Vec3::new(0.3, 0.4, 1.0));
    let cone = revolve(&p[0], &frame, &full, 10, t).unwrap();
    let (back, w) = round_trip(&cone, "Cone");
    assert!(w.is_empty(), "{w:?}");
    assert_volume(&back, PI * 9.0 * 4.0 / 3.0, 5e-3);
    // Sphere (two poles).
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, -2.0), Vec2::new(0.0, 2.0));
    sk.add_arc(Vec2::ZERO, Vec2::new(0.0, -2.0), Vec2::new(0.0, 2.0));
    let p = extract_profiles(&sk, &t);
    let sphere = revolve(&p[0], &Frame::IDENTITY, &full, 11, t).unwrap();
    let (back, w) = round_trip(&sphere, "Sphere");
    assert!(w.is_empty(), "{w:?}");
    assert_volume(&back, 4.0 / 3.0 * PI * 8.0, 5e-3);
    // Torus.
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::new(5.0, 0.0), 1.0);
    let p = extract_profiles(&sk, &t);
    let torus = revolve(&p[0], &Frame::IDENTITY, &full, 12, t).unwrap();
    let (back, _) = round_trip(&torus, "Torus");
    assert_volume(&back, 2.0 * PI * PI * 5.0, 5e-3);
}

#[test]
fn step_round_trip_boolean_with_hole() {
    let t = Tolerance::default();
    let a = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, t).unwrap();
    let c = cylinder_body(
        Frame::from_normal(Vec3::new(1.0, 1.0, -1.0), Vec3::Z),
        0.5,
        4.0,
        2,
        t,
    )
    .unwrap();
    let s = boolean(&a, &c, BoolOp::Subtract, 3).unwrap();
    let (back, _) = round_trip(&s, "Plate");
    assert_eq!(back.faces.len(), 7);
    let holes = back.loops.iter().filter(|(_, l)| !l.outer).count();
    assert_eq!(holes, 2);
    assert_volume(&back, 8.0 - PI * 0.25 * 2.0, 2e-3);
}

#[test]
fn step_round_trip_spline_surfaces() {
    let t = Tolerance::default();
    let mut sk = Sketch::new();
    sk.add_spline(
        &[
            Vec2::ZERO,
            Vec2::new(2.0, 1.5),
            Vec2::new(4.0, 1.0),
            Vec2::new(6.0, 0.0),
        ],
        false,
    );
    sk.add_polyline(
        &[
            Vec2::new(6.0, 0.0),
            Vec2::new(6.0, -3.0),
            Vec2::new(0.0, -3.0),
            Vec2::ZERO,
        ],
        false,
    );
    let p = extract_profiles(&sk, &t);
    let body = extrude(&p[0], &Frame::IDENTITY, &ExtrudeParams::distance(2.0), 5, t).unwrap();
    let text = write_step(&[("Spline".to_string(), &body)], &StepOptions::default());
    assert!(text.contains("B_SPLINE_SURFACE_WITH_KNOTS") || text.contains("B_SPLINE_SURFACE("));
    assert!(text.contains("B_SPLINE_CURVE_WITH_KNOTS") || text.contains("B_SPLINE_CURVE("));
    let (back, _) = round_trip(&body, "Spline");
    assert_eq!(back.faces.len(), 6);
    assert_volume(&back, p[0].area * 2.0, 5e-3);
}

#[test]
fn step_import_does_not_depend_on_the_thread_count() {
    // Pcurves are fitted for all faces in parallel; the body must come out
    // the same with one thread or several.
    let t = Tolerance::default();
    let mut sk = Sketch::new();
    sk.add_spline(
        &[
            Vec2::ZERO,
            Vec2::new(2.0, 1.5),
            Vec2::new(4.0, 1.0),
            Vec2::new(6.0, 0.0),
        ],
        false,
    );
    sk.add_polyline(
        &[
            Vec2::new(6.0, 0.0),
            Vec2::new(6.0, -3.0),
            Vec2::new(0.0, -3.0),
            Vec2::ZERO,
        ],
        false,
    );
    let p = extract_profiles(&sk, &t);
    let body = extrude(&p[0], &Frame::IDENTITY, &ExtrudeParams::distance(2.0), 5, t).unwrap();
    let text = write_step(&[("Spline".to_string(), &body)], &StepOptions::default());
    let read_with = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| read_step(&text, Tolerance::default()).unwrap())
    };
    let one = read_with(1);
    let four = read_with(4);
    assert_eq!(one.warnings, four.warnings);
    assert_eq!(one.bodies.len(), 1);
    assert_eq!(one.bodies[0].body, four.bodies[0].body);
}

#[test]
fn step_units_are_applied() {
    let b = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, Tolerance::default()).unwrap();
    let text = write_step(&[("Box".to_string(), &b)], &StepOptions::default());
    // Pretend the file is in metres.
    let metres = text.replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT($,.METRE.)");
    let r = read_step(&metres, Tolerance::default()).unwrap();
    assert_eq!(r.bodies.len(), 1);
    assert_volume(&r.bodies[0].body, 8.0 * 1e9, 1e-9);
    // Inches via a conversion based unit.
    let inch = text.replace(
        "( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )",
        "( CONVERSION_BASED_UNIT('INCH',#9999) LENGTH_UNIT() NAMED_UNIT(*) )",
    );
    let inch = inch.replace("ENDSEC;\nEND-ISO", "#9999 = LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#9998);\n#9998 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );\nENDSEC;\nEND-ISO");
    let r = read_step(&inch, Tolerance::default()).unwrap();
    assert_eq!(r.bodies.len(), 1, "{:?}", r.warnings);
    assert_volume(&r.bodies[0].body, 8.0 * 25.4f64.powi(3), 1e-9);
}

#[test]
fn step_assembly_placement() {
    let b = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, Tolerance::default()).unwrap();
    let text = write_step(&[("Part".to_string(), &b)], &StepOptions::default());
    let file = crate::step::p21::parse(&text).unwrap();
    let find = |kind: &str| file.of_type(kind).next().map(|e| e.id).unwrap();
    let part_pd = find("PRODUCT_DEFINITION");
    let part_rep = find("ADVANCED_BREP_SHAPE_REPRESENTATION");
    let ctx = find("GEOMETRIC_REPRESENTATION_CONTEXT");
    let app_ctx = find("APPLICATION_CONTEXT");
    let pd_ctx = find("PRODUCT_DEFINITION_CONTEXT");
    let prod_ctx = find("PRODUCT_CONTEXT");
    let n = file.entities().iter().map(|e| e.id).max().unwrap() + 1;
    // Assembly product with two instances of the part: one at the origin,
    // one translated and rotated 90° about Z.
    let extra = format!(
        "#{n} = PRODUCT('Asm','Asm','',(#{prod_ctx}));
#{n1} = PRODUCT_DEFINITION_FORMATION('','',#{n});
#{n2} = PRODUCT_DEFINITION('design','',#{n1},#{pd_ctx});
#{n3} = PRODUCT_DEFINITION_SHAPE('','',#{n2});
#{n4} = CARTESIAN_POINT('',(0.,0.,0.));
#{n5} = DIRECTION('',(0.,0.,1.));
#{n6} = DIRECTION('',(1.,0.,0.));
#{n7} = AXIS2_PLACEMENT_3D('',#{n4},#{n5},#{n6});
#{n8} = CARTESIAN_POINT('',(100.,50.,0.));
#{n9} = DIRECTION('',(0.,1.,0.));
#{n10} = AXIS2_PLACEMENT_3D('',#{n8},#{n5},#{n9});
#{n11} = SHAPE_REPRESENTATION('',(#{n7},#{n10}),#{ctx});
#{n12} = SHAPE_DEFINITION_REPRESENTATION(#{n3},#{n11});
#{n13} = NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','a','',#{n2},#{part_pd},$);
#{n14} = NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','b','',#{n2},#{part_pd},$);
#{n15} = PRODUCT_DEFINITION_SHAPE('','',#{n13});
#{n16} = PRODUCT_DEFINITION_SHAPE('','',#{n14});
#{n17} = ITEM_DEFINED_TRANSFORMATION('','',#{n7},#{n7});
#{n18} = ITEM_DEFINED_TRANSFORMATION('','',#{n7},#{n10});
#{n19} = ( REPRESENTATION_RELATIONSHIP('','',#{n11},#{part_rep}) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{n17}) SHAPE_REPRESENTATION_RELATIONSHIP() );
#{n20} = ( REPRESENTATION_RELATIONSHIP('','',#{n11},#{part_rep}) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{n18}) SHAPE_REPRESENTATION_RELATIONSHIP() );
#{n21} = CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{n19},#{n15});
#{n22} = CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{n20},#{n16});
#{n23} = APPLICATION_PROTOCOL_DEFINITION('','automotive_design',2010,#{app_ctx});
",
        n1 = n + 1,
        n2 = n + 2,
        n3 = n + 3,
        n4 = n + 4,
        n5 = n + 5,
        n6 = n + 6,
        n7 = n + 7,
        n8 = n + 8,
        n9 = n + 9,
        n10 = n + 10,
        n11 = n + 11,
        n12 = n + 12,
        n13 = n + 13,
        n14 = n + 14,
        n15 = n + 15,
        n16 = n + 16,
        n17 = n + 17,
        n18 = n + 18,
        n19 = n + 19,
        n20 = n + 20,
        n21 = n + 21,
        n22 = n + 22,
        n23 = n + 23,
    );
    let asm = text.replace("ENDSEC;\nEND-ISO", &format!("{extra}ENDSEC;\nEND-ISO"));
    let r = read_step(&asm, Tolerance::default()).unwrap();
    assert_eq!(r.bodies.len(), 2, "{:?}", r.warnings);
    assert!(
        r.bodies.iter().all(|b| b.name.starts_with("Asm/Part")),
        "{:?}",
        r.bodies.iter().map(|b| &b.name).collect::<Vec<_>>()
    );
    let mut mins: Vec<Vec3> = r.bodies.iter().map(|b| b.body.bbox().min).collect();
    mins.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
    assert!(mins[0].length() < 1e-9, "{:?}", mins[0]);
    // Rotated 90° about Z (x → y): the box [0,2]³ maps to x ∈ [-2,0] shifted by (100,50).
    assert!(
        (mins[1] - Vec3::new(98.0, 50.0, 0.0)).length() < 1e-9,
        "{:?}",
        mins[1]
    );
    for b in &r.bodies {
        assert_volume(&b.body, 8.0, 1e-9);
    }
}

#[test]
fn stl_round_trip_and_polyhedron() {
    let b = box_body(
        Vec3::ZERO,
        Vec3::new(10.0, 20.0, 5.0),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let mesh = TriMesh::from_body(&b, &TessTol::default());
    assert_eq!(mesh.triangle_count(), 12);
    for format in [StlFormat::Binary, StlFormat::Ascii] {
        let mut bytes = Vec::new();
        write_stl(&mut bytes, &mesh, "box", format).unwrap();
        let back = read_stl(&bytes).unwrap();
        assert_eq!(back.triangle_count(), 12);
        assert_eq!(back.positions.len(), 8, "{format:?}");
        assert!(
            (back.volume() - 1000.0).abs() < 1e-6,
            "{format:?}: {}",
            back.volume()
        );
        let solid = back.to_body(1, Tolerance::default()).unwrap();
        assert!((volume(&solid) - 1000.0).abs() < 1e-6);
    }
}

#[test]
fn obj_export_lists_faces() {
    let b = box_body(Vec3::ZERO, Vec3::splat(1.0), 1, Tolerance::default()).unwrap();
    let mesh = TriMesh::from_body(&b, &TessTol::default());
    let mut out = Vec::new();
    crate::obj::write_obj(&mut out, &[("cube".into(), mesh)]).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("o cube"));
    assert_eq!(text.lines().filter(|l| l.starts_with("f ")).count(), 12);
    assert_eq!(text.lines().filter(|l| l.starts_with("v ")).count(), 24);
}

#[test]
fn native_round_trip() {
    use cad_doc::{Direction, Document, Operation, PlaneRef};
    let mut doc = Document::new("native");
    doc.set_parameter("h", "4 mm").unwrap();
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(3.0, 2.0));
    let s = doc.add_sketch_with(PlaneRef::XY, sk);
    doc.add_extrude(s, vec![], "h", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    let text = crate::native::document_to_string(&doc).unwrap();
    assert!(text.contains("format: \"deuteriumcad\""));
    let mut back = crate::native::document_from_str(&text).unwrap();
    assert_eq!(back.def(), doc.def());
    back.regenerate();
    assert_eq!(back.bodies().len(), 1);
    assert!((volume(back.bodies().values().next().unwrap()) - 24.0).abs() < 1e-9);
    assert!(crate::native::document_from_str("Garbage").is_err());
}

/// A cube in the style other CAD systems write: AP203 schema, inch units
/// through a conversion-based unit, `FACE_BOUND` without the outer flag,
/// bounds with `.F.` orientation, edges with `same_sense = .F.`, shared
/// vertex points and no product structure beyond a single part.
#[test]
fn step_import_foreign_style_cube() {
    // 1 inch cube from (0,0,0) to (1,1,1) inches = 25.4 mm.
    let mut s = String::from(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('cube'),'2;1');\nFILE_NAME('cube.stp','2020-01-01T00:00:00',(''),(''),'x','y','');\nFILE_SCHEMA(('CONFIG_CONTROL_DESIGN'));\nENDSEC;\nDATA;\n",
    );
    let mut n = 0u64;
    let mut add = |line: String| -> u64 {
        n += 1;
        s.push_str(&format!("#{n} = {line};\n"));
        n
    };
    let corners = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let pts: Vec<u64> = corners
        .iter()
        .map(|c| add(format!("CARTESIAN_POINT('',({},{},{}))", c[0], c[1], c[2])))
        .collect();
    let verts: Vec<u64> = pts
        .iter()
        .map(|p| add(format!("VERTEX_POINT('',#{p})")))
        .collect();
    // Twelve edges: bottom ring, top ring, verticals. Half of them are
    // written reversed (same_sense .F.) with the line pointing backwards.
    let edge_pairs: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    let mut edges = Vec::new();
    for (k, (a, b)) in edge_pairs.iter().enumerate() {
        let (ca, cb) = (corners[*a], corners[*b]);
        let reversed = k % 2 == 1;
        let (origin, dir) = if reversed {
            (cb, [ca[0] - cb[0], ca[1] - cb[1], ca[2] - cb[2]])
        } else {
            (ca, [cb[0] - ca[0], cb[1] - ca[1], cb[2] - ca[2]])
        };
        let p = add(format!(
            "CARTESIAN_POINT('',({},{},{}))",
            origin[0], origin[1], origin[2]
        ));
        let d = add(format!("DIRECTION('',({},{},{}))", dir[0], dir[1], dir[2]));
        let v = add(format!("VECTOR('',#{d},1.)"));
        let l = add(format!("LINE('',#{p},#{v})"));
        let sense = if reversed { ".F." } else { ".T." };
        let e = add(format!(
            "EDGE_CURVE('',#{},#{},#{l},{sense})",
            verts[*a], verts[*b]
        ));
        edges.push(e);
    }
    // Faces: (edge indices in loop order with orientation), plane normal.
    // Loop orientation is given relative to the outward normal; some faces
    // use FACE_BOUND(.F.) with the loop listed backwards.
    let faces: [(&[(usize, bool)], [f64; 3], [f64; 3], bool); 6] = [
        (
            &[(3, false), (2, false), (1, false), (0, false)],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            true,
        ), // bottom, outward -Z
        (
            &[(4, true), (5, true), (6, true), (7, true)],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            true,
        ), // top
        (
            &[(0, true), (9, true), (4, false), (8, false)],
            [0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
            true,
        ), // front y=0
        (
            &[(1, true), (10, true), (5, false), (9, false)],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            true,
        ), // right x=1
        (
            &[(2, true), (11, true), (6, false), (10, false)],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            false,
        ), // back y=1, written reversed
        (
            &[(3, true), (8, true), (7, false), (11, false)],
            [0.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            false,
        ), // left x=0, written reversed
    ];
    let mut face_ids = Vec::new();
    for (loop_edges, origin, normal, forward) in faces.iter() {
        let mut oriented = Vec::new();
        let seq: Vec<(usize, bool)> = if *forward {
            loop_edges.to_vec()
        } else {
            loop_edges.iter().rev().map(|(e, o)| (*e, !o)).collect()
        };
        for (e, o) in seq {
            // Orientation is relative to the EDGE_CURVE direction (v1 → v2).
            let flag = if o { ".T." } else { ".F." };
            oriented.push(add(format!("ORIENTED_EDGE('',*,*,#{},{flag})", edges[e])));
        }
        let list: Vec<String> = oriented.iter().map(|o| format!("#{o}")).collect();
        let lp = add(format!("EDGE_LOOP('',({}))", list.join(",")));
        let bound = add(format!(
            "FACE_BOUND('',#{lp},{})",
            if *forward { ".T." } else { ".F." }
        ));
        let p = add(format!(
            "CARTESIAN_POINT('',({},{},{}))",
            origin[0], origin[1], origin[2]
        ));
        let d = add(format!(
            "DIRECTION('',({},{},{}))",
            normal[0], normal[1], normal[2]
        ));
        let pl = add(format!("AXIS2_PLACEMENT_3D('',#{p},#{d},$)"));
        let plane = add(format!("PLANE('',#{pl})"));
        face_ids.push(add(format!("ADVANCED_FACE('',(#{bound}),#{plane},.T.)")));
    }
    let list: Vec<String> = face_ids.iter().map(|f| format!("#{f}")).collect();
    let shell = add(format!("CLOSED_SHELL('',({}))", list.join(",")));
    let solid = add(format!("MANIFOLD_SOLID_BREP('cube',#{shell})"));
    let mm = add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )".into());
    let measure = add(format!(
        "LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#{mm})"
    ));
    let inch = add(format!(
        "( CONVERSION_BASED_UNIT('INCH',#{measure}) LENGTH_UNIT() NAMED_UNIT(*) )"
    ));
    let deg_measure =
        add("PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.0174532925199),#999)".into());
    let deg = add(format!(
        "( CONVERSION_BASED_UNIT('DEGREE',#{deg_measure}) NAMED_UNIT(*) PLANE_ANGLE_UNIT() )"
    ));
    let ctx = add(format!(
        "( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{inch},#{deg})) REPRESENTATION_CONTEXT('','') )"
    ));
    let rep = add(format!(
        "ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{solid}),#{ctx})"
    ));
    let prod = add("PRODUCT('part','part','',())".into());
    let pdf = add(format!("PRODUCT_DEFINITION_FORMATION('','',#{prod})"));
    let pd = add(format!("PRODUCT_DEFINITION('','',#{pdf},$)"));
    let pds = add(format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
    add(format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
    s.push_str("#999 = ( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) );\n");
    s.push_str("ENDSEC;\nEND-ISO-10303-21;\n");

    let r = read_step(&s, Tolerance::default()).expect("parse");
    assert_eq!(r.bodies.len(), 1, "{:?}", r.warnings);
    let body = &r.bodies[0].body;
    assert_eq!(r.bodies[0].name, "cube");
    let issues = cad_brep::validate::validate(body);
    assert!(issues.is_empty(), "{issues:?}\n{:?}", r.warnings);
    assert_eq!(body.faces.len(), 6);
    assert_eq!(body.edges.len(), 12);
    assert_eq!(body.vertices.len(), 8);
    assert_volume(body, 25.4f64.powi(3), 1e-9);
    let bb = body.bbox();
    assert!(
        (bb.max.x - 25.4).abs() < 1e-9 && bb.min.z.abs() < 1e-9,
        "{bb:?}"
    );
}
