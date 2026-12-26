//! test/oracle-kind.test.js: `decide`, `open`, `perform` and the doctor check of the kind oracle, with a stand-in
//! sqlplus that records its arguments, its standard input, its environment and the files of its working folder.

use ksp_base::allowlist;
use ksp_base::command::Output;
use ksp_base::traits::{Boxed, Kind, Opened, RecordCtx};
use ksp_base::{Env, Object};
use ksp_sql::engines::sql_service::{Ask, Run, SqlKind};
use ksp_sql::oracle::{self, Oracle};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[path = "common/client.rs"]
mod client;
use client::{Client, Listening, target};

const PASSWORD: &str = "Pa ss'w$rd";
const SETTINGS: [&str; 12] = [
    "SET DEFINE OFF",
    "SET CMDSEP OFF",
    "SET SQLTERMINATOR \";\"",
    "SET MARKUP CSV ON QUOTE ON",
    "SET NUMWIDTH 50",
    "SET NUMFORMAT TM9",
    "SET LONG 32000",
    "SET LONGCHUNKSIZE 32000",
    "SET TAB OFF",
    "SET PAGESIZE 0",
    "SET TRIMOUT ON",
    "SET FEEDBACK 6",
];

/// The stand-in: a statement that holds `fail` ends with 1 and an ORA- error, one that holds `sp2` prints an SP2-
/// error. The character set of the database is by the host of the CONNECT line.
fn stand_in(client: &Client) {
    let dir = &client.dir;
    let script = format!(
        r#"#!/bin/sh
d='{dir}'
input=$(cat; echo x); input=${{input%x}}
printf '%s' "$input" > "$d/input"
{{ for a in "$@"; do printf '%s\n' "$a"; done; }} > "$d/args"
pwd > "$d/cwd"
ls -A . > "$d/names"
for f in *; do [ -f "$f" ] && {{ ls -l "$f" | cut -c1-10 > "$d/mode-$f"; cp "$f" "$d/copy-$f"; }}; done
statement=$(tail -n 3 "$d/input" | head -n 1)
mark=$(tail -n 2 "$d/input" | head -n 1); mark=${{mark#PROMPT }}
connect=$(grep '^CONNECT ' "$d/input")
case $statement in
  *fail*) printf 'ERROR:\nORA-01017: invalid credential or not authorized; logon denied\n'; exit 1;;
  *nls_database_parameters*)
    echo "$statement" >> "$d/asked"
    case $connect in
      *//fails.*) exit 1;;
      *//we8.*) printf '"HEADER"\n"CSWE8MSWIN1252"\n"Q697"\n"Q65287"\n"Q119070"\n';;
      *) printf '"HEADER"\n"CSAL32UTF8"\n';;
    esac;;
  *'v$version'*) if [ -e "$d/other" ]; then printf '"BANNER"\n"Other"\n'; else printf '"BANNER"\n"Oracle AI Database 26ai Free Release 23.26.4.0.0"\n\n'; fi;;
  *sp2*) printf 'SP2-0158: unknown SET option "sp2"\n';;
  *) printf '\n\n"OUT"\n"1"\n\n';;
esac
printf '%s\n' "$mark"
"#
    );
    let shell = format!("{dir}/stand-in.sh");
    fs::write(&shell, script).expect("the stand-in");
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).expect("a mode");
    // The environment is noted by Node, in front of the shell: macOS takes DYLD_* away from /bin/sh, and from
    // /usr/bin/env, so Node is named by its path.
    let node = node();
    let front = format!(
        r#"#!{node}
const fs = require('node:fs');
fs.writeFileSync('{dir}/env', Object.entries(process.env).map(([name, value]) => name + '=' + value + '\n').join(''));
const ran = require('node:child_process').spawnSync('{shell}', process.argv.slice(2), {{ stdio: 'inherit' }});
process.exit(ran.status ?? 1);
"#
    );
    fs::write(&client.program, front).expect("the stand-in");
    fs::set_permissions(&client.program, fs::Permissions::from_mode(0o755)).expect("a mode");
}

// The path of the node of PATH.
fn node() -> String {
    let path = std::env::var_os("PATH").expect("a PATH");
    let found = std::env::split_paths(&path)
        .map(|folder| folder.join("node"))
        .find(|node| node.is_file());
    found.expect("node on PATH").to_str().expect("UTF-8").to_owned()
}

