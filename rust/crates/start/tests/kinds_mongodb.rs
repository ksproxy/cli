//! The sessions of test/mongodb-kind.test.js: `start` with mongodb targets whose mongosh is a made-up script.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/relay.rs"]
mod relay;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/tunnelled.rs"]
mod tunnelled;

use compare::{Call, Script, compare};
use kinds::{Provider, call, inventory, logged, ready, rows, session_files, stop, until};
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};

const PASSWORD: &str = "Pa55%2Fw0rd-UNMISTAKABLE-7f3e";
const DECODED: &str = "Pa55/w0rd-UNMISTAKABLE-7f3e";
const URI: &str = "mongodb://report-user:Pa55%2Fw0rd-UNMISTAKABLE-7f3e@db1.example.com:27017,db2.example.com:27017/?replicaSet=rs0&authSource=admin";
const URI_VAR: &str = "MGO_TEST_ORDERS_URI";
const BAD_VAR: &str = "MGO_TEST_BAD_URI";
const BAD_VALUE: &str = "http://someone:LEAKY-NOT-A-MONGO-URI@db.example.com";
const FERRET: &str = "this server is FerretDB, which does not enforce the roles of its users: it does not hold \
                      read-only, and the rules of ksproxy are the only guard of this target";

fn allow() -> Vec<&'static str> {
    vec![
        "find orders",
        "count *",
        "aggregate orders",
        "listCollections",
        "regex(find (orders|customers))",
        "explain find orders",
        "sleep",
        "flood",
        "insert orders",
    ]
}

struct Mongo {
    world: World,
    program: String,
    dir: String,
}

impl Mongo {
    fn new() -> Mongo {
        let mut world = World::new(&json!({ "targets": {} }));
        let dir = world.folder.at("ctl");
        std::fs::create_dir_all(&dir).expect("made");
        // Each run keeps what it got in a folder of its own, then answers as the file `mode` says.
        // bash, for the mode that connects as the driver does.
        let text = format!(
            r#"#!/bin/bash
d='{dir}'
n=1; while ! mkdir "$d/$n" 2>/dev/null; do n=$((n+1)); done
printf '%s' "$MGO_DOC" > "$d/$n/doc"
printf '%s' "$MGO_URI" > "$d/$n/uri"
printf '%s' "$MGO_DB" > "$d/$n/db"
printf '%s %s %s %s %s' "$#" "$1" "$2" "$3" "$4" > "$d/$n/args"
printf '%s' "$5" > "$d/$n/script"
printf '%s' "$HOME" > "$d/$n/home"
pwd > "$d/$n/cwd"
mkdir -p "$HOME/.mongodb/mongosh" && echo log > "$HOME/.mongodb/mongosh/$$_log"
mode=$(cat "$d/mode" 2>/dev/null)
case "$mode" in
  '') printf '{{"received":%s,"ok":1}}\n' "$MGO_DOC" ;;
  cursor) printf '{{"cursor":{{"firstBatch":[{{"_id":1}}],"id":0}},"ok":1}}\n'
    echo 'more results exist: only the first batch is shown and the cursor was closed' >&2 ;;
  error) echo 'error: Unauthorized: not authorized on shop to execute command' >&2; exit 1 ;;
  env) env ;;
  tunnel|address)
    authority=${{MGO_URI#*://}}; authority=${{authority%%\?*}}; address=${{authority##*@}}; address=${{address%%/*}}
    if [ "$mode" = address ]; then
      printf '{{"uri":"%s","address":"%s"}}\n' "$MGO_URI" "$address"
      echo "error: MongoServerSelectionError: connect ECONNREFUSED $address; $MGO_URI" >&2
      exit 1
    fi
    name=${{MGO_DOC#\{{\"}}; name=${{name%%\"*}}
    exec 3<>"/dev/tcp/${{address%:*}}/${{address##*:}}" || exit 1
    if [ "$name" = ping ]; then echo PING >&3; else echo "$name" >&3; fi
    read -r reply <&3
    printf '{{"reply":"%s","ok":1}}\n' "$reply" ;;
  password) echo 'raw {PASSWORD}'; echo 'decoded {DECODED}' >&2 ;;
  sleep) exec sleep 60 ;;
  flood) exec yes xxxxxxxxxxxxxxxx ;;
  'reply '*) printf '%s\n' "${{mode#reply }}" ;;
