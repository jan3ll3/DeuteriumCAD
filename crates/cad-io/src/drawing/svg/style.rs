//! Styling: presentation attributes, `style="..."`, `<style>` sheets with
//! simple selectors, inheritance and colours. Only what decides whether a
//! shape is drawn, filled or stroked (and its colour) is kept.

use super::super::{FillRule, Style};
use roxmltree::Node;

/// A paint (`fill`, `stroke`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Paint {
    /// `none`, `transparent`.
    None,
    /// A colour.
    Color([u8; 3]),
    /// `currentColor`: the `color` property.
    CurrentColor,
    /// A gradient or pattern (`url(#...)`) without a fallback colour.
    Server,
}

/// A declared value: `inherit` or a value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Val<T> {
    Inherit,
    Set(T),
}

/// The properties an element declares (attributes, matching CSS rules and
/// its `style` attribute merged); `None` means not declared.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Decl {
    pub(super) fill: Option<Val<Paint>>,
    pub(super) stroke: Option<Val<Paint>>,
    pub(super) fill_rule: Option<Val<FillRule>>,
    pub(super) visible: Option<Val<bool>>,
    pub(super) color: Option<Val<[u8; 3]>>,
    pub(super) fill_opacity: Option<Val<f64>>,
    pub(super) stroke_opacity: Option<Val<f64>>,
    pub(super) stroke_width: Option<Val<f64>>,
    /// `display: none` (`Some(false)` for any other display value).
    pub(super) display_none: Option<bool>,
    /// `opacity` (not inherited; 0 hides the element and its children).
    pub(super) opacity: Option<f64>,
    /// `clip-path` or `mask` set to something other than `none`.
    pub(super) clipped: Option<bool>,
}

impl Decl {
    /// `other`'s declarations override this one's.
    pub(super) fn merge(&mut self, o: &Decl) {
        fn m<T: Copy>(a: &mut Option<T>, b: Option<T>) {
            if b.is_some() {
                *a = b;
            }
        }
        m(&mut self.fill, o.fill);
        m(&mut self.stroke, o.stroke);
        m(&mut self.fill_rule, o.fill_rule);
        m(&mut self.visible, o.visible);
        m(&mut self.color, o.color);
        m(&mut self.fill_opacity, o.fill_opacity);
        m(&mut self.stroke_opacity, o.stroke_opacity);
        m(&mut self.stroke_width, o.stroke_width);
        m(&mut self.display_none, o.display_none);
        m(&mut self.opacity, o.opacity);
        m(&mut self.clipped, o.clipped);
    }

    /// Sets property `name` from its CSS text; unknown properties and
    /// invalid values are ignored (as CSS does).
    pub(super) fn set(&mut self, name: &str, value: &str) {
        let value = value.trim();
        let value = value
            .strip_suffix("!important")
            .map(str::trim_end)
            .unwrap_or(value);
        let inherit = value.eq_ignore_ascii_case("inherit");
        match name.trim() {
            "fill" => self.fill = paint(value),
            "stroke" => self.stroke = paint(value),
            "fill-rule" => {
                self.fill_rule = match value {
                    _ if inherit => Some(Val::Inherit),
                    "evenodd" => Some(Val::Set(FillRule::EvenOdd)),
                    "nonzero" => Some(Val::Set(FillRule::NonZero)),
                    _ => self.fill_rule,
                }
            }
            "visibility" => {
                self.visible = match value {
                    _ if inherit => Some(Val::Inherit),
                    "visible" => Some(Val::Set(true)),
                    "hidden" | "collapse" => Some(Val::Set(false)),
                    _ => self.visible,
                }
            }
            "display" => {
                if !inherit && !value.is_empty() {
                    self.display_none = Some(value == "none");
                }
            }
            "color" => {
                if inherit {
                    self.color = Some(Val::Inherit);
                } else if let Some(c) = parse_color(value) {
                    self.color = Some(Val::Set(c));
                }
            }
            "opacity" => {
                if let Some(v) = opacity(value) {
                    self.opacity = Some(v);
                }
            }
            "fill-opacity" => {
                if inherit {
                    self.fill_opacity = Some(Val::Inherit);
                } else if let Some(v) = opacity(value) {
                    self.fill_opacity = Some(Val::Set(v));
                }
            }
            "stroke-opacity" => {
                if inherit {
                    self.stroke_opacity = Some(Val::Inherit);
                } else if let Some(v) = opacity(value) {
                    self.stroke_opacity = Some(Val::Set(v));
                }
            }
            "stroke-width" => {
                if inherit {
                    self.stroke_width = Some(Val::Inherit);
                } else if let Some(v) = leading_number(value)
                    && v >= 0.0
                {
                    self.stroke_width = Some(Val::Set(v));
                }
            }
            "clip-path" | "mask" if !inherit && !value.is_empty() => {
                self.clipped = Some(value != "none");
            }
            _ => {}
        }
    }
}

