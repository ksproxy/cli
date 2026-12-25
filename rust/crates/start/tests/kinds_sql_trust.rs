//! The starts of test/trust-sql.test.js: the bundle of the extra CAs is written before the targets open, used only for
//! verify without a caFile, one in the session folder of each project, and gone when start stops.
//!
//! The extra CAs of a process are set once, so each case runs in a process of its own: this program again.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
#[path = "support/sql.rs"]
mod sql;
mod support;
#[path = "support/term.rs"]
mod term;

use std::os::unix::fs::PermissionsExt;

use kinds::{all, call, rows};
use ksp_base::trust::CaFile;
use ksp_base::{Env, js, paths};
use serde_json::{Value, json};
use session::{World, run};
use sql::{MY_VAR, PG_VAR, my, pg, sql_world, var, words};
use term::{Shape, launch_many, project};

const CASE: &str = "KSP_TRUST_SQL_CASE";
const BUNDLE: &str = "extra-ca-bundle.pem";

/// Whether this process is the one of the case `name`. When it is not, it runs that process and fails as it fails.
fn in_child(name: &str) -> bool {
    in_child_with(name, &[])
}

/// As `in_child`, with these variables in the process of the case.
fn in_child_with(name: &str, more: &[(&str, &str)]) -> bool {
    if std::env::var(CASE).is_ok_and(|case| case == name) {
        return true;
    }
    let mut env: Env = std::env::vars().collect();
    env.insert(CASE.into(), name.into());
    env.remove("NODE_EXTRA_CA_CERTS");
    env.extend(more.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())));
    let exe = std::env::current_exe().expect("this program");
    let mut command = ksp_base::exec::command(exe.to_str().expect("UTF-8"), &env);
    command.args(["--exact", name, "--nocapture"]);
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = ksp_base::started::spawn_alone(|| command.spawn()).expect("the case");
    let ran = child.wait_with_output().expect("its end");
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success() && out.contains("1 passed"), "{out}\n{err}");
    false
}

fn pem() -> String {
    made_up("proxy")
}

fn made_up(name: &str) -> String {
    let cas = js::parse(include_str!("kinds2_data/cas.json")).expect("JSON");
    format!("{}\n", js::to_text(&cas[name]).trim_ascii_end())
}

// A CA file in the folder of the world.
fn ca_of(world: &World) -> CaFile {
    let file = world.folder.at("proxy-root.pem");
    std::fs::write(&file, pem()).expect("a CA file");
    CaFile {
        written: file.clone(),
        path: file,
    }
}

