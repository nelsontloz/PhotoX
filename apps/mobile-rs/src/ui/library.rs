use chrono::{DateTime, Datelike, Local, NaiveDate, Utc};
use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::model::{
    Action, AppView, BackupStatus, LibraryItem, MediaFilter, PhotoPermission, Provenance,
    ThumbRequest, ThumbState, device_thumb_key, resolve_backup_status, server_thumb_key,
};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, BannerTone, format_count};
use crate::ui::{LibraryFilter, UiState, texture_for};

const GRID_GAP: f32 = 6.0;

pub fn library_top_bar(
    ui: &mut Ui,
    view: &AppView,
    state: &mut UiState,
    actions: &mut Vec<Action>,
) {
    if state.selection_mode {
        selection_header(ui, view, state, actions);
        return;
    }

    let library = &view.library;
    let header_title = library
        .title
        .clone()
        .unwrap_or_else(|| "Gallery".to_string());
    let pill_title = library
        .title
        .clone()
        .unwrap_or_else(|| "All photos".to_string());
    let photos = library.items.iter().filter(|item| !item.is_video()).count();
    let videos = library.items.iter().filter(|item| item.is_video()).count();
    let more = if library.has_more_device || library.has_more_server {
        "+"
    } else {
        ""
    };
    let pill_subtitle = format!(
        "{}{} Photos · {}{} Videos",
        format_count(photos),
        more,
        format_count(videos),
        more
    );

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let has_back = library.folder_id.is_some();
        let buttons_w = 3.0 * 38.0 + 2.0 * 6.0;
        let reserved = buttons_w + 6.0 + if has_back { 38.0 + 6.0 } else { 0.0 };
        let title_width = (ui.available_width() - reserved).max(80.0);
        if has_back && theme::icon_button(ui, Icon::ChevronLeft, "Back", false).clicked() {
            actions.push(Action::NavigateBack);
        }
        ui.allocate_ui_with_layout(
            vec2(title_width, 26.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(header_title)
                            .size(20.0)
                            .strong()
                            .color(theme::ON_SURFACE),
                    )
                    .truncate(),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::icon_button(ui, Icon::Person, "Settings", false).clicked() {
                actions.push(Action::OpenSettings);
            }
            if theme::icon_button(ui, Icon::Tune, "Settings", false).clicked() {
                actions.push(Action::OpenSettings);
            }
            let search_active = state.search_open;
            if theme::icon_button(ui, Icon::Search, "Search", search_active).clicked() {
                state.search_open = !state.search_open;
                if !state.search_open {
                    state.search_query.clear();
                }
            }
        });
    });

    if state.search_open {
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut state.search_query)
                .hint_text("Search by file name")
                .desired_width(f32::INFINITY),
        );
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let buttons_w = 3.0 * 38.0 + 2.0 * 6.0;
        let pill_w = (ui.available_width() - buttons_w - 6.0).max(120.0);
        if album_pill(ui, &pill_title, &pill_subtitle, pill_w).clicked() {
            actions.push(Action::OpenTab(crate::model::Tab::Albums));
        }
        let grid_icon = if state.grid_columns >= 3 {
            Icon::Grid
        } else {
            Icon::GridDense
        };
        if theme::icon_button_colored(
            ui,
            grid_icon,
            "Toggle grid density",
            theme::CARD,
            theme::PRIMARY,
        )
        .clicked()
        {
            state.grid_columns = if state.grid_columns >= 3 { 2 } else { 3 };
        }
        if theme::icon_button(ui, Icon::CheckCircle, "Select photos", state.selection_mode)
            .clicked()
        {
            state.selection_mode = true;
        }
        if theme::icon_button(ui, Icon::Refresh, "Refresh", false).clicked() {
            actions.push(Action::RefreshLibrary);
        }
    });

    ui.add_space(4.0);
    egui::ScrollArea::horizontal()
        .id_salt("photox-filter-chips")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let chips = [
                    (LibraryFilter::All, "All", Icon::All),
                    (LibraryFilter::Photos, "Photos", Icon::Photo),
                    (LibraryFilter::Videos, "Videos", Icon::Video),
                    (LibraryFilter::NotBackedUp, "Not backed up", Icon::Cloud),
                ];
                for (filter, label, icon) in chips {
                    if theme::filter_chip(ui, label, icon, state.library_filter == filter).clicked()
                    {
                        state.library_filter = filter;
                    }
                }
            });
        });
}

