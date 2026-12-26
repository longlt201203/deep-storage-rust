//! One scan: its queue, its controls and its results.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, RwLock};
use serde::{Deserialize, Serialize};

use super::mode::{ScanMode, Tuning, max_threads};
use super::progress::{Baseline, Estimator, Progress, State, Stopwatch};
use super::worker;
use crate::model::tree::{FileIdentity, NodeId, Tree};
use crate::platform::enumerate::to_verbatim;
use crate::platform::volumes::{VolumeTraits, traits_of};

/// Issue details kept in memory. Further ones are only counted.
const ISSUE_LIMIT: usize = 5_000;
/// The path on display changes at most this often, sparing the lock.
const CURRENT_PATH_INTERVAL: Duration = Duration::from_millis(80);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Issue {
    pub path: String,
    pub reason: String,
}

pub(super) struct DirTask {
    /// Verbatim path in UTF-16, exactly as the file system spells it.
    pub path: Vec<u16>,
    pub node: NodeId,
    pub volume: VolumeTraits,
}

#[derive(Default)]
pub(super) struct Counters {
    pub files: AtomicU64,
    pub folders: AtomicU64,
    pub disk: AtomicU64,
    pub issues: AtomicU64,
}

struct Queue {
    /// Used as a stack: depth-first order keeps it short.
    tasks: Vec<DirTask>,
    /// Directories being read right now.
    active: usize,
    state: State,
    tuning: Tuning,
}

impl Queue {
    fn is_drained(&self) -> bool {
        self.tasks.is_empty() && self.active == 0
    }
}

pub(super) struct Shared {
    pub tree: Arc<RwLock<Tree>>,
    pub counters: Counters,
    pub identities: Mutex<Vec<FileIdentity>>,
    queue: Mutex<Queue>,
    /// Signalled when there is work for a running, permitted worker.
    work_available: Condvar,
    /// Signalled when paused or surplus workers should look again.
    controls_changed: Condvar,
    issues: Mutex<Vec<Issue>>,
    current: Mutex<(Instant, String)>,
    stopwatch: Mutex<Stopwatch>,
}

impl Shared {
    /// Blocks until there is a directory to read. `None` ends the worker.
    pub fn next_task(&self, index: usize) -> Option<DirTask> {
        let mut queue = self.queue.lock();
        loop {
            if queue.state == State::Cancelled || queue.is_drained() {
                return None;
            }
            if queue.state == State::Paused || index >= queue.tuning.threads {
                self.controls_changed.wait(&mut queue);
                continue;
            }
            if let Some(task) = queue.tasks.pop() {
                queue.active += 1;
                return Some(task);
            }
            self.work_available.wait(&mut queue);
        }
    }

    /// Hands in the subdirectories found by a task.
    pub fn complete(&self, found: &mut Vec<DirTask>) {
        let added = found.len();
        let drained = {
            let mut queue = self.queue.lock();
            queue.tasks.append(found);
            queue.active -= 1;
            queue.is_drained()
        };
        if drained {
            self.wake_everyone();
        } else if added > 4 {
            self.work_available.notify_all();
        } else {
            // One wake-up per task, even though the caller may take one: it may
            // equally be resting, or have become surplus in the meantime.
            for _ in 0..added {
                self.work_available.notify_one();
            }
        }
    }

    pub fn tuning(&self) -> Tuning {
        self.queue.lock().tuning
    }

    pub fn report(&self, path: &[u16], reason: String) {
        self.counters.issues.fetch_add(1, Ordering::Relaxed);
        let mut issues = self.issues.lock();
        if issues.len() < ISSUE_LIMIT {
            issues.push(Issue { path: display_path(path), reason });
        }
    }

    pub fn set_current(&self, path: &[u16]) {
        if let Some(mut current) = self.current.try_lock()
            && current.0.elapsed() >= CURRENT_PATH_INTERVAL
        {
            *current = (Instant::now(), display_path(path));
        }
    }

    fn wake_everyone(&self) {
        self.work_available.notify_all();
        self.controls_changed.notify_all();
    }

    /// Applies a control change, unless the scan already ended.
    fn control(&self, change: impl FnOnce(&mut Queue)) {
        let mut queue = self.queue.lock();
        if queue.state.is_active() && queue.state != State::Finishing {
            change(&mut queue);
        }
        drop(queue);
        self.wake_everyone();
    }
}

fn display_path(verbatim: &[u16]) -> String {
    let path = String::from_utf16_lossy(verbatim);
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").map_or(path.clone(), str::to_owned)
    }
}

pub struct ScanRequest {
    pub locations: Vec<String>,
    pub mode: ScanMode,
    pub tuning: Tuning,
    pub baseline: Baseline,
}

/// Passed to the completion callback on the coordinating thread.
pub struct Finished {
    pub locations: Vec<String>,
    pub tree: Arc<RwLock<Tree>>,
    pub issues: Vec<Issue>,
    pub issue_count: u64,
    pub duration: Duration,
    pub mode: ScanMode,
    pub cancelled: bool,
}

pub struct ScanSession {
    shared: Arc<Shared>,
    estimator: Mutex<Estimator>,
}

