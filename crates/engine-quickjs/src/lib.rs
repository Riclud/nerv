//! QuickJS-ng behind nerv's engine trait. Everything that touches the engine lives here.

mod console;
mod control;
mod globals;
mod inspect;
mod json;
mod jsnum;
mod modules;
mod ops;
mod rejections;
mod script;
mod stack;
mod text;
mod timers;
mod render;
mod tree_buffer;
#[cfg_attr(not(test), allow(dead_code))]
mod tree_diff;
mod ui;

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nerv_engine::{Completion, Engine, Modules, Output, Scheduler, ScriptError, Stop, SyncOps};
use rquickjs::module::{Module, WriteOptions};
use rquickjs::promise::PromiseState;
use rquickjs::{Context, Ctx, Error, Persistent, Promise, Runtime, Value};

use crate::control::{Origin, SharedControl};
use crate::ops::SharedOps;
use crate::rejections::SharedRejections;
use crate::timers::SharedTimers;

/// What the runtime hands to the engine when it is made.
pub struct Embedding {
    pub output: Output,
    pub modules: Rc<dyn Modules>,
    pub scheduler: Rc<dyn Scheduler>,
    pub sync_ops: Rc<dyn SyncOps>,
    /// Raised from another thread to stop the script where it is, even in a busy loop: how
    /// a worker is terminated. `None` when nothing may stop it that way.
    pub interrupt: Option<Arc<AtomicBool>>,
}

pub struct QuickJs {
    // Persistent values and the context belong to the runtime, so they go first.
    main: Option<Persistent<Promise<'static>>>,
    timers: SharedTimers,
    ops: SharedOps,
    rejections: SharedRejections,
    control: SharedControl,
    context: Context,
    _runtime: Runtime,
    modules: Rc<dyn Modules>,
}

/// Puts `Name: message` in front of the frames of `error.stack`, as Node and Bun have it.
const STACK: &str = include_str!("js/stack.js");

impl QuickJs {
    pub fn new(embedding: Embedding) -> Result<Self, ScriptError> {
        let Embedding {
            output,
            modules,
            scheduler,
            sync_ops,
            interrupt,
        } = embedding;

        let runtime = Runtime::new().map_err(engine_error)?;

        if let Some(interrupt) = interrupt {
            // QuickJS asks now and then while it runs; a raised flag ends the script with an
            // error no catch sees.
            runtime
                .set_interrupt_handler(Some(Box::new(move || interrupt.load(Ordering::Relaxed))));
        }
        let timers = SharedTimers::default();
        let ops = SharedOps::default();
        let rejections = SharedRejections::default();
        let control = SharedControl::default();

        runtime.set_loader(
            modules::HostResolver::new(modules.clone()),
            modules::HostLoader::new(modules.clone()),
        );
        rejections::track(&runtime, rejections.clone());

        let context = Context::full(&runtime).map_err(engine_error)?;

        context.with(|ctx| {
            console::install(&ctx, output, modules.clone())
                .and_then(|()| text::install(&ctx))
                .and_then(|()| ctx.eval::<(), _>(STACK))
                .and_then(|()| script::install(&ctx, modules.clone()))
                .and_then(|()| timers::install(&ctx, timers.clone(), scheduler.clone()))
                .and_then(|()| ops::install(&ctx, ops.clone(), scheduler, sync_ops))
                .and_then(|()| control::install(&ctx, control.clone()))
                .map_err(|err| failure(&ctx, err, modules.as_ref()))
        })?;

        Ok(Self {
            main: None,
            timers,
            ops,
            rejections,
            control,
            context,
            _runtime: runtime,
            modules,
        })
    }

