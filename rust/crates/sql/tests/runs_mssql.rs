//! Node beside Rust, byte for byte: the random targets and statements of mssql/runs.mjs, run through `open`, `perform`
//! and the doctor check with the stand-in mssql/sqlcmd.mjs, which records its arguments, its environment, its standard
//! input and every file of its working folder. Only the marker, the folders, PATH and TMPDIR differ from run to run.

use flate2::read::GzDecoder;
use ksp_base::traits::{Decided, Kind, Opened, Tunnel};
use ksp_base::{Env, Object, js};
use ksp_sql::mssql::Mssql;
use serde_json::{Value, json};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

#[path = "common/client.rs"]
mod client;
use client::{Client, target};

const STAND_IN: &str = include_str!("mssql/sqlcmd.mjs");

struct Forward(u16);

impl Tunnel for Forward {
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        Some(("127.0.0.1".to_owned(), self.0, None))
    }
}

/// Each marker of the text as "<marker>".
fn without_markers(mut text: String) -> String {
    let mut from = 0;
    while let Some(at) = text[from..].find("ksproxy-end-").map(|at| at + from) {
        let end = at + "ksproxy-end-".len() + 16 + 1 + 16;
        text.replace_range(at..end, "<marker>");
        from = at;
    }
    text
}

/// What the stand-in got since the last look, as mssql/runs.mjs writes it.
fn runs(dir: &str) -> Value {
    let file = format!("{dir}/log");
    let log = std::fs::read_to_string(&file).unwrap_or_default();
    std::fs::remove_file(&file).ok();
    let runs = log.lines().map(|line| {
        let run = js::parse(line).expect("a run");
        let cwd = run["cwd"].as_str().expect("a folder");
        let fixed = line.replace(cwd, "<cwd>");
        let fixed = fixed.replace(dir, "<dir>");
        let run = js::parse(&without_markers(fixed)).expect("a run");
        let mut env: Vec<(String, Value)> = run["env"]
            .as_object()
            .expect("the environment")
            .iter()
            // What macOS adds to the environment of every process.
            .filter(|(name, _)| *name != "__CF_USER_TEXT_ENCODING")
            .map(|(name, value)| {
                let value = match name.as_str() {
                    "PATH" => "<path>".into(),
                    "TMPDIR" => "<tmp>".into(),
                    _ => value.clone(),
                };
                (name.clone(), value)
            })
            .collect();
        env.sort_by(|a, b| a.0.cmp(&b.0));
        let env: Object = env.into_iter().collect();
        json!({ "argv": run["argv"], "input": run["input"], "files": run["files"], "env": env })
    });
    runs.collect()
}

#[tokio::test]
async fn sqlcmd_gets_the_bytes_that_node_gives_it() {
    let mut client = Client::new("sqlcmd", "KSPROXY_SQLCMD");
    // The folder behind its links, as a program sees its own: the temporary folder of a Mac is a link.
    let dir = std::fs::canonicalize(&client.dir).expect("the folder");
    let dir = dir.to_string_lossy().into_owned();
    client
        .env
        .insert("KSPROXY_STATE_DIR".to_owned(), format!("{dir}/state"));
    let stand_in = format!("{dir}/sqlcmd.mjs");
    std::fs::write(&stand_in, STAND_IN).expect("the stand-in");
    std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o755)).expect("a mode");
    std::fs::remove_file(&client.program).expect("the shell stand-in");
    std::os::unix::fs::symlink(&stand_in, &client.program).expect("a link");
    std::fs::write(format!("{dir}/ca.pem"), "").expect("a CA file");
    let env = [
        ("PATH", std::env::var("PATH").expect("a PATH with node")),
        ("HOME", dir.clone()),
        ("LANG", "C.UTF-8".to_owned()),
        ("TMPDIR", std::env::temp_dir().to_string_lossy().into_owned()),
        ("SQLCMDSERVER", "other.example.com".to_owned()),
        ("SQLCMDPASSWORD", "other".to_owned()),
        ("SSL_CERT_FILE", "/other".to_owned()),
        ("LD_PRELOAD", String::new()),
    ];
    client.env.extend(env.map(|(name, value)| (name.to_owned(), value)));

    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mssql/runs.jsonl.gz");
    let mut lines = String::new();
    GzDecoder::new(std::fs::File::open(file).expect("the cases"))
        .read_to_string(&mut lines)
        .expect("a gzip file");
    let mut count = 0;
    for line in lines.lines() {
        let case = js::parse(line).expect("a case");
        let mut entry = case["entry"].clone();
        if entry["caFile"].is_string() {
            entry["caFile"] = format!("{dir}/ca.pem").into();
        }
        let target = target(&Mssql, entry);
        let secrets: Env = case["secrets"]
            .as_object()
            .expect("the secrets")
            .iter()
            .map(|(name, value)| (name.clone(), js::to_text(value)))
            .collect();
        let tunnel = || -> Option<Arc<dyn Tunnel>> {
            let port = u16::try_from(case["tunnel"].as_u64()?).expect("a port");
            Some(Arc::new(Forward(port)))
        };
        let bundle = case["caBundle"].as_str();

        let mut ctx = client.open_ctx(&secrets);
        ctx.tunnel = tunnel();
        ctx.extra_ca_bundle = bundle;
        let opened = Mssql.open_on(&target, ctx, "linux").await.expect("open");
        assert_eq!(runs(&dir), case["open"], "open: {line}");

        let opened = Opened {
            target: target.clone(),
            extras: opened.extras,
            tunnel: tunnel(),
            ..Opened::default()
        };
        let mut with_program = target.clone();
        with_program.insert("program".to_owned(), opened.extras["program"].clone());
        let decided = Decided::from(ksp_base::allowlist::Decision::Allowed {
            rule: String::new(),
            trace: None,
        });
        let done = Mssql
            .perform(
                &with_program,
                &decided,
                client.call_ctx(&secrets, &case["statement"], &opened),
            )
            .await
            .expect("a call");
        assert_eq!(runs(&dir), case["perform"], "perform: {line}");
        assert_eq!(
            (done.exit_code, done.stdout.as_str()),
            (Some(0), case["stdout"].as_str().expect("the output"))
        );

        let mut ctx = client.check_ctx(&secrets, &opened);
        ctx.extra_ca_bundle = bundle;
        let checked = Mssql.doctor_on(ctx, "linux").await;
        assert!(checked.ok, "{}", checked.detail);
        assert_eq!(runs(&dir), case["doctor"], "doctor: {line}");
        count += 1;
    }
    assert_eq!(count, 120);
    assert_eq!(client.work_folders(), 0);
}
