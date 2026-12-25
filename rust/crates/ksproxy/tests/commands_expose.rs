//! `ksproxy expose` beside a running `ksproxy start`, all of them the built program: the "Root" cases of
//! test/expose-command.test.js and test/expose-run.test.js. The targets are local folders, so that no ssh and no cluster
//! is needed.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::http::{Fetch, FetchRequest, NodeFetch};
use ksp_base::local_folder::FOLDER_HOLDS_PROTECTED;
use ksp_base::trust::{CaFile, apply_extra_cas};
use ksp_base::{Env, exec, js, started};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

#[path = "../../start/tests/support/ports.rs"]
mod pick;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const TLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tls");

// A short folder that goes with the test: the path of a socket has a limit. The default project with the local folder
// `work`, and `work` under the folder of the world.
struct World {
    folder: String,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

impl World {
    fn new(name: &str) -> World {
        let folder = format!("/tmp/kre-{}-{name}", tmp_names::tag());
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(format!("{folder}/config")).unwrap();
        std::fs::create_dir_all(format!("{folder}/work")).unwrap();
        let folder = std::fs::canonicalize(&folder).unwrap().to_str().unwrap().to_owned();
        std::fs::write(format!("{folder}/work/a.txt"), "hello a\n").unwrap();
        // A program that says its pid and stays.
        std::fs::write(
            format!("{folder}/work/slow.sh"),
            "echo $$ >pid.new\nmv pid.new pid\nexec sleep 60\n",
        )
        .unwrap();
        let inventory = json!({"local": [{"name": "work", "cwd": format!("{folder}/work"),
            "allow": ["cat *", "sh slow.sh"]}]});
        std::fs::write(format!("{folder}/config/inventory.json"), js::stringify(&inventory)).unwrap();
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
}

// The program as a process that runs until it is stopped, and what it wrote on both streams.
struct Running {
    child: Child,
    said: Arc<Mutex<String>>,
}

impl Running {
    fn new(world: &World, args: &[&str]) -> Running {
        let mut command = Command::from(exec::command(PROGRAM, &world.env));
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = started::spawn_alone(|| command.spawn()).unwrap();
        let said: Arc<Mutex<String>> = Arc::default();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        for stream in [
            Box::new(out) as Box<dyn tokio::io::AsyncRead + Send + Unpin>,
            Box::new(err),
        ] {
            let said = said.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stream).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let mut said = said.lock().unwrap();
                    said.push_str(&line);
                    said.push('\n');
                }
            });
        }
        Running { child, said }
    }

    fn said(&self) -> String {
        self.said.lock().unwrap().clone()
    }

    async fn says(&mut self, what: &str) {
        for _ in 0..2000 {
            if self.said().contains(what) {
                return;
            }
            let ended = self.child.try_wait().unwrap();
            assert!(ended.is_none(), "it ended before {what:?}: {}", self.said());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never {what:?}: {}", self.said());
    }

    // Ctrl-C, and the exit code.
    async fn stop(&mut self) -> Option<i32> {
        let pid = libc::pid_t::try_from(self.child.id().unwrap()).unwrap();
        // SAFETY: the signal goes to the child of this test, which has not been waited for.
        #[allow(unsafe_code)]
        let sent = unsafe { libc::kill(pid, libc::SIGINT) };
        assert_eq!(sent, 0);
        let ended = tokio::time::timeout(Duration::from_secs(30), self.child.wait()).await;
        ended.expect("it does not end").unwrap().code()
    }
}

async fn start(world: &World) -> Running {
    let mut start = Running::new(world, &["start", "--all"]);
    start.says("Leave this running").await;
    start
}

// `ksproxy expose`, with a token that is there before, since a pipe is shown no new one. Its port and the token.
async fn expose(world: &World, args: &[&str]) -> (Running, u16, String) {
    let token = ksp_wire::token::new_token(&world.env, ksp_base::time::now_ms()).unwrap();
    let port = pick::free_port();
    let listen = format!("127.0.0.1:{port}");
    let mut words = vec!["expose"];
    words.extend(args);
    words.extend(["--listen", &listen]);
    let mut expose = Running::new(world, &words);
    expose.says("/mcp\n").await;
    (expose, port, token.as_str().to_owned())
}

