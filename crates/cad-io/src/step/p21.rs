//! ISO 10303-21 (Part 21) physical file parser: tokenizes the exchange
//! structure and builds an entity table. Complex entity instances
//! (`( A(..) B(..) )`) are kept as lists of parts.
//!
//! Customer files run to millions of entities, so the table is compact:
//! type and enumeration names are interned (one shared [`Name`] per
//! spelling), aggregates are exact-size boxed slices, a [`Param`] is 24
//! bytes, numbers and names are read without allocating, entities live in
//! file order behind an id index, and every type keeps the list of its
//! entities so [`StepFile::of_type`] does not scan the file.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// An interned name: an entity or typed-value type, or an enumeration
/// value. Equal spellings in one file share one allocation.
pub type Name = Arc<str>;

/// A parameter value.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// `$` (unset).
    Null,
    /// `*` (derived).
    Derived,
    /// Integer or real.
    Number(f64),
    /// String.
    Str(Box<str>),
    /// Enumeration value without the dots (`.T.` → `T`).
    Enum(Name),
    /// Entity reference `#n`.
    Ref(u64),
    /// Aggregate.
    List(Box<[Param]>),
    /// Typed value such as `LENGTH_MEASURE(1.)`: the type and its
    /// arguments (boxed, so the common variants stay small).
    Typed(Box<(Name, Box<[Param]>)>),
}

impl Param {
    /// Numeric value (also unwraps typed numbers).
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Param::Number(v) => Some(*v),
            Param::Typed(t) if t.1.len() == 1 => t.1[0].as_f64(),
            _ => None,
        }
    }
    /// String value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Param::Str(s) => Some(s),
            Param::Typed(t) if t.1.len() == 1 => t.1[0].as_str(),
            _ => None,
        }
    }
    /// Reference value.
    pub fn as_ref(&self) -> Option<u64> {
        match self {
            Param::Ref(r) => Some(*r),
            _ => None,
        }
    }
    /// List value.
    pub fn as_list(&self) -> Option<&[Param]> {
        match self {
            Param::List(l) => Some(l),
            _ => None,
        }
    }
    /// Enumeration value.
    pub fn as_enum(&self) -> Option<&str> {
        match self {
            Param::Enum(e) => Some(e),
            _ => None,
        }
    }
    /// Boolean/logical value.
    pub fn as_bool(&self) -> Option<bool> {
        match self.as_enum() {
            Some("T") => Some(true),
            Some("F") => Some(false),
            _ => None,
        }
    }
    /// References in a list.
    pub fn ref_list(&self) -> Vec<u64> {
        self.as_list()
            .map(|l| l.iter().filter_map(Param::as_ref).collect())
            .unwrap_or_default()
    }
    /// Numbers in a list.
    pub fn num_list(&self) -> Vec<f64> {
        self.as_list()
            .map(|l| l.iter().filter_map(Param::as_f64).collect())
            .unwrap_or_default()
    }
}

/// An entity instance: one part for simple entities, several for complex
/// instances.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// Instance number.
    pub id: u64,
    /// The first part's type.
    kind: Name,
    /// The first part's arguments.
    args: Box<[Param]>,
    /// The parts after the first, for complex instances.
    rest: Box<[(Name, Box<[Param]>)]>,
}

impl Entity {
    fn new(id: u64, mut parts: Vec<(Name, Box<[Param]>)>) -> Self {
        if parts.is_empty() {
            return Self {
                id,
                kind: Name::from(""),
                args: Box::default(),
                rest: Box::default(),
            };
        }
        let rest = parts.split_off(1).into_boxed_slice();
        let (kind, args) = parts.pop().expect("one part");
        Self {
            id,
            kind,
            args,
            rest,
        }
    }
    /// Type of a simple entity (the first part's type).
    pub fn kind(&self) -> &str {
        &self.kind
    }
    /// `(type name, arguments)` parts in file order.
    pub fn parts(&self) -> impl Iterator<Item = (&str, &[Param])> {
        std::iter::once((&*self.kind, &*self.args))
            .chain(self.rest.iter().map(|(k, a)| (&**k, &**a)))
            .filter(|(k, _)| !k.is_empty())
    }
    /// Is the entity (or one of its parts) of the given type?
    pub fn is(&self, name: &str) -> bool {
        self.parts().any(|(k, _)| k == name)
    }
    /// Arguments of the part with the given type.
    pub fn part(&self, name: &str) -> Option<&[Param]> {
        self.parts().find(|(k, _)| *k == name).map(|(_, a)| a)
    }
    /// Arguments of a simple entity.
    pub fn args(&self) -> &[Param] {
        &self.args
    }
    /// Is this a complex instance?
    pub fn is_complex(&self) -> bool {
        !self.rest.is_empty()
    }
}

