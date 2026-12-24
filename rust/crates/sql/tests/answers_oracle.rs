//! The recorded answers of the Node version for src/kinds/oracle/index.js.

use ksp_base::answers::{self, Thrown};
use ksp_base::traits::{Decided, Kind};
use ksp_base::{Object, allowlist};
use ksp_sql::oracle::{self, Oracle};
use serde_json::{Value, json};

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{env, object, record, secrets, texts, validate};

const MODULE: &str = "kinds.oracle.index";

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

#[test]
fn the_methods_of_the_kind_answer_as_node() {
    let kind: &dyn Kind = &Oracle;
    let check = |function: &str, port: &dyn Fn(&[Value]) -> Result<Value, Thrown>| {
        answers::check(MODULE, &format!("default.{function}"), |a| port(a));
    };
    check("validate", &|a| validate(kind, a).map_err(Thrown::from));
    answers::check_marked(MODULE, "default.decide", |a, marking| {
        Ok(kinds::decision(kind, &a[0], &a[1], marking))
    });
    check("agentSection", &|a| Ok(kind.agent_section(&object(&a[0])).into()));
    check("checkExtra", &|a| {
        let argv = a[1].get("argv").map(texts);
        let decided = Decided {
            argv,
            ..Decided::from(allowlist::Decision::Allowed {
                rule: String::new(),
                trace: None,
            })
        };
        Ok(json!(kind.check_extra(&object(&a[0]), &decided)))
    });
    check("hiddenForms", &|a| {
        Ok(json!(kind.hidden_forms(&object(&a[0]), &env(&a[1]))))
    });
    check("openingMessage", &|a| {
        Ok(kind
            .opening_message(&object(&a[0]), a.get(1).and_then(Value::as_str))
            .into())
    });
    check("record", &|a| Ok(record(kind, a)));
    check("ruleWarnings", &|a| Ok(json!(kind.rule_warnings(&object(&a[0])))));
    check("secretFiles", &|a| {
        let targets: Vec<Object> = a[0].as_array().expect("a list").iter().map(object).collect();
        Ok(json!(kind.secret_files(&targets)))
    });
    check("secrets", &|a| Ok(secrets(kind, &a[0])));
    check("shownSecrets", &|a| Ok(json!(kind.shown_secrets(&object(&a[0])))));
    check("tunnelTo", &|a| {
        let secrets = a.get(1).map_or_else(Default::default, env);
        Ok(match kind.tunnel_to(&object(&a[0]), &secrets) {
            Ok(to) => to.into(),
            Err(error) => json!({ "error": error }),
        })
    });
}

#[test]
fn the_functions_answer_as_node() {
    answers::check(MODULE, "oracleCleanStdout", |a| {
        Ok(oracle::clean_stdout(text(&a[0])).into())
    });
    answers::check(MODULE, "oraclePassed", |a| {
        let exit = a[0]["exitCode"].as_i64().and_then(|c| i32::try_from(c).ok());
        Ok(oracle::passed(exit, text(&a[0]["stdout"])).into())
    });
    answers::check(MODULE, "oracleProgramEnv", |a| {
        let platform = a.get(1).and_then(Value::as_str).unwrap_or("linux");
        let vars = oracle::program_env_of(text(&a[0]), platform);
        Ok(Value::Object(vars.into_iter().map(|(n, v)| (n, v.into())).collect()))
    });
    answers::check(MODULE, "oracleSecondHandshake", |a| {
        let bytes = ksp_base::js::base64_decode(text(&a[0]["v"]));
        Ok(match oracle::second_handshake(&bytes) {
            ksp_sql::engines::sql_service::relay::Choice::Wait => "wait",
            ksp_sql::engines::sql_service::relay::Choice::Pass => "pass",
            ksp_sql::engines::sql_service::relay::Choice::Again => "again",
            ksp_sql::engines::sql_service::relay::Choice::Refuse => "refuse",
        }
        .into())
    });
}
