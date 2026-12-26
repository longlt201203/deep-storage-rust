//! Distribution by file type and by age.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align, Color32, Layout, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo, vec2};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;

use super::theme::{Palette, semibold};
use super::widgets;
use crate::app::View;
use crate::format;
use crate::model::analysis::{AGE_BANDS, Analysis, Bucket, Scope, analyze};
use crate::model::category::Category;
use crate::model::tree::ROOT;
use crate::task::Task;

const LIVE_INTERVAL: Duration = Duration::from_secs(3);
const EXTENSION_ROWS: usize = 200;

#[derive(Default)]
pub struct Types {
    key: Option<(u64, bool, Scope)>,
    started: Option<Instant>,
    task: Task<Analysis>,
    analysis: Option<Analysis>,
    /// Limits the extension table to one family.
    focus: Option<Category>,
}

impl Types {
    pub fn show(&mut self, ui: &mut Ui, view: View<'_>) {
        self.refresh(ui, view);
        widgets::page_title(ui, "File types", "How space is divided between kinds of files.");
        let Some(analysis) = &self.analysis else {
            widgets::empty_state(ui, icon::CHART_PIE_SLICE, "Adding things up", "");
            return;
        };
        let focus = &mut self.focus;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            category_section(ui, analysis, focus);
            ui.add_space(4.0);
            age_section(ui, analysis);
            ui.add_space(4.0);
            notes(ui, analysis);
            ui.add_space(4.0);
            extension_section(ui, analysis, *focus);
        });
    }

    fn refresh(&mut self, ui: &Ui, view: View<'_>) {
        let scope = Scope { folder: ROOT, metric: view.metric, ranked_category: None };
        let key = (view.dataset.id, view.live, scope);
        if self.key.as_ref().is_some_and(|old| old.0 != key.0) {
            self.analysis = None;
            self.focus = None;
        }
        let due = view.live
            && !self.task.is_running()
            && self.started.is_none_or(|at| at.elapsed() >= LIVE_INTERVAL);
        if self.key != Some(key) || due {
            self.key = Some(key);
            self.started = Some(Instant::now());
            let tree = Arc::clone(&view.dataset.tree);
            self.task.start(ui.ctx(), move |cancel| analyze(&tree, scope, cancel));
        }
        if let Some(analysis) = self.task.poll() {
            self.analysis = Some(analysis);
        }
    }
}

fn share(part: Bucket, whole: Bucket) -> f32 {
    (part.bytes as f64 / whole.bytes.max(1) as f64) as f32
}

fn category_section(ui: &mut Ui, analysis: &Analysis, focus: &mut Option<Category>) {
    let palette = Palette::of(ui);
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            let total = format::bytes(analysis.total.bytes);
            ui.label(RichText::new(total).font(semibold(26.0)).color(palette.text));
            let files = format::counted(analysis.total.files, "file");
            widgets::muted(ui, format!("in {files}"));
        });
        ui.add_space(4.0);
        let segments: Vec<(Category, Bucket)> = Category::ALL
            .into_iter()
            .map(|category| (category, analysis.categories[category as usize]))
            .filter(|(_, bucket)| bucket.bytes > 0)
            .collect();
        stacked_bar(ui, &segments, analysis.total);
        ui.add_space(6.0);

        // The legend doubles as the table of exact values.
        let columns = if ui.available_width() > 760.0 { 3 } else { 2 };
        for line in Category::ALL.chunks(columns) {
            ui.columns(columns, |uis| {
                for (ui, &category) in uis.iter_mut().zip(line) {
                    let bucket = analysis.categories[category as usize];
                    legend_entry(ui, category, bucket, analysis.total, focus);
                }
            });
        }
    });
}

fn stacked_bar(ui: &mut Ui, segments: &[(Category, Bucket)], total: Bucket) {
    const GAP: f32 = 2.0;
    let palette = Palette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let mut left = rect.left();
    for &(category, bucket) in segments {
        let fraction = share(bucket, total);
        let width = rect.width() * fraction;
        let part = Rect::from_min_size(egui::pos2(left, rect.top()), vec2(width, rect.height()));
        left += width;
        let id = ui.scope_id().with(("segment", category as u8));
        let response = ui.interact(part, id, Sense::hover());
        let mut color = palette.category(category);
        if response.hovered() {
            color = color.lerp_to_gamma(Color32::WHITE, 0.15);
        }
        let visible = part.with_max_x((part.right() - GAP).max(part.left() + 0.5));
        ui.painter().rect_filled(visible, 2.0, color);
        response.on_hover_text_at_pointer(format!(
            "{}\n{}  ·  {}  ·  {}",
            category.label(),
            format::bytes(bucket.bytes),
            format::percent(fraction),
            format::counted(bucket.files, "file"),
        ));
    }
}

