//! `fs.watch` on Linux's inotify. The sync op opens the inotify descriptor and the first
//! watches; `fs.watchNext` waits on Tokio for the descriptor to have events and gives them
//! as `[eventType, filename]` pairs, the way Node does.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nerv_engine::{OpError, Value};
use tokio::io::unix::AsyncFd;

use crate::ops::io_error;
use crate::resources::{Resource, Resources};

// The events libuv asks for, so the reports match Node's.
const WATCHED: u32 = libc::IN_ATTRIB
    | libc::IN_CREATE
    | libc::IN_MODIFY
    | libc::IN_DELETE
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO;

const NEW_DIRECTORY: u32 = libc::IN_CREATE | libc::IN_MOVED_TO;

pub struct Watcher {
    descriptor: Option<OwnedFd>,
    ready: Option<AsyncFd<OwnedFd>>,
    root: PathBuf,
    recursive: bool,
    /// Each watch's directory, relative to the root (empty for the root itself).
    directories: HashMap<i32, PathBuf>,
}

/// Opens the watch on `path`; a directory is watched down to its subdirectories when
/// `recursive`.
pub fn start(resources: &Resources, path: PathBuf, recursive: bool) -> Result<Value, OpError> {
    // SAFETY: inotify_init1 gives a new descriptor or -1, and nothing else owns it.
    let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };

    if raw < 0 {
        return Err(io_error(
            std::io::Error::last_os_error(),
            "watch",
            path.display(),
        ));
    }

    // SAFETY: `raw` is a valid descriptor that only this owner closes.
    let descriptor = unsafe { OwnedFd::from_raw_fd(raw) };

    let mut watcher = Watcher {
        descriptor: Some(descriptor),
        ready: None,
        root: path.clone(),
        recursive,
        directories: HashMap::new(),
    };

    watcher
        .add(Path::new(""))
        .map_err(|error| io_error(error, "watch", path.display()))?;

    if recursive && path.is_dir() {
        watcher.add_below(Path::new(""), &mut Vec::new());
    }

    Ok(Value::Number(resources.add(Resource::Watch(watcher)) as f64))
}

impl Watcher {
    fn raw(&self) -> i32 {
        match (&self.descriptor, &self.ready) {
            (Some(descriptor), _) => descriptor.as_raw_fd(),
            (None, Some(ready)) => ready.get_ref().as_raw_fd(),
            (None, None) => -1,
        }
    }

    fn add(&mut self, relative: &Path) -> std::io::Result<()> {
        let mut target = self.root.as_os_str().as_bytes().to_vec();

        if !relative.as_os_str().is_empty() {
            target.push(b'/');
            target.extend_from_slice(relative.as_os_str().as_bytes());
        }

        target.push(0);

        // SAFETY: `target` ends with a NUL and lives through the call.
        let watch = unsafe { libc::inotify_add_watch(self.raw(), target.as_ptr().cast(), WATCHED) };

        if watch < 0 {
            return Err(std::io::Error::last_os_error());
        }

        // Watching the same directory again gives the same number, so a rename is followed.
        self.directories.insert(watch, relative.to_path_buf());

        Ok(())
    }

