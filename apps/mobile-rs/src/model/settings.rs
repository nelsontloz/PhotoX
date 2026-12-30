use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Persisted backup preferences. Mirrors the Flutter `AppSettings` defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub wifi_only: bool,
    pub charging_only: bool,
    pub include_videos: bool,
    pub api_base_url: String,
    pub paused: bool,
    pub upload_folder_ids: Vec<String>,
    pub upload_all_folders: bool,
    pub folder_albums: BTreeMap<String, String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            wifi_only: true,
            charging_only: false,
            include_videos: false,
            api_base_url: String::new(),
            paused: false,
            upload_folder_ids: Vec::new(),
            upload_all_folders: false,
            folder_albums: BTreeMap::new(),
        }
    }
}

impl AppSettings {
    pub fn with_folder_album(&self, folder_id: &str, album_id: Option<&str>) -> Self {
        let mut next = self.clone();
        match album_id {
            Some(id) => {
                next.folder_albums
                    .insert(folder_id.to_string(), id.to_string());
            }
            None => {
                next.folder_albums.remove(folder_id);
            }
        }
        next
    }
}