fn world() -> (Client, Env) {
    let client = Client::new("sqlplus", "KSPROXY_SQLPLUS");
    stand_in(&client);
    (client, Env::from([("ERP_PW".to_owned(), PASSWORD.to_owned())]))
}

fn read(client: &Client, file: &str) -> String {
    fs::read_to_string(format!("{}/{file}", client.dir)).unwrap_or_default()
}

fn entry(more: Value) -> Value {
    let mut entry = json!({
        "name": "erp-db", "host": "db1.example.com", "service": "ERPPDB1", "user": "agent_ro",
        "passwordEnv": "ERP_PW", "allow": ["select ..."]
    });
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        entry[key] = value;
    }
    entry
}

fn one(more: Value) -> Object {
    target(&Oracle, entry(more))
}

fn script(statement: &str, read_only: bool, at: &str, mark: &str) -> String {
    let mut lines = vec![
        "WHENEVER SQLERROR EXIT FAILURE ROLLBACK",
        "WHENEVER OSERROR EXIT FAILURE ROLLBACK",
    ];
    lines.extend(SETTINGS);
    let connect = format!("CONNECT agent_ro/\"{PASSWORD}\"@//{at}/ERPPDB1:dedicated");
    lines.push(&connect);
    lines.extend(SETTINGS);
    if read_only {
        lines.extend(["SET FEEDBACK OFF", "SET TRANSACTION READ ONLY;", "SET FEEDBACK 6"]);
    }
    lines.push(statement);
    let prompt = format!("PROMPT {mark}");
    lines.push(&prompt);
    lines.push(if read_only { "EXIT ROLLBACK" } else { "EXIT COMMIT" });
    lines.push("");
    lines.join("\n")
}

fn mark_of(input: &str) -> String {
    let mark = input
        .split('\n')
        .find_map(|l| l.strip_prefix("PROMPT "))
        .expect("a mark");
    let hex = mark.strip_prefix("ksproxy-done-").expect("the mark");
    assert!(
        hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{mark}"
    );
    mark.to_owned()
}

fn record_ctx(env: &Env) -> RecordCtx<'_> {
    RecordCtx {
        env,
        selected: &[],
        secret_files: &[],
        reviewed: false,
    }
}

async fn run(client: &Client, secrets: &Env, target: &Object, statement: &str) -> ksp_base::traits::Performed {
    let opened = Opened {
        target: target.clone(),
        extras: Object::from_iter([("program".to_owned(), Value::from(client.program.clone()))]),
        ..Opened::default()
    };
    let mut record = target.clone();
    record.insert("program".to_owned(), client.program.clone().into());
    let decided = Oracle.decide(target, &json!("select 1"), &Env::new());
    let input = Value::from(statement);
    let ctx = client.call_ctx(secrets, &input, &opened);
    Oracle.perform(&record, &decided, ctx).await.expect("a run")
}

