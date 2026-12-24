//! The recorded answers of the Node version for src/kinds/mssql/.

use flate2::read::GzDecoder;
use ksp_base::answers;
use ksp_base::command::Output;
use ksp_base::js;
use ksp_sql::mssql::{self, Mssql, marker, statements};
use serde_json::{Value, json};
use std::io::Read;

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{env, object, texts};

const MARKER: &str = "kinds.mssql.marker";

#[test]
fn the_marker_answers_as_node() {
    answers::check(MARKER, "passed", |a| {
        let code = a[0]["exitCode"]
            .as_i64()
            .map(|code| i32::try_from(code).expect("a code"));
        let passed = code.is_some_and(|code| marker::passed(code, &js::to_text(&a[0]["stdout"])));
        Ok(Value::from(passed))
    });
    answers::check(MARKER, "cleanStdout", |a| {
        Ok(marker::clean_stdout(js::to_text(&a[0])).into())
    });
}

/// The word lists of mssql/statements.mjs: what statements.js and mssqlWriting say of each.
#[test]
fn random_word_lists_are_judged_as_node_judges_them() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mssql/statements.jsonl.gz");
    let mut lines = String::new();
    GzDecoder::new(std::fs::File::open(file).expect("the cases"))
        .read_to_string(&mut lines)
        .expect("a gzip file");
    let mut count = 0;
    let mut own = 0;
    for line in lines.lines() {
        let case = js::parse(line).expect("a case");
        let words: Vec<String> = case["words"]
            .as_array()
            .expect("words")
            .iter()
            .map(js::to_text)
            .collect();
        let second = statements::second_statements(&words);
        assert_eq!(json!(statements::statements_at(&words)), case["at"], "{line}");
        assert_eq!(json!(second), case["second"], "{line}");
        assert_eq!(json!(mssql::mssql_writing(&words)), case["writing"], "{line}");
        count += 1;
        own += usize::from(second.len() < statements::statements_at(&words).len().saturating_sub(1));
    }
    assert_eq!(count, 6000);
    // Many lists hold words of the first statement, which pass.
    assert!(own > 100, "{own}");
}

const MODULE: &str = "kinds.mssql.index";

#[test]
fn the_kind_answers_as_node() {
    let kind = Mssql;
    kinds::check_kind(&kind, MODULE);
    answers::check(MODULE, "default.openingMessage", |a| {
        let bundle = a.get(1).and_then(|ctx| ctx["extraCaBundle"].as_str());
        let platform = a.get(2).and_then(Value::as_str).unwrap_or("linux");
        Ok(kind.opening_message_on(&object(&a[0]), bundle, platform).into())
    });
    answers::check(MODULE, "default.valueProblem", |a| {
        let platform = a.get(3).and_then(Value::as_str).unwrap_or("linux");
        Ok(json!(kind.value_problem_on(
            &object(&a[0]),
            &env(&a[1]),
            a[2]["tunnel"] == true,
            platform
        )))
    });
    answers::check(MODULE, "default.forCheck", |a| {
        let platform = a.get(2).and_then(Value::as_str).unwrap_or("linux");
        Ok(match kind.for_check_on(&object(&a[0]), platform) {
            Ok(target) => json!({ "target": target }),
            Err(refusal) => json!({ "refusal": refusal }),
        })
    });
}

#[test]
fn the_functions_of_mssql_answer_as_node() {
    answers::check(MODULE, "mssqlPrintedForms", |a| {
        Ok(json!(mssql::mssql_printed_forms(&js::to_text(&a[0]))))
    });
    answers::check(MODULE, "mssqlServer", |a| {
        let server = mssql::mssql_server(&js::to_text(&a[0]));
        Ok(server.map_or_else(answers::undefined, Value::from))
    });
    answers::check(MODULE, "mssqlWriting", |a| {
        let writing = mssql::mssql_writing(&texts(&a[0]));
        Ok(writing.map_or_else(answers::undefined, Value::from))
    });
    answers::check(MODULE, "sqlcmdFailure", |a| {
        let text = |key: &str| a[0][key].as_str().unwrap_or_default().to_owned();
        let result = Output {
            exit_code: a[0]["exitCode"].as_i64().and_then(|code| i32::try_from(code).ok()),
            stdout: text("stdout"),
            stderr: text("stderr"),
            ..Output::default()
        };
        let failure = mssql::sqlcmd_failure(&result, &object(&a[1]));
        Ok(failure.map_or(Value::Null, |f| json!({"error": f.error, "wayOut": f.way_out})))
    });
    answers::check(MODULE, "sqlcmdVersion", |a| {
        Ok(mssql::sqlcmd_version(&js::to_text(&a[0])).into())
    });
}
