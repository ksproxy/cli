//! The sessions of test/sql-tunnel.test.js, test/sql-env-open.test.js, test/sql-uri-env.test.js and
//! test/sql-user-env.test.js: postgres and mysql targets behind a tunnel, and from a connection string or a user
//! variable.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
#[path = "support/sql.rs"]
mod sql;
mod support;

use std::sync::Mutex;

use compare::{Call, Script, compare};
use kinds::{all, call, logged, ready, rows, session_files, stop, until};
use ksp_base::Env;
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use ksp_wire::control::{Asked, Message};
use serde_json::{Value, json};
use session::{Running, World, run};
use sql::{my, pg, sql_world, starts, var, words};

// The word after `name` among those a client got.
fn after<'a>(answer: &'a str, name: &str) -> &'a str {
    let list = words(answer);
    let at = list.iter().position(|word| *word == name).expect(name);
    list[at + 1]
}

fn without(env: &Env, names: &[&str]) -> Env {
    let mut env = env.clone();
    for name in names {
        env.remove(*name);
    }
    env
}

async fn ask(env: &Env, tool: &str, target: &str, query: &str) -> (bool, String) {
    call(env, tool, json!({ "target": target, "query": query })).await
}

// Every text that is not an answer to the agent: the screen, the audit log and the session files.
fn own_texts(world: &World, running: &Running) -> Vec<String> {
    let log = std::fs::read_to_string(world.state("logs/audit.log")).unwrap_or_default();
    vec![running.out.text(), running.err.text(), log, session_files(world)]
}

fn not_in(texts: &[String], pieces: &[&str]) {
    for text in texts {
        for piece in pieces {
            let number = piece.bytes().all(|byte| byte.is_ascii_digit());
            let found = text.match_indices(piece).any(|(at, _)| {
                let digit = |byte: Option<&u8>| byte.is_some_and(u8::is_ascii_digit);
                !number
                    || !(digit(at.checked_sub(1).and_then(|at| text.as_bytes().get(at)))
                        || digit(text.as_bytes().get(at + piece.len())))
            });
            assert!(!found, "{piece} in: {}", &text[..text.len().min(600)]);
        }
    }
}

fn has(lines: &[String], wanted: &str) {
    assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
}

fn begins(lines: &[String], wanted: &str) {
    assert!(lines.iter().any(|line| line.starts_with(wanted)), "{wanted}: {lines:?}");
}

// Values of the environment of `start` that an agent does not have.
fn set(world: &mut World, values: &[(&str, &str)]) {
    for (name, value) in values {
        world.env.insert((*name).to_owned(), (*value).to_owned());
    }
}

// ---------- behind a tunnel ----------

