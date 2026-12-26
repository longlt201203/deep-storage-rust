//! Progress, elapsed time and remaining time.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum State {
    Running,
    Paused,
    /// All directories are read; totals are being settled and saved.
    Finishing,
    Completed,
    Cancelled,
}

impl State {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Paused | Self::Finishing)
    }
}

/// What the total amount of work is judged against.
#[derive(Clone, Copy, Debug)]
pub enum Baseline {
    /// Entry count of a previous scan of the same locations. Most accurate,
    /// because scan time is proportional to entries rather than bytes.
    Entries(u64),
    /// Used space reported by the scanned drives.
    Bytes(u64),
    /// Nothing to compare with, such as a folder scanned for the first time.
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub state: State,
    pub elapsed: Duration,
    pub files: u64,
    pub folders: u64,
    pub disk: u64,
    pub issues: u64,
    pub queued: usize,
    pub busy_workers: usize,
    pub current: String,
    /// `None` when there is no baseline.
    pub fraction: Option<f32>,
    /// `None` until a rate is established.
    pub remaining: Option<Duration>,
}

/// Elapsed time that excludes pauses.
pub struct Stopwatch {
    accumulated: Duration,
    running_since: Option<Instant>,
}

impl Stopwatch {
    pub fn started() -> Self {
        Self { accumulated: Duration::ZERO, running_since: Some(Instant::now()) }
    }

    pub fn elapsed(&self) -> Duration {
        self.accumulated + self.running_since.map_or(Duration::ZERO, |since| since.elapsed())
    }

    pub fn pause(&mut self) {
        self.accumulated = self.elapsed();
        self.running_since = None;
    }

    pub fn resume(&mut self) {
        self.running_since.get_or_insert_with(Instant::now);
    }
}

/// Smooths the rate of progress into a remaining time.
pub struct Estimator {
    baseline: Baseline,
    last: Option<(Duration, f64)>,
    /// Fraction completed per second.
    rate: Option<f64>,
    fraction: f64,
}

impl Estimator {
    const SAMPLE_INTERVAL: Duration = Duration::from_millis(500);
    const WARM_UP: Duration = Duration::from_secs(2);

    pub fn new(baseline: Baseline) -> Self {
        Self { baseline, last: None, rate: None, fraction: 0.0 }
    }

    pub fn update(
        &mut self,
        elapsed: Duration,
        entries: u64,
        bytes: u64,
    ) -> (Option<f32>, Option<Duration>) {
        let (done, expected) = match self.baseline {
            Baseline::Entries(expected) => (entries, expected),
            Baseline::Bytes(expected) => (bytes, expected),
            Baseline::Unknown => return (None, None),
        };
        // The disk may hold more than expected, so never claim to be finished.
        self.fraction =
            (done as f64 / expected.max(1) as f64).min(0.99).max(self.fraction);

        match self.last {
            None => self.last = Some((elapsed, self.fraction)),
            Some((at, fraction)) if elapsed >= at + Self::SAMPLE_INTERVAL => {
                let sample = (self.fraction - fraction) / (elapsed - at).as_secs_f64();
                self.rate = Some(self.rate.map_or(sample, |r| r * 0.85 + sample * 0.15));
                self.last = Some((elapsed, self.fraction));
            }
            Some(_) => {}
        }

        let remaining = self
            .rate
            .filter(|&rate| elapsed >= Self::WARM_UP && rate > 1e-6 && self.fraction < 0.99)
            .map(|rate| Duration::from_secs_f64((1.0 - self.fraction) / rate));
        (Some(self.fraction as f32), remaining)
    }
}
