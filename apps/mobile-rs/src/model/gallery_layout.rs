//! Pure layout math for the virtualized gallery. The egui screen only renders
//! the rows intersecting the viewport; building the row model and computing
//! the visible range live here so they can be tested without a window.

use std::ops::Range;

use chrono::{DateTime, Datelike, Local, NaiveDate, Utc};

use crate::model::{
    LibraryItem, MONTH_ABBREVIATIONS, Provenance, ThumbRequest, device_thumb_key, server_thumb_key,
};

pub const GALLERY_GAP: f32 = 6.0;
pub const GALLERY_DAY_HEADER_HEIGHT: f32 = 32.0;
pub const GALLERY_DAY_GAP: f32 = 10.0;
pub const GALLERY_OVERSCAN_ROWS: usize = 2;
pub const GALLERY_MAX_THUMB_REQUESTS_PER_FRAME: usize = 6;

pub const THUMB_SIZE_STEP: u32 = 64;
pub const THUMB_SIZE_MIN: u32 = 128;
pub const THUMB_SIZE_MAX: u32 = 768;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GalleryFilter {
    #[default]
    All,
    Photos,
    Videos,
    NotBackedUp,
}

impl GalleryFilter {
    pub fn matches(self, item: &LibraryItem) -> bool {
        match self {
            Self::All => true,
            Self::Photos => !item.is_video(),
            Self::Videos => item.is_video(),
            Self::NotBackedUp => item.provenance == Provenance::DeviceOnly,
        }
    }
}

/// Rounds the physical tile size up to a 64 px bucket, clamped to the range
/// the MediaStore thumbnail generator handles well.
pub fn thumb_size_for_tile(tile_size: f32, pixels_per_point: f32) -> u32 {
    let wanted = (tile_size * pixels_per_point).ceil().max(1.0) as u32;
    wanted
        .div_ceil(THUMB_SIZE_STEP)
        .saturating_mul(THUMB_SIZE_STEP)
        .clamp(THUMB_SIZE_MIN, THUMB_SIZE_MAX)
}

pub fn gallery_day_key(date: Option<DateTime<Utc>>) -> Option<NaiveDate> {
    date.map(|d| d.with_timezone(&Local).date_naive())
}

