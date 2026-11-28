//! Things that stay open between ops: files and response bodies. JS holds only the id;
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
}

// Each resource has its own lock, so reads of two files do not wait for each other, and two
// reads of one file run one after the other.
type Slot = Arc<tokio::sync::Mutex<Resource>>;

#[derive(Default)]
pub struct Resources {
    next_id: AtomicU64,
    open: Mutex<HashMap<u64, Slot>>,
}

impl Resources {
    pub fn add(&self, resource: Resource) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;

        self.table()
            .insert(id, Arc::new(tokio::sync::Mutex::new(resource)));

        id
    }

    /// Takes the resource out of the table. It closes once an op still using it is done.
    pub fn close(&self, id: u64) -> bool {
        self.table().remove(&id).is_some()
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
            Resource::Body(response) => {
                let chunk = response
                    .chunk()
                    .await
                    .map_err(|error| crate::ops::fetch_error(&error, response.url().as_str()))?;

                Ok(chunk.map(Vec::from))
            }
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
            Resource::Body(response) => {
                let mut bytes = Vec::new();

                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|error| crate::ops::fetch_error(&error, response.url().as_str()))?
                {
                    // The first piece is often the whole body; then it is taken as it is.
                    if bytes.is_empty() {
                        bytes = Vec::from(chunk);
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

        let Resource::File(file) = &mut *resource else {
            return Err(OpError::new(
                "EBADF",
                "EBADF: a response body cannot be written",
            ));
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
