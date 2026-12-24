//! The recorded answers of the Node version for src/kinds/engines/sql-service.js.

use ksp_base::answers::{self, Thrown};
use ksp_sql::engines::sql::Dialect;
use ksp_sql::engines::sql_service as service;
use serde_json::{Value, json};

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{object, texts};

const MODULE: &str = "kinds.engines.sql-service";

fn dialect(value: &Value) -> Dialect {
    Dialect::of(value.as_str().expect("a dialect")).expect("a dialect")
}

#[test]
fn the_functions_answer_as_node() {
    answers::check(MODULE, "blockRuleWarnings", |a| {
        Ok(json!(service::block_rule_warnings(&object(&a[0]), dialect(&a[1]))))
    });
    answers::check(MODULE, "blockedStatement", |a| {
        let blocked = service::blocked_statement(&texts(&a[0]), &object(&a[1]), dialect(&a[2]));
        Ok(blocked.map_or(Value::Null, |decision| decision.to_json()))
    });
    answers::check(MODULE, "checkDbHost", |a| {
        let place = a[1].as_str().expect("a place");
        let checked = service::check_db_host(Some(&a[0]), place);
        checked.map(Value::from).map_err(|e| Thrown::from(e.0))
    });
    answers::check(MODULE, "checkDbName", |a| {
        let at = a[1].as_str().expect("a field");
        let checked = service::check_db_name(Some(&a[0]), at);
        checked.map(Value::from).map_err(|e| Thrown::from(e.0))
    });
    answers::check(MODULE, "checkSqlBlock", |a| {
        let place = a[1].as_str().expect("a place");
        let checked = service::check_sql_block(&object(&a[0]), place, dialect(&a[2]));
        checked.map(|rules| json!(rules)).map_err(|e| Thrown::from(e.0))
    });
    answers::check(MODULE, "tlsFailure", |a| {
        let text = a[0].as_str().expect("a text");
        let bundle = a.get(2).and_then(Value::as_str);
        let forward = a.get(3).and_then(Value::as_str);
        let chosen = a.get(4).cloned().unwrap_or_default();
        let database = chosen["databaseKey"].as_str().unwrap_or("database");
        let modes = chosen
            .get("modes")
            .map_or_else(|| service::TLS.modes.iter().map(|m| (*m).to_owned()).collect(), texts);
        let modes: Vec<&str> = modes.iter().map(String::as_str).collect();
        let failure = service::tls_failure(text, &object(&a[1]), bundle, forward, database, &modes);
        Ok(failure.map_or(Value::Null, |f| json!({"error": f.error, "wayOut": f.way_out})))
    });
    answers::check(MODULE, "writesData", |a| Ok(service::writes_data(&texts(&a[0])).into()));
}
