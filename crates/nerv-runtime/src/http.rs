//! An HTTP/1.1 server on hyper. Connections are served on Tokio; every request goes into
//! the listener's queue, where JS takes it with `http.next`. The request body stays here
//! as a resource read in pieces, like a fetch body, and the reply comes back whole or as a
//! body JS writes in pieces.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::future::{Either, select};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited, channel::Channel};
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
    peer: SocketAddr,
    max_body: u64,
    gone: oneshot::Receiver<()>,
}

// How many requests wait for JS before connections are made to wait too.
const QUEUE: usize = 256;

/// Takes the port at once, on the JS thread, so a server knows its port as soon as it is
/// made (Bun's `serve` gives it back right away, `port: 0` included). Gives
/// `{ id, hostname, port }`; the requests start coming once `serve` is called on the id.
pub fn bind(resources: &Resources, hostname: &str, port: u16) -> Result<Value, OpError> {
    let failed = |error| crate::ops::io_error(error, "listen on", format!("{hostname}:{port}"));
    let listener = std::net::TcpListener::bind((hostname, port)).map_err(failed)?;

    listener.set_nonblocking(true).map_err(failed)?;

    let address = listener.local_addr().map_err(failed)?;
    let id = resources.add(Resource::Bound(Some(listener)));

    Ok(Value::Object(vec![
        ("id".into(), Value::Number(id as f64)),
        ("hostname".into(), Value::String(address.ip().to_string())),
        ("port".into(), Value::Number(f64::from(address.port()))),
    ]))
}

/// Starts taking requests on a bound port; a body over `max_body` bytes is refused with a
/// 413. Gives the id `next` reads requests from.
pub async fn serve(resources: Arc<Resources>, id: u64, max_body: u64) -> Result<Value, OpError> {
    let bound = resources.take_bound(id).await?;

    resources.close(id);

    let listener = tokio::net::TcpListener::from_std(bound)
        .map_err(|error| crate::ops::io_error(error, "listen on", "the bound port"))?;

    let (queue, arrivals) = mpsc::channel(QUEUE);
    let (open, closed) = watch::channel(());
    let accepting = tokio::spawn(accept(listener, queue, open, closed.clone(), max_body));
    let id = resources.add_stopping(
        Resource::Listener(arrivals, closed),
        accepting.abort_handle(),
    );

    Ok(Value::Number(id as f64))
}

async fn accept(
    listener: tokio::net::TcpListener,
    queue: mpsc::Sender<Arrival>,
    _open: watch::Sender<()>,
    closed: watch::Receiver<()>,
    max_body: u64,
) {
    loop {
        // A connection that fails before it is accepted (too many open files) is skipped;
        // the listener itself goes on. A shortage of descriptors fails at once, so a short
        // pause keeps the loop from spinning a worker while it lasts.
        let (stream, peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(10)).await;

                continue;
            }
        };

        // Without it a reply written in two pieces waits for the client's delayed ack, 40 ms
        // a request on Linux.
        let _ = stream.set_nodelay(true);

        tokio::spawn(connection(
            stream,
            peer,
            queue.clone(),
            closed.clone(),
            max_body,
        ));
    }
}

