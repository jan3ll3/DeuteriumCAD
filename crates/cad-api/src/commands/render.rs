//! Photographic renders: the visible bodies path traced with their
//! appearances under a sky and sun, written as a PNG (the RENDER
//! workspace, local render).

use super::*;
use crate::render::RenderScene;

pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let path = resolve_path(s, str_req(args, "path")?);
    let width = f64_opt(args, "width")?.unwrap_or(800.0).clamp(16.0, 4096.0) as usize;
    let height = f64_opt(args, "height")?
        .unwrap_or(600.0)
        .clamp(16.0, 4096.0) as usize;
    let samples = f64_opt(args, "samples")?.unwrap_or(64.0).clamp(1.0, 4096.0) as usize;
    let bounces = f64_opt(args, "bounces")?.unwrap_or(4.0).clamp(0.0, 16.0) as usize;
    let view = match get(args, "view") {
        None => cad_render::View::home(),
        Some(Value::String(v)) => match v.to_ascii_lowercase().as_str() {
            "home" | "iso" => cad_render::View::home(),
            "front" => cad_render::View::along(Vec3::Y),
            "back" => cad_render::View::along(-Vec3::Y),
            "right" => cad_render::View::along(-Vec3::X),
            "left" => cad_render::View::along(Vec3::X),
            "top" => cad_render::View::along(-Vec3::Z),
            "bottom" => cad_render::View::along(Vec3::Z),
            other => {
                return Err(ApiError::InvalidParam(format!(
                    "unknown view '{other}' (home, front, back, left, right, top, bottom, or a direction)"
                )));
            }
        },
        Some(_) => cad_render::View::along(
            vec3_req(args, "view")?
                .try_normalize()
                .ok_or_else(|| ApiError::InvalidParam("'view' must not be zero".into()))?,
        ),
    };
    let scene = RenderScene::visible_bodies(s);
    if scene.is_empty() {
        return Err(ApiError::State("there is nothing to render".into()));
    }
    let opts = cad_render::TraceOptions {
        width,
        height,
        view,
        samples,
        bounces,
        ground: bool_opt(args, "ground", true)?,
        ..Default::default()
    };
    let start = std::time::Instant::now();
    let image = scene.trace(&opts);
    let png = image.to_png();
    std::fs::write(&path, &png)
        .map_err(|e| ApiError::Failed(format!("cannot write {}: {e}", path.display())))?;
    Ok(json!({
        "path": path.display().to_string(),
        "width": width,
        "height": height,
        "samples": samples,
        "bodies": scene.len(),
        "seconds": (start.elapsed().as_secs_f64() * 100.0).round() / 100.0,
        "bytes": png.len(),
    }))
}
