//! The ops the runtime answers. Each one is a future on Tokio's threads; JS never waits for
//! it, the loop hands the result back once it is there.

use std::future::Future;
use std::io::ErrorKind;
use std::pin::Pin;

use nerv_engine::{OpError, Value};

pub type OpFuture = Pin<Box<dyn Future<Output = Result<Value, OpError>> + Send>>;

/// The future for an op, or an error at once when there is no such op or its arguments
/// are wrong.
pub fn start(name: &str, args: Vec<Value>) -> Result<OpFuture, OpError> {
    match name {
        "fs.readText" => {
            let path = string_arg(&args, 0, name)?;

            Ok(Box::pin(read_text(path)))
        }
        _ => Err(OpError::new(
            "ENOSYS",
            format!("there is no op called {name}"),
        )),
    }
}

async fn read_text(path: String) -> Result<Value, OpError> {
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|error| io_error(error, "read", &path))?;

    Ok(Value::String(text))
}

fn string_arg(args: &[Value], index: usize, op: &str) -> Result<String, OpError> {
    match args.get(index) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(OpError::new(
            "EINVAL",
            format!("{op}: argument {} must be a string", index + 1),
        )),
    }
}

/// Node's error codes, so code written for Node checks `error.code` the same way.
fn io_error(error: std::io::Error, action: &str, path: &str) -> OpError {
    let code = match error.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::IsADirectory => "EISDIR",
        ErrorKind::NotADirectory => "ENOTDIR",
        ErrorKind::InvalidData => "EILSEQ",
        _ => "EIO",
    };

    OpError::new(code, format!("{code}: cannot {action} {path}: {error}"))
}