#[tokio::test(flavor = "multi_thread")]
async fn targets_behind_a_tunnel_open_and_nothing_of_the_route_or_the_port_is_shown() {
    let route = json!({ "host": "bastion1", "jumps": ["ssh -i .ssh/app_key opsuser@192.0.2.10"] });
    let tunnelled = |extra: Value| {
        let mut all = json!({ "allow": ["select ..."], "tunnel": route });
        for (key, value) in extra.as_object().into_iter().flatten() {
            all[key] = value.clone();
        }
        all
    };
    let (mut world, _) = sql_world(&json!({ "targets": {
        "postgres": [
            pg(&tunnelled(json!({}))),
            pg(&tunnelled(json!({ "name": "sec", "tls": "require" }))),
            pg(&tunnelled(json!({ "name": "ver", "tls": "verify" }))),
        ],
        "mysql": [
            my(&tunnelled(json!({ "tunnel": { "host": "bastion1" } }))),
            my(&tunnelled(json!({ "name": "crm2", "tls": "require", "tunnel": { "host": "bastion1" } }))),
        ],
    } }));
    set(&mut world, &[("KSPROXY_HEALTH_MS", "600000")]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    let lines = rows(&err);
    for name in ["shop", "sec", "ver"] {
        begins(&lines, &format!("pg OPENING {name}"));
        has(&lines, &format!("pg UP {name} shop stand-in 1 rule"));
    }
    let opening = logged(&world, "target_opening");
    for wanted in [
        "shop agent_ro@db.internal:5433/shop, read-only, TLS prefer, through bastion1, then 1 jump",
        "crm agent_ro@db.internal:3306/crm, read-only, TLS prefer, through bastion1",
    ] {
        assert!(opening.contains(&wanted.to_owned()), "{opening:?}");
    }
    assert!(
        !err.contains("bastion1") && !err.contains("db.internal") && !err.contains("SKIPPED"),
        "{err}"
    );
    // One `select 1` of the trial and one version of open for each target; mysql asks its client's version for each.
    assert_eq!(starts(&world), 2 + 2 + 2 + 4 + 4);
    assert!(
        !logged(&world, "target_warn")
            .iter()
            .any(|line| line.contains("certificate"))
    );

    let env = without(&world.env, &[sql::PG_VAR, sql::MY_VAR]);
    let pg_answer = ask(&env, "postgres_query", "shop", "select * from orders").await.1;
    let port = after(&pg_answer, "--port").to_owned();
    assert!(port != "5433" && port.parse::<u16>().is_ok(), "{pg_answer}");
    assert_eq!(after(&pg_answer, "--host"), "db.internal");
    assert_eq!(var(&pg_answer, "PGHOSTADDR"), Some("127.0.0.1"));
    assert_eq!(var(&pg_answer, "PGPASSWORD"), Some("[hidden]"));
    let my_answer = ask(&env, "mysql_query", "crm", "select * from orders").await.1;
    let got = words(&my_answer);
    assert!(
        got.contains(&"--host=127.0.0.1") && got.contains(&"--protocol=TCP"),
        "{my_answer}"
    );
    let my_port = got
        .iter()
        .find_map(|word| word.strip_prefix("--port="))
        .expect("a port")
        .to_owned();
    assert_ne!(port, my_port, "each target has its own listener");

    let failed = [
        ask(&env, "postgres_query", "shop", "select fail").await.1,
        ask(&env, "mysql_query", "crm", "select fail").await.1,
        call(&env, "list_targets", json!({})).await.1,
    ];
    assert!(failed[0].contains("relation \"fail\" does not exist"), "{}", failed[0]);
    let files = session_files(&world);
    assert!(files.contains("postgres_query"), "the agent file names the tools");
    let entries: Vec<String> = world.log().iter().map(ksp_base::js::stringify).collect();
    let calls: Vec<String> = world
        .log()
        .iter()
        .filter(|e| e["event"] == "call" || e["event"] == "list")
        .map(ksp_base::js::stringify)
        .collect();
    assert_eq!(calls.len(), 5);
    let mut route_free = failed.to_vec();
    route_free.push(files.clone());
    route_free.extend(calls);
    not_in(&route_free, &["bastion1", "app_key", "opsuser", "192.0.2.10"]);
    let mut port_free = failed.to_vec();
    port_free.push(files);
    port_free.extend(entries.iter().map(|entry| {
        // The times of an entry may hold any digits.
        let mut entry = ksp_base::js::parse(entry).expect("JSON");
        for key in ["ts", "callId", "durationMs", "pid", "rulesVersion"] {
            entry.as_object_mut().expect("an entry").shift_remove(key);
        }
        ksp_base::js::stringify(&entry)
    }));
    not_in(&port_free, &[&port, &my_port]);
    stop(running).await;
}

// ---------- a pooler, a string and a user variable ----------

const HOST: &str = "pool-4d1e.example.test";
const LOGIN: &str = "?channel_binding=require&require_auth=scram-sha-256";

#[tokio::test(flavor = "multi_thread")]
async fn targets_from_a_string_and_a_user_variable_open_through_a_pooler_that_refuses_the_startup_options() {
    let (mut world, _) = sql_world(&json!({ "targets": { "postgres": [
        { "name": "whole", "uriEnv": "SHOP_DB_URI", "allow": ["select ..."] },
        { "name": "user", "host": HOST, "port": 6432, "database": "shop", "userEnv": "SHOP_DB_USER",
          "passwordEnv": "SHOP_DB_PASSWORD", "allow": ["select ..."] },
    ] } }));
    let log = world.folder.at("pooler.log");
    let pooler = world.folder.script(
        "psql-pooler",
        &format!(
            r#"#!/bin/sh
for word in "$@"; do last="$word"; done
host=none; before=
for word in "$@"; do [ "$before" = --host ] && host="$word"; before="$word"; done
echo "options=${{PGOPTIONS-none}} binding=${{PGCHANNELBINDING-none}} auth=${{PGREQUIREAUTH-none}} host=$host $last" >> '{log}'
if [ -n "${{PGOPTIONS+set}}" ]; then echo 'psql: error: connection to server at "{HOST}" (192.0.2.10), port 6432 failed: FATAL:  unsupported startup parameter: options' >&2; exit 2; fi
case "$last" in 'select version()') printf 'version\nPostgreSQL 17.2 on x86_64-pc-linux-gnu\n';; *) printf '?column?\n1\n';; esac
"#
        ),
    );
    let uri = format!("postgres://shop_ro_4d1e:pw-S3CR3T-4d1e@{HOST}:6432/shop{LOGIN}");
    set(
        &mut world,
        &[
            ("KSPROXY_PSQL", &pooler),
            ("SHOP_DB_URI", &uri),
            ("SHOP_DB_USER", "shop_ro_4d1e"),
            ("SHOP_DB_PASSWORD", "pw-S3CR3T-4d1e"),
        ],
    );
    let env = without(&world.env, &["SHOP_DB_URI", "SHOP_DB_USER", "SHOP_DB_PASSWORD"]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let read = || {
        std::fs::read_to_string(&log)
            .expect("the log")
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(read().len(), 4, "each target was asked twice");
    let lines = rows(&running.err.text());
    for (target, login) in [
        ("whole", "binding=require auth=scram-sha-256"),
        ("user", "binding=none auth=none"),
    ] {
        has(&lines, &format!("pg UP {target} 1 rule"));
        std::fs::remove_file(&log).expect("removed");
        assert_eq!(
            ask(&env, "postgres_query", target, "select 1").await,
            (false, "exit code: 0\n--- stdout ---\n?column?\n1".to_owned())
        );
        assert_eq!(
            read(),
            [format!("options=none {login} host={HOST} select 1")],
            "{target}"
        );
    }
    let (out, err) = (running.out.text(), running.err.text());
    stop(running).await;
    not_in(&[out, err], &[HOST, "6432", "shop_ro_4d1e", "pw-S3CR3T-4d1e"]);
}

const URI_HOST: &str = "pg-7f3a.example.test";
const USER: &str = "shop_ro_7f3a";
const DB: &str = "shop_7f3a";
const PASSWORD: &str = "pw-S3CR3T@a/b:c?d#e%f+g-7f3a";
const ENCODED: &str = "pw-S3CR3T%40a%2Fb%3Ac%3Fd%23e%25f%2Bg-7f3a";
const PIECES: [&str; 6] = [URI_HOST, "59871", USER, DB, PASSWORD, ENCODED];

fn uri(scheme: &str) -> String {
    format!("{scheme}://{USER}:{ENCODED}@{URI_HOST}:59871/{DB}")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_string_from_a_variable_and_from_a_command_reaches_the_client_and_no_record() {
    let folder = fake::Folder::new();
    let file = folder.at("value");
    std::fs::write(&file, format!("{}\n", uri("mysql"))).expect("written");
    let secret = folder.script("secret", "#!/bin/sh\ncat \"$1\"\n");
    let (mut world, _) = sql_world(&json!({
        "secrets": { "CRM_DB_URI": { "command": [secret, file] } },
        "targets": {
            "postgres": [{ "name": "orders", "uriEnv": "SHOP_DB_URI", "allow": ["regex(.*)"], "description": "orders db" }],
            "mysql": [{ "name": "crm", "uriEnv": "CRM_DB_URI", "allow": ["regex(.*)"] }],
        },
    }));
    let value = format!("{}?channel_binding=require&schema=public", uri("postgres"));
    set(&mut world, &[("SHOP_DB_URI", &value)]);
    let env = without(&world.env, &["SHOP_DB_URI"]);
    let running = run(&world.env, all(), |host| host.limits.opening_ms = 600_000);
    ready(&running).await;
    assert_eq!(
        logged(&world, "target_opening"),
        [
            "orders connection string from SHOP_DB_URI, read-only, TLS prefer",
            "crm connection string from CRM_DB_URI, read-only, TLS prefer",
        ]
    );
    let lines = rows(&running.err.text());
    let up = lines
        .iter()
        .position(|line| line == "pg UP orders orders db 1 rule")
        .expect("UP");
    assert_eq!(lines[up + 1], "pg WARN orders SHOP_DB_URI: not used: schema");
    has(&lines, "my UP crm 1 rule");
    // Statements that echo the password: the clients print their arguments, so the answer holds it unless hidden.
    let statements = [
        format!("select '{PASSWORD}', '{ENCODED}'"),
        format!("select '{ENCODED}'"),
    ];
    let (is_error, pg_answer) = ask(&env, "postgres_query", "orders", &statements[0]).await;
    assert!(!is_error, "{pg_answer}");
    let got = ["--host", "--port", "--dbname", "--username"].map(|name| after(&pg_answer, name));
    assert_eq!(got, [URI_HOST, "59871", DB, USER]);
    assert_eq!(
        [var(&pg_answer, "PGPASSWORD"), var(&pg_answer, "PGCHANNELBINDING")],
        [Some("[hidden]"), Some("require")]
    );
    assert_eq!(var(&pg_answer, "SHOP_DB_URI"), None);
    let my_answer = ask(&env, "mysql_query", "crm", &statements[1]).await.1;
    let got = words(&my_answer);
    assert!(got.contains(&format!("--host={URI_HOST}").as_str()) && got.contains(&format!("--user={USER}").as_str()));
    assert_eq!(var(&my_answer, "MYSQL_PWD"), Some("[hidden]"));
    let listed = call(&env, "list_targets", json!({})).await.1;
    let failed = ask(&env, "postgres_query", "orders", "select fail").await.1;
    let session = world.session().expect("a session");
    let orders = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .find(|t| t["name"] == "orders")
        .expect("orders");
    for key in ["host", "port", "user", "database"] {
        assert_eq!(orders[key], Value::Null, "{key}");
    }
    assert_eq!(
        [&orders["uriEnv"], &orders["tlsNamed"]],
        [&json!("SHOP_DB_URI"), &json!(false)]
    );
    assert!(orders.get("channelBinding").is_none());
    let own: Vec<String> = own_texts(&world, &running)
        .into_iter()
        .map(|text| {
            statements
                .iter()
                .fold(text, |text, statement| text.replace(statement.as_str(), ""))
        })
        .collect();
    stop(running).await;
    not_in(&own, &PIECES);
    not_in(&[pg_answer, my_answer, listed, failed], &[PASSWORD, ENCODED]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_neon_form_a_jdbc_password_and_a_short_password_are_hidden() {
    let neon_password = "endpoint=ep-quiet-7f3a;npgS3cr3tNeon7f3a";
    let jdbc = "jdbcS3cr3t+7f3a";
    let targets: Vec<Value> = ["neon", "jdbc", "short"]
        .iter()
        .map(|name| json!({ "name": name, "uriEnv": format!("{}_DB_URI", name.to_ascii_uppercase()), "allow": ["regex(.*)"] }))
        .collect();
    let mut targets = json!(targets);
    targets[0]["tls"] = "require".into();
    let (mut world, _) = sql_world(&json!({ "targets": { "postgres": targets } }));
    set(
        &mut world,
        &[
            (
                "NEON_DB_URI",
                &format!(
                    "postgresql://neon_7f3a:{neon_password}@ep-quiet-7f3a.example.test/neondb?sslmode=require&channel_binding=require"
                ),
            ),
            (
                "JDBC_DB_URI",
                "jdbc:postgresql://jdbc-7f3a.example.test:6543/jdbcdb?user=jdbc_7f3a&password=jdbcS3cr3t%2B7f3a",
            ),
            (
                "SHORT_DB_URI",
                "postgres://short_7f3a:q7z@short-7f3a.example.test/shortdb",
            ),
        ],
    );
    let env = without(&world.env, &["NEON_DB_URI", "JDBC_DB_URI", "SHORT_DB_URI"]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    has(&rows(&err), "pg WARN neon NEON_DB_URI: not used: sslmode");
    assert!(!err.contains("shorter than 8"), "{err}");
    let statements = [
        format!("select '{neon_password}', 'npgS3cr3tNeon7f3a'"),
        format!("select '{jdbc}', 'jdbcS3cr3t%2B7f3a'"),
        "select 'q7z'".to_owned(),
    ];
    let mut replies = Vec::new();
    for (target, statement) in ["neon", "jdbc", "short"].iter().zip(&statements) {
        let (is_error, text) = ask(&env, "postgres_query", target, statement).await;
        assert!(!is_error, "{text}");
        replies.push(text);
    }
    let neon = &replies[0];
    assert_eq!(after(neon, "--username"), "neon_7f3a");
    assert_eq!(
        ["PGPASSWORD", "PGCHANNELBINDING", "PGSSLMODE"].map(|name| var(neon, name)),
        [Some("[hidden]"), Some("require"), Some("require")]
    );
    assert_eq!(
        [after(&replies[1], "--username"), after(&replies[1], "--port")],
        ["jdbc_7f3a", "6543"]
    );
    assert_eq!(var(&replies[1], "PGPASSWORD"), Some("[hidden]"));
    let own: Vec<String> = own_texts(&world, &running)
        .into_iter()
        .map(|text| {
            statements
                .iter()
                .fold(text, |text, statement| text.replace(statement.as_str(), ""))
        })
        .collect();
    stop(running).await;
    let secrets = [neon_password, "npgS3cr3tNeon7f3a", jdbc, "jdbcS3cr3t%2B7f3a"];
    not_in(&replies, &secrets);
    not_in(&replies, &["q7z"]);
    not_in(&own, &secrets);
    not_in(
        &own,
        &[
            ":q7z@",
            "ep-quiet-7f3a",
            "neon_7f3a",
            "jdbc-7f3a",
            "jdbc_7f3a",
            "short-7f3a",
            "short_7f3a",
            "neondb",
            "jdbcdb",
            "shortdb",
        ],
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_refused_string_skips_its_target_and_no_piece_of_it_is_in_any_text() {
    let base = format!("postgres://u-7f3a:p4ss-7f3a@{URI_HOST}/{DB}");
    let refused = [
        (
            format!("{base}\npostgres://u-7f3a:p4ss-7f3a@evil-7f3a.example.test/{DB}"),
            None,
        ),
        (
            format!("host=evil-7f3a.example.test dbname={DB} password=p4ss-7f3a"),
            None,
        ),
        (
            format!("postgres://u-7f3a:p4ss-7f3a@{URI_HOST},evil-7f3a.example.test/{DB}"),
            Some(" names several servers; ksproxy connects to one"),
        ),
        (format!("postgres://u-7f3a@{URI_HOST}/{DB}"), None),
        (format!("postgres://u-7f3a:@{URI_HOST}/{DB}"), None),
        (format!("{base}?host=evil-7f3a.example.test"), None),
        (
            format!("{base}?sslmode=require"),
            Some(" asks for TLS; set \"tls\": \"require\" on the target, or name \"tls\" yourself to accept less"),
        ),
        (format!("{base}?sslcert=%2Fhome%2Fc-7f3a.pem"), None),
    ];
    let targets: Vec<Value> = (0..refused.len())
        .map(|i| json!({ "name": format!("bad{i}"), "uriEnv": format!("BAD_{i}_URI"), "allow": ["regex(.*)"] }))
        .collect();
    let (mut world, _) = sql_world(&json!({ "targets": { "postgres": targets } }));
    for (i, (value, _)) in refused.iter().enumerate() {
        world.env.insert(format!("BAD_{i}_URI"), value.clone());
    }
    let (code, out, err) = run(&world.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let lines = rows(&err);
    for (i, (_, text)) in refused.iter().enumerate() {
        let start = format!("pg SKIPPED bad{i} BAD_{i}_URI");
        match text {
            Some(text) => has(&lines, &format!("{start}{text}")),
            None => begins(&lines, &start),
        }
    }
    let log = std::fs::read_to_string(world.state("logs/audit.log")).expect("the log");
    not_in(&[out, err, log], &["u-7f3a", "p4ss", "7f3a", "evil", URI_HOST, DB]);
}

// ---------- a reconnect reads the string again ----------

const MOVED: &str = "now connects to another server";

async fn reconnect(world: &World, name: &str) -> (Asked, Vec<String>) {
    let socket = ksp_base::paths::control_socket_path(&world.env).expect("a socket");
    crate::session::control_up(&socket).await;
    let said = Mutex::new(Vec::new());
    let end = ksp_wire::control::ask_control(&socket, name, |message| {
        if let Message::Line(text) | Message::Error(text) = message {
            said.lock().expect("a lock").push(text);
        }
        true
    })
    .await;
    (end, said.into_inner().expect("a lock"))
}

fn moved(said: &[String]) -> Vec<&String> {
    said.iter().filter(|line| line.contains(MOVED)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_reads_the_string_again_and_says_another_server_once() {
    let folder = fake::Folder::new();
    let file = folder.at("value");
    std::fs::write(&file, uri("postgres")).expect("written");
    let secret = folder.script("secret", "#!/bin/sh\ncat \"$1\"\n");
    let my_file = folder.at("my-value");
    std::fs::write(&my_file, uri("mysql")).expect("written");
    let (mut world, _) = sql_world(&json!({
        "secrets": { "SHOP_DB_URI": { "command": [secret, file] }, "CRM_DB_URI": { "command": [secret, my_file] } },
        "targets": { "mysql": [{ "name": "crm", "uriEnv": "CRM_DB_URI", "allow": ["regex(.*)"] }], "postgres": [
            { "name": "orders", "uriEnv": "SHOP_DB_URI", "allow": ["regex(.*)"] },
            { "name": "plain", "host": "db1.example.test", "database": "shop", "user": "agent_ro",
              "passwordEnv": "PLAIN_DB_PASSWORD", "allow": ["regex(.*)"] },
        ] },
    }));
    set(&mut world, &[("PLAIN_DB_PASSWORD", "pw-plain-long-enough-7f3a")]);
    let env = world.env.clone();
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let host_of = async || {
        let answer = ask(&env, "postgres_query", "orders", "select 1").await.1;
        (
            after(&answer, "--host").to_owned(),
            after(&answer, "--username").to_owned(),
        )
    };
    let put = |value: &str| std::fs::write(&file, value).expect("written");
    assert_eq!(host_of().await, (URI_HOST.to_owned(), USER.to_owned()));
    let (end, said) = reconnect(&world, "orders").await;
    assert!(end == Asked::End(true) && moved(&said).is_empty(), "{said:?}");
    // A reconnect that fails with another server, then one with the first string: the last one used is the first.
    put("postgres://other_7f3a:pw-other-7f3a@failed-7f3a.example.test/");
    assert_eq!(reconnect(&world, "orders").await.0, Asked::End(false));
    put(&uri("postgres"));
    let (end, said) = reconnect(&world, "orders").await;
    assert!(end == Asked::End(true) && moved(&said).is_empty(), "{said:?}");
    assert!(!running.err.text().contains(MOVED));
    let other = "other-7f3a.example.test";
    put(&format!("postgres://other_7f3a:pw-other-7f3a@{other}/{DB}"));
    let (end, said) = reconnect(&world, "orders").await;
    assert_eq!(end, Asked::End(true));
    assert_eq!(moved(&said), [&format!("pg orders WARN {MOVED} (SHOP_DB_URI changed)")]);
    assert_eq!(host_of().await, (other.to_owned(), "other_7f3a".to_owned()));
    let (end, said) = reconnect(&world, "plain").await;
    assert!(end == Asked::End(true) && moved(&said).is_empty(), "{said:?}");
    until("the line", || running.err.text().contains(MOVED)).await;
    // A mysql target says it in its own row.
    let my_other = "my-other-7f3a.example.test";
    std::fs::write(&my_file, format!("mysql://other_7f3a:pw-other-7f3a@{my_other}/{DB}")).expect("written");
    let (end, said) = reconnect(&world, "crm").await;
    assert_eq!(end, Asked::End(true));
    assert_eq!(moved(&said), [&format!("my crm WARN {MOVED} (CRM_DB_URI changed)")]);
    until("its line", || running.err.text().matches(MOVED).count() == 2).await;
    let own = own_texts(&world, &running);
    let lines = rows(&running.err.text());
    let shown: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("pg ") && line.contains(MOVED))
        .collect();
    assert_eq!(shown, [&format!("pg orders WARN {MOVED} (SHOP_DB_URI changed)")]);
    has(&lines, &format!("my crm WARN {MOVED} (CRM_DB_URI changed)"));
    stop(running).await;
    let warned: Vec<String> = logged(&world, "target_warn")
        .into_iter()
        .filter(|line| line.contains(MOVED))
        .collect();
    assert_eq!(
        warned,
        [
            format!("orders {MOVED} (SHOP_DB_URI changed)"),
            format!("crm {MOVED} (CRM_DB_URI changed)")
        ]
    );
    let mut pieces = PIECES.to_vec();
    pieces.extend([
        other,
        my_other,
        "other_7f3a",
        "pw-other-7f3a",
        "failed-7f3a",
        "pw-plain-long-enough-7f3a",
    ]);
    not_in(&own, &pieces);
}

// Connects to the listener of a target's tunnel while a slow call holds it, until ssh was asked for the address.
async fn stream_to(world: &World, env: &Env, target: &str, address: &str, tool: &'static str) -> String {
    let report = ask(env, tool, target, "select 1").await.1;
    let port = match words(&report).iter().find_map(|word| word.strip_prefix("--port=")) {
        Some(port) => port.to_owned(),
        None => after(&report, "--port").to_owned(),
    };
    let port: u16 = port.parse().expect("a port");
    let (asked, name) = (env.clone(), target.to_owned());
    let slow = tokio::spawn(async move {
        let input = json!({ "target": name, "query": "select slow", "timeout_seconds": 2 });
        call(&asked, tool, input).await
    });
    let wanted = format!("-W|{address}|");
    let sockets = Mutex::new(Vec::new());
    until(&wanted, || {
        sockets
            .lock()
            .expect("a lock")
            .push(std::net::TcpStream::connect(("127.0.0.1", port)));
        std::thread::sleep(std::time::Duration::from_millis(20));
        world.folder.read("ssh.log").contains(&wanted)
    })
    .await;
    drop(sockets);
    slow.await.expect("answered");
    report
}

#[tokio::test(flavor = "multi_thread")]
async fn a_string_behind_a_tunnel_goes_to_its_server_and_follows_it_at_a_reconnect() {
    let folder = fake::Folder::new();
    let file = folder.at("value");
    std::fs::write(&file, format!("postgres://u_moving:pw-moving-7f3a@{URI_HOST}/{DB}")).expect("written");
    let secret = folder.script("secret", "#!/bin/sh\ncat \"$1\"\n");
    let route = json!({ "host": "bastion1" });
    let one = |name: &str, variable: &str| json!({ "name": name, "uriEnv": variable, "allow": ["regex(.*)"], "tunnel": route });
    let (mut world, _) = sql_world(&json!({
        "secrets": { "MOVING_DB_URI": { "command": [secret, file] } },
        "targets": {
            "postgres": [one("far", "SHOP_DB_URI"), one("broken", "BROKEN_DB_URI"), one("moving", "MOVING_DB_URI")],
            "mysql": [one("strict", "STRICT_DB_URI"), one("local", "LOCAL_DB_URI")],
        },
    }));
    set(
        &mut world,
        &[
            ("SHOP_DB_URI", &uri("postgres")),
            (
                "BROKEN_DB_URI",
                &format!("postgres://u-7f3a:p4ss-7f3a@{URI_HOST},evil-7f3a.example.test/{DB}"),
            ),
            (
                "STRICT_DB_URI",
                &format!("mysql://u-7f3a:p4ss-7f3a@{URI_HOST}/{DB}?ssl-mode=VERIFY_IDENTITY"),
            ),
            ("LOCAL_DB_URI", &format!("mysql://{USER}:{ENCODED}@localhost:3307/{DB}")),
            ("KSPROXY_FAKE_STREAM", "exit 0"),
            ("KSPROXY_HEALTH_MS", "600000"),
        ],
    );
    let env = world.env.clone();
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    begins(&lines, "pg OPENING far");
    let opening = logged(&world, "target_opening");
    let far = "far connection string from SHOP_DB_URI, read-only, TLS prefer, through bastion1".to_owned();
    assert!(opening.contains(&far), "{opening:?}");
    has(
        &lines,
        "pg SKIPPED broken BROKEN_DB_URI names several servers; ksproxy connects to one",
    );
    has(
        &lines,
        "my SKIPPED strict STRICT_DB_URI asks for TLS; a checked certificate is not possible through a tunnel; name \
         \"tls\": \"require\" or \"prefer\" to accept less",
    );
    let report = stream_to(&world, &env, "far", &format!("{URI_HOST}:59871"), "postgres_query").await;
    assert_eq!(after(&report, "--host"), URI_HOST);
    assert_ne!(after(&report, "--port"), "59871");
    assert_eq!(var(&report, "PGHOSTADDR"), Some("127.0.0.1"));
    let local = stream_to(&world, &env, "local", "localhost:3307", "mysql_query").await;
    let got = words(&local);
    for wanted in [
        "--host=127.0.0.1".to_owned(),
        "--protocol=TCP".to_owned(),
        format!("--user={USER}"),
    ] {
        assert!(got.contains(&wanted.as_str()), "{local}");
    }
    stream_to(&world, &env, "moving", &format!("{URI_HOST}:5432"), "postgres_query").await;
    std::fs::write(
        &file,
        format!("postgres://other_7f3a:pw-other-7f3a@other-7f3a.example.test:6544/{DB}"),
    )
    .expect("written");
    let (end, said) = reconnect(&world, "moving").await;
    assert_eq!(end, Asked::End(true), "{said:?}");
    assert_eq!(
        moved(&said),
        [&format!("pg moving WARN {MOVED} (MOVING_DB_URI changed)")]
    );
    let report = stream_to(&world, &env, "moving", "other-7f3a.example.test:6544", "postgres_query").await;
    assert_eq!(after(&report, "--host"), "other-7f3a.example.test");
    let own = own_texts(&world, &running);
    stop(running).await;
    let mut pieces = PIECES.to_vec();
    pieces.extend([
        "u-7f3a",
        "p4ss",
        "evil",
        "other-7f3a",
        "other_7f3a",
        "pw-other-7f3a",
        "6544",
        "u_moving",
        "pw-moving-7f3a",
    ]);
    not_in(&own, &pieces);
}

// ---------- a user from a variable ----------

const NAME_TEXT: &str = "must be 1 to 63 letters, digits, \"_\", \"-\" and \".\", not starting with \"-\"";

fn orders(extra: &Value) -> Value {
    let mut target = json!({ "name": "orders", "host": "db.internal", "port": 5433, "database": "shop",
        "userEnv": "SHOP_DB_USER", "passwordEnv": "SHOP_DB_PASSWORD", "allow": ["regex(.*)"] });
    for (key, value) in extra.as_object().into_iter().flatten() {
        target[key] = value.clone();
    }
    target
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_from_a_variable_reaches_the_client_and_never_the_records() {
    let (user, password) = ("agent-from-variable", "pw-S3CR3T-51ab09-unmistakable");
    let (mut world, _) = sql_world(&json!({ "targets": {
        "postgres": [orders(&json!({}))],
        "mysql": [{ "name": "crm", "host": "db.internal", "database": "crm", "userEnv": "CRM_DB_USER",
            "passwordEnv": "CRM_DB_PASSWORD", "allow": ["regex(.*)"] }],
    } }));
    let names = ["SHOP_DB_USER", "SHOP_DB_PASSWORD", "CRM_DB_USER", "CRM_DB_PASSWORD"];
    set(
        &mut world,
        &[
            (names[0], user),
            (names[1], password),
            (names[2], user),
            (names[3], password),
        ],
    );
    let env = without(&world.env, &names);
    let running = run(&world.env, all(), |host| host.limits.opening_ms = 600_000);
    ready(&running).await;
    assert_eq!(
        logged(&world, "target_opening"),
        [
            "orders user from SHOP_DB_USER at db.internal:5433/shop, read-only, TLS prefer",
            "crm user from CRM_DB_USER at db.internal:3306/crm, read-only, TLS prefer",
        ]
    );
    let err = running.err.text();
    has(&rows(&err), "pg UP orders 1 rule");
    has(&rows(&err), "my UP crm 1 rule");
    assert!(!err.contains("db.internal"), "{err}");
    let (is_error, answer) = ask(&env, "postgres_query", "orders", "select 1").await;
    assert!(!is_error, "{answer}");
    assert_eq!(after(&answer, "--username"), user);
    assert_eq!(var(&answer, "PGPASSWORD"), Some("[hidden]"));
    assert_eq!(
        [var(&answer, "SHOP_DB_USER"), var(&answer, "CRM_DB_USER")],
        [None, None]
    );
    let mine = ask(&env, "mysql_query", "crm", "select 1").await.1;
    assert!(words(&mine).contains(&format!("--user={user}").as_str()), "{mine}");
    let session = world.session().expect("a session");
    let recorded = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .find(|t| t["name"] == "orders")
        .expect("orders");
    assert_eq!(
        [&recorded["user"], &recorded["userEnv"]],
        [&Value::Null, &json!("SHOP_DB_USER")]
    );
    let own = own_texts(&world, &running);
    stop(running).await;
    not_in(&own, &[user, password]);
    assert!(!answer.contains(password));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_that_is_part_of_words_stays_visible_and_a_password_equal_to_it_stays_hidden() {
    let (mut world, _) = sql_world(&json!({ "targets": { "postgres": [
        orders(&json!({ "database": "shop_orders" })),
        orders(&json!({ "name": "same", "userEnv": "SAME_USER", "passwordEnv": "SAME_PASSWORD" })),
    ] } }));
    let names = ["SHOP_DB_USER", "SHOP_DB_PASSWORD", "SAME_USER", "SAME_PASSWORD"];
    set(
        &mut world,
        &[
            (names[0], "shop"),
            (names[1], "pw-S3CR3T-71c3aa-unmistakable"),
            (names[2], "same-made-up-value"),
            (names[3], "same-made-up-value"),
        ],
    );
    let env = without(&world.env, &names);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let shown = ask(&env, "postgres_query", "orders", "select 1").await.1;
    assert!(!shown.contains("[hidden]_orders"), "{shown}");
    assert_eq!(
        [after(&shown, "--dbname"), after(&shown, "--username")],
        ["shop_orders", "shop"]
    );
    assert_eq!(var(&shown, "PGPASSWORD"), Some("[hidden]"));
    let same = ask(&env, "postgres_query", "same", "select 1").await.1;
    assert!(!same.contains("same-made-up-value"), "{same}");
    assert_eq!(after(&same, "--username"), "[hidden]");
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_from_a_command_reaches_the_client_and_never_the_records() {
    let folder = fake::Folder::new();
    let file = folder.at("value");
    std::fs::write(&file, "agent-from-command\n").expect("written");
    let secret = folder.script("secret", "#!/bin/sh\ncat \"$1\"\n");
    let (mut world, _) = sql_world(&json!({
        "secrets": { "CMD_DB_USER": { "command": [secret, file] } },
        "targets": { "postgres": [orders(&json!({ "name": "cmd", "userEnv": "CMD_DB_USER" }))] },
    }));
    set(&mut world, &[("SHOP_DB_PASSWORD", "pw-S3CR3T-0d94f2-unmistakable")]);
    let env = world.env.clone();
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    has(&rows(&running.err.text()), "pg UP cmd 1 rule");
    let answer = ask(&env, "postgres_query", "cmd", "select 1").await.1;
    assert_eq!(after(&answer, "--username"), "agent-from-command");
    let own = own_texts(&world, &running);
    stop(running).await;
    not_in(&own, &["agent-from-command"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_with_a_space_or_a_leading_dash_skips_the_target() {
    let (mut world, _) = sql_world(&json!({ "targets": { "postgres": [
        orders(&json!({ "name": "spaced" })),
        orders(&json!({ "name": "dashed", "userEnv": "DASH_DB_USER" })),
    ] } }));
    set(
        &mut world,
        &[
            ("SHOP_DB_USER", "agent ro-made-up"),
            ("DASH_DB_USER", "-agent-made-up"),
            ("SHOP_DB_PASSWORD", "pw-S3CR3T-0d94f2-unmistakable"),
        ],
    );
    let options: StartOptions = all();
    let (code, out, err) = run(&world.env, options, |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let lines = rows(&err);
    has(&lines, &format!("pg SKIPPED spaced SHOP_DB_USER: user: {NAME_TEXT}"));
    has(&lines, &format!("pg SKIPPED dashed DASH_DB_USER: user: {NAME_TEXT}"));
    let log = std::fs::read_to_string(world.state("logs/audit.log")).expect("the log");
    not_in(&[out, err, log], &["agent ro-made-up", "-agent-made-up"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_strings_and_user_variables_is_that_of_node() {
    let side = || {
        let good = uri("postgres");
        let refused = [
            format!("{good}?host=evil-7f3a.example.test"),
            format!("{good}?sslmode=require"),
            format!("{good}?sslmode=bogus"),
            format!("{good}?channel_binding=sometimes"),
            format!("postgres://u@{URI_HOST}/{DB}"),
            format!("mysql://u:p@{URI_HOST}/{DB}"),
            format!("host=evil-7f3a.example.test dbname={DB}"),
            format!("postgres://u:p@{URI_HOST}/{DB}/more"),
            format!("postgres://u:p@[2001:db8::7f3a]/{DB}"),
        ];
        let mut targets: Vec<Value> = (0..refused.len())
            .map(|i| json!({ "name": format!("bad{i}"), "uriEnv": format!("BAD_{i}_URI"), "allow": [] }))
            .collect();
        targets.push(json!({ "name": "whole", "uriEnv": "SHOP_DB_URI", "allow": ["select ..."] }));
        targets.push(orders(&json!({})));
        targets.push(orders(&json!({ "name": "dashed", "userEnv": "DASH_DB_USER" })));
        let (mut world, _) = sql_world(&json!({ "targets": {
            "postgres": targets,
            "mysql": [{ "name": "crm", "uriEnv": "CRM_DB_URI", "allow": ["regex(.*)"] }],
        } }));
        for (i, value) in refused.iter().enumerate() {
            world.env.insert(format!("BAD_{i}_URI"), value.clone());
        }
        set(
            &mut world,
            &[
                ("SHOP_DB_URI", &format!("{good}?schema=public")),
                ("CRM_DB_URI", &format!("{}?charset=utf8mb4", uri("mysql"))),
                ("SHOP_DB_USER", "agent-from-variable"),
                ("SHOP_DB_PASSWORD", "pw-S3CR3T-51ab09-unmistakable"),
                ("DASH_DB_USER", "-agent"),
            ],
        );
        world
    };
    let (ours, theirs) = (side(), side());
    let call = |kind: &'static str, name: &str| Call {
        kind,
        name: name.to_owned(),
        input: json!({ "query": "select fail" }),
    };
    let script = Script {
        format: None,
        calls: vec![
            call("postgres", "whole"),
            call("postgres", "orders"),
            call("mysql", "crm"),
        ],
        reconnects: ["whole", "crm", "bad0"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours, &theirs, &script).await;
}
