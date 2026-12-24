//! `open`, `perform` and the doctor check of the kind postgres with a stand-in psql.

use ksp_base::traits::{Kind, Opened};
use ksp_base::{Env, Object};
use ksp_sql::engines::sql_service::{NOT_HELD, SqlService};
use ksp_sql::postgres::{self, Postgres};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "common/client.rs"]
mod client;
#[path = "common/ways.rs"]
mod ways;
use client::{Client, Listening, SOON, dropped, entry, stopped, target};

const VERSION: &str = "version\nPostgreSQL 17.4 on x86_64\n(1 row)\n";

fn setup() -> (Client, SqlService<Postgres>, Env) {
    let client = Client::new("psql", "KSPROXY_PSQL");
    client.put("out", VERSION);
    let secrets = Env::from([("DB_PASSWORD".to_owned(), "pa ss-1".to_owned())]);
    (client, postgres::kind(), secrets)
}

fn after(args: &[String], flag: &str) -> String {
    let at = args.iter().position(|a| a == flag).expect("the flag");
    args[at + 1].clone()
}

#[tokio::test]
async fn open_asks_the_version_once_and_keeps_what_it_learns() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.target, target);
    assert_eq!(opened.extras["program"], Value::from(client.program.clone()));
    assert_eq!(opened.extras["server"], "postgres");
    assert!(opened.notes.is_empty() && !opened.extras.contains_key("caBundle"));
    let runs = client.runs();
    assert_eq!(runs.len(), 1);
    let (args, env) = &runs[0];
    assert_eq!(args.last().map(String::as_str), Some("select version()"));
    assert!(!args.contains(&"FETCH_COUNT=1000".to_owned()));
    assert_eq!(
        (env["PGPASSWORD"].as_str(), env["PGSSLMODE"].as_str()),
        ("pa ss-1", "prefer")
    );
    assert!(!args.iter().any(|a| a.contains("pa ss-1")));
    assert!(!env.contains_key("KSPROXY_STATE_DIR"));
}

#[tokio::test]
async fn open_skips_a_target_whose_tls_fails_and_says_the_way_out() {
    let (client, kind, secrets) = setup();
    client.put(
        "err",
        "psql: error: server does not support SSL, but SSL was required\n",
    );
    client.put("code", "2");
    let strict = target(&kind, entry(json!({"tls": "require"})));
    let failed = kind.open(&strict, client.open_ctx(&secrets)).await.expect_err("no TLS");
    assert_eq!(failed.error, "the server does not offer TLS");
    assert_eq!(client.said.lock().expect("the lines").len(), 1);
    // prefer checks no TLS: the target opens all the same.
    let loose = target(&kind, entry(json!({})));
    let opened = kind.open(&loose, client.open_ctx(&secrets)).await.expect("open");
    assert!(!opened.extras.contains_key("server"));
    // A certificate that does not verify, through a tunnel of a port forward, with the bundle of the extra CAs.
    client.put("err", "certificate verify failed\n");
    let verify = target(&kind, entry(json!({"tls": "verify"})));
    let mut ctx = client.open_ctx(&secrets);
    ctx.tunnel = Some(Arc::new(Listening(Some("db-forward"))));
    ctx.extra_ca_bundle = Some("/nowhere/bundle.pem");
    client.runs();
    let failed = kind.open(&verify, ctx).await.expect_err("a bad certificate");
    assert_eq!(failed.error, "the server's TLS certificate did not verify");
    let said = client
        .said
        .lock()
        .expect("the lines")
        .last()
        .cloned()
        .unwrap_or_default();
    assert!(
        said.contains("the host in \"to\" of portforward db-forward") && said.contains("extra CAs"),
        "{said}"
    );
    let runs = client.runs();
    assert_eq!(runs[0].1["PGSSLROOTCERT"], "/nowhere/bundle.pem");
    assert_eq!(
        (runs[0].1["PGHOSTADDR"].as_str(), after(&runs[0].0, "--port").as_str()),
        ("127.0.0.1", "40001")
    );
}