fn local_exec(command: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "local_exec", "arguments": {"target": "work", "command": command}}})
}

fn text_of(answer: &str) -> String {
    let answer = js::parse(answer).unwrap();
    answer["result"]["content"][0]["text"].as_str().unwrap().to_owned()
}

// The text of a call over the network.
async fn call(port: u16, token: &str, command: &str) -> String {
    let body = js::stringify(&local_exec(command));
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    text_of(answer.split_once("\r\n\r\n").unwrap().1)
}

// The text of the same call of a local agent, through `ksproxy mcp`.
async fn call_local(world: &World, command: &str) -> String {
    let mut mcp = Command::from(exec::command(PROGRAM, &world.env));
    mcp.arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let mut child = started::spawn_alone(|| mcp.spawn()).unwrap();
    let mut input = child.stdin.take().unwrap();
    let line = format!("{}\n", js::stringify(&local_exec(command)));
    input.write_all(line.as_bytes()).await.unwrap();
    let mut answers = BufReader::new(child.stdout.take().unwrap()).lines();
    let answer = tokio::time::timeout(Duration::from_secs(30), answers.next_line()).await;
    let answer = answer.expect("no answer").unwrap().expect("it ended");
    drop(input);
    child.wait().await.unwrap();
    text_of(&answer)
}

fn gone(pid: i32) -> bool {
    // SAFETY: signal 0 sends nothing and only asks whether the process is there.
    #[allow(unsafe_code)]
    let there = unsafe { libc::kill(pid, 0) } == 0;
    // One that has ended and was not waited for is over too.
    !there
        || std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| rest.starts_with('Z')))
}

