//! test/protect-start.test.js and test/output-limit-start.test.js: the protected paths of a local target, and the limit
//! of the output of each target, through start itself.

#[path = "support/fake.rs"]
mod fake;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::Arc;

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::checks::{Checked, check_allow};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx, Secrets,
    Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths};
use ksp_start::start::StartOptions;
use ksp_start::targets::Named;
use serde_json::{Value, json};

use said_support::*;
use session::{Running, World};

fn only(kinds: &[(&str, &[&str])]) -> StartOptions {
    let of = |(kind, names): &(&str, &[&str])| {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        ((*kind).to_owned(), names)
    };
    StartOptions {
        named: Named {
            kinds: kinds.iter().map(of).collect(),
            ports: None,
        },
        ..StartOptions::default()
    }
}

async fn stop(run: Running) {
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

// A local target `repo` in a folder with these files.
fn project(files: &[&str], protect: Option<&str>) -> (World, String) {
    let world = world(json!({}));
    let folder = world.folder.at("proj");
    std::fs::create_dir_all(&folder).expect("the folder");
    std::fs::write(format!("{folder}/a.txt"), "hello a\n").expect("written");
    for file in files {
        let file = std::path::Path::new(&folder).join(file);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
        std::fs::write(file, "x\n").expect("written");
    }
    let mut repo = json!({"name": "repo", "cwd": folder, "description": "a repo", "allow": ["ls ...", "cat *"]});
    if let Some(protected) = protect {
        repo["protect"] = json!([protected]);
    }
    let inventory = json!({"local": [repo]});
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    (world, folder)
}

async fn begin_local(world: &World) -> Running {
    let run = session::run(&world.env, only(&[("local", &["repo"])]), |_| {});
    run.ready().await;
    run
}

fn warned(text: &str) -> bool {
    rows(text).iter().any(|row| row.starts_with("loc WARN repo"))
}

async fn exec(world: &World, command: &str) -> (bool, String) {
    let args = json!({"target": "repo", "command": command});
    call(&world.env, &ksp_kinds::all(), "local_exec", args).await
}

#[tokio::test(flavor = "multi_thread")]
async fn protect_is_recorded_in_the_session_and_a_plain_folder_gets_no_warning() {
    let (world, _) = project(&["secrets/token"], Some("secrets"));
    let run = begin_local(&world).await;
    let session = world.session().expect("the session");
    assert_eq!(session["targets"][0]["protect"], json!(["secrets"]));
    assert!(!warned(&run.err.text()), "{}", run.err.text());
    let (failed, text) = exec(&world, "cat secrets/token").await;
    assert!(failed, "{text}");
    let why =
        "REFUSED (local repo): the argument secrets/token is, lies inside or contains a path this target protects";
    assert!(text.starts_with(why), "{text}");
    let (failed, text) = exec(&world, "cat a.txt").await;
    assert!(!failed, "{text}");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_without_protect_has_no_protect_in_the_session_and_no_warning() {
    let (world, _) = project(&[], None);
    let run = begin_local(&world).await;
    let session = world.session().expect("the session");
    assert!(session["targets"][0].get("protect").is_none());
    assert!(!warned(&run.err.text()), "{}", run.err.text());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn secret_looking_names_at_the_top_get_no_line_and_a_call_that_names_one_is_refused() {
    let env_file = [".", "env"].concat();
    let (world, _) = project(&[&env_file, "server.pem"], None);
    let run = begin_local(&world).await;
    let err = run.err.text();
    assert!(!warned(&err), "{err}");
    assert!(has_row(&err, "loc UP repo a repo 2 rules"), "{err}");
    let (failed, text) = exec(&world, &format!("cat {env_file}")).await;
    assert!(failed, "{text}");
    stop(run).await;
}

// --- test/output-limit-start.test.js ---

const TOKEN: &str = "VAULT_TEST_TOKEN";
const LARGEST: usize = 4096 * 1024;

/// The calls of test/fixtures/kind-brokered.js that fill their output: `flood` and `ctl`.
struct Vault;

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

impl Kind for Vault {
    fn names(&self) -> &'static Names {
        &Names {
            key: "vault",
            flag: None,
            label: "vlt",
            word: "vault",
            noun: "vault target",
            count_noun: "vault target(s)",
        }
    }
    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "vault_read",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }
    fn definition(&self) -> Value {
        json!({"name": "vault_read", "description": "Read from a test vault.", "inputSchema": {"type": "object"}})
    }
    fn tool_bullet(&self) -> &'static str {
        "- read from a test vault."
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), "vault".into());
        target.entry("description").or_insert_with(|| "".into());
        check_allow(entry, place, true, false)?;
        Ok(target)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        Secrets {
            env: vec![text(target, "tokenEnv")],
            ..Secrets::default()
        }
    }
    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        format!("token from {}", text(target, "tokenEnv"))
    }
    fn open<'a>(&'a self, target: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), "vault".into());
        for key in ["name", "description", "allow", "tokenEnv"] {
            record.insert(key.into(), opened.target.get(key).cloned().unwrap_or(Value::Null));
        }
        record.insert("state".into(), "up".into());
        record
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "vault is not answering".to_owned()
    }
    fn back_message(&self) -> &'static str {
        "vault is back"
    }
    fn brokered(&self) -> bool {
        true
    }
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        let allow = target.get("allow").map(Allow::read).and_then(Result::ok);
        let ruled = decide(&words, &allow.unwrap_or_else(|| Allow::Rules(Vec::new())));
        Decided {
            argv: Some(words),
            ..ruled.into()
        }
    }
    fn perform<'a>(
        &'a self,
        _: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        let word = decided.argv.as_ref().and_then(|words| words.first()).cloned();
        let stdout = match word.as_deref() {
            Some("ctl") => "\u{1}".repeat(ctx.max_bytes),
            _ => "f".repeat(ctx.max_bytes + 100),
        };
        Box::pin(async move {
            Ok(Performed {
                exit_code: Some(0),
                stdout,
                ..Performed::default()
            })
        })
    }
    fn probe<'a>(&'a self, _: &'a Object, _: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async { Some("up".to_owned()) })
    }
    fn agent_section(&self, target: &Object) -> String {
        format!("### vault target `{}`\n- Tool: `vault_read`", text(target, "name"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn start_records_the_limit_of_each_target_and_a_full_answer_at_the_largest_reaches_the_agent() {
    let vault = |name: &str, allow: &[&str]| json!({"name": name, "tokenEnv": TOKEN, "allow": allow});
    let mut first = vault("v1", &["flood", "ctl"]);
    first["maxOutputKiB"] = 4096.into();
    let mut world = world(json!({}));
    let inventory = json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"],
        "maxOutputKiB": 512}], "vault": [first, vault("v2", &["flood"])]});
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    world.env.insert(TOKEN.into(), "tok-W1d3-unmistakable".into());
    let kinds = kinds_with(vec![Arc::new(Vault)]);
    let options = only(&[("ssh", &["web1"]), ("vault", &["v1", "v2"])]);
    let with = kinds.clone();
    let run = session::run(&world.env, options, move |host| host.kinds = with);
    run.ready().await;
    assert!(!run.err.text().contains("KiB") && !run.out.text().contains("KiB"));

    let session = world.session().expect("the session");
    let limits: Vec<(String, Option<u64>)> = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| (js::to_text(&t["name"]), t.get("maxOutputKiB").and_then(Value::as_u64)))
        .collect();
    let limit = |name: &str, at: Option<u64>| (name.to_owned(), at);
    assert_eq!(
        limits,
        [limit("web1", Some(512)), limit("v1", Some(4096)), limit("v2", None)]
    );
    let dir = paths::session_dir(&world.env).expect("the folder");
    let agent = std::fs::read_to_string(format!("{dir}/AGENT.md")).expect("AGENT.md");
    assert!(
        agent.contains("- Output is cut at 512 KiB per stream for this target."),
        "{agent}"
    );
    assert!(
        agent.contains("- Output is cut at 4096 KiB per stream for this target."),
        "{agent}"
    );
    // The two lines of the raised targets, and the section on cut output, which names the default, the end part, the
    // cut line of a brokered stream and the 1 KiB that a brokered call that did not end on its own loses.
    assert_eq!(agent.matches("KiB").count(), 6, "{agent}");

    // A session file edited by hand does not raise the limit of a brokered target: start keeps its own.
    let mut edited = session.clone();
    for target in edited["targets"].as_array_mut().expect("targets") {
        target["maxOutputKiB"] = 4096.into();
    }
    std::fs::write(format!("{dir}/session.json"), js::stringify(&edited)).expect("written");

    let read = async |target: &str, command: &str| {
        let args = json!({"target": target, "command": command});
        let (failed, text) = call(&world.env, &kinds, "vault_read", args).await;
        assert!(!failed, "{:.300}", text);
        text
    };
    let flood = read("v1", "flood").await;
    assert_eq!(flood.split('\n').nth(3).map(str::len), Some(LARGEST));
    assert!(
        flood.starts_with("exit code: 0\n[stdout cut at 4 MiB: the rest was left out]\n"),
        "{:.200}",
        flood
    );
    let ctl = read("v1", "ctl").await;
    let head = "exit code: 0\n[stdout cut at 4 MiB: the rest was left out; showing 2 MiB]\n--- stdout ---\n";
    let want = format!("{head}{}", "\u{1}".repeat(LARGEST / 2));
    assert!(ctl == want, "{} of {}: {:.200}", ctl.len(), want.len(), ctl);
    let plain = read("v2", "flood").await;
    assert_eq!(plain.split('\n').nth(3).map(str::len), Some(262_144));
    assert!(
        plain.starts_with("exit code: 0\n[stdout cut at 256 KiB: the rest was left out]\n"),
        "{:.200}",
        plain
    );
    stop(run).await;
}
