//! A tolerant reader for DXF drawings (ASCII and binary), written
//! from the DXF reference without an external crate.
//!
//! Geometry comes out exact: lines, circular and elliptical arcs (polyline
//! bulges included), and NURBS for splines. Entities in an object
//! coordinate system (OCS) are mapped to world coordinates with the
//! arbitrary axis algorithm, so an extrusion of `(0, 0, −1)` (a mirrored
//! arc, circle, polyline or block reference) lands exactly where the format
//! specifies it; entities in planes not parallel to XY are projected onto it
//! with a note. Block references (`INSERT`) expand into the shapes of
//! their blocks, nested, mirrored and arrayed. Everything the reader skips
//! or guesses (text, dimensions, embedded solids, paper space, unreadable
//! groups) becomes a [`Note`](super::Note); nothing panics on malformed
//! input.

mod lex;
#[cfg(test)]
mod tests;

use super::{
    Affine2, Cancelled, Contour, Drawing, FillRule, Format, Layer, Progress, Seg, Shape, Style,
    UnitSource, Units,
};
use cad_math::{Point2, Vec2, Vec3};
use lex::Group;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;

/// Options for [`read_dxf_bytes`].
#[derive(Clone, Debug, PartialEq)]
pub struct DxfOptions {
    /// Draw the geometry of `DIMENSION` entities (their anonymous `*D`
    /// blocks: extension lines, dimension lines, arrowheads). Off by
    /// default: dimensions are annotations, not outlines.
    pub dimension_geometry: bool,
    /// Read paper-space entities (code 67 = 1, layouts and title blocks)
    /// as well. Off by default.
    pub paper_space: bool,
    /// The deepest nesting of block references expanded.
    pub max_block_depth: usize,
    /// Stop adding shapes after this many (nested arrays of blocks
    /// multiply quickly).
    pub max_shapes: usize,
}

impl Default for DxfOptions {
    fn default() -> Self {
        DxfOptions {
            dimension_geometry: false,
            paper_space: false,
            max_block_depth: 32,
            max_shapes: 2_000_000,
        }
    }
}

/// Why a DXF file could not be read at all (anything less becomes a note).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DxfError {
    /// The caller cancelled through the [`Progress`] callback.
    #[error("reading the DXF file was cancelled")]
    Cancelled,
    /// The bytes are not a DXF file.
    #[error("not a DXF file: {0}")]
    NotDxf(String),
}

impl From<Cancelled> for DxfError {
    fn from(_: Cancelled) -> Self {
        DxfError::Cancelled
    }
}

/// Reads a DXF file from text.
pub fn read_dxf_str(
    text: &str,
    opts: &DxfOptions,
    progress: Progress,
) -> Result<Drawing, DxfError> {
    read_dxf_bytes(text.as_bytes(), opts, progress)
}

/// Reads a DXF file (ASCII in any encoding DXF writers use, or binary).
pub fn read_dxf_bytes(
    bytes: &[u8],
    opts: &DxfOptions,
    progress: Progress,
) -> Result<Drawing, DxfError> {
    progress.report(0.0)?;
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(DxfError::NotDxf("the file is empty".into()));
    }
    if bytes.starts_with(b"AC10") || bytes.starts_with(b"AC1.") {
        return Err(DxfError::NotDxf(
            "this is a DWG drawing; save it as DXF to import it".into(),
        ));
    }
    let decoded: Cow<str>;
    let mut ansi = false;
    let lexed = if bytes.starts_with(lex::SENTINEL) {
        lex::lex_binary(bytes, &progress)?
    } else {
        if bytes.iter().take(4096).filter(|&&b| b == 0).count() > 8 {
            return Err(DxfError::NotDxf(
                "binary content without the binary DXF signature".into(),
            ));
        }
        let (text, fallback) = lex::decode(bytes);
        decoded = text;
        ansi = fallback;
        lex::lex_ascii(&decoded, &progress)?
    };
    if !lexed.groups.iter().any(|g| g.code == 0) {
        return Err(DxfError::NotDxf("no DXF group structure found".into()));
    }
    let mut parser = Parser {
        opts,
        binary: lexed.binary,
        progress,
        d: Drawing {
            format: Format::Dxf,
            ..Default::default()
        },
        layer_ix: HashMap::new(),
        blocks: HashMap::new(),
        handles: HashSet::new(),
        stopped: false,
        budget: opts.max_shapes.saturating_mul(8).max(1 << 16),
    };
    for n in &lexed.notes {
        parser.d.note(n.clone(), "file");
    }
    parser.run(&lexed.groups, ansi)?;
    progress.report(1.0)?;
    Ok(parser.d)
}

// ---------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------

/// One record: a `0` group (its type) and the groups up to the next one.
struct Rec<'g, 'a> {
    kind: String,
    g: &'g [Group<'a>],
    pos: usize,
}

impl<'a> Rec<'_, 'a> {
    fn find(&self, code: i32) -> Option<&Group<'a>> {
        self.g.iter().find(|g| g.code == code)
    }

    fn f(&self, code: i32) -> Option<f64> {
        self.find(code).and_then(Group::f)
    }

    fn f_or(&self, code: i32, default: f64) -> f64 {
        self.f(code).unwrap_or(default)
    }

    fn i(&self, code: i32) -> Option<i64> {
        self.find(code).and_then(Group::i)
    }

    fn s(&self, code: i32) -> Option<&str> {
        self.find(code).map(Group::s)
    }

    /// A text value with `\U+XXXX` escapes resolved, trimmed.
    fn name(&self, code: i32) -> Option<String> {
        self.s(code).map(|s| lex::unescape(s).trim().to_string())
    }

    /// The point in `(cx, cx + 10)`, missing coordinates as 0.
    fn pt(&self, cx: i32) -> Point2 {
        Point2::new(self.f_or(cx, 0.0), self.f_or(cx + 10, 0.0))
    }

    /// The extrusion direction (210/220/230), `+Z` by default.
    fn extrusion(&self) -> Vec3 {
        Vec3::new(
            self.f_or(210, 0.0),
            self.f_or(220, 0.0),
            self.f_or(230, 1.0),
        )
    }
}

/// A cursor over a record's groups for entities whose codes repeat with
/// different meanings (hatch boundaries).
struct Cur<'r, 'a> {
    g: &'r [Group<'a>],
    i: usize,
}

impl<'a> Cur<'_, 'a> {
    fn peek(&self) -> Option<i32> {
        self.g.get(self.i).map(|g| g.code)
    }

    fn peek2(&self) -> Option<i32> {
        self.g.get(self.i + 1).map(|g| g.code)
    }

    fn take(&mut self, code: i32) -> Option<&Group<'a>> {
        let g = self.g.get(self.i).filter(|g| g.code == code)?;
        self.i += 1;
        Some(g)
    }

    fn f(&mut self, code: i32) -> Option<f64> {
        self.take(code).and_then(Group::f)
    }

    fn int(&mut self, code: i32) -> Option<i64> {
        self.take(code).and_then(Group::i)
    }

    fn pt(&mut self, cx: i32) -> Option<Point2> {
        let x = self.f(cx)?;
        Some(Point2::new(x, self.f(cx + 10).unwrap_or(0.0)))
    }
}

// ---------------------------------------------------------------------
// Parsed entities
// ---------------------------------------------------------------------

/// An entity colour as written.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Color {
    ByLayer,
    ByBlock,
    Rgb([u8; 3]),
}

/// Layer and colour as written on an entity.
#[derive(Clone, Debug)]
struct Attr {
    layer: String,
    color: Color,
}

/// An entity parsed once (blocks are expanded from these as often as they
/// are inserted).
enum Item {
    Shape {
        contours: Vec<Contour>,
        fill: Option<FillRule>,
        stroke: bool,
        attr: Attr,
        source: String,
    },
    Point {
        p: Point2,
        attr: Attr,
    },
    Insert {
        /// Upper-case block name.
        block: String,
        /// One transform per array instance (block coordinates to world).
        xfs: Vec<Affine2>,
        attr: Attr,
        source: String,
    },
}

/// A block definition from the BLOCKS section.
struct BlockDef {
    base: Point2,
    flags: i64,
    /// Indices of its entity records.
    recs: Vec<usize>,
}

/// What a block reference passes down to its block's entities.
#[derive(Clone, Default)]
struct Inherit {
    /// The reference's layer, for entities on layer `0`.
    layer: Option<String>,
    /// The reference's colour, for `BYBLOCK` entities.
    color: Option<[u8; 3]>,
}

