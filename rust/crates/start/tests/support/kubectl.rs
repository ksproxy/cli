//! A stand-in of `kubectl proxy`: the test program itself (test/fixtures/fake-kubectl.js). Its command line holds
//! " proxy ", as that of kubectl does, and it answers every request with 200.

use std::io::{Read, Write};
use std::net::TcpListener;

/// The program that `KSPROXY_KUBECTL` names: it runs the test `fake_kubectl` of the program in KSP_EXE.
pub const SCRIPT: &str = "#!/bin/sh\nexec \"$KSP_EXE\" --quiet --exact fake_kubectl --nocapture -- \"$@\"\n";

/// The body of the test `fake_kubectl`; nothing in a run of the tests.
pub fn proxy() {
    if std::env::var_os("KSP_EXE").is_none() {
        return;
    }
    let port: u16 = std::env::args()
        .find_map(|word| word.strip_prefix("--port=").and_then(|port| port.parse().ok()))
        .expect("a port");
    let status = std::env::var("KSP_FAKE_STATUS").unwrap_or_else(|_| "200".into());
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("the port");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let status = status.clone();
        std::thread::spawn(move || {
            let mut asked = [0_u8; 4096];
            if stream.read(&mut asked).is_ok_and(|read| read > 0) {
                let body = "{\"kind\":\"Status\",\"items\":[]}";
                let answer = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).ok();
            }
        });
    }
}
