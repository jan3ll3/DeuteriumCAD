//! DXF group tokenizer: ASCII (any line endings, padded codes and values)
//! and binary (1- or 2-byte group codes, typed values), plus the text
//! decoding both need.

use super::super::{Cancelled, Progress};
use std::borrow::Cow;

/// The 22-byte magic number that opens a binary DXF file. The format fixes
/// it, so it is written out byte by byte.
pub(super) const SENTINEL: &[u8] = b"\x41\x75\x74\x6f\x43\x41\x44 Binary DXF\r\n\x1a\0";

/// A group value. ASCII files keep every value as text (parsed on use);
/// binary files carry typed values.
#[derive(Clone, Debug)]
pub(super) enum Val<'a> {
    Text(Cow<'a, str>),
    Real(f64),
    Int(i64),
}

/// One `(code, value)` pair.
#[derive(Clone, Debug)]
pub(super) struct Group<'a> {
    pub code: i32,
    pub val: Val<'a>,
    /// Line of the group code (ASCII, 1-based) or byte offset (binary).
    pub pos: usize,
}

impl Group<'_> {
    /// The value as a finite real.
    pub fn f(&self) -> Option<f64> {
        let v = match &self.val {
            Val::Real(v) => *v,
            Val::Int(i) => *i as f64,
            Val::Text(s) => {
                let s = s.trim();
                match s.parse::<f64>() {
                    Ok(v) => v,
                    // A decimal comma (some localised exporters).
                    Err(_) if s.contains(',') && !s.contains('.') => {
                        s.replacen(',', ".", 1).parse::<f64>().ok()?
                    }
                    Err(_) => return None,
                }
            }
        };
        v.is_finite().then_some(v)
    }

    /// The value as an integer (reals are truncated).
    pub fn i(&self) -> Option<i64> {
        match &self.val {
            Val::Int(i) => Some(*i),
            Val::Real(v) => (v.is_finite() && v.abs() < 9.0e18).then_some(*v as i64),
            Val::Text(s) => {
                let s = s.trim();
                s.parse::<i64>().ok().or_else(|| {
                    let v = s.parse::<f64>().ok()?;
                    (v.is_finite() && v.abs() < 9.0e18).then_some(v as i64)
                })
            }
        }
    }

    /// The value as text (empty for numbers).
    pub fn s(&self) -> &str {
        match &self.val {
            Val::Text(s) => s,
            _ => "",
        }
    }
}

/// The groups of a file and what the tokenizer noticed.
pub(super) struct Lexed<'a> {
    pub groups: Vec<Group<'a>>,
    pub binary: bool,
    /// Messages for the drawing's notes.
    pub notes: Vec<String>,
}

/// How often (in bytes) the tokenizers report progress.
const REPORT_EVERY: usize = 1 << 20;

/// The share of the whole read the tokenizer reports up to.
pub(super) const LEX_SHARE: f32 = 0.4;

// ---------------------------------------------------------------------
// Text decoding
// ---------------------------------------------------------------------

/// Windows-1252 code points for the bytes 0x80..=0x9F (the rest of the
/// code page is Latin-1).
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

/// Decodes Windows-1252 bytes.
pub(super) fn decode_1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| {
            if (0x80..0xA0).contains(&b) {
                char::from_u32(CP1252_HIGH[(b - 0x80) as usize] as u32).unwrap_or('\u{FFFD}')
            } else {
                b as char
            }
        })
        .collect()
}

/// Decodes a text file: UTF-8 (a byte order mark is dropped), else
/// Windows-1252 (the `ANSI_1252` code page of most pre-2007 files). The
/// flag tells whether the fallback was used.
pub(super) fn decode(bytes: &[u8]) -> (Cow<'_, str>, bool) {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => (Cow::Borrowed(s), false),
        Err(_) => (Cow::Owned(decode_1252(bytes)), true),
    }
}

