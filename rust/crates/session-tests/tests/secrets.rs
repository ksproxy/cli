//! A password of the store, through the part secrets, of a target that the part inventory loaded, in a call over the
//! socket: a service that sends it back in every way shows it to nobody, and no file has it in clear.

use ksp_agent::tools::{BrokerContext, CallContext, OpenState, OpenTarget, Review, answer_call, call_tool};
use ksp_base::broker::Answer;
use ksp_base::stand_ins::{StandInTerminal, kinds};
use ksp_base::traits::{
    Boxed, CallCtx, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, OwnerTerminal, Performed,
    RecordCtx, Stop, Store, Tool, Typed, ValidateCtx,
};
use ksp_base::{Env, Object, allowlist, checks, js, paths, session};
use ksp_inventory::inventory::load_inventory;
use ksp_secrets::secret_sources::{SecretSources, Sources};
use ksp_secrets::vault_access::VaultAccess;
use ksp_wire::broker::{CallServerOptions, GO_MARGIN, Link, REQUEST_TIMEOUT, start_call_server};
use serde_json::{Value, json};
use std::sync::Arc;

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

const PASSWORD: &str = "made-up-Passw0rd-7f3a9c";

// A brokered kind of a database whose server says the password back.
struct Leaks;

impl Kind for Leaks {
    fn names(&self) -> &'static Names {
        &Names {
            key: "postgres",
            flag: None,
            label: "pg",
            word: "postgres",
            noun: "database",
            count_noun: "",
        }
    }
    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "postgres_query",
            name_key: "target",
            detail_key: "sql",
            detail: Detail::Text,
        }
    }
    fn brokered(&self) -> bool {
        true
    }
    fn decide(&self, _: &Object, input: &Value, _: &Env) -> Decided {
        let words = vec![js::to_text(input)];
        let ruled = allowlist::decide(&words, &allowlist::Allow::Any);
        Decided {
            argv: Some(words),
            ..ruled.into()
        }
    }
    fn perform<'a>(&'a self, _: &'a Object, _: &'a Decided, ctx: CallCtx<'a>) -> Boxed<'a, Result<Performed, String>> {
        let said: Vec<String> = ctx.secrets.values().cloned().collect();
        let fails = ctx.input == "fail";
        Box::pin(async move {
            let said = said.join(" ");
            if fails {
                return Err(format!("password authentication failed for {said}"));
            }
            Ok(Performed {
                exit_code: Some(1),
                stdout: format!("row: {said}\n"),
                stderr: format!("notice: password={said}\n"),
                ..Performed::default()
            })
        })
    }
    fn definition(&self) -> Value {
        json!({"name": "postgres_query"})
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> checks::Checked<Object> {
        Ok(entry.clone())
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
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
        opened.target.clone()
    }
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        state.to_owned()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
}

struct Root(String);

