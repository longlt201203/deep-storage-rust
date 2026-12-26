//! Rankings of files and folders.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{ComboBox, Ui};
use egui_phosphor::regular as icon;

use super::item_table::{ItemTable, Row};
use super::widgets;
use crate::app::{Action, View};
use crate::model::analysis::{Scope, TOP_COUNT, analyze};
use crate::model::category::Category;
use crate::model::tree::{NodeId, ROOT};
use crate::task::Task;

/// How often rankings are renewed while a scan is running.
const LIVE_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Files,
    Folders,
    Direct,
}

struct Rankings {
    files: Vec<Row>,
    folders: Vec<Row>,
    direct: Vec<Row>,
}

type Key = (u64, bool, Scope);

#[derive(Default)]
pub struct Largest {
    tab: Tab,
    category: Option<Category>,
    selected: Option<NodeId>,
    key: Option<Key>,
    started: Option<Instant>,
    task: Task<Rankings>,
    rankings: Option<Rankings>,
}

impl Largest {
    pub fn show(&mut self, ui: &mut Ui, view: View<'_>, actions: &mut Vec<Action>) {
        self.refresh(ui, view);
        widgets::page_title(
            ui,
            "Largest items",
            &format!("The top {TOP_COUNT} across everything scanned."),
        );
        ui.horizontal(|ui| {
            widgets::segmented(
                ui,
                &mut self.tab,
                &[
                    (Tab::Files, "Files", "Single files by size"),
                    (Tab::Folders, "Folders", "Folders by everything below them"),
                    (
                        Tab::Direct,
                        "Folders by own files",
                        "Folders by the files directly inside, ignoring subfolders",
                    ),
                ],
            );
            if self.tab == Tab::Files {
                let label = self.category.map_or("All types", Category::label);
                ComboBox::from_id_salt("largest-category")
                    .selected_text(label)
                    .width(160.0)
                    .height(400.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.category, None, "All types");
                        for category in Category::ALL {
                            let value = Some(category);
                            ui.selectable_value(&mut self.category, value, category.label());
                        }
                    });
            }
            if self.task.is_running() {
                ui.spinner();
            }
        });
        ui.add_space(4.0);

        let rows = match (&self.rankings, self.tab) {
            (Some(rankings), Tab::Files) => &rankings.files[..],
            (Some(rankings), Tab::Folders) => &rankings.folders[..],
            (Some(rankings), Tab::Direct) => &rankings.direct[..],
            (None, _) => &[],
        };
        if rows.is_empty() {
            let title = if self.task.is_running() { "Ranking" } else { "Nothing to rank" };
            widgets::empty_state(ui, icon::RANKING, title, "");
            return;
        }
        let id = match self.tab {
            Tab::Files => "largest-files",
            Tab::Folders => "largest-folders",
            Tab::Direct => "largest-direct",
        };
        let table =
            ItemTable { id, rows, metric: view.metric, tree: &view.dataset.tree };
        table.show(ui, None, &mut self.selected, actions);
    }

    fn refresh(&mut self, ui: &Ui, view: View<'_>) {
        let scope = Scope { folder: ROOT, metric: view.metric, ranked_category: self.category };
        let key: Key = (view.dataset.id, view.live, scope);
        if self.key.as_ref().is_some_and(|old| old.0 != key.0) {
            self.rankings = None;
            self.selected = None;
        }
        let due = view.live
            && !self.task.is_running()
            && self.started.is_none_or(|at| at.elapsed() >= LIVE_INTERVAL);
        if self.key != Some(key) || due {
            self.key = Some(key);
            self.started = Some(Instant::now());
            let tree = Arc::clone(&view.dataset.tree);
            self.task.start(ui.ctx(), move |cancel| {
                let analysis = analyze(&tree, scope, cancel)?;
                let tree = tree.read();
                let total = tree.node(ROOT).size(scope.metric);
                let row = |&id: &NodeId| Row::new(&tree, id, scope.metric, total, true);
                Some(Rankings {
                    files: analysis.largest_files.iter().map(row).collect(),
                    folders: analysis.largest_folders.iter().map(row).collect(),
                    direct: analysis
                        .heaviest_folders
                        .iter()
                        .filter(|(id, _)| *id != ROOT)
                        .map(|&(id, size)| {
                            let mut row = row(&id);
                            row.size = size;
                            row.share = (size as f64 / total.max(1) as f64) as f32;
                            row
                        })
                        .collect(),
                })
            });
        }
        if let Some(rankings) = self.task.poll() {
            self.rankings = Some(rankings);
        }
    }
}
