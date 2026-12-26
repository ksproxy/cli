//! The cases of test/mcp-kind.test.js: the kind `mcp` with its servers, the stand-ins over stdio and on loopback.

mod common {
    pub mod http;
    pub mod mcp;
}
#[path = "common/mod.rs"]
mod local;

use common::mcp::McpHttp;
use ksp_base::allowlist::Decision;
use ksp_base::stand_ins::{StandInFiles, StandInSsh};
use ksp_base::traits::{CallCtx, CheckCtx, Decided, Kind, OpenCtx, Opened, Performed, RecordCtx, ValidateCtx};
use ksp_base::{Env, Object, js};
use ksp_mcpkind::kind::McpKind;
use local::{Folder, stand_in_program, wait_for};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

const SECRET: &str = "S3cr3t-mcp-token-value-0042";
const FAILED: &str = "the MCP server failed; its last lines are in the start terminal";
const UNREACHED: &str = "the MCP server could not be reached; the reason is in the start terminal";

fn tools() -> Value {
    json!([
        { "name": "get_issue", "description": "Get one issue", "inputSchema": { "type": "object", "properties": { "issue_key": { "type": "string" }, "cloudId": { "type": "string" }, "standIn": { "type": "object" } }, "required": ["issue_key"] } },
        { "name": "free", "description": "No properties", "inputSchema": { "type": "object" } },
        { "name": "twice", "inputSchema": { "type": "object" } },
        { "name": "twice", "inputSchema": { "type": "object" } },
    ])
}

/// The kind as the program has it, with `fetch` of Node; every address of these tests is on this machine.
fn kind() -> McpKind {
    McpKind::default()
}

fn object(value: Value) -> Object {
    value.as_object().cloned().expect("an object")
}

/// One start: its environment and its secrets, what was said and the stop.
struct Start {
    base: Folder,
    env: Env,
    secrets: Env,
    said: Arc<Mutex<Vec<(String, bool)>>>,
    stop: watch::Sender<bool>,
    refused: Arc<Mutex<Vec<String>>>,
    /// `start -v`.
    verbose: bool,
}

impl Start {
    fn new() -> Start {
        let base = Folder::new();
        let home = base.file("home");
        std::fs::create_dir(&home).expect("a home");
        let mut env = Env::new();
        for (name, value) in [
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("HOME", home),
            ("LANG", "C".to_owned()),
            ("TMPDIR", base.path()),
            ("KSPROXY_STATE_DIR", base.file("st")),
            ("OTHER_VARIABLE", "never".to_owned()),
        ] {
            env.insert(name.to_owned(), value);
        }
        Start {
            base,
            env,
            secrets: Env::new(),
            said: Arc::default(),
            stop: watch::channel(false).0,
            refused: Arc::default(),
            verbose: false,
        }
    }

    fn secret(mut self, name: &str, value: &str) -> Start {
        self.secrets.insert(name.to_owned(), value.to_owned());
        self
    }

    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().iter().map(|(text, _)| text.clone()).collect()
    }

    fn outputs(&self) -> Vec<String> {
        let said = self.said.lock().unwrap();
        said.iter()
            .filter(|(_, output)| *output)
            .map(|(text, _)| text.clone())
            .collect()
    }

    /// The command of a stand-in server with these options, given in a file of their own.
    fn stand_in(&self, mut options: Value) -> Value {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if options.get("tools").is_none() {
            options["tools"] = tools();
        }
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let file = self.base.file(&format!("options-{n}.json"));
        std::fs::write(&file, js::stringify(&options)).expect("the options");
        json!([stand_in_program(), format!("@{file}")])
    }

    async fn open(&self, kind: &McpKind, target: &Object) -> Result<Opened, String> {
        let said = self.said.clone();
        let refused = self.refused.clone();
        let ctx = OpenCtx {
            env: &self.env,
            session_dir: "",
            secret_files: &[],
            secret_files_problem: None,
            prepared: None,
            secrets: &self.secrets,
            stop: self.stop.subscribe(),
            say: Arc::new(move |text: &str, output: bool| said.lock().unwrap().push((text.to_owned(), output))),
            ssh: Arc::new(StandInSsh::default()),
            files: Arc::new(StandInFiles::default()),
            tunnel: None,
            login: None,
            on_refused: Some(Arc::new(move |reason: &str| {
                refused.lock().unwrap().push(reason.to_owned())
            })),
            askpass: None,
            missing_secrets: None,
            reconnect: false,
            extra_ca_bundle: None,
            verbose: self.verbose,
            in_screen: false,
            checking: false,
        };
        kind.open(target, ctx).await.map_err(|failed| failed.error)
    }

    async fn opened(&self, kind: &McpKind, target: &Object) -> Opened {
        self.open(kind, target)
            .await
            .unwrap_or_else(|error| panic!("{error}: {:?}", self.said()))
    }

    fn check<'a>(&'a self, opened: &'a Opened) -> CheckCtx<'a> {
        CheckCtx {
            env: &self.env,
            secrets: &self.secrets,
            time_limit: Duration::from_secs(20),
            stop: self.stop.subscribe(),
            opened,
            extra_ca_bundle: None,
        }
    }

    async fn perform_within(&self, kind: &McpKind, opened: &Opened, input: Value, time_limit: Duration) -> Performed {
        let decided = Decided::from(Decision::Allowed {
            rule: String::new(),
            trace: None,
        });
        let ctx = CallCtx {
            env: &self.env,
            secrets: &self.secrets,
            time_limit,
            max_bytes: 1000,
            stop: self.stop.subscribe(),
            input: &input,
            opened,
        };
        let record = kind.record(opened, &record_ctx(&self.env));
        kind.perform(&record, &decided, ctx).await.expect("an answer")
    }

    async fn perform(&self, kind: &McpKind, opened: &Opened, input: Value) -> Performed {
        self.perform_within(kind, opened, input, Duration::from_secs(20)).await
    }
}

fn record_ctx(env: &Env) -> RecordCtx<'_> {
    RecordCtx {
        env,
        selected: &[],
        secret_files: &[],
        reviewed: false,
    }
}

fn validated(entry: Value) -> Object {
    let mut given = object(json!({ "name": "jira", "allow": ["get_issue"] }));
    given.extend(object(entry));
    let reviewers = Object::new();
    let mut seen_ports = BTreeSet::new();
    let mut ctx = ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    kind()
        .validate(&given, "mcp \"jira\"", &mut ctx)
        .unwrap_or_else(|e| panic!("{e:?}"))
}

fn answer(performed: &Performed) -> (Option<i32>, &str, &str) {
    (performed.exit_code, &performed.stdout, &performed.stderr)
}

fn record_lines(file: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter_map(|line| js::parse(line).ok()).collect()
}

fn called(file: &str) -> Vec<String> {
    let calls = record_lines(file)
        .into_iter()
        .filter(|entry| entry["got"]["method"] == "tools/call");
    calls
        .map(|entry| entry["got"]["params"]["name"].as_str().unwrap().to_owned())
        .collect()
}

fn count(kind: &McpKind, opened: &Opened) -> String {
    kind.count(&opened.target, opened, None).expect("a count")
}

