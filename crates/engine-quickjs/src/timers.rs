//! setTimeout and setInterval: callbacks stay here, deadlines live in the runtime's loop.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use nerv_engine::Scheduler;
use rquickjs::function::{Opt, Rest};
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{Coerced, Ctx, Error, Exception, Function, JsLifetime, Persistent, Result, Value};

/// The engine module that exports `unrefTimer(id)`: the runtime's own JS uses it for timers
/// that must not keep the program alive. Scripts get no `unref` on the id `setTimeout` returns.
pub const MODULE: &str = "nerv:internal/timers";

struct Timer {
    callback: Persistent<Function<'static>>,
    args: Vec<Persistent<Value<'static>>>,
    repeat: bool,
}

/// Timers waiting to fire, shared by the JS functions and `QuickJs::fire_timer`.
#[derive(Default)]
pub struct Timers {
    next_id: u64,
    waiting: HashMap<u64, Timer>,
}

pub type SharedTimers = Rc<RefCell<Timers>>;

/// A due timer, taken out of the table before it runs; an interval goes back in first.
pub struct Due {
    pub callback: Persistent<Function<'static>>,
    pub args: Vec<Persistent<Value<'static>>>,
}

impl Timers {
    pub fn clear(&mut self) {
        self.waiting.clear();
    }

    pub fn take_due(&mut self, id: u64) -> Option<Due> {
        let timer = self.waiting.get(&id)?;
        let due = Due {
            callback: timer.callback.clone(),
            args: timer.args.clone(),
        };

        if !timer.repeat {
            self.waiting.remove(&id);
        }

        Some(due)
    }
}

struct TimersUserData {
    timers: SharedTimers,
    scheduler: Rc<dyn Scheduler>,
}

unsafe impl<'js> JsLifetime<'js> for TimersUserData {
    type Changed<'to> = TimersUserData;
}

pub struct TimersModule;

impl ModuleDef for TimersModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("unrefTimer")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        exports.export(
            "unrefTimer",
            Function::new(ctx.clone(), unref_timer)?.with_name("unrefTimer")?,
        )?;

        Ok(())
    }
}

fn unref_timer(ctx: Ctx<'_>, id: Value<'_>) -> Result<()> {
    let data = ctx
        .userdata::<TimersUserData>()
        .ok_or_else(|| Exception::throw_internal(&ctx, "timers are not installed"))?;

    let Some(id) = timer_id(&id) else {
        return Ok(());
    };

    if data.timers.borrow().waiting.contains_key(&id) {
        data.scheduler.unref_timer(id);
    }

    Ok(())
}

pub fn install(ctx: &Ctx<'_>, timers: SharedTimers, scheduler: Rc<dyn Scheduler>) -> Result<()> {
    ctx.store_userdata(TimersUserData {
        timers: timers.clone(),
        scheduler: scheduler.clone(),
    })
    .map_err(|_| Exception::throw_internal(ctx, "timers were installed twice"))?;

    let globals = ctx.globals();

    for (name, repeat) in [("setTimeout", false), ("setInterval", true)] {
        let timers = timers.clone();
        let scheduler = scheduler.clone();
        // One Rest argument: a closure cannot tie several JS arguments to one lifetime.
        let set = move |args: Rest<Value<'_>>| {
            let mut args = args.0.into_iter();

            let Some(callback) = args.next() else {
                return Err(Error::MissingArgs {
                    expected: 1,
                    given: 0,
                });
            };

            let delay = args.next();

            set_timer(
                &callback.ctx().clone(),
                &timers,
                scheduler.as_ref(),
                callback,
                delay,
                args.collect(),
                repeat,
            )
        };

        globals.set(name, Function::new(ctx.clone(), set)?.with_name(name)?)?;
    }

    // Browsers let either clear function cancel either kind of timer, and so does nerv.
    for name in ["clearTimeout", "clearInterval"] {
        let timers = timers.clone();
        let scheduler = scheduler.clone();
        let clear = move |id: Opt<Value<'_>>| {
            let Some(id) = id.0.and_then(|value| timer_id(&value)) else {
                return;
            };

            if timers.borrow_mut().waiting.remove(&id).is_some() {
                scheduler.clear_timer(id);
            }
        };

        globals.set(name, Function::new(ctx.clone(), clear)?.with_name(name)?)?;
    }

    Ok(())
}

fn set_timer<'js>(
    ctx: &Ctx<'js>,
    timers: &SharedTimers,
    scheduler: &dyn Scheduler,
    callback: Value<'js>,
    delay: Option<Value<'js>>,
    args: Vec<Value<'js>>,
    repeat: bool,
) -> Result<u64> {
    let Some(callback) = callback.into_function() else {
        return Err(Exception::throw_type(
            ctx,
            "the callback must be a function",
        ));
    };

    let delay = delay_of(delay)?;
    let timer = Timer {
        callback: Persistent::save(ctx, callback),
        args: args
            .into_iter()
            .map(|arg| Persistent::save(ctx, arg))
            .collect(),
        repeat,
    };

    let mut table = timers.borrow_mut();

    table.next_id += 1;

    let id = table.next_id;

    table.waiting.insert(id, timer);
    scheduler.set_timer(id, delay, repeat);

    Ok(id)
}

// As in browsers: a missing, negative or non-numeric delay means "as soon as possible".
fn delay_of(delay: Option<Value<'_>>) -> Result<Duration> {
    let Some(delay) = delay else {
        return Ok(Duration::ZERO);
    };

    let millis = delay.get::<Coerced<f64>>()?.0;

    if !millis.is_finite() || millis <= 0.0 {
        return Ok(Duration::ZERO);
    }

    // As browsers and Node: a delay past the 32-bit millisecond range means
    // the longest timer, not an overflow.
    let millis = millis.min(2_147_483_647.0);

    Ok(Duration::from_secs_f64(millis / 1000.0))
}

fn timer_id(value: &Value<'_>) -> Option<u64> {
    let number = value.as_number()?;

    (number >= 1.0 && number.fract() == 0.0).then_some(number as u64)
}
