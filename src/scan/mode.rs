//! Scanning modes and what they mean in terms of resources.

use std::thread::available_parallelism;

use serde::{Deserialize, Serialize};

use crate::platform::privilege::Priority;

/// Upper bound on workers. Beyond this, file system locks dominate.
pub const MAX_THREADS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum ScanMode {
    Low,
    #[default]
    Normal,
    High,
}

impl ScanMode {
    pub const ALL: [Self; 3] = [Self::Low, Self::Normal, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Normal => "Normal",
            Self::High => "High",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Low => "Stays out of the way while you do other things",
            Self::Normal => "Balances speed and resource use",
            Self::High => "Uses the available cores to finish sooner",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Tuning {
    pub threads: usize,
    pub priority: Priority,
    /// Share of time a worker may be busy, in percent.
    pub duty: u8,
}

impl Tuning {
    pub fn default_for(mode: ScanMode) -> Self {
        let cores = core_count();
        match mode {
            ScanMode::Low => Self { threads: 1, priority: Priority::Background, duty: 40 },
            ScanMode::Normal => Self {
                threads: (cores / 4).clamp(2, 6),
                priority: Priority::BelowNormal,
                duty: 100,
            },
            // Leaves headroom so that the desktop stays responsive.
            ScanMode::High => Self {
                threads: cores.saturating_sub(2).clamp(2, 16),
                priority: Priority::Normal,
                duty: 100,
            },
        }
    }

    /// Settings files can be edited by hand; keep them within safe limits.
    pub fn sanitized(self) -> Self {
        Self {
            threads: self.threads.clamp(1, max_threads()),
            duty: self.duty.clamp(10, 100),
            ..self
        }
    }
}

pub fn core_count() -> usize {
    available_parallelism().map_or(4, |n| n.get())
}

pub fn max_threads() -> usize {
    core_count().clamp(2, MAX_THREADS)
}
