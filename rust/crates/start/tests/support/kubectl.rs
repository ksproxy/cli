//! A stand-in for kubectl, as that of the tests of ksp-kube: a script that runs this test program, which then answers
//! every request on the port of `kubectl proxy`.

#![allow(dead_code)]

use ksp_base::Env;

use crate::fake::Folder;

/// Puts the stand-in into the environment of a start.
pub fn with_kubectl(folder: &Folder, env: &mut Env) {
    let script = "#!/bin/sh\nexec \"$KSP_EXE\" --quiet --exact kubectl::fake_kubectl --nocapture -- \"$@\"\n";
    let program = folder.script("kubectl", script);
    let exe = std::env::current_exe().expect("this program");
    env.insert("KSPROXY_KUBECTL".into(), program);
    env.insert("KSP_EXE".into(), exe.display().to_string());
}

/// Not a test: the program that the script runs. Without its variable it does nothing.
#[test]
fn fake_kubectl() {
    if std::env::var_os("KSP_EXE").is_none() {
        return;
    }
    use std::io::{Read, Write};
    fn answer(mut socket: impl Read + Write) {
        let _ = socket.read(&mut [0; 1024]);
        let body = r#"{"major":"1","minor":"31","gitVersion":"v1.31.2"}"#;
        let _ = write!(
            socket,
            "HTTP/1.1 200 x\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    }
    // The proxy of the port forwards listens on a socket, that of a cluster on a port.
    if let Some(path) = std::env::args().find_map(|a| a.strip_prefix("--unix-socket=").map(str::to_owned)) {
        let listener = std::os::unix::net::UnixListener::bind(path).expect("the socket");
        listener
            .incoming()
            .for_each(|socket| answer(socket.expect("a connection")));
        return;
    }
    let port: u16 = std::env::args()
        .find_map(|a| a.strip_prefix("--port=").map(str::to_owned))
        .and_then(|p| p.parse().ok())
        .expect("a port");
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port");
    listener
        .incoming()
        .for_each(|socket| answer(socket.expect("a connection")));
}
