//! test/sql-service-choices.test.js: what a kind on the shared SQL kind may choose, proved with kinds that exist only
//! here and a stand-in client.

use ksp_base::checks::{Checked, InventoryError};
use ksp_base::command::Output;
use ksp_base::traits::{Detail, Kind, Names, Opened, RecordCtx, Tool};
use ksp_base::{Env, Object};
use ksp_sql::engines::sql::{Dialect, Finding};
use ksp_sql::engines::sql_service::{Ask, Failure, Invocation, NOT_HELD, Run, SqlKind, SqlService, Tls, tls_failure};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::time::Duration;

#[path = "common/client.rs"]
mod client;
#[path = "choices/relay.rs"]
mod relay;
use client::{Client, target};

const PASSWORD: &str = "pa\"ss word";

fn quoted(password: &str) -> String {
    password.replace('"', "\"\"")
}

/// The stand-in: it keeps the arguments, the environment, the standard input, the files of its folder with their mode and
/// the folder; a question for the banner gets one, the input "no tls" says that the server has none, a host that starts
/// with "named" fails with a text that names the service, and else it says what `out`, `err` and `code` hold.
fn script(client: &Client) {
    let dir = &client.dir;
    let script = format!(
        r#"#!/bin/bash
d='{dir}'
echo start >> "$d/starts"
host=''; port=''; while [ $# -gt 0 ]; do printf '%s\n' "$1" >> "$d/args"; [ "$1" = --host ] && host="$2"; [ "$1" = --port ] && port="$2"; shift; done
env > "$d/env"; pwd > "$d/cwd"
: > "$d/files"
for f in *; do [ -e "$f" ] && {{ printf '%s %s\n' "$(ls -l "$f" | cut -c1-10)" "$f" >> "$d/files"; cat "$f" >> "$d/files"; }}; done
input="$(cat)"; printf '%s\n' "$input" > "$d/input"; printf '%s\n' "$input" >> "$d/asked"
[ -e "$d/sleep" ] && {{ cat "$d/out" 2>/dev/null; echo $$ > "$d/pid"; exec sleep 120; }}
case "$host" in named*) echo "cannot open $SQLISH_SERVICE" >&2; exit 1;; esac
case "$input" in
  'ping '*) i=0; while [ $i -lt ${{input#ping }} ]; do exec 3<>"/dev/tcp/$host/$port"; printf ping >&3; cat <&3; echo; exec 3>&-; i=$((i+1)); done; exit 0;;
  'no tls') echo 'server does not support SSL' >&2; exit 1;;
  *'v$version'*) printf 'BANNER\n------\nBanner of oracleish\n'; exit 0;;
esac
cat "$d/out" 2>/dev/null; cat "$d/err" >&2 2>/dev/null
exit "$(cat "$d/code" 2>/dev/null || echo 0)"
"#
    );
    std::fs::write(&client.program, script).expect("the stand-in");
}