fn selection_header(ui: &mut Ui, view: &AppView, state: &mut UiState, actions: &mut Vec<Action>) {
    let count = view.library.selected.len();
    ui.horizontal(|ui| {
        if theme::secondary_button(ui, "Cancel").clicked() {
            state.selection_mode = false;
            actions.push(Action::ClearSelection);
        }
        ui.label(
            egui::RichText::new(format!("{count} selected"))
                .size(18.0)
                .strong()
                .color(theme::ON_SURFACE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if count > 0 && theme::primary_button(ui, "Back up now").clicked() {
                let local_ids: Vec<String> = view.library.selected.iter().cloned().collect();
                actions.push(Action::BackUpNow { local_ids });
                actions.push(Action::ClearSelection);
                state.selection_mode = false;
            }
        });
    });
    ui.label(
        egui::RichText::new(
            "Tap photos on this phone to add them to the selection, then back them up.",
        )
        .size(11.0)
        .color(theme::ON_SURFACE_VARIANT),
    );
}

fn album_pill(ui: &mut Ui, title: &str, subtitle: &str, width: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click());
    let bg = if response.hovered() {
        theme::SURFACE_HIGH
    } else {
        theme::CARD
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 24.0, bg);
    painter.circle_filled(
        pos2(rect.left() + 16.0, rect.center().y),
        5.0,
        theme::PRIMARY_CONTAINER,
    );
    let clip = painter.with_clip_rect(rect);
    let text_x = rect.left() + 28.0;
    let title_galley = clip.layout_no_wrap(
        title.to_string(),
        FontId::proportional(16.0),
        theme::ON_SURFACE,
    );
    let title_w = title_galley.size().x;
    clip.galley(
        pos2(text_x, rect.top() + 8.0),
        title_galley,
        theme::ON_SURFACE,
    );
    let chevron_center = pos2(
        (text_x + title_w + 12.0).min(rect.right() - 16.0),
        rect.top() + 17.0,
    );
    icons::paint(
        &clip,
        Rect::from_center_size(chevron_center, Vec2::splat(14.0)),
        Icon::ChevronDown,
        theme::ON_SURFACE_VARIANT,
        1.6,
    );
    clip.text(
        pos2(text_x, rect.top() + 27.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(10.5),
        theme::ON_SURFACE_VARIANT,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    response
}

pub fn library_screen(ui: &mut Ui, view: &AppView, state: &mut UiState, actions: &mut Vec<Action>) {
    let library = &view.library;
    let filter = state.library_filter;
    let query = state.search_query.trim().to_lowercase();
    let filtered: Vec<&LibraryItem> = library
        .items
        .iter()
        .filter(|item| {
            matches_filter(item, filter)
                && (query.is_empty() || item.title().to_lowercase().contains(&query))
        })
        .collect();
    let more = library.has_more_device || library.has_more_server;

    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 12,
            right: 12,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            let scroll = egui::ScrollArea::vertical()
                .id_salt("photox-library")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(8.0);
                    draw_notices(ui, view, state, actions);
                    draw_sync_card(ui, view);
                    ui.add_space(10.0);

                    if library.items.is_empty() {
                        draw_empty_library(ui, view, actions);
                        return;
                    }
                    if filtered.is_empty() {
                        draw_no_matches(ui, state);
                        return;
                    }

                    let cols = state.grid_columns.clamp(2, 3);
                    let tile = ((ui.available_width() - GRID_GAP * (cols as f32 - 1.0))
                        / cols as f32)
                        .floor()
                        .max(72.0);
                    let mut index = 0usize;
                    while index < filtered.len() {
                        let key = day_key(filtered[index].date());
                        let start = index;
                        while index < filtered.len() && day_key(filtered[index].date()) == key {
                            index += 1;
                        }
                        let (label, subtitle) = day_labels(key);
                        draw_day_header(ui, &label, &subtitle, state);
                        ui.add_space(4.0);
                        for chunk in filtered[start..index].chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = GRID_GAP;
                                for item in chunk {
                                    draw_tile(ui, view, state, item, tile, actions);
                                }
                            });
                            ui.add_space(GRID_GAP);
                        }
                        ui.add_space(10.0);
                    }

                    if more {
                        ui.vertical_centered(|ui| {
                            if library.loading_more {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new("Loading more…")
                                        .size(11.0)
                                        .color(theme::ON_SURFACE_VARIANT),
                                );
                            } else if theme::secondary_button(ui, "Load more").clicked() {
                                actions.push(Action::LoadMoreLibrary);
                            }
                        });
                    }
                    ui.add_space(88.0);
                });
            if more
                && !library.loading_more
                && scroll.state.clamped_offset().y + scroll.inner_rect.height()
                    >= scroll.content_size.y - 260.0
            {
                actions.push(Action::LoadMoreLibrary);
            }
        });

    draw_fab(ui, view, actions);
}

