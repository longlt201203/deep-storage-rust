//! Browse folders as a list and a map, or search everything.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{CentralPanel, ComboBox, Id, Key, Modifiers, Panel, RichText, TextEdit, Ui, vec2};
use egui_phosphor::regular as icon;

use super::item_table::{ItemTable, Row, Sort};
use super::theme::Palette;
use super::treemap::{Subject, Treemap};
use super::widgets;
use crate::app::{Action, View};
use crate::format;
use crate::model::category::Category;
use crate::model::search::{self, Query};
use crate::model::tree::{Metric, NodeId, ROOT};
use crate::task::Task;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Everything,
    Folders,
    Files,
    Category(Category),
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Self::Everything => "All items",
            Self::Folders => "Folders",
            Self::Files => "Files",
            Self::Category(category) => category.label(),
        }
    }
}

/// Everything the current rows depend on, except their order.
#[derive(Clone, PartialEq)]
struct RowsKey {
    dataset: u64,
    folder: NodeId,
    metric: Metric,
    filter: Filter,
    text: String,
    live: bool,
}

struct Found {
    rows: Vec<Row>,
    total: usize,
}

pub struct Explorer {
    dataset: u64,
    folder: NodeId,
    visited: Vec<NodeId>,
    /// Set by other pages; takes effect on the next frame.
    pending: Option<(NodeId, Option<NodeId>)>,
    selected: Option<NodeId>,
    sort: Sort,
    filter: Filter,
    text: String,
    focus_search: bool,

    key: Option<RowsKey>,
    rows: Vec<Row>,
    /// Matches in total, which can exceed the rows kept.
    matches: usize,
    folder_size: u64,
    crumbs: Vec<(NodeId, String)>,
    built: Option<(Instant, Duration)>,
    search: Task<Found>,
    treemap: Treemap,
}

impl Default for Explorer {
    fn default() -> Self {
        Self {
            dataset: 0,
            folder: ROOT,
            visited: Vec::new(),
            pending: None,
            selected: None,
            sort: Sort::default(),
            filter: Filter::Everything,
            text: String::new(),
            focus_search: false,
            key: None,
            rows: Vec::new(),
            matches: 0,
            folder_size: 0,
            crumbs: Vec::new(),
            built: None,
            search: Task::default(),
            treemap: Treemap::default(),
        }
    }
}

impl Explorer {
    pub fn open(&mut self, folder: NodeId) {
        self.pending = Some((folder, None));
    }

    pub fn locate(&mut self, folder: NodeId, item: NodeId) {
        self.pending = Some((folder, Some(item)));
    }

    pub fn focus_search(&mut self) {
        self.focus_search = true;
    }

