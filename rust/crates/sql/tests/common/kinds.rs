//! The recorded answers of one kind: every method of the default export of src/kinds/<name>/index.js.

#![allow(dead_code)]

use ksp_base::answers::{self, Thrown};
use ksp_base::checks::Checked;
use ksp_base::traits::{ForCheckCtx, Kind, Opened, RecordCtx, Tunnel, ValidateCtx};
use ksp_base::{Env, Object, allowlist, js};
use ksp_sql::engines::sql::{Dialect, Finding};
use ksp_sql::engines::sql_service::{self as service, Run};
use ksp_sql::{mysql, postgres, sqlite};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The object without its fields that are `undefined` in the JavaScript.
pub fn object(value: &Value) -> Object {
    let mut object = value.as_object().cloned().unwrap_or_default();
    object.retain(|_, value| !answers::is_undefined(value));
    object
}

pub fn env(value: &Value) -> Env {
    let vars = object(value).into_iter();
    vars.map(|(name, value)| (name, js::to_text(&value))).collect()
}

pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().expect("a list");
    list.iter().map(|t| t.as_str().expect("a text").to_owned()).collect()
}

pub fn validate(kind: &dyn Kind, a: &[Value]) -> Result<Value, String> {
    let reviewers = object(&a[2]["reviewers"]);
    let mut seen_ports = BTreeSet::new();
    let mut ctx = ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    let place = a[1].as_str().expect("a place");
    let checked = kind.validate(&object(&a[0]), place, &mut ctx);
    checked.map(Value::Object).map_err(|e| e.0)
}

/// The decision as the JavaScript of a brokered kind builds it: the trace of an allowed one before `run` and `argv`.
pub fn decision(kind: &dyn Kind, target: &Value, input: &Value, marking: bool) -> Value {
    decision_in(kind, target, input, &Env::default(), marking)
}

/// `decision` in the environment of the call.
pub fn decision_in(kind: &dyn Kind, target: &Value, input: &Value, env: &Env, marking: bool) -> Value {
    let decide = || kind.decide(&object(target), input, env);
    let decided = if marking { allowlist::marked(decide) } else { decide() };
    let mut out = object(&decided.to_json());
    for key in ["run", "argv"] {
        if let Some(value) = out.shift_remove(key) {
            out.insert(key.to_owned(), value);
        }
    }
    Value::Object(out)
}

fn places(kind: &dyn Kind, text: &Value) -> Value {
    let Some(places) = kind.word_places(text) else {
        return Value::Null;
    };
    let words: Vec<Value> = places
        .words
        .iter()
        .map(|w| json!({"at": w.at, "length": w.length, "kept": w.kept}))
        .collect();
    json!({"text": places.text, "words": words, "rawKept": places.raw_kept})
}

pub fn record(kind: &dyn Kind, a: &[Value]) -> Value {
    let mut extras = object(&a[0]);
    extras.shift_remove("kind");
    let target = object(&extras.shift_remove("target").unwrap_or_default());
    let tunnelled = extras.shift_remove("tunnel").is_some();
    let opened = Opened {
        target,
        extras,
        tunnel: tunnelled.then(|| Arc::new(Unused) as Arc<dyn Tunnel>),
        ..Opened::default()
    };
    let env = env(&a[1]["env"]);
    let files = a[1].get("secretFiles").map(texts).unwrap_or_default();
    let ctx = RecordCtx {
        env: &env,
        selected: &[],
        secret_files: &files,
        reviewed: a[1]["reviewed"] == true,
    };
    Value::Object(kind.record(&opened, &ctx))
}

pub fn secrets(kind: &dyn Kind, target: &Value) -> Value {
    let named = kind.secrets(&object(target));
    let mut out = json!({"env": named.env, "files": named.files});
    if !named.users.is_empty() {
        out["users"] = json!(named.users);
    }
    out
}

