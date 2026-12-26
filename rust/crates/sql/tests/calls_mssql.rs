//! `open`, `perform` and the doctor check of the kind mssql: the cases of test/mssql-kind.test.js that start a program,
//! with the stand-in of that file, test/fixtures/fake-sqlcmd.js.

use ksp_base::traits::{Decided, Kind, Opened, RecordCtx};
use ksp_base::{Env, Object};
use ksp_sql::mssql::{self, Mssql, marker};
use serde_json::{Value, json};

#[path = "common/client.rs"]
mod client;
use client::{Client, Listening, stopped, target};

const PASSWORD: &str = "Pa\"ss word";
const FAKE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures/fake-sqlcmd.js");
const WRONG: &str = "this sqlcmd is not Microsoft's Go sqlcmd 1.10.0 or newer";
const WRONG_WAY: &str = "install Microsoft's sqlcmd (the Go version) 1.10.0 or newer, or name it in KSPROXY_SQLCMD";

fn entry(more: Value) -> Value {
    let mut entry = json!({
        "name": "orders",
        "host": "db1.example.com",
        "database": "orders",
        "user": "agent_ro",
        "passwordEnv": "ORDERS_DB_PASSWORD",
        "allow": ["select ..."],
    });
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        entry[key] = value;
    }
    entry
}

fn target_of(entry: Value) -> Object {
    target(&Mssql, entry)
}

fn one(more: Value) -> Object {
    target(&Mssql, entry(more))
}

/// The environment of `ksproxy start`, with the stand-in of the JavaScript tests as sqlcmd, which node runs.
fn world() -> (Client, Env) {
    let mut client = Client::new("sqlcmd", "KSPROXY_SQLCMD");
    client.env.insert("KSPROXY_SQLCMD".to_owned(), FAKE.to_owned());
    // With a long folder more: the stand-in answers with its whole environment, and a Mac runner has a long PATH.
    let path = std::env::var("PATH").expect("a PATH with node") + ":/" + &"long".repeat(200);
    client.env.insert("PATH".to_owned(), path);
    client.env.insert("LANG".to_owned(), "C".to_owned());
    // The folder behind its links, as a program sees its own: the temporary folder of a Mac is a link.
    let dir = std::fs::canonicalize(&client.dir).expect("the folder");
    let state = format!("{}/state", dir.to_string_lossy());
    client.env.insert("KSPROXY_STATE_DIR".to_owned(), state);
    let secrets = Env::from([("ORDERS_DB_PASSWORD".to_owned(), PASSWORD.to_owned())]);
    (client, secrets)
}

/// The stand-in under another name, which changes its answer to --version.
fn renamed(client: &mut Client, name: &str) {
    let link = format!("{}/{name}", client.dir);
    std::os::unix::fs::symlink(std::fs::canonicalize(FAKE).expect("the fixture"), &link).expect("a link");
    client.env.insert("KSPROXY_SQLCMD".to_owned(), link);
}

fn opened_with(extras: Value) -> Opened {
    Opened {
        extras: extras.as_object().cloned().unwrap_or_default(),
        ..Opened::default()
    }
}

async fn perform(client: &Client, secrets: &Env, target: &Object, statement: &str, opened: &Opened) -> (i32, String) {
    let mut target = target.clone();
    target.insert("program".to_owned(), FAKE.into());
    let input = Value::from(statement);
    let decided = Decided::from(ksp_base::allowlist::Decision::Allowed {
        rule: String::new(),
        trace: None,
    });
    let mut ctx = client.call_ctx(secrets, &input, opened);
    // The whole answer of the stand-in, however long the environment of this machine is.
    ctx.max_bytes = 64 * 1024;
    let done = Mssql.perform(&target, &decided, ctx).await.expect("a call");
    (done.exit_code.unwrap_or(-1), done.stdout)
}

/// What the stand-in saw of a run that passed: its arguments, environment, file and folder.
async fn seen(client: &Client, secrets: &Env, target: &Object, statement: &str, opened: &Opened) -> Value {
    let (code, stdout) = perform(client, secrets, target, statement, opened).await;
    assert_eq!(code, 0, "{stdout}");
    ksp_base::js::parse(&stdout).expect("the JSON of the stand-in")
}

