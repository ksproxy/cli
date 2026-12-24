//! The cases of the JavaScript tests of the mongodb kind that the replay does not reach: `perform`, `open` and `doctor`
//! with a stand-in mongosh, through a tunnel too, and the contract. CASES.md names them.

use ksp_base::allowlist::Decision;
use ksp_base::traits::{
    CallCtx, CheckCtx, Checkup, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, Tool, Tunnel,
    TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, stand_ins};
use ksp_data::mongodb::MongodbKind;
use ksp_data::mongodb::document::{password_parts, read_command, service_address, through_tunnel, uri_pieces};
use ksp_data::mongodb::script::{CLIENT_ARGS, FIXED_SCRIPT};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

mod common;
use common::{Scratch, object};

const URI: &str = "mongodb://agent:s3cret%20word@db1.example.com/shop";

/// A stand-in mongosh: it writes its arguments and its environment into `seen` beside it, then does what the file
/// `does` says.
const MONGOSH: &str = "#!/bin/sh\nhere=$(dirname \"$0\")\n{ for a in \"$@\"; do printf '<%s>' \"$a\"; done; echo; /usr/bin/env; echo \"cwd $(pwd)\"; } > \"$here/seen\"\n. \"$here/does\"\n";

struct World {
    scratch: Scratch,
    env: Env,
    program: String,
}

fn world(name: &str, does: &str) -> World {
    let scratch = Scratch::new(name);
    scratch.file("does", does, 0o644);
    let program = scratch.file("mongosh", MONGOSH, 0o755);
    let env = [
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ("HOME".to_owned(), "/home-of-ksproxy".to_owned()),
        ("KSPROXY_STATE_DIR".to_owned(), scratch.at("st")),
        ("KSPROXY_MONGOSH".to_owned(), program.clone()),
    ];
    World {
        env: env.into_iter().collect(),
        program,
        scratch,
    }
}

impl World {
    fn does(&self, script: &str) {
        self.scratch.file("does", script, 0o644);
    }

    /// What the stand-in was given: the line of its arguments (which ends where the last one does), and the variables.
    fn seen(&self) -> (String, Vec<String>) {
        let text = std::fs::read_to_string(self.scratch.at("seen")).unwrap_or_default();
        let end = text.find(">\n").map_or(text.len(), |at| at + 1);
        (text[..end].to_owned(), text[end..].lines().map(str::to_owned).collect())
    }

    fn variable(&self, name: &str) -> Option<String> {
        let start = format!("{name}=");
        self.seen()
            .1
            .iter()
            .find_map(|line| line.strip_prefix(&start).map(str::to_owned))
    }
}

struct Loopback;

impl Tunnel for Loopback {
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        Some(("127.0.0.1".into(), 50001, None))
    }
}

struct NoAddress;

impl Tunnel for NoAddress {}

fn target(world: &World, over: Value) -> Object {
    let mut target = object(&json!({
        "kind": "mongodb", "name": "orders", "uriEnv": "ORDERS_URI", "database": "shop", "writes": false,
        "joins": false, "description": "", "allow": ["find orders", "ping", "explain find orders"], "block": [],
        "program": world.program,
    }));
    target.extend(object(&over));
    target
}

fn secrets(uri: &str) -> Env {
    [("ORDERS_URI".to_owned(), uri.to_owned())].into_iter().collect()
}

fn decide(target: &Object, call: &Value) -> Decided {
    MongodbKind.decide(target, call, &Env::new())
}

struct How {
    tunnel: Option<Arc<dyn Tunnel>>,
    uri: String,
    time_limit: Duration,
    stop: watch::Receiver<bool>,
}

fn how() -> How {
    How {
        tunnel: None,
        uri: URI.to_owned(),
        time_limit: Duration::from_secs(60),
        stop: watch::channel(false).1,
    }
}

async fn perform(
    world: &World,
    target: &Object,
    call: Value,
    decided: &Decided,
    how: How,
) -> Result<Performed, String> {
    let secrets = secrets(&how.uri);
    let opened = Opened {
        tunnel: how.tunnel,
        ..Opened::default()
    };
    let ctx = CallCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: how.time_limit,
        max_bytes: 262_144,
        stop: how.stop,
        input: &call,
        opened: &opened,
    };
    MongodbKind.perform(target, decided, ctx).await
}

