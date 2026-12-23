//! The recorded answers of the Node version for src/kinds/engines/sql.js.

use ksp_base::allowlist::AllowError;
use ksp_base::answers::{self, Thrown};
use ksp_sql::engines::sql::{self, Dialect, Finding};
use serde_json::{Value, json};

const MODULE: &str = "kinds.engines.sql";

fn thrown(error: AllowError) -> Thrown {
    Thrown::with_short(error.message, error.short)
}

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().expect("a list");
    list.iter().map(|w| text(w).to_owned()).collect()
}

fn dialect(value: &Value) -> Dialect {
    Dialect::of(text(value)).expect("a dialect")
}

fn check(function: &str, mut port: impl FnMut(&[Value]) -> Result<Value, Thrown>) {
    answers::check(MODULE, function, |a| port(a));
}

#[test]
fn the_reader_answers_as_node() {
    check("readStatement", |a| {
        // Main 0.26.0 refuses this one of the answers, which were recorded before: a later line starts with "delimiter".
        if a[0] == "select 1\ndelimiter x" && a[1] == "mysql" {
            let refused = sql::read_statement("select 1\ndelimiter x", Dialect::Mysql).expect_err("refused");
            assert_eq!(refused.short, "client command line");
            return Ok(json!(["select", "1", "delimiter", "x"]));
        }
        let got = match a[0].as_str() {
            Some(statement) => sql::read_statement(statement, dialect(&a[1])),
            None => Err(sql::statement_not_text()),
        };
        got.map(|words| json!(words)).map_err(thrown)
    });
    check("splitRule", |a| {
        sql::split_rule(text(&a[0]), dialect(&a[1]))
            .map(|words| json!(words))
            .map_err(thrown)
    });
    check("statementTokens", |a| {
        sql::statement_tokens(text(&a[0]), dialect(&a[1]))
            .map(|words| json!(words))
            .map_err(thrown)
    });
    check("wordStarts", |a| {
        sql::word_starts(text(&a[0]), dialect(&a[1]))
            .map(|starts| json!(starts))
            .map_err(thrown)
    });
}

#[test]
fn the_matching_answers_as_node() {
    check("matchSqlWords", |a| {
        Ok(json!(sql::match_sql_words(&texts(&a[0]), &texts(&a[1]))))
    });
    check("namedStatementWords", |a| {
        let way = a
            .get(3)
            .and_then(Value::as_u64)
            .map_or(0, |n| usize::try_from(n).expect("a way"));
        sql::named_statement_words(&texts(&a[0]), text(&a[1]), dialect(&a[2]), way)
            .map(|named| json!(named))
            .map_err(thrown)
    });
    check("matchStatementRule", |a| {
        sql::match_statement_rule(&texts(&a[0]), text(&a[1]), dialect(&a[2]))
            .map(|matched| json!(matched))
            .map_err(thrown)
    });
}

#[test]
fn the_warnings_answer_as_node() {
    check("sqlRuleWarnings", |a| {
        sql::sql_rule_warnings(&texts(&a[0]), dialect(&a[1]))
            .map(|warnings| json!(warnings))
            .map_err(thrown)
    });
    check("starWarning", |a| Ok(json!(sql::star_warning(&texts(&a[0])))));
    check("nameHole", |a| Ok(json!(sql::name_hole(&texts(&a[0])))));
    check("moduleHole", |a| Ok(json!(sql::module_hole(&texts(&a[0])))));
    check("ruleStatement", |a| Ok(json!(sql::rule_statement(&texts(&a[0])))));
    check("patternCapitals", |a| {
        Ok(json!(sql::pattern_capitals(text(&a[0]), dialect(&a[1]))))
    });
    check("patternNumberName", |a| {
        Ok(json!(sql::pattern_number_name(text(&a[0]), dialect(&a[1]))))
    });
}

fn finding(value: &Value) -> Finding {
    let at = value["at"].as_array().expect("indexes").iter();
    Finding {
        at: at.map(|i| i.as_i64().expect("an index")).collect(),
        reason: text(&value["reason"]).to_owned(),
        short: text(&value["short"]).to_owned(),
        local_file: value["localFile"] == true,
    }
}

#[test]
fn the_words_of_the_kinds_answer_as_node() {
    check("judgeFindings", |a| {
        let findings: Vec<Finding> = a[0].as_array().expect("a list").iter().map(finding).collect();
        let named: Vec<bool> = a[1].as_array().expect("a list").iter().map(|n| n == true).collect();
        let judged = sql::judge_findings(&findings, &named);
        let refusal = judged.refusal.map(|r| json!({"reason": r.reason, "short": r.short}));
        let passed: Vec<Value> = judged
            .passed
            .iter()
            .map(|f| {
                let mut shown = json!({"at": f.at, "reason": f.reason, "short": f.short});
                if f.local_file {
                    shown["localFile"] = json!(true);
                }
                shown
            })
            .collect();
        Ok(json!({"refusal": refusal, "passed": passed}))
    });
    check("headWords", |a| Ok(json!(sql::head_words(&texts(&a[0])))));
    check("heldStart", |a| {
        Ok(match sql::held_start(&texts(&a[0])) {
            sql::Held::Not => json!(-1),
            sql::Held::Unsure => Value::Null,
            sql::Held::At(at) => json!(at),
        })
    });
    check("pairsAt", |a| {
        Ok(json!(sql::pairs_at(
            &texts(&a[0]),
            &refs(&texts(&a[1])),
            &refs(&texts(&a[2]))
        )))
    });
    check("plainName", |a| Ok(json!(sql::plain_name(text(&a[0])))));
    check("calledFunction", |a| {
        let got = sql::called_function(&texts(&a[0]), &refs(&texts(&a[1])), &refs(&texts(&a[2])));
        Ok(got.map_or_else(answers::undefined, Value::from))
    });
}

fn refs(texts: &[String]) -> Vec<&str> {
    texts.iter().map(String::as_str).collect()
}