fn texts(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("a list")
        .iter()
        .map(|v| v.as_str().expect("a text"))
        .collect()
}

#[tokio::test]
async fn the_run_of_a_call_the_arguments_the_file_and_the_environment() {
    let (mut client, secrets) = world();
    client
        .env
        .insert("SQLCMDSERVER".to_owned(), "other.example.com".to_owned());
    client.env.insert("SQLCMDINI".to_owned(), "/x".to_owned());
    let got = seen(
        &client,
        &secrets,
        &one(json!({})),
        "select name from dbo.t;",
        &Opened::default(),
    )
    .await;
    assert_eq!(
        texts(&got["argv"]),
        [
            "-S",
            "tcp:db1.example.com,1433",
            "-U",
            "agent_ro",
            "-d",
            "orders",
            "-x",
            "-b",
            "-l",
            "5",
            "-N",
            "disable",
            "-k",
            "1",
            "-s",
            "\u{1f}",
            "-y",
            "0",
            "-i",
            "query.sql",
        ]
    );
    let lines: Vec<&str> = got["text"].as_str().expect("the file").split('\n').collect();
    assert_eq!(lines.len(), 5);
    assert_eq!((lines[0], lines[1]), ("select name from dbo.t;", "GO"));
    assert!(
        lines[2].starts_with("print N'ksproxy-end-") && lines[2].ends_with('\''),
        "{}",
        lines[2]
    );
    assert_eq!(&lines[3..], ["GO", ""]);
    assert_eq!(got["mode"], 0o600);
    assert_eq!(got["env"]["HOME"], got["cwd"]);
    assert_eq!(texts(&got["home"]), ["query.sql"]);
    assert_eq!(got["env"]["SQLCMDUSER"], "agent_ro");
    assert_eq!(got["env"]["SQLCMDPASSWORD"], PASSWORD);
    let env = got["env"].as_object().expect("the environment");
    let mut ours: Vec<&String> = env
        .keys()
        .filter(|k| k.starts_with("SQL") || k.starts_with("SSL"))
        .collect();
    ours.sort();
    assert_eq!(ours, ["SQLCMDPASSWORD", "SQLCMDUSER"]);
    // SQLCMDPASSWORD is the only variable that holds the password.
    let holding: Vec<&String> = env
        .iter()
        .filter(|(_, value)| value.as_str().is_some_and(|v| v.contains(PASSWORD)))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(holding, ["SQLCMDPASSWORD"]);
    assert!(!std::path::Path::new(got["cwd"].as_str().expect("a folder")).exists());
    assert_eq!(client.work_folders(), 0);
}

#[tokio::test]
async fn each_call_has_a_marker_of_its_own() {
    let (client, secrets) = world();
    let mut markers = Vec::new();
    for _ in 0..2 {
        let got = seen(&client, &secrets, &one(json!({})), "select 1", &Opened::default()).await;
        markers.push(
            got["text"]
                .as_str()
                .expect("the file")
                .split('\n')
                .nth(2)
                .map(str::to_owned),
        );
    }
    assert_ne!(markers[0], markers[1]);
}

