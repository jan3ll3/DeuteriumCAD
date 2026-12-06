//! Rational triangular transitions between three non-circular rounds.
//! The boundaries lie on the blend surfaces, rather than on an assumed
//! sphere. A collapsed tensor-product side represents the triangle's pole.

use super::{Corner, CornerEnd, CornerKind, closest_params, solve3};
use crate::blend::station::{Section, Sides, Solver};
use crate::blend::surface::{BlendSurface, conic_section};
use crate::blend::topology::Fail;
use cad_brep::validate::pcurve_tolerance;
use cad_brep::{Body, EdgeId, LoopId, TopoName, VertexId};
use cad_geom::{Curve3, Nurbs, NurbsSurface, Surface};
use cad_math::{DVec4, Interval, Point3, Vec2, Vec3};
use std::collections::HashMap;

type Piece = (EdgeId, bool, Section, Sides);

pub(super) fn build(
    body: &Body,
    vertex: VertexId,
    ends: &[(usize, bool)],
    pieces: &[Piece],
    scale: f64,
) -> Result<Corner, Fail> {
    let tol = body.tol;
    let fit_tol = pcurve_tolerance(&tol) * 0.25;
    let convex = pieces[0].3.convex;
    if pieces.iter().any(|p| p.3.convex != convex) {
        return Err(Fail::Topology(
            "convex and concave blends meet at a corner".into(),
        ));
    }
    let mut surfaces = Vec::new();
    let mut ranges = Vec::new();
    for (k, (e, forward, section, sides)) in pieces.iter().enumerate() {
        let solver = Solver::new(body, *sides, section.clone());
        let mut stations = solver
            .stations(
                fit_tol,
                2.0 * section.size() + 100.0 * tol.linear,
                false,
                false,
            )
            .map_err(|(t, tr)| Fail::Station(t, tr))?;
        if !stations.monotone() {
            return Err(Fail::SelfIntersecting);
        }
        stations.weight_scale = scale;
        let edge = &body.edges[*e];
        let own_end = *forward == ends[k].1;
        let t = if own_end {
            edge.interval.t1
        } else {
            edge.interval.t0
        };
        let reach = 2.0 * section.size() / edge.curve.deriv(t).length().max(tol.linear);
        let range = stations.range();
        ranges.push(if own_end {
            Interval::raw((t - reach).max(range.t0), range.t1)
        } else {
            Interval::raw(range.t0, (t + reach).min(range.t1))
        });
        surfaces.push(
            BlendSurface::build(
                stations,
                &edge.curve,
                (
                    &body.faces[sides.left].surface,
                    &body.faces[sides.right].surface,
                ),
                &tol,
                fit_tol,
            )
            .map_err(|e| Fail::Other(e.to_string()))?,
        );
    }
    let mut faces = body.vertex_faces(vertex);
    faces.sort_by_key(|f| body.faces[*f].name);
    if faces.len() != 3 {
        return Err(Fail::Topology(
            "a three-way blend corner must meet three faces".into(),
        ));
    }
    let mut feet = HashMap::new();
    let mut parameters = HashMap::new();
    let mut slopes = vec![[0.0; 2]; pieces.len()];
    for face in &faces {
        let incident: Vec<_> = pieces
            .iter()
            .enumerate()
            .filter(|(_, p)| p.3.left == *face || p.3.right == *face)
            .map(|(k, p)| (k, p.3.right == *face))
            .collect();
        if incident.len() != 2 {
            return Err(Fail::Topology(
                "the corner's blend faces do not form a triangle".into(),
            ));
        }
        let ((a, ar), (b, br)) = (incident[0], incident[1]);
        let (ta, tb, distance) = closest_params(
            surfaces[a].contact(ar),
            ranges[a],
            surfaces[b].contact(br),
            ranges[b],
        );
        if distance > tol.linear * 8.0 {
            return Err(Fail::Topology(
                "the corner's contact curves do not meet on their shared face".into(),
            ));
        }
        feet.insert(
            *face,
            (surfaces[a].contact(ar).eval(ta) + surfaces[b].contact(br).eval(tb)) * 0.5,
        );
        parameters.insert((a, *face), ta);
        parameters.insert((b, *face), tb);
        // Choose compatible normal derivatives at each shared tangent
        // vertex; independently chosen cap slopes can introduce a crease.
        let data = |index: usize, t: f64, right: bool| {
            let surf = &surfaces[index];
            let s = if right { 1.0 } else { 0.0 };
            let uv = surf.uv(t, s);
            let d = surf.surface.derivs(uv.x, uv.y);
            let cross = d.du.cross(d.dv);
            let length = cross.length();
            if !length.is_finite() || length <= tol.linear * tol.linear {
                return Err(Fail::Topology(
                    "a corner boundary has a singular normal".into(),
                ));
            }
            let normal = cross.normalize_or_zero();
            let derivative = |v: Vec3| (v - normal * v.dot(normal)) / length;
            let ns = derivative(d.duv.cross(d.dv) + d.du.cross(d.dvv));
            let nt = derivative(d.duu.cross(d.dv) + d.du.cross(d.duv));
            Ok((d.du, d.dv, ns, nt, normal))
        };
        let (da, ba, na, nta, norma) = data(a, ta, ar)?;
        let (db, bb, nb, ntb, normb) = data(b, tb, br)?;
        let sense = if norma.dot(normb) >= 0.0 { 1.0 } else { -1.0 };
        let (nb, ntb) = (nb * sense, ntb * sense);
        let (ca, cb) = (nta.dot(bb) - nb.dot(da), na.dot(db) - ntb.dot(ba));
        let denominator = ca * ca + cb * cb;
        if denominator > (tol.angular * ba.length().max(bb.length())).powi(2) {
            let target = nb.dot(ba) - na.dot(bb);
            slopes[a][ar as usize] = ca * target / denominator;
            slopes[b][br as usize] = cb * target / denominator;
        }
    }
    let points = [feet[&faces[0]], feet[&faces[1]], feet[&faces[2]]];
    let mut boundaries = Vec::new();
    let mut normals = Vec::new();
    for (k, (_, _, _, sides)) in pieces.iter().enumerate() {
        let (tl, tr) = (parameters[&(k, sides.left)], parameters[&(k, sides.right)]);
        let surf = &surfaces[k];
        let st = surf.stations.nearest((tl + tr) * 0.5);
        let (section, _) = conic_section(st, scale);
        let Curve3::BSpline(section) = section else {
            unreachable!()
        };
        let weight = section.ctrl[1].w;
        let samples: Vec<f64> = (0..=5).map(|i| i as f64 / 5.0).collect();
        let xyz: Vec<_> = samples
            .iter()
            .map(|&s| {
                let w = (1.0 - s).powi(2) + 2.0 * weight * s * (1.0 - s) + s * s;
                surf.eval(cap_parameter(tl, tr, slopes[k], s), s) * w
            })
            .collect();
        let weights: Vec<_> = samples
            .iter()
            .map(|&s| {
                Vec3::new(
                    (1.0 - s).powi(2) + 2.0 * weight * s * (1.0 - s) + s * s,
                    0.0,
                    0.0,
                )
            })
            .collect();
        let row = Nurbs::interpolate_with_params(&xyz, &samples, 5)
            .map_err(|e| Fail::Other(e.to_string()))?;
        let ws = Nurbs::interpolate_with_params(&weights, &samples, 5)
            .map_err(|e| Fail::Other(e.to_string()))?;
        let curve = Nurbs {
            degree: 5,
            knots: row.knots.clone(),
            ctrl: (0..6)
                .map(|i| {
                    let p = row.point(i);
                    DVec4::new(p.x, p.y, p.z, ws.point(i).x)
                })
                .collect(),
        };
        for i in 0..=128 {
            let s = i as f64 / 128.0;
            if curve
                .eval(s)
                .distance(surf.eval(cap_parameter(tl, tr, slopes[k], s), s))
                > fit_tol
            {
                return Err(Fail::Topology(
                    "the corner boundary needs a higher-order transition".into(),
                ));
            }
        }
        let uv = surf.uv((tl + tr) * 0.5, 0.5);
        normals.push(surf.surface.derivs(uv.x, uv.y).normal());
        boundaries.push(CornerEnd {
            vertex,
            tl,
            tr,
            pl: feet[&sides.left],
            pr: feet[&sides.right],
            curve: Curve3::BSpline(curve),
            iv: Interval::raw(0.0, 1.0),
            on_edge: None,
            via: None,
            pc_blend: Some(cad_geom::Curve2::BSpline(
                Nurbs::interpolate_with_params(
                    &(0..=3)
                        .map(|i| {
                            let s = i as f64 / 3.0;
                            let uv = surf.uv(cap_parameter(tl, tr, slopes[k], s), s);
                            Vec3::new(uv.x, uv.y, 0.0)
                        })
                        .collect::<Vec<_>>(),
                    &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0],
                    3,
                )
                .map_err(|e| Fail::Other(e.to_string()))?,
            )),
        });
    }
    let mut net = [[DVec4::ZERO; 4]; 4];
    let anchor = points[0];
    let mut constraints = Vec::new();
    let mut boundary_map = Vec::new();
    for (start, end) in [(0, 1), (1, 2), (2, 0)] {
        let k = boundaries
            .iter()
            .position(|b| {
                (b.pl.distance(points[start]) < tol.linear * 8.0
                    && b.pr.distance(points[end]) < tol.linear * 8.0)
                    || (b.pr.distance(points[start]) < tol.linear * 8.0
                        && b.pl.distance(points[end]) < tol.linear * 8.0)
            })
            .ok_or_else(|| Fail::Topology("the corner boundaries do not form a cycle".into()))?;
        let Curve3::BSpline(n) = &boundaries[k].curve else {
            unreachable!()
        };
        let ctrl = if boundaries[k].pl.distance(points[start]) < tol.linear * 8.0 {
            n.ctrl.clone()
        } else {
            n.ctrl.iter().rev().copied().collect()
        };
        let raw = fit_homogeneous(&ctrl, 3)?;
        for (i, h) in raw.into_iter().enumerate() {
            let (j, k) = match (start, end) {
                (0, 1) => (i, 0),
                (1, 2) => (3 - i, i),
                _ => (0, 3 - i),
            };
            net[j][k] = h;
        }
        constraints.push((
            start,
            end,
            normals[k],
            boundaries[k].curve.eval(0.5) - anchor,
        ));
        boundary_map.push((
            start,
            end,
            k,
            boundaries[k].pl.distance(points[start]) >= tol.linear * 8.0,
        ));
    }
    for row in &mut net {
        for h in row {
            *h -= anchor.extend(0.0) * h.w;
        }
    }
    let inner_weight = [
        net[1][0], net[2][0], net[0][1], net[0][2], net[2][1], net[1][2],
    ]
    .iter()
    .map(|h| h.w)
    .sum::<f64>()
        / 6.0;
    // The boundary denominators are quadratic. Keep the interior weight
    // on their quadratic extension, rather than introducing a cubic weight.
    let inner_weight = (3.0 * inner_weight - 1.0) * 0.5;
    let mut matrix = [[0.0; 3]; 3];
    let mut rhs = [0.0; 3];
    for (i, (a, b, n, p)) in constraints.iter().enumerate() {
        let coord = |e: f64| match (*a, *b) {
            (0, 1) => (0.5 * (1.0 - e), e),
            (1, 2) => (0.5 * (1.0 - e), 0.5 * (1.0 - e)),
            _ => (e, 0.5 * (1.0 - e)),
        };
        let h = 1e-4;
        let (up, dn) = (coord(h), coord(-h));
        let d = (triangle(&net, up.0, up.1) - triangle(&net, dn.0, dn.1)) / (2.0 * h);
        matrix[i] = n.to_array();
        rhs[i] = n.dot(*p * (d.w + 1.5 * inner_weight) - d.truncate()) / 1.5;
    }
    let q = solve3(matrix, rhs).ok_or_else(|| {
        Fail::Topology("the corner's tangent planes do not define a transition".into())
    })?;
    net[1][1] = DVec4::new(q[0], q[1], q[2], inner_weight);
    let mut net: Vec<Vec<DVec4>> = net.into_iter().map(|row| row.to_vec()).collect();
    net = elevate_triangle(elevate_triangle(net));
    // Replace the cubic seed boundaries with the exact quintic curves.
    for &(start, end, edge, reverse) in &boundary_map {
        let Curve3::BSpline(n) = &boundaries[edge].curve else {
            unreachable!()
        };
        for i in 0..6 {
            let h = n.ctrl[if reverse { 5 - i } else { i }];
            let h = h - anchor.extend(0.0) * h.w;
            let (j, k) = match (start, end) {
                (0, 1) => (i, 0),
                (1, 2) => (5 - i, i),
                _ => (0, 5 - i),
            };
            net[j][k] = h;
        }
    }
    net = elevate_triangle(elevate_triangle(net));
    let angular = tol.angular.max(
        fit_tol
            / pieces
                .iter()
                .map(|p| p.2.size())
                .fold(f64::INFINITY, f64::min),
    );
    fit_tangents(
        &mut net,
        &boundary_map,
        &boundaries,
        &surfaces,
        angular,
        tol.linear,
        anchor,
    )?;
    let degree = net.len() - 1;
    let mut ctrl = Vec::new();
    for (j, row) in net.iter().enumerate() {
        let mut row = row[..degree + 1 - j].to_vec();
        while row.len() < degree + 1 {
            let n = row.len();
            let mut elevated = vec![row[0]];
            for i in 1..n {
                let a = i as f64 / n as f64;
                elevated.push(row[i - 1] * a + row[i] * (1.0 - a));
            }
            elevated.push(row[n - 1]);
            row = elevated;
        }
        ctrl.extend(row.into_iter().map(|h| h + anchor.extend(0.0) * h.w));
    }
    let knots: Vec<_> = std::iter::repeat_n(0.0, degree + 1)
        .chain(std::iter::repeat_n(1.0, degree + 1))
        .collect();
    let surface = Surface::BSpline(
        NurbsSurface::new(
            degree,
            degree,
            knots.clone(),
            knots,
            degree + 1,
            degree + 1,
            ctrl,
        )
        .map_err(|e| Fail::Other(e.to_string()))?,
    );
    let outward = faces
        .iter()
        .map(|f| {
            let (u, v) = body.faces[*f]
                .surface
                .closest_point(body.vertices[vertex].point);
            body.face_normal_at(*f, Vec2::new(u, v))
        })
        .sum::<Vec3>();
    let same_sense = surface.derivs(1.0 / 3.0, 0.5).normal().dot(outward) > 0.0;
    if faces
        .iter()
        .all(|f| matches!(body.faces[*f].surface, Surface::Plane(_)))
    {
        let normals: Vec<_> = faces
            .iter()
            .map(|f| body.face_normal_at(*f, Vec2::ZERO))
            .collect();
        let matrix = std::array::from_fn(|i| [normals[0][i], normals[1][i], normals[2][i]]);
        for i in 1..32 {
            for j in 1..32 {
                let d = surface.derivs(i as f64 / 32.0, j as f64 / 32.0);
                let cross = d.du.cross(d.dv) * if same_sense { 1.0 } else { -1.0 };
                if !cross.is_finite() || cross.length() <= tol.linear * tol.linear {
                    return Err(Fail::Topology(
                        "the corner transition has a singular interior".into(),
                    ));
                }
                let coefficients =
                    solve3(matrix, cross.normalize().to_array()).ok_or_else(|| {
                        Fail::Topology("the corner's support normals are singular".into())
                    })?;
                if coefficients.iter().any(|c| *c < -angular * 4.0) {
                    return Err(Fail::Topology(
                        "the corner transition folds beyond its support faces".into(),
                    ));
                }
            }
        }
    }
    Ok(Corner {
        vertex,
        ends: ends.to_vec(),
        kind: CornerKind::Patch {
            ends: boundaries,
            surface: Box::new(surface),
            same_sense,
            points,
        },
        feet,
        convex,
    })
}

