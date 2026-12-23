//! The sessions of test/kafka-kind.test.js: `start` with kafka targets whose client programs are made-up scripts.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;

use compare::{Call, Script, compare};
use kinds::{Provider, call, inventory, logged, ready, rows, session_files, stop, until};
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};

const NAMES: [&str; 6] = [
    "kafka-topics",
    "kafka-consumer-groups",
    "kafka-configs",
    "kafka-acls",
    "kafka-log-dirs.sh",
    "kafka-broker-api-versions",
];
const CONFIG_LINE: &str = "sasl.jaas.config=KAFKA-CLIENT-S3CR3T-4d1f0c-unmistakable";

fn allow() -> Value {
    json!([
        "topics --list",
        "topics --describe --topic *",
        "groups --list",
        "groups --describe --group *",
        "configs --describe --entity-type topics --entity-name *",
        "broker-api-versions",
        "log-dirs --describe",
        "regex(acls --list|acls --list --principal [A-Za-z:]+)",
        "topics --create --topic * --partitions *",
        "topics sleep",
        "topics flood",
        "topics fail",
        "topics touch",
    ])
}

// A folder of made-up clients. Each run adds a line to `starts`, then says its name, words, folder, what the folder
// holds and the names of the variables of ksproxy it got.
fn bin(world: &World, folder: &str, names: &[&str]) -> String {
    let dir = world.folder.at(folder);
    std::fs::create_dir_all(&dir).expect("made");
    let starts = world.folder.at("starts.log");
    for name in names {
        let text = format!(
            r#"#!/bin/sh
echo "$0" >> '{starts}'
case " $* " in
  *' sleep '*) exec sleep 60 ;;
  *' flood '*) exec yes yyyyyyyyyyyyyyyy ;;
  *' fail '*) echo 'it failed' >&2; exit 3 ;;
esac
printf 'program %s\n' "$(basename "$0" .sh)"
for word; do printf 'word %s\n' "$word"; done
printf 'cwd %s\n' "$PWD"
ls -A | sed 's/^/entry /'
env | sed -n 's/^\(KSPROXY_[^=]*\)=.*/own \1/p'
case " $* " in *' touch '*) : > left-behind.txt ;; esac
"#
        );
        world.folder.script(&format!("{folder}/{name}"), &text);
    }
    dir
}

struct Kafka {
    world: World,
    bin: String,
    properties: String,
}

impl Kafka {
    fn new() -> Kafka {
        let world = World::new(&json!({ "targets": {} }));
        let bin = bin(&world, "bin", &NAMES);
        let properties = world.folder.at("client.properties");
        std::fs::write(&properties, format!("security.protocol=SASL_SSL\n{CONFIG_LINE}\n")).expect("written");
        Kafka { world, bin, properties }
    }

    fn prod(&self) -> Value {
        json!({
            "name": "kafka-prod", "bootstrap": "kafka.internal:9093", "clientConfig": self.properties,
            "binDir": self.bin, "description": "prod cluster", "allow": allow(),
        })
    }

    fn started(&self) -> usize {
        self.world.folder.read("starts.log").lines().count()
    }

    // The folders of the runs that are left.
    fn work(&self) -> usize {
        std::fs::read_dir(self.world.state("run")).map_or(0, Iterator::count)
    }
}

fn named(kind: &str, names: &[&str]) -> StartOptions {
    let mut options = StartOptions::default();
    options
        .named
        .kinds
        .insert(kind.into(), names.iter().map(|name| (*name).to_owned()).collect());
    options
}

