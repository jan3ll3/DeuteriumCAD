//! Sketch text (Create > Text): a block of text set in one of the
//! bundled fonts, placed in a frame of four construction lines or along a
//! curve of the sketch.
//!
//! A text is stored as its definition ([`SketchText`]); its glyph outlines
//! are derived from the frame or the path whenever they are needed, so a
//! text follows its frame when the frame is moved, turned or dimensioned,
//! and follows its path when the path changes. The closed outlines take
//! part in profile extraction like ordinary curves (each glyph region can
//! be extruded); [`Sketch::explode_text`] turns them into ordinary lines and
//! control point splines.
//!
//! Fonts: Ubuntu Light (proportional) and Hack (monospaced), the fonts the
//! application already ships for its interface, and, on builds that register
//! a [`FontProvider`] (the desktop application and the MCP server do), the
//! installed fonts by family name. A text whose font cannot be found is set
//! in Ubuntu Light and keeps the name. Outlines come from `skrifa`
//! (TrueType quadratic and CFF cubic Béziers), unhinted, in font units.
//!
//! Bold is outline emboldening, as FreeType's `FT_Outline_Embolden` does it:
//! every point of every contour (control points included) moves outward
//! along the mitre of its two neighbouring directions, so each glyph grows
//! by [`BOLD_RATIO`] of the height on every side. Exact and deterministic:
//! the same text gives the same outlines on every machine that has the font.

use crate::constraint::ConstraintKind;
use crate::entity::{CurveGeom, EntityId, Sketch};
use cad_geom::Curve2;
use cad_geom::curve2::Line2;
use cad_math::{Interval, Point2, Point3, Vec2};
use serde::{Deserialize, Serialize};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};
use std::sync::{Arc, RwLock};

/// How much a bold text grows: the distance each outline moves outward, as a
/// fraction of the text height (a stem gets twice this much thicker).
pub const BOLD_RATIO: f64 = 0.03;

/// A source of installed fonts, registered with [`add_font_provider`]. The
/// kernel has no font files of its own beyond the two it bundles; the
/// application that has a file system lists and loads the rest.
pub trait FontProvider: Send + Sync {
    /// The family names the provider can load, in any order.
    fn families(&self) -> Vec<String>;
    /// The font file of a family (as listed by [`FontProvider::families`],
    /// compared without regard to case) and the index of the face in it
    /// (0 unless the file is a collection). `None` when the family is not
    /// there.
    fn load(&self, family: &str) -> Option<(Arc<[u8]>, u32)>;
}

static PROVIDERS: RwLock<Vec<Arc<dyn FontProvider>>> = RwLock::new(Vec::new());

fn providers() -> Vec<Arc<dyn FontProvider>> {
    PROVIDERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}

/// Registers a source of installed fonts. Providers are asked in the order
/// they were added; the first that knows a family wins.
pub fn add_font_provider(p: Arc<dyn FontProvider>) {
    PROVIDERS.write().unwrap_or_else(|e| e.into_inner()).push(p);
}

/// The installed font families the registered providers offer, sorted
/// without regard to case and without repeats (the bundled fonts are not
/// among them: see [`TextFont::ALL`]).
pub fn font_families() -> Vec<String> {
    let mut all: Vec<String> = providers()
        .iter()
        .flat_map(|p| p.families())
        .filter(|f| {
            !TextFont::ALL
                .iter()
                .any(|b| b.name().eq_ignore_ascii_case(f))
        })
        .collect();
    all.sort_by_cached_key(|f| (f.to_lowercase(), f.clone()));
    all.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    all
}

/// The installed family called `name` (case does not matter), spelled as the
/// provider spells it.
pub fn find_family(name: &str) -> Option<String> {
    let name = name.trim();
    font_families()
        .into_iter()
        .find(|f| f.eq_ignore_ascii_case(name))
}

/// The bytes of a font file.
enum FontBytes {
    Bundled(&'static [u8]),
    Shared(Arc<[u8]>),
}

impl FontBytes {
    fn as_slice(&self) -> &[u8] {
        match self {
            FontBytes::Bundled(b) => b,
            FontBytes::Shared(b) => b,
        }
    }
}

/// A font a text can be set in: one of the two that come with the
/// application, or an installed family by name. (Files written before system
/// fonts hold only the first two; they read as they were.)
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextFont {
    /// Ubuntu Light, proportional.
    #[default]
    Sans,
    /// Hack, monospaced.
    Mono,
    /// An installed font family. When no registered provider has it the
    /// text is set in Ubuntu Light (see [`TextFont::is_available`]).
    System(String),
}

impl TextFont {
    /// The fonts that come with the application, in the order a font list
    /// shows them.
    pub const ALL: [TextFont; 2] = [TextFont::Sans, TextFont::Mono];

    /// The font's name (the family of a system font).
    pub fn name(&self) -> &str {
        match self {
            TextFont::Sans => "Ubuntu Light",
            TextFont::Mono => "Hack",
            TextFont::System(f) => f,
        }
    }

    /// Is it one of the fonts that come with the application?
    pub fn is_bundled(&self) -> bool {
        !matches!(self, TextFont::System(_))
    }

    /// The font called `name` (case does not matter): a bundled font or an
    /// installed family.
    pub fn from_name(name: &str) -> Option<TextFont> {
        let name = name.trim();
        TextFont::ALL
            .into_iter()
            .find(|f| f.name().eq_ignore_ascii_case(name))
            .or_else(|| find_family(name).map(TextFont::System))
    }

    /// The font called `name`, or, when there is none, a system font of that
    /// name that is not installed (the text then falls back and keeps the
    /// name, so a document made elsewhere is not changed).
    pub fn from_name_or_missing(name: &str) -> TextFont {
        TextFont::from_name(name).unwrap_or_else(|| TextFont::System(name.trim().to_string()))
    }

    /// Can the font be loaded? A text in a font that cannot is set in the
    /// fallback, Ubuntu Light.
    pub fn is_available(&self) -> bool {
        self.load().is_some()
    }

    fn load(&self) -> Option<(FontBytes, u32)> {
        match self {
            TextFont::Sans => Some((FontBytes::Bundled(epaint_default_fonts::UBUNTU_LIGHT), 0)),
            TextFont::Mono => Some((FontBytes::Bundled(epaint_default_fonts::HACK_REGULAR), 0)),
            TextFont::System(family) => providers()
                .iter()
                .find_map(|p| p.load(family))
                .map(|(data, index)| (FontBytes::Shared(data), index)),
        }
    }
}

/// Horizontal alignment of the lines of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HAlign {
    /// Lines start at the left edge of the frame (or the start of the path).
    #[default]
    Left,
    /// Lines are centred.
    Center,
    /// Lines end at the right edge (or the end of the path).
    Right,
}