type Invoke = fn(&Object, &str, &Run<'_>) -> Invocation;
type Writing = fn(&[String]) -> Option<String>;

fn plain(target: &Object, statement: &str, _: &Run<'_>) -> Invocation {
    Invocation {
        fixed_args: vec!["--host".into(), text(target, "host")],
        input: Some(statement.as_bytes().to_vec()),
        ..Invocation::default()
    }
}

fn scripted(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
    let password = quoted(run.password.unwrap_or_default());
    let user = text(target, "user");
    Invocation {
        fixed_args: vec!["--host".into(), text(target, "host")],
        child_env: Env::from([("SQLISH_SERVICE".to_owned(), text(target, "service"))]),
        input: Some(format!("connect {user}/\"{password}\"\n{statement};\nexit\n").into_bytes()),
        files: vec![("sqlish-creds", format!("password=\"{password}\"\n"))],
        ..Invocation::default()
    }
}

fn text(target: &Object, key: &str) -> String {
    target.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

static PLAIN_NAMES: Names = Names {
    key: "plainsql",
    flag: None,
    label: "plq",
    word: "plainsql",
    noun: "plainsql target",
    count_noun: "plainsql target(s)",
};
static CHOSEN_NAMES: Names = Names {
    key: "sqlish",
    flag: None,
    label: "slq",
    word: "sqlish",
    noun: "sqlish target",
    count_noun: "sqlish target(s)",
};
static TOOL: Tool = Tool {
    name: "plainsql_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

/// A kind made of the choices that a test gives; without one, that of the trait.
#[derive(Clone)]
struct Test {
    chosen: bool,
    invocation: Invoke,
    tls: Option<Tls>,
    error_on_stdout: bool,
    passed: Option<fn(i32, &str, &str) -> bool>,
    clean: fn(String) -> String,
    writing: Option<Writing>,
    open_failure: Option<fn(&Output, &Object) -> Option<Failure>>,
    at_open: bool,
    check_user: bool,
    doctor_query: Option<&'static str>,
    env_folder: bool,
    text_line: bool,
    relayed: bool,
    both_streams: bool,
    advice: bool,
}

const PLAIN: Test = Test {
    chosen: false,
    invocation: plain,
    tls: None,
    error_on_stdout: false,
    passed: None,
    clean: |stdout| stdout,
    writing: None,
    open_failure: None,
    at_open: false,
    check_user: false,
    doctor_query: None,
    env_folder: false,
    text_line: false,
    relayed: false,
    both_streams: false,
    advice: false,
};

const CHOSEN: Test = Test {
    chosen: true,
    invocation: scripted,
    tls: Some(Tls {
        modes: &["verify", "require"],
        by_default: "require",
        with_ca_file: "verify",
    }),
    env_folder: true,
    ..PLAIN
};

const OFF: Tls = Tls {
    modes: &["verify", "require"],
    by_default: "off",
    with_ca_file: "verify",
};

impl SqlKind for Test {
    fn names(&self) -> &'static Names {
        if self.chosen { &CHOSEN_NAMES } else { &PLAIN_NAMES }
    }
    fn tool(&self) -> &'static Tool {
        &TOOL
    }
    fn title(&self) -> &'static str {
        "Plain SQL"
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn dialect(&self) -> Dialect {
        Dialect::Postgres
    }
    fn default_port(&self) -> u16 {
        1000
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn findings(&self, _: &[String]) -> Vec<Finding> {
        Vec::new()
    }
    fn program(&self, _: &Object, env: &Env) -> String {
        env.get("SQLISH_BIN").cloned().unwrap_or_default()
    }
    fn invocation(&self, target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        (self.invocation)(target, statement, run)
    }
    fn server_of(&self, value: &str) -> Option<&'static str> {
        (value == "------").then_some("second line")
    }
    fn server_in(&self, stdout: &str) -> Option<&'static str> {
        if self.chosen {
            stdout.contains("Banner of oracleish").then_some("oracleish")
        } else {
            ksp_sql::engines::sql_service::second_line(stdout).and_then(|line| self.server_of(line))
        }
    }
    fn version_query(&self) -> &'static str {
        if self.chosen {
            "select banner from v$version"
        } else {
            "select version()"
        }
    }
    fn doctor_query(&self) -> &'static str {
        self.doctor_query.unwrap_or("select 1")
    }
    fn database_key(&self) -> &'static str {
        if self.chosen { "service" } else { "database" }
    }
    fn check_database(&self, value: Option<&Value>, at: &str) -> Checked<Value> {
        if !self.chosen {
            return ksp_sql::engines::sql_service::check_db_name(value, at).map(Value::from);
        }
        match value.and_then(Value::as_str) {
            Some(name) if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase()) => Ok(name.into()),
            _ => Err(InventoryError(format!("{at}: must be small letters"))),
        }
    }
    fn check_user(&self, value: Option<&Value>, at: &str) -> Checked<String> {
        if !self.check_user {
            return ksp_sql::engines::sql_service::check_db_name(value, at);
        }
        match value.and_then(Value::as_str) {
            Some(name) if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic() || c == '"' || c == '#') => {
                Ok(name.to_owned())
            }
            _ => Err(InventoryError(format!("{at}: must be letters, \"#\" and quotes"))),
        }
    }
    fn tls(&self) -> Tls {
        self.tls.unwrap_or(ksp_sql::engines::sql_service::TLS)
    }
    fn read_only_setting(&self) -> bool {
        !self.chosen
    }
    fn not_holding(&self) -> &'static [&'static str] {
        if self.chosen { &["oracleish"] } else { &[] }
    }
    fn printed_forms(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn written_forms(&self, password: &str) -> Vec<String> {
        if self.chosen {
            vec![quoted(password)]
        } else {
            Vec::new()
        }
    }
    fn program_env(&self, folder: &str) -> Env {
        if self.env_folder {
            Env::from([("LD_LIBRARY_PATH".to_owned(), folder.to_owned())])
        } else {
            Env::new()
        }
    }
    fn error_text<'a>(&self, result: &'a Output) -> Cow<'a, str> {
        if self.both_streams {
            format!("authentication failed\n{}{}", result.stderr, result.stdout).into()
        } else if self.error_on_stdout {
            result.stdout.as_str().into()
        } else {
            result.stderr.as_str().into()
        }
    }
    fn doctor_advice<'a>(
        &'a self,
        _: ksp_sql::engines::sql_service::ClientCheck<'a>,
        result: &'a Output,
    ) -> ksp_base::traits::Boxed<'a, Option<String>> {
        let line = result.stdout.lines().next().filter(|_| self.advice).map(str::to_owned);
        Box::pin(async move { line })
    }
    fn passed(&self, exit_code: i32, stdout: &str, stderr: &str) -> Option<bool> {
        self.passed.map(|passed| passed(exit_code, stdout, stderr))
    }
    fn clean_stdout(&self, stdout: String) -> String {
        (self.clean)(stdout)
    }
    fn writing(&self, words: &[String]) -> Option<String> {
        match self.writing {
            Some(writing) => writing(words),
            None => ksp_sql::engines::sql_service::first_writing(words, self.dialect()),
        }
    }
    fn text_line(&self, target: &Object) -> String {
        if self.text_line {
            format!("- Text of {}.", text(target, "name"))
        } else {
            ksp_sql::engines::sql_service::TEXT_LINE.to_owned()
        }
    }
    fn open_failure(&self, result: &Output, target: &Object) -> Option<Failure> {
        self.open_failure.and_then(|failure| failure(result, target))
    }
    fn at_open<'a>(&'a self, ask: &'a dyn Ask, _: &'a Object) -> ksp_base::traits::Boxed<'a, Option<Value>> {
        Box::pin(async move {
            if !self.at_open {
                return None;
            }
            let result = ask.ask("select more", Duration::from_secs(10)).await;
            Some(json!({ "code": result.exit_code, "said": result.stdout.lines().next().unwrap_or_default() }))
        })
    }
    fn notes(&self) -> Vec<String> {
        Vec::new()
    }
    fn relay(&self, target: &Object) -> bool {
        self.relayed && text(target, "tls") != "prefer"
    }
}