fn triangle(net: &[[DVec4; 4]; 4], b: f64, c: f64) -> DVec4 {
    let a = 1.0 - b - c;
    let factorial = [1.0, 1.0, 2.0, 6.0];
    let mut p = DVec4::ZERO;
    for j in 0..4 {
        for k in 0..4 - j {
            let i = 3 - j - k;
            p += net[j][k]
                * (6.0 / (factorial[i] * factorial[j] * factorial[k]))
                * a.powi(i as i32)
                * b.powi(j as i32)
                * c.powi(k as i32);
        }
    }
    p
}

fn factorial(n: usize) -> f64 {
    (1..=n).map(|i| i as f64).product()
}

fn cap_parameter(a: f64, b: f64, slopes: [f64; 2], s: f64) -> f64 {
    a + (b - a) * s * s * (3.0 - 2.0 * s) + slopes[0] * s * (1.0 - s) * (1.0 - s)
        - slopes[1] * s * s * (1.0 - s)
}

fn fit_homogeneous(ctrl: &[DVec4], degree: usize) -> Result<Vec<DVec4>, Fail> {
    let mut knots = vec![0.0; ctrl.len()];
    knots.extend(vec![1.0; ctrl.len()]);
    let source = Nurbs {
        degree: ctrl.len() - 1,
        knots,
        ctrl: ctrl.to_vec(),
    };
    let parameters: Vec<_> = (0..=degree).map(|i| i as f64 / degree as f64).collect();
    let weights: Vec<_> = parameters
        .iter()
        .map(|s| {
            let n = ctrl.len() - 1;
            (0..ctrl.len())
                .map(|i| {
                    ctrl[i].w * factorial(n) / (factorial(i) * factorial(n - i))
                        * s.powi(i as i32)
                        * (1.0 - s).powi((n - i) as i32)
                })
                .sum::<f64>()
        })
        .collect();
    let xyz: Vec<_> = parameters
        .iter()
        .zip(&weights)
        .map(|(s, w)| source.eval(*s) * *w)
        .collect();
    let row = Nurbs::interpolate_with_params(&xyz, &parameters, degree)
        .map_err(|e| Fail::Other(e.to_string()))?;
    let ws = Nurbs::interpolate_with_params(
        &weights
            .iter()
            .map(|w| Vec3::new(*w, 0.0, 0.0))
            .collect::<Vec<_>>(),
        &parameters,
        degree,
    )
    .map_err(|e| Fail::Other(e.to_string()))?;
    Ok((0..=degree)
        .map(|i| {
            let p = row.point(i);
            DVec4::new(p.x, p.y, p.z, ws.point(i).x)
        })
        .collect())
}

