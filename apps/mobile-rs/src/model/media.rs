use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Photo,
    Video,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Photo => "photo",
            MediaKind::Video => "video",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "photo" => Some(MediaKind::Photo),
            "video" => Some(MediaKind::Video),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhotoPermission {
    Authorized,
    Limited,
    Denied,
    Restricted,
    #[default]
    NotDetermined,
}

impl PhotoPermission {
    pub fn can_read(self) -> bool {
        matches!(self, Self::Authorized | Self::Limited)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetCandidate {
    pub local_id: String,
    pub platform: String,
    pub kind: MediaKind,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub taken_at: Option<DateTime<Utc>>,
    pub modified_at: Option<DateTime<Utc>>,
    pub folder_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFolder {
    pub id: String,
    pub name: String,
    pub asset_count: u64,
    pub is_camera: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSource {
    /// A file path or platform content URI understood by the player bridge.
    pub uri: String,
    pub mime_type: Option<String>,
}

pub const PHOTO_EXTENSION_MIMES: &[(&str, &str)] = &[
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("heic", "image/heic"),
    ("heif", "image/heif"),
    ("avif", "image/avif"),
];

pub const VIDEO_EXTENSION_MIMES: &[(&str, &str)] = &[
    ("mp4", "video/mp4"),
    ("mov", "video/quicktime"),
    ("webm", "video/webm"),
    ("avi", "video/x-msvideo"),
];

/// Split a path into `(basename, extension)`, matching the Flutter helper.
pub fn split_file_name(path: &str) -> (Option<String>, Option<String>) {
    let slash = path.rfind('/');
    let backslash = path.rfind('\\');
    let index = match (slash, backslash) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    if let Some(i) = index
        && i + 1 == path.len()
    {
        return (None, None);
    }
    let name = match index {
        Some(i) => &path[i + 1..],
        None => path,
    };
    if name.is_empty() {
        return (None, None);
    }
    let extension = name.rfind('.').and_then(|dot| {
        if dot > 0 && dot + 1 < name.len() {
            Some(name[dot + 1..].to_string())
        } else {
            None
        }
    });
    (Some(name.to_string()), extension)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MediaFilter;

impl MediaFilter {
    pub fn infer_mime_type(&self, file_name: &str) -> Option<String> {
        let (_, extension) = split_file_name(file_name);
        let extension = extension?.to_lowercase();
        PHOTO_EXTENSION_MIMES
            .iter()
            .chain(VIDEO_EXTENSION_MIMES.iter())
            .find(|(ext, _)| *ext == extension)
            .map(|(_, mime)| (*mime).to_string())
    }

    pub fn is_supported(&self, candidate: &AssetCandidate, include_videos: bool) -> bool {
        let mime = self.effective_mime(candidate);
        match candidate.kind {
            MediaKind::Photo => mime
                .as_deref()
                .is_some_and(|m| PHOTO_EXTENSION_MIMES.iter().any(|(_, v)| *v == m)),
            MediaKind::Video => {
                include_videos
                    && mime
                        .as_deref()
                        .is_some_and(|m| VIDEO_EXTENSION_MIMES.iter().any(|(_, v)| *v == m))
            }
        }
    }

    fn effective_mime(&self, candidate: &AssetCandidate) -> Option<String> {
        let reported = candidate.mime_type.trim().to_lowercase();
        let supported = PHOTO_EXTENSION_MIMES
            .iter()
            .chain(VIDEO_EXTENSION_MIMES.iter())
            .any(|(_, mime)| *mime == reported);
        if supported {
            Some(reported)
        } else {
            self.infer_mime_type(&candidate.file_name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(name: &str, kind: MediaKind, mime: &str) -> AssetCandidate {
        AssetCandidate {
            local_id: "id".into(),
            platform: "android".into(),
            kind,
            file_name: name.into(),
            mime_type: mime.into(),
            size_bytes: 0,
            taken_at: None,
            modified_at: None,
            folder_id: None,
        }
    }

    #[test]
    fn splits_names_like_flutter() {
        assert_eq!(
            split_file_name("/DCIM/Camera/IMG.jpg"),
            (Some("IMG.jpg".into()), Some("jpg".into()))
        );
        assert_eq!(split_file_name(".jpg"), (Some(".jpg".into()), None));
        assert_eq!(split_file_name("photo."), (Some("photo.".into()), None));
        assert_eq!(split_file_name("dir/"), (None, None));
    }

    #[test]
    fn filters_supported_types() {
        let filter = MediaFilter;
        assert!(filter.is_supported(&candidate("a.jpg", MediaKind::Photo, ""), false));
        assert!(filter.is_supported(&candidate("a.heic", MediaKind::Photo, ""), false));
        assert!(!filter.is_supported(&candidate("a.dng", MediaKind::Photo, ""), false));
        assert!(!filter.is_supported(&candidate("a.mp4", MediaKind::Video, ""), false));
        assert!(filter.is_supported(&candidate("a.mp4", MediaKind::Video, ""), true));
        assert!(!filter.is_supported(&candidate("a.mkv", MediaKind::Video, ""), true));
    }
}
