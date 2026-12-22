//! src/session-tools.js: the cases of test/mcp-direct.test.js about mcp-tools.json.

use ksp_agent::session_tools::{MAX_TOOLS_FILE_BYTES, SessionStamp, read_session_tools, tools_stamp};
use ksp_base::{js, mcp_names::TOOLS_FILE};
use serde_json::{Value, json};

mod common;
use common::Scratch;

fn definition(target: &str, tool: &str) -> Value {
    json!({"name": format!("{target}__{tool}"), "description": format!("[from the MCP server \"{target}\"] {tool}"),
        "inputSchema": {"type": "object", "properties": {}}})
}

fn entry(target: &str, tool: &str) -> Value {
    json!({"target": target, "tool": tool, "timeoutSeconds": 60, "definition": definition(target, tool)})
}

fn session() -> Value {
    json!({"version": 1, "pid": std::process::id(), "processStartedAt": 1000, "targets": []})
}

fn tools_file(tools: &Value) -> String {
    let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": 1000, "tools": tools});
    format!("{}\n", js::stringify(&file))
}

fn read(dir: &Scratch, session: &Value) -> Vec<String> {
    read_session_tools(&dir.0, session)
        .into_iter()
        .map(|item| js::stringify(&item.definition["name"]))
        .collect()
}

#[test]
fn the_tools_come_in_the_order_of_the_file_with_nothing_more() {
    let dir = Scratch::new("order");
    let mut odd = entry("jira", "search");
    odd["extra"] = "dropped".into();
    odd["definition"]["outputSchema"] = json!({"type": "object"});
    let mut short = entry("wiki", "get_page");
    short["timeoutSeconds"] = 5.into();
    dir.write(TOOLS_FILE, tools_file(&json!([entry("jira", "get_issue"), odd, short])));
    let tools = read_session_tools(&dir.0, &session());
    let got: Vec<Value> = tools
        .iter()
        .map(|t| json!({"target": t.target, "tool": t.tool, "timeoutSeconds": t.timeout_seconds, "definition": t.definition}))
        .collect();
    let mut last = entry("wiki", "get_page");
    last["timeoutSeconds"] = 5.into();
    let want = json!([entry("jira", "get_issue"), entry("jira", "search"), last]);
    assert_eq!(js::stringify(&got.into()), js::stringify(&want));
}

#[test]
fn a_stale_file_is_never_used() {
    let dir = Scratch::new("stale");
    dir.write(TOOLS_FILE, tools_file(&json!([entry("jira", "get_issue")])));
    assert_eq!(read(&dir, &session()).len(), 1);
    for (key, value) in [
        ("pid", json!(1)),
        ("processStartedAt", json!(2000)),
        ("pid", json!("1")),
    ] {
        let mut other = session();
        other[key] = value;
        assert!(read(&dir, &other).is_empty(), "{key}");
    }
    // A session whose start time ps could not tell matches a file that has null, and no other.
    let unknown = json!({"pid": std::process::id()});
    assert!(read(&dir, &unknown).is_empty());
    dir.write(
        TOOLS_FILE,
        js::stringify(
            &json!({"version": 1, "pid": std::process::id(), "processStartedAt": null, "tools": [entry("jira", "a")]}),
        ),
    );
    assert_eq!(read(&dir, &unknown).len(), 1);
    assert!(read(&dir, &session()).is_empty());
    // A file that lacks the field does not match, and a value that is no plain value never does.
    dir.write(
        TOOLS_FILE,
        js::stringify(&json!({"version": 1, "pid": std::process::id(), "tools": []})),
    );
    assert!(read(&dir, &unknown).is_empty());
    let odd = json!({"pid": {"a": 1}});
    dir.write(
        TOOLS_FILE,
        js::stringify(&json!({"version": 1, "pid": {"a": 1}, "processStartedAt": null, "tools": [entry("jira", "a")]})),
    );
    assert!(read(&dir, &odd).is_empty());
}