fn legend_entry(
    ui: &mut Ui,
    category: Category,
    bucket: Bucket,
    total: Bucket,
    focus: &mut Option<Category>,
) {
    let palette = Palette::of(ui);
    let selected = *focus == Some(category);
    let fill = if selected { palette.accent_soft } else { Color32::TRANSPARENT };
    let response = egui::Frame::new()
        .fill(fill)
        .corner_radius(super::theme::SMALL_RADIUS)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::swatch(ui, palette.category(category));
                ui.label(RichText::new(category.label()).color(palette.text));
                widgets::align_right(ui, |ui| {
                    let percent = format::percent(share(bucket, total));
                    widgets::muted(ui, percent);
                    let size = RichText::new(format::bytes(bucket.bytes)).font(semibold(13.5));
                    ui.label(size.color(palette.text));
                });
            });
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("List only these extensions below");
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, true, selected, category.label())
    });
    if response.clicked() {
        *focus = if selected { None } else { Some(category) };
    }
}

fn age_section(ui: &mut Ui, analysis: &Analysis) {
    let palette = Palette::of(ui);
    widgets::card(ui, |ui| {
        widgets::section_title(ui, "Last modified");
        widgets::muted(ui, "Space by the time files were last changed.");
        ui.add_space(4.0);
        let largest = analysis.ages.iter().map(|b| b.bytes).max().unwrap_or(0).max(1);
        for (bucket, (_, label)) in analysis.ages.iter().zip(AGE_BANDS) {
            ui.horizontal(|ui| {
                let size = vec2(110.0, 20.0);
                ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(size.x);
                    widgets::muted(ui, label);
                });
                let width = (ui.available_width() - 190.0).max(60.0);
                let fraction = (bucket.bytes as f64 / largest as f64) as f32;
                widgets::meter(ui, vec2(width, 10.0), fraction, palette.categories[0]);
                ui.label(RichText::new(format::bytes(bucket.bytes)).color(palette.text));
                widgets::muted(ui, format::percent(share(*bucket, analysis.total)));
            });
        }
    });
}

/// Facts that explain why totals may differ from what people expect.
fn notes(ui: &mut Ui, analysis: &Analysis) {
    let notes = [
        (icon::EYE_SLASH, "Hidden files", analysis.hidden, "Not shown by File Explorer by default"),
        (icon::CLOUD, "Cloud only", analysis.cloud_only, "File size of items kept online"),
        (
            icon::LINK,
            "Hard links",
            analysis.hard_links,
            "File size of extra names for files that are stored once",
        ),
    ];
    let palette = Palette::of(ui);
    if notes.iter().all(|(_, _, bucket, _)| bucket.files == 0) {
        return;
    }
    widgets::card(ui, |ui| {
        for (glyph, label, bucket, meaning) in notes {
            if bucket.files == 0 {
                continue;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(glyph).size(17.0).color(palette.muted));
                ui.label(RichText::new(label).font(semibold(14.0)).color(palette.text));
                let files = format::counted(bucket.files, "file");
                ui.label(format!("{} in {files}", format::bytes(bucket.bytes)));
                widgets::muted(ui, meaning);
            });
        }
    });
}

fn extension_section(ui: &mut Ui, analysis: &Analysis, focus: Option<Category>) {
    let palette = Palette::of(ui);
    let listed: Vec<_> = analysis
        .extensions
        .iter()
        .filter(|stat| focus.is_none_or(|category| category == stat.category))
        .take(EXTENSION_ROWS)
        .collect();
    widgets::card(ui, |ui| {
        let title = focus.map_or_else(
            || "Extensions".to_owned(),
            |category| format!("Extensions: {}", category.label()),
        );
        widgets::section_title(ui, &title);
        TableBuilder::new(ui)
            .id_salt("extensions")
            .striped(false)
            .vscroll(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(130.0))
            .column(Column::remainder().at_least(80.0).clip(true))
            .column(Column::exact(90.0))
            .column(Column::exact(70.0))
            .column(Column::exact(110.0))
            .body(|body| {
                body.rows(28.0, listed.len(), |mut row| {
                    let stat = listed[row.index()];
                    let fraction = share(stat.bucket, analysis.total);
                    row.col(|ui| {
                        widgets::swatch(ui, palette.category(stat.category));
                        let name = if stat.name.is_empty() {
                            "No extension".to_owned()
                        } else {
                            format!(".{}", stat.name)
                        };
                        ui.label(RichText::new(name).color(palette.text));
                    });
                    row.col(|ui| {
                        let size = vec2(ui.available_width() - 12.0, 6.0);
                        let color = palette.category(stat.category);
                        widgets::meter(ui, size, fraction, color);
                    });
                    row.col(|ui| {
                        widgets::align_right(ui, |ui| {
                            let size = RichText::new(format::bytes(stat.bucket.bytes));
                            ui.label(size.font(semibold(13.5)).color(palette.text));
                        });
                    });
                    row.col(|ui| {
                        widgets::align_right(ui, |ui| {
                            widgets::muted(ui, format::percent(fraction));
                        });
                    });
                    row.col(|ui| {
                        widgets::align_right(ui, |ui| {
                            widgets::muted(ui, format::counted(stat.bucket.files, "file"));
                        });
                    });
                });
            });
    });
}
