//! The event loop. JS runs on the thread that calls `run`; ops run on Tokio's threads and
//! send their results back over a channel. The loop waits on that channel until the next
//! timer is due. There are no phases: what is due runs in deadline order, finished ops are
//! settled in one batch, and every callback is followed by the microtasks it queued (the
//! engine does that).

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;
use tokio::task::AbortHandle;

use nerv_engine::{Completion, Engine, OpCall, OpError, Scheduler, ScriptError, Stop};

use crate::ops;
use crate::resources::Resources;

#[derive(Default)]
struct Timers {
    // Ordered by deadline, then by id, so timers due at the same moment keep their order.
    queue: BTreeSet<(Instant, u64)>,
    active: HashMap<u64, Timer>,
    // Timers that keep the program alive; the unref'd ones are not counted.
    refed: usize,
}

struct Timer {
    deadline: Instant,
    interval: Option<Duration>,
    unref: bool,
}

impl Timers {
    /// Takes the timer out of the table, keeping the count of timers that hold the loop.
    fn remove(&mut self, id: u64) -> Option<Timer> {
        let timer = self.active.remove(&id)?;

        if !timer.unref {
            self.refed -= 1;
        }

        Some(timer)
    }
}

pub struct EventLoop {
    timers: RefCell<Timers>,
    // Made on the first op, so a script without IO starts no threads.
    io: Io,
    // Every op that has not been answered yet. The handle stops its task; an op that failed
    // before it started has none.
    pending: RefCell<HashMap<u64, Option<AbortHandle>>>,
    // The pending ops that do not keep the program alive: a wait for a signal.
    background: RefCell<HashSet<u64>>,
    done: Sender<Completion>,
    finished: Receiver<Completion>,
    // Results known at once (a wrong op name) skip Tokio but still arrive as completions.
    ready: RefCell<Vec<Completion>>,
    // Files and bodies left open between ops; what is still open closes with the loop.
    resources: Arc<Resources>,
    // A worker's: raised by its parent to end it, even while it waits.
    stop: OnceCell<Arc<std::sync::atomic::AtomicBool>>,
}

impl Default for EventLoop {
    fn default() -> Self {
        let (done, finished) = mpsc::channel();

        Self {
            timers: RefCell::default(),
            io: Io::default(),
            pending: RefCell::default(),
            background: RefCell::default(),
            done,
            finished,
            ready: RefCell::default(),
            resources: Arc::default(),
            stop: OnceCell::new(),
        }
    }
}

impl Drop for EventLoop {
    fn drop(&mut self) {
        self.io.shut_down();
    }
}

impl Scheduler for EventLoop {
    fn set_timer(&self, id: u64, delay: Duration, repeat: bool) {
        let deadline = Instant::now() + delay;
        let mut timers = self.timers.borrow_mut();

        timers.queue.insert((deadline, id));
        timers.refed += 1;
        timers.active.insert(
            id,
            Timer {
                deadline,
                interval: repeat.then_some(delay),
                unref: false,
            },
        );
    }

    fn clear_timer(&self, id: u64) {
        let mut timers = self.timers.borrow_mut();

        let Some(timer) = timers.remove(id) else {
            return;
        };

        timers.queue.remove(&(timer.deadline, id));
    }

    fn unref_timer(&self, id: u64) {
        let mut timers = self.timers.borrow_mut();

        let Some(timer) = timers.active.get_mut(&id).filter(|timer| !timer.unref) else {
            return;
        };

        timer.unref = true;
        timers.refed -= 1;
    }

    fn start_op(&self, call: OpCall) {
        let OpCall { id, name, args } = call;

        let future = match ops::start(&self.resources, &name, args) {
            Ok(future) => future,
            Err(error) => {
                self.pending.borrow_mut().insert(id, None);
                self.ready.borrow_mut().push(Completion {
                    id,
                    result: Err(error),
                });

                return;
            }
        };

        if name == ops::BACKGROUND_OP {
            self.background.borrow_mut().insert(id);
        }

        let done = self.done.clone();

        let task = self.io.handle().spawn(async move {
            // A panicking op must still answer, or its promise would wait for ever.
            let result = AssertUnwindSafe(future)
                .catch_unwind()
                .await
                .unwrap_or_else(|_| {
                    Err(OpError::new(
                        "EIO",
                        format!("EIO: op {name} failed: it panicked"),
                    ))
                });

            // The loop is gone only when the program has ended; nobody waits for the result.
            let _ = done.send(Completion { id, result });
        });

        self.pending
            .borrow_mut()
            .insert(id, Some(task.abort_handle()));
    }

