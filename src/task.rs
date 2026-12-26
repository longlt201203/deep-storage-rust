//! One-shot background jobs whose results the UI picks up when ready.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// A slot for at most one running job. Starting another cancels the first.
pub struct Task<T> {
    running: Option<(Receiver<T>, Arc<AtomicBool>)>,
}

impl<T> Default for Task<T> {
    fn default() -> Self {
        Self { running: None }
    }
}

impl<T: Send + 'static> Task<T> {
    /// `job` should return `None` soon after its flag becomes true.
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        job: impl FnOnce(&AtomicBool) -> Option<T> + Send + 'static,
    ) {
        self.cancel();
        let (sender, receiver) = channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("task".into()).spawn(move || {
            if let Some(result) = job(&flag) {
                // Nobody listens any more if the job was superseded.
                let _ = sender.send(result);
            }
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.running = Some((receiver, cancelled));
        }
    }

    pub fn cancel(&mut self) {
        if let Some((_, cancelled)) = self.running.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Returns the result once.
    pub fn poll(&mut self) -> Option<T> {
        let (receiver, _) = self.running.as_ref()?;
        match receiver.try_recv() {
            Ok(result) => {
                self.running = None;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.running = None;
                None
            }
        }
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        if let Some((_, cancelled)) = &self.running {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}
