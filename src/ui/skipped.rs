//! Folders that could not be read, and why.

use egui::{Align, Layout, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;

use super::theme::Palette;
use super::widgets;
use crate::app::{Action, View};
use crate::format;

pub fn show(ui: &mut Ui, view: View<'_>, elevated: bool, actions: &mut Vec<Action>) {
    let palette = Palette::of(ui);
    let dataset = view.dataset;
    widgets::page_title(ui, "Skipped", "Folders that could not be read. Their size is unknown.");
    if dataset.issue_count == 0 {
        widgets::empty_state(ui, icon::CHECK_CIRCLE, "Nothing was skipped", "");
        return;
    }
    ui.horizontal(|ui| {
        let count = format::counted(dataset.issue_count, "folder");
        ui.label(RichText::new(count).color(palette.text));
        if !elevated {
            widgets::muted(ui, "Administrator rights make most of these readable.");
            if ui.button("Restart as administrator").clicked() {
                actions.push(Action::RestartElevated);
            }
        }
    });
    if view.live {
        widgets::muted(ui, "Details are listed when the scan ends.");
        return;
    }
    if dataset.issue_count > dataset.issues.len() as u64 {
        let shown = format::count(dataset.issues.len() as u64);
        widgets::muted(ui, format!("Showing the first {shown}."));
    }
    TableBuilder::new(ui)
        .id_salt("skipped")
        .striped(false)
        .auto_shrink(false)
        .sense(Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(240.0).clip(true))
        .column(Column::exact(260.0).clip(true))
        .body(|body| {
            body.rows(30.0, dataset.issues.len(), |mut row| {
                let issue = &dataset.issues[row.index()];
                row.col(|ui| {
                    ui.label(RichText::new(icon::LOCK).color(palette.muted));
                    widgets::truncated(ui, RichText::new(&issue.path).color(palette.text));
                });
                row.col(|ui| {
                    let reason = RichText::new(&issue.reason).color(palette.muted);
                    widgets::truncated(ui, reason);
                });
                row.response().context_menu(|ui| {
                    if ui.button((icon::COPY, "Copy path")).clicked() {
                        actions.push(Action::CopyPath(issue.path.clone()));
                        ui.close();
                    }
                });
            });
        });
}