    /// Runs `work`, then the microtasks it queued, and renders any exception for the user.
    /// Once the script has called `exit`, nothing runs and every turn answers `Stop::Exit`.
    fn turn<T>(&self, work: impl FnOnce(&Ctx<'_>) -> rquickjs::Result<T>) -> Result<T, Stop> {
        self.exited()?;

        let modules = self.modules.as_ref();

        self.context.with(|ctx| {
            let value = work(&ctx).map_err(|err| self.stop(&ctx, err, modules))?;

            drain_jobs(&ctx).map_err(|err| self.stop(&ctx, err, modules))?;
            self.exited()?;

            Ok(value)
        })
    }

    fn exited(&self) -> Result<(), Stop> {
        match self.control.borrow().exit_code() {
            Some(code) => Err(Stop::Exit(code)),
            None => Ok(()),
        }
    }

    fn stop(&self, ctx: &Ctx<'_>, err: Error, modules: &dyn Modules) -> Stop {
        let Some(code) = self.control.borrow().exit_code() else {
            return Stop::Error(failure(ctx, err, modules));
        };

        // The exit error is still pending in the context; it is taken so nothing sees it.
        if matches!(err, Error::Exception) {
            let _ = ctx.catch();
        }

        Stop::Exit(code)
    }
}

/// An exception `result` carries goes to the uncaught handler when the script set one.
fn to_handler(
    ctx: &Ctx<'_>,
    control: &SharedControl,
    result: rquickjs::Result<()>,
    origin: Origin,
) -> rquickjs::Result<()> {
    let handler = control.borrow().handler();

    let (Err(Error::Exception), Some(handler)) = (&result, handler) else {
        return result;
    };

    if control.borrow().exit_code().is_some() {
        return result;
    }

    let reason = ctx.catch();

    handler.restore(ctx)?.call((reason, origin.name()))
}

impl QuickJs {
    /// Compiles the main module to bytecode without running it: the buffer
    /// `bytecode_file_name` names, for the code `Modules::load` gave.
    pub fn compile_main(&mut self, name: &str) -> Result<(String, Vec<u8>), ScriptError> {
        let code = self.modules.load(name).map_err(ScriptError::new)?;
        let modules = self.modules.clone();

        let bytecode = self.context.with(|ctx| {
            let compiled = modules::declare(&ctx, name, code.clone(), true)
                .and_then(|module| module.write(WriteOptions::default()));

            match compiled {
                Ok(bytecode) => Ok(bytecode),
                Err(error) => {
                    let caught = ctx.catch();
                    let message = caught
                        .as_object()
                        .and_then(|object| object.get::<_, String>("stack").ok())
                        .unwrap_or_else(|| error.to_string());

                    Err(ScriptError::new(message))
                }
            }
        })?;

        Ok((code, bytecode))
    }
}

impl Engine for QuickJs {
    fn run_main(&mut self, name: &str) -> Result<(), Stop> {
        let code = self.modules.load(name).map_err(ScriptError::new)?;
        let modules = self.modules.clone();

        let promise = self.turn(|ctx| {
            let declared = match modules
                .bytecode(name, &code)
                .and_then(|bytecode| {
                    // SAFETY: the bytecode comes from this engine's own writer, and the
                    // context is alive for the value it makes.
                    unsafe { Module::load(ctx.clone(), &bytecode) }.ok()
                }) {
                Some(module) => modules::declare_meta(ctx, module, name, true)?,
                None => {
                    let module = modules::declare(ctx, name, code.clone(), true)?;

                    if let Ok(bytecode) = module.write(WriteOptions::default()) {
                        modules.keep_bytecode(name, &code, &bytecode);
                    }

                    module
                }
            };

            let (_, promise) = declared.eval()?;

            Ok(Persistent::save(ctx, promise))
        })?;

        self.main = Some(promise);

        Ok(())
    }

