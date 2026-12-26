//! Live progress and controls, visible on every page.

use egui::{Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as icon;

use super::theme::{Palette, semibold};
use super::widgets;
use crate::app::Action;
use crate::format;
use crate::monitor::Sample;
use crate::scan::mode::ScanMode;
use crate::scan::{Progress, State};

pub struct Input<'a> {
    pub progress: &'a Progress,
    pub locations: &'a [String],
    pub mode: ScanMode,
    pub usage: Sample,
    pub cpu_history: &'a [f32],
    pub has_tray: bool,
}

pub fn show(ui: &mut Ui, input: &Input<'_>, actions: &mut Vec<Action>) {
    if input.progress.state.is_active() {
        active(ui, input, actions);
    } else {
        ended(ui, input, actions);
    }
}

fn active(ui: &mut Ui, input: &Input<'_>, actions: &mut Vec<Action>) {
    let palette = Palette::of(ui);
    let progress = input.progress;
    let title = match progress.state {
        State::Paused => "Paused",
        State::Finishing => "Finishing",
        _ => "Scanning",
    };

    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(semibold(16.0)).color(palette.text));
        if let Some(fraction) = progress.fraction {
            let percent = RichText::new(format!("{:.0}%", fraction * 100.0));
            ui.label(percent.font(semibold(16.0)).color(palette.accent));
        }
        widgets::align_right(ui, |ui| {
            let controllable = progress.state != State::Finishing;
            if input.has_tray
                && widgets::icon_button(ui, true, icon::TRAY, "Continue in the background")
                    .clicked()
            {
                actions.push(Action::HideToTray);
            }
            if widgets::icon_button(ui, controllable, icon::X, "Cancel scan").clicked() {
                actions.push(Action::CancelScan);
            }
            let (glyph, name) = if progress.state == State::Paused {
                (icon::PLAY, "Resume scan")
            } else {
                (icon::PAUSE, "Pause scan")
            };
            if widgets::icon_button(ui, controllable, glyph, name).clicked() {
                actions.push(Action::TogglePause);
            }
            mode_picker(ui, input.mode, actions);
            let path = RichText::new(&progress.current).size(12.5).color(palette.muted);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                widgets::truncated(ui, path);
            });
        });
    });

    progress_line(ui, progress);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 22.0;
        widgets::stat(ui, "Elapsed", &format::duration(progress.elapsed));
        let remaining = match (progress.state, progress.remaining, progress.fraction) {
            (State::Paused, ..) => "Paused".to_owned(),
            (_, Some(remaining), _) => format::remaining(remaining),
            (_, None, Some(_)) => "Estimating".to_owned(),
            (_, None, None) => "Unknown".to_owned(),
        };
        widgets::stat(ui, "Remaining", &remaining);
        widgets::stat(ui, "Files", &format::count(progress.files));
        widgets::stat(ui, "Folders", &format::count(progress.folders));
        widgets::stat(ui, "Found on disk", &format::bytes(progress.disk));
        widgets::align_right(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            widgets::stat(ui, "I/O", &format!("{}/s", format::bytes(input.usage.io)));
            widgets::stat(ui, "Memory", &format::bytes(input.usage.memory));
            widgets::stat(ui, "CPU", &format!("{:.1}%", input.usage.cpu));
            sparkline(ui, input.cpu_history, palette.accent);
        });
    })
    .response
    .on_hover_text(format!(
        "Folders being read: {}\nFolders waiting: {}",
        format::count(progress.busy_workers as u64),
        format::count(progress.queued as u64),
    ));
}

pub fn mode_picker(ui: &mut Ui, current: ScanMode, actions: &mut Vec<Action>) {
    let mut mode = current;
    let options = ScanMode::ALL.map(|m| (m, m.label(), m.description()));
    if widgets::segmented(ui, &mut mode, &options) {
        actions.push(Action::SetMode(mode));
    }
}

fn progress_line(ui: &mut Ui, progress: &Progress) {
    let palette = Palette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let color = if progress.state == State::Paused { palette.faint } else { palette.accent };
    match progress.fraction {
        Some(fraction) => {
            let id = ui.scope_id().with("progress");
            let shown = ui.ctx().animate_value_with_time(id, fraction, 0.4);
            widgets::paint_meter(ui, rect, shown, palette.raised, color);
        }
        None => {
            // No total to compare with: a travelling segment shows activity
            // without suggesting how much is left.
            widgets::paint_meter(ui, rect, 0.0, palette.raised, color);
            let width = rect.width() * 0.18;
            let phase = if progress.state == State::Paused {
                0.0
            } else {
                (progress.elapsed.as_secs_f32() * 0.35).fract()
            };
            let left = rect.left() - width + (rect.width() + width) * phase;
            let segment = Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()));
            ui.painter_at(rect).rect_filled(segment, 3.0, color);
        }
    }
}

/// CPU over the last minute, scaled to its own peak.
fn sparkline(ui: &mut Ui, values: &[f32], color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(72.0, 26.0), Sense::hover());
    if values.len() < 2 {
        return;
    }
    let peak = values.iter().copied().fold(5.0_f32, f32::max);
    let step = rect.width() / (values.len() - 1) as f32;
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let height = value / peak * (rect.height() - 2.0);
            pos2(rect.left() + index as f32 * step, rect.bottom() - 1.0 - height)
        })
        .collect();
    ui.painter().add(Shape::line(points, Stroke::new(1.5, color)));
}

fn ended(ui: &mut Ui, input: &Input<'_>, actions: &mut Vec<Action>) {
    let palette = Palette::of(ui);
    let progress = input.progress;
    let (glyph, color, title) = match progress.state {
        State::Cancelled => (icon::WARNING, palette.warning, "Scan cancelled, results are partial"),
        _ => (icon::CHECK_CIRCLE, palette.good, "Scan complete"),
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).size(18.0).color(color));
        ui.label(RichText::new(title).font(semibold(14.0)).color(palette.text));
        widgets::align_right(ui, |ui| {
            if ui.button((icon::ARROWS_CLOCKWISE, "Scan again")).clicked() {
                actions.push(Action::StartScan(input.locations.to_vec()));
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let text = format!(
                    "{} in {}  ·  {}  ·  {} on disk",
                    input.locations.join(", "),
                    format::duration(progress.elapsed),
                    format::counted(progress.files, "file"),
                    format::bytes(progress.disk),
                );
                widgets::truncated(ui, RichText::new(text).color(palette.muted));
            });
        });
    });
}