/// Instance number → position in [`StepFile::entities`].
#[derive(Clone, Debug)]
enum Index {
    /// Instance numbers are nearly contiguous (the usual case): a table.
    Dense(Vec<u32>),
    /// Sparse instance numbers.
    Sparse(HashMap<u64, u32>),
}

impl Default for Index {
    fn default() -> Self {
        Index::Dense(Vec::new())
    }
}

impl Index {
    const NONE: u32 = u32::MAX;

    fn get(&self, id: u64) -> Option<u32> {
        match self {
            Index::Dense(t) => t
                .get(usize::try_from(id).ok()?)
                .copied()
                .filter(|&p| p != Self::NONE),
            Index::Sparse(m) => m.get(&id).copied(),
        }
    }

    /// Builds the index; a repeated instance number keeps its last
    /// definition. Returns whether any number was repeated.
    fn build(entities: &[Entity]) -> (Self, bool) {
        let max = entities.iter().map(|e| e.id).max().unwrap_or(0);
        let mut repeated = false;
        if max <= 2 * entities.len() as u64 + 1024 {
            let mut t = vec![Self::NONE; max as usize + 1];
            for (pos, e) in entities.iter().enumerate() {
                let slot = &mut t[e.id as usize];
                repeated |= *slot != Self::NONE;
                *slot = pos as u32;
            }
            (Index::Dense(t), repeated)
        } else {
            let mut m = HashMap::with_capacity(entities.len());
            for (pos, e) in entities.iter().enumerate() {
                repeated |= m.insert(e.id, pos as u32).is_some();
            }
            (Index::Sparse(m), repeated)
        }
    }
}

/// A parsed file.
#[derive(Clone, Debug, Default)]
pub struct StepFile {
    /// Header entities (`FILE_DESCRIPTION`, `FILE_NAME`, `FILE_SCHEMA`).
    pub header: Vec<(Name, Box<[Param]>)>,
    /// Entities in file order.
    entities: Vec<Entity>,
    index: Index,
    /// Positions of the entities having a part of each type, in file order.
    by_type: HashMap<Name, Vec<u32>>,
}

impl StepFile {
    fn new(header: Vec<(Name, Box<[Param]>)>, mut entities: Vec<Entity>) -> Result<Self, String> {
        if entities.len() >= Index::NONE as usize {
            return Err("too many entities".into());
        }
        let (mut index, repeated) = Index::build(&entities);
        if repeated {
            // Keep the last definition of each instance number.
            let mut pos = 0u32;
            entities.retain(|e| {
                let keep = index.get(e.id) == Some(pos);
                pos += 1;
                keep
            });
            index = Index::build(&entities).0;
        }
        let mut by_type: HashMap<Name, Vec<u32>> = HashMap::new();
        for (pos, e) in entities.iter().enumerate() {
            let parts = std::iter::once(&e.kind).chain(e.rest.iter().map(|(k, _)| k));
            for k in parts {
                let list = by_type.entry(k.clone()).or_default();
                if list.last() != Some(&(pos as u32)) {
                    list.push(pos as u32);
                }
            }
        }
        Ok(Self {
            header,
            entities,
            index,
            by_type,
        })
    }