fn entry(more: Value) -> Value {
    let mut entry = json!({
        "name": "shop", "host": "db.internal", "user": "agent_ro", "passwordEnv": "SHOP_DB_PASSWORD",
        "allow": ["select ..."],
    });
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        entry[key] = value;
    }
    entry
}

fn kind(test: Test) -> SqlService<Test> {
    SqlService(test)
}

fn chosen_target(more: Value) -> Object {
    let mut all = json!({"service": "shop"});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        all[key] = value;
    }
    target(&kind(CHOSEN), entry(all))
}

fn plain_target(test: Test, more: Value) -> Object {
    let mut all = json!({"database": "shop"});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        all[key] = value;
    }
    target(&kind(test), entry(all))
}

fn refusal(test: Test, entry: Value) -> String {
    let entry = entry.as_object().cloned().unwrap_or_default();
    let reviewers = Object::new();
    let mut seen_ports = std::collections::BTreeSet::new();
    let mut ctx = ksp_base::traits::ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    kind(test)
        .validate(&entry, "entry \"shop\"", &mut ctx)
        .expect_err("refused")
        .0
}

fn setup() -> (Client, Env) {
    let mut client = Client::new("sqlish", "SQLISH_BIN");
    script(&client);
    client.env.insert("PATH".to_owned(), "/usr/bin:/bin".to_owned());
    (
        client,
        Env::from([("SHOP_DB_PASSWORD".to_owned(), PASSWORD.to_owned())]),
    )
}

fn read(client: &Client, name: &str) -> String {
    std::fs::read_to_string(format!("{}/{name}", client.dir)).unwrap_or_default()
}

fn opened(client: &Client, target: &Object, extras: Value) -> Opened {
    let mut with = target.clone();
    with.insert("program".to_owned(), client.program.clone().into());
    Opened {
        target: with,
        extras: extras.as_object().cloned().unwrap_or_default(),
        ..Opened::default()
    }
}

async fn call(
    kind: &SqlService<Test>,
    client: &Client,
    target: &Object,
    secrets: &Env,
    input: &str,
) -> ksp_base::traits::Performed {
    let opened = opened(client, target, json!({}));
    let input = Value::from(input);
    let decided = kind.decide(&opened.target, &json!("select 1"), &Env::new());
    let ctx = client.call_ctx(secrets, &input, &opened);
    kind.perform(&opened.target, &decided, ctx).await.expect("a run")
}

#[tokio::test]
async fn a_kind_asks_its_own_question_at_open_and_reads_the_whole_answer() {
    let (client, secrets) = setup();
    let chosen = kind(CHOSEN);
    let target = chosen_target(json!({}));
    let opened = chosen.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.extras["server"], "oracleish");
    assert_eq!(opened.notes, [NOT_HELD]);
}

#[tokio::test]
async fn without_its_own_question_a_kind_asks_select_version_and_reads_the_second_line() {
    let (client, secrets) = setup();
    client.put("out", "version\n------\n");
    let plain = kind(PLAIN);
    let opened = plain
        .open(&plain_target(PLAIN, json!({})), client.open_ctx(&secrets))
        .await
        .expect("open");
    assert_eq!(read(&client, "asked"), "select version()\n");
    assert_eq!(opened.extras["server"], "second line");
}

#[test]
fn a_kind_names_the_field_of_the_database_and_checks_its_value() {
    let target = chosen_target(json!({}));
    assert_eq!(target["service"], "shop");
    assert!(!target.contains_key("database"));
    assert_eq!(
        refusal(CHOSEN, entry(json!({"service": "Shop"}))),
        "entry \"shop\": service: must be small letters"
    );
    assert!(refusal(CHOSEN, entry(json!({"database": "shop"}))).contains("unknown key \"database\""));
    assert_eq!(
        kind(CHOSEN).opening_message(&target, None),
        "agent_ro@db.internal:1000/shop, read-only, TLS require"
    );
    assert!(refusal(PLAIN, entry(json!({"database": "-x"}))).contains("database: must be 1 to 63 letters"));
    assert!(refusal(PLAIN, entry(json!({"service": "shop"}))).contains("unknown key \"service\""));
    let mut from_variable = entry(json!({"service": "shop", "userEnv": "SHOP_DB_USER"}));
    from_variable.as_object_mut().unwrap().shift_remove("user");
    let target = client::target(&kind(CHOSEN), from_variable);
    assert_eq!(
        kind(CHOSEN).opening_message(&target, None),
        "user from SHOP_DB_USER at db.internal:1000/shop, read-only, TLS require"
    );
}

