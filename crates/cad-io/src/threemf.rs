//! 3MF reader and writer (3D Manufacturing Format, core specification 1.3
//! plus, for reading, the production extension's `p:path`, which slicers
//! use to put objects in separate
//! model parts).
//!
//! A 3MF package is a ZIP archive. The model part is found through the
//! package relationships (`_rels/.rels`, falling back to
//! `3D/3dmodel.model`). Each `<build><item>` becomes one mesh: the item's
//! object with its components expanded and every transform applied, in
//! millimetres. Elements and attributes of other namespaces (materials,
//! slicer metadata) are ignored. [`write_3mf`] writes one plain object per
//! mesh, in the unit the caller names.

use crate::mesh::{MeshGroup, MeshUnit};
use crate::zip::{Compression, ZipArchive, ZipWriter};
use crate::{ImportResult, ImportedMesh, IoError, IoResult, TriMesh};
use cad_math::Point3;
use roxmltree::Node;
use std::collections::HashMap;

const CORE_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const PRODUCTION_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";
const MODEL_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const DEFAULT_MODEL: &str = "3D/3dmodel.model";

/// Components nested deeper than this are a cycle or an attack.
const MAX_DEPTH: usize = 32;
/// Expanded triangle count above which a file is refused.
const MAX_TRIANGLES: u64 = 250_000_000;

fn err(msg: impl Into<String>) -> IoError {
    IoError::Parse(format!("3mf: {}", msg.into()))
}

/// Affine transform as three rows: `x'_r = m[r][0..3] . (x, y, z) + m[r][3]`.
type Affine = [[f64; 4]; 3];

const IDENTITY: Affine = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// `a ∘ b`: `b` first, then `a`.
fn compose(a: &Affine, b: &Affine) -> Affine {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            let v = (0..3).map(|k| a[r][k] * b[k][c]).sum::<f64>();
            if c == 3 { v + a[r][3] } else { v }
        })
    })
}

fn apply(m: &Affine, p: [f64; 3]) -> Point3 {
    let row = |r: usize| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3];
    Point3::new(row(0), row(1), row(2))
}

/// Parses a 3MF `transform`: twelve numbers `m00 m01 m02 m10 m11 m12 m20
/// m21 m22 m30 m31 m32`, a 4x3 matrix applied to row vectors
/// (`[x y z 1] · M`, so `x' = x·m00 + y·m10 + z·m20 + m30`).
fn parse_transform(s: &str) -> IoResult<Affine> {
    let v: Vec<f64> = s
        .split_ascii_whitespace()
        .map(|t| t.parse::<f64>().ok().filter(|x| x.is_finite()))
        .collect::<Option<_>>()
        .ok_or_else(|| err(format!("bad transform '{s}'")))?;
    if v.len() != 12 {
        return Err(err(format!("transform needs 12 numbers: '{s}'")));
    }
    let m = |r: usize, c: usize| v[3 * r + c];
    Ok(std::array::from_fn(|c| {
        [m(0, c), m(1, c), m(2, c), m(3, c)]
    }))
}

/// Is it a core element called `name` (or one in no namespace)?
fn is(n: &Node<'_, '_>, name: &str) -> bool {
    n.is_element()
        && n.tag_name().name() == name
        && n.tag_name().namespace().is_none_or(|ns| ns == CORE_NS)
}

fn children<'a, 'i>(n: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    n.children().filter(move |c| is(c, name))
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &'a str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is(c, name))
}

fn attr_u32(n: &Node<'_, '_>, name: &str) -> IoResult<u32> {
    let s = n
        .attribute(name)
        .ok_or_else(|| err(format!("<{}> without {name}", n.tag_name().name())))?;
    s.trim()
        .parse()
        .map_err(|_| err(format!("bad {name} '{s}'")))
}

fn attr_f64(n: &Node<'_, '_>, name: &str) -> IoResult<f64> {
    let s = n
        .attribute(name)
        .ok_or_else(|| err(format!("<{}> without {name}", n.tag_name().name())))?;
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| err(format!("bad {name} '{s}'")))
}

