//! Stitch planning off the UI thread, for designs big enough to need it.
//!
//! Edits hand the work to a worker thread with its own [`PlanCache`], and
//! wait for it as long as a small design takes, a few milliseconds (what
//! you see is always the plan of what's there). One not back within
//! [`SLOW_MS`] is let run, and the next ones aren't waited for: the window
//! keeps showing the last plan and swaps the new one in when it's done.
//! (How long a plan takes isn't known until it's made: one edit can turn a
//! quick design into a slow one.) Only the latest request matters: the
//! worker skips any it's already behind on.
//!
//! The window that keeps the editor says how it's woken when a plan is
//! ready (a [`Wake`]) and what the time is (for a plan held for a pause in
//! editing): nothing here knows how it draws.

use crate::checks::{self, Issue};
use crate::design::{Design, PlanCache, PlanOptions};
use crate::svg::Shape;
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};

/// A plan slower than this (ms) moves planning to the worker. Under this,
/// a plan fits in a frame beside drawing it; over it, every edit (each
/// keystroke, each slider step) would stall the UI for that long.
pub const SLOW_MS: f64 = 12.0;

/// With no stitches on show, how long after an edit they're planned,
/// seconds: another edit by then, and it's that long after that one.
pub const PAUSE: f64 = 0.4;

/// How the window is woken when a plan comes back from the worker (to
/// take it in and draw it). Called on the worker's thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What the worker is asked to plan.
pub struct Job {
    pub name: String,
    pub shapes: Vec<Shape>,
    pub opt: PlanOptions,
    pub hoop: crate::hoop::Hoop,
    /// The cloth's color, for what a thread in the open lies on.
    pub cloth: [u8; 3],
}

/// A plan the worker made.
pub struct Done {
    /// The plan, or what went wrong (an internal error: the last plan stays).
    pub result: Result<(Design, Vec<Issue>), String>,
    pub ms: f64,
}

/// What came back from the worker since it was last asked.
pub enum Taken {
    Nothing,
    /// The plan for the newest request.
    Plan(Done),
    /// The worker ended (it can't have, short of running out of memory):
    /// whether a plan was still owed, to be asked for again.
    WorkerGone { was_pending: bool },
}

/// What a caught panic said.
pub fn panic_text(e: &Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "internal error".into())
}

/// While a slow plan runs, keep at most one more document snapshot.
/// A full channel means the worker already has a notification to read it.
#[derive(Default)]
struct LatestJob(Mutex<Option<(u64, Job)>>);

impl LatestJob {
    fn send(&self, wake: &SyncSender<()>, generation: u64, job: Job) -> bool {
        *self.0.lock().unwrap() = Some((generation, job));
        match wake.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => true,
            Err(TrySendError::Disconnected(())) => {
                self.take();
                false
            }
        }
    }

    fn take(&self) -> Option<(u64, Job)> {
        self.0.lock().unwrap().take()
    }
}

pub struct Planner {
    jobs: Option<SyncSender<()>>,
    latest: Arc<LatestJob>,
    done: Option<Receiver<(u64, Done)>>,
    /// The plan [`Planner::wait`] saw come back, for [`Planner::take`].
    came: Option<Done>,
    /// The generation of the newest request (results from older ones are dropped).
    generation: u64,
    /// A request is out and not back yet.
    pub pending: bool,
    /// `pending`, but not asked for yet: an edit's plan waiting for a
    /// pause (see [`PAUSE`]), and when that's over, by the window's clock.
    held: Option<f64>,
    /// The last plan was slow: plan in the background from now on.
    pub slow: bool,
    /// The last plan asked of the worker failed: what's shown (and
    /// checked) is from before the edit it was for.
    pub failed: bool,
    /// Go by how long plans take, as the app does. Tests turn it off: then
    /// plans are made where the test reads them straight away, unless it
    /// sets `slow` itself (a debug build on a busy machine is slow at
    /// random, and the plan would still be with the worker).
    pub timed: bool,
}