#[tokio::test]
async fn a_name_of_the_database_that_holds_the_word_certificate_is_no_tls_failure() {
    let (client, secrets) = setup();
    let target = chosen_target(json!({"host": "named.internal", "service": "certificateshop", "tls": "verify"}));
    kind(CHOSEN)
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect("open");
    assert!(client.said.lock().unwrap().is_empty());
}

#[test]
fn a_kind_with_no_connection_string_takes_no_uri_env() {
    let with = entry(json!({"service": "shop", "uriEnv": "SHOP_DB_URI"}));
    assert!(refusal(CHOSEN, with.clone()).contains("unknown key \"uriEnv\""));
    let mut with = with;
    let fields = with.as_object_mut().unwrap();
    fields.shift_remove("user");
    fields.insert("userEnv".to_owned(), "SHOP_DB_USER".into());
    assert!(refusal(CHOSEN, with).contains("unknown key \"uriEnv\""));
}

#[test]
fn a_kind_chooses_the_values_of_tls_and_the_default_with_and_without_a_ca_file() {
    assert_eq!(chosen_target(json!({}))["tls"], "require");
    assert_eq!(chosen_target(json!({"caFile": "/etc/ca.pem"}))["tls"], "verify");
    assert_eq!(chosen_target(json!({"tls": "verify"}))["tls"], "verify");
    assert_eq!(
        refusal(CHOSEN, entry(json!({"service": "shop", "tls": "prefer"}))),
        "entry \"shop\": tls: must be \"verify\" or \"require\""
    );
    let one = Test {
        tls: Some(Tls {
            modes: &["verify"],
            by_default: "verify",
            with_ca_file: "verify",
        }),
        ..PLAIN
    };
    assert_eq!(
        refusal(one, entry(json!({"database": "shop", "tls": "require"}))),
        "entry \"shop\": tls: must be \"verify\""
    );
    assert_eq!(plain_target(PLAIN, json!({}))["tls"], "prefer");
    assert_eq!(
        refusal(PLAIN, entry(json!({"database": "shop", "tls": "off"}))),
        "entry \"shop\": tls: must be \"verify\", \"require\" or \"prefer\""
    );
}

#[tokio::test]
async fn the_statement_and_the_login_go_on_the_standard_input_and_private_files_are_in_the_folder_of_the_call() {
    let (client, secrets) = setup();
    let done = call(&kind(CHOSEN), &client, &chosen_target(json!({})), &secrets, "select 1").await;
    assert_eq!(done.exit_code, Some(0), "{}", done.stderr);
    assert_eq!(read(&client, "args"), "--host\ndb.internal\n");
    assert_eq!(
        read(&client, "input"),
        "connect agent_ro/\"pa\"\"ss word\"\nselect 1;\nexit\n"
    );
    assert_eq!(
        read(&client, "files"),
        "-rw------- sqlish-creds\npassword=\"pa\"\"ss word\"\n"
    );
    assert!(!std::path::Path::new(read(&client, "cwd").lines().next().unwrap_or_default()).exists());
    assert_eq!(client.work_folders(), 0);
}

#[tokio::test]
async fn the_doctor_check_gets_the_same_input_and_files_and_asks_the_query_of_the_kind() {
    let (client, secrets) = setup();
    let target = chosen_target(json!({}));
    let entry = opened(&client, &target, json!({"program": client.program}));
    let check = kind(CHOSEN).doctor(client.check_ctx(&secrets, &entry)).await;
    assert!(check.ok, "{}", check.detail);
    assert!(read(&client, "files").contains("sqlish-creds"));
    assert_eq!(client.work_folders(), 0);
    client.remove("asked");
    for (query, detail) in [
        (None, "select 1 answered"),
        (Some("select 1 from dual"), "select 1 from dual answered"),
    ] {
        let asking = Test {
            doctor_query: query,
            ..PLAIN
        };
        let target = plain_target(asking.clone(), json!({}));
        let entry = opened(&client, &target, json!({"program": client.program}));
        let check = kind(asking).doctor(client.check_ctx(&secrets, &entry)).await;
        assert_eq!((check.ok, check.detail.as_str()), (true, detail));
    }
    assert_eq!(read(&client, "asked"), "select 1\nselect 1 from dual\n");
}