/// Part names are absolute in the file (`/3D/x.model`) and relative in the
/// archive.
fn part_name(target: &str) -> String {
    target.trim_start_matches('/').to_string()
}

/// A reference to an object in a model part.
type Key = (String, u32);

struct Component {
    object: Key,
    transform: Affine,
}

#[derive(Default)]
struct Object {
    name: Option<String>,
    positions: Vec<[f64; 3]>,
    indices: Vec<u32>,
    components: Vec<Component>,
}

struct Item {
    object: Key,
    transform: Affine,
    name: Option<String>,
}

struct Part {
    scale: f64,
    objects: HashMap<u32, Object>,
    items: Vec<Item>,
}

fn unit_scale(unit: &str) -> IoResult<f64> {
    Ok(match unit {
        "micron" => 1e-3,
        "millimeter" => 1.0,
        "centimeter" => 10.0,
        "inch" => 25.4,
        "foot" => 304.8,
        "meter" => 1000.0,
        u => return Err(err(format!("unknown unit '{u}'"))),
    })
}

fn parse_part(text: &str, path: &str) -> IoResult<Part> {
    let doc = roxmltree::Document::parse(text).map_err(|e| err(format!("{path}: {e}")))?;
    let model = doc.root_element();
    if !is(&model, "model") {
        return Err(err(format!("{path} is not a 3MF model")));
    }
    let scale = unit_scale(model.attribute("unit").unwrap_or("millimeter"))?;
    let ref_path = |n: &Node<'_, '_>| {
        n.attribute((PRODUCTION_NS, "path"))
            .map(part_name)
            .unwrap_or_else(|| path.to_string())
    };
    let transform = |n: &Node<'_, '_>| match n.attribute("transform") {
        Some(t) => parse_transform(t),
        None => Ok(IDENTITY),
    };
    let mut objects = HashMap::new();
    for res in children(model, "resources") {
        for o in children(res, "object") {
            let id = attr_u32(&o, "id")?;
            let mut obj = Object {
                name: o.attribute("name").map(str::to_string),
                ..Object::default()
            };
            if let Some(mesh) = child(o, "mesh") {
                if let Some(vs) = child(mesh, "vertices") {
                    for v in children(vs, "vertex") {
                        obj.positions.push([
                            attr_f64(&v, "x")?,
                            attr_f64(&v, "y")?,
                            attr_f64(&v, "z")?,
                        ]);
                    }
                }
                let n = obj.positions.len() as u32;
                if let Some(ts) = child(mesh, "triangles") {
                    for t in children(ts, "triangle") {
                        for k in ["v1", "v2", "v3"] {
                            let i = attr_u32(&t, k)?;
                            if i >= n {
                                return Err(err(format!(
                                    "object {id}: triangle vertex {i} out of range ({n} vertices)"
                                )));
                            }
                            obj.indices.push(i);
                        }
                    }
                }
            }
            if let Some(cs) = child(o, "components") {
                for c in children(cs, "component") {
                    obj.components.push(Component {
                        object: (ref_path(&c), attr_u32(&c, "objectid")?),
                        transform: transform(&c)?,
                    });
                }
            }
            objects.insert(id, obj);
        }
    }
    let mut items = Vec::new();
    for b in children(model, "build") {
        for it in children(b, "item") {
            items.push(Item {
                object: (ref_path(&it), attr_u32(&it, "objectid")?),
                transform: transform(&it)?,
                name: it.attribute("partnumber").map(str::to_string),
            });
        }
    }
    Ok(Part {
        scale,
        objects,
        items,
    })
}

/// Finds a part in the archive (OPC part names ignore case).
fn find_part<'z>(zip: &'z ZipArchive<'_>, name: &str) -> Option<&'z crate::zip::ZipEntry> {
    zip.entry(name).or_else(|| {
        zip.entries()
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    })
}

