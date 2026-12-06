//! History controls while solid edits update a direct replacement snapshot.

use crate::app::CadApp;
use crate::dialogs::run_named;
use crate::icons::Icon;
use crate::ui::{SmallButton, mark};
use serde_json::json;

/// Draws the direct-mode strip, or returns false to show the feature timeline.
pub fn timeline(app: &mut CadApp, root: &mut egui::Ui) -> bool {
    if app.session.document.modeling_mode().is_parametric() {
        return false;
    }
    if crate::appearance::dock_stub(root, "Timeline", &mut app.appearance.timeline, "bottom") {
        return true;
    }
    egui::Panel::bottom("timeline")
        .exact_size(46.0)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                crate::appearance::dock_controls(ui, "Timeline", &mut app.appearance.timeline);
                ui.label(
                    if matches!(
                        app.session.document.modeling_mode(),
                        cad_doc::ModelingMode::Suspended { .. }
                    ) {
                        "Parametric suspended · editing replacement block"
                    } else {
                        "Direct modeling · history capture disabled"
                    },
                );
                let resume = ui.add(SmallButton::new(
                    Icon::ComputeAll,
                    "Resume parametric modeling",
                ));
                mark(ui, "resume_parametric", resume.rect);
                if resume.clicked() {
                    let _ = app.run("document.modeling_mode", json!({"mode": "parametric"}));
                }
                if ui
                    .add(SmallButton::new(Icon::BaseFeature, "Modeling Mode"))
                    .clicked()
                {
                    run_named(app, "document.modeling_mode");
                }
            });
        });
    true
}
