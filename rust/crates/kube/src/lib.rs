//! The part `kube` of ksproxy: the kind `kubernetes` (src/kinds/kubernetes/), its port forwards and the pod streams
//! of src/kinds/engines/pod-stream.js.

pub mod cluster;
pub mod forward;
pub mod gate;
mod kind;
pub mod lock;
pub mod pod_stream;
pub mod process;
mod reading;
pub mod routes;

pub use kind::KubeKind;

/// The verbs of kubectl that only read.
pub const READ_VERBS: [&str; 10] = [
    "get",
    "describe",
    "logs",
    "top",
    "explain",
    "api-resources",
    "api-versions",
    "version",
    "events",
    "cluster-info",
];
