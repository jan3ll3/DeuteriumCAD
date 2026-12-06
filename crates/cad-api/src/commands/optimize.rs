//! Parametric optimisation: varies user parameters within
//! ranges to minimise or maximise a measure of a body (mass, volume, area,
//! the largest stress of a static study) under constraints on other
//! measures, by Nelder–Mead over regenerations. The best values are left
//! in the parameters (one undo step).

use super::*;

/// A measured quantity of the design.
struct Measure {
    metric: String,
    body: BodyId,
    study: Option<Value>,
}

impl Measure {
    fn of(s: &Session, v: &Value) -> ApiResult<Self> {
        let metric = str_req(v, "metric")?.to_string();
        if !matches!(
            metric.as_str(),
            "mass" | "volume" | "area" | "max_von_mises" | "max_displacement"
        ) {
            return Err(ApiError::InvalidParam(format!(
                "unknown metric '{metric}' (mass, volume, area, max_von_mises, max_displacement)"
            )));
        }
        let body = match get(v, "body") {
            Some(b) => parse_body_id(b)?,
            None => *s
                .selection
                .bodies
                .first()
                .ok_or_else(|| ApiError::InvalidParam("a measure needs 'body'".into()))?,
        };
        let study = get(v, "study").cloned();
        if metric.starts_with("max_") && study.is_none() {
            return Err(ApiError::InvalidParam(
                "stress and displacement need 'study' (simulate.static arguments)".into(),
            ));
        }
        Ok(Self {
            metric,
            body,
            study,
        })
    }

    fn eval(&self, s: &mut Session) -> Option<f64> {
        let body = s.document.body(self.body)?.clone();
        match self.metric.as_str() {
            "mass" | "volume" | "area" => {
                let mp = mass_props(&tessellate(&body, &s.tess));
                Some(match self.metric.as_str() {
                    "mass" => s.document.body_material(self.body).mass_g(mp.volume),
                    "volume" => mp.volume,
                    _ => mp.area,
                })
            }
            _ => {
                let mut args = self.study.clone()?;
                args["body"] = json!(body_id_to_string(self.body));
                let r = super::simulate::run(s, "simulate.static", &args).ok()?;
                let key = if self.metric == "max_von_mises" {
                    "max_von_mises_mpa"
                } else {
                    "max_displacement_mm"
                };
                r[key].as_f64()
            }
        }
    }
}

struct Range {
    name: String,
    min: f64,
    max: f64,
    unit: String,
}

pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let list = req(args, "parameters")?
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam("'parameters' is a list".into()))?;
    let mut ranges = Vec::with_capacity(list.len());
    for p in list {
        let name = str_req(p, "name")?.to_string();
        if !s.document.parameters().items.contains_key(&name) {
            return Err(ApiError::InvalidParam(format!(
                "no user parameter '{name}' (parameter.set creates one)"
            )));
        }
        let (min, max) = (f64_req(p, "min")?, f64_req(p, "max")?);
        if min.is_nan() || max.is_nan() || min >= max {
            return Err(ApiError::InvalidParam(format!(
                "'{name}': min must be below max"
            )));
        }
        ranges.push(Range {
            name,
            min,
            max,
            unit: str_opt(p, "unit")?.unwrap_or("").to_string(),
        });
    }
    if ranges.is_empty() {
        return Err(ApiError::InvalidParam("no parameters to vary".into()));
    }
    let obj = req(args, "objective")?;
    let objective = Measure::of(s, obj)?;
    let maximize = str_opt(obj, "goal")? == Some("max");
    let mut constraints = Vec::new();
    if let Some(Value::Array(cs)) = get(args, "constraints") {
        for c in cs {
            constraints.push((Measure::of(s, c)?, f64_opt(c, "min")?, f64_opt(c, "max")?));
        }
    }
    let iterations = f64_opt(args, "iterations")?
        .unwrap_or(40.0)
        .clamp(5.0, 300.0) as usize;
    let originals: Vec<String> = ranges
        .iter()
        .map(|r| s.document.parameters().items[&r.name].expression.clone())
        .collect();

    let n = ranges.len();
    let mut evals = 0usize;
    let mut history: Vec<Value> = Vec::new();
    // Cost of a point in the unit box (penalised constraints).
    let mut cost = |s: &mut Session, x: &[f64]| -> f64 {
        evals += 1;
        for (r, xi) in ranges.iter().zip(x) {
            let v = r.min + (r.max - r.min) * xi.clamp(0.0, 1.0);
            let e = format!("{v} {}", r.unit);
            if s.document.set_parameter(&r.name, e.trim()).is_err() {
                return f64::INFINITY;
            }
        }
        let report = s.regenerate();
        if !report["failed"].as_array().is_none_or(|f| f.is_empty()) {
            return f64::INFINITY;
        }
        let Some(f) = objective.eval(s) else {
            return f64::INFINITY;
        };
        let mut c = if maximize { -f } else { f };
        let scale = f.abs().max(1e-9);
        for (m, lo, hi) in &constraints {
            let Some(v) = m.eval(s) else {
                return f64::INFINITY;
            };
            let viol = lo.map_or(0.0, |l| (l - v).max(0.0) / l.abs().max(1e-9))
                + hi.map_or(0.0, |h| (v - h).max(0.0) / h.abs().max(1e-9));
            c += 1e3 * scale * viol * viol + if viol > 0.0 { scale } else { 0.0 };
        }
        history.push(json!({"x": x, "objective": f, "cost": c}));
        c
    };
    // Nelder–Mead in the unit box from its centre.
    let mut simplex: Vec<Vec<f64>> = vec![vec![0.5; n]];
    for i in 0..n {
        let mut v = vec![0.5; n];
        v[i] = 0.85;
        simplex.push(v);
    }
    let mut costs: Vec<f64> = simplex.iter().map(|v| cost(s, v)).collect();
    for _ in 0..iterations {
        let mut order: Vec<usize> = (0..=n).collect();
        order.sort_by(|&a, &b| costs[a].total_cmp(&costs[b]));
        simplex = order.iter().map(|&i| simplex[i].clone()).collect();
        costs = order.iter().map(|&i| costs[i]).collect();
        let spread = costs[n] - costs[0];
        if spread.is_finite() && spread.abs() <= 1e-6 * costs[0].abs().max(1e-12) {
            break;
        }
        let centroid: Vec<f64> = (0..n)
            .map(|j| simplex[..n].iter().map(|v| v[j]).sum::<f64>() / n as f64)
            .collect();
        let along = |t: f64| -> Vec<f64> {
            (0..n)
                .map(|j| (centroid[j] + t * (simplex[n][j] - centroid[j])).clamp(0.0, 1.0))
                .collect()
        };
        let xr = along(-1.0);
        let cr = cost(s, &xr);
        if cr < costs[0] {
            let xe = along(-2.0);
            let ce = cost(s, &xe);
            if ce < cr {
                simplex[n] = xe;
                costs[n] = ce;
            } else {
                simplex[n] = xr;
                costs[n] = cr;
            }
        } else if cr < costs[n - 1] {
            simplex[n] = xr;
            costs[n] = cr;
        } else {
            let xc = along(0.5);
            let cc = cost(s, &xc);
            if cc < costs[n] {
                simplex[n] = xc;
                costs[n] = cc;
            } else {
                // Shrink towards the best.
                for i in 1..=n {
                    let v: Vec<f64> = (0..n)
                        .map(|j| simplex[0][j] + 0.5 * (simplex[i][j] - simplex[0][j]))
                        .collect();
                    costs[i] = cost(s, &v);
                    simplex[i] = v;
                }
            }
        }
    }
    let best = (0..=n)
        .min_by(|&a, &b| costs[a].total_cmp(&costs[b]))
        .unwrap_or(0);
    if !costs[best].is_finite() {
        for (r, e) in ranges.iter().zip(&originals) {
            let _ = s.document.set_parameter(&r.name, e);
        }
        s.regenerate();
        return Err(ApiError::Failed(
            "no feasible design: every trial failed to regenerate or measure".into(),
        ));
    }
    let x = simplex[best].clone();
    let final_cost = cost(s, &x);
    let objective_value = objective.eval(s);
    let values: serde_json::Map<String, Value> = ranges
        .iter()
        .zip(&x)
        .map(|(r, xi)| (r.name.clone(), json!(r.min + (r.max - r.min) * xi)))
        .collect();
    let mut cons = Vec::new();
    for (m, lo, hi) in &constraints {
        let v = m.eval(s);
        cons.push(json!({"metric": m.metric, "value": v, "min": lo, "max": hi,
            "satisfied": v.is_some_and(|v| lo.is_none_or(|l| v >= l - 1e-9) && hi.is_none_or(|h| v <= h + 1e-9))}));
    }
    Ok(json!({
        "parameters": values,
        "objective": {"metric": objective.metric, "value": objective_value, "goal": if maximize { "max" } else { "min" }},
        "constraints": cons,
        "evaluations": evals,
        "cost": final_cost,
        "trials": history.len(),
    }))
}