#[tokio::test]
async fn the_client_runs_with_fixed_options_and_the_login_and_the_statement_go_on_its_standard_input() {
    let (mut client, secrets) = world();
    for name in ["SQLPATH", "ORACLE_PATH", "TWO_TASK", "ORACLE_HOME"] {
        client.env.insert(name.to_owned(), "/x".to_owned());
    }
    let done = run(&client, &secrets, &one(json!({})), "  select 1 from dual ;  ").await;
    assert_eq!(done.exit_code, Some(0), "{}", done.stdout);
    assert_eq!(
        done.stdout, "\"OUT\"\n\"1\"\n\n",
        "the mark and the blank lines at the start are cut"
    );
    assert_eq!(read(&client, "args"), "-S\n-L\n-R\n3\n/nolog\n");
    let input = read(&client, "input");
    let mark = mark_of(&input);
    assert_eq!(
        input,
        script("select 1 from dual;", true, "db1.example.com:1521", &mark)
    );
    let env = read(&client, "env");
    let var = |name: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(&format!("{name}=")).map(str::to_owned))
    };
    let library = if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else {
        "LD_LIBRARY_PATH"
    };
    let real = fs::canonicalize(&client.dir).expect("the folder");
    assert_eq!(var(library), Some(real.to_string_lossy().into_owned()));
    assert_eq!(var("NLS_LANG").as_deref(), Some("AMERICAN_AMERICA.AL32UTF8"));
    let home = var("HOME").expect("HOME");
    assert_eq!(var("TMPDIR"), Some(home.clone()));
    assert_eq!(var("TNS_ADMIN"), Some(home.clone()));
    // Where a temp folder stands behind a link (macOS), `pwd` names the folder that the link leads to.
    assert!(read(&client, "cwd").trim_end_matches('\n').ends_with(&home), "{home}");
    assert!(!fs::exists(&home).expect("a look"), "the folder of the call is removed");
    for name in ["SQLPATH", "ORACLE_PATH", "TWO_TASK", "ORACLE_HOME"] {
        assert_eq!(var(name), None, "{name}");
    }
    assert!(!env.contains(PASSWORD) && !read(&client, "args").contains(PASSWORD));
    assert_eq!(read(&client, "names"), "sqlnet.ora\n");
    assert_eq!(read(&client, "mode-sqlnet.ora"), "-rw-------\n");
    assert_eq!(
        read(&client, "copy-sqlnet.ora"),
        "NAMES.DIRECTORY_PATH=(EZCONNECT)\nDIAG_ADR_ENABLED=OFF\n"
    );
}

#[tokio::test]
async fn each_run_has_a_mark_of_its_own_and_a_read_write_target_commits_through_the_tunnel() {
    let (client, secrets) = world();
    let target = one(json!({"readOnly": false}));
    run(&client, &secrets, &target, "delete from t").await;
    let first = mark_of(&read(&client, "input"));
    let opened = Opened {
        target: target.clone(),
        extras: Object::from_iter([("program".to_owned(), Value::from(client.program.clone()))]),
        tunnel: Some(std::sync::Arc::new(Listening(None))),
        ..Opened::default()
    };
    let mut record = target.clone();
    record.insert("program".to_owned(), client.program.clone().into());
    let decided = Oracle.decide(&target, &json!("delete from t"), &Env::new());
    let input = json!("delete from t");
    Oracle
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("a run");
    let input = read(&client, "input");
    let mark = mark_of(&input);
    assert_ne!(first, mark);
    assert_eq!(input, script("delete from t;", false, "127.0.0.1:40001", &mark));
}

#[tokio::test]
async fn a_run_without_the_mark_or_with_an_sp2_error_is_a_failed_call() {
    let (client, secrets) = world();
    let target = one(json!({"allow": ["regex(.*)"]}));
    let sp2 = run(&client, &secrets, &target, "select sp2 from dual").await;
    assert_eq!(
        (sp2.exit_code, sp2.stdout.as_str()),
        (Some(1), "SP2-0158: unknown SET option \"sp2\"\n")
    );
    let failed = run(&client, &secrets, &target, "select fail from dual").await;
    assert_eq!(failed.exit_code, Some(1));
    assert!(failed.stdout.contains("ORA-01017"));
}

#[tokio::test]
async fn the_program_is_sqlplus_or_the_one_in_the_variable_and_open_records_the_server_and_the_characters() {
    let (mut client, secrets) = world();
    let target = one(json!({}));
    let opened = Oracle.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.extras["server"], "oracle");
    assert_eq!(opened.extras["kept"], json!({"characterSet": "AL32UTF8", "quotes": []}));
    let asked = read(&client, "asked");
    assert_eq!(asked.lines().count(), 1);
    assert!(asked.starts_with("select ") && asked.len() <= 4000, "{asked}");
    assert!(
        asked.contains("unistr('\\'") && asked.contains("in ('AL32UTF8', 'UTF8')"),
        "{asked}"
    );
    let record = Oracle.record(&opened, &record_ctx(&client.env));
    assert_eq!(record["kept"], opened.extras["kept"]);
    client.env.remove("KSPROXY_SQLPLUS");
    client.env.insert("PATH".to_owned(), "/nonexistent".to_owned());
    let failed = Oracle
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("no program");
    assert_eq!(failed.error, "program sqlplus was not found on PATH");
}

