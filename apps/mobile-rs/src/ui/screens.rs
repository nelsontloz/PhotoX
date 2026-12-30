use eframe::egui::{self, Align2, Color32, Ui};

use crate::model::{Action, AlbumScope, AppView, Tab, album_scope_label};
use crate::ui::{UiState, back_button, error_banner, info_banner};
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
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.heading("PhotoX");
            ui.add_space(8.0);
            ui.strong("Welcome back");
            ui.label("Sign in to back up the camera roll on this phone to your PhotoX server.");
        });
        ui.add_space(16.0);

        let error_text = state
            .login
            .local_error
            .clone()
            .or_else(|| view.error.clone());
        if let Some(error) = &error_text {
            error_banner(ui, &format!("Could not sign in: {error}"));
            ui.add_space(8.0);
        }

        ui.add_enabled_ui(!view.busy, |ui| {
            ui.label("Server address");
            let server_response = ui.add(
                egui::TextEdit::singleline(&mut state.login.server_url)
                    .hint_text("https://photos.example"),
            );
            if server_response.changed() {
                state.login.local_error = None;
            }
            if let Some(warning) = insecure_server_warning(&state.login.server_url) {
                ui.colored_label(Color32::from_rgb(230, 190, 120), warning);
            }
            ui.add_space(8.0);
            ui.label("Email");
            let email_response = ui.add(
                egui::TextEdit::singleline(&mut state.login.email).hint_text("you@example.com"),
            );
            if email_response.changed() {
                state.login.local_error = None;
            }
            ui.add_space(8.0);
            ui.label("Password");
            let password_response = ui.add(
                egui::TextEdit::singleline(&mut state.login.password)
                    .password(true)
                    .hint_text("Password"),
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
            if ui
                .add_sized([ui.available_width(), 40.0], egui::Button::new(label))
                .clicked()
            {
                let email = state.login.email.trim().to_string();
                let password = state.login.password.clone();
                let server = state.login.server_url.trim().to_string();
                let validation = validate_login(&server, &email, &password);
                if let Some(message) = validation {
                    state.login.local_error = Some(message.to_string());
                } else if let Some(normalized) = normalize_server_url(&server) {
                    state.login.local_error = None;
                    actions.push(Action::SignIn {
                        email,
                        password,
                        server_url: normalized,
                    });
                }
            }
        });
        ui.add_space(16.0);
        ui.label("Your PhotoX server address is the only server this app talks to.");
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
    ui.horizontal(|ui| {
        ui.heading("Albums");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Refresh").clicked() {
                actions.push(Action::RefreshAlbums);
            }
        });
    });
    if !view.permission.can_read() {
        ui.horizontal(|ui| {
            info_banner(ui, "Photo access is needed to list device albums.");
            if ui.button("Allow photo access").clicked() {
                actions.push(Action::RefreshPermission);
            }
        });
    }
    if let Some(error) = &view.albums.error {
        error_banner(ui, error);
    }
    if view.albums.loading && view.albums.folders.is_empty() {
        ui.label("Loading albums…");
        return;
    }
    if view.albums.folders.is_empty() {
        ui.add_space(16.0);
        ui.label("No device albums found.");
        return;
    }
    let scope = AlbumScope::of(&view.settings);
    egui::ScrollArea::vertical().show(ui, |ui| {
        for folder in &view.albums.folders {
            let included = scope.includes(&view.settings, folder);
            egui::Frame::new()
                .fill(Color32::from_rgb(22, 28, 28))
                .corner_radius(8.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&folder.name);
                        if folder.is_camera {
                            ui.label("Camera");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Save to album").clicked() {
                                actions.push(Action::OpenFolderAlbumSheet {
                                    folder_id: folder.id.clone(),
                                    folder_name: folder.name.clone(),
                                });
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(format!("{} items", folder.asset_count));
                        if let Some(progress) = view.albums.progress.get(&folder.id) {
                            let suffix = if progress.partial { "+" } else { "" };
                            ui.label(format!(
                                "· {}/{} backed up{}",
                                progress.backed_up, progress.total, suffix
                            ));
                        }
                    });
                    if let Some(mapping) = view.settings.folder_albums.get(&folder.id) {
                        let album_name = view
                            .server_albums
                            .iter()
                            .find(|a| &a.id == mapping)
                            .map(|a| a.name.clone())
                            .unwrap_or_else(|| mapping.clone());
                        ui.label(format!("Joined server album: {album_name}"));
                    }
                    ui.horizontal(|ui| {
                        let chip = if included {
                            "In backup scope"
                        } else {
                            "Not in backup"
                        };
                        if ui.button(chip).clicked() {
                            actions.push(Action::SetAlbumInScope {
                                folder_id: folder.id.clone(),
                                include: !included,
                            });
                        }
                        if ui.button("Only this album").clicked() {
                            actions.push(Action::OnlyAlbumInScope {
                                folder_id: folder.id.clone(),
                            });
                        }
                        if ui.button("Open").clicked() {
                            actions.push(Action::OpenAlbum {
                                folder_id: folder.id.clone(),
                                title: folder.name.clone(),
                            });
                        }
                    });
                });
            ui.add_space(8.0);
        }
    });
}