fn matches_filter(item: &LibraryItem, filter: LibraryFilter) -> bool {
    match filter {
        LibraryFilter::All => true,
        LibraryFilter::Photos => !item.is_video(),
        LibraryFilter::Videos => item.is_video(),
        LibraryFilter::NotBackedUp => item.provenance == Provenance::DeviceOnly,
    }
}

fn draw_notices(ui: &mut Ui, view: &AppView, state: &mut UiState, actions: &mut Vec<Action>) {
    let library = &view.library;
    if view.auth_required {
        if theme::banner(
            ui,
            BannerTone::Danger,
            Icon::Alert,
            "Session expired",
            "Your session is no longer valid. Sign out and sign in again.",
            Some("Sign out"),
        ) {
            state.sign_out_confirm = true;
        }
        ui.add_space(8.0);
    }
    if let Some(error) = &library.error {
        if theme::banner(
            ui,
            BannerTone::Danger,
            Icon::Alert,
            "Could not read your library",
            error,
            Some("Try again"),
        ) {
            actions.push(Action::RefreshLibrary);
        }
        ui.add_space(8.0);
    }
    let server_down = library.server_error.is_some()
        || (!library.server_available && library.folder_id.is_none());
    if server_down {
        let detail = library
            .server_error
            .clone()
            .unwrap_or_else(|| "Server unavailable".to_string());
        let message = format!(
            "Showing photos on this phone. Server photos reappear when the connection is back. ({detail})"
        );
        if theme::banner(
            ui,
            BannerTone::Warning,
            Icon::CloudOff,
            "Server unavailable",
            &message,
            Some("Try again"),
        ) {
            actions.push(Action::RetryServerLibrary);
        }
        ui.add_space(8.0);
    } else if !view.permission.can_read() && !library.items.is_empty() {
        if theme::banner(
            ui,
            BannerTone::Warning,
            Icon::Alert,
            "Photo access is off",
            "Server photos are shown. Allow photo access to see and back up this phone's photos.",
            Some("Allow photo access"),
        ) {
            actions.push(Action::RefreshPermission);
        }
        ui.add_space(8.0);
    } else if view.permission == PhotoPermission::Limited {
        theme::banner(
            ui,
            BannerTone::Info,
            Icon::Info,
            "Only some photos are visible",
            "You shared a subset of your library with PhotoX, so only those photos can be backed up.",
            None,
        );
        ui.add_space(8.0);
    } else if let Some(note) = &library.scope_note {
        if theme::banner(
            ui,
            BannerTone::Info,
            Icon::Folder,
            "Backup scope",
            note,
            Some("Folders"),
        ) {
            actions.push(Action::OpenTab(crate::model::Tab::Albums));
        }
        ui.add_space(8.0);
    }
}