#[tokio::test]
async fn open_goes_on_without_the_startup_options_of_a_pooler_and_warns_of_a_server_that_writes() {
    let (client, kind, secrets) = setup();
    client.put("refuse-options", "");
    client.put("out", "version\nCrateDB 5.0.0\n(1 row)\n");
    let target = target(&kind, entry(json!({})));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.extras["startupOptions"], false);
    assert_eq!(opened.notes, [NOT_HELD]);
    let runs = client.runs();
    assert_eq!(runs.len(), 2);
    assert!(runs[0].1.contains_key("PGOPTIONS") && !runs[1].1.contains_key("PGOPTIONS"));
    let writes = client::target(&kind, entry(json!({"readOnly": false})));
    let opened = kind.open(&writes, client.open_ctx(&secrets)).await.expect("open");
    assert!(opened.notes.is_empty());
}

#[tokio::test]
async fn open_fails_before_a_run_without_the_program_or_the_ca_file() {
    let (mut client, kind, secrets) = setup();
    let ca = target(&kind, entry(json!({"caFile": "/nowhere/ca.pem"})));
    let failed = kind.open(&ca, client.open_ctx(&secrets)).await.expect_err("no file");
    assert_eq!(failed.error, "caFile /nowhere/ca.pem is not a file that can be read");
    let plain = target(&kind, entry(json!({})));
    client.env.insert("KSPROXY_PSQL".to_owned(), "/nowhere/psql".to_owned());
    let failed = kind
        .open(&plain, client.open_ctx(&secrets))
        .await
        .expect_err("no program");
    assert_eq!(failed.error, "program /nowhere/psql is not an executable file");
    assert!(client.runs().is_empty());
    // A CA file that can be read goes to the client, and the run that cannot start leaves the target open.
    client.env.insert("KSPROXY_PSQL".to_owned(), client.program.clone());
    client.put("ca.pem", "x");
    let file = format!("{}/ca.pem", client.dir);
    let ca = target(&kind, entry(json!({"caFile": file})));
    kind.open(&ca, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(client.runs()[0].1["PGSSLROOTCERT"], file);
    client
        .env
        .insert("KSPROXY_STATE_DIR".to_owned(), format!("{}/out", client.dir));
    let opened = kind.open(&ca, client.open_ctx(&secrets)).await.expect("open");
    assert!(!opened.extras.contains_key("server") && client.runs().is_empty());
}

/// The record of an open target, as the core gives it to `perform`.
async fn open(client: &Client, kind: &SqlService<Postgres>, target: &Object, secrets: &Env) -> (Opened, Object) {
    let opened = kind.open(target, client.open_ctx(secrets)).await.expect("open");
    let mut record = opened.target.clone();
    record.insert("program".to_owned(), opened.extras["program"].clone());
    client.runs();
    (opened, record)
}

#[tokio::test]
async fn perform_gives_the_statement_as_one_argument() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    client.put("out", "id\n1\n");
    client.put("err", "a notice\n");
    let input = Value::from("select  'a  b'; ");
    let decided = kind.decide(&record, &input, &client.env);
    let done = kind
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert_eq!(
        (done.exit_code, done.stdout.as_str(), done.stderr.as_str()),
        (Some(0), "id\n1\n", "a notice\n")
    );
    assert!(!done.timed_out && !done.truncated && !done.own_stderr && done.http_status.is_none());
    let runs = client.runs();
    assert_eq!(runs[0].0.last().map(String::as_str), Some("select  'a  b'; "));
    assert!(runs[0].0.contains(&"FETCH_COUNT=1000".to_owned()));
    assert_eq!(runs[0].1["PGPASSWORD"], "pa ss-1");
    // The output stops at the limit.
    client.put("out", &"x".repeat(4000));
    let done = kind
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert!(done.truncated && done.stdout.len() <= 1024);
}

