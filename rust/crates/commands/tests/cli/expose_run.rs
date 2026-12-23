//! test/expose-run.test.js, whole: `ksproxy start`, `ksproxy expose`, a caller of the network and a local agent through
//! `ksproxy mcp` at once, each with its own host and signals.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_base::{Env, js};
use ksp_commands::{Stdio, run_with};
use ksp_start::signals::{ProcessSignals, Signal};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};

use crate::common::{Keep, World, host};
use crate::doctor::until;
use crate::expose::rpc;
use crate::start::Running;

const REVIEW_VAR: &str = "SHOP_REVIEW_KEY";
// A credential of the project ops, which no list here names.
const OTHER_VAR: &str = "OPS_REVIEW_KEY";

// The default inventory: the ssh server web1 and the local folders work and notes, and a reviewer that no target uses.
fn world() -> World {
    let mut w = World::new();
    let ssh = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-master.sh");
    w.env.insert("KSPROXY_SSH".into(), ssh.into());
    w.env.insert("NO_COLOR".into(), "1".into());
    let local = |name: &str| {
        w.put(&format!("{name}/a.txt"), format!("hello from {name}\n"));
        json!({"name": name, "cwd": w.at(name), "description": format!("the {name} folder"), "allow": ["cat *"]})
    };
    let reviewer =
        |variable: &str| json!({"baseUrl": "https://review.example.com/v1", "model": "test-model", "keyEnv": variable});
    w.inventory(json!({
        "reviewers": {"r1": reviewer(REVIEW_VAR)},
        "targets": {
            "ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime", "sleep 10"]}],
            "local": [local("work"), local("notes")],
        },
    }));
    w.project("ops", json!({"reviewers": {"r1": reviewer(OTHER_VAR)}}));
    w
}

struct Served {
    signals: ProcessSignals,
    done: tokio::task::JoinHandle<i32>,
    port: u16,
    token: String,
}

impl Served {
    // `ksproxy expose LIST`, with a token that is there before.
    async fn new(w: &World, list: &str, env: Env) -> Served {
        let token = ksp_wire::token::new_token(&w.env, ksp_base::time::now_ms()).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let out = Arc::new(Keep::default());
        let err = Arc::new(Keep::default());
        let signals = ProcessSignals::listen().unwrap();
        let mut made = host(out.clone(), err.clone());
        made.signals = Some(signals.clone());
        made.input_tty = Some(false);
        let listen = format!("127.0.0.1:{port}");
        let words = ["expose", list, "--listen", &listen].map(str::to_owned).to_vec();
        let done = tokio::spawn(async move { run_with(words, env, made).await });
        until("the listener", || {
            assert!(!done.is_finished(), "{}", err.text.lock().unwrap());
            out.text.lock().unwrap().contains("[listen] default: http://")
        })
        .await;
        Served {
            signals,
            done,
            port,
            token: token.as_str().to_owned(),
        }
    }

    async fn ask(&self, method: &str, params: Value) -> Value {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let (status, body) = rpc(self.port, &self.token, "/mcp", message).await;
        assert_eq!(status, 200, "{body}");
        js::parse(&body).unwrap()["result"].clone()
    }

    async fn call(&self, name: &str, args: Value) -> String {
        text(&self.ask("tools/call", json!({"name": name, "arguments": args})).await)
    }

    async fn stop(self) -> i32 {
        self.signals.send(Signal::Interrupt);
        until("expose to end", || self.done.is_finished()).await;
        self.done.await.unwrap()
    }
}

// `ksproxy mcp`, as a local agent runs it: one request and its result at a time.
struct Agent {
    input: DuplexStream,
    answers: Lines<BufReader<DuplexStream>>,
    done: tokio::task::JoinHandle<i32>,
    _signals: tokio::sync::mpsc::UnboundedSender<i32>,
}

impl Agent {
    fn new(w: &World) -> Agent {
        let (input, server_in) = tokio::io::duplex(1 << 16);
        let (server_out, output) = tokio::io::duplex(1 << 16);
        let (send, signals) = tokio::sync::mpsc::unbounded_channel();
        let made = host(Arc::default(), Arc::default());
        *made.stdio.lock().unwrap() = Some(Stdio {
            input: Box::new(server_in),
            output: Box::new(server_out),
            signals,
        });
        let env = w.env.clone();
        let done = tokio::spawn(async move { run_with(vec!["mcp".to_owned()], env, made).await });
        Agent {
            input,
            answers: BufReader::new(output).lines(),
            done,
            _signals: send,
        }
    }

    async fn ask(&mut self, method: &str, params: Value) -> Value {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let line = format!("{}\n", js::stringify(&message));
        self.input.write_all(line.as_bytes()).await.unwrap();
        let answer = self.answers.next_line().await.unwrap().expect("an answer");
        js::parse(&answer).unwrap()["result"].clone()
    }

    async fn call(&mut self, name: &str, args: Value) -> String {
        text(&self.ask("tools/call", json!({"name": name, "arguments": args})).await)
    }