    /// Entity by id.
    pub fn get(&self, id: u64) -> Option<&Entity> {
        self.index.get(id).map(|p| &self.entities[p as usize])
    }
    /// All entities in file order.
    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }
    /// Number of entities.
    pub fn len(&self) -> usize {
        self.entities.len()
    }
    /// Does the file have no entities?
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }
    /// All entities of a type (simple or as a part of a complex instance),
    /// in file order.
    pub fn of_type<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a Entity> + use<'a> {
        self.by_type
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|&p| &self.entities[p as usize])
    }
    /// Schema identifier from the header.
    pub fn schema(&self) -> Option<String> {
        self.header
            .iter()
            .find(|(k, _)| &**k == "FILE_SCHEMA")
            .and_then(|(_, a)| a.first())
            .and_then(|l| l.as_list())
            .and_then(|l| l.first())
            .and_then(|s| s.as_str())
            .map(str::to_string)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok<'a> {
    /// Keyword or type name as written (case is folded when interned).
    Ident(&'a str),
    Number(f64),
    Str(Box<str>),
    /// Enumeration value without the dots.
    Enum(&'a str),
    Ref(u64),
    LParen,
    RParen,
    Comma,
    Semi,
    Eq,
    Dollar,
    Star,
}

/// Is `s` the keyword `kw` (case-insensitive)?
fn is_kw(s: &str, kw: &str) -> bool {
    s.eq_ignore_ascii_case(kw)
}

/// Does `s` start with the keyword `kw` (case-insensitive)?
fn starts_kw(s: &str, kw: &str) -> bool {
    s.len() >= kw.len() && s.as_bytes()[..kw.len()].eq_ignore_ascii_case(kw.as_bytes())
}

struct Lexer<'a> {
    text: &'a str,
    s: &'a [u8],
    i: usize,
    line: usize,
}

impl<'a> Lexer<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            text: s,
            s: s.as_bytes(),
            i: 0,
            line: 1,
        }
    }

    fn err(&self, msg: &str) -> String {
        format!("line {}: {msg}", self.line)
    }

    fn skip_ws(&mut self) -> Result<(), String> {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                if self.s[self.i] == b'\n' {
                    self.line += 1;
                }
                self.i += 1;
            }
            if self.i + 1 < self.s.len() && self.s[self.i] == b'/' && self.s[self.i + 1] == b'*' {
                let start_line = self.line;
                self.i += 2;
                loop {
                    if self.i + 1 >= self.s.len() {
                        return Err(format!("line {start_line}: unterminated comment"));
                    }
                    if self.s[self.i] == b'*' && self.s[self.i + 1] == b'/' {
                        self.i += 2;
                        break;
                    }
                    if self.s[self.i] == b'\n' {
                        self.line += 1;
                    }
                    self.i += 1;
                }
                continue;
            }
            return Ok(());
        }
    }

    /// The text between two byte offsets. Every token boundary is next to
    /// an ASCII byte, so it is always a character boundary.
    fn slice(&self, start: usize, end: usize) -> &'a str {
        &self.text[start..end]
    }

    fn next(&mut self) -> Result<Option<Tok<'a>>, String> {
        self.skip_ws()?;
        if self.i >= self.s.len() {
            return Ok(None);
        }
        let c = self.s[self.i];
        let tok = match c {
            b'(' => {
                self.i += 1;
                Tok::LParen
            }
            b')' => {
                self.i += 1;
                Tok::RParen
            }
            b',' => {
                self.i += 1;
                Tok::Comma
            }
            b';' => {
                self.i += 1;
                Tok::Semi
            }
            b'=' => {
                self.i += 1;
                Tok::Eq
            }
            b'$' => {
                self.i += 1;
                Tok::Dollar
            }
            b'*' => {
                self.i += 1;
                Tok::Star
            }
            b'#' => {
                self.i += 1;
                let start = self.i;
                while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                let n: u64 = self
                    .slice(start, self.i)
                    .parse()
                    .map_err(|_| self.err("bad entity reference"))?;
                Tok::Ref(n)
            }
            b'\'' => {
                self.i += 1;
                let start = self.i;
                let mut escaped = false;
                loop {
                    if self.i >= self.s.len() {
                        return Err(self.err("unterminated string"));
                    }
                    let b = self.s[self.i];
                    if b == b'\'' {
                        if self.i + 1 < self.s.len() && self.s[self.i + 1] == b'\'' {
                            escaped = true;
                            self.i += 2;
                            continue;
                        }
                        break;
                    }
                    if b == b'\n' {
                        self.line += 1;
                    }
                    escaped |= b == b'\\';
                    self.i += 1;
                }
                let raw = self.slice(start, self.i);
                self.i += 1;
                if escaped {
                    Tok::Str(decode_string(raw.replace("''", "'").as_bytes()).into_boxed_str())
                } else {
                    Tok::Str(Box::from(raw))
                }
            }
            b'.' if self.i + 1 < self.s.len()
                && (self.s[self.i + 1].is_ascii_alphabetic() || self.s[self.i + 1] == b'_') =>
            {
                self.i += 1;
                let start = self.i;
                while self.i < self.s.len() && self.s[self.i] != b'.' {
                    self.i += 1;
                }
                let name = self.slice(start, self.i);
                self.i += 1;
                Tok::Enum(name)
            }
            b'0'..=b'9' | b'-' | b'+' | b'.' => {
                let start = self.i;
                if c == b'-' || c == b'+' {
                    self.i += 1;
                }
                while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                if self.i < self.s.len() && self.s[self.i] == b'.' {
                    self.i += 1;
                    while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                        self.i += 1;
                    }
                }
                if self.i < self.s.len() && (self.s[self.i] == b'E' || self.s[self.i] == b'e') {
                    let save = self.i;
                    self.i += 1;
                    if self.i < self.s.len() && (self.s[self.i] == b'-' || self.s[self.i] == b'+') {
                        self.i += 1;
                    }
                    if self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                            self.i += 1;
                        }
                    } else {
                        self.i = save;
                    }
                }
                let text = self.slice(start, self.i);
                Tok::Number(
                    text.parse::<f64>()
                        .ok()
                        .or_else(|| parse_real(text))
                        .ok_or_else(|| self.err(&format!("bad number '{text}'")))?,
                )
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                let start = self.i;
                while self.i < self.s.len()
                    && (self.s[self.i].is_ascii_alphanumeric()
                        || self.s[self.i] == b'_'
                        || self.s[self.i] == b'-')
                {
                    self.i += 1;
                }
                Tok::Ident(self.slice(start, self.i))
            }
            _ => return Err(self.err(&format!("unexpected character '{}'", c as char))),
        };
        Ok(Some(tok))
    }
}