#[tokio::test]
async fn a_connection_string_fills_the_run_and_never_the_target() {
    let (client, kind, _) = setup();
    let secrets = Env::from([(
        "DB_URL".to_owned(),
        "postgres://u1:p4ss-word@db9.example.com:6432/shop9".to_owned(),
    )]);
    let target = target(
        &kind,
        entry(json!({"uriEnv": "DB_URL", "host": null, "user": null, "database": null, "passwordEnv": null})),
    );
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    assert_eq!(opened.target, target);
    assert!(record["host"].is_null());
    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    kind.perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    let runs = client.runs();
    assert_eq!(after(&runs[0].0, "--host"), "db9.example.com");
    assert_eq!(after(&runs[0].0, "--username"), "u1");
    assert_eq!(runs[0].1["PGPASSWORD"], "p4ss-word");
    let gone = Env::new();
    let failed = kind
        .perform(&record, &decided, client.call_ctx(&gone, &input, &opened))
        .await;
    assert_eq!(
        failed.err().as_deref(),
        Some(ksp_sql::engines::sql_connection::NO_CONNECTION)
    );
    let failed = kind.open(&target, client.open_ctx(&gone)).await.expect_err("no string");
    assert!(failed.error.starts_with("DB_URL "), "{}", failed.error);
    assert!(client.runs().is_empty());
}

#[tokio::test]
async fn the_doctor_check_runs_select_1() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let (opened, _) = open(&client, &kind, &target, &secrets).await;
    let check = kind.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!(
        (check.ok, check.detail.as_str(), check.way_out),
        (true, "select 1 answered", None)
    );
    assert_eq!(client.runs()[0].0.last().map(String::as_str), Some("select 1"));
    client.put("err", "psql: error: password authentication failed for user\n");
    client.put("code", "2");
    let check = kind.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!((check.ok, check.detail.as_str()), (false, "authentication failed"));
    // A stopped call says so.
    client.put("sleep", "");
    client.stop_now();
    let check = kind.doctor(client.check_ctx(&secrets, &opened)).await;
    assert!(!check.ok);
}

#[tokio::test]
async fn the_doctor_check_of_a_target_that_open_has_not_seen() {
    let (client, kind, secrets) = setup();
    client.put("refuse-options", "");
    let verify = Opened {
        target: target(&kind, entry(json!({"tls": "verify"}))),
        ..Opened::default()
    };
    let check = kind.doctor(client.check_ctx(&secrets, &verify)).await;
    assert!(check.ok, "{}", check.detail);
    assert_eq!(client.runs().len(), 2);
    client.remove("refuse-options");
    client.put("err", "certificate verify failed\n");
    client.put("code", "2");
    let check = kind.doctor(client.check_ctx(&secrets, &verify)).await;
    assert_eq!(check.detail, "the server's TLS certificate did not verify");
    assert!(check.way_out.is_some());
    let ca = Opened {
        target: target(&kind, entry(json!({"caFile": "/nowhere/ca.pem"}))),
        ..Opened::default()
    };
    let check = kind.doctor(client.check_ctx(&secrets, &ca)).await;
    assert_eq!(check.detail, "caFile /nowhere/ca.pem is not a file that can be read");
    let uri = Opened {
        target: target(
            &kind,
            entry(json!({"uriEnv": "DB_URL", "host": null, "passwordEnv": null, "user": null})),
        ),
        ..Opened::default()
    };
    let check = kind.doctor(client.check_ctx(&Env::new(), &uri)).await;
    assert!(!check.ok && check.detail.starts_with("DB_URL "), "{}", check.detail);
    let mut client = client;
    client.env.insert("KSPROXY_PSQL".to_owned(), "/nowhere/psql".to_owned());
    let check = kind.doctor(client.check_ctx(&secrets, &verify)).await;
    assert_eq!(check.detail, "program /nowhere/psql is not an executable file");
}

