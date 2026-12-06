//! `sketch.import_drawing` and `sketch.inspect_drawing`: SVG and DXF files
//! into a sketch (Insert SVG / Insert DXF), through
//! [`cad_io::drawing`]: read, place, heal, convert.

use super::*;
use cad_io::drawing::heal::{HealOptions, Healed, IssueKind, heal};
use cad_io::drawing::place::{Anchor, Fit, Placement};
use cad_io::drawing::to_sketch::{ToSketchOptions, add_to_sketch};
use cad_io::drawing::{
    Drawing, DxfOptions, Format, Progress, SvgOptions, UnitSource, read_dxf_bytes, read_svg_bytes,
};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "sketch.inspect_drawing" => inspect(s, args),
        "sketch.import_drawing" => import(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

/// Millimetres per unit for a unit name.
pub(crate) fn unit_mm(name: &str) -> Option<f64> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "mm" | "millimeter" | "millimetre" | "millimeters" | "millimetres" => 1.0,
        "cm" => 10.0,
        "m" => 1000.0,
        "in" | "inch" | "inches" => 25.4,
        "ft" | "foot" | "feet" => 304.8,
        "pt" | "point" | "points" => 25.4 / 72.0,
        "pc" | "pica" => 25.4 / 6.0,
        "um" | "micron" | "microns" => 0.001,
        "mil" | "thou" => 0.0254,
        _ => return None,
    })
}

/// The file's bytes and its format (from `format`, the extension, or the
/// content).
fn source(args: &Value) -> ApiResult<(Vec<u8>, Format, String)> {
    let (bytes, label) = match (str_opt(args, "path")?, str_opt(args, "data")?) {
        (Some(p), _) => {
            #[cfg(not(target_arch = "wasm32"))]
            let bytes = std::fs::read(p)
                .map_err(|e| ApiError::InvalidParam(format!("cannot read '{p}': {e}")))?;
            #[cfg(target_arch = "wasm32")]
            let bytes: Vec<u8> = {
                return Err(ApiError::InvalidParam(format!(
                    "files cannot be read by path here; pass 'data' ({p})"
                )));
            };
            (bytes, p.to_string())
        }
        (None, Some(d)) => (d.as_bytes().to_vec(), "data".to_string()),
        (None, None) => {
            return Err(ApiError::InvalidParam(
                "give 'path' (a .svg or .dxf file) or 'data' (its text)".into(),
            ));
        }
    };
    let format = match str_opt(args, "format")?.map(|f| f.trim().to_ascii_lowercase()) {
        Some(f) if f == "svg" || f == "svgz" => Format::Svg,
        Some(f) if f == "dxf" => Format::Dxf,
        Some(f) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown format '{f}': use svg or dxf"
            )));
        }
        None => {
            let lower = label.to_ascii_lowercase();
            if lower.ends_with(".svg") || lower.ends_with(".svgz") {
                Format::Svg
            } else if lower.ends_with(".dxf") {
                Format::Dxf
            } else {
                // By content: XML or gzip is SVG, anything else DXF.
                let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_string();
                if head.contains("<svg")
                    || head.trim_start().starts_with("<?xml")
                    || bytes.starts_with(&[0x1f, 0x8b])
                {
                    Format::Svg
                } else {
                    Format::Dxf
                }
            }
        }
    };
    Ok((bytes, format, label))
}

/// Reads the drawing of `args`.
fn read(args: &Value) -> ApiResult<Drawing> {
    let (bytes, format, label) = source(args)?;
    let failed = |e: String| ApiError::Failed(format!("{label}: {e}"));
    match format {
        Format::Svg => {
            let opts = SvgOptions {
                dpi: f64_opt(args, "dpi")?.unwrap_or(96.0),
                include_hidden: bool_opt(args, "include_hidden", false)?,
            };
            if !(opts.dpi.is_finite() && opts.dpi > 0.0) {
                return Err(ApiError::InvalidParam("'dpi' must be positive".into()));
            }
            read_svg_bytes(&bytes, &opts, Progress::NONE).map_err(|e| failed(e.to_string()))
        }
        Format::Dxf => read_dxf_bytes(&bytes, &DxfOptions::default(), Progress::NONE)
            .map_err(|e| failed(e.to_string())),
    }
}