/// Parses a STEP real (`1.E-06`, `3.`, `-2`) that the standard float
/// syntax does not accept as written.
fn parse_real(text: &str) -> Option<f64> {
    let mut t = text.replace('e', "E");
    if let Some(pos) = t.find('.') {
        let after = t.as_bytes().get(pos + 1).copied();
        if after.is_none() || !after.unwrap().is_ascii_digit() {
            t.insert(pos + 1, '0');
        }
    }
    if t.starts_with('.') {
        t.insert(0, '0');
    } else if t.starts_with("-.") || t.starts_with("+.") {
        t.insert(1, '0');
    }
    t.parse::<f64>().ok()
}

/// Decodes Part 21 string escapes (`\X2\…\X0\`, `\X\hh`, `\S\c`).
fn decode_string(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw).to_string();
    if !s.contains('\\') {
        return s;
    }
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(pos) = rest.find('\\') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        if let Some(body) = tail.strip_prefix("\\X2\\") {
            if let Some(end) = body.find("\\X0\\") {
                let hex = &body[..end];
                let units: Vec<u16> = hex
                    .as_bytes()
                    .chunks(4)
                    .filter_map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
                    .collect();
                out.push_str(&String::from_utf16_lossy(&units));
                rest = &body[end + 4..];
                continue;
            }
        } else if let Some(body) = tail.strip_prefix("\\X4\\") {
            if let Some(end) = body.find("\\X0\\") {
                let hex = &body[..end];
                for c in hex.as_bytes().chunks(8) {
                    if let Some(cp) = std::str::from_utf8(c)
                        .ok()
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                    {
                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    }
                }
                rest = &body[end + 4..];
                continue;
            }
        } else if let Some(body) = tail.strip_prefix("\\X\\") {
            if body.len() >= 2
                && let Ok(b) = u8::from_str_radix(&body[..2], 16)
            {
                out.push(b as char);
                rest = &body[2..];
                continue;
            }
        } else if let Some(body) = tail.strip_prefix("\\S\\")
            && let Some(c) = body.chars().next()
        {
            out.push(char::from_u32(c as u32 + 128).unwrap_or(c));
            rest = &body[c.len_utf8()..];
            continue;
        }
        out.push('\\');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