/// Calls `f(name, value)` for every `name: value` of a declaration block.
pub(super) fn for_each_decl(block: &str, mut f: impl FnMut(&str, &str)) {
    for d in block.split(';') {
        if let Some((n, v)) = d.split_once(':') {
            let n = n.trim();
            if !n.is_empty() {
                f(n, v);
            }
        }
    }
}

fn leading_number(s: &str) -> Option<f64> {
    let s = s.trim();
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(s.len());
    // `1em`: try shorter prefixes when the `e` belongs to a unit.
    let mut end = end;
    while end > 0 {
        if let Ok(v) = s[..end].parse::<f64>() {
            return v.is_finite().then_some(v);
        }
        end -= 1;
    }
    None
}

fn opacity(s: &str) -> Option<f64> {
    let s = s.trim();
    let (num, pct) = match s.strip_suffix('%') {
        Some(n) => (n, true),
        None => (s, false),
    };
    let v: f64 = num.trim().parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some(if pct { v / 100.0 } else { v }.clamp(0.0, 1.0))
}

fn paint(s: &str) -> Option<Val<Paint>> {
    let lower = s.to_ascii_lowercase();
    Some(match lower.as_str() {
        "inherit" => Val::Inherit,
        "none" | "transparent" => Val::Set(Paint::None),
        "currentcolor" => Val::Set(Paint::CurrentColor),
        "context-fill" | "context-stroke" => Val::Set(Paint::Server),
        _ if lower.starts_with("url(") => {
            let fallback = lower.find(')').map(|i| lower[i + 1..].trim()).unwrap_or("");
            match fallback {
                "" => Val::Set(Paint::Server),
                "none" => Val::Set(Paint::None),
                f => Val::Set(parse_color(f).map_or(Paint::Server, Paint::Color)),
            }
        }
        _ => Val::Set(Paint::Color(parse_color(&lower)?)),
    })
}

