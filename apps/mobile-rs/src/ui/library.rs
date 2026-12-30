use chrono::{Datelike, Local};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Ui, Vec2};

use crate::model::{
    Action, AppView, BackupStatus, LibraryItem, MediaFilter, Provenance, ThumbRequest, ThumbState,
    device_thumb_key, month_label, resolve_backup_status, server_thumb_key,
};
use crate::ui::{UiState, back_button, error_banner, info_banner, texture_for};

const CELL: f32 = 112.0;

pub fn library_screen(ui: &mut Ui, view: &AppView, state: &mut UiState, actions: &mut Vec<Action>) {
    let library = &view.library;
    ui.horizontal(|ui| {
        if library.folder_id.is_some() {
            back_button(ui, actions);
        }
        ui.heading(
            library
                .title
                .clone()
                .unwrap_or_else(|| "Library".to_string()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Refresh").clicked() {
                actions.push(Action::RefreshLibrary);
            }
            if ui.button("Settings").clicked() {
                actions.push(Action::OpenSettings);
            }
        });
    });

    if let Some(note) = &library.scope_note {
        ui.horizontal(|ui| {
            info_banner(ui, note);
            if library.folder_id.is_none() && ui.button("Albums").clicked() {
                actions.push(Action::OpenTab(crate::model::Tab::Albums));
            }
        });
    }

    if let Some(error) = &library.error {
        error_banner(ui, error);
    }
    if let Some(error) = &library.server_error {
        ui.horizontal(|ui| {
            error_banner(ui, &format!("Server unavailable: {error}"));
            if ui.button("Retry").clicked() {
                actions.push(Action::RetryServerLibrary);
            }
        });
    } else if !library.server_available && library.folder_id.is_none() {
        ui.horizontal(|ui| {
            error_banner(ui, "Server unavailable");
            if ui.button("Retry").clicked() {
                actions.push(Action::RetryServerLibrary);
            }
        });
    }
    if !view.permission.can_read() {
        ui.horizontal(|ui| {
            info_banner(
                ui,
                "Photo access is needed to back up this device's library.",
            );
            if ui.button("Allow photo access").clicked() {
                actions.push(Action::RefreshPermission);
            }
        });
    } else if view.permission == crate::model::PhotoPermission::Limited {
        info_banner(
            ui,
            "Limited access: only the photos you selected are visible.",
        );
    }

    if !library.selected.is_empty() {
        ui.horizontal(|ui| {
            ui.label(format!("{} selected", library.selected.len()));
            if ui.button("Back up now").clicked() {
                actions.push(Action::BackUpNow {
                    local_ids: library.selected.iter().cloned().collect(),
                });
            }
            if ui.button("Cancel").clicked() {
                actions.push(Action::ClearSelection);
            }
        });
    } else if library.folder_id.is_some() && !library.items.is_empty() {
        ui.horizontal(|ui| {
            if ui.button("Back up album").clicked() {
                let ids = library
                    .items
                    .iter()
                    .filter_map(|item| item.device.as_ref().map(|d| d.local_id.clone()))
                    .collect();
                actions.push(Action::BackUpNow { local_ids: ids });
            }
        });
    }

    if view.syncing || view.discovering {
        ui.label(if view.discovering {
            "Reading your library…"
        } else {
            "Syncing…"
        });
    }
    if view.auth_required {
        ui.horizontal(|ui| {
            error_banner(
                ui,
                "Your session is no longer valid. Sign out and sign in again.",
            );
            if ui.button("Sign out").clicked() {
                state.sign_out_confirm = true;
            }
        });
    }

    if library.loading && library.items.is_empty() {
        ui.add_space(24.0);
        ui.label("Loading library…");
        return;
    }

    if library.items.is_empty() && !library.loading {
        ui.add_space(24.0);
        ui.label("Nothing here yet.");
        return;
    }

    let mut last_month: Option<String> = None;
    let available = ui.available_width();
    let columns = ((available / (CELL + 8.0)).floor() as usize).clamp(1, 8);

    let scroll = egui::ScrollArea::vertical()
        .id_salt("photox-library")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let items = &library.items;
            let mut index = 0usize;
            while index < items.len() {
                let item = &items[index];
                let month = item
                    .date()
                    .map(|d| {
                        let local = d.with_timezone(&Local);
                        (
                            format!("{:04}-{:02}", local.year(), local.month()),
                            month_label(local.year(), local.month()),
                        )
                    })
                    .unwrap_or_else(|| ("undated".into(), "Undated".into()));
                if last_month.as_deref() != Some(month.0.as_str()) {
                    ui.add_space(8.0);
                    ui.strong(&month.1);
                    last_month = Some(month.0);
                }
                ui.horizontal(|ui| {
                    for _ in 0..columns {
                        if index >= items.len() {
                            break;
                        }
                        let item = &items[index];
                        draw_tile(ui, view, state, item, actions);
                        index += 1;
                    }
                });
            }
            ui.add_space(8.0);
            if (library.has_more_device || library.has_more_server)
                && ui
                    .add_enabled(
                        !library.loading_more,
                        egui::Button::new(if library.loading_more {
                            "Loading more…"
                        } else {
                            "Load more"
                        }),
                    )
                    .clicked()
            {
                actions.push(Action::LoadMoreLibrary);
            }
        });
    if (library.has_more_device || library.has_more_server)
        && !library.loading_more
        && scroll.state.clamped_offset().y + scroll.inner_rect.height()
            >= scroll.content_size.y - 200.0
    {
        actions.push(Action::LoadMoreLibrary);
    }
}

