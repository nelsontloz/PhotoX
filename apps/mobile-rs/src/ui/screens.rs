use eframe::egui::{self, Align2, Color32, RichText, Sense, Ui, Vec2};

use crate::model::{Action, AlbumScope, AppView, Tab, album_scope_label};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, BannerTone, format_count};
use crate::ui::{UiState, back_button, error_banner};
use photox_core::{insecure_server_warning, normalize_server_url};

pub fn login_screen(ui: &mut Ui, view: &AppView, state: &mut UiState, actions: &mut Vec<Action>) {
    if !state.login.initialized {
        state.login.initialized = true;
        state.login.server_url = if view.settings.api_base_url.is_empty() {
            view.default_server_url.clone()
        } else {
            view.settings.api_base_url.clone()
        };
    }
    egui::ScrollArea::vertical()
        .id_salt("photox-login")
        .show(ui, |ui| {
            ui.add_space(32.0);
            ui.vertical_centered(|ui| {
                let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(60.0), Sense::hover());
                ui.painter().circle_filled(
                    logo_rect.center(),
                    30.0,
                    theme::with_alpha(theme::PRIMARY_CONTAINER, 70),
                );
                icons::paint(
                    ui.painter(),
                    egui::Rect::from_center_size(logo_rect.center(), Vec2::splat(32.0)),
                    Icon::Gallery,
                    theme::PRIMARY,
                    1.8,
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new("PhotoX")
                        .size(24.0)
                        .strong()
                        .color(theme::ON_SURFACE),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Welcome back")
                        .size(14.0)
                        .strong()
                        .color(theme::ON_SURFACE),
                );
                ui.label(
                    RichText::new(
                        "Sign in to back up the camera roll on this phone to your PhotoX server.",
                    )
                    .size(12.0)
                    .color(theme::ON_SURFACE_VARIANT),
                );
            });
            ui.add_space(20.0);

            let error_text = state
                .login
                .local_error
                .clone()
                .or_else(|| view.error.clone());
            if let Some(error) = &error_text {
                theme::banner(
                    ui,
                    BannerTone::Danger,
                    Icon::Alert,
                    "Could not sign in",
                    error,
                    None,
                );
                ui.add_space(8.0);
            }

            let field_width = (ui.available_width() - 32.0).clamp(220.0, 420.0);
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - field_width) / 2.0).max(0.0));
                ui.allocate_ui_with_layout(
                    Vec2::new(field_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui::Frame::new()
                            .fill(theme::SURFACE_LOW)
                            .corner_radius(16.0)
                            .inner_margin(egui::Margin::same(16))
                            .stroke(egui::Stroke::new(1.0, theme::BORDER))
                            .show(ui, |ui| {
                                ui.set_width(field_width - 32.0);
                                ui.add_enabled_ui(!view.busy, |ui| {
                                    theme::section_label(ui, "Server address");
                                    let server_response = ui.add(
                                        egui::TextEdit::singleline(&mut state.login.server_url)
                                            .hint_text("https://photos.example")
                                            .desired_width(f32::INFINITY),
                                    );
                                    if server_response.changed() {
                                        state.login.local_error = None;
                                    }
                                    if let Some(warning) =
                                        insecure_server_warning(&state.login.server_url)
                                    {
                                        ui.label(
                                            RichText::new(warning)
                                                .size(11.0)
                                                .color(theme::TERTIARY),
                                        );
                                    }
                                    ui.add_space(8.0);
                                    theme::section_label(ui, "Email");
                                    let email_response = ui.add(
                                        egui::TextEdit::singleline(&mut state.login.email)
                                            .hint_text("you@example.com")
                                            .desired_width(f32::INFINITY),
                                    );
                                    if email_response.changed() {
                                        state.login.local_error = None;
                                    }
                                    ui.add_space(8.0);
                                    theme::section_label(ui, "Password");
                                    let password_response = ui.add(
                                        egui::TextEdit::singleline(&mut state.login.password)
                                            .password(true)
                                            .hint_text("Password")
                                            .desired_width(f32::INFINITY),
                                    );
                                    if password_response.changed() {
                                        state.login.local_error = None;
                                    }
                                    ui.add_space(16.0);
                                    let label = if view.busy {
                                        "Signing in…"
                                    } else {
                                        "Sign in"
                                    };
                                    if theme::primary_button_full(ui, label).clicked() {
                                        let email = state.login.email.trim().to_string();
                                        let password = state.login.password.clone();
                                        let server = state.login.server_url.trim().to_string();
                                        let validation = validate_login(&server, &email, &password);
                                        if let Some(message) = validation {
                                            state.login.local_error = Some(message.to_string());
                                        } else if let Some(normalized) =
                                            normalize_server_url(&server)
                                        {
                                            state.login.local_error = None;
                                            actions.push(Action::SignIn {
                                                email,
                                                password,
                                                server_url: normalized,
                                            });
                                        }
                                    }
                                });
                            });
                    },
                );
            });
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(
                        "Your PhotoX server address is the only server this app talks to.",
                    )
                    .size(11.0)
                    .color(theme::ON_SURFACE_VARIANT),
                );
            });
            ui.add_space(24.0);
        });
}

