use std::path::PathBuf;

use cpui::{App, Appearance, Bitmap, Color, Options, Theme, Ui};

use crate::config::{
    Language, PassCount, RegistryScope, SDeleteConfig, ThemeMode, MAX_PASSES, MIN_PASSES,
};
use crate::i18n::strings_for;
use crate::registry;
use crate::sdelete_bin::{
    ensure_sdelete_binary, find_existing_sdelete, is_process_elevated, remove_managed_binary,
};

/// Global typography multiplier applied to the base theme font size.
pub const FONT_SCALE: f32 = 1.5_f32;

const BASE_BODY_FONT_SIZE: f32 = 14.0_f32;
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
const LANGUAGE_OPTIONS: [(Language, &str); 3] = [
    (Language::English, "English"),
    (Language::Spanish, "Espanol"),
    (Language::German, "Deutsch"),
];

/// Decodes the embedded PNG application icon into RGBA pixel data.
pub fn load_app_icon() -> Option<Bitmap> {
    Bitmap::from_png(APP_ICON_PNG).ok()
}

/// Returns the scaled body font size for the pilot theme.
pub fn scaled_body_font_size() -> f32 {
    BASE_BODY_FONT_SIZE * FONT_SCALE
}

/// Builds the light and dark themes with scaled typography and compact radius.
fn build_themes() -> (Theme, Theme) {
    let scaled_size = scaled_body_font_size();
    let light = Theme::light()
        .with_accent(Color::hex(0x2563EB))
        .with_font_size(scaled_size)
        .with_radius(3.0_f32);
    let dark = Theme::dark()
        .with_accent(Color::hex(0x2563EB))
        .with_font_size(scaled_size)
        .with_radius(3.0_f32);
    (light, dark)
}

fn appearance_for(theme: ThemeMode) -> Appearance {
    match theme {
        ThemeMode::Dark => Appearance::Dark,
        ThemeMode::Light => Appearance::Light,
    }
}

/// Launches the CPUI configuration window.
pub fn run_gui() -> Result<(), cpui::Error> {
    let app = SDeleteGuiApp::new();
    let (light, dark) = build_themes();
    let mut options = Options::new("SDelete Gui")
        .size(640.0_f32, 740.0_f32)
        .min_size(560.0_f32, 700.0_f32)
        .appearance(appearance_for(app.config.theme))
        .themes(light, dark);
    if let Some(icon) = load_app_icon() {
        options = options.icon(icon);
    }

    cpui::run(options, app)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Neutral,
    Success,
    Error,
}

struct SDeleteGuiApp {
    config: SDeleteConfig,
    log_path_input: String,
    sdelete_path: Option<PathBuf>,
    is_admin: bool,
    status_message: String,
    status_kind: StatusKind,
}

impl SDeleteGuiApp {
    fn new() -> Self {
        let config = SDeleteConfig::load();
        let strings = strings_for(config.language);
        let log_path_input = config.log_file_path.to_string_lossy().to_string();
        let sdelete_path = find_existing_sdelete();
        let is_admin = is_process_elevated();

        Self {
            config,
            log_path_input,
            sdelete_path,
            is_admin,
            status_message: strings.ready_status.to_string(),
            status_kind: StatusKind::Neutral,
        }
    }

    fn handle_enable(&mut self) {
        let strings = strings_for(self.config.language);
        self.config.log_file_path = PathBuf::from(self.log_path_input.trim());
        self.config.normalize();
        self.log_path_input = self.config.log_file_path.to_string_lossy().to_string();

        if self.config.registry_scope == RegistryScope::AllUsers && !self.is_admin {
            self.status_message = strings.permission_error.to_string();
            self.status_kind = StatusKind::Error;
            return;
        }

        match ensure_sdelete_binary(self.config.registry_scope) {
            Ok(path) => self.sdelete_path = Some(path),
            Err(err) => {
                self.status_message = err.to_string();
                self.status_kind = StatusKind::Error;
                return;
            }
        }

        if let Err(err) = self.config.save() {
            self.status_message = err.to_string();
            self.status_kind = StatusKind::Error;
            return;
        }

        let Ok(runner_exe) = std::env::current_exe() else {
            self.status_message = "Failed to resolve executable path.".to_string();
            self.status_kind = StatusKind::Error;
            return;
        };

        match registry::apply_all(&runner_exe, &self.config) {
            Ok(()) => {
                self.status_message = format!(
                    "{}{}{}",
                    strings.configured_status_prefix,
                    self.config.passes.get(),
                    strings.configured_status_suffix
                );
                self.status_kind = StatusKind::Success;
            }
            Err(err) => {
                self.status_message = format!("{} ({err})", strings.permission_error);
                self.status_kind = StatusKind::Error;
            }
        }
    }

    fn handle_disable(&mut self) {
        let strings = strings_for(self.config.language);
        if self.config.registry_scope == RegistryScope::AllUsers && !self.is_admin {
            self.status_message = strings.permission_error.to_string();
            self.status_kind = StatusKind::Error;
            return;
        }

        match registry::remove_all(self.config.registry_scope) {
            Ok(()) => {
                let _ = remove_managed_binary();
                self.sdelete_path = find_existing_sdelete();
                self.status_message = strings.unconfigured_status.to_string();
                self.status_kind = StatusKind::Success;
            }
            Err(err) => {
                self.status_message = format!("{} ({err})", strings.permission_error);
                self.status_kind = StatusKind::Error;
            }
        }
    }
}

