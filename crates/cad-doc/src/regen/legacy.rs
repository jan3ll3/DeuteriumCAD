//! Names of designs saved before the SOLID > MODIFY audit (October 2026).
//!
//! Two naming rules changed then, and features saved before refer to faces
//! and edges by the old names:
//!
//! - A boolean (and so a fillet, a chamfer or a cut) named every piece of a
//!   face it split `name.split(feature, k)`, also when only one piece was
//!   left; that piece now keeps the face's own name, and a face the other
//!   body only touched stays whole under its name. A feature that ran
//!   several booleans (a fillet of several edges, a combine of several
//!   tools) split the pieces again, `name.split(feature, k).split(feature,
//!   k')`; now it runs one. An old piece name is found again as the face
//!   (or edge) of which it is a piece.
//! - A blend's tools kept the names they were built with (every round of
//!   one Fillet had the same face names); they are now named after their
//!   edge, `TopoName::derived(feature, "blend", [edge, name])`. The blend's
//!   tools are rebuilt to learn the old names, which map to the new ones;
//!   the edges where a tool met the body (`derived(feature, "cut", [face,
//!   tool face, i])`) map the same way. An old name shared by several
//!   rounds meant the first one found, the first edge's, and still does.
//!
//! The mapping is exact (hashes of the same parents), so a name that was
//! never given cannot be matched by accident. It is tried only when a name
//! is missing, so current designs never pay for it.

use super::{Ctx, EvalError, EvalResult};
use crate::feature::{BlendFeature, BlendKind, FeatureKind};
use cad_brep::{Body, EdgeId, FaceId, TopoName};

/// The piece indices tried for one split (a face split into more regions
/// than this was referred to by an index too large to look for).
const PIECES: u32 = 256;

/// The piece indices tried at each step of a chain of splits (a blend's or
/// a combine's booleans one after the other cut a corner off a face at a
/// time: two or three regions each).
const CHAIN_PIECES: u32 = 6;

/// The longest chain of splits looked for.
const CHAIN: usize = 6;

/// The index `k` with `parent.split(s.feature, k) == s`.
fn piece_index(parent: TopoName, s: TopoName) -> Option<u32> {
    (0..PIECES).find(|&k| parent.split(s.feature, k) == s)
}

/// Is `s` a piece of `parent` after at most `depth` splits by the feature
/// that named `s`?
fn is_piece(parent: TopoName, s: TopoName, depth: usize) -> bool {
    fn chain(parent: TopoName, s: TopoName, depth: usize) -> bool {
        (0..CHAIN_PIECES).any(|k| {
            let c = parent.split(s.feature, k);
            c == s || (depth > 1 && chain(c, s, depth - 1))
        })
    }
    piece_index(parent, s).is_some() || (depth > 1 && chain(parent, s, depth))
}

/// What a blend feature built: per edge, the edge's name in the body
/// before it and its tool's names as built; the names of the faces of
/// that body.
struct BlendNames {
    tools: Vec<(TopoName, cad_model::ToolNames)>,
    body_faces: Vec<TopoName>,
}