// ---------------------------------------------------------------------
// The parser
// ---------------------------------------------------------------------

struct Parser<'o, 'p> {
    opts: &'o DxfOptions,
    binary: bool,
    progress: Progress<'p>,
    d: Drawing,
    /// Upper-case layer name → index into `d.layers`.
    layer_ix: HashMap<String, usize>,
    /// Upper-case block name → definition.
    blocks: HashMap<String, BlockDef>,
    handles: HashSet<String>,
    /// `max_shapes` or the expansion budget was reached.
    stopped: bool,
    /// Items and block instances the expansion may still visit (nested
    /// arrays of blocks without shapes would otherwise run for ages).
    budget: usize,
}

/// Header variables the reader uses.
#[derive(Default)]
struct Header {
    insunits: Option<i64>,
    measurement: Option<i64>,
    codepage: Option<String>,
}

const PARSE_END: f32 = 0.9;

impl Parser<'_, '_> {
    fn note(&mut self, message: impl Into<String>, source: impl Into<String>) {
        self.d.note(message, source);
    }

    fn source(&self, rec: &Rec) -> String {
        match rec.s(5).map(str::trim).filter(|h| !h.is_empty()) {
            Some(h) => format!("{} #{h}", rec.kind),
            None if self.binary => format!("{} at byte {}", rec.kind, rec.pos),
            None => format!("{} at line {}", rec.kind, rec.pos),
        }
    }

    /// The index of layer `name` (case-insensitive), added when new.
    fn layer_index(&mut self, name: &str) -> usize {
        let name = if name.is_empty() { "0" } else { name };
        let key = name.to_uppercase();
        if let Some(&i) = self.layer_ix.get(&key) {
            return i;
        }
        self.d.layers.push(Layer {
            name: name.to_string(),
            color: None,
            visible: true,
        });
        let i = self.d.layers.len() - 1;
        self.layer_ix.insert(key, i);
        i
    }

    fn run(&mut self, groups: &[Group], ansi: bool) -> Result<(), Cancelled> {
        // Split into records.
        let starts: Vec<usize> = (0..groups.len()).filter(|&i| groups[i].code == 0).collect();
        let recs: Vec<Rec> = starts
            .iter()
            .enumerate()
            .map(|(k, &s)| {
                let e = starts.get(k + 1).copied().unwrap_or(groups.len());
                Rec {
                    kind: groups[s].s().trim().to_ascii_uppercase(),
                    g: &groups[s + 1..e],
                    pos: groups[s].pos,
                }
            })
            .collect();

        // Sections, tables and block definitions.
        let mut header = Header::default();
        let mut section: Option<String> = None;
        let mut block: Option<(String, BlockDef)> = None;
        let mut top: Vec<usize> = Vec::new();
        for (ri, rec) in recs.iter().enumerate() {
            match rec.kind.as_str() {
                "SECTION" => {
                    let name = rec.name(2).unwrap_or_default().to_ascii_uppercase();
                    if name == "HEADER" {
                        read_header(rec, &mut header);
                    }
                    section = Some(name);
                    continue;
                }
                "ENDSEC" => {
                    section = None;
                    continue;
                }
                "EOF" => {
                    break;
                }
                _ => {}
            }
            match section.as_deref() {
                Some("HEADER" | "CLASSES" | "OBJECTS" | "THUMBNAILIMAGE" | "ACDSDATA") => {}
                Some("TABLES") => {
                    if rec.kind == "LAYER" {
                        self.read_layer(rec);
                    }
                }
                _ => match rec.kind.as_str() {
                    "BLOCK" => {
                        if let Some((name, def)) = block.take() {
                            self.add_block(name, def);
                        }
                        let name = rec.name(2).or_else(|| rec.name(3)).unwrap_or_default();
                        block = Some((
                            name,
                            BlockDef {
                                base: rec.pt(10),
                                flags: rec.i(70).unwrap_or(0),
                                recs: Vec::new(),
                            },
                        ));
                    }
                    "ENDBLK" => {
                        if let Some((name, def)) = block.take() {
                            self.add_block(name, def);
                        }
                    }
                    _ => match &mut block {
                        Some((_, def)) => def.recs.push(ri),
                        None if section.as_deref() != Some("BLOCKS") => top.push(ri),
                        None => {}
                    },
                },
            }
        }
        if let Some((name, def)) = block.take() {
            self.add_block(name, def);
        }

        if ansi
            && let Some(cp) = &header.codepage
            && !cp.eq_ignore_ascii_case("ANSI_1252")
        {
            self.note(
                format!("text decoded as Windows-1252 although the file declares {cp}"),
                "HEADER",
            );
        }
        self.d.units = units(&header);
        if let Some(u) = header.insunits
            && insunits_mm(u).is_none()
            && u != 0
        {
            self.note(
                format!("unknown $INSUNITS value {u}; assuming millimetres"),
                "HEADER",
            );
        }

        // Entities, then the blocks they reference (each parsed once).
        let items = self.parse_list(&recs, &top, true)?;
        let mut parsed: HashMap<String, Vec<Item>> = HashMap::new();
        let mut work: Vec<String> = Vec::new();
        collect_inserts(&items, &mut work);
        while let Some(name) = work.pop() {
            if parsed.contains_key(&name) {
                continue;
            }
            let idx = match self.blocks.get(&name) {
                Some(b) => b.recs.clone(),
                None => continue,
            };
            let block_items = self.parse_list(&recs, &idx, false)?;
            collect_inserts(&block_items, &mut work);
            parsed.insert(name, block_items);
        }

        // Expand.
        let n = items.len().max(1);
        for (k, item) in items.iter().enumerate() {
            if k % 1024 == 0 {
                self.progress
                    .report(PARSE_END + (1.0 - PARSE_END) * k as f32 / n as f32)?;
            }
            self.emit(
                std::slice::from_ref(item),
                &parsed,
                &Affine2::IDENTITY,
                &Inherit::default(),
                "",
                &mut Vec::new(),
            );
            if self.stopped {
                break;
            }
        }
        if self.d.layers.is_empty() {
            self.layer_index("0");
        }
        if self.d.shapes.is_empty() && self.d.points.is_empty() {
            self.note("the file contains no importable geometry", "file");
        }
        Ok(())
    }

    fn add_block(&mut self, name: String, def: BlockDef) {
        let key = name.to_uppercase();
        if self.blocks.contains_key(&key) {
            self.note(
                "duplicate block definitions (the first one is used)",
                format!("BLOCK {name}"),
            );
            return;
        }
        self.blocks.insert(key, def);
    }

    fn read_layer(&mut self, rec: &Rec) {
        let Some(name) = rec.name(2) else {
            return;
        };
        let aci = rec.i(62).unwrap_or(7);
        let flags = rec.i(70).unwrap_or(0);
        let color = rec.i(420).map(true_color).or_else(|| aci_rgb(aci.abs()));
        let i = self.layer_index(&name);
        let l = &mut self.d.layers[i];
        l.color = color;
        l.visible = aci >= 0 && flags & 1 == 0;
    }

    fn parse_list(
        &mut self,
        recs: &[Rec],
        idx: &[usize],
        top: bool,
    ) -> Result<Vec<Item>, Cancelled> {
        let mut items = Vec::new();
        let n = idx.len().max(1);
        let mut k = 0;
        while k < idx.len() {
            if top && k % 2048 == 0 {
                self.progress
                    .report(lex::LEX_SHARE + (PARSE_END - lex::LEX_SHARE) * k as f32 / n as f32)?;
            }
            let rec = &recs[idx[k]];
            k += 1;
            if rec.kind == "POLYLINE" {
                let mut verts = Vec::new();
                while k < idx.len() && recs[idx[k]].kind == "VERTEX" {
                    verts.push(&recs[idx[k]]);
                    k += 1;
                }
                if k < idx.len() && recs[idx[k]].kind == "SEQEND" {
                    k += 1;
                }
                items.extend(self.entity(rec, &verts));
            } else {
                items.extend(self.entity(rec, &[]));
            }
        }
        Ok(items)
    }

