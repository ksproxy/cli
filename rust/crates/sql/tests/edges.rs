//! What no recorded call reaches, each answer as Node gives it.

use ksp_base::traits::{Kind, Opened, RecordCtx};
use ksp_base::{Env, Object};
use ksp_sql::engines::sql::{Dialect, pattern_capitals, wide_pattern};
use ksp_sql::engines::sql_connection::connection_of;
use ksp_sql::{mysql, postgres, sqlite};
use serde_json::{Value, json};

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

#[test]
fn a_dialect_has_one_of_three_names() {
    assert_eq!(Dialect::of("mysql"), Some(Dialect::Mysql));
    assert_eq!(Dialect::of("MySQL"), None);
}

#[test]
fn patterns_that_are_broken_or_rare_read_as_node_reads_them() {
    // A class that ends in "\" and a group name that does not end: no rule of an inventory, and no failure.
    for source in ["[a\\", "[\\", "[a-\\", "(?<n x"] {
        assert!(!wide_pattern(source), "{source}");
        // The capitals are looked for only in a pattern that compiles; here it only must not fail.
        pattern_capitals(source, Dialect::Postgres);
    }
    assert!(!pattern_capitals("\\k<", Dialect::Postgres));
    // İ has a small form of two units.
    assert!(pattern_capitals("[İ]", Dialect::Postgres));
    assert!(!pattern_capitals("[İi]", Dialect::Postgres));
    assert!(!pattern_capitals("[𝐀]", Dialect::Postgres));
    assert!(pattern_capitals("(?<n>A)\\k<n>", Dialect::Postgres));
}

#[test]
fn a_connection_shows_neither_its_password_nor_its_target() {
    let target = object(json!({"kind": "postgres", "host": "db1.example.com", "passwordEnv": "PW"}));
    let secrets = Env::from([("PW".to_owned(), "s3cr3t-word".to_owned())]);
    let made = connection_of(&target, &secrets, false).expect("made");
    let shown = format!("{made:?}");
    assert!(!shown.contains("s3cr3t-word") && !shown.contains("db1"), "{shown}");
}

#[test]
fn the_server_names_and_the_texts_of_a_kind_that_the_tests_of_node_leave_out() {
    assert_eq!(mysql::mysql_server("8.4.6-Vitess"), Some("vitess"));
    let target = object(json!({"tls": "verify", "name": "x"}));
    assert_eq!(postgres::kind().tunnel_problem(&target), None);
    // A tls that is none of the three gives no sslmode.
    let empty = Object::new();
    let run = ksp_sql::engines::sql_service::Run {
        password: None,
        timeout_ms: Some(4000),
        tunnel: None,
        ca_bundle: None,
        decided: &empty,
        probe: false,
        startup_options: true,
        relay: None,
    };
    let made = postgres::psql_invocation(&object(json!({"tls": "junk"})), "select 1", &run);
    assert!(!made.child_env.contains_key("PGSSLMODE") && !made.child_env.contains_key("PGPASSWORD"));
}

#[test]
fn a_record_keeps_a_block_list_that_was_edited_into_a_text() {
    let opened = Opened {
        target: object(json!({"name": "x", "block": "delete ..."})),
        ..Opened::default()
    };
    let env = Env::new();
    let ctx = RecordCtx {
        env: &env,
        selected: &[],
        secret_files: &[],
        reviewed: false,
    };
    assert_eq!(postgres::kind().record(&opened, &ctx)["block"], "delete ...");
}

#[test]
fn the_version_of_sqlite3_is_read_to_its_end() {
    for (stdout, problem) in [
        ("3.45. x", Some("found no version")),
        ("3.45.1x", Some("found no version")),
        ("3 x", Some("found no version")),
        ("4.0 2030", None),
    ] {
        let result = ksp_base::command::Output {
            exit_code: Some(0),
            stdout: stdout.to_owned(),
            ..Default::default()
        };
        let got = sqlite::version_problem(&result, false, false);
        assert_eq!(got.is_some(), problem.is_some(), "{stdout}: {got:?}");
        assert!(
            problem.is_none_or(|p| got.is_some_and(|got| got.contains(p))),
            "{stdout}"
        );
    }
}

/// The user of the string is hidden for doctor only when it is the one that connects.
#[test]
fn a_string_whose_user_the_entry_replaces_adds_no_user_to_hide() {
    let target = object(json!({
        "kind": "postgres", "host": null, "port": null, "database": null, "user": "agent_ro",
        "passwordEnv": "PW", "tls": "prefer", "caFile": null, "uriEnv": "DB_URL", "tlsNamed": false,
    }));
    let secrets = Env::from([
        (
            "DB_URL".to_owned(),
            "postgres://string-user@db1.example.com/shop".to_owned(),
        ),
        ("PW".to_owned(), "s3cr3t-word".to_owned()),
    ]);
    let inner = ksp_sql::engines::sql_connection::inner_of(
        &target,
        &secrets,
        |_| Vec::new(),
        false,
        ksp_sql::engines::sql_service::check_db_name,
    )
    .expect("inner");
    assert!(inner.secrets.values().all(|value| value != "string-user"));
    assert_eq!(inner.target["user"], "agent_ro");
}