    /// Watches the subdirectories of `relative` and what is under them. What is found is
    /// pushed to `found`, since it may have been made before the watch was there to see it.
    fn add_below(&mut self, relative: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(self.root.join(relative)) else {
            return;
        };

        for entry in entries.flatten() {
            let child = relative.join(entry.file_name());

            found.push(child.clone());

            // A subdirectory that went away meanwhile is simply not watched.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && self.add(&child).is_ok() {
                self.add_below(&child, found);
            }
        }
    }

    /// The events in what inotify gave, with the subdirectories made meanwhile now watched.
    fn parse(&mut self, buffer: &[u8]) -> Vec<(&'static str, OsString)> {
        let mut events = Vec::new();
        let mut at = 0;
        let header = std::mem::size_of::<libc::inotify_event>();

        while at + header <= buffer.len() {
            // SAFETY: the kernel wrote a whole event here; it may not be aligned.
            let event: libc::inotify_event =
                unsafe { std::ptr::read_unaligned(buffer[at..].as_ptr().cast()) };
            let name = &buffer[at + header..(at + header + event.len as usize).min(buffer.len())];

            at += header + event.len as usize;

            if event.mask & (libc::IN_IGNORED | libc::IN_Q_OVERFLOW) != 0 {
                if event.mask & libc::IN_IGNORED != 0 {
                    self.directories.remove(&event.wd);
                }

                continue;
            }

            let Some(directory) = self.directories.get(&event.wd).cloned() else {
                continue;
            };

            // The name is padded with NULs.
            let end = name
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(name.len());
            let name = &name[..end];

            let filename = match (name.is_empty(), directory.as_os_str().is_empty()) {
                // The watched thing itself: Node names it by its last part.
                (true, true) => self.root.file_name().map(|last| last.to_os_string()),
                (true, false) => Some(directory.clone().into_os_string()),
                (false, _) => Some(
                    directory
                        .join(OsString::from_vec(name.to_vec()))
                        .into_os_string(),
                ),
            }
            .unwrap_or_default();

            let kind = Self::kind(event.mask);

            events.push((kind, filename));

            let is_directory = event.mask & libc::IN_ISDIR != 0;

            if !self.recursive
                || !is_directory
                || event.mask & NEW_DIRECTORY == 0
                || name.is_empty()
            {
                continue;
            }

            let child = directory.join(OsString::from_vec(name.to_vec()));
            let mut found = Vec::new();

            if self.add(&child).is_ok() {
                self.add_below(&child, &mut found);
            }

            events.extend(
                found
                    .into_iter()
                    .map(|path| ("rename", path.into_os_string())),
            );
        }

        events
    }

    fn kind(mask: u32) -> &'static str {
        let change = libc::IN_ATTRIB | libc::IN_MODIFY;

        if mask & !change & !libc::IN_ISDIR != 0 {
            return "rename";
        }

        "change"
    }
}

/// The next events as `[eventType, filename]` pairs; at least one.
pub async fn next(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    let slot = resources.get_slot(id)?;
    let mut resource = slot.lock().await;

    let Resource::Watch(watcher) = &mut *resource else {
        return Err(OpError::new("EBADF", "EBADF: that is not a watcher"));
    };

    if watcher.ready.is_none() {
        let descriptor = watcher
            .descriptor
            .take()
            .expect("the descriptor is not given away");

        // Made here because registering with Tokio needs to be on it.
        // SAFETY: the descriptor is open, and the watcher owns it for as long as it is registered.
        let ready = unsafe { AsyncFd::register(descriptor) }
            .map_err(|error| io_error(error.into_parts().1, "watch", "descriptor"))?;

        watcher.ready = Some(ready);
    }

    loop {
        let mut buffer = [0u8; 8192];
        let ready = watcher
            .ready
            .as_ref()
            .expect("the descriptor is registered");
        let mut guard = ready
            .readable()
            .await
            .map_err(|error| io_error(error, "watch", "descriptor"))?;

        let read = guard.try_io(|fd| {
            // SAFETY: the buffer is valid for its length for the call.
            let count =
                unsafe { libc::read(fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };

            if count < 0 {
                return Err(std::io::Error::last_os_error());
            }

            Ok(count as usize)
        });

        let count = match read {
            Err(_not_ready) => continue,
            Ok(result) => result.map_err(|error| io_error(error, "watch", "descriptor"))?,
        };

        let events = watcher.parse(&buffer[..count]);

        if events.is_empty() {
            continue;
        }

        return Ok(Value::Array(
            events
                .into_iter()
                .map(|(kind, name)| {
                    Value::Array(vec![
                        Value::String(kind.to_string()),
                        Value::String(name.to_string_lossy().into_owned()),
                    ])
                })
                .collect(),
        ));
    }
}