    fn attr(&self, rec: &Rec) -> Attr {
        let color = match (rec.i(420), rec.i(62)) {
            (Some(tc), _) => Color::Rgb(true_color(tc)),
            (None, None | Some(256)) => Color::ByLayer,
            (None, Some(0)) => Color::ByBlock,
            (None, Some(c)) => aci_rgb(c.abs()).map_or(Color::ByLayer, Color::Rgb),
        };
        Attr {
            layer: rec.name(8).unwrap_or_else(|| "0".into()),
            color,
        }
    }

    /// The OCS → WCS map of an entity with elevation `elevation`, or
    /// `None` (with a note) when it is seen edge-on.
    fn ocs(&mut self, rec: &Rec, elevation: f64, src: &str) -> Option<Affine2> {
        match ocs_to_wcs(rec.extrusion(), elevation) {
            Ocs::Plain(xf) => Some(xf),
            Ocs::Projected(xf) => {
                self.note(
                    "entities in planes not parallel to XY were projected onto XY",
                    src,
                );
                Some(xf)
            }
            Ocs::EdgeOn => {
                self.note(
                    "entities seen edge-on (extrusion direction in the XY plane) were skipped",
                    src,
                );
                None
            }
            Ocs::Invalid => {
                self.note("invalid extrusion direction; +Z assumed", src);
                Some(Affine2::IDENTITY)
            }
        }
    }

    /// Parses one entity (`verts`: the VERTEX records of a POLYLINE).
    fn entity(&mut self, rec: &Rec, verts: &[&Rec]) -> Option<Item> {
        let src = self.source(rec);
        if let Some(h) = rec.s(5).map(str::trim).filter(|h| !h.is_empty())
            && !self.handles.insert(h.to_ascii_uppercase())
        {
            self.note(
                "duplicate entity handles (the entities are still read)",
                &src,
            );
        }
        let kind = rec.kind.as_str();
        if matches!(kind, "VERTEX" | "SEQEND" | "ATTRIB" | "ATTDEF" | "VIEWPORT") {
            return None;
        }
        if rec.i(67) == Some(1) && !self.opts.paper_space {
            self.note("paper-space entities (layouts) were skipped", &src);
            return None;
        }
        if rec.i(60) == Some(1) {
            self.note("invisible entities were skipped", &src);
            return None;
        }
        let shape = |contours: Vec<Contour>, attr: Attr| {
            (!contours.is_empty()).then_some(Item::Shape {
                contours,
                fill: None,
                stroke: true,
                attr,
                source: src.clone(),
            })
        };
        let attr = self.attr(rec);
        match kind {
            "LINE" => {
                let (a, b) = (rec.pt(10), rec.pt(11));
                if rec.f_or(30, 0.0) != rec.f_or(31, 0.0) {
                    self.note("3D lines were projected onto XY", &src);
                }
                if a == b {
                    self.note("zero-length lines were skipped", &src);
                    return None;
                }
                shape(open(vec![Seg::Line { a, b }]), attr)
            }
            "POINT" => Some(Item::Point {
                p: rec.pt(10),
                attr,
            }),
            "CIRCLE" | "ARC" => {
                let r = rec.f_or(40, 0.0);
                if r <= 0.0 {
                    self.note(
                        "circles and arcs without a positive radius were skipped",
                        &src,
                    );
                    return None;
                }
                let xf = self.ocs(rec, rec.f_or(30, 0.0), &src)?;
                let c = rec.pt(10);
                let (seg, closed) = if kind == "CIRCLE" {
                    (Seg::circle(c, r), true)
                } else {
                    let (a0, a1) = (rec.f_or(50, 0.0), rec.f_or(51, 360.0));
                    let sweep = ccw_span_deg(a0, a1);
                    (
                        Seg::circular_arc(c, r, a0.to_radians(), sweep),
                        sweep >= TAU,
                    )
                };
                shape(
                    vec![Contour {
                        segs: vec![xf_seg(&seg, &xf)],
                        closed,
                    }],
                    attr,
                )
            }
            "ELLIPSE" => self.ellipse(rec, &src).and_then(|c| shape(c, attr)),
            "LWPOLYLINE" => self.lwpolyline(rec, &src).and_then(|c| shape(c, attr)),
            "POLYLINE" => self.polyline(rec, verts, &src).and_then(|c| shape(c, attr)),
            "SPLINE" | "HELIX" => self.spline(rec, &src).and_then(|c| shape(c, attr)),
            "HATCH" => {
                let contours = self.hatch(rec, &src)?;
                (!contours.is_empty()).then_some(Item::Shape {
                    contours,
                    fill: Some(FillRule::EvenOdd),
                    stroke: false,
                    attr,
                    source: src,
                })
            }
            "SOLID" | "TRACE" | "3DFACE" => {
                let contours = self.solid(rec, &src)?;
                Some(Item::Shape {
                    contours,
                    fill: (kind != "3DFACE").then_some(FillRule::NonZero),
                    stroke: kind == "3DFACE",
                    attr,
                    source: src,
                })
            }
            "INSERT" => self.insert(rec, attr, &src),
            "DIMENSION" | "ARC_DIMENSION" | "LARGE_RADIAL_DIMENSION" => {
                if self.opts.dimension_geometry
                    && let Some(name) = rec.name(2)
                    && self.blocks.contains_key(&name.to_uppercase())
                {
                    return Some(Item::Insert {
                        block: name.to_uppercase(),
                        xfs: vec![Affine2::IDENTITY],
                        attr,
                        source: src,
                    });
                }
                self.note("dimensions are not imported", &src);
                None
            }
            "TEXT" | "MTEXT" | "RTEXT" | "ARCALIGNEDTEXT" => {
                self.note("text is not imported", &src);
                None
            }
            "LEADER" | "MULTILEADER" | "MLEADER" | "TOLERANCE" => {
                self.note(format!("{kind} annotations are not imported"), &src);
                None
            }
            "REGION" | "3DSOLID" | "BODY" | "SURFACE" | "PLANESURFACE" | "EXTRUDEDSURFACE"
            | "LOFTEDSURFACE" | "REVOLVEDSURFACE" | "SWEPTSURFACE" | "NURBSURFACE" => {
                self.note(
                    format!("{kind} entities (embedded solid modelling data) are not supported"),
                    &src,
                );
                None
            }
            "XLINE" | "RAY" => {
                self.note(
                    "infinite construction lines (XLINE, RAY) are not imported",
                    &src,
                );
                None
            }
            _ => {
                self.note(format!("unsupported {kind} entities were skipped"), &src);
                None
            }
        }
    }

    fn ellipse(&mut self, rec: &Rec, src: &str) -> Option<Vec<Contour>> {
        let c = rec.pt(10);
        let m = Vec3::new(rec.f_or(11, 0.0), rec.f_or(21, 0.0), rec.f_or(31, 0.0));
        let ratio = rec.f_or(40, 1.0);
        let (t0, t1) = (rec.f_or(41, 0.0), rec.f_or(42, TAU));
        let len = m.length();
        if len <= 0.0 || ratio <= 0.0 || !len.is_finite() {
            self.note("degenerate ellipses were skipped", src);
            return None;
        }
        let sweep = ccw_span_rad(t0, t1);
        let mut n = rec.extrusion();
        if n.length() <= 0.0 || !n.is_finite() {
            n = Vec3::Z;
        }
        let n = n.normalize();
        let seg = if n.x.abs() <= 1e-12 && n.y.abs() <= 1e-12 && m.z.abs() <= 1e-12 * len {
            let rx = m.x.hypot(m.y);
            let (t0, sweep) = if n.z < 0.0 {
                (-t0, -sweep)
            } else {
                (t0, sweep)
            };
            Seg::Arc {
                c,
                rx,
                ry: rx * ratio,
                rot: m.y.atan2(m.x),
                t0,
                sweep,
            }
        } else {
            let v = n.cross(m) * ratio;
            let xf = Affine2::new(m.x, m.y, v.x, v.y, c.x, c.y);
            if xf.det().abs() <= 1e-12 * len * len {
                self.note(
                    "entities seen edge-on (extrusion direction in the XY plane) were skipped",
                    src,
                );
                return None;
            }
            self.note(
                "entities in planes not parallel to XY were projected onto XY",
                src,
            );
            Seg::Arc {
                c: Point2::ZERO,
                rx: 1.0,
                ry: 1.0,
                rot: 0.0,
                t0,
                sweep,
            }
            .transformed(&xf)
        };
        Some(vec![Contour {
            closed: seg.is_full_ellipse(),
            segs: vec![seg],
        }])
    }

