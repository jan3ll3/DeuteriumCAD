//! INSERT > Canvas and Decal in the application (their dialogs are tool
//! dialogs, `crate::tool_dialog`: the face or plane, then the image file):
//! decoding images for the view, and the textured triangles the renderer
//! draws for each Image feature.

use crate::app::CadApp;
use crate::render::{FrameData, ImageDraw, ImageUpload, ImageVertex};
use cad_doc::{BlobId, FeatureKind, ImageKind};
use cad_math::{Frame, Point3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Longest side of an image sent to the GPU (bigger pictures are reduced).
const MAX_SIDE: u32 = 2048;

/// An image decoded to RGBA (rows top to bottom).
#[derive(Clone, Debug)]
pub struct Decoded {
    /// Size in pixels.
    pub size: [u32; 2],
    /// RGBA8 pixels.
    pub rgba: Arc<Vec<u8>>,
}

/// Decoded images by blob, and which are on the GPU.
#[derive(Default)]
pub struct ImageCache {
    decoded: HashMap<BlobId, Option<Decoded>>,
    uploaded: HashSet<u64>,
}

/// The renderer's key of an image.
fn key_of(id: BlobId) -> u64 {
    (id.0 as u64) ^ ((id.0 >> 64) as u64).rotate_left(17) | 1 << 63
}

/// Decodes a PNG or JPEG file to RGBA, reduced to [`MAX_SIDE`].
pub fn decode(bytes: &[u8]) -> Option<Decoded> {
    let (w, h, rgba) = if bytes.starts_with(b"\x89PNG") {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = dec.read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        let px = (info.width * info.height) as usize;
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buf[..px * 4].to_vec(),
            png::ColorType::Rgb => buf[..px * 3]
                .chunks(3)
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => buf[..px * 2]
                .chunks(2)
                .flat_map(|c| [c[0], c[0], c[0], c[1]])
                .collect(),
            png::ColorType::Grayscale => buf[..px].iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => return None,
        };
        (info.width, info.height, rgba)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        use zune_jpeg::zune_core::bytestream::ZCursor;
        use zune_jpeg::zune_core::colorspace::ColorSpace;
        use zune_jpeg::zune_core::options::DecoderOptions;
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut dec = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        let rgba = dec.decode().ok()?;
        let info = dec.info()?;
        (info.width as u32, info.height as u32, rgba)
    } else {
        return None;
    };
    if w == 0 || h == 0 || rgba.len() != (w * h * 4) as usize {
        return None;
    }
    Some(reduce(w, h, rgba))
}

/// Box-filters an image down so its longest side is at most [`MAX_SIDE`].
fn reduce(w: u32, h: u32, rgba: Vec<u8>) -> Decoded {
    let f = w.max(h).div_ceil(MAX_SIDE).max(1);
    if f == 1 {
        return Decoded {
            size: [w, h],
            rgba: Arc::new(rgba),
        };
    }
    let (nw, nh) = (w / f, h / f);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0u32; 4];
            for dy in 0..f {
                for dx in 0..f {
                    let i = (((y * f + dy) * w + x * f + dx) * 4) as usize;
                    for k in 0..4 {
                        acc[k] += rgba[i + k] as u32;
                    }
                }
            }
            let o = ((y * nw + x) * 4) as usize;
            for k in 0..4 {
                out[o + k] = (acc[k] / (f * f)) as u8;
            }
        }
    }
    Decoded {
        size: [nw, nh],
        rgba: Arc::new(out),
    }
}

/// An image to draw: its frame and size, and how.
struct Placed {
    blob: BlobId,
    frame: Frame,
    size: [f64; 2],
    opacity: f32,
    flip: bool,
    through: bool,
    decal: Option<(cad_doc::BodyId, cad_brep::TopoName)>,
}

