//! The recorded answers of the Node version for src/kinds/mssql/.

use ksp_base::answers;
use ksp_base::js;
use ksp_sql::mssql::marker;
use serde_json::Value;

const MARKER: &str = "kinds.mssql.marker";

#[test]
fn the_marker_answers_as_node() {
    answers::check(MARKER, "passed", |a| {
        let code = a[0]["exitCode"].as_i64().map(|code| i32::try_from(code).expect("a code"));
        let passed = code.is_some_and(|code| marker::passed(code, &js::to_text(&a[0]["stdout"])));
        Ok(Value::from(passed))
    });
    answers::check(MARKER, "cleanStdout", |a| Ok(marker::clean_stdout(js::to_text(&a[0])).into()));
}