    fn lwpolyline(&mut self, rec: &Rec, src: &str) -> Option<Vec<Contour>> {
        let mut verts: Vec<(Point2, f64)> = Vec::new();
        let mut wide = false;
        for g in rec.g {
            match g.code {
                10 => verts.push((Point2::new(g.f().unwrap_or(0.0), 0.0), 0.0)),
                20 => {
                    if let Some(v) = verts.last_mut() {
                        v.0.y = g.f().unwrap_or(0.0);
                    }
                }
                42 => {
                    if let Some(v) = verts.last_mut() {
                        v.1 = g.f().unwrap_or(0.0);
                    }
                }
                40 | 41 | 43 => wide |= g.f().is_some_and(|w| w != 0.0),
                _ => {}
            }
        }
        if wide {
            self.note(
                "polyline widths are ignored (the centre line is imported)",
                src,
            );
        }
        let closed = rec.i(70).unwrap_or(0) & 1 != 0;
        let xf = self.ocs(rec, rec.f_or(38, 0.0), src)?;
        self.bulge_contour(&verts, closed, &xf, src)
    }

    /// A contour through `verts` with bulges, mapped by `xf`.
    fn bulge_contour(
        &mut self,
        verts: &[(Point2, f64)],
        closed: bool,
        xf: &Affine2,
        src: &str,
    ) -> Option<Vec<Contour>> {
        let segs = bulge_segs(verts, closed);
        if segs.is_empty() {
            self.note(
                "polylines with fewer than two distinct vertices were skipped",
                src,
            );
            return None;
        }
        let closed = closed && segs.len() > 1 || segs.iter().all(Seg::is_full_ellipse);
        Some(vec![Contour {
            segs: segs.iter().map(|s| xf_seg(s, xf)).collect(),
            closed,
        }])
    }

    fn polyline(&mut self, rec: &Rec, verts: &[&Rec], src: &str) -> Option<Vec<Contour>> {
        let flags = rec.i(70).unwrap_or(0);
        if flags & 64 != 0 {
            self.note("polyface meshes are not imported", src);
            return None;
        }
        if flags & 16 != 0 {
            self.note("polygon meshes are not imported", src);
            return None;
        }
        let closed = flags & 1 != 0;
        let vflags = |v: &Rec| v.i(70).unwrap_or(0);
        if flags & 8 != 0 {
            // 3D polyline: world coordinates, straight segments.
            let pts: Vec<(Point2, f64)> = verts
                .iter()
                .filter(|v| vflags(v) & 16 == 0)
                .map(|v| (v.pt(10), 0.0))
                .collect();
            let z0 = verts.first().map_or(0.0, |v| v.f_or(30, 0.0));
            if verts.iter().any(|v| v.f_or(30, 0.0) != z0) {
                self.note("3D polylines were projected onto XY", src);
            }
            return self.bulge_contour(&pts, closed, &Affine2::IDENTITY, src);
        }
        let xf = self.ocs(rec, rec.f_or(30, 0.0), src)?;
        if flags & 4 != 0 {
            // Spline-fit: the fitted vertices are drawn (flag 8); the
            // frame (flag 16) is the B-spline's control polygon.
            let fit: Vec<(Point2, f64)> = verts
                .iter()
                .filter(|v| vflags(v) & 8 != 0)
                .map(|v| (v.pt(10), 0.0))
                .collect();
            if fit.len() >= 2 {
                return self.bulge_contour(&fit, closed, &xf, src);
            }
            let frame: Vec<Point2> = verts
                .iter()
                .filter(|v| vflags(v) & 16 != 0)
                .map(|v| v.pt(10))
                .collect();
            let degree = if rec.i(75) == Some(5) { 2 } else { 3 };
            if frame.len() >= 2 {
                let seg = uniform_bspline(&frame, degree, closed);
                return Some(vec![Contour {
                    segs: vec![xf_seg(&seg, &xf)],
                    closed,
                }]);
            }
        }
        let pts: Vec<(Point2, f64)> = verts
            .iter()
            .filter(|v| vflags(v) & 16 == 0)
            .map(|v| (v.pt(10), v.f_or(42, 0.0)))
            .collect();
        if verts
            .iter()
            .any(|v| v.f(40).is_some_and(|w| w != 0.0) || v.f(41).is_some_and(|w| w != 0.0))
            || rec.f(40).is_some_and(|w| w != 0.0)
            || rec.f(41).is_some_and(|w| w != 0.0)
        {
            self.note(
                "polyline widths are ignored (the centre line is imported)",
                src,
            );
        }
        self.bulge_contour(&pts, closed, &xf, src)
    }

    fn spline(&mut self, rec: &Rec, src: &str) -> Option<Vec<Contour>> {
        let flags = rec.i(70).unwrap_or(0);
        let degree = rec.i(71).unwrap_or(3);
        let count = |c: i32| rec.i(c).filter(|&n| n >= 0).map(|n| n as usize);
        let mut knots: Vec<f64> = Vec::new();
        let mut weights: Vec<f64> = Vec::new();
        let mut ctrl: Vec<Vec3> = Vec::new();
        let mut fit: Vec<Vec3> = Vec::new();
        let mut bad = false;
        for g in rec.g {
            let v = g.f();
            bad |= v.is_none() && matches!(g.code, 10 | 20 | 30 | 11 | 21 | 31 | 40 | 41);
            let v = v.unwrap_or(0.0);
            match g.code {
                40 => knots.push(v),
                41 => weights.push(v),
                10 => ctrl.push(Vec3::new(v, 0.0, 0.0)),
                20 => {
                    if let Some(p) = ctrl.last_mut() {
                        p.y = v
                    }
                }
                30 => {
                    if let Some(p) = ctrl.last_mut() {
                        p.z = v
                    }
                }
                11 => fit.push(Vec3::new(v, 0.0, 0.0)),
                21 => {
                    if let Some(p) = fit.last_mut() {
                        p.y = v
                    }
                }
                31 => {
                    if let Some(p) = fit.last_mut() {
                        p.z = v
                    }
                }
                _ => {}
            }
        }
        if bad {
            self.note("unreadable SPLINE values were read as 0", src);
        }
        // Counts bound the lists (a HELIX adds its own 10/11 points).
        if let Some(n) = count(72) {
            knots.truncate(n);
        }
        if let Some(n) = count(73) {
            ctrl.truncate(n);
        }
        if let Some(n) = count(74) {
            fit.truncate(n);
        }
        let pts = if ctrl.len() >= 2 { &ctrl } else { &fit };
        if let Some(z0) = pts.first().map(|p| p.z)
            && pts.iter().any(|p| p.z != z0)
        {
            self.note("3D splines were projected onto XY", src);
        }
        let flat = |v: &[Vec3]| v.iter().map(|p| p.truncate()).collect::<Vec<Point2>>();
        let seg = if ctrl.len() >= 2 {
            self.nurbs(
                degree,
                knots,
                flat(&ctrl),
                weights,
                flags & 2 != 0,
                "SPLINE",
                src,
            )?
        } else if fit.len() >= 2 {
            let mut f = flat(&fit);
            if flags & 1 != 0 && f.first() != f.last() {
                f.push(f[0]);
            }
            self.note(
                "splines given only by fit points were interpolated through them",
                src,
            );
            match interpolate(&f, degree.clamp(1, 11) as usize) {
                Some(s) => s,
                None => {
                    self.note(
                        "splines whose fit points could not be interpolated were skipped",
                        src,
                    );
                    return None;
                }
            }
        } else {
            self.note("splines without control or fit points were skipped", src);
            return None;
        };
        Some(vec![nurbs_contour(seg)])
    }

