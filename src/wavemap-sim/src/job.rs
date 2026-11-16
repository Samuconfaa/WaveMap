//! Background execution: progress, cancellation and a worker thread.
//!
//! The worker owns `Arc`s of immutable data (scene and request) and sends its result over a
//! channel; it never touches the project. Rows of the result grid are filled in parallel by a
//! rayon pool of `n - 1` threads (one core stays free for the UI), each row independent, so
//! the output does not depend on thread scheduling.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::degrade::{SimOutput, run_budgeted};
use crate::model_trait::{NO_ROUTER, PropagationModel, SimError, SimRequest};
use crate::scene::Scene;

/// Fraction of the rows after which the time projection is checked (architecture,
/// "Degradazione controllata").
pub const CHECK_FRACTION: f64 = 0.1;
/// Past this fraction of the rows a run is never stopped for the budget: finishing costs less
/// than starting again.
pub const LAST_STOP_FRACTION: f64 = 0.5;

/// Time watch of one run: the budget and when the run and its rows started.
#[derive(Debug, Clone, Copy)]
struct Watch {
    budget: Duration,
    started: Instant,
    rows_started: Option<Instant>,
}

/// Projected duration (s) of a run that spent `before_rows_s` before its first row and
/// `rows_s` on `done` of `total` rows.
pub fn projected_s(before_rows_s: f64, rows_s: f64, done: usize, total: usize) -> f64 {
    if done == 0 {
        return f64::INFINITY;
    }
    before_rows_s + rows_s * total as f64 / done as f64
}

/// True when a run with `done` of `total` rows is in the window where the projection decides
/// a restart: at least [`CHECK_FRACTION`] done, less than [`LAST_STOP_FRACTION`].
pub fn in_check_window(done: usize, total: usize) -> bool {
    let (d, t) = (done as f64, total as f64);
    total > 0 && d >= (CHECK_FRACTION * t).max(1.0) && d < LAST_STOP_FRACTION * t
}

/// Shared control block of a running job: cancellation flag, progress counters, the optional
/// time watch and the quality level in use.
#[derive(Debug, Default)]
pub struct JobControl {
    cancelled: AtomicBool,
    done: AtomicUsize,
    total: AtomicUsize,
    over_budget: AtomicBool,
    watch: Mutex<Option<Watch>>,
    level: AtomicU8,
    restarts: AtomicU8,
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
        if let Some(w) = self.lock_watch().as_mut() {
            w.rows_started = Some(Instant::now());
        }
    }

    /// Marks one work unit as done and, when a budget is watched, stops the run if its
    /// projected duration exceeds the budget (see [`in_check_window`]).
    pub fn tick(&self) {
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        let total = self.total.load(Ordering::Relaxed);
        if !in_check_window(done, total) {
            return;
        }
        let Some(w) = *self.lock_watch() else {
            return;
        };
        let Some(rows_started) = w.rows_started else {
            return;
        };
        let before = rows_started.duration_since(w.started).as_secs_f64();
        let rows = rows_started.elapsed().as_secs_f64();
        if projected_s(before, rows, done, total) > w.budget.as_secs_f64() {
            self.over_budget.store(true, Ordering::Relaxed);
        }
    }

    /// Starts watching the next run against `budget` (`None` stops watching). Clears a
    /// previous over-budget stop.
    pub fn watch_budget(&self, budget: Option<Duration>) {
        self.over_budget.store(false, Ordering::Relaxed);
        *self.lock_watch() = budget.map(|budget| Watch {
            budget,
            started: Instant::now(),
            rows_started: None,
        });
    }

    /// True when the watched run was stopped because it would exceed its budget.
    pub fn is_over_budget(&self) -> bool {
        self.over_budget.load(Ordering::Relaxed)
    }

    /// True when the run must stop at the next row: cancelled or over budget.
    pub fn should_stop(&self) -> bool {
        self.is_cancelled() || self.is_over_budget()
    }

    /// Records the quality level in use and the number of restarts so far (for the UI).
    pub fn set_level(&self, level: u8, restarts: u8) {
        self.level.store(level, Ordering::Relaxed);
        self.restarts.store(restarts, Ordering::Relaxed);
    }

    /// Quality level in use (0 = full quality).
    pub fn level(&self) -> u8 {
        self.level.load(Ordering::Relaxed)
    }

    /// Restarts at a lower level so far.
    pub fn restarts(&self) -> u8 {
        self.restarts.load(Ordering::Relaxed)
    }

    fn lock_watch(&self) -> std::sync::MutexGuard<'_, Option<Watch>> {
        // The watch holds plain data: a panic elsewhere cannot leave it inconsistent.
        self.watch.lock().unwrap_or_else(PoisonError::into_inner)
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
/// one row. Returns `Cancelled` if the control block was cancelled before every row was done,
/// `OverBudget` if the time watch stopped it.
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
                if ctl.should_stop() {
                    return;
                }
                fill(row, p, b);
                ctl.tick();
            });
    }
    if ctl.is_cancelled() {
        Err(SimError::Cancelled)
    } else if ctl.is_over_budget() {
        Err(SimError::OverBudget)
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
    receiver: Receiver<Result<SimOutput, SimError>>,
    thread: Option<JoinHandle<()>>,
    finished: bool,
}