#[tokio::test]
async fn each_tls_gives_sqlcmd_its_own_options() {
    let (client, secrets) = world();
    let bundle = opened_with(json!({"caBundle": "/tmp/bundle.pem"}));
    let cases: [(Value, &[&str], Value); 4] = [
        (json!({}), &["-N", "disable"], Value::Null),
        (json!({"tls": "require"}), &["-N", "true", "-C"], Value::Null),
        (json!({"tls": "verify"}), &["-N", "true"], "/tmp/bundle.pem".into()),
        (json!({"caFile": "/etc/ca.pem"}), &["-N", "true"], "/etc/ca.pem".into()),
    ];
    for (extra, options, file) in cases {
        let got = seen(&client, &secrets, &one(extra), "select 1", &bundle).await;
        let argv = texts(&got["argv"]);
        let at = |flag| argv.iter().position(|a| *a == flag).expect("a flag");
        assert_eq!(&argv[at("-N")..at("-k")], options);
        assert_eq!(got["env"]["SSL_CERT_FILE"], file);
        // Go reads the folders of the system beside SSL_CERT_FILE, so with a caFile they are one that holds nothing.
        let folder = got["env"]["SSL_CERT_DIR"].as_str();
        let expected = format!("{}/no-certs", got["cwd"].as_str().expect("a folder"));
        assert_eq!(folder, (file == "/etc/ca.pem").then_some(expected.as_str()));
    }
    assert_eq!(
        Mssql.opening_message(&one(json!({})), None),
        "agent_ro@db1.example.com:1433/orders, read-only"
    );
}

#[tokio::test]
async fn a_tunnel_dials_the_loopback_address_under_the_real_name() {
    let (client, secrets) = world();
    let opened = Opened {
        tunnel: Some(std::sync::Arc::new(Listening(None))),
        ..Opened::default()
    };
    let got = seen(&client, &secrets, &one(json!({"tls": "verify"})), "select 1", &opened).await;
    let argv = texts(&got["argv"]);
    assert_eq!(argv[1], "tcp:127.0.0.1,40001");
    assert_eq!(&argv[12..14], ["--server-name", "db1.example.com"]);
    let port = one(json!({"tls": "require", "port": 1500}));
    let got = seen(&client, &secrets, &port, "select 1", &Opened::default()).await;
    assert_eq!(texts(&got["argv"])[1], "tcp:db1.example.com,1500");
}

#[tokio::test]
async fn a_call_passed_only_with_0_and_the_marker_last_which_is_cut() {
    let (client, secrets) = world();
    let target = one(json!({}));
    let none = Opened::default();
    let run = async |statement| perform(&client, &secrets, &target, statement, &none).await;
    assert_eq!(run("select newline").await, (0, "row\n".to_owned()));
    assert_eq!(run("select 'unfinished'").await, (1, "half\n".to_owned()));
    let (code, stdout) = run("select * from fail").await;
    assert_eq!(code, 1);
    assert!(stdout.contains("Invalid object name 'fail'"), "{stdout}");
    assert!(!marker::passed(0, &stdout));
}

#[tokio::test]
async fn a_stop_ends_a_run_that_hangs_and_removes_its_folder() {
    let (mut client, secrets) = world();
    // The shell stand-in of the other kinds, which sleeps when told to.
    client.env.insert("KSPROXY_SQLCMD".to_owned(), client.program.clone());
    let input = Value::from("select 1");
    let none = Opened::default();
    let mut target = one(json!({}));
    target.insert("program".to_owned(), client.program.clone().into());
    let decided = Decided::from(ksp_base::allowlist::Decision::Allowed {
        rule: String::new(),
        trace: None,
    });
    let call = Mssql.perform(&target, &decided, client.call_ctx(&secrets, &input, &none));
    let (done, soon) = stopped(&client, call).await;
    let done = done.expect("a call");
    assert!(soon && done.timed_out);
    assert_eq!(client.work_folders(), 0);
}

#[tokio::test]
async fn open_knows_the_program_by_its_version_and_refuses_any_other_sqlcmd() {
    let (mut client, secrets) = world();
    let target = one(json!({}));
    let opened = Mssql.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.extras["server"], "sqlserver");
    let record = Mssql.record(
        &opened,
        &RecordCtx {
            env: &client.env,
            selected: &[],
            secret_files: &[],
            reviewed: false,
        },
    );
    assert_eq!(record["state"], "up");
    for name in ["sqlcmd-old", "sqlcmd-odbc"] {
        renamed(&mut client, name);
        client.said.lock().expect("the lines").clear();
        let failed = Mssql
            .open(&target, client.open_ctx(&secrets))
            .await
            .expect_err("refused");
        assert_eq!(failed.error, WRONG);
        assert_eq!(*client.said.lock().expect("the lines"), [WRONG_WAY]);
    }
    assert_eq!(client.work_folders(), 0);
}

