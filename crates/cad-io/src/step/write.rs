//! STEP AP214 writer: exact analytic surfaces and curves where the kernel
//! has them, NURBS otherwise. Pcurves are not written; readers recompute
//! them.

use cad_brep::{Body, EdgeId, FaceId, VertexId};
use cad_geom::{Curve3, Nurbs, NurbsSurface, Surface, TessTol};
use cad_math::{Frame, Point3, Vec3};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

/// Export options.
#[derive(Clone, Debug)]
pub struct StepOptions {
    /// Product name written to the file (empty = name of the first body).
    pub product_name: String,
    /// Author.
    pub author: String,
    /// Organisation.
    pub organization: String,
    /// Tolerance used when curves have to be approximated.
    pub tess: TessTol,
    /// Timestamp (ISO 8601) written to the header; empty = none.
    pub timestamp: String,
}

impl Default for StepOptions {
    fn default() -> Self {
        Self {
            product_name: String::new(),
            author: String::new(),
            organization: String::new(),
            tess: TessTol::fine(),
            timestamp: String::new(),
        }
    }
}

struct W {
    lines: Vec<String>,
    next: u64,
}

impl W {
    fn new() -> Self {
        Self {
            lines: Vec::new(),
            next: 1,
        }
    }

    fn add(&mut self, body: String) -> u64 {
        let id = self.next;
        self.next += 1;
        self.lines.push(format!("#{id} = {body};"));
        id
    }

    fn point(&mut self, p: Point3) -> u64 {
        self.add(format!(
            "CARTESIAN_POINT('',({},{},{}))",
            real(p.x),
            real(p.y),
            real(p.z)
        ))
    }

    fn dir(&mut self, v: Vec3) -> u64 {
        let v = v.normalize_or_zero();
        self.add(format!(
            "DIRECTION('',({},{},{}))",
            real(v.x),
            real(v.y),
            real(v.z)
        ))
    }

    fn placement(&mut self, f: &Frame) -> u64 {
        let o = self.point(f.origin);
        let z = self.dir(f.z);
        let x = self.dir(f.x);
        self.add(format!("AXIS2_PLACEMENT_3D('',#{o},#{z},#{x})"))
    }
}

/// Formats a real for STEP: always with a decimal point, never NaN.
fn real(v: f64) -> String {
    if !v.is_finite() {
        return "0.".into();
    }
    let v = if v.abs() < 1e-300 { 0.0 } else { v };
    let mut s = if v.abs() >= 1e15 || (v != 0.0 && v.abs() < 1e-6) {
        let s = format!("{v:.12E}");
        // Trim trailing zeros in the mantissa.
        match s.split_once('E') {
            Some((m, e)) => format!("{}E{}", trim_zeros(m), e),
            None => s,
        }
    } else {
        trim_zeros(&format!("{v:.12}"))
    };
    if !s.contains('.') {
        if let Some(pos) = s.find('E') {
            s.insert(pos, '.');
        } else {
            s.push('.');
        }
    }
    s
}

fn trim_zeros(s: &str) -> String {
    if !s.contains('.') {
        return s.to_string();
    }
    let t = s.trim_end_matches('0');
    if t.ends_with('.') {
        format!("{t}0")
    } else {
        t.to_string()
    }
}

fn escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\'' => "''".to_string(),
            c if c.is_ascii() && !c.is_control() => c.to_string(),
            c => format!("\\X2\\{:04X}\\X0\\", c as u32),
        })
        .collect()
}

fn real_list(v: &[f64]) -> String {
    let items: Vec<String> = v.iter().map(|x| real(*x)).collect();
    format!("({})", items.join(","))
}

fn int_list(v: &[usize]) -> String {
    let items: Vec<String> = v.iter().map(|x| x.to_string()).collect();
    format!("({})", items.join(","))
}

fn ref_list(v: &[u64]) -> String {
    let items: Vec<String> = v.iter().map(|x| format!("#{x}")).collect();
    format!("({})", items.join(","))
}

/// Distinct knots and multiplicities.
fn knot_mults(knots: &[f64]) -> (Vec<f64>, Vec<usize>) {
    let mut ks: Vec<f64> = Vec::new();
    let mut ms: Vec<usize> = Vec::new();
    for &k in knots {
        if let Some(last) = ks.last()
            && (k - *last).abs() <= 1e-12
        {
            *ms.last_mut().unwrap() += 1;
        } else {
            ks.push(k);
            ms.push(1);
        }
    }
    (ks, ms)
}

