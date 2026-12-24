//! test/start-no-connection.test.js: the screen of `start` shows no host, user or port of a target; the OPENING
//! entries of the audit log keep them. The kinds that open without a server, their clients made up: ssh, with and
//! without a jump, http, postgres, mysql and kafka.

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

use ksp_start::start::StartOptions;
use serde_json::json;
use session::run;
use sql::{MY_VAR, PG_VAR, sql_world};

const MARKERS: [&str; 4] = ["marker-host", "marker-user", "marker-db", "45454"];

#[tokio::test(flavor = "multi_thread")]
async fn no_line_of_the_screen_holds_a_host_a_user_or_a_port() {
    let sql = |name: &str, secret: &str| {
        json!({ "name": name, "host": "marker-host.example.com", "port": 45454, "database": "marker-db",
            "user": "marker-user", "credentials": { "password": { "from": "env", "key": secret } },
            "allow": ["select 1"] })
    };
    let clients = fake::Folder::new();
    clients.script("kafka-topics", "#!/bin/sh\necho topic-a\n");
    let (world, _) = sql_world(&json!({
        "ssh": [
            { "name": "web1", "host": "marker-user@marker-host.example.com", "options": ["Port=45454"],
                "allow": ["uptime"] },
            { "name": "web2", "host": "marker-host.example.com",
                "jumps": ["ssh -p 45454 marker-user@marker-host.example.com"], "allow": [] },
        ],
        "http": [{ "name": "api", "baseUrl": "https://marker-host.example.com:45454/marker-db", "allow": ["GET /x"] }],
        // The second says that it does not hold read-only: a WARN line after UP.
        "postgres": [sql("pg1", PG_VAR), { "name": "pg2", "host": "cratedb.marker-host.example.com", "port": 45454,
            "database": "marker-db", "user": "marker-user",
            "credentials": { "password": { "from": "env", "key": PG_VAR } }, "allow": ["select 1"] }],
        "mysql": [sql("my1", MY_VAR)],
        "kafka": [{ "name": "logs", "bootstrap": "marker-host.example.com:45454", "binDir": clients.path(),
            "allow": ["topics --list"] }],
    }));
    let options = StartOptions {
        all: true,
        verbose: true,
        ..StartOptions::default()
    };
    let running = run(&world.env, options, |_| {});
    running.ready().await;
    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(err.contains("7 targets: ") && !err.contains("SKIPPED"), "{err}");
    assert!(err.contains("does not hold read-only"), "{err}");
    for marker in MARKERS {
        for shown in [&out, &err] {
            assert!(!shown.contains(marker), "{marker}: {shown}");
        }
    }
    let log = world.log();
    for entry in &log {
        let text = ksp_base::js::stringify(entry);
        if entry["event"] != "target_opening" {
            assert!(!MARKERS.iter().any(|marker| text.contains(marker)), "{text}");
        }
    }
    let openings = log.iter().filter(|e| e["event"] == "target_opening");
    let kept: String = openings.map(|e| e["message"].to_string()).collect();
    assert!(MARKERS.iter().all(|marker| kept.contains(marker)), "{kept}");
}