fn validate_login(server: &str, email: &str, password: &str) -> Option<&'static str> {
    if server.trim().is_empty() {
        return Some("Enter your server address.");
    }
    if normalize_server_url(server).is_none() {
        return Some("Use a full http:// or https:// address.");
    }
    if email.is_empty() {
        return Some("Enter your email address.");
    }
    let valid_email = email.split_once('@').is_some_and(|(local, rest)| {
        !local.is_empty() && rest.contains('.') && !rest.starts_with('.')
    });
    if !valid_email {
        return Some("Enter a valid email address.");
    }
    if password.is_empty() {
        return Some("Enter your password.");
    }
    None
}

pub fn albums_screen(ui: &mut Ui, view: &AppView, _state: &mut UiState, actions: &mut Vec<Action>) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 16,
            right: 16,
            top: 8,
            bottom: 16,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Folders")
                        .size(22.0)
                        .strong()
                        .color(theme::ON_SURFACE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::icon_button(ui, Icon::Refresh, "Refresh albums", false).clicked() {
                        actions.push(Action::RefreshAlbums);
                    }
                    if theme::icon_button(ui, Icon::Settings, "Settings", false).clicked() {
                        actions.push(Action::OpenSettings);
                    }
                });
            });
            ui.label(
                RichText::new("Device albums and backup scope")
                    .size(12.0)
                    .color(theme::ON_SURFACE_VARIANT),
            );
            ui.add_space(8.0);

            if !view.permission.can_read() {
                if theme::banner(
                    ui,
                    BannerTone::Warning,
                    Icon::Alert,
                    "Photo access is off",
                    "Allow photo access to list device albums.",
                    Some("Allow photo access"),
                ) {
                    actions.push(Action::RefreshPermission);
                }
                ui.add_space(8.0);
            }
            if let Some(error) = &view.albums.error {
                if theme::banner(
                    ui,
                    BannerTone::Danger,
                    Icon::Alert,
                    "Could not load albums",
                    error,
                    Some("Try again"),
                ) {
                    actions.push(Action::RefreshAlbums);
                }
                ui.add_space(8.0);
            }
            if view.albums.loading && view.albums.folders.is_empty() {
                ui.add_space(32.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Loading albums…")
                            .size(13.0)
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                });
                return;
            }
            if view.albums.folders.is_empty() {
                ui.add_space(32.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("No device albums found.")
                            .size(14.0)
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                });
                return;
            }

            let scope = AlbumScope::of(&view.settings);
            egui::ScrollArea::vertical()
                .id_salt("photox-albums")
                .show(ui, |ui| {
                    for folder in &view.albums.folders {
                        let included = scope.includes(&view.settings, folder);
                        theme::card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&folder.name)
                                        .size(15.0)
                                        .strong()
                                        .color(theme::ON_SURFACE),
                                );
                                if folder.is_camera {
                                    egui::Frame::new()
                                        .fill(theme::with_alpha(theme::PRIMARY_CONTAINER, 40))
                                        .corner_radius(8.0)
                                        .inner_margin(egui::Margin::symmetric(6, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new("Camera")
                                                    .size(10.0)
                                                    .strong()
                                                    .color(theme::PRIMARY),
                                            );
                                        });
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if theme::link_button(ui, "Save to album").clicked() {
                                            actions.push(Action::OpenFolderAlbumSheet {
                                                folder_id: folder.id.clone(),
                                                folder_name: folder.name.clone(),
                                            });
                                        }
                                    },
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} items",
                                        format_count(folder.asset_count as usize)
                                    ))
                                    .size(11.0)
                                    .color(theme::ON_SURFACE_VARIANT),
                                );
                                if let Some(progress) = view.albums.progress.get(&folder.id) {
                                    let suffix = if progress.partial { "+" } else { "" };
                                    ui.label(
                                        RichText::new(format!(
                                            "· {}/{} backed up{}",
                                            progress.backed_up, progress.total, suffix
                                        ))
                                        .size(11.0)
                                        .color(theme::ON_SURFACE_VARIANT),
                                    );
                                }
                            });
                            if let Some(mapping) = view.settings.folder_albums.get(&folder.id) {
                                let album_name = view
                                    .server_albums
                                    .iter()
                                    .find(|a| &a.id == mapping)
                                    .map(|a| a.name.clone())
                                    .unwrap_or_else(|| mapping.clone());
                                ui.label(
                                    RichText::new(format!("Joined server album: {album_name}"))
                                        .size(11.0)
                                        .color(theme::PRIMARY),
                                );
                            }
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                let chip = if included {
                                    "In backup scope"
                                } else {
                                    "Not in backup"
                                };
                                let chip_icon = if included {
                                    Icon::CheckCircle
                                } else {
                                    Icon::Circle
                                };
                                if theme::filter_chip(ui, chip, chip_icon, included).clicked() {
                                    actions.push(Action::SetAlbumInScope {
                                        folder_id: folder.id.clone(),
                                        include: !included,
                                    });
                                }
                                if theme::secondary_button(ui, "Only this album").clicked() {
                                    actions.push(Action::OnlyAlbumInScope {
                                        folder_id: folder.id.clone(),
                                    });
                                }
                                if theme::primary_button(ui, "Open").clicked() {
                                    actions.push(Action::OpenAlbum {
                                        folder_id: folder.id.clone(),
                                        title: folder.name.clone(),
                                    });
                                }
                            });
                        });
                        ui.add_space(10.0);
                    }
                });
        });
}

