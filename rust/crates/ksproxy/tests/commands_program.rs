//! What only the built program shows: `ksproxy mcp` on the real standard input and output, the helper of a saved ssh
//! password, which runs the program file, and that `doctor` never makes a login in a browser.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::{Env, exec, js, started};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const FAKE_SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ssh/tests/common/fake-ssh.sh");

// A short folder that goes with the test: the path of a socket has a limit.
struct World {
    folder: String,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

fn script(file: &str, text: &str) {
    started::spawn_alone(|| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(file, text).unwrap();
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
    });
}

impl World {
    fn new(name: &str, inventory: &Value) -> World {
        let folder = format!("/tmp/krg-{}-{name}", std::process::id());
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(format!("{folder}/config")).unwrap();
        let folder = std::fs::canonicalize(&folder).unwrap().to_str().unwrap().to_owned();
        std::fs::write(format!("{folder}/config/inventory.json"), js::stringify(inventory)).unwrap();
        let env = [
            ("HOME", folder.clone()),
            ("KSPROXY_CONFIG_DIR", format!("{folder}/config")),
            ("KSPROXY_STATE_DIR", format!("{folder}/state")),
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("NO_COLOR", "1".to_owned()),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        World { folder, env }
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.folder)
    }

    async fn run(&self, args: &[&str]) -> (Option<i32>, String) {
        let mut command = Command::from(exec::command(PROGRAM, &self.env));
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let child = started::spawn_alone(|| command.spawn()).unwrap();
        let out = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output())
            .await
            .expect("the program did not end")
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (out.status.code(), String::from_utf8(said).unwrap())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_speaks_on_standard_input_and_output_and_says_the_rest_on_standard_error() {
    let inventory = json!({"local": [{"name": "work", "cwd": "/usr", "allow": ["true"]}]});
    let world = World::new("mcp", &inventory);
    let dir = ksp_base::paths::session_dir(&world.env).unwrap();
    ksp_base::paths::ensure_dir(&dir).unwrap();
    // A folder that holds no program folder: those of the PATH that lie inside it are left out, and /usr holds
    // /usr/bin, where a Mac has `true`.
    let work = world.at("work");
    std::fs::create_dir_all(&work).unwrap();
    let session = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-05T00:00:00.000Z",
        "targets": [{"kind": "local", "name": "work", "description": "", "allow": ["true"], "cwd": work,
            "path": "/usr/bin:/bin", "protected": [], "state": "up"}]});
    ksp_base::session::write_session(&dir, &session).unwrap();
    // A folder where the log goes: each call says on standard error that it cannot write its line.
    std::fs::create_dir_all(world.at("state/logs/audit.log")).unwrap();
    let mut command = Command::from(exec::command(PROGRAM, &world.env));
    command
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = started::spawn_alone(|| command.spawn()).unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut answers = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = async |id: u32, method: &str, params: Value| {
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let line = format!("{}\n", js::stringify(&message));
        input.write_all(line.as_bytes()).await.unwrap();
        let answer = tokio::time::timeout(Duration::from_secs(30), answers.next_line()).await;
        let answer = js::parse(&answer.expect("no answer").unwrap().expect("it ended")).unwrap();
        assert_eq!(answer["id"], json!(id), "{answer}");
        answer["result"].clone()
    };
    let started = ask(
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
    )
    .await;
    assert_eq!(started["serverInfo"]["name"], "ksproxy", "{started}");
    let listed = ask(2, "tools/list", json!({})).await;
    let names: Vec<&str> = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(names, ["list_targets", "ssh_exec", "kubectl", "local_exec"]);
    let call = json!({"name": "local_exec", "arguments": {"target": "work", "command": "true"}});
    let called = ask(3, "tools/call", call).await;
    assert_eq!(called["isError"], false, "{called}");
    // The end of the input ends it.
    drop(input);
    let mut said = String::new();
    child.stderr.take().unwrap().read_to_string(&mut said).await.unwrap();
    assert!(said.starts_with("ksproxy: could not write audit log: "), "{said}");
    let ended = tokio::time::timeout(Duration::from_secs(30), child.wait()).await;
    assert_eq!(ended.expect("it does not end").unwrap().code(), Some(0));
}

const PASSWORD: &str = "made-up horse 7";

// One ssh server with a saved password, and the stand-in ssh that asks for it.
fn with_password(name: &str, given: &str) -> World {
    let inventory = json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"],
        "credentials": {"password": {"from": "env", "key": "WEB1_PASSWORD"}}}]});
    let mut world = World::new(name, &inventory);
    script(&world.at("ssh"), &std::fs::read_to_string(FAKE_SSH).unwrap());
    std::fs::write(world.at("ask"), "password\n").unwrap();
    for (key, value) in [
        ("KSPROXY_SSH", world.at("ssh")),
        ("KSPROXY_FAKE_PASSWORD", PASSWORD.to_owned()),
        ("KSPROXY_FAKE_ASKLOG", world.at("asked")),
        ("WEB1_PASSWORD", given.to_owned()),
    ] {
        world.env.insert(key.to_owned(), value);
    }
    world
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_ssh_password_is_given_to_ssh_by_the_program_itself() {
    let world = with_password("right", PASSWORD);
    let (code, said) = world.run(&["doctor"]).await;
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains(PASSWORD), "{said}");
    let asked = std::fs::read_to_string(world.at("asked")).unwrap();
    assert!(
        asked.lines().count() == 1 && asked.contains(" right alice@web1.example.com's password: "),
        "{asked}"
    );

    let world = with_password("wrong", "not that one");
    let (code, said) = world.run(&["doctor"]).await;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(" FAIL ") && !said.contains("not that one"), "{said}");
    let asked = std::fs::read_to_string(world.at("asked")).unwrap();
    assert!(asked.contains(" wrong alice@web1.example.com's password: "), "{asked}");
}

// A server that wants a login for everything, and keeps the lines that it was asked.
fn guarded() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut some = [0_u8; 4096];
            let read = stream.read(&mut some).unwrap_or(0);
            let text = String::from_utf8_lossy(&some[..read]).into_owned();
            into.lock()
                .unwrap()
                .push(text.lines().next().unwrap_or_default().to_owned());
            let answer = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream.write_all(answer.as_bytes()).ok();
        }
    });
    (port, asked)
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_never_makes_a_login_in_a_browser() {
    let (port, asked) = guarded();
    let inventory = json!({"mcp": [{"name": "api", "url": format!("http://127.0.0.1:{port}/mcp"), "login": "oauth",
        "allow": ["tool_1"]}]});
    let mut world = World::new("browser", &inventory);
    std::fs::create_dir(world.at("bin")).unwrap();
    // Stand-ins for the opener of macOS and of a Linux desktop.
    for name in ["open", "xdg-open"] {
        let text = format!("#!/bin/sh\necho opened >>{}\n", world.at("opened"));
        script(&world.at(&format!("bin/{name}")), &text);
    }
    let path = format!("{}:/usr/bin:/bin", world.at("bin"));
    world.env.insert("PATH".into(), path);
    world.env.insert("DISPLAY".into(), ":0".into());
    let (code, said) = world.run(&["doctor"]).await;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(" FAIL "), "{said}");
    assert!(
        !std::path::Path::new(&world.at("opened")).exists(),
        "a browser was opened: {said}"
    );
    let asked = asked.lock().unwrap();
    assert!(
        !asked
            .iter()
            .any(|line| line.contains("/register") || line.contains("/authorize")),
        "{asked:?}"
    );
}
