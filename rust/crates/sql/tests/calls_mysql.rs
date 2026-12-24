//! `open`, `perform` and the doctor check of the kind mysql with a stand-in client.

use ksp_base::traits::{Kind, Opened};
use ksp_base::{Env, Object};
use ksp_sql::engines::sql_service::{NOT_HELD, SqlService};
use ksp_sql::mysql::{self, Mysql};
use serde_json::{Value, json};
use std::sync::Arc;

#[path = "common/client.rs"]
mod client;
#[path = "common/ways.rs"]
mod ways;
use client::{Client, Listening, dropped, entry, target};

fn setup(version: &str, server: &str) -> (Client, SqlService<Mysql>, Env) {
    let client = Client::new("mysql", "KSPROXY_MYSQL");
    client.put("version", version);
    client.put("out", &format!("version()\n{server}\n"));
    let secrets = Env::from([("DB_PASSWORD".to_owned(), "pa\\ss-1".to_owned())]);
    (client, mysql::kind(), secrets)
}

const MYSQL: &str = "mysql  Ver 8.4.6 for Linux on x86_64 (MySQL Community Server)\n";
const MARIADB: &str = "mysql from 11.4.2-MariaDB, client 15.2\n";

#[tokio::test]
async fn open_learns_the_family_and_the_server() {
    let (client, kind, secrets) = setup(MYSQL, "8.4.6");
    let target = target(&kind, entry(json!({})));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(
        (opened.extras["family"].as_str(), opened.extras["server"].as_str()),
        (Some("mysql"), Some("mysql"))
    );
    let runs = client.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].0, ["--version"]);
    let (args, env) = &runs[1];
    assert_eq!(args.last().map(String::as_str), Some("--execute=select version()"));
    assert_eq!(env["MYSQL_PWD"], "pa\\ss-1");
    assert!(!args.iter().any(|a| a.contains("pa\\ss-1") || a.starts_with("--ssl")));
    // The login file of the run lies in its own working folder and does not exist.
    assert!(env["MYSQL_TEST_LOGIN_FILE"].ends_with("/no-login-file.cnf"));
    let mut record = opened.target.clone();
    record.insert("family".to_owned(), "mysql".into());
    assert_eq!(kind.record(&opened, &record_ctx(&client.env))["family"], "mysql");
}

fn record_ctx(env: &Env) -> ksp_base::traits::RecordCtx<'_> {
    ksp_base::traits::RecordCtx {
        env,
        selected: &[],
        secret_files: &[],
        reviewed: false,
    }
}

#[tokio::test]
async fn the_mariadb_client_cannot_require_tls() {
    let (client, kind, secrets) = setup(MARIADB, "11.4.2-MariaDB");
    let target = target(&kind, entry(json!({"tls": "require", "client": "mariadb"})));
    let mut client = client;
    let program = client.program.clone();
    client.env.insert("KSPROXY_MYSQL".to_owned(), program);
    let failed = kind
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("require");
    assert_eq!(failed.error, "the MariaDB client cannot require TLS without a check");
    let mut ctx = client.open_ctx(&secrets);
    ctx.tunnel = Some(Arc::new(Listening(None)));
    kind.open(&target, ctx).await.expect_err("require through a tunnel");
    let said = client.said.lock().expect("the lines").clone();
    assert!(said[0].starts_with("set \"tls\" to \"verify\""), "{said:?}");
    assert!(said[1].starts_with("set \"tls\" to \"prefer\""), "{said:?}");
}

#[tokio::test]
async fn open_skips_a_target_when_the_client_gives_no_version() {
    let (client, kind, secrets) = setup("", "8.4.6");
    client.put("version-code", "1");
    for (tls, more) in [("prefer", false), ("verify", true)] {
        let target = target(&kind, entry(json!({"tls": tls})));
        let failed = kind
            .open(&target, client.open_ctx(&secrets))
            .await
            .expect_err("no version");
        assert_eq!(failed.error, format!("could not run {} --version", client.program));
        let said = client
            .said
            .lock()
            .expect("the lines")
            .last()
            .cloned()
            .unwrap_or_default();
        assert_eq!(said.ends_with(", or set \"tls\" to \"prefer\""), more, "{said}");
    }
}

