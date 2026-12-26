//! Samples what this process itself consumes.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, get_current_pid};

use crate::platform::privilege::io_bytes_total;
use crate::scan::mode::core_count;

const INTERVAL: Duration = Duration::from_secs(1);
const HISTORY: usize = 60;

#[derive(Clone, Copy, Default)]
pub struct Sample {
    /// Share of the whole machine, 0–100.
    pub cpu: f32,
    pub memory: u64,
    /// Bytes per second, including directory metadata.
    pub io: u64,
}

#[derive(Clone)]
pub struct Monitor {
    history: Arc<Mutex<VecDeque<Sample>>>,
}

impl Monitor {
    pub fn start() -> Self {
        let history = Arc::new(Mutex::new(VecDeque::with_capacity(HISTORY)));
        let output = history.clone();
        // If the thread cannot start, usage simply reads as zero.
        let _ = std::thread::Builder::new()
            .name("monitor".into())
            .stack_size(256 * 1024)
            .spawn(move || sample_forever(&output));
        Self { history }
    }

    pub fn latest(&self) -> Sample {
        self.history.lock().back().copied().unwrap_or_default()
    }

    /// Oldest first.
    pub fn cpu_history(&self) -> Vec<f32> {
        self.history.lock().iter().map(|sample| sample.cpu).collect()
    }
}

fn sample_forever(output: &Mutex<VecDeque<Sample>>) {
    let (Ok(mut system), Ok(pid)) = (System::new(), get_current_pid()) else {
        return;
    };
    let kinds = ProcessRefreshKind::nothing().with_cpu().with_memory();
    let cores = core_count() as f32;
    let mut io_before = io_bytes_total();
    let mut at = Instant::now();
    loop {
        std::thread::sleep(INTERVAL);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, kinds);
        let io_now = io_bytes_total();
        let seconds = at.elapsed().as_secs_f64().max(0.001);
        at = Instant::now();
        let sample = system.process(pid).map_or(Sample::default(), |process| Sample {
            cpu: (process.cpu_usage() / cores).clamp(0.0, 100.0),
            memory: process.memory(),
            io: (io_now.saturating_sub(io_before) as f64 / seconds) as u64,
        });
        io_before = io_now;

        let mut history = output.lock();
        if history.len() == HISTORY {
            history.pop_front();
        }
        history.push_back(sample);
    }
}