/// Vertical alignment of a text in its frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VAlign {
    /// The first line's capitals touch the top edge.
    #[default]
    Top,
    /// The block is centred.
    Middle,
    /// The last line sits on the bottom edge.
    Bottom,
}

/// Where a text is placed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TextPlacement {
    /// In a frame: its corners, counter-clockwise from the corner at the
    /// start of the baseline (bottom left, bottom right, top right, top
    /// left). The frame's four construction lines join them.
    Frame {
        /// The corner points.
        corners: [EntityId; 4],
        /// The frame lines (bottom, right, top, left).
        lines: [EntityId; 4],
    },
    /// Along a curve of the sketch.
    Path {
        /// The curve.
        curve: EntityId,
        /// Above the curve (on its left, followed from the end further
        /// left), else hanging below it.
        above: bool,
        /// Spread over the whole curve.
        fit: bool,
    },
}

/// A text of a sketch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchText {
    /// The text; `\n` starts a new line.
    pub content: String,
    /// Font.
    pub font: TextFont,
    /// Height of the capitals (millimetres).
    pub height: f64,
    /// Character spacing: a percentage of each character's advance added to
    /// it (0 is the font's own spacing).
    pub spacing: f64,
    /// Italic (the outlines slanted by 12°).
    pub italic: bool,
    /// Bold (the outlines emboldened, see [`BOLD_RATIO`]).
    #[serde(default)]
    pub bold: bool,
    /// Mirrored left to right.
    pub flip_h: bool,
    /// Mirrored top to bottom.
    pub flip_v: bool,
    /// Horizontal alignment.
    pub align: HAlign,
    /// Vertical alignment (in a frame).
    pub valign: VAlign,
    /// Frame or path.
    pub placement: TextPlacement,
}

impl SketchText {
    /// A text with the default settings (Ubuntu Light, no extra spacing,
    /// left and top aligned) in `placement`.
    pub fn new(content: impl Into<String>, height: f64, placement: TextPlacement) -> Self {
        Self {
            content: content.into(),
            font: TextFont::Sans,
            height,
            spacing: 0.0,
            italic: false,
            bold: false,
            flip_h: false,
            flip_v: false,
            align: HAlign::Left,
            valign: VAlign::Top,
            placement,
        }
    }

    /// The entities the text depends on: its frame corners and lines, or
    /// its path.
    pub fn references(&self) -> Vec<EntityId> {
        match &self.placement {
            TextPlacement::Frame { corners, lines } => {
                corners.iter().chain(lines.iter()).copied().collect()
            }
            TextPlacement::Path { curve, .. } => vec![*curve],
        }
    }
}

/// Identifier of a text in its sketch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TextId(pub u32);

/// Profile pieces of texts carry tags at or above this value: the text id
/// in bits 16 to 27 and the segment's index below (see [`text_tag`]).
pub const TEXT_TAG_BASE: u32 = 0xF000_0000;

/// The tag of segment `index` of text `id` (an [`EntityId`] that is not an
/// entity: profile segments name the text and the segment with it).
pub fn text_tag(id: TextId, index: usize) -> u32 {
    TEXT_TAG_BASE | ((id.0 & 0x0FFF) << 16) | (index as u32 & 0xFFFF)
}

/// The text and segment a profile tag names, if it is a text's.
pub fn text_of_tag(tag: u32) -> Option<(TextId, usize)> {
    (tag >= TEXT_TAG_BASE).then_some((TextId((tag >> 16) & 0x0FFF), (tag & 0xFFFF) as usize))
}

/// One segment of a glyph outline in text space (before placement).
#[derive(Clone, Debug, PartialEq)]
enum Seg {
    Line(Vec2, Vec2),
    /// A Bézier: the start, the control points and the end.
    Bezier(Vec<Vec2>),
}

impl Seg {
    fn map(&self, f: &impl Fn(Vec2) -> Vec2) -> Seg {
        match self {
            Seg::Line(a, b) => Seg::Line(f(*a), f(*b)),
            Seg::Bezier(p) => Seg::Bezier(p.iter().map(|q| f(*q)).collect()),
        }
    }

    /// Points along the segment from its start up to (not including) its
    /// end: a Bézier is sampled.
    fn polyline(&self) -> Vec<Vec2> {
        match self {
            Seg::Line(a, _) => vec![*a],
            Seg::Bezier(p) => (0..12)
                .map(|i| {
                    let t = i as f64 / 12.0;
                    let mut q = p.clone();
                    for level in (1..q.len()).rev() {
                        for j in 0..level {
                            q[j] = q[j] * (1.0 - t) + q[j + 1] * t;
                        }
                    }
                    q[0]
                })
                .collect(),
        }
    }

    fn geom(&self) -> Option<CurveGeom> {
        match self {
            Seg::Line(a, b) => {
                let len = a.distance(*b);
                let line = Line2::through(*a, *b)?;
                Some(CurveGeom {
                    curve: Curve2::Line(line),
                    interval: Interval::raw(0.0, len),
                })
            }
            Seg::Bezier(p) => {
                let pts: Vec<Point3> = p.iter().map(|q| Point3::new(q.x, q.y, 0.0)).collect();
                let n = cad_geom::Nurbs::bezier(&pts).ok()?;
                Some(CurveGeom {
                    curve: Curve2::BSpline(n),
                    interval: Interval::raw(0.0, 1.0),
                })
            }
        }
    }
}

/// Collects a glyph outline as closed contours of segments.
struct Pen {
    contours: Vec<Vec<Seg>>,
    current: Vec<Seg>,
    start: Vec2,
    at: Vec2,
}

impl Pen {
    fn new() -> Self {
        Self {
            contours: Vec::new(),
            current: Vec::new(),
            start: Vec2::ZERO,
            at: Vec2::ZERO,
        }
    }

    fn push(&mut self, s: Seg, to: Vec2) {
        let degenerate = match &s {
            Seg::Line(a, b) => a.distance(*b) <= 1e-9,
            Seg::Bezier(p) => p.windows(2).all(|w| w[0].distance(w[1]) <= 1e-9),
        };
        if !degenerate {
            self.current.push(s);
        }
        self.at = to;
    }