#[test]
fn the_kind_meets_the_contract_no_flag_the_word_mcp_and_a_tool_that_is_never_listed() {
    let kind = kind();
    let names = kind.names();
    assert_eq!(
        (
            names.key,
            names.flag,
            names.label,
            names.word,
            names.noun,
            names.count_noun
        ),
        ("mcp", None, "mcp", "mcp", "MCP server", "MCP server(s)")
    );
    let others = ksp_base::stand_ins::kinds();
    let listed = others.0.iter().find(|k| k.names().key == "mcp").expect("in the list");
    assert_eq!(listed.tool().name, kind.tool().name);
    let keys: Vec<&str> = others.0.iter().map(|k| k.names().key).collect();
    assert_eq!(keys[keys.len() - 2..], ["mcp", "mssql"]);
    let tool = kind.tool();
    assert_eq!(
        (tool.name, tool.name_key, tool.detail_key),
        ("mcp_call", "target", "request")
    );
    assert_eq!(tool.detail, ksp_base::traits::Detail::Object);
    assert!(!kind.listed() && kind.brokered());
    assert_eq!(kind.definition()["name"], "mcp_call");
    assert!(kind.tool_bullet().contains("mcp_call"));
    assert!(!kind.cut_hint().unwrap().contains('\n'));
    assert_eq!(kind.back_message(), "the MCP server answers again");
    let close = kind.close_limit().unwrap();
    assert_eq!((close.name, close.limit.as_millis()), ("mcpCloseMs", 10_000));
    let limits = &kind.limits;
    assert_eq!(
        [limits.start, limits.connect, limits.probe, limits.ping_every].map(|d| d.as_secs()),
        [120, 30, 10, 300]
    );
    let sample = kind.sample();
    assert_eq!(sample[0]["env"]["JIRA_URL"], "https://jira.example.com");
    assert_eq!(sample[0]["description"], "Jira of jira.example.com");
    for entry in sample {
        validated(Value::Object(entry));
    }
}

#[tokio::test]
async fn open_the_exact_environment_and_the_empty_private_folder_of_a_local_server() {
    let kind = kind();
    let mut start = Start::new().secret("JIRA_TOKEN", SECRET);
    for (name, value) in [
        ("XDG_CACHE_HOME", "/c/xdg"),
        ("UV_CACHE_DIR", "/c/uv"),
        ("npm_config_cache", "/c/npm"),
        ("LC_ALL", "C"),
    ] {
        start.env.insert(name.to_owned(), value.to_owned());
    }
    let record = start.base.file("record.jsonl");
    let target = validated(json!({
        "command": start.stand_in(json!({ "record": record })),
        "env": { "JIRA_URL": "https://jira.example.com", "JIRA_API_TOKEN": { "fromEnv": "JIRA_TOKEN" }, "NODE_EXTRA_CA_CERTS": "/etc/ca.pem" },
    }));
    let opened = start.opened(&kind, &target).await;
    assert!(start.said().is_empty(), "the count goes on the UP line of the core");
    assert_eq!(count(&kind, &opened), "1 of 4 tools");
    assert!(opened.notes.is_empty());
    let started = record_lines(&record).remove(0);
    let mut env = object(started["env"].clone());
    env.shift_remove("__CF_USER_TEXT_ENCODING");
    env.shift_remove("LLVM_PROFILE_FILE");
    assert_eq!(
        Value::Object(env),
        json!({
            "PATH": "/usr/bin:/bin", "HOME": start.env.get("HOME").unwrap(), "LANG": "C", "LC_ALL": "C",
            "TMPDIR": start.base.path(), "XDG_CACHE_HOME": "/c/xdg", "UV_CACHE_DIR": "/c/uv", "npm_config_cache": "/c/npm",
            "JIRA_URL": "https://jira.example.com", "JIRA_API_TOKEN": SECRET, "NODE_EXTRA_CA_CERTS": "/etc/ca.pem",
        })
    );
    let cwd = std::path::PathBuf::from(started["cwd"].as_str().unwrap());
    assert_eq!(
        cwd.parent().unwrap().to_str().unwrap(),
        format!("{}/st/run", start.base.path())
    );
    assert!(cwd.file_name().unwrap().to_str().unwrap().starts_with("mcp-"));
    assert_eq!(std::fs::read_dir(&cwd).unwrap().count(), 0);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&cwd).unwrap().permissions().mode() & 0o777, 0o700);
    kind.close(&opened, &start.env).await;
    assert!(!cwd.exists());
    assert!(start.said().is_empty(), "a server that ends at close says nothing");
    assert_eq!(
        kind.down_message(&target, "down", &opened),
        "the MCP server stopped (exit 0)"
    );
}

#[tokio::test]
async fn what_is_dropped_ends_the_server_and_removes_its_folder() {
    let kind = kind();
    let start = Start::new();
    let record = start.base.file("record.jsonl");
    let target = validated(json!({ "command": start.stand_in(json!({ "record": record })) }));
    let opened = start.opened(&kind, &target).await;
    let started = record_lines(&record).remove(0);
    let pid = i32::try_from(started["pid"].as_i64().unwrap()).unwrap();
    drop(opened);
    local::gone(pid).await;
    let cwd = started["cwd"].as_str().unwrap().to_owned();
    wait_for("the folder to be gone", || {
        (!std::path::Path::new(&cwd).exists()).then_some(())
    })
    .await;

    // An open that is given up half way leaves nothing either.
    let record = start.base.file("half.jsonl");
    let target = validated(json!({ "command": start.stand_in(json!({ "record": record, "slowListMs": 60000 })) }));
    tokio::select! {
        _ = start.open(&kind, &target) => panic!("it opened"),
        () = async { wait_for("the list to be asked", || record_lines(&record).iter().any(|e| e["got"]["method"] == "tools/list").then_some(())).await } => {}
    }
    let started = record_lines(&record).remove(0);
    let pid = i32::try_from(started["pid"].as_i64().unwrap()).unwrap();
    local::gone(pid).await;
    let cwd = started["cwd"].as_str().unwrap().to_owned();
    wait_for("the folder to be gone", || {
        (!std::path::Path::new(&cwd).exists()).then_some(())
    })
    .await;
}

#[tokio::test]
async fn open_a_program_not_found_or_a_folder_not_made_skips_the_target() {
    let kind = kind();
    let start = Start::new();
    let missing = validated(json!({ "command": ["no-such-mcp-server"] }));
    assert_eq!(
        start.open(&kind, &missing).await.err().unwrap(),
        "program no-such-mcp-server was not found on PATH"
    );
    std::fs::create_dir(start.base.file("st")).unwrap();
    std::fs::write(start.base.file("st/run"), "a file").unwrap();
    let target = validated(json!({ "command": start.stand_in(json!({})) }));
    assert_eq!(
        start.open(&kind, &target).await.err().unwrap(),
        "could not make the private folder of the MCP server"
    );
    assert!(start.said().is_empty());
}

