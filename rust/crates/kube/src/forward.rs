//! The second kubectl proxy of a cluster, the one of its port forwards (src/kinds/kubernetes/forward.js).

use crate::routes::Access;
use crate::stream::RouteStream;
use ksp_base::Object;
use ksp_base::traits::{Askpass, Boxed, SecretFiles, Stop};
use serde_json::Value;
use std::sync::Arc;

/// The limit of the start: the socket file, then the first answer of the API.
pub const FORWARD_START_MS: u64 = 10_000;

/// The place of a route: `{ namespace, service, pod?, port }` of an entry, whose labels the inventory checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub namespace: String,
    pub service: String,
    pub pod: Option<String>,
    pub port: i64,
}

impl Place {
    /// The place of a route.
    pub fn of(route: &Object) -> Place {
        let text = |key: &str| route.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        Place {
            namespace: text("namespace"),
            service: text("service"),
            pod: route.get("pod").and_then(Value::as_str).map(str::to_owned),
            port: route.get("port").and_then(Value::as_i64).unwrap_or_default(),
        }
    }
}

/// A running proxy of the forwards.
pub struct ForwardHandle {
    socket: String,
}

impl ForwardHandle {
    /// A handle without a process, for a test of the routes.
    pub fn stand_in(socket: &str) -> Arc<ForwardHandle> {
        Arc::new(ForwardHandle {
            socket: socket.to_owned(),
        })
    }

    /// The socket file it listens on.
    pub fn socket(&self) -> &str {
        &self.socket
    }
}

/// What a start of the proxy of the forwards gave.
#[derive(Clone, Default)]
pub struct ForwardOpen {
    /// The running proxy; None when it failed, with `error`.
    pub handle: Option<Arc<ForwardHandle>>,
    pub error: String,
    /// The fixed reason of its first answer: the login failed, the role is short.
    pub problem: Option<String>,
    /// The version of the cluster, when it was asked.
    pub version: Option<String>,
    /// Where the saved password of its own tunnel came from, and what the login said about it.
    pub from: Option<String>,
    pub gave_secret: Option<String>,
    pub unused_secrets: Vec<String>,
}

impl ForwardOpen {
    pub fn up(handle: Arc<ForwardHandle>) -> ForwardOpen {
        ForwardOpen {
            handle: Some(handle),
            ..ForwardOpen::default()
        }
    }

    pub fn failed(error: impl Into<String>) -> ForwardOpen {
        ForwardOpen {
            error: error.into(),
            ..ForwardOpen::default()
        }
    }
}

/// The saved password of the login of the ssh tunnel of a cluster.
#[derive(Clone)]
pub struct TunnelPassword {
    pub askpass: Arc<dyn Askpass>,
    /// What its questions name.
    pub name: String,
    pub access: Arc<dyn Access>,
}

/// What a kubeconfig or a key from a source needs.
#[derive(Clone)]
pub struct Keys {
    pub files: Arc<dyn SecretFiles>,
    pub access: Option<Arc<dyn Access>>,
    /// What the questions of the lookup name.
    pub name: String,
}

/// What a start of the proxy gets, beside the cluster and its places.
#[derive(Clone)]
pub struct ForwardOptions {
    pub session_dir: String,
    /// The proxy opens the ssh tunnel of the cluster itself.
    pub own_tunnel: bool,
    /// The proxy lets GET /version through too, and that is the first answer.
    pub version: bool,
    pub start_ms: u64,
    pub stop: Stop,
    /// A reconnect: its ssh cannot ask a question.
    pub again: bool,
    pub password: Option<TunnelPassword>,
    pub keys: Option<Keys>,
}

/// The work of forward.js and pod-stream.js that the routes use, so that a test gives its own.
pub trait Forwards: Send + Sync {
    fn open(&self, target: Object, places: Vec<Place>, options: ForwardOptions) -> Boxed<'static, ForwardOpen>;
    fn close(&self, handle: Arc<ForwardHandle>) -> Boxed<'static, ()>;
    /// What the proxy says about a place: None when it works, else a fixed reason.
    fn health(&self, handle: Arc<ForwardHandle>, place: Place, stop: Option<Stop>) -> Boxed<'static, Option<String>>;
    fn stream(&self, socket: &str, place: &Place) -> Box<dyn RouteStream>;
}