#[tokio::test]
async fn the_doctor_check_advises_a_newer_psql_for_questdb() {
    let (client, kind, secrets) = setup();
    client.put("out", "version\nPostgreSQL 12.3 compiled by QuestDB\n(1 row)\n");
    let target = target(&kind, entry(json!({})));
    client.put("out", "version\nPostgreSQL 12.3 QuestDB\n(1 row)\n");
    let (opened, _) = open(&client, &kind, &target, &secrets).await;
    client.put("version", "psql (PostgreSQL) 16.4\n");
    let check = kind.doctor(client.check_ctx(&secrets, &opened)).await;
    assert!(
        check.ok && check.detail.contains("; use psql 17 or later"),
        "{}",
        check.detail
    );
    client.put("version", "psql (PostgreSQL) 17.0\n");
    assert_eq!(
        kind.doctor(client.check_ctx(&secrets, &opened)).await.detail,
        "select 1 answered"
    );
    client.put("version", "something else\n");
    assert_eq!(
        kind.doctor(client.check_ctx(&secrets, &opened)).await.detail,
        "select 1 answered"
    );
}

#[tokio::test]
async fn a_call_that_is_dropped_ends_its_client_and_leaves_no_folder() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    let run = kind.perform(&record, &decided, client.call_ctx(&secrets, &input, &opened));
    assert!(dropped(&client, run).await);
}

#[tokio::test]
async fn perform_keeps_the_time_limit_and_says_so() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    client.put("sleep", "");
    let mut ctx = client.call_ctx(&secrets, &input, &opened);
    ctx.time_limit = Duration::from_millis(300);
    let began = Instant::now();
    let done = kind.perform(&record, &decided, ctx).await.expect("run");
    assert!(done.timed_out, "the time limit is said");
    assert!(began.elapsed() < SOON, "the time limit of the call is the limit");
    assert_eq!(
        client.runs()[0]
            .0
            .iter()
            .filter(|a| a.ends_with("statement_timeout = 150"))
            .count(),
        1
    );
}

#[tokio::test]
async fn perform_ends_at_the_stop() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    let mut ctx = client.call_ctx(&secrets, &input, &opened);
    // A limit that would outlast the hung client, so only the stop can end the run.
    ctx.time_limit = Duration::from_secs(600);
    let (done, soon) = stopped(&client, kind.perform(&record, &decided, ctx)).await;
    assert!(done.is_ok() && soon);
}

#[tokio::test]
async fn perform_says_that_the_output_was_cut_off() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    client.put("hold", "");
    let done = kind
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert!(done.cut_off);
}

#[tokio::test]
async fn perform_uses_what_open_learned_and_the_tunnel() {
    let (client, kind, secrets) = setup();
    client.put("refuse-options", "");
    let target = target(&kind, entry(json!({"tls": "verify"})));
    let tunnel: Arc<dyn ksp_base::traits::Tunnel> = Arc::new(Listening(None));
    let mut ctx = client.open_ctx(&secrets);
    ctx.tunnel = Some(tunnel.clone());
    ctx.extra_ca_bundle = Some("/open/bundle.pem");
    let mut opened = kind.open(&target, ctx).await.expect("open");
    opened.tunnel = Some(tunnel);
    let mut record = opened.target.clone();
    record.insert("program".to_owned(), opened.extras["program"].clone());
    client.runs();
    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    let done = kind
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert_eq!(done.exit_code, Some(0));
    let runs = client.runs();
    let (args, env) = &runs[0];
    assert_eq!(env["PGSSLROOTCERT"], "/open/bundle.pem");
    assert_eq!(
        (env["PGHOSTADDR"].as_str(), after(args, "--port").as_str()),
        ("127.0.0.1", "40001")
    );
    assert!(!env.contains_key("PGOPTIONS"), "the pooler refuses them");
}