fn draw_sync_card(ui: &mut Ui, view: &AppView) {
    let stats = view.stats;
    let server_down = !view.library.server_available && view.library.folder_id.is_none();
    let (icon, title, badge, accent) = if view.syncing || view.discovering {
        (
            Icon::Refresh,
            if view.discovering {
                "Reading your library"
            } else {
                "Backing up your library"
            },
            "Syncing",
            theme::PRIMARY,
        )
    } else if server_down {
        (
            Icon::CloudOff,
            "Server unavailable",
            "Offline",
            theme::TERTIARY,
        )
    } else if view.settings.paused {
        (Icon::CloudOff, "Backups paused", "Paused", theme::TERTIARY)
    } else if stats.failed > 0 {
        (
            Icon::Alert,
            "Uploads need attention",
            "Failed",
            theme::ERROR,
        )
    } else if stats.pending > 0 {
        (Icon::Cloud, "Backing up", "Pending", theme::PRIMARY)
    } else {
        (
            Icon::CloudDone,
            "Library synced",
            "Up to date",
            theme::PRIMARY,
        )
    };
    let subtitle = format!(
        "{} photos · {} videos · {} pending",
        format_count(stats.photos as usize),
        format_count(stats.videos as usize),
        format_count(stats.pending as usize),
    );
    let badge_text = match (stats.failed, stats.pending) {
        (failed, _) if failed > 0 && !(view.syncing || view.discovering) => {
            format!("{failed} failed")
        }
        (_, pending) if pending > 0 && !(view.syncing || view.discovering) => {
            format!("{pending} pending")
        }
        _ => badge.to_string(),
    };
    egui::Frame::new()
        .fill(theme::SURFACE_LOW)
        .corner_radius(14.0)
        .inner_margin(egui::Margin::same(10))
        .stroke(Stroke::new(1.0, theme::BORDER))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                ui.painter()
                    .circle_filled(icon_rect.center(), 15.0, theme::with_alpha(accent, 30));
                icons::paint(ui.painter(), icon_rect.shrink(7.0), icon, accent, 1.7);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        egui::RichText::new(title)
                            .size(12.0)
                            .strong()
                            .color(theme::ON_SURFACE),
                    );
                    ui.label(
                        egui::RichText::new(&subtitle)
                            .size(10.0)
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::Frame::new()
                        .fill(theme::with_alpha(accent, 30))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(badge_text)
                                    .size(10.0)
                                    .strong()
                                    .color(accent),
                            );
                        });
                });
            });
        });
}

fn draw_empty_library(ui: &mut Ui, view: &AppView, actions: &mut Vec<Action>) {
    if view.library.loading {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.spinner();
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("Loading library…")
                    .size(13.0)
                    .color(theme::ON_SURFACE_VARIANT),
            );
        });
        return;
    }
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        if !view.permission.can_read() {
            ui.label(
                egui::RichText::new("Photo access is off")
                    .size(16.0)
                    .strong()
                    .color(theme::ON_SURFACE),
            );
            ui.label(
                egui::RichText::new(
                    "Allow photo access to see and back up this phone's photos.",
                )
                .size(12.0)
                .color(theme::ON_SURFACE_VARIANT),
            );
            ui.add_space(8.0);
            if theme::primary_button(ui, "Allow photo access").clicked() {
                actions.push(Action::RefreshPermission);
            }
        } else {
            ui.label(
                egui::RichText::new("Nothing here yet")
                    .size(16.0)
                    .strong()
                    .color(theme::ON_SURFACE),
            );
            ui.label(
                egui::RichText::new(
                    "Nothing on this phone or on the server yet. Photos appear here from either side.",
                )
                .size(12.0)
                .color(theme::ON_SURFACE_VARIANT),
            );
        }
    });
}