/// Decodes a binary-file string the same way.
fn decode_bin(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(decode_1252(bytes)),
    }
}

/// Replaces the `\U+XXXX` escapes by the characters they name.
pub(super) fn unescape(s: &str) -> Cow<'_, str> {
    if !s.contains("\\U+") && !s.contains("\\u+") {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['\\']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let hex = tail.get(3..7);
        let is_escape = (tail.starts_with("\\U+") || tail.starts_with("\\u+"))
            && hex.is_some_and(|h| h.chars().all(|c| c.is_ascii_hexdigit()));
        if is_escape
            && let Some(c) = hex
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .and_then(char::from_u32)
        {
            out.push(c);
            rest = &tail[7..];
        } else {
            out.push('\\');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

// ---------------------------------------------------------------------
// ASCII
// ---------------------------------------------------------------------

/// Lines split on `\r\n`, `\n` or a lone `\r`, with their 1-based number
/// and the byte offset after them.
struct Lines<'a> {
    s: &'a str,
    at: usize,
    line: usize,
}

impl<'a> Iterator for Lines<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<(usize, &'a str)> {
        if self.at >= self.s.len() {
            return None;
        }
        let bytes = self.s.as_bytes();
        let start = self.at;
        let mut end = start;
        while end < bytes.len() && bytes[end] != b'\n' && bytes[end] != b'\r' {
            end += 1;
        }
        let mut next = end;
        if next < bytes.len() {
            next += if bytes[next] == b'\r' && bytes.get(next + 1) == Some(&b'\n') {
                2
            } else {
                1
            };
        }
        self.at = next;
        self.line += 1;
        Some((self.line, &self.s[start..end]))
    }
}

/// Is `code` a group code DXF defines (or close enough to read on)?
fn plausible_code(code: i32) -> bool {
    (-5..=1071).contains(&code)
}

/// Tokenizes an ASCII DXF file.
pub(super) fn lex_ascii<'a>(text: &'a str, progress: &Progress) -> Result<Lexed<'a>, Cancelled> {
    let mut lines = Lines {
        s: text,
        at: 0,
        line: 0,
    };
    let total = text.len().max(1);
    let mut groups = Vec::with_capacity(text.len() / 12);
    let mut notes = Vec::new();
    let mut bad = 0usize;
    let mut next_report = REPORT_EVERY;
    while let Some((line, code_line)) = lines.next() {
        if lines.at >= next_report {
            next_report = lines.at + REPORT_EVERY;
            progress.report(LEX_SHARE * lines.at as f32 / total as f32)?;
        }
        let code_text = code_line.trim();
        if code_text.is_empty() {
            // Blank lines between groups (or trailing ones) carry nothing.
            continue;
        }
        let code = match code_text.parse::<i32>() {
            Ok(c) if plausible_code(c) => c,
            _ => {
                // Out of step: skip one line and try again.
                bad += 1;
                continue;
            }
        };
        let Some((_, value)) = lines.next() else {
            notes.push("the file ends in the middle of a group".to_string());
            break;
        };
        if code == 999 {
            continue;
        }
        groups.push(Group {
            code,
            val: Val::Text(Cow::Borrowed(value.trim())),
            pos: line,
        });
    }
    if bad > 0 {
        notes.push(format!(
            "{bad} unreadable group code line(s) skipped to stay in step"
        ));
    }
    Ok(Lexed {
        groups,
        binary: false,
        notes,
    })
}

// ---------------------------------------------------------------------
// Binary
// ---------------------------------------------------------------------

/// How a binary DXF stores the value of a group code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Zero-terminated string.
    Str,
    /// Little-endian `f64`.
    F64,
    /// Little-endian `i16`.
    I16,
    /// Little-endian `i32`.
    I32,
    /// Little-endian `i64`.
    I64,
    /// One byte.
    Bool,
    /// A length byte and that many bytes.
    Bin,
}