#[tokio::test]
async fn a_server_whose_banner_does_not_name_oracle_is_not_recorded() {
    let (client, secrets) = world();
    client.put("other", "");
    let opened = Oracle
        .open(&one(json!({})), client.open_ctx(&secrets))
        .await
        .expect("open");
    assert!(!opened.extras.contains_key("server"));
}

#[tokio::test]
async fn a_password_that_sqlplus_cannot_take_is_refused_when_the_target_opens_and_nothing_runs() {
    let (client, _) = world();
    let long = "x".repeat(1025);
    let wide = "é".repeat(513);
    for password in ["a\"b", "a\nb", "a\rb", "a\u{0}b", &long, &wide] {
        client.said.lock().expect("the lines").clear();
        fs::remove_file(format!("{}/input", client.dir)).ok();
        let secrets = Env::from([("ERP_PW".to_owned(), password.to_owned())]);
        let failed = Oracle
            .open(&one(json!({})), client.open_ctx(&secrets))
            .await
            .expect_err("refused");
        assert_eq!(failed.error, "sqlplus cannot take this password", "{password:?}");
        assert_eq!(
            *client.said.lock().expect("the lines"),
            [
                "change the password of the user: sqlplus takes none with a double quote, a line end or a NUL, or over 1024 bytes"
            ]
        );
        assert_eq!(read(&client, "input"), "", "nothing ran");
    }
    let secrets = Env::from([("ERP_PW".to_owned(), "x".repeat(1024))]);
    Oracle
        .open(&one(json!({})), client.open_ctx(&secrets))
        .await
        .expect("open");
}

#[tokio::test]
async fn a_user_name_from_a_variable_is_checked_as_a_written_one() {
    let (client, mut secrets) = world();
    let mut entry = entry(json!({"userEnv": "ERP_USER"}));
    entry.as_object_mut().expect("an entry").shift_remove("user");
    let target = target(&Oracle, entry);
    secrets.insert("ERP_USER".to_owned(), "C##AGENT".to_owned());
    Oracle.open(&target, client.open_ctx(&secrets)).await.expect("open");
    secrets.insert("ERP_USER".to_owned(), "a b".to_owned());
    let failed = Oracle
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("refused");
    assert_eq!(
        failed.error,
        "ERP_USER: user: must be 1 to 128 letters, digits, \"_\", \"-\", \".\", \"$\" and \"#\", not starting with \"-\", \"$\" or \"#\", or such characters in double quotes"
    );
}

#[tokio::test]
async fn the_doctor_check_asks_select_1_from_dual_and_names_the_ora_code_of_a_failure() {
    let (client, secrets) = world();
    let opened = Opened {
        target: one(json!({})),
        extras: Object::from_iter([("program".to_owned(), Value::from(client.program.clone()))]),
        ..Opened::default()
    };
    let check = Oracle.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!((check.ok, check.detail.as_str()), (true, "select 1 from dual answered"));
    let fixed = |body: &str| {
        fs::write(&client.program, format!("#!/bin/sh\n{body}")).expect("the stand-in");
    };
    fixed(
        "cat > /dev/null; printf 'ERROR:\\nORA-01017: invalid credential or not authorized; logon denied\\n'; exit 1\n",
    );
    let check = Oracle.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!(
        (check.ok, check.detail.as_str()),
        (false, "authentication failed; ORA-01017")
    );
    // A run that passed has no advice, also where a value of its answer looks like a code.
    fixed(
        "input=$(cat); mark=$(printf '%s\\n' \"$input\" | sed -n 's/^PROMPT //p'); printf '\"ORA-01017\"\\n%s\\n' \"$mark\"\n",
    );
    let check = Oracle.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!((check.ok, check.detail.as_str()), (true, "select 1 from dual answered"));
    fixed("cat > /dev/null; exit 3\n");
    let check = Oracle.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!((check.ok, check.detail.as_str()), (false, "oracle exited with code 3"));
}

fn refused_of(target: &Object, statement: &str) -> String {
    let decided = Oracle.decide(target, &json!(statement), &Env::new());
    let json = decided.to_json();
    if json["allowed"] == true {
        return "allowed".to_owned();
    }
    format!(
        "{}: {}",
        json["short"].as_str().unwrap_or_default(),
        json["reason"].as_str().unwrap_or_default()
    )
}