/// A CSS colour: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`/`rgba()`
/// (numbers or percentages), `hsl()`/`hsla()`, or a named colour.
pub(super) fn parse_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        let b = hex.as_bytes();
        return match b.len() {
            3 | 4 => {
                let mut out = [0u8; 3];
                for i in 0..3 {
                    out[i] = digit(b[i])? * 17;
                }
                Some(out)
            }
            6 | 8 => {
                let mut out = [0u8; 3];
                for i in 0..3 {
                    out[i] = digit(b[2 * i])? * 16 + digit(b[2 * i + 1])?;
                }
                Some(out)
            }
            _ => None,
        };
    }
    if let Some(args) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<&str> = args
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() < 3 {
            return None;
        }
        let mut out = [0u8; 3];
        for i in 0..3 {
            let p = parts[i];
            let v = match p.strip_suffix('%') {
                Some(n) => n.parse::<f64>().ok()? * 255.0 / 100.0,
                None => p.parse::<f64>().ok()?,
            };
            if !v.is_finite() {
                return None;
            }
            out[i] = v.round().clamp(0.0, 255.0) as u8;
        }
        return Some(out);
    }
    if let Some(args) = s
        .strip_prefix("hsla(")
        .or_else(|| s.strip_prefix("hsl("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<&str> = args
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() < 3 {
            return None;
        }
        let h = parts[0].trim_end_matches("deg").parse::<f64>().ok()?;
        let sat = parts[1].trim_end_matches('%').parse::<f64>().ok()? / 100.0;
        let l = parts[2].trim_end_matches('%').parse::<f64>().ok()? / 100.0;
        if !(h.is_finite() && sat.is_finite() && l.is_finite()) {
            return None;
        }
        let (sat, l) = (sat.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
        let c = (1.0 - (2.0 * l - 1.0).abs()) * sat;
        let hp = h.rem_euclid(360.0) / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, b) = match hp as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        let to = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        return Some([to(r), to(g), to(b)]);
    }
    NAMED
        .iter()
        .find(|(n, _)| *n == s)
        .map(|(_, c)| [(c >> 16) as u8, (c >> 8) as u8, *c as u8])
}

const NAMED: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("silver", 0xc0c0c0),
    ("gray", 0x808080),
    ("grey", 0x808080),
    ("white", 0xffffff),
    ("maroon", 0x800000),
    ("red", 0xff0000),
    ("purple", 0x800080),
    ("fuchsia", 0xff00ff),
    ("magenta", 0xff00ff),
    ("green", 0x008000),
    ("lime", 0x00ff00),
    ("olive", 0x808000),
    ("yellow", 0xffff00),
    ("navy", 0x000080),
    ("blue", 0x0000ff),
    ("teal", 0x008080),
    ("aqua", 0x00ffff),
    ("cyan", 0x00ffff),
    ("orange", 0xffa500),
    ("brown", 0xa52a2a),
    ("pink", 0xffc0cb),
    ("gold", 0xffd700),
    ("darkgray", 0xa9a9a9),
    ("darkgrey", 0xa9a9a9),
    ("lightgray", 0xd3d3d3),
    ("lightgrey", 0xd3d3d3),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("darkred", 0x8b0000),
    ("darkgreen", 0x006400),
    ("darkblue", 0x00008b),
    ("lightblue", 0xadd8e6),
    ("steelblue", 0x4682b4),
    ("violet", 0xee82ee),
    ("indigo", 0x4b0082),
    ("tomato", 0xff6347),
    ("crimson", 0xdc143c),
    ("skyblue", 0x87ceeb),
    ("tan", 0xd2b48c),
    ("beige", 0xf5f5dc),
    ("khaki", 0xf0e68c),
    ("coral", 0xff7f50),
    ("salmon", 0xfa8072),
    ("turquoise", 0x40e0d0),
    ("whitesmoke", 0xf5f5f5),
    ("gainsboro", 0xdcdcdc),
];

/// The inherited, resolved style of an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Computed {
    pub(super) fill: Paint,
    pub(super) stroke: Paint,
    pub(super) fill_rule: FillRule,
    pub(super) visible: bool,
    pub(super) color: [u8; 3],
    pub(super) fill_opacity: f64,
    pub(super) stroke_opacity: f64,
    pub(super) stroke_width: f64,
}

impl Default for Computed {
    fn default() -> Self {
        Computed {
            fill: Paint::Color([0, 0, 0]),
            stroke: Paint::None,
            fill_rule: FillRule::NonZero,
            visible: true,
            color: [0, 0, 0],
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            stroke_width: 1.0,
        }
    }
}