pub fn backup_screen(ui: &mut Ui, view: &AppView, state: &mut UiState, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.heading("Backup");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Sign out").clicked() {
                state.sign_out_confirm = true;
            }
            if ui.button("Settings").clicked() {
                actions.push(Action::OpenSettings);
            }
        });
    });

    if let Some(error) = &view.error {
        error_banner(ui, error);
    }
    if view.auth_required {
        ui.horizontal(|ui| {
            error_banner(ui, "Your session is no longer valid.");
            if ui.button("Sign out").clicked() {
                state.sign_out_confirm = true;
            }
        });
    }

    if !view.permission.can_read() {
        ui.horizontal(|ui| {
            info_banner(ui, "Photo access is needed to back up this library.");
            if ui.button("Allow photo access").clicked() {
                actions.push(Action::RefreshPermission);
            }
        });
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(8.0);
        ui.strong("Queue");
        let stats = view.stats;
        ui.add(
            egui::ProgressBar::new(stats.fraction())
                .show_percentage()
                .desired_width(ui.available_width()),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Pending: {}", stats.pending));
            ui.label(format!("Uploaded: {}", stats.uploaded));
            ui.label(format!("Duplicates: {}", stats.duplicate));
            ui.label(format!("Failed: {}", stats.failed));
            ui.label(format!("Photos: {}", stats.photos));
            ui.label(format!("Videos: {}", stats.videos));
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let label = if view.settings.paused {
                "Resume backups"
            } else {
                "Pause backups"
            };
            if ui.button(label).clicked() {
                actions.push(Action::TogglePaused);
            }
            if ui
                .add_enabled(
                    !view.syncing,
                    egui::Button::new(if view.syncing {
                        "Syncing…"
                    } else {
                        "Sync now"
                    }),
                )
                .clicked()
            {
                actions.push(Action::SyncNow);
            }
            if stats.failed > 0 && ui.button("Retry failed").clicked() {
                actions.push(Action::RetryFailed);
            }
        });
        if view.discovering {
            ui.label("Reading your library…");
        } else if view.syncing {
            ui.label("Syncing…");
        } else if view.settings.paused {
            ui.label("Backups are paused.");
        } else if view.settings.wifi_only {
            ui.label("Wi-Fi only is on.");
        }

        ui.separator();
        ui.strong("Current transfer");
        if view.transfer.active() {
            let transfer = &view.transfer;
            ui.label(
                transfer
                    .file_name
                    .clone()
                    .unwrap_or_else(|| "Preparing…".into()),
            );
            let phase = match transfer.phase {
                crate::model::TransferPhase::Preparing => "Copying and hashing…",
                crate::model::TransferPhase::Uploading => "Uploading…",
                crate::model::TransferPhase::Idle => "",
            };
            ui.label(phase);
            ui.add(egui::ProgressBar::new(transfer.fraction()).desired_width(ui.available_width()));
            ui.label(format!(
                "{} / {} bytes · {:.1} KiB/s",
                transfer.sent_bytes,
                transfer.total_bytes,
                transfer.speed_bytes_per_second / 1024.0
            ));
        } else if let Some(name) = &view.transfer.file_name {
            ui.label(format!("Last transfer: {name}"));
        } else {
            ui.label("Nothing uploading.");
        }

        ui.separator();
        ui.strong("Last sync");
        if let Some(report) = &view.last_report {
            ui.label(format!(
                "Scanned {} · queued {} · uploaded {} · duplicates {} · linked {}",
                report.scanned, report.enqueued, report.uploaded, report.duplicates, report.linked
            ));
            ui.label(format!(
                "Failed {} · skipped {} · remaining {}",
                report.failed, report.skipped, report.remaining
            ));
            if report.paused {
                ui.label("Pass paused.");
            }
            if report.waiting_for_wifi {
                ui.label("Waiting for an unmetered connection.");
            }
            if report.auth_required {
                ui.colored_label(Color32::from_rgb(255, 180, 180), "Auth required.");
            }
            if let Some(error) = &report.error {
                ui.colored_label(Color32::from_rgb(255, 180, 180), error);
            }
        } else {
            ui.label("No sync pass has run yet.");
        }

        ui.separator();
        ui.strong("Preferences");
        ui.label(format!(
            "Backup scope: {}",
            album_scope_label(&view.settings)
        ));
        if ui.button("Open settings").clicked() {
            actions.push(Action::OpenSettings);
        }
    });
}

