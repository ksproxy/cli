//! test/server-change-start.test.js: the line of a reconnect that gets another server from uriEnv, through start, with a
//! stand-in Redis server. The JavaScript makes the reconnect of its first case fail by refusing the credential after the
//! open (`ctx.onRefused`, which its wrapped redis kind calls). No kind of redis calls it, and no test kind stands for
//! redis here, so here that reconnect gets a value that cannot be used.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use ksp_base::{Env, js};
use ksp_start::start::StartOptions;
use ksp_start::targets::Named;
use ksp_wire::control::{Asked, Message, ask_control};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, launch, plain};

const LINE: &str = "now connects to another server (SHOP_URI changed)";

struct Server {
    port: u16,
}

// One request of the protocol of Redis: its words.
// The file of a socket is there a moment before it takes a connection.
fn listens(socket: &str) -> bool {
    std::os::unix::net::UnixStream::connect(socket).is_ok()
}

fn words(from: &mut impl BufRead) -> Option<Vec<String>> {
    let mut line = String::new();
    let number = |line: &mut String, from: &mut dyn BufRead| -> Option<usize> {
        line.clear();
        from.read_line(line).ok().filter(|n| *n > 0)?;
        line.get(1..)?.trim_ascii().parse().ok()
    };
    let count = number(&mut line, from)?;
    (0..count)
        .map(|_| {
            let length = number(&mut line, from)?;
            let mut word = vec![0; length + 2];
            from.read_exact(&mut word).ok()?;
            word.truncate(length);
            Some(String::from_utf8_lossy(&word).into_owned())
        })
        .collect()
}

fn server() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    // It ends with the test program.
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.expect("a connection");
            std::thread::spawn(move || {
                let mut reader = BufReader::new(socket.try_clone().expect("the socket"));
                while let Some(request) = words(&mut reader) {
                    let answer = match request.first().map(|w| w.to_ascii_uppercase()).as_deref() {
                        Some("PING") => "+PONG\r\n",
                        _ => "+OK\r\n",
                    };
                    if socket.write_all(answer.as_bytes()).is_err() {
                        break;
                    }
                }
            });
        }
    });
    Server { port }
}

fn redis_at(server: &Server, db: u32) -> String {
    format!("redis://:pw-moved-5c1d@127.0.0.1:{}/{db}", server.port)
}

struct Run {
    world: World,
    term: Term,
}

// A world whose variable SHOP_URI is the output of a secret command, read from a file at each run.
fn world(mut inventory: Value, first: &str) -> (World, Env) {
    let folder = World::new(&json!({}));
    let value = folder.folder.at("value");
    std::fs::write(&value, first).expect("written");
    let program = folder
        .folder
        .script("secret", &format!("#!/bin/sh\nexec cat '{value}'\n"));
    inventory["secrets"] = json!({"SHOP_URI": {"command": [program]}});
    let mut world = World::new(&inventory);
    world.env.insert("VALUE_FILE".into(), value);
    // The script lives as long as the world.
    std::mem::forget(folder);
    let env = env_of(&world, &[("KSPROXY_HEALTH_MS", "600000")]);
    (world, env)
}

async fn begin(world: World, env: &Env, kind: &str, names: &[&str]) -> Run {
    let named = Named {
        kinds: [(kind.to_owned(), names.iter().map(|n| (*n).to_owned()).collect())].into(),
        ports: None,
    };
    let options = StartOptions {
        named,
        ..StartOptions::default()
    };
    let term = launch(env, options, plain(), |_, _| {});
    term.shows("Leave this running").await;
    let socket = world.state("s/ctl-sock");
    term.until("the control socket", |_| listens(&socket)).await;
    Run { world, term }
}

impl Run {
    fn set(&self, value: &str) {
        std::fs::write(&self.world.env["VALUE_FILE"], value).expect("written");
    }

    // A reconnect: the messages about another server, and whether it ended well.
    async fn again(&self, name: &str) -> (Vec<String>, bool) {
        let mut said = Vec::new();
        let asked = ask_control(&self.world.state("s/ctl-sock"), name, |message| {
            match message {
                Message::Line(text) | Message::Error(text) if text.contains("another server") => said.push(text),
                _ => {}
            }
            true
        })
        .await;
        (said, asked == Asked::End(true))
    }

    fn audited(&self) -> Vec<String> {
        self.world
            .log()
            .iter()
            .filter(|e| {
                e.get("message")
                    .is_some_and(|m| js::to_text(m).contains("another server"))
            })
            .map(|e| ["event", "target", "message"].map(|key| js::to_text(&e[key])).join("|"))
            .collect()
    }

    // How often the screen said it; the run ends.
    async fn stop(self) -> usize {
        let (code, _, err) = self.term.stop().await;
        assert_eq!(code, Ok(0));
        err.lines().filter(|l| l.contains("another server")).count()
    }
}

fn redis(name: &str, uri: &str) -> Value {
    json!({"name": name, "uriEnv": uri, "allow": ["GET *"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_that_fails_leaves_the_server_last_used() {
    let (one, two) = (server(), server());
    let (world, env) = world(json!({"redis": [redis("cache", "SHOP_URI")]}), &redis_at(&one, 1));
    let run = begin(world, &env, "redis", &["cache"]).await;
    // A value that is no connection string: the target is skipped, and server one stays the one last used.
    run.set("not a string");
    assert_eq!(run.again("cache").await, (Vec::new(), false));
    run.set(&redis_at(&one, 2));
    assert_eq!(run.again("cache").await, (Vec::new(), true));
    run.set(&redis_at(&two, 1));
    assert_eq!(run.again("cache").await, (vec![format!("rds cache WARN {LINE}")], true));
    assert_eq!(run.audited(), [format!("target_warn|cache|{LINE}")]);
    assert_eq!(run.stop().await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_skipped_at_start_has_no_server_to_compare_with() {
    let (one, two) = (server(), server());
    let inventory = json!({"redis": [redis("cache", "SHOP_URI"), redis("keep", "KEEP_URI")]});
    let (world, mut env) = world(inventory, "not a string");
    env.insert("KEEP_URI".into(), redis_at(&one, 1));
    let run = begin(world, &env, "redis", &["cache", "keep"]).await;
    let err = run.term.err.text();
    assert!(
        err.lines()
            .any(|l| l.starts_with("rds   SKIPPED  cache") && l.contains("SHOP_URI ")),
        "{err}"
    );
    run.set(&redis_at(&one, 1));
    assert_eq!(run.again("cache").await, (Vec::new(), true));
    run.set(&redis_at(&two, 1));
    assert_eq!(run.again("cache").await, (vec![format!("rds cache WARN {LINE}")], true));
    assert_eq!(run.audited().len(), 1);
    assert_eq!(run.stop().await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn mongodb_which_has_uri_env_too_never_gets_the_line() {
    let inventory = json!({"mongodb": [{"name": "orders", "uriEnv": "SHOP_URI", "database": "shop",
        "allow": ["find orders"]}]});
    let (world, mut env) = world(inventory, "mongodb://report:pw-mongo-5c1d@db1.example.test:27017/");
    env.insert(
        "KSPROXY_MONGOSH".into(),
        world.folder.script("mongosh", "#!/bin/sh\necho '{\"ok\":1}'\n"),
    );
    let run = begin(world, &env, "mongodb", &["orders"]).await;
    run.set("mongodb://report:pw-mongo-5c1d@db2.example.test:27017/");
    assert_eq!(run.again("orders").await, (Vec::new(), true));
    assert!(run.audited().is_empty());
    assert_eq!(run.stop().await, 0);
}