impl Computed {
    /// A child's style: `d` over what it inherits from `self`.
    pub(super) fn child(&self, d: &Decl) -> Computed {
        fn pick<T: Copy>(parent: T, v: Option<Val<T>>) -> T {
            match v {
                Some(Val::Set(x)) => x,
                _ => parent,
            }
        }
        Computed {
            fill: pick(self.fill, d.fill),
            stroke: pick(self.stroke, d.stroke),
            fill_rule: pick(self.fill_rule, d.fill_rule),
            visible: pick(self.visible, d.visible),
            color: pick(self.color, d.color),
            fill_opacity: pick(self.fill_opacity, d.fill_opacity),
            stroke_opacity: pick(self.stroke_opacity, d.stroke_opacity),
            stroke_width: pick(self.stroke_width, d.stroke_width),
        }
    }

    fn resolve(&self, p: Paint) -> Option<Option<[u8; 3]>> {
        match p {
            Paint::None => None,
            Paint::Color(c) => Some(Some(c)),
            Paint::CurrentColor => Some(Some(self.color)),
            Paint::Server => Some(None),
        }
    }

    /// The drawing style.
    pub(super) fn style(&self) -> Style {
        let fill = self.resolve(self.fill).filter(|_| self.fill_opacity > 0.0);
        let stroke = self
            .resolve(self.stroke)
            .filter(|_| self.stroke_opacity > 0.0 && self.stroke_width > 0.0);
        Style {
            fill: fill.map(|_| self.fill_rule),
            stroke: stroke.is_some(),
            color: fill.flatten().or(stroke.flatten()),
        }
    }
}

// ---------------------------------------------------------------------
// Style sheets
// ---------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Comb {
    Descendant,
    Child,
}

#[derive(Clone, Debug)]
struct Selector {
    /// Left to right.
    parts: Vec<Compound>,
    /// `combs[i]` sits between `parts[i]` and `parts[i + 1]`.
    combs: Vec<Comb>,
}

#[derive(Clone, Debug)]
struct Rule {
    sel: Selector,
    specificity: (u32, u32, u32),
    order: usize,
    decl: Decl,
}

