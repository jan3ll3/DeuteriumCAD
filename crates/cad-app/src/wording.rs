//! The words the dialogs show for what the commands take and say: the
//! label of a choice (`one_side` reads "One Side", the specified word where it has
//! one), and a command's message as the user reads it (no "invalid
//! parameter:" category, no argument names to pass). The values sent to the
//! commands, and what the commands answer an agent over MCP, stay as they
//! are: the wording changes only here, at the dialog.

/// Choices whose label is not the value's own words (the specified wording,
/// `docs/behaviour/`): (field, value, label); an empty field stands
/// for any.
const LABELS: &[(&str, &str, &str)] = &[
    // Extrude's Direction (solid-create.md 1.2): one side along the sketch
    // normal, the same flipped, or symmetric.
    ("direction", "normal", "One Side"),
    ("direction", "reverse", "One Side (Flipped)"),
    // Operation (solid-create.md 0.6).
    ("operation", "new", "New Body"),
    // Fillet Type and Chamfer Type (solid-modify-construct.md 3.2).
    ("type", "radius", "Constant Radius"),
    ("type", "distance_angle", "Distance and Angle"),
    // Hole Extents (solid-create.md 7.1): through every body is All.
    ("extent", "through", "All"),
    // Joint motion types (assemble.md 1.1).
    ("type", "pin_slot", "Pin-Slot"),
];

/// The label of value `value` of choice field `key`.
pub fn choice(key: &str, value: &str) -> String {
    if let Some((_, _, label)) = LABELS
        .iter()
        .find(|(k, v, _)| *v == value && (k.is_empty() || *k == key))
    {
        return (*label).to_string();
    }
    // A word already in capitals (X, XY, M6) stays; a lower-case one reads
    // as words with capitals: "face_count" is "Face Count".
    if value.chars().any(|c| c.is_ascii_uppercase()) {
        return value.to_string();
    }
    value
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The label of a command parameter in a command form: the dialog's word
/// where one is known, else the parameter's own words ("faces_x" is "Faces
/// X").
pub fn parameter(command: &str, name: &str) -> String {
    const NAMES: &[(&str, &str, &str)] = &[
        // FORM shapes (form.md 1.2): the counts of faces along each side.
        ("", "faces_x", "Length Faces"),
        ("", "faces_y", "Width Faces"),
        ("", "faces_z", "Height Faces"),
        ("", "faces_around", "Faces Around"),
        ("", "faces_tube", "Tube Faces"),
        ("", "form", "Form"),
        ("", "new", "New Form Body"),
        ("", "body", "Form Body"),
        ("", "center", "Center"),
        ("", "plane", "Plane"),
        ("", "other_side", "Other Side"),
        ("", "pull_type", "Pull Type"),
        ("assemble.drive", "joint", "Joint"),
        ("assemble.drive", "value", "Value"),
        ("assemble.motion_link", "lead", "Lead"),
    ];
    if let Some((_, _, label)) = NAMES
        .iter()
        .find(|(c, n, _)| *n == name && (c.is_empty() || *c == command))
    {
        return (*label).to_string();
    }
    choice("", name)
}

/// The category words the command layer puts in front of a message (the
/// error's kind, for an agent), which a dialog leaves out.
const PREFIXES: &[&str] = &[
    "invalid parameter: ",
    "invalid profile: ",
    "degenerate input: ",
    "degenerate geometry: ",
];

/// A command's message as a dialog or the status bar shows it: the error
/// categories ("invalid parameter:", "invalid profile:") and the hints at
/// arguments to pass ("(or pass 'body')", "or pass 'sets'") are left out.
pub fn for_user(message: &str) -> String {
    let mut m = message.to_string();
    // The categories, wherever a message part starts ("Rib1 failed:
    // invalid profile: ...", doubled ones too).
    loop {
        let before = m.len();
        for p in PREFIXES {
            while let Some(rest) = m.strip_prefix(p) {
                m = rest.to_string();
            }
            let inner = format!(": {p}");
            while let Some(i) = m.find(&inner) {
                m.replace_range(i + 2..i + inner.len(), "");
            }
        }
        if m.len() == before {
            break;
        }
    }
    without_pass_hints(&m)
}

/// [`for_user`] as a sentence of its own: with a capital.
pub fn sentence(message: &str) -> String {
    let m = for_user(message);
    let mut c = m.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => m,
    }
}

