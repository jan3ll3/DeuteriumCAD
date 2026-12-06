//! The control lattice of a Lattice deformation, drawn while its dialog is
//! open: the cage between the control points and a cross at each point
//! (moved points highlighted).

use crate::app::{CadApp, push_line};
use crate::dialogs::Dialog;
use crate::render::FrameData;
use cad_doc::{Deformation, FeatureKind, TransformFeature};
use cad_math::{DVec3, Vec3};

/// Adds the open lattice's cage to the frame.
pub fn decorate(app: &CadApp, frame: &mut FrameData) {
    let Some(Dialog::FeatureEdit { id, .. }) = &app.dialog else {
        return;
    };
    let Some(FeatureKind::Transform(TransformFeature::Deform {
        deformation:
            Deformation::Lattice {
                min,
                max,
                divisions,
                moves,
            },
        ..
    })) = app.session.document.feature(*id).map(|f| &f.kind)
    else {
        return;
    };
    let [l, m, n] = divisions.map(|d| d as usize);
    let size = *max - *min;
    let at = |i: usize, j: usize, k: usize| -> DVec3 {
        let rest = *min
            + size
                * Vec3::new(
                    i as f64 / l as f64,
                    j as f64 / m as f64,
                    k as f64 / n as f64,
                );
        let off = moves
            .iter()
            .find(|mv| mv.index == [i as u32, j as u32, k as u32])
            .map_or(Vec3::ZERO, |mv| mv.offset);
        rest + off
    };
    let cage = [0.95, 0.55, 0.15, 0.9];
    let moved = [1.0, 0.85, 0.2, 1.0];
    for i in 0..=l {
        for j in 0..=m {
            for k in 0..=n {
                let p = at(i, j, k);
                if i < l {
                    push_line(&mut frame.lines, p, at(i + 1, j, k), cage);
                }
                if j < m {
                    push_line(&mut frame.lines, p, at(i, j + 1, k), cage);
                }
                if k < n {
                    push_line(&mut frame.lines, p, at(i, j, k + 1), cage);
                }
                let is_moved = moves
                    .iter()
                    .any(|mv| mv.index == [i as u32, j as u32, k as u32]);
                let r = size.length() * if is_moved { 0.02 } else { 0.012 };
                let col = if is_moved { moved } else { cage };
                for d in [DVec3::X, DVec3::Y, DVec3::Z] {
                    push_line(&mut frame.lines, p - d * r, p + d * r, col);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::headless::new_app;
    use serde_json::json;

    #[test]
    fn the_lattice_cage_shows_while_its_dialog_is_open() {
        let (mut h, mut app) = new_app(1.0);
        let r = app
            .run(
                "model.box",
                json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
            )
            .unwrap();
        let body = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
        app.session.selection.bodies = vec![body];
        let before = app.build_frame().lines.len();
        crate::ui::run_action(&mut app, crate::ui_design::DEFORM[4].action);
        h.settle(&mut app, 2);
        // A 2×2×2 lattice: 27 points with 3 crosses each and 54 cage edges.
        let after = app.build_frame().lines.len();
        assert_eq!(after - before, 2 * (27 * 3 + 54));
        app.dialog = None;
        assert_eq!(app.build_frame().lines.len(), before);
    }
}