#[tokio::test]
async fn open_a_server_that_fails_says_why_and_its_last_stderr_lines_hidden() {
    let kind = kind();
    let start = Start::new().secret("JIRA_TOKEN", SECRET);
    let lines: Vec<String> = (0..30).map(|i| format!("line {i} @SECRET@")).collect();
    let env = json!({ "TOKEN_OF_TEST": { "fromEnv": "JIRA_TOKEN" } });
    let options = json!({ "secretVar": "TOKEN_OF_TEST", "stderrText": format!("{}\nlast {}\n", lines.join("\n"), "z".repeat(700)), "exitAt": 1 });
    let target = validated(json!({ "command": start.stand_in(options), "env": env }));
    assert_eq!(start.open(&kind, &target).await.err().unwrap(), FAILED);
    let said = start.said();
    assert_eq!(said[0], "the MCP server failed: the MCP server stopped (exit 3)");
    assert_eq!(said.len(), 21);
    assert_eq!(start.outputs(), said[1..]);
    assert_eq!(said[1], "stderr: line 11 [hidden]");
    assert_eq!(said[20], format!("stderr: last {}…", "z".repeat(494)));
    assert!(!said.join("\n").contains(SECRET));
    assert_eq!(std::fs::read_dir(start.base.file("st/run")).unwrap().count(), 0);

    let start = Start::new().secret("JIRA_TOKEN", SECRET);
    let options = json!({ "secretVar": "TOKEN_OF_TEST", "listAnswer": { "error": { "code": -32000, "message": "no list for @SECRET@" } } });
    let target = validated(json!({ "command": start.stand_in(options), "env": env }));
    assert_eq!(start.open(&kind, &target).await.err().unwrap(), FAILED);
    assert_eq!(std::fs::read_dir(start.base.file("st/run")).unwrap().count(), 0);
    assert_eq!(
        start.said(),
        ["the MCP server failed: the MCP server refused tools/list: no list for [hidden]"]
    );

    let start = Start::new().secret("JIRA_TOKEN", "line-one-of-shop-key\nline-two-of-shop-key");
    let options = json!({ "secretVar": "TOKEN_OF_TEST", "stderrText": "bad key: @SECRET@\n", "exitAt": 1 });
    let target = validated(json!({ "command": start.stand_in(options), "env": env }));
    assert_eq!(start.open(&kind, &target).await.err().unwrap(), FAILED);
    assert_eq!(
        start.said(),
        [
            "the MCP server failed: the MCP server stopped (exit 3)",
            "stderr: bad key: [hidden]"
        ]
    );
}

#[tokio::test]
async fn open_the_limit_covers_the_start_and_the_list_and_a_stop_says_no_more() {
    let mut short = kind();
    short.limits.start = Duration::from_millis(3000);
    let start = Start::new();
    let slow = validated(json!({ "command": start.stand_in(json!({ "slowListMs": 60000 })) }));
    assert_eq!(start.open(&short, &slow).await.err().unwrap(), FAILED);
    assert_eq!(
        start.said(),
        ["the MCP server failed: the wait for tools/list was stopped"]
    );
    let start = Start::new();
    let never = validated(json!({ "command": start.stand_in(json!({ "slowStartMs": 60000 })) }));
    assert_eq!(start.open(&short, &never).await.err().unwrap(), FAILED);
    assert_eq!(
        start.said(),
        ["the MCP server failed: the MCP server was not ready within 3 seconds"]
    );

    let kind = kind();
    for (slow, asked) in [("slowStartMs", "initialize"), ("slowListMs", "tools/list")] {
        let start = Start::new();
        let record = start.base.file("record.jsonl");
        let target = validated(json!({ "command": start.stand_in(json!({ slow: 60000, "record": record })) }));
        let (stopped, ()) = tokio::join!(start.open(&kind, &target), async {
            // A server that is slow to start reads nothing: its start line is the sign.
            let sign = |e: &Value| {
                if slow == "slowStartMs" {
                    e["event"] == "start"
                } else {
                    e["got"]["method"] == asked
                }
            };
            wait_for("the server to be at work", || {
                record_lines(&record).iter().any(sign).then_some(())
            })
            .await;
            start.stop.send_replace(true);
        });
        assert_eq!(stopped.err().unwrap(), "the start of the MCP server was stopped");
        assert!(start.said().is_empty());
    }
}

#[tokio::test]
async fn open_the_notes_name_a_rule_the_server_does_not_match_and_too_many_tools() {
    let kind = kind();
    let start = Start::new();
    let target = validated(json!({
        "command": start.stand_in(json!({ "tools": 2001, "pageSize": 1000 })),
        "allow": ["tool_1", { "tool": "tool_2", "arguments": { "other": "*" } }, "missing"],
    }));
    let opened = start.opened(&kind, &target).await;
    assert_eq!(
        opened.notes,
        [
            "the MCP server lists more than 2000 tools; only the first 2000 were read",
            "allow[1]: the tool tool_2 declares no argument other",
            "allow[2]: the MCP server does not list the tool missing",
        ]
    );
    assert!(start.said().is_empty());
    assert_eq!(count(&kind, &opened), "2 of 2000 tools");
    kind.close(&opened, &start.env).await;
}

#[tokio::test]
async fn perform_pinned_arguments_are_added_an_undeclared_one_is_refused_then_the_call() {
    let kind = kind();
    let start = Start::new();
    let record = start.base.file("record.jsonl");
    let target = validated(json!({
        "command": start.stand_in(json!({ "record": record })), "allow": ["get_issue", "free", "twice", "gone"],
        "arguments": { "cloudId": "c1", "site": "s1" }, "timeoutSeconds": 2,
    }));
    let opened = start.opened(&kind, &target).await;
    let got = start
        .perform(
            &kind,
            &opened,
            json!({ "tool": "get_issue", "arguments": { "issue_key": "SHOP-1" } }),
        )
        .await;
    assert_eq!(
        answer(&got),
        (
            Some(0),
            "called get_issue with {\"issue_key\":\"SHOP-1\",\"cloudId\":\"c1\"}",
            ""
        )
    );
    let got = start
        .perform(
            &kind,
            &opened,
            json!({ "tool": "free", "arguments": { "any": 1, "timeout_seconds": 5 } }),
        )
        .await;
    assert_eq!(
        answer(&got),
        (
            Some(0),
            "called free with {\"any\":1,\"timeout_seconds\":5,\"cloudId\":\"c1\",\"site\":\"s1\"}",
            ""
        )
    );
    for (input, text) in [
        (
            json!({ "tool": "get_issue", "arguments": { "issue_key": "SHOP-1", "other": 1 } }),
            "the tool get_issue declares no argument \"other\"",
        ),
        (
            json!({ "tool": "twice" }),
            "the MCP server lists the tool twice more than once",
        ),
        (
            json!({ "tool": "gone" }),
            "the MCP server did not list the tool gone when the target opened",
        ),
    ] {
        let got = start.perform(&kind, &opened, input).await;
        assert_eq!(
            answer(&got),
            (Some(1), "", format!("{text}; the call was not sent").as_str())
        );
    }
    assert_eq!(called(&record), ["get_issue", "free"]);
    // A pinned argument is the user's: what the call gives for it is written over.
    let got = start
        .perform(
            &kind,
            &opened,
            json!({ "tool": "get_issue", "arguments": { "issue_key": "K", "cloudId": "other" } }),
        )
        .await;
    assert_eq!(
        got.stdout,
        "called get_issue with {\"issue_key\":\"K\",\"cloudId\":\"c1\"}"
    );

    let slow = validated(
        json!({ "command": start.stand_in(json!({ "slowCallMs": 30000 })), "allow": ["free"], "timeoutSeconds": 2 }),
    );
    let opened = start.opened(&kind, &slow).await;
    for (limit, seconds) in [(60, "2"), (1, "1")] {
        let got = start
            .perform_within(&kind, &opened, json!({ "tool": "free" }), Duration::from_secs(limit))
            .await;
        assert_eq!(
            got.stderr,
            format!("the MCP server did not answer within {seconds} seconds")
        );
        assert_eq!((got.exit_code, got.timed_out, got.own_stderr), (None, true, true));
    }
}