fn refused(statement: &str, more: Value) -> String {
    let mut all = json!({"allow": ["regex(.*)"]});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        all[key] = value;
    }
    refused_of(&one(all), statement)
}

#[test]
fn a_first_word_that_sqlplus_keeps_for_itself_is_refused_on_every_target_whatever_the_rules_say() {
    for statement in [
        "host ls",
        "describe t",
        "set define on",
        "connect a/b@c",
        "spool /tmp/x",
        "exit",
        "start x",
        "edit",
        "prompt x",
        "remark x",
    ] {
        for read_only in [true, false] {
            let word = statement.split(' ').next().unwrap_or_default();
            assert_eq!(
                refused(statement, json!({"readOnly": read_only})),
                format!("client command: \"{word}\" does not start a statement that sqlplus sends to the database")
            );
        }
    }
    let target = one(json!({"allow": ["host ls"], "readOnly": false}));
    assert_ne!(refused_of(&target, "host ls"), "allowed");
    assert_ne!(
        refused("begin null", json!({"readOnly": false})),
        "allowed",
        "a PL/SQL block"
    );
}

#[test]
fn every_start_of_a_statement_that_sqlplus_sends_to_the_database_passes_on_a_read_write_target() {
    for statement in [
        "select 1 from dual",
        "with a as (select 1 b from dual) select b from a",
        "(select 1 from dual)",
        "insert into t values (1)",
        "commit",
        "rollback",
        "set transaction read write",
        "set role all",
        "set constraint all deferred",
        "set constraints all immediate",
        "explain plan for select 1 from dual",
        "call p(1)",
        "flashback table t to before drop",
        "purge recyclebin",
        "lock table t in share mode",
    ] {
        assert_eq!(refused(statement, json!({"readOnly": false})), "allowed", "{statement}");
    }
}

#[test]
fn a_read_only_target_takes_select_and_with_only_without_for_update_an_inline_routine_or_nextval() {
    let writes = |word: &str| {
        format!("read-only target: \"{word}\" can change data or the schema, and this target is read-only")
    };
    assert_eq!(refused("select 1 from dual", json!({})), "allowed");
    assert_eq!(
        refused("WITH a AS (select 1 b from dual) select b from a", json!({})),
        "allowed"
    );
    for (statement, word) in [
        ("commit", "commit"),
        ("delete from t", "delete"),
        ("set role all", "set"),
        ("explain plan for select 1 from dual", "explain"),
        ("(select 1 from dual)", "("),
        ("select * from t for update", "for update"),
        ("select * from t where a in (select a from u for update)", "for update"),
        (
            "select * from (with function f return number is) select 1 from dual",
            "with function",
        ),
        (
            "select * from (with procedure p is) select 1 from dual",
            "with procedure",
        ),
        ("select seq.nextval from dual", "nextval"),
        ("select shop.seq.\"NEXTVAL\" from dual", "nextval"),
        (
            "with a as (select seq . NextVal v from dual) select v from a",
            "nextval",
        ),
        ("select 1 into x from dual", "select"),
    ] {
        assert_eq!(refused(statement, json!({})), writes(word), "{statement}");
    }
    for statement in [
        "select seq.currval from dual",
        "select nextval from t",
        "select 'seq.nextval' from dual",
    ] {
        assert_eq!(refused(statement, json!({})), "allowed", "{statement}");
    }
    let decided = Oracle.decide(
        &one(json!({"allow": ["delete from t"]})),
        &json!("delete from t"),
        &Env::new(),
    );
    assert_eq!(decided.to_json()["needs"], "set \"readOnly\": false on the target");
}

#[test]
fn a_statement_over_4000_bytes_with_its_semicolon_is_refused() {
    let text = |bytes: usize| {
        format!(
            "select '{}' from dual",
            "x".repeat(bytes - "select '' from dual;".len())
        )
    };
    let long = json!({"allow": ["select ..."]});
    assert_eq!(refused(&text(4000), long.clone()), "allowed");
    assert_eq!(refused(&format!("{};  ", text(4000)), long), "allowed");
    assert_eq!(
        refused(&text(4001), json!({})),
        "statement too long: an oracle statement is at most 4000 bytes with its \";\", and this one is 4001: sqlplus cannot read a longer line"
    );
    assert!(
        refused(&format!("select '{}' from dual", "é".repeat(2000)), json!({})).starts_with("statement too long: ")
    );
}