    fn cancel_op(&self, id: u64) {
        let Some(task) = self.pending.borrow_mut().remove(&id) else {
            return;
        };

        self.background.borrow_mut().remove(&id);

        match task {
            Some(task) => task.abort(),
            None => self.ready.borrow_mut().retain(|ready| ready.id != id),
        }
    }
}

impl EventLoop {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ends the loop once `stop` is raised: a terminated worker's loop.
    pub fn stop_when(&self, stop: Arc<std::sync::atomic::AtomicBool>) {
        let _ = self.stop.set(stop);
    }

    fn stopped(&self) -> bool {
        self.stop
            .get()
            .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// The IO threads, for the host's sync calls that must register with them at once.
    pub fn io(&self) -> Io {
        self.io.clone()
    }

    pub fn resources(&self) -> Arc<Resources> {
        self.resources.clone()
    }

    /// Lets scripts on this loop start workers.
    pub fn set_launcher(&self, launcher: crate::worker::Launcher) {
        self.resources.set_launcher(launcher);
    }

    /// Takes a worker's messages from its parent as a resource; gives its id.
    pub fn adopt_inbox(
        &self,
        inbox: tokio::sync::mpsc::UnboundedReceiver<nerv_engine::Value>,
    ) -> u64 {
        self.resources.add(crate::resources::Resource::Inbox(inbox))
    }

    /// Runs the main module and then the loop until nothing is left to wait for, or until
    /// the script stops it. Timers and ops still waiting then are dropped with the loop.
    pub fn run(&self, engine: &mut impl Engine, main: &str) -> Result<(), Stop> {
        engine.run_main(main)?;

        let mut main_done = false;

        loop {
            check(engine, &mut main_done)?;

            if self.stopped() {
                return Err(Stop::Exit(0));
            }

            let next = self.next_deadline();

            if self.timers.borrow().refed == 0
                && self.pending.borrow().len() == self.background.borrow().len()
            {
                break;
            }

            let completions = self.answered(self.wait(next));

            if !completions.is_empty() {
                engine.complete_ops(completions)?;
                check(engine, &mut main_done)?;
            }

            self.fire_due(engine, &mut main_done)?;
        }

        if main_done {
            return Ok(());
        }

        Err(Stop::Error(ScriptError::new(
            "a promise is awaited that can never settle: nothing is left to wait for",
        )))
    }

    /// Fires the timers due now, one by one. A timer set by one of them waits for the next
    /// round even with a zero delay, so a timer chain cannot starve the loop.
    fn fire_due(&self, engine: &mut impl Engine, main_done: &mut bool) -> Result<(), Stop> {
        let now = Instant::now();
        let due: Vec<u64> = self
            .timers
            .borrow()
            .queue
            .iter()
            .take_while(|(deadline, _)| *deadline <= now)
            .map(|(_, id)| *id)
            .collect();

        for id in due {
            if !self.rearm(id) {
                continue;
            }

            engine.fire_timer(id)?;
            check(engine, main_done)?;
        }

        Ok(())
    }

    /// Takes a due timer off the queue, putting an interval back for its next run. Returns
    /// false when an earlier callback of this round cleared it.
    fn rearm(&self, id: u64) -> bool {
        let mut timers = self.timers.borrow_mut();

        let Some(timer) = timers.active.get(&id) else {
            return false;
        };

        let deadline = timer.deadline;
        let interval = timer.interval;

        timers.queue.remove(&(deadline, id));

        let Some(interval) = interval else {
            timers.remove(id);

            return true;
        };

        // Measured from the planned deadline, so a slow callback does not make it drift.
        let next = (deadline + interval).max(Instant::now());

        timers.queue.insert((next, id));

        if let Some(timer) = timers.active.get_mut(&id) {
            timer.deadline = next;
        }

        true
    }

    /// Waits for finished ops until `deadline` (or for good when no timer is set), then
    /// takes every result that is already there, so they cross into JS together.
    fn wait(&self, deadline: Option<Instant>) -> Vec<Completion> {
        let mut completions = std::mem::take(&mut *self.ready.borrow_mut());

        if completions.is_empty()
            && !self.pending.borrow().is_empty()
            && let Some(first) = self.receive(deadline)
        {
            completions.push(first);
        }

        if completions.is_empty() && self.pending.borrow().is_empty() {
            sleep_until(self.waking_deadline(deadline));
        }

        completions.extend(self.finished.try_iter());

        completions
    }

    /// The completions of ops that are still wanted, which stop being pending here. One that
    /// was cancelled after its result had been sent is dropped.
    fn answered(&self, completions: Vec<Completion>) -> Vec<Completion> {
        let mut pending = self.pending.borrow_mut();
        let mut background = self.background.borrow_mut();

        completions
            .into_iter()
            .filter(|completion| {
                background.remove(&completion.id);

                pending.remove(&completion.id).is_some()
            })
            .collect()
    }

    /// A loop that can be stopped from outside wakes now and then to look.
    fn waking_deadline(&self, deadline: Option<Instant>) -> Option<Instant> {
        match (deadline, self.stop.get()) {
            (_, None) => deadline,
            (Some(deadline), Some(_)) => Some(deadline.min(Instant::now() + STOP_CHECK)),
            (None, Some(_)) => Some(Instant::now() + STOP_CHECK),
        }
    }

    fn receive(&self, deadline: Option<Instant>) -> Option<Completion> {
        let deadline = self.waking_deadline(deadline);

        let Some(deadline) = deadline else {
            return self.finished.recv().ok();
        };

        let timeout = deadline.saturating_duration_since(Instant::now());

        // A timeout means a timer is due; the channel never closes while the loop holds a sender.
        self.finished.recv_timeout(timeout).ok()
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.timers
            .borrow()
            .queue
            .first()
            .map(|(deadline, _)| *deadline)
    }
}

/// The IO threads, started on first use. The host's sync calls share them: a signal handler,
/// say, must be in place before the call returns, as in Node.
#[derive(Clone, Default)]
pub struct Io(Rc<RefCell<Option<tokio::runtime::Runtime>>>);

impl Io {
    pub fn handle(&self) -> tokio::runtime::Handle {
        self.0
            .borrow_mut()
            .get_or_insert_with(start_io)
            .handle()
            .clone()
    }