#[tokio::test]
async fn perform_the_block_list_is_checked_again_on_the_arguments_that_are_sent() {
    let kind = kind();
    let start = Start::new();
    let record = start.base.file("record.jsonl");
    let tools = json!([
        { "name": "delete_issue", "inputSchema": { "type": "object", "properties": { "issue_key": { "type": "string" } } } },
        { "name": "create_issue", "inputSchema": { "type": "object", "properties": { "issue_key": { "type": "string" }, "project": { "type": "string" } } } },
    ]);
    let target = validated(json!({
        "command": start.stand_in(json!({ "tools": tools, "record": record })), "arguments": { "project": "SANDBOX" },
        "allow": ["delete_issue", "create_issue"],
        "block": [
            { "tool": "delete_issue", "arguments": { "project": "PROD" } }, { "tool": "create_issue", "arguments": { "project": "PROD" } },
            { "tool": "create_issue", "arguments": { "issue_key": "HR-1" } },
        ],
    }));
    let opened = start.opened(&kind, &target).await;
    let null_key = json!({ "tool": "create_issue", "arguments": { "issue_key": null } });
    let text = "blocked for this target by the rule block[2]: create_issue {\"issue_key\":\"HR-1\"}";
    assert!(!kind.decide(&target, &null_key, &start.env).is_allowed());
    let got = start.perform(&kind, &opened, null_key).await;
    assert_eq!(
        answer(&got),
        (Some(1), "", format!("{text}; the call was not sent").as_str())
    );
    let input = |tool: &str| json!({ "tool": tool, "arguments": { "issue_key": "PROD-1" } });
    for tool in ["delete_issue", "create_issue"] {
        assert!(kind.decide(&target, &input(tool), &start.env).is_allowed());
    }
    let got = start.perform(&kind, &opened, input("delete_issue")).await;
    assert_eq!(
        answer(&got),
        (
            Some(1),
            "",
            "blocked for this target by the rule block[0]: delete_issue {\"project\":\"PROD\"}; the call was not sent"
        )
    );
    let got = start.perform(&kind, &opened, input("create_issue")).await;
    assert_eq!(
        answer(&got),
        (
            Some(0),
            "called create_issue with {\"issue_key\":\"PROD-1\",\"project\":\"SANDBOX\"}",
            ""
        )
    );
    let got = start.perform(&kind, &opened, json!({ "tool": "DELETE_ISSUE" })).await;
    assert_eq!(
        got.stderr,
        "the MCP server did not list the tool DELETE_ISSUE when the target opened; the call was not sent"
    );
    assert_eq!(called(&record), ["create_issue"]);
}

#[tokio::test]
async fn perform_a_call_is_sent_only_when_a_rule_allows_the_arguments_that_are_sent() {
    let kind = kind();
    let start = Start::new();
    let record = start.base.file("record.jsonl");
    let tools = json!([
        { "name": "delete_issue", "inputSchema": { "type": "object", "properties": { "issue_key": { "type": "string" } } } },
        { "name": "create_issue", "inputSchema": { "type": "object", "properties": { "issue_key": { "type": "string" }, "project": { "type": "string" } } } },
        { "name": "close_issue", "inputSchema": { "type": "object", "properties": { "issue_key": { "type": "string" } } } },
    ]);
    let target = validated(json!({
        "command": start.stand_in(json!({ "tools": tools, "record": record })), "arguments": { "project": "SANDBOX" },
        "allow": [{ "tool": "delete_issue", "arguments": { "project": "SANDBOX" } }, { "tool": "create_issue", "arguments": { "project": "SANDBOX" } }, "close_issue"],
    }));
    let opened = start.opened(&kind, &target).await;
    assert_eq!(
        opened.notes,
        ["allow[0]: the tool delete_issue declares no argument project"]
    );
    let input = |tool: &str| json!({ "tool": tool, "arguments": { "issue_key": "PROD-1" } });
    let got = start.perform(&kind, &opened, input("delete_issue")).await;
    assert_eq!(
        got.stderr,
        "no rule allows delete_issue without the pinned arguments it does not declare (project), which ksproxy does not send; the call was not sent"
    );
    let got = start.perform(&kind, &opened, input("create_issue")).await;
    assert_eq!(
        got.stdout,
        "called create_issue with {\"issue_key\":\"PROD-1\",\"project\":\"SANDBOX\"}"
    );
    let got = start.perform(&kind, &opened, input("close_issue")).await;
    assert_eq!(got.stdout, "called close_issue with {\"issue_key\":\"PROD-1\"}");
    assert_eq!(called(&record), ["create_issue", "close_issue"]);
}

#[tokio::test]
async fn open_a_server_whose_pages_pass_the_limit_of_a_list_is_skipped_over_both() {
    let mut kind = kind();
    kind.limits.max_list_bytes = 2000;
    let said =
        ["the MCP server failed: the list of tools of the MCP server takes more than 2000 bytes over all its pages"];
    let start = Start::new();
    let local = validated(json!({ "command": start.stand_in(json!({ "tools": 40, "pageSize": 1 })) }));
    assert_eq!(start.open(&kind, &local).await.err().unwrap(), FAILED);
    assert_eq!(start.said(), said);
    let server = McpHttp::new(json!({ "tools": 40, "pageSize": 1 })).await;
    let start = Start::new();
    let remote = validated(json!({ "url": server.url }));
    assert_eq!(start.open(&kind, &remote).await.err().unwrap(), UNREACHED);
    assert_eq!(start.said(), said);
}

#[tokio::test]
async fn a_server_that_stops_makes_the_target_down_and_says_its_last_lines() {
    let kind = kind();
    let start = Start::new().secret("JIRA_TOKEN", SECRET);
    let options = json!({ "secretVar": "TOKEN_OF_TEST", "stderrText": "ready\n", "exitAt": 4, "exitCode": 7 });
    let target = validated(
        json!({ "command": start.stand_in(options), "env": { "TOKEN_OF_TEST": { "fromEnv": "JIRA_TOKEN" } }, "allow": ["free"] }),
    );
    let opened = start.opened(&kind, &target).await;
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("up"));
    let got = start.perform(&kind, &opened, json!({ "tool": "free" })).await;
    assert_eq!(answer(&got), (Some(1), "", "the MCP server stopped (exit 7)"));
    wait_for("the lines of the end", || (start.said().len() == 2).then_some(())).await;
    assert_eq!(
        start.said(),
        ["the MCP server stopped (exit 7); the target is down", "stderr: ready"]
    );
    assert_eq!(start.outputs(), ["stderr: ready"]);
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(
        kind.down_message(&target, "down", &opened),
        "the MCP server stopped (exit 7)"
    );
    let checkup = kind.doctor(start.check(&opened)).await;
    assert!(checkup.ok);
    assert_eq!(
        checkup.detail,
        "4 tools listed, 1 exported; the credential is checked only by a call"
    );
    kind.close(&opened, &start.env).await;
    assert_eq!(start.said().len(), 2);
}