// The lines of one sort in what a made-up client said.
fn said<'a>(answer: &'a str, what: &str) -> Vec<&'a str> {
    answer
        .lines()
        .filter_map(|line| line.strip_prefix(what)?.strip_prefix(' '))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_runs_the_exact_client_refuses_before_any_run_and_shows_no_secret() {
    let provider = Provider::start().await;
    let k = Kafka::new();
    let partial = bin(&k.world, "partial", &["kafka-topics"]);
    let gone = k.world.folder.at("gone.properties");
    let empty = k.world.folder.at("empty");
    std::fs::create_dir_all(&empty).expect("made");
    let mut prod = k.prod();
    prod["review"] = json!({ "reviewer": "r1", "policy": "read only" });
    inventory(
        &k.world,
        &json!({
            "reviewers": { "r1": { "baseUrl": provider.base_url, "model": "m" } },
            "targets": { "kafka": [
                prod,
                { "name": "kafka-w", "bootstrap": "w.internal:9092", "binDir": k.bin, "writes": true,
                  "allow": ["topics --create --topic * --partitions *", "topics --delete --topic old"],
                  "review": { "reviewer": "r1", "policy": "anything" } },
                { "name": "part", "bootstrap": "p:1", "binDir": partial, "allow": ["topics ...", "groups ..."] },
                { "name": "gone", "bootstrap": "g:1", "clientConfig": gone, "binDir": k.bin },
                { "name": "none", "bootstrap": "n:1", "binDir": empty },
            ] },
        }),
    );
    let env = k.world.env.clone();
    let options = named("kafka", &["kafka-prod", "kafka-w", "part", "gone", "none"]);
    let running = run(&env, options, |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    for wanted in [
        "kfk UP kafka-prod prod cluster 13 rules".to_owned(),
        "kfk UP kafka-w 2 rules".to_owned(),
        "kfk WARN part kafka-consumer-groups was not found: calls that need it are refused".to_owned(),
        format!("kfk SKIPPED gone clientConfig {gone} is not a regular file that exists"),
    ] {
        assert!(lines.contains(&wanted), "{wanted}: {lines:?}");
    }
    let none = format!("kfk SKIPPED none none of the Kafka client programs was found in {empty}");
    assert!(lines.iter().any(|line| line.starts_with(&none)), "{lines:?}");
    assert_eq!(
        logged(&k.world, "target_opening")[..2],
        [
            "kafka-prod kafka.internal:9093, with a client configuration file, writes off",
            "kafka-w w.internal:9092, no client configuration, writes on",
        ]
    );

    let replies = std::sync::Mutex::new(Vec::new());
    let ask = |name: &str, command: Value, limit: Option<u64>| {
        let mut input = json!({ "target": name, "command": command });
        if let Some(limit) = limit {
            input["timeout_seconds"] = limit.into();
        }
        let (env, replies) = (&env, &replies);
        async move {
            let got = call(env, "kafka_exec", input).await;
            replies.lock().expect("a lock").push(got.1.clone());
            got
        }
    };

    let (is_error, text) = ask("kafka-prod", json!("topics  --describe --topic orders"), None).await;
    assert!(!is_error && text.starts_with("exit code: 0\n"), "{text}");
    assert_eq!(said(&text, "program"), ["kafka-topics"]);
    assert_eq!(
        said(&text, "word"),
        [
            "--bootstrap-server",
            "kafka.internal:9093",
            "--command-config",
            &k.properties,
            "--describe",
            "--topic",
            "orders"
        ]
    );
    assert!(said(&text, "cwd")[0].starts_with("<ksproxy>/run/cmd-"), "{text}");
    assert!(
        said(&text, "entry").is_empty() && said(&text, "own").is_empty(),
        "{text}"
    );
    assert_eq!(k.work(), 0);
    let dirs = ask("kafka-prod", json!("log-dirs --describe"), None).await.1;
    assert_eq!(said(&dirs, "program"), ["kafka-log-dirs"]);
    assert_eq!(said(&dirs, "word")[..2], ["--bootstrap-server", "kafka.internal:9093"]);
    let made = ask("kafka-w", json!("topics --create --topic fresh --partitions 3"), None)
        .await
        .1;
    assert_eq!(
        said(&made, "word").join(" "),
        "--bootstrap-server w.internal:9092 --create --topic fresh --partitions 3"
    );
    let deleted = ask("kafka-w", json!("topics --delete --topic old"), None).await.1;
    assert_eq!(said(&deleted, "word").last(), Some(&"old"));
    let partly = ask("part", json!("topics orders"), None).await.1;
    assert_eq!(said(&partly, "program"), ["kafka-topics"]);

    assert_eq!(
        ask("kafka-prod", json!("topics fail"), None).await,
        (true, "exit code: 3\n--- stderr ---\nit failed".to_owned())
    );
    assert!(!ask("kafka-prod", json!("topics touch"), None).await.0);
    assert_eq!(k.work(), 0);
    let (is_error, flood) = ask("kafka-prod", json!("topics flood"), None).await;
    let start = "exit code: null\n[stdout cut at 256 KiB: the rest was left out]\nnarrow it: a narrower command or \
                 option\n--- stdout ---\nyyyy";
    assert!(
        is_error && flood.starts_with(start),
        "{}",
        &flood[..flood.len().min(300)]
    );
    assert_eq!(
        ask("kafka-prod", json!("topics sleep"), Some(1)).await.1,
        "timed out after 1s"
    );
    assert_eq!(k.work(), 0);
    let ran = k.started();
    assert_eq!(ran, 9);

    let forbidden = [
        "--bootstrap-server",
        "--bootstrap-controller",
        "--broker-list",
        "--command-config",
        "--config-file",
        "--zookeeper",
        "--zk-tls-config-file",
        "--admin.config",
        "--consumer.config",
        "--producer.config",
        "--consumer-property",
        "--producer-property",
        "--command-property",
        "--add-config-file",
        "--delete-config-file",
        "--offsets-file",
        "--from-file",
        "--reassignment-json-file",
        "--path-to-json-file",
        "--truststore",
        "--keystore",
    ];
    let generic = [
        "--authorizer-properties",
        "--ssl-config",
        "--my-file",
        "--config",
        "--property",
        "--Some-FILE",
        "--extra-configuration",
    ];
    let writes = [
        "--create",
        "--delete",
        "--alter",
        "--add",
        "--remove",
        "--add-config",
        "--delete-config",
        "--reset-offsets",
        "--delete-offsets",
        "--execute",
        "--partitions",
        "--replication-factor",
        "--replica-assignment",
        "--force",
        "--delete-records",
        "--to-earliest",
        "--to-latest",
        "--to-offset",
        "--to-datetime",
        "--to-current",
        "--shift-by",
        "--by-duration",
    ];
    let mut refused: Vec<(&str, String, &str)> = Vec::new();
    for word in forbidden {
        let short = match word {
            "--bootstrap-server" | "--command-config" => "set by ksproxy",
            _ => "fixed option refused",
        };
        refused.push(("kafka-prod", format!("topics --list {word} x"), short));
        refused.push(("kafka-w", format!("topics {word}=x"), short));
    }
    for word in generic {
        refused.push(("kafka-prod", format!("topics {word} x"), "fixed option refused"));
    }
    for flag in writes {
        refused.push(("kafka-prod", format!("topics --list {flag}"), "writes are off"));
    }
    for (name, command, short) in [
        (
            "kafka-prod",
            "topics --create --topic * --partitions 3",
            "character \"*\" not allowed",
        ),
        (
            "kafka-prod",
            "topics --create --topic x --partitions 3",
            "writes are off",
        ),
        ("kafka-prod", "topics --describe --topic x /etc/passwd", "path refused"),
        ("kafka-prod", "topics --describe --topic x ../up", "path refused"),
        ("kafka-prod", "topics @args", "path refused"),
        ("kafka-prod", "produce x", "unknown kafka command"),
        ("kafka-prod", "kafka-topics --list", "unknown kafka command"),
        ("kafka-prod", "topics --list; id", "character \";\" not allowed"),
        ("kafka-w", "topics --delete --topic other", "write needs a rule"),
        ("kafka-w", "topics --alter --topic old", "write needs a rule"),
        ("part", "groups --list", "client not found"),
        ("part", "acls --list", "client not found"),
    ] {
        refused.push((name, command.to_owned(), short));
    }
    let asked = provider.count();
    for (name, command, _) in &refused {
        let (is_error, text) = ask(name, json!(command), None).await;
        let start = format!("REFUSED (kafka {name}): ");
        assert!(is_error && text.starts_with(&start), "{command}: {text}");
    }
    assert_eq!(k.started(), ran, "no refused call started a client");
    assert_eq!(provider.count(), asked, "no fixed refusal went to the reviewer");

    let (is_error, reviewed) = ask("kafka-prod", json!("groups --describe --group g1 --members"), None).await;
    assert!(!is_error, "{reviewed}");
    assert_eq!(said(&reviewed, "program"), ["kafka-consumer-groups"]);
    assert_eq!(provider.count(), asked + 1);
    let request = provider.asked.lock().expect("a lock")[asked].clone();
    let content = ksp_base::js::parse(request["messages"][1]["content"].as_str().expect("a text")).expect("JSON");
    assert_eq!(
        content["command"],
        json!(["groups", "--describe", "--group", "g1", "--members"])
    );
    assert_eq!(k.started(), ran + 1);

    assert_eq!(
        ask("kafka-prod", json!(["topics"]), None).await.1,
        "invalid arguments: command must be a string"
    );
    for name in ["nope", "gone"] {
        assert_eq!(
            ask(name, json!("topics --list"), None).await.1,
            format!("unknown kafka target \"{name}\". Open targets: kafka-prod, kafka-w, part")
        );
    }

    let session = k.world.session().expect("a session");
    let recorded = session["targets"].as_array().expect("targets");
    let names: Vec<&str> = recorded.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["kafka-prod", "kafka-w", "part"]);
    let program = |name: &str| format!("{}/{name}", k.bin);
    assert_eq!(
        recorded[0],
        json!({
            "kind": "kafka", "name": "kafka-prod", "description": "prod cluster", "allow": allow(),
            "bootstrap": "kafka.internal:9093", "clientConfig": k.properties, "writes": false, "binDir": k.bin,
            "programs": {
                "topics": program("kafka-topics"), "groups": program("kafka-consumer-groups"),
                "configs": program("kafka-configs"), "acls": program("kafka-acls"),
                "log-dirs": program("kafka-log-dirs.sh"),
                "broker-api-versions": program("kafka-broker-api-versions"),
            },
            "state": "up", "review": true,
        })
    );
    let notes = std::fs::read_to_string(k.world.state("session/AGENT.md")).expect("the notes");
    assert!(notes.contains("`kafka_exec {"));
    assert!(!notes.contains("kafka.internal") && !notes.contains(&k.properties));
    until("the live lines", || {
        rows(&running.out.text())
            .iter()
            .any(|line| line.starts_with("kfk nope DENIED"))
    })
    .await;
    let (out, err) = (running.out.text(), running.err.text());
    stop(running).await;

    let calls: Vec<Value> = k
        .world
        .log()
        .into_iter()
        .filter(|entry| entry["event"] == "call" && entry["tool"] == "kafka_exec")
        .collect();
    assert_eq!(calls.len(), 9 + refused.len() + 1 + 3);
    assert_eq!(calls[0]["command"], "topics  --describe --topic orders");
    assert_eq!(calls[0]["ruleAt"], "allow[1]");
    assert_eq!(calls[8]["timedOut"], true);
    let shorts: Vec<&str> = calls
        .iter()
        .filter(|entry| entry["decision"] == "refused")
        .filter_map(|entry| entry["short"].as_str())
        .collect();
    let expected: Vec<&str> = refused.iter().map(|(_, _, short)| *short).collect();
    assert_eq!(shorts[..refused.len()], expected);
    assert_eq!(
        shorts[refused.len()..],
        ["invalid arguments", "unknown target", "unknown target"]
    );
    assert_eq!(calls.iter().filter(|entry| entry["ruleAt"] == "review").count(), 1);

    let mut everything = replies.lock().expect("a lock").clone();
    everything.extend([out, err, session_files(&k.world)]);
    everything.push(std::fs::read_to_string(k.world.state("logs/audit.log")).expect("the log"));
    for text in everything {
        assert!(
            !text.contains("KAFKA-CLIENT-S3CR3T"),
            "{}",
            &text[..text.len().min(300)]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_of_the_session_during_a_call_kills_the_client_and_removes_its_folder() {
    let k = Kafka::new();
    inventory(&k.world, &json!({ "targets": { "kafka": [k.prod()] } }));
    let env = k.world.env.clone();
    let running = run(&env, named("kafka", &["kafka-prod"]), |_| {});
    ready(&running).await;
    let asked = env.clone();
    let pending = tokio::spawn(async move {
        call(
            &asked,
            "kafka_exec",
            json!({ "target": "kafka-prod", "command": "topics sleep" }),
        )
        .await
    });
    until("the client to start", || k.started() == 1 && k.work() == 1).await;
    stop(running).await;
    let (is_error, text) = pending.await.expect("answered");
    assert!(is_error, "{text}");
    until("the folder to be removed", || k.work() == 0).await;
    let stopped = k
        .world
        .log()
        .iter()
        .filter(|entry| entry["short"] == "session stopped")
        .count();
    assert_eq!(stopped, 1);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_kafka_targets_is_that_of_node() {
    let side = || {
        let k = Kafka::new();
        let partial = bin(&k.world, "partial", &["kafka-topics"]);
        inventory(
            &k.world,
            &json!({ "targets": { "kafka": [
                k.prod(),
                { "name": "part", "bootstrap": "p:1", "binDir": partial, "allow": ["topics ..."] },
                { "name": "gone", "bootstrap": "g:1", "clientConfig": k.world.folder.at("gone"), "binDir": k.bin },
            ] } }),
        );
        k
    };
    let (ours, theirs) = (side(), side());
    let call = |command: &str| Call {
        kind: "kafka",
        name: "kafka-prod".to_owned(),
        input: json!({ "command": command }),
    };
    let script = Script {
        format: None,
        calls: vec![
            call("topics fail"),
            call("topics --delete --topic x"),
            call("produce x"),
            call("topics --list --bootstrap-server y:1"),
        ],
        reconnects: ["kafka-prod", "gone"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours.world, &theirs.world, &script).await;
}