#[test]
fn the_way_out_of_a_tls_failure_names_only_the_modes_of_the_kind() {
    let system = "the certificate was checked against the system's CAs and the \"host\" of this target; name the CA that signed it in \"caFile\"";
    let bundle = "the certificate was checked against the system's CAs, those of NODE_EXTRA_CA_CERTS, the extra CAs and the \"host\" of this target; check that \"extraCaFiles\" or --extra-ca-file names the CA that signed it";
    let way = |text: &str, tls: &str, modes: &[&str], file: Option<&str>| {
        let target = json!({"host": "db.internal", "tls": tls, "caFile": null});
        let failure = tls_failure(text, target.as_object().unwrap(), file, None, "database", modes);
        failure.expect("a failure").way_out
    };
    let bad = "certificate verify failed";
    assert_eq!(way(bad, "verify", &["verify"], None), system);
    assert_eq!(
        way(bad, "verify", &["verify", "require"], None),
        format!("{system}, or set \"tls\" to \"require\" to skip the check")
    );
    assert_eq!(
        way(bad, "verify", &["verify", "prefer"], None),
        format!("{system}, or set \"tls\" to \"prefer\" to skip the check")
    );
    assert_eq!(
        way(bad, "verify", &["prefer", "require", "verify"], None),
        format!("{system}, or set \"tls\" to \"require\" or \"prefer\" to skip the check")
    );
    assert_eq!(
        way(bad, "verify", &["verify"], Some("/b.pem")),
        format!("{bundle}, or name it in \"caFile\"")
    );
    assert_eq!(
        way(bad, "verify", &["verify", "require"], Some("/b.pem")),
        format!("{bundle}, name it in \"caFile\", or set \"tls\" to \"require\" to skip the check")
    );
    let none = "server does not support SSL";
    assert_eq!(
        way(none, "require", &["verify", "require"], None),
        "\"tls\" is \"require\", which needs TLS"
    );
    assert_eq!(
        way(none, "require", &["require", "prefer"], None),
        "\"tls\" is \"require\", which needs TLS; set \"tls\" to \"prefer\" to connect without it"
    );
}

#[tokio::test]
async fn open_and_the_doctor_check_give_the_way_out_with_the_modes_of_the_kind() {
    fn no_tls(_: &Object, _: &str, _: &Run<'_>) -> Invocation {
        Invocation {
            input: Some(b"no tls".to_vec()),
            ..Invocation::default()
        }
    }
    let (client, secrets) = setup();
    let test = Test {
        tls: Some(Tls {
            modes: &["require"],
            by_default: "require",
            with_ca_file: "require",
        }),
        invocation: no_tls,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({}));
    kind(test.clone())
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("no TLS");
    let entry = opened(&client, &target, json!({"program": client.program}));
    let check = kind(test).doctor(client.check_ctx(&secrets, &entry)).await;
    let want = "\"tls\" is \"require\", which needs TLS";
    assert_eq!(*client.said.lock().unwrap(), [want]);
    assert_eq!(check.way_out.as_deref(), Some(want));
}

fn judging() -> Test {
    Test {
        passed: Some(|_, stdout, _| !stdout.contains("FAILED-HERE")),
        clean: |stdout| stdout.replace("noise\n", "").replace("FAILED-HERE\n", ""),
        ..PLAIN
    }
}

#[tokio::test]
async fn a_kind_says_whether_a_finished_run_passed_and_cleans_the_output() {
    let (client, secrets) = setup();
    let ran = async |test: Test, out: &str, err: &str, code: &str| {
        client.put("out", out);
        client.put("err", err);
        client.put("code", code);
        call(
            &kind(test.clone()),
            &client,
            &plain_target(test, json!({})),
            &secrets,
            "select 1",
        )
        .await
    };
    let failed = ran(judging(), "rows\nFAILED-HERE\n", "why\n", "0").await;
    assert_eq!(
        (failed.exit_code, failed.stdout.as_str(), failed.stderr.as_str()),
        (Some(1), "rows\n", "why\n")
    );
    assert_eq!(ran(judging(), "FAILED-HERE\n", "", "3").await.exit_code, Some(3));
    assert_eq!(ran(judging(), "rows\n", "", "3").await.exit_code, Some(0));
    assert_eq!(ran(PLAIN, "rows\nFAILED-HERE\n", "", "0").await.exit_code, Some(0));
    assert_eq!(ran(PLAIN, "rows\n", "", "3").await.exit_code, Some(3));
    assert_eq!(ran(judging(), "noise\nrows\n", "", "0").await.stdout, "rows\n");
    assert_eq!(ran(PLAIN, "noise\nrows\n", "", "0").await.stdout, "noise\nrows\n");
}

