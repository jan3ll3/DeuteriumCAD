//! SVG reader: an SVG document as an exact [`Drawing`].
//!
//! Paths (every command, absolute and relative), basic shapes, nested
//! groups and `<svg>` viewports, `<use>` of symbols and shapes, transforms,
//! `viewBox` + `preserveAspectRatio`, presentation attributes, `style`
//! attributes and `<style>` sheets with simple selectors are read exactly:
//! arcs stay elliptical arcs ([`Seg::Arc`]), Béziers stay Béziers, and every
//! transform is applied with [`Seg::transformed`].
//!
//! Coordinates come out in the root's user units (the `viewBox` units, or
//! CSS pixels without one) with y up: the bottom-left corner of the
//! `viewBox` is the origin and its top edge is at `y = height`. The size of
//! a unit in millimetres comes from the root's `width`/`height`
//! ([`Drawing::units`]); without them the units are assumed to be pixels at
//! [`SvgOptions::dpi`].
//!
//! Text, raster images, `foreignObject`, clip paths and masks are skipped
//! and counted in [`Drawing::notes`], as is anything hidden
//! (`display:none`, `visibility:hidden`, `opacity:0`) unless
//! [`SvgOptions::include_hidden`] is set.

mod path;
mod style;
#[cfg(test)]
mod tests;

use super::{
    Affine2, Cancelled, Contour, Drawing, Format, Progress, Seg, Shape, UnitSource, Units,
};
use cad_math::{Point2, Vec2};
use path::{NumError, Scanner};
use roxmltree::{Document, Node, NodeId, ParsingOptions};
use std::borrow::Cow;
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use style::{Computed, Decl, Stylesheet};

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const INKSCAPE_NS: &str = "http://www.inkscape.org/namespaces/inkscape";
const SODIPODI_NS: &str = "http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd";

/// Deepest element nesting followed.
const MAX_DEPTH: u32 = 256;
/// Deepest XML nesting parsed at all (the XML parser recurses per level).
const MAX_XML_DEPTH: usize = 512;
/// Deepest chain of `<use>` references followed.
const MAX_USE_DEPTH: usize = 32;
/// Element visits allowed beyond the document's own elements (repeated
/// `<use>` expansion).
const EXTRA_VISITS: usize = 1_000_000;
/// Segments a drawing may hold before reading stops.
const MAX_SEGMENTS: usize = 20_000_000;
/// Largest decompressed `.svgz`.
const MAX_INFLATED: usize = 512 << 20;

/// How to read an SVG file.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgOptions {
    /// Pixels per inch for `px` and unit-less lengths (96: CSS pixels;
    /// some older tools assumed 72 or 90).
    pub dpi: f64,
    /// Read hidden elements too (`display:none`, `visibility:hidden`,
    /// `opacity:0`, hidden Inkscape layers) instead of skipping them.
    pub include_hidden: bool,
}

impl Default for SvgOptions {
    fn default() -> Self {
        SvgOptions {
            dpi: 96.0,
            include_hidden: false,
        }
    }
}

/// Why an SVG file could not be read.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SvgError {
    /// The file is not well-formed XML.
    #[error("not valid XML: {0}")]
    Xml(String),
    /// The root element is not `<svg>`.
    #[error("not an SVG file (the root element is <{0}>)")]
    NotSvg(String),
    /// The bytes could not be decoded (bad compression, unknown encoding).
    #[error("cannot decode the file: {0}")]
    Encoding(String),
    /// The caller cancelled through the [`Progress`].
    #[error("cancelled")]
    Cancelled,
}

impl From<Cancelled> for SvgError {
    fn from(_: Cancelled) -> Self {
        SvgError::Cancelled
    }
}

/// Reads an SVG document from bytes: UTF-8 (with or without a byte order
/// mark), UTF-16 with a byte order mark, Latin-1 when declared, or
/// gzip-compressed (`.svgz`).
pub fn read_svg_bytes(
    bytes: &[u8],
    opts: &SvgOptions,
    progress: Progress,
) -> Result<Drawing, SvgError> {
    let mut notes = Vec::new();
    let inflated;
    let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
        inflated = gunzip(bytes)?;
        &inflated[..]
    } else {
        bytes
    };
    let text = decode(bytes, &mut notes)?;
    let mut d = read_svg_str(&text, opts, progress)?;
    for n in notes {
        d.note(n, "file");
    }
    Ok(d)
}

/// Reads an SVG document from text.
pub fn read_svg_str(
    text: &str,
    opts: &SvgOptions,
    progress: Progress,
) -> Result<Drawing, SvgError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    progress.report(0.0)?;
    let mut declared = Vec::new();
    let d = with_document(text, &mut declared, |doc, text| {
        read_document(doc, text, opts, progress)
    })??;
    let mut d = d;
    for p in declared {
        d.note(
            format!("namespace prefix '{p}' was not declared; read anyway"),
            "svg",
        );
    }
    progress.report(1.0)?;
    Ok(d)
}

// ---------------------------------------------------------------------
// Bytes to text
// ---------------------------------------------------------------------

