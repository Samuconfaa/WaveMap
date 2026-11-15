//! Background execution: progress, cancellation and a worker thread.
//!
//! The worker owns `Arc`s of immutable data (scene and request) and sends its result over a
//! channel; it never touches the project. Rows of the result grid are filled in parallel by a
//! rayon pool of `n - 1` threads (one core stays free for the UI), each row independent, so
//! the output does not depend on thread scheduling.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::JoinHandle;

use rayon::prelude::*;

use crate::model_trait::{FloorResult, NO_ROUTER, PropagationModel, SimError, SimRequest};
use crate::scene::Scene;

/// Shared control block of a running job: cancellation flag and progress counters.
#[derive(Debug, Default)]
pub struct JobControl {
    cancelled: AtomicBool,
    done: AtomicUsize,
    total: AtomicUsize,
}

impl JobControl {
    /// New control block, not cancelled, progress 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the job to stop. It stops at the next row boundary.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// True once [`JobControl::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Declares the number of work units (rows) and resets the counter.
    pub fn set_total(&self, total: usize) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    /// Marks one work unit as done.
    pub fn tick(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    /// Progress in `[0, 1]`, monotonically non-decreasing while a job runs.
    pub fn progress(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        let done = self.done.load(Ordering::Relaxed).min(total);
        done as f32 / total as f32
    }
}

/// Fills a `cols x rows` result grid row by row in parallel. `fill(row, power, best)` writes
/// one row. Returns `Cancelled` if the control block was cancelled before every row was done.
pub fn fill_rows<F>(
    cols: usize,
    rows: usize,
    ctl: &JobControl,
    fill: F,
) -> Result<(Vec<f32>, Vec<u16>), SimError>
where
    F: Fn(usize, &mut [f32], &mut [u16]) + Sync,
{
    ctl.set_total(rows);
    let mut power = vec![0.0f32; cols * rows];
    let mut best = vec![NO_ROUTER; cols * rows];
    if cols > 0 {
        power
            .par_chunks_mut(cols)
            .zip(best.par_chunks_mut(cols))
            .enumerate()
            .for_each(|(row, (p, b))| {
                if ctl.is_cancelled() {
                    return;
                }
                fill(row, p, b);
                ctl.tick();
            });
    }
    if ctl.is_cancelled() {
        Err(SimError::Cancelled)
    } else {
        Ok((power, best))
    }
}

/// Number of worker threads: all cores but one, at least one.
pub fn default_worker_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .saturating_sub(1)
        .max(1)
}

/// A simulation running on its own thread.
pub struct JobHandle {
    control: Arc<JobControl>,
    receiver: Receiver<Result<FloorResult, SimError>>,
    thread: Option<JoinHandle<()>>,
    finished: bool,
}

impl JobHandle {
    /// Starts simulating `scene` with `model` on a worker thread backed by a rayon pool of
    /// `threads` threads (`None` = [`default_worker_threads`]).
    pub fn spawn(
        model: Arc<dyn PropagationModel>,
        scene: Arc<Scene>,
        request: Arc<SimRequest>,
        threads: Option<usize>,
    ) -> Self {
        let control = Arc::new(JobControl::new());
        let (tx, receiver) = channel();
        let ctl = Arc::clone(&control);
        let n = threads.unwrap_or_else(default_worker_threads).max(1);
        let thread = std::thread::Builder::new()
            .name("wavemap-sim".into())
            .spawn(move || {
                let run = || model.simulate_floor(&scene, &request, &ctl);
                let result = match rayon::ThreadPoolBuilder::new().num_threads(n).build() {
                    Ok(pool) => pool.install(run),
                    Err(_) => run(),
                };
                // The receiver may be gone (window closed): nothing to report then.
                let _ = tx.send(result);
            })
            .ok();
        Self {
            control,
            receiver,
            thread,
            finished: false,
        }
    }

    /// Control block (progress and cancellation).
    pub fn control(&self) -> &JobControl {
        &self.control
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.control.cancel();
    }

    /// The result, once the job has ended; `None` while it runs (and after the result was
    /// already taken). A worker that died without a result gives [`SimError::WorkerLost`].
    pub fn try_result(&mut self) -> Option<Result<FloorResult, SimError>> {
        if self.finished {
            return None;
        }
        match self.receiver.try_recv() {
            Ok(r) => {
                self.finished = true;
                Some(r)
            }
            Err(TryRecvError::Empty) if self.thread.is_some() => None,
            Err(_) => {
                self.finished = true;
                Some(Err(SimError::WorkerLost))
            }
        }
    }

    /// Blocks until the job ends.
    pub fn wait(mut self) -> Result<FloorResult, SimError> {
        let r = self.receiver.recv().unwrap_or(Err(SimError::WorkerLost));
        self.finished = true;
        r
    }
}

impl Drop for JobHandle {
    fn drop(&mut self) {
        // Dropping a handle abandons the job: stop it and let the thread finish on its own.
        self.control.cancel();
        if let Some(t) = self.thread.take() {
            drop(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn progress_counts_rows() {
        let ctl = JobControl::new();
        let (p, b) = fill_rows(4, 10, &ctl, |row, p, b| {
            p.fill(row as f32);
            b.fill(1);
        })
        .expect("not cancelled");
        assert_eq!(p.len(), 40);
        assert_eq!(b.len(), 40);
        assert!((ctl.progress() - 1.0).abs() < 1e-6);
        assert_eq!(p[4 * 7], 7.0);
    }

    #[test]
    fn cancel_before_start_is_reported() {
        let ctl = JobControl::new();
        ctl.cancel();
        let r = fill_rows(4, 10, &ctl, |_, _, _| {});
        assert_eq!(r.err(), Some(SimError::Cancelled));
    }

    #[test]
    fn cancel_mid_run_stops_within_a_second() {
        let ctl = Arc::new(JobControl::new());
        let c2 = Arc::clone(&ctl);
        let worker = std::thread::spawn(move || {
            // 2000 rows x 5 ms on a small pool would take far longer than the test allows.
            fill_rows(8, 2000, &c2, |_, _, _| {
                std::thread::sleep(Duration::from_millis(5))
            })
        });
        while ctl.progress() <= 0.0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let t0 = Instant::now();
        ctl.cancel();
        let r = worker.join().expect("worker thread");
        assert_eq!(r.err(), Some(SimError::Cancelled));
        assert!(t0.elapsed() < Duration::from_secs(1));
        assert!(ctl.progress() < 1.0);
    }
}
