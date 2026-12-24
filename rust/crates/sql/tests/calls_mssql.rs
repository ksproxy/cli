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

fn one(more: Value) -> Object {
    target(&Mssql, entry(more))
}

/// The environment of `ksproxy start`, with the stand-in of the JavaScript tests as sqlcmd, which node runs.
fn world() -> (Client, Env) {
    let mut client = Client::new("sqlcmd", "KSPROXY_SQLCMD");
    client.env.insert("KSPROXY_SQLCMD".to_owned(), FAKE.to_owned());
    let path = std::env::var("PATH").expect("a PATH with node");
    client.env.insert("PATH".to_owned(), path);
    client.env.insert("LANG".to_owned(), "C".to_owned());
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
    let done = Mssql
        .perform(&target, &decided, client.call_ctx(secrets, &input, opened))
        .await
        .expect("a call");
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
        let failed = Mssql
            .open(&target, client.open_ctx(&secrets))
            .await
            .expect_err("refused");
        assert_eq!(failed.error, error);
        assert_eq!(*client.said.lock().expect("the lines"), [way.as_str()]);
        let opened = Opened {
            target,
            ..Opened::default()
        };
        let checked = Mssql.doctor(client.check_ctx(&secrets, &opened)).await;
        assert_eq!(
            (checked.ok, checked.detail.as_str(), checked.way_out),
            (false, error, Some(way))
        );
    }
    for extra in [
        json!({"host": "forced.example.com", "tls": "require"}),
        json!({"host": "plain.example.com"}),
    ] {
        Mssql.open(&one(extra), client.open_ctx(&secrets)).await.expect("open");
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