fn gunzip(b: &[u8]) -> Result<Vec<u8>, SvgError> {
    let bad = |m: &str| SvgError::Encoding(format!("gzip: {m}"));
    if b.len() < 18 {
        return Err(bad("truncated"));
    }
    if b[2] != 8 {
        return Err(bad("unknown compression method"));
    }
    let flg = b[3];
    let mut i = 10usize;
    if flg & 4 != 0 {
        let xlen = u16::from_le_bytes([b[i], b[i + 1]]) as usize;
        i += 2 + xlen;
    }
    for bit in [8u8, 16] {
        if flg & bit != 0 {
            let z = b
                .get(i..)
                .and_then(|r| r.iter().position(|&c| c == 0))
                .ok_or_else(|| bad("truncated header"))?;
            i += z + 1;
        }
    }
    if flg & 2 != 0 {
        i += 2;
    }
    let data = b.get(i..).ok_or_else(|| bad("truncated header"))?;
    miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_INFLATED)
        .map_err(|e| bad(&format!("{:?}", e.status)))
}

fn decode<'b>(b: &'b [u8], notes: &mut Vec<String>) -> Result<Cow<'b, str>, SvgError> {
    let utf16 = |b: &[u8], le: bool| -> String {
        let units = b.as_chunks::<2>().0.iter().map(|c| {
            if le {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        });
        char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    if let Some(r) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Ok(utf8(r, notes));
    }
    if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        return Ok(Cow::Owned(utf16(r, true)));
    }
    if let Some(r) = b.strip_prefix(&[0xFE, 0xFF]) {
        return Ok(Cow::Owned(utf16(r, false)));
    }
    if b.starts_with(&[b'<', 0, b'?', 0]) {
        return Ok(Cow::Owned(utf16(b, true)));
    }
    if b.starts_with(&[0, b'<', 0, b'?']) {
        return Ok(Cow::Owned(utf16(b, false)));
    }
    if std::str::from_utf8(b).is_err() {
        // A declared single-byte encoding.
        let head = String::from_utf8_lossy(&b[..b.len().min(200)]).to_ascii_lowercase();
        if head.contains("iso-8859-1")
            || head.contains("latin-1")
            || head.contains("latin1")
            || head.contains("windows-1252")
        {
            return Ok(Cow::Owned(b.iter().map(|&c| c as char).collect()));
        }
    }
    Ok(utf8(b, notes))
}

fn utf8<'b>(b: &'b [u8], notes: &mut Vec<String>) -> Cow<'b, str> {
    let s = String::from_utf8_lossy(b);
    if matches!(s, Cow::Owned(_)) {
        notes.push("the file is not valid UTF-8; bad bytes were replaced".into());
    }
    s
}

// ---------------------------------------------------------------------
// XML
// ---------------------------------------------------------------------

/// Parses `text` and runs `f` on the document. A prefix used without a
/// declaration (common in pasted snippets: `xlink:href`, `inkscape:label`)
/// is declared on the root element and parsing retried.
fn with_document<R>(
    text: &str,
    declared: &mut Vec<String>,
    f: impl FnOnce(&Document, &str) -> R,
) -> Result<R, SvgError> {
    let depth = xml_depth(text);
    if depth > MAX_XML_DEPTH {
        return Err(SvgError::Xml(format!(
            "elements nested {depth} deep (at most {MAX_XML_DEPTH} are read)"
        )));
    }
    let opt = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    match Document::parse_with_options(text, opt) {
        Ok(doc) => Ok(f(&doc, text)),
        Err(roxmltree::Error::UnknownNamespace(prefix, pos)) if declared.len() < 8 => {
            let fixed = declare_prefix(text, &prefix).ok_or_else(|| {
                SvgError::Xml(format!("unknown namespace prefix '{prefix}' at {pos}"))
            })?;
            declared.push(prefix);
            with_document(&fixed, declared, f)
        }
        Err(e) => Err(SvgError::Xml(e.to_string())),
    }
}

/// The deepest element nesting of `text` (a light scan that skips
/// comments, CDATA, processing instructions, the DOCTYPE and quoted
/// attribute values; malformed input just gives some number).
fn xml_depth(text: &str) -> usize {
    let b = text.as_bytes();
    let find = |from: usize, pat: &[u8]| -> usize {
        b.get(from..)
            .and_then(|r| r.windows(pat.len()).position(|w| w == pat))
            .map_or(b.len(), |i| from + i + pat.len())
    };
    let (mut i, mut depth, mut max) = (0usize, 0usize, 0usize);
    while let Some(off) = b.get(i..).and_then(|r| r.iter().position(|&c| c == b'<')) {
        let lt = i + off;
        let rest = &b[lt..];
        if rest.starts_with(b"<!--") {
            i = find(lt + 4, b"-->");
        } else if rest.starts_with(b"<![CDATA[") {
            i = find(lt + 9, b"]]>");
        } else if rest.starts_with(b"<?") {
            i = find(lt + 2, b"?>");
        } else if rest.starts_with(b"<!") {
            // DOCTYPE: to the '>' outside brackets and quotes.
            let (mut j, mut br, mut q) = (lt + 2, 0usize, 0u8);
            while j < b.len() {
                let c = b[j];
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'[' {
                    br += 1;
                } else if c == b']' {
                    br = br.saturating_sub(1);
                } else if c == b'>' && br == 0 {
                    break;
                }
                j += 1;
            }
            i = j + 1;
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            i = find(lt + 2, b">");
        } else {
            let (mut j, mut q) = (lt + 1, 0u8);
            while j < b.len() {
                let c = b[j];
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'>' {
                    break;
                }
                j += 1;
            }
            if b.get(j.wrapping_sub(1)) != Some(&b'/') {
                depth += 1;
                max = max.max(depth);
            }
            i = j + 1;
        }
    }
    max
}