    fn go_to(&mut self, folder: NodeId) {
        if folder != self.folder {
            self.visited.push(self.folder);
            self.folder = folder;
            self.selected = None;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: View<'_>,
        metric: &mut Metric,
        actions: &mut Vec<Action>,
    ) {
        if self.dataset != view.dataset.id {
            self.dataset = view.dataset.id;
            self.folder = view.dataset.tree.read().home();
            self.visited.clear();
            self.selected = None;
        }
        if let Some((folder, item)) = self.pending.take() {
            self.go_to(folder);
            self.selected = item;
            self.text.clear();
            // An item that was asked for must not be filtered out.
            if item.is_some() {
                self.filter = Filter::Everything;
            }
        }
        self.refresh(ui, view);
        self.toolbar(ui, view, metric, actions);
        ui.add_space(4.0);

        let searching = self.is_searching();
        let width = ui.available_width();
        if searching || width < 760.0 {
            self.list(ui, view, actions);
            return;
        }
        Panel::left("explorer-list")
            .resizable(true)
            .default_size(width * 0.52)
            .size_range(360.0..=(width - 260.0))
            .frame(egui::Frame::new())
            .show(ui, |ui| self.list(ui, view, actions));
        CentralPanel::no_frame()
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 10, ..Default::default() }))
            .show(ui, |ui| {
                let subject = Subject {
                    tree: &view.dataset.tree,
                    dataset: view.dataset.id,
                    folder: self.folder,
                    metric: view.metric,
                    live: view.live,
                };
                self.treemap.show(ui, &subject, &mut self.selected, actions);
            });
    }

    fn is_searching(&self) -> bool {
        !self.text.trim().is_empty()
    }

    fn query(&self) -> Query {
        let query = Query::parse(&self.text);
        match self.filter {
            Filter::Everything => query,
            Filter::Folders => query.folders_only(),
            Filter::Files => query.files_only(),
            Filter::Category(category) => query.of_category(category),
        }
    }

    // ---- Data ----

    fn refresh(&mut self, ui: &Ui, view: View<'_>) {
        let key = RowsKey {
            dataset: view.dataset.id,
            folder: self.folder,
            metric: view.metric,
            filter: self.filter,
            text: self.text.trim().to_owned(),
            live: view.live,
        };
        let changed = self.key.as_ref() != Some(&key);
        if self.is_searching() {
            if changed {
                self.start_search(ui, view);
                self.key = Some(key);
            }
            if let Some(found) = self.search.poll() {
                self.rows = found.rows;
                self.matches = found.total;
                self.sort.apply(&mut self.rows);
            }
            return;
        }

        self.search.cancel();
        let outdated = view.live
            && self.built.is_none_or(|(at, cost)| {
                at.elapsed() > Duration::from_millis(500).max(cost * 20)
            });
        if !changed && !outdated {
            return;
        }
        let Some(tree) = view.dataset.tree.try_read_for(Duration::from_millis(6)) else {
            // The scanner is writing; show the previous rows a little longer.
            ui.ctx().request_repaint_after(Duration::from_millis(30));
            return;
        };
        let started = Instant::now();
        let query = self.query();
        let everything = query.is_empty();
        self.folder_size = tree.node(self.folder).size(view.metric);
        self.rows.clear();
        self.rows.extend(
            tree.children(self.folder)
                .filter(|&id| everything || query.matches(&tree, id, tree.node(id), view.metric))
                .map(|id| Row::new(&tree, id, view.metric, self.folder_size, false)),
        );
        self.crumbs = tree
            .ancestry(self.folder)
            .into_iter()
            .map(|id| (id, tree.name(id).to_owned()))
            .collect();
        if tree.home() == ROOT {
            self.crumbs.insert(0, (ROOT, "All locations".to_owned()));
        }
        drop(tree);
        self.matches = self.rows.len();
        self.sort.apply(&mut self.rows);
        self.key = Some(key);
        self.built = Some((Instant::now(), started.elapsed()));
    }

    fn start_search(&mut self, ui: &Ui, view: View<'_>) {
        let query = self.query();
        let tree = Arc::clone(&view.dataset.tree);
        let metric = view.metric;
        self.search.start(ui.ctx(), move |cancel| {
            let result = search::search(&tree, &query, metric, cancel)?;
            let tree = tree.read();
            let total_size = tree.node(ROOT).size(metric);
            let rows = result
                .hits
                .iter()
                .map(|&id| Row::new(&tree, id, metric, total_size, true))
                .collect();
            Some(Found { rows, total: result.total })
        });
    }

    // ---- Drawing ----

    fn toolbar(
        &mut self,
        ui: &mut Ui,
        view: View<'_>,
        metric: &mut Metric,
        actions: &mut Vec<Action>,
    ) {
        let parent = (self.crumbs.len() > 1).then(|| self.crumbs[self.crumbs.len() - 2].0);
        let typing = ui.memory(|memory| memory.focused().is_some());
        let (back_key, up_key) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::ALT, Key::ArrowLeft),
                !typing && input.consume_key(Modifiers::NONE, Key::Backspace),
            )
        });

        ui.horizontal(|ui| {
            let can_go_back = !self.visited.is_empty();
            if (widgets::icon_button(ui, can_go_back, icon::ARROW_LEFT, "Back (Alt+Left)")
                .clicked()
                || back_key)
                && let Some(previous) = self.visited.pop()
            {
                self.folder = previous;
                self.selected = None;
            }
            if (widgets::icon_button(ui, parent.is_some(), icon::ARROW_UP, "Up (Backspace)")
                .clicked()
                || up_key)
                && let Some(parent) = parent
            {
                self.go_to(parent);
            }

            widgets::align_right(ui, |ui| {
                widgets::segmented(
                    ui,
                    metric,
                    &[
                        (Metric::Disk, "On disk", "Space the files actually occupy"),
                        (Metric::Logical, "File size", "Length of the files' contents"),
                    ],
                );
                self.filter_box(ui);
                self.search_box(ui);
            });
        });
        self.breadcrumb(ui, view, actions);
    }

    fn search_box(&mut self, ui: &mut Ui) {
        let id = Id::unique("explorer-search");
        if !self.text.is_empty()
            && widgets::icon_button(ui, true, icon::X, "Clear search").clicked()
        {
            self.text.clear();
        }
        let width = (ui.available_width() - 8.0).clamp(120.0, 340.0);
        let field = TextEdit::singleline(&mut self.text)
            .id(id)
            .hint_text(format!("{}  Search everywhere", icon::MAGNIFYING_GLASS))
            .margin(vec2(10.0, 6.0))
            .desired_width(width - 20.0);
        let response = ui.add(field).on_hover_text(
            "Combine words with filters:\n\
             ext:pdf,docx   type:video   >500mb   <10kb\n\
             is:folder   is:file   is:hidden   is:system   is:cloud   is:link",
        );
        if std::mem::take(&mut self.focus_search) {
            response.request_focus();
        }
        if response.has_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
            self.text.clear();
            response.surrender_focus();
        }
    }

    fn filter_box(&mut self, ui: &mut Ui) {
        ComboBox::from_id_salt("explorer-filter")
            .selected_text(self.filter.label())
            .width(140.0)
            .height(400.0)
            .show_ui(ui, |ui| {
                let options = [Filter::Everything, Filter::Folders, Filter::Files]
                    .into_iter()
                    .chain(Category::ALL.map(Filter::Category));
                for option in options {
                    ui.selectable_value(&mut self.filter, option, option.label());
                }
            });
    }

    fn breadcrumb(&mut self, ui: &mut Ui, view: View<'_>, actions: &mut Vec<Action>) {
        let palette = Palette::of(ui);
        if self.is_searching() {
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                if self.search.is_running() {
                    ui.spinner();
                    widgets::muted(ui, "Searching");
                    return;
                }
                let mut text = format::counted(self.matches as u64, "result");
                if self.matches > self.rows.len() {
                    let shown = format::count(self.rows.len() as u64);
                    text += &format!(", showing the {shown} largest");
                }
                widgets::muted(ui, text);
            });
            return;
        }

        let mut target = None;
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            // Deep paths keep the start and the last few folders.
            let hidden = self.crumbs.len().saturating_sub(6);
            let last = self.crumbs.len().saturating_sub(1);
            for (index, (id, name)) in self.crumbs.iter().enumerate() {
                if index > 0 && index <= hidden {
                    if index == 1 {
                        ui.label(RichText::new("  …  ").color(palette.faint));
                    }
                    continue;
                }
                if index > 0 {
                    ui.label(RichText::new(icon::CARET_RIGHT).size(12.0).color(palette.faint));
                }
                let color = if index == last { palette.text } else { palette.muted };
                let short = shorten(name, 28);
                let button = egui::Button::new(RichText::new(short).color(color)).frame(false);
                if ui.add(button).on_hover_text(name).clicked() {
                    target = Some(*id);
                }
            }
            let summary = format!(
                "{}  ·  {}",
                format::bytes(self.folder_size),
                format::counted(self.matches as u64, "item"),
            );
            widgets::align_right(ui, |ui| {
                if self.folder != ROOT
                    && widgets::icon_button(
                        ui,
                        true,
                        icon::ARROW_SQUARE_OUT,
                        "Reveal in File Explorer",
                    )
                    .clicked()
                {
                    actions.push(Action::Reveal(view.dataset.tree.read().path(self.folder)));
                }
                widgets::muted(ui, summary);
            });
        });
        if let Some(target) = target {
            self.go_to(target);
        }
    }

    fn list(&mut self, ui: &mut Ui, view: View<'_>, actions: &mut Vec<Action>) {
        let searching = self.is_searching();
        if self.rows.is_empty() {
            let (title, detail) = if self.search.is_running() {
                ("Searching", "")
            } else if searching {
                ("No matches", "Try fewer words or a wider filter.")
            } else if view.live {
                ("Nothing here yet", "The scan has not reached this folder.")
            } else if self.filter == Filter::Everything {
                ("This folder is empty", "")
            } else {
                ("Nothing of this kind here", "Choose “All items” to see the rest.")
            };
            widgets::empty_state(ui, icon::FOLDER_OPEN, title, detail);
            return;
        }
        let table = ItemTable {
            // Separate scroll positions for browsing and searching.
            id: if searching { "search-table" } else { "folder-table" },
            rows: &self.rows,
            metric: view.metric,
            tree: &view.dataset.tree,
        };
        if table.show(ui, Some(&mut self.sort), &mut self.selected, actions) {
            self.sort.apply(&mut self.rows);
        }
    }
}

fn shorten(name: &str, limit: usize) -> String {
    if name.chars().count() <= limit {
        return name.to_owned();
    }
    let start: String = name.chars().take(limit - 1).collect();
    format!("{start}…")
}
