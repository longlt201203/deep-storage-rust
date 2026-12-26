//! The virtualised list of files and folders shared by several pages.

use egui::{Align, Key, Label, Layout, Modifiers, RichText, Sense, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;

use super::theme::{Palette, semibold};
use super::widgets;
use crate::app::Action;
use crate::format;
use crate::model::category::Category;
use crate::model::tree::{Metric, NodeId, Tree, flag};

/// A copy of what one line shows, so drawing needs no lock on the tree.
pub struct Row {
    pub id: NodeId,
    pub name: String,
    /// Full path of the containing folder; empty when it is obvious.
    pub location: String,
    pub size: u64,
    pub other_size: u64,
    pub files: u32,
    pub modified: u32,
    pub flags: u16,
    pub category: Category,
    /// Relative to the total being looked at.
    pub share: f32,
}

impl Row {
    pub fn new(tree: &Tree, id: NodeId, metric: Metric, total: u64, with_location: bool) -> Self {
        let node = tree.node(id);
        let size = node.size(metric);
        let other_metric = match metric {
            Metric::Disk => Metric::Logical,
            Metric::Logical => Metric::Disk,
        };
        Self {
            id,
            name: tree.name(id).to_owned(),
            location: if with_location { tree.path(node.parent) } else { String::new() },
            size,
            other_size: node.size(other_metric),
            files: node.files(),
            modified: node.modified,
            flags: node.flags,
            category: tree.category(node),
            share: if total == 0 { 0.0 } else { (size as f64 / total as f64) as f32 },
        }
    }

    pub fn is_dir(&self) -> bool {
        self.flags & flag::DIR != 0
    }

    fn path(&self, tree: &Tree) -> String {
        tree.path(self.id)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Items,
    Modified,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self { key: SortKey::Size, descending: true }
    }
}

impl Sort {
    pub fn apply(self, rows: &mut [Row]) {
        match self.key {
            SortKey::Name => rows.sort_by_cached_key(|row| row.name.to_lowercase()),
            SortKey::Size => rows.sort_by_key(|row| row.size),
            SortKey::Items => rows.sort_by_key(|row| row.files),
            SortKey::Modified => rows.sort_by_key(|row| row.modified),
        }
        if self.descending {
            rows.reverse();
        }
    }

    fn click(&mut self, key: SortKey) {
        if self.key == key {
            self.descending = !self.descending;
        } else {
            // Names read best A–Z; numbers are interesting from the top.
            *self = Self { key, descending: key != SortKey::Name };
        }
    }
}

pub struct ItemTable<'a> {
    pub id: &'static str,
    pub rows: &'a [Row],
    pub metric: Metric,
    pub tree: &'a parking_lot::RwLock<Tree>,
}