#[tokio::test]
async fn session_files_none_without_a_target_and_the_budget_of_a_session() {
    let kind = kind();
    let start = Start::new();
    assert!(kind.session_files(&[], &start.env).is_empty());
    // Sixty tools of 9,000 bytes of schema each: two targets of them pass the 1 MiB of a session.
    let many: Vec<Value> = (0..70)
        .map(|i| {
            let properties: BTreeMap<String, Value> = (0..300)
                .map(|p| (format!("p{p}"), json!({ "type": "string" })))
                .collect();
            json!({ "name": format!("t{i}"), "inputSchema": { "type": "object", "properties": properties } })
        })
        .collect();
    let allow: Vec<String> = (0..70).map(|i| format!("t{i}")).collect();
    let target = validated(json!({ "command": start.stand_in(json!({ "tools": many })), "allow": allow }));
    let first = start.opened(&kind, &target).await;
    let second = start.opened(&kind, &target).await;
    // The UP line is made before the file is written; an entry that a file holds is never cut.
    let up = kind.count(&target, &second, Some(&[&first, &second])).unwrap();
    let files = kind.session_files(&[&first, &second], &start.env);
    assert_eq!(files[0].name, "mcp-tools.json");
    let file = js::parse(&files[0].text).unwrap();
    assert_eq!(file["pid"], std::process::id());
    assert!(file["processStartedAt"].is_number());
    let given = file["tools"].as_array().unwrap().len();
    assert!(given > 70 && given < 140, "{given}");
    let tools_of = |opened: &Opened| {
        kind.record(opened, &record_ctx(&start.env))["tools"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(tools_of(&first) + tools_of(&second), given);
    assert_eq!(
        start.said(),
        [format!(
            "{} more tools are not exported: the tools of a session take at most 1 MiB",
            140 - given
        )]
    );
    assert_eq!(count(&kind, &first), "70 of 70 tools");
    assert_eq!(up, format!("{} of 70 tools", given - 70));
    assert_eq!(
        kind.count(&target, &second, Some(&[&first, &second])).unwrap(),
        "70 of 70 tools"
    );
    // An entry that a file holds keeps the tools it has: the next write cuts nothing more of it.
    start.said.lock().unwrap().clear();
    let third = start.opened(&kind, &target).await;
    kind.session_files(&[&first, &second, &third], &start.env);
    assert_eq!(tools_of(&second), given - 70);
    assert_eq!(tools_of(&third), 0);
    assert_eq!(start.said().len(), 1);
}

#[tokio::test]
async fn url_targets_the_token_header_calls_pings_and_close() {
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    let server = McpHttp::new(json!({ "era": "legacy" })).await;
    let start = Start::new().secret("GH_TOKEN", SECRET);
    let target = validated(json!({ "url": server.url, "login": "token", "tokenEnv": "GH_TOKEN", "allow": ["tool_1"] }));
    let opened = start.opened(&kind, &target).await;
    assert!(start.said().is_empty());
    assert_eq!(count(&kind, &opened), "1 of 3 tools");
    let bearer = format!("Bearer {SECRET}");
    assert!(
        server
            .requests()
            .iter()
            .all(|r| r.header("authorization") == Some(bearer.as_str()))
    );
    assert!(kind.hidden_now(&opened).contains(&SECRET.to_owned()));
    let input = json!({ "tool": "tool_1", "arguments": { "key": "A-1" } });
    let got = start.perform(&kind, &opened, input.clone()).await;
    assert_eq!(answer(&got), (Some(0), "called tool_1 with {\"key\":\"A-1\"}", ""));
    server.set("status", 503.into());
    server.set("retryAfter", "30".into());
    assert_eq!(
        start.perform(&kind, &opened, input.clone()).await.stderr,
        "the MCP server answered HTTP 503, retry after 30 seconds"
    );
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(
        kind.down_message(&target, "down", &opened),
        "the MCP server answered the ping with HTTP 503"
    );
    server.set("status", Value::Null);
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("up"));
    server.set("hang", json!(["ping"]));
    kind.limits.probe = Duration::from_millis(200);
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(
        kind.down_message(&target, "down", &opened),
        "the MCP server did not answer a ping"
    );
    let checkup = kind.doctor(start.check(&opened)).await;
    assert_eq!(checkup.detail, "3 tools listed, 1 exported");
    // At most one ping in the time between two.
    kind.limits.ping_every = Duration::from_secs(300);
    let asked = server.requests().len();
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(server.requests().len(), asked);
    kind.close(&opened, &start.env).await;
    assert_eq!(server.requests().last().unwrap().method, "DELETE");
}

#[tokio::test]
async fn url_targets_basic_and_none_and_secret_headers() {
    let kind = kind();
    let server = McpHttp::new(json!({})).await;
    let start = Start::new()
        .secret("JIRA_USER", "someone@example.com")
        .secret("JIRA_TOKEN", SECRET)
        .secret("KEY", "key-9f8e7d6c5b4a");
    let basic = validated(
        json!({ "url": server.url, "login": "basic", "userEnv": "JIRA_USER", "tokenEnv": "JIRA_TOKEN", "allow": ["tool_1"] }),
    );
    start.opened(&kind, &basic).await;
    let pair = js::base64_encode(format!("someone@example.com:{SECRET}").as_bytes());
    assert_eq!(
        server.requests()[0].header("authorization"),
        Some(format!("Basic {pair}").as_str())
    );
    let plain = McpHttp::new(json!({})).await;
    let none = validated(
        json!({ "url": plain.url, "headers": { "X-Tools": "issues" }, "secretHeaders": { "X-Key": "KEY" }, "allow": ["tool_1"] }),
    );
    let opened = start.opened(&kind, &none).await;
    let first = &plain.requests()[0];
    assert_eq!(
        (
            first.header("authorization"),
            first.header("x-tools"),
            first.header("x-key")
        ),
        (None, Some("issues"), Some("key-9f8e7d6c5b4a"))
    );
    assert!(kind.hidden_now(&opened).contains(&"key-9f8e7d6c5b4a".to_owned()));
}

#[tokio::test]
async fn url_targets_a_secret_no_header_can_carry_or_a_failed_connect_skip_the_target() {
    let kind = kind();
    let start = Start::new().secret("GH_TOKEN", "a\r\nb");
    let target = validated(json!({ "url": "http://127.0.0.1:9/mcp", "login": "token", "tokenEnv": "GH_TOKEN" }));
    assert_eq!(
        start.open(&kind, &target).await.err().unwrap(),
        "GH_TOKEN holds a character that is not allowed"
    );
    assert!(start.said().is_empty());
    let server = McpHttp::new(json!({})).await;
    server.stop().await;
    let start = Start::new().secret("GH_TOKEN", SECRET);
    let target = validated(json!({ "url": server.url, "login": "token", "tokenEnv": "GH_TOKEN" }));
    assert_eq!(start.open(&kind, &target).await.err().unwrap(), UNREACHED);
    assert_eq!(
        start.said(),
        ["the MCP server failed: the MCP server could not be reached for server/discover: the connection was refused"]
    );
    // The server says the token back: hidden in the said line.
    let echoing = McpHttp::new(json!({ "echoAuth": true })).await;
    let start = Start::new().secret("GH_TOKEN", SECRET);
    let target = validated(json!({ "url": echoing.url, "login": "token", "tokenEnv": "GH_TOKEN" }));
    assert_eq!(start.open(&kind, &target).await.err().unwrap(), UNREACHED);
    assert_eq!(
        start.said(),
        ["the MCP server failed: the MCP server refused initialize: the credential [hidden] is refused"]
    );
    // A target with secretHeaders whose open is answered 401 or 403 is refused, not out of reach.
    for status in [401, 403] {
        let refusing = McpHttp::new(json!({ "status": status })).await;
        let start = Start::new().secret("KEY", "key-9f8e7d6c5b4a");
        let target = validated(json!({ "url": refusing.url, "secretHeaders": { "X-Key": "KEY" } }));
        assert_eq!(
            start.open(&kind, &target).await.err().unwrap(),
            format!("the server refused the credential (HTTP {status})")
        );
    }
}

#[tokio::test]
async fn a_refused_target_says_down_sends_nothing_and_tells_the_core_once() {
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    // The older era ends a session with DELETE: not even that leaves a refused target.
    let server = McpHttp::new(json!({ "oauth": {}, "era": "legacy" })).await;
    server.tokens.lock().unwrap().good.insert(SECRET.to_owned());
    let start = Start::new().secret("GH_TOKEN", SECRET);
    let target = validated(json!({ "url": server.url, "login": "token", "tokenEnv": "GH_TOKEN", "allow": ["tool_1"] }));
    let opened = start.opened(&kind, &target).await;
    assert_eq!(kind.refused_reason(&opened), None);
    server.tokens.lock().unwrap().good.clear();
    let input = json!({ "tool": "tool_1" });
    let refused = "the target jira is not available: its login must be renewed by the owner";
    let got = start.perform(&kind, &opened, input.clone()).await;
    assert_eq!(answer(&got), (Some(1), "", refused));
    assert_eq!(kind.refused_reason(&opened), Some("the server refused the token"));
    let asked = server.requests().len();
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(
        kind.down_message(&target, "down", &opened),
        "the server refused the token"
    );
    assert_eq!(start.perform(&kind, &opened, input).await.stderr, refused);
    let unlisted = start.perform(&kind, &opened, json!({ "tool": "no_such_tool" })).await;
    assert_eq!(unlisted.stderr, refused, "nothing is told of a refused target but that");
    kind.close(&opened, &start.env).await;
    assert_eq!(
        server.requests().len(),
        asked,
        "no request of a refused target leaves, the DELETE of its close included"
    );
    assert_eq!(*start.refused.lock().unwrap(), ["the server refused the token"]);
}

#[tokio::test]
async fn a_ping_refuses_a_target_with_a_token_on_401_and_one_with_secret_headers_on_403() {
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    let token = json!({ "login": "token", "tokenEnv": "GH_TOKEN" });
    let headers = json!({ "secretHeaders": { "X-Key": "KEY" } });
    for (given, status, refused) in [
        (&token, 401, true),
        (&token, 403, false),
        (&headers, 401, true),
        (&headers, 403, true),
        (&json!({}), 401, false),
        (&json!({}), 403, false),
    ] {
        let server = McpHttp::new(json!({ "era": "legacy" })).await;
        let start = Start::new()
            .secret("GH_TOKEN", SECRET)
            .secret("KEY", "key-9f8e7d6c5b4a");
        let mut entry = given.clone();
        entry["url"] = server.url.clone().into();
        let target = validated(entry);
        let opened = start.opened(&kind, &target).await;
        server.set("status", status.into());
        assert_eq!(
            kind.probe(&target, start.check(&opened)).await.as_deref(),
            Some("down"),
            "{given} {status}"
        );
        assert_eq!(kind.refused_reason(&opened).is_some(), refused, "{given} {status}");
    }
}

#[tokio::test]
async fn url_targets_the_ping_waits_the_time_of_the_target_and_the_record_shows_only_a_set_value() {
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    for (extra, probe, shown) in [
        (json!({ "pingTimeoutSeconds": 1 }), 600_000, Some(1)),
        (json!({}), 200, None),
    ] {
        kind.limits.probe = Duration::from_millis(probe);
        let server = McpHttp::new(json!({ "era": "legacy" })).await;
        let start = Start::new();
        let mut entry = extra;
        entry["url"] = server.url.clone().into();
        let target = validated(entry);
        let opened = start.opened(&kind, &target).await;
        assert_eq!(
            kind.record(&opened, &record_ctx(&start.env)).get("pingTimeoutSeconds"),
            shown.map(Value::from).as_ref()
        );
        server.set("hang", json!(["ping"]));
        let asked = std::time::Instant::now();
        assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
        assert!(asked.elapsed() < Duration::from_secs(20), "{:?}", asked.elapsed());
    }
}

#[tokio::test]
async fn url_targets_a_list_that_fails_skips_the_target_and_ends_the_session() {
    let mut kind = kind();
    kind.limits.connect = Duration::from_millis(2000);
    let server = McpHttp::new(json!({ "era": "legacy", "hang": ["tools/list"] })).await;
    let start = Start::new();
    let target = validated(json!({ "url": server.url }));
    assert_eq!(start.open(&kind, &target).await.err().unwrap(), UNREACHED);
    assert_eq!(
        start.said(),
        ["the MCP server failed: the wait for tools/list was stopped"]
    );
    assert_eq!(server.requests().last().unwrap().method, "DELETE");
}

#[tokio::test]
async fn a_url_with_a_secret_in_its_path_or_query_is_connected_to_as_written_and_shown_without_it() {
    let kind = kind();
    let (piece, query) = ("ghp_MARKERpath1234", "MARKERquery-value-77");
    let server = McpHttp::new(json!({})).await;
    let start = Start::new();
    let url = format!("{}?tools=all&code={query}&sig=v1", server.url);
    let target = validated(json!({ "url": url, "login": "none" }));
    let opened = start.opened(&kind, &target).await;
    assert_eq!(server.requests()[0].path, format!("/mcp?tools=all&code={query}&sig=v1"));
    assert!(kind.hidden_now(&opened).contains(&query.to_owned()));
    assert!(!kind.hidden_now(&opened).contains(&"all".to_owned()));
    let record = kind.record(&opened, &record_ctx(&start.env));
    assert!(!js::stringify(&record.into()).contains(query));
    assert!(!kind.opening_message(&target, None).contains(query));
    let gone = validated(json!({ "url": format!("http://127.0.0.1:9/hook/{piece}/mcp?code={query}") }));
    assert_eq!(start.open(&kind, &gone).await.err().unwrap(), UNREACHED);
    assert!(!start.said().join("\n").contains(query));
    assert_eq!(
        kind.opening_message(&gone, None),
        "http://127.0.0.1:9/hook/[hidden]/mcp, no login"
    );
}

#[tokio::test]
async fn with_v_each_request_is_a_line_and_without_it_none() {
    let kind = kind();
    let mut start = Start::new();
    let target = validated(json!({ "command": start.stand_in(json!({})) }));
    start.verbose = true;
    start.opened(&kind, &target).await;
    let said = start.said();
    assert!(said.iter().any(|line| line.starts_with("tools/list")), "{said:?}");
    let server = McpHttp::new(json!({})).await;
    let mut start = Start::new();
    start.verbose = true;
    start.opened(&kind, &validated(json!({ "url": server.url }))).await;
    assert!(
        start.said().iter().any(|line| line.contains("HTTP 200")),
        "{:?}",
        start.said()
    );
}

// The cases of test/mcp-refused.test.js.

const GOOD: &str = "good-token-value-7a1f";
const REFUSED: &str = "the target jira is not available: its login must be renewed by the owner";
const TOKEN_REFUSED: &str = "the server refused the token";

fn open_tools() -> Value {
    json!([{ "name": "tool_1", "inputSchema": { "type": "object" } }])
}

/// A stand-in that takes the bearer token GOOD, and a target with a token login for it.
async fn guarded(options: Value) -> (McpKind, McpHttp, Start, Object) {
    let mut given = json!({ "tools": open_tools(), "oauth": {} });
    given.as_object_mut().unwrap().extend(object(options));
    let server = McpHttp::new(given).await;
    server.tokens.lock().unwrap().good.insert(GOOD.to_owned());
    let start = Start::new().secret("GH_TOKEN", GOOD);
    let target = validated(json!({ "url": server.url, "login": "token", "tokenEnv": "GH_TOKEN", "allow": ["tool_1"] }));
    (kind(), server, start, target)
}

fn refusing(server: &McpHttp) {
    server.tokens.lock().unwrap().good.clear();
}

fn told(start: &Start) -> Vec<String> {
    start.refused.lock().unwrap().clone()
}

async fn call(start: &Start, kind: &McpKind, opened: &Opened) -> Performed {
    start
        .perform(kind, opened, json!({ "tool": "tool_1", "arguments": {} }))
        .await
}

#[tokio::test]
async fn the_call_that_meets_the_refusal_gets_the_fixed_text_and_later_calls_send_nothing() {
    let (kind, server, start, target) = guarded(json!({})).await;
    let opened = start.opened(&kind, &target).await;
    assert_eq!(call(&start, &kind, &opened).await.exit_code, Some(0));
    refusing(&server);
    let got = call(&start, &kind, &opened).await;
    assert_eq!(answer(&got), (Some(1), "", REFUSED));
    assert_eq!(kind.refused_reason(&opened), Some(TOKEN_REFUSED));
    assert_eq!(kind.down_message(&target, "down", &opened), TOKEN_REFUSED);
    assert_eq!(told(&start), [TOKEN_REFUSED]);
    let before = server.requests().len();
    assert_eq!(call(&start, &kind, &opened).await.stderr, REFUSED);
    assert_eq!(server.requests().len(), before);
    assert_eq!(told(&start), [TOKEN_REFUSED]);
    let texts = format!("{} {:?} {:?}", got.stderr, start.said(), told(&start));
    assert!(!texts.contains(GOOD) && !texts.contains("GH_TOKEN"));
}

#[tokio::test]
async fn a_401_at_the_open_is_skipped_and_nothing_is_told() {
    let (kind, server, start, target) = guarded(json!({})).await;
    refusing(&server);
    assert_eq!(start.open(&kind, &target).await.err().unwrap(), UNREACHED);
    let said = start.said().pop().unwrap();
    assert!(
        said.starts_with("the MCP server failed: the MCP server answered initialize with HTTP 401"),
        "{said}"
    );
    assert!(told(&start).is_empty());
}

#[tokio::test]
async fn after_the_open_500_429_403_and_no_answer_keep_their_answers_and_nothing_is_refused() {
    let (kind, server, start, target) = guarded(json!({})).await;
    let opened = start.opened(&kind, &target).await;
    server.set("status", 500.into());
    assert_eq!(
        call(&start, &kind, &opened).await.stderr,
        "the MCP server answered HTTP 500"
    );
    server.set("status", 429.into());
    server.set("retryAfter", "30".into());
    assert_eq!(
        call(&start, &kind, &opened).await.stderr,
        "the MCP server answered HTTP 429, retry after 30 seconds"
    );
    server.set("status", Value::Null);
    // A 403 for a missing scope names the scopes for a browser login only.
    {
        let mut tokens = server.tokens.lock().unwrap();
        tokens.good.clear();
        tokens.short.insert(GOOD.to_owned());
    }
    server.set("oauth", json!({ "challenge": { "scope": "dns.read" } }));
    assert_eq!(
        call(&start, &kind, &opened).await.stderr,
        "the MCP server answered HTTP 403"
    );
    {
        let mut tokens = server.tokens.lock().unwrap();
        tokens.short.clear();
        tokens.good.insert(GOOD.to_owned());
    }
    server.set("hang", json!(["tools/call"]));
    let late = start
        .perform_within(&kind, &opened, json!({ "tool": "tool_1" }), Duration::from_millis(300))
        .await;
    assert!(late.timed_out);
    assert_eq!(late.stderr, "the MCP server did not answer within 0.3 seconds");
    server.set("hang", json!([]));
    assert_eq!(call(&start, &kind, &opened).await.exit_code, Some(0));
    server.stop().await;
    let unreached = call(&start, &kind, &opened).await;
    assert_eq!(
        unreached.stderr,
        "the MCP server could not be reached: the connection was refused"
    );
    assert_eq!(kind.refused_reason(&opened), None);
    assert!(told(&start).is_empty());
}

#[tokio::test]
async fn a_target_without_a_login_is_never_refused_its_ping_is_down() {
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    let server = McpHttp::new(json!({ "tools": open_tools() })).await;
    let start = Start::new();
    let target = validated(json!({ "url": server.url, "allow": ["tool_1"] }));
    let opened = start.opened(&kind, &target).await;
    server.set("status", 401.into());
    assert_eq!(
        call(&start, &kind, &opened).await.stderr,
        "the MCP server answered HTTP 401"
    );
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(
        kind.down_message(&target, "down", &opened),
        "the MCP server answered server/discover with HTTP 401"
    );
    assert_eq!(kind.refused_reason(&opened), None);
    assert!(told(&start).is_empty());
}

#[tokio::test]
async fn after_a_ping_refused_the_target_no_request_is_sent_by_probe_perform_or_close() {
    let (mut kind, server, start, target) = guarded(json!({ "era": "legacy" })).await;
    kind.limits.ping_every = Duration::ZERO;
    let opened = start.opened(&kind, &target).await;
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("up"));
    refusing(&server);
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(told(&start), [TOKEN_REFUSED]);
    let before = server.requests().len();
    assert_eq!(kind.probe(&target, start.check(&opened)).await.as_deref(), Some("down"));
    assert_eq!(call(&start, &kind, &opened).await.stderr, REFUSED);
    kind.close(&opened, &start.env).await;
    assert_eq!(server.requests().len(), before);
    assert_eq!(told(&start), [TOKEN_REFUSED]);
}