#[test]
fn a_missing_malformed_oversized_or_odd_file_gives_no_tools() {
    let dir = Scratch::new("bad");
    assert!(read(&dir, &session()).is_empty());
    let own = std::process::id();
    let texts = [
        "not json".to_owned(),
        "[]".to_owned(),
        "null".to_owned(),
        "5".to_owned(),
        tools_file(&json!({})),
        js::stringify(&json!({"version": 2, "pid": own, "processStartedAt": 1000, "tools": [entry("jira", "a")]})),
        // A byte order mark is no JSON, as for Node.
        format!("\u{feff}{}", tools_file(&json!([entry("jira", "a")]))),
    ];
    for text in texts {
        dir.write(TOOLS_FILE, &text);
        assert!(read(&dir, &session()).is_empty(), "{text}");
    }
    let good = entry("jira", "get_issue");
    let with = |path: &[&str], value: Value| {
        let mut item = good.clone();
        let mut at = &mut item;
        for key in path {
            at = &mut at[*key];
        }
        *at = value;
        item
    };
    let bad = [
        Value::Null,
        "text".into(),
        with(&["definition"], Value::Null),
        with(&["target"], "Jira".into()),
        with(&["target"], 5.into()),
        with(&["tool"], "a b".into()),
        with(&["tool"], "".into()),
        with(&["tool"], 7.into()),
        with(&["timeoutSeconds"], 0.into()),
        with(&["timeoutSeconds"], 601.into()),
        with(&["timeoutSeconds"], json!(1.5)),
        with(&["timeoutSeconds"], "5".into()),
        with(&["definition", "name"], "jira__other".into()),
        entry("jira", &"x".repeat(45)),
        with(&["definition", "description"], 5.into()),
        with(&["definition", "inputSchema"], json!({"type": "string"})),
        with(&["definition", "inputSchema"], json!([])),
    ];
    for item in bad {
        dir.write(TOOLS_FILE, tools_file(&json!([good, item])));
        assert!(read(&dir, &session()).is_empty(), "{item}");
    }
    // A name of 50 characters is the longest.
    dir.write(TOOLS_FILE, tools_file(&json!([entry("jira", &"x".repeat(44))])));
    assert_eq!(read(&dir, &session()).len(), 1);
}

#[test]
fn only_a_regular_file_of_at_most_the_limit_is_read() {
    let dir = Scratch::new("limit");
    let mut text = tools_file(&json!([entry("jira", "get_issue")]));
    text.push_str(&" ".repeat(MAX_TOOLS_FILE_BYTES - text.len()));
    dir.write(TOOLS_FILE, &text);
    assert_eq!(read(&dir, &session()).len(), 1);
    dir.write(TOOLS_FILE, format!("{text} "));
    assert!(read(&dir, &session()).is_empty());
    let file = dir.at(TOOLS_FILE);
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(read(&dir, &session()).is_empty());
    std::fs::remove_dir(&file).unwrap();
    // A named pipe must not block the read.
    let env = ksp_base::Env::from_process();
    ksp_base::exec::run_sync("mkfifo", &[&file], &env, std::time::Duration::from_secs(10)).expect("mkfifo");
    assert!(read(&dir, &session()).is_empty());
}

#[test]
fn the_stamp_changes_with_the_files_and_the_process() {
    let dir = Scratch::new("stamp");
    let own = i32::try_from(std::process::id()).unwrap();
    let none = tools_stamp(&dir.0, Some(own)).unwrap();
    assert_ne!(none, tools_stamp(&dir.0, None).unwrap());
    let mut stamp = SessionStamp::default();
    let first = stamp.stamp(&dir.0).unwrap();
    assert_eq!(stamp.stamp(&dir.0).unwrap(), first);
    dir.write("session.json", js::stringify(&session()));
    let written = stamp.stamp(&dir.0).unwrap();
    // The pid of the new file is read, and is alive.
    assert_ne!(written, first);
    assert_eq!(written, tools_stamp(&dir.0, Some(own)).unwrap());
    dir.write(TOOLS_FILE, tools_file(&json!([])));
    assert_ne!(stamp.stamp(&dir.0).unwrap(), written);
    // Another error than a missing file is said.
    assert!(tools_stamp(&"a/".repeat(3000), None).is_err());
}

// A session without a pid is never live; the file alone is read the same way.
#[test]
fn a_session_and_a_file_without_a_pid_match() {
    let dir = Scratch::new("no-pid");
    dir.write(
        TOOLS_FILE,
        js::stringify(&json!({"version": 1, "processStartedAt": null, "tools": [entry("jira", "a")]})),
    );
    assert_eq!(read(&dir, &json!({})).len(), 1);
    assert!(read(&dir, &json!({"pid": 1})).is_empty());
}