#[test]
fn the_reader_and_the_block_list_come_first() {
    assert!(refused("select 1 -- x", json!({})).starts_with("comment: "));
    assert!(refused("select 1\nfrom dual", json!({})).starts_with("line break: "));
    let decide = |more: Value, statement: &str| Oracle.decide(&one(more), &json!(statement), &Env::new());
    let blocked = decide(
        json!({"allow": ["regex(.*)"], "block": ["delete ..."]}),
        "delete from t",
    );
    assert_eq!(blocked.to_json()["blocked"], true);
    let unmatched = decide(json!({"allow": ["select * from u"]}), "select * from t");
    assert_eq!(unmatched.to_json()["unmatched"], true);
    let allowed = decide(json!({"allow": ["regex(.*)"]}), "select 1 from dual");
    assert_eq!(
        allowed.argv,
        Some(["select", "1", "from", "dual"].map(str::to_owned).to_vec())
    );
}

#[test]
fn a_rule_that_a_read_only_target_never_allows_is_a_warning_and_the_notes_name_the_limits() {
    let target = one(json!({"allow": ["commit", "select 1 from dual", "select \\* from t for update", "describe t"]}));
    assert_eq!(
        Oracle.rule_warnings(&target),
        Some(vec![
            "allow[0]: this rule never allows anything: set \"readOnly\": false on the target".to_owned(),
            "allow[2]: this rule never allows anything: set \"readOnly\": false on the target".to_owned(),
        ])
    );
    assert_eq!(
        Oracle.rule_warnings(&one(json!({"allow": ["commit"], "readOnly": false}))),
        Some(Vec::new())
    );
    let notes = Oracle.agent_section(&one(json!({})));
    for line in [
        "### Oracle target `erp-db`",
        "at most 4000 bytes",
        "`$` and `#` may stand inside a name (`v$session`).",
    ] {
        assert!(notes.contains(line), "{notes}");
    }
    assert!(!notes.contains("no `$`"));
    assert_eq!(Oracle.tool().name, "oracle_query");
    assert_eq!((Oracle.names().label, Oracle.names().flag), ("ora", None));
}

#[test]
fn the_refusals_of_sqlplus_carry_the_trace_of_a_reader_while_the_rule_tester_marks() {
    let decided =
        allowlist::marked(|| Oracle.decide(&one(json!({"allow": ["regex(.*)"]})), &json!("host ls"), &Env::new()));
    assert_eq!(
        decided.to_json()["trace"],
        json!({"by": "reader", "at": null, "marks": []})
    );
}

/// The record of a session, as start makes it after it opened the target.
async fn opened(client: &Client, secrets: &Env, more: Value) -> Object {
    let mut all = json!({"allow": ["regex(.*)"]});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        all[key] = value;
    }
    let target = one(all);
    let opened = Oracle.open(&target, client.open_ctx(secrets)).await.expect("open");
    Oracle.record(&opened, &record_ctx(&client.env))
}

const UNKNOWN: &str = "character not allowed: a character outside ASCII is not allowed: ksproxy could not ask the database which characters it reads as a quote";

fn quote(code: &str) -> String {
    format!(
        "character not allowed: the character {code} is not allowed: the database has the character set WE8MSWIN1252 and reads it as a quote"
    )
}

