use std::sync::Arc;

use chrono::{TimeZone, Utc};
use photox_mobile::model::*;
use photox_mobile::ui::{UiState, render};

fn sample_view() -> AppView {
    let mut view = AppView {
        signed_in: true,
        permission: PhotoPermission::Authorized,
        route: Route::Shell(Tab::Library),
        ..AppView::default()
    };
    view.library.server_available = true;
    let device = AssetCandidate {
        local_id: "dev-1".into(),
        platform: "android".into(),
        kind: MediaKind::Photo,
        file_name: "IMG_1.jpg".into(),
        mime_type: "image/jpeg".into(),
        size_bytes: 10,
        taken_at: Some(Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap()),
        modified_at: None,
        folder_id: Some("cam".into()),
    };
    let server = ServerAsset {
        id: "srv-1".into(),
        kind: MediaKind::Video,
        uploaded_at: None,
        taken_at: Some(Utc.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap()),
        thumbnail_file_id: None,
        title: Some("clip.mp4".into()),
    };
    view.library.items = Arc::new(vec![
        LibraryItem::device_only(device.clone()),
        LibraryItem::online_only(server),
    ]);
    view.library.photo_count = 1;
    view.library.video_count = 1;
    Arc::make_mut(&mut view.library.states).insert(device.local_id.clone(), UploadState::Uploaded);
    view
}

#[test]
fn renders_main_routes_without_panicking() {
    let ctx = egui::Context::default();
    photox_mobile::ui::install_theme(&ctx);
    let mut state = UiState::default();
    for route in [
        Route::Shell(Tab::Library),
        Route::Shell(Tab::Albums),
        Route::Shell(Tab::Backup),
        Route::Settings,
        Route::AlbumDetail {
            folder_id: "cam".into(),
            title: "Camera".into(),
        },
        Route::Login,
    ] {
        let mut view = sample_view();
        view.route = route;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = render(ui, &view, &mut state);
        });
        out.textures_delta.clear();
    }
    // Viewer with a device video.
    let mut view = sample_view();
    let items = view.library.items.clone();
    view.viewer = Some(ViewerView {
        items: items
            .iter()
            .map(|item| ViewerItem {
                key: item.key(),
                title: item.title(),
                is_video: item.is_video(),
                device: item.device.clone(),
                server: item.server.clone(),
                preview_key: String::new(),
                backup_status: Some(BackupStatus::Unknown),
                backup_error: None,
            })
            .collect(),
        index: 0,
        playing: false,
        position_secs: 0.0,
        duration_secs: None,
        error: None,
    });
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let _ = render(ui, &view, &mut state);
    });
    out.textures_delta.clear();
}