impl Ctx<'_> {
    /// The face of `body` (a body as it is before active position `pos`)
    /// named `name`, or, for a name of an older design, the face it now
    /// has.
    pub(super) fn face_named(&self, pos: usize, body: &Body, name: TopoName) -> Option<FaceId> {
        // A face merged into another (`cad_model::merge_faces`) is found
        // as the face it is part of now.
        body.face_by_name_or_dissolved(name)
            .or_else(|| self.legacy_face(pos, body, name))
    }

    /// The edge of `body` named `name`, or the edge an older design's name
    /// now refers to.
    pub(super) fn edge_named(&self, pos: usize, body: &Body, name: TopoName) -> Option<EdgeId> {
        body.edge_by_name(name)
            .or_else(|| self.legacy_edge(pos, body, name))
    }

    /// How many booleans one after the other the feature `feature` ran
    /// before the audit (the longest chain of splits its names can carry).
    fn booleans_of(&self, feature: u32) -> usize {
        let n = self
            .def
            .index_of(crate::FeatureId(feature))
            .map(|i| match &self.def.features[i].kind {
                FeatureKind::Blend(b) => b.edges.len(),
                FeatureKind::Boolean(b) => b.tools.len(),
                _ => 2,
            })
            .unwrap_or(1);
        n.clamp(1, CHAIN)
    }

    fn legacy_face(&self, pos: usize, body: &Body, s: TopoName) -> Option<FaceId> {
        let named = |n: TopoName| body.face_by_name(n);
        let depth = self.booleans_of(s.feature);
        // A face of which the old name was the only piece left.
        if let Some((f, _)) = body.faces.iter().find(|(_, f)| is_piece(f.name, s, depth)) {
            return Some(f);
        }
        // A blend tool's face under the name it was built with.
        let blend = self.blend_names(pos, s.feature)?;
        for (edge, tool) in &blend.tools {
            for &o in &tool.faces {
                if o != s && !is_piece(o, s, depth) {
                    continue;
                }
                let t = TopoName::derived(s.feature, "blend", &[*edge, o]);
                let k = piece_index(o, s);
                if let Some(f) = named(t).or_else(|| k.and_then(|k| named(t.split(s.feature, k)))) {
                    return Some(f);
                }
                if let Some((f, _)) = body
                    .faces
                    .iter()
                    .find(|(_, f)| piece_index(t, f.name).is_some())
                {
                    return Some(f);
                }
                // The edge's blend by the direct construction (corners,
                // chains: `derived(feature, "fillet" | "chamfer", [edge])`).
                for role in ["fillet", "chamfer"] {
                    if let Some(f) = named(TopoName::derived(s.feature, role, &[*edge])) {
                        return Some(f);
                    }
                }
            }
        }
        None
    }

    fn legacy_edge(&self, pos: usize, body: &Body, s: TopoName) -> Option<EdgeId> {
        let named = |n: TopoName| body.edge_by_name(n);
        let depth = self.booleans_of(s.feature);
        // A piece of an edge split by a boolean (the first piece keeps the
        // edge's name, the others are its pieces).
        if let Some((e, _)) = body.edges.iter().find(|(_, e)| is_piece(e.name, s, depth)) {
            return Some(e);
        }
        let blend = self.blend_names(pos, s.feature)?;
        for (edge, tool) in &blend.tools {
            // A tool's own edge.
            for &o in &tool.edges {
                if o != s && !is_piece(o, s, depth) {
                    continue;
                }
                let t = TopoName::derived(s.feature, "blend", &[*edge, o]);
                let k = piece_index(o, s);
                if let Some(e) = named(t).or_else(|| k.and_then(|k| named(t.split(s.feature, k)))) {
                    return Some(e);
                }
                // The direct construction's contact edge of that blend on
                // one of the body's faces.
                if let Some(e) = blend
                    .body_faces
                    .iter()
                    .find_map(|n| named(TopoName::derived(s.feature, "contact", &[*edge, *n])))
                {
                    return Some(e);
                }
            }
            // Where the tool met a face of the body.
            for &o in &tool.faces {
                let renamed = TopoName::derived(s.feature, "blend", &[*edge, o]);
                for &n in &blend.body_faces {
                    let cut = |o: TopoName, i: u32| {
                        TopoName::derived(s.feature, "cut", &[n, o, TopoName::new(0, i as u64)])
                    };
                    let Some(i) = (0..PIECES).find(|&i| cut(o, i) == s) else {
                        continue;
                    };
                    // The same intersection, or the only one of that pair.
                    if let Some(e) = named(cut(renamed, i)) {
                        return Some(e);
                    }
                    let found: Vec<EdgeId> =
                        (0..PIECES).filter_map(|j| named(cut(renamed, j))).collect();
                    if let [e] = found[..] {
                        return Some(e);
                    }
                }
            }
        }
        None
    }

    /// The names the feature `feature` built, when it is a blend active
    /// before `pos`.
    fn blend_names(&self, pos: usize, feature: u32) -> Option<BlendNames> {
        let index = self.def.index_of(crate::FeatureId(feature))?;
        let p = self.active[..pos].iter().position(|&i| i == index)?;
        let FeatureKind::Blend(b) = &self.def.features[index].kind else {
            return None;
        };
        let src = self.body_before(p, b.body.0).ok()?;
        let mut ids = Vec::with_capacity(b.edges.len());
        for n in &b.edges {
            ids.push(self.edge_named(p, &src, *n)?);
        }
        let blend = blend_value(self, b).ok()?;
        let names = cad_model::blend_tool_names(&src, &ids, blend, feature);
        Some(BlendNames {
            tools: ids.iter().map(|e| src.edges[*e].name).zip(names).collect(),
            body_faces: src.faces.iter().map(|(_, f)| f.name).collect(),
        })
    }
}

