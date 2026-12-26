//! What grew and what shrank since an earlier scan.

use std::path::PathBuf;
use std::sync::Arc;

use egui::{Align, ComboBox, Layout, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;

use super::item_table::path_menu;
use super::theme::{Palette, semibold};
use super::widgets;
use crate::app::{Action, View};
use crate::format;
use crate::model::diff::{ChangeKind, DiffReport, compare};
use crate::model::tree::Metric;
use crate::store::snapshot::{self, SavedScan};
use crate::task::Task;

type Key = (u64, PathBuf, Metric);

#[derive(Default)]
pub struct Changes {
    /// The earlier scan picked by the user, if any.
    chosen: Option<PathBuf>,
    key: Option<Key>,
    task: Task<Result<DiffReport, String>>,
    report: Option<Result<DiffReport, String>>,
}

impl Changes {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: View<'_>,
        history: &[SavedScan],
        actions: &mut Vec<Action>,
    ) {
        widgets::page_title(ui, "Changes", "Where space went between two scans.");
        let Some(finished_at) = view.dataset.finished_at else {
            widgets::empty_state(
                ui,
                icon::GIT_DIFF,
                "Available after a complete scan",
                "Comparing a partial scan would show missing folders as deleted.",
            );
            return;
        };
        let earlier: Vec<&SavedScan> = history
            .iter()
            .filter(|scan| {
                scan.summary.finished_at < finished_at
                    && scan.summary.shares_location(&view.dataset.locations)
            })
            .collect();
        let Some(baseline) = earlier
            .iter()
            .find(|scan| Some(&scan.file) == self.chosen.as_ref())
            .or(earlier.first())
            .copied()
        else {
            widgets::empty_state(
                ui,
                icon::GIT_DIFF,
                "No earlier scan to compare with",
                "Scan the same location again later to see what changed.",
            );
            return;
        };
        self.refresh(ui, view, baseline);

        ui.horizontal(|ui| {
            widgets::muted(ui, "Compare with");
            ComboBox::from_id_salt("changes-baseline")
                .selected_text(describe(baseline))
                .width(280.0)
                .show_ui(ui, |ui| {
                    for scan in &earlier {
                        let selected = scan.file == baseline.file;
                        if ui.selectable_label(selected, describe(scan)).clicked() {
                            self.chosen = Some(scan.file.clone());
                        }
                    }
                });
            if self.task.is_running() {
                ui.spinner();
            }
        });

        match &self.report {
            None => widgets::empty_state(ui, icon::GIT_DIFF, "Comparing", ""),
            Some(Err(error)) => {
                widgets::empty_state(ui, icon::WARNING, "Could not compare", error);
            }
            Some(Ok(report)) => show_report(ui, view, report, actions),
        }
    }

    fn refresh(&mut self, ui: &Ui, view: View<'_>, baseline: &SavedScan) {
        let key: Key = (view.dataset.id, baseline.file.clone(), view.metric);
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.report = None;
            let (saved, metric) = (baseline.clone(), view.metric);
            let tree = Arc::clone(&view.dataset.tree);
            self.task.start(ui.ctx(), move |cancel| {
                let old = match snapshot::load(&saved) {
                    Ok((old, _)) => old,
                    Err(error) => return Some(Err(error.to_string())),
                };
                let new = tree.read();
                compare(&old, &new, metric, cancel).map(Ok)
            });
        }
        if let Some(report) = self.task.poll() {
            self.report = Some(report);
        }
    }
}

fn describe(scan: &SavedScan) -> String {
    let when = scan.summary.finished_at;
    format!("{} ({})", format::date_time(when), format::ago(when))
}

fn show_report(ui: &mut Ui, view: View<'_>, report: &DiffReport, actions: &mut Vec<Action>) {
    let palette = Palette::of(ui);
    let net = report.gained as i64 - report.freed as i64;
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 36.0;
            widgets::stat(ui, "Net change", &format::signed_bytes(net));
            widgets::stat(ui, "Added", &format::signed_bytes(report.gained as i64));
            widgets::stat(ui, "Freed", &format::signed_bytes(-(report.freed as i64)));
            widgets::stat(ui, "Compared", &report.compared.join(", "));
        });
    });
    ui.add_space(4.0);
    if report.changes.is_empty() {
        let detail = "Nothing changed by more than 1 MB in any folder.";
        widgets::empty_state(ui, icon::CHECK_CIRCLE, "No notable changes", detail);
        return;
    }

    TableBuilder::new(ui)
        .id_salt("changes")
        .striped(false)
        .auto_shrink(false)
        .sense(Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(130.0))
        .column(Column::remainder().at_least(200.0).clip(true))
        .column(Column::exact(100.0))
        .column(Column::exact(190.0))
        .body(|body| {
            body.rows(34.0, report.changes.len(), |mut row| {
                let change = &report.changes[row.index()];
                let grew = change.delta() >= 0;
                let (glyph, label) = match change.kind {
                    ChangeKind::Added => (icon::PLUS, "New"),
                    ChangeKind::Removed => (icon::MINUS, "Gone"),
                    ChangeKind::Resized if grew => (icon::CARET_UP, "Grew"),
                    ChangeKind::Resized => (icon::CARET_DOWN, "Shrank"),
                    ChangeKind::Scattered => (icon::FILES, "Small files"),
                };
                row.col(|ui| {
                    let color = if grew { palette.accent } else { palette.muted };
                    ui.label(RichText::new(glyph).size(15.0).color(color));
                    widgets::muted(ui, label);
                });
                row.col(|ui| {
                    let glyph = if change.is_dir { icon::FOLDER } else { icon::FILE };
                    ui.label(RichText::new(glyph).size(16.0).color(palette.muted));
                    let path = RichText::new(&change.path).color(palette.text);
                    widgets::truncated(ui, path);
                });
                row.col(|ui| {
                    widgets::align_right(ui, |ui| {
                        let delta = RichText::new(format::signed_bytes(change.delta()));
                        ui.label(delta.font(semibold(13.5)).color(palette.text));
                    });
                });
                row.col(|ui| {
                    widgets::align_right(ui, |ui| {
                        let before = format::bytes(change.before);
                        let after = format::bytes(change.after);
                        widgets::muted(ui, format!("{before} → {after}"));
                    });
                });
                let response = row.response();
                let Some(node) = change.node else {
                    response.on_hover_text("No longer exists");
                    return;
                };
                if response.double_clicked() {
                    actions.push(if change.is_dir {
                        Action::OpenFolder(node)
                    } else {
                        Action::Locate(node)
                    });
                }
                response.context_menu(|ui| {
                    if ui.button((icon::TREE_STRUCTURE, "Show in Explorer")).clicked() {
                        actions.push(Action::Locate(node));
                        ui.close();
                    }
                    path_menu(ui, || view.dataset.tree.read().path(node), actions);
                });
            });
        });
}