fn write_nurbs_curve(w: &mut W, n: &Nurbs) -> u64 {
    let pts: Vec<u64> = (0..n.ctrl.len()).map(|i| w.point(n.point(i))).collect();
    let (ks, ms) = knot_mults(&n.knots);
    let closed = if n.is_closed(1e-9) { ".T." } else { ".F." };
    if n.is_rational() {
        let weights: Vec<f64> = n.ctrl.iter().map(|c| c.w).collect();
        w.add(format!(
            "( BOUNDED_CURVE() B_SPLINE_CURVE({},{},.UNSPECIFIED.,{closed},.F.) B_SPLINE_CURVE_WITH_KNOTS({},{},.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE({}) REPRESENTATION_ITEM('') )",
            n.degree,
            ref_list(&pts),
            int_list(&ms),
            real_list(&ks),
            real_list(&weights)
        ))
    } else {
        w.add(format!(
            "B_SPLINE_CURVE_WITH_KNOTS('',{},{},.UNSPECIFIED.,{closed},.F.,{},{},.UNSPECIFIED.)",
            n.degree,
            ref_list(&pts),
            int_list(&ms),
            real_list(&ks)
        ))
    }
}

fn write_nurbs_surface(w: &mut W, s: &NurbsSurface) -> u64 {
    let mut rows: Vec<String> = Vec::with_capacity(s.nu);
    let mut weights: Vec<String> = Vec::with_capacity(s.nu);
    let rational = s.ctrl.iter().any(|c| (c.w - 1.0).abs() > 1e-12);
    for i in 0..s.nu {
        let ids: Vec<u64> = (0..s.nv).map(|j| w.point(s.point(i, j))).collect();
        rows.push(ref_list(&ids));
        if rational {
            let ws: Vec<f64> = (0..s.nv).map(|j| s.ctrl[i * s.nv + j].w).collect();
            weights.push(real_list(&ws));
        }
    }
    let (ku, mu) = knot_mults(&s.knots_u);
    let (kv, mv) = knot_mults(&s.knots_v);
    let pts = format!("({})", rows.join(","));
    if rational {
        w.add(format!(
            "( BOUNDED_SURFACE() B_SPLINE_SURFACE({},{},{pts},.UNSPECIFIED.,.F.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS({},{},{},{},.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({})) REPRESENTATION_ITEM('') SURFACE() )",
            s.degree_u,
            s.degree_v,
            int_list(&mu),
            int_list(&mv),
            real_list(&ku),
            real_list(&kv),
            weights.join(",")
        ))
    } else {
        w.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',{},{},{pts},.UNSPECIFIED.,.F.,.F.,.F.,{},{},{},{},.UNSPECIFIED.)",
            s.degree_u,
            s.degree_v,
            int_list(&mu),
            int_list(&mv),
            real_list(&ku),
            real_list(&kv)
        ))
    }
}

fn write_surface(w: &mut W, s: &Surface) -> u64 {
    match s {
        Surface::Plane(p) => {
            let pl = w.placement(&p.frame);
            w.add(format!("PLANE('',#{pl})"))
        }
        Surface::Cylinder(c) => {
            let pl = w.placement(&c.frame);
            w.add(format!("CYLINDRICAL_SURFACE('',#{pl},{})", real(c.radius)))
        }
        Surface::Cone(c) => {
            // STEP semi-angles are positive: a narrowing cone is written with
            // its axis flipped (u → −u, v → −v leaves the normal unchanged).
            let (frame, angle) = if c.half_angle < 0.0 {
                (
                    Frame {
                        origin: c.frame.origin,
                        x: c.frame.x,
                        y: -c.frame.y,
                        z: -c.frame.z,
                    },
                    -c.half_angle,
                )
            } else {
                (c.frame, c.half_angle)
            };
            let pl = w.placement(&frame);
            w.add(format!(
                "CONICAL_SURFACE('',#{pl},{},{})",
                real(c.radius),
                real(angle)
            ))
        }
        Surface::Sphere(s) => {
            let pl = w.placement(&s.frame);
            w.add(format!("SPHERICAL_SURFACE('',#{pl},{})", real(s.radius)))
        }
        Surface::Torus(t) => {
            let pl = w.placement(&t.frame);
            w.add(format!(
                "TOROIDAL_SURFACE('',#{pl},{},{})",
                real(t.major),
                real(t.minor)
            ))
        }
        Surface::BSpline(n) => write_nurbs_surface(w, n),
    }
}