esac
"#
        );
        let program = world.folder.script("mongosh", &text);
        let home = world.folder.at("home");
        std::fs::create_dir_all(&home).expect("made");
        for (name, value) in [
            ("KSPROXY_MONGOSH", program.as_str()),
            ("HOME", home.as_str()),
            (URI_VAR, URI),
            (BAD_VAR, BAD_VALUE),
        ] {
            world.env.insert(name.to_owned(), value.to_owned());
        }
        Mongo { world, program, dir }
    }

    fn mode(&self, mode: &str) {
        std::fs::write(format!("{}/mode", self.dir), mode).expect("written");
    }

    // One file of each run, in the order they ran.
    fn ran(&self, file: &str) -> Vec<String> {
        (1..)
            .map_while(|n| std::fs::read_to_string(format!("{}/{n}/{file}", self.dir)).ok())
            .collect()
    }

    // The documents of the calls: without the question of the open.
    fn called(&self) -> Vec<String> {
        let mut docs = self.ran("doc");
        docs.retain(|doc| doc != r#"{"buildInfo":1}"#);
        docs
    }
}

fn options(names: &[&str]) -> StartOptions {
    let mut options = StartOptions::default();
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    options.named.kinds.insert("mongodb".into(), names);
    options
}

fn target(name: &str, extra: &Value) -> Value {
    let mut target = json!({ "name": name, "uriEnv": URI_VAR, "database": "shop", "allow": ["find orders"] });
    for (key, value) in extra.as_object().into_iter().flatten() {
        target[key] = value.clone();
    }
    target
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ferretdb_note_is_a_warn_line_of_the_owner_and_never_reaches_the_agent() {
    let m = Mongo::new();
    m.mode(r#"reply {"version":"7.0.77","ferretdb":{"version":"v2.1.0"},"ok":1}"#);
    inventory(
        &m.world,
        &json!({ "targets": { "mongodb": [
            target("ferret", &json!({ "allow": ["find orders", "ping"] })),
            target("writer", &json!({ "writes": true })),
        ] } }),
    );
    let env = m.world.env.clone();
    let running = run(&env, kinds::all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    let lines = rows(&err);
    assert!(lines.contains(&format!("mgo WARN ferret {FERRET}")), "{lines:?}");
    assert!(!lines.contains(&format!("mgo WARN writer {FERRET}")), "{lines:?}");
    assert!(!err.contains(URI) && !err.contains("example.com"), "{err}");
    let listed = call(&env, "list_targets", json!({})).await.1;
    let (is_error, found) = call(
        &env,
        "mongodb_command",
        json!({ "target": "ferret", "command": { "find": "orders" } }),
    )
    .await;
    assert!(!is_error, "{found}");
    let session = std::fs::read_to_string(m.world.state("session/session.json")).expect("the session");
    for text in [listed, found, session] {
        assert!(!text.contains("FerretDB"), "{text}");
    }
    let asked = m.ran("doc").iter().filter(|doc| *doc == r#"{"buildInfo":1}"#).count();
    assert_eq!(asked, 1, "one question, of the read-only target");
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_bounds_each_call_refuses_before_any_run_and_shows_no_secret() {
    let provider = Provider::start().await;
    let m = Mongo::new();
    let mut listed = allow();
    listed.push("...");
    inventory(
        &m.world,
        &json!({
            "reviewers": { "r1": { "baseUrl": provider.base_url, "model": "m" } },
            "targets": { "mongodb": [
                target("orders", &json!({ "description": "orders stand-in", "allow": listed,
                    "review": { "reviewer": "r1", "policy": "reads only" } })),
                target("loose", &json!({ "allow": ["regex(.*)"] })),
                target("badurl", &json!({ "uriEnv": BAD_VAR, "allow": ["ping"] })),
                target("unset", &json!({ "uriEnv": "MGO_TEST_NOT_SET", "allow": ["ping"] })),
            ] },
        }),
    );
    let env = m.world.env.clone();
    let running = run(&env, options(&["orders", "loose", "badurl", "unset"]), |host| {
        host.limits.opening_ms = 600_000;
    });
    ready(&running).await;
    let lines = rows(&running.err.text());
    assert_eq!(
        logged(&m.world, "target_opening")[0],
        format!("orders database shop, connection string from {URI_VAR}, read only")
    );
    assert!(!running.err.text().contains("OPENING"));
    for wanted in [
        "mgo UP orders orders stand-in 10 rules".to_owned(),
        format!(
            "mgo SKIPPED badurl {BAD_VAR} does not hold a connection string that starts with mongodb:// or mongodb+srv://"
        ),
        "mgo SKIPPED unset MGO_TEST_NOT_SET is not set".to_owned(),
    ] {
        assert!(lines.contains(&wanted), "{wanted}: {lines:?}");
    }
    let mut agent = env.clone();
    agent.remove(URI_VAR);
    agent.remove(BAD_VAR);
    let replies = std::sync::Mutex::new(Vec::new());
    let ask = |input: Value| {
        let (agent, replies) = (&agent, &replies);
        async move {
            let got = call(agent, "mongodb_command", input).await;
            replies.lock().expect("a lock").push(got.1.clone());
            got
        }
    };
    let on = |command: Value| json!({ "target": "orders", "command": command });

    let filter = json!({ "ssn": "FILTER-VALUE-9x", "note": "`${process.exit(1)}`" });
    let (is_error, found) = ask(on(json!({ "find": "orders", "filter": filter, "limit": 7 }))).await;
    assert!(!is_error, "{found}");
    let (head, body) = found.split_once("\n--- stdout ---\n").expect("a body");
    assert_eq!(head, "exit code: 0");
    assert_eq!(
        ksp_base::js::parse(body).expect("JSON")["received"],
        json!({ "find": "orders", "filter": filter, "limit": 7, "batchSize": 7, "singleBatch": true, "maxTimeMS": 59000 })
    );
    assert_eq!(m.ran("doc")[0], r#"{"buildInfo":1}"#);
    assert_eq!(m.ran("args")[1], "5 --nodb --quiet --norc --eval");
    assert_eq!(m.ran("script")[1], ksp_data::mongodb::script::FIXED_SCRIPT);
    assert_eq!(m.ran("uri")[1], URI);
    assert!(m.ran("cwd")[1].contains("/s/run/cmd-"), "{}", m.ran("cwd")[1]);

    m.mode("cursor");
    let batch = ask(on(
        json!({ "aggregate": "orders", "pipeline": [{ "$match": {} }], "cursor": { "batchSize": 99999 } }),
    ))
    .await
    .1;
    assert!(
        batch.ends_with("--- stderr ---\nmore results exist: only the first batch is shown and the cursor was closed"),
        "{batch}"
    );
    let sent = ksp_base::js::parse(&m.called()[1]).expect("JSON");
    assert_eq!(sent["cursor"], json!({ "batchSize": 100 }));
    m.mode("error");
    assert_eq!(
        ask(on(json!({ "count": "orders" }))).await,
        (
            true,
            "exit code: 1\n--- stderr ---\nerror: Unauthorized: not authorized on shop to execute command".to_owned()
        )
    );
    m.mode("env");
    let printed = ask(on(json!({ "ping": 1 }))).await.1;
    assert!(printed.contains("MGO_URI=[hidden]"), "{printed}");
    assert!(!printed.lines().any(|line| line.starts_with("KSPROXY_")), "{printed}");
    m.mode("password");
    assert_eq!(
        ask(on(json!({ "ping": 1 }))).await.1,
        "exit code: 0\n--- stdout ---\nraw [hidden]\n--- stderr ---\ndecoded [hidden]"
    );
    m.mode("sleep");
    let mut slow = on(json!({ "ping": 1 }));
    slow["timeout_seconds"] = 1.into();
    assert_eq!(ask(slow).await.1, "timed out after 1s");
    for (home, cwd) in m.ran("home").iter().zip(m.ran("cwd")) {
        assert_eq!(home, ksp_base::js::trim_end(&cwd));
        assert!(
            !std::path::Path::new(home).exists(),
            "gone after an error and a timeout too"
        );
    }
    assert_eq!(std::fs::read_dir(m.world.state("run")).expect("the folder").count(), 0);
    assert_eq!(
        std::fs::read_dir(m.world.folder.at("home")).expect("the home").count(),
        0,
        "nothing is written under the home folder of start"
    );
    m.mode("flood");
    let flood = ask(on(json!({ "ping": 1 }))).await.1;
    let cut = "[stdout cut at 256 KiB: the rest was left out]\nnarrow it: a filter, a projection and a limit; page with \
               _id greater than the last one\n--- stdout ---";
    assert!(flood.contains(cut), "{}", &flood[..flood.len().min(300)]);
    m.mode("");
    let (is_error, reviewed) = ask(on(json!({ "distinct": "customers", "key": "city" }))).await;
    assert!(!is_error, "{reviewed}");
    assert_eq!(provider.count(), 0, "the ... rule allowed it");

    let started = m.ran("doc").len();
    let refused = [
        (
            "orders",
            json!({ "find": "orders", "filter": { "$where": "sleep(100)" } }),
            "forbidden key",
        ),
        (
            "loose",
            json!({ "aggregate": "orders", "pipeline": [{ "$out": "x" }] }),
            "forbidden key",
        ),
        ("loose", json!({ "mapReduce": "orders" }), "command never allowed"),
        (
            "loose",
            json!({ "insert": "orders", "documents": [] }),
            "not a read command",
        ),
        (
            "loose",
            json!({ "aggregate": 1, "pipeline": [{ "$currentOp": {} }] }),
            "forbidden stage",
        ),
        (
            "loose",
            json!({ "explain": { "explain": { "find": "x" } } }),
            "bad explain",
        ),
        (
            "loose",
            json!({ "aggregate": "orders", "pipeline": [{ "$unionWith": { "coll": "users" } }] }),
            "join stage",
        ),
        ("loose", json!({ "find": "orders", "$db": "admin" }), "protocol key"),
        (
            "loose",
            json!({ "aggregate": "orders", "pipeline": [{ "$lookup": { "from": "x", "pipeline": [{ "$currentOp": {} }] } }] }),
            "forbidden stage",
        ),
        ("loose", json!([]), "not an object"),
    ];
    let mut inputs: Vec<(&str, Value)> = refused
        .iter()
        .map(|(name, command, _)| (*name, json!({ "target": name, "command": command })))
        .collect();
    inputs.push((
        "loose",
        json!({ "target": "loose", "command": { "find": "orders" }, "extra": 1 }),
    ));
    for (name, input) in inputs {
        let (is_error, text) = ask(input).await;
        assert!(
            is_error && text.starts_with(&format!("REFUSED (mongodb {name}): ")),
            "{text}"
        );
    }
    assert_eq!(m.ran("doc").len(), started, "no refused call starts the client");
    assert_eq!(
        ask(json!({ "target": "nope", "command": { "ping": 1 } })).await.1,
        "unknown mongodb target \"nope\". Open targets: orders, loose"
    );

    let session = m.world.session().expect("a session");
    let loose = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .find(|t| t["name"] == "loose");
    assert_eq!(
        loose,
        Some(&json!({
            "kind": "mongodb", "name": "loose", "description": "", "allow": ["regex(.*)"], "database": "shop",
            "uriEnv": URI_VAR, "writes": false, "joins": false, "program": m.program, "state": "up",
        }))
    );
    let notes = std::fs::read_to_string(m.world.state("session/AGENT.md")).expect("the notes");
    assert!(notes.contains("`mongodb_command {"));
    until("the live lines", || {
        rows(&running.out.text())
            .iter()
            .any(|line| line.starts_with("mgo nope DENIED"))
    })
    .await;
    let (out, err) = (running.out.text(), running.err.text());
    assert!(
        rows(&out)
            .iter()
            .any(|line| line.starts_with("mgo orders ok") && line.ends_with("find orders")),
        "{out}"
    );
    stop(running).await;

    let audit = std::fs::read_to_string(m.world.state("logs/audit.log")).expect("the log");
    let calls: Vec<Value> = m
        .world
        .log()
        .into_iter()
        .filter(|e| e["tool"] == "mongodb_command")
        .collect();
    assert_eq!(
        calls[0]["request"],
        json!({ "command": "find", "collection": "orders" })
    );
    assert_eq!(calls[0]["ruleAt"], "allow[0]");
    let shorts: Vec<&str> = calls
        .iter()
        .filter(|entry| entry["decision"] == "refused")
        .filter_map(|entry| entry["short"].as_str())
        .collect();
    let mut expected: Vec<&str> = refused.iter().map(|(_, _, short)| *short).collect();
    expected.extend(["unknown argument", "unknown target"]);
    assert_eq!(shorts, expected);
    assert!(
        !audit.contains("FILTER-VALUE-9x"),
        "no value of the filter in the audit log"
    );

    let mut everything = replies.lock().expect("a lock").clone();
    everything.extend([out, err, audit, session_files(&m.world)]);
    for text in everything {
        for secret in [URI, PASSWORD, DECODED, BAD_VALUE, "LEAKY-NOT-A-MONGO-URI"] {
            assert!(!text.contains(secret), "{secret} in: {}", &text[..text.len().min(300)]);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unlisted_read_command_goes_to_the_reviewer_and_runs_when_approved() {
    let provider = Provider::start().await;
    let m = Mongo::new();
    inventory(
        &m.world,
        &json!({
            "reviewers": { "r1": { "baseUrl": provider.base_url, "model": "m" } },
            "targets": { "mongodb": [target("rev", &json!({ "writes": true, "joins": true,
                "review": { "reviewer": "r1", "policy": "reads only" } }))] },
        }),
    );
    let env = m.world.env.clone();
    let running = run(&env, options(&["rev"]), |_| {});
    ready(&running).await;
    let ask =
        async |command: Value| call(&env, "mongodb_command", json!({ "target": "rev", "command": command })).await;
    let (is_error, text) = ask(json!({ "count": "orders", "query": { "a": "QUERY-VALUE" } })).await;
    assert!(!is_error, "{text}");
    assert_eq!(provider.count(), 1);
    let request = provider.asked.lock().expect("a lock")[0].clone();
    let content = ksp_base::js::parse(request["messages"][1]["content"].as_str().expect("a text")).expect("JSON");
    assert_eq!(content["command"], json!(["count", "orders"]));
    assert_eq!(
        ksp_base::js::parse(&m.called()[0]).expect("JSON"),
        json!({ "count": "orders", "query": { "a": "QUERY-VALUE" }, "maxTimeMS": 59000 })
    );
    let start = "REFUSED (mongodb rev): not on the allowlist for this target. Allowed: find orders. It was not sent to \
                 the reviewer: ";
    assert_eq!(
        ask(json!({ "insert": "orders", "documents": [{ "a": 1 }] })).await.1,
        format!("{start}a command outside the read list runs only when a rule allows it.")
    );
    assert_eq!(
        ask(json!({ "aggregate": "orders", "pipeline": [{ "$lookup": { "from": "users" } }] }))
            .await
            .1,
        format!(
            "{start}it reads other collections through $lookup, $graphLookup or $unionWith, which the reviewer cannot see."
        )
    );
    assert_eq!(provider.count(), 1);
    assert_eq!(m.called().len(), 1);
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_mongodb_targets_is_that_of_node() {
    let side = || {
        let m = Mongo::new();
        inventory(
            &m.world,
            &json!({ "targets": { "mongodb": [
                target("orders", &json!({ "description": "orders stand-in" })),
                target("badurl", &json!({ "uriEnv": BAD_VAR })),
            ] } }),
        );
        m
    };
    let (ours, theirs) = (side(), side());
    let call = |command: Value| Call {
        kind: "mongodb",
        name: "orders".to_owned(),
        input: json!({ "command": command }),
    };
    let script = Script {
        format: None,
        calls: vec![
            call(json!({ "find": "orders", "limit": 3 })),
            call(json!({ "insert": "orders", "documents": [] })),
            call(json!({ "find": "users" })),
        ],
        reconnects: ["orders", "badurl"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours.world, &theirs.world, &script).await;
}

#[test]
fn relay_process() {
    relay::relay();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnelled_target_is_tried_and_opened_through_its_tunnel_and_nothing_of_it_reaches_the_agent() {
    let service = tunnelled::Service::start().await;
    let password = "Pa55%2Fw0rd-UNMISTAKABLE-9c1d";
    let mut m = Mongo::new();
    m.world.env = {
        let mut env = m.world.folder.env_with_streams(service.port, relay::SCRIPT);
        env.extend(
            m.world
                .env
                .iter()
                .filter(|(name, _)| !name.starts_with("KSPROXY_FAKE") && *name != "PATH")
                .map(|(n, v)| (n.clone(), v.clone())),
        );
        env
    };
    m.world.env.insert("KSPROXY_HEALTH_MS".into(), "600000".into());
    m.mode("tunnel");
    let jump = "ssh -i .ssh/app_key opsuser@192.0.2.10";
    let entry = |name: &str, variable: &str, tunnel: Value| json!({ "name": name, "uriEnv": variable, "database": "shop", "allow": ["find orders", "ping"], "tunnel": tunnel });
    let first = json!({ "host": "bastion1" });
    inventory(
        &m.world,
        &json!({ "targets": { "mongodb": [
            entry("orders", "MGO_T_ORDERS", first.clone()),
            entry("jumped", "MGO_T_JUMPED", json!({ "host": "bastion1", "jumps": [jump] })),
            entry("tlsdb", "MGO_T_TLS", first.clone()),
            entry("srvdb", "MGO_T_SRV", first),
        ] } }),
    );
    for (name, value) in [
        (
            "MGO_T_ORDERS",
            format!("mongodb://report-user:{password}@db1.example.com/shop?authSource=admin"),
        ),
        (
            "MGO_T_JUMPED",
            "mongodb://ops:J-pw-55@[2001:db8::5]:27017/shop".to_owned(),
        ),
        (
            "MGO_T_TLS",
            "mongodb://ops:T-pw-66@db1.example.com/shop?TLS=true".to_owned(),
        ),
        (
            "MGO_T_SRV",
            "mongodb+srv://ops:S-pw-77@cluster0.example.net/shop".to_owned(),
        ),
    ] {
        m.world.env.insert(name.to_owned(), value);
    }
    let env = m.world.env.clone();
    let running = run(&env, kinds::all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    let lines = rows(&err);
    for wanted in [
        "mgo OPENING orders",
        "mgo UP orders 2 rules",
        "mgo SKIPPED jumped an IPv6 service address cannot be used with jumps",
        "mgo SKIPPED tlsdb the connection string has a TLS option",
        "mgo SKIPPED srvdb a mongodb+srv:// connection string cannot be used through a tunnel: the driver finds its hosts in DNS",
    ] {
        assert!(lines.iter().any(|line| line.starts_with(wanted)), "{wanted}: {lines:?}");
    }
    assert_eq!(
        logged(&m.world, "target_opening")[0],
        "orders database shop, connection string from MGO_T_ORDERS, read only, through bastion1"
    );
    let shown: String = err.lines().filter(|line| !line.contains(" is old; write ")).collect();
    assert!(
        !shown.contains("bastion1") && !shown.contains("MGO_T_ORDERS"),
        "{shown}"
    );
    let streams = || {
        let log = m.world.folder.read("ssh.log");
        let to = log
            .lines()
            .filter_map(|line| line.split_once("|-W|")?.1.split('|').next());
        to.map(str::to_owned).collect::<Vec<_>>()
    };
    // The trial, then the question of open: both to the host of the string.
    assert_eq!(streams(), ["db1.example.com:27017", "db1.example.com:27017"]);
    let uri = m.ran("uri")[0].clone();
    let (start, rest) = uri.split_once("@127.0.0.1:").expect("rewritten");
    assert_eq!(start, format!("mongodb://report-user:{password}"));
    let (port, tail) = rest.split_once('/').expect("a path");
    assert_eq!(
        tail,
        "shop?authSource=admin&serverSelectionTimeoutMS=30000&directConnection=true"
    );

    let mut answers = vec![call(&env, "list_targets", json!({})).await.1];
    let ask = async |command: Value| {
        call(
            &env,
            "mongodb_command",
            json!({ "target": "orders", "command": command }),
        )
        .await
    };
    let (is_error, found) = ask(json!({ "find": "orders" })).await;
    assert!(!is_error, "{found}");
    assert!(
        found.ends_with("--- stdout ---\n{\"reply\":\"VALUE find\",\"ok\":1}"),
        "{found}"
    );
    assert_eq!(m.ran("uri"), [uri.clone(), uri.clone(), uri.clone()]);
    answers.push(found);
    m.mode("address");
    let failed = ask(json!({ "ping": 1 })).await.1;
    assert_eq!(
        failed,
        "exit code: 1\n--- stdout ---\n{\"uri\":\"[hidden]\",\"address\":\"[hidden]\"}\n--- stderr ---\nerror: \
         MongoServerSelectionError: connect ECONNREFUSED [hidden]; [hidden]"
    );
    answers.push(failed);
    let refused = ask(json!({ "insert": "orders" })).await.1;
    assert!(refused.starts_with("REFUSED"), "{refused}");
    answers.push(refused);

    let files = session_files(&m.world);
    let session = m.world.session().expect("a session");
    let names: Vec<&str> = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["orders"]);
    let calls: Vec<String> = m
        .world
        .log()
        .into_iter()
        .filter(|e| e["event"] == "call" || e["event"] == "list")
        .map(|mut e| {
            // The times of an entry may hold any digits.
            for key in ["ts", "callId", "durationMs", "rulesVersion"] {
                e.as_object_mut().expect("an entry").shift_remove(key);
            }
            ksp_base::js::stringify(&e)
        })
        .collect();
    assert_eq!(calls.len(), 4);
    for text in answers.iter().chain(&calls).chain([&files]) {
        for part in [
            "bastion1",
            "app_key",
            "opsuser",
            "192.0.2.10",
            "db1.example.com",
            "127.0.0.1",
            password,
            port,
        ] {
            assert!(!text.contains(part), "{part} in {text}");
        }
    }
    let audit = std::fs::read_to_string(m.world.state("logs/audit.log")).expect("the log");
    assert!(!audit.contains(&uri));
    assert!(
        streams().iter().all(|to| to == "db1.example.com:27017"),
        "{:?}",
        streams()
    );
    stop(running).await;
}
