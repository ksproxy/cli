//! The cases of test/escaped-forms.test.js for mysql and postgres, end to end: a client that prints a password as batch
//! mode or a server writes it, and the whole answer that an agent gets.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
#[path = "support/sql.rs"]
mod sql;
mod support;

use kinds::{all, call, ready, stop};
use serde_json::{Value, json};
use session::{World, run};
use sql::{MY_VAR, PG_VAR, my, pg, sql_world};

// A client that answers every statement with the text of one file, after what `open` asks of it.
fn prints(world: &World, name: &str, variable: Option<&str>) {
    let out = world.folder.at(&format!("{name}-out"));
    let script = format!(
        r#"#!/bin/sh
for word; do
  case "$word" in
    --version) echo 'mysql  Ver 8.4.3 for Linux on x86_64 (MySQL Community Server - GPL)'; exit 0 ;;
    *'select version()') echo 'version()'; echo '8.4.3'; exit 0 ;;
  esac
done
cat '{out}'
"#
    );
    let program = world.folder.script(&format!("bin/{name}"), &script);
    assert!(variable.is_none_or(|variable| world.env[variable] == program));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_is_hidden_in_the_form_that_the_client_or_the_server_writes_it() {
    let targets = json!({ "mysql": [my(&Value::Null)], "postgres": [pg(&Value::Null)] });
    let (mut world, _) = sql_world(&targets);
    prints(&world, "mysql", None);
    prints(&world, "psql", Some("KSPROXY_PSQL"));
    let odd = "Pw\\x7\tQ9\nz!";
    let quoted = r#"Pa"ss\UNMISTAKABLE"#;
    world.env.insert(MY_VAR.to_owned(), odd.to_owned());
    world.env.insert(PG_VAR.to_owned(), quoted.to_owned());
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let ask = |tool: &'static str, target: &'static str, printed: &str| {
        let file = if tool == "mysql_query" { "mysql-out" } else { "psql-out" };
        std::fs::write(world.folder.at(file), printed).expect("written");
        let env = world.env.clone();
        async move {
            call(
                &env,
                tool,
                json!({ "target": target, "query": "select name, secret from logins" }),
            )
            .await
        }
    };

    // As batch mode prints the value.
    let printed = "name\tsecret\nsvc\tPw\\\\x7\\tQ9\\nz!\nother\tnone\n";
    assert_eq!(
        ask("mysql_query", "crm", printed).await,
        (
            false,
            "exit code: 0\n--- stdout ---\nname\tsecret\nsvc\t[hidden]\nother\tnone".to_owned()
        )
    );
    // In a JSON text that a row holds.
    let printed = r#"{"db_password": "Pw\\\\x7\\tQ9\\nz!"}"#;
    assert_eq!(
        ask("mysql_query", "crm", printed).await,
        (
            false,
            "exit code: 0\n--- stdout ---\n{\"db_password\": \"[hidden]\"}".to_owned()
        )
    );
    let printed = format!(
        "settings\n{}\n{}\n{quoted}\n",
        r#"{"pw": "Pa\"ss\\UNMISTAKABLE"}"#, r#"{"Pa\"ss\\UNMISTAKABLE",other}"#
    );
    assert_eq!(
        ask("postgres_query", "shop", &printed).await,
        (
            false,
            "exit code: 0\n--- stdout ---\nsettings\n{\"pw\": \"[hidden]\"}\n{\"[hidden]\",other}\n[hidden]".to_owned()
        )
    );
    stop(running).await;
}
