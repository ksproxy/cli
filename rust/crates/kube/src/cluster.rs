//! A kubernetes target that is open (src/kinds/kubernetes/cluster.js): the files of its session, the words of its
//! proxy and of a call.

use serde_json::Value;
use std::time::Duration;
use tokio::net::TcpStream;

/// What `open` keeps of a cluster, in `Opened::held`.
pub struct ClusterHandle {
    /// `{ host, socket, pid }` of its ssh tunnel, or null.
    pub tunnel: Value,
    /// "up", "auth" or "fail".
    pub state: String,
}

/// The kubeconfig of the session: the proxy of each target, with no credential.
pub fn kubeconfig_text(targets: &[(String, String)]) -> String {
    let mut lines = vec![
        "apiVersion: v1".to_owned(),
        "kind: Config".to_owned(),
        "clusters:".to_owned(),
    ];
    for (name, port) in targets {
        lines.push(format!(
            "- name: {name}\n  cluster:\n    server: http://127.0.0.1:{port}"
        ));
    }
    lines.extend([
        "users:".to_owned(),
        "- name: none".to_owned(),
        "  user: {}".to_owned(),
        "contexts:".to_owned(),
    ]);
    for (name, _) in targets {
        lines.push(format!(
            "- name: {name}\n  context:\n    cluster: {name}\n    user: none"
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// The words of `kubectl proxy` of a target.
pub fn proxy_args(kubeconfig: &str, port: &str, reject: &str) -> Vec<String> {
    vec![
        "--kubeconfig".to_owned(),
        kubeconfig.to_owned(),
        "proxy".to_owned(),
        "--address=127.0.0.1".to_owned(),
        format!("--port={port}"),
        format!("--reject-paths={reject}"),
    ]
}

/// The words of a call of the agent.
pub fn kubectl_args(kubeconfig: &str, name: &str, args: &[String]) -> Vec<String> {
    let mut out: Vec<String> = ["--kubeconfig", kubeconfig, "--context", name]
        .map(str::to_owned)
        .into();
    out.extend_from_slice(args);
    out
}

/// Whether something accepts a connection on the port of this machine.
pub async fn port_listening(port: u16, limit: Duration) -> bool {
    match tokio::time::timeout(limit, TcpStream::connect(("127.0.0.1", port))).await {
        // A connection whose own port is that port met itself, which loopback can do when nothing listens there.
        Ok(Ok(socket)) => socket.local_addr().is_ok_and(|own| own.port() != port),
        _ => false,
    }
}
