//! The map: every item drawn with an area proportional to its size.

use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};
use parking_lot::RwLock;

use super::item_table::path_menu;
use super::theme::{Palette, regular, semibold};
use crate::app::Action;
use crate::format;
use crate::model::category::Category;
use crate::model::tree::{Metric, NONE, NodeId, Tree};

/// Tiles smaller than this many square points are merged into one.
const MIN_AREA: f64 = 20.0;
const MAX_TILES_PER_FOLDER: usize = 300;
const MAX_TILES: usize = 6_000;
const MAX_DEPTH: u8 = 7;
const HEADER: f32 = 20.0;
const ZOOM_TIME: f32 = 0.24;

#[derive(Clone, Copy)]
enum Kind {
    Folder { has_header: bool },
    File(Category),
    /// Everything too small to draw on its own.
    Rest { items: u32 },
}

struct Tile {
    /// `NONE` for merged tiles.
    id: NodeId,
    kind: Kind,
    depth: u8,
    /// Relative to the top left of the map.
    rect: Rect,
    size: u64,
    name: String,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    dataset: u64,
    folder: NodeId,
    metric: Metric,
    size: Vec2,
}

pub struct Subject<'a> {
    pub tree: &'a RwLock<Tree>,
    pub dataset: u64,
    pub folder: NodeId,
    pub metric: Metric,
    /// The tree is still growing.
    pub live: bool,
}

#[derive(Default)]
pub struct Treemap {
    tiles: Vec<Tile>,
    key: Option<Key>,
    built: Option<(Instant, Duration)>,
    zoom: Option<(Rect, Instant)>,
}