/// `text` with `xmlns:prefix` declared on the root element.
fn declare_prefix(text: &str, prefix: &str) -> Option<String> {
    if prefix.is_empty()
        || !prefix
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return None;
    }
    let uri = match prefix {
        "xlink" => XLINK_NS.to_string(),
        "inkscape" => INKSCAPE_NS.to_string(),
        "sodipodi" => SODIPODI_NS.to_string(),
        "svg" => SVG_NS.to_string(),
        p => format!("urn:deuteriumcad:undeclared:{p}"),
    };
    let at = root_tag_end(text)?;
    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(&text[..at]);
    out.push_str(&format!(" xmlns:{prefix}=\"{uri}\""));
    out.push_str(&text[at..]);
    Some(out)
}

/// The byte offset just after the root element's tag name.
fn root_tag_end(text: &str) -> Option<usize> {
    let b = text.as_bytes();
    let mut i = 0;
    loop {
        let lt = i + b.get(i..)?.iter().position(|&c| c == b'<')?;
        let rest = &text[lt..];
        if rest.starts_with("<?") {
            i = lt + rest.find("?>")? + 2;
        } else if rest.starts_with("<!--") {
            i = lt + rest.find("-->")? + 3;
        } else if rest.starts_with("<!") {
            let (mut depth, mut quote, mut j) = (0usize, None::<u8>, lt + 2);
            loop {
                let c = *b.get(j)?;
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None => match c {
                        b'"' | b'\'' => quote = Some(c),
                        b'[' => depth += 1,
                        b']' => depth = depth.saturating_sub(1),
                        b'>' if depth == 0 => break,
                        _ => {}
                    },
                }
                j += 1;
            }
            i = j + 1;
        } else {
            let mut j = lt + 1;
            while j < b.len() && !(b[j].is_ascii_whitespace() || b[j] == b'>' || b[j] == b'/') {
                j += 1;
            }
            return Some(j);
        }
    }
}

// ---------------------------------------------------------------------
// Lengths, transforms, viewports
// ---------------------------------------------------------------------

/// Which viewport dimension a percentage refers to.
#[derive(Clone, Copy, PartialEq)]
enum Axis {
    X,
    Y,
    Diag,
}

/// A number and its unit suffix (`"10mm"` → `(10, "mm")`).
fn number_unit(s: &str) -> Result<(f64, &str), NumError> {
    let mut sc = Scanner::new(s);
    let v = sc.number()?;
    let unit = std::str::from_utf8(sc.rest()).map_err(|_| NumError::Syntax)?;
    Ok((v, unit.trim()))
}

/// Millimetres per unit for absolute units (`None` for relative ones).
fn mm_per(unit: &str, dpi: f64) -> Option<(f64, &'static str)> {
    Some(match unit {
        "" | "px" => (25.4 / dpi, "pixels"),
        "mm" => (1.0, "millimetres"),
        "cm" => (10.0, "centimetres"),
        "in" => (25.4, "inches"),
        "pt" => (25.4 / 72.0, "points"),
        "pc" => (25.4 / 6.0, "picas"),
        "Q" | "q" => (0.25, "quarter-millimetres"),
        _ => return None,
    })
}

/// `preserveAspectRatio`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AspectRatio {
    none: bool,
    ax: f64,
    ay: f64,
    slice: bool,
}

fn parse_aspect(s: Option<&str>) -> AspectRatio {
    let mut par = AspectRatio {
        none: false,
        ax: 0.5,
        ay: 0.5,
        slice: false,
    };
    for tok in s.unwrap_or("").split_ascii_whitespace() {
        let frac = |t: &str| match t {
            "Min" => 0.0,
            "Max" => 1.0,
            _ => 0.5,
        };
        match tok {
            "none" => par.none = true,
            "slice" => par.slice = true,
            "meet" | "defer" => {}
            t if t.len() == 8 && t.starts_with('x') && t.as_bytes()[4] == b'Y' => {
                par.ax = frac(&t[1..4]);
                par.ay = frac(&t[5..8]);
            }
            _ => {}
        }
    }
    par
}

/// The transform from a `viewBox` to a `w × h` viewport.
fn viewbox_map(vb: [f64; 4], w: f64, h: f64, par: AspectRatio) -> Affine2 {
    let (sx, sy) = (w / vb[2], h / vb[3]);
    if par.none {
        return Affine2::new(sx, 0.0, 0.0, sy, -vb[0] * sx, -vb[1] * sy);
    }
    let s = if par.slice { sx.max(sy) } else { sx.min(sy) };
    let tx = (w - vb[2] * s) * par.ax - vb[0] * s;
    let ty = (h - vb[3] * s) * par.ay - vb[1] * s;
    Affine2::new(s, 0.0, 0.0, s, tx, ty)
}