    fn finish(&mut self) {
        if self.at.distance(self.start) > 1e-9 {
            self.current.push(Seg::Line(self.at, self.start));
        }
        if !self.current.is_empty() {
            self.contours.push(std::mem::take(&mut self.current));
        }
        self.at = self.start;
    }
}

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x as f64, y as f64)
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        if !self.current.is_empty() {
            self.finish();
        }
        self.start = v(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = v(x, y);
        self.push(Seg::Line(self.at, to), to);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let to = v(x, y);
        self.push(Seg::Bezier(vec![self.at, v(cx0, cy0), to]), to);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let to = v(x, y);
        self.push(Seg::Bezier(vec![self.at, v(cx0, cy0), v(cx1, cy1), to]), to);
    }

    fn close(&mut self) {
        self.finish();
    }
}

/// The points of a closed contour that move when it is emboldened: the
/// start of every segment and the control points after it (a segment ends at
/// the start of the next one), and how many each segment owns. `None` when
/// the contour is not closed.
fn contour_points(c: &[Seg]) -> Option<(Vec<Vec2>, Vec<usize>)> {
    let (first, last) = (c.first()?, c.last()?);
    let start = match first {
        Seg::Line(a, _) => *a,
        Seg::Bezier(p) => p[0],
    };
    let end = match last {
        Seg::Line(_, b) => *b,
        Seg::Bezier(p) => p[p.len() - 1],
    };
    if start.distance(end) > 1e-6 {
        return None;
    }
    let mut pts = Vec::new();
    let mut owned = Vec::new();
    for s in c {
        match s {
            Seg::Line(a, _) => {
                pts.push(*a);
                owned.push(1);
            }
            Seg::Bezier(p) => {
                pts.extend_from_slice(&p[..p.len() - 1]);
                owned.push(p.len() - 1);
            }
        }
    }
    Some((pts, owned))
}

/// Twice the area enclosed by a closed polygon (positive counter-clockwise).
fn twice_area(pts: &[Vec2]) -> f64 {
    let n = pts.len();
    (0..n).map(|i| pts[i].perp_dot(pts[(i + 1) % n])).sum()
}

/// Emboldens the contours of one glyph: every point moves outward by `d`
/// along the mitre of its two neighbouring directions (FreeType's
/// `FT_Outline_Embolden`), and the glyph moves right by `d` so its left
/// edge stays where it was. Outer contours grow and counters shrink: the
/// side the fill is on is the same for all contours of a glyph. Sharp
/// reversals are limited to three times the distance.
fn embolden(contours: &mut [Vec<Seg>], d: f64) {
    let polys: Vec<Option<(Vec<Vec2>, Vec<usize>)>> =
        contours.iter().map(|c| contour_points(c)).collect();
    let area: f64 = polys.iter().flatten().map(|(pts, _)| twice_area(pts)).sum();
    if area.abs() < 1e-12 {
        return;
    }
    // The fill lies left of a counter-clockwise contour: outward is right.
    let side = if area > 0.0 { -1.0 } else { 1.0 };
    let outward = |dir: Vec2| dir.perp() * side;
    for (c, poly) in contours.iter_mut().zip(&polys) {
        let Some((pts, owned)) = poly else {
            continue;
        };
        let n = pts.len();
        let shifted: Vec<Vec2> = (0..n)
            .map(|i| {
                // The directions in and out of the point, over neighbours that
                // differ from it.
                let back = (1..n)
                    .map(|k| pts[(i + n - k) % n])
                    .find(|q| q.distance(pts[i]) > 1e-9);
                let fwd = (1..n)
                    .map(|k| pts[(i + k) % n])
                    .find(|q| q.distance(pts[i]) > 1e-9);
                let (Some(back), Some(fwd)) = (back, fwd) else {
                    return pts[i];
                };
                let n_in = outward((pts[i] - back).normalize_or_zero());
                let n_out = outward((fwd - pts[i]).normalize_or_zero());
                let denom = (1.0 + n_in.dot(n_out)).max(2.0 / 9.0);
                pts[i] + (n_in + n_out) * (d / denom)
            })
            .collect();
        let shifted: Vec<Vec2> = shifted.into_iter().map(|p| p + Vec2::new(d, 0.0)).collect();
        let mut rebuilt = Vec::with_capacity(c.len());
        let mut at = 0;
        for (seg, count) in c.iter().zip(owned) {
            let end = shifted[(at + count) % n];
            rebuilt.push(match seg {
                Seg::Line(..) => Seg::Line(shifted[at], end),
                Seg::Bezier(_) => {
                    let mut p = shifted[at..at + count].to_vec();
                    p.push(end);
                    Seg::Bezier(p)
                }
            });
            at += count;
        }
        *c = rebuilt;
    }
}

/// A laid-out glyph: its contours in text space (millimetres, baseline at
/// y = 0 of its line) and its horizontal extent.
struct Glyph {
    contours: Vec<Vec<Seg>>,
    /// Left edge and advance (millimetres).
    x: f64,
    advance: f64,
    /// The line it is on (0 first).
    line: usize,
}

/// Font metrics in millimetres for a text height.
struct Scale {
    /// Millimetres per font unit.
    k: f64,
    /// Distance between baselines.
    line_gap: f64,
}

fn scale(font: &FontRef, height: f64) -> Scale {
    let m = font.metrics(Size::unscaled(), LocationRef::default());
    let em = m.units_per_em.max(1) as f64;
    let cap = m
        .cap_height
        .map(|c| c as f64)
        .filter(|c| *c > 0.0)
        .unwrap_or(0.7 * em);
    let k = height / cap;
    let gap = ((m.ascent - m.descent + m.leading) as f64 * k).max(height * 1.2);
    Scale { k, line_gap: gap }
}

