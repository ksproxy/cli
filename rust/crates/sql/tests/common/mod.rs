//! The functions of src/kinds/engines/sql.js as the tests call them by name, with the answer as record.mjs writes it.

#![allow(dead_code)]

use ksp_base::allowlist::{self, AllowError};
use ksp_base::{Env, Object, js};
use ksp_sql::engines::sql::{self, Dialect};
use ksp_sql::engines::{sql_connection, sql_service};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

pub fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().expect("a list");
    list.iter().map(|w| text(w).to_owned()).collect()
}

pub fn dialect(value: &Value) -> Dialect {
    Dialect::of(text(value)).expect("a dialect")
}

/// The dialect of a call that may leave it out; Node then reads the words as those of no dialect in particular.
fn dialect_or_none(args: &[Value], at: usize) -> Dialect {
    args.get(at)
        .filter(|name| name.is_string())
        .map_or(Dialect::Postgres, dialect)
}

fn object(value: &Value) -> &Object {
    value.as_object().expect("a target")
}

/// The fixed list and the word that writes of random/reader.mjs.
fn listed(words: &[String]) -> Vec<sql::Finding> {
    let found = sql::tsql_statements_at(words).into_iter();
    found
        .map(|at| sql::Finding {
            reason: format!("\"{}\" begins a statement", words[at[0]]),
            short: "listed".to_owned(),
            local_file: false,
            at: at.into_iter().map(|i| i64::try_from(i).expect("a place")).collect(),
        })
        .collect()
}

fn writing(words: &[String]) -> Option<String> {
    words.first().filter(|word| *word != "select").cloned()
}

fn answer<T: Into<Value>>(got: Result<T, AllowError>) -> Value {
    match got {
        Ok(value) => json!({ "r": value.into() }),
        Err(e) => json!({ "e": [e.message, e.short, e.at] }),
    }
}

pub fn run(function: &str, a: &[Value]) -> Value {
    match function {
        "readStatement" => answer(match a[0].as_str() {
            Some(statement) => sql::read_statement(statement, dialect(&a[1])),
            None => Err(sql::statement_not_text()),
        }),
        "splitRule" => answer(sql::split_rule(text(&a[0]), dialect(&a[1]))),
        "statementTokens" => answer(sql::statement_tokens(text(&a[0]), dialect(&a[1])).map(|t| json!(t))),
        "wordStarts" => answer(sql::word_starts(text(&a[0]), dialect(&a[1]))),
        "namedStatementWords" => {
            let way = a
                .get(3)
                .and_then(Value::as_u64)
                .map_or(0, |n| usize::try_from(n).expect("a way"));
            answer(sql::named_statement_words(&texts(&a[0]), text(&a[1]), dialect(&a[2]), way).map(|n| json!(n)))
        }
        "matchSqlWords" => {
            json!({ "r": sql::match_sql_words(&texts(&a[0]), &texts(&a[1]), dialect_or_none(a, 2)) })
        }
        "valueLength" => {
            let at = usize::try_from(a[1].as_u64().expect("a place")).expect("a place");
            json!({ "r": sql::value_length(&texts(&a[0]), at, dialect_or_none(a, 2)) })
        }
        "tsqlStatementsAt" => json!({ "r": sql::tsql_statements_at(&texts(&a[0])) }),
        "forUpdateAt" => json!({ "r": sql::for_update_at(&texts(&a[0])) }),
        "sequenceNextAt" => json!({ "r": sql::sequence_next_at(&texts(&a[0])) }),
        "inlineRoutineAt" => json!({ "r": sql::inline_routine_at(&texts(&a[0])) }),
        "blockedStatement" => {
            let blocked = sql_service::blocked_statement(&texts(&a[0]), object(&a[1]), dialect(&a[2]));
            json!({ "r": blocked.map(|decision| decision.to_json()) })
        }
        "decideStatement" => {
            let words = texts(&a[0]);
            let judged = sql_service::decide_statement(&words, object(&a[1]), &listed(&words), writing, dialect(&a[2]));
            json!({ "r": judged.decision.to_json() })
        }
        "statementFieldWarnings" => {
            json!({ "r": sql_service::statement_field_warnings(object(&a[0]), listed, writing, dialect(&a[1])) })
        }
        "firstInBrackets" => match sql::first_in_brackets(&texts(&a[0])) {
            Some(word) => json!({ "r": word }),
            None => json!({}),
        },
        "sqlRuleWarnings" => answer(sql::sql_rule_warnings(&texts(&a[0]), dialect(&a[1]))),
        "sqlBlockRuleWarnings" => answer(sql::sql_block_rule_warnings(&texts(&a[0]), dialect(&a[1]))),
        "widePattern" => json!({ "r": sql::wide_pattern(text(&a[0])) }),
        "patternNumberName" => json!({ "r": sql::pattern_number_name(text(&a[0]), dialect(&a[1])) }),
        "patternCapitals" => json!({ "r": sql::pattern_capitals(text(&a[0]), dialect(&a[1])) }),
        "matchStatementRule" => answer(sql::match_statement_rule(&texts(&a[0]), text(&a[1]), dialect(&a[2]))),
        "starWarning" => json!({ "r": sql::star_warning(&texts(&a[0])) }),
        "nameHole" => json!({ "r": sql::name_hole(&texts(&a[0])) }),
        "moduleHole" => json!({ "r": sql::module_hole(&texts(&a[0])) }),
        "ruleStatement" => json!({ "r": sql::rule_statement(&texts(&a[0])) }),
        "headWords" => json!({ "r": sql::head_words(&texts(&a[0])) }),
        "heldStart" => json!({ "r": match sql::held_start(&texts(&a[0])) {
            sql::Held::Not => json!(-1),
            sql::Held::Unsure => Value::Null,
            sql::Held::At(at) => json!(at),
        }}),
        "pairsAt" => json!({ "r": sql::pairs_at(&texts(&a[0]), &refs(&texts(&a[1])), &refs(&texts(&a[2]))) }),
        "plainName" => json!({ "r": sql::plain_name(text(&a[0])) }),
        "calledFunction" => match sql::called_function(&texts(&a[0]), &refs(&texts(&a[1])), &refs(&texts(&a[2]))) {
            Some(name) => json!({ "r": name }),
            None => json!({}),
        },
        "calledFunctions" => {
            let columns = a.get(3).filter(|v| !v.is_null()).map(texts);
            let columns = columns.as_deref().map(refs);
            let (words, names, prefixes) = (texts(&a[0]), texts(&a[1]), texts(&a[2]));
            let called = sql::called_functions(&words, &refs(&names), &refs(&prefixes), columns.as_deref());
            let listed: Vec<Value> = called
                .into_iter()
                .map(|(name, at)| json!({ "name": name, "at": at }))
                .collect();
            json!({ "r": listed })
        }
        "judgeFindings" => {
            let findings: Vec<sql::Finding> = a[0].as_array().expect("a list").iter().map(finding).collect();
            let named: Vec<bool> = a[1].as_array().expect("a list").iter().map(|n| n == true).collect();
            let judged = sql::judge_findings(&findings, &named);
            let refusal = judged.refusal.map(|r| {
                let mut shown = json!({ "reason": r.reason, "short": r.short });
                if let Some(at) = r.at {
                    shown["at"] = json!(at);
                }
                shown
            });
            let passed: Vec<Value> = judged
                .passed
                .iter()
                .map(|f| {
                    let mut shown = json!({ "at": f.at, "reason": f.reason, "short": f.short });
                    if f.local_file {
                        shown["localFile"] = json!(true);
                    }
                    shown
                })
                .collect();
            json!({ "r": { "refusal": refusal, "passed": passed } })
        }
        "connectionOf" => {
            let tunnel = a.get(2).is_some_and(|context| context["tunnel"] == true);
            let target = a[0].as_object().expect("a target");
            match sql_connection::connection_of(target, &env(&a[1]), tunnel) {
                Err(error) => json!({ "r": { "error": error } }),
                Ok(made) => {
                    let mut shown = json!({ "target": made.target });
                    if let Some(password) = made.password {
                        shown["password"] = password.into();
                    }
                    if !made.notes.is_empty() {
                        shown["notes"] = json!(made.notes);
                    }
                    json!({ "r": shown })
                }
            }
        }
        "namedAddress" => {
            json!({ "r": sql_connection::named_address(a[0].as_object().expect("a target"), a.get(1).and_then(Value::as_str).unwrap_or("database")) })
        }
        other => panic!("unknown function {other}"),
    }
}

