//! INSERT > Canvas and Decal: an image file placed on a plane or a face, an
//! `Image` timeline feature that shows in the view.

use super::*;
use cad_doc::{GeomRef, ImageFeature, ImageKind};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let kind = match name {
        "insert.canvas" => ImageKind::Canvas,
        "insert.decal" => ImageKind::Decal,
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    let (bytes, source) = image_bytes(args)?;
    let target = match (get(args, "plane"), get(args, "face"), kind) {
        (Some(p), _, _) => construct::geom_of(s, p)?,
        (None, Some(f), _) => construct::geom_of(s, &json!({ "face": f }))?,
        (None, None, ImageKind::Canvas) => match s.selection.faces.first() {
            Some(f) => GeomRef::Face {
                body: BodyRef(f.body),
                name: f.name,
            },
            None => construct::geom_of(s, &json!("XY"))?,
        },
        (None, None, ImageKind::Decal) => match s.selection.faces.first() {
            Some(f) => GeomRef::Face {
                body: BodyRef(f.body),
                name: f.name,
            },
            None => {
                return Err(ApiError::InvalidParam(
                    "'face': the face the decal goes on (or select it)".into(),
                ));
            }
        },
    };
    let mut im = ImageFeature {
        kind,
        source,
        image: cad_doc::BlobId(0),
        pixels: [1, 1],
        target,
        offset: ["0 mm".into(), "0 mm".into()],
        width: "100 mm".into(),
        angle: "0 deg".into(),
        opacity: if kind == ImageKind::Canvas { 0.5 } else { 1.0 },
        flip: false,
        through: false,
    };
    edit(&mut im, None, args)?;
    let id = s
        .document
        .add_image(bytes, im)
        .map_err(ApiError::InvalidParam)?;
    finish_feature(s, id)
}

/// The image: `path` (a PNG or JPEG file) or `base64` (its bytes).
fn image_bytes(args: &Value) -> ApiResult<(Vec<u8>, String)> {
    if let Some(p) = str_opt(args, "path")? {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let bytes = std::fs::read(p)
                .map_err(|e| ApiError::InvalidParam(format!("cannot read '{p}': {e}")))?;
            let name = std::path::Path::new(p)
                .file_name()
                .map_or_else(|| p.to_string(), |n| n.to_string_lossy().into_owned());
            return Ok((bytes, name));
        }
        #[cfg(target_arch = "wasm32")]
        return Err(ApiError::InvalidParam(format!(
            "files cannot be read by path here; pass 'base64' ({p})"
        )));
    }
    if let Some(b) = str_opt(args, "base64")? {
        let bytes = base64_decode(b)
            .ok_or_else(|| ApiError::InvalidParam("'base64' is not valid base64".into()))?;
        let name = str_opt(args, "name")?.unwrap_or("image").to_string();
        return Ok((bytes, name));
    }
    Err(ApiError::InvalidParam(
        "'path': the PNG or JPEG file (or 'base64': its bytes)".into(),
    ))
}

/// Standard base64 (padding and whitespace allowed).
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Parses a new target from `feature.edit` changes.
pub(super) fn ref_changes(s: &Session, changes: &Value) -> ApiResult<Option<GeomRef>> {
    match (get(changes, "plane"), get(changes, "face")) {
        (Some(p), _) => Ok(Some(construct::geom_of(s, p)?)),
        (None, Some(f)) => Ok(Some(construct::geom_of(s, &json!({ "face": f }))?)),
        (None, None) => Ok(None),
    }
}

/// Applies the placement keys of a Canvas or Decal.
pub(super) fn edit(im: &mut ImageFeature, target: Option<&GeomRef>, args: &Value) -> ApiResult<()> {
    if let Some(t) = target {
        im.target = t.clone();
    }
    if let Some(w) = expr_opt(args, "width")? {
        im.width = w;
    }
    if let Some(a) = expr_opt(args, "angle")? {
        im.angle = a;
    }
    match get(args, "offset") {
        None => {}
        Some(Value::Array(a)) if a.len() == 2 => {
            for (k, v) in a.iter().enumerate() {
                im.offset[k] = expr_of(v, "offset")?;
            }
        }
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'offset' is [x, y] along the plane".into(),
            ));
        }
    }
    for (k, key) in ["offset_x", "offset_y"].iter().enumerate() {
        if let Some(e) = expr_opt(args, key)? {
            im.offset[k] = e;
        }
    }
    if let Some(p) = f64_opt(args, "opacity_percent")? {
        if !(0.0..=100.0).contains(&p) {
            return Err(ApiError::InvalidParam(
                "'opacity_percent' is from 0 to 100".into(),
            ));
        }
        im.opacity = p / 100.0;
    }
    if let Some(o) = f64_opt(args, "opacity")? {
        // 0..1, or a percentage.
        let o = if o > 1.0 { o / 100.0 } else { o };
        if !(0.0..=1.0).contains(&o) {
            return Err(ApiError::InvalidParam(
                "'opacity' is from 0 to 1 (or 0 to 100 %)".into(),
            ));
        }
        im.opacity = o;
    }
    im.flip = bool_opt(args, "flip", im.flip)?;
    im.through = bool_opt(args, "through", im.through)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_decodes_with_and_without_padding() {
        assert_eq!(super::base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(super::base64_decode("aGVsbG8").unwrap(), b"hello");
        assert_eq!(super::base64_decode("aGk=\n").unwrap(), b"hi");
        assert!(super::base64_decode("a*b").is_none());
    }
}
