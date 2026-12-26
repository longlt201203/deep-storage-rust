//! Application state and the glue between the scan engine and the pages.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egui::{
    Align2, Area, CentralPanel, Context, Frame, Id, Key, Margin, Order, Panel, RichText,
    ScrollArea, Stroke, Ui, ViewportCommand, vec2,
};
use egui_phosphor::regular as icon;
use parking_lot::{Mutex, RwLock};

use crate::format;
use crate::icon_art;
use crate::model::tree::{Metric, NodeId, Tree};
use crate::monitor::Monitor;
use crate::platform::instance::Instance;
use crate::platform::volumes::{self, Volume};
use crate::platform::{privilege, shell};
use crate::scan::mode::ScanMode;
use crate::scan::{Baseline, Finished, Issue, Progress, ScanRequest, ScanSession, State};
use crate::store::settings::{Settings, ThemeChoice};
use crate::store::snapshot::{self, SavedScan, Summary};
use crate::task::Task;
use crate::tray::{Tray, TrayCommand};
use crate::ui::theme::{self, Palette, RADIUS, semibold};
use crate::ui::{
    changes, explorer, history, largest, overview, preferences, scan_bar, skipped, types, widgets,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Explorer,
    Largest,
    Types,
    Changes,
    History,
    Skipped,
    Settings,
}

/// What pages ask the application to do.
pub enum Action {
    Go(Page),
    StartScan(Vec<String>),
    TogglePause,
    CancelScan,
    SetMode(ScanMode),
    HideToTray,
    PickFolders,
    RefreshVolumes,
    OpenFolder(NodeId),
    /// Show an item inside its folder in the explorer.
    Locate(NodeId),
    Reveal(String),
    CopyPath(String),
    OpenSaved(SavedScan),
    DeleteSaved(SavedScan),
    RestartElevated,
}

/// The tree on display: a running scan, a finished one, or one from history.
pub struct Dataset {
    /// Unique per dataset, so pages notice when it is replaced.
    pub id: u64,
    pub tree: Arc<RwLock<Tree>>,
    pub locations: Vec<String>,
    pub issues: Vec<Issue>,
    pub issue_count: u64,
    /// Unix seconds; `None` while scanning or after cancelling.
    pub finished_at: Option<i64>,
}

/// What a results page needs to know.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub dataset: &'a Dataset,
    /// The tree is still growing.
    pub live: bool,
    pub metric: Metric,
}

/// Left behind by the scan's coordinating thread.
struct Completion {
    cancelled: bool,
    finished_at: i64,
    issues: Vec<Issue>,
    issue_count: u64,
    save_error: Option<String>,
}

type Loaded = Result<(SavedScan, Tree, Vec<Issue>), String>;

pub struct App {
    settings: Settings,
    settings_on_disk: Settings,
    elevated: bool,
    page: Page,

    session: Option<ScanSession>,
    completion: Arc<Mutex<Option<Completion>>>,
    /// Of the running scan, or how the last one ended.
    progress: Option<Progress>,
    dataset: Option<Dataset>,
    next_dataset_id: u64,

    volumes: Vec<Volume>,
    volumes_task: Task<Vec<Volume>>,
    folders: Vec<String>,
    chosen: BTreeSet<String>,
    folder_picker: Task<Vec<String>>,
    history: Vec<SavedScan>,
    history_task: Task<Vec<SavedScan>>,
    load_task: Task<Loaded>,

    explorer: explorer::Explorer,
    largest: largest::Largest,
    types: types::Types,
    changes: changes::Changes,

    monitor: Monitor,
    tray: Option<Tray>,
    activate: Arc<AtomicBool>,
    hidden: bool,
    quitting: bool,
    notice: Option<(String, Instant)>,
}