/// Writes the 3D curve of an edge, trimmed to the edge so that the vertex
/// positions lie on it.
fn write_edge_curve(w: &mut W, body: &Body, e: EdgeId, tess: &TessTol) -> u64 {
    let edge = &body.edges[e];
    let iv = edge.interval;
    match &edge.curve {
        Curve3::Line(l) => {
            let p = w.point(l.at(iv.t0));
            let d = w.dir(l.dir);
            let v = w.add(format!("VECTOR('',#{d},1.)"));
            w.add(format!("LINE('',#{p},#{v})"))
        }
        Curve3::Circle(c) => {
            let pl = w.placement(&c.frame);
            w.add(format!("CIRCLE('',#{pl},{})", real(c.radius)))
        }
        Curve3::Ellipse(el) => {
            let pl = w.placement(&el.frame);
            w.add(format!("ELLIPSE('',#{pl},{},{})", real(el.a), real(el.b)))
        }
        Curve3::BSpline(n) => {
            let d = n.domain();
            let trimmed = if (iv.t0 - d.t0).abs() > 1e-12 || (iv.t1 - d.t1).abs() > 1e-12 {
                n.trimmed(iv.t0, iv.t1)
            } else {
                n.clone()
            };
            write_nurbs_curve(w, &trimmed)
        }
        Curve3::Polyline(pl) => {
            let mut pts: Vec<Point3> = vec![pl.at(iv.t0)];
            let first = iv.t0.floor() as usize + 1;
            let last = iv.t1.ceil() as usize;
            for i in first..last {
                if (i as f64) > iv.t0 && (i as f64) < iv.t1 {
                    pts.push(pl.points[i.min(pl.points.len() - 1)]);
                }
            }
            pts.push(pl.at(iv.t1));
            if pts.len() == 2 && pts[0].distance(pts[1]) < 1e-12 {
                let _ = tess;
            }
            let ids: Vec<u64> = pts.into_iter().map(|p| w.point(p)).collect();
            w.add(format!("POLYLINE('',{})", ref_list(&ids)))
        }
    }
}

struct BodyWriter<'a> {
    body: &'a Body,
    vertices: HashMap<VertexId, u64>,
    edges: HashMap<EdgeId, u64>,
}

impl BodyWriter<'_> {
    fn vertex(&mut self, w: &mut W, v: VertexId) -> u64 {
        if let Some(&id) = self.vertices.get(&v) {
            return id;
        }
        let p = w.point(self.body.vertices[v].point);
        let id = w.add(format!("VERTEX_POINT('',#{p})"));
        self.vertices.insert(v, id);
        id
    }

    fn edge(&mut self, w: &mut W, e: EdgeId, tess: &TessTol) -> u64 {
        if let Some(&id) = self.edges.get(&e) {
            return id;
        }
        let edge = &self.body.edges[e];
        let v1 = self.vertex(w, edge.start);
        let v2 = self.vertex(w, edge.end);
        let c = write_edge_curve(w, self.body, e, tess);
        let id = w.add(format!("EDGE_CURVE('',#{v1},#{v2},#{c},.T.)"));
        self.edges.insert(e, id);
        id
    }

    fn face(&mut self, w: &mut W, f: FaceId, tess: &TessTol) -> Option<u64> {
        let face = &self.body.faces[f];
        let mut bounds = Vec::new();
        for (li, &l) in face.loops.iter().enumerate() {
            let lp = &self.body.loops[l];
            let mut oriented = Vec::new();
            for &c in &lp.coedges {
                let ce = &self.body.coedges[c];
                if self.body.edges[ce.edge].degenerate {
                    continue;
                }
                let e = self.edge(w, ce.edge, tess);
                let o = if ce.forward { ".T." } else { ".F." };
                oriented.push(w.add(format!("ORIENTED_EDGE('',*,*,#{e},{o})")));
            }
            if oriented.is_empty() {
                continue;
            }
            let loop_id = w.add(format!("EDGE_LOOP('',{})", ref_list(&oriented)));
            let kind = if li == 0 || lp.outer {
                "FACE_OUTER_BOUND"
            } else {
                "FACE_BOUND"
            };
            bounds.push(w.add(format!("{kind}('',#{loop_id},.T.)")));
        }
        if bounds.is_empty() {
            return None;
        }
        let s = write_surface(w, &face.surface);
        let sense = if face.same_sense { ".T." } else { ".F." };
        Some(w.add(format!(
            "ADVANCED_FACE('',{},#{s},{sense})",
            ref_list(&bounds)
        )))
    }
}

