//! The recorded answers of the Node version for src/kinds/sqlite/index.js.

use ksp_base::answers::{self, Thrown};
use ksp_base::traits::{ForCheckCtx, Kind, Opened};
use ksp_base::{Object, js};
use ksp_sql::sqlite;
use serde_json::{Value, json};

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{decision_in, env, object, texts};

const MODULE: &str = "kinds.sqlite.index";

#[test]
fn the_kind_answers_as_node() {
    let kind = sqlite::Sqlite;
    let check = |function: &str, port: &dyn Fn(&[Value]) -> Result<Value, Thrown>| {
        answers::check(MODULE, &format!("default.{function}"), |a| port(a));
    };
    check("validate", &|a| kinds::validate(&kind, a).map_err(Thrown::from));
    answers::check_marked_in_real_tmp(MODULE, "default.decide", |a, marking| {
        let environment = a.get(2).map(env).unwrap_or_default();
        let decided = decision_in(&kind, &a[0], &a[1], &environment, marking);
        Ok(kinds::node_gives_up(&a[0], &a[1], &decided).unwrap_or(decided))
    });
    check("agentSection", &|a| Ok(kind.agent_section(&object(&a[0])).into()));
    check("downMessage", &|a| {
        let state = a[1].as_str().expect("a state");
        Ok(kind.down_message(&object(&a[0]), state, &Opened::default()).into())
    });
    check("openingMessage", &|a| {
        Ok(kind.opening_message(&object(&a[0]), None).into())
    });
    // These name folders under /tmp, which is a link on macOS.
    answers::check_in_real_tmp(MODULE, "default.record", |a| Ok(kinds::record(&kind, a)));
    check("ruleWarnings", &|a| Ok(json!(kind.rule_warnings(&object(&a[0])))));
    check("tunnelProblem", &|a| Ok(json!(kind.tunnel_problem(&object(&a[0])))));
    answers::check_in_real_tmp(MODULE, "default.forCheck", |a| {
        let environment = env(&a[1]["env"]);
        let files = texts(&a[1]["secretFiles"]);
        let route = a[1]["route"].as_object();
        let ctx = ForCheckCtx {
            env: &environment,
            secret_files: &files,
            secret_files_problem: a[1]["secretFilesProblem"].as_str(),
            route,
        };
        Ok(match kind.for_check(&object(&a[0]), &ctx) {
            Ok(target) => json!({ "target": target }),
            Err(refusal) => json!({ "refusal": refusal }),
        })
    });
    check("wordPlaces", &|a| {
        let Some(places) = kind.word_places(&a[0]) else {
            return Ok(Value::Null);
        };
        let words: Vec<Value> = places
            .words
            .iter()
            .map(|w| json!({"at": w.at, "length": w.length, "kept": w.kept}))
            .collect();
        Ok(json!({"text": places.text, "words": words, "rawKept": places.raw_kept}))
    });
}

#[test]
fn the_functions_of_sqlite_answer_as_node() {
    let target = |value: &Value| -> Object { object(value) };
    answers::check(MODULE, "sqliteArgs", |a| {
        let run = a.get(1).map(object).unwrap_or_default();
        Ok(json!(sqlite::sqlite_args(&target(&a[0]), &run)))
    });
    answers::check(MODULE, "remoteWords", |a| {
        let run = a.get(1).map(object).unwrap_or_default();
        Ok(json!(sqlite::remote_words(&target(&a[0]), &run)))
    });
    answers::check_in_real_tmp(MODULE, "guardOf", |a| {
        let list = texts(&a[0]);
        Ok(json!(sqlite::guard_of(&list, &env(&a[1])).map_err(Thrown::from)?))
    });
    answers::check_in_real_tmp(MODULE, "fileProblem", |a| {
        let problem = sqlite::file_problem(&js::to_text(&a[0]), &texts(&a[1]));
        Ok(problem.map_or(Value::Null, |p| json!({"reason": p.reason, "short": p.short})))
    });
    answers::check(MODULE, "sqliteFindings", |a| {
        let text = a[0].as_str().expect("a statement");
        Ok(kinds::findings(&sqlite::sqlite_findings(text, &texts(&a[1]))))
    });
}
