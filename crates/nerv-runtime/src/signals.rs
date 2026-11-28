//! `process.on("SIGINT")` and the other signals. One resource listens for one signal for as
//! long as the script has a listener; an op waits for its next arrival.

use std::sync::Arc;

use nerv_engine::{OpError, Value};
use tokio::signal::unix::{SignalKind, signal};

use crate::resources::{Resource, Resources};

/// Starts listening for `number`, at once: a signal sent right after `process.on` must find
/// the handler in place, or it ends the program. The handler registers with Tokio's IO.
pub fn open(
    resources: &Resources,
    io: &tokio::runtime::Handle,
    number: i32,
) -> Result<Value, OpError> {
    let _entered = io.enter();
    let listening = signal(SignalKind::from_raw(number))
        .map_err(|error| crate::ops::io_error(error, "listen for the signal", number))?;

    Ok(Value::Number(
        resources.add(Resource::Signal(listening)) as f64
    ))
}

/// Waits for the next arrival of the signal.
pub async fn next(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    let slot = resources.get_slot(id)?;
    let mut resource = slot.lock().await;

    let Resource::Signal(listening) = &mut *resource else {
        return Err(OpError::new("EBADF", "EBADF: that is not a signal"));
    };

    listening.recv().await;

    Ok(Value::Undefined)
}
