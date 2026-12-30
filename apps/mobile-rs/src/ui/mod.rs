pub mod icons;
pub mod library;
pub mod screens;
pub mod shell;
pub mod theme;
pub mod viewer;

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;

use crate::model::{
    Action, AppView, DecodedImage, GalleryFilter, GalleryLayout, GalleryLayoutKey, LruKeys, Route,
    THUMB_CACHE_CAP, Tab,
};

pub const TEXTURE_CACHE_CAP: usize = THUMB_CACHE_CAP;

pub struct GalleryLayoutCache {
    pub key: GalleryLayoutKey,
    pub layout: Arc<GalleryLayout>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Photos,
    Videos,
    NotBackedUp,
}

impl From<LibraryFilter> for GalleryFilter {
    fn from(filter: LibraryFilter) -> Self {
        match filter {
            LibraryFilter::All => GalleryFilter::All,
            LibraryFilter::Photos => GalleryFilter::Photos,
            LibraryFilter::Videos => GalleryFilter::Videos,
            LibraryFilter::NotBackedUp => GalleryFilter::NotBackedUp,
        }
    }
}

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
    pub preview_key: Option<String>,
    pub video_key: Option<String>,
    pub video_rect: Option<(i32, i32, i32, i32)>,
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
    pub texture_order: LruKeys,
    pub gallery_layout: Option<GalleryLayoutCache>,
    pub viewer: ViewerUi,
    pub pending_tab: Option<crate::model::Tab>,
    pub last_scroll_pixels: f32,
    pub grid_columns: usize,
    pub selection_mode: bool,
    pub search_open: bool,
    pub search_query: String,
    pub library_filter: LibraryFilter,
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
            texture_order: LruKeys::default(),
            gallery_layout: None,
            viewer: ViewerUi::default(),
            pending_tab: None,
            last_scroll_pixels: 0.0,
            grid_columns: 3,
            selection_mode: false,
            search_open: false,
            search_query: String::new(),
            library_filter: LibraryFilter::All,
        }
    }
}

pub fn install_theme(ctx: &egui::Context) {
    theme::install(ctx);
}

pub fn render(ui: &mut egui::Ui, view: &AppView, state: &mut UiState) -> Vec<Action> {
    let mut actions = Vec::new();
    if !view.signed_in && state.login_was_signed_in {
        state.login.email.clear();
        state.login.password.clear();
        state.login.local_error = None;
        state.server_edit_open = false;
        state.textures.clear();
        state.texture_order.clear();
        state.gallery_layout = None;
        state.sign_out_confirm = false;
        state.selection_mode = false;
        state.search_open = false;
        state.search_query.clear();
        state.library_filter = LibraryFilter::All;
        state.grid_columns = 3;
    }
    state.login_was_signed_in = view.signed_in;
    if !matches!(
        view.route,
        Route::Shell(Tab::Library) | Route::AlbumDetail { .. }
    ) {
        state.selection_mode = false;
    }

    if view.viewer.is_none() && state.viewer.item_key.is_some() {
        if state.viewer.video_key.is_some() || state.viewer.video_rect.is_some() {
            crate::platform::set_video_surface_rect(None);
        }
        if let Some(key) = state.viewer.preview_key.take() {
            remove_texture(state, &key);
        }
        state.viewer = ViewerUi::default();
    }

    if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack)) {
        if view.viewer.is_some()
            || view.folder_sheet.is_some()
            || matches!(view.route, Route::AlbumDetail { .. } | Route::Settings)
        {
            actions.push(Action::NavigateBack);
        } else if state.selection_mode {
            state.selection_mode = false;
            actions.push(Action::ClearSelection);
        } else if state.search_open {
            state.search_open = false;
            state.search_query.clear();
        } else if matches!(view.route, Route::Shell(_) | Route::Login) {
            crate::platform::move_task_to_back();
        }
    }

    ui.painter().rect_filled(ui.max_rect(), 0.0, theme::SURFACE);
    let safe = view.platform;
    let margin = egui::Margin {
        left: safe.safe_left.round().clamp(0.0, 127.0) as i8,
        right: safe.safe_right.round().clamp(0.0, 127.0) as i8,
        top: safe.safe_top.round().clamp(0.0, 127.0) as i8,
        bottom: (safe.safe_bottom.max(safe.ime_bottom))
            .round()
            .clamp(0.0, 127.0) as i8,
    };
    egui::Frame::new()
        .fill(theme::SURFACE)
        .inner_margin(margin)
        .show(ui, |ui| {
            if let Some(viewer) = &view.viewer {
                viewer::viewer_screen(ui, view, viewer, state, &mut actions);
                return;
            }
            match &view.route {
                Route::Login => {
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        screens::login_screen(ui, view, state, &mut actions)
                    });
                }
                Route::Shell(tab) => {
                    let tab = *tab;
                    egui::Panel::bottom("photox-nav")
                        .exact_size(theme::NAV_HEIGHT)
                        .frame(egui::Frame::new().fill(theme::SURFACE))
                        .show(ui, |ui| nav_bar(ui, view, &mut actions));
                    match tab {
                        Tab::Library => {
                            gallery_top_panel(ui, view, state, &mut actions);
                            egui::CentralPanel::no_frame().show(ui, |ui| {
                                library::library_screen(ui, view, state, &mut actions)
                            });
                        }
                        Tab::Albums => {
                            egui::CentralPanel::no_frame().show(ui, |ui| {
                                screens::albums_screen(ui, view, state, &mut actions)
                            });
                        }
                        Tab::Backup => {
                            egui::CentralPanel::no_frame().show(ui, |ui| {
                                screens::backup_screen(ui, view, state, &mut actions)
                            });
                        }
                    }
                }
                Route::AlbumDetail { .. } => {
                    gallery_top_panel(ui, view, state, &mut actions);
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        library::library_screen(ui, view, state, &mut actions)
                    });
                }
                Route::Settings => {
                    egui::Panel::bottom("photox-nav")
                        .exact_size(theme::NAV_HEIGHT)
                        .frame(egui::Frame::new().fill(theme::SURFACE))
                        .show(ui, |ui| nav_bar(ui, view, &mut actions));
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        screens::settings_screen(ui, view, state, &mut actions)
                    });
                }
            }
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