fn placed(app: &CadApp) -> Vec<Placed> {
    let doc = &app.session.document;
    let active = doc.def().active_count();
    doc.def().features[..active]
        .iter()
        .filter(|f| !f.suppressed && !doc.is_feature_hidden(f.id))
        .filter_map(|f| {
            let FeatureKind::Image(im) = &f.kind else {
                return None;
            };
            let r = doc.result(f.id)?;
            let frame = r.plane?;
            let metric = |n: &str| r.metrics.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let decal = match (&im.kind, &im.target) {
                (ImageKind::Decal, cad_doc::GeomRef::Face { body, name }) => Some((body.0, *name)),
                _ => None,
            };
            Some(Placed {
                blob: im.image,
                frame,
                size: [metric("width")?, metric("height")?],
                opacity: im.opacity as f32,
                flip: im.flip,
                through: im.through && im.kind == ImageKind::Canvas,
                decal,
            })
        })
        .collect()
}

/// The image coordinates of a point: (0, 0) top left, (1, 1) bottom right.
fn uv_of(p: &Placed, q: Point3) -> [f32; 2] {
    let d = q - p.frame.origin;
    let mut u = d.dot(p.frame.x) / p.size[0] + 0.5;
    let v = 0.5 - d.dot(p.frame.y) / p.size[1];
    if p.flip {
        u = 1.0 - u;
    }
    [u as f32, v as f32]
}

fn f3(p: cad_math::DVec3) -> [f32; 3] {
    [p.x as f32, p.y as f32, p.z as f32]
}

/// Adds the frame's canvases and decals (and the images they need on the
/// GPU).
pub fn frame_images(app: &mut CadApp, frame: &mut FrameData) {
    let list = placed(app);
    if list.is_empty() {
        return;
    }
    for p in &list {
        let key = key_of(p.blob);
        let decoded = app
            .images
            .decoded
            .entry(p.blob)
            .or_insert_with(|| match app.session.document.def().blob(p.blob) {
                Some(cad_doc::Blob::Image(bytes)) => decode(bytes),
                _ => None,
            })
            .clone();
        let Some(img) = decoded else {
            continue;
        };
        frame.image_keep.push(key);
        if app.images.uploaded.insert(key) {
            frame.image_uploads.push(ImageUpload {
                key,
                size: img.size,
                rgba: img.rgba.clone(),
            });
        }
        let mut draw = ImageDraw {
            key,
            through: p.through,
            ..Default::default()
        };
        match p.decal {
            None => {
                let (hx, hy) = (p.frame.x * (p.size[0] / 2.0), p.frame.y * (p.size[1] / 2.0));
                let o = p.frame.origin;
                for q in [o - hx + hy, o + hx + hy, o + hx - hy, o - hx - hy] {
                    draw.vertices.push(ImageVertex {
                        pos: f3(q),
                        normal: f3(p.frame.z),
                        uv: uv_of(p, q),
                        params: [p.opacity, 0.0],
                    });
                }
                draw.indices = vec![0, 1, 2, 0, 2, 3];
            }
            Some((body, name)) => {
                // The face's triangles that face the decal and reach into
                // the picture; the shader drops what lies outside it.
                let Some(c) = app.scene.bodies.get(&body) else {
                    continue;
                };
                let Some(fid) = c.body.face_by_name(name) else {
                    continue;
                };
                let reach = p.size[0].hypot(p.size[1]);
                for fm in c.mesh.faces.iter().filter(|m| m.face == Some(fid)) {
                    let base = draw.vertices.len() as u32;
                    for (q, n) in fm.positions.iter().zip(&fm.normals) {
                        draw.vertices.push(ImageVertex {
                            pos: f3(*q),
                            normal: f3(*n),
                            uv: uv_of(p, *q),
                            params: [p.opacity, 1.0],
                        });
                    }
                    for t in fm.indices.chunks(3) {
                        let facing = t
                            .iter()
                            .all(|&i| fm.normals[i as usize].dot(p.frame.z) > 0.05);
                        let near = t
                            .iter()
                            .any(|&i| fm.positions[i as usize].distance(p.frame.origin) < reach);
                        if facing && near {
                            draw.indices.extend(t.iter().map(|i| i + base));
                        }
                    }
                }
            }
        }
        if !draw.indices.is_empty() {
            frame.image_draws.push(draw);
        }
    }
    // Images no longer drawn leave the GPU.
    let keep: HashSet<u64> = frame.image_keep.iter().copied().collect();
    app.images.uploaded.retain(|k| keep.contains(k));
}

#[cfg(test)]
mod tests;