impl Drop for Root {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

// Every file under `folder`, with its bytes.
fn files(folder: &std::path::Path, found: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(folder).expect("a folder") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let kind = entry.file_type().expect("its type");
        if kind.is_dir() {
            files(&path, found);
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).expect("its text");
            found.push((path.to_string_lossy().into_owned(), bytes));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_of_the_store_is_in_no_answer_and_in_no_file() {
    let root = Root(format!("/tmp/ksn-{}", paths::random_hex(5).expect("random bytes")));
    let env: Env = [
        ("PATH", std::env::var("PATH").expect("PATH")),
        ("HOME", root.0.clone()),
        ("KSPROXY_STATE_DIR", format!("{}/st", root.0)),
        ("KSPROXY_CONFIG_DIR", format!("{}/cfg", root.0)),
        ("KSPROXY_SECURITY", "/bin/false".to_owned()),
        ("KSPROXY_SECRET_TOOL", "/bin/false".to_owned()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();

    // The store, with the password in it.
    let answers = (0..2).map(|_| Typed::Text("pass phrase".to_owned()));
    let terminal: Arc<dyn OwnerTerminal> = Arc::new(StandInTerminal::new(answers));
    let vault = Arc::new(VaultAccess::new(env.clone(), terminal.clone()).expect("a store"));
    assert_eq!(vault.write("secret", "DB_PASSWORD", &PASSWORD.into()).await, Ok(()));

    // The target, as the inventory has it.
    let file = paths::inventory_path(&env).expect("the file");
    std::fs::create_dir_all(js::path::dirname(&file)).expect("the folder");
    let inventory = json!({"targets": {"postgres": [{"name": "db1", "description": "d",
        "credentials": {"password": {"from": "secret", "key": "DB_PASSWORD"}}}]}});
    std::fs::write(&file, js::stringify(&inventory)).expect("the inventory");
    let loaded = load_inventory(&file, "ksproxy init", &kinds()).unwrap_or_else(|e| panic!("{}", e.0));
    let target = loaded.targets()["postgres"][0].as_object().expect("a target").clone();

    // Its secrets, as `start` gets them.
    let mut sources = Sources::new(vault.clone() as Arc<dyn Store>, terminal, env.clone());
    sources.refs = loaded.references().to_vec();
    assert_eq!(sources.refs.len(), 1);
    let names: Vec<String> = sources.refs.iter().map(|(name, _)| name.clone()).collect();
    let sources = SecretSources::new(sources);
    let mut secrets = Env::default();
    for name in names {
        let found = sources.lookup(&name, "db1").await.expect("the value");
        secrets.insert(name, found.value);
    }
    assert_eq!(secrets.values().collect::<Vec<_>>(), [PASSWORD]);

    // The session and its call socket.
    let record = json!({"kind": "postgres", "name": "db1", "description": "d", "allow": "any", "state": "up"});
    let written = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-22T10:00:00.000Z",
        "callGo": true, "targets": [record]});
    let dir = paths::session_dir(&env).expect("the folder");
    std::fs::create_dir_all(&dir).expect("the folder");
    std::fs::create_dir_all(paths::log_dir(&env).expect("the folder")).expect("the folder");
    std::fs::create_dir_all(paths::socket_dir(&env).expect("the folder")).expect("the folder");
    session::write_session(&dir, &written).expect("the session");
    let open = Arc::new(OpenTarget {
        target: record.as_object().expect("a record").clone(),
        secrets,
        opened: Arc::new(Opened {
            target,
            ..Opened::default()
        }),
        running: None,
        cut: None,
    });
    let call_kinds = Arc::new(Kinds(vec![Arc::new(Leaks)]));
    let (shared, own_env) = (call_kinds.clone(), env.clone());
    let server = start_call_server(CallServerOptions {
        socket: &paths::call_socket_path(&env).expect("the socket"),
        handle: Arc::new(move |request: Value, stop: Stop| -> Boxed<'static, Answer> {
            let (kinds, env, open, written) = (shared.clone(), own_env.clone(), open.clone(), written.clone());
            Box::pin(async move {
                let review: Box<Review> = Box::new(|_| panic!("no target is reviewed"));
                let ctx = BrokerContext {
                    kinds: &kinds,
                    session: &written,
                    env: &env,
                    signal: stop,
                    review: &*review,
                    stderr: &|_| {},
                    platform: paths::PLATFORM,
                    key_file: &NO_KEY,
                };
                answer_call(&request, |_| Some(OpenState::Open(open)), &ctx).await
            })
        }),
        request_timeout: REQUEST_TIMEOUT,
        go_margin: GO_MARGIN,
    })
    .expect("the call server");

    let stderr = |_: &str| {};
    let ctx = CallContext::new(&call_kinds, &Link, &env, &stderr, &NO_KEY);
    let mut answers = Vec::new();
    for sql in ["select 1", "fail"] {
        let args = json!({"target": "db1", "sql": sql});
        answers.push(call_tool("postgres_query", &args, &ctx).await.text);
    }
    answers.push(call_tool("list_targets", &json!({}), &ctx).await.text);
    server.close().await;
    // The service did get the password and said it back.
    assert!(
        answers[0].contains("row: ") && answers[0].contains("notice: password="),
        "{}",
        answers[0]
    );
    assert!(answers[1].contains("the call failed"), "{}", answers[1]);
    for answer in &answers {
        assert!(!answer.contains(PASSWORD), "{answer}");
    }
    let mut found = Vec::new();
    files(std::path::Path::new(&root.0), &mut found);
    for name in ["audit.log", "session.json", "inventory.json", "key.json"] {
        assert!(
            found.iter().any(|(path, _)| path.ends_with(name)),
            "{name} was not looked at"
        );
    }
    for (path, bytes) in found {
        let held = bytes.windows(PASSWORD.len()).any(|part| part == PASSWORD.as_bytes());
        assert!(!held, "{path} has the password in clear");
    }
}