    fn main_result(&mut self) -> Option<Result<(), ScriptError>> {
        let main = self.main.clone()?;
        let modules = self.modules.as_ref();

        self.context.with(|ctx| {
            let promise = main.restore(&ctx).ok()?;

            match promise.state() {
                PromiseState::Pending => None,
                PromiseState::Resolved => Some(Ok(())),
                PromiseState::Rejected => {
                    let reason = promise.result::<Value>()?.err().map(|_| ctx.catch());

                    Some(Err(ScriptError::new(console::describe_uncaught(
                        reason.unwrap_or_else(|| Value::new_undefined(ctx.clone())),
                        modules,
                    ))))
                }
            }
        })
    }

    fn fire_timer(&mut self, id: u64) -> Result<(), Stop> {
        let Some(due) = self.timers.borrow_mut().take_due(id) else {
            return Ok(());
        };

        let control = self.control.clone();

        self.turn(|ctx| {
            let callback = due.callback.restore(ctx)?;
            let args = due
                .args
                .into_iter()
                .map(|arg| arg.restore(ctx))
                .collect::<rquickjs::Result<Vec<Value>>>()?;

            let result = callback.call::<_, ()>((rquickjs::function::Rest(args),));

            to_handler(ctx, &control, result, Origin::Exception)
        })
    }

    fn complete_ops(&mut self, completions: Vec<Completion>) -> Result<(), Stop> {
        let ops = self.ops.clone();

        self.turn(|ctx| ops::settle(ctx, &ops, completions))
    }

    fn check_rejections(&mut self) -> Result<(), Stop> {
        let main = self.main.clone();
        let rejections = self.rejections.clone();
        let control = self.control.clone();
        let modules = self.modules.clone();

        // A handler can leave new rejections behind, so this goes on until none are left.
        loop {
            let unhandled = self.turn(|ctx| {
                let main = main
                    .clone()
                    .and_then(|main| main.restore(ctx).ok())
                    .map(Promise::into_value);
                let reasons = rejections.borrow_mut().take(ctx, main.as_ref());

                let Some(first) = reasons.first().cloned() else {
                    return Ok(Rejected::None);
                };

                let Some(handler) = control.borrow().handler() else {
                    return Ok(Rejected::Unhandled(describe_rejection(
                        first,
                        modules.as_ref(),
                    )));
                };

                let handler = handler.restore(ctx)?;

                for reason in reasons {
                    handler.call::<_, ()>((reason, Origin::Rejection.name()))?;
                }

                Ok(Rejected::Handled)
            })?;

            match unhandled {
                Rejected::None => return Ok(()),
                Rejected::Handled => {}
                Rejected::Unhandled(described) => {
                    return Err(Stop::Error(ScriptError::new(described)));
                }
            }
        }
    }
}

enum Rejected {
    None,
    Handled,
    Unhandled(String),
}

fn describe_rejection(reason: Value<'_>, modules: &dyn Modules) -> String {
    let described = console::describe_uncaught(reason, modules);
    let plain = described.strip_prefix("Uncaught ").unwrap_or(&described);

    format!("Uncaught (in promise) {plain}")
}

impl Drop for QuickJs {
    // Values kept from Rust must go before the runtime does, or QuickJS finds live objects
    // while freeing itself. The JS functions still hold these tables, so they are emptied.
    fn drop(&mut self) {
        self.main = None;
        self.timers.borrow_mut().clear();
        self.ops.borrow_mut().clear();
        self.rejections.borrow_mut().clear();
        self.control.borrow_mut().clear();
    }
}

fn drain_jobs(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let Err(err) = ctx.drain_jobs() else {
        return Ok(());
    };

    let value = err.into_value(ctx)?;

    Err(ctx.throw(value))
}

/// Turns an engine error into what the user sees; a JS exception is rendered with its stack.
fn failure(ctx: &Ctx<'_>, err: Error, modules: &dyn Modules) -> ScriptError {
    if !matches!(err, Error::Exception) {
        return engine_error(err);
    }

    ScriptError::new(console::describe_uncaught(ctx.catch(), modules))
}

fn engine_error(err: Error) -> ScriptError {
    ScriptError::new(err.to_string())
}