pub fn backup_screen(ui: &mut Ui, view: &AppView, state: &mut UiState, actions: &mut Vec<Action>) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 16,
            right: 16,
            top: 8,
            bottom: 16,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Dashboard")
                        .size(22.0)
                        .strong()
                        .color(theme::ON_SURFACE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::link_button(ui, "Sign out").clicked() {
                        state.sign_out_confirm = true;
                    }
                    if theme::icon_button(ui, Icon::Settings, "Settings", false).clicked() {
                        actions.push(Action::OpenSettings);
                    }
                });
            });
            ui.label(
                RichText::new("Backup queue, transfers and sync history")
                    .size(12.0)
                    .color(theme::ON_SURFACE_VARIANT),
            );
            ui.add_space(8.0);

            if let Some(error) = &view.error {
                error_banner(ui, error);
                ui.add_space(8.0);
            }
            if view.auth_required {
                if theme::banner(
                    ui,
                    BannerTone::Danger,
                    Icon::Alert,
                    "Session expired",
                    "Your session is no longer valid.",
                    Some("Sign out"),
                ) {
                    state.sign_out_confirm = true;
                }
                ui.add_space(8.0);
            }
            if !view.permission.can_read() {
                if theme::banner(
                    ui,
                    BannerTone::Warning,
                    Icon::Alert,
                    "Photo access is off",
                    "Photo access is needed to back up this library.",
                    Some("Allow photo access"),
                ) {
                    actions.push(Action::RefreshPermission);
                }
                ui.add_space(8.0);
            }

            egui::ScrollArea::vertical()
                .id_salt("photox-backup")
                .show(ui, |ui| {
                    let stats = view.stats;
                    theme::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::section_label(ui, "Queue");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if stats.failed > 0
                                    && theme::link_button(ui, "Retry failed").clicked()
                                {
                                    actions.push(Action::RetryFailed);
                                }
                            });
                        });
                        ui.add(
                            egui::ProgressBar::new(stats.fraction())
                                .show_percentage()
                                .desired_width(ui.available_width())
                                .fill(theme::PRIMARY_CONTAINER),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            stat(ui, "Pending", stats.pending, theme::TERTIARY);
                            stat(ui, "Uploaded", stats.uploaded, theme::PRIMARY);
                            stat(ui, "Duplicates", stats.duplicate, theme::ON_SURFACE_VARIANT);
                            stat(
                                ui,
                                "Failed",
                                stats.failed,
                                if stats.failed > 0 {
                                    theme::ERROR
                                } else {
                                    theme::ON_SURFACE_VARIANT
                                },
                            );
                            stat(ui, "Photos", stats.photos, theme::ON_SURFACE);
                            stat(ui, "Videos", stats.videos, theme::ON_SURFACE);
                        });
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            let label = if view.settings.paused {
                                "Resume backups"
                            } else {
                                "Pause backups"
                            };
                            if theme::primary_button(ui, label).clicked() {
                                actions.push(Action::TogglePaused);
                            }
                            if !view.syncing
                                && theme::secondary_button(ui, "Sync now").clicked()
                            {
                                actions.push(Action::SyncNow);
                            }
                        });
                        if view.discovering {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Reading your library…")
                                    .size(11.5)
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                        } else if view.syncing {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Syncing…")
                                    .size(11.5)
                                    .color(theme::PRIMARY),
                            );
                        } else if view.settings.paused {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Backups are paused.")
                                    .size(11.5)
                                    .color(theme::TERTIARY),
                            );
                        } else if view.settings.wifi_only {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Wi-Fi only is on.")
                                    .size(11.5)
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                        }
                    });
                    ui.add_space(10.0);

                    theme::card(ui, |ui| {
                        theme::section_label(ui, "Current transfer");
                        if view.transfer.active() {
                            let transfer = &view.transfer;
                            ui.label(
                                RichText::new(
                                    transfer
                                        .file_name
                                        .clone()
                                        .unwrap_or_else(|| "Preparing…".into()),
                                )
                                .size(13.0)
                                .strong()
                                .color(theme::ON_SURFACE),
                            );
                            let phase = match transfer.phase {
                                crate::model::TransferPhase::Preparing => "Copying and hashing…",
                                crate::model::TransferPhase::Uploading => "Uploading…",
                                crate::model::TransferPhase::Idle => "",
                            };
                            ui.label(
                                RichText::new(phase)
                                    .size(11.0)
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                            ui.add(
                                egui::ProgressBar::new(transfer.fraction())
                                    .desired_width(ui.available_width())
                                    .fill(theme::PRIMARY_CONTAINER),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} / {} bytes · {:.1} KiB/s",
                                    transfer.sent_bytes,
                                    transfer.total_bytes,
                                    transfer.speed_bytes_per_second / 1024.0
                                ))
                                .size(11.0)
                                .color(theme::ON_SURFACE_VARIANT),
                            );
                        } else if let Some(name) = &view.transfer.file_name {
                            ui.label(
                                RichText::new(format!("Last transfer: {name}"))
                                    .size(12.0)
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                        } else {
                            ui.label(
                                RichText::new("Nothing uploading.")
                                    .size(12.0)
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                        }
                    });
                    ui.add_space(10.0);

                    theme::card(ui, |ui| {
                        theme::section_label(ui, "Last sync");
                        if let Some(report) = &view.last_report {
                            ui.label(
                                RichText::new(format!(
                                    "Scanned {} · queued {} · uploaded {} · duplicates {} · linked {}",
                                    report.scanned,
                                    report.enqueued,
                                    report.uploaded,
                                    report.duplicates,
                                    report.linked
                                ))
                                .size(12.0)
                                .color(theme::ON_SURFACE),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "Failed {} · skipped {} · remaining {}",
                                    report.failed, report.skipped, report.remaining
                                ))
                                .size(12.0)
                                .color(theme::ON_SURFACE_VARIANT),
                            );
                            if report.paused {
                                ui.label(
                                    RichText::new("Pass paused.")
                                        .size(11.5)
                                        .color(theme::TERTIARY),
                                );
                            }
                            if report.waiting_for_wifi {
                                ui.label(
                                    RichText::new("Waiting for an unmetered connection.")
                                        .size(11.5)
                                        .color(theme::ON_SURFACE_VARIANT),
                                );
                            }
                            if report.auth_required {
                                ui.label(
                                    RichText::new("Auth required.")
                                        .size(11.5)
                                        .color(theme::ERROR),
                                );
                            }
                            if let Some(error) = &report.error {
                                ui.label(
                                    RichText::new(error).size(11.5).color(theme::ERROR),
                                );
                            }
                        } else {
                            ui.label(
                                RichText::new("No sync pass has run yet.")
                                    .size(12.0)
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                        }
                    });
                    ui.add_space(10.0);

                    theme::card(ui, |ui| {
                        theme::section_label(ui, "Preferences");
                        ui.label(
                            RichText::new(format!(
                                "Backup scope: {}",
                                album_scope_label(&view.settings)
                            ))
                            .size(12.0)
                            .color(theme::ON_SURFACE),
                        );
                        ui.add_space(6.0);
                        if theme::secondary_button(ui, "Open settings").clicked() {
                            actions.push(Action::OpenSettings);
                        }
                    });
                    ui.add_space(16.0);
                });
        });
}