fn elevate_triangle(net: Vec<Vec<DVec4>>) -> Vec<Vec<DVec4>> {
    let n = net.len() - 1;
    let mut result = vec![vec![DVec4::ZERO; n + 2]; n + 2];
    for j in 0..n + 2 {
        for k in 0..n + 2 - j {
            let i = n + 1 - j - k;
            if i > 0 {
                result[j][k] += net[j][k] * (i as f64 / (n + 1) as f64);
            }
            if j > 0 {
                result[j][k] += net[j - 1][k] * (j as f64 / (n + 1) as f64);
            }
            if k > 0 {
                result[j][k] += net[j][k - 1] * (k as f64 / (n + 1) as f64);
            }
        }
    }
    result
}

fn eval_triangle(net: &[Vec<DVec4>], b: f64, c: f64) -> DVec4 {
    let n = net.len() - 1;
    let a = 1.0 - b - c;
    let mut p = DVec4::ZERO;
    for (j, row) in net.iter().enumerate() {
        for (k, point) in row.iter().take(n + 1 - j).enumerate() {
            let i = n - j - k;
            p += *point
                * (factorial(n) / (factorial(i) * factorial(j) * factorial(k)))
                * a.powi(i as i32)
                * b.powi(j as i32)
                * c.powi(k as i32);
        }
    }
    p
}

