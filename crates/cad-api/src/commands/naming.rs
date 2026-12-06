//! Names of the bodies an operation makes: every command that makes bodies
//! takes `body_name` (Split Body also `split_name` for the piece it cuts
//! off), applied once it ran, and `feature.edit` renames them the same way.
//! Left out, bodies keep their default names (`Body1`, …, a split piece
//! `Body1-split1`, given by the document when they first appear).

use super::*;
use cad_doc::Document;

/// Does `command` make bodies (does it take `body_name`)?
pub fn makes_bodies(command: &str) -> bool {
    find_command(command).is_some_and(|c| c.params.iter().any(|p| p.name == "body_name"))
}

/// The names asked for in `args` (`body_name`, `split_name`), blank ones
/// left out.
pub(super) fn requested(args: &Value) -> Option<(Option<String>, Option<String>)> {
    let name = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let (body, split) = (name("body_name"), name("split_name"));
    (body.is_some() || split.is_some()).then_some((body, split))
}

/// The bodies feature `id` results in, in order: Split Body's body (it
/// keeps its id) and then the pieces it cut off; any other feature's new
/// bodies.
pub fn result_bodies(doc: &Document, id: FeatureId) -> Vec<BodyId> {
    let mut made: Vec<BodyId> = doc
        .result(id)
        .map(|r| r.created.iter().map(|(b, _)| *b).collect())
        .unwrap_or_default();
    made.sort_by_key(|b| b.index);
    match doc.def().split_source(id) {
        Some(source) => std::iter::once(source).chain(made).collect(),
        None => made,
    }
}

/// Names the bodies of the features a command made (`new`, in timeline
/// order) as its arguments ask.
pub(super) fn after_command(s: &mut Session, new: &[FeatureId], args: &Value) {
    let Some((body, split)) = requested(args) else {
        return;
    };
    let Some(id) = new
        .iter()
        .copied()
        .find(|&f| !result_bodies(&s.document, f).is_empty())
    else {
        return;
    };
    name_bodies(s, id, body.as_deref(), split.as_deref());
}

/// Names feature `id`'s bodies: `body_name` its first (a split's body), the
/// other new bodies `name (2)`, `name (3)`, …, except a split's pieces,
/// which follow the body's name while they keep their default
/// `name-split1`; `split_name` a split's first piece. A name a body already
/// has changes nothing, so a dialog sending its field back is harmless.
pub(super) fn name_bodies(s: &mut Session, id: FeatureId, body: Option<&str>, split: Option<&str>) {
    let bodies = result_bodies(&s.document, id);
    let is_split = s.document.def().split_source(id).is_some();
    let Some((&first, rest)) = bodies.split_first() else {
        return;
    };
    let doc = &mut s.document;
    if let Some(name) = body
        && doc.body_name(first) != name
    {
        let old = doc.body_name(first);
        doc.rename_body(first, name);
        for (k, &b) in rest.iter().enumerate() {
            if is_split {
                let current = doc.body_name(b);
                if let Some(n) = current
                    .strip_prefix(&format!("{old}-split"))
                    .filter(|t| t.parse::<u32>().is_ok())
                {
                    doc.rename_body(b, &format!("{name}-split{n}"));
                }
            } else {
                doc.rename_body(b, &format!("{name} ({})", k + 2));
            }
        }
    }
    if is_split
        && let Some(name) = split
        && let Some((&piece, more)) = rest.split_first()
        && doc.body_name(piece) != name
    {
        doc.rename_body(piece, name);
        for (k, &b) in more.iter().enumerate() {
            doc.rename_body(b, &format!("{name} ({})", k + 2));
        }
    }
}