// The pid that slow.sh wrote.
async fn slow_pid(world: &World) -> i32 {
    for _ in 0..2000 {
        let written = std::fs::read_to_string(world.at("work/pid")).unwrap_or_default();
        if let Ok(pid) = js::trim(&written).parse() {
            std::fs::remove_file(world.at("work/pid")).unwrap();
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the program of the call did not start");
}

async fn ends(pid: i32) {
    for _ in 0..500 {
        if gone(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the program {pid} stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_reach_a_start_that_begins_later_and_its_terminal_shows_the_exposure() {
    let world = World::new("calls");
    let (mut early, port, token) = expose(&world, &["--all-projects", "--all"]).await;
    early
        .says("[listen] default is not running: its calls are refused until you start it\n")
        .await;
    let refused = call(port, &token, "cat a.txt").await;
    assert!(refused.contains("ksproxy start"), "{refused}");
    let mut session = start(&world).await;
    assert!(call(port, &token, "cat a.txt").await.contains("hello a"));
    assert_eq!(early.stop().await, Some(0));

    let (mut served, port, token) = expose(&world, &["default/local"]).await;
    let bound = format!("on 127.0.0.1:{port}");
    session.says("EXPOSED").await;
    session.says(&bound).await;
    assert!(call(port, &token, "cat a.txt").await.contains("hello a"));
    served.says(" connected\n").await;
    session.says("from 127.0.0.1").await;
    assert_eq!(session.stop().await, Some(0));
    let after = call(port, &token, "cat a.txt").await;
    assert!(after.contains("ksproxy start"), "{after}");
    let mut session = start(&world).await;
    assert!(call(port, &token, "cat a.txt").await.contains("hello a"));
    assert_eq!(served.stop().await, Some(0));
    session.says(&format!("no longer exposed on 127.0.0.1:{port}")).await;
    assert_eq!(session.stop().await, Some(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_program_of_a_call_ends_with_expose_and_a_running_call_with_its_start() {
    let world = World::new("slow");
    let mut session = start(&world).await;
    let (mut served, port, token) = expose(&world, &["default/local"]).await;
    let asked = token.clone();
    let running = tokio::spawn(async move { call(port, &asked, "sh slow.sh").await });
    let pid = slow_pid(&world).await;
    // The end of start ends the call, long before its program would end.
    assert_eq!(session.stop().await, Some(0));
    let answer = tokio::time::timeout(Duration::from_secs(30), running).await;
    let answer = answer.expect("the call goes on").unwrap();
    assert!(answer.starts_with("REFUSED (local work): "), "{answer}");
    ends(pid).await;

    let mut session = start(&world).await;
    let asked = token.clone();
    let running = tokio::spawn(async move { call(port, &asked, "sh slow.sh").await });
    let pid = slow_pid(&world).await;
    assert_eq!(served.stop().await, Some(0));
    ends(pid).await;
    running.await.unwrap();
    assert!(!std::path::Path::new(&world.at("state/listen/listen.json")).exists());
    assert_eq!(session.stop().await, Some(0));
}

// One POST over TLS, to a certificate that this test process trusts.
async fn call_tls(port: u16, token: &str, command: &str) -> String {
    let url = format!("https://localhost:{port}/mcp");
    let headers = [
        ("authorization".to_owned(), format!("Bearer {token}")),
        ("content-type".to_owned(), "application/json".to_owned()),
    ];
    let body = js::stringify(&local_exec(command));
    let request = FetchRequest {
        method: "POST",
        url: &url,
        headers: &headers,
        body: Some(body.as_bytes()),
    };
    let mut reply = NodeFetch.fetch(request).await.expect("an answer over TLS");
    let mut answer = Vec::new();
    while let Some(piece) = reply.body.next().await.expect("the body") {
        answer.extend(piece);
    }
    let answer = String::from_utf8(answer).unwrap();
    assert_eq!(reply.status, 200, "{answer}");
    text_of(&answer)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_file_of_expose_is_refused_to_every_local_target_while_it_runs() {
    let world = World::new("tls");
    let ca = CaFile {
        written: "ca.crt".into(),
        path: format!("{TLS}/ca.crt"),
    };
    apply_extra_cas(&[ca], &world.env, &|_| {}).unwrap();
    let crt = format!("{TLS}/server.crt");
    let key = world.at("work/server.txt");
    std::fs::copy(format!("{TLS}/server.key"), &key).unwrap();
    let mut session = start(&world).await;
    assert!(call_local(&world, "cat a.txt").await.contains("hello a"));
    let words = ["default/local", "--tls-cert", &crt, "--tls-key", &key];
    let (mut served, port, token) = expose(&world, &words).await;
    assert!(served.said().contains(" (https)\n"), "{}", served.said());
    let refused = format!("REFUSED (local work): {FOLDER_HOLDS_PROTECTED}");
    assert_eq!(call_tls(port, &token, "cat a.txt").await, refused);
    assert_eq!(call_local(&world, "cat a.txt").await, refused);
    // status does not name the file.
    let mut status = Command::from(exec::command(PROGRAM, &world.env));
    let said = started::spawn_alone(|| status.arg("status").kill_on_drop(true).output());
    let said = String::from_utf8(said.await.unwrap().stdout).unwrap();
    assert!(said.contains("listening on ") && !said.contains("server.txt"), "{said}");
    assert_eq!(served.stop().await, Some(0));
    assert!(call_local(&world, "cat a.txt").await.contains("hello a"));

    // A key outside the folder of the target changes nothing for its calls.
    let outside = world.at("server.txt");
    std::fs::rename(&key, &outside).unwrap();
    let words = ["default/local", "--tls-cert", &crt, "--tls-key", &outside];
    let (mut served, port, token) = expose(&world, &words).await;
    assert!(call_tls(port, &token, "cat a.txt").await.contains("hello a"));
    assert_eq!(served.stop().await, Some(0));
    assert_eq!(session.stop().await, Some(0));
}