#[tokio::test]
async fn open_keeps_the_note_on_unused_options_after_its_warning() {
    let (client, kind, _) = setup();
    client.put("out", "version\nCrateDB 5.0.0\n(1 row)\n");
    let secrets = Env::from([(
        "DB_URL".to_owned(),
        "postgres://u1:p4ss-word@db9.example.com/shop9?connect_timeout=5".to_owned(),
    )]);
    let entry_of_uri = json!({"uriEnv": "DB_URL", "host": null, "user": null, "database": null, "passwordEnv": null});
    let target = target(&kind, entry(entry_of_uri));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.notes, [NOT_HELD, "DB_URL: not used: connect_timeout"]);
}

#[tokio::test]
async fn open_reads_no_text_of_a_client_that_ran_out_of_time() {
    let (client, kind, secrets) = setup();
    client.put("err", "certificate verify failed\n");
    client.put("code", "2");
    client.put("sleep", "");
    let target = target(&kind, entry(json!({"tls": "verify"})));
    let opened = kind
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect("open all the same");
    assert!(!opened.extras.contains_key("server"));
}

#[tokio::test]
async fn startup_options_are_refused_only_by_a_run_that_failed() {
    let (client, kind, secrets) = setup();
    client.put("err", "a warning: unsupported startup parameter is only a word here\n");
    let target = target(&kind, entry(json!({})));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert!(!opened.extras.contains_key("startupOptions"));
    assert_eq!(client.runs().len(), 1);
}

#[tokio::test]
async fn the_doctor_check_uses_the_bundle_that_open_kept() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({"tls": "verify"})));
    let mut ctx = client.open_ctx(&secrets);
    ctx.extra_ca_bundle = Some("/open/bundle.pem");
    let opened = kind.open(&target, ctx).await.expect("open");
    client.runs();
    let mut ctx = client.check_ctx(&secrets, &opened);
    ctx.extra_ca_bundle = Some("/later/bundle.pem");
    assert!(kind.doctor(ctx).await.ok);
    assert_eq!(client.runs()[0].1["PGSSLROOTCERT"], "/open/bundle.pem");
}

/// Node throws here, so ksproxy doctor says that the check failed, whatever the client answered.
#[tokio::test]
async fn the_doctor_check_fails_without_the_password() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let (opened, _) = open(&client, &kind, &target, &secrets).await;
    let check = kind.doctor(client.check_ctx(&Env::new(), &opened)).await;
    assert_eq!(
        (check.ok, check.detail.as_str(), check.way_out),
        (false, "the check failed", None)
    );
}

#[tokio::test]
async fn a_target_with_a_string_passes_the_doctor_check() {
    let (client, kind, _) = setup();
    let secrets = Env::from([(
        "DB_URL".to_owned(),
        "postgres://u1:p4ss-word@db9.example.com/shop9".to_owned(),
    )]);
    let entry_of_uri = json!({"uriEnv": "DB_URL", "host": null, "user": null, "database": null, "passwordEnv": null});
    let seen = Opened {
        target: target(&kind, entry(entry_of_uri)),
        ..Opened::default()
    };
    assert!(kind.doctor(client.check_ctx(&secrets, &seen)).await.ok);
    // The password of a user from a variable, when its secret is gone: the run gets none, and the check fails.
    let seen = Opened {
        target: target(&kind, entry(json!({"userEnv": "DB_USER", "user": null}))),
        ..Opened::default()
    };
    let secrets = Env::from([("DB_USER".to_owned(), "agent_ro".to_owned())]);
    assert_eq!(
        kind.doctor(client.check_ctx(&secrets, &seen)).await.detail,
        "the check failed"
    );
}

