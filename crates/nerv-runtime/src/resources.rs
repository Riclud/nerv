//! Things that stay open between ops: files, bodies, and the server's listeners and replies. JS holds only the id;
//! the thing itself lives here, so it can be read on Tokio's threads a piece at a time.
//! What a script never closes is closed when the event loop ends.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nerv_engine::OpError;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

pub enum Resource {
    File(tokio::fs::File),
    Body(reqwest::Response),
    /// The body of a request that came to the server, cut off past the server's limit.
    Incoming(http_body_util::Limited<hyper::body::Incoming>),
    /// Hears when a request's client went away before its reply.
    Gone(tokio::sync::oneshot::Receiver<()>),
    /// A request whose body is still being written, until its response is asked for.
    Pending(Sending),
    /// A port taken for a server that has not started taking requests yet.
    Bound(Option<std::net::TcpListener>),
    /// The body of a reply the server sends in pieces.
    Outgoing(http_body_util::channel::Sender<bytes::Bytes>),
    /// Requests that came to a listener, and how it hears that it was closed.
    Listener(
        tokio::sync::mpsc::Receiver<crate::http::Arrival>,
        tokio::sync::watch::Receiver<()>,
    ),
    /// The parent's way to a worker, and the worker's messages back. Two resources, so a
    /// post does not wait behind a read that waits for the next message.
    WorkerTo(tokio::sync::mpsc::UnboundedSender<nerv_engine::Value>),
    WorkerFrom(tokio::sync::mpsc::UnboundedReceiver<crate::worker::Envelope>),
    /// A worker's messages from its parent.
    Inbox(tokio::sync::mpsc::UnboundedReceiver<nerv_engine::Value>),
    /// A program the script started, and its pipes.
    Child(tokio::process::Child),
    ChildIn(tokio::process::ChildStdin),
    ChildOut(tokio::process::ChildStdout),
    ChildErr(tokio::process::ChildStderr),
    /// A watch on files, with inotify behind it.
    Watch(crate::watch::Watcher),
    /// The arrivals of one signal.
    #[cfg(unix)]
    Signal(tokio::signal::unix::Signal),
    /// The program's own standard input.
    Stdin(tokio::io::Stdin),
    /// The way back for a reply; taken once it is sent.
    Reply(Option<tokio::sync::oneshot::Sender<hyper::Response<crate::http::ReplyBody>>>),
}

/// A request on its way; dropped before its response was taken, it stops the request.
pub struct Sending(pub Option<tokio::task::JoinHandle<Result<reqwest::Response, OpError>>>);

/// Stops a task when dropped: a request for as long as its response is waited on.
pub struct AbortOnDrop(pub tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        if let Some(handle) = &self.0 {
            handle.abort();
        }
    }
}

// Each resource has its own lock, so reads of two files do not wait for each other, and two
// reads of one file run one after the other.
pub(crate) type Slot = Arc<tokio::sync::Mutex<Resource>>;

#[derive(Default)]
pub struct Resources {
    next_id: AtomicU64,
    open: Mutex<HashMap<u64, Slot>>,
    // Tasks that work for a resource (a listener's accepting) and stop when it closes.
    tasks: Mutex<HashMap<u64, tokio::task::AbortHandle>>,
    // How a worker is started; the binary sets it, since only it knows the engine.
    launcher: std::sync::OnceLock<crate::worker::Launcher>,
    // The flag that terminates each worker, by the id of the way to it; apart from the
    // resource's lock, so a post under way cannot hold a terminate back.
    stops: Mutex<HashMap<u64, Arc<std::sync::atomic::AtomicBool>>>,
}

impl Drop for Resources {
    fn drop(&mut self) {
        for task in self
            .tasks
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
        {
            task.abort();
        }
    }
}

impl Resources {
    pub fn add(&self, resource: Resource) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;

        self.table()
            .insert(id, Arc::new(tokio::sync::Mutex::new(resource)));