fn draw_no_matches(ui: &mut Ui, state: &mut UiState) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        let title = if state.library_filter == LibraryFilter::NotBackedUp {
            "Everything loaded is backed up"
        } else {
            "No photos match"
        };
        ui.label(
            egui::RichText::new(title)
                .size(16.0)
                .strong()
                .color(theme::ON_SURFACE),
        );
        ui.label(
            egui::RichText::new("Filters only cover the photos this screen has loaded so far.")
                .size(12.0)
                .color(theme::ON_SURFACE_VARIANT),
        );
        ui.add_space(8.0);
        if theme::link_button(ui, "Show all").clicked() {
            state.library_filter = LibraryFilter::All;
            state.search_query.clear();
            state.search_open = false;
        }
    });
}

fn draw_day_header(ui: &mut Ui, label: &str, subtitle: &str, state: &mut UiState) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .size(18.0)
                .strong()
                .color(theme::ON_SURFACE),
        );
        ui.label(
            egui::RichText::new(subtitle)
                .size(11.0)
                .color(theme::ON_SURFACE_VARIANT),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::link_button(ui, "Select").clicked() {
                state.selection_mode = true;
            }
        });
    });
}

fn day_key(date: Option<DateTime<Utc>>) -> Option<NaiveDate> {
    date.map(|d| d.with_timezone(&Local).date_naive())
}

fn day_labels(key: Option<NaiveDate>) -> (String, String) {
    let Some(day) = key else {
        return ("Undated".to_string(), "No date".to_string());
    };
    let today = Local::now().date_naive();
    let yesterday = today.pred_opt().unwrap_or(today);
    let month = crate::model::MONTH_ABBREVIATIONS
        .get(day.month0() as usize)
        .copied()
        .unwrap_or("Jan");
    let label = if day == today {
        "Today".to_string()
    } else if day == yesterday {
        "Yesterday".to_string()
    } else if day.year() == today.year() {
        format!("{} {}", month, day.day())
    } else {
        format!("{} {}, {}", month, day.day(), day.year())
    };
    let weekday = day.format("%A");
    let subtitle = format!("{}, {} {}", weekday, month, day.day());
    (label, subtitle)
}

