//! The part `kube` of ksproxy: the kind `kubernetes` (src/kinds/kubernetes/), its port forwards and the pod streams
//! of src/kinds/engines/pod-stream.js.

pub mod forward;
pub mod routes;
pub mod stream;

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
