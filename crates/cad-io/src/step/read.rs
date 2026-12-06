//! STEP reader: translates Part 21 entity tables into B-rep bodies.
//!
//! Supported: `MANIFOLD_SOLID_BREP`, `BREP_WITH_VOIDS`, `FACETED_BREP`,
//! `SHELL_BASED_SURFACE_MODEL`; faces on planes, cylinders, cones,
//! spheres, tori, B-spline surfaces (rational or not), surfaces of
//! revolution and linear extrusion; edges on lines, circles, ellipses,
//! B-spline curves, polylines and trimmed/surface/seam curves; assembly
//! structure (`NEXT_ASSEMBLY_USAGE_OCCURRENCE` with item-defined
//! transformations) and `MAPPED_ITEM` instancing; length and angle units.
//! Pcurves are recomputed by the kernel, for all faces of a shell in
//! parallel (the file's own `PCURVE`s are not read). Gaps at surface poles
//! and apexes are closed with degenerate edges.

use super::p21::{self, Entity, Param, StepFile};
use crate::{ImportResult, ImportedBody, IoError, IoResult};
use cad_brep::{Body, EdgeId, FaceId, LoopId, TopoName, VertexId};
use cad_geom::{
    Circle3, Cone, Curve3, Cylinder, Ellipse3, Line3, Nurbs, NurbsSurface, PlaneSurface, Polyline3,
    Sphere, Surface, TessTol, Torus,
};
use cad_math::{DVec4, Frame, Interval, Point3, Tolerance, Transform, Vec2, Vec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::path::Path;

type R<T> = Result<T, String>;

fn arg(args: &[Param], i: usize) -> R<&Param> {
    args.get(i).ok_or_else(|| format!("missing argument {i}"))
}

fn arg_ref(args: &[Param], i: usize) -> R<u64> {
    arg(args, i)?
        .as_ref()
        .ok_or_else(|| format!("argument {i} is not an entity reference"))
}

fn arg_f64(args: &[Param], i: usize) -> R<f64> {
    arg(args, i)?
        .as_f64()
        .ok_or_else(|| format!("argument {i} is not a number"))
}

fn arg_bool(args: &[Param], i: usize, default: bool) -> bool {
    args.get(i).and_then(Param::as_bool).unwrap_or(default)
}

struct Reader<'a> {
    f: &'a StepFile,
    tol: Tolerance,
    warnings: Vec<String>,
    /// Length scale to millimetres of the representation being read.
    scale: f64,
    /// Angle scale to radians.
    angle_scale: f64,
    points: HashMap<u64, Point3>,
    dirs: HashMap<u64, Vec3>,
    frames: HashMap<u64, Frame>,
    curves: HashMap<u64, (Curve3, bool)>,
    surfaces: HashMap<u64, Surface>,
    ctx_units: HashMap<u64, (f64, f64)>,
    /// Representations linked to each representation without a
    /// transformation, in file order (built once by `index_structure`).
    rep_links: HashMap<u64, Vec<u64>>,
    /// `PRODUCT_DEFINITION_SHAPE`s by the definition they describe.
    pds_by_def: HashMap<u64, Vec<u64>>,
    /// `CONTEXT_DEPENDENT_SHAPE_REPRESENTATION`s by their shape.
    cdsr_by_pds: HashMap<u64, Vec<u64>>,
}

/// A face read from the file but not yet added to the body.
struct FacePlan {
    face_id: u64,
    surface: Surface,
    same_sense: bool,
    loops: Vec<Vec<(EdgeId, bool)>>,
}

/// Topology maps while building one body.
struct Build {
    body: Body,
    vertices: HashMap<u64, VertexId>,
    edges: HashMap<u64, (EdgeId, bool)>,
    positions: cad_math::SpatialHash3<VertexId>,
    poly_edges: HashMap<(VertexId, VertexId), EdgeId>,
}

impl<'a> Reader<'a> {
    fn new(f: &'a StepFile, tol: Tolerance) -> Self {
        Self {
            f,
            tol,
            warnings: Vec::new(),
            scale: 1.0,
            angle_scale: 1.0,
            points: HashMap::new(),
            dirs: HashMap::new(),
            frames: HashMap::new(),
            curves: HashMap::new(),
            surfaces: HashMap::new(),
            ctx_units: HashMap::new(),
            rep_links: HashMap::new(),
            pds_by_def: HashMap::new(),
            cdsr_by_pds: HashMap::new(),
        }
    }

    fn warn(&mut self, msg: String) {
        if self.warnings.len() < 200 {
            self.warnings.push(msg);
        }
    }