#[tokio::test]
async fn open_of_a_tunnelled_target_asks_through_the_tunnel() {
    let (client, secrets) = world();
    let mut ctx = client.open_ctx(&secrets);
    ctx.tunnel = Some(std::sync::Arc::new(Listening(None)));
    Mssql.open(&one(json!({})), ctx).await.expect("open");
}

#[tokio::test]
async fn the_doctor_check_asks_select_1_and_checks_the_program_first() {
    let (mut client, secrets) = world();
    let opened = Opened {
        target: one(json!({})),
        ..Opened::default()
    };
    let good = Mssql.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!((good.ok, good.detail.as_str()), (true, "select 1 answered"));
    renamed(&mut client, "sqlcmd-old");
    let old = Mssql.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!((old.ok, old.detail.as_str()), (false, WRONG));
}

#[tokio::test]
async fn a_certificate_that_does_not_verify_skips_the_target_and_fails_the_doctor_check() {
    let (client, secrets) = world();
    let target = one(json!({"host": "bad-cert.example.com", "tls": "verify"}));
    let way = "the certificate was checked against the system's CAs and the \"host\" of this target; name the CA that signed it in \"caFile\", or set \"tls\" to \"require\" to skip the check";
    let failed = Mssql
        .open_on(&target, client.open_ctx(&secrets), "linux")
        .await
        .expect_err("refused");
    assert_eq!(failed.error, "the server's TLS certificate did not verify");
    assert_eq!(*client.said.lock().expect("the lines"), [way]);
    let opened = Opened {
        target,
        ..Opened::default()
    };
    let checked = Mssql.doctor_on(client.check_ctx(&secrets, &opened), "linux").await;
    assert_eq!(
        (checked.ok, checked.detail.as_str(), checked.way_out.as_deref()),
        (false, "the server's TLS certificate did not verify", Some(way))
    );
}

#[tokio::test]
async fn on_a_mac_a_way_out_names_the_keychain_and_a_ca_file_is_refused() {
    let (client, secrets) = world();
    let target = one(json!({"host": "bad-cert.example.com", "tls": "verify"}));
    let way = "the certificate was checked against the system's CAs and the \"host\" of this target; add the CA that signed it to the keychain, or set \"tls\" to \"require\" to skip the check";
    let mut ctx = client.open_ctx(&secrets);
    ctx.extra_ca_bundle = Some("/tmp/bundle.pem");
    Mssql.open_on(&target, ctx, "darwin").await.expect_err("refused");
    assert_eq!(*client.said.lock().expect("the lines"), [way]);
    let opened = Opened {
        target,
        ..Opened::default()
    };
    let checked = Mssql.doctor_on(client.check_ctx(&secrets, &opened), "darwin").await;
    assert_eq!(checked.way_out.as_deref(), Some(way));
    let with_file = one(json!({"caFile": "/etc/ca.pem"}));
    let refusal = mssql::mac_ca_file_problem(&with_file, "darwin").expect("a refusal");
    let failed = Mssql
        .open_on(&with_file, client.open_ctx(&secrets), "darwin")
        .await
        .expect_err("refused");
    assert_eq!(failed.error, refusal);
    let opened = Opened {
        target: with_file,
        ..Opened::default()
    };
    let checked = Mssql.doctor_on(client.check_ctx(&secrets, &opened), "darwin").await;
    assert_eq!((checked.ok, checked.detail.as_str()), (false, refusal));
    let problem = Mssql.value_problem_on(&opened.target, &secrets, false, "darwin");
    assert_eq!(problem.as_deref(), Some(refusal));
    assert_eq!(Mssql.for_check_on(&opened.target, "darwin"), Err(refusal.to_owned()));
    assert_eq!(client.work_folders(), 0);
    // A user from a variable that is none keeps the problem of the shared kind.
    let mut named = entry(json!({"userEnv": "ORDERS_DB_USER"}));
    named.as_object_mut().expect("an entry").shift_remove("user");
    let mut secrets = secrets.clone();
    secrets.insert("ORDERS_DB_USER".to_owned(), "a b".to_owned());
    let problem = Mssql.value_problem_on(&target_of(named), &secrets, false, "linux");
    assert!(problem.is_some_and(|p| p.starts_with("ORDERS_DB_USER: user: ")));
}

