//! A small ZIP reader and writer: the container of native design files
//! (`docs/native-format.md` §3) and of 3MF packages.
//!
//! Bytes in, bytes out (no files, no threads), so it works the same in a
//! browser. The writer builds the archive in memory with stored and
//! deflate entries (`miniz_oxide`), switches to ZIP64 records when sizes,
//! offsets or the entry count no longer fit the classic fields, and can copy
//! an entry's compressed bytes unchanged from an archive being read (a
//! re-save does not recompress data that did not change). The reader parses
//! the central directory (and ZIP64 records), lists entries and reads them
//! with a CRC check. Corrupt or hostile input gives an error, never a panic
//! or an allocation larger than the data can justify.

use crate::{IoError, IoResult};
use std::collections::HashSet;

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
const ZIP64_EXTRA: u16 = 0x0001;

const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const EOCD_LEN: usize = 22;
const ZIP64_EOCD_LEN: usize = 56;
const ZIP64_LOCATOR_LEN: usize = 20;

/// Flag bit 11: names are UTF-8.
const FLAG_UTF8: u16 = 1 << 11;
/// Flag bit 0: encrypted.
const FLAG_ENCRYPTED: u16 = 1;

/// Version "made by" and "needed": 2.0 (deflate) or 4.5 (ZIP64).
const VERSION_DEFLATE: u16 = 20;
const VERSION_ZIP64: u16 = 45;

/// DOS date of 1980-01-01 (the earliest one; archives are reproducible,
/// the design's save time lives in its manifest).
const DOS_DATE: u16 = (1 << 5) | 1;

/// Deflate cannot expand data by more than about 1032 to 1; a larger
/// claimed size is a lie.
const MAX_DEFLATE_RATIO: u64 = 1032;

fn err(msg: impl Into<String>) -> IoError {
    IoError::Parse(format!("zip: {}", msg.into()))
}

/// CRC-32 (IEEE) of some bytes, as ZIP stores it.
pub fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// How an entry's data is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// As is (method 0).
    Stored,
    /// Deflate (method 8).
    Deflate,
    /// Anything else (listed, but not readable here).
    Other(u16),
}

impl Method {
    fn code(self) -> u16 {
        match self {
            Method::Stored => 0,
            Method::Deflate => 8,
            Method::Other(m) => m,
        }
    }
}

/// How to compress an entry when writing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    /// Store as is.
    Stored,
    /// Deflate at a `miniz_oxide` level (1 fastest to 9 smallest; 10 is
    /// "uber" and very slow).
    Deflate(u8),
}

/// An entry compressed and ready to be written (compression is the slow
/// part, so callers prepare entries in parallel and add them in order).
#[derive(Clone, Debug)]
pub struct PreparedEntry {
    /// Name in the archive (`/`-separated).
    pub name: String,
    /// How [`PreparedEntry::data`] is stored.
    pub method: Method,
    /// CRC-32 of the uncompressed data.
    pub crc32: u32,
    /// Uncompressed size.
    pub size: u64,
    /// The stored bytes.
    pub data: Vec<u8>,
}

impl PreparedEntry {
    /// Compresses `data` (falling back to stored when deflate does not make
    /// it smaller).
    pub fn new(name: impl Into<String>, data: &[u8], compression: Compression) -> Self {
        let crc32 = crc32(data);
        let (method, stored) = match compression {
            Compression::Stored => (Method::Stored, data.to_vec()),
            Compression::Deflate(level) => {
                let z = miniz_oxide::deflate::compress_to_vec(data, level.min(10));
                if z.len() < data.len() {
                    (Method::Deflate, z)
                } else {
                    (Method::Stored, data.to_vec())
                }
            }
        };
        Self {
            name: name.into(),
            method,
            crc32,
            size: data.len() as u64,
            data: stored,
        }
    }
}

/// An entry already written, for the central directory.
#[derive(Clone, Debug)]
struct Written {
    name: String,
    method: Method,
    crc32: u32,
    size: u64,
    compressed: u64,
    offset: u64,
}

