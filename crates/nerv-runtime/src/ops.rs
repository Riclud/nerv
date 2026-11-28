//! The ops the runtime answers. Each one is a future on Tokio's threads; JS never waits for
//! it, the loop hands the result back once it is there.

use std::future::Future;
use std::io::ErrorKind;
use std::pin::Pin;

use nerv_engine::{OpError, Value};
use tokio::io::AsyncWriteExt;

pub type OpFuture = Pin<Box<dyn Future<Output = Result<Value, OpError>> + Send>>;

/// The future for an op, or an error at once when there is no such op or its arguments
/// are wrong.
pub fn start(name: &str, args: Vec<Value>) -> Result<OpFuture, OpError> {
    let mut args = Args::new(name, args);

    let future: OpFuture = match name {
        "fs.readText" => Box::pin(read_text(args.string(0)?)),
        "fs.readBytes" => Box::pin(read_bytes(args.string(0)?)),
        "fs.writeText" => Box::pin(write_text(args.string(0)?, args.string(1)?)),
        "fs.writeBytes" => Box::pin(write_bytes(args.string(0)?, args.bytes(1)?)),
        "fs.appendText" => Box::pin(append_text(args.string(0)?, args.string(1)?)),
        _ => {
            return Err(OpError::new(
                "ENOSYS",
                format!("there is no op called {name}"),
            ));
        }
    };

    Ok(future)
}

/// The arguments of one op call, taken out one by one with their types checked.
struct Args<'a> {
    op: &'a str,
    values: Vec<Value>,
}

impl<'a> Args<'a> {
    fn new(op: &'a str, values: Vec<Value>) -> Self {
        Self { op, values }
    }

    fn take(&mut self, index: usize) -> Value {
        match self.values.get_mut(index) {
            Some(value) => std::mem::replace(value, Value::Undefined),
            None => Value::Undefined,
        }
    }

    fn string(&mut self, index: usize) -> Result<String, OpError> {
        match self.take(index) {
            Value::String(text) => Ok(text),
            _ => Err(self.wrong(index, "a string")),
        }
    }

    fn bytes(&mut self, index: usize) -> Result<Vec<u8>, OpError> {
        match self.take(index) {
            Value::Bytes(bytes) => Ok(bytes),
            _ => Err(self.wrong(index, "a Uint8Array")),
        }
    }

    fn wrong(&self, index: usize, expected: &str) -> OpError {
        OpError::new(
            "EINVAL",
            format!("{}: argument {} must be {expected}", self.op, index + 1),
        )
    }
}

async fn read_text(path: String) -> Result<Value, OpError> {
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|error| io_error(error, "read", &path))?;

    Ok(Value::String(text))
}

async fn read_bytes(path: String) -> Result<Value, OpError> {
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|error| io_error(error, "read", &path))?;

    Ok(Value::Bytes(bytes))
}

async fn write_text(path: String, text: String) -> Result<Value, OpError> {
    write_bytes(path, text.into_bytes()).await
}

async fn write_bytes(path: String, bytes: Vec<u8>) -> Result<Value, OpError> {
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|error| io_error(error, "write", &path))?;

    Ok(Value::Undefined)
}

async fn append_text(path: String, text: String) -> Result<Value, OpError> {
    let appended = async {
        let mut file = tokio::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .await?;

        file.write_all(text.as_bytes()).await?;
        file.flush().await
    };

    appended
        .await
        .map_err(|error| io_error(error, "append to", &path))?;

    Ok(Value::Undefined)
}

/// Node's error codes, so code written for Node checks `error.code` the same way.
fn io_error(error: std::io::Error, action: &str, path: &str) -> OpError {
    let code = match error.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::IsADirectory => "EISDIR",
        ErrorKind::NotADirectory => "ENOTDIR",
        ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        ErrorKind::CrossesDevices => "EXDEV",
        ErrorKind::InvalidInput => "EINVAL",
        ErrorKind::InvalidData => "EILSEQ",
        _ => "EIO",
    };

    OpError::new(code, format!("{code}: cannot {action} {path}: {error}"))
}