    /// Dropping the runtime would wait for the blocking threads, so an exit in the middle
    /// of hashing a big file would wait for the hash; they are left to finish.
    fn shut_down(&self) {
        if let Some(runtime) = self.0.borrow_mut().take() {
            runtime.shutdown_background();
        }
    }
}

fn start_io() -> tokio::runtime::Runtime {
    let mut builder = tokio::runtime::Builder::new_multi_thread();

    // The IO threads only wait on sockets and hand work on; with one per core they take the
    // CPU from the JS thread, which does the real work. Heavy ops go to the blocking pool,
    // which has its own threads.
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        builder.worker_threads(IO_THREADS);
    }

    builder
        .enable_all()
        .thread_name("nerv-io")
        .build()
        // Without threads there is no IO at all; nothing sensible can go on.
        .expect("the IO threads start")
}

// Measured on a 4-core machine serving HTTP: 2 threads gave 25% more requests than 8.
const IO_THREADS: usize = 2;

// How often a worker's loop that waits looks whether it was terminated.
const STOP_CHECK: Duration = Duration::from_millis(50);

fn sleep_until(deadline: Option<Instant>) {
    let Some(deadline) = deadline else {
        return;
    };

    let now = Instant::now();

    if deadline > now {
        std::thread::sleep(deadline - now);
    }
}

/// After every turn: a failed main module or an unhandled rejection ends the program.
fn check(engine: &mut impl Engine, main_done: &mut bool) -> Result<(), Stop> {
    if !*main_done {
        match engine.main_result() {
            Some(Ok(())) => *main_done = true,
            Some(Err(error)) => return Err(Stop::Error(error)),
            None => {}
        }
    }

    engine.check_rejections()
}