#[tokio::test]
async fn a_server_that_writes_all_the_same_is_warned_of() {
    let (client, kind, secrets) = setup(MYSQL, "8.0.11-TiDB-v8.5.0");
    let target = target(&kind, entry(json!({})));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.notes, [NOT_HELD]);
}

async fn open(client: &Client, kind: &SqlService<Mysql>, target: &Object, secrets: &Env) -> (Opened, Object) {
    let opened = kind.open(target, client.open_ctx(secrets)).await.expect("open");
    let record = kind.record(&opened, &record_ctx(&client.env));
    client.runs();
    (opened, record)
}

#[tokio::test]
async fn perform_reads_a_file_of_this_machine_only_when_the_rule_passed_load_data() {
    let (client, kind, secrets) = setup(MYSQL, "8.4.6");
    let target = target(
        &kind,
        entry(json!({"readOnly": false, "allow": ["load data local infile '/tmp/x' into table t", "select ..."]})),
    );
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    for (statement, local) in [("load data local infile '/tmp/x' into table t", "1"), ("select 1", "0")] {
        let input = Value::from(statement);
        let decided = kind.decide(&record, &input, &client.env);
        assert!(decided.is_allowed(), "{statement}");
        kind.perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
            .await
            .expect("run");
        let runs = client.runs();
        assert!(
            runs[0].0.contains(&format!("--local-infile={local}")),
            "{:?}",
            runs[0].0
        );
        assert_eq!(runs[0].0.last().cloned(), Some(format!("--execute={statement}")));
    }
}

#[tokio::test]
async fn the_doctor_check_finds_the_family_of_a_target_that_open_has_not_seen() {
    let (client, kind, secrets) = setup(MYSQL, "8.4.6");
    let seen = Opened {
        target: target(&kind, entry(json!({}))),
        ..Opened::default()
    };
    let check = kind.doctor(client.check_ctx(&secrets, &seen)).await;
    assert!(check.ok, "{}", check.detail);
    assert_eq!(client.runs().len(), 2);
    client.put("err", "ERROR 1235: noop implementation\n");
    client.put("code", "1");
    let check = kind.doctor(client.check_ctx(&secrets, &seen)).await;
    assert!(
        !check.ok && check.detail.contains("; TiDB takes SET SESSION TRANSACTION READ ONLY"),
        "{}",
        check.detail
    );
    client.put("version-code", "1");
    let check = kind.doctor(client.check_ctx(&secrets, &seen)).await;
    assert!(check.detail.starts_with("could not run ") && check.way_out.is_some());
}

#[tokio::test]
async fn a_call_that_is_dropped_ends_its_client_and_leaves_no_folder() {
    let (client, kind, secrets) = setup(MYSQL, "8.4.6");
    let target = target(&kind, entry(json!({})));
    let (opened, record) = open(&client, &kind, &target, &secrets).await;
    let input = Value::from("select 1");
    let decided = kind.decide(&record, &input, &client.env);
    let run = kind.perform(&record, &decided, client.call_ctx(&secrets, &input, &opened));
    assert!(dropped(&client, run).await);
}

#[tokio::test]
async fn the_doctor_check_gives_no_advice_after_a_stop() {
    let (client, kind, secrets) = setup(MYSQL, "8.4.6");
    let target = target(&kind, entry(json!({})));
    let (opened, _) = open(&client, &kind, &target, &secrets).await;
    client.put("err", "ERROR 1235: noop implementation\n");
    client.put("sleep", "");
    let check = kind.doctor(client.check_ctx(&secrets, &opened));
    let stop = async {
        client.sleeping().await;
        client.stop_now();
    };
    let (check, ()) = tokio::join!(check, stop);
    assert!(!check.ok && !check.detail.contains("TiDB takes"), "{}", check.detail);
}