        id
    }

    /// Adds a resource with the task that works for it, stopped when it closes.
    pub fn add_stopping(&self, resource: Resource, task: tokio::task::AbortHandle) -> u64 {
        let id = self.add(resource);

        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, task);

        id
    }

    /// Takes the resource out of the table. It closes once an op still using it is done; a
    /// task working for it stops now, so a listener's `next` that waits gets `null`.
    pub fn close(&self, id: u64) -> bool {
        if let Some(task) = self
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id)
        {
            task.abort();
        }

        self.table().remove(&id).is_some()
    }

    /// True once the client went away, false when the reply went first.
    pub async fn wait_gone(&self, id: u64) -> Result<bool, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        let Resource::Gone(gone) = &mut *resource else {
            return Err(OpError::new("EBADF", "EBADF: that is not a request"));
        };

        Ok((&mut *gone).await.is_ok())
    }

    pub async fn take_pending(
        &self,
        id: u64,
    ) -> Result<tokio::task::JoinHandle<Result<reqwest::Response, OpError>>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        match &mut *resource {
            Resource::Pending(sending) => sending
                .0
                .take()
                .ok_or_else(|| OpError::new("EBADF", "EBADF: the response was asked for already")),
            _ => Err(OpError::new("EBADF", "EBADF: that is not a request")),
        }
    }

    pub async fn take_bound(&self, id: u64) -> Result<std::net::TcpListener, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        match &mut *resource {
            Resource::Bound(listener) => listener
                .take()
                .ok_or_else(|| OpError::new("EBADF", "EBADF: the server is serving already")),
            _ => Err(OpError::new("EBADF", "EBADF: that is not a bound port")),
        }
    }

    pub fn set_launcher(&self, launcher: crate::worker::Launcher) {
        // Set once, when the loop is made; a second call keeps the first.
        let _ = self.launcher.set(launcher);
    }

    /// Starts a worker on the script and gives `{ to, from }`, the ids to post to it and to
    /// read its messages from.
    pub fn start_worker(&self, path: std::path::PathBuf) -> Result<nerv_engine::Value, OpError> {
        let launcher = self
            .launcher
            .get()
            .ok_or_else(|| OpError::new("ENOSYS", "ENOSYS: this runtime cannot start workers"))?;

        let (to, from, link) = crate::worker::channels();
        let stop = link.stop.clone();

        launcher(path, link);

        let to = self.add(Resource::WorkerTo(to));

        self.stops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(to, stop);

        Ok(nerv_engine::Value::Object(vec![
            ("to".into(), nerv_engine::Value::Number(to as f64)),
            (
                "from".into(),
                nerv_engine::Value::Number(self.add(Resource::WorkerFrom(from)) as f64),
            ),
        ]))
    }

    pub async fn post_to_worker(
        &self,
        id: u64,
        message: nerv_engine::Value,
    ) -> Result<(), OpError> {
        let slot = self.get(id)?;
        let resource = slot.lock().await;

        let Resource::WorkerTo(to) = &*resource else {
            return Err(OpError::new("EBADF", "EBADF: that is not a worker"));
        };

        // A worker that ended takes no more messages; they are dropped, as in browsers.
        let _ = to.send(message);

        Ok(())
    }

    /// Stops a worker wherever it is: the flag ends its script at the next check, and the
    /// way to it closes.
    pub fn terminate_worker(&self, id: u64) {
        let stop = self
            .stops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);

        if let Some(stop) = stop {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }

        self.close(id);
    }

    /// The next message from a worker, or `None` once it ended.
    pub async fn next_from_worker(
        &self,
        id: u64,
    ) -> Result<Option<crate::worker::Envelope>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        let Resource::WorkerFrom(from) = &mut *resource else {
            return Err(OpError::new("EBADF", "EBADF: that is not a worker"));
        };

        Ok(from.recv().await)
    }

    /// The next message from the parent, or `None` once the parent let the worker go.
    pub async fn next_from_parent(&self, id: u64) -> Result<Option<nerv_engine::Value>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        let Resource::Inbox(inbox) = &mut *resource else {
            return Err(OpError::new("EBADF", "EBADF: that is not an inbox"));
        };

        Ok(inbox.recv().await)
    }

    /// The requests waiting at a listener: at least one, and the others already queued up
    /// to `most`, so a busy server takes them in one op. Empty once it is closed.
    pub async fn next_arrivals(
        &self,
        id: u64,
        most: usize,
    ) -> Result<Vec<crate::http::Arrival>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        let Resource::Listener(arrivals, closed) = &mut *resource else {
            return Err(OpError::new("EBADF", "EBADF: that is not a listener"));
        };

        // Connections kept alive still hold the queue, so its end does not say it closed.
        let first = {
            let arrival = std::pin::pin!(arrivals.recv());
            let closing = std::pin::pin!(closed.changed());

            match futures_util::future::select(arrival, closing).await {
                futures_util::future::Either::Left((Some(arrival), _)) => arrival,
                _ => return Ok(Vec::new()),
            }
        };

        let mut arrivals_now = vec![first];

        while arrivals_now.len() < most
            && let Ok(arrival) = arrivals.try_recv()
        {
            arrivals_now.push(arrival);
        }

        Ok(arrivals_now)
    }

    /// Nothing else ever holds a reply, so it is taken without waiting.
    pub fn take_reply(
        &self,
        id: u64,
    ) -> Result<tokio::sync::oneshot::Sender<hyper::Response<crate::http::ReplyBody>>, OpError>
    {
        let slot = self.get(id)?;
        let mut resource = slot
            .try_lock()
            .map_err(|_| OpError::new("EBUSY", "EBUSY: the request is being answered"))?;

        match &mut *resource {
            Resource::Reply(reply) => reply
                .take()
                .ok_or_else(|| OpError::new("EBADF", "EBADF: the request was answered already")),
            _ => Err(OpError::new("EBADF", "EBADF: that is not a request")),
        }
    }

    /// Up to `size` bytes, or `None` at the end. A body gives the next piece that came over
    /// the network, whatever its size. A file reads from `position` when it is given, and
    /// goes on from there.
    pub async fn read(
        &self,
        id: u64,
        size: usize,
        position: Option<u64>,
    ) -> Result<Option<Vec<u8>>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        if let (Some(position), Resource::File(file)) = (position, &mut *resource) {
            file.seek(std::io::SeekFrom::Start(position))
                .await
                .map_err(|error| crate::ops::io_error(error, "seek", "the file"))?;
        } else if position.is_some() {
            return Err(OpError::new(
                "ESPIPE",
                "ESPIPE: only a file reads from a position",
            ));
        }

        match &mut *resource {
            Resource::File(file) => read_some(file, size, "the file").await,
            Resource::ChildOut(pipe) => read_some(pipe, size, "the output").await,
            Resource::Stdin(stdin) => read_some(stdin, size, "standard input").await,
            Resource::ChildErr(pipe) => read_some(pipe, size, "the error output").await,
            other => piece(other).await,
        }
    }

    /// The rest of a body or file in one piece.
    pub async fn read_all(&self, id: u64) -> Result<Vec<u8>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        match &mut *resource {
            Resource::File(file) => read_rest(file, "the file").await,
            Resource::ChildOut(pipe) => read_rest(pipe, "the output").await,
            Resource::Stdin(stdin) => read_rest(stdin, "standard input").await,
            Resource::ChildErr(pipe) => read_rest(pipe, "the error output").await,
            other => {
                let mut bytes = Vec::new();

                while let Some(chunk) = piece(other).await? {
                    // The first piece is often the whole body; then it is taken as it is.
                    if bytes.is_empty() {
                        bytes = chunk;
                        continue;
                    }

                    bytes.extend_from_slice(&chunk);
                }

                Ok(bytes)
            }
        }
    }

    pub async fn write(&self, id: u64, bytes: Vec<u8>) -> Result<(), OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        if let Resource::Outgoing(sender) = &mut *resource {
            // The client went away; what is left to write has nowhere to go.
            return sender
                .send_data(bytes::Bytes::from(bytes))
                .await
                .map_err(|_| OpError::new("ECONNRESET", "ECONNRESET: the client went away"));
        }

        let written = match &mut *resource {
            Resource::File(file) => write_all(file, &bytes).await,
            Resource::ChildIn(pipe) => write_all(pipe, &bytes).await,
            _ => return Err(OpError::new("EBADF", "EBADF: that cannot be written")),
        };

        written.map_err(|error| crate::ops::io_error(error, "write", "the file"))
    }

    /// The file's bytes to the disk, so a rename after it never sees a half-written file.
    pub async fn sync(&self, id: u64) -> Result<(), OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        let synced = match &mut *resource {
            Resource::File(file) => file.sync_all().await,
            _ => return Err(OpError::new("EBADF", "EBADF: that cannot be synced")),
        };

        synced.map_err(|error| crate::ops::io_error(error, "sync", "the file"))
    }

    /// Waits for a child to end: `{ code, signal }`.
    pub async fn wait_child(&self, id: u64) -> Result<nerv_engine::Value, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        let Resource::Child(child) = &mut *resource else {
            return Err(OpError::new("EBADF", "EBADF: that is not a program"));
        };

        let status = child
            .wait()
            .await
            .map_err(|error| crate::ops::io_error(error, "wait for", "the program"))?;

        Ok(crate::child::exit_value(status))
    }

    /// Sends a signal to a child that is still running; one that ended already is left be.
    /// It does not wait for the lock a `wait` holds, so a running child can be killed.
    pub fn signal_child(&self, id: u64, pid: u32, signal: i32) -> Result<(), OpError> {
        self.get(id)?;

        #[cfg(unix)]
        {
            // SAFETY: kill only sends a signal; the pid is this child's, which nerv has not
            // waited for (a waited child's resource would be closed by now).
            let sent = unsafe { libc_kill(pid as i32, signal) };

            if sent != 0 {
                return Err(crate::ops::io_error(
                    std::io::Error::last_os_error(),
                    "signal",
                    "the program",
                ));
            }
        }

        Ok(())
    }

    pub(crate) fn get_slot(&self, id: u64) -> Result<Slot, OpError> {
        self.get(id)
    }

    fn get(&self, id: u64) -> Result<Slot, OpError> {
        self.table()
            .get(&id)
            .cloned()
            .ok_or_else(|| OpError::new("EBADF", "EBADF: the resource is closed"))
    }

    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Slot>> {
        // A panic while holding the lock leaves the map itself whole.
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(unix)]
unsafe extern "C" {
    #[link_name = "kill"]
    fn libc_kill(pid: i32, signal: i32) -> i32;
}

