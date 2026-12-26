//! User preferences.

use std::io::Write;

use serde::{Deserialize, Serialize};

use super::{data_dir, write_atomically};
use crate::model::tree::Metric;
use crate::scan::mode::{ScanMode, Tuning};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

/// A family of colours. Each has a light and a dark version.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ColorTheme {
    #[default]
    Strata,
    Ocean,
    Forest,
    Amethyst,
}

impl ColorTheme {
    pub const ALL: [Self; 4] = [Self::Strata, Self::Ocean, Self::Forest, Self::Amethyst];

    pub fn label(self) -> &'static str {
        match self {
            Self::Strata => "Strata",
            Self::Ocean => "Ocean",
            Self::Forest => "Forest",
            Self::Amethyst => "Amethyst",
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub colors: ColorTheme,
    pub metric: Metric,
    pub mode: ScanMode,
    pub low: Tuning,
    pub normal: Tuning,
    pub high: Tuning,
    /// Closing the window keeps the app in the notification area.
    pub close_to_tray: bool,
    /// Scans kept per set of locations.
    pub keep_snapshots: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            colors: ColorTheme::default(),
            metric: Metric::default(),
            mode: ScanMode::default(),
            low: Tuning::default_for(ScanMode::Low),
            normal: Tuning::default_for(ScanMode::Normal),
            high: Tuning::default_for(ScanMode::High),
            close_to_tray: true,
            keep_snapshots: 8,
        }
    }
}

impl Settings {
    /// Missing or damaged settings fall back to the defaults.
    pub fn load() -> Self {
        let mut settings: Self = data_dir()
            .and_then(|dir| std::fs::read(dir.join("settings.json")).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        for mode in ScanMode::ALL {
            let tuning = settings.tuning_mut(mode);
            *tuning = tuning.sanitized();
        }
        settings.keep_snapshots = settings.keep_snapshots.clamp(1, 50);
        settings
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(dir) = data_dir() else {
            return Ok(());
        };
        std::fs::create_dir_all(&dir)?;
        let json = serde_json::to_vec_pretty(self)?;
        write_atomically(&dir.join("settings.json"), |file| file.write_all(&json))
    }

    pub fn tuning(&self, mode: ScanMode) -> Tuning {
        match mode {
            ScanMode::Low => self.low,
            ScanMode::Normal => self.normal,
            ScanMode::High => self.high,
        }
    }

    pub fn tuning_mut(&mut self, mode: ScanMode) -> &mut Tuning {
        match mode {
            ScanMode::Low => &mut self.low,
            ScanMode::Normal => &mut self.normal,
            ScanMode::High => &mut self.high,
        }
    }
}
