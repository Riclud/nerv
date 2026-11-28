//! Things that stay open between ops: files, bodies, and the server's listeners and replies. JS holds only the id;
//! the thing itself lives here, so it can be read on Tokio's threads a piece at a time.
//! What a script never closes is closed when the event loop ends.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nerv_engine::OpError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub enum Resource {
    File(tokio::fs::File),
    Body(reqwest::Response),
    /// The body of a request that came to the server.
    Incoming(hyper::body::Incoming),
    /// The body of a reply the server sends in pieces.
    Outgoing(http_body_util::channel::Sender<bytes::Bytes>),
    /// Requests that came to a listener, and how it hears that it was closed.
    Listener(
        tokio::sync::mpsc::Receiver<crate::http::Arrival>,
        tokio::sync::watch::Receiver<()>,
    ),
    /// The way back for a reply; taken once it is sent.
    Reply(Option<tokio::sync::oneshot::Sender<hyper::Response<crate::http::ReplyBody>>>),
}

// Each resource has its own lock, so reads of two files do not wait for each other, and two
// reads of one file run one after the other.
type Slot = Arc<tokio::sync::Mutex<Resource>>;

#[derive(Default)]
pub struct Resources {
    next_id: AtomicU64,
    open: Mutex<HashMap<u64, Slot>>,
    // Tasks that work for a resource (a listener's accepting) and stop when it closes.
    tasks: Mutex<HashMap<u64, tokio::task::AbortHandle>>,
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

    pub async fn take_reply(
        &self,
        id: u64,
    ) -> Result<tokio::sync::oneshot::Sender<hyper::Response<crate::http::ReplyBody>>, OpError>
    {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        match &mut *resource {
            Resource::Reply(reply) => reply
                .take()
                .ok_or_else(|| OpError::new("EBADF", "EBADF: the request was answered already")),
            _ => Err(OpError::new("EBADF", "EBADF: that is not a request")),
        }
    }

    /// Up to `size` bytes, or `None` at the end. A body gives the next piece that came over
    /// the network, whatever its size.
    pub async fn read(&self, id: u64, size: usize) -> Result<Option<Vec<u8>>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        match &mut *resource {
            Resource::File(file) => {
                let mut bytes = Vec::with_capacity(size);

                // `read_buf` fills the spare capacity, so the buffer is never zeroed first.
                let read = file
                    .read_buf(&mut bytes)
                    .await
                    .map_err(|error| crate::ops::io_error(error, "read", "the file"))?;

                Ok((read > 0).then_some(bytes))
            }
            other => piece(other).await,
        }
    }

    /// The rest of a body or file in one piece.
    pub async fn read_all(&self, id: u64) -> Result<Vec<u8>, OpError> {
        let slot = self.get(id)?;
        let mut resource = slot.lock().await;

        match &mut *resource {
            Resource::File(file) => {
                let mut bytes = Vec::new();

                file.read_to_end(&mut bytes)
                    .await
                    .map_err(|error| crate::ops::io_error(error, "read", "the file"))?;

                Ok(bytes)
            }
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

        let Resource::File(file) = &mut *resource else {
            return Err(OpError::new("EBADF", "EBADF: that cannot be written"));
        };

        let written = async {
            file.write_all(&bytes).await?;
            file.flush().await
        };

        written
            .await
            .map_err(|error| crate::ops::io_error(error, "write", "the file"))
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
