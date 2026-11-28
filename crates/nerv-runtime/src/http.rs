//! An HTTP/1.1 server on hyper. Connections are served on Tokio; every request goes into
//! the listener's queue, where JS takes it with `http.next`. The request body stays here
//! as a resource read in pieces, like a fetch body, and the reply comes back whole or as a
//! body JS writes in pieces.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;

use bytes::Bytes;
use futures_util::future::{Either, select};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, channel::Channel};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use nerv_engine::{OpError, Value};
use tokio::sync::{mpsc, oneshot, watch};

use crate::resources::{Resource, Resources};

pub type ReplyBody = BoxBody<Bytes, Infallible>;

/// A request waiting for JS, with the way back for its reply.
pub struct Arrival {
    request: hyper::Request<Incoming>,
    reply: oneshot::Sender<hyper::Response<ReplyBody>>,
}

// How many requests wait for JS before connections are made to wait too.
const QUEUE: usize = 256;

/// Listens on `hostname:port` (0 picks a free port) and gives `{ id, hostname, port }`.
pub async fn listen(
    resources: Arc<Resources>,
    hostname: String,
    port: u16,
) -> Result<Value, OpError> {
    let listener = tokio::net::TcpListener::bind((hostname.as_str(), port))
        .await
        .map_err(|error| crate::ops::io_error(error, "listen on", &format!("{hostname}:{port}")))?;

    let address = listener
        .local_addr()
        .map_err(|error| crate::ops::io_error(error, "listen on", &hostname))?;

    let (queue, arrivals) = mpsc::channel(QUEUE);
    let (open, closed) = watch::channel(());
    let accepting = tokio::spawn(accept(listener, queue, open, closed.clone()));
    let id = resources.add_stopping(
        Resource::Listener(arrivals, closed),
        accepting.abort_handle(),
    );

    Ok(Value::Object(vec![
        ("id".into(), Value::Number(id as f64)),
        ("hostname".into(), Value::String(address.ip().to_string())),
        ("port".into(), Value::Number(f64::from(address.port()))),
    ]))
}

/// Takes connections until the task is stopped. It owns `_open`: once it is stopped, every
/// holder of `closed` hears it, which is how connections and a waiting `next` learn of it.
async fn accept(
    listener: tokio::net::TcpListener,
    queue: mpsc::Sender<Arrival>,
    _open: watch::Sender<()>,
    closed: watch::Receiver<()>,
) {
    loop {
        // A connection that fails before it is accepted (too many open files) is skipped;
        // the listener itself goes on.
        let Ok((stream, peer)) = listener.accept().await else {
            continue;
        };

        // Without it a reply written in two pieces waits for the client's delayed ack, 40 ms
        // a request on Linux.
        let _ = stream.set_nodelay(true);

        tokio::spawn(serve(stream, peer, queue.clone(), closed.clone()));
    }
}