impl App for SDeleteGuiApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let strings = strings_for(self.config.language);
        let mut toggle_theme = false;
        let mut save_config = false;
        let mut run_enable = false;
        let mut run_disable = false;

        let status_color = match (self.status_kind, self.config.theme) {
            (StatusKind::Success, ThemeMode::Dark) => Color::hex(0x4ADE80),
            (StatusKind::Success, ThemeMode::Light) => Color::hex(0x15803D),
            (StatusKind::Error, ThemeMode::Dark) => Color::hex(0xF87171),
            (StatusKind::Error, ThemeMode::Light) => Color::hex(0xB91C1C),
            (StatusKind::Neutral, ThemeMode::Dark) => Color::hex(0xCBD5E1),
            (StatusKind::Neutral, ThemeMode::Light) => Color::hex(0x334155),
        };

        let theme_label = match self.config.theme {
            ThemeMode::Dark => strings.theme_light,
            ThemeMode::Light => strings.theme_dark,
        };

        ui.column().w_fill().h_fill().p(16).gap(10).children(|ui| {
            // Header row holds the title, language selector, and theme toggle.
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .gap(8)
                .children(|ui| {
                    ui.title(strings.app_title);
                    ui.row().items_center().gap(8).children(|ui| {
                        if ui
                            .select(&mut self.config.language, &LANGUAGE_OPTIONS)
                            .w(130.0_f32)
                            .changed()
                        {
                            save_config = true;
                        }
                        if ui.button(theme_label).outline().clicked() {
                            toggle_theme = true;
                        }
                    });
                });

            ui.separator();

            // Overwrite pass count input.
            ui.row().items_center().gap(8).children(|ui| {
                ui.text(strings.passes_label);
                let mut raw_passes = u32::from(self.config.passes.get());
                if ui
                    .number_input(
                        &mut raw_passes,
                        u32::from(MIN_PASSES)..=u32::from(MAX_PASSES),
                    )
                    .step(1_u32)
                    .w(110.0_f32)
                    .changed()
                {
                    self.config.passes = PassCount::clamped(raw_passes);
                }
            });

            ui.separator();

            ui.checkbox(
                &mut self.config.confirm_before_delete,
                strings.confirm_before_delete,
            );
            ui.checkbox(
                &mut self.config.sequential_execution,
                strings.sequential_execution,
            );
            ui.checkbox(&mut self.config.use_pass_submenu, strings.use_pass_submenu);
            ui.checkbox(
                &mut self.config.show_context_menu_icon,
                strings.show_context_menu_icon,
            );
            ui.checkbox(&mut self.config.enable_audit_log, strings.enable_audit_log);

            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(strings.log_file_path);
                ui.text_input(&mut self.log_path_input)
                    .disabled(!self.config.enable_audit_log);
            });

            ui.separator();

            ui.text(strings.scope_label);
            ui.row().gap(16).flex_wrap().children(|ui| {
                ui.radio(
                    &mut self.config.registry_scope,
                    RegistryScope::CurrentUser,
                    strings.scope_current_user,
                );
                ui.radio(
                    &mut self.config.registry_scope,
                    RegistryScope::AllUsers,
                    strings.scope_all_users,
                );
            });
            if self.config.registry_scope == RegistryScope::AllUsers && !self.is_admin {
                ui.text(strings.admin_required_note)
                    .text_color(Color::hex(0xD97706));
            }

            ui.separator();

            match &self.sdelete_path {
                Some(path) => {
                    ui.text(format_args!("{} {}", strings.sdelete_found, path.display()));
                }
                None => {
                    ui.text(strings.sdelete_missing);
                }
            }

            ui.row().w_fill().gap(8).children(|ui| {
                if ui
                    .button(strings.enable_button)
                    .primary()
                    .w_fill()
                    .clicked()
                {
                    run_enable = true;
                }
                if ui
                    .button(strings.disable_button)
                    .outline()
                    .w_fill()
                    .clicked()
                {
                    run_disable = true;
                }
            });

            ui.text(&self.status_message).text_color(status_color);
            ui.text(strings.ssd_caveat_note).muted().text_sm();
        });

        if toggle_theme {
            self.config.theme = match self.config.theme {
                ThemeMode::Dark => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
            };
            ui.set_appearance(appearance_for(self.config.theme));
            save_config = true;
        }
        if save_config {
            let _ = self.config.save();
        }
        if run_enable {
            self.handle_enable();
        }
        if run_disable {
            self.handle_disable();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_body_font_size_applies_font_scale() {
        assert!((scaled_body_font_size() - BASE_BODY_FONT_SIZE * FONT_SCALE).abs() < 0.001_f32);
    }

    #[test]
    fn app_icon_decodes_to_256x256_rgba() {
        let icon = load_app_icon().expect("Embedded PNG icon must decode.");
        assert_eq!(icon.size(), (256, 256));
        assert_eq!(icon.rgba().len(), 256 * 256 * 4);
    }
}
