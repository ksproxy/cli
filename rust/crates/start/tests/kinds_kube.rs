//! test/kube-group.test.js: a Ctrl-C at the terminal while the kubectl proxy of a cluster is probed.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;

use std::io::Read;
use std::net::TcpListener;
use std::time::Duration;

use kinds::{inventory, rows, until};
use ksp_start::signals::Signal;
use serde_json::json;
use session::{World, run};

/// A kubectl proxy that takes the request of the probe and never answers it; it says so in the file `KSP_HELD`.
#[test]
fn held_kubectl() {
    let Some(held) = std::env::var_os("KSP_HELD") else {
        return;
    };
    let port: u16 = std::env::args()
        .find_map(|word| word.strip_prefix("--port=").and_then(|port| port.parse().ok()))
        .expect("a port");
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("the port");
    let mut kept = Vec::new();
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut asked = [0_u8; 4096];
        if stream.read(&mut asked).is_ok_and(|read| read > 0) {
            std::fs::write(&held, "held").expect("written");
        }
        kept.push(stream);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ctrl_c_that_ends_the_proxy_while_it_is_probed_closes_without_a_line_of_the_cluster() {
    let mut world = World::new(&json!({}));
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let port = TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .expect("a port")
        .port();
    inventory(
        &world,
        &json!({ "targets": { "kubernetes": [
            { "name": "lab", "kubeconfig": kubeconfig, "proxyPort": port, "allow": ["get ..."] },
        ] } }),
    );
    let script = world.folder.script(
        "kubectl",
        "#!/bin/sh\nexec \"$KSP_EXE\" --quiet --exact held_kubectl --nocapture -- \"$@\"\n",
    );
    let own = std::env::current_exe().expect("this program");
    let held = world.folder.at("held");
    for (name, value) in [
        ("KSPROXY_KUBECTL", script.as_str()),
        ("KSP_EXE", own.to_str().expect("UTF-8")),
        ("KSP_HELD", held.as_str()),
    ] {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    let running = run(&world.env, kinds::all(), |_| {});
    until("the probe", || std::path::Path::new(&held).exists()).await;
    let pid_file = world.state("s/kube-lab.pid");
    let record = ksp_base::js::parse(&std::fs::read_to_string(&pid_file).expect("the pid file")).expect("JSON");
    let pid = i32::try_from(record["pid"].as_i64().expect("a pid")).expect("a pid");
    // The terminal gives the signal to the proxy and to `start` at once; the proxy can be seen gone first.
    ksp_base::session::signal(pid, libc::SIGINT).expect("a signal");
    tokio::time::sleep(Duration::from_millis(50)).await;
    running.signals.send(Signal::Interrupt);
    let (code, out, err) = running.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert_eq!(out, "");
    let lines = rows(&err);
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("SKIPPED") || line.contains("did not start")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.starts_with("-- session CLOSING Ctrl-C")),
        "{lines:?}"
    );
    assert!(!std::path::Path::new(&pid_file).exists());
    until("the proxy to be gone", || ksp_base::session::pid_gone(pid)).await;
}