#[tokio::test]
async fn a_run_that_did_not_finish_is_not_judged_and_its_output_is_cleaned_all_the_same() {
    fn never(_: i32, _: &str, _: &str) -> bool {
        panic!("judged")
    }
    let (client, secrets) = setup();
    client.put("out", "noise\nrows\n");
    client.put("sleep", "");
    let test = Test {
        passed: Some(never),
        ..judging()
    };
    let target = plain_target(test.clone(), json!({}));
    let entry = opened(&client, &target, json!({}));
    let input = json!("select 1");
    let decided = kind(test.clone()).decide(&entry.target, &input, &Env::new());
    let mut ctx = client.call_ctx(&secrets, &input, &entry);
    ctx.time_limit = Duration::from_millis(1500);
    let slow = kind(test.clone())
        .perform(&entry.target, &decided, ctx)
        .await
        .expect("a run");
    assert!(slow.timed_out && !slow.stdout.contains("noise"), "{}", slow.stdout);
    client.put("out", "noise\nrows and more rows\n");
    let mut ctx = client.call_ctx(&secrets, &input, &entry);
    ctx.max_bytes = 12;
    let long = kind(test.clone())
        .perform(&entry.target, &decided, ctx)
        .await
        .expect("a run");
    assert!(long.truncated && !long.stdout.contains("noise"), "{}", long.stdout);
    let mut gone = entry.target.clone();
    gone.insert("program".to_owned(), "/no/such/client".into());
    let ctx = client.call_ctx(&secrets, &input, &entry);
    let gone = kind(test).perform(&gone, &decided, ctx).await.expect("a run");
    assert_eq!(gone.exit_code, None);
    assert!(
        gone.stderr.starts_with("could not start the program"),
        "{}",
        gone.stderr
    );
}

#[tokio::test]
async fn the_question_at_open_and_the_doctor_check_get_the_verdict_of_the_kind() {
    let (client, secrets) = setup();
    client.put("out", "header\nrows\nFAILED-HERE\n");
    let test = Test {
        passed: judging().passed,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({}));
    let opened_target = kind(test.clone())
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect("open");
    assert!(!opened_target.extras.contains_key("server"));
    let entry = opened(&client, &target, json!({"program": client.program}));
    let check = kind(test).doctor(client.check_ctx(&secrets, &entry)).await;
    assert_eq!(
        (check.ok, check.detail.as_str()),
        (false, "plainsql exited with code 1")
    );
}

#[test]
fn the_password_as_the_script_and_the_files_write_it_is_among_the_hidden_forms() {
    let secrets = Env::from([("SHOP_DB_PASSWORD".to_owned(), PASSWORD.to_owned())]);
    assert_eq!(
        kind(CHOSEN).hidden_forms(&chosen_target(json!({})), &secrets),
        ["pa\"\"ss word"]
    );
    assert!(
        kind(PLAIN)
            .hidden_forms(&plain_target(PLAIN, json!({})), &secrets)
            .is_empty()
    );
}

#[tokio::test]
async fn a_kind_gives_the_client_variables_that_point_into_the_folder_of_the_program_also_behind_a_link() {
    let (mut client, secrets) = setup();
    let link = format!("{}/state/sqlish", client.dir);
    std::os::unix::fs::symlink(&client.program, &link).expect("a link");
    client
        .env
        .insert("LD_LIBRARY_PATH".to_owned(), "/of/the/caller".to_owned());
    let target = chosen_target(json!({}));
    let mut with = opened(&client, &target, json!({}));
    with.target.insert("program".to_owned(), link.clone().into());
    let input = json!("select 1");
    let decided = kind(CHOSEN).decide(&with.target, &input, &Env::new());
    let ctx = client.call_ctx(&secrets, &input, &with);
    kind(CHOSEN).perform(&with.target, &decided, ctx).await.expect("a run");
    let real = std::fs::canonicalize(&client.dir).unwrap();
    assert!(read(&client, "env").contains(&format!("LD_LIBRARY_PATH={}\n", real.display())));
    let done = call(
        &kind(PLAIN),
        &client,
        &plain_target(PLAIN, json!({})),
        &secrets,
        "select 1",
    )
    .await;
    assert_eq!(done.exit_code, Some(0));
    assert!(!read(&client, "env").contains("LD_LIBRARY_PATH="));
}

#[test]
fn a_kind_whose_server_has_no_read_only_setting_does_not_name_a_read_only_transaction() {
    let chosen = kind(CHOSEN);
    let text = chosen.agent_section(&chosen_target(json!({})));
    assert!(
        text.contains("\n- Read-only: a statement that changes data or the schema is refused.\n"),
        "{text}"
    );
    assert!(!text.contains("transaction"));
    assert!(kind(PLAIN).agent_section(&plain_target(PLAIN, json!({}))).contains(
        "\n- Read-only: the statement runs in a read-only transaction, and a statement that changes data or the schema is refused.\n"
    ));
}

#[tokio::test]
async fn a_kind_may_check_the_user_name_its_own_way_in_the_entry_and_in_a_variable() {
    let own = Test {
        check_user: true,
        ..PLAIN
    };
    assert_eq!(plain_target(own.clone(), json!({"user": "C##x"}))["user"], "C##x");
    assert_eq!(
        refusal(own.clone(), entry(json!({"database": "shop"}))),
        "entry \"shop\": user: must be letters, \"#\" and quotes"
    );
    assert!(
        refusal(PLAIN, entry(json!({"database": "shop", "user": "C##x"}))).contains("user: must be 1 to 63 letters")
    );
    let mut from_variable = entry(json!({"database": "shop", "userEnv": "SHOP_DB_USER"}));
    from_variable.as_object_mut().unwrap().shift_remove("user");
    let target = client::target(&kind(own.clone()), from_variable);
    let (client, mut secrets) = setup();
    secrets.insert("SHOP_DB_USER".to_owned(), "C##x".to_owned());
    kind(own.clone())
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect("open");
    secrets.insert("SHOP_DB_USER".to_owned(), "a_b".to_owned());
    let failed = kind(own)
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("refused");
    assert_eq!(failed.error, "SHOP_DB_USER: user: must be letters, \"#\" and quotes");
}