async fn doctor_of(client: &Client, secrets: &Env, host: &str) -> ksp_base::traits::Checkup {
    let opened = Opened {
        target: one(json!({ "host": host })),
        ..Opened::default()
    };
    Mssql.doctor(client.check_ctx(secrets, &opened)).await
}

#[tokio::test]
async fn the_doctor_check_shows_the_first_line_of_a_failed_sqlcmd_without_a_secret() {
    let (client, mut secrets) = world();
    let refused = doctor_of(&client, &secrets, "refused.example.com").await;
    assert_eq!(
        refused.detail,
        "authentication failed; mssql: Login failed for user 'agent_ro'. (18456)"
    );
    assert_eq!(
        doctor_of(&client, &secrets, "silent.example.com").await.detail,
        "mssql exited with code 1"
    );
    assert_eq!(
        doctor_of(&client, &secrets, "twice.example.com").await.detail,
        "mssql exited with code 1; [hidden] and [hidden]"
    );
    secrets.insert("ORDERS_DB_USER".to_owned(), "agent_hidden".to_owned());
    let mut echo = entry(json!({"host": "echo.example.com", "userEnv": "ORDERS_DB_USER"}));
    echo.as_object_mut().expect("an entry").shift_remove("user");
    let opened = Opened {
        target: target(&Mssql, echo),
        ..Opened::default()
    };
    let said = Mssql.doctor(client.check_ctx(&secrets, &opened)).await;
    let all = format!(
        "mssql exited with code 1; Sqlcmd: Error: [hidden] [31m [hidden] {}",
        "x".repeat(400)
    );
    assert_eq!(said.detail, all[.."mssql exited with code 1; ".len() + 200]);
}

#[tokio::test]
async fn a_server_that_demands_encryption_or_has_none_skips_the_target() {
    let (client, secrets) = world();
    let demands = "set \"tls\" to \"require\", or to \"verify\" with \"caFile\"";
    let cases = [
        (
            json!({"host": "forced.example.com"}),
            "the server demands encryption",
            demands.to_owned(),
        ),
        (
            json!({"host": "reset.example.com"}),
            "the server demands encryption",
            demands.to_owned(),
        ),
        (
            json!({"host": "plain.example.com", "tls": "require"}),
            "the server does not offer TLS",
            "\"tls\" is \"require\", which needs TLS".to_owned(),
        ),
        (
            json!({"host": "plain.example.com", "tls": "verify"}),
            "the server does not offer TLS",
            "\"tls\" is \"verify\", which needs TLS".to_owned(),
        ),
    ];
    for (extra, error, way) in cases {
        let target = one(extra);
        client.said.lock().expect("the lines").clear();
        // As on Linux on every machine: what a Mac says is in the test of the Mac above.
        let failed = Mssql
            .open_on(&target, client.open_ctx(&secrets), "linux")
            .await
            .expect_err("refused");
        assert_eq!(failed.error, error);
        assert_eq!(*client.said.lock().expect("the lines"), [way.as_str()]);
        let opened = Opened {
            target,
            ..Opened::default()
        };
        let checked = Mssql.doctor_on(client.check_ctx(&secrets, &opened), "linux").await;
        assert_eq!(
            (checked.ok, checked.detail.as_str(), checked.way_out),
            (false, error, Some(way))
        );
    }
    for extra in [
        json!({"host": "forced.example.com", "tls": "require"}),
        json!({"host": "plain.example.com"}),
    ] {
        Mssql
            .open_on(&one(extra), client.open_ctx(&secrets), "linux")
            .await
            .expect("open");
    }
}

