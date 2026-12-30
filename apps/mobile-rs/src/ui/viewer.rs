use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Ui, Vec2, vec2};

use crate::model::{Action, AppView, BackupStatus, ThumbRequest, ThumbState, ViewerView};
use crate::ui::{UiState, info_banner, texture_for};

pub fn viewer_screen(
    ui: &mut Ui,
    view: &AppView,
    viewer: &ViewerView,
    state: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::CentralPanel::default().show(ui, |ui| {
        let Some(item) = viewer.current() else {
            actions.push(Action::CloseViewer);
            return;
        };
        let item_key = item.key.clone();
        if state.viewer.item_key.as_deref() != Some(item_key.as_str()) {
            state.viewer.item_key = Some(item_key.clone());
            state.viewer.zoom = 1.0;
            state.viewer.pan = Vec2::ZERO;
            state.viewer.scroll_offset = 0.0;
            state.viewer.drag_start = None;
        }

        if !item.preview_key.is_empty() && !view.previews.contains_key(&item.preview_key) {
            let request = if let Some(device) = &item.device {
                Some(ThumbRequest::Device {
                    local_id: device.local_id.clone(),
                    size: 1024,
                })
            } else {
                item.server
                    .as_ref()
                    .and_then(|s| s.thumbnail_file_id.clone())
                    .map(|file_id| ThumbRequest::Server { file_id })
            };
            if let Some(request) = request {
                actions.push(Action::RequestPreview {
                    key: item.preview_key.clone(),
                    request,
                });
            }
        }

        ui.horizontal(|ui| {
            if ui.button("Close").clicked() {
                actions.push(Action::CloseViewer);
            }
            if viewer.index > 0 && ui.button("Previous").clicked() {
                actions.push(Action::ViewerPrev);
            }
            if viewer.index + 1 < viewer.items.len() && ui.button("Next").clicked() {
                actions.push(Action::ViewerNext);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!("{} / {}", viewer.index + 1, viewer.items.len()));
            });
        });
        ui.strong(&item.title);

        if let Some(error) = &viewer.error {
            crate::ui::error_banner(ui, error);
        }

        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let mut double_clicked = false;
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &item.title));
        if response.double_clicked() {
            double_clicked = true;
        }

        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if response.hovered() && scroll != 0.0 {
            state.viewer.zoom = (state.viewer.zoom * (1.0 + scroll * 0.002)).clamp(1.0, 6.0);
        }
        if double_clicked {
            if state.viewer.zoom > 1.05 {
                state.viewer.zoom = 1.0;
                state.viewer.pan = Vec2::ZERO;
            } else {
                state.viewer.zoom = 2.5;
            }
        }
        if response.dragged() {
            let delta = response.drag_delta();
            if state.viewer.zoom > 1.01 {
                state.viewer.pan += delta;
            } else {
                state.viewer.scroll_offset += delta.x;
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) && state.viewer.scroll_offset != 0.0 {
            let delta_x = std::mem::take(&mut state.viewer.scroll_offset);
            if delta_x < -60.0 {
                actions.push(Action::ViewerNext);
            } else if delta_x > 60.0 {
                actions.push(Action::ViewerPrev);
            }
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(8, 10, 10));

        if !item.preview_key.is_empty() {
            let texture_id = match view.previews.get(&item.preview_key) {
                Some(ThumbState::Ready(bytes)) => {
                    texture_for(ui.ctx(), state, &item.preview_key, bytes).map(|t| t.id())
                }
                _ => None,
            };
            if let Some(texture_id) = texture_id {
                let texture_size = state
                    .textures
                    .get(&item.preview_key)
                    .map(|t| t.resolution_vec2())
                    .unwrap_or(vec2(1.0, 1.0));
                let scale = (rect.width() / texture_size.x)
                    .min(rect.height() / texture_size.y)
                    .max(0.01)
                    * state.viewer.zoom;
                let size = texture_size * scale;
                let center = rect.center() + state.viewer.pan;
                let image_rect = Rect::from_center_size(center, size);
                painter.image(
                    texture_id,
                    image_rect,
                    Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else if matches!(
                view.previews.get(&item.preview_key),
                Some(ThumbState::Failed)
            ) {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Could not load preview",
                    FontId::proportional(16.0),
                    Color32::from_rgb(180, 180, 180),
                );
            } else {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Loading preview…",
                    FontId::proportional(16.0),
                    Color32::from_rgb(160, 180, 180),
                );
            }
        } else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if item.server.is_some() {
                    "Online only\nNo preview available"
                } else {
                    "No preview available"
                },
                FontId::proportional(16.0),
                Color32::from_rgb(160, 180, 180),
            );
        }

        ui.add_space(8.0);
        if item.server.is_some() && item.device.is_none() {
            info_banner(ui, "Online only — Not on this phone.");
        } else {
            let status = item.backup_status.unwrap_or(BackupStatus::Unknown);
            let status_text = match status {
                BackupStatus::BackedUp => "Backed up",
                BackupStatus::Uploading => "Uploading…",
                BackupStatus::Queued => "Waiting to upload",
                BackupStatus::Failed => "Backup failed",
                BackupStatus::Excluded => "Not eligible for backup",
                BackupStatus::Unknown => "Not backed up yet",
            };
            ui.label(status_text);
            if let Some(error) = &item.backup_error {
                ui.colored_label(Color32::from_rgb(255, 170, 170), error);
            }
            if ui.button("Back up now").clicked() {
                actions.push(Action::ViewerBackUpNow);
            }
        }

        if item.is_video {
            ui.separator();
            ui.horizontal(|ui| {
                if viewer.playing {
                    if ui.button("Pause").clicked() {
                        actions.push(Action::ViewerPause);
                    }
                } else if item.device.is_some() && ui.button("Play").clicked() {
                    actions.push(Action::ViewerPlay);
                }
                let duration = viewer.duration_secs.unwrap_or(0.0).max(0.0);
                let mut position = viewer.position_secs as f32;
                let max = if duration > 0.0 { duration as f32 } else { 1.0 };
                if ui
                    .add_enabled(
                        item.device.is_some(),
                        egui::Slider::new(&mut position, 0.0..=max).show_value(false),
                    )
                    .changed()
                {
                    actions.push(Action::ViewerSeek(position as f64));
                }
                ui.label(format!(
                    "{}:{:02}",
                    (viewer.position_secs as u64) / 60,
                    (viewer.position_secs as u64) % 60
                ));
            });
            if item.device.is_some()
                && !viewer.playing
                && viewer.position_secs == 0.0
                && ui.button("Play video").clicked()
            {
                actions.push(Action::ViewerPlay);
            }
        }
    });
}