/// The round or the cut of a Fillet or Chamfer feature.
pub(super) fn blend_value(ctx: &Ctx, b: &BlendFeature) -> EvalResult<cad_model::Blend> {
    let positive = |what: &str, v: f64| -> EvalResult<f64> {
        if v > ctx.tol.linear {
            Ok(v)
        } else {
            Err(EvalError(format!("the {what} must be positive")))
        }
    };
    Ok(match &b.kind {
        BlendKind::Fillet {
            radius,
            length2,
            chord,
            radii,
            smooth,
        } => {
            if let Some(second) = length2 {
                cad_model::Blend::FilletTwoLengths(
                    positive("first length", ctx.eval_length(radius)?)?,
                    positive("second length", ctx.eval_length(second)?)?,
                )
            } else if *chord {
                cad_model::Blend::FilletChord(positive("chord", ctx.eval_length(radius)?)?)
            } else if radii.is_empty() {
                cad_model::Blend::Fillet(positive("radius", ctx.eval_length(radius)?)?)
            } else {
                let mut stops = Vec::with_capacity(radii.len());
                for s in radii {
                    if !(0.0..=1.0).contains(&s.position) {
                        return Err(EvalError(
                            "a radius position must be between 0 and 1 along the chain".into(),
                        ));
                    }
                    stops.push((s.position, positive("radius", ctx.eval_length(&s.radius)?)?));
                }
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                cad_model::Blend::FilletVariable {
                    radii: stops,
                    smooth: *smooth,
                }
            }
        }
        BlendKind::Chamfer {
            distance,
            distance2,
            angle,
        } => {
            let d1 = positive("distance", ctx.eval_length(distance)?)?;
            if let Some(a) = angle {
                let a = ctx.eval_angle(a)?;
                if a <= 0.0 || a >= std::f64::consts::PI {
                    return Err(EvalError(
                        "the chamfer angle must be between 0° and 180°".into(),
                    ));
                }
                return Ok(cad_model::Blend::ChamferAngle(d1, a));
            }
            let d2 = match distance2 {
                Some(d) => positive("distance", ctx.eval_length(d)?)?,
                None => d1,
            };
            cad_model::Blend::Chamfer(d1, d2)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_are_found_through_chains_of_splits() {
        let n = TopoName::new(1, 42);
        let one = n.split(7, 3);
        assert!(is_piece(n, one, 1));
        let four = n.split(7, 1).split(7, 0).split(7, 2).split(7, 1);
        assert!(!is_piece(n, four, 1), "one level only");
        assert!(is_piece(n, four, 4));
        // A split by another feature, or of another face, is not a piece.
        assert!(!is_piece(n, n.split(8, 3).split(7, 1), 4));
        assert!(!is_piece(TopoName::new(1, 43), one, 4));
        assert_eq!(piece_index(n, n.split(7, 200)), Some(200));
    }
}