fn read_text(zip: &ZipArchive<'_>, name: &str) -> IoResult<Option<String>> {
    let Some(e) = find_part(zip, name) else {
        return Ok(None);
    };
    let bytes = zip.read(e)?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| err(format!("{name} is not UTF-8")))
}

/// The start part named by the package relationships.
fn start_part(zip: &ZipArchive<'_>) -> IoResult<String> {
    if let Some(rels) = read_text(zip, "_rels/.rels")? {
        let doc =
            roxmltree::Document::parse(&rels).map_err(|e| err(format!("_rels/.rels: {e}")))?;
        for r in doc.descendants().filter(|n| n.has_tag_name("Relationship")) {
            if r.attribute("Type") == Some(MODEL_REL)
                && let Some(t) = r.attribute("Target")
            {
                return Ok(part_name(t));
            }
        }
    }
    if find_part(zip, DEFAULT_MODEL).is_some() {
        return Ok(DEFAULT_MODEL.into());
    }
    zip.entries()
        .iter()
        .find(|e| e.name.to_ascii_lowercase().ends_with(".model"))
        .map(|e| e.name.clone())
        .ok_or_else(|| err("the package has no 3D model part"))
}

struct Package {
    parts: HashMap<String, Part>,
}

impl Package {
    fn object(&self, key: &Key) -> IoResult<&Object> {
        self.parts
            .get(&key.0)
            .and_then(|p| p.objects.get(&key.1))
            .ok_or_else(|| err(format!("object {} not found in {}", key.1, key.0)))
    }

    /// Triangles of an object with its components expanded.
    fn count(&self, key: &Key, depth: usize, memo: &mut HashMap<Key, u64>) -> IoResult<u64> {
        if let Some(&n) = memo.get(key) {
            return Ok(n);
        }
        if depth > MAX_DEPTH {
            return Err(err("components nest too deeply (or form a cycle)"));
        }
        let o = self.object(key)?;
        let mut n = (o.indices.len() / 3) as u64;
        for c in &o.components {
            n = n.saturating_add(self.count(&c.object, depth + 1, memo)?);
        }
        memo.insert(key.clone(), n);
        Ok(n)
    }

    fn emit(&self, key: &Key, xf: &Affine, depth: usize, out: &mut TriMesh) -> IoResult<()> {
        if depth > MAX_DEPTH {
            return Err(err("components nest too deeply (or form a cycle)"));
        }
        let o = self.object(key)?;
        if !o.indices.is_empty() {
            let base = out.positions.len() as u32;
            let start = out.indices.len() / 3;
            out.positions
                .extend(o.positions.iter().map(|&p| apply(xf, p)));
            out.indices.extend(o.indices.iter().map(|&i| i + base));
            out.groups.push(MeshGroup {
                name: o
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("object {}", key.1)),
                start,
                count: o.indices.len() / 3,
            });
        }
        for c in &o.components {
            self.emit(&c.object, &compose(xf, &c.transform), depth + 1, out)?;
        }
        Ok(())
    }

    /// The first name found in an object tree.
    fn name(&self, key: &Key, depth: usize) -> Option<String> {
        let o = self.object(key).ok()?;
        if let Some(n) = o.name.as_ref().filter(|n| !n.trim().is_empty()) {
            return Some(n.clone());
        }
        if depth > MAX_DEPTH {
            return None;
        }
        o.components
            .iter()
            .find_map(|c| self.name(&c.object, depth + 1))
    }
}