fn stat(ui: &mut Ui, label: &str, value: u32, color: Color32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(
            RichText::new(format_count(value as usize))
                .size(16.0)
                .strong()
                .color(color),
        );
        ui.label(
            RichText::new(label)
                .size(10.0)
                .color(theme::ON_SURFACE_VARIANT),
        );
    });
}

pub fn settings_screen(
    ui: &mut Ui,
    view: &AppView,
    state: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 16,
            right: 16,
            top: 8,
            bottom: 16,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                back_button(ui, actions);
                ui.label(
                    RichText::new("Settings")
                        .size(22.0)
                        .strong()
                        .color(theme::ON_SURFACE),
                );
            });
            if let Some(error) = &view.error {
                error_banner(ui, error);
                ui.add_space(8.0);
            }
            egui::ScrollArea::vertical()
                .id_salt("photox-settings")
                .show(ui, |ui| {
                    theme::card(ui, |ui| {
                        theme::section_label(ui, "Server");
                        if state.server_edit_open {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.server_edit)
                                    .hint_text("http://localhost:3000")
                                    .desired_width(f32::INFINITY),
                            );
                            if let Some(warning) = insecure_server_warning(&state.server_edit) {
                                ui.label(RichText::new(warning).size(11.0).color(theme::TERTIARY));
                            }
                            ui.horizontal(|ui| {
                                if theme::primary_button(ui, "Save").clicked()
                                    && let Some(target) = normalize_server_url(&state.server_edit)
                                {
                                    actions.push(Action::SetServerUrl(target));
                                    state.server_edit_open = false;
                                }
                                if theme::secondary_button(ui, "Cancel").clicked() {
                                    state.server_edit_open = false;
                                }
                            });
                        } else {
                            ui.label(
                                RichText::new(&view.server_url)
                                    .size(12.0)
                                    .color(theme::ON_SURFACE),
                            );
                            ui.add_space(6.0);
                            if theme::secondary_button(ui, "Edit server address").clicked() {
                                state.server_edit = view.server_url.clone();
                                state.server_edit_open = true;
                            }
                        }
                    });
                    ui.add_space(10.0);

                    theme::card(ui, |ui| {
                        theme::section_label(ui, "Backup");
                        let mut wifi = view.settings.wifi_only;
                        if ui.checkbox(&mut wifi, "Wi-Fi only").changed() {
                            actions.push(Action::SetWifiOnly(wifi));
                        }
                        let mut charging = view.settings.charging_only;
                        if ui.checkbox(&mut charging, "Charging only").changed() {
                            actions.push(Action::SetChargingOnly(charging));
                        }
                        let mut videos = view.settings.include_videos;
                        if ui.checkbox(&mut videos, "Include videos").changed() {
                            actions.push(Action::SetIncludeVideos(videos));
                        }
                        ui.label(
                            RichText::new(format!(
                                "Backup scope: {}",
                                album_scope_label(&view.settings)
                            ))
                            .size(12.0)
                            .color(theme::ON_SURFACE_VARIANT),
                        );
                        ui.add_space(4.0);
                        if theme::secondary_button(ui, "Manage albums").clicked() {
                            actions.push(Action::OpenTab(Tab::Albums));
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "Photos {} · videos {} · queued {} · uploaded {} · failed {}",
                                view.stats.photos,
                                view.stats.videos,
                                view.stats.pending,
                                view.stats.uploaded,
                                view.stats.failed
                            ))
                            .size(11.0)
                            .color(theme::ON_SURFACE_VARIANT),
                        );
                    });
                    ui.add_space(10.0);

                    theme::card(ui, |ui| {
                        theme::section_label(ui, "Account");
                        ui.label(
                            RichText::new("Signed in")
                                .size(12.0)
                                .color(theme::ON_SURFACE),
                        );
                        ui.add_space(6.0);
                        if theme::secondary_button(ui, "Sign out").clicked() {
                            state.sign_out_confirm = true;
                        }
                    });
                    ui.add_space(10.0);

                    theme::card(ui, |ui| {
                        theme::section_label(ui, "About");
                        ui.label(
                            RichText::new("PhotoX Mobile")
                                .size(12.0)
                                .strong()
                                .color(theme::ON_SURFACE),
                        );
                        ui.label(
                            RichText::new(
                                "Backs up this device's photos and videos to your PhotoX server.",
                            )
                            .size(11.0)
                            .color(theme::ON_SURFACE_VARIANT),
                        );
                        ui.label(
                            RichText::new("Android + iOS · Rust / egui")
                                .size(11.0)
                                .color(theme::ON_SURFACE_VARIANT),
                        );
                    });
                    ui.add_space(16.0);
                });
        });
}

