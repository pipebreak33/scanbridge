//! Colours, style and small drawing helpers shared by the window and the dialogs.

use crate::imaging::Region;
use egui::{Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2};

pub const ACCENT: Color32 = Color32::from_rgb(0x1E, 0x78, 0xD2);
pub const PANEL_BG: Color32 = Color32::from_rgb(0xF3, 0xF5, 0xF8);
pub const BORDER: Color32 = Color32::from_rgb(0xDD, 0xE2, 0xE8);
pub const MUTED: Color32 = Color32::from_rgb(0x6B, 0x72, 0x80);
pub const INK: Color32 = Color32::from_rgb(0x1F, 0x29, 0x37);
pub const STAGE_BG: Color32 = Color32::from_rgb(0xE6, 0xE9, 0xEE);
pub const GOOD: Color32 = Color32::from_rgb(0x1F, 0x8A, 0x4C);
pub const BAD: Color32 = Color32::from_rgb(0xC0, 0x39, 0x2B);

pub fn apply_style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::light());
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    style.spacing.button_padding = Vec2::new(12.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.slider_width = 104.0;
    style.visuals.selection.bg_fill = ACCENT;
    style.visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    style.visuals.hyperlink_color = ACCENT;
    style.visuals.window_fill = Color32::WHITE;
    style.visuals.panel_fill = PANEL_BG;
    style.visuals.window_corner_radius = CornerRadius::same(10);
    for w in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(5);
    }
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xEC, 0xEF, 0xF3);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xE1, 0xEA, 0xF5);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    style.visuals.extreme_bg_color = Color32::WHITE;
    for (_, font) in style.text_styles.iter_mut() {
        font.size += 1.0;
    }
    ctx.set_global_style(style);
}

pub fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).strong().size(15.0).color(INK));
}

pub fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(8)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width() - 4.0);
            add(ui)
        });
}

pub fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([10.0, 8.0]).show(ui, add);
}

pub fn combo(ui: &mut egui::Ui, id: &str, value: &mut usize, items: &[String]) {
    egui::ComboBox::from_id_salt(id)
        .width(160.0)
        .selected_text(items.get(*value).cloned().unwrap_or_default())
        .show_ui(ui, |ui| {
            for (i, s) in items.iter().enumerate() {
                ui.selectable_value(value, i, s);
            }
        });
}

pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(Color32::WHITE).strong()).fill(ACCENT)
}

pub fn danger_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(Color32::WHITE).strong()).fill(BAD)
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>())
    }
}

/// A settings toggle switch.
pub fn toggle_row(ui: &mut egui::Ui, label: &str, on: &mut bool) {
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(40.0, 20.0), Sense::click());
        if resp.clicked() {
            *on = !*on;
        }
        let t = ui.ctx().animate_bool(resp.id, *on);
        let bg = if *on { ACCENT } else { Color32::from_rgb(0xC4, 0xCA, 0xD3) };
        let bg = if ui.is_enabled() { bg } else { bg.gamma_multiply(0.5) };
        ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
        let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
        ui.painter().circle_filled(Pos2::new(x, rect.center().y), 7.0, Color32::WHITE);
        if ui.add(egui::Label::new(label).sense(Sense::click())).clicked() {
            *on = !*on;
        }
    });
}

/// A small flatbed-scanner drawing used as the app's mark.
pub fn scanner_glyph(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((size * 0.22) as u8), ACCENT);
    let s = size / 24.0;
    let stroke = Stroke::new((1.6 * s).max(1.2), Color32::WHITE);
    let body = Rect::from_min_max(rect.min + Vec2::new(4.5 * s, 13.0 * s), rect.min + Vec2::new(19.5 * s, 19.0 * s));
    p.rect_stroke(body, CornerRadius::same((2.0 * s) as u8), stroke, egui::StrokeKind::Middle);
    p.line_segment([rect.min + Vec2::new(6.0 * s, 13.0 * s), rect.min + Vec2::new(8.0 * s, 5.0 * s)], stroke);
    p.line_segment([rect.min + Vec2::new(8.0 * s, 5.0 * s), rect.min + Vec2::new(16.0 * s, 5.0 * s)], stroke);
    p.line_segment([rect.min + Vec2::new(16.0 * s, 5.0 * s), rect.min + Vec2::new(18.0 * s, 13.0 * s)], stroke);
    p.circle_filled(rect.min + Vec2::new(15.5 * s, 16.5 * s), 0.9 * s, Color32::WHITE);
    p.circle_filled(rect.min + Vec2::new(17.5 * s, 16.5 * s), 0.9 * s, Color32::WHITE);
}