/// The value type of a group code (the DXF reference's table).
pub(super) fn kind(code: i32) -> Option<Kind> {
    Some(match code {
        0..=9 | 100..=102 | 105 | 300..=309 | 320..=369 | 390..=399 | 410..=419 | 430..=439 => {
            Kind::Str
        }
        470..=481 | 999 | 1000..=1003 | 1005..=1009 => Kind::Str,
        10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => Kind::F64,
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => Kind::I16,
        90..=99 | 420..=429 | 440..=459 | 1071 => Kind::I32,
        160..=169 => Kind::I64,
        290..=299 => Kind::Bool,
        310..=319 | 1004 => Kind::Bin,
        _ => return None,
    })
}

fn take<const N: usize>(b: &[u8], at: &mut usize) -> Option<[u8; N]> {
    let s = b.get(*at..at.checked_add(N)?)?;
    *at += N;
    s.try_into().ok()
}

/// Tokenizes a binary DXF file (`bytes` starts with [`SENTINEL`]).
pub(super) fn lex_binary<'a>(bytes: &'a [u8], progress: &Progress) -> Result<Lexed<'a>, Cancelled> {
    let total = bytes.len().max(1);
    let mut at = SENTINEL.len();
    // R12 files use one-byte group codes (255 escapes a two-byte one);
    // later ones two bytes. The first group is `0 SECTION` either way.
    let two_byte = bytes.get(at) == Some(&0) && bytes.get(at + 1) == Some(&0);
    let mut groups = Vec::with_capacity(bytes.len() / 16);
    let mut notes = Vec::new();
    let mut next_report = REPORT_EVERY;
    while at < bytes.len() {
        if at >= next_report {
            next_report = at + REPORT_EVERY;
            progress.report(LEX_SHARE * at as f32 / total as f32)?;
        }
        let pos = at;
        let code = if two_byte {
            take::<2>(bytes, &mut at).map(|b| i16::from_le_bytes(b) as i32)
        } else {
            match take::<1>(bytes, &mut at) {
                Some([255]) => take::<2>(bytes, &mut at).map(|b| i16::from_le_bytes(b) as i32),
                Some([b]) => Some(b as i32),
                None => None,
            }
        };
        let Some(code) = code else {
            notes.push("the binary file ends in the middle of a group code".to_string());
            break;
        };
        let Some(k) = kind(code) else {
            notes.push(format!(
                "unknown group code {code} at byte {pos} of the binary file; the rest is not read"
            ));
            break;
        };
        let val = match k {
            Kind::Str => {
                let rest = &bytes[at..];
                let Some(n) = rest.iter().position(|&b| b == 0) else {
                    notes.push("the binary file ends inside a string".to_string());
                    break;
                };
                at += n + 1;
                Some(Val::Text(decode_bin(&rest[..n])))
            }
            Kind::F64 => take::<8>(bytes, &mut at).map(|b| Val::Real(f64::from_le_bytes(b))),
            Kind::I16 => take::<2>(bytes, &mut at).map(|b| Val::Int(i16::from_le_bytes(b) as i64)),
            Kind::I32 => take::<4>(bytes, &mut at).map(|b| Val::Int(i32::from_le_bytes(b) as i64)),
            Kind::I64 => take::<8>(bytes, &mut at).map(|b| Val::Int(i64::from_le_bytes(b))),
            Kind::Bool => take::<1>(bytes, &mut at).map(|b| Val::Int(b[0] as i64)),
            Kind::Bin => match take::<1>(bytes, &mut at) {
                Some([n]) if at + n as usize <= bytes.len() => {
                    at += n as usize;
                    Some(Val::Text(Cow::Borrowed("")))
                }
                _ => None,
            },
        };
        let Some(val) = val else {
            notes.push("the binary file ends in the middle of a value".to_string());
            break;
        };
        if code == 999 {
            continue;
        }
        groups.push(Group { code, val, pos });
    }
    Ok(Lexed {
        groups,
        binary: true,
        notes,
    })
}
