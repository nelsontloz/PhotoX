//! Shared palette and small styled widgets for the egui client. Mirrors the
//! Material dark scheme the Flutter app and the gallery design use.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Response, RichText, Sense, Stroke, Ui,
    Vec2, pos2, vec2,
};

use super::icons::{Icon, paint as paint_icon};

pub const SURFACE: Color32 = Color32::from_rgb(0x10, 0x13, 0x1b);
pub const SURFACE_DIM: Color32 = Color32::from_rgb(0x10, 0x13, 0x1b);
pub const SURFACE_LOWEST: Color32 = Color32::from_rgb(0x0b, 0x0e, 0x15);
pub const SURFACE_LOW: Color32 = Color32::from_rgb(0x19, 0x1b, 0x23);
pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(0x1d, 0x1f, 0x27);
pub const SURFACE_HIGH: Color32 = Color32::from_rgb(0x27, 0x2a, 0x32);
pub const SURFACE_HIGHEST: Color32 = Color32::from_rgb(0x32, 0x35, 0x3d);
pub const CARD: Color32 = Color32::from_rgb(0x1c, 0x24, 0x2e);
pub const BACKGROUND_DARK: Color32 = Color32::from_rgb(0x10, 0x18, 0x22);
pub const BORDER: Color32 = Color32::from_rgb(0x28, 0x2f, 0x39);
pub const OUTLINE: Color32 = Color32::from_rgb(0x8c, 0x90, 0xa0);
pub const OUTLINE_VARIANT: Color32 = Color32::from_rgb(0x42, 0x47, 0x54);
pub const ON_SURFACE: Color32 = Color32::from_rgb(0xe1, 0xe2, 0xed);
pub const ON_SURFACE_VARIANT: Color32 = Color32::from_rgb(0xc2, 0xc6, 0xd7);
pub const PRIMARY: Color32 = Color32::from_rgb(0xaf, 0xc6, 0xff);
pub const ON_PRIMARY: Color32 = Color32::from_rgb(0x00, 0x2d, 0x6d);
pub const PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0x13, 0x6d, 0xec);
pub const ON_PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0xfb, 0xf9, 0xff);
pub const TERTIARY: Color32 = Color32::from_rgb(0xff, 0xb6, 0x95);
pub const TERTIARY_CONTAINER: Color32 = Color32::from_rgb(0xc4, 0x4e, 0x00);
pub const STATUS_ERROR: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
pub const ERROR: Color32 = Color32::from_rgb(0xff, 0xb4, 0xab);
pub const VIEWER_BG: Color32 = Color32::from_rgb(0x08, 0x0a, 0x0f);

pub const NAV_HEIGHT: f32 = 64.0;

pub fn install(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE_LOW;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.extreme_bg_color = SURFACE_LOWEST;
    visuals.text_edit_bg_color = Some(SURFACE_LOW);
    visuals.faint_bg_color = SURFACE_LOW;
    visuals.hyperlink_color = PRIMARY;
    visuals.warn_fg_color = TERTIARY;
    visuals.error_fg_color = ERROR;
    visuals.override_text_color = Some(ON_SURFACE);
    visuals.selection.bg_fill = PRIMARY_CONTAINER;
    visuals.selection.stroke = Stroke::new(1.0, ON_PRIMARY_CONTAINER);

    visuals.widgets.noninteractive.bg_fill = SURFACE_LOW;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE_LOW;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, ON_SURFACE_VARIANT);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, ON_SURFACE);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);

    visuals.widgets.hovered.bg_fill = SURFACE_HIGH;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HIGH;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, ON_SURFACE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);

    visuals.widgets.active.bg_fill = SURFACE_HIGHEST;
    visuals.widgets.active.weak_bg_fill = SURFACE_HIGHEST;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, PRIMARY);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, ON_SURFACE);
    visuals.widgets.active.corner_radius = CornerRadius::same(10);

    visuals.widgets.open = visuals.widgets.active;

    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 8.0);
        style.spacing.window_margin = Margin::same(12);
    });
}

pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

