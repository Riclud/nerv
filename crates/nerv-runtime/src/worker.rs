//! Workers: a script on a thread of its own, with its own engine and event loop, talking to
//! the one that started it by messages. A message is an op value, so it is copied across,
//! as structured clone copies; nothing is shared. The runtime does not know the engine, so
//! the binary gives it a launcher that makes one.

use std::path::PathBuf;
use std::sync::Arc;

use nerv_engine::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// What a worker sends back: a message, or the error that ended it.
pub enum Envelope {
    Message(Value),
    Error(String),
}

/// The worker's ends: messages from the parent, and the way back.
pub struct Link {
    pub inbox: UnboundedReceiver<Value>,
    pub outbox: UnboundedSender<Envelope>,
}

/// Starts the script at the path on a new thread, with the link to its parent.
pub type Launcher = Arc<dyn Fn(PathBuf, Link) + Send + Sync>;

/// The parent's ends, and the worker's.
pub fn channels() -> (UnboundedSender<Value>, UnboundedReceiver<Envelope>, Link) {
    let (to_worker, inbox) = unbounded_channel();
    let (outbox, from_worker) = unbounded_channel();

    (to_worker, from_worker, Link { inbox, outbox })
}