/// The rules of the document's `<style>` elements.
#[derive(Clone, Debug, Default)]
pub(super) struct Stylesheet {
    rules: Vec<Rule>,
    /// Selectors that were skipped (attribute selectors, pseudo-classes,
    /// sibling combinators) and at-rules.
    pub(super) unsupported: Vec<String>,
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        match rest[i + 2..].find("*/") {
            Some(j) => rest = &rest[i + 2 + j + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The end of the block opened just before `s` (the index of its `}`).
fn block_end(s: &str) -> usize {
    let mut depth = 1usize;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    s.len()
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

fn parse_selector(s: &str) -> Option<Selector> {
    let mut parts = vec![Compound::default()];
    let mut combs = Vec::new();
    let mut started = false;
    let mut pending: Option<Comb> = None;
    let chars: Vec<char> = s.trim().chars().collect();
    let mut i = 0;
    let read_ident = |i: &mut usize| -> Option<String> {
        let st = *i;
        while *i < chars.len() && ident_char(chars[*i]) {
            *i += 1;
        }
        (*i > st).then(|| chars[st..*i].iter().collect())
    };
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == '>' {
            if c == '>' {
                pending = Some(Comb::Child);
            } else if pending.is_none() {
                pending = Some(Comb::Descendant);
            }
            i += 1;
            continue;
        }
        if let Some(comb) = pending.take()
            && started
        {
            combs.push(comb);
            parts.push(Compound::default());
        }
        let cur = parts.last_mut()?;
        match c {
            '*' => i += 1,
            '.' => {
                i += 1;
                cur.classes.push(read_ident(&mut i)?);
            }
            '#' => {
                i += 1;
                cur.id = Some(read_ident(&mut i)?);
            }
            c if ident_char(c) => cur.tag = Some(read_ident(&mut i)?),
            _ => return None,
        }
        started = true;
    }
    if !started || pending == Some(Comb::Child) {
        return None;
    }
    Some(Selector { parts, combs })
}

fn compound_matches(c: &Compound, node: Node) -> bool {
    if let Some(t) = &c.tag
        && node.tag_name().name() != t
    {
        return false;
    }
    if let Some(id) = &c.id
        && node.attribute("id") != Some(id.as_str())
    {
        return false;
    }
    if !c.classes.is_empty() {
        let Some(class) = node.attribute("class") else {
            return false;
        };
        if !c
            .classes
            .iter()
            .all(|k| class.split_ascii_whitespace().any(|x| x == k))
        {
            return false;
        }
    }
    true
}

fn matches_at(sel: &Selector, idx: usize, node: Node) -> bool {
    if !compound_matches(&sel.parts[idx], node) {
        return false;
    }
    if idx == 0 {
        return true;
    }
    match sel.combs[idx - 1] {
        Comb::Child => node
            .parent_element()
            .is_some_and(|p| matches_at(sel, idx - 1, p)),
        Comb::Descendant => {
            let mut a = node.parent_element();
            let mut steps = 0;
            while let Some(p) = a {
                if matches_at(sel, idx - 1, p) {
                    return true;
                }
                steps += 1;
                if steps > 256 {
                    return false;
                }
                a = p.parent_element();
            }
            false
        }
    }
}

impl Stylesheet {
    /// Adds the rules of a style sheet's text.
    pub(super) fn add(&mut self, css: &str) {
        let css = strip_comments(css);
        let mut rest = css.as_str();
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            if let Some(r) = rest
                .strip_prefix("<!--")
                .or_else(|| rest.strip_prefix("-->"))
            {
                rest = r;
                continue;
            }
            if rest.starts_with('@') {
                let semi = rest.find(';');
                let brace = rest.find('{');
                let name: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                if !matches!(name.as_str(), "@charset" | "@namespace" | "@font-face") {
                    self.unsupported.push(name);
                }
                match (semi, brace) {
                    (Some(s), Some(b)) if s < b => rest = &rest[s + 1..],
                    (Some(s), None) => rest = &rest[s + 1..],
                    (_, Some(b)) => {
                        let end = b + 1 + block_end(&rest[b + 1..]);
                        rest = rest.get(end + 1..).unwrap_or("");
                    }
                    (None, None) => break,
                }
                continue;
            }
            let Some(b) = rest.find('{') else { break };
            let selectors = &rest[..b];
            let end = b + 1 + block_end(&rest[b + 1..]);
            let body = &rest[b + 1..end.min(rest.len())];
            rest = rest.get(end + 1..).unwrap_or("");
            let mut decl = Decl::default();
            for_each_decl(body, |n, v| decl.set(n, v));
            if decl == Decl::default() {
                continue;
            }
            for sel in selectors.split(',') {
                let sel_text = sel.trim();
                if sel_text.is_empty() {
                    continue;
                }
                match parse_selector(sel_text) {
                    Some(sel) => {
                        let mut sp = (0, 0, 0);
                        for p in &sel.parts {
                            sp.0 += p.id.is_some() as u32;
                            sp.1 += p.classes.len() as u32;
                            sp.2 += p.tag.is_some() as u32;
                        }
                        let order = self.rules.len();
                        self.rules.push(Rule {
                            sel,
                            specificity: sp,
                            order,
                            decl,
                        });
                    }
                    None => self.unsupported.push(sel_text.to_string()),
                }
            }
        }
        self.rules.sort_by_key(|r| (r.specificity, r.order));
    }

    /// Is there any rule?
    pub(super) fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The declarations of every rule matching `node`, merged in cascade
    /// order (specificity, then source order).
    pub(super) fn matched(&self, node: Node) -> Option<Decl> {
        let mut out: Option<Decl> = None;
        for r in &self.rules {
            if matches_at(&r.sel, r.sel.parts.len() - 1, node) {
                out.get_or_insert_with(Decl::default).merge(&r.decl);
            }
        }
        out
    }
}