impl Default for Planner {
    fn default() -> Self {
        Planner {
            jobs: None,
            latest: Arc::default(),
            done: None,
            came: None,
            generation: 0,
            pending: false,
            held: None,
            slow: false,
            failed: false,
            timed: true,
        }
    }
}

impl Planner {
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// When a held plan is to be asked for, by the window's clock.
    pub fn held_until(&self) -> Option<f64> {
        self.held
    }

    /// Hold the plan of an edit until `until` (the window's clock): one
    /// out now is of the document before the edit.
    pub fn hold(&mut self, until: f64) {
        self.generation += 1;
        self.pending = true;
        self.held = Some(until);
        self.latest.take();
    }

    /// A held plan is to be asked for at the next chance, not after a pause.
    pub fn release(&mut self) {
        if self.held.is_some() {
            self.held = Some(f64::NEG_INFINITY);
        }
    }

    /// Nothing is held any more: it's being asked for (or made) now.
    pub fn unhold(&mut self) {
        self.held = None;
    }

    fn start(&mut self, wake: Wake) {
        let (job_tx, job_rx) = mpsc::sync_channel::<()>(1);
        let latest = self.latest.clone();
        let (done_tx, done_rx) = mpsc::channel::<(u64, Done)>();
        std::thread::Builder::new()
            .name("stitch-planner".into())
            .spawn(move || {
                let mut cache = PlanCache::default();
                while job_rx.recv().is_ok() {
                    // Superseded jobs can leave a notification behind.
                    let Some((generation, job)) = latest.take() else { continue };
                    let t = std::time::Instant::now();
                    let result = crate::design::caught(|| {
                        let design =
                            crate::design::plan_cached(&job.name, &job.shapes, &job.opt, &mut cache);
                        let issues =
                            checks::check(&job.shapes, &design, &job.opt, Some(job.hoop), job.cloth);
                        (design, issues)
                    })
                    .map_err(|e| panic_text(&e));
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    if done_tx.send((generation, Done { result, ms })).is_err() {
                        return;
                    }
                    wake();
                }
            })
            .ok();
        self.jobs = Some(job_tx);
        self.done = Some(done_rx);
    }

    /// Send `job` to the worker (started, woken by `wake`, if it isn't
    /// yet). False when there's no worker to take it: plan it here.
    pub fn send(&mut self, job: Job, wake: impl FnOnce() -> Wake) -> bool {
        self.held = None;
        self.came = None;
        if self.jobs.is_none() {
            self.start(wake());
        }
        self.generation += 1;
        let sent = self
            .jobs
            .as_ref()
            .is_some_and(|tx| self.latest.send(tx, self.generation, job));
        if sent {
            self.pending = true;
        } else {
            self.jobs = None;
        }
        sent
    }

    /// There's a worker, to be sent a plan without saying how it wakes the
    /// window.
    pub fn started(&self) -> bool {
        self.jobs.is_some()
    }