impl App {
    pub fn new(creation: &eframe::CreationContext<'_>, instance: Instance) -> Self {
        let ctx = &creation.egui_ctx;
        let settings = Settings::load();
        theme::install(ctx, settings.theme, settings.colors);

        let activate = Arc::new(AtomicBool::new(false));
        let (flag, listener_ctx) = (activate.clone(), ctx.clone());
        instance.listen(move || {
            flag.store(true, Ordering::Release);
            listener_ctx.request_repaint();
        });

        // Without a tray icon the app still works, but closing then quits.
        let tray = Tray::new(ctx, settings.mode).ok();
        let mut app = Self {
            settings_on_disk: settings.clone(),
            settings,
            elevated: privilege::is_elevated(),
            page: Page::Overview,
            session: None,
            completion: Arc::default(),
            progress: None,
            dataset: None,
            next_dataset_id: 1,
            volumes: Vec::new(),
            volumes_task: Task::default(),
            folders: Vec::new(),
            chosen: BTreeSet::new(),
            folder_picker: Task::default(),
            history: Vec::new(),
            history_task: Task::default(),
            load_task: Task::default(),
            explorer: explorer::Explorer::default(),
            largest: largest::Largest::default(),
            types: types::Types::default(),
            changes: changes::Changes::default(),
            monitor: Monitor::start(),
            tray,
            activate,
            hidden: false,
            quitting: false,
            notice: None,
        };
        app.refresh_volumes(ctx);
        app.refresh_history(ctx);
        app
    }

    fn refresh_volumes(&mut self, ctx: &Context) {
        self.volumes_task.start(ctx, |_| Some(volumes::list()));
    }

    fn refresh_history(&mut self, ctx: &Context) {
        self.history_task.start(ctx, |_| Some(snapshot::list()));
    }

