//! One stream to a port of a pod, through the kubectl proxy of the forwards on its socket file
//! (src/kinds/engines/pod-stream.js). What the owner may see of a failure is one of the fixed texts of `reasons`, never
//! the text of the cluster, which can hold addresses, paths and the names of logins.

use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use ksp_base::js;
use ksp_base::traits::{Stop, stopped};
use serde_json::Value;
use std::time::Duration;
use tokio::net::UnixStream;

/// The fixed reasons of a failure (`REASONS`).
pub mod reasons {
    pub const PROXY_GONE: &str = "the kubectl proxy of the forwards does not answer";
    pub const SLOW: &str = "the cluster did not answer in time";
    pub const LOGIN: &str = "the login of the cluster was refused or failed";
    pub const FORBIDDEN: &str = "the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md";
    pub const NOT_FOUND: &str = "the service or the pod was not found";
    pub const EXTERNAL_NAME: &str = "the service is of the type ExternalName, which has no pod";
    pub const NO_SELECTOR: &str = "the service has no selector, so no pod";
    pub const NO_PORT: &str = "the service has no such port";
    pub const NO_POD: &str = "the service has no ready pod";
    pub const POD_NOT_RUNNING: &str = "the pod is not running";
    pub const NO_NAMED_PORT: &str = "the pod has no port of the name the service gives";
    pub const REFUSED: &str = "the pod refused the connection on that port";
    pub const UNREACHABLE: &str = "the port of the pod could not be reached";
    pub const UPGRADE: &str = "the cluster refused the stream";
    pub const PROTOCOL: &str = "the cluster broke the stream protocol";
    pub const ANSWER: &str = "the cluster gave an answer that could not be read";

    pub const ALL: [&str; 16] = [
        PROXY_GONE,
        SLOW,
        LOGIN,
        FORBIDDEN,
        NOT_FOUND,
        EXTERNAL_NAME,
        NO_SELECTOR,
        NO_PORT,
        NO_POD,
        POD_NOT_RUNNING,
        NO_NAMED_PORT,
        REFUSED,
        UNREACHABLE,
        UPGRADE,
        PROTOCOL,
        ANSWER,
    ];
}

/// The largest message the server may send, also in pieces.
pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;
/// The time for the address of the pod and the upgrade.
pub const STREAM_OPEN: Duration = Duration::from_millis(10_000);

/// The fixed reason of an HTTP status from the proxy or the API server, or None for 2xx.
pub(crate) fn status_reason(status: u16) -> Option<&'static str> {
    match status {
        200..=299 => None,
        401 => Some(reasons::LOGIN),
        403 => Some(reasons::FORBIDDEN),
        404 => Some(reasons::NOT_FOUND),
        // kubectl proxy answers 500 when it could not get the credentials of its login.
        500 => Some(reasons::LOGIN),
        _ => Some(reasons::ANSWER),
    }
}

/// The status and the body of a GET through the socket file.
async fn get(socket: &str, path: &str) -> Result<(u16, Vec<u8>), &'static str> {
    let gone = |_| reasons::PROXY_GONE;
    let stream = UnixStream::connect(socket).await.map_err(gone)?;
    let (mut send, connection) = hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(stream))
        .await
        .map_err(|_| reasons::PROXY_GONE)?;
    let request = hyper::Request::get(path)
        .header("host", "localhost")
        .header("accept", "application/json")
        .body(Empty::new())
        .map_err(|_| reasons::PROXY_GONE)?;
    let answer = async {
        let response = send.send_request(request).await.map_err(|_| reasons::PROXY_GONE)?;
        let status = response.status().as_u16();
        let mut body = response.into_body();
        let mut read = Vec::new();
        while let Some(frame) = body.frame().await {
            // A body cut off before its end is the proxy that went away.
            if let Ok(data) = frame.map_err(|_| reasons::PROXY_GONE)?.into_data() {
                if read.len() + data.len() > MAX_MESSAGE {
                    return Err(reasons::ANSWER);
                }
                read.extend_from_slice(&data);
            }
        }
        Ok((status, read))
    };
    // The connection is driven beside the answer, and dropped with it.
    tokio::pin!(connection, answer);
    tokio::select! {
        biased;
        answered = &mut answer => answered,
        _ = &mut connection => answer.await,
    }
}

/// GET of a path of the API through the socket file, all of it within `limit` and until `stop`: the body read as JSON.
pub async fn api_get(socket: &str, path: &str, limit: Duration, stop: Option<Stop>) -> Result<Value, &'static str> {
    let stop = async {
        match stop {
            Some(stop) => stopped(stop).await,
            None => std::future::pending().await,
        }
    };
    let (status, body) = tokio::select! {
        biased;
        () = stop => return Err(reasons::PROXY_GONE),
        () = tokio::time::sleep(limit) => return Err(reasons::SLOW),
        answer = get(socket, path) => answer?,
    };
    if let Some(reason) = status_reason(status) {
        return Err(reason);
    }
    js::parse(&String::from_utf8_lossy(&body)).map_err(|_| reasons::ANSWER)
}