async fn connection(
    stream: tokio::net::TcpStream,
    peer: SocketAddr,
    queue: mpsc::Sender<Arrival>,
    mut closed: watch::Receiver<()>,
    max_body: u64,
) {
    let service = service_fn(move |request| {
        let queue = queue.clone();

        async move { Ok::<_, Infallible>(answer(queue, request, peer, max_body).await) }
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
    peer: SocketAddr,
    max_body: u64,
) -> hyper::Response<ReplyBody> {
    // A body that says it is too big is refused before JS sees it; one that only turns out
    // too big is cut off where it passes the limit.
    let declared = request
        .headers()
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse::<u64>().ok());

    if declared.is_some_and(|length| length > max_body) {
        return plain(413, "Payload Too Large");
    }

    let (reply, replied) = oneshot::channel();
    let (gone, gone_seen) = oneshot::channel();
    let arrival = Arrival {
        request,
        reply,
        peer,
        max_body,
        gone: gone_seen,
    };

    // Dropped with this future when hyper gives up on the request because the client went
    // away; that wakes `request.signal`. A reply that came first disarms it.
    let mut watch = Gone(Some(gone));

    if queue.send(arrival).await.is_err() {
        return plain(503, "the server is closing");
    }

    // JS dropped the request without a reply: the handler failed in a way nobody caught.
    let response = replied
        .await
        .unwrap_or_else(|_| plain(500, "the server gave no reply"));

    watch.0 = None;

    response
}

/// Tells JS the client went away when it is dropped still armed.
struct Gone(Option<oneshot::Sender<()>>);

impl Drop for Gone {
    fn drop(&mut self) {
        if let Some(gone) = self.0.take() {
            let _ = gone.send(());
        }
    }
}

/// Resolves when the client of a request went away before its reply; with `false` when the
/// reply went first.
pub async fn gone(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    Ok(Value::Bool(resources.wait_gone(id).await?))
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

    let rows = arrivals
        .into_iter()
        .map(|arrival| request_row(&resources, arrival))
        .collect();

    Ok(Value::Records {
        keys: REQUEST_KEYS.iter().map(|key| key.to_string()).collect(),
        rows,
    })
}

const REQUEST_KEYS: [&str; 9] = [
    "method", "url", "headers", "body", "reply", "gone", "address", "peerPort", "family",
];

/// Names and values one after the other, each followed by a line break, which neither can
/// hold: one string to make instead of a pair of them and an array for every header.
fn packed_headers(headers: &hyper::HeaderMap) -> String {
    let mut packed = String::new();

    for (name, value) in headers {
        packed.push_str(name.as_str());
        packed.push('\n');
        packed.push_str(&String::from_utf8_lossy(value.as_bytes()));
        packed.push('\n');
    }

    packed
}

fn request_row(resources: &Resources, arrival: Arrival) -> Vec<Value> {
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

    let headers = packed_headers(&parts.headers);

    // Most requests have no body; then there is nothing to keep open for it.
    let body = match hyper::body::Body::is_end_stream(&body) {
        true => Value::Null,
        false => Value::Number(resources.add(Resource::Incoming(Limited::new(
            body,
            arrival.max_body as usize,
        ))) as f64),
    };

    let reply = resources.add(Resource::Reply(Some(arrival.reply)));
    let gone = resources.add(Resource::Gone(arrival.gone));

    vec![
        Value::String(parts.method.to_string()),
        Value::String(url),
        Value::String(headers),
        body,
        Value::Number(reply as f64),
        Value::Number(gone as f64),
        Value::String(arrival.peer.ip().to_string()),
        Value::Number(f64::from(arrival.peer.port())),
        Value::String(
            if arrival.peer.is_ipv4() {
                "IPv4"
            } else {
                "IPv6"
            }
            .into(),
        ),
    ]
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

/// Replies with the whole body at once. Handing the reply to hyper never waits, so this
/// is a sync op: a request answered costs no trip through the IO threads.
pub fn reply(
    resources: &Resources,
    id: u64,
    status: f64,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    gone: u64,
) -> Result<Value, OpError> {
    let response = head(status, headers)
        .and_then(|head| {
            head.body(Full::new(Bytes::from(body)).boxed())
                .map_err(|error| OpError::new("EINVAL", format!("EINVAL: {error}")))
        });

    resources.close(gone);

    let response = match response {
        Ok(response) => response,
        Err(error) => {
            // Dropping the reply sender answers the request with a 500 instead of
            // leaving the client on a reply that can never come.
            resources.close(id);

            return Err(error);
        }
    };

    send(resources, id, response)?;

    Ok(Value::Undefined)
}

/// Replies with a body JS writes in pieces; gives the id to write to, and to close when done.
pub fn reply_stream(
    resources: &Resources,
    id: u64,
    status: f64,
    headers: Vec<(String, String)>,
    gone: u64,
) -> Result<Value, OpError> {
    let (sender, body) = Channel::<Bytes, Infallible>::new(8);
    let response = head(status, headers).and_then(|head| {
        head.body(body.boxed())
            .map_err(|error| OpError::new("EINVAL", format!("EINVAL: {error}")))
    });

    resources.close(gone);

    let response = match response {
        Ok(response) => response,
        Err(error) => {
            resources.close(id);

            return Err(error);
        }
    };

    send(resources, id, response)?;

    Ok(Value::Number(
        resources.add(Resource::Outgoing(sender)) as f64
    ))
}

fn send(
    resources: &Resources,
    id: u64,
    response: hyper::Response<ReplyBody>,
) -> Result<(), OpError> {
    let reply = resources.take_reply(id)?;

    resources.close(id);

    // The client is gone; there is nobody to tell.
    let _ = reply.send(response);

    Ok(())
}
