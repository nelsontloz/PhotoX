use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Ui, Vec2, vec2};

use crate::model::{Action, AppView, BackupStatus, ThumbRequest, ThumbState, ViewerView};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, BannerTone};
use crate::ui::{UiState, remove_texture, texture_for};

pub fn viewer_screen(
    ui: &mut Ui,
    view: &AppView,
    viewer: &ViewerView,
    state: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let Some(item) = viewer.current() else {
        actions.push(Action::CloseViewer);
        return;
    };
    let item_key = item.key.clone();
    if state.viewer.item_key.as_deref() != Some(item_key.as_str()) {
        if state.viewer.video_key.is_some() || state.viewer.video_rect.is_some() {
            crate::platform::set_video_surface_rect(None);
        }
        state.viewer.item_key = Some(item_key.clone());
        state.viewer.zoom = 1.0;
        state.viewer.pan = Vec2::ZERO;
        state.viewer.scroll_offset = 0.0;
        state.viewer.drag_start = None;
        state.viewer.video_key = None;
        state.viewer.video_rect = None;
    }
    let desired_preview = if item.preview_key.is_empty() {
        None
    } else {
        Some(item.preview_key.clone())
    };
    if state.viewer.preview_key != desired_preview {
        if let Some(old) = state.viewer.preview_key.take() {
            remove_texture(state, &old);
        }
        state.viewer.preview_key = desired_preview;
    }
    if viewer.playing && item.is_video && item.device.is_some() {
        state.viewer.video_key = Some(item_key.clone());
    }

    if !item.preview_key.is_empty() && !view.previews.contains_key(&item.preview_key) {
        let request = if let Some(device) = &item.device {
            Some(ThumbRequest::Device {
                local_id: device.local_id.clone(),
                size: crate::model::VIEWER_PREVIEW_SIZE,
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

    egui::Panel::top("photox-viewer-top")
        .frame(
            egui::Frame::new()
                .fill(theme::VIEWER_BG)
                .inner_margin(egui::Margin {
                    left: 12,
                    right: 12,
                    top: 8,
                    bottom: 8,
                }),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if theme::icon_button_colored(
                    ui,
                    Icon::Close,
                    "Close",
                    theme::CARD,
                    theme::ON_SURFACE,
                )
                .clicked()
                {
                    actions.push(Action::CloseViewer);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        egui::RichText::new(&item.title)
                            .size(13.0)
                            .strong()
                            .color(theme::ON_SURFACE),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{} of {}",
                            viewer.index + 1,
                            viewer.items.len()
                        ))
                        .size(10.0)
                        .color(theme::ON_SURFACE_VARIANT),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if viewer.index + 1 < viewer.items.len()
                        && theme::icon_button_colored(
                            ui,
                            Icon::ChevronRight,
                            "Next",
                            theme::CARD,
                            theme::ON_SURFACE,
                        )
                        .clicked()
                    {
                        actions.push(Action::ViewerNext);
                    }
                    if viewer.index > 0
                        && theme::icon_button_colored(
                            ui,
                            Icon::ChevronLeft,
                            "Previous",
                            theme::CARD,
                            theme::ON_SURFACE,
                        )
                        .clicked()
                    {
                        actions.push(Action::ViewerPrev);
                    }
                });
            });
        });

    egui::Panel::bottom("photox-viewer-bottom")
        .frame(
            egui::Frame::new()
                .fill(theme::VIEWER_BG)
                .inner_margin(egui::Margin {
                    left: 16,
                    right: 16,
                    top: 8,
                    bottom: 12,
                }),
        )
        .show(ui, |ui| {
            if let Some(error) = &viewer.error {
                theme::banner(
                    ui,
                    BannerTone::Danger,
                    Icon::Alert,
                    "Playback problem",
                    error,
                    None,
                );
                ui.add_space(6.0);
            }

            let mut can_back_up = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if item.server.is_some() && item.device.is_none() {
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    icons::paint(
                        ui.painter(),
                        icon_rect,
                        Icon::Cloud,
                        theme::ON_SURFACE_VARIANT,
                        1.7,
                    );
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            egui::RichText::new("Online only")
                                .size(13.0)
                                .strong()
                                .color(theme::ON_SURFACE),
                        );
                        ui.label(
                            egui::RichText::new("Not on this phone.")
                                .size(11.0)
                                .color(theme::ON_SURFACE_VARIANT),
                        );
                    });
                } else {
                    let status = item.backup_status.unwrap_or(BackupStatus::Unknown);
                    let (icon, text, hint, color) = match status {
                        BackupStatus::BackedUp => (
                            Icon::Check,
                            "Backed up",
                            "Your PhotoX server has these bytes.",
                            theme::PRIMARY,
                        ),
                        BackupStatus::Uploading => (
                            Icon::Upload,
                            "Uploading…",
                            "This phone is sending the file now.",
                            theme::PRIMARY,
                        ),
                        BackupStatus::Queued => (
                            Icon::Circle,
                            "Waiting to upload",
                            "Queued for the next backup pass.",
                            Color32::from_rgb(0xd2, 0xd2, 0xaa),
                        ),
                        BackupStatus::Failed => (
                            Icon::Alert,
                            "Backup failed",
                            "Try again after checking the connection.",
                            theme::ERROR,
                        ),
                        BackupStatus::Excluded => (
                            Icon::Circle,
                            "Not eligible for backup",
                            "This file type is outside the backup filter.",
                            theme::OUTLINE,
                        ),
                        BackupStatus::Unknown => (
                            Icon::Circle,
                            "Not backed up yet",
                            "This phone has not uploaded these bytes.",
                            theme::ON_SURFACE_VARIANT,
                        ),
                    };
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    icons::paint(ui.painter(), icon_rect, icon, color, 1.7);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            egui::RichText::new(text)
                                .size(13.0)
                                .strong()
                                .color(theme::ON_SURFACE),
                        );
                        ui.label(
                            egui::RichText::new(hint)
                                .size(11.0)
                                .color(theme::ON_SURFACE_VARIANT),
                        );
                    });
                    can_back_up = item.device.is_some()
                        && status != BackupStatus::BackedUp
                        && status != BackupStatus::Excluded;
                }
            });
            if can_back_up {
                ui.add_space(8.0);
                if theme::primary_button_full(ui, "Back up now").clicked() {
                    actions.push(Action::ViewerBackUpNow);
                }
            }

            if let Some(error) = &item.backup_error {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(error).size(11.0).color(theme::ERROR));
            }

            if item.is_video {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let playing = viewer.playing;
                    let play_icon = if playing { Icon::Pause } else { Icon::Play };
                    if theme::icon_button_colored(
                        ui,
                        play_icon,
                        if playing { "Pause" } else { "Play" },
                        theme::CARD,
                        theme::ON_SURFACE,
                    )
                    .clicked()
                    {
                        if playing {
                            actions.push(Action::ViewerPause);
                        } else if item.device.is_some() {
                            actions.push(Action::ViewerPlay);
                        }
                    }
                    let position = viewer.position_secs.max(0.0);
                    let duration = viewer.duration_secs.unwrap_or(0.0).max(0.0);
                    ui.label(
                        egui::RichText::new(format_time(position))
                            .size(10.0)
                            .monospace()
                            .color(theme::ON_SURFACE),
                    );
                    let bar_width = (ui.available_width() - 48.0).max(60.0);
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(bar_width, 22.0), Sense::click_and_drag());
                    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
                    let progress = if duration > 0.0 {
                        (position / duration).clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                    let painter = ui.painter();
                    painter.rect_filled(track, 2.0, theme::SURFACE_HIGHEST);
                    let filled = track.width() * progress;
                    if filled > 0.0 {
                        painter.rect_filled(
                            Rect::from_min_size(track.min, vec2(filled.max(2.0), track.height())),
                            2.0,
                            theme::PRIMARY_CONTAINER,
                        );
                    }
                    painter.circle_filled(
                        egui::pos2(track.left() + filled, track.center().y),
                        5.0,
                        theme::PRIMARY,
                    );
                    if item.device.is_some()
                        && duration > 0.0
                        && (response.clicked() || response.dragged())
                        && let Some(pos) = response.interact_pointer_pos()
                    {
                        let fraction =
                            ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
                        actions.push(Action::ViewerSeek((fraction as f64) * duration));
                    }
                    ui.label(
                        egui::RichText::new(format_time(duration))
                            .size(10.0)
                            .monospace()
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                });
                if item.device.is_none() {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Playback is not available for server-only videos.")
                            .size(10.5)
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                }
            }
        });

    egui::CentralPanel::no_frame().show(ui, |ui| {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &item.title));

        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if response.hovered() && scroll != 0.0 {
            state.viewer.zoom = (state.viewer.zoom * (1.0 + scroll * 0.002)).clamp(1.0, 6.0);
        }
        if response.double_clicked() {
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
        painter.rect_filled(rect, 0.0, theme::VIEWER_BG);

        if !item.preview_key.is_empty() {
            let texture_id = match view.previews.get(&item.preview_key) {
                Some(ThumbState::Ready(image)) => {
                    texture_for(ui.ctx(), state, &item.preview_key, image).map(|t| t.id())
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
                    FontId::proportional(15.0),
                    theme::ON_SURFACE_VARIANT,
                );
            } else {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Loading preview…",
                    FontId::proportional(15.0),
                    theme::ON_SURFACE_VARIANT,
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
                FontId::proportional(15.0),
                theme::ON_SURFACE_VARIANT,
            );
        }

        let overlay_active = state.viewer.video_key.as_deref() == Some(item_key.as_str());
        if overlay_active {
            let ppp = ui.ctx().pixels_per_point();
            let desired = Some((
                (rect.left() * ppp).round() as i32,
                (rect.top() * ppp).round() as i32,
                (rect.width() * ppp).round() as i32,
                (rect.height() * ppp).round() as i32,
            ));
            if state.viewer.video_rect != desired {
                crate::platform::set_video_surface_rect(desired);
                state.viewer.video_rect = desired;
            }
        } else if state.viewer.video_rect.is_some() {
            crate::platform::set_video_surface_rect(None);
            state.viewer.video_rect = None;
        }

        if item.is_video && item.device.is_some() && !overlay_active {
            let center = rect.center();
            painter.circle_filled(center, 32.0, theme::with_alpha(theme::PRIMARY, 40));
            icons::paint(
                &painter,
                Rect::from_center_size(center, Vec2::splat(36.0)),
                if viewer.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                theme::PRIMARY,
                2.0,
            );
            if response.clicked() && !response.double_clicked() {
                if viewer.playing {
                    actions.push(Action::ViewerPause);
                } else {
                    actions.push(Action::ViewerPlay);
                }
            }
        }
    });
}

fn format_time(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}