pub fn folder_album_sheet(
    ui: &mut Ui,
    view: &AppView,
    state: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let Some(sheet) = &view.folder_sheet else {
        return;
    };
    egui::Window::new("Save to server album")
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.label(
                RichText::new(format!("Folder: {}", sheet.folder_name))
                    .size(13.0)
                    .strong()
                    .color(theme::ON_SURFACE),
            );
            if let Some(error) = &sheet.error {
                error_banner(ui, error);
            }
            ui.add_enabled_ui(!sheet.busy, |ui| {
                if !sheet.server_albums_loaded {
                    ui.label(
                        RichText::new("Loading albums…")
                            .size(12.0)
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                } else if sheet.server_albums.is_empty() {
                    ui.label(
                        RichText::new("No server albums yet.")
                            .size(12.0)
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| {
                            for album in &sheet.server_albums {
                                let selected =
                                    sheet.selected_album_id.as_deref() == Some(album.id.as_str());
                                let label = format!(
                                    "{}{} · {} items",
                                    album.name,
                                    if album.hidden_from_timeline {
                                        " (hidden)"
                                    } else {
                                        ""
                                    },
                                    album.asset_count
                                );
                                if ui.selectable_label(selected, label).clicked() {
                                    actions.push(Action::SetFolderAlbum {
                                        folder_id: sheet.folder_id.clone(),
                                        album_id: Some(album.id.clone()),
                                    });
                                }
                            }
                        });
                }
                if theme::secondary_button(ui, "Don't link this folder").clicked() {
                    actions.push(Action::SetFolderAlbum {
                        folder_id: sheet.folder_id.clone(),
                        album_id: None,
                    });
                }
                ui.separator();
                if state.creating_album {
                    theme::section_label(ui, "New album name");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_album_name)
                            .hint_text("Album name"),
                    );
                    ui.checkbox(&mut state.new_album_hidden, "Hidden from timeline");
                    ui.horizontal(|ui| {
                        if !state.new_album_name.trim().is_empty()
                            && theme::primary_button(ui, "Create and link").clicked()
                        {
                            actions.push(Action::CreateServerAlbum {
                                folder_id: sheet.folder_id.clone(),
                                name: state.new_album_name.trim().to_string(),
                                hidden_from_timeline: state.new_album_hidden,
                            });
                            state.new_album_name.clear();
                            state.creating_album = false;
                        }
                        if theme::secondary_button(ui, "Cancel").clicked() {
                            state.creating_album = false;
                            state.new_album_name.clear();
                        }
                    });
                } else if theme::secondary_button(ui, "New album").clicked() {
                    state.creating_album = true;
                }
                ui.separator();
                if theme::secondary_button(ui, "Close").clicked() {
                    actions.push(Action::CloseFolderAlbumSheet);
                }
            });
        });
}