pub fn gallery_day_labels(key: Option<NaiveDate>, today: NaiveDate) -> (String, String) {
    let Some(day) = key else {
        return ("Undated".to_string(), "No date".to_string());
    };
    let yesterday = today.pred_opt().unwrap_or(today);
    let month = MONTH_ABBREVIATIONS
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryLayoutKey {
    pub library_generation: u64,
    pub filter: GalleryFilter,
    pub query: String,
    pub columns: usize,
    pub tile_size_bits: u32,
    pub thumb_size: u32,
    pub today: NaiveDate,
}

impl GalleryLayoutKey {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        library_generation: u64,
        filter: GalleryFilter,
        query: &str,
        columns: usize,
        tile_size: f32,
        thumb_size: u32,
        today: NaiveDate,
    ) -> Self {
        Self {
            library_generation,
            filter,
            query: query.trim().to_lowercase(),
            columns,
            tile_size_bits: tile_size.to_bits(),
            thumb_size,
            today,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GalleryTile {
    pub item_index: usize,
    pub key: String,
    pub title: String,
    pub is_video: bool,
    pub is_device: bool,
    pub thumb_key: String,
    pub thumb_request: Option<ThumbRequest>,
}

#[derive(Debug, Clone)]
pub enum GalleryRowKind {
    DayHeader {
        label: String,
        subtitle: String,
    },
    Tiles {
        tile_start: usize,
        tile_count: usize,
    },
}

#[derive(Debug, Clone)]
pub struct GalleryRow {
    pub top: f32,
    pub height: f32,
    pub kind: GalleryRowKind,
}

#[derive(Debug, Clone, Default)]
pub struct GalleryLayout {
    pub rows: Vec<GalleryRow>,
    pub tiles: Vec<GalleryTile>,
    pub total_height: f32,
    pub columns: usize,
    pub tile_size: f32,
}

impl GalleryLayout {
    pub fn visible_rows(
        &self,
        viewport_top: f32,
        viewport_bottom: f32,
        overscan: usize,
    ) -> Range<usize> {
        visible_row_range(&self.rows, viewport_top, viewport_bottom, overscan)
    }
}

pub fn visible_row_range(
    rows: &[GalleryRow],
    viewport_top: f32,
    viewport_bottom: f32,
    overscan: usize,
) -> Range<usize> {
    if rows.is_empty() {
        return 0..0;
    }
    let first_visible = rows.partition_point(|row| row.top + row.height < viewport_top);
    let visible_end = rows.partition_point(|row| row.top <= viewport_bottom);
    let start = first_visible.saturating_sub(overscan);
    let end = (visible_end + overscan).min(rows.len());
    if start >= end { 0..0 } else { start..end }
}

pub fn build_gallery_layout(
    items: &[LibraryItem],
    filter: GalleryFilter,
    query: &str,
    columns: usize,
    tile_size: f32,
    thumb_size: u32,
    today: NaiveDate,
) -> GalleryLayout {
    let columns = columns.max(1);
    let query = query.trim().to_lowercase();
    let mut layout = GalleryLayout {
        columns,
        tile_size,
        ..Default::default()
    };
    let mut y = 0.0f32;
    let mut current_day: Option<Option<NaiveDate>> = None;
    let mut day_start = 0usize;

    for (index, item) in items.iter().enumerate() {
        if !filter.matches(item) {
            continue;
        }
        if !query.is_empty() && !item.title().to_lowercase().contains(&query) {
            continue;
        }
        let day = gallery_day_key(item.date());
        if let Some(active_day) = current_day
            && active_day != day
        {
            let tile_end = layout.tiles.len();
            flush_day(&mut layout, &mut y, active_day, day_start, tile_end, today);
            day_start = tile_end;
            current_day = None;
        }
        if current_day.is_none() {
            current_day = Some(day);
            if y > 0.0 {
                y += GALLERY_DAY_GAP;
            }
        }
        layout.tiles.push(tile_for(index, item, thumb_size));
    }
    if let Some(active_day) = current_day {
        let tile_end = layout.tiles.len();
        flush_day(&mut layout, &mut y, active_day, day_start, tile_end, today);
    }
    layout.total_height = y;
    layout
}

fn tile_for(item_index: usize, item: &LibraryItem, thumb_size: u32) -> GalleryTile {
    let (thumb_key, thumb_request) = if let Some(device) = &item.device {
        (
            device_thumb_key(&device.local_id, thumb_size),
            Some(ThumbRequest::Device {
                local_id: device.local_id.clone(),
                size: thumb_size,
            }),
        )
    } else if let Some(server) = &item.server {
        match &server.thumbnail_file_id {
            Some(file_id) => (
                server_thumb_key(file_id),
                Some(ThumbRequest::Server {
                    file_id: file_id.clone(),
                }),
            ),
            None => (String::new(), None),
        }
    } else {
        (String::new(), None)
    };
    GalleryTile {
        item_index,
        key: item.key(),
        title: item.title(),
        is_video: item.is_video(),
        is_device: item.device.is_some(),
        thumb_key,
        thumb_request,
    }
}

fn flush_day(
    layout: &mut GalleryLayout,
    y: &mut f32,
    day: Option<NaiveDate>,
    tile_start: usize,
    tile_end: usize,
    today: NaiveDate,
) {
    let (label, subtitle) = gallery_day_labels(day, today);
    layout.rows.push(GalleryRow {
        top: *y,
        height: GALLERY_DAY_HEADER_HEIGHT,
        kind: GalleryRowKind::DayHeader { label, subtitle },
    });
    *y += GALLERY_DAY_HEADER_HEIGHT;
    let mut start = tile_start;
    while start < tile_end {
        let count = (tile_end - start).min(layout.columns);
        layout.rows.push(GalleryRow {
            top: *y,
            height: layout.tile_size,
            kind: GalleryRowKind::Tiles {
                tile_start: start,
                tile_count: count,
            },
        });
        *y += layout.tile_size + GALLERY_GAP;
        start += count;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AssetCandidate, MediaKind, ServerAsset};
    use chrono::TimeZone;

    fn device_asset(id: &str, video: bool, taken: DateTime<Utc>) -> AssetCandidate {
        AssetCandidate {
            local_id: id.into(),
            platform: "android".into(),
            kind: if video {
                MediaKind::Video
            } else {
                MediaKind::Photo
            },
            file_name: format!("{id}.jpg"),
            mime_type: "image/jpeg".into(),
            size_bytes: 1,
            taken_at: Some(taken),
            modified_at: None,
            folder_id: None,
        }
    }

    fn server_asset(id: &str, taken: DateTime<Utc>) -> ServerAsset {
        ServerAsset {
            id: id.into(),
            kind: MediaKind::Photo,
            uploaded_at: Some(taken),
            taken_at: None,
            thumbnail_file_id: Some(format!("file-{id}")),
            title: Some(format!("{id}.jpg")),
        }
    }

    #[test]
    fn builds_day_headers_and_tile_rows_with_tops() {
        let day_one = Utc.with_ymd_and_hms(2026, 1, 2, 12, 0, 0).unwrap();
        let day_two = Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap();
        let items = vec![
            LibraryItem::device_only(device_asset("a", false, day_one)),
            LibraryItem::device_only(device_asset("b", true, day_one)),
            LibraryItem::backed_up(
                device_asset("c", false, day_one),
                Some(server_asset("srv-c", day_one)),
            ),
            LibraryItem::device_only(device_asset("d", false, day_two)),
            LibraryItem::online_only(server_asset("srv-e", day_two)),
        ];
        let today = gallery_day_key(Some(day_one)).unwrap();
        let layout = build_gallery_layout(&items, GalleryFilter::All, "", 2, 100.0, 256, today);
        assert_eq!(layout.tiles.len(), 5);
        assert_eq!(layout.rows.len(), 5);
        assert!(matches!(
            layout.rows[0].kind,
            GalleryRowKind::DayHeader { .. }
        ));
        assert!(matches!(
            layout.rows[1].kind,
            GalleryRowKind::Tiles {
                tile_start: 0,
                tile_count: 2
            }
        ));
        assert!(matches!(
            layout.rows[2].kind,
            GalleryRowKind::Tiles {
                tile_start: 2,
                tile_count: 1
            }
        ));
        assert!(matches!(
            layout.rows[3].kind,
            GalleryRowKind::DayHeader { .. }
        ));
        assert!(matches!(
            layout.rows[4].kind,
            GalleryRowKind::Tiles {
                tile_start: 3,
                tile_count: 2
            }
        ));
        assert_eq!(layout.rows[0].top, 0.0);
        assert_eq!(layout.rows[1].top, GALLERY_DAY_HEADER_HEIGHT);
        assert_eq!(
            layout.rows[2].top,
            GALLERY_DAY_HEADER_HEIGHT + 100.0 + GALLERY_GAP
        );
        assert!(layout.total_height > layout.rows[4].top);

        let tile = &layout.tiles[0];
        assert_eq!(tile.key, "a");
        assert_eq!(tile.thumb_key, "dev:a:256");
        assert!(matches!(
            tile.thumb_request,
            Some(ThumbRequest::Device { ref local_id, size: 256 }) if local_id == "a"
        ));
        let server_tile = &layout.tiles[4];
        assert_eq!(server_tile.key, "server:srv-e");
        assert_eq!(server_tile.thumb_key, "srv:file-srv-e");
        assert!(matches!(
            server_tile.thumb_request,
            Some(ThumbRequest::Server { ref file_id }) if file_id == "file-srv-e"
        ));
    }

    #[test]
    fn filters_and_search_narrow_tiles() {
        let taken = Utc.with_ymd_and_hms(2026, 1, 2, 12, 0, 0).unwrap();
        let items = vec![
            LibraryItem::device_only(device_asset("photo", false, taken)),
            LibraryItem::device_only(device_asset("video", true, taken)),
            LibraryItem::backed_up(
                device_asset("backed", false, taken),
                Some(server_asset("srv", taken)),
            ),
        ];
        let today = gallery_day_key(Some(taken)).unwrap();
        let photos = build_gallery_layout(&items, GalleryFilter::Photos, "", 3, 80.0, 256, today);
        assert_eq!(photos.tiles.len(), 2);
        let videos = build_gallery_layout(&items, GalleryFilter::Videos, "", 3, 80.0, 256, today);
        assert_eq!(videos.tiles.len(), 1);
        assert_eq!(videos.tiles[0].key, "video");
        let not_backed =
            build_gallery_layout(&items, GalleryFilter::NotBackedUp, "", 3, 80.0, 256, today);
        assert_eq!(not_backed.tiles.len(), 2);
        let search =
            build_gallery_layout(&items, GalleryFilter::All, " BACKED ", 3, 80.0, 256, today);
        assert_eq!(search.tiles.len(), 1);
        assert_eq!(search.tiles[0].key, "backed");
    }

    #[test]
    fn visible_range_includes_overscan_and_clamps_at_ends() {
        let rows = (0..10)
            .map(|i| GalleryRow {
                top: i as f32 * 50.0,
                height: 40.0,
                kind: GalleryRowKind::Tiles {
                    tile_start: i,
                    tile_count: 1,
                },
            })
            .collect::<Vec<_>>();
        assert_eq!(visible_row_range(&rows, 0.0, 100.0, 1), 0..4);
        assert_eq!(visible_row_range(&rows, 200.0, 260.0, 2), 2..8);
        // Above the start still renders the first overscan rows.
        assert_eq!(visible_row_range(&rows, -100.0, -10.0, 2), 0..2);
        // Past the end still renders the last overscan rows.
        assert_eq!(visible_row_range(&rows, 1000.0, 1100.0, 2), 8..10);
        assert_eq!(visible_row_range(&[], 0.0, 100.0, 2), 0..0);
    }

    #[test]
    fn thumb_size_rounds_to_64_and_clamps() {
        assert_eq!(thumb_size_for_tile(50.0, 1.0), 128);
        assert_eq!(thumb_size_for_tile(100.0, 2.0), 256);
        assert_eq!(thumb_size_for_tile(130.0, 2.0), 320);
        assert_eq!(thumb_size_for_tile(131.0, 2.0), 320);
        assert_eq!(thumb_size_for_tile(1000.0, 3.0), 768);
    }

    #[test]
    fn day_labels_cover_today_yesterday_and_older() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let yesterday = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let older = NaiveDate::from_ymd_opt(2025, 5, 4).unwrap();
        assert_eq!(
            gallery_day_labels(Some(today), today),
            ("Today".into(), "Wednesday, Dec 30".into())
        );
        assert_eq!(
            gallery_day_labels(Some(yesterday), today),
            ("Yesterday".into(), "Tuesday, Dec 29".into())
        );
        assert_eq!(
            gallery_day_labels(Some(older), today),
            ("May 4, 2025".into(), "Sunday, May 4".into())
        );
        assert_eq!(
            gallery_day_labels(None, today),
            ("Undated".into(), "No date".into())
        );
    }

    #[test]
    fn layout_key_normalizes_search_query() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let a = GalleryLayoutKey::new(1, GalleryFilter::All, " IMG ", 3, 100.0, 256, today);
        let b = GalleryLayoutKey::new(1, GalleryFilter::All, "img", 3, 100.0, 256, today);
        assert_eq!(a, b);
        let c = GalleryLayoutKey::new(2, GalleryFilter::All, "img", 3, 100.0, 256, today);
        assert_ne!(a, c);
    }
}