/// The placement asked for (`units` / `mm_per_unit` override the file's
/// units).
fn placement(args: &Value, d: &Drawing) -> ApiResult<Placement> {
    let mut p = Placement {
        mm_per_unit: d.units.mm_per_unit,
        anchor: Anchor::Center,
        ..Default::default()
    };
    if let Some(u) = str_opt(args, "units")? {
        let per = unit_mm(u).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "unknown unit '{u}': use mm, cm, m, in, ft, pt, pc, um or mil"
            ))
        })?;
        p.mm_per_unit = per;
    }
    if let Some(k) = f64_opt(args, "mm_per_unit")? {
        p.mm_per_unit = k;
    }
    if let Some(k) = f64_opt(args, "scale")? {
        p.scale = k;
    }
    p.fit = match (f64_opt(args, "fit_width")?, f64_opt(args, "fit_height")?) {
        (Some(w), Some(h)) => Some(Fit::Box(w, h)),
        (Some(w), None) => Some(Fit::Width(w)),
        (None, Some(h)) => Some(Fit::Height(h)),
        (None, None) => None,
    };
    p.stretch = [
        f64_opt(args, "stretch_x")?.unwrap_or(1.0),
        f64_opt(args, "stretch_y")?.unwrap_or(1.0),
    ];
    p.skew = [
        f64_opt(args, "skew_x")?.unwrap_or(0.0).to_radians(),
        f64_opt(args, "skew_y")?.unwrap_or(0.0).to_radians(),
    ];
    p.rotate = f64_opt(args, "rotate")?.unwrap_or(0.0).to_radians();
    p.mirror_x = bool_opt(args, "mirror_x", false)?;
    p.mirror_y = bool_opt(args, "mirror_y", false)?;
    if let Some(a) = str_opt(args, "anchor")? {
        p.anchor = Anchor::from_name(a).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "unknown anchor '{a}': use origin, center, bottom_left, bottom_right, top_left or top_right"
            ))
        })?;
    }
    if let Some(at) = vec2_opt(args, "at")? {
        p.at = at;
    }
    Ok(p)
}

/// The healing asked for.
fn heal_options(args: &Value, d: &Drawing) -> ApiResult<HealOptions> {
    let mut h = HealOptions::default();
    if let Some(t) = f64_opt(args, "join_tolerance")? {
        if !(t.is_finite() && t >= 0.0) {
            return Err(ApiError::InvalidParam(
                "'join_tolerance' must be zero or positive".into(),
            ));
        }
        h.join_tolerance = t;
    }
    h.remove_duplicates = bool_opt(args, "remove_duplicates", true)?;
    h.find_crossings = bool_opt(args, "find_crossings", true)?;
    if let Some(list) = get(args, "layers") {
        let names = list.as_array().ok_or_else(|| {
            ApiError::InvalidParam("'layers' must be a list of layer names".into())
        })?;
        let mut picked = Vec::new();
        for n in names {
            let n = n.as_str().ok_or_else(|| {
                ApiError::InvalidParam("'layers' must be a list of layer names".into())
            })?;
            let i = d
                .layers
                .iter()
                .position(|l| l.name.eq_ignore_ascii_case(n))
                .ok_or_else(|| ApiError::InvalidParam(format!("no layer '{n}' in the file")))?;
            picked.push(i);
        }
        h.layers = Some(picked);
    }
    Ok(h)
}

/// Reads, places and heals.
fn prepare(args: &Value) -> ApiResult<(Drawing, Placement, Healed)> {
    let d = read(args)?;
    if d.shapes.is_empty() && d.points.is_empty() {
        return Err(ApiError::Failed(format!(
            "the file has nothing to import{}",
            if d.notes.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    d.notes
                        .iter()
                        .map(|n| n.message.clone())
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            }
        )));
    }
    let p = placement(args, &d)?;
    // The anchor and a fit to a size are those of what is inserted: the
    // chosen layers, not the whole file.
    let ho = heal_options(args, &d)?;
    let chosen = d.on_layers(ho.layers.as_deref());
    let xf = p.transform(&chosen).map_err(|e| match e {
        cad_io::drawing::place::PlaceError::Empty => {
            ApiError::Failed("nothing is left to import on the chosen layers".into())
        }
        e => ApiError::InvalidParam(e.to_string()),
    })?;
    let placed = chosen.transformed(&xf);
    let h = heal(&placed, &ho);
    Ok((d, p, h))
}