    /// A validated NURBS segment; inconsistent data is repaired with a
    /// note.
    #[allow(clippy::too_many_arguments)]
    fn nurbs(
        &mut self,
        degree: i64,
        mut knots: Vec<f64>,
        mut ctrl: Vec<Point2>,
        mut weights: Vec<f64>,
        periodic: bool,
        what: &str,
        src: &str,
    ) -> Option<Seg> {
        let n = ctrl.len();
        if n < 2 {
            self.note(
                format!("{what}s with fewer than two control points were skipped"),
                src,
            );
            return None;
        }
        let fits = |k: &[f64], p: usize| k.len() == ctrl.len() + p + 1 && knots_ok(k, p);
        let mut p = if (1..=n as i64 - 1).contains(&degree) {
            degree as usize
        } else {
            let q = knots
                .len()
                .checked_sub(n + 1)
                .filter(|q| (1..n).contains(q));
            self.note(format!("{what} degree out of range; repaired"), src);
            q.unwrap_or(3.min(n - 1))
        };
        repair_monotone(&mut knots);
        let mut weights_ok =
            weights.len() == n && weights.iter().all(|w| w.is_finite() && *w > 0.0);
        if !fits(&knots, p) {
            let q = knots
                .len()
                .checked_sub(n + 1)
                .filter(|q| (1..n).contains(q));
            if let Some(q) = q.filter(|&q| knots_ok(&knots, q)) {
                self.note(
                    format!("{what} degree did not match its knot count; taken from the knots"),
                    src,
                );
                p = q;
            } else if periodic && knots.len() == n + 1 && n > p && knots_ok(&knots, 0) {
                // A periodic spline stored with one knot per span: wrap
                // the first `p` control points and extend the knots.
                let mut k = vec![0.0; n + 2 * p + 1];
                k[p..=p + n].copy_from_slice(&knots[..=n]);
                for j in 1..=p {
                    k[p + n + j] = knots[n] + (knots[j] - knots[0]);
                    k[p - j] = knots[0] - (knots[n] - knots[n - j]);
                }
                for i in 0..p {
                    ctrl.push(ctrl[i]);
                }
                if weights_ok {
                    for i in 0..p {
                        weights.push(weights[i]);
                    }
                }
                knots = k;
            } else {
                self.note(
                    format!("{what} knot vector invalid; replaced by a uniform clamped one"),
                    src,
                );
                knots = clamped_uniform(n, p);
            }
        }
        weights_ok &= weights.len() == ctrl.len();
        if !weights_ok {
            if !weights.is_empty() {
                self.note(format!("{what} weights invalid; ignored"), src);
            }
            weights.clear();
        } else if weights.iter().all(|w| (w - 1.0).abs() <= 1e-12) {
            weights.clear();
        }
        Some(Seg::Nurbs {
            degree: p,
            knots,
            ctrl,
            weights,
        })
    }

    fn hatch(&mut self, rec: &Rec, src: &str) -> Option<Vec<Contour>> {
        let xf = self.ocs(rec, rec.f_or(30, 0.0), src)?;
        let mut cur = Cur { g: rec.g, i: 0 };
        while cur.peek().is_some_and(|c| c != 91) {
            cur.i += 1;
        }
        let Some(npaths) = cur.int(91) else {
            self.note("hatches without boundary paths were skipped", src);
            return None;
        };
        let mut out = Vec::new();
        for _ in 0..npaths.clamp(0, 1 << 20) {
            while cur.peek().is_some_and(|c| c != 92 && !hatch_tail(c)) {
                cur.i += 1;
            }
            let Some(flags) = cur.int(92) else {
                break;
            };
            let segs = if flags & 2 != 0 {
                hatch_polyline(&mut cur)
            } else {
                self.hatch_edges(&mut cur, src)
            };
            // Source boundary objects.
            if let Some(k) = cur.int(97) {
                for _ in 0..k.max(0) {
                    if cur.take(330).is_none() {
                        break;
                    }
                }
            }
            let segs = chain(segs);
            if !segs.is_empty() {
                out.push(Contour {
                    segs: segs.iter().map(|s| xf_seg(s, &xf)).collect(),
                    closed: true,
                });
            }
        }
        if out.is_empty() {
            self.note("hatches without usable boundaries were skipped", src);
            return None;
        }
        Some(out)
    }

    fn hatch_edges(&mut self, cur: &mut Cur, src: &str) -> Vec<Seg> {
        let n = cur.int(93).unwrap_or(0);
        let mut segs = Vec::new();
        for _ in 0..n.clamp(0, 1 << 24) {
            let Some(t) = cur.int(72) else {
                break;
            };
            match t {
                1 => {
                    let a = cur.pt(10).unwrap_or_default();
                    let b = cur.pt(11).unwrap_or_default();
                    if a != b {
                        segs.push(Seg::Line { a, b });
                    }
                }
                2 => {
                    let c = cur.pt(10).unwrap_or_default();
                    let r = cur.f(40).unwrap_or(0.0);
                    let (s, e) = (cur.f(50).unwrap_or(0.0), cur.f(51).unwrap_or(360.0));
                    let ccw = cur.int(73).unwrap_or(1) != 0;
                    if r > 0.0 {
                        let sweep = ccw_span_deg(s, e);
                        segs.push(if ccw {
                            Seg::circular_arc(c, r, s.to_radians(), sweep)
                        } else {
                            Seg::circular_arc(c, r, -s.to_radians(), -sweep)
                        });
                    }
                }
                3 => {
                    let c = cur.pt(10).unwrap_or_default();
                    let m = cur.pt(11).unwrap_or_default();
                    let ratio = cur.f(40).unwrap_or(1.0);
                    let (s, e) = (cur.f(50).unwrap_or(0.0), cur.f(51).unwrap_or(360.0));
                    let ccw = cur.int(73).unwrap_or(1) != 0;
                    let rx = m.length();
                    if rx > 0.0 && ratio > 0.0 {
                        // Hatch ellipse edges store angles, not parameters;
                        // clockwise edges store them mirrored.
                        let param = |a: f64| {
                            let a = a.to_radians();
                            a.sin().atan2(ratio * a.cos())
                        };
                        let full = ccw_span_deg(s, e) >= TAU;
                        let (t0, sweep) = if ccw {
                            let t0 = param(s);
                            (
                                t0,
                                if full {
                                    TAU
                                } else {
                                    ccw_span_rad(t0, param(e))
                                },
                            )
                        } else {
                            let t0 = param(-s);
                            (
                                t0,
                                if full {
                                    -TAU
                                } else {
                                    -ccw_span_rad(param(-e), t0)
                                },
                            )
                        };
                        segs.push(Seg::Arc {
                            c,
                            rx,
                            ry: rx * ratio,
                            rot: m.y.atan2(m.x),
                            t0,
                            sweep,
                        });
                    }
                }
                4 => {
                    if let Some(s) = self.hatch_spline(cur, src) {
                        segs.push(s);
                    }
                }
                _ => {
                    self.note("hatch boundary edges of unknown type were skipped", src);
                    break;
                }
            }
        }
        segs
    }

    fn hatch_spline(&mut self, cur: &mut Cur, src: &str) -> Option<Seg> {
        let degree = cur.int(94).unwrap_or(3);
        let _rational = cur.int(73);
        let periodic = cur.int(74).unwrap_or(0) != 0;
        let nk = cur.int(95).unwrap_or(0).clamp(0, 1 << 24);
        let nc = cur.int(96).unwrap_or(0).clamp(0, 1 << 24);
        let mut knots = Vec::new();
        for _ in 0..nk {
            match cur.take(40) {
                Some(g) => knots.push(g.f().unwrap_or(0.0)),
                None => break,
            }
        }
        let mut ctrl = Vec::new();
        let mut weights = Vec::new();
        for _ in 0..nc {
            let Some(p) = cur.pt(10) else {
                break;
            };
            ctrl.push(p);
            if let Some(w) = cur.f(42) {
                weights.push(w);
            }
        }
        // Fit data (R2010+); a 97 not followed by fit data belongs to the
        // boundary path (its source objects).
        let mut fit = Vec::new();
        if cur.peek() == Some(97) && matches!(cur.peek2(), Some(11 | 12 | 13 | 97 | 72)) {
            let nf = cur.int(97).unwrap_or(0);
            for _ in 0..nf.clamp(0, 1 << 24) {
                match cur.pt(11) {
                    Some(p) => fit.push(p),
                    None => break,
                }
            }
            let _ = cur.pt(12);
            let _ = cur.pt(13);
        }
        if ctrl.len() >= 2 {
            self.nurbs(
                degree,
                knots,
                ctrl,
                weights,
                periodic,
                "hatch spline edge",
                src,
            )
        } else if fit.len() >= 2 {
            interpolate(&fit, degree.clamp(1, 11) as usize)
        } else {
            None
        }
    }