/// A block rule of the recorded calls that Node gives up on after 100 ms, so that it counts as matching, and that does
/// not match the statement, which has no "x": the difference of `regex(...)` rules in DIFFERENCES.md. None for any other
/// call; else Node's answer, after a look at ours, which is that of the rules.
pub fn node_gives_up(target: &Value, input: &Value, ours: &Value) -> Option<Value> {
    const SLOW: &str = "regex(select .*.*.*.*.*.*.*.*.*.*.*.*x)";
    let at = target["block"].as_array()?.iter().position(|rule| rule == SLOW)?;
    let statement = input
        .as_str()
        .filter(|s| s.len() > 300 && s.len() < 1000 && !s.contains('x'))?;
    assert_eq!(ours["allowed"], true, "{statement}");
    Some(json!({
        "allowed": false,
        "blocked": true,
        "reason": format!("blocked for this target: the rule block[{at}] {SLOW} took longer than 100 ms on this command, so it counts as matching"),
        "short": "blocked",
    }))
}

/// A tunnel that a record only has to be there.
struct Unused;

impl Tunnel for Unused {}

/// The methods that every SQL kind has; `opening` gives the message of a target with the bundle of the extra CAs.
/// The calls of rust/answers/ that main 0.26.0 answers otherwise: a later line of these mysql statements starts with
/// "delimiter". The answers were recorded before.
const DELIMITER_SINCE_0_26_0: [&str; 3] = [
    "insert into t\ndelimiter values (1)",
    "select 1\ndelimiter x",
    "select a,\ndelimiter from t",
];

/// For such a statement: that it is refused now, and the same statement with a space for the line break, which answers
/// as the recorded one did.
fn before_0_26_0(statement: &Value, decided: &Value) -> Option<Value> {
    let statement = statement.as_str().filter(|s| DELIMITER_SINCE_0_26_0.contains(s))?;
    assert_eq!(decided["short"], "client command line", "{statement:?}");
    Some(statement.replace('\n', " ").into())
}

pub fn check_kind(kind: &dyn Kind, module: &str) {
    let check = |function: &str, port: &dyn Fn(&[Value]) -> Result<Value, Thrown>| {
        answers::check(module, &format!("default.{function}"), |a| port(a));
    };
    check("validate", &|a| validate(kind, a).map_err(Thrown::from));
    answers::check_marked(module, "default.decide", |a, marking| {
        let decided = decision(kind, &a[0], &a[1], marking);
        if module == "kinds.mysql.index"
            && let Some(one_line) = before_0_26_0(&a[1], &decided)
        {
            return Ok(decision(kind, &a[0], &one_line, marking));
        }
        if let Some(node) = node_gives_up(&a[0], &a[1], &decided) {
            return Ok(node);
        }
        // A difference of DIFFERENCES.md: where a refusal stands on a word after the last one, the JavaScript throws
        // while it marks, and the port refuses without that mark.
        let ends = a[1]
            .as_str()
            .is_some_and(|s| s.ends_with(" to") || s.ends_with(" from"));
        if marking && ends && decided["short"] == "copy with a file or program" {
            return Err(Thrown::from("Cannot read properties of undefined (reading 'length')"));
        }
        Ok(decided)
    });
    check("agentSection", &|a| Ok(kind.agent_section(&object(&a[0])).into()));
    // Only the tests of postgres call downMessage.
    if module == "kinds.postgres.index" {
        check("downMessage", &|_| {
            Ok(kind.down_message(&Object::new(), "", &Opened::default()).into())
        });
    }
    check("hiddenForms", &|a| {
        Ok(json!(kind.hidden_forms(&object(&a[0]), &env(&a[1]))))
    });
    check("record", &|a| Ok(record(kind, a)));
    check("ruleWarnings", &|a| Ok(json!(kind.rule_warnings(&object(&a[0])))));
    check("secretFiles", &|a| {
        let targets: Vec<Object> = a[0].as_array().expect("a list").iter().map(object).collect();
        Ok(json!(kind.secret_files(&targets)))
    });
    check("secrets", &|a| Ok(secrets(kind, &a[0])));
    check("shownSecrets", &|a| Ok(json!(kind.shown_secrets(&object(&a[0])))));
    check("tunnelChecksCertificate", &|a| {
        Ok(kind.tunnel_checks_certificate(&object(&a[0])).into())
    });
    check("tunnelTo", &|a| {
        let secrets = a.get(1).map_or_else(Env::default, env);
        Ok(match kind.tunnel_to(&object(&a[0]), &secrets) {
            Ok(to) => to.into(),
            Err(error) => json!({ "error": error }),
        })
    });
    check("wordPlaces", &|a| Ok(places(kind, &a[0])));
}