/// A `transform` attribute (a list, applied left to right as nested
/// coordinate systems).
fn parse_transform(s: &str) -> Result<Affine2, String> {
    let b = s.as_bytes();
    let mut sc = Scanner::new(s);
    let mut m = Affine2::IDENTITY;
    loop {
        sc.skip_sep();
        if sc.at_end() {
            break;
        }
        let start = sc.pos;
        while let Some(c) = sc.peek()
            && c.is_ascii_alphabetic()
        {
            sc.pos += 1;
        }
        let name = std::str::from_utf8(&b[start..sc.pos]).unwrap_or("");
        sc.skip_ws();
        if sc.peek() != Some(b'(') {
            return Err(format!("expected '(' after '{name}'"));
        }
        sc.pos += 1;
        let mut args = Vec::with_capacity(6);
        loop {
            sc.skip_ws();
            if sc.peek() == Some(b')') {
                sc.pos += 1;
                break;
            }
            if args.len() == 6 {
                return Err(format!("too many arguments for {name}"));
            }
            args.push(sc.number().map_err(|e| match e {
                NumError::NonFinite => "number out of range".to_string(),
                NumError::Syntax => format!("bad argument for {name}"),
            })?);
        }
        let t = match (name, args.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => Affine2::new(a, b, c, d, e, f),
            ("translate", &[x]) => Affine2::translate(Vec2::new(x, 0.0)),
            ("translate", &[x, y]) => Affine2::translate(Vec2::new(x, y)),
            ("scale", &[s]) => Affine2::scale(s, s),
            ("scale", &[x, y]) => Affine2::scale(x, y),
            ("rotate", &[a]) => Affine2::rotate(a.to_radians()),
            ("rotate", &[a, cx, cy]) => Affine2::translate(Vec2::new(cx, cy))
                .then_after(&Affine2::rotate(a.to_radians()))
                .then_after(&Affine2::translate(Vec2::new(-cx, -cy))),
            ("skewX", &[a]) => Affine2::skew(a.to_radians(), 0.0),
            ("skewY", &[a]) => Affine2::skew(0.0, a.to_radians()),
            _ => return Err(format!("{name} with {} arguments", args.len())),
        };
        m = m.then_after(&t);
    }
    Ok(m)
}

fn seg_finite(s: &Seg) -> bool {
    let p = |q: &Point2| q.x.is_finite() && q.y.is_finite();
    match s {
        Seg::Line { a, b } => p(a) && p(b),
        Seg::Arc {
            c,
            rx,
            ry,
            rot,
            t0,
            sweep,
        } => p(c) && [rx, ry, rot, t0, sweep].iter().all(|v| v.is_finite()),
        Seg::Quad(q) => q.iter().all(p),
        Seg::Cubic(q) => q.iter().all(p),
        Seg::Nurbs { ctrl, .. } => ctrl.iter().all(p),
    }
}

// ---------------------------------------------------------------------
// The reader
// ---------------------------------------------------------------------

/// Where layers come from.
#[derive(Clone, Copy, PartialEq)]
enum LayerMode {
    /// `<g inkscape:groupmode="layer">`.
    Inkscape,
    /// The root's `<g>` children with an id or a name.
    TopGroups,
    /// One layer, "0".
    Single,
}

/// The state handed down the tree.
#[derive(Clone)]
struct Ctx {
    /// Element coordinates to drawing coordinates.
    xf: Affine2,
    style: Computed,
    layer: Option<usize>,
    /// Nesting depth.
    depth: u32,
    /// The `<use>` this content is instantiated by.
    via: Option<NodeId>,
}

struct Reader<'d, 'i, 'p> {
    doc: &'d Document<'i>,
    opts: SvgOptions,
    progress: Progress<'p>,
    out: Drawing,
    sheet: Stylesheet,
    ids: HashMap<&'d str, Node<'d, 'i>>,
    newlines: Vec<usize>,
    ns: Option<&'d str>,
    root: NodeId,
    mode: LayerMode,
    /// The viewport in user units (for percentages).
    vp: (f64, f64),
    total: usize,
    visited: usize,
    segments: usize,
    stopped: bool,
    use_stack: Vec<NodeId>,
}

fn read_document(
    doc: &Document,
    text: &str,
    opts: &SvgOptions,
    progress: Progress,
) -> Result<Drawing, SvgError> {
    let root = doc.root_element();
    let ns = root.tag_name().namespace();
    if root.tag_name().name() != "svg" {
        return Err(SvgError::NotSvg(root.tag_name().name().to_string()));
    }
    let mut out = Drawing {
        format: Format::Svg,
        ..Drawing::default()
    };
    let mut opts = opts.clone();
    if !(opts.dpi.is_finite() && opts.dpi > 0.0) {
        out.note(format!("invalid dpi {}; 96 used", opts.dpi), "options");
        opts.dpi = 96.0;
    }
    let mut ids = HashMap::new();
    let mut total = 0usize;
    let mut inkscape_layers = false;
    for n in doc.descendants() {
        total += 1;
        if n.is_element() {
            if let Some(id) = n.attribute("id") {
                ids.entry(id).or_insert(n);
            }
            if n.attribute((INKSCAPE_NS, "groupmode")) == Some("layer") {
                inkscape_layers = true;
            }
        }
    }
    let newlines = text
        .bytes()
        .enumerate()
        .filter(|(_, c)| *c == b'\n')
        .map(|(i, _)| i)
        .collect();
    let mut r = Reader {
        doc,
        opts,
        progress,
        out,
        sheet: Stylesheet::default(),
        ids,
        newlines,
        ns,
        root: root.id(),
        mode: LayerMode::Single,
        vp: (0.0, 0.0),
        total: total.max(1),
        visited: 0,
        segments: 0,
        stopped: false,
        use_stack: Vec::new(),
    };
    r.mode = if inkscape_layers {
        LayerMode::Inkscape
    } else if root
        .children()
        .any(|c| r.svg_name(c) == Some("g") && top_group_name(c).is_some())
    {
        LayerMode::TopGroups
    } else {
        LayerMode::Single
    };
    r.read_styles();
    let base = r.root_viewport(root);
    let ctx = Ctx {
        xf: base,
        style: Computed::default(),
        layer: None,
        depth: 0,
        via: None,
    };
    r.walk(root, &ctx)?;
    if r.out.layers.is_empty() {
        r.out.layer("0");
    }
    Ok(r.out)
}

/// The layer name of a top-level group.
fn top_group_name<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    n.attribute("data-name")
        .or_else(|| n.attribute((INKSCAPE_NS, "label")))
        .or_else(|| n.attribute("id"))
}