    fn solid(&mut self, rec: &Rec, src: &str) -> Option<Vec<Contour>> {
        let (p1, p2, p3) = (rec.pt(10), rec.pt(11), rec.pt(12));
        let p4 = if rec.find(13).is_some() {
            rec.pt(13)
        } else {
            p3
        };
        let (pts, xf) = if rec.kind == "3DFACE" {
            ([p1, p2, p3, p4], Affine2::IDENTITY)
        } else {
            // SOLID and TRACE list their corners in "Z" order.
            ([p1, p2, p4, p3], self.ocs(rec, rec.f_or(30, 0.0), src)?)
        };
        let mut v: Vec<(Point2, f64)> = Vec::new();
        for p in pts {
            if v.last().is_none_or(|(q, _)| *q != p) {
                v.push((p, 0.0));
            }
        }
        if v.len() > 1 && v[0].0 == v[v.len() - 1].0 {
            v.pop();
        }
        if v.len() < 3 {
            self.note(
                "degenerate SOLID, TRACE and 3DFACE entities were skipped",
                src,
            );
            return None;
        }
        self.bulge_contour(&v, true, &xf, src)
    }

    fn insert(&mut self, rec: &Rec, attr: Attr, src: &str) -> Option<Item> {
        let name = rec.name(2).unwrap_or_default();
        let key = name.to_uppercase();
        let Some((base, flags)) = self.blocks.get(&key).map(|b| (b.base, b.flags)) else {
            self.note("references to undefined blocks were skipped", src);
            return None;
        };
        if flags & 4 != 0 {
            self.note(
                "external references (xrefs) cannot be read from a DXF file",
                src,
            );
            return None;
        }
        let (sx, sy) = (rec.f_or(41, 1.0), rec.f_or(42, 1.0));
        if sx == 0.0 || sy == 0.0 {
            self.note("block references with a zero scale were skipped", src);
            return None;
        }
        let rot = rec.f_or(50, 0.0).to_radians();
        const MAX_ARRAY: usize = 100_000;
        // Clamped before the cast: `usize` is 32 bits in the browser.
        let count = |c: i32| rec.i(c).unwrap_or(1).clamp(1, MAX_ARRAY as i64) as usize;
        let (mut cols, mut rows) = (count(70), count(71));
        if cols * rows > MAX_ARRAY {
            self.note(
                format!("block reference arrays were cut to {MAX_ARRAY} instances"),
                src,
            );
            cols = cols.min(MAX_ARRAY);
            rows = rows.min(MAX_ARRAY / cols).max(1);
        }
        let (cs, rs) = (rec.f_or(44, 0.0), rec.f_or(45, 0.0));
        let ocs = self.ocs(rec, rec.f_or(30, 0.0), src)?;
        let placed = ocs
            .then_after(&Affine2::translate(rec.pt(10)))
            .then_after(&Affine2::rotate(rot));
        let local =
            Affine2::scale(sx, sy).then_after(&Affine2::translate(Vec2::new(-base.x, -base.y)));
        let mut xfs = Vec::with_capacity(cols * rows);
        for r in 0..rows {
            for c in 0..cols {
                let offset = Affine2::translate(Vec2::new(c as f64 * cs, r as f64 * rs));
                xfs.push(placed.then_after(&offset).then_after(&local));
            }
        }
        Some(Item::Insert {
            block: key,
            xfs,
            attr,
            source: src.to_string(),
        })
    }

    /// The layer index and display colour of an entity under `inh`.
    fn resolve(&mut self, attr: &Attr, inh: &Inherit) -> (usize, String, Option<[u8; 3]>) {
        let name = match &inh.layer {
            Some(l) if attr.layer == "0" => l.clone(),
            _ => attr.layer.clone(),
        };
        let li = self.layer_index(&name);
        let layer_color = self.d.layers[li].color;
        let color = match attr.color {
            Color::Rgb(c) => Some(c),
            Color::ByLayer => layer_color,
            Color::ByBlock => inh.color.or(layer_color),
        };
        (li, name, color)
    }

    /// Takes one unit of the expansion budget; `false` (with a note) when
    /// it is spent.
    fn spend(&mut self, src: &str) -> bool {
        if self.budget == 0 {
            if !self.stopped {
                self.note(
                    "block references expand to too many entities; the rest were skipped",
                    src.trim_end_matches(" > "),
                );
            }
            self.stopped = true;
            return false;
        }
        self.budget -= 1;
        true
    }

    fn emit(
        &mut self,
        items: &[Item],
        blocks: &HashMap<String, Vec<Item>>,
        xf: &Affine2,
        inh: &Inherit,
        prefix: &str,
        stack: &mut Vec<String>,
    ) {
        for item in items {
            if self.stopped || !self.spend(prefix) {
                return;
            }
            match item {
                Item::Shape {
                    contours,
                    fill,
                    stroke,
                    attr,
                    source,
                } => {
                    let (layer, _, color) = self.resolve(attr, inh);
                    let contours: Vec<Contour> = contours
                        .iter()
                        .map(|c| Contour {
                            segs: c.segs.iter().map(|s| xf_seg(s, xf)).collect(),
                            closed: c.closed,
                        })
                        .collect();
                    let src = format!("{prefix}{source}");
                    if !contours.iter().flat_map(|c| &c.segs).all(seg_ok) {
                        self.note(
                            "entities with non-finite or out-of-range coordinates were skipped",
                            src,
                        );
                        continue;
                    }
                    if self.d.shapes.len() >= self.opts.max_shapes {
                        self.note(
                            format!(
                                "the drawing has more than {} shapes; the rest were skipped",
                                self.opts.max_shapes
                            ),
                            src,
                        );
                        self.stopped = true;
                        return;
                    }
                    self.d.shapes.push(Shape {
                        contours,
                        layer,
                        style: Style {
                            fill: *fill,
                            stroke: *stroke,
                            color,
                        },
                        source: src,
                    });
                }
                Item::Point { p, attr } => {
                    let (layer, _, _) = self.resolve(attr, inh);
                    let q = xf.apply(*p);
                    if q.is_finite() && q.abs().max_element() <= MAX_COORD {
                        self.d.points.push((q, layer));
                    }
                }
                Item::Insert {
                    block,
                    xfs,
                    attr,
                    source,
                } => {
                    let src = format!("{prefix}{source}");
                    if stack.contains(block) {
                        self.note("recursive block references were skipped", src);
                        continue;
                    }
                    if stack.len() >= self.opts.max_block_depth {
                        self.note("block references nested too deeply were skipped", src);
                        continue;
                    }
                    let Some(children) = blocks.get(block) else {
                        continue;
                    };
                    let (_, layer, color) = self.resolve(attr, inh);
                    let inner = Inherit {
                        layer: Some(layer),
                        color,
                    };
                    let prefix = format!("{src} > ");
                    stack.push(block.clone());
                    for ixf in xfs {
                        if !self.spend(&prefix) {
                            break;
                        }
                        let x = xf.then_after(ixf);
                        self.emit(children, blocks, &x, &inner, &prefix, stack);
                        if self.stopped {
                            break;
                        }
                    }
                    stack.pop();
                }
            }
        }
    }
}

fn collect_inserts(items: &[Item], out: &mut Vec<String>) {
    for it in items {
        if let Item::Insert { block, .. } = it {
            out.push(block.clone());
        }
    }
}