#[tokio::test]
async fn a_request_on_its_way_is_not_sent_again_after_a_refusal_and_keeps_its_answer() {
    let (kind, server, start, target) = guarded(json!({})).await;
    let opened = start.opened(&kind, &target).await;
    let calls = || server.calls().len();
    let slow = json!({ "tool": "tool_1", "arguments": { "standIn": { "delayMs": 1000, "status": 500 } } });
    let (slow, fast) = tokio::join!(start.perform(&kind, &opened, slow), async {
        wait_for("the slow call to arrive", || (calls() == 1).then_some(())).await;
        refusing(&server);
        call(&start, &kind, &opened).await
    });
    assert_eq!(fast.stderr, REFUSED);
    assert_eq!(slow.stderr, "the MCP server answered HTTP 500");
    assert_eq!(calls(), 2);
    assert_eq!(told(&start), [TOKEN_REFUSED]);
}

// The cases of test/mcp-block.test.js that need the kind.

#[tokio::test]
async fn a_blocked_tool_is_not_exported_and_the_record_holds_a_block_list_that_is_not_empty() {
    let kind = kind();
    let start = Start::new();
    let tool = |name: &str| json!({ "name": name, "inputSchema": { "type": "object", "properties": { "k": { "type": "string" } } } });
    let tools = json!([tool("get_issue"), tool("delete_issue"), tool("add")]);
    let command = start.stand_in(json!({ "tools": tools }));
    let target = validated(
        json!({ "command": command, "allow": ["get_issue", "delete_issue", "add"], "block": ["delete_issue"] }),
    );
    let opened = start.opened(&kind, &target).await;
    let record = kind.record(&opened, &record_ctx(&start.env));
    assert_eq!(record["tools"], json!(["get_issue", "add"]));
    assert_eq!(
        record.keys().take(5).collect::<Vec<_>>(),
        ["kind", "name", "description", "allow", "block"]
    );
    assert!(
        kind.agent_section(&record)
            .contains("- Blocked tools: delete_issue (refused whatever is allowed")
    );
    assert_eq!(
        kind.list_fields(&record)["tools"],
        json!(["jira__get_issue", "jira__add"])
    );
    for block in [json!(null), json!([])] {
        let mut entry = json!({ "command": start.stand_in(json!({})) });
        if !block.is_null() {
            entry["block"] = block;
        }
        let opened = start.opened(&kind, &validated(entry)).await;
        assert!(!kind.record(&opened, &record_ctx(&start.env)).contains_key("block"));
    }
}

