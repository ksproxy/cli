//! test/reconnect-cli.test.js, the two cases that start the program. "Root": they pass once all four parts of wave 2 are
//! in, and are ignored until then.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ksp_base::{Env, js, paths, session};
use ksp_wire::control::{ControlSend, ControlServer, Message, REQUEST_TIMEOUT, start_control_server};
use serde_json::json;

const ADDRESS: &str = "https://auth.example.com/authorize?x=1";

// A short folder, also on a Mac: the path of a socket has a limit.
struct World {
    folder: String,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

// A world with a live session (this process) that selects the name.
fn world(selected: &str) -> World {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = format!("/tmp/ksrr-{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::SeqCst));
    std::fs::create_dir_all(format!("{folder}/c")).unwrap();
    let env: Env = [
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("KSPROXY_STATE_DIR", format!("{folder}/s")),
        ("KSPROXY_CONFIG_DIR", format!("{folder}/c")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let dir = paths::session_dir(&env).unwrap();
    paths::ensure_dir(&dir).unwrap();
    let file = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-05T00:00:00.000Z",
        "targets": [], "selected": [{"kind": "ssh", "name": selected}]});
    session::write_session(&dir, &file).unwrap();
    paths::ensure_dir(&paths::socket_dir(&env).unwrap()).unwrap();
    World { folder, env }
}

// A server that sends these messages and then keeps its side open until it is closed.
fn serve(w: &World, messages: Vec<Message>, then: Option<(String, Vec<Message>)>) -> ControlServer {
    let messages = Arc::new((messages, then));
    let handle = Arc::new(move |_: String, send: ControlSend, mut stop: ksp_base::traits::Stop| {
        let messages = messages.clone();
        let work = async move {
            for message in &messages.0 {
                send.send(message);
            }
            if let Some((file, last)) = &messages.1 {
                // Until the opener wrote what it got.
                while !std::path::Path::new(file).exists() && !*stop.borrow() {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                for message in last {
                    send.send(message);
                }
            }
            let _ = stop.wait_for(|stop| *stop).await;
        };
        Box::pin(work) as ksp_base::traits::Boxed<'static, ()>
    });
    let socket = paths::control_socket_path(&w.env).unwrap();
    start_control_server(&socket, handle, REQUEST_TIMEOUT).unwrap()
}

// The program as a child, killed when the test is over its time.
async fn child(w: &World, args: &[&str]) -> (Option<i32>, String, String) {
    let mut command = tokio::process::Command::from(ksp_base::exec::command(env!("CARGO_BIN_EXE_ksproxy"), &w.env));
    command.args(args).stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(60), command.output())
        .await
        .expect("the command did not end by itself")
        .unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "Root: needs the whole program"]
async fn the_command_ends_by_itself_after_the_end_with_the_connection_still_open() {
    for (well, code) in [(true, 0), (false, 1)] {
        let w = world("web1");
        let server = serve(&w, vec![Message::Line("ssh web1 UP".into()), Message::End(well)], None);
        let got = child(&w, &["reconnect", "web1"]).await;
        assert_eq!(got, (Some(code), "ssh web1 UP\n".to_owned(), String::new()));
        server.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "Root: needs the whole program"]
async fn the_command_opens_the_address_without_the_credential_variables() {
    let mut w = world("cloudflare");
    let bin = format!("{}/bin", w.folder);
    std::fs::create_dir(&bin).unwrap();
    let seen = format!("{bin}/seen");
    // Stand-ins for the opener of macOS and of a Linux desktop: they open nothing.
    for name in ["open", "xdg-open"] {
        let file = format!("{bin}/{name}");
        let script = format!(
            "#!/bin/sh\n{{ printf 'argument %s\\n' \"$@\"; /usr/bin/env; }} > {seen}.new\n/bin/mv {seen}.new {seen}\n"
        );
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let inventory = json!({"mcp": [{"name": "api", "url": "https://mcp.example.com/mcp", "login": "token",
        "tokenEnv": "CLOUDFLARE_API_TOKEN", "allow": ["get_issue"]}]});
    std::fs::write(format!("{}/c/inventory.json", w.folder), js::stringify(&inventory)).unwrap();
    for (name, value) in [
        ("PATH", bin.as_str()),
        ("DISPLAY", ":0"),
        ("CLOUDFLARE_API_TOKEN", "good-value"),
    ] {
        w.env.insert(name.into(), value.into());
    }
    let last = vec![Message::Line("mcp cloudflare UP".into()), Message::End(true)];
    let server = serve(&w, vec![Message::Login(ADDRESS.into())], Some((seen.clone(), last)));
    let got = child(&w, &["reconnect", "cloudflare"]).await;
    let said = format!("open this address in a browser to log in:\n{ADDRESS}\nwaiting for the login in the browser\n");
    assert_eq!(got, (Some(0), "mcp cloudflare UP\n".to_owned(), said));
    let opened = std::fs::read_to_string(&seen).unwrap();
    assert!(opened.starts_with(&format!("argument {ADDRESS}\n")), "{opened}");
    assert!(opened.lines().any(|line| line == "DISPLAY=:0"));
    assert!(!opened.contains("good-value") && !opened.contains("CLOUDFLARE_API_TOKEN"));
    server.close().await;
}