/// Builds a ZIP archive in memory. Entries keep their insertion order.
#[derive(Debug, Default)]
pub struct ZipWriter {
    out: Vec<u8>,
    entries: Vec<Written>,
    names: HashSet<String>,
    force_zip64: bool,
}

impl ZipWriter {
    /// An empty archive.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty archive with room for about `bytes` of output.
    pub fn with_capacity(bytes: usize) -> Self {
        Self {
            out: Vec::with_capacity(bytes),
            ..Self::default()
        }
    }

    /// Writes ZIP64 records even where the classic fields would do (for
    /// tests of readers; archives over 4 GB get them anyway).
    pub fn force_zip64(mut self, on: bool) -> Self {
        self.force_zip64 = on;
        self
    }

    /// Number of entries so far.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No entries yet?
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Compresses and adds an entry.
    pub fn add(&mut self, name: &str, data: &[u8], compression: Compression) -> IoResult<()> {
        self.add_prepared(PreparedEntry::new(name, data, compression))
    }

    /// Adds an entry compressed earlier.
    pub fn add_prepared(&mut self, e: PreparedEntry) -> IoResult<()> {
        self.add_raw(&e.name, e.method, e.crc32, e.size, &e.data)
    }

    /// Copies an entry of another archive without recompressing it.
    pub fn copy_entry(&mut self, from: &ZipArchive<'_>, entry: &ZipEntry) -> IoResult<()> {
        if let Method::Other(m) = entry.method {
            return Err(IoError::Unsupported(format!(
                "zip entry '{}' uses compression method {m}",
                entry.name
            )));
        }
        let raw = from.raw(entry)?;
        self.add_raw(&entry.name, entry.method, entry.crc32, entry.size, raw)
    }

    /// Adds an entry from its stored bytes, its CRC and uncompressed size.
    pub fn add_raw(
        &mut self,
        name: &str,
        method: Method,
        crc32: u32,
        size: u64,
        stored: &[u8],
    ) -> IoResult<()> {
        if name.is_empty() || name.len() > u16::MAX as usize {
            return Err(err(format!("bad entry name length {}", name.len())));
        }
        if !self.names.insert(name.to_string()) {
            return Err(err(format!("duplicate entry '{name}'")));
        }
        let offset = self.out.len() as u64;
        let compressed = stored.len() as u64;
        let zip64 = self.force_zip64 || size >= 0xFFFF_FFFF || compressed >= 0xFFFF_FFFF;
        let o = &mut self.out;
        put32(o, LOCAL_SIG);
        put16(
            o,
            if zip64 {
                VERSION_ZIP64
            } else {
                VERSION_DEFLATE
            },
        );
        put16(o, FLAG_UTF8);
        put16(o, method.code());
        put16(o, 0);
        put16(o, DOS_DATE);
        put32(o, crc32);
        if zip64 {
            put32(o, 0xFFFF_FFFF);
            put32(o, 0xFFFF_FFFF);
        } else {
            put32(o, compressed as u32);
            put32(o, size as u32);
        }
        put16(o, name.len() as u16);
        put16(o, if zip64 { 20 } else { 0 });
        o.extend_from_slice(name.as_bytes());
        if zip64 {
            put16(o, ZIP64_EXTRA);
            put16(o, 16);
            put64(o, size);
            put64(o, compressed);
        }
        o.extend_from_slice(stored);
        self.entries.push(Written {
            name: name.to_string(),
            method,
            crc32,
            size,
            compressed,
            offset,
        });
        Ok(())
    }