fn draw_tile(
    ui: &mut Ui,
    view: &AppView,
    state: &mut UiState,
    item: &LibraryItem,
    size: f32,
    actions: &mut Vec<Action>,
) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let key = item.key();
    let selected = view.library.selected.contains(&key);
    let wanted = (size * ui.ctx().pixels_per_point()).ceil() as u32;
    let thumb_size = (wanted.div_ceil(128) * 128).clamp(256, 768);
    let thumb_key = if let Some(device) = &item.device {
        device_thumb_key(&device.local_id, thumb_size)
    } else if let Some(server) = &item.server {
        match &server.thumbnail_file_id {
            Some(file_id) => server_thumb_key(file_id),
            None => String::new(),
        }
    } else {
        String::new()
    };

    if !thumb_key.is_empty() && !view.thumbs.contains_key(&thumb_key) {
        let request = if let Some(device) = &item.device {
            Some(ThumbRequest::Device {
                local_id: device.local_id.clone(),
                size: thumb_size,
            })
        } else {
            item.server
                .as_ref()
                .and_then(|s| s.thumbnail_file_id.clone())
                .map(|file_id| ThumbRequest::Server { file_id })
        };
        if let Some(request) = request {
            actions.push(Action::RequestThumb {
                key: thumb_key.clone(),
                request,
            });
        }
    }

    let image = if thumb_key.is_empty() {
        None
    } else {
        match view.thumbs.get(&thumb_key) {
            Some(ThumbState::Ready(bytes)) => texture_for(ui.ctx(), state, &thumb_key, bytes)
                .map(|texture| (texture.id(), texture.resolution_vec2())),
            _ => None,
        }
    };

    let painter = ui.painter();
    painter.rect_filled(rect, 12.0, theme::CARD);
    if let Some((texture_id, texture_size)) = image {
        egui::Image::new(egui::load::SizedTexture::new(texture_id, texture_size))
            .uv(cover_uv(texture_size))
            .fit_to_exact_size(rect.size())
            .corner_radius(12.0)
            .paint_at(ui, rect);
    } else {
        let placeholder = match view.thumbs.get(&thumb_key) {
            Some(ThumbState::Failed) => Icon::Alert,
            Some(ThumbState::Loading) => Icon::Photo,
            Some(ThumbState::Ready(_)) => Icon::Photo,
            None => {
                if item.is_video() {
                    Icon::Video
                } else {
                    Icon::Photo
                }
            }
        };
        icons::paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(size * 0.28)),
            placeholder,
            theme::OUTLINE_VARIANT,
            1.8,
        );
        if matches!(view.thumbs.get(&thumb_key), Some(ThumbState::Loading)) {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "…",
                FontId::proportional(20.0),
                theme::ON_SURFACE_VARIANT,
            );
        }
    }

    let painter = ui.painter();
    if state.selection_mode && !selected {
        painter.rect_filled(rect, 12.0, Color32::from_rgba_unmultiplied(0, 0, 0, 110));
    }

    if item.device.is_some() && item.is_video() {
        let pill = Rect::from_min_size(
            pos2(rect.left() + 6.0, rect.bottom() - 24.0),
            vec2(24.0, 18.0),
        );
        painter.rect_filled(pill, 6.0, Color32::from_rgba_unmultiplied(0, 0, 0, 170));
        icons::paint(
            painter,
            pill.shrink(4.0),
            Icon::Play,
            theme::ON_SURFACE,
            1.4,
        );
    }

    draw_tile_mark(painter, rect, view, item);

    if state.selection_mode && item.device.is_some() {
        let center = pos2(rect.right() - 14.0, rect.top() + 14.0);
        if selected {
            painter.circle_filled(center, 10.0, theme::PRIMARY_CONTAINER);
            icons::paint(
                painter,
                Rect::from_center_size(center, Vec2::splat(13.0)),
                Icon::Check,
                theme::ON_PRIMARY_CONTAINER,
                2.0,
            );
        } else {
            painter.circle_filled(center, 10.0, Color32::from_rgba_unmultiplied(0, 0, 0, 120));
            painter.circle_stroke(center, 9.0, Stroke::new(1.5, theme::ON_SURFACE));
        }
    }
    if selected {
        painter.rect_stroke(
            rect.shrink(1.0),
            11.0,
            Stroke::new(2.0, theme::PRIMARY),
            egui::StrokeKind::Inside,
        );
    }

    let label = format!("{}, {}", item.title(), tile_mark_label(view, item));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let response = response.on_hover_text(item.title());
    if response.clicked() {
        if state.selection_mode && item.device.is_some() {
            actions.push(Action::ToggleSelect { local_id: key });
        } else {
            actions.push(Action::OpenViewer { key });
        }
    } else if (response.secondary_clicked() || response.long_touched()) && item.device.is_some() {
        state.selection_mode = true;
        actions.push(Action::ToggleSelect { local_id: key });
    }
}

