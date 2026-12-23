//! The recorded answers of the Node version for src/kinds/engines/sql-connection.js.

use ksp_base::answers;
use ksp_base::{Env, js};
use ksp_sql::engines::sql_connection::connection_of;
use serde_json::{Value, json};

#[test]
fn connection_of_answers_as_node() {
    answers::check("kinds.engines.sql-connection", "connectionOf", |a| {
        let target = a[0].as_object().expect("a target");
        let secrets: Env = a[1]
            .as_object()
            .expect("the secrets")
            .iter()
            .map(|(name, value)| (name.clone(), js::to_text(value)))
            .collect();
        let tunnel = a.get(2).is_some_and(|context| context["tunnel"] == true);
        Ok(match connection_of(target, &secrets, tunnel) {
            Err(error) => json!({ "error": error }),
            Ok(made) => {
                let password = made.password.map_or_else(answers::undefined, Value::from);
                let mut shown = json!({ "target": made.target, "password": password });
                if !made.notes.is_empty() {
                    shown["notes"] = json!(made.notes);
                }
                shown
            }
        })
    });
}