    /// Writes the central directory and returns the archive.
    pub fn finish(mut self) -> Vec<u8> {
        let cd_start = self.out.len() as u64;
        let force = self.force_zip64;
        let o = &mut self.out;
        for e in &self.entries {
            let big_size = force || e.size >= 0xFFFF_FFFF;
            let big_comp = force || e.compressed >= 0xFFFF_FFFF;
            let big_off = force || e.offset >= 0xFFFF_FFFF;
            let extra_len = 8 * (big_size as u16 + big_comp as u16 + big_off as u16);
            let zip64 = extra_len > 0;
            let version = if zip64 {
                VERSION_ZIP64
            } else {
                VERSION_DEFLATE
            };
            put32(o, CENTRAL_SIG);
            put16(o, version);
            put16(o, version);
            put16(o, FLAG_UTF8);
            put16(o, e.method.code());
            put16(o, 0);
            put16(o, DOS_DATE);
            put32(o, e.crc32);
            put32(
                o,
                if big_comp {
                    0xFFFF_FFFF
                } else {
                    e.compressed as u32
                },
            );
            put32(o, if big_size { 0xFFFF_FFFF } else { e.size as u32 });
            put16(o, e.name.len() as u16);
            put16(o, if zip64 { extra_len + 4 } else { 0 });
            put16(o, 0); // comment
            put16(o, 0); // disk
            put16(o, 0); // internal attributes
            put32(o, 0); // external attributes
            put32(
                o,
                if big_off {
                    0xFFFF_FFFF
                } else {
                    e.offset as u32
                },
            );
            o.extend_from_slice(e.name.as_bytes());
            if zip64 {
                put16(o, ZIP64_EXTRA);
                put16(o, extra_len);
                if big_size {
                    put64(o, e.size);
                }
                if big_comp {
                    put64(o, e.compressed);
                }
                if big_off {
                    put64(o, e.offset);
                }
            }
        }
        let cd_end = o.len() as u64;
        let cd_size = cd_end - cd_start;
        let count = self.entries.len() as u64;
        let zip64 = force || count >= 0xFFFF || cd_size >= 0xFFFF_FFFF || cd_start >= 0xFFFF_FFFF;
        if zip64 {
            put32(o, ZIP64_EOCD_SIG);
            put64(o, (ZIP64_EOCD_LEN - 12) as u64);
            put16(o, VERSION_ZIP64);
            put16(o, VERSION_ZIP64);
            put32(o, 0);
            put32(o, 0);
            put64(o, count);
            put64(o, count);
            put64(o, cd_size);
            put64(o, cd_start);
            put32(o, ZIP64_LOCATOR_SIG);
            put32(o, 0);
            put64(o, cd_end);
            put32(o, 1);
        }
        put32(o, EOCD_SIG);
        put16(o, 0);
        put16(o, 0);
        let count16 = if zip64 { 0xFFFF } else { count as u16 };
        put16(o, count16);
        put16(o, count16);
        put32(o, if zip64 { 0xFFFF_FFFF } else { cd_size as u32 });
        put32(o, if zip64 { 0xFFFF_FFFF } else { cd_start as u32 });
        put16(o, 0);
        self.out
    }
}

fn put16(o: &mut Vec<u8>, v: u16) {
    o.extend_from_slice(&v.to_le_bytes());
}

fn put32(o: &mut Vec<u8>, v: u32) {
    o.extend_from_slice(&v.to_le_bytes());
}

fn put64(o: &mut Vec<u8>, v: u64) {
    o.extend_from_slice(&v.to_le_bytes());
}

/// An entry of an archive being read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// Name (`/`-separated; directories end in `/`).
    pub name: String,
    /// How it is stored.
    pub method: Method,
    /// CRC-32 of the uncompressed data.
    pub crc32: u32,
    /// Stored size.
    pub compressed_size: u64,
    /// Uncompressed size.
    pub size: u64,
    /// Offset of the local header.
    header_offset: u64,
    /// General purpose flags.
    flags: u16,
}

impl ZipEntry {
    /// Is it a directory entry?
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }
}

/// A ZIP archive over bytes.
#[derive(Clone, Debug)]
pub struct ZipArchive<'a> {
    data: &'a [u8],
    entries: Vec<ZipEntry>,
}

/// Little-endian reads with bounds checks.
struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(b: &'a [u8], at: usize) -> Self {
        Self { b, at }
    }

    fn take(&mut self, n: usize) -> IoResult<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&e| e <= self.b.len())
            .ok_or_else(|| err("truncated archive"))?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn u16(&mut self) -> IoResult<u16> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn u32(&mut self) -> IoResult<u32> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn u64(&mut self) -> IoResult<u64> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Ok(u64::from_le_bytes(a))
    }
}