fn gallery_top_panel(
    ui: &mut egui::Ui,
    view: &AppView,
    state: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::Panel::top("photox-library-top")
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE)
                .inner_margin(egui::Margin {
                    left: 16,
                    right: 16,
                    top: 10,
                    bottom: 8,
                }),
        )
        .show(ui, |ui| {
            library::library_top_bar(ui, view, state, actions);
        });
}

fn nav_bar(ui: &mut egui::Ui, view: &AppView, actions: &mut Vec<Action>) {
    let active = match &view.route {
        Route::Shell(Tab::Backup) => 0,
        Route::Shell(Tab::Albums) => 1,
        Route::Shell(Tab::Library) | Route::AlbumDetail { .. } => 2,
        Route::Settings => 3,
        Route::Login => 2,
    };
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.max_rect().top(),
        egui::Stroke::new(1.0, theme::BORDER),
    );
    let width = ui.available_width() / 4.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let items = [
            (
                "Dashboard",
                icons::Icon::Dashboard,
                0usize,
                Action::OpenTab(Tab::Backup),
            ),
            (
                "Folders",
                icons::Icon::Folder,
                1,
                Action::OpenTab(Tab::Albums),
            ),
            (
                "Gallery",
                icons::Icon::Gallery,
                2,
                Action::OpenTab(Tab::Library),
            ),
            ("Settings", icons::Icon::Settings, 3, Action::OpenSettings),
        ];
        for (label, icon, index, action) in items {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, theme::NAV_HEIGHT), egui::Sense::click());
            let color = if active == index {
                theme::PRIMARY
            } else {
                theme::ON_SURFACE_VARIANT
            };
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.center().x, rect.top() + 22.0),
                egui::Vec2::splat(22.0),
            );
            icons::paint(ui.painter(), icon_rect, icon, color, 1.8);
            ui.painter().text(
                egui::pos2(rect.center().x, rect.top() + 45.0),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(10.0),
                color,
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            if response.clicked() {
                actions.push(action);
            }
        }
    });
}

pub fn texture_for<'a>(
    ctx: &egui::Context,
    state: &'a mut UiState,
    key: &str,
    image: &DecodedImage,
) -> Option<&'a egui::TextureHandle> {
    if !state.textures.contains_key(key) {
        let size = [image.width, image.height];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &image.pixels);
        let texture = ctx.load_texture(key.to_string(), color_image, egui::TextureOptions::LINEAR);
        state.textures.insert(key.to_string(), texture);
        state.texture_order.touch(key);
        while state.textures.len() > TEXTURE_CACHE_CAP {
            let Some(old) = state.texture_order.pop_oldest() else {
                break;
            };
            state.textures.remove(&old);
        }
    } else {
        state.texture_order.touch(key);
    }
    state.textures.get(key)
}

pub fn texture_lookup(state: &mut UiState, key: &str) -> Option<(egui::TextureId, egui::Vec2)> {
    if !state.textures.contains_key(key) {
        return None;
    }
    state.texture_order.touch(key);
    let texture = state.textures.get(key)?;
    Some((texture.id(), texture.resolution_vec2()))
}

pub fn remove_texture(state: &mut UiState, key: &str) {
    state.textures.remove(key);
    state.texture_order.remove(key);
}

impl UiState {
    pub fn gallery_layout(
        &mut self,
        key: GalleryLayoutKey,
        build: impl FnOnce() -> GalleryLayout,
    ) -> Arc<GalleryLayout> {
        if let Some(cache) = &self.gallery_layout
            && cache.key == key
        {
            return cache.layout.clone();
        }
        let layout = Arc::new(build());
        self.gallery_layout = Some(GalleryLayoutCache {
            key,
            layout: layout.clone(),
        });
        layout
    }
}

pub fn back_button(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    if theme::icon_button(ui, icons::Icon::ChevronLeft, "Back", false).clicked() {
        actions.push(Action::NavigateBack);
    }
}

pub fn error_banner(ui: &mut egui::Ui, text: &str) {
    theme::banner(
        ui,
        theme::BannerTone::Danger,
        icons::Icon::Alert,
        "Error",
        text,
        None,
    );
}

pub fn info_banner(ui: &mut egui::Ui, text: &str) {
    theme::banner(
        ui,
        theme::BannerTone::Info,
        icons::Icon::Info,
        "Note",
        text,
        None,
    );
}