async fn run(world: &World, over: Value, call: Value, how: How) -> Result<Performed, String> {
    let target = target(world, over);
    let decided = decide(&target, &call);
    assert!(decided.is_allowed(), "{call}");
    perform(world, &target, call, &decided, how).await
}

#[tokio::test]
async fn perform_gives_the_fixed_arguments_and_the_call_in_the_environment() {
    let world = world("mongo-perform", "echo '{\"ok\":1}'");
    let call = json!({ "command": { "find": "orders", "filter": { "status": "open" } } });
    let got = run(&world, json!({}), call, how()).await.unwrap();
    assert_eq!((got.exit_code, got.stdout.as_str()), (Some(0), "{\"ok\":1}\n"));
    let (args, _) = world.seen();
    let expected: String = CLIENT_ARGS.iter().map(|arg| format!("<{arg}>")).collect();
    assert_eq!(args, expected);
    assert_eq!(world.variable("MGO_URI").as_deref(), Some(URI));
    assert_eq!(world.variable("MGO_DB").as_deref(), Some("shop"));
    assert_eq!(world.variable("MGO_READ").as_deref(), Some("1"));
    let sent = "{\"find\":\"orders\",\"filter\":{\"status\":\"open\"},\"limit\":100,\"batchSize\":100,\"singleBatch\":true,\"maxTimeMS\":59000}";
    assert_eq!(world.variable("MGO_DOC").as_deref(), Some(sent));
    // HOME of the client is the folder of the call, which is gone.
    let home = world.variable("HOME").unwrap();
    assert!(home.starts_with(&world.scratch.at("st/run/cmd-")), "{home}");
    assert!(!std::path::Path::new(&home).exists());
    assert!(world.variable("KSPROXY_MONGOSH").is_none());
    // A command that asks about one server stays on the primary.
    run(&world, json!({}), json!({ "command": { "ping": 1 } }), how())
        .await
        .unwrap();
    assert_eq!(world.variable("MGO_READ"), None);
}

