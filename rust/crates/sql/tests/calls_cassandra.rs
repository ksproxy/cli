//! test/cassandra-kind.test.js: the decisions and warnings, and `open`, `perform` and the doctor check of the kind
//! cassandra with a stand-in cqlsh.

use ksp_base::traits::{Kind, Opened, Performed, Tunnel};
use ksp_base::{Env, Object, js};
use ksp_sql::cassandra::{CQLSH_COMMANDS, Cassandra, cqlsh_forms};
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

#[path = "common/client.rs"]
mod client;
use client::{Client, stopped};

const PASSWORD: &str = "pa\"ss% #;word";
const WARNING: &str = "WARNING: cqlsh was built against 4.0.0, but this server is 5.0.9.  All features may not work!";

/// A stand-in cqlsh that keeps what it is given. A statement with "fail" ends with code 2; "select ping" asks the host
/// and port of the call once.
fn script(dir: &str) -> String {
    format!(
        r#"#!/bin/bash
d='{dir}'
if [ "$1" = --help ]; then
  [ -e "$d/sleep" ] && {{ echo $$ > "$d/pid"; exec sleep 120; }}
  printf '%s' "$HOME" > "$d/help-home"
  cat "$d/help" 2>/dev/null || echo '  --disable-history   Disable saving of history'
  exit "$(cat "$d/help-code" 2>/dev/null || echo 0)"
fi
printf '%s\n' "$@" > "$d/argv"
cat > "$d/stdin"
[ "$HOME" -ef . ] && echo yes > "$d/home-is-here"
pwd > "$d/cwd"
rm -rf "$d/files"; mkdir "$d/files"; cp -p ./* "$d/files/"
env > "$d/env"
echo '{WARNING}'
case "$(cat "$d/stdin")" in
  *fail*) echo rows; echo SyntaxException >&2; exit 2;;
  'select ping'*) port=${{@: -1}}; host=${{@: -2:1}}; exec 3<>"/dev/tcp/$host/$port"; printf ping >&3; cat <&3; echo;;
  *) echo ok;;
esac
"#
    )
}

struct World {
    client: Client,
    secrets: Env,
}

fn secrets_of(password: &str) -> Env {
    Env::from([("EVENTS_DB_PASSWORD".to_owned(), password.to_owned())])
}

impl World {
    fn new() -> World {
        let client = Client::new("cqlsh", "KSPROXY_CQLSH");
        client.put("cqlsh", &script(&client.dir));
        World {
            client,
            secrets: secrets_of(PASSWORD),
        }
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(format!("{}/{file}", self.client.dir)).unwrap_or_default()
    }

    fn argv(&self) -> Vec<String> {
        self.read("argv").lines().map(str::to_owned).collect()
    }

    async fn perform(&self, target: &Object, statement: &str, tunnel: Option<u16>) -> Performed {
        let mut record = target.clone();
        record.insert("program".to_owned(), self.client.program.clone().into());
        let opened = Opened {
            target: record.clone(),
            tunnel: tunnel.map(|port| Arc::new(At(port)) as Arc<dyn Tunnel>),
            ..Opened::default()
        };
        let input = Value::from(statement);
        let decided = Cassandra.decide(&record, &json!("select 1"), &Env::new());
        let ctx = self.client.call_ctx(&self.secrets, &input, &opened);
        Cassandra.perform(&record, &decided, ctx).await.expect("a run")
    }

    /// Open and its lines.
    async fn open(&self, target: &Object) -> (Result<Opened, String>, Vec<String>) {
        self.client.said.lock().expect("the lines").clear();
        let opened = Cassandra.open(target, self.client.open_ctx(&self.secrets)).await;
        let said = self.client.said.lock().expect("the lines").clone();
        (opened.map_err(|e| e.error), said)
    }

    async fn doctor(&self, target: &Object, extras: Value) -> ksp_base::traits::Checkup {
        let opened = Opened {
            target: target.clone(),
            extras: extras.as_object().cloned().unwrap_or_default(),
            ..Opened::default()
        };
        Cassandra.doctor(self.client.check_ctx(&self.secrets, &opened)).await
    }
}

/// A tunnel whose listener is at this port.
struct At(u16);

impl Tunnel for At {
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        Some(("127.0.0.1".to_owned(), self.0, None))
    }
}

/// The entry of the JavaScript test with these fields changed; a null takes a field out.
fn entry(more: Value) -> Value {
    let mut entry = json!({
        "name": "events-db", "host": "db1.example.com", "keyspace": "events", "user": "agent_ro",
        "passwordEnv": "EVENTS_DB_PASSWORD", "allow": ["select ..."],
    });
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        if value.is_null() {
            entry.as_object_mut().expect("an entry").shift_remove(&key);
        } else {
            entry[key] = value;
        }
    }
    entry
}

fn validate(more: Value) -> Result<Object, String> {
    let entry = entry(more).as_object().cloned().unwrap_or_default();
    let reviewers = Object::new();
    let mut seen_ports = std::collections::BTreeSet::new();
    let mut ctx = ksp_base::traits::ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    Cassandra
        .validate(&entry, "entry \"events-db\"", &mut ctx)
        .map_err(|e| e.0)
}

fn target(more: Value) -> Object {
    validate(more).expect("a good entry")
}

fn decide(target: &Object, statement: &str) -> Value {
    Cassandra.decide(target, &json!(statement), &Env::new()).to_json()
}

#[test]
fn the_names_of_the_kind_and_its_entry() {
    let names = Cassandra.names();
    assert_eq!(
        (names.key, names.flag, names.label, names.word),
        ("cassandra", None, "cass", "cassandra")
    );
    assert_eq!(Cassandra.tool().name, "cassandra_query");
    let target = target(json!({}));
    assert_eq!(
        (&target["port"], &target["keyspace"], &target["readOnly"]),
        (&json!(9042), &json!("events"), &json!(true))
    );
    assert_eq!(Cassandra.tunnel_problem(&target), None);
    assert_eq!(
        Cassandra.tunnel_to(&target, &Env::new()),
        Ok("db1.example.com:9042".to_owned())
    );
    let tls = |more: Value| validate(more).map(|t| t["tls"].clone());
    assert_eq!(tls(json!({})), Ok(json!("off")));
    assert_eq!(tls(json!({"tls": "require"})), Ok(json!("require")));
    assert_eq!(tls(json!({"tls": "verify"})), Ok(json!("verify")));
    assert_eq!(tls(json!({"caFile": "/etc/ca.pem"})), Ok(json!("verify")));
    for value in ["prefer", "off"] {
        assert_eq!(
            tls(json!({"tls": value})),
            Err("entry \"events-db\": tls: must be \"verify\" or \"require\"".to_owned())
        );
    }
    assert!(
        validate(json!({"database": "x"}))
            .unwrap_err()
            .contains("unknown key \"database\"")
    );
    assert!(
        validate(json!({"uriEnv": "EVENTS_URI"}))
            .unwrap_err()
            .contains("unknown key \"uriEnv\"")
    );
}

#[test]
fn a_keyspace_is_optional() {
    let target = target(json!({"keyspace": null}));
    assert_eq!(target["keyspace"], Value::Null);
    assert_eq!(
        Cassandra.opening_message(&target, None),
        "agent_ro@db1.example.com:9042, read-only"
    );
    let other =
        validate(json!({"keyspace": null, "user": null, "userEnv": "CASS_USER", "tls": "require"})).expect("good");
    assert_eq!(
        Cassandra.opening_message(&other, None),
        "user from CASS_USER at db1.example.com:9042, read-only, TLS require"
    );
    assert_eq!(
        validate(json!({"keyspace": "-x"})),
        Err("entry \"events-db\": keyspace: must be 1 to 63 letters, digits, \"_\", \"-\" and \".\", not starting with \"-\"".to_owned())
    );
    let mut nulled = entry(json!({}));
    nulled["keyspace"] = Value::Null;
    let reviewers = Object::new();
    let mut seen_ports = std::collections::BTreeSet::new();
    let mut ctx = ksp_base::traits::ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    let entry = nulled.as_object().cloned().expect("an entry");
    assert!(
        Cassandra
            .validate(&entry, "e", &mut ctx)
            .unwrap_err()
            .0
            .contains("keyspace: must be")
    );
    let line = "- This target has no keyspace: write a table as keyspace.table.";
    assert!(Cassandra.agent_section(&target).contains(&format!("\n{line}\n")));
    assert!(
        !Cassandra
            .agent_section(&validate(json!({})).expect("good"))
            .contains(line)
    );
}

#[test]
fn the_opening_line_names_tls_only_where_the_target_has_it() {
    let line = |more: Value| Cassandra.opening_message(&target(more), None);
    assert_eq!(line(json!({})), "agent_ro@db1.example.com:9042/events, read-only");
    assert_eq!(
        line(json!({"tls": "require", "readOnly": false})),
        "agent_ro@db1.example.com:9042/events, read-write, TLS require"
    );
    assert_eq!(
        line(json!({"caFile": "/etc/ca.pem"})),
        "agent_ro@db1.example.com:9042/events, read-only, TLS verify with caFile"
    );
}

#[tokio::test]
async fn a_call_gives_cqlsh_fixed_options_the_statement_on_stdin_and_the_password_in_a_private_file() {
    let world = World::new();
    let done = world.perform(&target(json!({})), "select * from clicks", None).await;
    assert_eq!(
        (done.exit_code, done.stdout.as_str()),
        (Some(0), "ok\n"),
        "{}",
        done.stderr
    );
    assert_eq!(
        world.argv(),
        [
            "--cqlshrc",
            "cqlshrc",
            "--credentials",
            "credentials",
            "--no-color",
            "--disable-history",
            "--connect-timeout",
            "5",
            "--request-timeout",
            "20",
            "-k",
            "events",
            "db1.example.com",
            "9042"
        ]
    );
    assert_eq!(world.read("stdin"), "select * from clicks;\n");
    assert_eq!(world.read("files/cqlshrc"), "");
    assert_eq!(
        world.read("files/credentials"),
        format!("[plain_text_auth]\nusername = agent_ro\npassword = {PASSWORD}\n")
    );
    for file in ["cqlshrc", "credentials"] {
        let path = format!("{}/files/{file}", world.client.dir);
        assert_eq!(
            fs::metadata(path).expect("the file").permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(world.read("home-is-here"), "yes\n");
    assert!(!std::path::Path::new(js::trim(&world.read("cwd"))).exists());
    assert_eq!(world.client.work_folders(), 0);
    // The password is in the file alone.
    assert!(!world.read("env").contains("pa\"ss") && !world.read("argv").contains("pa\"ss"));
    // Without a keyspace cqlsh gets no -k.
    world
        .perform(&target(json!({"keyspace": null})), "select 1 ;  ", None)
        .await;
    assert!(!world.argv().contains(&"-k".to_owned()));
    assert_eq!(world.read("stdin"), "select 1 ;  \n");
    assert_eq!(world.argv()[world.argv().len() - 2..], ["db1.example.com", "9042"]);
    world.perform(&target(json!({})), "select 1", Some(5555)).await;
    assert_eq!(world.argv()[world.argv().len() - 2..], ["127.0.0.1", "5555"]);
}

#[tokio::test]
async fn a_failed_statement_keeps_the_code_and_the_version_warning_is_dropped() {
    let world = World::new();
    let done = world.perform(&target(json!({})), "select fail", None).await;
    assert_eq!((done.exit_code, done.stdout.as_str()), (Some(2), "rows\n"));
}

#[tokio::test]
async fn open_finds_the_program_and_runs_its_help_in_a_private_home() {
    let world = World::new();
    let target = target(json!({}));
    let (opened, said) = world.open(&target).await;
    let opened = opened.expect("open");
    assert!(said.is_empty());
    assert_eq!(
        opened.extras,
        json!({"program": world.client.program})
            .as_object()
            .cloned()
            .expect("extras")
    );
    let home = world.read("help-home");
    assert!(home.starts_with(&format!("{}/state/run/", world.client.dir)), "{home}");
    assert!(!std::path::Path::new(&home).exists());
    // The question at open asks the version of the server.
    assert_eq!(world.read("stdin"), "select release_version from system.local;\n");
    let (keyless, _) = world.open(&validate(json!({"keyspace": null})).expect("good")).await;
    assert!(keyless.is_ok());
}

#[tokio::test]
async fn scylla_cqlsh_and_a_program_that_cannot_say_its_help_stop_the_target() {
    let world = World::new();
    let target = target(json!({}));
    world
        .client
        .put("help", "  --execute   Execute the statement and quit.\n");
    let (opened, said) = world.open(&target).await;
    assert_eq!(
        opened.map(|_| ()),
        Err("this cqlsh is not the one of Apache Cassandra: its --help has no --disable-history".to_owned())
    );
    assert_eq!(
        said,
        [
            "ksproxy runs the cqlsh of Apache Cassandra, for ScyllaDB too, not scylla-cqlsh: install it, or name it in KSPROXY_CQLSH"
        ]
    );
    let checked = world.doctor(&target, json!({})).await;
    assert!(!checked.ok && checked.detail.contains("not the one of Apache Cassandra"));
    assert!(checked.way_out.expect("a way out").contains("scylla-cqlsh"));
    world.client.remove("help");
    world.client.put("help-code", "1");
    let (opened, said) = world.open(&target).await;
    let program = &world.client.program;
    assert_eq!(opened.map(|_| ()), Err(format!("could not run {program} --help")));
    assert_eq!(
        said,
        [format!(
            "ksproxy reads the help of cqlsh to know which program it is; check that {program} runs"
        )]
    );
}

#[tokio::test]
async fn a_password_that_the_credentials_file_cannot_hold_stops_the_target() {
    let mut world = World::new();
    let target = target(json!({}));
    let refused =
        "the password starts or ends with a space or holds a line end, which the credentials file of cqlsh cannot hold";
    for password in [" x", "x ", "\tx", "x\u{a0}", "x\u{1f}", "x\u{85}", "a\nb", "a\rb"] {
        world.secrets = secrets_of(password);
        let (opened, said) = world.open(&target).await;
        assert_eq!(opened.map(|_| ()), Err(refused.to_owned()), "{password:?}");
        assert_eq!(said, ["change the password of the user"]);
    }
    for password in ["a b", "\u{feff}x"] {
        world.secrets = secrets_of(password);
        assert!(world.open(&target).await.0.is_ok(), "{password:?}");
    }
}

#[tokio::test]
async fn the_doctor_check_asks_the_version_of_the_server() {
    let world = World::new();
    let checked = world
        .doctor(&target(json!({})), json!({"program": world.client.program}))
        .await;
    assert!(checked.ok);
    assert_eq!(checked.detail, "select release_version from system.local answered");
}

#[test]
fn a_read_only_target_passes_only_select_list_describe_and_desc() {
    let any = target(json!({"allow": ["regex(.*)"]}));
    for statement in ["select * from t", "LIST roles", "describe tables", "desc keyspaces"] {
        assert_eq!(decide(&any, statement)["allowed"], true, "{statement}");
    }
    let words = [
        "insert", "update", "delete", "truncate", "create", "alter", "drop", "grant", "revoke", "begin", "apply", "add",
    ];
    for word in words {
        let statement = if word == "begin" {
            "begin batch insert into t (a) values (1) apply batch".to_owned()
        } else {
            format!("{word} x")
        };
        let decision = decide(&any, &statement);
        let reason = format!("\"{word}\" can change data or the schema, and this target is read-only");
        assert_eq!(
            (
                &decision["allowed"],
                &decision["reason"],
                &decision["short"],
                &decision["needs"]
            ),
            (
                &json!(false),
                &json!(reason),
                &json!("read-only target"),
                &json!("set \"readOnly\": false on the target")
            )
        );
    }
    let writable = target(json!({"allow": ["regex(.*)"], "readOnly": false}));
    for statement in [
        "insert into t (a) values (1)",
        "begin batch insert into t (a) values (1) apply batch",
        "drop table t",
    ] {
        assert_eq!(decide(&writable, statement)["allowed"], true, "{statement}");
    }
}

#[test]
fn a_command_of_cqlsh_is_refused_on_every_target_and_under_every_rule() {
    assert_eq!(CQLSH_COMMANDS.len(), 21);
    for read_only in [true, false] {
        let target = target(json!({"allow": ["regex(.*)"], "readOnly": read_only}));
        for word in CQLSH_COMMANDS {
            let statement = if word == "use" {
                "USE events".to_owned()
            } else {
                format!("{word} x")
            };
            let decision = decide(&target, &statement);
            assert_eq!(decision["allowed"], false, "{word}");
            assert_eq!(decision["reason"], format!("\"{word}\" is a command of cqlsh, not CQL"));
            assert_eq!(decision["short"], "client command");
            assert!(decision.get("needs").is_none() && decision.get("unmatched").is_none());
        }
    }
    assert_eq!(
        decide(&target(json!({"allow": ["regex(.*)"]})), "select copy from t")["allowed"],
        true
    );
}

#[test]
fn a_first_word_that_is_not_letters_is_refused() {
    let target = target(json!({"allow": ["regex(.*)"], "readOnly": false}));
    for statement in [
        "(select 1)",
        "@file",
        "1 x",
        "\"use\" x",
        "'x'",
        "_x 1",
        ".quit",
        "! ls",
        "-x",
        "$$a$$",
    ] {
        let decision = decide(&target, statement);
        assert_eq!(decision["allowed"], false, "{statement}");
        assert_eq!(
            decision["reason"], "a cql statement must start with a word of letters",
            "{statement}"
        );
        assert_eq!(decision["short"], "invalid statement");
        assert!(decision.get("unmatched").is_none());
    }
}

#[test]
fn the_reader_and_the_block_list_come_first() {
    let blocking = target(json!({"allow": ["select ..."], "block": ["copy ..."]}));
    assert_eq!(
        decide(&blocking, "select 1; drop table t")["short"],
        "more than one statement"
    );
    assert_eq!(decide(&blocking, "select 1 -- x")["short"], "comment");
    let reason = decide(&blocking, "copy t to 'x'")["reason"]
        .as_str()
        .expect("a reason")
        .to_owned();
    assert!(reason.to_ascii_lowercase().starts_with("blocked"), "{reason}");
    let plain = Cassandra.decide(&blocking, &json!("select 1"), &Env::new());
    assert_eq!(plain.argv, Some(vec!["select".to_owned(), "1".to_owned()]));
    assert_eq!(
        decide(&target(json!({"allow": ["select 2"]})), "select 1")["unmatched"],
        true
    );
}

#[test]
fn the_notes_for_the_agent() {
    let text = Cassandra.agent_section(&target(json!({})));
    assert!(text.contains("### Cassandra target `events-db`"), "{text}");
    assert!(
        text.contains("\n- Read-only: a statement that changes data or the schema is refused.\n"),
        "{text}"
    );
    assert!(text.contains("SELECT, LIST, DESCRIBE or DESC"), "{text}");
    assert!(text.contains("\n- One statement of CQL: a `;` only at the very end, no comments. Quote a string with single quotes and double a quote inside it, or write it between `$$`.\n"), "{text}");
    assert!(!text.contains("plain SQL"));
    assert_eq!(
        decide(&target(json!({})), "select * from t where a = $$x$$")["allowed"],
        true
    );
}

#[test]
fn the_warnings_of_the_rules() {
    let warned = |rules: Value, more: Value| {
        let mut entry = json!({ "allow": rules });
        for (key, value) in more.as_object().cloned().unwrap_or_default() {
            entry[key] = value;
        }
        Cassandra.rule_warnings(&target(entry)).expect("warnings")
    };
    assert_eq!(warned(json!(["begin batch ..."]), json!({})).len(), 1);
    assert!(warned(json!(["begin batch ..."]), json!({"readOnly": false})).is_empty());
    for rule in ["select ...", "list roles", "describe tables", "desc keyspaces"] {
        assert!(warned(json!([rule]), json!({})).is_empty(), "{rule}");
    }
    let never = |why: &str| vec![format!("allow[1]: this rule never allows anything: {why}")];
    for read_only in [true, false] {
        let with = |rule: &str| warned(json!(["select ...", rule]), json!({"readOnly": read_only}));
        for rule in ["copy ...", "use events", "consistency quorum", "source ..."] {
            assert_eq!(with(rule), never("a command of cqlsh is always refused"), "{rule}");
        }
        assert_eq!(
            with("* from t"),
            never("a cql statement must start with a word of letters")
        );
        assert!(with("...").is_empty() && with("regex(copy x)").is_empty());
    }
    assert_eq!(
        warned(json!(["select ...", "insert into t ..."]), json!({})),
        never("set \"readOnly\": false on the target")
    );
}

#[test]
fn the_password_as_cqlsh_prints_it_is_hidden() {
    let hidden = |password: &str| {
        let mut forms = Cassandra.hidden_forms(&target(json!({})), &secrets_of(password));
        forms.sort();
        forms
    };
    let sorted = |forms: &[&str]| {
        let mut forms: Vec<String> = forms.iter().map(|f| (*f).to_owned()).collect();
        forms.sort();
        forms
    };
    assert_eq!(hidden("a\\b"), sorted(&["a\\\\b", "a\\\\\\\\b"]));
    assert_eq!(
        hidden("a\tb\u{1}c\u{7f}d\u{a0}e"),
        sorted(&["a\\tb\\x01c\\x7fd\\xa0e", "a\\\\tb\\\\u0001c\\x7fd\\xa0e"])
    );
    assert_eq!(hidden("o'k"), ["o''k"]);
    assert!(hidden("plain").is_empty() && cqlsh_forms("plain").is_empty());
    assert_eq!(Cassandra.secrets(&target(json!({}))).env, ["EVENTS_DB_PASSWORD"]);
}

#[test]
fn what_a_user_from_a_variable_gives_and_the_places_of_the_words() {
    let target = target(json!({"user": null, "userEnv": "CASS_USER"}));
    let secrets = |user: &str| {
        Env::from([
            ("CASS_USER".to_owned(), user.to_owned()),
            ("EVENTS_DB_PASSWORD".to_owned(), "p".to_owned()),
        ])
    };
    assert_eq!(Cassandra.value_problem(&target, &secrets("agent_ro"), false), None);
    let problem = Cassandra
        .value_problem(&target, &secrets("-u x"), false)
        .expect("a problem");
    assert!(problem.contains("CASS_USER"), "{problem}");
    assert_eq!(Cassandra.shown_secrets(&target), ["CASS_USER"]);
    assert!(Cassandra.has_word_places());
    let places = Cassandra.word_places(&json!("select 1")).expect("places");
    assert_eq!(places.words.len(), 2);
}

#[tokio::test]
async fn a_stop_ends_the_help_of_cqlsh() {
    let world = World::new();
    let target = target(json!({}));
    let began = std::time::Instant::now();
    let ((opened, _), _) = stopped(&world.client, world.open(&target)).await;
    // Well before the 10 s after which the run of --help ends by itself.
    assert!(began.elapsed() < std::time::Duration::from_secs(8), "the help ran on");
    assert_eq!(
        opened.map(|_| ()),
        Err(format!("could not run {} --help", world.client.program))
    );
}

#[test]
fn the_sample_of_init_is_a_valid_entry() {
    let sample = Cassandra.sample();
    assert_eq!(sample.len(), 1);
    let reviewers = Object::new();
    let mut seen_ports = std::collections::BTreeSet::new();
    let mut ctx = ksp_base::traits::ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    let target = Cassandra.validate(&sample[0], "entry", &mut ctx).expect("valid");
    assert_eq!(target["keyspace"], "events");
    for rule in target["allow"].as_array().expect("rules") {
        let statement = rule.as_str().expect("a rule").replace("\\*", "*");
        let statement = statement
            .strip_suffix(" *")
            .map_or(statement.clone(), |head| format!("{head} 1"));
        assert_eq!(decide(&target, &statement)["allowed"], true, "{statement}");
    }
}

fn pem(name: &str, part: &str) -> String {
    let cases = js::parse(include_str!("../../base/tests/data/tls-cases.json")).expect("JSON");
    cases["certificates"][name][part].as_str().expect("a PEM").to_owned()
}

/// A TLS server with the certificate `name` that answers the first bytes with "pong " and them, and closes.
async fn server(name: &str) -> u16 {
    let chain = vec![CertificateDer::from_pem_slice(pem(name, "pem").as_bytes()).expect("a certificate")];
    let key = PrivateKeyDer::from_pem_slice(pem(name, "key").as_bytes()).expect("a key");
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("a config");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(socket).await else {
                    return;
                };
                let mut said = [0; 4];
                if tls.read_exact(&mut said).await.is_ok() {
                    tls.write_all(&[b"pong ", &said[..]].concat()).await.ok();
                    tls.shutdown().await.ok();
                }
            });
        }
    });
    port
}

#[tokio::test]
async fn with_tls_cqlsh_talks_plain_to_a_loopback_port_of_the_call() {
    let world = World::new();
    world.client.put("root.pem", &pem("root", "pem"));
    let port = server("address").await;
    let ca = format!("{}/root.pem", world.client.dir);
    for more in [json!({"caFile": ca}), json!({"tls": "require"})] {
        let mut more = more;
        more["host"] = json!("127.0.0.1");
        more["port"] = json!(port);
        // With a tunnel too, the relay connects to it, and cqlsh to the relay: never to the tunnel, where it would
        // send the password in plain text.
        let done = world.perform(&target(more), "select ping", Some(port)).await;
        assert_eq!(done.stdout, "pong ping\n", "{}", done.stderr);
        let args = world.argv();
        assert_eq!(args[args.len() - 2], "127.0.0.1");
        assert_ne!(args[args.len() - 1], port.to_string());
        assert!(!args.contains(&"--ssl".to_owned()));
    }
}

#[tokio::test]
async fn a_certificate_of_the_wrong_ca_or_name_stops_the_target() {
    let world = World::new();
    world.client.put("root.pem", &pem("root", "pem"));
    // The certificate names web1.example.com and nothing else, so localhost is not it.
    let port = server("direct").await;
    let ca = format!("{}/root.pem", world.client.dir);
    for more in [json!({"tls": "verify"}), json!({"caFile": ca})] {
        let mut more = more;
        more["host"] = json!("localhost");
        more["port"] = json!(port);
        let (opened, said) = world.open(&target(more)).await;
        assert_eq!(
            opened.map(|_| ()),
            Err("the server's TLS certificate did not verify".to_owned())
        );
        assert!(
            said[0].starts_with("the certificate was checked against"),
            "{}",
            said[0]
        );
    }
}

#[tokio::test]
async fn without_tls_cqlsh_talks_to_the_server_itself() {
    let world = World::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut said = [0; 4];
            if socket.read_exact(&mut said).await.is_ok() {
                socket.write_all(&[b"plain ", &said[..]].concat()).await.ok();
            }
        }
    });
    let done = world
        .perform(&target(json!({"host": "127.0.0.1", "port": port})), "select ping", None)
        .await;
    assert_eq!(done.stdout, "plain ping\n", "{}", done.stderr);
    assert_eq!(world.argv().last(), Some(&port.to_string()));
}