async fn serve(
    stream: tokio::net::TcpStream,
    _peer: SocketAddr,
    queue: mpsc::Sender<Arrival>,
    mut closed: watch::Receiver<()>,
) {
    let service = service_fn(move |request| {
        let queue = queue.clone();

        async move { Ok::<_, Infallible>(answer(queue, request).await) }
    });

    let mut connection =
        std::pin::pin!(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
    let closing = std::pin::pin!(closed.changed());

    // A client that goes away mid-request ends only its own connection, so its error is
    // dropped. When the server closes, a kept-alive connection finishes what it started.
    if let Either::Right(_) = select(connection.as_mut(), closing).await {
        connection.as_mut().graceful_shutdown();

        let _ = connection.await;
    }
}

async fn answer(
    queue: mpsc::Sender<Arrival>,
    request: hyper::Request<Incoming>,
) -> hyper::Response<ReplyBody> {
    let (reply, replied) = oneshot::channel();

    if queue.send(Arrival { request, reply }).await.is_err() {
        return plain(503, "the server is closing");
    }

    // JS dropped the request without a reply: the handler failed in a way nobody caught.
    replied
        .await
        .unwrap_or_else(|_| plain(500, "the server gave no reply"))
}

fn plain(status: u16, text: &'static str) -> hyper::Response<ReplyBody> {
    let mut response = hyper::Response::new(Full::new(Bytes::from_static(text.as_bytes())).boxed());

    *response.status_mut() =
        hyper::StatusCode::from_u16(status).unwrap_or(hyper::StatusCode::INTERNAL_SERVER_ERROR);

    response
}

// How many waiting requests one `http.next` takes at most.
const BATCH: usize = 64;

/// The requests that came in since the last call, at least one; an empty list once the
/// listener is closed.
pub async fn next(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    let arrivals = resources.next_arrivals(id, BATCH).await?;

    let requests = arrivals
        .into_iter()
        .map(|arrival| request_value(&resources, arrival))
        .collect();

    Ok(Value::Array(requests))
}

fn request_value(resources: &Resources, arrival: Arrival) -> Value {
    let (parts, body) = arrival.request.into_parts();
    let host = parts
        .headers
        .get(hyper::header::HOST)
        .and_then(|host| host.to_str().ok())
        .unwrap_or("localhost");

    let url = format!(
        "http://{host}{}",
        parts.uri.path_and_query().map_or("/", |path| path.as_str())
    );

    let headers = parts
        .headers
        .iter()
        .map(|(name, value)| {
            Value::Array(vec![
                Value::String(name.as_str().to_string()),
                Value::String(String::from_utf8_lossy(value.as_bytes()).into_owned()),
            ])
        })
        .collect();

    // Most requests have no body; then there is nothing to keep open for it.
    let body = match hyper::body::Body::is_end_stream(&body) {
        true => Value::Null,
        false => Value::Number(resources.add(Resource::Incoming(body)) as f64),
    };

    let reply = resources.add(Resource::Reply(Some(arrival.reply)));

    Value::Object(vec![
        ("method".into(), Value::String(parts.method.to_string())),
        ("url".into(), Value::String(url)),
        ("headers".into(), Value::Array(headers)),
        ("body".into(), body),
        ("reply".into(), Value::Number(reply as f64)),
    ])
}

/// The head of a reply, checked before anything is sent.
fn head(
    status: f64,
    headers: Vec<(String, String)>,
) -> Result<hyper::http::response::Builder, OpError> {
    let invalid = |what: String| OpError::new("EINVAL", format!("EINVAL: {what}"));

    let status = hyper::StatusCode::from_u16(status as u16)
        .map_err(|_| invalid(format!("{status} is not a status")))?;

    let mut builder = hyper::Response::builder().status(status);

    for (name, value) in headers {
        let name = hyper::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| invalid(format!("{name} is not a header name")))?;
        let value = hyper::header::HeaderValue::from_str(&value)
            .map_err(|_| invalid(format!("the value of {name} cannot be sent")))?;

        builder = builder.header(name, value);
    }

    Ok(builder)
}

/// Replies with the whole body at once.
pub async fn reply(
    resources: Arc<Resources>,
    id: u64,
    status: f64,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) -> Result<Value, OpError> {
    let response = head(status, headers)?
        .body(Full::new(Bytes::from(body)).boxed())
        .map_err(|error| OpError::new("EINVAL", format!("EINVAL: {error}")))?;

    send(&resources, id, response).await?;

    Ok(Value::Undefined)
}

/// Replies with a body JS writes in pieces; gives the id to write to, and to close when done.
pub async fn reply_stream(
    resources: Arc<Resources>,
    id: u64,
    status: f64,
    headers: Vec<(String, String)>,
) -> Result<Value, OpError> {
    let (sender, body) = Channel::<Bytes, Infallible>::new(8);
    let response = head(status, headers)?
        .body(body.boxed())
        .map_err(|error| OpError::new("EINVAL", format!("EINVAL: {error}")))?;

    send(&resources, id, response).await?;

    Ok(Value::Number(
        resources.add(Resource::Outgoing(sender)) as f64
    ))
}

async fn send(
    resources: &Resources,
    id: u64,
    response: hyper::Response<ReplyBody>,
) -> Result<(), OpError> {
    let reply = resources.take_reply(id).await?;

    resources.close(id);

    // The client is gone; there is nobody to tell.
    let _ = reply.send(response);

    Ok(())
}
