//! UI-only themes and dock preferences. Modelling and document state stay separate.

use crate::app::CadApp;
use egui::{Color32, RichText};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePreset {
    #[default]
    #[serde(alias = "Graphite")]
    Carbon,
    Aluminum,
    #[serde(alias = "Midnight")]
    Cobalt,
    Titanium,
    Copper,
    Chromium,
    Iridium,
    Gold,
}

impl ThemePreset {
    pub const ALL: [Self; 8] = [
        Self::Carbon,
        Self::Aluminum,
        Self::Cobalt,
        Self::Titanium,
        Self::Copper,
        Self::Chromium,
        Self::Iridium,
        Self::Gold,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Carbon => "Carbon",
            Self::Aluminum => "Aluminum",
            Self::Cobalt => "Cobalt",
            Self::Titanium => "Titanium",
            Self::Copper => "Copper",
            Self::Chromium => "Chromium",
            Self::Iridium => "Iridium",
            Self::Gold => "Gold",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Carbon => "Neutral charcoal, crisp blue",
            Self::Aluminum => "Light studio grey, blue accents",
            Self::Cobalt => "Deep navy, ice blue",
            Self::Titanium => "Warm dark grey, soft amber",
            Self::Copper => "Deep bronze, glowing copper",
            Self::Chromium => "Cool silver, teal accents",
            Self::Iridium => "Smoky violet, lavender accents",
            Self::Gold => "Ink black, brushed gold",
        }
    }

    fn palette(self) -> [Color32; 5] {
        let rgb = Color32::from_rgb;
        match self {
            Self::Carbon => [
                rgb(34, 38, 44),
                rgb(24, 28, 33),
                rgb(46, 52, 61),
                rgb(62, 73, 88),
                rgb(89, 165, 255),
            ],
            Self::Aluminum => [
                rgb(244, 246, 249),
                rgb(228, 233, 240),
                rgb(234, 238, 244),
                rgb(213, 225, 242),
                rgb(32, 108, 211),
            ],
            Self::Cobalt => [
                rgb(23, 33, 49),
                rgb(15, 23, 36),
                rgb(32, 46, 65),
                rgb(44, 65, 88),
                rgb(95, 199, 232),
            ],
            Self::Titanium => [
                rgb(42, 39, 36),
                rgb(29, 27, 25),
                rgb(56, 51, 46),
                rgb(76, 66, 53),
                rgb(230, 180, 108),
            ],
            Self::Copper => [
                rgb(48, 34, 31),
                rgb(30, 23, 22),
                rgb(65, 45, 40),
                rgb(89, 59, 48),
                rgb(238, 153, 112),
            ],
            Self::Chromium => [
                rgb(237, 243, 243),
                rgb(220, 230, 231),
                rgb(225, 235, 235),
                rgb(199, 224, 222),
                rgb(18, 119, 113),
            ],
            Self::Iridium => [
                rgb(36, 32, 48),
                rgb(24, 21, 33),
                rgb(50, 44, 65),
                rgb(69, 59, 91),
                rgb(185, 159, 246),
            ],
            Self::Gold => [
                rgb(31, 31, 29),
                rgb(20, 21, 20),
                rgb(45, 45, 40),
                rgb(65, 61, 43),
                rgb(226, 196, 103),
            ],
        }
    }

    // All presets retain a dark modelling canvas so sketch colours and
    // constraint glyphs keep their established contrast.
    pub fn viewport(self) -> [f32; 3] {
        match self {
            Self::Carbon => [0.20, 0.23, 0.27],
            Self::Aluminum => crate::app::colors::BACKGROUND,
            Self::Cobalt => [0.13, 0.19, 0.27],
            Self::Titanium => [0.25, 0.23, 0.20],
            Self::Copper => [0.25, 0.19, 0.17],
            Self::Chromium => [0.23, 0.29, 0.29],
            Self::Iridium => [0.20, 0.18, 0.28],
            Self::Gold => [0.20, 0.21, 0.19],
        }
    }

    /// Selection follows the theme accent, brightened for the dark canvas.
    /// Edge contrast is checked for every preset in `render::highlight_tests`.
    pub fn highlight(self) -> Highlight {
        let selection = self.palette()[4];
        let accent = selection.lerp_to_gamma(Color32::WHITE, 0.28);
        let hover = accent.lerp_to_gamma(Color32::WHITE, 0.35);
        let rgba = |c: Color32, alpha: f32| {
            [
                c.r() as f32 / 255.0,
                c.g() as f32 / 255.0,
                c.b() as f32 / 255.0,
                alpha,
            ]
        };
        Highlight {
            hover: rgba(hover, 0.5),
            selected: rgba(selection, 0.72),
            edge_hover: rgba(hover, 1.0),
            edge_selected: rgba(accent.lerp_to_gamma(Color32::WHITE, 0.12), 1.0),
            profile_hover: Color32::from_rgba_unmultiplied(hover.r(), hover.g(), hover.b(), 70),
            profile_selected: Color32::from_rgba_unmultiplied(
                selection.r(),
                selection.g(),
                selection.b(),
                120,
            ),
            ..Highlight::BLUES
        }
    }

    fn is_light(self) -> bool {
        matches!(self, Self::Aluminum | Self::Chromium)
    }

    pub fn apply(self, ctx: &egui::Context) {
        let [panel, base, surface, hover, accent] = self.palette();
        let mut v = if self.is_light() {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        v.panel_fill = panel;
        v.window_fill = panel;
        v.extreme_bg_color = base;
        v.faint_bg_color = surface;
        v.hyperlink_color = accent;
        v.selection.bg_fill = if self.is_light() {
            panel.lerp_to_gamma(accent, 0.06)
        } else {
            surface.lerp_to_gamma(accent, 0.12)
        };
        v.selection.stroke = egui::Stroke::new(1.0, accent);
        let border = panel.lerp_to_gamma(v.text_color(), 0.13);
        v.window_stroke = egui::Stroke::new(1.0, border);
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, border);
        v.widgets.inactive.bg_fill = surface;
        v.widgets.inactive.weak_bg_fill = surface;
        v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
        v.widgets.hovered.bg_fill = hover;
        v.widgets.hovered.weak_bg_fill = hover;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, accent.gamma_multiply(0.5));
        v.widgets.active.bg_fill = v.selection.bg_fill;
        v.widgets.active.weak_bg_fill = v.selection.bg_fill;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, accent);
        for widget in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            widget.corner_radius = egui::CornerRadius::same(6);
        }
        v.window_corner_radius = egui::CornerRadius::same(12);
        v.menu_corner_radius = egui::CornerRadius::same(10);
        ctx.set_theme(if self.is_light() {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        ctx.set_visuals(v);
        ctx.global_style_mut(|s| {
            s.spacing.item_spacing = egui::vec2(6.0, 5.0);
            s.spacing.button_padding = egui::vec2(9.0, 5.0);
            s.spacing.menu_margin = egui::Margin::same(8);
            s.spacing.window_margin = egui::Margin::same(14);
            s.spacing.indent = 16.0;
        });
        ctx.all_styles_mut(|s| {
            s.interaction.tooltip_delay = 0.0;
            s.interaction.tooltip_grace_time = 0.0;
            s.interaction.show_tooltips_only_when_still = false;
        });
    }
}