/// Sets the lines of `t` in text space: each glyph's contours, its left
/// edge and advance, unaligned (every line starts at x = 0).
fn set_glyphs(t: &SketchText) -> (Vec<Glyph>, Scale) {
    // A font that cannot be found or read is replaced by Ubuntu Light.
    let loaded = t.font.load();
    let font = loaded
        .as_ref()
        .and_then(|(bytes, index)| FontRef::from_index(bytes.as_slice(), *index).ok());
    let fallback = TextFont::Sans.load();
    let font = font.or_else(|| {
        fallback
            .as_ref()
            .and_then(|(bytes, index)| FontRef::from_index(bytes.as_slice(), *index).ok())
    });
    let Some(font) = font else {
        return (
            Vec::new(),
            Scale {
                k: 0.0,
                line_gap: 0.0,
            },
        );
    };
    let sc = scale(&font, t.height);
    let grow = if t.bold { BOLD_RATIO * t.height } else { 0.0 };
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let outlines = font.outline_glyphs();
    let slant = if t.italic {
        12f64.to_radians().tan()
    } else {
        0.0
    };
    let mut out = Vec::new();
    for (line, text) in t.content.split('\n').enumerate() {
        let mut x = 0.0;
        for c in text.chars() {
            let Some(gid) = charmap.map(c) else {
                // No glyph: a space's width.
                x += 0.3 * t.height;
                continue;
            };
            // Bold widens the advance by what the outlines grew.
            let advance = metrics.advance_width(gid).unwrap_or(0.0) as f64 * sc.k + 2.0 * grow;
            let mut pen = Pen::new();
            if let Some(g) = outlines.get(gid) {
                let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
                if g.draw(settings, &mut pen).is_ok() && !pen.current.is_empty() {
                    pen.finish();
                }
            }
            let (k, x0) = (sc.k, x);
            let mut scaled: Vec<Vec<Seg>> = pen
                .contours
                .iter()
                .map(|c| c.iter().map(|s| s.map(&|p: Vec2| p * k)).collect())
                .collect();
            if grow > 0.0 {
                embolden(&mut scaled, grow);
            }
            let contours = scaled
                .iter()
                .map(|c| {
                    c.iter()
                        .map(|s| s.map(&|q: Vec2| Vec2::new(x0 + q.x + slant * q.y, q.y)))
                        .collect()
                })
                .collect();
            out.push(Glyph {
                contours,
                x,
                advance,
                line,
            });
            x += advance * (1.0 + t.spacing / 100.0);
        }
    }
    (out, sc)
}

/// Width of each line (the end of its last glyph).
fn line_widths(glyphs: &[Glyph], lines: usize) -> Vec<f64> {
    let mut w = vec![0.0f64; lines];
    for g in glyphs {
        w[g.line] = w[g.line].max(g.x + g.advance);
    }
    w
}

impl Sketch {
    /// The texts of the sketch, in creation order.
    pub fn text_ids(&self) -> Vec<TextId> {
        self.texts.keys().copied().collect()
    }

    /// Adds a text; returns its id.
    pub fn add_text(&mut self, text: SketchText) -> TextId {
        let id = TextId(self.next_text);
        self.next_text += 1;
        self.texts.insert(id, text);
        id
    }

