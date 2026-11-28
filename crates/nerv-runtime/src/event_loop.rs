//! The event loop. JS runs on the thread that calls `run`; the loop decides what runs next
//! and sleeps until then. There are no phases: whatever is due runs in order of its deadline,
//! and every callback is followed by the microtasks it queued (the engine does that).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use nerv_engine::{Engine, Scheduler, ScriptError};

#[derive(Default)]
struct Timers {
    // Ordered by deadline, then by id, so timers due at the same moment keep their order.
    queue: BTreeSet<(Instant, u64)>,
    active: HashMap<u64, Timer>,
}

struct Timer {
    deadline: Instant,
    interval: Option<Duration>,
}

#[derive(Default)]
pub struct EventLoop {
    timers: RefCell<Timers>,
}

impl Scheduler for EventLoop {
    fn set_timer(&self, id: u64, delay: Duration, repeat: bool) {
        let deadline = Instant::now() + delay;
        let mut timers = self.timers.borrow_mut();

        timers.queue.insert((deadline, id));
        timers.active.insert(
            id,
            Timer {
                deadline,
                interval: repeat.then_some(delay),
            },
        );
    }

    fn clear_timer(&self, id: u64) {
        let mut timers = self.timers.borrow_mut();

        let Some(timer) = timers.active.remove(&id) else {
            return;
        };

        timers.queue.remove(&(timer.deadline, id));
    }
}

impl EventLoop {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs the main module and then the loop until nothing is left to wait for.
    pub fn run(&self, engine: &mut impl Engine, main: &str) -> Result<(), ScriptError> {
        engine.run_main(main)?;

        let mut main_done = false;

        loop {
            check(engine, &mut main_done)?;

            let Some(next) = self.next_deadline() else {
                break;
            };

            let now = Instant::now();

            if next > now {
                std::thread::sleep(next - now);
            }

            self.fire_due(engine, &mut main_done)?;
        }

        if main_done {
            return Ok(());
        }

        Err(ScriptError::new(
            "the main module awaits something that can never happen: nothing is left to wait for",
        ))
    }

    /// Fires the timers due now, one by one. A timer set by one of them waits for the next
    /// round even with a zero delay, so a timer chain cannot starve the loop.
    fn fire_due(&self, engine: &mut impl Engine, main_done: &mut bool) -> Result<(), ScriptError> {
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
            timers.active.remove(&id);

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

    fn next_deadline(&self) -> Option<Instant> {
        self.timers
            .borrow()
            .queue
            .first()
            .map(|(deadline, _)| *deadline)
    }
}

/// After every turn: a failed main module or an unhandled rejection ends the program.
fn check(engine: &mut impl Engine, main_done: &mut bool) -> Result<(), ScriptError> {
    if !*main_done {
        match engine.main_result() {
            Some(Ok(())) => *main_done = true,
            Some(Err(error)) => return Err(error),
            None => {}
        }
    }

    match engine.take_unhandled_rejection() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