// In front of each client, a program that notes the CA file it is given, with its mode and a sum of its text as they
// are while the client runs.
fn recorded(world: &mut World) -> String {
    let log = world.folder.at("seen.log");
    for name in ["psql", "mysql"] {
        let real = world.folder.at(&format!("bin/{name}"));
        std::fs::create_dir_all(world.folder.at("real")).expect("a folder");
        let moved = world.folder.at(&format!("real/{name}"));
        std::fs::rename(&real, &moved).expect("moved");
        let script = format!(
            r#"#!/bin/sh
file=$PGSSLROOTCERT
for word; do case $word in --ssl-ca=*) file=${{word#--ssl-ca=}} ;; esac; done
if [ -n "$file" ] && [ "$file" != system ]; then
  printf '%s %s %s\n' "$file" "$(ls -l "$file" | cut -c1-10)" "$(cksum < "$file" | tr ' ' -)" >> '{log}'
fi
exec '{moved}' "$@"
"#
        );
        world.folder.script(&format!("bin/{name}"), &script);
    }
    log
}

fn seen(world: &World) -> Vec<Vec<String>> {
    let text = world.folder.read("seen.log");
    let words = |line: &str| line.split(' ').map(str::to_owned).collect();
    text.lines().map(words).collect()
}

// The environment of an agent: without the passwords.
fn agent_env(env: &Env) -> Env {
    let mut env = env.clone();
    env.remove(PG_VAR);
    env.remove(MY_VAR);
    env
}

async fn ask(env: &Env, tool: &str, target: &str) -> String {
    let (failed, text) = call(env, tool, json!({ "target": target, "query": "select 1" })).await;
    assert!(!failed, "{target}: {text}");
    text
}

// The messages of the target_opening entries of a target in the audit log, in order.
fn openings(world: &World, target: &str) -> Vec<String> {
    let log = std::fs::read_to_string(world.state("logs/audit.log")).expect("the log");
    log.lines()
        .filter_map(|line| js::parse(line).ok())
        .filter(|entry| entry["event"] == "target_opening" && entry["target"] == target)
        .map(|entry| js::to_text(&entry["message"]))
        .collect()
}

fn opening(host: &str, port: u16, database: &str, tls: &str) -> String {
    format!("agent_ro@{host}:{port}/{database}, read-only, {tls}")
}

// What the client of each target got: its arguments, and its variables about the server and TLS.
async fn calls_of(env: &Env, oldpq: bool) -> Vec<(&'static str, Vec<String>)> {
    let mut got = Vec::new();
    for (tool, name) in [
        ("postgres_query", "bundled"),
        ("postgres_query", "oldpq"),
        ("postgres_query", "req"),
        ("postgres_query", "pref"),
        ("postgres_query", "own"),
        ("mysql_query", "myver"),
        ("mysql_query", "myreq"),
        ("mysql_query", "myown"),
    ] {
        if name == "oldpq" && !oldpq {
            continue;
        }
        let answer = ask(env, tool, name).await;
        let lines = answer.lines().filter(|line| {
            ["ARG ", "ENV PG", "ENV MYSQL_PWD"]
                .iter()
                .any(|start| line.starts_with(start))
        });
        got.push((name, lines.map(str::to_owned).collect()));
    }
    got
}

fn root_in(answer: &str) -> Option<String> {
    var(answer, "PGSSLROOTCERT").map(str::to_owned)
}

fn ssl_ca(answer: &str) -> Vec<String> {
    let words = words(answer);
    let found = words.iter().filter_map(|word| word.strip_prefix("--ssl-ca="));
    found.map(str::to_owned).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn start_writes_the_bundle_before_the_targets_open_and_removes_it_when_it_stops() {
    const NAME: &str = "start_writes_the_bundle_before_the_targets_open_and_removes_it_when_it_stops";
    // The CAs that the process trusts before, those of NODE_EXTRA_CA_CERTS, and the store of the system, which holds
    // one of its own and that first one again.
    let cas = std::env::temp_dir().join(format!("ksp-trust-sql-cas-{}", tmp_names::tag()));
    let [before, store] = ["before.pem", "store.pem"].map(|file| cas.join(file).to_str().expect("UTF-8").to_owned());
    if std::env::var(CASE).is_err() {
        std::fs::create_dir_all(&cas).expect("a folder");
        std::fs::write(&before, made_up("shared")).expect("written");
        std::fs::write(&store, made_up("home") + &made_up("shared")).expect("written");
    }
    let more = [
        ("NODE_EXTRA_CA_CERTS", before.as_str()),
        ("SSL_CERT_FILE", store.as_str()),
        ("SSL_CERT_DIR", ""),
    ];
    if !in_child_with(NAME, &more) {
        std::fs::remove_dir_all(&cas).ok();
        return;
    }
    let own_ca = |world: &World| world.folder.at("db-ca.pem");
    let (mut world, _) = sql_world(&json!({ "targets": {} }));
    std::fs::write(own_ca(&world), "a made-up CA\n").expect("written");
    kinds::inventory(
        &world,
        &json!({ "targets": {
            "postgres": [
                pg(&json!({ "name": "bundled", "tls": "verify" })),
                pg(&json!({ "name": "oldpq", "host": "old-libpq.example.com", "tls": "verify" })),
                pg(&json!({ "name": "req", "tls": "require" })),
                pg(&json!({ "name": "pref" })),
                pg(&json!({ "name": "own", "caFile": own_ca(&world) })),
            ],
            "mysql": [
                my(&json!({ "name": "myver", "tls": "verify" })),
                my(&json!({ "name": "myreq", "tls": "require" })),
                my(&json!({ "name": "myown", "caFile": own_ca(&world) })),
            ],
        } }),
    );
    recorded(&mut world);
    let flag = ca_of(&world);
    let bundle = world.state(&format!("session/{BUNDLE}"));
    let running = run(&world.env, all(), |host| host.extra_ca_files = vec![flag]);
    kinds::ready(&running).await;
    let text = std::fs::read_to_string(&bundle).expect("the bundle");
    let mode = std::fs::metadata(&bundle).expect("there").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    // The CAs of before, then the system's own one, then the extra one, each once.
    assert_eq!(text, made_up("shared") + &made_up("home") + &pem());
    // The TLS check of each target that uses it ran with the file in place, already whole.
    let checks: Vec<Vec<String>> = seen(&world).into_iter().filter(|line| line[0] == bundle).collect();
    let sum = ksp_base::exec::run_sync(
        "/bin/sh",
        &["-c", &format!("cksum < '{bundle}' | tr ' ' -")],
        &world.env,
        std::time::Duration::from_secs(20),
    )
    .expect("the sum");
    let sum = String::from_utf8_lossy(&sum.1).trim_ascii_end().to_owned();
    assert_eq!(checks.len(), 3, "bundled, oldpq and myver: {checks:?}");
    for line in &checks {
        assert_eq!((line[1].as_str(), line[2].as_str()), ("-rw-------", sum.as_str()));
    }
    let err = running.err.text();
    assert!(!err.contains("SKIPPED"), "{err}");
    let opened = rows(&err);
    assert!(opened.iter().any(|row| row.starts_with("pg UP oldpq ")), "{err}");
    let pg_line = |host: &str, tls: &str| opening(host, 5433, "shop", tls);
    let my_line = |tls: &str| opening("db.internal", 3306, "crm", tls);
    for (name, line) in [
        ("bundled", pg_line("db.internal", "TLS verify with the extra CAs")),
        (
            "oldpq",
            pg_line("old-libpq.example.com", "TLS verify with the extra CAs"),
        ),
        ("req", pg_line("db.internal", "TLS require")),
        ("pref", pg_line("db.internal", "TLS prefer")),
        ("own", pg_line("db.internal", "TLS verify with caFile")),
        ("myver", my_line("TLS verify with the extra CAs")),
        ("myreq", my_line("TLS require")),
        ("myown", my_line("TLS verify with caFile")),
    ] {
        assert_eq!(openings(&world, name), [line], "{name}");
    }

    let env = agent_env(&world.env);
    let shown = bundle.replace(&world.state(""), "<ksproxy>/");
    let shown = shown.replace("<ksproxy>//", "<ksproxy>/");
    let bundled = ask(&env, "postgres_query", "bundled").await;
    assert_eq!(root_in(&bundled).as_deref(), Some(shown.as_str()));
    assert_eq!(
        root_in(&ask(&env, "postgres_query", "oldpq").await),
        Some(shown.clone())
    );
    assert_eq!(root_in(&ask(&env, "postgres_query", "own").await), Some(own_ca(&world)));
    assert_eq!(root_in(&ask(&env, "postgres_query", "req").await), None);
    assert_eq!(root_in(&ask(&env, "postgres_query", "pref").await), None);
    assert_eq!(ssl_ca(&ask(&env, "mysql_query", "myver").await), [shown]);
    assert_eq!(ssl_ca(&ask(&env, "mysql_query", "myown").await), [own_ca(&world)]);
    assert!(ssl_ca(&ask(&env, "mysql_query", "myreq").await).is_empty());
    for file in ["session.json", "AGENT.md"] {
        let text = std::fs::read_to_string(world.state(&format!("session/{file}"))).expect(file);
        assert!(!text.contains(BUNDLE), "{file}");
    }
    let calls = calls_of(&env, true).await;
    kinds::stop(running).await;
    assert!(!std::path::Path::new(&bundle).exists(), "gone after the stop");

    // The same targets without any extra CA: no bundle, and a libpq older than 16 is not enough.
    let plain = run(&world.env, all(), |_| {});
    kinds::ready(&plain).await;
    assert!(!std::path::Path::new(&bundle).exists());
    let err = plain.err.text();
    let old_psql = "this psql cannot use the system's CAs";
    assert!(
        rows(&err)
            .iter()
            .any(|row| row.starts_with("pg SKIPPED oldpq ") && row.ends_with(old_psql)),
        "{err}"
    );
    for (name, line) in [
        ("bundled", pg_line("db.internal", "TLS verify")),
        ("myver", my_line("TLS verify")),
    ] {
        assert_eq!(openings(&world, name).last(), Some(&line), "{name}");
    }
    // Every target that did not use the bundle gets exactly what it got; the two that did differ in the CA alone.
    let before = calls_of(&env, false).await;
    let shown = bundle
        .replace(&world.state(""), "<ksproxy>/")
        .replace("<ksproxy>//", "<ksproxy>/");
    let wanted: Vec<(&str, Vec<String>)> = calls
        .into_iter()
        .filter(|(name, _)| *name != "oldpq")
        .map(|(name, lines)| {
            let lines = lines.into_iter().filter_map(|line| match name {
                "bundled" if line.starts_with("ENV PGSSLROOTCERT=") => Some("ENV PGSSLROOTCERT=system".to_owned()),
                "myver" if line == format!("ARG --ssl-ca={shown}") => None,
                _ => Some(line),
            });
            (name, lines.collect())
        })
        .collect();
    assert_eq!(before, wanted);
    assert!(before.iter().all(|(_, lines)| !lines.is_empty()), "{before:?}");
    let (failed, text) = call(
        &env,
        "postgres_query",
        json!({ "target": "oldpq", "query": "select 1" }),
    )
    .await;
    assert!(failed);
    assert_eq!(
        text,
        "unknown postgres target \"oldpq\". Open targets: bundled, req, pref, own"
    );
    kinds::stop(plain).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_ends_before_ready_removes_the_bundle_too() {
    if !in_child("a_start_that_ends_before_ready_removes_the_bundle_too") {
        return;
    }
    let (mut world, _) = sql_world(&json!({ "targets": {
        "postgres": [pg(&json!({ "name": "badcert", "host": "bad-cert.example.com", "tls": "verify" }))],
    } }));
    recorded(&mut world);
    let flag = ca_of(&world);
    let bundle = world.state(&format!("session/{BUNDLE}"));
    let running = run(&world.env, all(), |host| host.extra_ca_files = vec![flag]);
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let shown = rows(&err);
    let way = shown
        .iter()
        .position(|row| row.contains("badcert the certificate was checked") && row.contains(", the extra CAs and "));
    let skipped = shown.iter().position(|row| {
        row.starts_with("pg SKIPPED badcert ") && row.ends_with("the server's TLS certificate did not verify")
    });
    assert!(way.is_some() && way < skipped, "{err}");
    assert!(err.contains("nothing could be opened\n"), "{err}");
    let seen = seen(&world);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(
        (seen[0][0].as_str(), seen[0][1].as_str()),
        (bundle.as_str(), "-rw-------")
    );
    assert!(!std::path::Path::new(&bundle).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn start_of_several_projects_writes_one_bundle_for_each_and_removes_each() {
    if !in_child("start_of_several_projects_writes_one_bundle_for_each_and_removes_each") {
        return;
    }
    let (world, _) = sql_world(&json!({ "targets": {} }));
    let flag = ca_of(&world);
    for (name, cas) in [("shop", Some(&flag.path)), ("ops", None)] {
        let mut inventory = json!({ "targets": { "postgres": [
            pg(&json!({ "name": "db", "tls": "verify" })),
            pg(&json!({ "name": "loose" })),
        ] } });
        if let Some(file) = cas {
            inventory["extraCaFiles"] = Value::from(vec![file.clone()]);
        }
        project(&world, name, &inventory);
    }
    let mut env = world.env.clone();
    env.remove("KSPROXY_PROJECT");
    let projects = [Some("shop"), Some("ops")];
    let started = launch_many(&env, &projects, false, all(), Shape::default(), |_, _| {});
    started
        .until("both sessions", |term| {
            let out = term.out.text();
            ["shop", "ops"]
                .iter()
                .all(|name| out.contains(&format!("[{name}] Leave this running")))
        })
        .await;
    let mut bundles = Vec::new();
    for name in ["shop", "ops"] {
        let own = paths::with_project(&env, Some(name));
        let dir = paths::session_dir(&own).expect("the folder");
        let bundle = format!("{dir}/{BUNDLE}");
        let text = std::fs::read_to_string(&bundle).expect(name);
        assert!(text.contains(pem().trim_ascii_end()), "{name}");
        let mode = std::fs::metadata(&bundle).expect("there").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{name}");
        let agent = agent_env(&own);
        let root = root_in(&ask(&agent, "postgres_query", "db").await).expect("a CA file");
        assert!(root.ends_with(&format!("p/{name}/session/{BUNDLE}")), "{name}: {root}");
        assert_eq!(root_in(&ask(&agent, "postgres_query", "loose").await), None, "{name}");
        bundles.push(bundle);
    }
    assert_ne!(bundles[0], bundles[1]);
    assert_eq!(started.stop().await.0, Ok(0));
    assert!(bundles.iter().all(|bundle| !std::path::Path::new(bundle).exists()));
}