pub fn scope_confirm_dialog(ui: &mut Ui, view: &AppView, actions: &mut Vec<Action>) {
    let Some(pending) = &view.pending_scope_change else {
        return;
    };
    egui::Window::new("Change backup scope")
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.label(
                RichText::new(&pending.message)
                    .size(12.0)
                    .color(theme::ON_SURFACE),
            );
            ui.horizontal(|ui| {
                if theme::secondary_button(ui, "Cancel").clicked() {
                    actions.push(Action::CancelScopeChange);
                }
                if theme::primary_button(ui, "Change scope").clicked() {
                    actions.push(Action::ConfirmScopeChange);
                }
            });
        });
}

pub fn sign_out_dialog(ui: &mut Ui, state: &mut UiState, actions: &mut Vec<Action>) {
    egui::Window::new("Sign out?")
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.label(
                RichText::new("This device stops backing up until you sign in again.")
                    .size(12.0)
                    .color(theme::ON_SURFACE),
            );
            ui.horizontal(|ui| {
                if theme::secondary_button(ui, "Cancel").clicked() {
                    state.sign_out_confirm = false;
                }
                if theme::primary_button(ui, "Sign out").clicked() {
                    state.sign_out_confirm = false;
                    actions.push(Action::SignOut);
                }
            });
        });
}