    /// Adds a text frame from two opposite corners: four construction
    /// lines, held square (perpendicular and parallel sides) but free to
    /// move, turn and resize. Returns the corners and lines in the order of
    /// [`TextPlacement::Frame`].
    pub fn add_text_frame(&mut self, a: Point2, b: Point2) -> ([EntityId; 4], [EntityId; 4]) {
        let (lo, hi) = (a.min(b), a.max(b));
        let pts = [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
        let corners = pts.map(|p| self.add_point(p));
        let lines = [0, 1, 2, 3].map(|i| self.add_line_between(corners[i], corners[(i + 1) % 4]));
        for l in lines {
            self.set_construction(l, true);
        }
        self.add_constraint(ConstraintKind::Perpendicular(lines[0], lines[1]));
        self.add_constraint(ConstraintKind::Parallel(lines[0], lines[2]));
        self.add_constraint(ConstraintKind::Parallel(lines[1], lines[3]));
        (corners, lines)
    }

    /// Removes a text (its frame stays).
    pub fn remove_text(&mut self, id: TextId) -> Option<SketchText> {
        self.texts.shift_remove(&id)
    }

    /// Drops the texts that depend on any of `gone` (a deleted frame line or
    /// path).
    pub(crate) fn drop_texts_using(&mut self, gone: &[EntityId]) {
        self.texts
            .retain(|_, t| !t.references().iter().any(|r| gone.contains(r)));
    }

    /// The text whose frame holds entity `id` (a frame line or corner).
    pub fn text_of_frame(&self, id: EntityId) -> Option<TextId> {
        self.texts.iter().find_map(|(tid, t)| match &t.placement {
            TextPlacement::Frame { corners, lines } => {
                (corners.contains(&id) || lines.contains(&id)).then_some(*tid)
            }
            TextPlacement::Path { .. } => None,
        })
    }

    /// The glyph outlines of a text placed in its frame or on its path: one
    /// closed loop of curves per contour.
    pub fn text_loops(&self, id: TextId) -> Vec<Vec<CurveGeom>> {
        self.text_segments(id)
            .into_iter()
            .map(|c| c.iter().filter_map(Seg::geom).collect())
            .collect()
    }

    /// Is `p` on the text `id`: inside a glyph (a counter, the hole of an
    /// O, is not) or within `margin` of an outline? This is what picking a
    /// text by its glyphs asks.
    pub fn text_hit(&self, id: TextId, p: Point2, margin: f64) -> bool {
        let mut crossings = 0usize;
        for contour in self.text_segments(id) {
            let poly: Vec<Vec2> = contour.iter().flat_map(Seg::polyline).collect();
            let n = poly.len();
            for i in 0..n {
                let (a, b) = (poly[i], poly[(i + 1) % n]);
                // Distance from p to the segment.
                let ab = b - a;
                let len2 = ab.length_squared();
                let t = if len2 > 0.0 {
                    ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if (a + ab * t).distance(p) <= margin {
                    return true;
                }
                // A ray to the right crosses the segment.
                if (a.y > p.y) != (b.y > p.y) {
                    let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                    if x > p.x {
                        crossings += 1;
                    }
                }
            }
        }
        crossings % 2 == 1
    }

    fn text_segments(&self, id: TextId) -> Vec<Vec<Seg>> {
        let Some(t) = self.texts.get(&id) else {
            return Vec::new();
        };
        if t.height <= 0.0 || !t.height.is_finite() {
            return Vec::new();
        }
        let (glyphs, sc) = set_glyphs(t);
        let lines = t.content.split('\n').count();
        let widths = line_widths(&glyphs, lines);
        let mut out = Vec::new();
        match &t.placement {
            TextPlacement::Frame { corners, .. } => {
                let Ok(p) = corners
                    .map(|c| self.point(c))
                    .into_iter()
                    .collect::<Result<Vec<Point2>, _>>()
                else {
                    return Vec::new();
                };
                let (o, ex, ey) = (p[0], p[1] - p[0], p[3] - p[0]);
                let (fw, fh) = (ex.length(), ey.length());
                let (Some(ux), Some(uy)) = (ex.try_normalize(), ey.try_normalize()) else {
                    return Vec::new();
                };
                let block = t.height + (lines.saturating_sub(1)) as f64 * sc.line_gap;
                // Baseline of the first line, from the bottom edge.
                let top = match t.valign {
                    VAlign::Top => fh - t.height,
                    VAlign::Middle => (fh + block) / 2.0 - t.height,
                    VAlign::Bottom => block - t.height,
                };
                for g in &glyphs {
                    let dx = match t.align {
                        HAlign::Left => 0.0,
                        HAlign::Center => (fw - widths[g.line]) / 2.0,
                        HAlign::Right => fw - widths[g.line],
                    };
                    let dy = top - g.line as f64 * sc.line_gap;
                    let (flip_h, flip_v) = (t.flip_h, t.flip_v);
                    let place = |q: Vec2| {
                        let mut x = q.x + dx;
                        let mut y = q.y + dy;
                        if flip_h {
                            x = fw - x;
                        }
                        if flip_v {
                            y = fh - y;
                        }
                        o + ux * x + uy * y
                    };
                    for c in &g.contours {
                        out.push(c.iter().map(|s| s.map(&place)).collect());
                    }
                }
            }
            TextPlacement::Path { curve, above, fit } => {
                let Some(g) = self.curve(*curve) else {
                    return Vec::new();
                };
                let path = ArcLength::new(&g);
                let total = path.length();
                // Text on a path is one line.
                let first: Vec<&Glyph> = glyphs.iter().filter(|g| g.line == 0).collect();
                let width = widths.first().copied().unwrap_or(0.0);
                let n = first.len();
                let extra = if *fit && n > 1 {
                    (total - width) / (n - 1) as f64
                } else {
                    0.0
                };
                let start = if *fit {
                    0.0
                } else {
                    match t.align {
                        HAlign::Left => 0.0,
                        HAlign::Center => (total - width) / 2.0,
                        HAlign::Right => total - width,
                    }
                };
                for (i, gl) in first.iter().enumerate() {
                    let mid = gl.x + gl.advance / 2.0;
                    let s = start + mid + extra * i as f64;
                    let (at, tangent) = path.at(s);
                    let normal = tangent.perp();
                    let lift = if *above { 0.0 } else { -t.height };
                    let (flip_h, flip_v, h) = (t.flip_h, t.flip_v, t.height);
                    let place = |q: Vec2| {
                        let mut x = q.x - mid;
                        let mut y = q.y + lift;
                        if flip_h {
                            x = -x;
                        }
                        if flip_v {
                            y = 2.0 * lift + h - y;
                        }
                        at + tangent * x + normal * y
                    };
                    for c in &gl.contours {
                        out.push(c.iter().map(|s| s.map(&place)).collect());
                    }
                }
            }
        }
        out
    }

    /// Turns a text into ordinary curves: lines and control point splines
    /// (each Bézier of the outline exactly), joined at shared points. The
    /// text and its frame are removed. Returns the new curves.
    pub fn explode_text(&mut self, id: TextId) -> Vec<EntityId> {
        let contours = self.text_segments(id);
        let Some(t) = self.texts.shift_remove(&id) else {
            return Vec::new();
        };
        let mut made = Vec::new();
        for c in contours {
            let Some(first) = c.first() else {
                continue;
            };
            let start_at = match first {
                Seg::Line(a, _) => *a,
                Seg::Bezier(p) => p[0],
            };
            let start = self.add_point(start_at);
            let mut prev = start;
            for (i, s) in c.iter().enumerate() {
                let last = i + 1 == c.len();
                let end_at = match s {
                    Seg::Line(_, b) => *b,
                    Seg::Bezier(p) => p[p.len() - 1],
                };
                let end = if last && end_at.distance(start_at) <= 1e-9 {
                    start
                } else {
                    self.add_point(end_at)
                };
                let e = match s {
                    Seg::Line(..) => self.add_line_between(prev, end),
                    Seg::Bezier(p) => {
                        let mut pts = vec![prev];
                        for q in &p[1..p.len() - 1] {
                            pts.push(self.add_point(*q));
                        }
                        pts.push(end);
                        self.add_spline_on(pts, false, false)
                    }
                };
                made.push(e);
                prev = end;
            }
        }
        if let TextPlacement::Frame { lines, .. } = t.placement {
            for l in lines {
                self.remove_entity(l);
            }
        }
        made
    }
}

/// A curve by arc length: points and tangents at a distance along it.
struct ArcLength {
    pts: Vec<Point2>,
    cum: Vec<f64>,
}

impl ArcLength {
    fn new(g: &CurveGeom) -> Self {
        let n = 512;
        let mut pts: Vec<Point2> = (0..=n)
            .map(|i| g.curve.eval(g.interval.lerp(i as f64 / n as f64)))
            .collect();
        // Text reads left to right: a path drawn the other way is followed
        // from its far end (an arc over the top carries the text on its
        // outside either way).
        if let (Some(a), Some(b)) = (pts.first(), pts.last())
            && b.x - a.x < -1e-9
        {
            pts.reverse();
        }
        let mut cum = vec![0.0];
        for w in pts.windows(2) {
            let last = *cum.last().unwrap_or(&0.0);
            cum.push(last + w[0].distance(w[1]));
        }
        Self { pts, cum }
    }

    fn length(&self) -> f64 {
        *self.cum.last().unwrap_or(&0.0)
    }

    /// The point at distance `s` (extended along the end tangents beyond
    /// the ends) and the unit tangent there.
    fn at(&self, s: f64) -> (Point2, Vec2) {
        let n = self.pts.len();
        if n < 2 {
            return (self.pts.first().copied().unwrap_or(Vec2::ZERO), Vec2::X);
        }
        let i = match self.cum.binary_search_by(|c| c.total_cmp(&s)) {
            Ok(i) => i.min(n - 2),
            Err(i) => i.saturating_sub(1).min(n - 2),
        };
        let (a, b) = (self.pts[i], self.pts[i + 1]);
        let seg = self.cum[i + 1] - self.cum[i];
        let t = (b - a).try_normalize().unwrap_or(Vec2::X);
        let f = if seg > 0.0 {
            (s - self.cum[i]) / seg
        } else {
            0.0
        };
        (
            a + (b - a) * f.clamp(0.0, 1.0) + t * (s - self.cum[i] - seg * f.clamp(0.0, 1.0)),
            t,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract_profiles;
    use cad_math::Tolerance;

    fn framed(content: &str, height: f64) -> (Sketch, TextId) {
        let mut sk = Sketch::new();
        let (corners, lines) = sk.add_text_frame(Vec2::new(0.0, 0.0), Vec2::new(60.0, 20.0));
        let id = sk.add_text(SketchText::new(
            content,
            height,
            TextPlacement::Frame { corners, lines },
        ));
        (sk, id)
    }

    fn bounds(loops: &[Vec<CurveGeom>]) -> (Vec2, Vec2) {
        let mut lo = Vec2::splat(f64::MAX);
        let mut hi = Vec2::splat(f64::MIN);
        for l in loops {
            for g in l {
                for i in 0..=8 {
                    let p = g.curve.eval(g.interval.lerp(i as f64 / 8.0));
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
        }
        (lo, hi)
    }

    #[test]
    fn capitals_are_as_tall_as_the_height_and_sit_at_the_top_of_the_frame() {
        let (sk, id) = framed("HE", 10.0);
        let loops = sk.text_loops(id);
        assert_eq!(loops.len(), 2, "H and E are one contour each");
        let (lo, hi) = bounds(&loops);
        assert!((hi.y - lo.y - 10.0).abs() < 0.05, "{lo:?} {hi:?}");
        assert!((hi.y - 20.0).abs() < 0.05, "top aligned: {hi:?}");
        assert!(lo.x >= -0.01 && lo.x < 2.0, "left aligned: {lo:?}");
        // Every contour is closed.
        for l in &loops {
            let a = l[0].curve.eval(l[0].interval.t0);
            let z = l[l.len() - 1].curve.eval(l[l.len() - 1].interval.t1);
            assert!(a.distance(z) < 1e-9);
        }
    }

    #[test]
    fn glyph_regions_are_profiles_and_holes_stay_holes() {
        let (sk, _) = framed("OI", 10.0);
        let profiles = extract_profiles(&sk, &Tolerance::default());
        // The O's ring, its counter (a closed region too, as inside
        // concentric circles) and the I.
        assert_eq!(profiles.len(), 3, "{}", profiles.len());
        assert_eq!(profiles.iter().filter(|p| !p.holes.is_empty()).count(), 1);
        for p in &profiles {
            for s in &p.outer {
                assert!(text_of_tag(s.entity.0).is_some());
            }
        }
    }

    #[test]
    fn the_text_follows_its_frame() {
        let (mut sk, id) = framed("A", 10.0);
        let (lo, _) = bounds(&sk.text_loops(id));
        let TextPlacement::Frame { corners, .. } = sk.texts[&id].placement.clone() else {
            unreachable!()
        };
        for c in corners {
            let p = sk.point(c).unwrap();
            sk.set_point(c, p + Vec2::new(100.0, 50.0));
        }
        let (lo2, _) = bounds(&sk.text_loops(id));
        assert!((lo2 - lo - Vec2::new(100.0, 50.0)).length() < 1e-9);
    }

    #[test]
    fn alignment_spacing_and_flips() {
        let (mut sk, id) = framed("II", 10.0);
        let (lo, hi) = bounds(&sk.text_loops(id));
        sk.texts.get_mut(&id).unwrap().align = HAlign::Right;
        let (_, hi_r) = bounds(&sk.text_loops(id));
        assert!(hi_r.x > 55.0 && hi_r.x <= 60.0 + 1e-9, "{hi_r:?}");
        sk.texts.get_mut(&id).unwrap().align = HAlign::Left;
        sk.texts.get_mut(&id).unwrap().spacing = 100.0;
        let (_, hi_s) = bounds(&sk.text_loops(id));
        assert!(hi_s.x > hi.x + 1.0, "wider with spacing");
        sk.texts.get_mut(&id).unwrap().spacing = 0.0;
        sk.texts.get_mut(&id).unwrap().flip_h = true;
        let (lo_f, hi_f) = bounds(&sk.text_loops(id));
        assert!((hi_f.x - (60.0 - lo.x)).abs() < 1e-6 && (lo_f.x - (60.0 - hi.x)).abs() < 1e-6);
    }

    #[test]
    fn text_on_a_path_follows_the_path() {
        let mut sk = Sketch::new();
        let c = sk.add_point(Vec2::ZERO);
        let a = sk.add_point(Vec2::new(30.0, 0.0));
        let b = sk.add_point(Vec2::new(-30.0, 0.0));
        let arc = sk.add_arc_on(c, a, b);
        let id = sk.add_text(SketchText::new(
            "ABC",
            5.0,
            TextPlacement::Path {
                curve: arc,
                above: true,
                fit: false,
            },
        ));
        let radial = |sk: &Sketch| {
            let loops = sk.text_loops(id);
            let mut r = (f64::MAX, f64::MIN);
            for l in &loops {
                for g in l {
                    let d = g.curve.eval(g.interval.t0).length();
                    r = (r.0.min(d), r.1.max(d));
                }
            }
            r
        };
        // Above the arc: outside the circle, within the cap height.
        let (r0, r1) = radial(&sk);
        assert!(r0 > 29.5 && r1 < 35.5, "{r0} {r1}");
        // A larger arc carries the text out with it.
        sk.set_point(a, Vec2::new(50.0, 0.0));
        sk.set_point(b, Vec2::new(-50.0, 0.0));
        let (r0, r1) = radial(&sk);
        assert!(r0 > 49.5 && r1 < 55.5, "{r0} {r1}");
        // Below: inside.
        if let TextPlacement::Path { above, .. } = &mut sk.texts.get_mut(&id).unwrap().placement {
            *above = false;
        }
        let (r0, r1) = radial(&sk);
        assert!(r0 > 44.5 && r1 < 50.5, "{r0} {r1}");
        // Deleting the path deletes the text.
        sk.remove_entity(arc);
        assert!(sk.texts.is_empty());
    }

    fn total_area(sk: &Sketch) -> f64 {
        extract_profiles(sk, &Tolerance::default())
            .iter()
            .map(|p| p.area)
            .sum()
    }

    #[test]
    fn bold_grows_every_glyph_and_keeps_closed_profiles() {
        let (mut sk, id) = framed("OIE", 10.0);
        let regular_loops = sk.text_loops(id);
        let (lo, hi) = bounds(&regular_loops);
        let regular_area = total_area(&sk);
        let regular_profiles = extract_profiles(&sk, &Tolerance::default()).len();
        sk.texts.get_mut(&id).unwrap().bold = true;
        let loops = sk.text_loops(id);
        assert_eq!(loops.len(), regular_loops.len());
        // Every contour is still a closed loop of connected curves.
        for l in &loops {
            for w in l.windows(2) {
                let end = w[0].curve.eval(w[0].interval.t1);
                let start = w[1].curve.eval(w[1].interval.t0);
                assert!(end.distance(start) < 1e-9, "{end:?} {start:?}");
            }
            let a = l[0].curve.eval(l[0].interval.t0);
            let z = l[l.len() - 1].curve.eval(l[l.len() - 1].interval.t1);
            assert!(a.distance(z) < 1e-9);
        }
        // Thicker, taller by twice the growth, the left edge where it was.
        let grow = BOLD_RATIO * 10.0;
        let (blo, bhi) = bounds(&loops);
        assert!((blo.x - lo.x).abs() < 0.01, "{blo:?} {lo:?}");
        assert!((bhi.y - hi.y - grow).abs() < 0.05, "{bhi:?} {hi:?}");
        assert!((hi.y - lo.y + 2.0 * grow - (bhi.y - blo.y)).abs() < 0.05);
        let bold_area = total_area(&sk);
        assert!(bold_area > regular_area * 1.1, "{bold_area} {regular_area}");
        // Same regions: the O is still a ring around a counter.
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(profiles.len(), regular_profiles);
        assert_eq!(profiles.iter().filter(|p| !p.holes.is_empty()).count(), 1);
        // Off again: the regular outlines, exactly.
        sk.texts.get_mut(&id).unwrap().bold = false;
        assert_eq!(bounds(&sk.text_loops(id)), (lo, hi));
        assert!((total_area(&sk) - regular_area).abs() < 1e-9);
    }

    #[test]
    fn bold_stems_are_thicker_and_the_advance_widens() {
        let (mut sk, id) = framed("II", 10.0);
        let width = |sk: &Sketch| {
            let (lo, hi) = bounds(&sk.text_loops(id));
            hi.x - lo.x
        };
        let regular = width(&sk);
        sk.texts.get_mut(&id).unwrap().bold = true;
        let bold = width(&sk);
        // Two stems: both thicker, and the second one pushed right by the
        // wider advance of the first.
        let grow = BOLD_RATIO * 10.0;
        assert!(
            (bold - regular - 4.0 * grow).abs() < 0.05,
            "{bold} {regular}"
        );
        // Bold is deterministic.
        assert_eq!(bounds(&sk.text_loops(id)), bounds(&sk.text_loops(id)));
    }

    #[test]
    fn bold_italic_and_flips_compose() {
        let (mut sk, id) = framed("AB", 10.0);
        {
            let t = sk.texts.get_mut(&id).unwrap();
            t.bold = true;
            t.italic = true;
            t.flip_h = true;
        }
        assert!(!sk.text_loops(id).is_empty());
        assert!(total_area(&sk) > 0.0);
    }

    struct Alias;
    impl FontProvider for Alias {
        fn families(&self) -> Vec<String> {
            vec!["Kernel Test Alias".into()]
        }
        fn load(&self, family: &str) -> Option<(Arc<[u8]>, u32)> {
            family
                .eq_ignore_ascii_case("kernel test alias")
                .then(|| (Arc::from(epaint_default_fonts::HACK_REGULAR), 0))
        }
    }

    #[test]
    fn a_provider_supplies_system_fonts_and_a_missing_one_falls_back() {
        add_font_provider(Arc::new(Alias));
        assert!(font_families().iter().any(|f| f == "Kernel Test Alias"));
        assert_eq!(
            TextFont::from_name("kernel TEST alias"),
            Some(TextFont::System("Kernel Test Alias".into()))
        );
        let (mut sk, id) = framed("Hello", 10.0);
        let sans = bounds(&sk.text_loops(id));
        sk.texts.get_mut(&id).unwrap().font = TextFont::Mono;
        let mono = bounds(&sk.text_loops(id));
        assert_ne!(sans, mono);
        // The provider's font is Hack: the same outlines as Mono.
        sk.texts.get_mut(&id).unwrap().font = TextFont::System("Kernel Test Alias".into());
        assert!(sk.texts[&id].font.is_available());
        assert_eq!(bounds(&sk.text_loops(id)), mono);
        // A font nobody has: Ubuntu Light, and the name is kept.
        let missing = TextFont::from_name_or_missing("No Such Font 12345");
        assert_eq!(missing, TextFont::System("No Such Font 12345".into()));
        assert!(!missing.is_available());
        sk.texts.get_mut(&id).unwrap().font = missing;
        assert_eq!(bounds(&sk.text_loops(id)), sans);
        assert_eq!(sk.texts[&id].font.name(), "No Such Font 12345");
    }

    #[test]
    fn fonts_and_the_bold_flag_read_files_written_before_them() {
        assert_eq!(
            serde_json::from_str::<TextFont>("\"Mono\"").unwrap(),
            TextFont::Mono
        );
        let sys = TextFont::System("Arial".into());
        let json = serde_json::to_string(&sys).unwrap();
        assert_eq!(serde_json::from_str::<TextFont>(&json).unwrap(), sys);
        let (sk, id) = framed("A", 5.0);
        let mut v = serde_json::to_value(&sk.texts[&id]).unwrap();
        v.as_object_mut().unwrap().remove("bold");
        let t: SketchText = serde_json::from_value(v).unwrap();
        assert!(!t.bold);
    }

    #[test]
    fn a_text_is_hit_inside_its_glyphs_and_on_their_outlines_only() {
        let (sk, id) = framed("OI", 10.0);
        let loops = sk.text_loops(id);
        let (lo, hi) = bounds(&loops);
        // The O is the first glyph: its middle is the counter.
        let o_mid = Vec2::new(lo.x + 3.0, (lo.y + hi.y) / 2.0);
        assert!(!sk.text_hit(id, o_mid, 0.05), "a counter is not the text");
        assert!(sk.text_hit(id, o_mid, 5.0), "but near the outline it is");
        // On the ring of the O.
        let ring = Vec2::new(lo.x + 0.5, (lo.y + hi.y) / 2.0);
        assert!(sk.text_hit(id, ring, 0.05));
        // Inside the I's stem (the last glyph), far from everything else.
        let i_mid = Vec2::new(hi.x - 0.9, (lo.y + hi.y) / 2.0);
        assert!(sk.text_hit(id, i_mid, 0.0));
        assert!(!sk.text_hit(id, Vec2::new(50.0, 2.0), 0.5));
        assert!(!sk.text_hit(TextId(99), i_mid, 1.0));
    }

    fn frame_lines(sk: &Sketch, id: TextId) -> Vec<EntityId> {
        match &sk.texts[&id].placement {
            TextPlacement::Frame { lines, .. } => lines.to_vec(),
            TextPlacement::Path { .. } => unreachable!(),
        }
    }

    #[test]
    fn a_text_is_copied_with_its_whole_frame_and_not_without() {
        use crate::modify::{Fragment, Motion, MoveOptions, move_copy};
        let tol = Tolerance::default();
        let (mut sk, id) = framed("AB", 10.0);
        let lines = frame_lines(&sk, id);
        let (lo, _) = bounds(&sk.text_loops(id));
        // Cut and paste: the fragment holds the text, bound to its own frame.
        let frag = Fragment::copy_from(&sk, &lines, &tol).unwrap();
        assert_eq!(frag.sketch.texts.len(), 1);
        assert_eq!(frag.text_sources, vec![(TextId(0), id)]);
        assert_eq!(frag.counts().texts, 1);
        let mut target = sk.clone();
        let r = frag
            .paste_into(&mut target, Vec2::new(0.0, 40.0), &tol)
            .unwrap();
        assert_eq!(target.texts.len(), 2);
        let (from, copy) = r.report.copied_texts[0];
        assert_eq!(from, TextId(0));
        assert_eq!(target.texts[&copy].content, "AB");
        let (lo2, _) = bounds(&target.text_loops(copy));
        assert!((lo2 - lo - Vec2::new(0.0, 40.0)).length() < 1e-9);
        // The copy's frame is its own: moving the original's frame leaves it.
        assert!(target.text_of_frame(frame_lines(&target, copy)[0]) == Some(copy));
        // Move/Copy with Create Copy.
        let opts = MoveOptions {
            motion: Motion::Translate(Vec2::new(70.0, 0.0)),
            copy: true,
        };
        let res = move_copy(&mut sk, &lines, &opts, &tol).unwrap();
        assert_eq!(sk.texts.len(), 2);
        assert_eq!(res.report.copied_texts.len(), 1);
        let new = res.report.copied_texts[0].1;
        let (lo3, _) = bounds(&sk.text_loops(new));
        assert!((lo3 - lo - Vec2::new(70.0, 0.0)).length() < 1e-9);
        // A frame that is only partly copied carries no text.
        let before = sk.texts.len();
        let res = move_copy(&mut sk, &lines[..3], &opts, &tol).unwrap();
        assert_eq!(sk.texts.len(), before);
        assert!(res.report.copied_texts.is_empty());
        // Nor does a fragment of a single line.
        assert!(
            Fragment::copy_from(&sk, &lines[..1], &tol)
                .unwrap()
                .sketch
                .texts
                .is_empty()
        );
    }

    #[test]
    fn mirror_and_patterns_copy_the_text_and_a_path_text_goes_with_its_path() {
        use crate::modify::{CircularPattern, mirror, pattern_circular};
        let tol = Tolerance::default();
        let (mut sk, id) = framed("AB", 10.0);
        let lines = frame_lines(&sk, id);
        let axis = {
            let a = sk.add_point(Vec2::new(-10.0, -5.0));
            let b = sk.add_point(Vec2::new(-10.0, 30.0));
            sk.add_line_between(a, b)
        };
        let r = mirror(&mut sk, &lines, axis, &tol).unwrap();
        assert_eq!(r.report.copied_texts.len(), 1);
        assert_eq!(sk.texts.len(), 2);
        // The mirrored text is the mirror image: it lies left of the axis.
        let (lo, hi) = bounds(&sk.text_loops(r.report.copied_texts[0].1));
        assert!(hi.x < -10.0 && lo.x < hi.x, "{lo:?} {hi:?}");
        let pat = CircularPattern {
            center: Vec2::new(30.0, -40.0),
            count: 3,
            angle: 180f64.to_radians(),
            center_point: None,
            symmetric: false,
        };
        let r = pattern_circular(&mut sk, &lines, &pat, &tol).unwrap();
        assert_eq!(r.report.copied_texts.len(), 2);
        assert_eq!(sk.texts.len(), 4);
        // Text on a path: the path's copy carries the text.
        let mut sk = Sketch::new();
        let c = sk.add_point(Vec2::ZERO);
        let a = sk.add_point(Vec2::new(30.0, 0.0));
        let b = sk.add_point(Vec2::new(-30.0, 0.0));
        let arc = sk.add_arc_on(c, a, b);
        let id = sk.add_text(SketchText::new(
            "ABC",
            5.0,
            TextPlacement::Path {
                curve: arc,
                above: true,
                fit: false,
            },
        ));
        let frag = crate::modify::Fragment::copy_from(&sk, &[arc], &tol).unwrap();
        assert_eq!(frag.sketch.texts.len(), 1);
        let mut other = Sketch::new();
        let r = frag
            .paste_into(&mut other, Vec2::new(100.0, 0.0), &tol)
            .unwrap();
        assert_eq!(other.texts.len(), 1);
        let new = r.report.copied_texts[0].1;
        let TextPlacement::Path { curve, .. } = &other.texts[&new].placement else {
            unreachable!()
        };
        assert!(other.is_curve(*curve));
        assert_eq!(sk.texts[&id].content, other.texts[&new].content);
        // Deleting the copy's path deletes the copy and not the original.
        other.remove_entity(*curve);
        assert!(other.texts.is_empty() && sk.texts.len() == 1);
    }

    #[test]
    fn exploding_a_text_leaves_the_same_profiles_as_curves() {
        let (mut sk, id) = framed("OI", 10.0);
        let before = extract_profiles(&sk, &Tolerance::default());
        let area: f64 = before.iter().map(|p| p.area).sum();
        let made = sk.explode_text(id);
        assert!(!made.is_empty());
        assert!(sk.texts.is_empty());
        let after = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(after.len(), before.len());
        let area2: f64 = after.iter().map(|p| p.area).sum();
        assert!((area - area2).abs() / area < 1e-6, "{area} {area2}");
        // The frame went with the text.
        assert!(sk.curves().all(|c| !sk.is_construction(c)));
    }
}