#[tokio::test]
async fn a_stop_of_a_call_ends_its_wait() {
    let kind = kind();
    let start = Start::new();
    let entry = json!({ "command": start.stand_in(json!({ "slowCallMs": 30000 })), "allow": ["free"] });
    let opened = start.opened(&kind, &validated(entry)).await;
    let started = std::time::Instant::now();
    let (got, ()) = tokio::join!(start.perform(&kind, &opened, json!({ "tool": "free" })), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        start.stop.send_replace(true);
    });
    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(got.exit_code, None);
    kind.close(&opened, &start.env).await;
}

#[tokio::test]
async fn the_kind_answers_the_core_for_its_targets_and_its_records() {
    let kind = kind();
    let target = validated(json!({ "url": "https://mcp.example.com/mcp", "login": "token", "tokenEnv": "T" }));
    let call = json!({ "tool": "get_issue", "arguments": { "issue_key": "K-1" } });
    let recorded = object(kind.audited_detail(&call).expect("a detail"));
    assert!(kind.detail_text(&recorded).expect("a text").contains("get_issue"));
    assert_eq!(kind.secrets(&target).env, ["T"]);
    let secrets = Env::from([("T".to_owned(), "a\nb".to_owned())]);
    assert!(kind.value_problem(&target, &secrets, false).is_some());
    assert!(kind.rule_warnings(&target).is_some());
    assert_eq!(kind.check_input(&["get_issue".to_owned()])["tool"], "get_issue");
    // A target that holds nothing: nothing to say of it, and the check says it was opened.
    let start = Start::new();
    let empty = Opened {
        target: target.clone(),
        ..Opened::default()
    };
    assert_eq!(kind.down_message(&target, "down", &empty), "");
    let checkup = kind.doctor(start.check(&empty)).await;
    assert_eq!((checkup.ok, checkup.detail.as_str()), (true, "opened"));
}