impl ItemTable<'_> {
    /// Returns true when the sort order was changed. Without `sort`, the
    /// headers are plain labels.
    pub fn show(
        &self,
        ui: &mut Ui,
        mut sort: Option<&mut Sort>,
        selected: &mut Option<NodeId>,
        actions: &mut Vec<Action>,
    ) -> bool {
        let palette = Palette::of(ui);
        let mut sort_changed = false;
        let scroll_to = self.handle_keys(ui, selected, actions);
        let width = ui.available_width();
        let (show_share, show_details) = (width > 420.0, width > 600.0);

        let mut table = TableBuilder::new(ui)
            .id_salt(self.id)
            .striped(false)
            .sense(Sense::click())
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(140.0).clip(true))
            .column(Column::exact(84.0));
        if show_share {
            table = table.column(Column::exact(110.0));
        }
        if show_details {
            table = table.column(Column::exact(80.0)).column(Column::exact(88.0));
        }
        if let Some(row) = scroll_to {
            table = table.scroll_to_row(row, None);
        }

        table
            .header(30.0, |mut header| {
                let mut heading = |ui: &mut Ui, text: &str, key: SortKey| {
                    let Some(sort) = sort.as_deref_mut() else {
                        ui.label(RichText::new(text).size(12.0).color(palette.muted));
                        return;
                    };
                    let active = sort.key == key;
                    let arrow = match (active, sort.descending) {
                        (false, _) => "",
                        (true, true) => icon::CARET_DOWN,
                        (true, false) => icon::CARET_UP,
                    };
                    let color = if active { palette.text } else { palette.muted };
                    let text = RichText::new(format!("{text} {arrow}")).size(12.0).color(color);
                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                        sort.click(key);
                        sort_changed = true;
                    }
                };
                header.col(|ui| heading(ui, "Name", SortKey::Name));
                header.col(|ui| widgets::align_right(ui, |ui| heading(ui, "Size", SortKey::Size)));
                if show_share {
                    header.col(|ui| {
                        ui.label(RichText::new("Share").size(12.0).color(palette.muted));
                    });
                }
                if show_details {
                    header.col(|ui| {
                        widgets::align_right(ui, |ui| heading(ui, "Files", SortKey::Items));
                    });
                    header.col(|ui| heading(ui, "Modified", SortKey::Modified));
                }
            })
            .body(|body| {
                let height = if self.rows.first().is_some_and(|r| !r.location.is_empty()) {
                    46.0
                } else {
                    32.0
                };
                body.rows(height, self.rows.len(), |mut table_row| {
                    let row = &self.rows[table_row.index()];
                    table_row.set_selected(*selected == Some(row.id));
                    table_row.col(|ui| name_cell(ui, palette, row));
                    table_row.col(|ui| {
                        widgets::align_right(ui, |ui| {
                            let text = RichText::new(format::bytes(row.size))
                                .font(semibold(13.5))
                                .color(palette.text);
                            ui.label(text).on_hover_text(self.size_hint(row));
                        });
                    });
                    if show_share {
                        table_row.col(|ui| {
                            let color = if row.is_dir() {
                                palette.accent
                            } else {
                                palette.category(row.category)
                            };
                            widgets::meter(ui, vec2(52.0, 6.0), row.share, color);
                            let text = RichText::new(format::percent(row.share)).size(12.0);
                            ui.label(text.color(palette.muted));
                        });
                    }
                    if show_details {
                        table_row.col(|ui| {
                            widgets::align_right(ui, |ui| {
                                if row.is_dir() {
                                    let text = format::count(u64::from(row.files));
                                    widgets::muted(ui, text);
                                }
                            });
                        });
                        table_row.col(|ui| {
                            widgets::muted(ui, format::date(i64::from(row.modified)));
                        });
                    }
                    let response = table_row.response();
                    if response.clicked() {
                        *selected = Some(row.id);
                    }
                    if response.double_clicked() {
                        actions.push(open_action(row));
                    }
                    response.context_menu(|ui| {
                        *selected = Some(row.id);
                        self.menu(ui, row, actions);
                    });
                });
            });
        sort_changed
    }

    fn size_hint(&self, row: &Row) -> String {
        let (disk, logical) = match self.metric {
            Metric::Disk => (row.size, row.other_size),
            Metric::Logical => (row.other_size, row.size),
        };
        format!("On disk: {}\nFile size: {}", format::bytes(disk), format::bytes(logical))
    }

    fn menu(&self, ui: &mut Ui, row: &Row, actions: &mut Vec<Action>) {
        if row.is_dir() && ui.button((icon::FOLDER_OPEN, "Open here")).clicked() {
            actions.push(Action::OpenFolder(row.id));
            ui.close();
        }
        if !row.location.is_empty() && ui.button((icon::TREE_STRUCTURE, "Show in Explorer")).clicked()
        {
            actions.push(Action::Locate(row.id));
            ui.close();
        }
        path_menu(ui, || row.path(&self.tree.read()), actions);
    }

    /// Arrow keys move the selection and Enter opens it, unless a widget
    /// such as the search box has the keyboard.
    fn handle_keys(
        &self,
        ui: &Ui,
        selected: &mut Option<NodeId>,
        actions: &mut Vec<Action>,
    ) -> Option<usize> {
        if self.rows.is_empty() || ui.memory(|memory| memory.focused().is_some()) {
            return None;
        }
        let (down, up, enter) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        if !(down || up || enter) {
            return None;
        }
        let current = selected.and_then(|id| self.rows.iter().position(|row| row.id == id));
        if enter {
            if let Some(index) = current {
                actions.push(open_action(&self.rows[index]));
            }
            return None;
        }
        let last = self.rows.len() - 1;
        let next = match current {
            None => 0,
            Some(index) if down => (index + 1).min(last),
            Some(index) => index.saturating_sub(1),
        };
        *selected = Some(self.rows[next].id);
        Some(next)
    }
}

fn open_action(row: &Row) -> Action {
    if row.is_dir() { Action::OpenFolder(row.id) } else { Action::Locate(row.id) }
}

/// Menu entries that need the item's full path.
pub fn path_menu(ui: &mut Ui, path: impl Fn() -> String, actions: &mut Vec<Action>) {
    if ui.button((icon::ARROW_SQUARE_OUT, "Reveal in File Explorer")).clicked() {
        actions.push(Action::Reveal(path()));
        ui.close();
    }
    if ui.button((icon::COPY, "Copy path")).clicked() {
        actions.push(Action::CopyPath(path()));
        ui.close();
    }
}

fn name_cell(ui: &mut Ui, palette: &Palette, row: &Row) {
    let (glyph, color) = if row.flags & flag::LINK != 0 {
        (icon::LINK_SIMPLE, palette.faint)
    } else if row.is_dir() {
        (icon::FOLDER, palette.accent)
    } else {
        (icon::FILE, palette.category(row.category))
    };
    ui.add_space(4.0);
    ui.label(RichText::new(glyph).size(17.0).color(color));
    for (bit, glyph, meaning) in [
        (flag::DENIED, icon::LOCK, "Could not be fully read"),
        (flag::CLOUD, icon::CLOUD, "Stored in the cloud, not on this disk"),
        (flag::HARD_LINK, icon::LINK, "Another name of a file counted elsewhere"),
    ] {
        if row.flags & bit != 0 {
            ui.label(RichText::new(glyph).size(14.0).color(palette.muted)).on_hover_text(meaning);
        }
    }
    let dimmed = row.flags & (flag::HIDDEN | flag::SYSTEM) != 0;
    let name_color = if dimmed { palette.muted } else { palette.text };
    let name = Label::new(RichText::new(&row.name).color(name_color)).truncate();
    if row.location.is_empty() {
        ui.add(name);
    } else {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(5.0);
            ui.add(name);
            let location = RichText::new(&row.location).size(12.0).color(palette.faint);
            widgets::truncated(ui, location);
        });
    }
}