#[tokio::test]
async fn a_kind_says_which_text_of_a_failed_run_is_its_error() {
    let (client, secrets) = setup();
    client.put("out", "certificate verify failed\n");
    client.put("code", "1");
    let checked = async |test: Test| {
        let target = plain_target(test.clone(), json!({"tls": "verify"}));
        let open = kind(test.clone())
            .open(&target, client.open_ctx(&secrets))
            .await
            .map(|_| ())
            .map_err(|e| e.error);
        let entry = opened(&client, &target, json!({"program": client.program}));
        (open, kind(test).doctor(client.check_ctx(&secrets, &entry)).await.detail)
    };
    assert_eq!(checked(PLAIN).await, (Ok(()), "plainsql exited with code 1".to_owned()));
    let bad = "the server's TLS certificate did not verify".to_owned();
    let on_stdout = Test {
        error_on_stdout: true,
        ..PLAIN
    };
    assert_eq!(checked(on_stdout.clone()).await, (Err(bad.clone()), bad));
    client.put("out", "connection refused\n");
    assert_eq!(checked(on_stdout).await.1, "connection refused");
}

/// An error text and an advice that the kind makes itself, as those of mssql (`sqlcmdErrorText`, `failureLine`).
#[tokio::test]
async fn a_kind_may_make_the_error_text_and_the_advice_of_the_doctor_check_itself() {
    let (client, secrets) = setup();
    client.put("out", "Msg 18456, the certificate\n");
    client.put("code", "1");
    let test = Test {
        both_streams: true,
        advice: true,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({"tls": "verify"}));
    let open = kind(test.clone()).open(&target, client.open_ctx(&secrets)).await;
    assert_eq!(
        open.expect_err("skipped").error,
        "the server's TLS certificate did not verify"
    );
    let loose = plain_target(test.clone(), json!({}));
    let entry = opened(&client, &loose, json!({"program": client.program}));
    let check = kind(test).doctor(client.check_ctx(&secrets, &entry)).await;
    assert_eq!(check.detail, "authentication failed; Msg 18456, the certificate");
}

#[tokio::test]
async fn a_tls_that_an_entry_cannot_write_off_names_no_tls_failure() {
    fn no_tls(_: &Object, _: &str, _: &Run<'_>) -> Invocation {
        Invocation {
            input: Some(b"no tls".to_vec()),
            ..Invocation::default()
        }
    }
    let (client, secrets) = setup();
    let test = Test {
        tls: Some(OFF),
        invocation: no_tls,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({}));
    kind(test.clone())
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect("open");
    let entry = opened(&client, &target, json!({"program": client.program}));
    assert_eq!(
        kind(test.clone())
            .doctor(client.check_ctx(&secrets, &entry))
            .await
            .detail,
        "plainsql exited with code 1"
    );
    assert_eq!(
        kind(test.clone()).opening_message(&target, None),
        "agent_ro@db.internal:1000/shop, read-only"
    );
    let strict = plain_target(test.clone(), json!({"tls": "require"}));
    assert_eq!(
        kind(test).opening_message(&strict, None),
        "agent_ro@db.internal:1000/shop, read-only, TLS require"
    );
}

#[test]
fn a_kind_says_what_writes_on_a_read_only_target() {
    let test = Test {
        writing: Some(|words| (words[0] == "select").then(|| "select".to_owned())),
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({"allow": ["select 1", "delete from t"]}));
    let chosen = kind(test);
    let decided = chosen.decide(&target, &json!("select 1"), &Env::new());
    let ksp_base::allowlist::Decision::Refused(refused) = &decided.ruled else {
        panic!("allowed")
    };
    assert_eq!(
        refused.reason,
        "\"select\" can change data or the schema, and this target is read-only"
    );
    let decided = chosen.decide(&target, &json!("delete from t"), &Env::new());
    assert!(matches!(decided.ruled, ksp_base::allowlist::Decision::Allowed { .. }));
    let warnings = chosen.rule_warnings(&target).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].starts_with("allow[0]: "));
}

#[test]
fn a_kind_gives_the_line_of_the_agent_notes_about_the_text_of_a_statement() {
    let test = Test {
        text_line: true,
        ..PLAIN
    };
    let text = kind(test.clone()).agent_section(&plain_target(test, json!({})));
    assert!(text.lines().any(|line| line == "- Text of shop."), "{text}");
    assert!(!text.contains("- One statement of plain SQL"));
}