fn summary(d: &Drawing, p: &Placement, h: &Healed, max_issues: usize) -> Value {
    let units = match &d.units.source {
        UnitSource::Declared(s) => json!({"declared": s, "mm_per_unit": d.units.mm_per_unit}),
        UnitSource::Assumed(s) => json!({"assumed": s, "mm_per_unit": d.units.mm_per_unit}),
    };
    let bounds = {
        let mut lo = Vec2::splat(f64::INFINITY);
        let mut hi = Vec2::splat(f64::NEG_INFINITY);
        for p in &h.nodes {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        for c in &h.curves {
            let (a, b) = c.seg.bounds();
            lo = lo.min(a);
            hi = hi.max(b);
        }
        if lo.x.is_finite() {
            json!({"min": v2(lo), "max": v2(hi), "size": v2(hi - lo)})
        } else {
            Value::Null
        }
    };
    let mut shapes_per_layer = vec![0usize; d.layers.len()];
    for s in &d.shapes {
        if let Some(n) = shapes_per_layer.get_mut(s.layer) {
            *n += 1;
        }
    }
    let layers: Vec<Value> = d
        .layers
        .iter()
        .zip(&shapes_per_layer)
        .map(|(l, n)| json!({"name": l.name, "visible": l.visible, "shapes": n}))
        .collect();
    let issues: Vec<Value> = h
        .issues
        .iter()
        .take(max_issues)
        .map(|i| {
            let (kind, extra) = match i.kind {
                IssueKind::OpenEnd => ("open_end", Value::Null),
                IssueKind::Gap { size } => ("gap", json!(round6(size))),
                IssueKind::Branch { ends } => ("branch", json!(ends)),
                IssueKind::Crossing => ("crossing", Value::Null),
            };
            let mut v = json!({"kind": kind, "at": v2(i.at)});
            if !extra.is_null() {
                v[if kind == "gap" { "size" } else { "ends" }] = extra;
            }
            if let Some(s) = i.shape.and_then(|s| d.shapes.get(s)) {
                v["source"] = json!(s.source);
            }
            v
        })
        .collect();
    let st = &h.stats;
    json!({
        "format": format!("{:?}", d.format).to_ascii_lowercase(),
        "units": units,
        "mm_per_unit": p.mm_per_unit,
        "bounds": bounds,
        "layers": layers,
        "shapes": d.shapes.len(),
        "segments": d.segment_count(),
        "heal": {
            "curves": st.curves,
            "nodes": st.nodes,
            "gaps_closed": st.gaps_closed,
            "largest_gap_closed": round6(st.largest_gap_closed),
            "duplicates_removed": st.duplicates_removed,
            "degenerate_removed": st.degenerate_removed,
            "open_ends": st.open_ends,
            "branches": st.branches,
            "crossings": st.crossings,
            "closed_loops": st.closed_loops,
        },
        "issues": issues,
        "notes": d.notes.iter().map(|n| json!({"message": n.message, "source": n.source, "count": n.count})).collect::<Vec<_>>(),
    })
}

fn inspect(_s: &mut Session, args: &Value) -> ApiResult<Value> {
    let (d, p, h) = prepare(args)?;
    let max = int_opt(args, "max_issues")?.unwrap_or(100).clamp(0, 10_000) as usize;
    Ok(summary(&d, &p, &h, max))
}

fn import(s: &mut Session, args: &Value) -> ApiResult<Value> {
    // A new sketch on `plane` (Insert with no active sketch asks
    // for a plane), else the given or active sketch.
    let plane = get(args, "plane").filter(|v| !v.is_null());
    let target = match (plane, feature_opt(args, "sketch")?) {
        (Some(_), Some(_)) => {
            return Err(ApiError::InvalidParam(
                "give 'sketch' or 'plane', not both".into(),
            ));
        }
        (Some(p), None) => Err(plane_of(s, Some(p))?),
        (None, explicit) => Ok(s.sketch_target(explicit)?),
    };
    let (d, p, h) = prepare(args)?;
    if h.curves.is_empty() && h.points.is_empty() {
        return Err(ApiError::Failed(
            "nothing is left to import on the chosen layers".into(),
        ));
    }
    // The sketch is made only once the file is known to give geometry, so a
    // failed import leaves nothing behind (the command is one undo step).
    let id = match target {
        Ok(id) => id,
        Err(plane) => {
            let id = s.document.add_sketch(plane);
            s.active_sketch = Some(id);
            s.selection.clear();
            s.regenerate();
            id
        }
    };
    let opts = ToSketchOptions {
        construction: bool_opt(args, "construction", false)?,
        ..Default::default()
    };
    let ins = s
        .document
        .edit_sketch(id, |sk| add_to_sketch(sk, &h, &opts))?;
    let max = int_opt(args, "max_issues")?.unwrap_or(100).clamp(0, 10_000) as usize;
    let mut v = summary(&d, &p, &h, max);
    let c = ins.counts;
    v["created"] = json!({
        "curves": ins.curves.len(),
        "entities": ins.entities.len(),
        "lines": c.lines,
        "arcs": c.arcs,
        "circles": c.circles,
        "ellipses": c.ellipses,
        "conics": c.conics,
        "splines": c.splines,
        "points": c.points,
    });
    v["conversion_notes"] = json!(ins.notes);
    v["sketch"] = json!(id.0);
    v["regeneration"] = s.regenerate();
    if let Some(solved) = s.document.solved_sketch(id) {
        v["profiles"] = json!(solved.profiles.len());
        v["solve"] =
            json!({"status": format!("{:?}", solved.solve.status), "dof": solved.solve.dof});
    }
    // The new geometry is the selection, ready to move or constrain.
    s.selection.sketch_entities = ins.curves;
    s.selection.sketch_constraints.clear();
    Ok(v)
}