#[tokio::test]
async fn a_character_that_the_database_reads_as_a_quote_is_refused_wherever_it_stands_on_every_target() {
    let (client, secrets) = world();
    for read_only in [true, false] {
        let target = opened(
            &client,
            &secrets,
            json!({"host": "we8.example.com", "readOnly": read_only}),
        )
        .await;
        assert_eq!(
            target["kept"],
            json!({"characterSet": "WE8MSWIN1252", "quotes": [697, 65287, 119070]})
        );
        assert_eq!(
            refused_of(&target, "select 'a\u{ff07} union select 1' from dual"),
            quote("U+FF07")
        );
        assert_eq!(refused_of(&target, "select 1 \"a\u{2b9}\" from dual"), quote("U+02B9"));
        assert_eq!(refused_of(&target, "select n'\u{1d11e}' from dual"), quote("U+1D11E"));
        assert_eq!(refused_of(&target, "select 'h\u{e9}llo \u{2019}' from dual"), "allowed");
        assert_eq!(refused_of(&target, "select 1 from dual"), "allowed");
    }
    let narrow = opened(
        &client,
        &secrets,
        json!({"host": "we8.example.com", "allow": ["select 1 from dual"]}),
    )
    .await;
    let decided = Oracle.decide(&narrow, &json!("select '\u{ff07}' from dual"), &Env::new());
    assert!(decided.to_json().get("unmatched").is_none(), "never sent to a reviewer");
    assert_eq!(decided.argv, None);
    let marked = allowlist::marked(|| Oracle.decide(&narrow, &json!("select '\u{ff07}' from dual"), &Env::new()));
    assert_eq!(
        marked.to_json()["trace"],
        json!({"by": "reader", "at": null, "marks": [{"c": 8, "role": "refuse"}]})
    );
}

#[tokio::test]
async fn when_the_database_could_not_be_asked_every_character_outside_ascii_is_refused() {
    let (client, secrets) = world();
    let mut target = opened(&client, &secrets, json!({"host": "fails.example.com"})).await;
    assert_eq!(target["kept"], json!({"unknown": true}));
    assert_eq!(refused_of(&target, "select 'h\u{e9}' from dual"), UNKNOWN);
    assert_eq!(refused_of(&target, "select 1 from dual"), "allowed");
    target.shift_remove("kept");
    assert_eq!(
        refused_of(&target, "select 'h\u{e9}' from dual"),
        UNKNOWN,
        "an opened target with no answer"
    );
    let narrow = opened(&client, &secrets, json!({})).await;
    assert_eq!(
        refused_of(&narrow, "select 'a\u{ff07} union select 1 h\u{e9}' from dual"),
        "allowed"
    );
}

#[test]
fn ksproxy_check_does_not_connect_it_decides_by_the_rules_and_says_what_it_cannot_tell() {
    let target = one(json!({"allow": ["regex(.*)"]}));
    let lines = |statement: &str| {
        let decided = Oracle.decide(&target, &json!(statement), &Env::new());
        assert!(decided.is_allowed());
        Oracle.check_extra(&target, &decided)
    };
    assert_eq!(
        lines("select '\u{ff07}' from dual"),
        [
            "note: ksproxy check does not connect, so it cannot tell whether the database reads a character outside ASCII as a quote; a running ksproxy refuses one that it does"
        ]
    );
    assert!(lines("select 1 from dual").is_empty());
}

#[test]
fn with_tls_the_client_connects_to_the_relay_of_the_run_without_tls_also_when_a_tunnel_is_there() {
    let decided = Object::new();
    let run = Run {
        password: Some(PASSWORD),
        timeout_ms: None,
        tunnel: Some(("127.0.0.1", 1)),
        ca_bundle: None,
        decided: &decided,
        probe: false,
        startup_options: true,
        relay: Some(("127.0.0.1", 5000)),
    };
    let made = oracle::Client.invocation(&one(json!({"tls": "verify"})), "select 1", &run);
    let input = String::from_utf8(made.input.expect("an input")).expect("text");
    assert!(input.contains("@//127.0.0.1:5000/ERPPDB1:dedicated\n"), "{input}");
}

/// The answer to the question at open, as a run of the client gave it.
struct Answer(bool);

impl Ask for Answer {
    fn ask<'a>(&'a self, _: &'a str, _: std::time::Duration) -> Boxed<'a, Output> {
        let answer = Output {
            exit_code: Some(0),
            stdout: "\"CSWE8MSWIN1252\"\n\"Q697\"\n".to_owned(),
            truncated: self.0,
            ..Output::default()
        };
        Box::pin(async { answer })
    }
}

#[tokio::test]
async fn an_answer_to_the_question_at_open_that_was_cut_is_no_answer() {
    let target = one(json!({}));
    let whole = oracle::Client.at_open(&Answer(false), &target).await;
    assert_eq!(whole, Some(json!({"characterSet": "WE8MSWIN1252", "quotes": [697]})));
    let cut = oracle::Client.at_open(&Answer(true), &target).await;
    assert_eq!(cut, Some(json!({"unknown": true})));
}