pub fn format_count(n: usize) -> String {
    let raw = n.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (i, ch) in raw.chars().enumerate() {
        if i > 0 && (raw.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> Response {
    let (bg, fg) = if active {
        (PRIMARY_CONTAINER, ON_PRIMARY_CONTAINER)
    } else {
        (CARD, ON_SURFACE_VARIANT)
    };
    icon_button_colored(ui, icon, label, bg, fg)
}

pub fn icon_button_colored(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    bg: Color32,
    fg: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
    let bg = if response.hovered() && bg == CARD {
        SURFACE_HIGH
    } else {
        bg
    };
    let fg = if response.hovered() && fg == ON_SURFACE_VARIANT {
        ON_SURFACE
    } else {
        fg
    };
    ui.painter().rect_filled(rect, 10.0, bg);
    paint_icon(ui.painter(), rect.shrink(9.0), icon, fg, 1.8);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

pub fn icon_button_plain(ui: &mut Ui, icon: Icon, label: &str, fg: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
    let bg = if response.hovered() {
        SURFACE_HIGH
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 10.0, bg);
    paint_icon(ui.painter(), rect.shrink(9.0), icon, fg, 1.8);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

pub fn filter_chip(ui: &mut Ui, label: &str, icon: Icon, selected: bool) -> Response {
    let font = FontId::proportional(12.0);
    let text_color = if selected {
        ON_PRIMARY_CONTAINER
    } else {
        ON_SURFACE_VARIANT
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    let pad_x = 12.0;
    let icon_size = 14.0;
    let gap = 6.0;
    let width = pad_x * 2.0 + icon_size + gap + galley.size().x;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let bg = if selected {
        PRIMARY_CONTAINER
    } else if response.hovered() {
        SURFACE_HIGH
    } else {
        CARD
    };
    let fg = if selected {
        ON_PRIMARY_CONTAINER
    } else {
        ON_SURFACE_VARIANT
    };
    ui.painter().rect_filled(rect, 16.0, bg);
    let icon_rect = egui::Rect::from_center_size(
        pos2(rect.left() + pad_x + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    paint_icon(ui.painter(), icon_rect, icon, fg, 1.5);
    let text_pos = pos2(
        rect.left() + pad_x + icon_size + gap,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(text_pos, galley, fg);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

pub fn primary_button(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .color(ON_PRIMARY_CONTAINER)
                .strong()
                .size(13.0),
        )
        .fill(PRIMARY_CONTAINER)
        .stroke(Stroke::NONE)
        .corner_radius(12.0)
        .min_size(vec2(0.0, 36.0)),
    )
}

pub fn primary_button_full(ui: &mut Ui, label: &str) -> Response {
    ui.add_sized(
        [ui.available_width(), 44.0],
        egui::Button::new(
            RichText::new(label)
                .color(ON_PRIMARY_CONTAINER)
                .strong()
                .size(14.0),
        )
        .fill(PRIMARY_CONTAINER)
        .stroke(Stroke::NONE)
        .corner_radius(12.0),
    )
}

pub fn secondary_button(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(ON_SURFACE).size(13.0))
            .fill(CARD)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(12.0)
            .min_size(vec2(0.0, 36.0)),
    )
}

pub fn link_button(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(PRIMARY).strong().size(12.0))
            .frame(false)
            .min_size(vec2(0.0, 28.0)),
    )
}

pub fn card<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(SURFACE_LOW)
        .corner_radius(14.0)
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0, BORDER))
        .show(ui, add_contents)
}

pub fn section_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(11.0)
            .strong()
            .color(ON_SURFACE_VARIANT),
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerTone {
    Info,
    Warning,
    Danger,
}

pub fn banner(
    ui: &mut Ui,
    tone: BannerTone,
    icon: Icon,
    title: &str,
    message: &str,
    action: Option<&str>,
) -> bool {
    let (bg, accent) = match tone {
        BannerTone::Info => (Color32::from_rgb(0x18, 0x25, 0x3a), PRIMARY),
        BannerTone::Warning => (Color32::from_rgb(0x2a, 0x24, 0x16), TERTIARY),
        BannerTone::Danger => (Color32::from_rgb(0x35, 0x1a, 0x1d), ERROR),
    };
    let mut clicked = false;
    egui::Frame::new()
        .fill(bg)
        .corner_radius(12.0)
        .inner_margin(Margin::same(10))
        .stroke(Stroke::new(1.0, with_alpha(accent, 50)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, icon, accent, 1.7);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(title).size(13.0).strong().color(ON_SURFACE));
                    ui.label(RichText::new(message).size(11.5).color(ON_SURFACE_VARIANT));
                    if let Some(action) = action
                        && link_button(ui, action).clicked()
                    {
                        clicked = true;
                    }
                });
            });
        });
    clicked
}

pub fn draw_text(
    painter: &egui::Painter,
    pos: egui::Pos2,
    align: Align2,
    text: &str,
    size: f32,
    color: Color32,
) {
    painter.text(pos, align, text, FontId::proportional(size), color);
}