    fn notify(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now()));
    }

    fn set_dataset(
        &mut self,
        tree: Arc<RwLock<Tree>>,
        locations: Vec<String>,
        issues: Vec<Issue>,
        issue_count: u64,
        finished_at: Option<i64>,
    ) {
        let id = self.next_dataset_id;
        self.next_dataset_id += 1;
        self.dataset =
            Some(Dataset { id, tree, locations, issues, issue_count, finished_at });
    }

    // ---- Scanning ----

    fn start_scan(&mut self, ctx: &Context, locations: Vec<String>) {
        if locations.is_empty() {
            return;
        }
        if self.session.is_some() {
            self.notify("A scan is already running");
            return;
        }
        // A saved scan still loading would replace the new one.
        self.load_task.cancel();
        let request = ScanRequest {
            baseline: self.baseline_for(&locations),
            mode: self.settings.mode,
            tuning: self.settings.tuning(self.settings.mode),
            locations: locations.clone(),
        };
        // A fresh slot, so a late message from an older scan cannot interfere.
        self.completion = Arc::default();
        let slot = self.completion.clone();
        let (elevated, keep, repaint) =
            (self.elevated, self.settings.keep_snapshots, ctx.clone());
        let started = ScanSession::start(request, move |finished| {
            let completion = save_finished(finished, elevated, keep);
            *slot.lock() = Some(completion);
            repaint.request_repaint();
        });
        match started {
            Ok(session) => {
                let tree = session.tree().clone();
                self.progress = Some(session.progress());
                self.session = Some(session);
                self.set_dataset(tree, locations, Vec::new(), 0, None);
                self.page = Page::Explorer;
            }
            Err(error) => self.notify(format!("The scan could not start: {error}")),
        }
    }

    /// What to measure progress against.
    fn baseline_for(&self, locations: &[String]) -> Baseline {
        let mut sorted = locations.to_vec();
        sorted.sort_by_key(|location| location.to_lowercase());
        let previous = self
            .history
            .iter()
            .find(|scan| {
                scan.summary.same_locations(&sorted) && scan.summary.elevated == self.elevated
            })
            .map(|scan| scan.summary.files + scan.summary.folders);
        if let Some(entries) = previous.filter(|&entries| entries > 0) {
            return Baseline::Entries(entries);
        }
        let used: Option<u64> = locations
            .iter()
            .map(|l| self.volumes.iter().find(|v| v.root == *l).map(Volume::used))
            .sum();
        match used {
            Some(bytes) if bytes > 0 => Baseline::Bytes(bytes),
            _ => Baseline::Unknown,
        }
    }

    fn update_scan(&mut self, ctx: &Context) {
        let Some(session) = &self.session else {
            return;
        };
        let mut progress = session.progress();
        let completion = self.completion.lock().take();
        if let Some(completion) = completion {
            progress.state =
                if completion.cancelled { State::Cancelled } else { State::Completed };
            if let Some(dataset) = &mut self.dataset {
                dataset.issues = completion.issues;
                dataset.issue_count = completion.issue_count;
                dataset.finished_at =
                    (!completion.cancelled).then_some(completion.finished_at);
            }
            self.session = None;
            if completion.cancelled {
                self.notify("Scan cancelled. What was found so far is shown but not saved.");
            } else if let Some(error) = completion.save_error {
                self.notify(format!("Scan complete, but it could not be saved: {error}"));
            } else {
                self.notify("Scan complete and saved to history");
            }
            self.refresh_history(ctx);
            self.refresh_volumes(ctx);
        } else if let Some(dataset) = &mut self.dataset {
            dataset.issue_count = progress.issues;
        }
        self.progress = Some(progress);
    }

    fn set_mode(&mut self, mode: ScanMode) {
        self.settings.mode = mode;
        if let Some(session) = &self.session {
            session.set_tuning(self.settings.tuning(mode));
        }
    }

    // ---- Window and tray ----

    fn show_window(&mut self, ctx: &Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_window(&mut self, ctx: &Context) {
        if self.tray.is_some() {
            self.hidden = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }

    fn quit(&mut self, ctx: &Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    fn handle_window(&mut self, ctx: &Context) {
        if self.activate.swap(false, Ordering::AcqRel) {
            self.show_window(ctx);
        }
        while let Some(command) = self.tray.as_ref().and_then(Tray::next_command) {
            match command {
                TrayCommand::Show => self.show_window(ctx),
                TrayCommand::Quit => self.quit(ctx),
                TrayCommand::TogglePause => self.perform(ctx, Action::TogglePause),
                TrayCommand::Cancel => self.perform(ctx, Action::CancelScan),
                TrayCommand::Mode(mode) => self.perform(ctx, Action::SetMode(mode)),
            }
            if let Some(tray) = &mut self.tray {
                tray.invalidate();
            }
        }
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if close_requested && !self.quitting && self.settings.close_to_tray && self.tray.is_some()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_window(ctx);
        }
    }

    // ---- Background results ----

    fn poll_tasks(&mut self) {
        if let Some(volumes) = self.volumes_task.poll() {
            // The first time round, suggest the system drive.
            if self.volumes.is_empty() && self.chosen.is_empty() {
                let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
                self.chosen.extend(
                    volumes.iter().map(|v| v.root.clone()).filter(|r| r.starts_with(&system)),
                );
            }
            self.chosen.retain(|location| {
                self.folders.contains(location) || volumes.iter().any(|v| v.root == *location)
            });
            self.volumes = volumes;
        }
        if let Some(history) = self.history_task.poll() {
            self.history = history;
        }
        if let Some(picked) = self.folder_picker.poll() {
            for folder in picked {
                if !self.folders.contains(&folder)
                    && !self.volumes.iter().any(|v| v.root == folder)
                {
                    self.folders.push(folder.clone());
                }
                self.chosen.insert(folder);
            }
        }
        match self.load_task.poll() {
            Some(Ok((saved, tree, issues))) => {
                let summary = saved.summary;
                self.progress = None;
                self.set_dataset(
                    Arc::new(RwLock::new(tree)),
                    summary.locations,
                    issues,
                    summary.issue_count,
                    Some(summary.finished_at),
                );
                self.page = Page::Explorer;
            }
            Some(Err(error)) => self.notify(error),
            None => {}
        }
    }

    // ---- Actions ----

    fn perform(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Go(page) => self.page = page,
            Action::StartScan(locations) => self.start_scan(ctx, locations),
            Action::TogglePause => {
                if let Some(session) = &self.session {
                    session.toggle_pause();
                }
            }
            Action::CancelScan => {
                if let Some(session) = &self.session {
                    session.cancel();
                }
            }
            Action::SetMode(mode) => self.set_mode(mode),
            Action::HideToTray => self.hide_window(ctx),
            Action::PickFolders => self.folder_picker.start(ctx, |_| {
                let picked = rfd::FileDialog::new()
                    .set_title("Choose folders to scan")
                    .pick_folders()?;
                Some(picked.iter().map(|p| p.to_string_lossy().into_owned()).collect())
            }),
            Action::RefreshVolumes => self.refresh_volumes(ctx),
            Action::OpenFolder(id) => {
                self.explorer.open(id);
                self.page = Page::Explorer;
            }
            Action::Locate(id) => {
                if let Some(dataset) = &self.dataset {
                    let parent = dataset.tree.read().node(id).parent;
                    self.explorer.locate(parent, id);
                    self.page = Page::Explorer;
                }
            }
            Action::Reveal(path) => shell::reveal(&path),
            Action::CopyPath(path) => {
                ctx.copy_text(path);
                self.notify("Path copied");
            }
            Action::OpenSaved(saved) => {
                if self.session.is_some() {
                    self.notify("Finish or cancel the running scan first");
                } else {
                    self.load_task.start(ctx, move |_| {
                        Some(match snapshot::load(&saved) {
                            Ok((tree, issues)) => Ok((saved, tree, issues)),
                            Err(error) => Err(format!("Could not open this scan: {error}")),
                        })
                    });
                }
            }
            Action::DeleteSaved(saved) => {
                if let Err(error) = snapshot::delete(&saved) {
                    self.notify(format!("Could not remove this scan: {error}"));
                }
                self.refresh_history(ctx);
            }
            Action::RestartElevated => {
                if shell::relaunch_elevated() {
                    self.quit(ctx);
                } else {
                    self.notify("Still running without administrator rights");
                }
            }
        }
    }

    /// Writes changed settings, but not on every step of a slider drag.
    fn save_settings_when_idle(&mut self, ctx: &Context) {
        if !ctx.input(|input| input.pointer.any_down()) {
            self.save_settings();
        }
    }

    fn save_settings(&mut self) {
        if self.settings == self.settings_on_disk {
            return;
        }
        // Recorded either way: retrying every frame would not help.
        self.settings_on_disk = self.settings.clone();
        if let Err(error) = self.settings.save() {
            self.notify(format!("Settings could not be saved: {error}"));
        }
    }

    // ---- Drawing ----

    fn sidebar(&mut self, ui: &mut Ui) {
        let palette = Palette::of(ui);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            brand_mark(ui);
            ui.label(RichText::new("Deep Storage").font(semibold(16.0)).color(palette.text));
        });
        ui.add_space(14.0);

        let skipped = self.dataset.as_ref().map_or(0, |d| d.issue_count);
        let skipped_badge = if skipped > 0 { format::count(skipped) } else { String::new() };
        let saved_badge =
            if self.history.is_empty() { String::new() } else { self.history.len().to_string() };
        let entries = [
            (Page::Overview, icon::HARD_DRIVES, "Overview", ""),
            (Page::Explorer, icon::TREE_STRUCTURE, "Explorer", ""),
            (Page::Largest, icon::RANKING, "Largest items", ""),
            (Page::Types, icon::CHART_PIE_SLICE, "File types", ""),
            (Page::Changes, icon::GIT_DIFF, "Changes", ""),
            (Page::History, icon::CLOCK_COUNTER_CLOCKWISE, "History", &*saved_badge),
            (Page::Skipped, icon::EYE_SLASH, "Skipped", &*skipped_badge),
            (Page::Settings, icon::GEAR_SIX, "Settings", ""),
        ];
        for (page, glyph, label, badge) in entries {
            if widgets::nav_item(ui, self.page == page, glyph, label, badge).clicked() {
                self.page = page;
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            let dark = ui.visuals().dark_mode;
            let (glyph, label, other) = if dark {
                (icon::SUN, "Light mode", ThemeChoice::Light)
            } else {
                (icon::MOON, "Dark mode", ThemeChoice::Dark)
            };
            if widgets::nav_item(ui, false, glyph, label, "").clicked() {
                self.settings.theme = other;
            }
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(icon::SHIELD_CHECK).size(16.0).color(palette.muted));
                ui.label(RichText::new("Read-only").size(12.0).color(palette.muted));
            })
            .response
            .on_hover_text(
                "Deep Storage only lists folders. It never opens, changes, moves or deletes \
                 your files.",
            );
        });
    }

    fn content(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let view = self.dataset.as_ref().map(|dataset| View {
            dataset,
            live: self.session.is_some(),
            metric: self.settings.metric,
        });
        match self.page {
            Page::Overview => scroll(ui, |ui| {
                overview::show(
                    ui,
                    &overview::Input {
                        volumes: &self.volumes,
                        loading: self.volumes_task.is_running(),
                        folders: &self.folders,
                        history: &self.history,
                        scanning: self.session.is_some(),
                        elevated: self.elevated,
                        mode: self.settings.mode,
                    },
                    &mut self.chosen,
                    actions,
                );
            }),
            Page::Explorer => match view {
                Some(view) => self.explorer.show(ui, view, &mut self.settings.metric, actions),
                None => no_data(ui, actions),
            },
            Page::Largest => match view {
                Some(view) => self.largest.show(ui, view, actions),
                None => no_data(ui, actions),
            },
            Page::Types => match view {
                Some(view) => self.types.show(ui, view),
                None => no_data(ui, actions),
            },
            Page::Changes => match view {
                Some(view) => self.changes.show(ui, view, &self.history, actions),
                None => no_data(ui, actions),
            },
            Page::History => {
                let loading = self.load_task.is_running();
                history::show(ui, &self.history, loading, self.session.is_some(), actions);
            }
            Page::Skipped => match view {
                Some(view) => skipped::show(ui, view, self.elevated, actions),
                None => no_data(ui, actions),
            },
            Page::Settings => scroll(ui, |ui| {
                preferences::show(ui, &mut self.settings, self.elevated, actions);
            }),
        }
    }

    fn show_notice(&mut self, ctx: &Context) {
        const VISIBLE_FOR: Duration = Duration::from_secs(4);
        let Some((text, since)) = &self.notice else {
            return;
        };
        let age = since.elapsed();
        if age >= VISIBLE_FOR {
            self.notice = None;
            return;
        }
        ctx.request_repaint_after(VISIBLE_FOR - age);
        Area::new(Id::unique("notice"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
            .interactable(false)
            .show(ctx, |ui| {
                let palette = Palette::of(ui);
                Frame::new()
                    .fill(palette.raised)
                    .stroke(Stroke::new(1.0, palette.line))
                    .corner_radius(RADIUS)
                    .shadow(ui.visuals().popup_shadow)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| ui.label(text));
            });
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        if ctx.input(|input| input.modifiers.command && input.key_pressed(Key::F))
            && self.dataset.is_some()
        {
            self.page = Page::Explorer;
            self.explorer.focus_search();
        }
    }
}