/// Reads a 3MF package: one mesh per build item. Items without a name are
/// called `default_name` (numbered when there are several).
pub fn read_3mf(bytes: &[u8], default_name: &str) -> IoResult<ImportResult> {
    let zip = ZipArchive::new(bytes)?;
    let root = start_part(&zip)?;
    let mut parts = HashMap::new();
    let mut queue = vec![root.clone()];
    while let Some(path) = queue.pop() {
        if parts.contains_key(&path) {
            continue;
        }
        let text =
            read_text(&zip, &path)?.ok_or_else(|| err(format!("model part {path} is missing")))?;
        let part = parse_part(&text, &path)?;
        for o in part.objects.values() {
            for c in &o.components {
                if !parts.contains_key(&c.object.0) {
                    queue.push(c.object.0.clone());
                }
            }
        }
        for it in &part.items {
            if !parts.contains_key(&it.object.0) {
                queue.push(it.object.0.clone());
            }
        }
        parts.insert(path, part);
    }
    let pkg = Package { parts };
    let root_part = &pkg.parts[&root];
    let scale = root_part.scale;
    let mut result = ImportResult::default();
    let mut items: Vec<&Item> = root_part.items.iter().collect();
    let fallback: Vec<Item>;
    if items.is_empty() {
        // No build: every object no other object uses.
        let used: std::collections::HashSet<&Key> = pkg
            .parts
            .values()
            .flat_map(|p| p.objects.values())
            .flat_map(|o| o.components.iter().map(|c| &c.object))
            .collect();
        let mut ids: Vec<u32> = root_part
            .objects
            .keys()
            .copied()
            .filter(|&id| !used.contains(&(root.clone(), id)))
            .collect();
        ids.sort_unstable();
        fallback = ids
            .into_iter()
            .map(|id| Item {
                object: (root.clone(), id),
                transform: IDENTITY,
                name: None,
            })
            .collect();
        if !fallback.is_empty() {
            result
                .warnings
                .push("the 3MF has no build items; imported every top-level object".into());
        }
        items = fallback.iter().collect();
    }
    let mut memo = HashMap::new();
    let mut total = 0u64;
    for it in &items {
        total = total.saturating_add(pkg.count(&it.object, 0, &mut memo)?);
    }
    if total > MAX_TRIANGLES {
        return Err(IoError::Unsupported(format!(
            "the 3MF expands to {total} triangles (limit {MAX_TRIANGLES})"
        )));
    }
    let numbered = items.len() > 1;
    for (i, it) in items.iter().enumerate() {
        let mut mesh = TriMesh::default();
        pkg.emit(&it.object, &it.transform, 0, &mut mesh)?;
        if scale != 1.0 {
            for p in &mut mesh.positions {
                *p = Point3::new(p.x * scale, p.y * scale, p.z * scale);
            }
        }
        if mesh.groups.len() < 2 {
            mesh.groups.clear();
        }
        let name = pkg
            .name(&it.object, 0)
            .or_else(|| it.name.clone())
            .unwrap_or_else(|| {
                if numbered {
                    format!("{default_name} {}", i + 1)
                } else {
                    default_name.to_string()
                }
            });
        result.meshes.push(ImportedMesh { name, mesh });
    }
    Ok(result)
}

/// A number as 3MF text: seven decimals at most, no trailing zeros, no
/// negative zero.
fn number(v: f64) -> String {
    let s = format!("{v:.7}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    match s {
        "" | "-0" | "-" => "0".to_string(),
        _ => s.to_string(),
    }
}

/// Text for an XML attribute.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 has no place for the other control characters.
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
 <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
 <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>"#;