struct Parser<'a> {
    lex: Lexer<'a>,
    peeked: Option<Tok<'a>>,
    /// Interned names.
    names: HashSet<Name>,
    /// Upper-casing buffer for names written in lower case.
    upper: String,
    /// Parameters of the lists being read, innermost last.
    stack: Vec<Param>,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            lex: Lexer::new(text),
            peeked: None,
            names: HashSet::new(),
            upper: String::new(),
            stack: Vec::new(),
        }
    }

    /// The shared copy of a name, upper-cased for type names.
    fn intern(&mut self, s: &str, upper: bool) -> Name {
        let key = if upper && s.bytes().any(|b| b.is_ascii_lowercase()) {
            self.upper.clear();
            self.upper.push_str(s);
            self.upper.make_ascii_uppercase();
            self.upper.as_str()
        } else {
            s
        };
        if let Some(n) = self.names.get(key) {
            return n.clone();
        }
        let n = Name::from(key);
        self.names.insert(n.clone());
        n
    }

    fn peek(&mut self) -> Result<Option<&Tok<'a>>, String> {
        if self.peeked.is_none() {
            self.peeked = self.lex.next()?;
        }
        Ok(self.peeked.as_ref())
    }

    fn next(&mut self) -> Result<Option<Tok<'a>>, String> {
        if let Some(t) = self.peeked.take() {
            return Ok(Some(t));
        }
        self.lex.next()
    }

    fn expect(&mut self, want: Tok<'a>) -> Result<(), String> {
        match self.next()? {
            Some(t) if t == want => Ok(()),
            Some(t) => Err(self.lex.err(&format!("expected {want:?}, found {t:?}"))),
            None => Err(self
                .lex
                .err(&format!("expected {want:?}, found end of file"))),
        }
    }

    fn params(&mut self) -> Result<Box<[Param]>, String> {
        // Assumes '(' consumed; reads until matching ')'.
        if self.peek()? == Some(&Tok::RParen) {
            self.next()?;
            return Ok(Box::default());
        }
        // Nested lists push above this one's parameters and drain their
        // own, so each list is copied once into an exact-size slice.
        let base = self.stack.len();
        loop {
            let p = self.param()?;
            self.stack.push(p);
            match self.next()? {
                Some(Tok::Comma) => continue,
                Some(Tok::RParen) => return Ok(self.stack.drain(base..).collect()),
                Some(t) => {
                    return Err(self.lex.err(&format!("unexpected {t:?} in parameter list")));
                }
                None => return Err(self.lex.err("unexpected end of file in parameter list")),
            }
        }
    }

    fn param(&mut self) -> Result<Param, String> {
        match self.next()? {
            Some(Tok::Dollar) => Ok(Param::Null),
            Some(Tok::Star) => Ok(Param::Derived),
            Some(Tok::Number(v)) => Ok(Param::Number(v)),
            Some(Tok::Str(s)) => Ok(Param::Str(s)),
            Some(Tok::Enum(e)) => Ok(Param::Enum(self.intern(e, false))),
            Some(Tok::Ref(r)) => Ok(Param::Ref(r)),
            Some(Tok::LParen) => Ok(Param::List(self.params()?)),
            Some(Tok::Ident(name)) => {
                let name = self.intern(name, true);
                self.expect(Tok::LParen)?;
                Ok(Param::Typed(Box::new((name, self.params()?))))
            }
            Some(t) => Err(self.lex.err(&format!("unexpected {t:?} as parameter"))),
            None => Err(self.lex.err("unexpected end of file")),
        }
    }

    /// Parses `NAME(args)` or a complex `( NAME(args) NAME(args) ... )`.
    fn entity(&mut self, id: u64) -> Result<Entity, String> {
        match self.next()? {
            Some(Tok::Ident(name)) => {
                let kind = self.intern(name, true);
                self.expect(Tok::LParen)?;
                Ok(Entity {
                    id,
                    kind,
                    args: self.params()?,
                    rest: Box::default(),
                })
            }
            Some(Tok::LParen) => {
                let mut parts = Vec::new();
                loop {
                    match self.next()? {
                        Some(Tok::Ident(name)) => {
                            let name = self.intern(name, true);
                            self.expect(Tok::LParen)?;
                            parts.push((name, self.params()?));
                        }
                        Some(Tok::RParen) => return Ok(Entity::new(id, parts)),
                        Some(t) => {
                            return Err(self
                                .lex
                                .err(&format!("unexpected {t:?} in complex entity")));
                        }
                        None => {
                            return Err(self.lex.err("unexpected end of file in complex entity"));
                        }
                    }
                }
            }
            Some(t) => Err(self.lex.err(&format!("expected entity, found {t:?}"))),
            None => Err(self.lex.err("expected entity, found end of file")),
        }
    }
}

