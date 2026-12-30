//! Pure math behind the chronological month rail. The egui widget renders from
//! these values; keeping the geometry here makes it testable without a window.

pub const RAIL_INSET: f32 = 16.0;
pub const RAIL_MIN_THUMB: f32 = 32.0;
pub const RAIL_STRIP_WIDTH: f32 = 26.0;
pub const RAIL_WIDTH: f32 = 150.0;

pub const MONTH_ABBREVIATIONS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Debug, Clone, PartialEq)]
pub struct MonthSpan {
    pub key: String,
    pub label: String,
    pub top: f32,
    pub end: f32,
}

impl MonthSpan {
    pub fn is_december(&self) -> bool {
        self.key.ends_with("-12")
    }

    pub fn is_january(&self) -> bool {
        self.key.ends_with("-01")
    }
}

pub fn rail_fraction_for_content_y(content_y: f32, content_height: f32) -> f32 {
    if content_height <= 0.0 {
        return 0.0;
    }
    (content_y / content_height).clamp(0.0, 1.0)
}

pub fn content_y_for_rail_fraction(fraction: f32, content_height: f32, viewport: f32) -> f32 {
    let max_scroll = (content_height - viewport).max(0.0);
    let offset = fraction.clamp(0.0, 1.0) * content_height - viewport / 2.0;
    offset.clamp(0.0, max_scroll)
}

pub fn thumb_geometry(
    pixels: f32,
    content_height: f32,
    viewport: f32,
    track_height: f32,
) -> (f32, f32) {
    if content_height <= 0.0 || track_height <= 0.0 || content_height <= viewport {
        return (0.0, 0.0);
    }
    let height = (viewport / content_height * track_height).clamp(RAIL_MIN_THUMB, track_height);
    let top = (pixels / content_height * track_height).clamp(0.0, track_height - height);
    (top, height)
}

pub fn month_at_content_y(months: &[MonthSpan], content_y: f32) -> Option<String> {
    let mut label = months.first()?.label.clone();
    for month in months {
        if content_y < month.top {
            break;
        }
        label = month.label.clone();
    }
    Some(label)
}

pub fn snap_to_month_top(offset: f32, months: &[MonthSpan], tolerance: f32) -> f32 {
    if months.is_empty() || tolerance <= 0.0 {
        return offset;
    }
    let mut target = offset;
    let mut closest = tolerance;
    let mut snapped = false;
    for month in months {
        let distance = (month.top - offset).abs();
        if distance > tolerance {
            continue;
        }
        if snapped && distance >= closest {
            continue;
        }
        closest = distance;
        target = month.top;
        snapped = true;
    }
    target
}

pub fn month_label(year: i32, month: u32) -> String {
    let abbrev = MONTH_ABBREVIATIONS
        .get(month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("Jan");
    format!("{abbrev} {year}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_geometry_is_bounded() {
        assert_eq!(rail_fraction_for_content_y(-5.0, 100.0), 0.0);
        assert_eq!(rail_fraction_for_content_y(50.0, 100.0), 0.5);
        assert_eq!(rail_fraction_for_content_y(150.0, 100.0), 1.0);
        assert_eq!(content_y_for_rail_fraction(0.5, 1000.0, 200.0), 400.0);
        let (top, height) = thumb_geometry(500.0, 1000.0, 200.0, 512.0);
        assert_eq!(height, 102.4);
        assert!((top - 256.0).abs() < 0.01);
        assert_eq!(thumb_geometry(0.0, 100.0, 200.0, 512.0), (0.0, 0.0));
    }

    #[test]
    fn months_and_snapping() {
        let months = vec![
            MonthSpan {
                key: "2025-02".into(),
                label: "Feb 2025".into(),
                top: 0.0,
                end: 100.0,
            },
            MonthSpan {
                key: "2025-01".into(),
                label: "Jan 2025".into(),
                top: 100.0,
                end: 200.0,
            },
        ];
        assert_eq!(
            month_at_content_y(&months, 140.0).as_deref(),
            Some("Jan 2025")
        );
        assert_eq!(snap_to_month_top(105.0, &months, 10.0), 100.0);
        assert_eq!(snap_to_month_top(130.0, &months, 10.0), 130.0);
        assert!(!months[0].is_december());
        assert!(months[1].is_january());
        assert_eq!(month_label(2025, 5), "May 2025");
    }
}