fn to_usize(v: u64) -> IoResult<usize> {
    usize::try_from(v).map_err(|_| err("offset out of range"))
}

/// Finds the end of central directory record (the last one whose comment
/// length matches the end of the data).
fn find_eocd(data: &[u8]) -> IoResult<usize> {
    if data.len() < EOCD_LEN {
        return Err(err("too short to be an archive"));
    }
    let lowest = data.len().saturating_sub(EOCD_LEN + u16::MAX as usize);
    let mut at = data.len() - EOCD_LEN;
    loop {
        if data[at..at + 4] == EOCD_SIG.to_le_bytes() {
            let comment = u16::from_le_bytes([data[at + 20], data[at + 21]]) as usize;
            if at + EOCD_LEN + comment == data.len() {
                return Ok(at);
            }
        }
        if at == lowest {
            return Err(err("no end of central directory record"));
        }
        at -= 1;
    }
}

impl<'a> ZipArchive<'a> {
    /// Parses an archive's central directory.
    pub fn new(data: &'a [u8]) -> IoResult<Self> {
        let eocd = find_eocd(data)?;
        let mut c = Cursor::new(data, eocd + 4);
        let _disk = c.u16()?;
        let _cd_disk = c.u16()?;
        let _on_disk = c.u16()?;
        let mut count = c.u16()? as u64;
        let mut cd_size = c.u32()? as u64;
        let mut cd_offset = c.u32()? as u64;
        if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
            // ZIP64: the locator sits right before the classic record.
            if let Some(loc) = eocd.checked_sub(ZIP64_LOCATOR_LEN)
                && data[loc..loc + 4] == ZIP64_LOCATOR_SIG.to_le_bytes()
            {
                let mut l = Cursor::new(data, loc + 8);
                let rec = to_usize(l.u64()?)?;
                let mut r = Cursor::new(data, rec);
                if r.u32()? != ZIP64_EOCD_SIG {
                    return Err(err("bad ZIP64 end of central directory"));
                }
                let _len = r.u64()?;
                let _made = r.u16()?;
                let _needed = r.u16()?;
                let _disk = r.u32()?;
                let _cd_disk = r.u32()?;
                let _on_disk = r.u64()?;
                count = r.u64()?;
                cd_size = r.u64()?;
                cd_offset = r.u64()?;
            }
        }
        let cd_start = to_usize(cd_offset)?;
        let cd_end = cd_start
            .checked_add(to_usize(cd_size)?)
            .filter(|&e| e <= data.len())
            .ok_or_else(|| err("central directory out of bounds"))?;
        let cd = &data[cd_start..cd_end];
        // Every record is at least 46 bytes: never reserve more than fits.
        let cap = (count as usize).min(cd.len() / CENTRAL_LEN);
        let mut entries = Vec::with_capacity(cap);
        let mut c = Cursor::new(cd, 0);
        for _ in 0..count {
            if c.u32()? != CENTRAL_SIG {
                return Err(err("bad central directory record"));
            }
            let _made = c.u16()?;
            let _needed = c.u16()?;
            let flags = c.u16()?;
            let method = match c.u16()? {
                0 => Method::Stored,
                8 => Method::Deflate,
                m => Method::Other(m),
            };
            let _time = c.u16()?;
            let _date = c.u16()?;
            let crc32 = c.u32()?;
            let mut compressed_size = c.u32()? as u64;
            let mut size = c.u32()? as u64;
            let name_len = c.u16()? as usize;
            let extra_len = c.u16()? as usize;
            let comment_len = c.u16()? as usize;
            let _disk = c.u16()?;
            let _internal = c.u16()?;
            let _external = c.u32()?;
            let mut header_offset = c.u32()? as u64;
            let name = String::from_utf8_lossy(c.take(name_len)?).into_owned();
            let extra = c.take(extra_len)?;
            c.take(comment_len)?;
            // ZIP64 extended information: only the fields that overflowed,
            // in this order.
            let mut x = Cursor::new(extra, 0);
            while x.b.len() - x.at >= 4 {
                let id = x.u16()?;
                let len = x.u16()? as usize;
                let body = x.take(len)?;
                if id == ZIP64_EXTRA {
                    let mut f = Cursor::new(body, 0);
                    if size == 0xFFFF_FFFF {
                        size = f.u64()?;
                    }
                    if compressed_size == 0xFFFF_FFFF {
                        compressed_size = f.u64()?;
                    }
                    if header_offset == 0xFFFF_FFFF {
                        header_offset = f.u64()?;
                    }
                }
            }
            entries.push(ZipEntry {
                name,
                method,
                crc32,
                compressed_size,
                size,
                header_offset,
                flags,
            });
        }
        Ok(Self { data, entries })
    }

    /// The entries in directory order.
    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    /// An entry by exact name.
    pub fn entry(&self, name: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// The first entry whose name starts with `prefix`.
    pub fn entry_with_prefix(&self, prefix: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name.starts_with(prefix))
    }

    /// The stored (possibly compressed) bytes of an entry.
    pub fn raw(&self, e: &ZipEntry) -> IoResult<&'a [u8]> {
        if e.flags & FLAG_ENCRYPTED != 0 {
            return Err(IoError::Unsupported(format!(
                "zip entry '{}' is encrypted",
                e.name
            )));
        }
        let mut c = Cursor::new(self.data, to_usize(e.header_offset)?);
        let header = c.take(LOCAL_LEN)?;
        if header[..4] != LOCAL_SIG.to_le_bytes() {
            return Err(err(format!("bad local header for '{}'", e.name)));
        }
        let name_len = u16::from_le_bytes([header[26], header[27]]) as usize;
        let extra_len = u16::from_le_bytes([header[28], header[29]]) as usize;
        c.take(name_len)?;
        c.take(extra_len)?;
        c.take(to_usize(e.compressed_size)?)
            .map_err(|_| err(format!("data of '{}' is truncated", e.name)))
    }

    /// The uncompressed bytes of an entry, checked against its CRC.
    pub fn read(&self, e: &ZipEntry) -> IoResult<Vec<u8>> {
        let raw = self.raw(e)?;
        let data = match e.method {
            Method::Stored => {
                if e.size != e.compressed_size {
                    return Err(err(format!("stored entry '{}' has two sizes", e.name)));
                }
                raw.to_vec()
            }
            Method::Deflate => {
                let bound = e
                    .compressed_size
                    .saturating_mul(MAX_DEFLATE_RATIO)
                    .saturating_add(1024);
                if e.size > bound {
                    return Err(err(format!("entry '{}' claims an impossible size", e.name)));
                }
                miniz_oxide::inflate::decompress_to_vec_with_limit(raw, to_usize(e.size)?)
                    .map_err(|_| err(format!("entry '{}' is corrupt", e.name)))?
            }
            Method::Other(m) => {
                return Err(IoError::Unsupported(format!(
                    "zip entry '{}' uses compression method {m}",
                    e.name
                )));
            }
        };
        if data.len() as u64 != e.size {
            return Err(err(format!("entry '{}' has the wrong size", e.name)));
        }
        if crc32(&data) != e.crc32 {
            return Err(err(format!("entry '{}' fails its CRC check", e.name)));
        }
        Ok(data)
    }

    /// The uncompressed bytes of an entry by name (`None` when absent).
    pub fn read_name(&self, name: &str) -> IoResult<Option<Vec<u8>>> {
        self.entry(name).map(|e| self.read(e)).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(force_zip64: bool) -> Vec<u8> {
        let mut w = ZipWriter::new().force_zip64(force_zip64);
        w.add("a.txt", b"hello", Compression::Stored).unwrap();
        let big: Vec<u8> = (0..100_000u32).map(|i| (i % 7) as u8).collect();
        w.add("dir/big.bin", &big, Compression::Deflate(6)).unwrap();
        w.add("empty", b"", Compression::Deflate(1)).unwrap();
        w.finish()
    }

    #[test]
    fn round_trip() {
        for z64 in [false, true] {
            let bytes = sample(z64);
            assert!(bytes.starts_with(b"PK\x03\x04"));
            let a = ZipArchive::new(&bytes).unwrap();
            let names: Vec<_> = a.entries().iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, ["a.txt", "dir/big.bin", "empty"]);
            assert_eq!(a.read_name("a.txt").unwrap().unwrap(), b"hello");
            let big = a.read_name("dir/big.bin").unwrap().unwrap();
            assert_eq!(big.len(), 100_000);
            assert!(big.iter().enumerate().all(|(i, &b)| b == (i % 7) as u8));
            let e = a.entry("dir/big.bin").unwrap();
            assert_eq!(e.method, Method::Deflate);
            assert!(e.compressed_size < 2000);
            assert_eq!(a.read_name("empty").unwrap().unwrap(), b"");
            assert!(a.read_name("missing").unwrap().is_none());
        }
    }

    #[test]
    fn copy_keeps_compressed_bytes() {
        let bytes = sample(false);
        let a = ZipArchive::new(&bytes).unwrap();
        let mut w = ZipWriter::new();
        w.add("first", b"new", Compression::Stored).unwrap();
        let e = a.entry("dir/big.bin").unwrap();
        w.copy_entry(&a, e).unwrap();
        let out = w.finish();
        let b = ZipArchive::new(&out).unwrap();
        let e2 = b.entry("dir/big.bin").unwrap();
        assert_eq!(b.raw(e2).unwrap(), a.raw(e).unwrap());
        assert_eq!(b.read(e2).unwrap(), a.read(e).unwrap());
    }

    #[test]
    fn duplicate_names_rejected() {
        let mut w = ZipWriter::new();
        w.add("x", b"1", Compression::Stored).unwrap();
        assert!(w.add("x", b"2", Compression::Stored).is_err());
    }

    #[test]
    fn crc_mismatch_detected() {
        let mut bytes = sample(false);
        // "hello" is stored right after the first local header and name.
        let at = LOCAL_LEN + "a.txt".len();
        assert_eq!(&bytes[at..at + 5], b"hello");
        bytes[at] = b'j';
        let a = ZipArchive::new(&bytes).unwrap();
        assert!(a.read_name("a.txt").is_err());
    }

    #[test]
    fn hostile_input_errors() {
        // Garbage, empty, and every truncation of a valid archive.
        assert!(ZipArchive::new(b"").is_err());
        assert!(ZipArchive::new(b"PK\x03\x04 this is not a zip").is_err());
        assert!(ZipArchive::new(&[0xFFu8; 70_000]).is_err());
        let bytes = sample(true);
        for n in 0..bytes.len() {
            if let Ok(a) = ZipArchive::new(&bytes[..n]) {
                for e in a.entries() {
                    let _ = a.read(e);
                }
            }
        }
        // Every single-byte corruption parses or fails cleanly.
        for i in 0..bytes.len() {
            for v in [0x00u8, 0xFF, 0x7F] {
                let mut b = bytes.clone();
                b[i] = v;
                if let Ok(a) = ZipArchive::new(&b) {
                    for e in a.entries() {
                        let _ = a.read(e);
                    }
                }
            }
        }
        // A directory that claims huge counts and sizes.
        let mut eocd = Vec::new();
        put32(&mut eocd, EOCD_SIG);
        put16(&mut eocd, 0);
        put16(&mut eocd, 0);
        put16(&mut eocd, 0xFFFE);
        put16(&mut eocd, 0xFFFE);
        put32(&mut eocd, 0xFFFF_FFF0);
        put32(&mut eocd, 0);
        put16(&mut eocd, 0);
        assert!(ZipArchive::new(&eocd).is_err());
    }

    #[test]
    fn lying_sizes_rejected() {
        let mut w = ZipWriter::new();
        let data = vec![1u8; 1000];
        let e = PreparedEntry::new("x", &data, Compression::Deflate(6));
        // Claim a size far beyond what the compressed bytes can produce.
        w.add_raw("x", e.method, e.crc32, 1 << 40, &e.data).unwrap();
        let bytes = w.finish();
        let a = ZipArchive::new(&bytes).unwrap();
        assert!(a.read_name("x").is_err());
    }
}
