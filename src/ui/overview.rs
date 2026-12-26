//! Choose what to scan and how.

use std::collections::BTreeSet;

use egui::{
    Align2, CursorIcon, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};
use egui_phosphor::regular as icon;

use super::scan_bar::mode_picker;
use super::theme::{Palette, RADIUS, regular, semibold};
use super::widgets;
use crate::app::{Action, Page};
use crate::format;
use crate::platform::volumes::Volume;
use crate::scan::mode::ScanMode;
use crate::store::snapshot::SavedScan;

pub struct Input<'a> {
    pub volumes: &'a [Volume],
    pub loading: bool,
    pub folders: &'a [String],
    pub history: &'a [SavedScan],
    pub scanning: bool,
    pub elevated: bool,
    pub mode: ScanMode,
}

pub fn show(
    ui: &mut Ui,
    input: &Input<'_>,
    chosen: &mut BTreeSet<String>,
    actions: &mut Vec<Action>,
) {
    let palette = Palette::of(ui);
    widgets::page_title(ui, "What is using your space?", "Choose drives or folders to map.");

    ui.horizontal(|ui| {
        widgets::section_title(ui, "Drives");
        if input.loading {
            ui.spinner();
        } else if widgets::icon_button(ui, true, icon::ARROWS_CLOCKWISE, "Refresh drives").clicked()
        {
            actions.push(Action::RefreshVolumes);
        }
    });
    if input.volumes.is_empty() && !input.loading {
        widgets::muted(ui, "No drives could be read.");
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        for volume in input.volumes {
            let selected = chosen.contains(&volume.root);
            if volume_card(ui, volume, selected).clicked() {
                toggle(chosen, &volume.root);
            }
        }
    });

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        widgets::section_title(ui, "Folders");
        if ui.button((icon::FOLDER_PLUS, "Add folders")).clicked() {
            actions.push(Action::PickFolders);
        }
    });
    for folder in input.folders {
        let mut selected = chosen.contains(folder);
        if ui.checkbox(&mut selected, folder.as_str()).changed() {
            toggle(chosen, folder);
        }
    }

    ui.add_space(16.0);
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                widgets::section_title(ui, "Scanning mode");
                widgets::muted(ui, input.mode.description());
            });
            widgets::align_right(ui, |ui| {
                let ready = !chosen.is_empty() && !input.scanning;
                let label = if input.scanning { "Scan in progress" } else { "Start scan" };
                let mut button = widgets::primary_button(ui, ready, label);
                if chosen.is_empty() {
                    button = button.on_disabled_hover_text("Choose at least one location");
                }
                if button.clicked() {
                    actions.push(Action::StartScan(chosen.iter().cloned().collect()));
                }
                mode_picker(ui, input.mode, actions);
            });
        });
    });

    if !input.elevated {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::INFO).size(16.0).color(palette.muted));
            widgets::muted(ui, "Some system folders are only readable by administrators.");
            if ui.button("Restart as administrator").clicked() {
                actions.push(Action::RestartElevated);
            }
        });
    }

    if !input.history.is_empty() {
        ui.add_space(16.0);
        widgets::section_title(ui, "Recent scans");
        for saved in input.history.iter().take(3) {
            ui.horizontal(|ui| {
                if ui.button("Open").clicked() {
                    actions.push(Action::OpenSaved(saved.clone()));
                }
                ui.label(RichText::new(saved.summary.title()).color(palette.text));
                widgets::muted(
                    ui,
                    format!(
                        "{}  ·  {} on disk",
                        format::ago(saved.summary.finished_at),
                        format::bytes(saved.summary.disk),
                    ),
                );
            });
        }
        if input.history.len() > 3 && ui.link("All scans").clicked() {
            actions.push(Action::Go(Page::History));
        }
    }
}

fn toggle(chosen: &mut BTreeSet<String>, location: &str) {
    if !chosen.remove(location) {
        chosen.insert(location.to_owned());
    }
}

fn volume_card(ui: &mut Ui, volume: &Volume, selected: bool) -> Response {
    let palette = Palette::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(300.0, 116.0), Sense::click());
    response.widget_info(|| {
        let label = format!("{}, {} free", volume.title(), format::bytes(volume.free));
        WidgetInfo::selected(Role::CheckBox, true, selected, label)
    });
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool(response.id, response.hovered());
        let border = if selected || response.has_focus() {
            Stroke::new(1.5, palette.accent)
        } else {
            Stroke::new(1.0, palette.line.lerp_to_gamma(palette.faint, hover))
        };
        let painter = ui.painter_at(rect);
        painter.rect(rect, RADIUS, palette.card, border, StrokeKind::Inside);
        let left = rect.left() + 16.0;
        let right = rect.right() - 16.0;
        let glyph = if volume.removable { icon::USB } else { icon::HARD_DRIVE };
        painter.text(
            pos2(left, rect.top() + 26.0),
            Align2::LEFT_CENTER,
            glyph,
            regular(20.0),
            palette.muted,
        );
        painter.with_clip_rect(rect.with_max_x(right - 26.0)).text(
            pos2(left + 30.0, rect.top() + 26.0),
            Align2::LEFT_CENTER,
            volume.title(),
            semibold(14.5),
            palette.text,
        );
        let (mark, mark_color) = if selected {
            (icon::CHECK_CIRCLE, palette.accent)
        } else {
            (icon::PLUS, palette.faint)
        };
        painter.text(
            pos2(right, rect.top() + 26.0),
            Align2::RIGHT_CENTER,
            mark,
            regular(18.0),
            mark_color,
        );

        let meter = Rect::from_min_max(
            pos2(left, rect.top() + 52.0),
            pos2(right, rect.top() + 60.0),
        );
        // A nearly full drive is worth noticing before anything is scanned.
        let fraction = volume.used_fraction();
        let color = if fraction > 0.92 { palette.critical } else { palette.accent };
        widgets::paint_meter(ui, meter, fraction, palette.raised, color);

        painter.text(
            pos2(left, rect.top() + 80.0),
            Align2::LEFT_CENTER,
            format!("{} free of {}", format::bytes(volume.free), format::bytes(volume.total)),
            regular(13.0),
            palette.text,
        );
        painter.text(
            pos2(left, rect.top() + 98.0),
            Align2::LEFT_CENTER,
            format!("{}  ·  {}", volume.file_system, volume.medium),
            regular(12.0),
            palette.faint,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}