#[tokio::test]
async fn a_ping_that_is_not_answered_is_named_in_the_reason() {
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    kind.limits.probe = Duration::from_millis(300);
    let server = McpHttp::new(json!({ "tools": tools() })).await;
    let start = Start::new();
    let target = validated(json!({ "url": server.url }));
    let opened = start.opened(&kind, &target).await;
    server.set("hang", json!(["server/discover"]));
    let state = kind.probe(&target, start.check(&opened)).await;
    assert_eq!(state.as_deref(), Some("down"));
    assert_eq!(
        kind.down_message(&target, "down", &opened),
        "the MCP server did not answer server/discover"
    );
    kind.close(&opened, &start.env).await;
}

// The umask is that of the whole process: the case runs in a process of its own.
#[tokio::test]
async fn the_folder_of_a_local_server_has_mode_0700_with_any_umask() {
    use std::os::unix::fs::PermissionsExt;
    const NAME: &str = "the_folder_of_a_local_server_has_mode_0700_with_any_umask";
    if std::env::var_os("KSP_TEST_UMASK").is_none() {
        let mut env: Env = std::env::vars().collect();
        env.insert("KSP_TEST_UMASK".into(), "1".into());
        let exe = std::env::current_exe().expect("this program");
        let ran = ksp_base::exec::command(exe.to_str().expect("UTF-8"), &env)
            .args(["--exact", NAME])
            .output()
            .expect("it runs");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let kind = kind();
    let start = Start::new();
    let target = validated(json!({ "command": start.stand_in(json!({})) }));
    // As a start has it: its state folders are there before a target opens.
    ksp_base::paths::ensure_dir(&start.base.file("st/run")).expect("the folder");
    // SAFETY: umask only sets the mask of this process, which runs this case alone.
    unsafe { libc::umask(0o777) };
    let opened = start.opened(&kind, &target).await;
    let folders: Vec<_> = std::fs::read_dir(start.base.file("st/run"))
        .expect("the folder")
        .map(|entry| entry.expect("an entry"))
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("mcp-"))
        .collect();
    assert_eq!(folders.len(), 1);
    let mode = folders[0].metadata().expect("its mode").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    drop(opened);
}

// Says to a run of this test program that it is the one below, with the stand-in of ps on its PATH.
const WITHOUT_SERVERS: &str = "KSP_TEST_SESSION_FILES_WITHOUT_SERVERS";

// Node asks no start time where no server is open. In a process of its own: ps is looked for on the PATH of the process.
#[test]
fn session_files_run_no_ps_without_a_server() {
    let name = "session_files_run_no_ps_without_a_server";
    if std::env::var_os(WITHOUT_SERVERS).is_some() {
        assert!(kind().session_files(&[], &Env::new()).is_empty());
        return;
    }
    let base = Folder::new();
    let mark = base.file("ran");
    let ps = base.file("ps");
    // No program is started while this one is open for writing.
    ksp_base::started::spawn_alone(|| {
        std::fs::write(&ps, format!("#!/bin/sh\n: > '{mark}'\nexit 1\n")).expect("written");
        std::fs::set_permissions(&ps, std::os::unix::fs::PermissionsExt::from_mode(0o755)).expect("runnable");
    });
    let env: Env = [
        ("PATH".to_owned(), base.path()),
        (WITHOUT_SERVERS.to_owned(), "1".to_owned()),
    ]
    .into();
    let own = std::env::current_exe().expect("this program");
    let mut command = ksp_base::exec::command(own.to_str().expect("UTF-8"), &env);
    command.args(["--exact", name]);
    let ran = ksp_base::started::spawn_alone(|| command.output()).expect("it runs");
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
    assert!(!std::path::Path::new(&mark).exists(), "ps was run");
}
