//! Settings.

use egui::{
    Align2, ComboBox, CursorIcon, Rect, Response, RichText, Role, Sense, Slider, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular as icon;

use super::theme::{Palette, RADIUS, regular, semibold};
use super::widgets;
use crate::app::Action;
use crate::platform::privilege::Priority;
use crate::scan::mode::{ScanMode, Tuning, max_threads};
use crate::store::settings::{ColorTheme, Settings, ThemeChoice};

pub fn show(ui: &mut Ui, settings: &mut Settings, elevated: bool, actions: &mut Vec<Action>) {
    widgets::page_title(ui, "Settings", "");

    widgets::card(ui, |ui| {
        widgets::section_title(ui, "Appearance");
        ui.horizontal(|ui| {
            ui.label("Mode");
            widgets::segmented(
                ui,
                &mut settings.theme,
                &[
                    (ThemeChoice::System, "System", ""),
                    (ThemeChoice::Dark, "Dark", ""),
                    (ThemeChoice::Light, "Light", ""),
                ],
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
            for colors in ColorTheme::ALL {
                if theme_card(ui, colors, settings.colors == colors).clicked() {
                    settings.colors = colors;
                }
            }
        });
    });

    ui.add_space(8.0);
    widgets::card(ui, |ui| {
        widgets::section_title(ui, "General");
        ui.checkbox(
            &mut settings.close_to_tray,
            "Keep running in the notification area when the window is closed",
        );
        ui.horizontal(|ui| {
            ui.label("Saved scans to keep per location");
            ui.add(Slider::new(&mut settings.keep_snapshots, 1..=50));
        });
        ui.horizontal(|ui| {
            if elevated {
                widgets::muted(ui, "Running as administrator: protected folders are readable.");
            } else if ui.button("Restart as administrator").clicked() {
                actions.push(Action::RestartElevated);
            }
        });
    });

    ui.add_space(8.0);
    widgets::card(ui, |ui| {
        widgets::section_title(ui, "Scanning modes");
        widgets::muted(ui, "Changes to the mode in use apply to a running scan immediately.");
        ui.add_space(4.0);
        let current = settings.mode;
        let mut current_changed = false;
        for mode in ScanMode::ALL {
            let changed = mode_editor(ui, mode, settings.tuning_mut(mode));
            current_changed |= changed && mode == current;
            ui.add_space(6.0);
        }
        if current_changed {
            actions.push(Action::SetMode(current));
        }
    });
}

/// A miniature of the app in the theme's own colours, for the current mode.
fn theme_card(ui: &mut Ui, colors: ColorTheme, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(148.0, 104.0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(Role::RadioButton, true, selected, colors.label())
    });
    if ui.is_rect_visible(rect) {
        let current = Palette::of(ui);
        let sample = Palette::preview(colors, ui.visuals().dark_mode);
        let painter = ui.painter_at(rect);
        let border = if selected || response.has_focus() {
            Stroke::new(2.0, current.accent)
        } else if response.hovered() {
            Stroke::new(1.0, current.faint)
        } else {
            Stroke::new(1.0, current.line)
        };
        painter.rect_filled(rect, RADIUS, sample.ground);

        // Sidebar with one selected entry.
        let origin = rect.min + vec2(10.0, 10.0);
        let rail = Rect::from_min_size(origin, vec2(34.0, 56.0));
        painter.rect_filled(rail, 3.0, sample.rail);
        for index in 0..4 {
            let at = rail.min + vec2(5.0, 7.0 + index as f32 * 12.0);
            let color = if index == 0 { sample.accent } else { sample.line };
            painter.rect_filled(Rect::from_min_size(at, vec2(24.0, 5.0)), 2.0, color);
        }
        // Content with text, a meter and a button.
        let page = Rect::from_min_max(
            pos2(rail.right() + 6.0, rail.top()),
            pos2(rect.right() - 10.0, rail.bottom()),
        );
        painter.rect(page, 3.0, sample.card, Stroke::new(1.0, sample.line), StrokeKind::Inside);
        let line = |y: f32, width: f32| {
            Rect::from_min_size(page.min + vec2(8.0, y), vec2(width, 5.0))
        };
        painter.rect_filled(line(8.0, 42.0), 2.0, sample.text);
        painter.rect_filled(line(18.0, 60.0), 2.0, sample.muted);
        let meter = line(30.0, page.width() - 16.0);
        widgets::paint_meter(ui, meter, 0.6, sample.raised, sample.accent);
        painter.rect_filled(line(42.0, 26.0).expand2(vec2(0.0, 1.5)), 2.0, sample.accent);

        let label_y = rect.bottom() - 19.0;
        painter.text(
            pos2(rect.left() + 12.0, label_y),
            Align2::LEFT_CENTER,
            colors.label(),
            semibold(13.5),
            sample.text,
        );
        if selected {
            painter.text(
                pos2(rect.right() - 12.0, label_y),
                Align2::RIGHT_CENTER,
                icon::CHECK_CIRCLE,
                regular(17.0),
                sample.accent,
            );
        }
        painter.rect_stroke(rect, RADIUS, border, StrokeKind::Inside);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn mode_editor(ui: &mut Ui, mode: ScanMode, tuning: &mut Tuning) -> bool {
    let palette = Palette::of(ui);
    let before = *tuning;
    ui.push_id(mode.label(), |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(mode.label()).font(semibold(14.0)).color(palette.text));
            widgets::muted(ui, mode.description());
            if *tuning != Tuning::default_for(mode) && ui.link("Reset").clicked() {
                *tuning = Tuning::default_for(mode);
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = 130.0;
            ui.label("Threads");
            ui.add(Slider::new(&mut tuning.threads, 1..=max_threads()));
            ui.add_space(8.0);
            ui.label("Active time");
            ui.add(Slider::new(&mut tuning.duty, 10..=100).suffix("%"));
            ui.add_space(8.0);
            ui.label("Priority");
            ComboBox::from_id_salt("priority")
                .selected_text(tuning.priority.label())
                .width(130.0)
                .show_ui(ui, |ui| {
                    for priority in Priority::ALL {
                        ui.selectable_value(&mut tuning.priority, priority, priority.label());
                    }
                });
        });
    });
    *tuning != before
}
