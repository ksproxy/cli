//! The recorded answers of the Node version for src/kinds/cassandra/index.js.

use ksp_base::answers::{self, Thrown};
use ksp_base::traits::Kind;
use ksp_base::{Env, Object};
use ksp_sql::cassandra::Cassandra;
use serde_json::{Value, json};

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{decision, env, object};

const MODULE: &str = "kinds.cassandra.index";

#[test]
fn the_kind_answers_as_node() {
    let kind = Cassandra;
    let check = |function: &str, port: &dyn Fn(&[Value]) -> Result<Value, Thrown>| {
        answers::check(MODULE, &format!("default.{function}"), |a| port(a));
    };
    check("validate", &|a| kinds::validate(&kind, a).map_err(Thrown::from));
    answers::check_marked(MODULE, "default.decide", |a, marking| {
        Ok(decision(&kind, &a[0], &a[1], marking))
    });
    check("agentSection", &|a| Ok(kind.agent_section(&object(&a[0])).into()));
    check("hiddenForms", &|a| {
        Ok(json!(kind.hidden_forms(&object(&a[0]), &env(&a[1]))))
    });
    check("openingMessage", &|a| {
        let bundle = a.get(1).and_then(|ctx| ctx["extraCaBundle"].as_str());
        Ok(kind.opening_message(&object(&a[0]), bundle).into())
    });
    check("record", &|a| Ok(kinds::record(&kind, a)));
    check("ruleWarnings", &|a| Ok(json!(kind.rule_warnings(&object(&a[0])))));
    check("secretFiles", &|a| {
        let targets: Vec<Object> = a[0].as_array().expect("a list").iter().map(object).collect();
        Ok(json!(kind.secret_files(&targets)))
    });
    check("secrets", &|a| Ok(kinds::secrets(&kind, &a[0])));
    check("shownSecrets", &|a| Ok(json!(kind.shown_secrets(&object(&a[0])))));
    check("tunnelTo", &|a| {
        let secrets = a.get(1).map_or_else(Env::default, env);
        Ok(match kind.tunnel_to(&object(&a[0]), &secrets) {
            Ok(to) => to.into(),
            Err(error) => json!({ "error": error }),
        })
    });
}