impl JobHandle {
    /// Starts simulating `scene` with `model` on a worker thread backed by a rayon pool of
    /// `threads` threads (`None` = [`default_worker_threads`]). With `budgeted` the run keeps
    /// to the time budget of the settings by lowering the quality level (see
    /// [`crate::degrade`]); without it the settings are used as they are.
    pub fn spawn(
        model: Arc<dyn PropagationModel>,
        scene: Arc<Scene>,
        request: Arc<SimRequest>,
        threads: Option<usize>,
        budgeted: bool,
    ) -> Self {
        let control = Arc::new(JobControl::new());
        let (tx, receiver) = channel();
        let ctl = Arc::clone(&control);
        let n = threads.unwrap_or_else(default_worker_threads).max(1);
        let thread = std::thread::Builder::new()
            .name("wavemap-sim".into())
            .spawn(move || {
                let run = || run_budgeted(model.as_ref(), &scene, &request, &ctl, budgeted);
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
    pub fn try_result(&mut self) -> Option<Result<SimOutput, SimError>> {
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
    pub fn wait(mut self) -> Result<SimOutput, SimError> {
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

    #[test]
    fn projection_scales_the_rows_and_keeps_the_setup_time() {
        assert!((projected_s(2.0, 1.0, 10, 100) - 12.0).abs() < 1e-12);
        assert!(projected_s(0.0, 1.0, 0, 100).is_infinite());
        assert!(!in_check_window(9, 100));
        assert!(in_check_window(10, 100));
        assert!(in_check_window(49, 100));
        assert!(!in_check_window(50, 100));
        assert!(
            in_check_window(1, 4),
            "one row is the first check of a tiny grid"
        );
    }

    #[test]
    fn slow_rows_stop_a_watched_run_with_over_budget() {
        let ctl = JobControl::new();
        ctl.watch_budget(Some(Duration::from_millis(50)));
        // 40 rows x 10 ms on one thread is 400 ms, far over 50 ms: stop near 10%.
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .expect("pool");
        let r = pool.install(|| {
            fill_rows(2, 40, &ctl, |_, _, _| {
                std::thread::sleep(Duration::from_millis(10))
            })
        });
        assert_eq!(r.err(), Some(SimError::OverBudget));
        assert!(ctl.progress() < 0.2, "{}", ctl.progress());
        // Without a watch the same run completes.
        ctl.watch_budget(None);
        let r = pool.install(|| fill_rows(2, 4, &ctl, |_, _, _| {}));
        assert!(r.is_ok());
    }
}