    fn ent(&self, id: u64) -> R<&'a Entity> {
        self.f
            .get(id)
            .ok_or_else(|| format!("#{id} does not exist"))
    }

    fn kind(&self, id: u64) -> &'a str {
        self.f.get(id).map(|e| e.kind()).unwrap_or("")
    }

    // ----- units -----------------------------------------------------

    fn si_prefix(p: Option<&str>) -> f64 {
        match p {
            Some("EXA") => 1e18,
            Some("PETA") => 1e15,
            Some("TERA") => 1e12,
            Some("GIGA") => 1e9,
            Some("MEGA") => 1e6,
            Some("KILO") => 1e3,
            Some("HECTO") => 1e2,
            Some("DECA") => 1e1,
            Some("DECI") => 1e-1,
            Some("CENTI") => 1e-2,
            Some("MILLI") => 1e-3,
            Some("MICRO") => 1e-6,
            Some("NANO") => 1e-9,
            Some("PICO") => 1e-12,
            _ => 1.0,
        }
    }

    /// Factor converting a quantity in `unit` to millimetres (lengths) or
    /// radians (angles).
    fn unit_factor(&self, unit: u64, depth: usize) -> R<f64> {
        if depth > 8 {
            return Err("unit definition loops".into());
        }
        let e = self.ent(unit)?;
        if let Some(si) = e.part("SI_UNIT") {
            let prefix = si.first().and_then(Param::as_enum);
            let name = si.get(1).and_then(Param::as_enum).unwrap_or("");
            let base = match name {
                "METRE" => 1000.0,
                "RADIAN" => 1.0,
                "DEGREE" => TAU / 360.0,
                _ => 1.0,
            };
            return Ok(Self::si_prefix(prefix) * base);
        }
        if let Some(cb) = e.part("CONVERSION_BASED_UNIT") {
            let measure = arg_ref(cb, 1)?;
            let m = self.ent(measure)?;
            let a = m.args();
            let value = arg_f64(a, 0)?;
            let base_unit = arg_ref(a, 1)?;
            return Ok(value * self.unit_factor(base_unit, depth + 1)?);
        }
        Ok(1.0)
    }

    /// (length scale, angle scale) of a representation context.
    fn context_units(&mut self, ctx: u64) -> (f64, f64) {
        if let Some(&u) = self.ctx_units.get(&ctx) {
            return u;
        }
        let mut len = 1.0;
        let mut ang = 1.0;
        if let Ok(e) = self.ent(ctx)
            && let Some(args) = e.part("GLOBAL_UNIT_ASSIGNED_CONTEXT")
        {
            for u in args.first().map(Param::ref_list).unwrap_or_default() {
                if let Ok(ue) = self.ent(u) {
                    if ue.is("LENGTH_UNIT") {
                        match self.unit_factor(u, 0) {
                            Ok(f) => len = f,
                            Err(m) => self.warn(format!("length unit: {m}")),
                        }
                    } else if ue.is("PLANE_ANGLE_UNIT") {
                        match self.unit_factor(u, 0) {
                            Ok(f) => ang = f,
                            Err(m) => self.warn(format!("angle unit: {m}")),
                        }
                    }
                }
            }
        }
        self.ctx_units.insert(ctx, (len, ang));
        (len, ang)
    }

    fn set_units_for_rep(&mut self, rep: u64) {
        let ctx = self
            .ent(rep)
            .ok()
            .and_then(|e| e.args().get(2).and_then(Param::as_ref));
        if let Some(ctx) = ctx {
            let (l, a) = self.context_units(ctx);
            if (l - self.scale).abs() > 1e-12 || (a - self.angle_scale).abs() > 1e-12 {
                // Geometry caches hold scaled values.
                self.points.clear();
                self.dirs.clear();
                self.frames.clear();
                self.curves.clear();
                self.surfaces.clear();
            }
            self.scale = l;
            self.angle_scale = a;
        }
    }

    // ----- basic geometry --------------------------------------------

    fn point(&mut self, id: u64) -> R<Point3> {
        if let Some(&p) = self.points.get(&id) {
            return Ok(p);
        }
        let e = self.ent(id)?;
        if !e.is("CARTESIAN_POINT") {
            return Err(format!("#{id} is a {}, expected CARTESIAN_POINT", e.kind()));
        }
        let c = e
            .part("CARTESIAN_POINT")
            .unwrap()
            .get(1)
            .map(Param::num_list)
            .unwrap_or_default();
        let p = Point3::new(
            c.first().copied().unwrap_or(0.0),
            c.get(1).copied().unwrap_or(0.0),
            c.get(2).copied().unwrap_or(0.0),
        ) * self.scale;
        self.points.insert(id, p);
        Ok(p)
    }

    fn dir(&mut self, id: u64) -> R<Vec3> {
        if let Some(&d) = self.dirs.get(&id) {
            return Ok(d);
        }
        let e = self.ent(id)?;
        if !e.is("DIRECTION") {
            return Err(format!("#{id} is a {}, expected DIRECTION", e.kind()));
        }
        let c = e
            .part("DIRECTION")
            .unwrap()
            .get(1)
            .map(Param::num_list)
            .unwrap_or_default();
        let d = Vec3::new(
            c.first().copied().unwrap_or(0.0),
            c.get(1).copied().unwrap_or(0.0),
            c.get(2).copied().unwrap_or(0.0),
        );
        let d = d
            .try_normalize()
            .ok_or_else(|| format!("#{id}: zero direction"))?;
        self.dirs.insert(id, d);
        Ok(d)
    }

    fn vector(&mut self, id: u64) -> R<Vec3> {
        let e = self.ent(id)?;
        match e.kind() {
            "VECTOR" => {
                let a = e.args();
                let d = self.dir(arg_ref(a, 1)?)?;
                let m = arg_f64(a, 2)?;
                Ok(d * m * self.scale)
            }
            "DIRECTION" => self.dir(id),
            k => Err(format!("#{id} is a {k}, expected VECTOR")),
        }
    }

    fn placement(&mut self, id: u64) -> R<Frame> {
        if let Some(&f) = self.frames.get(&id) {
            return Ok(f);
        }
        let e = self.ent(id)?;
        let a = e
            .part("AXIS2_PLACEMENT_3D")
            .or_else(|| e.part("AXIS1_PLACEMENT"))
            .ok_or_else(|| format!("#{id} is a {}, expected AXIS2_PLACEMENT_3D", e.kind()))?;
        let origin = self.point(arg_ref(a, 1)?)?;
        let z = match a.get(2).and_then(Param::as_ref) {
            Some(r) => self.dir(r)?,
            None => Vec3::Z,
        };
        let frame = match a.get(3).and_then(Param::as_ref) {
            Some(r) => {
                let x = self.dir(r)?;
                Frame::from_normal_x(origin, z, x)
            }
            None => Frame::from_normal(origin, z),
        };
        self.frames.insert(id, frame);
        Ok(frame)
    }

    fn axis1(&mut self, id: u64) -> R<(Point3, Vec3)> {
        let e = self.ent(id)?;
        let a = e
            .part("AXIS1_PLACEMENT")
            .ok_or_else(|| format!("#{id} is a {}, expected AXIS1_PLACEMENT", e.kind()))?;
        let origin = self.point(arg_ref(a, 1)?)?;
        let z = match a.get(2).and_then(Param::as_ref) {
            Some(r) => self.dir(r)?,
            None => Vec3::Z,
        };
        Ok((origin, z))
    }

    // ----- B-splines -------------------------------------------------

    fn expand_knots(mults: &[f64], knots: &[f64]) -> Vec<f64> {
        let mut out = Vec::new();
        for (m, k) in mults.iter().zip(knots) {
            for _ in 0..(m.round().max(0.0) as usize) {
                out.push(*k);
            }
        }
        out
    }

    fn bspline_curve(&mut self, e: &Entity) -> R<Nurbs> {
        // Degree and points.
        let (degree, pts_param, offset_part): (usize, &Param, Option<&[Param]>) =
            if let Some(a) = e.part("B_SPLINE_CURVE") {
                (arg_f64(a, 0)? as usize, arg(a, 1)?, None)
            } else if let Some(a) = e.part("B_SPLINE_CURVE_WITH_KNOTS") {
                (arg_f64(a, 1)? as usize, arg(a, 2)?, Some(a))
            } else {
                return Err("not a B-spline curve".into());
            };
        let ids = pts_param.ref_list();
        let n = ids.len();
        if n < degree + 1 {
            return Err("B-spline curve has too few control points".into());
        }
        let mut ctrl: Vec<DVec4> = Vec::with_capacity(n);
        for id in &ids {
            let p = self.point(*id)?;
            ctrl.push(DVec4::new(p.x, p.y, p.z, 1.0));
        }
        if let Some(w) = e.part("RATIONAL_B_SPLINE_CURVE") {
            let ws = w.first().map(Param::num_list).unwrap_or_default();
            if ws.len() == n {
                for (c, w) in ctrl.iter_mut().zip(ws) {
                    *c = DVec4::new(c.x * w, c.y * w, c.z * w, w);
                }
            }
        }
        let knots = if let Some(a) = offset_part {
            Self::expand_knots(&arg(a, 6)?.num_list(), &arg(a, 7)?.num_list())
        } else if let Some(a) = e.part("B_SPLINE_CURVE_WITH_KNOTS") {
            Self::expand_knots(&arg(a, 0)?.num_list(), &arg(a, 1)?.num_list())
        } else if e.is("QUASI_UNIFORM_CURVE") || e.is("BEZIER_CURVE") {
            cad_geom::nurbs::clamped_uniform_knots(degree, n)
        } else if e.is("UNIFORM_CURVE") {
            (0..n + degree + 1)
                .map(|i| i as f64 - degree as f64)
                .collect()
        } else {
            return Err("B-spline curve without knots".into());
        };
        Nurbs::new(degree, knots, ctrl).map_err(|e| e.to_string())
    }

    fn bspline_surface(&mut self, e: &Entity) -> R<NurbsSurface> {
        let (du, dv, pts_param, simple): (usize, usize, &Param, Option<&[Param]>) =
            if let Some(a) = e.part("B_SPLINE_SURFACE") {
                (
                    arg_f64(a, 0)? as usize,
                    arg_f64(a, 1)? as usize,
                    arg(a, 2)?,
                    None,
                )
            } else if let Some(a) = e.part("B_SPLINE_SURFACE_WITH_KNOTS") {
                (
                    arg_f64(a, 1)? as usize,
                    arg_f64(a, 2)? as usize,
                    arg(a, 3)?,
                    Some(a),
                )
            } else {
                return Err("not a B-spline surface".into());
            };
        let rows = pts_param.as_list().ok_or("control points are not a list")?;
        let nu = rows.len();
        let nv = rows
            .first()
            .and_then(|r| r.as_list())
            .map(|r| r.len())
            .unwrap_or(0);
        if nu < du + 1 || nv < dv + 1 {
            return Err("B-spline surface has too few control points".into());
        }
        let mut ctrl: Vec<DVec4> = Vec::with_capacity(nu * nv);
        for row in rows {
            let ids = row.ref_list();
            if ids.len() != nv {
                return Err("ragged control net".into());
            }
            for id in ids {
                let p = self.point(id)?;
                ctrl.push(DVec4::new(p.x, p.y, p.z, 1.0));
            }
        }
        if let Some(w) = e.part("RATIONAL_B_SPLINE_SURFACE")
            && let Some(wrows) = w.first().and_then(Param::as_list)
        {
            let mut k = 0;
            for wr in wrows {
                for wv in wr.num_list() {
                    if k < ctrl.len() {
                        let c = ctrl[k];
                        ctrl[k] = DVec4::new(c.x * wv, c.y * wv, c.z * wv, wv);
                    }
                    k += 1;
                }
            }
        }
        let (ku, kv) = if let Some(a) = simple {
            (
                Self::expand_knots(&arg(a, 8)?.num_list(), &arg(a, 10)?.num_list()),
                Self::expand_knots(&arg(a, 9)?.num_list(), &arg(a, 11)?.num_list()),
            )
        } else if let Some(a) = e.part("B_SPLINE_SURFACE_WITH_KNOTS") {
            (
                Self::expand_knots(&arg(a, 0)?.num_list(), &arg(a, 2)?.num_list()),
                Self::expand_knots(&arg(a, 1)?.num_list(), &arg(a, 3)?.num_list()),
            )
        } else if e.is("QUASI_UNIFORM_SURFACE") || e.is("BEZIER_SURFACE") {
            (
                cad_geom::nurbs::clamped_uniform_knots(du, nu),
                cad_geom::nurbs::clamped_uniform_knots(dv, nv),
            )
        } else if e.is("UNIFORM_SURFACE") {
            (
                (0..nu + du + 1).map(|i| i as f64 - du as f64).collect(),
                (0..nv + dv + 1).map(|i| i as f64 - dv as f64).collect(),
            )
        } else {
            return Err("B-spline surface without knots".into());
        };
        NurbsSurface::new(du, dv, ku, kv, nu, nv, ctrl).map_err(|e| e.to_string())
    }

    // ----- curves ----------------------------------------------------

    /// A curve and whether its direction is reversed relative to the
    /// entity (trimmed curves with `sense_agreement = .F.`).
    fn curve(&mut self, id: u64) -> R<(Curve3, bool)> {
        if let Some(c) = self.curves.get(&id) {
            return Ok(c.clone());
        }
        let e = self.ent(id)?;
        let out: (Curve3, bool) = match e.kind() {
            "LINE" => {
                let a = e.args();
                let p = self.point(arg_ref(a, 1)?)?;
                let v = self.vector(arg_ref(a, 2)?)?;
                let dir = v.try_normalize().ok_or("line with zero direction")?;
                (Curve3::Line(Line3 { origin: p, dir }), false)
            }
            "CIRCLE" => {
                let a = e.args();
                let frame = self.placement(arg_ref(a, 1)?)?;
                let radius = arg_f64(a, 2)? * self.scale;
                (Curve3::Circle(Circle3 { frame, radius }), false)
            }
            "ELLIPSE" => {
                let a = e.args();
                let frame = self.placement(arg_ref(a, 1)?)?;
                let sa = arg_f64(a, 2)? * self.scale;
                let sb = arg_f64(a, 3)? * self.scale;
                (
                    Curve3::Ellipse(Ellipse3 {
                        frame,
                        a: sa,
                        b: sb,
                    }),
                    false,
                )
            }
            "POLYLINE" => {
                let ids = arg(e.args(), 1)?.ref_list();
                let mut points = Vec::with_capacity(ids.len());
                for p in ids {
                    points.push(self.point(p)?);
                }
                if points.len() < 2 {
                    return Err("polyline with fewer than two points".into());
                }
                (Curve3::Polyline(Polyline3 { points }), false)
            }
            "TRIMMED_CURVE" => {
                let a = e.args();
                let (basis, rev) = self.curve(arg_ref(a, 1)?)?;
                let sense = arg_bool(a, 4, true);
                (basis, rev ^ !sense)
            }
            "SURFACE_CURVE" | "SEAM_CURVE" | "BOUNDED_SURFACE_CURVE" | "INTERSECTION_CURVE" => {
                let a = e.args();
                self.curve(arg_ref(a, 1)?)?
            }
            "COMPOSITE_CURVE" | "COMPOSITE_CURVE_ON_SURFACE" | "BOUNDED_COMPOSITE_CURVE" => {
                let segs = arg(e.args(), 1)?.ref_list();
                let mut points: Vec<Point3> = Vec::new();
                for s in segs {
                    let se = self.ent(s)?;
                    let sa = se.args();
                    let same = arg_bool(sa, 1, true);
                    let (c, rev) = self.curve(arg_ref(sa, 2)?)?;
                    let dom = c.domain();
                    if !dom.t0.is_finite() || !dom.t1.is_finite() {
                        return Err("composite curve with unbounded segment".into());
                    }
                    let params = c.tessellate(dom, &TessTol::fine());
                    let mut pts: Vec<Point3> = params.iter().map(|&t| c.eval(t)).collect();
                    if same == rev {
                        pts.reverse();
                    }
                    if let Some(last) = points.last()
                        && let Some(first) = pts.first()
                        && last.distance(*first) < self.tol.linear * 10.0
                    {
                        pts.remove(0);
                    }
                    points.extend(pts);
                }
                self.warn(format!("#{id}: composite curve approximated by a polyline"));
                (Curve3::Polyline(Polyline3 { points }), false)
            }
            _ if e.is("B_SPLINE_CURVE") || e.is("B_SPLINE_CURVE_WITH_KNOTS") => {
                (Curve3::BSpline(self.bspline_curve(e)?), false)
            }
            k => return Err(format!("unsupported curve type {k}")),
        };
        self.curves.insert(id, out.clone());
        Ok(out)
    }

    /// A bounded NURBS version of a curve (for swept surfaces).
    fn bounded_nurbs(&mut self, id: u64) -> R<Nurbs> {
        let (c, _) = self.curve(id)?;
        let d = c.domain();
        if !d.t0.is_finite() || !d.t1.is_finite() {
            return Err("unbounded generatrix".into());
        }
        Ok(c.to_bspline(d, &TessTol::fine()))
    }

    // ----- surfaces --------------------------------------------------

    fn surface(&mut self, id: u64, hint: &[Point3]) -> R<Surface> {
        if let Some(s) = self.surfaces.get(&id) {
            return Ok(s.clone());
        }
        let e = self.ent(id)?;
        let s = match e.kind() {
            "PLANE" => {
                let frame = self.placement(arg_ref(e.args(), 1)?)?;
                Surface::Plane(PlaneSurface { frame })
            }
            "CYLINDRICAL_SURFACE" => {
                let a = e.args();
                let frame = self.placement(arg_ref(a, 1)?)?;
                Surface::Cylinder(Cylinder {
                    frame,
                    radius: arg_f64(a, 2)? * self.scale,
                })
            }
            "CONICAL_SURFACE" => {
                let a = e.args();
                let frame = self.placement(arg_ref(a, 1)?)?;
                let radius = arg_f64(a, 2)? * self.scale;
                let half_angle = arg_f64(a, 3)? * self.angle_scale;
                Surface::Cone(Cone {
                    frame,
                    radius,
                    half_angle,
                })
            }
            "SPHERICAL_SURFACE" => {
                let a = e.args();
                let frame = self.placement(arg_ref(a, 1)?)?;
                Surface::Sphere(Sphere {
                    frame,
                    radius: arg_f64(a, 2)? * self.scale,
                })
            }
            "TOROIDAL_SURFACE" | "DEGENERATE_TOROIDAL_SURFACE" => {
                let a = e.args();
                let frame = self.placement(arg_ref(a, 1)?)?;
                Surface::Torus(Torus {
                    frame,
                    major: arg_f64(a, 2)? * self.scale,
                    minor: arg_f64(a, 3)? * self.scale,
                })
            }
            "RECTANGULAR_TRIMMED_SURFACE" | "CURVE_BOUNDED_SURFACE" => {
                let basis = arg_ref(e.args(), 1)?;
                self.surface(basis, hint)?
            }
            "SURFACE_OF_REVOLUTION" => {
                let a = e.args();
                let curve_id = arg_ref(a, 1)?;
                let (origin, axis) = self.axis1(arg_ref(a, 2)?)?;
                self.revolved(curve_id, origin, axis)?
            }
            "SURFACE_OF_LINEAR_EXTRUSION" => {
                let a = e.args();
                let curve_id = arg_ref(a, 1)?;
                let v = self.vector(arg_ref(a, 2)?)?;
                self.extruded(curve_id, v, hint)?
            }
            _ if e.is("B_SPLINE_SURFACE") || e.is("B_SPLINE_SURFACE_WITH_KNOTS") => {
                Surface::BSpline(self.bspline_surface(e)?)
            }
            k => return Err(format!("unsupported surface type {k}")),
        };
        self.surfaces.insert(id, s.clone());
        Ok(s)
    }

    fn revolved(&mut self, curve_id: u64, origin: Point3, axis: Vec3) -> R<Surface> {
        let (c, _) = self.curve(curve_id)?;
        let tol = self.tol;
        match &c {
            Curve3::Line(l) => {
                let cross = l.dir.cross(axis).length();
                let rel = l.origin - origin;
                if cross < 1e-9 {
                    // Parallel: cylinder.
                    let radial = rel - axis * rel.dot(axis);
                    let r = radial.length();
                    if r > tol.linear {
                        let frame = Frame::from_normal_x(origin, axis, radial.normalize());
                        return Ok(Surface::Cylinder(Cylinder { frame, radius: r }));
                    }
                }
                // Coplanar with the axis: cone (or plane when perpendicular).
                let coplanar = rel.dot(l.dir.cross(axis)).abs() < tol.linear * 10.0;
                if coplanar {
                    if l.dir.dot(axis).abs() < 1e-9 {
                        let frame = Frame::from_normal(origin + axis * rel.dot(axis), axis);
                        return Ok(Surface::Plane(PlaneSurface { frame }));
                    }
                    // Apex: point on the line closest to the axis.
                    let d = l.dir;
                    let (p0, q0) = (l.origin, origin);
                    let w = p0 - q0;
                    let a = d.dot(d);
                    let b = d.dot(axis);
                    let c2 = axis.dot(axis);
                    let dd = d.dot(w);
                    let e = axis.dot(w);
                    let den = a * c2 - b * b;
                    let s = if den.abs() < 1e-14 {
                        0.0
                    } else {
                        (b * e - c2 * dd) / den
                    };
                    let apex = p0 + d * s;
                    let cos = d.dot(axis).abs().min(1.0);
                    let half_angle = cos.acos();
                    let radial = (l.dir - axis * l.dir.dot(axis)).normalize_or_zero();
                    let frame = if radial.length() > 0.5 {
                        Frame::from_normal_x(apex, axis, radial)
                    } else {
                        Frame::from_normal(apex, axis)
                    };
                    // Points along +axis from the apex widen when the line
                    // leans outward in that direction.
                    let sign = if l.dir.dot(axis) * l.dir.dot(frame.x) >= 0.0 {
                        1.0
                    } else {
                        -1.0
                    };
                    return Ok(Surface::Cone(Cone {
                        frame,
                        radius: 0.0,
                        half_angle: sign * half_angle,
                    }));
                }
            }
            Curve3::Circle(ci) => {
                let n = ci.frame.z;
                let rel = ci.frame.origin - origin;
                let plane_contains_axis =
                    n.dot(axis).abs() < 1e-9 && rel.dot(n).abs() < tol.linear * 10.0;
                if plane_contains_axis {
                    let radial = rel - axis * rel.dot(axis);
                    let major = radial.length();
                    let centre = origin + axis * rel.dot(axis);
                    if major <= tol.linear {
                        return Ok(Surface::Sphere(Sphere {
                            frame: Frame::from_normal(centre, axis),
                            radius: ci.radius,
                        }));
                    }
                    let frame = Frame::from_normal_x(centre, axis, radial.normalize());
                    return Ok(Surface::Torus(Torus {
                        frame,
                        major,
                        minor: ci.radius,
                    }));
                }
            }
            _ => {}
        }
        let n = self.bounded_nurbs(curve_id)?;
        Ok(Surface::BSpline(cad_model::revolve::revolve_nurbs(
            &n, origin, axis, TAU,
        )))
    }

    fn extruded(&mut self, curve_id: u64, v: Vec3, hint: &[Point3]) -> R<Surface> {
        let (c, _) = self.curve(curve_id)?;
        let dir = v.try_normalize().ok_or("extrusion with zero vector")?;
        match &c {
            Curve3::Line(l) => {
                let n = l
                    .dir
                    .cross(dir)
                    .try_normalize()
                    .ok_or("extrusion of a line along itself")?;
                return Ok(Surface::Plane(PlaneSurface {
                    frame: Frame::from_normal_x(l.origin, n, l.dir),
                }));
            }
            Curve3::Circle(ci) if ci.frame.z.cross(dir).length() < 1e-9 => {
                return Ok(Surface::Cylinder(Cylinder {
                    frame: ci.frame,
                    radius: ci.radius,
                }));
            }
            _ => {}
        }
        let n = self.bounded_nurbs(curve_id)?;
        let base = n.eval(n.domain().t0);
        let (mut lo, mut hi) = (0.0f64, v.length().max(1.0));
        for p in hint {
            let t = (*p - base).dot(dir);
            lo = lo.min(t);
            hi = hi.max(t);
        }
        let margin = (hi - lo).max(1.0) * 0.1;
        let (lo, hi) = (lo - margin, hi + margin);
        let shifted = n.transformed(&Transform::translation(dir * lo));
        Ok(Surface::BSpline(cad_model::builder::ruled_extrusion(
            &shifted,
            dir,
            hi - lo,
        )))
    }

    // ----- topology --------------------------------------------------

    fn vertex(&mut self, b: &mut Build, id: u64) -> R<VertexId> {
        if let Some(&v) = b.vertices.get(&id) {
            return Ok(v);
        }
        let e = self.ent(id)?;
        let p = match e.kind() {
            "VERTEX_POINT" => self.point(arg_ref(e.args(), 1)?)?,
            "CARTESIAN_POINT" => self.point(id)?,
            k => return Err(format!("#{id} is a {k}, expected VERTEX_POINT")),
        };
        let v = self.vertex_at(b, p);
        b.vertices.insert(id, v);
        Ok(v)
    }

    fn vertex_at(&mut self, b: &mut Build, p: Point3) -> VertexId {
        let tol = self.tol.linear;
        let body = &mut b.body;
        b.positions
            .find_or_insert(p, tol, || body.add_vertex(p, TopoName::new(0, 0)))
    }

    /// Builds an edge; returns `None` for degenerate (zero-length) edges.
    fn edge(&mut self, b: &mut Build, id: u64) -> R<Option<(EdgeId, bool)>> {
        if let Some(&e) = b.edges.get(&id) {
            return Ok(Some(e));
        }
        let e = self.ent(id)?;
        if e.kind() != "EDGE_CURVE" {
            return Err(format!("#{id} is a {}, expected EDGE_CURVE", e.kind()));
        }
        let a = e.args();
        let v1 = self.vertex(b, arg_ref(a, 1)?)?;
        let v2 = self.vertex(b, arg_ref(a, 2)?)?;
        let (curve, rev) = self.curve(arg_ref(a, 3)?)?;
        let same_sense = arg_bool(a, 4, true) ^ rev;
        let (start, end) = if same_sense { (v1, v2) } else { (v2, v1) };
        let pa = b.body.vertices[start].point;
        let pb = b.body.vertices[end].point;
        let mut ta = curve.closest_point(pa).0;
        let mut tb = curve.closest_point(pb).0;
        let period = curve.period();
        let closed_bspline =
            matches!(&curve, Curve3::BSpline(n) if n.is_closed(self.tol.linear * 10.0));
        let degenerate_tol = self.tol.linear * 2.0;
        if let Some(per) = period {
            if start == end || pa.distance(pb) <= degenerate_tol {
                tb = ta + per;
            } else {
                let mut span = (tb - ta) % per;
                if span < 0.0 {
                    span += per;
                }
                if span < 1e-12 {
                    span = per;
                }
                tb = ta + span;
            }
        } else if closed_bspline && (start == end || pa.distance(pb) <= degenerate_tol) {
            let d = curve.domain();
            ta = d.t0;
            tb = d.t1;
        } else if tb < ta {
            if curve.eval(ta).distance(curve.eval(tb)) <= degenerate_tol {
                return Ok(None);
            }
            self.warn(format!(
                "#{id}: edge vertices are reversed along its curve; swapped"
            ));
            std::mem::swap(&mut ta, &mut tb);
            let (s2, e2) = (end, start);
            let edge = b
                .body
                .add_edge(curve, Interval::raw(ta, tb), s2, e2, TopoName::new(0, id));
            let start_is_v1 = s2 == v1 && !(v1 == v2);
            b.edges.insert(id, (edge, start_is_v1));
            return Ok(Some((edge, start_is_v1)));
        }
        // The length is at least the chord, so only an edge whose ends meet
        // needs it measured (integrating every edge's length was most of
        // the time spent reading edges).
        if tb - ta <= 1e-12
            || (curve.eval(ta).distance(curve.eval(tb)) <= degenerate_tol
                && curve.length(Interval::raw(ta, tb)) <= degenerate_tol)
        {
            return Ok(None);
        }
        let edge = b.body.add_edge(
            curve,
            Interval::raw(ta, tb),
            start,
            end,
            TopoName::new(0, id),
        );
        let start_is_v1 = same_sense;
        b.edges.insert(id, (edge, start_is_v1));
        Ok(Some((edge, start_is_v1)))
    }

    /// Oriented edges of a loop as `(edge, forward)` in traversal order.
    fn loop_edges(&mut self, b: &mut Build, loop_id: u64) -> R<Vec<(EdgeId, bool)>> {
        let e = self.ent(loop_id)?;
        let mut out = Vec::new();
        match e.kind() {
            "EDGE_LOOP" => {
                for oe in arg(e.args(), 1)?.ref_list() {
                    let oee = self.ent(oe)?;
                    let (edge_id, orientation) = match oee.kind() {
                        "ORIENTED_EDGE" => {
                            let oa = oee.args();
                            (arg_ref(oa, 3)?, arg_bool(oa, 4, true))
                        }
                        "EDGE_CURVE" => (oe, true),
                        k => return Err(format!("#{oe} is a {k}, expected ORIENTED_EDGE")),
                    };
                    if let Some((edge, start_is_v1)) = self.edge(b, edge_id)? {
                        out.push((edge, orientation == start_is_v1));
                    }
                }
            }
            "POLY_LOOP" => {
                let ids = arg(e.args(), 1)?.ref_list();
                let mut vs = Vec::with_capacity(ids.len());
                for p in ids {
                    let pt = self.point(p)?;
                    let v = self.vertex_at(b, pt);
                    if vs.last() != Some(&v) {
                        vs.push(v);
                    }
                }
                if vs.len() > 1 && vs.first() == vs.last() {
                    vs.pop();
                }
                if vs.len() < 3 {
                    return Err(format!(
                        "#{loop_id}: polygon loop with fewer than three distinct points"
                    ));
                }
                let n = vs.len();
                for i in 0..n {
                    let (va, vb) = (vs[i], vs[(i + 1) % n]);
                    let key = (va.min(vb), va.max(vb));
                    let edge = match b.poly_edges.get(&key) {
                        Some(&ed) => ed,
                        None => {
                            let (pa, pb) =
                                (b.body.vertices[key.0].point, b.body.vertices[key.1].point);
                            let line = Curve3::Line(Line3 {
                                origin: pa,
                                dir: (pb - pa).normalize(),
                            });
                            let ed = b.body.add_edge(
                                line,
                                Interval::raw(0.0, pa.distance(pb)),
                                key.0,
                                key.1,
                                TopoName::new(0, loop_id),
                            );
                            b.poly_edges.insert(key, ed);
                            ed
                        }
                    };
                    out.push((edge, va == key.0));
                }
            }
            "VERTEX_LOOP" => {}
            k => return Err(format!("#{loop_id} is a {k}, expected EDGE_LOOP")),
        }
        Ok(out)
    }

    /// Reads a face's bounds (creating its edges and vertices) and its
    /// surface, without adding it to the body.
    fn face_plan(&mut self, b: &mut Build, id: u64) -> R<Option<FacePlan>> {
        let e = self.ent(id)?;
        let (face_id, reverse) = match e.kind() {
            "ORIENTED_FACE" => {
                let a = e.args();
                (arg_ref(a, 3)?, !arg_bool(a, 4, true))
            }
            _ => (id, false),
        };
        let fe = self.ent(face_id)?;
        if !(fe.is("ADVANCED_FACE") || fe.is("FACE_SURFACE") || fe.kind() == "FACE") {
            return Err(format!(
                "#{face_id} is a {}, expected ADVANCED_FACE",
                fe.kind()
            ));
        }
        let a = fe.args();
        let bound_ids = arg(a, 1)?.ref_list();
        let mut same_sense = arg_bool(a, 3, true);
        if reverse {
            same_sense = !same_sense;
        }
        // Collect bounds; the outer one first.
        let mut bounds: Vec<(u64, bool, bool)> = Vec::new(); // (loop, orientation, outer)
        for bid in &bound_ids {
            let be = self.ent(*bid)?;
            let ba = be.args();
            let lp = arg_ref(ba, 1)?;
            let orient = arg_bool(ba, 2, true);
            let outer = be.kind() == "FACE_OUTER_BOUND";
            bounds.push((lp, orient, outer));
        }
        if !bounds.iter().any(|b| b.2)
            && let Some(first) = bounds.first_mut()
        {
            first.2 = true;
        }
        bounds.sort_by_key(|b| !b.2);
        // Loop edges first, so vertex positions can hint unbounded surfaces.
        let mut loops: Vec<Vec<(EdgeId, bool)>> = Vec::new();
        for (lp, orient, _) in &bounds {
            let mut edges = self.loop_edges(b, *lp)?;
            if !*orient {
                edges.reverse();
                for e in &mut edges {
                    e.1 = !e.1;
                }
            }
            if reverse {
                edges.reverse();
                for e in &mut edges {
                    e.1 = !e.1;
                }
            }
            loops.push(edges);
        }
        if loops.iter().all(|l| l.is_empty()) {
            self.warn(format!("#{face_id}: face without usable bounds skipped"));
            return Ok(None);
        }
        let mut hint: Vec<Point3> = Vec::new();
        for l in &loops {
            for (ed, _) in l {
                let edge = &b.body.edges[*ed];
                hint.push(b.body.vertices[edge.start].point);
                hint.push(b.body.vertices[edge.end].point);
            }
        }
        let surface_id = match a.get(2).and_then(Param::as_ref) {
            Some(s) => s,
            None => return Err(format!("#{face_id}: face without surface")),
        };
        let surface = self.surface(surface_id, &hint)?;
        Ok(Some(FacePlan {
            face_id,
            surface,
            same_sense,
            loops,
        }))
    }

    /// Adds a planned face with its loops, given the pcurves of each loop
    /// (from [`Body::face_pcurves`]), and repairs the loops.
    fn face_commit(
        &mut self,
        b: &mut Build,
        plan: FacePlan,
        pcurves: Vec<Vec<cad_geom::Curve2>>,
    ) -> FaceId {
        let FacePlan {
            face_id,
            surface,
            same_sense,
            loops,
        } = plan;
        let face = b
            .body
            .add_face(surface, same_sense, TopoName::new(0, face_id));
        for (i, (edges, pcs)) in loops.into_iter().zip(pcurves).enumerate() {
            if edges.is_empty() {
                continue;
            }
            let lp = b.body.add_loop(face, i == 0);
            for ((ed, fwd), pc) in edges.into_iter().zip(pcs) {
                b.body.add_coedge(lp, ed, fwd, pc);
            }
            self.fix_loop(&mut b.body, lp, i == 0, face_id);
        }
        face
    }

    /// Repairs a loop around surface singularities (sphere poles, cone
    /// apexes, degenerate rows of swept surfaces): consecutive coedges that
    /// meet at a singular vertex are joined by a degenerate edge whose span
    /// in parameter space is chosen so that the loop keeps the orientation
    /// required by the face, with the coedges after the singularity shifted
    /// by whole periods when necessary (the STEP file carries no pcurves,
    /// so seam edges through a pole would otherwise land on one branch).
    fn fix_loop(&mut self, body: &mut Body, lp: LoopId, outer: bool, face_id: u64) {
        let face = body.loops[lp].face;
        let surface = body.faces[face].surface.clone();
        let want_positive = body.faces[face].same_sense == outer;
        let (pu, pv) = (surface.period_u(), surface.period_v());
        let coedges = body.loops[lp].coedges.clone();
        let n = coedges.len();
        if n == 0 {
            return;
        }
        let (ud, vd) = surface.domain();
        let span = |iv: Interval| {
            if iv.t0.is_finite() && iv.t1.is_finite() {
                iv.length()
            } else {
                1.0
            }
        };
        let uv_eps = 1e-6 * span(ud).max(span(vd)).max(1e-9);
        let near = self.tol.linear * 100.0;
        let mut inserted: Vec<(usize, cad_brep::CoedgeId)> = Vec::new();
        for k in 0..n {
            let c0 = coedges[k];
            let c1 = coedges[(k + 1) % n];
            let end = body.coedge_uv_end(c0);
            let start = body.coedge_uv_start(c1);
            let gap = start - end;
            let mut wrapped = gap;
            if let Some(p) = pu {
                wrapped.x -= (wrapped.x / p).round() * p;
            }
            if let Some(p) = pv {
                wrapped.y -= (wrapped.y / p).round() * p;
            }
            let vertex = body.coedge_end(c0);
            let p = body.vertices[vertex].point;
            let d = surface.derivs(end.x, end.y);
            let (lu, lv) = (d.du.length(), d.dv.length());
            let eps = 1e-7 * lu.max(lv).max(self.tol.linear);
            let singular_u = lu <= eps; // degenerate line runs along u at fixed v
            let singular_v = lv <= eps;
            let at_pole =
                (singular_u || singular_v) && surface.eval(start.x, start.y).distance(p) <= near;
            if !at_pole {
                if wrapped.length() > uv_eps {
                    self.warn(format!(
                        "#{face_id}: loop is not closed in parameter space (gap {:.3e})",
                        gap.length()
                    ));
                }
                continue;
            }
            // Which coordinate is free along the degenerate line.
            let along_u = singular_u;
            let (g, period, side_max) = if along_u {
                let from = body.coedge_uv_start(c0);
                (gap.x, pu, from.y < end.y)
            } else {
                let from = body.coedge_uv_start(c0);
                (gap.y, pv, from.x < end.x)
            };
            // Orientation of the degenerate edge for a positively oriented
            // loop: decreasing u on the v-max side, increasing u on the
            // v-min side; increasing v on the u-max side, decreasing on the
            // u-min side.
            let mut sign = if along_u {
                if side_max { -1.0 } else { 1.0 }
            } else if side_max {
                1.0
            } else {
                -1.0
            };
            if !want_positive {
                sign = -sign;
            }
            let s = match period {
                Some(per) => {
                    // Candidates congruent to g with the required sign.
                    let base = g - (g / per).round() * per;
                    let mut best = base;
                    for m in [-2.0, -1.0, 0.0, 1.0, 2.0] {
                        let cand = base + m * per;
                        if cand * sign > uv_eps
                            && (best * sign <= uv_eps || cand.abs() < best.abs())
                        {
                            best = cand;
                        }
                    }
                    best
                }
                None => g,
            };
            let delta = s - g;
            if delta.abs() > uv_eps {
                if k + 1 < n {
                    let shift = if along_u {
                        Vec2::new(delta, 0.0)
                    } else {
                        Vec2::new(0.0, delta)
                    };
                    let m = cad_math::DAffine2::from_translation(shift);
                    for &c in &coedges[k + 1..] {
                        let pc = body.coedges[c].pcurve.transformed(&m);
                        body.coedges[c].pcurve = pc;
                    }
                } else {
                    self.warn(format!(
                        "#{face_id}: loop does not close around a singularity"
                    ));
                }
            }
            if s.abs() <= uv_eps {
                continue;
            }
            let target = if along_u {
                Vec2::new(end.x + s, end.y)
            } else {
                Vec2::new(end.x, end.y + s)
            };
            let interval = Interval::raw(0.0, s.abs());
            let e = body.add_degenerate_edge(vertex, interval, TopoName::new(0, face_id));
            let pc = cad_geom::pcurve::linear_uv(end, target, interval);
            let c = body.add_coedge(lp, e, true, pc);
            body.loops[lp].coedges.pop();
            inserted.push((k, c));
        }
        // Splice the degenerate coedges in after their predecessors.
        if !inserted.is_empty() {
            let mut list = Vec::with_capacity(n + inserted.len());
            for (k, &c) in coedges.iter().enumerate() {
                list.push(c);
                for (kk, ins) in &inserted {
                    if *kk == k {
                        list.push(*ins);
                    }
                }
            }
            body.loops[lp].coedges = list;
        }
    }

    fn shell_faces(&mut self, b: &mut Build, shell: u64) -> R<Vec<FaceId>> {
        let e = self.ent(shell)?;
        let (shell_id, reverse) = match e.kind() {
            "ORIENTED_CLOSED_SHELL" | "ORIENTED_OPEN_SHELL" => {
                let a = e.args();
                (arg_ref(a, 2)?, !arg_bool(a, 3, true))
            }
            _ => (shell, false),
        };
        let se = self.ent(shell_id)?;
        if !(se.is("CLOSED_SHELL") || se.is("OPEN_SHELL")) {
            return Err(format!(
                "#{shell_id} is a {}, expected CLOSED_SHELL",
                se.kind()
            ));
        }
        // Read every face's bounds and surface in file order (this creates
        // the shared edges and vertices), fit the pcurves of all faces in
        // parallel (fitting only reads the body; it took nearly all of the
        // import time of B-spline parts), then add the faces in file order,
        // so the body does not depend on the thread count.
        let mut plans = Vec::new();
        for fid in arg(se.args(), 1)?.ref_list() {
            match self.face_plan(b, fid) {
                Ok(Some(p)) => plans.push(p),
                Ok(None) => {}
                Err(m) => self.warn(format!("face #{fid} skipped: {m}")),
            }
        }
        let body = &b.body;
        let pcurves: Vec<Vec<Vec<cad_geom::Curve2>>> = plans
            .par_iter()
            .map(|p| body.face_pcurves(&p.surface, &p.loops))
            .collect();
        let mut faces = Vec::with_capacity(plans.len());
        for (plan, pcs) in plans.into_iter().zip(pcurves) {
            let f = self.face_commit(b, plan, pcs);
            if reverse {
                b.body.reverse_face(f);
            }
            faces.push(f);
        }
        Ok(faces)
    }

    /// Builds a body from a solid or shell model entity.
    fn solid(&mut self, id: u64) -> R<Body> {
        let e = self.ent(id)?;
        let mut b = Build {
            body: Body {
                tol: self.tol,
                ..Default::default()
            },
            vertices: HashMap::new(),
            edges: HashMap::new(),
            positions: cad_math::SpatialHash3::new((self.tol.linear * 100.0).max(1e-3)),
            poly_edges: HashMap::new(),
        };
        let mut closed = true;
        let shells: Vec<u64> = match e.kind() {
            "MANIFOLD_SOLID_BREP" | "FACETED_BREP" => vec![arg_ref(e.args(), 1)?],
            "BREP_WITH_VOIDS" => {
                let a = e.args();
                let mut v = vec![arg_ref(a, 1)?];
                v.extend(arg(a, 2)?.ref_list());
                v
            }
            "SHELL_BASED_SURFACE_MODEL" => {
                closed = false;
                arg(e.args(), 1)?.ref_list()
            }
            k => return Err(format!("#{id}: {k} is not a solid")),
        };
        let mut any = false;
        for s in shells {
            let faces = self.shell_faces(&mut b, s)?;
            if faces.is_empty() {
                continue;
            }
            any = true;
            let is_closed = closed || self.kind(s) == "CLOSED_SHELL";
            b.body.add_shell(faces, is_closed);
        }
        if !any {
            return Err(format!("#{id}: no faces could be built"));
        }
        let mut body = b.body;
        if closed {
            let mesh = cad_brep::tessellate(&body, &TessTol::coarse());
            let v = cad_brep::mass_props(&mesh).volume;
            if v < 0.0 {
                self.warn(format!("#{id}: shell was inside out; orientation reversed"));
                body.reverse_all();
            }
        }
        Ok(body)
    }

    // ----- product structure -----------------------------------------

    /// Solids (with their transform) contained in a representation,
    /// following mapped items and representation relationships.
    fn rep_items(
        &mut self,
        rep: u64,
        t: &Transform,
        out: &mut Vec<(u64, Transform)>,
        seen: &mut HashSet<u64>,
        depth: usize,
    ) {
        if depth > 32 || !seen.insert(rep) {
            return;
        }
        let Ok(e) = self.ent(rep) else { return };
        let items = e.args().get(1).map(Param::ref_list).unwrap_or_default();
        for item in items {
            let kind = self.kind(item).to_string();
            match kind.as_str() {
                "MANIFOLD_SOLID_BREP"
                | "BREP_WITH_VOIDS"
                | "FACETED_BREP"
                | "SHELL_BASED_SURFACE_MODEL" => {
                    out.push((item, *t));
                }
                "MAPPED_ITEM" => {
                    let (map, target) = match self.ent(item) {
                        Ok(me) => {
                            let a = me.args();
                            (arg_ref(a, 1).ok(), arg_ref(a, 2).ok())
                        }
                        Err(_) => (None, None),
                    };
                    if let (Some(map), Some(target)) = (map, target)
                        && let Ok(me) = self.ent(map)
                    {
                        let ma = me.args();
                        let origin = arg_ref(ma, 0).ok().and_then(|p| self.placement(p).ok());
                        let mapped_rep = arg_ref(ma, 1).ok();
                        let target_f = self.placement(target).ok();
                        if let (Some(o), Some(tf), Some(mr)) = (origin, target_f, mapped_rep) {
                            let local = Transform::frame_to_frame(&o, &tf);
                            let combined = *t * local;
                            self.rep_items(mr, &combined, out, seen, depth + 1);
                        }
                    }
                }
                _ => {}
            }
        }
        // Representations linked without a transformation.
        let linked = self.rep_links.get(&rep).cloned().unwrap_or_default();
        for other in linked {
            self.rep_items(other, t, out, seen, depth + 1);
        }
    }

    /// Indexes the product structure once, so that representations and
    /// occurrences are resolved without scanning the file for each.
    fn index_structure(&mut self) {
        for rel in self.f.of_type("SHAPE_REPRESENTATION_RELATIONSHIP") {
            if rel.is("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION") {
                continue;
            }
            let a = rel
                .part("REPRESENTATION_RELATIONSHIP")
                .or_else(|| rel.part("SHAPE_REPRESENTATION_RELATIONSHIP"))
                .unwrap_or(&[]);
            if let (Some(r1), Some(r2)) = (
                a.get(2).and_then(Param::as_ref),
                a.get(3).and_then(Param::as_ref),
            ) {
                self.rep_links.entry(r1).or_default().push(r2);
                if r2 != r1 {
                    self.rep_links.entry(r2).or_default().push(r1);
                }
            }
        }
        for pds in self.f.of_type("PRODUCT_DEFINITION_SHAPE") {
            if let Some(def) = pds.args().get(2).and_then(Param::as_ref) {
                self.pds_by_def.entry(def).or_default().push(pds.id);
            }
        }
        for cdsr in self.f.of_type("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION") {
            if let Some(pds) = cdsr.args().get(1).and_then(Param::as_ref) {
                self.cdsr_by_pds.entry(pds).or_default().push(cdsr.id);
            }
        }
    }

    fn product_name(&self, pd: u64) -> String {
        let Ok(e) = self.ent(pd) else {
            return String::new();
        };
        let formation = e.args().get(2).and_then(Param::as_ref);
        let product = formation
            .and_then(|f| self.ent(f).ok())
            .and_then(|f| f.args().get(2).and_then(Param::as_ref));
        product
            .and_then(|p| self.ent(p).ok())
            .and_then(|p| p.args().first().and_then(Param::as_str).map(str::to_string))
            .unwrap_or_default()
    }

    fn is_identity_frame(f: &Frame) -> bool {
        f.origin.length() < 1e-9
            && (f.x - Vec3::X).length() < 1e-9
            && (f.z - Vec3::Z).length() < 1e-9
    }

    /// Child-to-parent transform of an assembly usage occurrence.
    fn nauo_transform(&mut self, nauo: u64, parent_reps: &HashSet<u64>) -> Transform {
        let f = self.f;
        let shapes = self.pds_by_def.get(&nauo).cloned().unwrap_or_default();
        for pds in shapes {
            let cdsrs = self.cdsr_by_pds.get(&pds).cloned().unwrap_or_default();
            for cdsr in cdsrs.into_iter().filter_map(|c| f.get(c)) {
                let Some(rel_id) = cdsr.args().first().and_then(Param::as_ref) else {
                    continue;
                };
                let Ok(rel) = self.ent(rel_id) else { continue };
                let rr = rel.part("REPRESENTATION_RELATIONSHIP").unwrap_or(&[]);
                let rep1 = rr.get(2).and_then(Param::as_ref);
                let Some(idt) = rel
                    .part("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")
                    .and_then(|a| a.first())
                    .and_then(Param::as_ref)
                else {
                    continue;
                };
                let Ok(ie) = self.ent(idt) else { continue };
                if ie.kind() != "ITEM_DEFINED_TRANSFORMATION" {
                    continue;
                }
                let a = ie.args();
                let (Ok(i1), Ok(i2)) = (arg_ref(a, 2), arg_ref(a, 3)) else {
                    continue;
                };
                let (Ok(f1), Ok(f2)) = (self.placement(i1), self.placement(i2)) else {
                    continue;
                };
                // transform_item_1 lives in rep_1, transform_item_2 in rep_2;
                // the child is placed by mapping its placement onto the
                // parent's. Writers disagree on which is which, so the
                // identity placement is taken as the child's own frame.
                let parent_is_rep1 = rep1.is_some_and(|r| parent_reps.contains(&r));
                let (child_f, parent_f) =
                    if Self::is_identity_frame(&f2) && !Self::is_identity_frame(&f1) {
                        (f2, f1)
                    } else if Self::is_identity_frame(&f1) && !Self::is_identity_frame(&f2) {
                        (f1, f2)
                    } else if parent_is_rep1 {
                        (f2, f1)
                    } else {
                        (f1, f2)
                    };
                return Transform::frame_to_frame(&child_f, &parent_f);
            }
        }
        Transform::translation(Vec3::ZERO)
    }

    fn read_all(&mut self) -> Vec<ImportedBody> {
        self.index_structure();
        // Product definition → shape representations.
        let mut pd_reps: HashMap<u64, Vec<u64>> = HashMap::new();
        for sdr in self.f.of_type("SHAPE_DEFINITION_REPRESENTATION") {
            let a = sdr.args();
            let (Some(pds), Some(rep)) = (
                a.first().and_then(Param::as_ref),
                a.get(1).and_then(Param::as_ref),
            ) else {
                continue;
            };
            let Ok(pe) = self.ent(pds) else { continue };
            let Some(def) = pe.args().get(2).and_then(Param::as_ref) else {
                continue;
            };
            if self.kind(def) == "PRODUCT_DEFINITION"
                || self
                    .ent(def)
                    .map(|e| e.is("PRODUCT_DEFINITION"))
                    .unwrap_or(false)
            {
                pd_reps.entry(def).or_default().push(rep);
            }
        }
        // Assembly tree.
        let mut children: HashMap<u64, Vec<(u64, u64)>> = HashMap::new(); // parent → (nauo, child)
        let mut is_child: HashSet<u64> = HashSet::new();
        for nauo in self.f.of_type("NEXT_ASSEMBLY_USAGE_OCCURRENCE") {
            let a = nauo.args();
            let (Some(parent), Some(child)) = (
                a.get(3).and_then(Param::as_ref),
                a.get(4).and_then(Param::as_ref),
            ) else {
                continue;
            };
            children.entry(parent).or_default().push((nauo.id, child));
            is_child.insert(child);
        }
        let mut out: Vec<ImportedBody> = Vec::new();
        let mut built: HashMap<u64, Option<Body>> = HashMap::new();
        if pd_reps.is_empty() {
            // No product structure: take every solid in the file.
            let solids: Vec<u64> = self
                .f
                .entities()
                .iter()
                .filter(|e| {
                    matches!(
                        e.kind(),
                        "MANIFOLD_SOLID_BREP"
                            | "BREP_WITH_VOIDS"
                            | "FACETED_BREP"
                            | "SHELL_BASED_SURFACE_MODEL"
                    )
                })
                .map(|e| e.id)
                .collect();
            for s in solids {
                self.emit(
                    s,
                    &Transform::translation(Vec3::ZERO),
                    "",
                    0,
                    &mut built,
                    &mut out,
                );
            }
            return out;
        }
        let mut roots: Vec<u64> = pd_reps
            .keys()
            .copied()
            .filter(|pd| !is_child.contains(pd))
            .collect();
        roots.sort_unstable();
        if roots.is_empty() {
            roots = pd_reps.keys().copied().collect();
            roots.sort_unstable();
        }
        for root in roots {
            let name = self.product_name(root);
            self.instantiate(
                root,
                &Transform::translation(Vec3::ZERO),
                &name,
                &pd_reps,
                &children,
                &mut built,
                &mut out,
                0,
            );
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn instantiate(
        &mut self,
        pd: u64,
        t: &Transform,
        name: &str,
        pd_reps: &HashMap<u64, Vec<u64>>,
        children: &HashMap<u64, Vec<(u64, u64)>>,
        built: &mut HashMap<u64, Option<Body>>,
        out: &mut Vec<ImportedBody>,
        depth: usize,
    ) {
        if depth > 64 {
            return;
        }
        let reps = pd_reps.get(&pd).cloned().unwrap_or_default();
        let parent_reps: HashSet<u64> = reps.iter().copied().collect();
        for rep in &reps {
            self.set_units_for_rep(*rep);
            let mut items = Vec::new();
            let mut seen = HashSet::new();
            self.rep_items(*rep, t, &mut items, &mut seen, 0);
            for (solid, st) in items {
                self.emit(solid, &st, name, depth, built, out);
            }
        }
        if let Some(kids) = children.get(&pd) {
            for (nauo, child) in kids.clone() {
                let local = self.nauo_transform(nauo, &parent_reps);
                let combined = *t * local;
                let child_name = self.product_name(child);
                let full = if name.is_empty() {
                    child_name
                } else if child_name.is_empty() {
                    name.to_string()
                } else {
                    format!("{name}/{child_name}")
                };
                self.instantiate(
                    child,
                    &combined,
                    &full,
                    pd_reps,
                    children,
                    built,
                    out,
                    depth + 1,
                );
            }
        }
    }

    fn emit(
        &mut self,
        solid: u64,
        t: &Transform,
        name: &str,
        depth: usize,
        built: &mut HashMap<u64, Option<Body>>,
        out: &mut Vec<ImportedBody>,
    ) {
        if let std::collections::hash_map::Entry::Vacant(slot) = built.entry(solid) {
            let r = match self.solid(solid) {
                Ok(b) => Some(b),
                Err(m) => {
                    self.warn(format!("solid #{solid} skipped: {m}"));
                    None
                }
            };
            slot.insert(r);
        }
        let Some(Some(body)) = built.get(&solid) else {
            return;
        };
        let mut body = body.clone();
        let identity = t.0.matrix3 == cad_math::DMat3::IDENTITY && t.0.translation.length() == 0.0;
        if !identity {
            body.transform(t);
        }
        let solid_name = self
            .ent(solid)
            .ok()
            .and_then(|e| e.args().first().and_then(Param::as_str))
            .unwrap_or("")
            .trim()
            .to_string();
        // Top level: the solid's own name wins; inside assemblies the
        // product path is used, with the solid name appended when it adds
        // information.
        let name = if depth == 0 {
            if solid_name.is_empty() {
                name.to_string()
            } else {
                solid_name
            }
        } else if solid_name.is_empty() || name.ends_with(&solid_name) {
            name.to_string()
        } else {
            format!("{name}/{solid_name}")
        };
        out.push(ImportedBody { name, body });
    }
}

/// Reads STEP text into bodies.
pub fn read_step(text: &str, tol: Tolerance) -> IoResult<ImportResult> {
    let file = p21::parse(text).map_err(IoError::Parse)?;
    let mut reader = Reader::new(&file, tol);
    let mut bodies = reader.read_all();
    // Dedupe identical names.
    let mut counts: HashMap<String, usize> = HashMap::new();
    for b in &bodies {
        *counts.entry(b.name.clone()).or_default() += 1;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for b in &mut bodies {
        if counts.get(&b.name).copied().unwrap_or(0) > 1 {
            let n = seen.entry(b.name.clone()).or_default();
            *n += 1;
            b.name = format!("{} ({n})", b.name);
        }
    }
    let mut warnings = reader.warnings;
    let issues: Vec<usize> = bodies
        .par_iter()
        .map(|b| cad_brep::validate::validate(&b.body).len())
        .collect();
    for (b, n) in bodies.iter().zip(issues) {
        if n > 0 {
            warnings.push(format!("'{}': {n} topology issue(s) after import", b.name));
        }
    }
    if bodies.is_empty() {
        warnings.push("the file contains no solid or shell geometry".into());
    }
    Ok(ImportResult {
        bodies,
        meshes: vec![],
        warnings,
    })
}

/// Reads a STEP file.
pub fn read_step_file(path: &Path, tol: Tolerance) -> IoResult<ImportResult> {
    let bytes = std::fs::read(path)?;
    read_step(&String::from_utf8_lossy(&bytes), tol)
}