impl Treemap {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        subject: &Subject<'_>,
        selected: &mut Option<NodeId>,
        actions: &mut Vec<Action>,
    ) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        if rect.width() < 40.0 || rect.height() < 40.0 {
            return;
        }
        self.refresh(ui, subject, rect.size());

        // While zooming, the new content grows out of the tile that was opened.
        let frame = self.zoom_frame(ui, rect);
        let place = |tile: Rect| {
            let scale = frame.size() / rect.size();
            Rect::from_min_size(frame.min + tile.min.to_vec2() * scale, tile.size() * scale)
        };
        self.paint(ui, rect, &place);

        let hovered = response
            .hover_pos()
            .and_then(|pos| self.tiles.iter().rev().find(|tile| place(tile.rect).contains(pos)));
        if let Some(tile) = self.tiles.iter().find(|tile| Some(tile.id) == *selected) {
            outline(ui, place(tile.rect), Palette::of(ui).accent);
        }
        if let Some(tile) = hovered {
            outline(ui, place(tile.rect), Palette::of(ui).text);
        }

        let mut opened = None;
        if let Some(tile) = hovered.filter(|tile| tile.id != NONE) {
            if response.clicked() {
                match tile.kind {
                    Kind::Folder { .. } => {
                        opened = Some(tile.rect.translate(rect.min.to_vec2()));
                        actions.push(Action::OpenFolder(tile.id));
                    }
                    _ => *selected = Some(tile.id),
                }
            } else if response.secondary_clicked() {
                *selected = Some(tile.id);
            }
            if response.double_clicked() && matches!(tile.kind, Kind::File(_)) {
                actions.push(Action::Locate(tile.id));
            }
        }
        self.explain(ui, &response, subject, hovered);
        if let Some(from) = opened {
            self.zoom = Some((from, Instant::now()));
        }
        let target = *selected;
        response.context_menu(|ui| match target {
            Some(id) => path_menu(ui, || subject.tree.read().path(id), actions),
            None => ui.close(),
        });
    }

    fn zoom_frame(&mut self, ui: &Ui, full: Rect) -> Rect {
        let Some((from, since)) = self.zoom else {
            return full;
        };
        let t = since.elapsed().as_secs_f32() / ZOOM_TIME;
        if t >= 1.0 {
            self.zoom = None;
            return full;
        }
        ui.ctx().request_repaint();
        from.lerp_towards(&full, egui::emath::easing::cubic_out(t))
    }

    /// Lays the map out again if what it shows has changed.
    fn refresh(&mut self, ui: &Ui, subject: &Subject<'_>, size: Vec2) {
        let key = Key {
            dataset: subject.dataset,
            folder: subject.folder,
            metric: subject.metric,
            size,
        };
        let outdated = self.built.is_none_or(|(at, cost)| {
            // Spends at most a twentieth of the time on layout while scanning.
            subject.live && at.elapsed() > Duration::from_secs(1).max(cost * 20)
        });
        if self.key == Some(key) && !outdated {
            return;
        }
        let Some(tree) = subject.tree.try_read_for(Duration::from_millis(6)) else {
            // The scanner is writing; keep the old picture for a moment.
            ui.ctx().request_repaint_after(Duration::from_millis(30));
            return;
        };
        let started = Instant::now();
        self.tiles.clear();
        let bounds = Rect::from_min_size(Pos2::ZERO, size);
        self.lay_out(&tree, subject.folder, subject.metric, bounds, 0);
        self.key = Some(key);
        self.built = Some((Instant::now(), started.elapsed()));
    }

    fn lay_out(&mut self, tree: &Tree, folder: NodeId, metric: Metric, bounds: Rect, depth: u8) {
        struct Item {
            id: NodeId,
            size: u64,
            merged: u32,
            rect: streemap::Rect<f64>,
        }
        const EMPTY: streemap::Rect<f64> = streemap::Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };

        let total: u64 = tree.children(folder).map(|id| tree.node(id).size(metric)).sum();
        if total == 0 {
            return;
        }
        let smallest = MIN_AREA / f64::from(bounds.area()).max(1.0) * total as f64;
        let mut items: Vec<Item> = Vec::new();
        let mut rest = Item { id: NONE, size: 0, merged: 0, rect: EMPTY };
        for id in tree.children(folder) {
            let size = tree.node(id).size(metric);
            if size as f64 >= smallest && size > 0 {
                items.push(Item { id, size, merged: 0, rect: EMPTY });
            } else if size > 0 {
                rest.size += size;
                rest.merged += 1;
            }
        }
        items.sort_unstable_by_key(|item| std::cmp::Reverse(item.size));
        for item in items.drain(MAX_TILES_PER_FOLDER.min(items.len())..) {
            rest.size += item.size;
            rest.merged += 1;
        }
        if rest.size > 0 {
            let at = items.partition_point(|item| item.size >= rest.size);
            items.insert(at, rest);
        }

        let area = streemap::Rect {
            x: f64::from(bounds.min.x),
            y: f64::from(bounds.min.y),
            w: f64::from(bounds.width()),
            h: f64::from(bounds.height()),
        };
        streemap::squarify(area, &mut items, |item| item.size as f64, |item, r| item.rect = r);

        for item in items {
            if self.tiles.len() >= MAX_TILES {
                return;
            }
            let rect = Rect::from_min_size(
                pos2(item.rect.x as f32, item.rect.y as f32),
                vec2(item.rect.w as f32, item.rect.h as f32),
            );
            let node = (item.id != NONE).then(|| tree.node(item.id));
            let is_folder = node.is_some_and(|n| n.is_dir());
            let has_header = is_folder && rect.width() > 56.0 && rect.height() > 44.0;
            let kind = match node {
                None => Kind::Rest { items: item.merged },
                Some(_) if is_folder => Kind::Folder { has_header },
                Some(node) => Kind::File(tree.category(node)),
            };
            self.tiles.push(Tile {
                id: item.id,
                kind,
                depth,
                rect,
                size: item.size,
                name: if item.id == NONE { String::new() } else { tree.name(item.id).to_owned() },
            });
            if !is_folder || depth >= MAX_DEPTH {
                continue;
            }
            let mut inner = rect.shrink(if has_header { 3.0 } else { 1.0 });
            if has_header {
                inner.min.y = rect.min.y + HEADER;
            }
            if inner.width() > 8.0 && inner.height() > 8.0 {
                self.lay_out(tree, item.id, metric, inner, depth + 1);
            }
        }
    }

    fn paint(&self, ui: &Ui, clip: Rect, place: &dyn Fn(Rect) -> Rect) {
        let palette = Palette::of(ui);
        let painter = ui.painter_at(clip);
        painter.rect_filled(clip, 0.0, palette.ground);

        // All tiles go into one mesh, which is one draw call.
        let mut mesh = Mesh::default();
        for tile in &self.tiles {
            let rect = place(tile.rect).shrink(0.5);
            if !rect.is_positive() {
                continue;
            }
            match tile.kind {
                Kind::Folder { .. } => {
                    let lift = f32::from(tile.depth) * 0.07;
                    let fill = palette.folder.lerp_to_gamma(palette.faint, lift.min(0.4));
                    mesh.add_colored_rect(rect, fill);
                }
                Kind::File(category) => {
                    let color = file_color(palette, category);
                    add_lit_rect(&mut mesh, rect, color);
                }
                Kind::Rest { .. } => {
                    let fill = palette.folder.lerp_to_gamma(palette.ground, 0.45);
                    mesh.add_colored_rect(rect, fill);
                }
            }
        }
        painter.add(Shape::mesh(mesh));

        for tile in &self.tiles {
            let rect = place(tile.rect);
            let text_area = painter.with_clip_rect(rect.shrink(3.0).intersect(clip));
            match tile.kind {
                Kind::Folder { has_header: true } => {
                    text_area.text(
                        rect.min + vec2(6.0, HEADER / 2.0),
                        Align2::LEFT_CENTER,
                        &tile.name,
                        semibold(12.0),
                        palette.text,
                    );
                    if rect.width() > 170.0 {
                        // Backed by the header colour in case the name is long.
                        let label = format::bytes(tile.size);
                        let anchor = pos2(rect.max.x - 6.0, rect.min.y + HEADER / 2.0);
                        let galley =
                            text_area.layout_no_wrap(label, regular(12.0), palette.muted);
                        let area = Align2::RIGHT_CENTER.anchor_size(anchor, galley.size());
                        let lift = (f32::from(tile.depth) * 0.07).min(0.4);
                        let fill = palette.folder.lerp_to_gamma(palette.faint, lift);
                        text_area.rect_filled(area.expand2(vec2(6.0, 0.0)), 0.0, fill);
                        text_area.galley(area.min, galley, palette.muted);
                    }
                }
                Kind::File(category) if rect.width() > 52.0 && rect.height() > 20.0 => {
                    let ink = ink_on(file_color(palette, category));
                    let top = rect.min + vec2(5.0, 4.0);
                    text_area.text(top, Align2::LEFT_TOP, &tile.name, regular(12.0), ink);
                    if rect.height() > 38.0 {
                        text_area.text(
                            top + vec2(0.0, 15.0),
                            Align2::LEFT_TOP,
                            format::bytes(tile.size),
                            regular(11.5),
                            ink.gamma_multiply(0.85),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn explain(
        &self,
        ui: &Ui,
        response: &Response,
        subject: &Subject<'_>,
        hovered: Option<&Tile>,
    ) {
        let Some(tile) = hovered else { return };
        let palette = Palette::of(ui);
        let total: u64 = self.tiles.iter().filter(|t| t.depth == 0).map(|t| t.size).sum();
        response.clone().on_hover_ui_at_pointer(|ui| {
            let (title, kind) = match tile.kind {
                Kind::Folder { .. } => (tile.name.clone(), "Folder"),
                Kind::File(category) => (tile.name.clone(), category.label()),
                Kind::Rest { items } => {
                    (format::counted(u64::from(items), "small item"), "Too small to draw")
                }
            };
            ui.label(egui::RichText::new(title).font(semibold(14.0)));
            let share = tile.size as f64 / total.max(1) as f64;
            ui.label(format!(
                "{}  ·  {}  ·  {kind}",
                format::bytes(tile.size),
                format::percent(share as f32),
            ));
            if tile.id != NONE
                && let Some(tree) = subject.tree.try_read_for(Duration::from_millis(2))
            {
                let path = egui::RichText::new(tree.path(tile.id)).size(12.0);
                ui.label(path.color(palette.muted));
            }
        });
    }
}

fn file_color(palette: &Palette, category: Category) -> Color32 {
    palette.category(category).lerp_to_gamma(palette.ground, 0.12)
}

/// Slightly lighter at the top, so neighbours of one colour stay distinct.
fn add_lit_rect(mesh: &mut Mesh, rect: Rect, color: Color32) {
    let top = color.lerp_to_gamma(Color32::WHITE, 0.10);
    let bottom = color.lerp_to_gamma(Color32::BLACK, 0.12);
    let first = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first + 2, first + 1, first + 3);
}

/// Black or white, whichever reads better on `color`.
fn ink_on(color: Color32) -> Color32 {
    let [r, g, b, _] = color.to_array().map(f32::from);
    let brightness = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
    if brightness > 0.52 { Color32::from_rgb(16, 20, 23) } else { Color32::WHITE }
}

fn outline(ui: &Ui, rect: Rect, color: Color32) {
    ui.painter().rect_stroke(rect, 1.0, Stroke::new(2.0, color), StrokeKind::Inside);
}