fn draw_tile(
    ui: &mut Ui,
    view: &AppView,
    state: &mut UiState,
    item: &LibraryItem,
    actions: &mut Vec<Action>,
) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CELL), Sense::click_and_drag());
    let key = item.key();
    let selected = view.library.selected.contains(&key);
    let thumb_key = if let Some(device) = &item.device {
        device_thumb_key(&device.local_id, 128)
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
                size: 128,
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
            Some(ThumbState::Ready(bytes)) => {
                texture_for(ui.ctx(), state, &thumb_key, bytes).map(|t| t.id())
            }
            _ => None,
        }
    };

    let painter = ui.painter();
    let fill = if selected {
        Color32::from_rgb(38, 66, 58)
    } else {
        Color32::from_rgb(28, 34, 34)
    };
    painter.rect_filled(rect, 8.0, fill);
    if let Some(texture_id) = image {
        painter.image(
            texture_id,
            rect.shrink(2.0),
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let placeholder = match view.thumbs.get(&thumb_key) {
            Some(ThumbState::Failed) => "!",
            Some(ThumbState::Loading) => "…",
            Some(ThumbState::Ready(_)) => "",
            None => {
                if item.is_video() {
                    "▶"
                } else {
                    "▢"
                }
            }
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            placeholder,
            FontId::proportional(24.0),
            Color32::from_rgb(100, 120, 120),
        );
    }

    if selected {
        painter.text(
            rect.left_top() + Vec2::new(14.0, 14.0),
            Align2::CENTER_CENTER,
            "✓",
            FontId::proportional(16.0),
            Color32::from_rgb(130, 230, 190),
        );
    }

    if let Some(device) = &item.device {
        let status = resolve_backup_status(
            view.library.states.get(&device.local_id).copied(),
            device,
            &view.settings,
            MediaFilter,
        );
        let (mark, color) = match status {
            BackupStatus::BackedUp => ("✓", Color32::from_rgb(130, 230, 190)),
            BackupStatus::Uploading => ("↑", Color32::from_rgb(140, 200, 255)),
            BackupStatus::Queued => ("○", Color32::from_rgb(210, 210, 170)),
            BackupStatus::Failed => ("!", Color32::from_rgb(255, 150, 150)),
            BackupStatus::Excluded => ("–", Color32::from_rgb(150, 150, 150)),
            BackupStatus::Unknown => ("○", Color32::from_rgb(180, 180, 180)),
        };
        painter.text(
            rect.right_bottom() - Vec2::new(14.0, 14.0),
            Align2::CENTER_CENTER,
            mark,
            FontId::proportional(15.0),
            color,
        );
        if item.is_video() {
            painter.text(
                rect.left_bottom() + Vec2::new(14.0, -14.0),
                Align2::CENTER_CENTER,
                "▶",
                FontId::proportional(13.0),
                Color32::WHITE,
            );
        }
    } else if item.provenance == Provenance::OnlineOnly {
        painter.text(
            rect.right_bottom() - Vec2::new(18.0, 14.0),
            Align2::CENTER_CENTER,
            "☁",
            FontId::proportional(15.0),
            Color32::from_rgb(170, 200, 230),
        );
    }

    let response = response.on_hover_text(item.title());
    if response.clicked() {
        actions.push(Action::OpenViewer { key });
    } else if (response.secondary_clicked() || response.long_touched()) && item.device.is_some() {
        actions.push(Action::ToggleSelect { local_id: key });
    }
}