#[tokio::test]
async fn a_kind_names_a_failure_of_its_own_at_open_and_in_the_doctor_check_also_with_no_tls() {
    fn wants(result: &Output, _: &Object) -> Option<Failure> {
        result.stdout.contains("wants more").then(|| Failure {
            error: "the server wants more".to_owned(),
            way_out: "give it more".to_owned(),
        })
    }
    let (client, secrets) = setup();
    client.put("out", "certificate wants more\n");
    client.put("code", "1");
    let test = Test {
        tls: Some(OFF),
        error_on_stdout: true,
        open_failure: Some(wants),
        ..PLAIN
    };
    for more in [json!({}), json!({"tls": "verify"})] {
        let target = plain_target(test.clone(), more);
        client.said.lock().unwrap().clear();
        let failed = kind(test.clone())
            .open(&target, client.open_ctx(&secrets))
            .await
            .expect_err("skipped");
        assert_eq!(failed.error, "the server wants more");
        assert_eq!(*client.said.lock().unwrap(), ["give it more"]);
        let entry = opened(&client, &target, json!({"program": client.program}));
        let check = kind(test.clone()).doctor(client.check_ctx(&secrets, &entry)).await;
        assert_eq!(
            (check.ok, check.detail.as_str(), check.way_out.as_deref()),
            (false, "the server wants more", Some("give it more"))
        );
    }
    // A run that passed is no failure.
    client.put("code", "0");
    let target = plain_target(test.clone(), json!({}));
    kind(test.clone())
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect("open");
}

#[tokio::test]
async fn a_kind_asks_more_at_open_and_keeps_the_answer_on_the_entry_and_its_record() {
    fn echo(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        plain(target, statement, run)
    }
    let (client, secrets) = setup();
    client.put("out", "first\n");
    let test = Test {
        at_open: true,
        invocation: echo,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({}));
    let asking = kind(test);
    let opened = asking.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.extras["kept"], json!({"code": 0, "said": "first"}));
    let env = Env::new();
    let record = asking.record(
        &opened,
        &RecordCtx {
            env: &env,
            selected: &[],
            secret_files: &[],
            reviewed: false,
        },
    );
    assert_eq!(record["kept"], opened.extras["kept"]);
    client.put("out", "second\n");
    let again = asking.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(again.extras["kept"]["said"], "second");
    let without = kind(PLAIN)
        .open(&plain_target(PLAIN, json!({})), client.open_ctx(&secrets))
        .await
        .expect("open");
    assert!(!without.extras.contains_key("kept"));
}

#[tokio::test]
async fn what_a_kind_asks_at_open_cannot_run_and_nothing_is_asked_for_a_skipped_target() {
    fn breaks(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        let mut made = plain(target, statement, run);
        if statement == "select more" {
            // A file that cannot be written: its folder is not there.
            made.files = vec![("no/such", String::new())];
        }
        made
    }
    fn skips(_: &Output, _: &Object) -> Option<Failure> {
        Some(Failure {
            error: "no".to_owned(),
            way_out: "none".to_owned(),
        })
    }
    let (client, secrets) = setup();
    let test = Test {
        at_open: true,
        invocation: breaks,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({}));
    let opened = kind(test.clone())
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect("open");
    assert_eq!(opened.extras["kept"]["code"], Value::Null);
    client.put("code", "1");
    client.remove("asked");
    let skipped = Test {
        open_failure: Some(skips),
        at_open: true,
        ..PLAIN
    };
    let target = plain_target(skipped.clone(), json!({}));
    kind(skipped)
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("skipped");
    assert_eq!(read(&client, "asked"), "select version()\n");
}

#[tokio::test]
async fn the_doctor_check_gets_what_open_kept_and_the_server() {
    fn says(_: &Object, _: &str, _: &Run<'_>) -> Invocation {
        Invocation::default()
    }
    fn of_target(target: &Object, _: &str, run: &Run<'_>) -> Invocation {
        let mut made = says(target, "", run);
        let of = |key: &str| target.get(key).cloned().unwrap_or(Value::Null);
        made.input = Some(format!("{} {}", of("kept"), of("server")).into_bytes());
        made
    }
    let (client, secrets) = setup();
    let test = Test {
        invocation: of_target,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({}));
    let entry = opened(
        &client,
        &target,
        json!({"program": client.program, "kept": {"said": 7}, "server": "a server"}),
    );
    kind(test).doctor(client.check_ctx(&secrets, &entry)).await;
    assert_eq!(read(&client, "input"), "{\"said\":7} \"a server\"\n");
}

#[tokio::test]
async fn a_variable_of_the_invocation_wins_over_the_one_of_the_program_folder() {
    fn own(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
        let mut made = plain(target, statement, run);
        made.child_env = Env::from([("LD_LIBRARY_PATH".to_owned(), "/of/the/invocation".to_owned())]);
        made
    }
    let (client, secrets) = setup();
    let test = Test {
        env_folder: true,
        invocation: own,
        ..PLAIN
    };
    let target = plain_target(test.clone(), json!({}));
    call(&kind(test), &client, &target, &secrets, "select 1").await;
    assert!(read(&client, "env").contains("LD_LIBRARY_PATH=/of/the/invocation\n"));
}