fn refs(texts: &[String]) -> Vec<&str> {
    texts.iter().map(String::as_str).collect()
}

fn finding(value: &Value) -> sql::Finding {
    let at = value["at"].as_array().expect("indexes").iter();
    sql::Finding {
        at: at.map(|i| i.as_i64().expect("an index")).collect(),
        reason: text(&value["reason"]).to_owned(),
        short: text(&value["short"]).to_owned(),
        local_file: value["localFile"] == true,
    }
}

/// Runs every line [function, arguments as JSON texts, answer as a JSON text] of a file, plain or packed, through
/// `run`: how many there were, how many statements were read, and the first that answer otherwise.
pub fn replay(file: &Path, count: &mut u64, read: &mut u64, wrong: &mut Vec<String>) {
    let open = std::fs::File::open(file).expect("the file");
    let lines: Box<dyn Read> = if file.extension().is_some_and(|e| e == "gz") {
        Box::new(flate2::read::MultiGzDecoder::new(open))
    } else {
        Box::new(open)
    };
    for line in BufReader::new(lines).lines() {
        let line = line.expect("a line");
        if line.is_empty() {
            continue;
        }
        let case = js::parse(&line).expect("JSON");
        let args: Vec<Value> = texts(&case[1])
            .iter()
            .map(|a| js::parse(a).expect("an argument"))
            .collect();
        // A call of judgeFindings that was made while the rule tester marks has the places in its answer.
        let marking = case[0] == "judgeFindings" && text(&case[2]).contains("\"refusal\":{") && {
            let answer = js::parse(text(&case[2])).expect("an answer");
            answer["r"]["refusal"].get("at").is_some()
        };
        let got = if marking {
            allowlist::marked(|| run(text(&case[0]), &args))
        } else {
            run(text(&case[0]), &args)
        };
        *count += 1;
        *read += u64::from(case[0] == "readStatement" && got.get("r").is_some());
        let got = js::stringify(&got);
        if got != text(&case[2]) && wrong.len() < 20 {
            wrong.push(format!("{line}\n  here: {got}"));
        }
    }
}

pub fn env(value: &Value) -> Env {
    let vars = value.as_object().expect("the variables").iter();
    vars.map(|(name, value)| (name.clone(), js::to_text(value))).collect()
}