/// What open learned goes into its question and into the doctor check, which asks the client no version again.
#[tokio::test]
async fn the_family_and_the_server_that_open_learned_are_used() {
    let (mut client, kind, secrets) = setup(MARIADB, "11.4.2-MariaDB");
    let program = client.program.clone();
    client.env.insert("KSPROXY_MYSQL".to_owned(), program);
    let target = target(&kind, entry(json!({"client": "mariadb"})));
    let opened = kind.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let question = client.runs().remove(1).0;
    assert!(question.contains(&"--ssl".to_owned()), "{question:?}");
    assert!(
        question.contains(&"--skip-ssl-verify-server-cert".to_owned()),
        "{question:?}"
    );
    // The version of the client now says MySQL: what open learned still holds.
    client.put("version", MYSQL);
    assert!(kind.doctor(client.check_ctx(&secrets, &opened)).await.ok);
    let runs = client.runs();
    assert_eq!(runs.len(), 1);
    assert!(
        runs[0].0.contains(&"--skip-ssl-verify-server-cert".to_owned()),
        "{:?}",
        runs[0].0
    );
    let init = runs[0]
        .0
        .iter()
        .find(|a| a.starts_with("--init-command="))
        .expect("the settings");
    assert!(init.contains("SET SESSION max_statement_time="), "{init}");
}

#[tokio::test]
async fn a_read_write_target_gets_no_advice_about_read_only() {
    let (client, kind, secrets) = setup(MYSQL, "8.0.11-TiDB-v8.5.0");
    let target = target(&kind, entry(json!({"readOnly": false})));
    let (opened, _) = open(&client, &kind, &target, &secrets).await;
    client.put("err", "ERROR 1235: noop implementation\n");
    client.put("code", "1");
    let check = kind.doctor(client.check_ctx(&secrets, &opened)).await;
    assert!(!check.ok && !check.detail.contains("TiDB takes"), "{}", check.detail);
}

// The CA file of a run of the stand-in, by the word that the client reads.
fn ca_of(client: &Client) -> Option<String> {
    let (args, _) = client.runs().pop().expect("a run");
    args.iter()
        .find_map(|word| word.strip_prefix("--ssl-ca=").map(str::to_owned))
}

// test/trust-sql.test.js, the mysql halves of "open" and of "perform and doctor".
#[tokio::test]
async fn mysql_opens_a_verify_target_with_the_bundle_keeps_it_and_the_trial_takes_that_of_the_context() {
    let (client, kind, secrets) = setup(MYSQL, "8.4.6");
    let ca = format!("{}/db-ca.pem", client.dir);
    client.put("db-ca.pem", "a made-up CA\n");
    let bundle = "/nowhere/extra-ca-bundle.pem";
    let rows = [
        (json!({"tls": "verify"}), Some(bundle), Some(bundle), Some(bundle)),
        (json!({"caFile": ca}), Some(bundle), None, Some(ca.as_str())),
        (json!({"tls": "require"}), Some(bundle), None, None),
        (json!({"tls": "verify"}), None, None, None),
    ];
    let mut kept = None;
    for (more, given, keeps, root) in rows {
        let target = target(&kind, entry(more.clone()));
        let mut ctx = client.open_ctx(&secrets);
        ctx.extra_ca_bundle = given;
        let opened = kind.open(&target, ctx).await.expect("open");
        let mut all = json!({"program": client.program, "family": "mysql", "server": "mysql"});
        if let Some(keeps) = keeps {
            all["caBundle"] = keeps.into();
        }
        assert_eq!(Value::Object(opened.extras.clone()), all, "{more}");
        assert_eq!(ca_of(&client).as_deref(), root, "{more}");
        if keeps.is_some() {
            kept = Some(opened);
        }
    }
    let kept = kept.expect("an open with the bundle");
    assert!(kind.doctor(client.check_ctx(&secrets, &kept)).await.ok);
    assert_eq!(ca_of(&client).as_deref(), Some(bundle));
    let trial = Opened {
        target: target(&kind, entry(json!({"tls": "verify"}))),
        ..Opened::default()
    };
    let mut ctx = client.check_ctx(&secrets, &trial);
    ctx.extra_ca_bundle = Some(bundle);
    assert!(kind.doctor(ctx).await.ok);
    assert_eq!(ca_of(&client).as_deref(), Some(bundle));
    // A certificate that does not verify: the way out says what it was checked against.
    client.put("err", "certificate verify failed\n");
    client.put("code", "1");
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