/// The empty preview area: an outlined scanner and a hint.
pub fn empty_stage(painter: &egui::Painter, stage: Rect, hint: &str, busy: Option<&str>) {
    let grey = Color32::from_rgb(0xA9, 0xB1, 0xBD);
    let c = stage.center();
    let body = Rect::from_center_size(c + Vec2::new(0.0, -10.0), Vec2::new(150.0, 70.0));
    painter.rect_stroke(body, CornerRadius::same(10), Stroke::new(3.0, grey), egui::StrokeKind::Middle);
    let lid = Rect::from_min_max(body.min + Vec2::new(10.0, -54.0), Pos2::new(body.max.x - 10.0, body.min.y - 8.0));
    painter.rect_stroke(lid, CornerRadius::same(6), Stroke::new(3.0, grey), egui::StrokeKind::Middle);
    painter.line_segment(
        [Pos2::new(body.min.x + 20.0, body.min.y + 22.0), Pos2::new(body.max.x - 20.0, body.min.y + 22.0)],
        Stroke::new(3.0, grey),
    );
    painter.circle_filled(Pos2::new(body.max.x - 28.0, body.max.y - 18.0), 4.0, grey);
    painter.circle_filled(Pos2::new(body.max.x - 44.0, body.max.y - 18.0), 4.0, grey);
    painter.text(c + Vec2::new(0.0, 60.0), egui::Align2::CENTER_CENTER, hint, egui::FontId::proportional(15.0), MUTED);
    if let Some(text) = busy {
        painter.text(c + Vec2::new(0.0, 84.0), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), ACCENT);
    }
}

/// Shades everything outside the chosen region and labels its size.
pub fn draw_region(painter: &egui::Painter, img_rect: Rect, region: Region, page_w_mm: f32, page_h_mm: f32) {
    let r = region.normalized();
    let sel = Rect::from_min_max(
        Pos2::new(img_rect.min.x + r.x0 * img_rect.width(), img_rect.min.y + r.y0 * img_rect.height()),
        Pos2::new(img_rect.min.x + r.x1 * img_rect.width(), img_rect.min.y + r.y1 * img_rect.height()),
    );
    let shade = Color32::from_black_alpha(90);
    painter.rect_filled(Rect::from_min_max(img_rect.min, Pos2::new(img_rect.max.x, sel.min.y)), 0.0, shade);
    painter.rect_filled(Rect::from_min_max(Pos2::new(img_rect.min.x, sel.max.y), img_rect.max), 0.0, shade);
    painter.rect_filled(Rect::from_min_max(Pos2::new(img_rect.min.x, sel.min.y), Pos2::new(sel.min.x, sel.max.y)), 0.0, shade);
    painter.rect_filled(Rect::from_min_max(Pos2::new(sel.max.x, sel.min.y), Pos2::new(img_rect.max.x, sel.max.y)), 0.0, shade);
    painter.rect_stroke(sel, 0.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Middle);
    for c in [sel.left_top(), sel.right_top(), sel.left_bottom(), sel.right_bottom()] {
        painter.rect_filled(Rect::from_center_size(c, Vec2::splat(8.0)), 1.0, ACCENT);
    }
    painter.text(
        sel.left_top() + Vec2::new(0.0, -6.0),
        egui::Align2::LEFT_BOTTOM,
        format!("{:.0} x {:.0} mm", (r.x1 - r.x0) * page_w_mm, (r.y1 - r.y0) * page_h_mm),
        egui::FontId::proportional(12.0),
        ACCENT,
    );
}
