//! Deep Storage: a read-only map of everything on your disks.

// A console window would only flash up behind the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Deep Storage reads directories through Win32 and supports Windows only.");

mod app;
mod format;
mod icon_art;
mod model;
mod monitor;
mod platform;
mod scan;
mod store;
mod task;
mod tray;
mod ui;

use egui::{IconData, ViewportBuilder};
use platform::instance::{Claim, claim};

fn main() -> eframe::Result {
    let take_over = std::env::args().any(|arg| arg == platform::shell::TAKE_OVER_FLAG);
    let instance = match claim(take_over) {
        Claim::Primary(instance) => instance,
        Claim::AlreadyRunning => return Ok(()),
    };
    platform::privilege::enable_backup_read();

    let art = icon_art::render(64);
    let viewport = ViewportBuilder::default()
        .with_title("Deep Storage")
        .with_inner_size([1240.0, 800.0])
        .with_min_inner_size([860.0, 560.0])
        .with_icon(IconData { rgba: art.rgba, width: art.size, height: art.size });
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native(
        "Deep Storage",
        options,
        Box::new(move |creation| Ok(Box::new(app::App::new(creation, instance)))),
    )
}
