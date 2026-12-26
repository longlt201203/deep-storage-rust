//! Saved scans, which open without scanning again.

use egui::{RichText, ScrollArea, Ui};
use egui_phosphor::regular as icon;

use super::theme::{Palette, semibold};
use super::widgets;
use crate::app::Action;
use crate::format;
use crate::store::snapshot::SavedScan;

pub fn show(
    ui: &mut Ui,
    history: &[SavedScan],
    loading: bool,
    scanning: bool,
    actions: &mut Vec<Action>,
) {
    let palette = Palette::of(ui);
    let stored: u64 = history.iter().map(|scan| scan.file_size).sum();
    let detail = if history.is_empty() {
        String::new()
    } else {
        format!(
            "{} kept on this computer, using {}.",
            format::counted(history.len() as u64, "scan"),
            format::bytes(stored),
        )
    };
    ui.horizontal(|ui| {
        ui.vertical(|ui| widgets::page_title(ui, "History", &detail));
        if loading {
            ui.spinner();
        }
    });
    if history.is_empty() {
        widgets::empty_state(
            ui,
            icon::CLOCK_COUNTER_CLOCKWISE,
            "No saved scans",
            "Every complete scan is saved here automatically.",
        );
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for saved in history {
            let summary = &saved.summary;
            ui.push_id(&saved.file, |ui| {
                widgets::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((ui.available_width() - 260.0).max(200.0));
                            let title = RichText::new(summary.title()).font(semibold(15.0));
                            widgets::truncated(ui, title.color(palette.text));
                            widgets::muted(
                                ui,
                                format!(
                                    "{} ({})  ·  {} mode, {}{}",
                                    format::date_time(summary.finished_at),
                                    format::ago(summary.finished_at),
                                    summary.mode.label(),
                                    format::duration(summary.duration),
                                    if summary.elevated { ", as administrator" } else { "" },
                                ),
                            );
                            widgets::muted(
                                ui,
                                format!(
                                    "{} on disk  ·  {}  ·  {}",
                                    format::bytes(summary.disk),
                                    format::counted(summary.files, "file"),
                                    format::counted(summary.folders, "folder"),
                                ),
                            );
                        });
                        widgets::align_right(ui, |ui| {
                            let remove = "Remove from history (your files are not affected)";
                            if widgets::icon_button(ui, true, icon::TRASH, remove).clicked() {
                                actions.push(Action::DeleteSaved(saved.clone()));
                            }
                            let again = ui.add_enabled(!scanning, egui::Button::new("Scan again"));
                            if again.clicked() {
                                actions.push(Action::StartScan(summary.locations.clone()));
                            }
                            let open = ui.add_enabled(!scanning, egui::Button::new("Open"));
                            if open.clicked() {
                                actions.push(Action::OpenSaved(saved.clone()));
                            }
                        });
                    });
                });
            });
        }
    });
}