/// The variables as an object in the order of `order`, then every other one.
pub fn environment(env: &Env, order: &[&str]) -> Value {
    let mut out = Object::new();
    for name in order.iter().copied().map(str::to_owned).chain(env.keys().cloned()) {
        if let Some(value) = env.get(&name) {
            out.insert(name, value.clone().into());
        }
    }
    Value::Object(out)
}

/// The answer of one call by its name, as random/kinds.mjs and cases/record.mjs write it.
pub fn run(kind: &dyn Kind, function: &str, a: &[Value]) -> Value {
    let value = match function {
        "decide" => decision_in(kind, &a[0], &a[1], &a.get(2).map_or_else(Env::default, env), false),
        "markedDecide" => decision_in(kind, &a[0], &a[1], &a.get(2).map_or_else(Env::default, env), true),
        "ruleWarnings" => json!(kind.rule_warnings(&object(&a[0]))),
        "agentSection" => kind.agent_section(&object(&a[0])).into(),
        "record" => match a[0].get("target") {
            Some(_) => record(kind, a),
            // The random calls give the target alone.
            None => record(
                kind,
                &[
                    json!({"target": a[0], "program": "/bin/client"}),
                    json!({"reviewed": false}),
                ],
            ),
        },
        "openingMessage" => kind
            .opening_message(&object(&a[0]), a.get(1).and_then(Value::as_str))
            .into(),
        "secrets" => secrets(kind, &a[0]),
        "shownSecrets" => json!(kind.shown_secrets(&object(&a[0]))),
        "hiddenForms" => json!(kind.hidden_forms(&object(&a[0]), &env(&a[1]))),
        "valueProblem" => json!(kind.value_problem(&object(&a[0]), &env(&a[1]), a[2]["tunnel"] == true)),
        "tunnelChecksCertificate" => kind.tunnel_checks_certificate(&object(&a[0])).into(),
        "tunnelProblem" => json!(kind.tunnel_problem(&object(&a[0]))),
        "tunnelTo" => match kind.tunnel_to(&object(&a[0]), &a.get(1).map_or_else(Env::default, env)) {
            Ok(to) => to.into(),
            // What the JavaScript throws, or the object that it gives.
            Err(error) if error.starts_with("Cannot read properties") => return json!({ "e": error }),
            Err(error) => json!({ "error": error }),
        },
        "wordPlaces" => {
            let Some(places) = kind.word_places(&a[0]) else {
                return json!({ "r": null });
            };
            let words: Vec<Value> = places
                .words
                .iter()
                .map(|w| json!({"at": w.at, "length": w.length, "kept": w.kept}))
                .collect();
            json!({"text": places.text, "words": words, "rawKept": places.raw_kept})
        }
        "validate" => match validate(kind, a) {
            Ok(target) => target,
            Err(error) => return json!({ "e": error }),
        },
        "postgresFindings" => findings(&postgres::postgres_findings(&texts(&a[0]))),
        "postgresServer" => match postgres::postgres_server(&js::to_text(&a[0])) {
            Some(server) => server.into(),
            None => return json!({}),
        },
        // The exported functions of engines/sql-service.js.
        "blockedStatement" => service::blocked_statement(&texts(&a[0]), &object(&a[1]), dialect(&a[2]))
            .map_or(Value::Null, |decision| decision.to_json()),
        "blockRuleWarnings" => json!(service::block_rule_warnings(&object(&a[0]), dialect(&a[1]))),
        "blockedLine" => json!(service::blocked_line(&object(&a[0])).into_iter().collect::<Vec<_>>()),
        "writesData" => service::writes_data(&texts(&a[0])).into(),
        "tlsFailure" => {
            let text = a[0].as_str().expect("a text");
            let (bundle, forward) = (a.get(2).and_then(Value::as_str), a.get(3).and_then(Value::as_str));
            service::tls_failure(text, &object(&a[1]), bundle, forward)
                .map_or(Value::Null, |f| json!({"error": f.error, "wayOut": f.way_out}))
        }
        "checkDbHost" => return thrown_or(service::check_db_host(Some(&a[0]), a[1].as_str().expect("a place"))),
        "checkDbName" => return thrown_or(service::check_db_name(Some(&a[0]), a[1].as_str().expect("a field"))),
        "checkReadOnly" => return thrown_or(service::check_read_only(a.first(), a[1].as_str().expect("a place"))),
        "checkSqlAllow" => {
            let (place, noun) = (a[1].as_str().expect("a place"), a[2].as_str().expect("a noun"));
            return thrown_or(service::check_sql_allow(&object(&a[0]), place, noun, dialect(&a[3])));
        }
        "checkSqlBlock" => {
            let place = a[1].as_str().expect("a place");
            return thrown_or(service::check_sql_block(&object(&a[0]), place, dialect(&a[2])));
        }
        "psqlInvocation" => psql(a),
        "downMessage" => kind
            .down_message(&object(&a[0]), a[1].as_str().unwrap_or_default(), &Opened::default())
            .into(),
        "forCheck" => for_check(kind, a),
        "sqliteArgs" => json!(sqlite::sqlite_args(
            &object(&a[0]),
            &a.get(1).map(object).unwrap_or_default()
        )),
        "remoteWords" => json!(sqlite::remote_words(
            &object(&a[0]),
            &a.get(1).map(object).unwrap_or_default()
        )),
        "guardOf" => json!(sqlite::guard_of(&texts(&a[0]), &a.get(1).map_or_else(Env::default, env)).expect("folders")),
        "fileProblem" => sqlite::file_problem(&js::to_text(&a[0]), &texts(&a[1]))
            .map_or(Value::Null, |p| json!({"reason": p.reason, "short": p.short})),
        "sqliteFindings" => findings(&sqlite::sqlite_findings(
            a[0].as_str().unwrap_or_default(),
            &texts(&a[1]),
        )),
        "mysqlFindings" => findings(&mysql::mysql_findings(&texts(&a[0]))),
        "mysqlRunOf" => Value::Object(mysql::mysql_run_of(
            &a[0].as_array().expect("a list").iter().map(finding).collect::<Vec<_>>(),
        )),
        "mysqlServer" => match mysql::mysql_server(&js::to_text(&a[0])) {
            Some(server) => server.into(),
            None => return json!({}),
        },
        "mysqlInvocation" => mysql_client(a),
        "mysqlTunnelProblem" => json!(mysql::mysql_tunnel_problem(&object(&a[0]))),
        "batchForms" => json!(mysql::batch_forms(&js::to_text(&a[0]))),
        other => panic!("unknown function {other}"),
    };
    json!({ "r": value })
}