#[tokio::test]
async fn the_password_is_in_no_argument_and_in_no_output_the_core_shows() {
    let (client, secrets) = world();
    let target = one(json!({}));
    let got = seen(&client, &secrets, &target, "select 1", &Opened::default()).await;
    assert!(!texts(&got["argv"]).iter().any(|a| a.contains(PASSWORD)));
    assert!(!got["text"].as_str().expect("the file").contains(PASSWORD));
    assert!(
        Mssql
            .hidden_forms(&target, &secrets)
            .contains(&"Pa\\\"ss word".to_owned())
    );
}

// Node hides the secrets in the order of the target's own: the user of userEnv, then the password, whatever their names.
// Here the password is a part of the user name, and its variable comes first in the order of the names.
#[tokio::test]
async fn the_doctor_line_hides_the_user_of_a_variable_before_the_password() {
    let (client, _) = world();
    let secrets = Env::from([
        ("A_PASSWORD".to_owned(), "orders".to_owned()),
        ("Z_USER".to_owned(), "orders_ro".to_owned()),
    ]);
    let mut echo = entry(json!({"host": "echo.example.com", "userEnv": "Z_USER", "passwordEnv": "A_PASSWORD"}));
    echo.as_object_mut().expect("an entry").shift_remove("user");
    let opened = Opened {
        target: target(&Mssql, echo),
        ..Opened::default()
    };
    let said = Mssql.doctor(client.check_ctx(&secrets, &opened)).await;
    let start = "mssql exited with code 1; Sqlcmd: Error: [hidden] [31m [hidden] xxx";
    assert!(said.detail.starts_with(start), "{}", said.detail);
}

#[tokio::test]
async fn on_a_mac_tls_without_a_ca_file_stays_as_it_is_and_on_linux_a_ca_file_works() {
    let (client, secrets) = world();
    let ca_file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let cases = [
        (json!({"tls": "verify"}), "darwin"),
        (json!({"tls": "require"}), "darwin"),
        (json!({}), "darwin"),
        (json!({ "caFile": ca_file }), "linux"),
    ];
    for (extra, platform) in cases {
        let target = one(extra);
        Mssql
            .open_on(&target, client.open_ctx(&secrets), platform)
            .await
            .expect("open");
        assert_eq!(Mssql.value_problem_on(&target, &secrets, false, platform), None);
        assert_eq!(Mssql.for_check_on(&target, platform), Ok(target.clone()));
        let opened = Opened {
            target,
            ..Opened::default()
        };
        assert!(Mssql.doctor_on(client.check_ctx(&secrets, &opened), platform).await.ok);
    }
}

#[tokio::test]
async fn on_a_mac_the_bundle_of_the_extra_cas_is_left_out() {
    let (client, secrets) = world();
    let target = one(json!({"tls": "verify"}));
    let line = "agent_ro@db1.example.com:1433/orders, read-only, TLS verify";
    let bundle = Some("/tmp/bundle.pem");
    assert_eq!(Mssql.opening_message_on(&target, bundle, "darwin"), line);
    assert_eq!(
        Mssql.opening_message_on(&target, bundle, "linux"),
        format!("{line} with the extra CAs")
    );
    for (platform, kept) in [("darwin", None), ("linux", bundle)] {
        let mut ctx = client.open_ctx(&secrets);
        ctx.extra_ca_bundle = bundle;
        let opened = Mssql.open_on(&target, ctx, platform).await.expect("open");
        assert_eq!(opened.extras.get("caBundle").and_then(Value::as_str), kept);
        let opened = Opened {
            target: one(json!({"tls": "verify", "host": "bad-cert"})),
            extras: opened.extras,
            ..Opened::default()
        };
        let mut ctx = client.check_ctx(&secrets, &opened);
        ctx.extra_ca_bundle = bundle;
        let way = Mssql.doctor_on(ctx, platform).await.way_out.expect("a way out");
        assert_eq!(way.contains("extra CAs"), platform == "linux", "{way}");
    }
}