impl eframe::App for App {
    /// Runs before every frame, and also while the window is hidden.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.handle_window(ctx);
        self.update_scan(ctx);
        self.poll_tasks();
        self.save_settings_when_idle(ctx);
        if let Some(tray) = &mut self.tray {
            tray.update(self.progress.as_ref(), self.settings.mode);
        }
        let paused = self.progress.as_ref().is_some_and(|p| p.state == State::Paused);
        if self.session.is_some() {
            let slow = self.hidden || paused;
            ctx.request_repaint_after(Duration::from_millis(if slow { 1000 } else { 100 }));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let palette = Palette::of(ui);
        self.handle_shortcuts(&ctx);
        let mut actions = Vec::new();

        Panel::left("sidebar")
            .resizable(false)
            .exact_size(204.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(palette.rail).inner_margin(Margin::same(10)))
            .show(ui, |ui| self.sidebar(ui));

        if let (Some(progress), Some(dataset)) = (&self.progress, &self.dataset) {
            Panel::top("scan-bar")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(palette.card).inner_margin(Margin::symmetric(20, 12)))
                .show(ui, |ui| {
                    scan_bar::show(
                        ui,
                        &scan_bar::Input {
                            progress,
                            locations: &dataset.locations,
                            mode: self.settings.mode,
                            usage: self.monitor.latest(),
                            cpu_history: &self.monitor.cpu_history(),
                            has_tray: self.tray.is_some(),
                        },
                        &mut actions,
                    );
                });
        }