#[tokio::test]
async fn a_run_that_cannot_start_or_a_ca_file_that_is_no_path_is_not_ok() {
    let (mut client, kind, secrets) = setup();
    let mut edited = target(&kind, entry(json!({"tls": "verify"})));
    edited.insert("caFile".to_owned(), "/a\0b".into());
    let failed = kind
        .open(&edited, client.open_ctx(&secrets))
        .await
        .expect_err("no file");
    assert!(failed.error.ends_with("is not a file that can be read"));
    let mut extras = Object::new();
    extras.insert("program".to_owned(), client.program.clone().into());
    let plain = Opened {
        target: target(&kind, entry(json!({}))),
        extras,
        ..Opened::default()
    };
    // The folder of the run cannot be made where the state folder is a file.
    client
        .env
        .insert("KSPROXY_STATE_DIR".to_owned(), client.program.clone());
    let check = kind.doctor(client.check_ctx(&secrets, &plain)).await;
    assert!(!check.ok && !check.detail.is_empty(), "{}", check.detail);
}

// Node kills the client of a call and of the doctor check at the limit; the question of open gets SIGTERM.
#[tokio::test]
async fn the_client_of_a_call_and_of_the_check_is_killed_and_that_of_open_is_asked_to_end() {
    let (client, kind, secrets) = setup();
    let target = target(&kind, entry(json!({})));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let ctx = ksp_base::traits::RecordCtx {
        env: &client.env,
        selected: &[],
        secret_files: &[],
        reviewed: false,
    };
    let record = kind.record(&opened, &ctx);
    client.endless();
    let limit = Duration::from_secs(2);

    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    let mut ctx = client.call_ctx(&secrets, &input, &opened);
    ctx.time_limit = limit;
    let got = kind.perform(&record, &decided, ctx).await.expect("a result");
    assert!(got.timed_out, "{}", got.stderr);
    assert_eq!(client.signals(), "start\n", "a call");

    let mut ctx = client.check_ctx(&secrets, &opened);
    ctx.time_limit = limit;
    assert!(!kind.doctor(ctx).await.ok);
    assert_eq!(client.signals(), "start\n", "the check");

    kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(client.signals(), "start\nTERM\n", "open");
}

// The CA file of a run of the stand-in, by the variable that libpq reads.
fn root_of(client: &Client) -> Option<String> {
    client.runs().pop().expect("a run").1.get("PGSSLROOTCERT").cloned()
}

// test/trust-sql.test.js, "open: only a verify target without a caFile checks TLS with the bundle and keeps it".
#[tokio::test]
async fn only_a_verify_target_without_a_ca_file_opens_with_the_bundle_and_keeps_it() {
    let (client, kind, secrets) = setup();
    let ca = format!("{}/db-ca.pem", client.dir);
    client.put("db-ca.pem", "a made-up CA\n");
    let bundle = "/nowhere/extra-ca-bundle.pem";
    let rows = [
        (json!({"tls": "verify"}), Some(bundle), Some(bundle), Some(bundle)),
        (json!({"caFile": ca}), Some(bundle), None, Some(ca.as_str())),
        (json!({"tls": "require"}), Some(bundle), None, None),
        (json!({}), Some(bundle), None, None),
        (json!({"tls": "verify"}), None, None, Some("system")),
    ];
    for (more, given, kept, root) in rows {
        let target = target(&kind, entry(more.clone()));
        let mut ctx = client.open_ctx(&secrets);
        ctx.extra_ca_bundle = given;
        let opened = kind.open(&target, ctx).await.expect("open");
        let mut all = json!({"program": client.program, "server": "postgres"});
        if let Some(kept) = kept {
            all["caBundle"] = kept.into();
        }
        assert_eq!(Value::Object(opened.extras), all, "{more}");
        assert_eq!(root_of(&client).as_deref(), root, "{more}");
    }
    // A certificate that does not verify: the way out says what it was checked against.
    client.put("err", "certificate verify failed\n");
    client.put("code", "2");
    for (more, given, way) in [
        (json!({"tls": "verify"}), Some(bundle), ways::BUNDLE),
        (json!({"caFile": ca}), Some(bundle), ways::CA_FILE),
        (json!({"tls": "verify"}), None, ways::SYSTEM),
    ] {
        let target = target(&kind, entry(more.clone()));
        let mut ctx = client.open_ctx(&secrets);
        ctx.extra_ca_bundle = given;
        client.said.lock().expect("the lines").clear();
        let failed = kind.open(&target, ctx).await.expect_err("a bad certificate");
        assert_eq!(failed.error, "the server's TLS certificate did not verify", "{more}");
        assert_eq!(*client.said.lock().expect("the lines"), [way], "{more}");
    }
}