async fn read_some(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
    size: usize,
    what: &str,
) -> Result<Option<Vec<u8>>, OpError> {
    let mut bytes = Vec::with_capacity(size);

    // `read_buf` fills the spare capacity, so the buffer is never zeroed first.
    let read = reader
        .read_buf(&mut bytes)
        .await
        .map_err(|error| crate::ops::io_error(error, "read", what))?;

    Ok((read > 0).then_some(bytes))
}

async fn read_rest(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
    what: &str,
) -> Result<Vec<u8>, OpError> {
    let mut bytes = Vec::new();

    reader
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| crate::ops::io_error(error, "read", what))?;

    Ok(bytes)
}

async fn write_all(
    writer: &mut (impl tokio::io::AsyncWrite + Unpin),
    bytes: &[u8],
) -> std::io::Result<()> {
    writer.write_all(bytes).await?;
    writer.flush().await
}

/// The next piece of a body that came over the network, or `None` at its end.
async fn piece(resource: &mut Resource) -> Result<Option<Vec<u8>>, OpError> {
    use http_body_util::BodyExt;

    match resource {
        Resource::Body(response) => {
            let chunk = response
                .chunk()
                .await
                .map_err(|error| crate::ops::fetch_error(&error, response.url().as_str()))?;

            Ok(chunk.map(Vec::from))
        }
        Resource::Incoming(body) => loop {
            let Some(frame) = body.frame().await else {
                return Ok(None);
            };

            let frame = frame.map_err(|error| {
                if error.is::<http_body_util::LengthLimitError>() {
                    return OpError::new(
                        "E2BIG",
                        "E2BIG: the request body is over the server's limit",
                    );
                }

                OpError::new(
                    "ECONNRESET",
                    format!("ECONNRESET: the request body broke off: {error}"),
                )
            })?;

            // Trailers carry no bytes of the body.
            if let Ok(data) = frame.into_data() {
                return Ok(Some(Vec::from(data)));
            }
        },
        _ => Err(OpError::new("EBADF", "EBADF: that cannot be read")),
    }
}