/// The findings of a fixed list as the JavaScript writes them.
pub fn findings(findings: &[Finding]) -> Value {
    findings
        .iter()
        .map(|f| {
            let mut shown = json!({"at": f.at, "reason": f.reason, "short": f.short});
            if f.local_file {
                shown["localFile"] = json!(true);
            }
            shown
        })
        .collect()
}

/// `psqlInvocation` with the arguments of the JavaScript.
pub fn psql(a: &[Value]) -> Value {
    let options = &a[2];
    let tunnel = options.get("tunnel").filter(|t| !t.is_null()).map(|t| {
        (
            t["host"].as_str().expect("a host").to_owned(),
            u16::try_from(t["port"].as_u64().expect("a port")).expect("a port"),
        )
    });
    let empty = Object::new();
    let run = Run {
        password: options["password"].as_str(),
        timeout_ms: options["timeoutMs"].as_u64(),
        tunnel: tunnel.as_ref().map(|(host, port)| (host.as_str(), *port)),
        ca_bundle: options["caBundle"].as_str(),
        decided: options["run"].as_object().unwrap_or(&empty),
        probe: options["probe"] == true,
        startup_options: options["startupOptions"] != false,
    };
    let made = postgres::psql_invocation(&object(&a[0]), a[1].as_str().expect("a statement"), &run);
    // An environment has no order; the answers hold that of the JavaScript object.
    let order = [
        "PGPASSWORD",
        "PGCONNECT_TIMEOUT",
        "PGAPPNAME",
        "PGOPTIONS",
        "PGHOSTADDR",
        "PGSSLMODE",
        "PGSSLROOTCERT",
        "PGCHANNELBINDING",
        "PGREQUIREAUTH",
    ];
    json!({"fixedArgs": made.fixed_args, "words": made.words, "childEnv": environment(&made.child_env, &order)})
}