#[tokio::test]
async fn on_a_mac_the_way_out_of_a_demand_of_encryption_names_verify_alone() {
    let (client, secrets) = world();
    let target = one(json!({"host": "forced.example.com"}));
    let way = "set \"tls\" to \"require\", or to \"verify\"";
    Mssql
        .open_on(&target, client.open_ctx(&secrets), "darwin")
        .await
        .expect_err("refused");
    assert_eq!(*client.said.lock().expect("the lines"), [way]);
    let opened = Opened {
        target,
        ..Opened::default()
    };
    let checked = Mssql.doctor_on(client.check_ctx(&secrets, &opened), "darwin").await;
    assert_eq!(checked.way_out.as_deref(), Some(way));
}

// The advice of the doctor check is shown as it is given, so the line itself hides every form that sqlcmd can print.
#[test]
fn the_doctor_line_hides_the_password_in_every_printed_form() {
    let password = "a\tb\"c/d<&>";
    let secrets = Env::from([("ORDERS_DB_PASSWORD".to_owned(), password.to_owned())]);
    let forms = mssql::mssql_printed_forms(password);
    assert_eq!(forms.len(), 4);
    for form in forms.iter().map(String::as_str).chain([password]) {
        let result = ksp_base::command::Output {
            exit_code: Some(1),
            stdout: format!("\nbad value {form} here\n"),
            ..Default::default()
        };
        let line = mssql::failure_line(&Object::new(), &result, &secrets);
        assert_eq!(line.as_deref(), Some("bad value [hidden] here"), "{form:?}");
    }
}

fn failed(stdout: &str, stderr: &str) -> ksp_base::command::Output {
    ksp_base::command::Output {
        exit_code: Some(1),
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
        ..Default::default()
    }
}

#[test]
fn the_doctor_line_leaves_an_empty_secret_alone() {
    let secrets = Env::from([("ORDERS_DB_PASSWORD".to_owned(), String::new())]);
    let line = mssql::failure_line(&Object::new(), &failed("bad value\n", ""), &secrets);
    assert_eq!(line.as_deref(), Some("bad value"));
}

#[test]
fn only_the_number_of_a_refused_login_makes_it_one() {
    for text in [
        "Login failed for user 'agent_ro'.\n",
        "Login failed for user 'agent_ro'.\n(18456)\n",
    ] {
        assert_eq!(mssql::sqlcmd_error_text(&failed(text, "")), text);
    }
}

#[test]
fn a_demand_of_encryption_is_read_on_the_standard_output_alone() {
    let result = failed("", "TLS Handshake failed: cannot read handshake packet: EOF\n");
    assert_eq!(mssql::sqlcmd_failure(&result, &one(json!({}))), None);
}

#[tokio::test]
async fn a_version_with_another_exit_code_than_0_is_refused() {
    let (mut client, secrets) = world();
    client.env.insert("KSPROXY_SQLCMD".to_owned(), client.program.clone());
    client.put("version", "Version: v1.11.0\n");
    client.put("version-code", "1");
    let failed = Mssql
        .open(&one(json!({})), client.open_ctx(&secrets))
        .await
        .expect_err("refused");
    assert_eq!(failed.error, WRONG);
}

/// The variable that makes a run of this program print a marker of its own and nothing else to check.
const PRINT_A_MARKER: &str = "KSP_PRINT_A_MARKER";

// The key is of the process: what one run of ksproxy printed, no other one takes for its marker.
#[test]
fn the_marker_of_another_run_is_none() {
    if std::env::var_os(PRINT_A_MARKER).is_some() {
        println!("{}", marker::new_marker());
        return;
    }
    let mut env = Env::from_process();
    env.insert(PRINT_A_MARKER.to_owned(), "1".to_owned());
    let program = std::env::current_exe().expect("this program");
    let ran = ksp_base::exec::command(program.to_str().expect("UTF-8"), &env)
        .args(["--exact", "the_marker_of_another_run_is_none", "--nocapture"])
        .output()
        .expect("a run");
    let out = String::from_utf8_lossy(&ran.stdout);
    let other = out
        .lines()
        .find_map(|line| line.find("ksproxy-end-").and_then(|at| line.get(at..)))
        .expect("a marker");
    assert!(!marker::passed(0, &format!("{other}\n")), "{other}");
}