/// `message` without the hints at command arguments: " (or pass 'body')"
/// goes, "(select their bodies or pass 'sets')" keeps "(select their
/// bodies)", "; pass 'path'…" and ", or pass 'sketch'" go.
fn without_pass_hints(message: &str) -> String {
    let mut m = message.to_string();
    for lead in [
        " (or pass '",
        ", or pass '",
        " or pass '",
        "; pass '",
        ", pass '",
    ] {
        while let Some(i) = m.find(lead) {
            let after = i + lead.len();
            // The hint runs to the closing parenthesis it sits in, else to
            // the end of the clause.
            let in_parens = m[..i]
                .rfind('(')
                .is_some_and(|o| m[o..i].find(')').is_none());
            let end = if lead.starts_with(" (") {
                m[after..].find(')').map_or(m.len(), |j| after + j + 1)
            } else if in_parens {
                m[after..].find(')').map_or(m.len(), |j| after + j)
            } else {
                m[after..].find(['.', ';']).map_or(m.len(), |j| after + j)
            };
            m.replace_range(i..end, "");
        }
    }
    m
}

/// A failed run's message in a tool dialog that took the run back: the
/// command layer's note that the feature was kept in the timeline (true for
/// an agent, whose failed feature stays) is left out, since the dialog
/// keeps nothing, and so is the name of that feature ("Rib1 failed: ").
pub fn rolled_back(message: &str) -> String {
    let mut m = for_user(message);
    if let Some(i) = m.find(" (feature ")
        && m[i..].contains("kept in the timeline")
    {
        let end = m[i..].find(')').map_or(m.len(), |j| i + j + 1);
        m = format!("{}{}", &m[..i], &m[end..]);
    }
    match m.split_once(" failed: ") {
        Some((name, rest)) if !name.contains(' ') => rest.to_string(),
        _ => m,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_read_as_words() {
        assert_eq!(choice("direction", "normal"), "One Side");
        assert_eq!(choice("direction", "reverse"), "One Side (Flipped)");
        assert_eq!(choice("direction", "symmetric"), "Symmetric");
        assert_eq!(choice("direction", "X"), "X");
        assert_eq!(choice("operation", "new"), "New Body");
        assert_eq!(choice("operation", "intersect"), "Intersect");
        assert_eq!(choice("type", "equal_distance"), "Equal Distance");
        assert_eq!(choice("type", "two_distances"), "Two Distances");
        assert_eq!(choice("type", "distance_angle"), "Distance and Angle");
        assert_eq!(choice("type", "pin_slot"), "Pin-Slot");
        assert_eq!(choice("type", "radius"), "Constant Radius");
        assert_eq!(choice("extent", "to_next"), "To Next");
        assert_eq!(choice("extent", "through"), "All");
        assert_eq!(choice("method", "auto_surface"), "Auto Surface");
        assert_eq!(choice("size", "M6"), "M6");
        assert_eq!(choice("plane_direction", "u"), "U");
        // A Ruled surface's Type keeps its own word.
        assert_eq!(choice("type", "normal"), "Normal");
    }

    #[test]
    fn parameters_read_as_words() {
        assert_eq!(parameter("form.box", "faces_x"), "Length Faces");
        assert_eq!(parameter("form.box", "size"), "Size");
        assert_eq!(parameter("form.insert_edge", "other_side"), "Other Side");
        assert_eq!(parameter("form.box", "new"), "New Form Body");
    }

    #[test]
    fn messages_lose_the_api_words() {
        assert_eq!(
            for_user("invalid parameter: invalid parameter: 'radii' is a list"),
            "'radii' is a list"
        );
        assert_eq!(
            for_user("Rib1 failed: invalid profile: the wall meets no face"),
            "Rib1 failed: the wall meets no face"
        );
        assert_eq!(
            for_user(
                "a contact set needs two or more components (select their bodies or pass 'sets')"
            ),
            "a contact set needs two or more components (select their bodies)"
        );
        assert_eq!(
            for_user("select a body first (or pass 'body')"),
            "select a body first"
        );
        assert_eq!(
            sentence("pasting needs an active sketch: edit a sketch first, or pass 'sketch'"),
            "Pasting needs an active sketch: edit a sketch first"
        );
        assert_eq!(
            sentence("degenerate input: the draft angle must be under 80°"),
            "The draft angle must be under 80°"
        );
        assert_eq!(
            sentence("the document is not in the library yet; pass 'path' (Project/Folder/Name)"),
            "The document is not in the library yet"
        );
        // Kept where it is true.
        let kept = "Stitch1 failed: invalid profile: no edges meet within the stitch \
                    tolerance (feature 13 kept in the timeline; edit or delete it)";
        assert!(for_user(kept).contains("kept in the timeline"));
        assert_eq!(
            rolled_back(kept),
            "no edges meet within the stitch tolerance"
        );
    }
}
