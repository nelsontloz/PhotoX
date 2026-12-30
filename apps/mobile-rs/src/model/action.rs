use crate::AppSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Library,
    Albums,
    Backup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Login,
    Shell(Tab),
    AlbumDetail { folder_id: String, title: String },
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThumbRequest {
    Device { local_id: String, size: u32 },
    Server { file_id: String },
}

#[derive(Debug, Clone)]
pub enum Action {
    SignIn {
        email: String,
        password: String,
        server_url: String,
    },
    SignOut,
    OpenTab(Tab),
    OpenSettings,
    NavigateBack,
    OpenAlbum {
        folder_id: String,
        title: String,
    },
    SyncNow,
    RetryFailed,
    TogglePaused,
    SetServerUrl(String),
    SetWifiOnly(bool),
    SetChargingOnly(bool),
    SetIncludeVideos(bool),
    BackUpNow {
        local_ids: Vec<String>,
    },
    RefreshLibrary,
    LoadMoreLibrary,
    RetryServerLibrary,
    ToggleSelect {
        local_id: String,
    },
    ClearSelection,
    RequestThumb {
        key: String,
        request: ThumbRequest,
    },
    RequestPreview {
        key: String,
        request: ThumbRequest,
    },
    OpenViewer {
        key: String,
    },
    CloseViewer,
    ViewerNext,
    ViewerPrev,
    ViewerPlay,
    ViewerPause,
    ViewerSeek(f64),
    ViewerBackUpNow,
    RefreshAlbums,
    RefreshServerAlbums,
    OpenFolderAlbumSheet {
        folder_id: String,
        folder_name: String,
    },
    CloseFolderAlbumSheet,
    SetFolderAlbum {
        folder_id: String,
        album_id: Option<String>,
    },
    CreateServerAlbum {
        folder_id: String,
        name: String,
        hidden_from_timeline: bool,
    },
    SetAlbumInScope {
        folder_id: String,
        include: bool,
    },
    OnlyAlbumInScope {
        folder_id: String,
    },
    SetAllFoldersInScope,
    ConfirmScopeChange,
    CancelScopeChange,
    RefreshPermission,
    UpdateSettings(AppSettings),
}

impl Action {
    pub fn requires_auth(&self) -> bool {
        !matches!(
            self,
            Action::SignIn { .. }
                | Action::OpenSettings
                | Action::NavigateBack
                | Action::SetServerUrl(_)
                | Action::TogglePaused
                | Action::SetWifiOnly(_)
                | Action::SetChargingOnly(_)
                | Action::SetIncludeVideos(_)
                | Action::UpdateSettings(_)
        )
    }
}
