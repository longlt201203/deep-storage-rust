//! Shared building blocks.

use egui::{
    Align, Align2, Button, Color32, CursorIcon, Frame, InnerResponse, Label, Layout, Margin, Rect,
    Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, vec2,
};

use super::theme::{Palette, RADIUS, SMALL_RADIUS, regular, semibold};

pub fn card<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let palette = Palette::of(ui);
    Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.line))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(16))
        .show(ui, contents)
}

pub fn page_title(ui: &mut Ui, title: &str, detail: &str) {
    let palette = Palette::of(ui);
    ui.label(RichText::new(title).font(semibold(24.0)).color(palette.text));
    if !detail.is_empty() {
        ui.label(RichText::new(detail).color(palette.muted));
    }
    ui.add_space(8.0);
}

pub fn section_title(ui: &mut Ui, title: &str) {
    let palette = Palette::of(ui);
    ui.label(RichText::new(title).font(semibold(15.0)).color(palette.text));
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = Palette::of(ui).muted;
    ui.label(RichText::new(text).color(color))
}

/// Single line, cut with an ellipsis, full text on hover.
pub fn truncated(ui: &mut Ui, text: RichText) -> Response {
    ui.add(Label::new(text).truncate())
}

pub fn primary_button(ui: &mut Ui, enabled: bool, text: &str) -> Response {
    let palette = Palette::of(ui);
    let text = RichText::new(text).font(semibold(14.0)).color(palette.on_accent);
    let button = Button::new(text)
        .fill(palette.accent)
        .stroke(Stroke::NONE)
        .corner_radius(SMALL_RADIUS)
        .min_size(vec2(0.0, 34.0));
    ui.add_enabled(enabled, button).on_hover_cursor(CursorIcon::PointingHand)
}

/// A square button with only an icon. `name` is its tooltip and spoken name.
pub fn icon_button(ui: &mut Ui, enabled: bool, icon: &str, name: &str) -> Response {
    let button = Button::new(RichText::new(icon).size(16.0)).min_size(Vec2::splat(30.0));
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    response.on_hover_text(name).on_disabled_hover_text(name)
}

/// Mutually exclusive options in one strip. Returns true when changed.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str, &str)],
) -> bool {
    let palette = Palette::of(ui);
    let mut changed = false;
    Frame::new()
        .fill(palette.raised)
        .corner_radius(SMALL_RADIUS)
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Inside a right-aligned row, widgets are placed from the right.
            let reversed = ui.layout().prefer_right_to_left();
            ui.horizontal(|ui| {
                for index in 0..options.len() {
                    let index = if reversed { options.len() - 1 - index } else { index };
                    let (value, label, hint) = options[index];
                    let selected = *current == value;
                    let (fill, color) = if selected {
                        (palette.accent_soft, palette.accent)
                    } else {
                        (Color32::TRANSPARENT, palette.muted)
                    };
                    let button = Button::new(RichText::new(label).color(color))
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(SMALL_RADIUS)
                        .min_size(vec2(0.0, 26.0));
                    let mut response = ui.add(button);
                    response.widget_info(|| {
                        WidgetInfo::selected(Role::RadioButton, true, selected, label)
                    });
                    if !hint.is_empty() {
                        response = response.on_hover_text(hint);
                    }
                    if response.clicked() && !selected {
                        *current = value;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Entry in the sidebar.
pub fn nav_item(ui: &mut Ui, selected: bool, icon: &str, label: &str, badge: &str) -> Response {
    let palette = Palette::of(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    if ui.is_rect_visible(rect) {
        let highlight = ui.ctx().animate_bool(response.id, response.hovered() || selected);
        let fill = if selected { palette.accent_soft } else { palette.raised };
        let painter = ui.painter();
        painter.rect_filled(rect, SMALL_RADIUS, fill.gamma_multiply(highlight));
        if response.has_focus() {
            let stroke = Stroke::new(1.5, palette.accent);
            painter.rect_stroke(rect, SMALL_RADIUS, stroke, StrokeKind::Inside);
        }
        let color = if selected { palette.accent } else { palette.muted };
        let label_color = if selected { palette.text } else { palette.muted };
        let left = rect.left_center();
        painter.text(left + vec2(12.0, 0.0), Align2::LEFT_CENTER, icon, regular(18.0), color);
        painter.text(
            left + vec2(42.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            if selected { semibold(14.0) } else { regular(14.0) },
            label_color,
        );
        if !badge.is_empty() {
            let right = rect.right_center() - vec2(12.0, 0.0);
            painter.text(right, Align2::RIGHT_CENTER, badge, regular(12.0), palette.faint);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A horizontal meter. The fill grows from the left with a rounded end.
pub fn meter(ui: &mut Ui, size: Vec2, fraction: f32, color: Color32) -> Response {
    let palette = Palette::of(ui);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    paint_meter(ui, rect, fraction, palette.raised, color);
    response
}

pub fn paint_meter(ui: &Ui, rect: Rect, fraction: f32, track: Color32, color: Color32) {
    let radius = (rect.height() / 2.0).min(4.0);
    ui.painter().rect_filled(rect, radius, track);
    let width = rect.width() * fraction.clamp(0.0, 1.0);
    if width > 0.5 {
        let fill = Rect::from_min_size(rect.min, vec2(width, rect.height()));
        ui.painter().rect_filled(fill, radius.min(width / 2.0), color);
    }
}

/// A labelled number. Painted as one block so that it aligns the same way in
/// left- and right-aligned rows.
pub fn stat(ui: &mut Ui, label: &str, value: &str) {
    let palette = Palette::of(ui);
    let label_text =
        ui.painter().layout_no_wrap(label.to_owned(), regular(12.0), palette.muted);
    let value_text =
        ui.painter().layout_no_wrap(value.to_owned(), semibold(16.0), palette.text);
    // The minimum keeps neighbours still while digits change.
    let width = label_text.size().x.max(value_text.size().x).max(56.0);
    let height = label_text.size().y + value_text.size().y + 1.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Label, true, format!("{label}: {value}"))
    });
    let value_at = rect.min + vec2(0.0, label_text.size().y + 1.0);
    ui.painter().galley(rect.min, label_text, palette.muted);
    ui.painter().galley(value_at, value_text, palette.text);
}

/// A small colour key for a legend.
pub fn swatch(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, color);
}

/// Shown in place of content that does not exist yet.
pub fn empty_state(ui: &mut Ui, icon: &str, title: &str, detail: &str) {
    let palette = Palette::of(ui);
    ui.add_space((ui.available_height() * 0.28).max(24.0));
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(icon).size(40.0).color(palette.faint));
        ui.label(RichText::new(title).font(semibold(17.0)).color(palette.text));
        ui.label(RichText::new(detail).color(palette.muted));
    });
}

/// Lays out from the right edge.
pub fn align_right<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::right_to_left(Align::Center), contents).inner
}