/// Undoes the `_x0020_` escapes Illustrator and CorelDRAW write into ids
/// for characters an XML name cannot hold.
fn unescape_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("_x") {
        let hex = rest.get(i + 2..i + 6);
        let code = hex
            .filter(|_| rest.get(i + 6..i + 7) == Some("_"))
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32);
        out.push_str(&rest[..i]);
        match code {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

impl<'d, 'i, 'p> Reader<'d, 'i, 'p> {
    /// The local name of an SVG element (`None` for text, comments and
    /// elements of other namespaces: Inkscape, Illustrator, metadata).
    fn svg_name(&self, n: Node<'d, 'i>) -> Option<&'d str> {
        if !n.is_element() {
            return None;
        }
        let ns = n.tag_name().namespace();
        (ns.is_none() || ns == Some(SVG_NS) || ns == self.ns).then(|| n.tag_name().name())
    }

    fn line(&self, n: Node) -> usize {
        self.newlines.partition_point(|&p| p < n.range().start) + 1
    }

    fn describe(&self, n: Node) -> String {
        let tag = n.tag_name().name();
        match n.attribute("id") {
            Some(id) => format!("{tag}#{id}"),
            None => format!("{tag} (line {})", self.line(n)),
        }
    }

    fn source(&self, n: Node, via: Option<NodeId>) -> String {
        let mut s = self.describe(n);
        if let Some(u) = via.and_then(|u| self.doc.get_node(u)) {
            s.push_str(" via ");
            s.push_str(&self.describe(u));
        }
        s
    }

    fn note(&mut self, message: impl Into<String>, n: Node) {
        let src = self.describe(n);
        self.out.note(message, src);
    }

    fn read_styles(&mut self) {
        let doc = self.doc;
        for n in doc.descendants() {
            if self.svg_name(n) != Some("style") {
                continue;
            }
            if let Some(t) = n.attribute("type")
                && !t.trim().is_empty()
                && t.trim() != "text/css"
            {
                continue;
            }
            let css: String = n
                .descendants()
                .filter(|c| c.is_text())
                .filter_map(|c| c.text())
                .collect();
            self.sheet.add(&css);
        }
        if !self.sheet.unsupported.is_empty() {
            let mut list = self.sheet.unsupported.clone();
            list.dedup();
            let shown: Vec<&str> = list.iter().take(5).map(String::as_str).collect();
            let more = if list.len() > 5 { ", ..." } else { "" };
            self.out.note(
                format!(
                    "CSS rules with unsupported selectors ignored: {}{more}",
                    shown.join(", ")
                ),
                "style",
            );
        }
    }

    /// The root `width`/`height` in millimetres with its unit's name and
    /// whether the unit is absolute.
    fn root_size(&mut self, root: Node, attr: &str) -> Option<(f64, &'static str, bool)> {
        let s = root.attribute(attr)?;
        match number_unit(s) {
            Ok((v, unit)) if v > 0.0 => {
                if let Some((mm, name)) = mm_per(unit, self.opts.dpi) {
                    return Some((v * mm, name, !matches!(unit, "" | "px")));
                }
                let what = if unit == "%" {
                    "percentage"
                } else {
                    "relative"
                };
                self.note(format!("{what} {attr} on the root ignored"), root);
                None
            }
            _ => {
                self.note(format!("invalid {attr} on the root ignored"), root);
                None
            }
        }
    }

    fn viewbox(&mut self, n: Node) -> Option<[f64; 4]> {
        let s = n.attribute("viewBox")?;
        match path::number_list(s).as_deref() {
            Ok(&[x, y, w, h]) if w > 0.0 && h > 0.0 => Some([x, y, w, h]),
            _ => {
                self.note("invalid viewBox ignored", n);
                None
            }
        }
    }

    /// Sets the units and the viewport; returns the root user space to
    /// drawing transform (the y flip).
    fn root_viewport(&mut self, root: Node) -> Affine2 {
        let px_mm = 25.4 / self.opts.dpi;
        let wm = self.root_size(root, "width");
        let hm = self.root_size(root, "height");
        let declared = wm.or(hm).filter(|s| s.2).map(|s| s.1);
        let source = match declared {
            Some(name) => UnitSource::Declared(name.to_string()),
            None => UnitSource::Assumed(format!("pixels at {} dpi", self.opts.dpi)),
        };
        if wm.is_none() && hm.is_none() {
            self.out.note(
                format!(
                    "no width or height: units assumed to be pixels at {} dpi",
                    self.opts.dpi
                ),
                "svg",
            );
        }
        let (mm_per_unit, base) = match self.viewbox(root) {
            Some([vx, vy, vw, vh]) => {
                let (w_mm, h_mm) = match (wm, hm) {
                    (Some(w), Some(h)) => (w.0, h.0),
                    (Some(w), None) => (w.0, w.0 * vh / vw),
                    (None, Some(h)) => (h.0 * vw / vh, h.0),
                    (None, None) => (vw * px_mm, vh * px_mm),
                };
                let (sx, sy) = (w_mm / vw, h_mm / vh);
                let par = parse_aspect(root.attribute("preserveAspectRatio"));
                let (sx, sy) = if par.none {
                    (sx, sy)
                } else if par.slice {
                    (sx.max(sy), sx.max(sy))
                } else {
                    (sx.min(sy), sx.min(sy))
                };
                let k = sy / sx;
                if (k - 1.0).abs() > 1e-9 {
                    self.note(
                        "the viewBox is stretched (preserveAspectRatio=\"none\"): y scaled to match x",
                        root,
                    );
                }
                self.vp = (vw, vh);
                (sx, Affine2::new(1.0, 0.0, 0.0, -k, -vx, k * (vy + vh)))
            }
            None => {
                let w_px = wm.map_or(0.0, |w| w.0 / px_mm);
                let h_px = hm.map_or(0.0, |h| h.0 / px_mm);
                self.vp = (w_px, h_px);
                (px_mm, Affine2::new(1.0, 0.0, 0.0, -1.0, 0.0, h_px))
            }
        };
        let mm_per_unit = if mm_per_unit.is_finite() && mm_per_unit > 0.0 {
            mm_per_unit
        } else {
            self.note("unusable size; units assumed to be pixels", root);
            px_mm
        };
        self.out.units = Units {
            mm_per_unit,
            source,
        };
        base
    }

    /// A length attribute in user units.
    fn len(&mut self, n: Node, attr: &str, axis: Axis) -> Option<f64> {
        let s = n.attribute(attr)?;
        let (v, unit) = match number_unit(s) {
            Ok(x) => x,
            Err(_) => {
                self.note(format!("invalid {attr} ignored"), n);
                return None;
            }
        };
        let k = match unit {
            "%" => {
                let (w, h) = self.vp;
                let base = match axis {
                    Axis::X => w,
                    Axis::Y => h,
                    Axis::Diag => ((w * w + h * h) / 2.0).sqrt(),
                };
                base / 100.0
            }
            "em" => {
                self.note("em lengths taken as 16 px", n);
                16.0
            }
            "ex" => {
                self.note("ex lengths taken as 8 px", n);
                8.0
            }
            u => match mm_per(u, self.opts.dpi) {
                Some((mm, _)) => mm * self.opts.dpi / 25.4,
                None => {
                    self.note(format!("unknown unit in {attr} ignored"), n);
                    return None;
                }
            },
        };
        Some(v * k)
    }

    fn declared(&self, n: Node) -> Decl {
        let mut d = Decl::default();
        for a in n.attributes() {
            if a.namespace().is_none() && !matches!(a.name(), "d" | "points" | "style") {
                d.set(a.name(), a.value());
            }
        }
        if !self.sheet.is_empty()
            && let Some(m) = self.sheet.matched(n)
        {
            d.merge(&m);
        }
        if let Some(s) = n.attribute("style") {
            style::for_each_decl(s, |k, v| d.set(k, v));
        }
        d
    }

    fn tick(&mut self) -> Result<(), Cancelled> {
        self.visited += 1;
        if self.visited.is_multiple_of(256) {
            self.progress
                .report((self.visited as f32 / self.total as f32).min(1.0))?;
        }
        Ok(())
    }

    fn walk(&mut self, n: Node<'d, 'i>, ctx: &Ctx) -> Result<(), Cancelled> {
        let Some(name) = self.svg_name(n) else {
            return Ok(());
        };
        self.tick()?;
        if self.stopped {
            return Ok(());
        }
        if self.visited > self.total + EXTRA_VISITS || self.segments > MAX_SEGMENTS {
            self.stopped = true;
            self.note(
                "the drawing is too large (repeated <use> references?); reading stopped",
                n,
            );
            return Ok(());
        }
        if ctx.depth > MAX_DEPTH {
            self.note("elements nested too deeply skipped", n);
            return Ok(());
        }
        match name {
            "g" | "a" | "switch" | "svg" | "use" | "path" | "rect" | "circle" | "ellipse"
            | "line" | "polyline" | "polygon" => {}
            "text" => {
                self.note("text skipped (convert text to paths to import it)", n);
                return Ok(());
            }
            "image" => {
                self.note("raster image skipped", n);
                return Ok(());
            }
            "foreignObject" => {
                self.note("foreignObject skipped", n);
                return Ok(());
            }
            // defs, symbol, clipPath, mask, pattern, marker, gradients,
            // style, title, metadata ...: not drawn.
            _ => return Ok(()),
        }
        let decl = self.declared(n);
        if decl.clipped == Some(true) {
            self.note(
                "clip paths and masks ignored: clipped shapes are imported whole",
                n,
            );
        }
        let mut xf = ctx.xf;
        if let Some(t) = n.attribute("transform") {
            match parse_transform(t) {
                Ok(m) => xf = xf.then_after(&m),
                Err(e) => {
                    let src = format!("{}: {e}", self.describe(n));
                    self.out.note("invalid transform ignored", src);
                }
            }
        }
        if name == "svg" && n.id() != self.root {
            xf = self.nested_viewport(n, xf);
        }
        if !xf.is_finite() || xf.inverse().is_none() {
            self.note(
                "element with a singular or overflowing transform skipped",
                n,
            );
            return Ok(());
        }
        if xf.m.iter().any(|v| v.abs() > 1e12) {
            self.note("extreme transform (coefficients beyond 1e12)", n);
        }
        let hides = decl.display_none == Some(true) || decl.opacity.is_some_and(|o| o <= 0.0);
        let style = ctx.style.child(&decl);
        let is_layer = name == "g"
            && match self.mode {
                LayerMode::Inkscape => n.attribute((INKSCAPE_NS, "groupmode")) == Some("layer"),
                LayerMode::TopGroups => {
                    n.parent_element().map(|p| p.id()) == Some(self.root)
                        && top_group_name(n).is_some()
                }
                LayerMode::Single => false,
            };
        if hides && !self.opts.include_hidden {
            let what = if is_layer {
                "hidden layer"
            } else {
                "hidden element"
            };
            self.note(format!("{what} skipped (display:none or opacity:0)"), n);
            return Ok(());
        }
        let mut layer = ctx.layer;
        if is_layer {
            let label = match self.mode {
                LayerMode::Inkscape => n
                    .attribute((INKSCAPE_NS, "label"))
                    .or_else(|| n.attribute("id")),
                _ => top_group_name(n),
            }
            .map_or_else(|| "Layer".to_string(), unescape_name);
            let i = self.out.layer(&label);
            if hides || !style.visible {
                self.out.layers[i].visible = false;
            }
            layer = Some(i);
        }
        let child = Ctx {
            xf,
            style,
            layer,
            depth: ctx.depth + 1,
            via: ctx.via,
        };
        match name {
            "g" | "a" | "svg" => {
                for c in n.children() {
                    self.walk(c, &child)?;
                }
            }
            "switch" => {
                let first = n.children().find(|c| {
                    self.svg_name(*c).is_some()
                        && c.attribute("requiredExtensions")
                            .is_none_or(|v| v.trim().is_empty())
                });
                if let Some(c) = first {
                    self.walk(c, &child)?;
                }
            }
            "use" => self.use_element(n, &child)?,
            _ => {
                if !style.visible && !self.opts.include_hidden {
                    self.note("hidden element skipped (visibility:hidden)", n);
                    return Ok(());
                }
                let contours = self.geometry(n, name);
                self.emit(n, &child, contours);
            }
        }
        Ok(())
    }

    /// The transform into a nested `<svg>`'s viewport.
    fn nested_viewport(&mut self, n: Node, xf: Affine2) -> Affine2 {
        let x = self.len(n, "x", Axis::X).unwrap_or(0.0);
        let y = self.len(n, "y", Axis::Y).unwrap_or(0.0);
        let w = self.len(n, "width", Axis::X).unwrap_or(self.vp.0);
        let h = self.len(n, "height", Axis::Y).unwrap_or(self.vp.1);
        let mut m = xf.then_after(&Affine2::translate(Vec2::new(x, y)));
        if let Some(vb) = self.viewbox(n)
            && w > 0.0
            && h > 0.0
        {
            let par = parse_aspect(n.attribute("preserveAspectRatio"));
            m = m.then_after(&viewbox_map(vb, w, h, par));
        }
        m
    }

    fn use_element(&mut self, n: Node<'d, 'i>, ctx: &Ctx) -> Result<(), Cancelled> {
        let Some(href) = n
            .attribute((XLINK_NS, "href"))
            .or_else(|| n.attribute("href"))
        else {
            self.note("<use> without a reference skipped", n);
            return Ok(());
        };
        let Some(id) = href.trim().strip_prefix('#') else {
            self.note("<use> of another file not supported", n);
            return Ok(());
        };
        let Some(&target) = self.ids.get(id) else {
            self.note("<use> of a missing element skipped", n);
            return Ok(());
        };
        if self.use_stack.contains(&target.id())
            || self.use_stack.len() >= MAX_USE_DEPTH
            || n.ancestors().any(|a| a.id() == target.id())
        {
            self.note("recursive <use> skipped", n);
            return Ok(());
        }
        let x = self.len(n, "x", Axis::X).unwrap_or(0.0);
        let y = self.len(n, "y", Axis::Y).unwrap_or(0.0);
        let xf = ctx.xf.then_after(&Affine2::translate(Vec2::new(x, y)));
        let mut inner = Ctx {
            xf,
            via: Some(n.id()),
            ..ctx.clone()
        };
        self.use_stack.push(target.id());
        let result = match self.svg_name(target) {
            Some("symbol") => {
                let decl = self.declared(target);
                inner.style = inner.style.child(&decl);
                if let Some(vb) = self.viewbox(target) {
                    let w = self
                        .len(n, "width", Axis::X)
                        .or_else(|| self.len(target, "width", Axis::X))
                        .unwrap_or(self.vp.0);
                    let h = self
                        .len(n, "height", Axis::Y)
                        .or_else(|| self.len(target, "height", Axis::Y))
                        .unwrap_or(self.vp.1);
                    if w > 0.0 && h > 0.0 {
                        let par = parse_aspect(target.attribute("preserveAspectRatio"));
                        inner.xf = inner.xf.then_after(&viewbox_map(vb, w, h, par));
                    }
                }
                inner.depth += 1;
                let mut r = Ok(());
                for c in target.children() {
                    r = self.walk(c, &inner);
                    if r.is_err() {
                        break;
                    }
                }
                r
            }
            Some(_) => self.walk(target, &inner),
            None => Ok(()),
        };
        self.use_stack.pop();
        result
    }

    /// The contours of a shape element in its own coordinates.
    fn geometry(&mut self, n: Node, name: &str) -> Vec<Contour> {
        let p = Point2::new;
        let closed = |segs: Vec<Seg>| vec![Contour { segs, closed: true }];
        match name {
            "path" => {
                let Some(d) = n.attribute("d") else {
                    return Vec::new();
                };
                let data = path::parse_path(d);
                if let Some(e) = data.error {
                    let src = format!("{}: {e}", self.describe(n));
                    self.out.note("path data error: drawn up to the error", src);
                }
                data.contours
            }
            "rect" => {
                let x = self.len(n, "x", Axis::X).unwrap_or(0.0);
                let y = self.len(n, "y", Axis::Y).unwrap_or(0.0);
                let w = self.len(n, "width", Axis::X).unwrap_or(0.0);
                let h = self.len(n, "height", Axis::Y).unwrap_or(0.0);
                if !(w > 0.0 && h > 0.0) {
                    return Vec::new();
                }
                let rx = self.len(n, "rx", Axis::X).filter(|r| *r > 0.0);
                let ry = self.len(n, "ry", Axis::Y).filter(|r| *r > 0.0);
                let (rx, ry) = match (rx, ry) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) | (None, Some(a)) => (a, a),
                    (None, None) => (0.0, 0.0),
                };
                let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
                let (x1, y1) = (x + w, y + h);
                if rx <= 0.0 || ry <= 0.0 {
                    let q = [p(x, y), p(x1, y), p(x1, y1), p(x, y1)];
                    return closed(
                        (0..4)
                            .map(|i| Seg::Line {
                                a: q[i],
                                b: q[(i + 1) % 4],
                            })
                            .collect(),
                    );
                }
                let corner = |c: Point2, t0: f64| Seg::Arc {
                    c,
                    rx,
                    ry,
                    rot: 0.0,
                    t0,
                    sweep: FRAC_PI_2,
                };
                let mut segs = Vec::with_capacity(8);
                let line = |segs: &mut Vec<Seg>, a: Point2, b: Point2| {
                    if a != b {
                        segs.push(Seg::Line { a, b });
                    }
                };
                line(&mut segs, p(x + rx, y), p(x1 - rx, y));
                segs.push(corner(p(x1 - rx, y + ry), -FRAC_PI_2));
                line(&mut segs, p(x1, y + ry), p(x1, y1 - ry));
                segs.push(corner(p(x1 - rx, y1 - ry), 0.0));
                line(&mut segs, p(x1 - rx, y1), p(x + rx, y1));
                segs.push(corner(p(x + rx, y1 - ry), FRAC_PI_2));
                line(&mut segs, p(x, y1 - ry), p(x, y + ry));
                segs.push(corner(p(x + rx, y + ry), PI));
                closed(segs)
            }
            "circle" => {
                let cx = self.len(n, "cx", Axis::X).unwrap_or(0.0);
                let cy = self.len(n, "cy", Axis::Y).unwrap_or(0.0);
                match self.len(n, "r", Axis::Diag) {
                    Some(r) if r > 0.0 => closed(vec![Seg::circle(p(cx, cy), r)]),
                    _ => Vec::new(),
                }
            }
            "ellipse" => {
                let cx = self.len(n, "cx", Axis::X).unwrap_or(0.0);
                let cy = self.len(n, "cy", Axis::Y).unwrap_or(0.0);
                let rx = self.len(n, "rx", Axis::X).filter(|r| *r > 0.0);
                let ry = self.len(n, "ry", Axis::Y).filter(|r| *r > 0.0);
                let (rx, ry) = match (rx, ry) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) | (None, Some(a)) => (a, a),
                    (None, None) => return Vec::new(),
                };
                closed(vec![Seg::Arc {
                    c: p(cx, cy),
                    rx,
                    ry,
                    rot: 0.0,
                    t0: 0.0,
                    sweep: TAU,
                }])
            }
            "line" => {
                let a = p(
                    self.len(n, "x1", Axis::X).unwrap_or(0.0),
                    self.len(n, "y1", Axis::Y).unwrap_or(0.0),
                );
                let b = p(
                    self.len(n, "x2", Axis::X).unwrap_or(0.0),
                    self.len(n, "y2", Axis::Y).unwrap_or(0.0),
                );
                if a == b {
                    return Vec::new();
                }
                vec![Contour {
                    segs: vec![Seg::Line { a, b }],
                    closed: false,
                }]
            }
            "polyline" | "polygon" => {
                let (mut nums, err) =
                    path::numbers_until_error(n.attribute("points").unwrap_or(""));
                if err {
                    self.note("points list error: drawn up to the error", n);
                }
                if nums.len() % 2 == 1 {
                    self.note("odd number of coordinates in points: last one ignored", n);
                    nums.pop();
                }
                let pts: Vec<Point2> = nums
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| p(c[0], c[1]))
                    .collect();
                let mut segs: Vec<Seg> = pts
                    .windows(2)
                    .filter(|w| w[0] != w[1])
                    .map(|w| Seg::Line { a: w[0], b: w[1] })
                    .collect();
                let is_polygon = name == "polygon";
                if is_polygon
                    && pts.len() > 2
                    && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
                    && !path::same_point(first, last)
                {
                    segs.push(Seg::Line { a: last, b: first });
                }
                if segs.is_empty() {
                    return Vec::new();
                }
                vec![Contour {
                    segs,
                    closed: is_polygon,
                }]
            }
            _ => Vec::new(),
        }
    }

    fn emit(&mut self, n: Node, ctx: &Ctx, mut contours: Vec<Contour>) {
        let xf = ctx.xf;
        let mut bad = false;
        for c in &mut contours {
            for s in &mut c.segs {
                *s = s.transformed(&xf);
            }
            let before = c.segs.len();
            c.segs.retain(seg_finite);
            bad |= c.segs.len() != before;
        }
        contours.retain(|c| !c.segs.is_empty());
        if bad {
            self.note("segments with out-of-range coordinates dropped", n);
        }
        if contours.is_empty() {
            return;
        }
        self.segments += contours.iter().map(|c| c.segs.len()).sum::<usize>();
        let layer = match ctx.layer {
            Some(l) => l,
            None => self.out.layer("0"),
        };
        let shape = Shape {
            contours,
            layer,
            style: ctx.style.style(),
            source: self.source(n, ctx.via),
        };
        self.out.shapes.push(shape);
    }
}