#[tokio::test]
async fn with_a_tunnel_the_string_and_the_address_are_rewritten_and_hidden() {
    let world = world(
        "mongo-tunnel",
        "echo \"$MGO_URI 127.0.0.1:50001 s3cret%20word s3cret word\"; echo \"$MGO_URI\" >&2",
    );
    let tunnelled = How {
        tunnel: Some(Arc::new(Loopback)),
        ..how()
    };
    let got = run(&world, json!({}), json!({ "command": { "ping": 1 } }), tunnelled)
        .await
        .unwrap();
    let rewritten =
        "mongodb://agent:s3cret%20word@127.0.0.1:50001/shop?serverSelectionTimeoutMS=30000&directConnection=true";
    assert_eq!(world.variable("MGO_URI").as_deref(), Some(rewritten));
    for piece in ["s3cret", "127.0.0.1", "50001"] {
        assert!(
            !got.stdout.contains(piece) && !got.stderr.contains(piece),
            "{piece}: {} {}",
            got.stdout,
            got.stderr
        );
    }
    // The rewritten string as a whole is hidden, not only the secrets and the address in it.
    for piece in ["agent:", "directConnection"] {
        assert!(
            !got.stdout.contains(piece) && !got.stderr.contains(piece),
            "{piece}: {} {}",
            got.stdout,
            got.stderr
        );
    }
    let broken = How {
        tunnel: Some(Arc::new(NoAddress)),
        ..how()
    };
    assert!(
        run(&world, json!({}), json!({ "command": { "ping": 1 } }), broken)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn perform_judges_again_and_sends_nothing_refused() {
    let world = world("mongo-again", "echo x");
    let closed = |command: Value| json!({ "command": command });
    let cases = [
        (
            json!({}),
            closed(json!({ "find": "orders", "filter": { "$where": "1" } })),
            "find orders",
            "$where",
        ),
        (
            json!({}),
            closed(json!({ "insert": "orders" })),
            "review",
            "not a read command",
        ),
        (
            json!({ "allow": ["* ..."] }),
            closed(json!({ "getMore": 1 })),
            "* ...",
            "not allowed",
        ),
        (
            json!({}),
            closed(json!({ "explain": { "aggregate": "orders", "pipeline": [{ "$out": "x" }] } })),
            "review",
            "$out",
        ),
        (
            json!({}),
            json!({ "command": "find orders" }),
            "find orders",
            "must be one JSON object",
        ),
        (
            json!({}),
            closed(json!({ "aggregate": "orders" })),
            "review",
            "pipeline",
        ),
    ];
    for (over, call, rule, text) in cases {
        let decided: Decided = ksp_base::allowlist::Decision::Allowed {
            rule: rule.into(),
            trace: None,
        }
        .into();
        let refused = perform(&world, &target(&world, over), call, &decided, how())
            .await
            .unwrap_err();
        assert!(refused.contains(text), "{text}: {refused}");
    }
    assert!(world.seen().0.is_empty(), "nothing ran");
    // What a reviewer approved, and a refused decision that reaches here, name nothing.
    let approved: Decided = ksp_base::allowlist::Decision::Allowed {
        rule: "review".into(),
        trace: None,
    }
    .into();
    let call = closed(json!({ "count": "orders" }));
    assert!(
        perform(&world, &target(&world, json!({})), call, &approved, how())
            .await
            .is_ok()
    );
    let mut broken = target(&world, json!({}));
    broken.shift_remove("program");
    assert!(
        perform(&world, &broken, closed(json!({ "ping": 1 })), &approved, how())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_secret_with_a_byte_0_starts_nothing() {
    let world = world("mongo-nul", "echo x");
    let how = How {
        uri: "mongodb://u:p\u{0}w@db1".to_owned(),
        ..how()
    };
    let got = run(&world, json!({}), json!({ "command": { "ping": 1 } }), how)
        .await
        .unwrap();
    assert_eq!((got.exit_code, got.stdout.as_str()), (None, ""));
    assert_eq!(
        got.stderr,
        "could not start the program: a variable of the program holds a byte 0"
    );
    assert!(world.seen().0.is_empty());
}

#[tokio::test]
async fn the_limit_of_the_call_and_a_later_stop_end_the_client_at_once() {
    let world = world("mongo-times", "exec /bin/sleep 60");
    let ping = || json!({ "command": { "ping": 1 } });
    let started = std::time::Instant::now();
    let short = How {
        time_limit: Duration::from_millis(300),
        ..how()
    };
    assert!(run(&world, json!({}), ping(), short).await.unwrap().timed_out);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let (send, stop) = watch::channel(false);
    let started = std::time::Instant::now();
    let later = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        send.send(true).unwrap();
    };
    let call = run(&world, json!({}), ping(), How { stop, ..how() });
    let (got, ()) = tokio::join!(call, later);
    assert!(got.unwrap().timed_out);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

/// The helper of `common::holding_the_output`; in a normal run it does nothing.
#[test]
fn hold_the_output() {
    common::hold_if_asked();
}

#[tokio::test]
async fn an_answer_that_ends_before_the_output_does_is_cut_off() {
    let world = world("mongo-cut", "");
    world.does(&format!(
        "echo out\n{}",
        common::holding_the_output(&world.scratch.at("held"))
    ));
    let got = run(&world, json!({}), json!({ "command": { "ping": 1 } }), how())
        .await
        .unwrap();
    assert_eq!((got.stdout.as_str(), got.cut_off), ("out\n", true));
}

#[tokio::test]
async fn a_call_that_is_dropped_half_way_ends_its_client_and_removes_its_folder() {
    let pid = "echo $$ > \"$here/pid\"; exec /bin/sleep 60";
    let world = world("mongo-dropped", pid);
    let call = run(&world, json!({}), json!({ "command": { "ping": 1 } }), how());
    common::drop_half_way(call, &world.scratch.at("pid"), &world.scratch.at("st/run")).await;
}

async fn open(world: &World, target: &Object, uri: &str, stop: watch::Receiver<bool>) -> Result<Opened, OpenFailed> {
    let secrets = secrets(uri);
    let ssh = stand_ins::StandInSsh::default();
    let files = stand_ins::StandInFiles::default();
    let ctx = OpenCtx {
        env: &world.env,
        session_dir: "",
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets: &secrets,
        stop,
        say: Arc::new(|_, _| {}),
        ssh: std::sync::Arc::new(ssh),
        files: std::sync::Arc::new(files),
        tunnel: None,
        login: None,
        on_refused: None,
        askpass: None,
        missing_secrets: None,
        reconnect: false,
        extra_ca_bundle: None,
        verbose: false,
        in_screen: false,
        checking: false,
    };
    MongodbKind.open(target, ctx).await
}

#[tokio::test]
async fn open_asks_once_whether_a_read_only_server_is_ferretdb() {
    let world = world("mongo-ferret", "echo '{\"ferretdbVersion\": \"1\", \"ok\": 1}'");
    let go = || watch::channel(false).1;
    let read_only = target(&world, json!({}));
    let opened = open(&world, &read_only, URI, go()).await.unwrap();
    assert_eq!(opened.extras["program"], world.program.as_str());
    assert_eq!(opened.notes.len(), 1);
    assert!(opened.notes[0].starts_with("this server is FerretDB"));
    assert_eq!(world.variable("MGO_DOC").as_deref(), Some("{\"buildInfo\":1}"));
    // A question that fails, another server, a text that is no JSON: no note.
    for does in [
        "echo '{\"ferretdb\": 1}'; exit 1",
        "echo '{\"version\": \"8\"}'",
        "echo nothing",
        "echo '[1]'",
    ] {
        world.does(does);
        assert!(
            open(&world, &read_only, URI, go()).await.unwrap().notes.is_empty(),
            "{does}"
        );
    }
    // A target that may write is not asked.
    std::fs::remove_file(world.scratch.at("seen")).unwrap();
    let writing = target(&world, json!({ "writes": true }));
    assert!(open(&world, &writing, URI, go()).await.unwrap().notes.is_empty());
    assert!(world.seen().0.is_empty());
    let (_send, stopped) = watch::channel(true);
    assert_eq!(
        open(&world, &read_only, URI, stopped).await.unwrap_err().error,
        "stopped"
    );
    let bad = open(&world, &read_only, "http://u:pw@db1", go()).await.unwrap_err();
    assert_eq!(
        bad.error,
        "ORDERS_URI does not hold a connection string that starts with mongodb:// or mongodb+srv://"
    );
    let mut nowhere = world.env.clone();
    nowhere.insert("KSPROXY_MONGOSH".into(), "nope-ks".into());
    let missing = World { env: nowhere, ..world };
    let failed = open(&missing, &read_only, URI, go()).await.unwrap_err();
    assert_eq!(failed.error, "program nope-ks was not found on PATH");
}

async fn doctor(world: &World, target: &Object, extras: Value, tunnel: Option<Arc<dyn Tunnel>>) -> Checkup {
    let secrets = secrets(URI);
    let opened = Opened {
        target: target.clone(),
        extras: object(&extras),
        tunnel,
        ..Opened::default()
    };
    MongodbKind
        .doctor(CheckCtx {
            env: &world.env,
            secrets: &secrets,
            time_limit: Duration::from_secs(10),
            stop: watch::channel(false).1,
            opened: &opened,
            extra_ca_bundle: None,
        })
        .await
}

#[tokio::test]
async fn the_doctor_pings_and_only_ok_1_is_an_answer() {
    let world = world("mongo-doctor", "echo '{\"ok\": 1}'");
    let target = target(&world, json!({}));
    // The trial of a tunnel: no extras of open, so the program is resolved as open would.
    let check = doctor(&world, &target, json!({}), Some(Arc::new(Loopback))).await;
    assert_eq!((check.ok, check.detail.as_str()), (true, "ping answered"));
    assert_eq!(world.variable("MGO_DOC").as_deref(), Some("{\"ping\":1}"));
    assert!(world.variable("MGO_URI").unwrap().contains("@127.0.0.1:50001/"));
    for does in ["echo '{\"ok\": 0}'", "echo nothing", "echo '{}'"] {
        world.does(does);
        let check = doctor(&world, &target, json!({ "program": world.program }), None).await;
        assert!(!check.ok, "{does}");
    }
    world.does("echo \"MongoServerError: bad auth $MGO_URI\" >&2; exit 1");
    let check = doctor(&world, &target, json!({}), None).await;
    assert!(!check.ok && !check.detail.contains("s3cret"), "{}", check.detail);
    let gone = doctor(&world, &target, json!({ "program": world.scratch.at("nope") }), None).await;
    assert_eq!(gone.detail, "mongosh could not be started");
    let mut none = World {
        env: world.env.clone(),
        ..world
    };
    none.env.insert("KSPROXY_MONGOSH".into(), "nope-ks".into());
    assert!(!doctor(&none, &target, json!({}), None).await.ok);
    none.env.insert("KSPROXY_PROJECT".into(), "Not A Name".into());
    assert!(
        !doctor(&none, &target, json!({ "program": none.program }), None)
            .await
            .ok
    );
}

/// The script is the one that Node runs, byte for byte, and holds no way to take code from anywhere else.
#[test]
fn the_fixed_script_is_that_of_node() {
    let node = js::parse(include_str!("cases/mongodb-kind.json")).expect("JSON");
    assert_eq!(js::stringify(&json!(CLIENT_ARGS)), js::stringify(&node["args"]));
    for word in ["eval(", "Function(", "require", "import"] {
        assert!(!FIXED_SCRIPT.contains(word), "{word}");
    }
}

#[test]
fn the_pieces_of_a_string_joined_again_give_it_back() {
    let uri = "mongodb://u:p/w@h1,h2/db?x=1#f";
    let p = uri_pieces(uri).unwrap();
    let query = p.query.map(|q| format!("?{q}")).unwrap_or_default();
    assert_eq!(
        format!("{}{}{}{}{query}{}", p.scheme, p.auth, p.hosts, p.path, p.fragment),
        uri
    );
    assert_eq!(password_parts(uri), ["p/w", "p/w"]);
}

// test/kind-contract.js, for the kind mongodb.
#[test]
fn the_kind_keeps_the_contract() {
    let Names {
        key,
        flag,
        label,
        word,
        noun,
        count_noun,
    } = *MongodbKind.names();
    let others = stand_ins::kinds();
    let listed = others.0.iter().find(|k| k.names().key == key).expect("in the list");
    let names = |k: &dyn Kind| {
        let n = k.names();
        (n.key, n.flag, n.label, n.word, n.noun, n.count_noun, k.tool().name)
    };
    assert_eq!(names(&MongodbKind), names(listed.as_ref()));
    assert_eq!((key, flag, label), ("mongodb", Some("mongo"), "mgo"));
    assert!([word, noun, count_noun].iter().all(|text| !text.is_empty()));
    let Tool {
        name,
        name_key,
        ref detail,
        ..
    } = *MongodbKind.tool();
    assert!(matches!(detail, Detail::Object));
    let definition = MongodbKind.definition();
    assert_eq!(definition["name"], name);
    assert!(definition["inputSchema"]["properties"][name_key].is_object());
    assert!(MongodbKind.listed() && MongodbKind.brokered() && !MongodbKind.has_word_places());
    assert!(MongodbKind.tool_bullet().contains(name));
    assert_eq!(MongodbKind.tunnel_way(), TunnelWay::Listener);
    for entry in MongodbKind.sample() {
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let target = MongodbKind
            .validate(&entry, "mongodb \"orders-db\"", &mut ctx)
            .expect("the sample");
        assert_eq!(target["kind"], key);
    }
}

// The texts of the kind object that no recorded call gives, as Node holds them (cases/mongodb-kind.json).
#[test]
fn the_texts_of_the_kind_are_those_of_node() {
    let node = js::parse(include_str!("cases/mongodb-kind.json")).expect("JSON");
    let ours = json!({
        "definition": MongodbKind.definition(),
        "toolBullet": MongodbKind.tool_bullet(),
        "sample": MongodbKind.sample(),
        "backMessage": MongodbKind.back_message(),
        "cutHint": MongodbKind.cut_hint(),
        "down": MongodbKind.down_message(&Object::new(), "", &Opened::default()),
        "args": CLIENT_ARGS,
    });
    assert_eq!(js::stringify(&ours), js::stringify(&node));
}

#[tokio::test]
async fn what_a_broken_target_or_a_missing_secret_gives() {
    let world = world("mongo-broken", "echo '{\"ok\": 1}'");
    let mut entry = object(&json!({ "name": "m", "uriEnv": "U", "database": "shop" }));
    let mut seen_ports = BTreeSet::new();
    let mut ctx = ValidateCtx {
        reviewers: &Object::new(),
        seen_ports: &mut seen_ports,
    };
    assert_eq!(
        MongodbKind.validate(&entry, "mongodb \"m\"", &mut ctx).unwrap()["allow"],
        json!([])
    );
    entry.insert("allow".into(), 1.into());
    assert!(MongodbKind.validate(&entry, "mongodb \"m\"", &mut ctx).is_err());
    // A refused decision that reaches perform names no rule.
    let refused = decide(&target(&world, json!({})), &json!({ "command": { "count": "x" } }));
    let call = json!({ "command": { "ping": 1 } });
    assert!(
        perform(&world, &target(&world, json!({})), call, &refused, how())
            .await
            .is_ok()
    );
    let none = Env::new();
    assert!(MongodbKind.hidden_forms(&target(&world, json!({})), &none).is_empty());
    let opened = Opened {
        target: object(&json!({ "block": "drop" })),
        ..Opened::default()
    };
    let env = Env::new();
    let ctx = ksp_base::traits::RecordCtx {
        env: &env,
        selected: &[],
        secret_files: &[],
        reviewed: false,
    };
    assert_eq!(MongodbKind.record(&opened, &ctx)["block"], "drop");
    // A string without a scheme cannot go through a tunnel.
    let through = Opened {
        target: target(&world, json!({})),
        tunnel: Some(Arc::new(Loopback)),
        ..Opened::default()
    };
    let secrets = secrets("db1.example.com");
    let check = MongodbKind
        .doctor(CheckCtx {
            env: &world.env,
            secrets: &secrets,
            time_limit: Duration::from_secs(5),
            stop: watch::channel(false).1,
            opened: &through,
            extra_ca_bundle: None,
        })
        .await;
    assert_eq!(
        (check.ok, check.detail.as_str()),
        (false, "the connection string has no scheme")
    );
    assert!(ksp_data::mongodb::document::service_address("db1").is_err());
    let through = through_tunnel("mongodb://h/?t%zz=1&%=2", "127.0.0.1:1").unwrap();
    assert!(through.contains("t%zz=1&%=2&"), "{through}");
}

#[tokio::test]
async fn output_over_the_limit_is_cut_and_said_to_be() {
    let world = world("mongo-limit", "while :; do echo yyyyyyyy; done");
    let call = json!({ "command": { "ping": 1 } });
    let target = target(&world, json!({}));
    let decided = decide(&target, &call);
    let secrets = secrets(URI);
    let opened = Opened::default();
    let ctx = CallCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: Duration::from_secs(20),
        max_bytes: 100,
        stop: watch::channel(false).1,
        input: &call,
        opened: &opened,
    };
    let got = MongodbKind.perform(&target, &decided, ctx).await.unwrap();
    assert!(got.truncated && got.stdout.len() <= 100, "{}", got.stdout.len());
}

/// A stop that comes while the doctor check or the question of open waits ends it.
#[tokio::test]
async fn a_later_stop_ends_the_doctor_and_the_question_of_open() {
    let world = world("mongo-stops", "exec /bin/sleep 60");
    let target = target(&world, json!({}));
    for asked in ["doctor", "open"] {
        let (send, stop) = watch::channel(false);
        let started = std::time::Instant::now();
        let later = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(true).unwrap();
        };
        if asked == "open" {
            let (got, ()) = tokio::join!(open(&world, &target, URI, stop), later);
            assert_eq!(got.unwrap_err().error, "stopped");
        } else {
            let secrets = secrets(URI);
            let opened = Opened {
                target: target.clone(),
                ..Opened::default()
            };
            let check = MongodbKind.doctor(CheckCtx {
                env: &world.env,
                secrets: &secrets,
                time_limit: Duration::from_secs(60),
                stop,
                opened: &opened,
                extra_ca_bundle: None,
            });
            let (check, ()) = tokio::join!(check, later);
            assert!(!check.ok);
        }
        // The question of open has a limit of its own of 5 s.
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "{asked}: {:?}",
            started.elapsed()
        );
    }
}

/// A closed key is looked for below a closed key too: the ending that opens $merge does not open what stands in it.
#[test]
fn a_closed_key_below_an_opened_one_stays_closed() {
    let world = world("mongo-below", "");
    let over = json!({ "writes": true, "joins": true, "allow": ["aggregate orders +key:$merge"] });
    let target = target(&world, over);
    let merge =
        |into: Value| json!({ "command": { "aggregate": "orders", "pipeline": [{ "$merge": into }], "cursor": {} } });
    assert!(matches!(
        decide(&target, &merge(json!({ "into": "copy" }))).ruled,
        Decision::Allowed { .. }
    ));
    let code = json!({ "into": "copy", "whenMatched": [{ "$set": { "a": { "$function": { "body": "x" } } } }] });
    let refused = decide(&target, &merge(code));
    let Decision::Refused(refused) = refused.ruled else {
        panic!("a $function inside $merge is allowed");
    };
    assert_eq!(refused.short, "forbidden key");
    assert!(refused.reason.contains("$function"), "{}", refused.reason);
}

/// An aggregate that writes has to go to the primary.
#[tokio::test]
async fn an_aggregate_that_writes_is_not_sent_as_a_read() {
    let world = world("mongo-writes", "echo '{\"ok\":1}'");
    let over = json!({ "writes": true, "allow": ["aggregate orders +key:$out", "aggregate orders +key:$merge"] });
    for (stage, into) in [("$out", json!("copy")), ("$merge", json!({ "into": "copy" }))] {
        let call = json!({ "command": { "aggregate": "orders", "pipeline": [{ (stage): into }], "cursor": {} } });
        run(&world, over.clone(), call, how()).await.unwrap();
        assert!(world.variable("MGO_DOC").unwrap().contains(stage));
        assert_eq!(world.variable("MGO_READ"), None, "{stage}");
    }
}

#[test]
fn the_size_of_a_command_is_counted_in_bytes() {
    // 40,000 characters of two bytes each: under the limit in characters, over it in bytes.
    let call = json!({ "command": { "find": "orders", "comment": "é".repeat(40_000) } });
    let got = read_command(&call).unwrap_err();
    assert_eq!(got.short, "command too large");
}

/// `+` is a space in the name of an option, as URLSearchParams reads it: it does not join two parts of a name.
#[test]
fn a_plus_in_the_name_of_an_option_is_a_space() {
    let uri = "mongodb://h/?load+Balanced=1&direct+Connection=true&t+ls=1";
    assert_eq!(service_address(uri).unwrap(), "h:27017");
    let through = through_tunnel(uri, "127.0.0.1:1").unwrap();
    assert!(through.contains("direct+Connection=true"), "{through}");
}

/// The question of open waits 5 s for a server that does not answer, and then opens without a note.
#[tokio::test]
async fn the_question_of_open_has_a_limit_of_5_seconds() {
    let world = world("mongo-slow-ask", "exec /bin/sleep 60");
    let target = target(&world, json!({}));
    let started = std::time::Instant::now();
    let (keep, stop) = watch::channel(false);
    let got = open(&world, &target, URI, stop).await.unwrap();
    drop(keep);
    assert!(got.notes.is_empty(), "{:?}", got.notes);
    let waited = started.elapsed();
    assert!(
        waited > Duration::from_secs(4) && waited < Duration::from_secs(30),
        "{waited:?}"
    );
}

/// The text of a client that cannot start holds no part of the connection string.
#[tokio::test]
async fn a_client_that_cannot_start_shows_no_part_of_the_string() {
    let mut world = world("mongo-no-start", "");
    let broken = world.scratch.file("broken", "#!/no/such/interpreter\n", 0o755);
    for (program, tunnel) in [
        (broken.clone(), None),
        (broken.clone(), Some(Arc::new(Loopback) as Arc<dyn Tunnel>)),
        (world.program.clone(), None),
    ] {
        // For the last one there is no folder to run in: its state folder is a file.
        if program == world.program {
            let file = world.scratch.file("not-a-folder", "", 0o600);
            world.env.insert("KSPROXY_STATE_DIR".to_owned(), file);
        }
        let how = How { tunnel, ..how() };
        let got = run(
            &world,
            json!({ "program": program }),
            json!({ "command": { "ping": 1 } }),
            how,
        )
        .await;
        let text = match got {
            Ok(got) => got.stderr,
            Err(error) => error,
        };
        assert!(!text.is_empty());
        for piece in ["s3cret", "agent", "db1.example.com", "mongodb://"] {
            assert!(!text.contains(piece), "{piece}: {text}");
        }
    }
}

/// test/mongodb-kind.test.js of main: a command whose value is an Extended JSON value other than a number is refused
/// for every rule, since the words hold a name.
#[test]
fn a_value_in_extended_json_other_than_a_number_is_no_name() {
    let world = world("mongo-typed", "");
    let target = target(
        &world,
        json!({ "allow": ["...", "regex(.*)"], "writes": true, "joins": true }),
    );
    let uuid = json!({ "$uuid": "6aa7dc52-3d7c-4f36-9527-485347ba9d13" });
    let values = [
        uuid.clone(),
        json!({ "$binary": { "base64": "aqfcUj18TzaVJ0hTR7qdEw==", "subType": "04" } }),
        json!({ "$binary": "aqfcUj18TzaVJ0hTR7qdEw==", "$type": "04" }),
        json!({ "$symbol": "x" }),
        json!({ "a": 1, "$uuid": "6aa7dc52-3d7c-4f36-9527-485347ba9d13" }),
        json!({ "$numberLong": "1", "$symbol": "x" }),
        json!({ "$oid": "6aa7dc523d7c4f3695274853" }),
        json!({ "$other": 1 }),
        json!({ "_bsontype": "Symbol", "value": "x" }),
        json!({ "$numberLong": "1", "_bsontype": "Symbol", "value": "x" }),
    ];
    let names = [
        "find",
        "count",
        "distinct",
        "listIndexes",
        "collStats",
        "insert",
        "update",
        "delete",
        "drop",
        "ping",
        "validate",
    ];
    let refused = |command: Value, name: &str| {
        let call = json!({ "command": command });
        let Decision::Refused(got) = decide(&target, &call).ruled else {
            panic!("allowed: {call}");
        };
        let message = format!("the value of {name} must be the name of the collection as a text, or a number");
        assert_eq!(
            (got.short.as_str(), got.reason, got.unmatched),
            ("bad collection name", message, false),
            "{call}"
        );
    };
    for value in &values {
        for name in names {
            refused(json!({ (name): value }), name);
            refused(json!({ "explain": { (name): value } }), name);
        }
        refused(json!({ "aggregate": value, "pipeline": [] }), "aggregate");
    }
    // A number in its Extended JSON form is no name, and an object without such a key is one that the server refuses,
    // or the user of usersInfo.
    let words = |command: Value| {
        let call = json!({ "command": command });
        decide(&target, &call).argv.unwrap_or_else(|| panic!("refused: {call}"))
    };
    assert_eq!(
        words(json!({ "getMore": { "$numberLong": "7532148291346" }, "collection": "orders" })),
        ["getMore"]
    );
    for key in ["$numberInt", "$numberDouble", "$numberDecimal"] {
        assert_eq!(words(json!({ "ping": { (key): "1" } })), ["ping"]);
    }
    assert_eq!(
        words(json!({ "usersInfo": { "user": "reader", "db": "app" } })),
        ["usersInfo"]
    );
    assert_eq!(
        words(json!({ "find": "orders", "filter": { "id": uuid } })),
        ["find", "orders"]
    );
}

// Node kills the client of a call and of the doctor check at the limit; the question of open gets SIGTERM.
#[tokio::test]
async fn the_client_of_a_call_and_of_the_check_is_killed_and_that_of_open_is_asked_to_end() {
    let mut world = world("mongo-signals", "");
    let program = world.scratch.file("endless", common::ENDLESS, 0o755);
    world.env.insert("KSPROXY_MONGOSH".to_owned(), program.clone());
    world.program = program.clone();
    let target = target(&world, json!({}));
    let limit = Duration::from_secs(2);

    let call = json!({ "command": { "ping": 1 } });
    let decided = decide(&target, &call);
    let how_long = How {
        time_limit: limit,
        ..how()
    };
    let got = perform(&world, &target, call, &decided, how_long).await.unwrap();
    assert!(got.timed_out);
    assert_eq!(common::signals_of(&program), "start\n", "a call");

    let secrets = secrets(URI);
    let opened = Opened {
        target: target.clone(),
        ..Opened::default()
    };
    let ctx = CheckCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: limit,
        stop: watch::channel(false).1,
        opened: &opened,
        extra_ca_bundle: None,
    };
    assert!(!MongodbKind.doctor(ctx).await.ok);
    assert_eq!(common::signals_of(&program), "start\n", "the check");

    open(&world, &target, URI, watch::channel(false).1).await.unwrap();
    assert_eq!(common::signals_of(&program), "start\nTERM\n", "open");
}
