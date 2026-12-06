//! The third-party licences, shown in Help > About: the notices file at the
//! repository's root (THIRD-PARTY-NOTICES.txt, written by
//! `tools/third_party_notices.py` from Cargo.lock) is built into the
//! application, so a copy of the program always carries them.

use std::sync::OnceLock;

/// The notices, as built in.
pub const NOTICES: &str = include_str!("../../../THIRD-PARTY-NOTICES.txt");

fn lines() -> &'static [&'static str] {
    static LINES: OnceLock<Vec<&'static str>> = OnceLock::new();
    LINES.get_or_init(|| NOTICES.lines().collect())
}

/// A collapsed "Third-party licences" section: the notices in a scrolling
/// list (only the rows in view are laid out; the text is long).
pub fn section(ui: &mut egui::Ui) {
    let r = egui::CollapsingHeader::new("Third-party licences")
        .id_salt("third_party_licences")
        .default_open(false)
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(
                    "DeuteriumCAD is built with the open-source packages and fonts listed here, \
                     under the licences that follow them.",
                )
                .weak(),
            );
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let row = ui.fonts_mut(|f| f.row_height(&font));
            let all = lines();
            egui::ScrollArea::both()
                .max_height(360.0)
                .auto_shrink([false, true])
                .show_rows(ui, row, all.len(), |ui, range| {
                    for line in &all[range] {
                        ui.label(egui::RichText::new(*line).monospace().small());
                    }
                });
        });
    crate::ui::mark(ui, "third_party_licences", r.header_response.rect);
}

#[cfg(test)]
mod tests {
    use super::NOTICES;

    /// Help > About shows the section, and opened it lists the packages.
    #[test]
    fn about_shows_the_third_party_licences() {
        let (mut h, mut app) = crate::headless::new_app(1.0);
        app.dialog = Some(crate::dialogs::Dialog::About);
        h.settle(&mut app, 3);
        let texts: Vec<String> = h
            .app_texts_with(&mut app, vec![])
            .into_iter()
            .map(|t| t.text)
            .collect();
        assert!(
            texts.iter().any(|t| t == "Third-party licences"),
            "{texts:?}"
        );
        // Opened, the first rows of the list are drawn.
        let at = crate::ui::marked(&h.ctx, "third_party_licences")
            .expect("the section's header")
            .center();
        crate::selection_tests::hand_click(
            &mut h,
            &mut app,
            at,
            egui::Vec2::ZERO,
            1,
            egui::Modifiers::NONE,
        );
        h.settle(&mut app, 3);
        let texts: Vec<String> = h
            .app_texts_with(&mut app, vec![])
            .into_iter()
            .map(|t| t.text)
            .collect();
        assert!(
            texts.iter().any(|t| t == "THIRD-PARTY NOTICES"),
            "{texts:?}"
        );
    }

    /// Every third-party package in Cargo.lock is in the notices: after a
    /// dependency changes, run `python tools/third_party_notices.py`.
    #[test]
    fn the_notices_list_every_package_in_the_lock_file() {
        let lock = include_str!("../../../Cargo.lock");
        let mut missing = Vec::new();
        for block in lock.split("[[package]]").skip(1) {
            let field = |key: &str| {
                block.lines().find_map(|l| {
                    l.strip_prefix(&format!("{key} = \""))
                        .and_then(|v| v.strip_suffix('"'))
                })
            };
            // Only packages from a registry or git (not the workspace's own).
            if field("source").is_none() {
                continue;
            }
            let (Some(name), Some(version)) = (field("name"), field("version")) else {
                continue;
            };
            if !NOTICES.contains(&format!("\n{name} {version}  [")) {
                missing.push(format!("{name} {version}"));
            }
        }
        assert!(
            missing.is_empty(),
            "THIRD-PARTY-NOTICES.txt lacks {missing:?}: run `python tools/third_party_notices.py`"
        );
    }
}
