pub mod library;
pub mod screens;
pub mod shell;
pub mod viewer;

use std::collections::HashMap;

use eframe::egui;

use crate::model::{Action, AppView, Route};

#[derive(Debug, Clone, Default)]
pub struct LoginForm {
    pub server_url: String,
    pub email: String,
    pub password: String,
    pub local_error: Option<String>,
    pub initialized: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ViewerUi {
    pub item_key: Option<String>,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub dragging: bool,
    pub drag_start: Option<egui::Pos2>,
    pub drag_start_pan: egui::Vec2,
    pub scroll_offset: f32,
}

pub struct UiState {
    pub login: LoginForm,
    pub login_was_signed_in: bool,
    pub server_edit: String,
    pub server_edit_open: bool,
    pub sign_out_confirm: bool,
    pub new_album_name: String,
    pub new_album_hidden: bool,
    pub creating_album: bool,
    pub textures: HashMap<String, egui::TextureHandle>,
    pub viewer: ViewerUi,
    pub pending_tab: Option<crate::model::Tab>,
    pub last_scroll_pixels: f32,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            login: LoginForm::default(),
            login_was_signed_in: false,
            server_edit: String::new(),
            server_edit_open: false,
            sign_out_confirm: false,
            new_album_name: String::new(),
            new_album_hidden: true,
            creating_album: false,
            textures: HashMap::new(),
            viewer: ViewerUi::default(),
            pending_tab: None,
            last_scroll_pixels: 0.0,
        }
    }
}

pub fn install_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(16, 20, 20);
    visuals.window_fill = egui::Color32::from_rgb(24, 30, 30);
    visuals.extreme_bg_color = egui::Color32::from_rgb(12, 16, 16);
    ctx.set_visuals(visuals);
}

pub fn render(ui: &mut egui::Ui, view: &AppView, state: &mut UiState) -> Vec<Action> {
    let mut actions = Vec::new();
    if !view.signed_in && state.login_was_signed_in {
        state.login.email.clear();
        state.login.password.clear();
        state.login.local_error = None;
        state.server_edit_open = false;
        state.textures.clear();
        state.sign_out_confirm = false;
    }
    state.login_was_signed_in = view.signed_in;

    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, egui::Color32::from_rgb(16, 20, 20));
    let safe = view.platform;
    let margin = egui::Margin {
        left: safe.safe_left.round().clamp(0.0, 127.0) as i8,
        right: safe.safe_right.round().clamp(0.0, 127.0) as i8,
        top: safe.safe_top.round().clamp(0.0, 127.0) as i8,
        bottom: (safe.safe_bottom.max(safe.ime_bottom))
            .round()
            .clamp(0.0, 127.0) as i8,
    };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        if let Some(viewer) = &view.viewer {
            viewer::viewer_screen(ui, view, viewer, state, &mut actions);
            return;
        }
        egui::CentralPanel::default().show(ui, |ui| match &view.route {
            Route::Login => screens::login_screen(ui, view, state, &mut actions),
            Route::Shell(tab) => {
                let tab = *tab;
                egui::Panel::bottom("photox-nav").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, value) in [
                            ("Library", crate::model::Tab::Library),
                            ("Albums", crate::model::Tab::Albums),
                            ("Backup", crate::model::Tab::Backup),
                        ] {
                            if ui.selectable_label(tab == value, label).clicked() {
                                actions.push(Action::OpenTab(value));
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Settings").clicked() {
                                actions.push(Action::OpenSettings);
                            }
                        });
                    });
                });
                egui::CentralPanel::default().show(ui, |ui| match tab {
                    crate::model::Tab::Library => {
                        library::library_screen(ui, view, state, &mut actions)
                    }
                    crate::model::Tab::Albums => {
                        screens::albums_screen(ui, view, state, &mut actions)
                    }
                    crate::model::Tab::Backup => {
                        screens::backup_screen(ui, view, state, &mut actions)
                    }
                });
            }
            Route::AlbumDetail { .. } => library::library_screen(ui, view, state, &mut actions),
            Route::Settings => screens::settings_screen(ui, view, state, &mut actions),
        });
    });
    if view.viewer.is_some() {
        return actions;
    }

    if view.folder_sheet.is_some() {
        screens::folder_album_sheet(ui, view, state, &mut actions);
    } else {
        state.creating_album = false;
        state.new_album_name.clear();
    }
    if view.pending_scope_change.is_some() {
        screens::scope_confirm_dialog(ui, view, &mut actions);
    }
    if state.sign_out_confirm {
        screens::sign_out_dialog(ui, state, &mut actions);
    }
    actions
}

pub fn texture_for<'a>(
    ctx: &egui::Context,
    state: &'a mut UiState,
    key: &str,
    bytes: &[u8],
) -> Option<&'a egui::TextureHandle> {
    if !state.textures.contains_key(key) {
        let image = image::load_from_memory(bytes).ok()?;
        let rgba = image.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        let texture = ctx.load_texture(key.to_string(), color_image, egui::TextureOptions::LINEAR);
        if state.textures.len() > 256 {
            state.textures.clear();
        }
        state.textures.insert(key.to_string(), texture);
    }
    state.textures.get(key)
}

pub fn back_button(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    if ui.button("Back").clicked() {
        actions.push(Action::NavigateBack);
    }
}

pub fn error_banner(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(60, 24, 24))
        .corner_radius(6.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.colored_label(egui::Color32::from_rgb(255, 180, 180), text);
        });
}

pub fn info_banner(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(24, 44, 40))
        .corner_radius(6.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.colored_label(egui::Color32::from_rgb(170, 230, 210), text);
        });
}
