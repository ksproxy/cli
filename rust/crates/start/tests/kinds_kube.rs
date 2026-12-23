//! test/kube-group.test.js: a Ctrl-C at the terminal while the kubectl proxy of a cluster is probed.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/kubectl.rs"]
mod kubectl;
#[path = "support/ports.rs"]
mod pick;
#[path = "support/session.rs"]
mod session;
mod support;

use std::io::Read;
use std::net::TcpListener;

use compare::{Script, compare};
use kinds::{inventory, ready, rows, stop, until};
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
            std::fs::write(&held, std::process::id().to_string()).expect("written");
        }
        kept.push(stream);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ctrl_c_that_ends_the_proxy_while_it_is_probed_closes_without_a_line_of_the_cluster() {
    let mut world = World::new(&json!({}));
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let port = pick::free_port();
    inventory(
        &world,
        &json!({ "targets": { "kubernetes": [
            { "name": "lab", "kubeconfig": kubeconfig, "proxyPort": port, "allow": ["get ..."] },
        ] } }),
    );
    let script = world.folder.script(
        "kubectl",
        // The server is a child of the proxy that a Ctrl-C does not end, so that the probe still waits once the proxy is
        // gone, and the test says when it ends.
        "#!/bin/sh\n\"$KSP_EXE\" --quiet --exact held_kubectl --nocapture -- \"$@\" &\nwait\n",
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
    let server: i32 = std::fs::read_to_string(&held)
        .expect("the server")
        .parse()
        .expect("a pid");
    // The terminal gives the signal to the proxy and to `start` at once; the proxy can be seen gone first. It is gone
    // once start has reaped it; then the probe ends, and the signal to `start` comes right after.
    ksp_base::session::signal(pid, libc::SIGINT).expect("a signal");
    until("the proxy to be reaped", || ksp_base::session::pid_gone(pid)).await;
    ksp_base::session::signal(server, libc::SIGKILL).expect("a signal");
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

#[test]
fn fake_kubectl() {
    kubectl::proxy();
}

// A cluster that rejects the credential, with `fileRoots`.
fn rejected(port: u16) -> World {
    let mut world = World::new(&json!({}));
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    inventory(
        &world,
        &json!({ "targets": { "kubernetes": [
            { "name": "lab", "kubeconfig": kubeconfig, "proxyPort": port, "allow": ["get ..."],
              "fileRoots": [world.folder.path()] },
        ] } }),
    );
    let script = world.folder.script("kubectl", kubectl::SCRIPT);
    let own = std::env::current_exe().expect("this program");
    for (name, value) in [
        ("KSPROXY_KUBECTL", script.as_str()),
        ("KSP_EXE", own.to_str().expect("UTF-8")),
        ("KSP_FAKE_STATUS", "401"),
    ] {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    world
}

#[tokio::test(flavor = "multi_thread")]
async fn what_open_keeps_of_a_cluster_is_warned_about_and_recorded() {
    let world = rejected(pick::free_port());
    let running = run(&world.env, kinds::all(), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("kube WARN lab ") && !line.contains("is old")),
        "{lines:?}"
    );
    let session = world.session().expect("a session");
    let lab = &session["targets"][0];
    assert_eq!(lab["state"], "auth");
    assert_eq!(lab["fileRoots"], json!([world.folder.path()]), "{lab}");
    assert!(
        lab["protected"].is_array() && lab.get("protectedProblem").is_none(),
        "{lab}"
    );
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_cluster_that_rejects_the_credential_is_that_of_node() {
    // The same port for both, which run one after the other: it is in the lines.
    let port = pick::free_port();
    let (ours, theirs) = (rejected(port), rejected(port));
    let script = Script {
        format: None,
        calls: Vec::new(),
        reconnects: vec!["lab".to_owned()],
        stop: Signal::Interrupt,
    };
    compare(&ours, &theirs, &script).await;
}