/// Constrain the first interior rows to the neighbouring tangent planes.
/// Interior rows of a degree-seven triangle supply the degrees of freedom
/// a cubic transition lacks. A small diagonal term chooses the closest fit
/// when the tangent equations have a null space.
fn fit_tangents(
    net: &mut [Vec<DVec4>],
    map: &[(usize, usize, usize, bool)],
    boundaries: &[CornerEnd],
    surfaces: &[BlendSurface],
    angular: f64,
    linear: f64,
    anchor: Point3,
) -> Result<(), Fail> {
    let n = net.len() - 1;
    let interior: Vec<_> = (1..n)
        .flat_map(|j| (1..n - j).map(move |k| (j, k)))
        .collect();
    let size = interior.len() * 3;
    let mut matrix = vec![vec![0.0; size]; size];
    let mut rhs = vec![0.0; size];
    for &(start, end, edge, reverse) in map {
        for sample in 1..=21 {
            let s = sample as f64 / 22.0;
            let original = if reverse { 1.0 - s } else { s };
            let boundary = &boundaries[edge];
            let surf = &surfaces[edge];
            let uv = boundary.pc_blend.as_ref().unwrap().eval(original);
            let normal = surf.surface.derivs(uv.x, uv.y).normal();
            let point = boundary.curve.eval(original) - anchor;
            let coord = |e: f64| match (start, end) {
                (0, 1) => (s * (1.0 - e), e),
                (1, 2) => ((1.0 - s) * (1.0 - e), s * (1.0 - e)),
                _ => (e, (1.0 - s) * (1.0 - e)),
            };
            let h = 1e-5;
            let (up, dn) = (coord(h), coord(-h));
            let derivative =
                (eval_triangle(net, up.0, up.1) - eval_triangle(net, dn.0, dn.1)) / (2.0 * h);
            let target = -normal.dot(derivative.truncate() - point * derivative.w);
            let (b, c) = coord(0.0);
            let a = 1.0 - b - c;
            let mut row = vec![0.0; size];
            for (index, &(j, k)) in interior.iter().enumerate() {
                let i = n - j - k;
                let coefficient = match (start, end) {
                    (0, 1) if k == 1 => {
                        factorial(n) / (factorial(i) * factorial(j))
                            * a.powi(i as i32)
                            * b.powi(j as i32)
                    }
                    (1, 2) if i == 1 => {
                        factorial(n) / (factorial(j) * factorial(k))
                            * b.powi(j as i32)
                            * c.powi(k as i32)
                    }
                    (2, 0) if j == 1 => {
                        factorial(n) / (factorial(i) * factorial(k))
                            * a.powi(i as i32)
                            * c.powi(k as i32)
                    }
                    _ => 0.0,
                };
                for axis in 0..3 {
                    row[index * 3 + axis] = coefficient * normal[axis];
                }
            }
            for i in 0..size {
                rhs[i] += row[i] * target;
                for j in 0..size {
                    matrix[i][j] += row[i] * row[j];
                }
            }
        }
    }
    let diagonal = (0..size).map(|i| matrix[i][i]).fold(0.0, f64::max) * 1e-12;
    for (i, row) in matrix.iter_mut().enumerate() {
        row[i] += diagonal;
    }
    for col in 0..size {
        let pivot = (col..size)
            .max_by(|a, b| matrix[*a][col].abs().total_cmp(&matrix[*b][col].abs()))
            .unwrap();
        if matrix[pivot][col].abs() <= f64::MIN_POSITIVE {
            return Err(Fail::Topology(
                "the corner tangent system is singular".into(),
            ));
        }
        matrix.swap(col, pivot);
        rhs.swap(col, pivot);
        for i in col + 1..size {
            let factor = matrix[i][col] / matrix[col][col];
            for j in col..size {
                matrix[i][j] -= factor * matrix[col][j];
            }
            rhs[i] -= factor * rhs[col];
        }
    }
    let mut delta = vec![0.0; size];
    for i in (0..size).rev() {
        delta[i] =
            (rhs[i] - (i + 1..size).map(|j| matrix[i][j] * delta[j]).sum::<f64>()) / matrix[i][i];
    }
    for (index, &(j, k)) in interior.iter().enumerate() {
        net[j][k] += DVec4::new(
            delta[index * 3],
            delta[index * 3 + 1],
            delta[index * 3 + 2],
            0.0,
        );
    }
    {
        let mut residual: f64 = 0.0;
        for &(start, end, edge, reverse) in map {
            for sample in 1..64 {
                let s = sample as f64 / 64.0;
                let original = if reverse { 1.0 - s } else { s };
                let boundary = &boundaries[edge];
                let surf = &surfaces[edge];
                let uv = boundary.pc_blend.as_ref().unwrap().eval(original);
                let normal = surf.surface.derivs(uv.x, uv.y).normal();
                let point = boundary.curve.eval(original) - anchor;
                let coord = |e: f64| match (start, end) {
                    (0, 1) => (s * (1.0 - e), e),
                    (1, 2) => ((1.0 - s) * (1.0 - e), s * (1.0 - e)),
                    _ => (e, (1.0 - s) * (1.0 - e)),
                };
                let (up, dn) = (coord(1e-5), coord(-1e-5));
                let d = (eval_triangle(net, up.0, up.1) - eval_triangle(net, dn.0, dn.1)) / 2e-5;
                let v = d.truncate() - point * d.w;
                let tangent = boundary.curve.deriv(original).normalize_or_zero();
                let transverse = v - tangent * v.dot(tangent);
                if transverse.length() <= linear {
                    return Err(Fail::Topology(
                        "the corner transition collapses at its boundary".into(),
                    ));
                }
                residual = residual.max(normal.dot(transverse.normalize()).abs());
            }
        }
        if residual > angular {
            return Err(Fail::Topology(
                "the corner transition cannot match the adjoining tangent planes".into(),
            ));
        }
    }
    Ok(())
}