// test/trust-sql.test.js, "perform and doctor: the bundle that open kept, or for the trial before open the bundle of
// the context".
#[tokio::test]
async fn a_call_and_the_check_use_the_bundle_that_open_kept_and_the_trial_that_of_the_context() {
    let (client, kind, secrets) = setup();
    let bundle = "/nowhere/extra-ca-bundle.pem";
    let verify = target(&kind, entry(json!({"tls": "verify"})));
    let mut ctx = client.open_ctx(&secrets);
    ctx.extra_ca_bundle = Some(bundle);
    let kept = kind.open(&verify, ctx).await.expect("open");
    let without = kind.open(&verify, client.open_ctx(&secrets)).await.expect("open");
    client.runs();
    let decided = kind.decide(&verify, &json!("select 1"), &client.env);
    for (opened, root) in [(&kept, bundle), (&without, "system")] {
        let input = json!("select 1");
        let mut record = opened.target.clone();
        record.insert("program".to_owned(), opened.extras["program"].clone());
        let done = kind
            .perform(&record, &decided, client.call_ctx(&secrets, &input, opened))
            .await
            .expect("a kind of calls");
        assert_eq!(done.exit_code, Some(0), "{}", done.stderr);
        assert_eq!(root_of(&client).as_deref(), Some(root));
    }
    // An entry that open made without the bundle keeps checking as it did, whatever the context holds.
    let ca = format!("{}/db-ca.pem", client.dir);
    client.put("db-ca.pem", "a made-up CA\n");
    let own = target(&kind, entry(json!({"caFile": ca})));
    let own = kind.open(&own, client.open_ctx(&secrets)).await.expect("open");
    client.runs();
    let mut ctx = client.check_ctx(&secrets, &own);
    ctx.extra_ca_bundle = Some(bundle);
    assert!(kind.doctor(ctx).await.ok);
    assert_eq!(root_of(&client).as_deref(), Some(ca.as_str()));
    // The trial before open: the entry has no program and no bundle.
    for (tls, given, root) in [
        ("verify", Some(bundle), Some(bundle)),
        ("require", Some(bundle), None),
        ("verify", None, Some("system")),
    ] {
        let trial = Opened {
            target: target(&kind, entry(json!({"tls": tls}))),
            ..Opened::default()
        };
        let mut ctx = client.check_ctx(&secrets, &trial);
        ctx.extra_ca_bundle = given;
        assert!(kind.doctor(ctx).await.ok, "{tls}");
        assert_eq!(root_of(&client).as_deref(), root, "{tls} {given:?}");
    }
    // A certificate that does not verify against the bundle, on the trial and after open: the way out of open.
    client.put("err", "certificate verify failed\n");
    client.put("code", "2");
    let trial = Opened {
        target: verify.clone(),
        ..Opened::default()
    };
    for (opened, given) in [(&trial, Some(bundle)), (&kept, None)] {
        let mut ctx = client.check_ctx(&secrets, opened);
        ctx.extra_ca_bundle = given;
        let check = kind.doctor(ctx).await;
        assert_eq!(
            (check.ok, check.detail.as_str()),
            (false, "the server's TLS certificate did not verify")
        );
        assert!(
            check
                .way_out
                .as_ref()
                .is_some_and(|way| way.contains(", the extra CAs and ")),
            "{:?}",
            check.way_out
        );
    }
}