pub fn finding(value: &Value) -> Finding {
    let at = value["at"].as_array().expect("indexes").iter();
    Finding {
        at: at.map(|i| i.as_i64().expect("an index")).collect(),
        // What mysqlRunOf gets holds the mark alone.
        reason: value["reason"].as_str().unwrap_or_default().to_owned(),
        short: value["short"].as_str().unwrap_or_default().to_owned(),
        local_file: value["localFile"] == true,
    }
}

/// `mysqlInvocation` with the arguments of the JavaScript.
pub fn mysql_client(a: &[Value]) -> Value {
    let options = object(&a[2]);
    let tunnel = options.get("tunnel").filter(|t| !t.is_null()).map(|t| {
        (
            t["host"].as_str().expect("a host").to_owned(),
            u16::try_from(t["port"].as_u64().expect("a port")).expect("a port"),
        )
    });
    let empty = Object::new();
    let run = Run {
        password: options.get("password").and_then(Value::as_str),
        timeout_ms: options.get("timeoutMs").and_then(Value::as_u64),
        tunnel: tunnel.as_ref().map(|(host, port)| (host.as_str(), *port)),
        ca_bundle: options.get("caBundle").and_then(Value::as_str),
        decided: options.get("run").and_then(Value::as_object).unwrap_or(&empty),
        probe: false,
        startup_options: true,
    };
    let made = mysql::mysql_invocation(&object(&a[0]), a[1].as_str().expect("a statement"), &run);
    let paths: Object = made
        .folder_paths
        .iter()
        .map(|(name, file)| ((*name).to_owned(), (*file).into()))
        .collect();
    json!({
        "fixedArgs": made.fixed_args,
        "words": made.words,
        "childEnv": environment(&made.child_env, &["MYSQL_PWD"]),
        "folderPaths": paths,
    })
}

pub fn for_check(kind: &dyn Kind, a: &[Value]) -> Value {
    let environment = env(&a[1]["env"]);
    let files = texts(&a[1]["secretFiles"]);
    let ctx = ForCheckCtx {
        env: &environment,
        secret_files: &files,
        secret_files_problem: a[1]["secretFilesProblem"].as_str(),
        route: a[1]["route"].as_object(),
    };
    match kind.for_check(&object(&a[0]), &ctx) {
        Ok(target) => json!({ "target": target }),
        Err(refusal) => json!({ "refusal": refusal }),
    }
}

fn dialect(value: &Value) -> Dialect {
    Dialect::of(value.as_str().expect("a dialect")).expect("a dialect")
}

/// The answer of a check of the inventory as cases/record.mjs writes it: the value, or the text that is thrown.
fn thrown_or<T: Into<Value>>(checked: Checked<T>) -> Value {
    match checked {
        Ok(value) => json!({ "r": value.into() }),
        // An exported function is recorded with the message, the short text and the place.
        Err(error) => json!({ "e": [error.0, null, null] }),
    }
}