pub(super) fn add_boundary(
    body: &mut Body,
    lp: LoopId,
    edge: EdgeId,
    forward: bool,
    points: &[Point3; 3],
    feature: u32,
    name: TopoName,
) -> Result<(), Fail> {
    let ed = &body.edges[edge];
    let near = body.tol.linear * 16.0;
    let index = |p: Point3| {
        points
            .iter()
            .position(|q| q.distance(p) < near)
            .ok_or_else(|| Fail::Topology("the corner's boundary vertex is off the patch".into()))
    };
    let (a, b) = (
        index(body.vertices[ed.start].point)?,
        index(body.vertices[ed.end].point)?,
    );
    let uv = match (a, b) {
        (0, 1) => (Vec2::ZERO, Vec2::new(1.0, 0.0)),
        (1, 0) => (Vec2::new(1.0, 0.0), Vec2::ZERO),
        (1, 2) => (Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)),
        (2, 1) => (Vec2::new(0.0, 1.0), Vec2::new(1.0, 1.0)),
        (2, 0) => (Vec2::new(0.0, 1.0), Vec2::ZERO),
        (0, 2) => (Vec2::ZERO, Vec2::new(0.0, 1.0)),
        _ => return Err(Fail::Topology("a corner boundary collapses".into())),
    };
    let interval = ed.interval;
    let end = if forward { ed.end } else { ed.start };
    body.add_coedge(
        lp,
        edge,
        forward,
        cad_geom::pcurve::linear_uv(uv.0, uv.1, interval),
    );
    let at = if forward { b } else { a };
    if at == 1 {
        let from = if forward { uv.1 } else { uv.0 };
        let to = Vec2::new(1.0, 1.0 - from.y);
        let iv = Interval::raw(0.0, 1.0);
        let pole =
            body.add_degenerate_edge(end, iv, TopoName::derived(feature, "corner_pole", &[name]));
        body.add_coedge(lp, pole, true, cad_geom::pcurve::linear_uv(from, to, iv));
    }
    Ok(())
}
