//! Rejected promises nobody handled. QuickJS reports a rejection without a handler and later,
//! if a handler arrives, that it is handled after all; what is left after the microtasks is
//! an error, as in Node and Deno.

use std::cell::RefCell;
use std::rc::Rc;

use rquickjs::runtime::RejectionTracker;
use rquickjs::{Ctx, Persistent, Runtime, Value};

#[derive(Default)]
pub struct Rejections {
    unhandled: Vec<(Persistent<Value<'static>>, Persistent<Value<'static>>)>,
}

pub type SharedRejections = Rc<RefCell<Rejections>>;

pub fn track(runtime: &Runtime, rejections: SharedRejections) {
    // Typed up front, so the closure takes one lifetime for the context and both values.
    let tracker: RejectionTracker = Box::new(move |ctx, promise, reason, handled| {
        let mut table = rejections.borrow_mut();

        if handled {
            table
                .unhandled
                .retain(|(known, _)| known.clone().restore(&ctx).ok().as_ref() != Some(&promise));

            return;
        }

        table.unhandled.push((
            Persistent::save(&ctx, promise),
            Persistent::save(&ctx, reason),
        ));
    });

    runtime.set_host_promise_rejection_tracker(Some(tracker));
}

impl Rejections {
    pub fn clear(&mut self) {
        self.unhandled.clear();
    }

    /// The first unhandled rejection other than `except` (the main module's own promise,
    /// which is reported as the module's error instead).
    pub fn take<'js>(&mut self, ctx: &Ctx<'js>, except: Option<&Value<'js>>) -> Option<Value<'js>> {
        let entries = std::mem::take(&mut self.unhandled);

        let mut found = None;

        for (promise, reason) in entries {
            let promise = promise.restore(ctx).ok();

            if found.is_some() || promise.as_ref() == except {
                continue;
            }

            found = reason.restore(ctx).ok();
        }

        found
    }
}