        CentralPanel::no_frame()
            .frame(Frame::new().fill(palette.ground).inner_margin(Margin::symmetric(20, 16)))
            .show(ui, |ui| self.content(ui, &mut actions));

        for action in actions {
            self.perform(&ctx, action);
        }
        theme::apply(&ctx, self.settings.theme, self.settings.colors);
        self.show_notice(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(session) = &self.session {
            session.cancel();
        }
        self.save_settings();
    }
}

/// Runs on the scan's coordinating thread, so saving never blocks the UI and
/// happens even while the window is hidden.
fn save_finished(finished: Finished, elevated: bool, keep: usize) -> Completion {
    let finished_at = jiff::Timestamp::now().as_second();
    let mut save_error = None;
    if !finished.cancelled {
        let tree = finished.tree.read();
        let (files, folders, logical, disk) = snapshot::totals(&tree);
        let summary = Summary {
            locations: finished.locations,
            finished_at,
            duration: finished.duration,
            mode: finished.mode,
            elevated,
            files,
            folders,
            logical,
            disk,
            issue_count: finished.issue_count,
        };
        match snapshot::save(&tree, &summary, &finished.issues) {
            Ok(()) => snapshot::prune(&summary.locations, keep),
            Err(error) => save_error = Some(error.to_string()),
        }
    }
    Completion {
        cancelled: finished.cancelled,
        finished_at,
        issues: finished.issues,
        issue_count: finished.issue_count,
        save_error,
    }
}

fn scroll(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, contents);
}

fn no_data(ui: &mut Ui, actions: &mut Vec<Action>) {
    widgets::empty_state(
        ui,
        icon::HARD_DRIVES,
        "Nothing scanned yet",
        "Scan a drive or folder, or open an earlier scan from History.",
    );
    ui.add_space(8.0);
    ui.vertical_centered(|ui| {
        if widgets::primary_button(ui, true, "Choose what to scan").clicked() {
            actions.push(Action::Go(Page::Overview));
        }
    });
}

/// The app icon, drawn as layers at the resolution of the screen.
fn brand_mark(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
    let id = Id::unique("brand-mark");
    let texture = ui.data(|data| data.get_temp::<egui::TextureHandle>(id));
    let texture = texture.unwrap_or_else(|| {
        let art = icon_art::render(64);
        let size = [art.size as usize; 2];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &art.rgba);
        let handle = ui.ctx().load_texture("brand-mark", image, egui::TextureOptions::LINEAR);
        ui.data_mut(|data| data.insert_temp(id, handle.clone()));
        handle
    });
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, uv, egui::Color32::WHITE);
}
