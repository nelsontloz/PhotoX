//! Tiny hand-painted icon set for the egui UI. The app ships only egui's
//! default fonts, so Material Symbols are drawn from primitives instead.

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, Vec2, pos2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Search,
    Tune,
    Person,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Close,
    Grid,
    GridDense,
    CheckCircle,
    Refresh,
    Play,
    Pause,
    Cloud,
    CloudDone,
    CloudOff,
    Folder,
    Gallery,
    Dashboard,
    Settings,
    Check,
    Circle,
    Alert,
    Upload,
    Photo,
    Video,
    All,
    Info,
}

const CUTOUT: Color32 = Color32::from_rgb(0x10, 0x13, 0x1b);

pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32, width: f32) {
    let side = rect.width().min(rect.height());
    let rect = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let stroke = Stroke::new(width, color);

    match icon {
        Icon::Search => {
            painter.circle_stroke(p(rect, 0.42, 0.42), side * 0.25, stroke);
            line(painter, rect, &[(0.61, 0.61), (0.85, 0.85)], stroke);
        }
        Icon::Tune => {
            for (y, knob) in [(0.28, 0.36), (0.5, 0.64), (0.72, 0.42)] {
                line(painter, rect, &[(0.14, y), (0.86, y)], stroke);
                painter.circle_filled(p(rect, knob, y), side * 0.075, color);
            }
        }
        Icon::Person => {
            painter.circle_stroke(p(rect, 0.5, 0.33), side * 0.16, stroke);
            line(
                painter,
                rect,
                &[
                    (0.2, 0.85),
                    (0.25, 0.68),
                    (0.38, 0.57),
                    (0.62, 0.57),
                    (0.75, 0.68),
                    (0.8, 0.85),
                ],
                stroke,
            );
        }
        Icon::ChevronDown => {
            line(
                painter,
                rect,
                &[(0.28, 0.4), (0.5, 0.62), (0.72, 0.4)],
                stroke,
            );
        }
        Icon::ChevronLeft => {
            line(
                painter,
                rect,
                &[(0.62, 0.26), (0.38, 0.5), (0.62, 0.74)],
                stroke,
            );
        }
        Icon::ChevronRight => {
            line(
                painter,
                rect,
                &[(0.38, 0.26), (0.62, 0.5), (0.38, 0.74)],
                stroke,
            );
        }
        Icon::Close => {
            line(painter, rect, &[(0.25, 0.25), (0.75, 0.75)], stroke);
            line(painter, rect, &[(0.75, 0.25), (0.25, 0.75)], stroke);
        }
        Icon::Grid => {
            for row in [0.2_f32, 0.54] {
                for col in [0.16_f32, 0.42, 0.68] {
                    painter.rect_filled(
                        Rect::from_min_max(p(rect, col, row), p(rect, col + 0.16, row + 0.26)),
                        2.0,
                        color,
                    );
                }
            }
        }
        Icon::GridDense => {
            for row in [0.2_f32, 0.54] {
                for col in [0.14_f32, 0.54] {
                    painter.rect_filled(
                        Rect::from_min_max(p(rect, col, row), p(rect, col + 0.32, row + 0.26)),
                        2.0,
                        color,
                    );
                }
            }
        }
        Icon::CheckCircle => {
            painter.circle_stroke(p(rect, 0.5, 0.5), side * 0.33, stroke);
            line(
                painter,
                rect,
                &[(0.32, 0.52), (0.45, 0.65), (0.69, 0.37)],
                stroke,
            );
        }
        Icon::Refresh => {
            let c = p(rect, 0.5, 0.5);
            let r = side * 0.28;
            let top = arc_points(
                c,
                r,
                std::f32::consts::PI * 1.1,
                std::f32::consts::PI * 1.85,
            );
            painter.add(egui::Shape::line(top.clone(), stroke));
            if let (Some(&a), Some(&b)) = (top.get(top.len() - 2), top.last()) {
                let dir = (b - a).normalized();
                let n = dir.rot90();
                painter.line_segment([b, b - dir * side * 0.16 + n * side * 0.1], stroke);
            }
            let bottom = arc_points(
                c,
                r,
                0.1 * std::f32::consts::PI,
                0.85 * std::f32::consts::PI,
            );
            painter.add(egui::Shape::line(bottom.clone(), stroke));
            if let (Some(&a), Some(&b)) = (bottom.get(bottom.len() - 2), bottom.last()) {
                let dir = (b - a).normalized();
                let n = dir.rot90();
                painter.line_segment([b, b - dir * side * 0.16 + n * side * 0.1], stroke);
            }
        }
        Icon::Play => {
            poly_fill(
                painter,
                rect,
                &[(0.32, 0.2), (0.82, 0.5), (0.32, 0.8)],
                color,
            );
        }
        Icon::Pause => {
            painter.rect_filled(
                Rect::from_min_max(p(rect, 0.28, 0.2), p(rect, 0.43, 0.8)),
                1.0,
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(rect, 0.57, 0.2), p(rect, 0.72, 0.8)),
                1.0,
                color,
            );
        }
        Icon::Cloud => paint_cloud(painter, rect, color, None),
        Icon::CloudDone => paint_cloud(painter, rect, color, Some(true)),
        Icon::CloudOff => paint_cloud(painter, rect, color, Some(false)),
        Icon::Folder => {
            let pts = vec![
                p(rect, 0.15, 0.28),
                p(rect, 0.4, 0.28),
                p(rect, 0.48, 0.38),
                p(rect, 0.85, 0.38),
                p(rect, 0.85, 0.82),
                p(rect, 0.15, 0.82),
                p(rect, 0.15, 0.28),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        Icon::Gallery => {
            painter.rect_stroke(
                Rect::from_min_max(p(rect, 0.16, 0.22), p(rect, 0.84, 0.8)),
                3.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(
                painter,
                rect,
                &[
                    (0.22, 0.7),
                    (0.4, 0.48),
                    (0.54, 0.64),
                    (0.66, 0.52),
                    (0.8, 0.7),
                ],
                stroke,
            );
            painter.circle_filled(p(rect, 0.64, 0.36), side * 0.05, color);
        }
        Icon::Dashboard => {
            for (x, y) in [(0.18, 0.18), (0.56, 0.18), (0.18, 0.56), (0.56, 0.56)] {
                painter.rect_filled(
                    Rect::from_min_max(p(rect, x, y), p(rect, x + 0.26, y + 0.26)),
                    2.0,
                    color,
                );
            }
        }
        Icon::Settings => {
            let c = p(rect, 0.5, 0.5);
            painter.circle_stroke(c, side * 0.16, stroke);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::TAU / 8.0;
                let inner = side * 0.27;
                let outer = side * 0.38;
                let dir = Vec2::new(angle.cos(), angle.sin());
                painter.line_segment([c + dir * inner, c + dir * outer], stroke);
            }
        }
        Icon::Check => {
            line(
                painter,
                rect,
                &[(0.22, 0.52), (0.42, 0.72), (0.78, 0.28)],
                stroke,
            );
        }
        Icon::Circle => {
            painter.circle_stroke(p(rect, 0.5, 0.5), side * 0.28, stroke);
        }
        Icon::Alert => {
            let pts = vec![
                p(rect, 0.5, 0.14),
                p(rect, 0.88, 0.84),
                p(rect, 0.12, 0.84),
                p(rect, 0.5, 0.14),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            line(painter, rect, &[(0.5, 0.38), (0.5, 0.6)], stroke);
            painter.circle_filled(p(rect, 0.5, 0.72), side * 0.045, color);
        }
        Icon::Upload => {
            line(painter, rect, &[(0.5, 0.82), (0.5, 0.22)], stroke);
            line(
                painter,
                rect,
                &[(0.3, 0.42), (0.5, 0.22), (0.7, 0.42)],
                stroke,
            );
        }
        Icon::Photo => {
            painter.rect_stroke(
                Rect::from_min_max(p(rect, 0.14, 0.2), p(rect, 0.86, 0.8)),
                3.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(
                painter,
                rect,
                &[
                    (0.2, 0.72),
                    (0.42, 0.46),
                    (0.58, 0.64),
                    (0.68, 0.54),
                    (0.8, 0.72),
                ],
                stroke,
            );
            painter.circle_filled(p(rect, 0.68, 0.34), side * 0.05, color);
        }
        Icon::Video => {
            painter.rect_stroke(
                Rect::from_min_max(p(rect, 0.12, 0.24), p(rect, 0.68, 0.76)),
                3.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            poly_fill(
                painter,
                rect,
                &[(0.72, 0.42), (0.9, 0.32), (0.9, 0.68), (0.72, 0.58)],
                color,
            );
        }
        Icon::All => {
            for (x, y) in [(0.2, 0.2), (0.58, 0.2), (0.2, 0.58), (0.58, 0.58)] {
                painter.circle_filled(p(rect, x + 0.11, y + 0.11), side * 0.09, color);
            }
        }
        Icon::Info => {
            painter.circle_stroke(p(rect, 0.5, 0.5), side * 0.33, stroke);
            line(painter, rect, &[(0.5, 0.46), (0.5, 0.68)], stroke);
            painter.circle_filled(p(rect, 0.5, 0.32), side * 0.045, color);
        }
    }
}

fn paint_cloud(painter: &Painter, rect: Rect, color: Color32, state: Option<bool>) {
    let side = rect.width();
    painter.circle_filled(p(rect, 0.36, 0.55), side * 0.16, color);
    painter.circle_filled(p(rect, 0.55, 0.46), side * 0.2, color);
    painter.circle_filled(p(rect, 0.72, 0.58), side * 0.13, color);
    painter.rect_filled(
        Rect::from_min_max(p(rect, 0.22, 0.55), p(rect, 0.82, 0.76)),
        4.0,
        color,
    );
    match state {
        Some(true) => {
            let stroke = Stroke::new(side * 0.09, CUTOUT);
            line(
                painter,
                rect,
                &[(0.34, 0.6), (0.46, 0.72), (0.68, 0.46)],
                stroke,
            );
        }
        Some(false) => {
            let stroke = Stroke::new(side * 0.09, CUTOUT);
            line(painter, rect, &[(0.26, 0.28), (0.76, 0.82)], stroke);
        }
        None => {}
    }
}

fn p(rect: Rect, x: f32, y: f32) -> Pos2 {
    pos2(
        rect.left() + rect.width() * x,
        rect.top() + rect.height() * y,
    )
}

fn line(painter: &Painter, rect: Rect, pts: &[(f32, f32)], stroke: Stroke) {
    let points: Vec<Pos2> = pts.iter().map(|&(x, y)| p(rect, x, y)).collect();
    painter.add(egui::Shape::line(points, stroke));
}

fn poly_fill(painter: &Painter, rect: Rect, pts: &[(f32, f32)], color: Color32) {
    let points: Vec<Pos2> = pts.iter().map(|&(x, y)| p(rect, x, y)).collect();
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

fn arc_points(center: Pos2, radius: f32, start: f32, end: f32) -> Vec<Pos2> {
    let steps = 12;
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let angle = start + (end - start) * t;
            pos2(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            )
        })
        .collect()
}