impl ScanSession {
    /// Starts scanning. `on_finished` runs on a background thread once every
    /// worker has stopped, before the state becomes final.
    pub fn start(
        request: ScanRequest,
        on_finished: impl FnOnce(Finished) + Send + 'static,
    ) -> std::io::Result<Self> {
        let locations = normalize_locations(request.locations);
        let tasks = locations
            .iter()
            .enumerate()
            .map(|(index, location)| DirTask {
                path: to_verbatim(location),
                node: index as NodeId + 1,
                volume: traits_of(location),
            })
            .rev()
            .collect();
        let shared = Arc::new(Shared {
            tree: Arc::new(RwLock::new(Tree::new(&locations))),
            counters: Counters::default(),
            identities: Mutex::default(),
            queue: Mutex::new(Queue {
                tasks,
                active: 0,
                state: State::Running,
                tuning: request.tuning.sanitized(),
            }),
            work_available: Condvar::new(),
            controls_changed: Condvar::new(),
            issues: Mutex::default(),
            current: Mutex::new((Instant::now(), locations.first().cloned().unwrap_or_default())),
            stopwatch: Mutex::new(Stopwatch::started()),
        });

        let coordinator = shared.clone();
        let mode = request.mode;
        std::thread::Builder::new().name("scan".into()).spawn(move || {
            coordinate(&coordinator, locations, mode, on_finished);
        })?;
        Ok(Self { shared, estimator: Mutex::new(Estimator::new(request.baseline)) })
    }

    pub fn tree(&self) -> &Arc<RwLock<Tree>> {
        &self.shared.tree
    }

    pub fn state(&self) -> State {
        self.shared.queue.lock().state
    }

    pub fn pause(&self) {
        self.shared.control(|queue| {
            queue.state = State::Paused;
            self.shared.stopwatch.lock().pause();
        });
    }

    pub fn resume(&self) {
        self.shared.control(|queue| {
            queue.state = State::Running;
            self.shared.stopwatch.lock().resume();
        });
    }

    pub fn toggle_pause(&self) {
        if self.state() == State::Paused { self.resume() } else { self.pause() }
    }

    pub fn cancel(&self) {
        self.shared.control(|queue| {
            queue.state = State::Cancelled;
            queue.tasks.clear();
        });
    }

    /// Takes effect from each worker's next directory.
    pub fn set_tuning(&self, tuning: Tuning) {
        self.shared.control(|queue| queue.tuning = tuning.sanitized());
    }

    pub fn progress(&self) -> Progress {
        let (state, queued, busy_workers) = {
            let queue = self.shared.queue.lock();
            (queue.state, queue.tasks.len(), queue.active)
        };
        let counters = &self.shared.counters;
        let files = counters.files.load(Ordering::Relaxed);
        let folders = counters.folders.load(Ordering::Relaxed);
        let disk = counters.disk.load(Ordering::Relaxed);
        let elapsed = self.shared.stopwatch.lock().elapsed();
        let (fraction, remaining) =
            self.estimator.lock().update(elapsed, files + folders, disk);
        Progress {
            state,
            elapsed,
            files,
            folders,
            disk,
            issues: counters.issues.load(Ordering::Relaxed),
            queued,
            busy_workers,
            current: self.shared.current.lock().1.clone(),
            fraction,
            remaining: if state == State::Running { remaining } else { None },
        }
    }
}

impl Drop for ScanSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn coordinate(
    shared: &Arc<Shared>,
    locations: Vec<String>,
    mode: ScanMode,
    on_finished: impl FnOnce(Finished),
) {
    // Surplus workers sleep, so that raising the mode mid-scan is instant.
    let workers: Vec<_> = (0..max_threads())
        .filter_map(|index| {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name(format!("scan-{index}"))
                .stack_size(512 * 1024)
                .spawn(move || worker::run(&shared, index))
                .ok()
        })
        .collect();
    let started_any = !workers.is_empty();
    for handle in workers {
        // Workers catch their own panics.
        let _ = handle.join();
    }

    let cancelled = {
        let mut queue = shared.queue.lock();
        let cancelled = queue.state == State::Cancelled || !started_any;
        if !cancelled {
            queue.state = State::Finishing;
        }
        cancelled
    };
    {
        let mut identities = std::mem::take(&mut *shared.identities.lock());
        let mut tree = shared.tree.write();
        tree.deduplicate_hard_links(&mut identities);
        tree.shrink_to_fit();
    }
    shared.stopwatch.lock().pause();
    let duration = shared.stopwatch.lock().elapsed();
    let issues = shared.issues.lock().clone();
    let issue_count = shared.counters.issues.load(Ordering::Relaxed);
    on_finished(Finished {
        locations,
        tree: shared.tree.clone(),
        issues,
        issue_count,
        duration,
        mode,
        cancelled,
    });
    shared.queue.lock().state = if cancelled { State::Cancelled } else { State::Completed };
}

/// Drops duplicates and anything inside another selected location, which
/// would otherwise be counted twice.
fn normalize_locations(locations: Vec<String>) -> Vec<String> {
    let mut cleaned: Vec<String> = locations
        .into_iter()
        .map(|location| {
            let trimmed = location.replace('/', "\\").trim_end_matches('\\').to_owned();
            // `C:` alone means "current folder on C", so keep the separator.
            if trimmed.ends_with(':') { format!("{trimmed}\\") } else { trimmed }
        })
        .filter(|location| !location.is_empty())
        .collect();
    cleaned.sort_by_key(|location| location.to_lowercase());
    let mut kept: Vec<String> = Vec::with_capacity(cleaned.len());
    for location in cleaned {
        let lower = location.to_lowercase();
        let nested = kept.iter().any(|parent| {
            let parent = parent.to_lowercase();
            lower == parent
                || lower.strip_prefix(&parent).is_some_and(|rest| {
                    parent.ends_with('\\') || rest.starts_with('\\')
                })
        });
        if !nested {
            kept.push(location);
        }
    }
    kept
}