/// Quiet chrome around the canvas. Cards use the theme's elevated surface;
/// borders remain subtle in both the light and dark palettes.
pub fn panel_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::new()
        .fill(ui.visuals().panel_fill)
        .inner_margin(egui::Margin::symmetric(12, 10))
}

/// Shared sidebar heading: an accent marker, readable title and dock controls.
pub fn panel_heading(ui: &mut egui::Ui, title: &str, dock: &str, mode: &mut DockMode) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(3.0, 16.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, 2.0, ui.visuals().hyperlink_color);
        ui.label(RichText::new(title).size(13.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            dock_controls(ui, dock, mode);
        });
    });
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);
}

/// The hover and selection colours of the viewport, part of the theme
/// ([`ThemePreset::highlight`]): tints laid over shaded faces and bodies,
/// thick lines over edges, translucent fills over sketch profiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Highlight {
    /// The face or body under the pointer: a light tint (alpha is its
    /// strength).
    pub hover: [f32; 4],
    /// Selected faces and bodies, and what a dialog's selection field
    /// holds: a stronger tint.
    pub selected: [f32; 4],
    /// The edge under the pointer: a light accent line.
    pub edge_hover: [f32; 4],
    /// Selected edges and the edges a dialog's field holds: an accent line.
    pub edge_selected: [f32; 4],
    /// Width of the hovered edge's line, in points.
    pub edge_hover_width: f32,
    /// Width of a selected edge's line, in points.
    pub edge_selected_width: f32,
    /// A sketch profile under the pointer: a light translucent fill.
    pub profile_hover: Color32,
    /// A selected sketch profile: a stronger translucent fill.
    pub profile_selected: Color32,
}