    async fn end(self) {
        drop(self.input);
        self.done.await.unwrap();
    }
}

fn text(result: &Value) -> String {
    js::to_text(&result["content"][0]["text"])
}

fn targets(listed: &str) -> Vec<String> {
    let listed = js::parse(listed).unwrap();
    let targets = listed["targets"].as_array().unwrap().iter();
    targets.map(|target| js::to_text(&target["name"])).collect()
}

fn tools(result: &Value) -> Vec<String> {
    let tools = result["tools"].as_array().unwrap().iter();
    tools.map(|tool| js::to_text(&tool["name"])).collect()
}

fn cat(target: &str) -> Value {
    json!({"target": target, "command": "cat a.txt"})
}

#[tokio::test(flavor = "multi_thread")]
async fn one_target_of_a_project_exposed_is_all_the_network_sees_and_calls() {
    let w = world();
    let session = Running::new(&w, &["start", "--all"]).await;
    let served = Served::new(&w, "default/local/work", w.env.clone()).await;
    let mut local = Agent::new(&w);

    assert_eq!(targets(&served.call("list_targets", json!({})).await), ["work"]);
    assert_eq!(
        tools(&served.ask("tools/list", json!({})).await),
        ["list_targets", "local_exec"]
    );
    assert!(served.call("local_exec", cat("work")).await.contains("hello from work"));
    assert_eq!(
        served.call("local_exec", cat("notes")).await,
        "unknown local target \"notes\". Open targets: work"
    );
    let rows: Vec<(String, String)> = w
        .read("st/logs/audit.log")
        .lines()
        .map(|line| js::parse(line).unwrap())
        .filter(|row| row["event"] == "call" && row["target"] == "notes")
        .map(|row| (js::to_text(&row["decision"]), js::to_text(&row["short"])))
        .collect();
    assert_eq!(rows, [("refused".to_owned(), "not exposed".to_owned())]);

    assert_eq!(
        targets(&local.call("list_targets", json!({})).await),
        ["web1", "work", "notes"]
    );
    assert!(tools(&local.ask("tools/list", json!({})).await).contains(&"ssh_exec".to_owned()));
    assert!(
        local
            .call("local_exec", cat("notes"))
            .await
            .contains("hello from notes")
    );

    local.end().await;
    assert_eq!(served.stop().await, 0);
    assert_eq!(session.stop().await.0, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn start_ends_and_begins_again_while_expose_stays_and_a_running_call_ends_with_its_session() {
    let w = world();
    let session = Running::new(&w, &["start", "--all"]).await;
    // The variables of expose alone: what its own ssh sees, a call that takes ten seconds, and credentials that no
    // program of a call may get.
    let mut env = w.env.clone();
    env.insert("KSPROXY_FAKE_NAMES".into(), w.at("names"));
    env.insert("KSPROXY_FAKE_SHELL".into(), "1".into());
    env.insert(REVIEW_VAR.into(), "a-made-up-review-key".into());
    env.insert(OTHER_VAR.into(), "another-made-up-key".into());
    let served = Served::new(&w, "default/local/work,default/ssh/web1", env).await;
    let mut local = Agent::new(&w);
    assert_eq!(targets(&served.call("list_targets", json!({})).await), ["web1", "work"]);
    assert_eq!(
        targets(&local.call("list_targets", json!({})).await),
        ["web1", "work", "notes"]
    );

    // The call runs a program in expose; the end of start ends it, long before its ten seconds.
    let from = Instant::now();
    let slow = served.call("ssh_exec", json!({"server": "web1", "command": "sleep 10"}));
    let ended = async {
        until("the call to run", || {
            w.exists("names") && w.read("st/logs/audit.log").contains("\"call_start\"")
        })
        .await;
        assert_eq!(session.stop().await.0, 0);
    };
    let (answer, ()) = tokio::join!(slow, ended);
    assert!(answer.starts_with("REFUSED (ssh web1): "), "{answer}");
    assert!(
        from.elapsed() < Duration::from_secs(9),
        "the call ended after {:?}",
        from.elapsed()
    );
    // The ssh of expose got no credential of any project.
    let names = w.read("names");
    assert!(
        names.lines().any(|line| line == "PATH") && names.lines().any(|line| line == "KSPROXY_FAKE_NAMES"),
        "{names}"
    );
    for credential in [REVIEW_VAR, OTHER_VAR] {
        assert!(
            !names.lines().any(|line| line == credential),
            "a program of a call got {credential}: {names}"
        );
    }
    assert!(served.call("local_exec", cat("work")).await.contains("ksproxy start"));

    let session = Running::new(&w, &["start", "--all"]).await;
    assert!(served.call("local_exec", cat("work")).await.contains("hello from work"));
    assert_eq!(targets(&served.call("list_targets", json!({})).await), ["web1", "work"]);
    assert!(!served.done.is_finished(), "expose stayed");

    local.end().await;
    assert_eq!(served.stop().await, 0);
    assert_eq!(session.stop().await.0, 0);
}
