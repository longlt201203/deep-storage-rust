//! Notification area icon. Controls work while the window is hidden.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::format;
use crate::icon_art;
use crate::scan::mode::ScanMode;
use crate::scan::{Progress, State};

#[derive(Clone, Copy)]
pub enum TrayCommand {
    Show,
    TogglePause,
    Cancel,
    Mode(ScanMode),
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    pause: MenuItem,
    cancel: MenuItem,
    modes: [(ScanMode, CheckMenuItem); 3],
    commands: Receiver<TrayCommand>,
    shown: Option<Shown>,
}

/// What the menu currently displays, to skip redundant shell calls.
#[derive(PartialEq)]
struct Shown {
    tooltip: String,
    state: Option<State>,
    mode: ScanMode,
}

const SHOW: &str = "show";
const PAUSE: &str = "pause";
const CANCEL: &str = "cancel";
const QUIT: &str = "quit";

fn mode_id(mode: ScanMode) -> &'static str {
    match mode {
        ScanMode::Low => "mode-low",
        ScanMode::Normal => "mode-normal",
        ScanMode::High => "mode-high",
    }
}

impl Tray {
    /// Must be called on the thread that runs the event loop.
    pub fn new(ctx: &egui::Context, mode: ScanMode) -> Result<Self, Box<dyn std::error::Error>> {
        let show = MenuItem::with_id(SHOW, "Open Deep Storage", true, None);
        let pause = MenuItem::with_id(PAUSE, "Pause scan", false, None);
        let cancel = MenuItem::with_id(CANCEL, "Cancel scan", false, None);
        let quit = MenuItem::with_id(QUIT, "Quit", true, None);
        let modes = ScanMode::ALL
            .map(|m| (m, CheckMenuItem::with_id(mode_id(m), m.label(), true, m == mode, None)));
        let mode_menu = Submenu::with_items(
            "Scanning mode",
            true,
            &[&modes[0].1, &modes[1].1, &modes[2].1],
        )?;
        let menu = Menu::with_items(&[
            &show,
            &PredefinedMenuItem::separator(),
            &pause,
            &cancel,
            &mode_menu,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;

        let art = icon_art::render(32);
        let icon = TrayIconBuilder::new()
            .with_icon(Icon::from_rgba(art.rgba, art.size, art.size)?)
            .with_tooltip("Deep Storage")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;

        let (sender, commands) = channel();
        let menu_sender = sender.clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let command = match event.id.0.as_str() {
                SHOW => TrayCommand::Show,
                PAUSE => TrayCommand::TogglePause,
                CANCEL => TrayCommand::Cancel,
                QUIT => TrayCommand::Quit,
                id => match ScanMode::ALL.into_iter().find(|&m| mode_id(m) == id) {
                    Some(mode) => TrayCommand::Mode(mode),
                    None => return,
                },
            };
            let _ = menu_sender.send(command);
            menu_ctx.request_repaint();
        })));
        let icon_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            let released = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            );
            if released {
                let _ = sender.send(TrayCommand::Show);
                icon_ctx.request_repaint();
            }
        }));

        Ok(Self { icon, pause, cancel, modes, commands, shown: None })
    }

    pub fn next_command(&self) -> Option<TrayCommand> {
        self.commands.try_recv().ok()
    }

    /// Clicking a check item toggles it by itself; forces the next update to
    /// restore the right marks.
    pub fn invalidate(&mut self) {
        self.shown = None;
    }

    pub fn update(&mut self, progress: Option<&Progress>, mode: ScanMode) {
        let tooltip = progress.map_or_else(|| "Deep Storage".to_owned(), tooltip_for);
        let next = Shown { tooltip, state: progress.map(|p| p.state), mode };
        if self.shown.as_ref() == Some(&next) {
            return;
        }
        // A shell that is restarting may refuse; the next change tries again.
        let _ = self.icon.set_tooltip(Some(&next.tooltip));
        let controllable = matches!(next.state, Some(State::Running | State::Paused));
        self.pause.set_enabled(controllable);
        self.cancel.set_enabled(controllable);
        self.pause.set_text(if next.state == Some(State::Paused) {
            "Resume scan"
        } else {
            "Pause scan"
        });
        for (item_mode, item) in &self.modes {
            item.set_checked(*item_mode == mode);
        }
        self.shown = Some(next);
    }
}

fn tooltip_for(progress: &Progress) -> String {
    let files = format::count(progress.files);
    let size = format::bytes(progress.disk);
    match progress.state {
        State::Running => match progress.fraction {
            Some(fraction) => {
                format!("Scanning {:.0}%\n{files} files, {size}", fraction * 100.0)
            }
            None => format!("Scanning\n{files} files, {size}"),
        },
        State::Paused => format!("Scan paused\n{files} files, {size}"),
        State::Finishing => "Finishing scan".to_owned(),
        State::Completed => format!("Scan complete\n{files} files, {size}"),
        State::Cancelled => "Scan cancelled".to_owned(),
    }
}