fn read_header(rec: &Rec, h: &mut Header) {
    let mut var = String::new();
    for g in rec.g {
        if g.code == 9 {
            var = g.s().trim().to_ascii_uppercase();
            continue;
        }
        match (var.as_str(), g.code) {
            ("$INSUNITS", 70) => h.insunits = g.i(),
            ("$MEASUREMENT", 70) => h.measurement = g.i(),
            ("$DWGCODEPAGE", 3) => h.codepage = Some(g.s().trim().to_string()),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------
// Units and colours
// ---------------------------------------------------------------------

/// Millimetres per unit and name of an `$INSUNITS` code.
pub fn insunits_mm(code: i64) -> Option<(f64, &'static str)> {
    Some(match code {
        1 => (25.4, "inches"),
        2 => (304.8, "feet"),
        3 => (1_609_344.0, "miles"),
        4 => (1.0, "millimetres"),
        5 => (10.0, "centimetres"),
        6 => (1000.0, "metres"),
        7 => (1.0e6, "kilometres"),
        8 => (25.4e-6, "microinches"),
        9 => (0.0254, "mils"),
        10 => (914.4, "yards"),
        11 => (1.0e-7, "ångströms"),
        12 => (1.0e-6, "nanometres"),
        13 => (1.0e-3, "micrometres"),
        14 => (100.0, "decimetres"),
        15 => (1.0e4, "decametres"),
        16 => (1.0e5, "hectometres"),
        17 => (1.0e12, "gigametres"),
        18 => (1.495_978_707e14, "astronomical units"),
        19 => (9.460_730_472_580_8e18, "light years"),
        20 => (3.085_677_581_491_367e19, "parsecs"),
        21 => (1_200_000.0 / 3937.0, "US survey feet"),
        22 => (100_000.0 / 3937.0, "US survey inches"),
        23 => (3_600_000.0 / 3937.0, "US survey yards"),
        24 => (6_336_000_000.0 / 3937.0, "US survey miles"),
        _ => return None,
    })
}

fn units(h: &Header) -> Units {
    if let Some((mm, name)) = h.insunits.and_then(insunits_mm) {
        return Units {
            mm_per_unit: mm,
            source: UnitSource::Declared(name.to_string()),
        };
    }
    match h.measurement {
        Some(0) => Units {
            mm_per_unit: 25.4,
            source: UnitSource::Assumed("inches (unitless drawing, imperial measurement)".into()),
        },
        Some(1) => Units {
            mm_per_unit: 1.0,
            source: UnitSource::Assumed(
                "millimetres (unitless drawing, metric measurement)".into(),
            ),
        },
        _ => Units::default(),
    }
}

/// A 24-bit true colour (group 420).
fn true_color(v: i64) -> [u8; 3] {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// RGB of a DXF Colour Index (1–255).
pub fn aci_rgb(i: i64) -> Option<[u8; 3]> {
    Some(match i {
        1 => [255, 0, 0],
        2 => [255, 255, 0],
        3 => [0, 255, 0],
        4 => [0, 255, 255],
        5 => [0, 0, 255],
        6 => [255, 0, 255],
        7 => [255, 255, 255],
        8 => [128, 128, 128],
        9 => [192, 192, 192],
        10..=249 => {
            // Hue in 15° steps by tens; value by pairs; odd: pastel.
            let h = ((i / 10 - 1) * 15) as f64;
            let v = [255.0, 189.0, 129.0, 104.0, 79.0][((i % 10) / 2) as usize];
            let s = if i % 2 == 0 { 1.0 } else { 1.0 / 3.0 };
            hsv(h, s, v)
        }
        250 => [51, 51, 51],
        251 => [91, 91, 91],
        252 => [132, 132, 132],
        253 => [173, 173, 173],
        254 => [214, 214, 214],
        255 => [255, 255, 255],
        _ => return None,
    })
}

fn hsv(h: f64, s: f64, v: f64) -> [u8; 3] {
    let sector = (h / 60.0).floor();
    let f = h / 60.0 - sector;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match sector as i64 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [r.round() as u8, g.round() as u8, b.round() as u8]
}

// ---------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------

/// Coordinates beyond this (in drawing units) are treated as garbage.
const MAX_COORD: f64 = 1.0e15;

enum Ocs {
    Plain(Affine2),
    Projected(Affine2),
    EdgeOn,
    Invalid,
}

/// The arbitrary axis algorithm: the map from an entity's object
/// coordinates (at elevation `elevation`) to world XY.
fn ocs_to_wcs(n: Vec3, elevation: f64) -> Ocs {
    let len = n.length();
    if len.is_nan() || len <= 0.0 || !len.is_finite() {
        return Ocs::Invalid;
    }
    let n = n / len;
    if n.x == 0.0 && n.y == 0.0 {
        // Exactly ±Z: the identity or a mirror in X.
        return Ocs::Plain(if n.z > 0.0 {
            Affine2::IDENTITY
        } else {
            Affine2::scale(-1.0, 1.0)
        });
    }
    let ax = if n.x.abs() < 1.0 / 64.0 && n.y.abs() < 1.0 / 64.0 {
        Vec3::Y.cross(n)
    } else {
        Vec3::Z.cross(n)
    }
    .normalize();
    let ay = n.cross(ax).normalize();
    let xf = Affine2::new(ax.x, ax.y, ay.x, ay.y, elevation * n.x, elevation * n.y);
    if xf.det().abs() <= 1e-9 {
        Ocs::EdgeOn
    } else if n.x.hypot(n.y) <= 1e-9 {
        Ocs::Plain(xf)
    } else {
        Ocs::Projected(xf)
    }
}

/// `seg` under `xf`, exactly. Similarities keep arcs in a canonical form
/// (circles with `rot = 0`); other maps go through [`Seg::transformed`].
fn xf_seg(seg: &Seg, xf: &Affine2) -> Seg {
    if *xf == Affine2::IDENTITY {
        return seg.clone();
    }
    match seg {
        Seg::Arc {
            c,
            rx,
            ry,
            rot,
            t0,
            sweep,
        } if xf.is_similarity(1e-12) => {
            let det = xf.det();
            let s = det.abs().sqrt();
            let u = xf.apply_vec(Vec2::from_angle(*rot));
            let rot = u.y.atan2(u.x);
            let (t0, sweep) = if det < 0.0 {
                (-t0, -sweep)
            } else {
                (*t0, *sweep)
            };
            if rx == ry {
                Seg::Arc {
                    c: xf.apply(*c),
                    rx: rx * s,
                    ry: ry * s,
                    rot: 0.0,
                    t0: (t0 + rot).rem_euclid(TAU),
                    sweep,
                }
            } else {
                Seg::Arc {
                    c: xf.apply(*c),
                    rx: rx * s,
                    ry: ry * s,
                    rot,
                    t0,
                    sweep,
                }
            }
        }
        _ => seg.transformed(xf),
    }
}

/// Is every number of the segment finite and in range?
fn seg_ok(seg: &Seg) -> bool {
    let p = |q: &Point2| q.is_finite() && q.abs().max_element() <= MAX_COORD;
    match seg {
        Seg::Line { a, b } => p(a) && p(b),
        Seg::Arc {
            c,
            rx,
            ry,
            rot,
            t0,
            sweep,
        } => {
            p(c) && [*rx, *ry, *rot, *t0, *sweep].iter().all(|v| v.is_finite())
                && rx.max(*ry) <= MAX_COORD
        }
        Seg::Quad(q) => q.iter().all(p),
        Seg::Cubic(q) => q.iter().all(p),
        Seg::Nurbs {
            knots,
            ctrl,
            weights,
            ..
        } => {
            ctrl.iter().all(p)
                && knots.iter().all(|k| k.is_finite())
                && weights.iter().all(|w| w.is_finite())
        }
    }
}

/// An open contour.
fn open(segs: Vec<Seg>) -> Vec<Contour> {
    vec![Contour {
        segs,
        closed: false,
    }]
}

/// A single-NURBS contour, closed when its ends meet.
fn nurbs_contour(seg: Seg) -> Contour {
    let (a, b) = (seg.start(), seg.end());
    let scale = 1.0 + a.abs().max_element().max(b.abs().max_element());
    Contour {
        closed: a.distance(b) <= 1e-9 * scale,
        segs: vec![seg],
    }
}

/// The counter-clockwise span from `a0` to `a1` degrees, in radians, in
/// `(0, 2π]` (equal angles: a full turn).
fn ccw_span_deg(a0: f64, a1: f64) -> f64 {
    let s = (a1 - a0).rem_euclid(360.0);
    if s <= 1e-10 || s >= 360.0 - 1e-10 {
        TAU
    } else {
        s.to_radians()
    }
}

/// The counter-clockwise span from `t0` to `t1` radians, in `(0, 2π]`.
fn ccw_span_rad(t0: f64, t1: f64) -> f64 {
    let s = (t1 - t0).rem_euclid(TAU);
    if s <= 1e-12 || s >= TAU - 1e-12 {
        TAU
    } else {
        s
    }
}

/// The segment from `p0` to `p1` with bulge `b` (`tan` of a quarter of the
/// included angle, positive counter-clockwise): a line or an exact
/// circular arc. `None` when the points coincide.
fn bulge_seg(p0: Point2, p1: Point2, b: f64) -> Option<Seg> {
    if p0 == p1 {
        return None;
    }
    if !b.is_finite() || b.abs() < 1e-12 {
        return Some(Seg::Line { a: p0, b: p1 });
    }
    let d = p1 - p0;
    let c = (p0 + p1) * 0.5 + d.perp() * ((1.0 - b * b) / (4.0 * b));
    let r = d.length() * (1.0 + b * b) / (4.0 * b.abs());
    let v = p0 - c;
    Some(Seg::circular_arc(c, r, v.y.atan2(v.x), 4.0 * b.atan()))
}

/// The segments of a polyline with bulges (the bulge of a vertex shapes
/// the segment that starts there); `closed` adds the closing segment.
fn bulge_segs(verts: &[(Point2, f64)], closed: bool) -> Vec<Seg> {
    let mut segs = Vec::new();
    let n = verts.len();
    if n < 2 {
        return segs;
    }
    let last = if closed { n } else { n - 1 };
    for i in 0..last {
        let (p0, b) = verts[i];
        let p1 = verts[(i + 1) % n].0;
        segs.extend(bulge_seg(p0, p1, b));
    }
    segs
}

/// Hatch boundary groups that end the boundary data.
fn hatch_tail(code: i32) -> bool {
    matches!(
        code,
        75 | 76 | 52 | 41 | 77 | 78 | 47 | 98 | 450..=453 | 460..=463 | 470 | 1001
    )
}

/// A hatch polyline boundary path.
fn hatch_polyline(cur: &mut Cur) -> Vec<Seg> {
    let _has_bulge = cur.int(72);
    let _closed = cur.int(73);
    let n = cur.int(93).unwrap_or(0);
    let mut verts = Vec::new();
    for _ in 0..n.clamp(0, 1 << 24) {
        let Some(p) = cur.pt(10) else {
            break;
        };
        let b = cur.f(42).unwrap_or(0.0);
        verts.push((p, b));
    }
    // Boundaries are always closed.
    if verts.len() > 1 && verts[0].0 == verts[verts.len() - 1].0 {
        verts.pop();
    }
    bulge_segs(&verts, true)
}

/// Turns segments around where that makes them follow each other (hatch
/// edges are not always written head to tail).
fn chain(mut segs: Vec<Seg>) -> Vec<Seg> {
    if segs.len() < 2 {
        return segs;
    }
    let scale = segs.iter().fold(1.0f64, |m, s| {
        m.max(s.start().abs().max_element())
            .max(s.end().abs().max_element())
    });
    let tol = 1e-7 * scale;
    let meets = |a: Point2, b: Point2| a.distance(b) <= tol;
    // The first segment: flip it if only its start meets the second.
    let (s0, s1) = (&segs[0], &segs[1]);
    if !meets(s0.end(), s1.start())
        && !meets(s0.end(), s1.end())
        && (meets(s0.start(), s1.start()) || meets(s0.start(), s1.end()))
    {
        segs[0] = segs[0].reversed();
    }
    for i in 1..segs.len() {
        let prev = segs[i - 1].end();
        if !meets(segs[i].start(), prev) && meets(segs[i].end(), prev) {
            segs[i] = segs[i].reversed();
        }
    }
    segs
}

/// Are these knots usable for degree `p`: finite, non-decreasing, with a
/// non-empty parameter range?
fn knots_ok(k: &[f64], p: usize) -> bool {
    k.iter().all(|x| x.is_finite())
        && k.windows(2).all(|w| w[0] <= w[1])
        && k.len() > p + 1
        && k[p] < k[k.len() - p - 1]
}

/// Flattens tiny decreases (rounding in the file) out of a knot vector.
fn repair_monotone(k: &mut [f64]) {
    for i in 1..k.len() {
        if k[i] < k[i - 1] && k[i - 1] - k[i] <= 1e-10 * (1.0 + k[i - 1].abs()) {
            k[i] = k[i - 1];
        }
    }
}

/// The clamped uniform knot vector of `n` control points of degree `p`.
fn clamped_uniform(n: usize, p: usize) -> Vec<f64> {
    let spans = (n - p) as f64;
    (0..n + p + 1)
        .map(|i| (i.saturating_sub(p) as f64).min(spans) / spans)
        .collect()
}

/// A uniform B-spline on `frame` (spline-fit polylines): clamped
/// when open, periodic when closed.
fn uniform_bspline(frame: &[Point2], degree: usize, closed: bool) -> Seg {
    let n = frame.len();
    let p = degree.min(n - 1).max(1);
    if closed && n > p {
        let mut ctrl = frame.to_vec();
        ctrl.extend_from_slice(&frame[..p]);
        let m = ctrl.len();
        Seg::Nurbs {
            degree: p,
            knots: (0..m + p + 1).map(|i| i as f64).collect(),
            ctrl,
            weights: Vec::new(),
        }
    } else {
        Seg::Nurbs {
            degree: p,
            knots: clamped_uniform(n, p),
            ctrl: frame.to_vec(),
            weights: Vec::new(),
        }
    }
}

/// Global B-spline interpolation of `pts` (chord-length parameters,
/// averaged knots; The NURBS Book, A9.1), solved as a banded system.
fn interpolate(pts: &[Point2], degree: usize) -> Option<Seg> {
    let scale = pts.iter().fold(1.0f64, |m, p| m.max(p.abs().max_element()));
    let mut q: Vec<Point2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !p.is_finite() {
            return None;
        }
        if q.last()
            .is_none_or(|l: &Point2| l.distance(p) > 1e-12 * scale)
        {
            q.push(p);
        }
    }
    let m = q.len();
    if m < 2 {
        return None;
    }
    let p = degree.clamp(1, m - 1);
    let total: f64 = q.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut u = vec![0.0; m];
    for k in 1..m {
        u[k] = u[k - 1] + q[k - 1].distance(q[k]) / total;
    }
    u[m - 1] = 1.0;
    let mut knots = vec![0.0; m + p + 1];
    for k in knots.iter_mut().skip(m) {
        *k = 1.0;
    }
    for j in 1..m - p {
        knots[j + p] = u[j..j + p].iter().sum::<f64>() / p as f64;
    }
    // Band storage: a[k][c - k + p] for |c - k| <= p.
    let w = 2 * p + 1;
    let mut a = vec![0.0; m * w];
    for k in 0..m {
        let span = find_span(m, p, u[k], &knots);
        let b = basis(span, u[k], p, &knots);
        for (j, v) in b.iter().enumerate() {
            let c = span - p + j;
            if c + p < k || c > k + p {
                return None;
            }
            a[k * w + c + p - k] = *v;
        }
    }
    let mut rhs = q.clone();
    for k in 0..m {
        let piv = a[k * w + p];
        if piv.abs() < 1e-14 {
            return None;
        }
        for i in k + 1..(k + p + 1).min(m) {
            let f = a[i * w + k + p - i] / piv;
            if f == 0.0 {
                continue;
            }
            for c in k..=(k + p).min(m - 1) {
                a[i * w + c + p - i] -= f * a[k * w + c + p - k];
            }
            let r = rhs[k];
            rhs[i] -= r * f;
        }
    }
    let mut x = vec![Point2::ZERO; m];
    for k in (0..m).rev() {
        let mut s = rhs[k];
        for c in k + 1..=(k + p).min(m - 1) {
            s -= x[c] * a[k * w + c + p - k];
        }
        x[k] = s / a[k * w + p];
    }
    x.iter().all(|v| v.is_finite()).then_some(Seg::Nurbs {
        degree: p,
        knots,
        ctrl: x,
        weights: Vec::new(),
    })
}

/// The knot span of `u` (The NURBS Book, A2.1), for `n` control points.
fn find_span(n: usize, p: usize, u: f64, k: &[f64]) -> usize {
    if u >= k[n] {
        return n - 1;
    }
    if u <= k[p] {
        return p;
    }
    let (mut lo, mut hi) = (p, n);
    let mut mid = (lo + hi) / 2;
    while u < k[mid] || u >= k[mid + 1] {
        if u < k[mid] {
            hi = mid;
        } else {
            lo = mid;
        }
        mid = (lo + hi) / 2;
    }
    mid
}

/// The non-zero basis functions at `u` in `span` (The NURBS Book, A2.2).
fn basis(span: usize, u: f64, p: usize, k: &[f64]) -> Vec<f64> {
    let mut n = vec![0.0; p + 1];
    let mut left = vec![0.0; p + 1];
    let mut right = vec![0.0; p + 1];
    n[0] = 1.0;
    for j in 1..=p {
        left[j] = u - k[span + 1 - j];
        right[j] = k[span + j] - u;
        let mut saved = 0.0;
        for r in 0..j {
            let den = right[r + 1] + left[j - r];
            let t = if den != 0.0 { n[r] / den } else { 0.0 };
            n[r] = saved + right[r + 1] * t;
            saved = left[j - r] * t;
        }
        n[j] = saved;
    }
    n
}