fn tile_mark(view: &AppView, item: &LibraryItem) -> (Icon, Color32, bool, Option<f32>) {
    if let Some(device) = &item.device {
        let transfer = &view.transfer;
        if transfer.active() && transfer.local_id.as_deref() == Some(device.local_id.as_str()) {
            let fraction = if transfer.phase == crate::model::TransferPhase::Uploading {
                Some(transfer.fraction())
            } else {
                None
            };
            return (Icon::Upload, theme::PRIMARY, true, fraction);
        }
        let status = resolve_backup_status(
            view.library.states.get(&device.local_id).copied(),
            device,
            &view.settings,
            MediaFilter,
        );
        return match status {
            BackupStatus::BackedUp => (Icon::Check, theme::PRIMARY, true, None),
            BackupStatus::Uploading => (Icon::Upload, theme::PRIMARY, true, None),
            BackupStatus::Queued => (
                Icon::Circle,
                Color32::from_rgb(0xd2, 0xd2, 0xaa),
                true,
                None,
            ),
            BackupStatus::Failed => (Icon::Alert, theme::ERROR, true, None),
            BackupStatus::Excluded => (Icon::Circle, theme::OUTLINE, true, None),
            BackupStatus::Unknown => (Icon::Circle, theme::ON_SURFACE_VARIANT, true, None),
        };
    }
    (Icon::Cloud, theme::ON_SURFACE_VARIANT, false, None)
}

fn tile_mark_label(view: &AppView, item: &LibraryItem) -> &'static str {
    if let Some(device) = &item.device {
        let status = resolve_backup_status(
            view.library.states.get(&device.local_id).copied(),
            device,
            &view.settings,
            MediaFilter,
        );
        return match status {
            BackupStatus::BackedUp => "Backed up",
            BackupStatus::Uploading => "Uploading",
            BackupStatus::Queued => "Queued",
            BackupStatus::Failed => "Failed",
            BackupStatus::Excluded => "Excluded",
            BackupStatus::Unknown => "Not backed up",
        };
    }
    "Online only"
}

fn draw_tile_mark(painter: &egui::Painter, rect: Rect, view: &AppView, item: &LibraryItem) {
    let (icon, color, disc, progress) = tile_mark(view, item);
    let center = pos2(rect.right() - 14.0, rect.bottom() - 14.0);
    if disc {
        painter.circle_filled(center, 10.0, Color32::from_rgba_unmultiplied(0, 0, 0, 170));
        if let Some(fraction) = progress {
            let radius = 11.5;
            let points: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let angle = -std::f32::consts::FRAC_PI_2
                        + fraction * std::f32::consts::TAU * (i as f32 / 24.0);
                    pos2(
                        center.x + radius * angle.cos(),
                        center.y + radius * angle.sin(),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(2.0, theme::PRIMARY)));
        }
    }
    icons::paint(
        painter,
        Rect::from_center_size(center, Vec2::splat(14.0)),
        icon,
        color,
        1.7,
    );
}

fn cover_uv(texture_size: Vec2) -> Rect {
    let aspect = texture_size.x / texture_size.y.max(1.0);
    if aspect > 1.0 {
        let w = 1.0 / aspect;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = aspect;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

fn draw_fab(ui: &mut Ui, view: &AppView, actions: &mut Vec<Action>) {
    let safe = view.platform;
    let offset = vec2(
        -(16.0 + safe.safe_right),
        -(theme::NAV_HEIGHT + 16.0 + safe.safe_bottom),
    );
    egui::Area::new(egui::Id::unique("photox-sync-fab"))
        .order(egui::Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, offset)
        .show(ui.ctx(), |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(108.0, 48.0), Sense::click());
            let bg = if response.hovered() {
                Color32::from_rgb(0x1f, 0x7c, 0xf5)
            } else {
                theme::PRIMARY_CONTAINER
            };
            ui.painter().rect_filled(rect, 24.0, bg);
            let icon_rect = Rect::from_center_size(
                pos2(rect.left() + 24.0, rect.center().y),
                Vec2::splat(20.0),
            );
            icons::paint(
                ui.painter(),
                icon_rect,
                Icon::Refresh,
                theme::ON_PRIMARY_CONTAINER,
                1.9,
            );
            let label = if view.syncing || view.discovering {
                "Syncing"
            } else {
                "Sync"
            };
            ui.painter().text(
                pos2(rect.left() + 42.0, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(13.0),
                theme::ON_PRIMARY_CONTAINER,
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            if response.clicked() {
                actions.push(Action::SyncNow);
            }
        });
}