pub fn settings_screen(
    ui: &mut Ui,
    view: &AppView,
    state: &mut UiState,
    actions: &mut Vec<Action>,
) {
    ui.horizontal(|ui| {
        back_button(ui, actions);
        ui.heading("Settings");
    });
    if let Some(error) = &view.error {
        error_banner(ui, error);
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(8.0);
        ui.strong("Server");
        if state.server_edit_open {
            ui.add(
                egui::TextEdit::singleline(&mut state.server_edit)
                    .hint_text("http://localhost:3000"),
            );
            if let Some(warning) = insecure_server_warning(&state.server_edit) {
                ui.colored_label(Color32::from_rgb(230, 190, 120), warning);
            }
            ui.horizontal(|ui| {
                if ui.button("Save").clicked()
                    && let Some(target) = normalize_server_url(&state.server_edit)
                {
                    actions.push(Action::SetServerUrl(target));
                    state.server_edit_open = false;
                }
                if ui.button("Cancel").clicked() {
                    state.server_edit_open = false;
                }
            });
        } else {
            ui.label(&view.server_url);
            if ui.button("Edit server address").clicked() {
                state.server_edit = view.server_url.clone();
                state.server_edit_open = true;
            }
        }

        ui.separator();
        ui.strong("Backup");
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
        ui.label(format!(
            "Backup scope: {}",
            album_scope_label(&view.settings)
        ));
        if ui.button("Manage albums").clicked() {
            actions.push(Action::OpenTab(Tab::Albums));
        }
        ui.label(format!(
            "Photos {} · videos {} · queued {} · uploaded {} · failed {}",
            view.stats.photos,
            view.stats.videos,
            view.stats.pending,
            view.stats.uploaded,
            view.stats.failed
        ));

        ui.separator();
        ui.strong("Account");
        ui.label("Signed in");
        if ui.button("Sign out").clicked() {
            state.sign_out_confirm = true;
        }

        ui.separator();
        ui.label("PhotoX Mobile");
        ui.label("Backs up this device's photos and videos to your PhotoX server.");
        ui.label("Android + iOS · Rust / egui");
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
            ui.strong(format!("Folder: {}", sheet.folder_name));
            if let Some(error) = &sheet.error {
                error_banner(ui, error);
            }
            ui.add_enabled_ui(!sheet.busy, |ui| {
                if !sheet.server_albums_loaded {
                    ui.label("Loading albums…");
                } else if sheet.server_albums.is_empty() {
                    ui.label("No server albums yet.");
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
                if ui.button("Don't link this folder").clicked() {
                    actions.push(Action::SetFolderAlbum {
                        folder_id: sheet.folder_id.clone(),
                        album_id: None,
                    });
                }
                ui.separator();
                if state.creating_album {
                    ui.label("New album name");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_album_name)
                            .hint_text("Album name"),
                    );
                    ui.checkbox(&mut state.new_album_hidden, "Hidden from timeline");
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !state.new_album_name.trim().is_empty(),
                                egui::Button::new("Create and link"),
                            )
                            .clicked()
                        {
                            actions.push(Action::CreateServerAlbum {
                                folder_id: sheet.folder_id.clone(),
                                name: state.new_album_name.trim().to_string(),
                                hidden_from_timeline: state.new_album_hidden,
                            });
                            state.new_album_name.clear();
                            state.creating_album = false;
                        }
                        if ui.button("Cancel").clicked() {
                            state.creating_album = false;
                            state.new_album_name.clear();
                        }
                    });
                } else if ui.button("New album").clicked() {
                    state.creating_album = true;
                }
                ui.separator();
                if ui.button("Close").clicked() {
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
            ui.label(&pending.message);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    actions.push(Action::CancelScopeChange);
                }
                if ui.button("Change scope").clicked() {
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
            ui.label("This device stops backing up until you sign in again.");
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    state.sign_out_confirm = false;
                }
                if ui.button("Sign out").clicked() {
                    state.sign_out_confirm = false;
                    actions.push(Action::SignOut);
                }
            });
        });
}
