//! Hover and selection highlights as the renderer is given them
//! (`crate::highlight`, `docs/behaviour/solid-modify-construct.md`
//! 7.4, SEL-42 to SEL-48) and, where a GPU adapter is available, as it
//! draws them: a face tinted over itself and an edge drawn thick.
//!
//! Before the highlight pipeline a hovered or selected face was a second
//! draw of the face's triangles through the face pipeline, whose `Less`
//! depth test rejects every fragment a triangle drawn a second time at the
//! same depth makes: the frame data said "hover colour" and the screen
//! never changed. [`gpu_a_tint_shows_where_a_second_face_draw_did_not`]
//! renders both ways.

use super::*;
use crate::app::colors;
use crate::appearance::{Highlight, ThemePreset};
use crate::highlight::{Mark, wide_segments};
use crate::selection_tests::{click_3d, edge_ref, hover_at, scene, screen};
use cad_math::DVec3;
use egui::Modifiers;

const W: u32 = 64;
const H: u32 = 48;

fn rgb(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

/// Renders `frame` offscreen at `W` × `H` through the renderer and returns
/// the resolved RGBA8 pixels, rows top to bottom; `None` without a GPU
/// adapter (CI machines), with a note.
fn render_offscreen(frame: &FrameData) -> Option<Vec<u8>> {
    let instance = wgpu::Instance::default();
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    })) else {
        eprintln!("no wgpu adapter available; skipping the pixel check");
        return None;
    };
    let Ok((device, queue)) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
    else {
        eprintln!("no wgpu device; skipping the pixel check");
        return None;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&device, format);
    let size = wgpu::Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let texture = |samples: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let msaa = texture(MSAA_SAMPLES, format, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let resolved = texture(
        1,
        format,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let depth = texture(
        MSAA_SAMPLES,
        DEPTH_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    let (msaa_view, resolved_view, depth_view) = (
        msaa.create_view(&Default::default()),
        resolved.create_view(&Default::default()),
        depth.create_view(&Default::default()),
    );
    renderer.upload(&device, &queue, frame);
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("highlight test"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &msaa_view,
                depth_slice: None,
                resolve_target: Some(&resolved_view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut pass = pass.forget_lifetime();
        renderer.draw(&mut pass, frame);
    }
    // 64 pixels of 4 bytes: rows already 256-byte aligned.
    let row = W * 4;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("read back"),
        size: (row * H) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &resolved,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(H),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let pixels = buffer.get_mapped_range(..).ok()?.to_vec();
    Some(pixels)
}

fn pixel(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

/// A body: a square in the default body colour filling the view, facing an
/// orthographic camera (the identity projection).
fn square_frame() -> FrameData {
    let v = |x: f32, y: f32| MeshVertex {
        pos: [x, y, 0.5],
        normal: [0.0, 0.0, -1.0],
        color: [0.0; 4],
    };
    let id = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    FrameData {
        view_proj: id,
        eye: [0.0, 0.0, -5.0],
        light: [0.0, 0.0, -1.0],
        forward: [0.0, 0.0, 1.0],
        ortho: true,
        background: [0.1, 0.1, 0.1],
        uploads: vec![MeshUpload {
            key: 1,
            vertices: vec![v(-1.0, -1.0), v(1.0, -1.0), v(1.0, 1.0), v(-1.0, 1.0)],
            indices: vec![0, 1, 2, 0, 2, 3],
            edges: Vec::new(),
        }],
        keep: vec![1],
        objects: vec![
            ObjectUniform::plain([1.0; 4], 0.0),
            ObjectUniform::plain(colors::BODY, 0.0),
        ],
        draws: vec![MeshDraw {
            key: 1,
            object: 1,
            range: None,
        }],
        shaded: true,
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        viewport_px: [W as f32, H as f32],
        ..Default::default()
    }
}

#[test]
fn gpu_a_tint_shows_where_a_second_face_draw_did_not() {
    let hl = Highlight::BLUES;
    let tint = MeshDraw {
        key: 1,
        object: 2,
        range: Some(0..6),
    };
    // The old way: the selected face drawn again through the face pipeline.
    let mut old = square_frame();
    old.objects.push(ObjectUniform::plain(hl.selected, 0.0));
    old.draws.push(tint.clone());
    // Now: the tint through the highlight pipeline.
    let mut new = square_frame();
    new.objects.push(ObjectUniform::plain(hl.selected, 0.0));
    new.highlights.push(tint);
    let (Some(before), Some(after)) = (render_offscreen(&old), render_offscreen(&new)) else {
        return;
    };
    let (a, b) = (pixel(&before, W / 2, H / 2), pixel(&after, W / 2, H / 2));
    // The second draw failed the depth test: the face kept the body grey.
    assert!(a[0] > 170 && a[2] > 170, "the old frame: {a:?}");
    // The tint shows, blue over the grey.
    assert!(b[0] < 130 && b[2] > 215, "tinted: {b:?}");
    assert!(b[2] as i32 - b[0] as i32 > 100, "blue: {b:?}");
}

#[test]
fn gpu_a_wide_line_is_as_wide_as_it_is_asked_to_be() {
    let mut f = square_frame();
    push_wide_polyline(
        &mut f.wide_lines,
        &[[-0.8, 0.0, 0.5], [0.8, 0.0, 0.5]],
        [1.0, 0.0, 0.0, 1.0],
        9.0,
        false,
    );
    let Some(px) = render_offscreen(&f) else {
        return;
    };
    let red = |p: [u8; 4]| p[0] > 200 && p[1] < 90 && p[2] < 90;
    // Nine pixels across the middle row, over the body; the body beyond.
    for y in H / 2 - 3..=H / 2 + 3 {
        assert!(
            red(pixel(&px, W / 2, y)),
            "row {y}: {:?}",
            pixel(&px, W / 2, y)
        );
    }
    for y in [H / 2 - 9, H / 2 + 9] {
        assert!(
            !red(pixel(&px, W / 2, y)),
            "row {y}: {:?}",
            pixel(&px, W / 2, y)
        );
    }
}

#[test]
fn a_wide_polyline_is_two_triangles_a_segment_carrying_its_width() {
    let mut out = Vec::new();
    let pts = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 2.0, 0.0]];
    push_wide_polyline(&mut out, &pts, [0.1, 0.2, 0.3, 1.0], 4.0, true);
    assert_eq!(out.len(), 12);
    for (k, q) in out.as_chunks::<6>().0.iter().enumerate() {
        assert!(q.iter().all(|v| v.a == pts[k] && v.b == pts[k + 1]));
        assert!(q.iter().all(|v| v.color == [0.1, 0.2, 0.3, 1.0]));
        assert!(q.iter().all(|v| v.params[2] == 4.0 && v.params[3] == 1.0));
        // The four corners: each end on each side.
        for corner in [[0.0, -1.0], [0.0, 1.0], [1.0, -1.0], [1.0, 1.0]] {
            assert!(
                q.iter()
                    .any(|v| v.params[0] == corner[0] && v.params[1] == corner[1])
            );
        }
    }
}

/// sRGB relative luminance.
fn luminance(c: [f32; 3]) -> f32 {
    let lin = |x: f32| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y) = (luminance(a) + 0.05, luminance(b) + 0.05);
    x.max(y) / x.min(y)
}

#[test]
fn sel_48_every_theme_keeps_its_highlights_clear_of_its_canvas_and_the_bodies() {
    // A tint laid over `base` by its alpha.
    let over = |t: [f32; 4], base: [f32; 3]| -> [f32; 3] {
        [
            base[0] * (1.0 - t[3]) + t[0] * t[3],
            base[1] * (1.0 - t[3]) + t[1] * t[3],
            base[2] * (1.0 - t[3]) + t[2] * t[3],
        ]
    };
    let distance = |a: [f32; 3], b: [f32; 3]| {
        a.into_iter()
            .zip(b)
            .map(|(x, y)| (x - y).powi(2))
            .sum::<f32>()
            .sqrt()
    };
    let body = rgb(colors::BODY);
    for theme in ThemePreset::ALL {
        let hl = theme.highlight();
        let canvas = theme.viewport();
        let name = theme.name();
        // Edge lines read against the canvas (silhouette edges lie on it).
        for (what, c) in [("selected", hl.edge_selected), ("hovered", hl.edge_hover)] {
            let k = contrast(rgb(c), canvas);
            assert!(k >= 3.0, "{name}: {what} edge contrast {k}");
        }
        assert!(hl.edge_hover_width >= 2.5 && hl.edge_selected_width >= hl.edge_hover_width);
        // Theme-coloured tints remain distinguishable from the neutral body
        // and from one another, including warm and light-theme accents.
        let (h, s) = (over(hl.hover, body), over(hl.selected, body));
        assert!(distance(h, body) > 0.08, "{name}: hover {h:?}");
        assert!(distance(s, body) > 0.08, "{name}: selected {s:?}");
        assert!(distance(h, s) > 0.08, "{name}: hover and selection differ");
        assert!(
            luminance(h) > luminance(s),
            "{name}: the hover is the lighter"
        );
        // Profiles: the selected tint stronger than the hovered one.
        assert!(hl.profile_hover.a() < hl.profile_selected.a(), "{name}");
    }
}

#[test]
fn sel_44_hovered_and_selected_edges_are_thick_lines() {
    let mut s = scene();
    let hl = s.app.appearance.theme.highlight();
    let p = DVec3::new(15.0, 0.0, 10.0);
    let e = edge_ref(&s.app, s.bx, p);
    let at = screen(&s.app, p);
    hover_at(&mut s.h, &mut s.app, at);
    let on_edge = |a: [f32; 3]| a[1].abs() < 1e-3 && (a[2] - 10.0).abs() < 1e-3;
    let frame = s.app.build_frame();
    let segs = wide_segments(&frame);
    assert!(!segs.is_empty(), "the hovered edge is drawn thick");
    assert!(segs.iter().all(|(a, b, c, w)| on_edge(*a)
        && on_edge(*b)
        && *c == hl.edge_hover
        && *w == hl.edge_hover_width));
    click_3d(&mut s.h, &mut s.app, p, Modifiers::NONE);
    assert_eq!(s.app.session.selection.edges, vec![e]);
    let frame = s.app.build_frame();
    let segs = wide_segments(&frame);
    assert!(!segs.is_empty());
    assert!(segs.iter().all(|(a, b, c, w)| on_edge(*a)
        && on_edge(*b)
        && *c == hl.edge_selected
        && *w == hl.edge_selected_width));
    // Nothing else of the box is tinted.
    assert!(frame.highlights.is_empty());
}

#[test]
fn sel_45_a_selected_or_hovered_body_is_tinted_whole_and_keeps_its_colour() {
    let mut s = scene();
    let hl = s.app.appearance.theme.highlight();
    let whole = |frame: &FrameData, key: u64, m: Mark| {
        frame.highlights.iter().any(|d| {
            d.key == key
                && d.range.is_none()
                && rgb(frame.objects[d.object as usize].color) == rgb(m.tint(&hl))
        })
    };
    s.app.session.selection.bodies.push(s.bx);
    let frame = s.app.build_frame();
    let key = s.app.scene.bodies[&s.bx].key;
    assert!(whole(&frame, key, Mark::Selected));
    // The body itself is drawn in its own colour under the tint.
    assert!(
        frame
            .draws
            .iter()
            .filter(|d| d.key == key)
            .all(|d| frame.objects[d.object as usize].color == colors::BODY)
    );
    // Hovered as a body (Select Body Priority): the light tint.
    s.app.session.selection.clear();
    s.app.model_select.priority = crate::model_select::Priority::Bodies;
    let at = screen(&s.app, DVec3::new(50.0, 10.0, 12.0));
    hover_at(&mut s.h, &mut s.app, at);
    let frame = s.app.build_frame();
    let cyl = s.app.scene.bodies[&s.cyl].key;
    assert!(whole(&frame, cyl, Mark::Hover), "{:?}", s.app.hover);
    assert!(!whole(&frame, key, Mark::Hover));
}

#[test]
fn sel_46_a_mesh_body_under_the_pointer_is_tinted_as_a_body() {
    let (mut h, mut app) = crate::headless::new_app(1.0);
    let path = crate::mesh_view_tests::cube_stl();
    app.run(
        "io.import",
        serde_json::json!({"path": path.to_str().unwrap()}),
    )
    .unwrap();
    app.run("view.fit", serde_json::json!({})).unwrap();
    // The import selects the new body: nothing selected, only hovered.
    app.session.selection.clear();
    h.settle(&mut app, 3);
    let hl = app.appearance.theme.highlight();
    let at = screen(&app, DVec3::new(5.0, 5.0, 10.0));
    hover_at(&mut h, &mut app, at);
    let body = *app.session.document.bodies().keys().next().unwrap();
    assert!(
        app.hover
            .is_some_and(|x| x.body == body && x.face.is_none() && x.edge.is_none()),
        "{:?}",
        app.hover
    );
    let frame = app.build_frame();
    let key = app.scene.bodies[&body].key;
    assert!(frame.highlights.iter().any(|d| d.key == key
        && d.range.is_none()
        && rgb(frame.objects[d.object as usize].color) == rgb(hl.hover)));
}

#[test]
fn sel_47_bodies_behind_an_active_sketch_take_a_fainter_tint() {
    let mut s = scene();
    let hl = s.app.appearance.theme.highlight();
    s.app.session.selection.bodies.push(s.bx);
    let alpha = |app: &mut crate::app::CadApp| {
        let frame = app.build_frame();
        let key = app.scene.bodies[&s.bx].key;
        frame
            .highlights
            .iter()
            .find(|d| d.key == key)
            .map(|d| frame.objects[d.object as usize].color[3])
    };
    assert_eq!(alpha(&mut s.app), Some(hl.selected[3]));
    s.app
        .run("sketch.create", serde_json::json!({"plane": "XY"}))
        .unwrap();
    s.app.session.selection.bodies.push(s.bx);
    let dim = alpha(&mut s.app).expect("still tinted");
    assert!(dim < hl.selected[3] && dim > 0.2, "{dim}");
}
