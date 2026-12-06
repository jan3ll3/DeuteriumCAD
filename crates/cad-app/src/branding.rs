//! Desktop branding and the application's storage identity.

use std::path::Path;
use std::sync::{Arc, OnceLock};

pub const APP_NAME: &str = "DeuteriumCAD";

/// The application ID: names the folder that holds saved preferences.
pub const APP_ID: &str = "deuteriumcad";

/// The application ID used before the rename to DeuteriumCAD.
const LEGACY_APP_ID: &str = "cadtool";

/// Copies the preferences saved under the legacy application ID to the
/// current one, once: only while the current folder does not exist yet.
pub fn migrate_legacy_storage() {
    let (Some(new), Some(old)) = (
        eframe::storage_dir(APP_ID),
        eframe::storage_dir(LEGACY_APP_ID),
    ) else {
        return;
    };
    if new.exists() || !old.is_dir() {
        return;
    }
    if let Err(e) = copy_dir(&old, &new) {
        log::warn!(
            "could not copy preferences from {} to {}: {e}",
            old.display(),
            new.display()
        );
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn icon() -> Arc<egui::IconData> {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    ICON.get_or_init(|| {
        let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!(
            "../assets/deuteriumcad.png"
        )));
        let mut reader = decoder
            .read_info()
            .expect("embedded app icon must be a PNG");
        let mut rgba = vec![0; reader.output_buffer_size().expect("app icon is bounded")];
        let info = reader
            .next_frame(&mut rgba)
            .expect("embedded app icon must decode");
        assert_eq!(info.color_type, png::ColorType::Rgba);
        rgba.truncate(info.buffer_size());
        Arc::new(egui::IconData {
            rgba,
            width: info.width,
            height: info.height,
        })
    })
    .clone()
}

pub fn logo(ui: &mut egui::Ui, size: f32) {
    let id = egui::Id::new("deuteriumcad_logo");
    let cached = ui
        .ctx()
        .data(|data| data.get_temp::<egui::TextureHandle>(id));
    let texture = cached.unwrap_or_else(|| {
        let icon = icon();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        let texture =
            ui.ctx()
                .load_texture("deuteriumcad_logo", image, egui::TextureOptions::LINEAR);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    });
    ui.image((texture.id(), egui::vec2(size, size)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_icon_is_valid_and_shared() {
        let icon = icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] == 0)
        );
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] == 255)
        );
        assert!(Arc::ptr_eq(&icon, &super::icon()));
    }
}