/// Writes a 3MF package (core specification 1.3): a ZIP archive of
/// `[Content_Types].xml`, `_rels/.rels` and `3D/3dmodel.model`, with one
/// object and one build item per mesh. The positions are written as they
/// are, in `unit` (the model's `unit` attribute says which). A slicer sees
/// a solid only where neighbouring triangles share their vertices, so the
/// meshes should be welded ([`TriMesh::welded`]) first. Meshes without
/// triangles are left out; none left is an error.
pub fn write_3mf(meshes: &[(String, TriMesh)], unit: MeshUnit) -> IoResult<Vec<u8>> {
    use std::fmt::Write as _;
    let meshes: Vec<&(String, TriMesh)> = meshes.iter().filter(|(_, m)| !m.is_empty()).collect();
    if meshes.is_empty() {
        return Err(IoError::Unsupported("there is nothing to write".into()));
    }
    let triangles: usize = meshes.iter().map(|(_, m)| m.triangle_count()).sum();
    let vertices: usize = meshes.iter().map(|(_, m)| m.positions.len()).sum();
    let mut xml = String::with_capacity(512 + vertices * 56 + triangles * 44);
    // Writing to a String cannot fail.
    let _ = write!(
        xml,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <model unit=\"{}\" xml:lang=\"en-US\" xmlns=\"{CORE_NS}\">\n \
         <metadata name=\"Application\">DeuteriumCAD</metadata>\n <resources>\n",
        unit.threemf_name()
    );
    for (i, (name, mesh)) in meshes.iter().enumerate() {
        let _ = write!(
            xml,
            "  <object id=\"{}\" name=\"{}\" type=\"model\">\n   <mesh>\n    <vertices>\n",
            i + 1,
            escape(name)
        );
        for p in &mesh.positions {
            let _ = writeln!(
                xml,
                "     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>",
                number(p.x),
                number(p.y),
                number(p.z)
            );
        }
        xml.push_str("    </vertices>\n    <triangles>\n");
        for t in mesh.indices.as_chunks::<3>().0 {
            let _ = writeln!(
                xml,
                "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>",
                t[0], t[1], t[2]
            );
        }
        xml.push_str("    </triangles>\n   </mesh>\n  </object>\n");
    }
    xml.push_str(" </resources>\n <build>\n");
    for i in 0..meshes.len() {
        let _ = writeln!(xml, "  <item objectid=\"{}\"/>", i + 1);
    }
    xml.push_str(" </build>\n</model>\n");
    let mut zip = ZipWriter::with_capacity(xml.len() / 3 + 2048);
    zip.add(
        "[Content_Types].xml",
        CONTENT_TYPES.as_bytes(),
        Compression::Deflate(6),
    )?;
    zip.add("_rels/.rels", ROOT_RELS.as_bytes(), Compression::Deflate(6))?;
    zip.add(DEFAULT_MODEL, xml.as_bytes(), Compression::Deflate(6))?;
    Ok(zip.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::{Compression, ZipWriter};

    const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/Metadata/thumb.png" Id="rel0" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"/>
 <Relationship Target="/3D/main.model" Id="rel1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>"#;

    /// A unit cube (corner at the origin) as 3MF vertices and triangles.
    fn cube_mesh() -> String {
        let mut s = String::from("<mesh><vertices>");
        for i in 0..8 {
            let (x, y, z) = (i & 1, (i >> 1) & 1, (i >> 2) & 1);
            s += &format!(r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
        }
        s += "</vertices><triangles>";
        let quads = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        for q in quads {
            s += &format!(r#"<triangle v1="{}" v2="{}" v3="{}"/>"#, q[0], q[1], q[2]);
            s += &format!(r#"<triangle v1="{}" v2="{}" v3="{}"/>"#, q[0], q[2], q[3]);
        }
        s + "</triangles></mesh>"
    }

    fn package(main: &str, extra: &[(&str, String)]) -> Vec<u8> {
        let mut w = ZipWriter::new();
        w.add("[Content_Types].xml", b"<Types/>", Compression::Deflate(6))
            .unwrap();
        w.add("_rels/.rels", RELS.as_bytes(), Compression::Deflate(6))
            .unwrap();
        w.add("3D/main.model", main.as_bytes(), Compression::Deflate(6))
            .unwrap();
        for (name, text) in extra {
            w.add(name, text.as_bytes(), Compression::Deflate(6))
                .unwrap();
        }
        w.finish()
    }

    fn bbox(m: &TriMesh) -> ([f64; 3], [f64; 3]) {
        let b = m.bbox();
        ([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z])
    }

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
    }

    #[test]
    fn items_components_units_and_parts() {
        let main = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="centimeter" xml:lang="en-US"
  xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"
  xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06"
  xmlns:x="urn:example:vendor" requiredextensions="p">
 <metadata name="Title">test</metadata>
 <x:settings anything="1"/>
 <resources>
  <basematerials id="9"><base name="red" displaycolor="FF0000"/></basematerials>
  <object id="1" name="Cube" type="model" x:flag="2">{cube}</object>
  <object id="2" type="model">
   <components>
    <component objectid="1" transform="1 0 0 0 1 0 0 0 1 10 0 0"/>
    <component objectid="1" transform="0 1 0 -1 0 0 0 0 1 0 0 5"/>
   </components>
  </object>
  <object id="3" type="model">
   <components>
    <component p:path="/3D/Objects/other.model" objectid="7"
      transform="2 0 0 0 2 0 0 0 2 0 0 0"/>
   </components>
  </object>
 </resources>
 <build>
  <item objectid="1" transform="1 0 0 0 1 0 0 0 1 0 0 3"/>
  <item objectid="2" partnumber="pair"/>
  <item objectid="3"/>
 </build>
</model>"#,
            cube = cube_mesh()
        );
        let other = format!(
            r#"<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
 <resources><object id="7" name="Far">{}</object></resources><build/></model>"#,
            cube_mesh()
        );
        let bytes = package(&main, &[("3D/Objects/other.model", other)]);
        let r = read_3mf(&bytes, "pkg").unwrap();
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert_eq!(r.meshes.len(), 3);

        // Item 1: the cube moved up 3 cm, in millimetres.
        let a = &r.meshes[0];
        assert_eq!(a.name, "Cube");
        assert_eq!(a.mesh.triangle_count(), 12);
        let (lo, hi) = bbox(&a.mesh);
        assert!(close(lo, [0.0, 0.0, 30.0]) && close(hi, [10.0, 10.0, 40.0]));
        assert!((a.mesh.volume() - 1000.0).abs() < 1e-6);

        // Item 2: two instances, one moved 10 cm along x, one turned 90
        // degrees about z (x' = -y, y' = x) and lifted 5 cm.
        let b = &r.meshes[1];
        assert_eq!(b.name, "Cube", "the first named object in the tree");
        assert_eq!(b.mesh.triangle_count(), 24);
        assert_eq!(b.mesh.groups.len(), 2);
        let (lo, hi) = bbox(&b.mesh);
        assert!(close(lo, [-10.0, 0.0, 0.0]), "{lo:?}");
        assert!(close(hi, [110.0, 10.0, 60.0]), "{hi:?}");
        assert!((b.mesh.volume() - 2000.0).abs() < 1e-6);

        // Item 3: an object in another part, scaled 2x.
        let c = &r.meshes[2];
        assert_eq!(c.name, "Far");
        let (lo, hi) = bbox(&c.mesh);
        assert!(close(lo, [0.0; 3]) && close(hi, [20.0; 3]), "{hi:?}");
    }

    #[test]
    fn default_part_and_unnamed_items() {
        let main = format!(
            r#"<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
 <resources><object id="5">{}</object></resources>
 <build><item objectid="5"/><item objectid="5" transform="1 0 0 0 1 0 0 0 1 5 0 0"/></build>
</model>"#,
            cube_mesh()
        );
        let mut w = ZipWriter::new();
        w.add("3D/3dmodel.model", main.as_bytes(), Compression::Stored)
            .unwrap();
        let r = read_3mf(&w.finish(), "part").unwrap();
        let names: Vec<_> = r.meshes.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["part 1", "part 2"]);
        assert!(r.meshes[0].mesh.groups.is_empty());
    }

    #[test]
    fn malformed_files_error() {
        let ns = r#"xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02""#;
        let obj = |body: &str| {
            format!(
                "<model {ns}><resources><object id=\"1\">{body}</object></resources><build><item objectid=\"1\"/></build></model>"
            )
        };
        let cases = [
            "not xml".to_string(),
            obj("<mesh><vertices><vertex x=\"0\" y=\"0\"/></vertices></mesh>"),
            obj("<mesh><vertices><vertex x=\"0\" y=\"0\" z=\"nan\"/></vertices></mesh>"),
            obj(
                "<mesh><vertices><vertex x=\"0\" y=\"0\" z=\"0\"/></vertices><triangles><triangle v1=\"0\" v2=\"0\" v3=\"9\"/></triangles></mesh>",
            ),
            format!("<model {ns}><build><item objectid=\"4\"/></build></model>"),
            format!("<model {ns} unit=\"parsec\"/>"),
            format!(
                "<model {ns}><build><item objectid=\"1\" transform=\"1 2 3\"/></build></model>"
            ),
            // A cycle.
            format!(
                "<model {ns}><resources><object id=\"1\"><components><component objectid=\"2\"/></components></object><object id=\"2\"><components><component objectid=\"1\"/></components></object></resources><build><item objectid=\"1\"/></build></model>"
            ),
            // Components in a part that is not there.
            obj(
                "<components><component xmlns:p=\"http://schemas.microsoft.com/3dmanufacturing/production/2015/06\" p:path=\"/3D/none.model\" objectid=\"1\"/></components>",
            ),
            format!("<!DOCTYPE x [<!ENTITY a \"aaaa\">]><model {ns}/>"),
        ];
        for c in &cases {
            assert!(read_3mf(&package(c, &[]), "x").is_err(), "{c}");
        }
        assert!(read_3mf(b"PK\x03\x04", "x").is_err());
        assert!(read_3mf(b"", "x").is_err());
        let mut w = ZipWriter::new();
        w.add("readme.txt", b"hi", Compression::Stored).unwrap();
        assert!(read_3mf(&w.finish(), "x").is_err());
    }

    #[test]
    fn exponential_instancing_is_refused() {
        // Each object uses the next one twice: 2^30 cubes.
        let ns = r#"xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02""#;
        let mut objects = format!("<object id=\"30\">{}</object>", cube_mesh());
        for i in 0..30 {
            objects += &format!(
                "<object id=\"{i}\"><components><component objectid=\"{n}\"/>\
                 <component objectid=\"{n}\"/></components></object>",
                n = i + 1
            );
        }
        let model = format!(
            "<model {ns}><resources>{objects}</resources><build><item objectid=\"0\"/></build></model>"
        );
        assert!(read_3mf(&package(&model, &[]), "x").is_err());
    }

    /// The user's slicer-written 3MF (production extension, objects in a
    /// separate part) against the STL of the same part, both read straight
    /// from the download's ZIP.
    #[test]
    #[ignore = "needs the user's download"]
    fn decking_matches_its_stl() {
        let path = r"C:\Users\jnlx16\Downloads\HO Scale Mobile Home One - 7420040.zip";
        let Ok(outer) = std::fs::read(path) else {
            eprintln!("{path} not found; skipped");
            return;
        };
        let zip = ZipArchive::new(&outer).unwrap();
        let threemf = zip.read_name("files/Decking.3mf").unwrap().unwrap();
        let stl = zip.read_name("files/Decking.stl").unwrap().unwrap();
        let r = read_3mf(&threemf, "Decking").unwrap();
        let s = crate::read_stl(&stl).unwrap();
        assert_eq!(r.meshes.len(), 1);
        let m = &r.meshes[0].mesh;
        eprintln!(
            "Decking.3mf: '{}', {} triangles, {} vertices; Decking.stl: {} triangles, {} vertices",
            r.meshes[0].name,
            m.triangle_count(),
            m.positions.len(),
            s.triangle_count(),
            s.positions.len()
        );
        // The slicer re-triangulated the part on import (1706 triangles
        // against the STL's 442), so compare the shapes, not the counts.
        assert!(m.triangle_count() >= s.triangle_count());
        let (a, b) = (m.bbox(), s.bbox());
        let da = a.max - a.min;
        let db = b.max - b.min;
        eprintln!(
            "size {da:?} vs {db:?}; volume {} vs {}",
            m.volume(),
            s.volume()
        );
        // The slicer also rounded and repaired it: sizes agree to a few
        // microns and volumes to half a percent. The build item puts it on
        // the plate (bottom at z = 0).
        assert!((da - db).length() < 1e-2, "{a:?} vs {b:?}");
        assert!((m.volume() - s.volume()).abs() < 1e-2 * s.volume().abs());
        assert!(a.min.z.abs() < 1e-6);
    }
}