impl Highlight {
    /// The default blues.
    pub const BLUES: Highlight = Highlight {
        hover: [
            crate::app::colors::HOVER[0],
            crate::app::colors::HOVER[1],
            crate::app::colors::HOVER[2],
            0.5,
        ],
        selected: [
            crate::app::colors::SELECTED[0],
            crate::app::colors::SELECTED[1],
            crate::app::colors::SELECTED[2],
            0.72,
        ],
        edge_hover: [0.62, 0.85, 1.0, 1.0],
        edge_selected: [0.30, 0.65, 1.0, 1.0],
        edge_hover_width: 3.0,
        edge_selected_width: 3.5,
        profile_hover: Color32::from_rgba_unmultiplied_const(120, 185, 255, 70),
        profile_selected: Color32::from_rgba_unmultiplied_const(45, 120, 255, 120),
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockMode {
    #[default]
    Expanded,
    Compact,
    Hidden,
}

impl DockMode {
    pub const ALL: [Self; 3] = [Self::Expanded, Self::Compact, Self::Hidden];

    pub fn name(self) -> &'static str {
        match self {
            Self::Expanded => "Expanded",
            Self::Compact => "Minimized",
            Self::Hidden => "Hidden",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemePreset,
    pub ribbon: DockMode,
    pub browser: DockMode,
    pub inspector: DockMode,
    pub timeline: DockMode,
    pub navigation: DockMode,
    pub status: DockMode,
    pub messages: DockMode,
    pub data: DockMode,
}

impl Appearance {
    /// Reset docking without replacing the chosen theme.
    pub fn reset_docks(&mut self) {
        let theme = self.theme;
        *self = Self {
            theme,
            ..Self::default()
        };
    }
}

pub fn dock_controls(ui: &mut egui::Ui, title: &str, mode: &mut DockMode) {
    let r = ui
        .small_button("−")
        .on_hover_text(format!("Minimize {title}"));
    crate::ui::mark(ui, ("dock_minimize", title), r.rect);
    if r.clicked() {
        *mode = DockMode::Compact;
    }
    let r = ui.small_button("×").on_hover_text(format!(
        "Hide {title}; restore from View > Toolbar and panel layout"
    ));
    crate::ui::mark(ui, ("dock_hide", title), r.rect);
    if r.clicked() {
        *mode = DockMode::Hidden;
    }
}

pub fn visibility_toggle(
    ui: &mut egui::Ui,
    enabled: &mut bool,
    mode: &mut DockMode,
    title: &str,
) -> egui::Response {
    let mut shown = *enabled && *mode != DockMode::Hidden;
    let r = ui.checkbox(&mut shown, title);
    if r.changed() {
        *enabled = shown;
        if shown {
            *mode = DockMode::Expanded;
        }
    }
    r
}

/// A minimized dock occupies a narrow edge rail. Hidden docks occupy no
/// canvas space; View and Appearance always remain available to restore them.
pub fn dock_stub(
    root: &mut egui::Ui,
    title: &'static str,
    mode: &mut DockMode,
    side: &'static str,
) -> bool {
    if *mode == DockMode::Hidden {
        return true;
    }
    if *mode == DockMode::Expanded {
        return false;
    }
    let panel = match side {
        "left" => egui::Panel::left(egui::Id::new(("mini_dock", title))),
        "right" => egui::Panel::right(egui::Id::new(("mini_dock", title))),
        "top" => egui::Panel::top(egui::Id::new(("mini_dock", title))),
        _ => egui::Panel::bottom(egui::Id::new(("mini_dock", title))),
    };
    let vertical = side == "left" || side == "right";
    panel
        .exact_size(if vertical {
            34.0
        } else if title == "Status" {
            20.0
        } else {
            25.0
        })
        .show(root, |ui| {
            let label = if vertical { "»" } else { title };
            let r = ui
                .small_button(label)
                .on_hover_text(format!("Expand {title}"));
            crate::ui::mark(ui, ("dock_restore", title), r.rect);
            if r.clicked() {
                *mode = DockMode::Expanded;
            }
            if vertical {
                ui.add_space(8.0);
                for ch in title.chars() {
                    ui.label(RichText::new(ch.to_string()).weak().small());
                }
            }
        });
    true
}

pub fn layout_settings(app: &mut CadApp, ui: &mut egui::Ui) {
    for (title, mode) in [
        ("Ribbon", &mut app.appearance.ribbon),
        ("Browser", &mut app.appearance.browser),
        ("Properties / Sketch Palette", &mut app.appearance.inspector),
        ("Timeline", &mut app.appearance.timeline),
        ("Navigation", &mut app.appearance.navigation),
        ("Status", &mut app.appearance.status),
        ("Messages", &mut app.appearance.messages),
        ("Data Panel", &mut app.appearance.data),
    ] {
        ui.horizontal(|ui| {
            ui.label(title);
            egui::ComboBox::from_id_salt(("dock_setting", title))
                .selected_text(mode.name())
                .width(100.0)
                .show_ui(ui, |ui| {
                    for choice in DockMode::ALL {
                        ui.selectable_value(mode, choice, choice.name());
                    }
                });
        });
    }
    ui.small(
        "Panel visibility switches in View still apply. Hidden docks can always be restored here.",
    );
    if ui.button("Restore default layout").clicked() {
        crate::ui_layout::reset(app, ui.ctx());
    }
}

pub fn settings(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.heading("Make space for your work");
    ui.label("Familiar tools, your preferred finish.");
    ui.add_space(8.0);
    egui::Grid::new("element_themes")
        .num_columns(2)
        .spacing(egui::vec2(8.0, 6.0))
        .show(ui, |ui| {
            for (index, theme) in ThemePreset::ALL.into_iter().enumerate() {
                let [panel, _, surface, _, accent] = theme.palette();
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(200.0);
                    ui.set_max_width(200.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            for c in [panel, surface, accent] {
                                let (r, _) = ui.allocate_exact_size(
                                    egui::vec2(12.0, 20.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(r, 4.0, c);
                            }
                            let r =
                                ui.selectable_value(&mut app.appearance.theme, theme, theme.name());
                            crate::ui::mark(ui, ("theme", theme.name()), r.rect);
                            if r.changed() {
                                theme.apply(ui.ctx());
                            }
                        });
                        ui.label(RichText::new(theme.description()).weak().small());
                    });
                });
                if index % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    ui.add_space(8.0);
    ui.strong("Toolbars and docks");
    ui.separator();
    layout_settings(app, ui);
    ui.separator();
    ui.checkbox(&mut app.focus_canvas, "Focus canvas");
    ui.small("Temporarily tuck away every dock. Use the application bar to leave focus mode.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, new_app, pointer_button, pointer_move};

    #[test]
    fn theme_switch_updates_chrome_and_canvas() {
        let (mut h, mut app) = new_app(1.0);
        for theme in ThemePreset::ALL {
            app.appearance.theme = theme;
            h.settle(&mut app, 3);
            assert_eq!(h.ctx.global_style().visuals.panel_fill, theme.palette()[0]);
            assert_eq!(app.build_frame().background, theme.viewport());
            assert_eq!(
                h.ctx.theme(),
                if theme.is_light() {
                    egui::Theme::Light
                } else {
                    egui::Theme::Dark
                }
            );
        }
    }

    #[test]
    fn old_preferences_and_reset_keep_the_theme() {
        let a: Appearance = serde_json::from_str("{}").unwrap();
        assert_eq!(a, Appearance::default());
        for (old, theme) in [
            ("Graphite", ThemePreset::Carbon),
            ("Midnight", ThemePreset::Cobalt),
        ] {
            let restored: Appearance =
                serde_json::from_value(serde_json::json!({"theme": old})).unwrap();
            assert_eq!(restored.theme, theme);
        }
        for theme in ThemePreset::ALL {
            let saved = serde_json::to_string(&theme).unwrap();
            assert_eq!(serde_json::from_str::<ThemePreset>(&saved).unwrap(), theme);
        }
        let mut a = Appearance {
            theme: ThemePreset::Titanium,
            ribbon: DockMode::Hidden,
            ..a
        };
        let restored: Appearance =
            serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(a, restored);
        a.reset_docks();
        assert_eq!(a.theme, ThemePreset::Titanium);
        assert_eq!(a.ribbon, DockMode::Expanded);
    }

    #[test]
    fn minimized_browser_restores_and_focus_releases_canvas_space() {
        let (mut h, mut app) = new_app(1.0);
        let normal = app.viewport_rect;
        app.appearance.browser = DockMode::Compact;
        h.settle(&mut app, 3);
        assert!(app.viewport_rect.width() > normal.width() + 100.0);
        let at = crate::ui::marked(&h.ctx, ("dock_restore", "Browser"))
            .unwrap()
            .center();
        h.app_frame_with(
            &mut app,
            vec![pointer_move(at.x, at.y), pointer_button(at.x, at.y, true)],
        );
        h.app_frame_with(&mut app, vec![pointer_button(at.x, at.y, false)]);
        h.settle(&mut app, 3);
        assert_eq!(app.appearance.browser, DockMode::Expanded);
        app.focus_canvas = true;
        h.settle(&mut app, 3);
        assert!(app.viewport_rect.width() > normal.width());
        assert!(app.viewport_rect.height() > normal.height());
        app.focus_canvas = false;
        h.settle(&mut app, 3);
        assert_eq!(app.appearance.browser, DockMode::Expanded);
        assert_eq!(app.viewport_rect, normal);
    }

    #[test]
    fn header_search_opens_the_palette_in_the_current_context() {
        let (mut h, mut app) = new_app(1.5);
        headless::enter_sketch(&mut h, &mut app);
        let at = crate::ui::marked(&h.ctx, "header_search").unwrap().center();
        h.app_frame_with(
            &mut app,
            vec![pointer_move(at.x, at.y), pointer_button(at.x, at.y, true)],
        );
        h.app_frame_with(&mut app, vec![pointer_button(at.x, at.y, false)]);
        h.settle(&mut app, 3);
        assert!(app.palette.open);
        assert!(app.palette.contexts.contains(&cad_api::Context::Sketch));
        assert!(!app.allow_native_dialogs);
        h.app_frame_with(
            &mut app,
            vec![pointer_move(20.0, 400.0), pointer_button(20.0, 400.0, true)],
        );
        h.app_frame_with(&mut app, vec![pointer_button(20.0, 400.0, false)]);
        assert!(!app.palette.open, "a later click outside dismisses search");
    }

    #[test]
    fn preview_modern_ui() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        for theme in [
            ThemePreset::Carbon,
            ThemePreset::Aluminum,
            ThemePreset::Iridium,
        ] {
            let (mut h, mut app) = new_app(1.0);
            app.appearance.theme = theme;
            headless::enter_sketch(&mut h, &mut app);
            app.run(
                "sketch.rectangle",
                serde_json::json!({"corner1": [-30.0, -20.0], "corner2": [30.0, 20.0]}),
            )
            .unwrap();
            app.run(
                "sketch.circle",
                serde_json::json!({"center": [0.0, 0.0], "radius": 12.0}),
            )
            .unwrap();
            app.fit_view();
            h.settle(&mut app, 8);
            h.app_frame(&mut app).save_png(
                &dir.join(format!("modern-sketch-{}.png", theme.name().to_lowercase())),
                1,
            );
            app.run("sketch.finish", serde_json::json!({})).unwrap();
            h.settle(&mut app, 8);
            h.app_frame(&mut app).save_png(
                &dir.join(format!("modern-design-{}.png", theme.name().to_lowercase())),
                1,
            );
            if theme == ThemePreset::Carbon {
                let at = crate::ui::marked(&h.ctx, ("group_title", "CREATE"))
                    .unwrap()
                    .center();
                h.app_frame_with(
                    &mut app,
                    vec![pointer_move(at.x, at.y), pointer_button(at.x, at.y, true)],
                );
                h.app_frame_with(&mut app, vec![pointer_button(at.x, at.y, false)]);
                h.settle(&mut app, 20);
                h.app_frame(&mut app)
                    .save_png(&dir.join("modern-create-menu.png"), 1);
            }
        }
    }

    #[test]
    fn preview_appearance() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        for theme in ThemePreset::ALL {
            let (mut h, mut app) = new_app(1.0);
            app.appearance.theme = theme;
            headless::enter_sketch(&mut h, &mut app);
            app.run(
                "sketch.rectangle",
                serde_json::json!({"corner1": [-30.0, -20.0], "corner2": [30.0, 20.0]}),
            )
            .unwrap();
            app.run(
                "sketch.circle",
                serde_json::json!({"center": [0.0, 0.0], "radius": 12.0}),
            )
            .unwrap();
            app.fit_view();
            h.settle(&mut app, 20);
            h.app_frame(&mut app).save_png(
                &dir.join(format!(
                    "theme-{}.png",
                    theme.name().to_lowercase().replace(' ', "-")
                )),
                1,
            );
            if theme == ThemePreset::Carbon {
                app.appearance.ribbon = DockMode::Compact;
                app.appearance.browser = DockMode::Compact;
                app.appearance.inspector = DockMode::Compact;
                app.appearance.timeline = DockMode::Compact;
                app.appearance.navigation = DockMode::Compact;
                app.appearance.status = DockMode::Compact;
                h.settle(&mut app, 20);
                h.app_frame(&mut app)
                    .save_png(&dir.join("docks-minimized.png"), 1);
                app.focus_canvas = true;
                h.settle(&mut app, 20);
                h.app_frame(&mut app)
                    .save_png(&dir.join("focus-canvas.png"), 1);
                app.focus_canvas = false;
                app.appearance.reset_docks();
                app.dialog = Some(crate::dialogs::Dialog::preferences(
                    crate::dialogs::PrefsPage::Appearance,
                ));
                h.settle(&mut app, 20);
                h.app_frame(&mut app)
                    .save_png(&dir.join("appearance-settings.png"), 1);
                app.dialog = Some(crate::dialogs::Dialog::About);
                h.settle(&mut app, 20);
                h.app_frame(&mut app).save_png(&dir.join("about.png"), 1);
            }
        }
    }
}
