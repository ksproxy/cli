//! The recorded answers of the Node version for src/kinds/mysql/index.js.

use ksp_base::answers;
use ksp_base::js;
use ksp_base::traits::Kind;
use ksp_sql::mysql;
use serde_json::{Value, json};

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{object, texts};

const MODULE: &str = "kinds.mysql.index";

#[test]
fn the_kind_answers_as_node() {
    let kind = mysql::kind();
    kinds::check_kind(&kind, MODULE);
    answers::check(MODULE, "default.openingMessage", |a| {
        let bundle = a.get(1).and_then(|ctx| ctx["extraCaBundle"].as_str());
        Ok(kind.opening_message(&object(&a[0]), bundle).into())
    });
    answers::check(MODULE, "default.tunnelProblem", |a| {
        Ok(json!(kind.tunnel_problem(&object(&a[0]))))
    });
}

#[test]
fn the_functions_of_mysql_answer_as_node() {
    answers::check(MODULE, "batchForms", |a| {
        Ok(json!(mysql::batch_forms(&js::to_text(&a[0]))))
    });
    answers::check(MODULE, "mysqlFindings", |a| {
        Ok(kinds::findings(&mysql::mysql_findings(&texts(&a[0]))))
    });
    answers::check(MODULE, "mysqlInvocation", |a| Ok(kinds::mysql_client(a)));
    answers::check(MODULE, "mysqlRunOf", |a| {
        let passed: Vec<_> = a[0].as_array().expect("a list").iter().map(kinds::finding).collect();
        Ok(Value::Object(mysql::mysql_run_of(&passed)))
    });
    answers::check(MODULE, "mysqlServer", |a| {
        let server = mysql::mysql_server(&js::to_text(&a[0]));
        Ok(server.map_or_else(answers::undefined, Value::from))
    });
    answers::check(MODULE, "mysqlTunnelProblem", |a| {
        Ok(json!(mysql::mysql_tunnel_problem(&object(&a[0]))))
    });
}
