//! Bounded searches for a valid blend size, and optional tangent conic
//! deformation beyond the circular radius limit. Every accepted candidate
//! is built on the original body and validated by the normal construction.

use super::{Blend, BlendOptions, Method, chain, direct, sections_for, strict_with_path, strip};
use crate::ModelResult;
use cad_brep::{Body, EdgeId};

/// A blend and the size it actually used.
#[derive(Clone, Debug)]
pub struct AdaptiveBlend {
    /// The resulting solid.
    pub body: Body,
    /// Requested radius, chord, or first chamfer distance.
    pub requested_size: f64,
    /// Applied radius/contact size, chord, or first chamfer distance.
    pub applied_size: f64,
    /// Largest tested valid standard size when the request was limited.
    pub limit: Option<f64>,
    /// The round was changed into a non-circular tangent conic.
    pub deformed: bool,
    /// Rational weight relative to a circular section (1 = circle).
    pub weight_scale: f64,
    /// Whether direct topology construction produced the solid.
    pub direct: bool,
}

/// The size at which the contacts of rounds that meet on a shared face
/// just touch, below `requested`: the strip check's estimate, taken again
/// at that size until the contacts no longer cross (a few times at most).
fn touching_size(
    body: &Body,
    edges: &[EdgeId],
    blend: &Blend,
    opts: &BlendOptions,
    requested: f64,
    minimum: f64,
) -> Option<f64> {
    let chains = chain::chains(body, edges, opts.tangent_chain);
    let mut size = requested;
    for _ in 0..8 {
        let b = blend.with_size(size);
        let sections: Vec<_> = chains
            .iter()
            .map(|c| sections_for(body, c, &b, opts.flip))
            .collect();
        match strip::check(body, &chains, &sections, size, &[]) {
            Ok(_) => return (size < requested).then_some(size),
            Err(o) if o.limit > minimum && o.limit < size => size = o.limit,
            Err(_) => return None,
        }
    }
    None
}

/// Builds the requested blend, or limits it to a tested valid size when
/// `auto_limit` is enabled. `deform_beyond_limit` optionally replaces a
/// capped constant round with a tangent conic through the same contacts.
/// If no positive size works, the original topology/geometry error remains.
pub fn blend_adaptive(
    body: &Body,
    edges: &[EdgeId],
    blend: Blend,
    opts: &BlendOptions,
    feature: u32,
) -> ModelResult<AdaptiveBlend> {
    let requested = blend.size();
    // Deformation uses the contact-fit limit: a clipped solid tool can
    // retain a huge circular arc after its original support faces vanish,
    // but that is not a suitable pair of contacts for a tangent conic.
    let mut fit_options = *opts;
    if opts.deform_beyond_limit {
        fit_options.method = Method::Direct;
    }
    let first_error = match strict_with_path(body, edges, blend.clone(), &fit_options, feature) {
        Ok((body, direct)) => {
            return Ok(AdaptiveBlend {
                body,
                requested_size: requested,
                applied_size: requested,
                limit: None,
                deformed: false,
                weight_scale: 1.0,
                direct,
            });
        }
        Err(error) => error,
    };
    if !(opts.auto_limit || opts.deform_beyond_limit)
        || !requested.is_finite()
        || requested <= body.tol.linear
        || body.is_mesh()
        || edges.is_empty()
    {
        return Err(first_error);
    }
    let minimum = body.tol.linear * 16.0;
    let complex = edges.iter().any(|&e| {
        !matches!(
            body.edges[e].curve,
            cad_geom::Curve3::Line(_) | cad_geom::Curve3::Circle(_)
        )
    });
    let scale = body.bbox().size().length().max(minimum);
    let mut high = requested;
    let mut trial = (requested * 0.5).min(scale);
    let attempt = |s: f64| {
        strict_with_path(body, edges, blend.with_size(s), &fit_options, feature)
            .ok()
            .map(|r| (s, r))
    };
    // Rounds that meet on a face they share: the check knows the size at
    // which their contacts just touch (exact for straight edges between
    // planes), where the face is eliminated and the rounds share an edge.
    // The bisection below only gets within its step of that size and left
    // a sliver of the face (a 0.1 um strip, 10 mm long), which the next
    // blend along the outline then tripped over.
    let mut best = touching_size(body, edges, &blend, opts, requested, minimum)
        .and_then(attempt)
        .or_else(|| {
            opts.limit_seed
                .filter(|s| s.is_finite() && *s > minimum && *s < requested)
                .and_then(attempt)
        });
    for _ in 0..18 {
        if best.is_some() {
            break;
        }
        if trial <= minimum {
            break;
        }
        if let Ok(result) =
            strict_with_path(body, edges, blend.with_size(trial), &fit_options, feature)
        {
            best = Some((trial, result));
            break;
        }
        high = trial;
        trial *= 0.5;
    }
    let Some((mut low, mut result)) = best else {
        return Err(first_error);
    };
    // Canal/fold construction can cost seconds per candidate. Reuse the
    // saved, revalidated seed and make only two refinements on complex
    // edges, rather than blocking a drag on a full diagnostic search.
    for _ in 0..if complex { 2 } else { 16 } {
        // Logarithmic steps handle requests many orders larger than the
        // part; linear steps refine the local boundary once bracketed.
        let mid = if high / low > 2.0 {
            high.sqrt() * low.sqrt()
        } else {
            (high + low) * 0.5
        };
        if high - low <= body.tol.linear * 8.0 {
            break;
        }
        match strict_with_path(body, edges, blend.with_size(mid), &fit_options, feature) {
            Ok(candidate) => {
                low = mid;
                result = candidate;
            }
            Err(_) => high = mid,
        }
    }
    if opts.deform_beyond_limit && matches!(blend, Blend::Fillet(_)) {
        let chains = chain::chains(body, edges, opts.tangent_chain);
        for base in [low, low * 0.999, low * 0.99] {
            let conic = Blend::Fillet(base);
            let weight_scale = (base / requested).sqrt().max(0.05);
            let sections: Vec<_> = chains
                .iter()
                .map(|c| sections_for(body, c, &conic, opts.flip))
                .collect();
            let Ok(coincident) = strip::check(body, &chains, &sections, base, &[]) else {
                continue;
            };
            if let Ok(out) = direct(
                body,
                &chains,
                &conic,
                opts.flip,
                feature,
                !coincident.is_empty(),
                weight_scale,
                &[],
            ) && !out.is_empty()
                && !out.shells.is_empty()
                && out.shells.iter().all(|(_, s)| s.closed)
                && cad_brep::validate(&out).is_empty()
            {
                return Ok(AdaptiveBlend {
                    body: out,
                    requested_size: requested,
                    applied_size: base,
                    limit: Some(low),
                    deformed: true,
                    weight_scale,
                    direct: true,
                });
            }
        }
    }
    Ok(AdaptiveBlend {
        body: result.0,
        requested_size: requested,
        applied_size: low,
        limit: Some(low),
        deformed: false,
        weight_scale: 1.0,
        direct: result.1,
    })
}
