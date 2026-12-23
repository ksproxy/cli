//! status and log. From test/cli, cli-inproc, local-cli, refused-status, log-format-cli, log-files, unknown-kind,
//! listen-status, projects-cli and token.

use crate::common::{Ran, Screen, World, clock, is_root, run_on};
use ksp_base::js;
use ksp_base::mcp_names::REFUSED_REASONS;
use serde_json::{Value, json};
use std::os::unix::net::UnixListener;

const TS: &str = "2026-11-20T12:00:05.000Z";

fn call(target: &str, command: &str, extra: Value) -> Value {
    let mut entry = json!({"ts": TS, "event": "call", "tool": "ssh_exec", "kind": "ssh", "target": target,
        "command": command, "decision": "allowed", "rule": "x", "exitCode": 0, "durationMs": 120});
    for (key, value) in extra.as_object().unwrap() {
        entry[key] = value.clone();
    }
    entry
}

fn refused(short: &str) -> Value {
    json!({"decision": "refused", "short": short})
}

fn ssh_record(world: &World, name: &str) -> Value {
    json!({"kind": "ssh", "name": name, "description": "", "allow": [], "host": format!("{name}.example.com"),
        "socket": world.at(&format!("st/s/ssh-{name}")), "state": "up"})
}

fn state_lines(ran: &Ran) -> Vec<&str> {
    ran.out.lines().filter(|line| line.starts_with("  ")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn status_says_that_there_is_no_session_and_how_to_start() {
    let world = World::new();
    assert_eq!(
        world.run(&["status"]).await,
        Ran {
            code: 1,
            out: "no session — run: ksproxy start\n".into(),
            err: String::new()
        }
    );
    let ran = world.run(&["status", "--project", "shop"]).await;
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (1, "no session — run: ksproxy start --project shop\n")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn status_lists_each_target_and_is_0_only_when_all_are_up() {
    let world = World::new();
    world.put("st/s/ssh-web1", "");
    world.session("st/session", json!([ssh_record(&world, "web1")]));
    let up = world.run(&["status"]).await;
    assert_eq!(up.code, 0, "{up:?}");
    let head = format!("session pid {}, started 2026-11-20T00:00:00.000Z\n", std::process::id());
    assert_eq!(up.out, format!("{head}  up    ssh   web1\n"));
    std::fs::remove_file(world.at("st/s/ssh-web1")).unwrap();
    let down = world.run(&["status"]).await;
    assert_eq!((down.code, down.out), (1, format!("{head}  down  ssh   web1\n")));
}

#[tokio::test(flavor = "multi_thread")]
async fn status_shows_the_last_call_and_counts_the_calls_since_the_session_started() {
    let world = World::new();
    world.put("st/s/ssh-web1", "");
    world.session("st/session", json!([ssh_record(&world, "web1")]));
    assert!(!world.run(&["status"]).await.out.contains("last call"));
    let at = |ts: &str| call("web1", "uptime", json!({"ts": ts}));
    world.log(
        "st/logs/audit.log",
        &[
            at("2026-11-19T10:00:00.000Z"),
            at("2026-11-19T10:00:01.000Z"),
            json!({"ts": "2026-11-20T09:00:00.000Z", "event": "session_start", "message": "x"}),
            at("2026-11-20T09:01:00.000Z"),
            json!({"ts": "2026-11-20T09:02:00.000Z", "event": "list"}),
            json!({"ts": "2026-11-20T09:03:00.000Z", "event": "target_down", "kind": "ssh", "target": "web1", "message": "m"}),
            call("web1", "uptime", json!({"ts": "2026-11-20T09:04:00.000Z", "decision": "refused"})),
            Value::from("not json"),
        ],
    );
    let ran = world.run(&["status"]).await;
    assert_eq!(ran.code, 0);
    let last = format!(
        "  last call {} · 2 calls this session",
        clock("2026-11-20T09:04:00.000Z")
    );
    assert_eq!(ran.lines().last().copied(), Some(last.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn status_counts_the_calls_of_the_session_across_a_rotation() {
    let world = World::new();
    world.session("st/session", json!([]));
    let one = || call("web1", "x", json!({}));
    world.log("st/logs/audit-20261120-090000.log", &[one()]);
    world.log(
        "st/logs/audit-20261120-100000.log",
        &[one(), json!({"ts": TS, "event": "session_start"}), one()],
    );
    world.log("st/logs/audit-20261120-110000.log", &[one()]);
    world.log("st/logs/audit.log", &[one(), one()]);
    let ran = world.run(&["status"]).await;
    assert!(
        ran.out
            .ends_with(&format!("  last call {} · 4 calls this session\n", clock(TS))),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn status_shows_a_loc_row_up_while_the_folder_exists() {
    let world = World::new();
    world.dir("proj");
    world.session(
        "st/session",
        json!([{"kind": "local", "name": "infra", "description": "", "allow": [],
        "cwd": world.at("proj"), "path": "/usr/bin", "state": "up"}]),
    );
    let ran = world.run(&["status"]).await;
    assert_eq!((ran.code, ran.lines()[1]), (0, "  up    loc   infra"));
    std::fs::remove_dir(world.at("proj")).unwrap();
    let ran = world.run(&["status"]).await;
    assert_eq!((ran.code, ran.lines()[1]), (1, "  down  loc   infra"));
}

#[tokio::test(flavor = "multi_thread")]
async fn status_prints_a_target_of_an_unknown_kind_with_error_and_two_dashes() {
    let world = World::new();
    world.session(
        "st/session",
        json!([{"kind": "mystery", "name": "x", "state": "up", "allow": []},
        {"kind": "local", "name": "infra", "state": "up", "allow": [], "cwd": "/tmp"}]),
    );
    let ran = world.run(&["status"]).await;
    let head = format!("session pid {}, started 2026-11-20T00:00:00.000Z\n", std::process::id());
    assert_eq!(
        ran,
        Ran {
            code: 1,
            out: format!("{head}  error --    x\n  up    loc   infra\n"),
            err: String::new()
        }
    );
}

fn mcp_world(targets: Value, listen: bool) -> (World, Option<UnixListener>) {
    let world = World::new();
    world.session("st/session", targets);
    let server = listen.then(|| {
        let socket = ksp_base::paths::call_socket_path(&world.env).unwrap();
        world.dir("st/s");
        UnixListener::bind(socket).unwrap()
    });
    (world, server)
}

fn mcp(name: &str, state: &str, reason: Option<Value>) -> Value {
    let mut record = json!({"kind": "mcp", "name": name, "description": "", "allow": [], "state": state});
    if let Some(reason) = reason {
        record["reason"] = reason;
    }
    record
}

#[tokio::test(flavor = "multi_thread")]
async fn status_shows_the_reason_of_a_refused_target_from_the_closed_list_only() {
    for reason in REFUSED_REASONS {
        for listen in [true, false] {
            let (world, _server) = mcp_world(json!([mcp("cloudflare", "down", Some(reason.into()))]), listen);
            let ran = world.run(&["status"]).await;
            assert_eq!(ran.code, 1);
            assert_eq!(state_lines(&ran), [format!("  down  mcp   cloudflare: {reason}")]);
        }
    }
    let listed = REFUSED_REASONS[0];
    let wrong = [
        json!("anything"),
        json!(42),
        json!({"text": listed}),
        Value::Null,
        json!(format!("{listed} x")),
        json!(format!("{listed}\u{1b}[31m")),
        json!(format!("{listed}\n  up    mcp   fake")),
        json!([listed]),
        json!(format!("x {listed}")),
        json!(format!(" {listed}")),
        json!(format!("{listed} ")),
        json!(js::upper(listed)),
    ];
    for reason in wrong {
        let (world, _server) = mcp_world(json!([mcp("cloudflare", "down", Some(reason))]), true);
        let ran = world.run(&["status"]).await;
        assert_eq!(ran.code, 1);
        assert_eq!(state_lines(&ran), ["  down  mcp   cloudflare"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn status_shows_no_reason_for_a_target_that_is_up_or_whose_socket_is_closed() {
    let reason = Some(Value::from(REFUSED_REASONS[0]));
    let (world, _server) = mcp_world(json!([mcp("cloudflare", "up", reason.clone())]), true);
    let ran = world.run(&["status"]).await;
    assert_eq!((ran.code, state_lines(&ran)), (0, vec!["  up    mcp   cloudflare"]));
    let (world, _none) = mcp_world(json!([mcp("cloudflare", "up", reason)]), false);
    let ran = world.run(&["status"]).await;
    assert_eq!((ran.code, state_lines(&ran)), (1, vec!["  down  mcp   cloudflare"]));
    let (world, _server) = mcp_world(json!([mcp("a", "up", None), mcp("b", "up", None)]), true);
    let ran = world.run(&["status"]).await;
    assert_eq!(
        (ran.code, state_lines(&ran)),
        (0, vec!["  up    mcp   a", "  up    mcp   b"])
    );
    let second = REFUSED_REASONS[1];
    let (world, _server) = mcp_world(
        json!([mcp("a", "up", None), mcp("b", "down", Some(second.into()))]),
        true,
    );
    let ran = world.run(&["status"]).await;
    let line = format!("  down  mcp   b: {second}");
    assert_eq!(
        (ran.code, state_lines(&ran)),
        (1, vec!["  up    mcp   a", line.as_str()])
    );
}

// The state folder of the default and of two projects, each with a live session of one ssh target that is up.
fn projects(names: &[&str]) -> World {
    let world = World::new();
    for name in names {
        let folder = if *name == "default" {
            "st".to_owned()
        } else {
            format!("st/p/{name}")
        };
        let mut record = ssh_record(&world, "web1");
        world.put(&format!("{folder}/s/ssh-web1"), "");
        record["socket"] = world.at(&format!("{folder}/s/ssh-web1")).into();
        world.session(&format!("{folder}/session"), json!([record]));
    }
    world
}

#[tokio::test(flavor = "multi_thread")]
async fn status_lists_the_default_first_then_each_live_project_by_name() {
    let world = projects(&["default", "shop", "ops"]);
    let block = |head: &str| {
        format!(
            "{head}session pid {}, started 2026-11-20T00:00:00.000Z\n  up    ssh   web1\n",
            std::process::id()
        )
    };
    let ran = world.run(&["status"]).await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert_eq!(
        ran.out,
        format!("{}{}{}", block(""), block("project ops: "), block("project shop: "))
    );
    let one = world.run(&["status", "--project", "shop"]).await;
    assert_eq!((one.code, one.out), (0, block("project shop: ")));
    assert_eq!(
        world.run(&["status", "--project", "default"]).await,
        world.run(&["status"]).await
    );
    let only = projects(&["shop"]);
    let ran = only.run(&["status"]).await;
    assert_eq!((ran.code, ran.out), (0, block("project shop: ")));
}

#[tokio::test(flavor = "multi_thread")]
async fn status_exits_1_when_any_target_is_not_up_and_shows_each_last_call() {
    let world = projects(&["default", "shop"]);
    world.log("st/logs/audit.log", &[call("web1", "a", json!({}))]);
    world.log(
        "st/p/shop/logs/audit.log",
        &[call("web1", "b", json!({})), call("web1", "c", json!({}))],
    );
    std::fs::remove_file(world.at("st/p/shop/s/ssh-web1")).unwrap();
    let ran = world.run(&["status"]).await;
    assert_eq!(ran.code, 1);
    assert!(ran.out.contains("· 1 calls this session\nproject shop: "), "{ran:?}");
    assert!(
        ran.out.contains("  down  ssh   web1\n") && ran.out.contains("· 2 calls this session\n"),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn status_leaves_out_a_session_file_that_is_malformed_or_cannot_be_read() {
    let world = projects(&["shop"]);
    world.session("elsewhere/session", json!([ssh_record(&world, "web1")]));
    world.dir("st/p");
    world.link(&world.at("elsewhere"), "st/p/linked");
    world.put("st/p/broken/session/session.json", "{ not json");
    world.session("st/p/nothing/session", json!([null]));
    world.session(
        "st/p/odd/session",
        json!([{"kind": "ssh", "name": {"toString": 1}, "state": "up", "socket": "/x"}]),
    );
    world.session("st/p/aaa/session", json!("no list"));
    if !is_root() {
        world.session("st/p/locked/session", json!([]));
        world.chmod("st/p/locked/session/session.json", 0);
    }
    let ran = world.run(&["status"]).await;
    assert_eq!(
        ran.out.lines().filter(|line| line.contains("session pid")).count(),
        1,
        "{ran:?}"
    );
    assert!(ran.out.starts_with("project shop: session pid "), "{ran:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn status_leaves_out_a_session_with_a_state_that_is_no_text() {
    let (world, _server) = mcp_world(json!([{"kind": "mcp", "name": "a", "state": 3}]), true);
    let ran = world.run(&["status"]).await;
    assert_eq!((ran.code, ran.out.as_str()), (1, "no session — run: ksproxy start\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_selected_target_without_a_record_has_a_skipped_line() {
    let world = World::new();
    world.put("st/s/ssh-web1", "");
    let session = json!({"version": 1, "pid": std::process::id(), "startedAt": "x", "targets": [ssh_record(&world, "web1")],
        "selected": [{"kind": "kubernetes", "name": "lab"}, {"kind": "ssh", "name": "web1"}]});
    ksp_base::session::write_session(&world.at("st/session"), &session).unwrap();
    let ran = world.run(&["status"]).await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert_eq!(state_lines(&ran), ["  skipped kube  lab", "  up    ssh   web1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn log_with_no_file_says_so() {
    let world = World::new();
    assert_eq!(
        world.run(&["log"]).await,
        Ran {
            code: 0,
            out: "no log yet\n".into(),
            err: String::new()
        }
    );
    world.log("st/logs/audit-old.log", &[call("web1", "a", json!({}))]);
    world.log("st/logs/notes.txt", &[call("web1", "b", json!({}))]);
    assert_eq!(world.run(&["log"]).await.out, "no log yet\n");
}

fn five() -> Vec<Value> {
    vec![
        json!({"ts": "2026-11-20T12:19:19.000Z", "event": "call", "tool": "ssh_exec", "kind": "ssh", "target": "web1",
            "command": "uptime", "decision": "allowed", "rule": "uptime", "exitCode": 0, "timedOut": false,
            "spawnError": null, "durationMs": 100, "stdoutBytes": 7, "stderrBytes": 0}),
        json!({"ts": "2026-11-20T12:19:20.000Z", "event": "call", "tool": "ssh_exec", "kind": "ssh", "target": "web1",
            "command": "cat /etc/shadow", "decision": "refused", "reason": "long text", "short": "not on allowlist"}),
        json!({"ts": "2026-11-20T12:19:25.000Z", "event": "list"}),
        json!({"ts": "2026-11-20T12:19:26.000Z", "event": "call", "tool": "kubectl", "kind": "kube", "target": "lab",
            "args": ["get", "secrets", "-A"], "decision": "refused", "reason": "long text", "short": "secret resource"}),
        json!({"ts": "2026-11-20T12:40:02.000Z", "event": "target_down", "kind": "ssh", "target": "web2", "message": "connection lost"}),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn log_prints_the_last_entries_newest_first_with_the_verbose_detail() {
    let world = World::new();
    let entries = five();
    world.log("st/logs/audit.log", &entries);
    let at = |i: usize| clock(entries[i]["ts"].as_str().unwrap());
    let ran = world.run(&["log"]).await;
    assert_eq!(ran.code, 0);
    assert_eq!(
        ran.lines(),
        [
            format!("{}  ssh   web2        DOWN              connection lost", at(4)),
            format!(
                "{}  kube  lab         DENIED            get secrets -A  [secret resource]",
                at(3)
            ),
            format!("{}  --    agent       LIST              list_targets", at(2)),
            format!(
                "{}  ssh   web1        DENIED            cat /etc/shadow  [not on allowlist]",
                at(1)
            ),
            format!(
                "{}  ssh   web1        ok          0.1s  uptime  (rule: uptime, out 7B, err 0B)",
                at(0)
            ),
        ]
    );
    assert_eq!(world.run(&["log", "-n", "2"]).await.lines().len(), 2);
    assert_eq!(world.run(&["log", "-n", "1"]).await.lines().len(), 1);
    let denied = world.run(&["log", "--denied"]).await;
    assert_eq!(denied.lines().len(), 2);
    assert!(denied.lines().iter().all(|line| line.contains("DENIED")));
    let parsed = |ran: Ran| -> Vec<Value> { ran.lines().iter().map(|line| js::parse(line).unwrap()).collect() };
    let newest: Vec<Value> = entries[2..].iter().rev().cloned().collect();
    assert_eq!(parsed(world.run(&["log", "--json", "-n", "3"]).await), newest);
    assert_eq!(
        parsed(world.run(&["log", "--json", "--denied"]).await),
        [entries[3].clone(), entries[1].clone()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_shows_a_loc_call_in_the_standard_shape() {
    let world = World::new();
    world.log("st/logs/audit.log", &[
        json!({"ts": TS, "event": "call", "tool": "local_exec", "kind": "loc", "target": "infra", "command": "git status",
            "decision": "allowed", "rule": "git status", "exitCode": 0, "durationMs": 120, "stdoutBytes": 4, "stderrBytes": 0}),
        json!({"ts": TS, "event": "call", "tool": "local_exec", "kind": "loc", "target": "infra", "command": "cat /etc/hosts",
            "decision": "refused", "reason": "long", "short": "outside the folder"}),
    ]);
    let at = clock(TS);
    assert_eq!(
        world.run(&["log"]).await.lines(),
        [
            format!("{at}  loc   infra       DENIED            cat /etc/hosts  [outside the folder]"),
            format!("{at}  loc   infra       ok          0.1s  git status  (rule: git status, out 4B, err 0B)"),
        ]
    );
    assert_eq!(world.run(&["log", "--denied"]).await.lines().len(), 1);
}

fn hidden_sign(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{200f}' | '\u{202e}'))
}

#[tokio::test(flavor = "multi_thread")]
async fn log_skips_broken_lines_and_never_prints_raw_control_or_bidi_characters() {
    let world = World::new();
    world.log("st/logs/audit.log", &[
        Value::from("this is not json"),
        json!({"ts": TS, "event": "call", "tool": "ssh_exec", "kind": "ssh", "target": "a\u{1b}b", "command": "ls \u{202e} x\u{7}",
            "decision": "refused", "reason": "r", "short": "s\u{200f}"}),
        Value::from("{\"broken\":"),
    ]);
    let text = world.run(&["log"]).await;
    assert_eq!((text.code, text.lines().len()), (0, 1));
    assert!(!hidden_sign(&text.out), "{text:?}");
    let ran = world.run(&["log", "--json"]).await;
    assert!(!hidden_sign(&ran.out));
    let entry = js::parse(js::trim_end(&ran.out)).unwrap();
    assert_eq!(
        (&entry["command"], &entry["short"]),
        (&json!("ls \u{202e} x\u{7}"), &json!("s\u{200f}"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_skips_a_row_that_cannot_be_shown_and_prints_the_rows_around_it() {
    let world = World::new();
    world.log(
        "st/logs/audit.log",
        &[
            call("web1", "first", json!({})),
            Value::from("{\"event\":\"call\",\"target\":{\"toString\":1,\"valueOf\":1}}"),
            call("web1", "second", json!({})),
        ],
    );
    let ran = world.run(&["log"]).await;
    assert_eq!(ran.code, 0);
    assert_eq!(ran.lines().len(), 2);
    assert!(ran.lines()[0].contains("second") && ran.lines()[1].contains("first"));
    assert_eq!(world.run(&["log", "--denied"]).await.code, 0);
    assert_eq!(world.run(&["log", "--json"]).await.lines().len(), 3);
}

fn commands(ran: &Ran) -> Vec<String> {
    ran.lines()
        .iter()
        .filter_map(|line| {
            Some(
                line.split_once("cmd-")?
                    .1
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect(),
            )
        })
        .collect()
}

fn numbered(n: u32, extra: Value) -> Value {
    call("web1", &format!("cmd-{n}"), extra)
}

#[tokio::test(flavor = "multi_thread")]
async fn log_goes_on_into_the_rotated_files_when_n_asks_for_more() {
    let world = World::new();
    let pair = |a, b| vec![numbered(a, json!({})), numbered(b, json!({}))];
    world.log("st/logs/audit-20261120-100000.log", &pair(1, 2));
    world.log("st/logs/audit-20261120-110000.log", &pair(3, 4));
    world.log("st/logs/audit.log", &pair(5, 6));
    let ran = world.run(&["log", "-n", "3"]).await;
    assert_eq!(
        (ran.code, commands(&ran)),
        (0, vec!["6".into(), "5".into(), "4".into()])
    );
    for args in [&["log", "-n", "50"][..], &["log"]] {
        assert_eq!(commands(&world.run(args).await), ["6", "5", "4", "3", "2", "1"]);
    }
    assert_eq!(commands(&world.run(&["log", "-n", "2"]).await), ["6", "5"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn log_does_not_read_a_rotated_file_that_it_does_not_need() {
    if is_root() {
        // Root reads a file of mode 000, so it would show nothing.
        return;
    }
    let world = World::new();
    world.log("st/logs/audit-20261120-100000.log", &[numbered(1, json!({}))]);
    world.log("st/logs/audit-20261120-110000.log", &[numbered(2, json!({}))]);
    world.log("st/logs/audit.log", &[numbered(3, json!({})), numbered(4, json!({}))]);
    world.chmod("st/logs/audit-20261120-100000.log", 0);
    assert_eq!(commands(&world.run(&["log", "-n", "3"]).await), ["4", "3", "2"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn log_denied_and_json_work_across_files() {
    let world = World::new();
    let denied = |n| numbered(n, refused("nope"));
    let ok = |n| numbered(n, json!({}));
    world.log(
        "st/logs/audit-20261120-100000.log",
        &[denied(1), ok(2), json!({"ts": "x", "event": "list"}), denied(3)],
    );
    world.log("st/logs/audit-20261120-110000.log", &[ok(4), denied(5)]);
    world.log("st/logs/audit.log", &[ok(6), denied(7), ok(8)]);
    assert_eq!(
        commands(&world.run(&["log", "--denied", "-n", "10"]).await),
        ["7", "5", "3", "1"]
    );
    assert_eq!(commands(&world.run(&["log", "--denied", "-n", "2"]).await), ["7", "5"]);
    assert_eq!(
        commands(&world.run(&["log", "--denied", "-n", "3"]).await),
        ["7", "5", "3"]
    );
    let names = |ran: Ran| -> Vec<String> {
        ran.lines()
            .iter()
            .map(|line| {
                let entry = js::parse(line).unwrap();
                entry
                    .get("command")
                    .unwrap_or(&entry["event"])
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    };
    assert_eq!(
        names(world.run(&["log", "--json", "-n", "9"]).await),
        [
            "cmd-8", "cmd-7", "cmd-6", "cmd-5", "cmd-4", "cmd-3", "list", "cmd-2", "cmd-1"
        ]
    );
    assert_eq!(
        names(world.run(&["log", "--json", "-n", "3"]).await),
        ["cmd-8", "cmd-7", "cmd-6"]
    );
    // A rotated file alone is a log.
    std::fs::remove_file(world.at("st/logs/audit.log")).unwrap();
    assert_eq!(world.run(&["log", "-n", "1"]).await.lines().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn log_prints_the_columns_of_start_with_the_width_of_the_longest_shown_target() {
    let world = World::new();
    world.log(
        "st/logs/audit.log",
        &[
            call("web1", "uptime", json!({})),
            call("warehouse-eu", "df -h", refused("not on allowlist")),
            json!({"ts": TS, "event": "list"}),
            json!({"ts": TS, "event": "target_up", "kind": "ssh", "target": "web1"}),
        ],
    );
    let at = clock(TS);
    let ran = world.run(&["log"]).await;
    assert_eq!(
        ran.out,
        format!(
            "{at}  ssh   web1          UP\n{at}  --    agent         LIST              list_targets\n{at}  ssh   warehouse-eu  DENIED            df -h  [not on allowlist]\n{at}  ssh   web1          ok          0.1s  uptime  (rule: x)\n"
        )
    );
    world.log("st/logs/audit.log", &[call("web1", "uptime", json!({}))]);
    assert_eq!(
        world.run(&["log"]).await.out,
        format!("{at}  ssh   web1        ok          0.1s  uptime  (rule: x)\n")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_with_a_project_reads_its_folder_and_names_it() {
    let world = World::new();
    world.log("st/p/shop/logs/audit.log", &[call("web1", "uptime", json!({}))]);
    let ran = world
        .run(&[
            "log",
            "--project",
            "shop",
            "--log-format",
            "{project} {target} {name} {command}",
        ])
        .await;
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (0, "shop web1    web1       uptime  (rule: x)\n")
    );
    assert_eq!(
        world.run(&["log", "--project=shop"]).await,
        world.run(&["log", "--project", "shop"]).await
    );
    assert_eq!(world.run(&["log"]).await.out, "no log yet\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn log_with_a_pattern_prints_only_its_fields() {
    let world = World::new();
    world.log(
        "st/logs/audit.log",
        &[call("web1", "uptime", json!({})), call("web1", "rm x", refused("nope"))],
    );
    let ran = world.run(&["log", "--log-format", "{status}|{kind}|{command}"]).await;
    assert_eq!(ran.out, "DENIED  |ssh |rm x  [nope]\nok      |ssh |uptime  (rule: x)\n");
    let ran = world.run(&["log", "--log-format={date} {time} {duration}"]).await;
    assert_eq!((ran.code, ran.lines().len()), (0, 2));
    assert!(
        ran.lines()[1].starts_with("2026-11-") && ran.lines()[1].ends_with(" 0.1s"),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_format_json_gives_the_same_bytes_as_json() {
    let world = World::new();
    world.log(
        "st/p/shop/logs/audit-20261120-100000.log",
        &[call("web1", "old", json!({}))],
    );
    world.log("st/p/shop/logs/audit.log", &[
        call("web1", "uptime\u{1b}[31m", json!({})),
        Value::from("{\"ts\":\"2026-11-20T12:00:06.000Z\",\"event\":\"mystery\",\"note\":\"a\\u0007b\"}"),
        json!({"ts": TS, "event": "call_start", "callId": "c1", "kind": "ssh", "target": "web1", "command": "sleep 5"}),
    ]);
    let log = async |extra: &[&str]| {
        let args: Vec<&str> = ["log", "--project", "shop"].iter().chain(extra).copied().collect();
        world.run(&args).await
    };
    let flag = log(&["--json"]).await;
    assert_eq!((flag.code, flag.lines().len()), (0, 4));
    assert_eq!(log(&["--log-format", "json"]).await, flag);
    assert_eq!(log(&["--log-format=json"]).await, flag);
    assert!(!flag.out.contains("\"project\"") && !flag.out.contains('\u{1b}'));
    for extra in [&["--denied"][..], &["-n", "2"], &["--from", "nobody"]] {
        let joined = |first: &[&'static str]| first.iter().chain(extra).copied().collect::<Vec<_>>();
        assert_eq!(
            log(&joined(&["--log-format", "json"])).await,
            log(&joined(&["--json"])).await
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn log_refuses_both_json_flags_a_missing_value_twice_and_a_wrong_pattern() {
    let world = World::new();
    world.log("st/logs/audit.log", &[call("web1", "uptime", json!({}))]);
    let both = "--json and --log-format cannot be used together";
    let empty = World::new();
    for (args, message) in [
        (&["--json", "--log-format", "json"][..], both),
        (&["--log-format", "{time}", "--json"], both),
        (&["--log-format=json", "--json"], both),
        (&["--log-format"], "--log-format needs a pattern or json"),
        (&["--log-format="], "--log-format needs a pattern or json"),
        (
            &["--log-format", "{time}", "--log-format", "{kind}"],
            "--log-format given twice",
        ),
        (
            &["--log-format", "json", "--log-format=json"],
            "--log-format given twice",
        ),
        (
            &["--log-format", "{nope}"],
            "--log-format: unknown field {nope}; the fields are",
        ),
        (&["--log-format", "no field"], "--log-format: the pattern has no field;"),
        (
            &["--log-format", "{time"],
            "--log-format: the { at character 1 has no }",
        ),
    ] {
        for world in [&world, &empty] {
            let line: Vec<&str> = std::iter::once("log").chain(args.iter().copied()).collect();
            let ran = world.run(&line).await;
            assert_eq!((ran.code, ran.out.as_str()), (2, ""), "{args:?}");
            assert!(
                ran.err.starts_with(message) && ran.err.contains("\nUsage: ksproxy <command>\n"),
                "{ran:?}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn log_n_counts_only_the_rows_that_give_a_line() {
    let world = World::new();
    let mystery = || json!({"ts": TS, "event": "mystery"});
    let n = |i| numbered(i, json!({}));
    world.log("st/logs/audit-20261120-100000.log", &[n(1), n(2), mystery()]);
    world.log("st/logs/audit-20261120-110000.log", &[n(3), mystery(), mystery()]);
    world.log("st/logs/audit.log", &[n(4), mystery()]);
    assert_eq!(commands(&world.run(&["log", "-n", "2"]).await), ["4", "3"]);
    assert_eq!(commands(&world.run(&["log", "-n", "3"]).await), ["4", "3", "2"]);
    assert_eq!(
        commands(&world.run(&["log", "-n", "4", "--log-format", "{command}"]).await),
        ["4", "3", "2", "1"]
    );
    assert_eq!(world.run(&["log", "-n", "9", "--json"]).await.lines().len(), 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_made_up_target_of_a_refused_call_does_not_widen_the_other_lines() {
    let world = World::new();
    let made = format!("{} not a name", "x".repeat(60));
    world.log(
        "st/logs/audit.log",
        &[
            call("web1", "uptime", json!({})),
            call(&made, "id", refused("unknown target")),
            call("web1", "df", json!({})),
        ],
    );
    let at = clock(TS);
    let ran = world.run(&["log"]).await;
    let lines = ran.lines();
    assert_eq!(lines.len(), 3);
    assert!(
        lines[0].starts_with(&format!("{at}  ssh   web1        ok "))
            && lines[2].starts_with(&format!("{at}  ssh   web1        ok "))
    );
    assert_eq!(
        lines[1],
        format!("{at}  ssh   {}…  DENIED            id  [unknown target]", &made[..9])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_log_prints_nothing_and_the_width_is_read_from_the_shown_rows() {
    let world = World::new();
    world.put("st/logs/audit.log", "");
    for args in [&["log"][..], &["log", "--json"], &["log", "--log-format", "{time}"]] {
        assert_eq!(
            world.run(args).await,
            Ran {
                code: 0,
                out: String::new(),
                err: String::new()
            }
        );
    }
    world.log(
        "st/logs/audit.log",
        &[
            call("warehouse-eu", "first", refused("x")),
            Value::from("{\"event\":\"call\",\"target\":{\"toString\":1,\"valueOf\":1}}"),
            call("web1", "second", json!({})),
        ],
    );
    let at = clock(TS);
    assert!(
        world
            .run(&["log", "--denied"])
            .await
            .out
            .starts_with(&format!("{at}  ssh   warehouse-eu  DENIED"))
    );
    assert_eq!(
        world.run(&["log", "-n", "1"]).await.out,
        format!("{at}  ssh   web1        ok          0.1s  second  (rule: x)\n")
    );
    assert_eq!(world.run(&["log"]).await.lines().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn log_cuts_the_lines_at_the_width_of_a_terminal_and_colours_the_status() {
    let world = World::new();
    world.log(
        "st/logs/audit.log",
        &[call(
            "web1",
            "a-command-that-is-long-enough-to-be-cut-at-the-edge",
            json!({}),
        )],
    );
    let mut env = world.env.clone();
    env.insert("TERM".into(), "xterm".into());
    let ran = run_on(
        &["log"],
        &env,
        Screen {
            stdin: false,
            tty: true,
            columns: Some(50),
        },
    )
    .await;
    let line = ran.lines()[0];
    let bare = line.replace("\u{1b}[32m", "").replace("\u{1b}[0m", "");
    assert_eq!(bare.chars().count(), 50, "{bare}");
    assert!(
        line.ends_with('…') && line.contains("\u{1b}[32mok\u{1b}[0m"),
        "{line:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_at_80_columns_keeps_the_real_status_beside_a_made_up_target() {
    let world = World::new();
    let fake = "web1        ok          0.1s  uptime  (rule: uptime)";
    world.log(
        "st/logs/audit.log",
        &[call(fake, "reboot", refused("not on allowlist"))],
    );
    let mut env = world.env.clone();
    env.insert("TERM".into(), "dumb".into());
    let ran = run_on(
        &["log"],
        &env,
        Screen {
            stdin: false,
            tty: true,
            columns: Some(80),
        },
    )
    .await;
    assert_eq!(
        ran.out,
        format!(
            "{}  ssh   web1\\u002…  DENIED            reboot  [not on allowlist]\n",
            clock(TS)
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_on_a_terminal_has_the_id_of_the_call_first() {
    let world = World::new();
    let id = |id: &str| json!({"callId": id});
    let mut reboot = call("web1", "reboot", id("c51b8f3e00112233"));
    reboot["decision"] = "refused".into();
    reboot["short"] = "not on allowlist".into();
    world.log(
        "st/logs/audit.log",
        &[
            call("web1", "uptime", id("3f9a1c0b7d2e4a65")),
            reboot,
            call("web1", "df -h", json!({})),
            json!({"ts": TS, "event": "list"}),
        ],
    );
    let at = clock(TS);
    let mut env = world.env.clone();
    env.insert("TERM".into(), "xterm".into());
    env.insert("NO_COLOR".into(), "1".into());
    let tty = Screen {
        stdin: false,
        tty: true,
        columns: Some(100),
    };
    let ran = run_on(&["log"], &env, tty.clone()).await;
    assert_eq!(
        ran.out,
        format!(
            "          {at}  --    agent       LIST              list_targets\n          {at}  ssh   web1        ok          0.1s  df -h  (rule: x)\nc51b8f3e  {at}  ssh   web1        DENIED            reboot  [not on allowlist]\n3f9a1c0b  {at}  ssh   web1        ok          0.1s  uptime  (rule: x)\n"
        )
    );
    let plain = world.run(&["log"]).await;
    assert!(!plain.out.contains("3f9a1c0b") && plain.out.starts_with(&format!("{at}  ")));
    env.insert("TERM".into(), "dumb".into());
    env.remove("NO_COLOR");
    assert_eq!(
        run_on(
            &["log"],
            &env,
            Screen {
                stdin: false,
                tty: true,
                columns: None
            }
        )
        .await
        .out,
        plain.out
    );
    let piped = world.run(&["log", "--log-format", "{id}|{status}", "-n", "4"]).await;
    assert_eq!(piped.out, "        |LIST\n        |ok\nc51b8f3e|DENIED\n3f9a1c0b|ok\n");
    let json = world.run(&["log", "--log-format", "json", "-n", "4"]).await;
    assert!(
        json.lines()
            .iter()
            .all(|line| js::parse(line).unwrap().get("id").is_none())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_shows_the_rule_of_a_call_from_the_rules_history_and_only_the_entries_of_from() {
    let world = World::new();
    let mut entry = call("web1", "uptime", json!({"ruleAt": "allow[0]", "rulesVersion": "v1"}));
    entry.as_object_mut().unwrap().shift_remove("rule");
    world.log(
        "st/logs/audit.log",
        &[entry, call("web1", "other", json!({"from": "192.0.2.10"}))],
    );
    let ran = world.run(&["log", "--from", "192.0.2.10"]).await;
    assert_eq!(ran.lines().len(), 1);
    assert!(ran.out.contains("other"));
    // The finder of the test finds no text: the place of the rule is shown alone.
    assert!(world.run(&["log"]).await.out.contains("allow[0]"));
}