/// Writes a solid or sheet body, returning the representation item ids.
fn write_body(w: &mut W, body: &Body, name: &str, tess: &TessTol) -> Vec<u64> {
    let mut bw = BodyWriter {
        body,
        vertices: HashMap::new(),
        edges: HashMap::new(),
    };
    let mut closed_shells = Vec::new();
    let mut open_shells = Vec::new();
    for (_, shell) in body.shells.iter() {
        let faces: Vec<u64> = shell
            .faces
            .iter()
            .filter_map(|&f| bw.face(w, f, tess))
            .collect();
        if faces.is_empty() {
            continue;
        }
        if shell.closed {
            closed_shells.push(w.add(format!("CLOSED_SHELL('',{})", ref_list(&faces))));
        } else {
            open_shells.push(w.add(format!("OPEN_SHELL('',{})", ref_list(&faces))));
        }
    }
    // Faces not in any shell.
    let loose: Vec<u64> = body
        .faces
        .iter()
        .filter(|(_, f)| f.shell.is_none())
        .filter_map(|(id, _)| bw.face(w, id, tess))
        .collect();
    if !loose.is_empty() {
        open_shells.push(w.add(format!("OPEN_SHELL('',{})", ref_list(&loose))));
    }
    let mut items = Vec::new();
    if let Some((&outer, voids)) = closed_shells.split_first() {
        if voids.is_empty() {
            items.push(w.add(format!("MANIFOLD_SOLID_BREP('{}',#{outer})", escape(name))));
        } else {
            let oriented: Vec<u64> = voids
                .iter()
                .map(|&v| w.add(format!("ORIENTED_CLOSED_SHELL('',*,#{v},.F.)")))
                .collect();
            items.push(w.add(format!(
                "BREP_WITH_VOIDS('{}',#{outer},{})",
                escape(name),
                ref_list(&oriented)
            )));
        }
    }
    if !open_shells.is_empty() {
        items.push(w.add(format!(
            "SHELL_BASED_SURFACE_MODEL('{}',{})",
            escape(name),
            ref_list(&open_shells)
        )));
    }
    items
}

/// Writes bodies as a STEP AP214 file (one product with every body as a
/// representation item).
pub fn write_step(bodies: &[(String, &Body)], opts: &StepOptions) -> String {
    let mut w = W::new();
    let app_ctx =
        w.add("APPLICATION_CONTEXT('core data for automotive mechanical design processes')".into());
    w.add(format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2010,#{app_ctx})"));
    let prod_ctx = w.add(format!("PRODUCT_CONTEXT('',#{app_ctx},'mechanical')"));
    let product_name = if opts.product_name.is_empty() {
        bodies
            .first()
            .map(|(n, _)| n.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("DeuteriumCAD part")
            .to_string()
    } else {
        opts.product_name.clone()
    };
    let name = escape(&product_name);
    let product = w.add(format!("PRODUCT('{name}','{name}','',(#{prod_ctx}))"));
    w.add(format!(
        "PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,(#{product}))"
    ));
    let formation = w.add(format!(
        "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('','',#{product},.NOT_KNOWN.)"
    ));
    let pd_ctx = w.add(format!(
        "PRODUCT_DEFINITION_CONTEXT('part definition',#{app_ctx},'design')"
    ));
    let pd = w.add(format!(
        "PRODUCT_DEFINITION('design','',#{formation},#{pd_ctx})"
    ));
    let pds = w.add(format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));

    let len_unit = w.add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )".into());
    let ang_unit = w.add("( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) )".into());
    let sa_unit = w.add("( NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT() )".into());
    let unc = w.add(format!(
        "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-06),#{len_unit},'distance_accuracy_value','confusion accuracy')"
    ));
    let ctx = w.add(format!(
        "( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc})) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{len_unit},#{ang_unit},#{sa_unit})) REPRESENTATION_CONTEXT('Context #1','3D Context with UNIT and UNCERTAINTY') )"
    ));
    let origin = w.placement(&Frame {
        origin: Point3::ZERO,
        x: Vec3::X,
        y: Vec3::Y,
        z: Vec3::Z,
    });
    let mut items = vec![origin];
    for (name, body) in bodies {
        items.extend(write_body(&mut w, body, name, &opts.tess));
    }
    let rep = w.add(format!(
        "ADVANCED_BREP_SHAPE_REPRESENTATION('{name}',{},#{ctx})",
        ref_list(&items)
    ));
    w.add(format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));

    let mut out = String::new();
    out.push_str("ISO-10303-21;\nHEADER;\n");
    let _ = writeln!(out, "FILE_DESCRIPTION(('DeuteriumCAD model'),'2;1');");
    let _ = writeln!(
        out,
        "FILE_NAME('{}.step','{}',('{}'),('{}'),'DeuteriumCAD {}','DeuteriumCAD','');",
        name,
        escape(&opts.timestamp),
        escape(&opts.author),
        escape(&opts.organization),
        env!("CARGO_PKG_VERSION")
    );
    out.push_str("FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n");
    for l in &w.lines {
        out.push_str(l);
        out.push('\n');
    }
    out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    out
}

/// Writes bodies to a STEP file.
pub fn write_step_file(
    path: &Path,
    bodies: &[(String, &Body)],
    opts: &StepOptions,
) -> std::io::Result<()> {
    std::fs::write(path, write_step(bodies, opts))
}