    /// Wait for the plan just asked for, no longer than `ms`: whether
    /// there's something for [`Planner::take`].
    pub fn wait(&mut self, ms: f64) -> bool {
        let Some(rx) = &self.done else { return true };
        let start = std::time::Instant::now();
        let most = std::time::Duration::from_secs_f64(ms / 1000.0);
        loop {
            match rx.recv_timeout(most.saturating_sub(start.elapsed())) {
                Ok((g, d)) if g == self.generation => {
                    self.came = Some(d);
                    return true;
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
            }
        }
    }

    /// What the worker has sent back: the newest plan, if it's for the
    /// newest request.
    pub fn take(&mut self) -> Taken {
        if let Some(d) = self.came.take() {
            self.pending = false;
            return Taken::Plan(d);
        }
        let Some(rx) = &self.done else {
            return Taken::Nothing;
        };
        let mut newest = None;
        let gone = loop {
            match rx.try_recv() {
                Ok((g, d)) if g == self.generation => newest = Some(d),
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => break false,
                Err(mpsc::TryRecvError::Disconnected) => break true,
            }
        };
        if gone {
            self.jobs = None;
            self.done = None;
            self.latest.take();
            let was_pending = std::mem::take(&mut self.pending);
            return Taken::WorkerGone { was_pending };
        }
        match newest {
            Some(d) => {
                self.pending = false;
                Taken::Plan(d)
            }
            None => Taken::Nothing,
        }
    }

    /// A plan took `ms`: a slow one sends the next ones to the worker.
    pub fn took(&mut self, ms: f64) {
        if !self.timed {
            self.slow = false;
            return;
        }
        self.slow = ms > SLOW_MS;
    }

    /// The next plan may be slow, however quick the last one was (the
    /// text has a new font, say): it's the worker's.
    pub fn expect_slow(&mut self) {
        if self.timed {
            self.slow = true;
        }
    }

    /// A document came to the front: whether its plans are slow.
    pub fn entered(&mut self, slow: bool) {
        if self.timed {
            self.slow = slow;
        }
    }

    /// A synchronous plan was just made: anything still out is stale.
    pub fn superseded(&mut self) {
        self.came = None;
        self.generation += 1;
        self.pending = false;
        self.held = None;
        self.latest.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn the_worker_plans_and_wakes_whoever_asked() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect x="5" y="5" width="30" height="30" fill="#c03030"/></svg>"##;
        let doc = Document::from_svg(svg, "t", None).unwrap();
        let woken = Arc::new(AtomicUsize::new(0));
        let mut planner = Planner::default();
        let job = || Job {
            name: doc.name.clone(),
            shapes: doc.shapes.clone(),
            opt: doc.plan_options(),
            hoop: crate::hoop::Hoop::rect(100.0, 100.0),
            cloth: doc.settings.cloth,
        };
        let w = woken.clone();
        assert!(planner.send(job(), move || Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        })));
        assert!(planner.pending);
        let start = std::time::Instant::now();
        let done = loop {
            match planner.take() {
                Taken::Plan(d) => break d,
                Taken::Nothing if start.elapsed().as_secs() < 30 => {
                    std::thread::sleep(std::time::Duration::from_millis(5))
                }
                _ => panic!("no plan back"),
            }
        };
        let (design, _) = done.result.expect("a plan");
        assert!(design.stitch_count() > 0);
        assert!(!planner.pending);
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn edits_replace_the_queued_snapshot_without_waiting_for_the_worker() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut planner = Planner { jobs: Some(tx), ..Planner::default() };
        let send = |p: &mut Planner, n: usize| {
            let job = Job {
                name: n.to_string(),
                shapes: vec![],
                opt: PlanOptions::default(),
                hoop: crate::hoop::Hoop::rect(100.0, 100.0),
                cloth: [255; 3],
            };
            p.send(job, || unreachable!())
        };
        for n in 1..=100 {
            assert!(send(&mut planner, n));
        }
        assert_eq!(rx.try_recv(), Ok(()));
        assert_eq!(planner.latest.take().unwrap().1.name, "100");
        assert!(rx.try_recv().is_err());
        assert!(send(&mut planner, 101));
        planner.superseded();
        assert!(planner.latest.take().is_none());
        drop(rx);
        assert!(!send(&mut planner, 102));
        assert!(planner.latest.take().is_none());
    }

    #[test]
    fn a_plan_asked_for_again_drops_the_older_one() {
        let mut planner = Planner::default();
        planner.hold(1.0);
        assert_eq!(planner.held_until(), Some(1.0));
        planner.release();
        assert_eq!(planner.held_until(), Some(f64::NEG_INFINITY));
        planner.superseded();
        assert!(!planner.is_held() && !planner.pending);
    }
}