/// Parses a Part 21 file.
pub fn parse(text: &str) -> Result<StepFile, String> {
    let mut p = Parser::new(text);
    let mut header = Vec::new();
    let mut entities = Vec::new();
    // ISO-10303-21;
    match p.next()? {
        Some(Tok::Ident(s)) if starts_kw(s, "ISO-10303-21") => {}
        _ => return Err("not a STEP Part 21 file (missing ISO-10303-21 header)".into()),
    }
    p.expect(Tok::Semi)?;
    loop {
        match p.next()? {
            Some(Tok::Ident(s)) if is_kw(s, "HEADER") => {
                p.expect(Tok::Semi)?;
                loop {
                    match p.next()? {
                        Some(Tok::Ident(s)) if is_kw(s, "ENDSEC") => {
                            p.expect(Tok::Semi)?;
                            break;
                        }
                        Some(Tok::Ident(name)) => {
                            let name = p.intern(name, true);
                            p.expect(Tok::LParen)?;
                            let args = p.params()?;
                            p.expect(Tok::Semi)?;
                            header.push((name, args));
                        }
                        Some(t) => return Err(p.lex.err(&format!("unexpected {t:?} in header"))),
                        None => return Err("unexpected end of file in header".into()),
                    }
                }
            }
            Some(Tok::Ident(s)) if is_kw(s, "DATA") => {
                // Optional DATA(...) parameters.
                if p.peek()? == Some(&Tok::LParen) {
                    p.next()?;
                    p.params()?;
                }
                p.expect(Tok::Semi)?;
                loop {
                    match p.next()? {
                        Some(Tok::Ident(s)) if is_kw(s, "ENDSEC") => {
                            p.expect(Tok::Semi)?;
                            break;
                        }
                        Some(Tok::Ref(id)) => {
                            p.expect(Tok::Eq)?;
                            let e = p.entity(id)?;
                            p.expect(Tok::Semi)?;
                            entities.push(e);
                        }
                        Some(t) => {
                            return Err(p.lex.err(&format!("unexpected {t:?} in data section")));
                        }
                        None => return Err("unexpected end of file in data section".into()),
                    }
                }
            }
            Some(Tok::Ident(s)) if starts_kw(s, "END-ISO-10303-21") => {
                // Optional trailing semicolon.
                let _ = p.next();
                break;
            }
            Some(Tok::Ident(s)) => {
                // Unknown section: skip to ENDSEC.
                p.expect(Tok::Semi)?;
                loop {
                    match p.next()? {
                        Some(Tok::Ident(e)) if is_kw(e, "ENDSEC") => {
                            p.expect(Tok::Semi)?;
                            break;
                        }
                        Some(_) => {}
                        None => return Err(format!("unexpected end of file in section {s}")),
                    }
                }
            }
            Some(t) => return Err(p.lex.err(&format!("unexpected {t:?}"))),
            None => break,
        }
    }
    StepFile::new(header, entities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_and_complex_entities() {
        let text = r#"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('x'),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));
ENDSEC;
DATA;
#1 = CARTESIAN_POINT('it''s',(1.,-2.5E-1,3.E+02)); /* comment */
#2 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );
#3 = UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-06),#2,'d',$);
ENDSEC;
END-ISO-10303-21;"#;
        let f = parse(text).unwrap();
        assert_eq!(
            f.schema().as_deref(),
            Some("AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }")
        );
        let p = f.get(1).unwrap();
        assert_eq!(p.kind(), "CARTESIAN_POINT");
        assert_eq!(p.args()[0].as_str(), Some("it's"));
        assert_eq!(p.args()[1].num_list(), vec![1.0, -0.25, 300.0]);
        let u = f.get(2).unwrap();
        assert!(u.is_complex());
        assert!(u.is("LENGTH_UNIT"));
        assert_eq!(u.part("SI_UNIT").unwrap()[0].as_enum(), Some("MILLI"));
        let m = f.get(3).unwrap();
        assert_eq!(m.args()[0].as_f64(), Some(1e-6));
        assert_eq!(m.args()[1].as_ref(), Some(2));
        assert_eq!(m.args()[3], Param::Null);
        assert_eq!(f.of_type("LENGTH_UNIT").count(), 1);
    }

    #[test]
    fn decodes_strings() {
        assert_eq!(decode_string(b"caf\\X2\\00E9\\X0\\"), "café");
        assert_eq!(decode_string(b"a\\X\\E9b"), "aéb");
        assert_eq!(decode_string(b"plain"), "plain");
    }

    #[test]
    fn table_is_compact() {
        assert_eq!(std::mem::size_of::<Param>(), 24);
    }

    #[test]
    fn names_are_folded_and_shared() {
        let text = r#"ISO-10303-21;
header;
endsec;
data;
#1 = cartesian_point('',(0.,0.,0.));
#2 = CARTESIAN_POINT('a''b\X2\00E9\X0\',(1.,2.,3.));
#3 = DIRECTION('',(LENGTH_MEASURE(1.),.T.,.f.));
endsec;
end-iso-10303-21;"#;
        let f = parse(text).unwrap();
        let ids = |k: &str| f.of_type(k).map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids("CARTESIAN_POINT"), [1, 2]);
        assert_eq!(f.get(2).unwrap().args()[0].as_str(), Some("a'bé"));
        let d = f.get(3).unwrap().args()[1].as_list().unwrap();
        assert_eq!(d[0].as_f64(), Some(1.0));
        assert_eq!(d[1].as_bool(), Some(true));
        // Enumeration values keep their case.
        assert_eq!(d[2].as_enum(), Some("f"));
        assert!(ids("MISSING").is_empty());
    }

    #[test]
    fn repeated_and_sparse_instance_numbers() {
        let text = r#"ISO-10303-21;
HEADER;
ENDSEC;
DATA;
#7 = A(1.);
#900000000 = B(#7);
#7 = C(2.);
#5 = ( A() B() );
ENDSEC;
END-ISO-10303-21;"#;
        let f = parse(text).unwrap();
        let ids = |k: &str| f.of_type(k).map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(f.len(), 3);
        // The last definition of #7 wins, in its own place in the file.
        assert_eq!(f.get(7).unwrap().kind(), "C");
        let order: Vec<u64> = f.entities().iter().map(|e| e.id).collect();
        assert_eq!(order, [900000000, 7, 5]);
        assert_eq!(ids("A"), [5]);
        assert_eq!(ids("B"), [900000000, 5]);
        assert_eq!(f.get(900000000).unwrap().args()[0].as_ref(), Some(7));
        assert!(f.get(6).is_none());
    }

    #[test]
    fn real_formats() {
        assert_eq!(parse_real("3."), Some(3.0));
        assert_eq!(parse_real("1.E-06"), Some(1e-6));
        assert_eq!(parse_real("-.5"), Some(-0.5));
        assert_eq!(parse_real("42"), Some(42.0));
    }
}
