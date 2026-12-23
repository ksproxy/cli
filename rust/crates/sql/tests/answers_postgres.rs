//! The recorded answers of the Node version for src/kinds/postgres/index.js.

use ksp_base::answers;
use ksp_base::js;
use ksp_base::traits::Kind;
use ksp_sql::postgres;
use serde_json::{Value, json};

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{env, object, texts};

const MODULE: &str = "kinds.postgres.index";

#[test]
fn the_kind_answers_as_node() {
    let kind = postgres::kind();
    kinds::check_kind(&kind, MODULE);
    answers::check(MODULE, "default.openingMessage", |a| {
        let bundle = a.get(1).and_then(|ctx| ctx["extraCaBundle"].as_str());
        Ok(kind.opening_message(&object(&a[0]), bundle).into())
    });
    answers::check(MODULE, "default.valueProblem", |a| {
        let tunnel = a[2]["tunnel"] == true;
        Ok(json!(kind.value_problem(&object(&a[0]), &env(&a[1]), tunnel)))
    });
}

#[test]
fn the_functions_of_postgres_answer_as_node() {
    answers::check(MODULE, "postgresFindings", |a| {
        Ok(kinds::findings(&postgres::postgres_findings(&texts(&a[0]))))
    });
    answers::check(MODULE, "postgresServer", |a| {
        let server = postgres::postgres_server(&js::to_text(&a[0]));
        Ok(server.map_or_else(answers::undefined, Value::from))
    });
    answers::check(MODULE, "psqlInvocation", |a| Ok(kinds::psql(a)));
}
