//! The earlier rows of the key `h`: the cases of `earlierRows` of test/start-screen-history.test.js. The lines are those
//! that Node writes. Times are local ones, so that the text is the same in every time zone.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use ksp_base::{Env, paths, time};
use ksp_screen::history::{Earlier, HISTORY_ROWS, Options, Project, earlier_rows};
use serde_json::{Value, json};

// The time of day `h:m:s` on a day of December 2026, local, in milliseconds.
fn ms(day: i64, h: i64, m: i64, s: i64) -> i64 {
    let local = time::days_since_1970(2026, 12, day) * 86_400_000 + ((h * 60 + m) * 60 + s) * 1000;
    time::from_local(local)
}

fn at(day: i64, h: i64, m: i64, s: i64) -> String {
    time::iso_string(ms(day, h, m, s))
}

fn call(ts: &str, extra: Value) -> Value {
    let mut entry = json!({
        "ts": ts, "event": "call", "kind": "ssh", "target": "web1", "decision": "allowed",
        "command": "uptime", "exitCode": 0, "durationMs": 1200,
    });
    for (key, value) in extra.as_object().expect("an object") {
        entry[key] = value.clone();
    }
    entry
}

struct World {
    dir: PathBuf,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

struct Asked<'a> {
    projects: &'a [Option<&'a str>],
    several: bool,
    verbose: bool,
    color: bool,
}

impl Default for Asked<'_> {
    fn default() -> Self {
        Asked {
            projects: &[None],
            several: false,
            verbose: false,
            color: false,
        }
    }
}

impl World {
    fn new() -> World {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ksp-history-{}-{number}", tmp_names::tag()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let env = Env::from([("KSPROXY_STATE_DIR".to_owned(), dir.to_str().expect("text").to_owned())]);
        World { dir, env }
    }

    // Adds lines to a log file of a project; a text is written as it is.
    fn log_in(&self, entries: &[Value], project: Option<&str>, name: Option<&str>) {
        let env = paths::with_project(&self.env, project);
        let folder = paths::log_dir(&env).expect("a folder");
        std::fs::create_dir_all(&folder).expect("the log folder");
        let file = name.map_or_else(
            || PathBuf::from(paths::audit_log_path(&env).expect("a path")),
            |name| PathBuf::from(&folder).join(name),
        );
        let mut text = std::fs::read_to_string(&file).unwrap_or_default();
        for entry in entries {
            text += &entry.as_str().map_or_else(|| entry.to_string(), str::to_owned);
            text.push('\n');
        }
        std::fs::write(file, text).expect("a log");
    }

    fn log(&self, entries: &[Value]) {
        self.log_in(entries, None, None);
    }

    fn rows(&self, asked: Asked<'_>) -> Vec<Earlier> {
        let projects: Vec<Project> = asked
            .projects
            .iter()
            .map(|project| Project {
                project: project.map(str::to_owned),
                rule_text: Arc::new(|_, _, _, _| Some("uptime *".to_owned())),
            })
            .collect();
        let options = Options {
            before: ms(24, 9, 0, 0),
            several: asked.several,
            verbose: asked.verbose,
            color: asked.color,
        };
        earlier_rows(&ksp_kinds::all(), &self.env, &projects, options)
    }

    fn lines(&self, asked: Asked<'_>) -> Vec<String> {
        self.rows(asked).into_iter().map(|row| row.line).collect()
    }
}

fn old() -> [Value; 2] {
    [
        call(&at(22, 18, 40, 12), json!({ "callId": "a1b2c3d400000000" })),
        call(
            &at(22, 18, 41, 3),
            json!({
                "kind": "postgres", "target": "db1", "decision": "refused", "short": "not on allowlist",
                "query": "drop table t", "callId": "9f8e7d6c00000000",
            }),
        ),
    ]
}

const OLD_ROWS: [&str; 2] = [
    "a1b2c3d4  2026-12-22 18:40:12  ssh   web1        ok          1.2s  uptime",
    "9f8e7d6c  2026-12-22 18:41:03  pg    db1         DENIED            drop table t  [not on allowlist]",
];

#[test]
fn the_rows_of_the_log_file_in_the_columns_of_start_with_the_date() {
    let world = World::new();
    world.log(&old());
    let rows = world.rows(Asked::default());
    assert_eq!(rows.iter().map(|row| &*row.line).collect::<Vec<_>>(), OLD_ROWS);
    assert_eq!(Value::from(rows[0].entry.clone()), old()[0]);
    assert_eq!(rows[0].project, None);
}

#[test]
fn only_entries_written_before_this_start_began_are_earlier_rows() {
    let world = World::new();
    world.log(&old());
    world.log(&[
        call(&at(24, 9, 0, 0), json!({ "command": "this run" })),
        call(&at(24, 9, 5, 0), json!({ "command": "this run" })),
        call("no date", json!({ "command": "no date" })),
        json!({ "event": "call", "target": "web1", "command": "no ts" }),
    ]);
    assert_eq!(world.lines(Asked::default()), OLD_ROWS);
}

#[test]
fn a_log_that_is_missing_empty_or_unreadable_gives_no_row() {
    assert!(World::new().lines(Asked::default()).is_empty());
    let empty = World::new();
    empty.log(&[]);
    assert!(empty.lines(Asked::default()).is_empty());
    let folder = World::new();
    std::fs::create_dir_all(paths::audit_log_path(&folder.env).expect("a path")).expect("a folder");
    assert!(folder.lines(Asked::default()).is_empty());
    let late = World::new();
    late.log(&[json!("not json"), call(&at(24, 9, 5, 0), json!({}))]);
    assert!(late.lines(Asked::default()).is_empty());
}

#[test]
fn the_last_500_rows_from_the_current_file_and_the_older_ones() {
    let world = World::new();
    let many = |day: i64, from: usize, count: usize| -> Vec<Value> {
        (0..count)
            .map(|i| call(&at(day, 10, 0, 0), json!({ "command": format!("n{}", from + i) })))
            .collect()
    };
    world.log_in(&many(20, 0, 10), None, Some("audit-20261220-100000.log"));
    world.log_in(&many(21, 10, 300), None, Some("audit-20261221-100000.log"));
    world.log(&many(22, 310, 300));
    let lines = world.lines(Asked::default());
    assert_eq!(lines.len(), HISTORY_ROWS);
    assert!(lines[0].ends_with(" n110"), "{}", lines[0]);
    assert!(lines[499].ends_with(" n609"), "{}", lines[499]);
}

#[test]
fn the_last_500_rows_of_all_projects_together() {
    let world = World::new();
    let many = |hour: i64, name: &str| -> Vec<Value> {
        (0..300)
            .map(|i| call(&at(22, hour, 0, i), json!({ "command": format!("{name}{i}") })))
            .collect()
    };
    world.log(&many(10, "a"));
    world.log_in(&many(11, "b"), Some("shop"), None);
    let asked = Asked {
        projects: &[None, Some("shop")],
        several: true,
        ..Asked::default()
    };
    let lines = world.lines(asked);
    assert_eq!(lines.len(), HISTORY_ROWS);
    assert!(lines[0].ends_with(" a100"), "{}", lines[0]);
}

#[test]
fn several_projects_merged_by_time_and_named_project_target() {
    let world = World::new();
    let one = |h: i64, command: &str| call(&at(22, h, 0, 0), json!({ "command": command }));
    world.log(&[one(10, "a"), one(12, "c")]);
    world.log_in(&[one(11, "b")], Some("shop"), None);
    world.log_in(&[one(9, "not run here")], Some("other"), None);
    let rows = world.rows(Asked {
        projects: &[None, Some("shop")],
        several: true,
        ..Asked::default()
    });
    let lines: Vec<&str> = rows.iter().map(|row| &*row.line).collect();
    assert_eq!(
        lines,
        [
            "          2026-12-22 10:00:00  ssh   default/web1  ok          1.2s  a",
            "          2026-12-22 11:00:00  ssh   shop/web1     ok          1.2s  b",
            "          2026-12-22 12:00:00  ssh   default/web1  ok          1.2s  c",
        ]
    );
    let projects: Vec<Option<&str>> = rows.iter().map(|row| row.project.as_deref()).collect();
    assert_eq!(projects, [None, Some("shop"), None]);
}

#[test]
fn equal_times_keep_the_order_of_the_projects() {
    let world = World::new();
    let one = |command: &str| call(&at(22, 10, 0, 0), json!({ "command": command }));
    world.log(&[one("a"), one("b")]);
    world.log_in(&[one("c"), one("d")], Some("shop"), None);
    let asked = Asked {
        projects: &[Some("shop"), None],
        several: true,
        ..Asked::default()
    };
    let ends: Vec<String> = world
        .lines(asked)
        .iter()
        .map(|line| line[line.len() - 1..].to_owned())
        .collect();
    assert_eq!(ends, ["c", "d", "a", "b"]);
}

#[test]
fn the_rule_of_a_call_with_verbose() {
    let world = World::new();
    world.log(&[call(&at(22, 10, 0, 1), json!({ "ruleAt": "allow[0]" }))]);
    assert!(world.lines(Asked::default())[0].ends_with("uptime"));
    let lines = world.lines(Asked {
        verbose: true,
        ..Asked::default()
    });
    assert!(lines[0].ends_with("uptime  (rule: allow[0] uptime *)"), "{}", lines[0]);
}

#[test]
fn a_status_in_colour_when_colour_is_asked_for() {
    let world = World::new();
    world.log(&old());
    let lines = world.lines(Asked {
        color: true,
        ..Asked::default()
    });
    assert!(lines[0].contains("\u{1b}[32mok\u{1b}[0m"), "{}", lines[0]);
    assert!(lines[1].contains("\u{1b}[31mDENIED\u{1b}[0m"), "{}", lines[1]);
}

#[test]
fn an_opening_row_never_says_where_the_target_leads() {
    let world = World::new();
    world.log(&[json!({
        "ts": at(22, 10, 0, 0), "event": "target_opening", "kind": "ssh", "target": "web1",
        "message": "deploy@192.0.2.7:22",
    })]);
    let rows = world.rows(Asked {
        verbose: true,
        ..Asked::default()
    });
    assert!(rows[0].line.ends_with("web1        OPENING"), "{}", rows[0].line);
    assert_eq!(rows[0].entry.get("message"), None);
}

#[test]
fn a_row_of_a_target_or_of_closing_has_no_text() {
    let host = "bastion1.example.com";
    let naming = [
        (
            "target_skipped",
            format!("the route failed: the shared connection to deploy@{host} does not answer"),
        ),
        (
            "target_down",
            format!("the shared connection to {host} does not answer"),
        ),
        ("target_warn", format!("tls: anyone on the way to {host} can read them")),
        ("target_review", format!("reviewer on {host}")),
        ("target_recovered", format!("{host} answers again")),
        ("target_up", format!("UP through {host}")),
        ("target_reconnect", format!("connecting to {host}")),
        (
            "doctor_fail",
            format!("ssh: connect to host {host} port 22: Connection refused"),
        ),
        ("session_closing", format!("error: listen EADDRINUSE {host}:5432")),
    ];
    for verbose in [false, true] {
        for (event, message) in &naming {
            let world = World::new();
            world.log(&[json!({
                "ts": at(22, 10, 0, 0), "event": event, "kind": "pg", "target": "db1", "message": message,
            })]);
            let rows = world.rows(Asked {
                verbose,
                ..Asked::default()
            });
            assert_eq!(rows.len(), 1, "{event}");
            assert!(!rows[0].line.contains("example.com"), "{}", rows[0].line);
            assert_eq!(rows[0].entry.get("message"), None, "{event}");
        }
    }
}

#[test]
fn ready_closed_exposed_and_an_up_row_keep_their_text() {
    let entry = |event: &str, more: Value| {
        let mut entry = json!({ "ts": at(22, 10, 0, 0), "event": event, "kind": "mcp", "target": "docs" });
        for (key, value) in more.as_object().expect("an object") {
            entry[key] = value.clone();
        }
        entry
    };
    let texts = [
        ("session_start", "2 targets, pid 7"),
        ("session_end", "1 calls: 1 ok"),
        ("session_exposed", "1 target on 192.0.2.1:8080"),
        ("session_unexposed", "no longer exposed on 192.0.2.1:8080"),
    ];
    let world = World::new();
    for (event, message) in texts {
        world.log(&[entry(event, json!({ "message": message }))]);
    }
    let up = entry("target_up", json!({ "description": "Docs", "count": "1 of 2 tools" }));
    world.log(std::slice::from_ref(&up));
    let rows = world.rows(Asked {
        verbose: true,
        ..Asked::default()
    });
    for (row, (event, message)) in rows.iter().zip(texts) {
        assert!(row.line.ends_with(message), "{event}: {}", row.line);
    }
    assert!(
        rows[4].line.ends_with("UP                Docs, 1 of 2 tools"),
        "{}",
        rows[4].line
    );
    // Without -v the row ends after UP; the entry keeps what its box says.
    let plain = world.rows(Asked::default());
    assert!(plain[4].line.ends_with("UP"), "{}", plain[4].line);
    assert_eq!(Value::from(plain[4].entry.clone()), up);
}

#[test]
fn a_call_that_names_a_server_in_its_reason_is_shown_without_the_name() {
    let world = World::new();
    let reason = "the shared connection to bastion1.example.com does not answer";
    world.log(&[call(
        &at(22, 10, 0, 0),
        json!({ "decision": "refused", "reason": reason }),
    )]);
    let rows = world.rows(Asked::default());
    assert_eq!(
        rows[0].entry["reason"],
        "the shared connection of its tunnel does not answer"
    );
    assert!(!rows[0].line.contains("example.com"), "{}", rows[0].line);
}

#[test]
fn an_entry_whose_line_or_box_cannot_be_made_is_left_out() {
    // A value that JavaScript cannot write as text.
    let odd = || json!({ "toString": 1 });
    let cases = [
        json!({ "rule": odd() }),
        json!({ "decision": "refused", "short": "no", "reason": odd() }),
        json!({ "timedOut": true, "exitCode": odd() }),
        json!({ "spawnError": "x", "exitCode": [odd()] }),
        json!({ "decision": "refused", "exitCode": odd() }),
        json!({ "decision": "refused", "review": { "reason": odd() } }),
        json!({ "review": { "reason": odd() } }),
        json!({ "ts": odd() }),
        json!({ "target": odd() }),
    ];
    for extra in cases {
        for verbose in [false, true] {
            let world = World::new();
            world.log(&[
                call(&at(22, 9, 0, 0), json!({ "command": "good" })),
                call(&at(22, 10, 0, 0), extra.clone()),
            ]);
            let lines = world.lines(Asked {
                verbose,
                ..Asked::default()
            });
            assert_eq!(lines.len(), 1, "{extra} {lines:?}");
            assert!(lines[0].ends_with("good"), "{extra}");
        }
    }
}

#[test]
fn a_started_call_and_a_review_that_is_no_object_are_shown() {
    let world = World::new();
    world.log(&[
        call(
            &at(22, 9, 0, 0),
            json!({ "event": "call_start", "exitCode": { "toString": 1 } }),
        ),
        call(&at(22, 9, 0, 1), json!({ "review": "toString", "exitCode": null })),
    ]);
    assert_eq!(world.lines(Asked::default()).len(), 2);
}

#[test]
fn only_rows_that_show_count_an_end_entry_and_its_start_are_one_row() {
    let world = World::new();
    let mut entries = Vec::new();
    for i in 0..510 {
        let ts = at(22, 10, 0, i);
        let both = json!({ "callId": format!("{i:016}"), "command": format!("n{i}") });
        let mut start = call(&ts, both.clone());
        start["event"] = "call_start".into();
        entries.extend([start, call(&ts, both), json!({ "ts": ts, "event": "no such event" })]);
    }
    world.log(&entries);
    let lines = world.lines(Asked::default());
    assert_eq!(lines.len(), HISTORY_ROWS);
    assert!(lines[0].ends_with(" n10"), "{}", lines[0]);
}

#[test]
fn a_command_past_the_width_of_a_plain_line_is_whole() {
    let world = World::new();
    world.log(&[call(
        &at(22, 10, 0, 0),
        json!({ "command": format!("echo {} tailword", "x".repeat(400)) }),
    )]);
    assert!(world.lines(Asked::default())[0].ends_with("tailword"));
}

#[test]
fn a_port_of_portforward_is_no_earlier_row() {
    let world = World::new();
    world.log(&old());
    world.log(&[
        json!({ "ts": at(22, 19, 0, 0), "event": "portforward_open", "port": "billing", "pid": 7 }),
        json!({ "ts": at(22, 19, 0, 1), "event": "portforward_close", "port": "billing", "pid": 7 }),
    ]);
    assert_eq!(world.lines(Asked::default()), OLD_ROWS);
}

#[test]
fn a_call_and_a_call_start_keep_their_message() {
    let world = World::new();
    let with = json!({ "message": "kept" });
    let mut start = call(&at(22, 10, 0, 0), with.clone());
    start["event"] = "call_start".into();
    let mut old = call(&at(22, 10, 0, 1), with.clone());
    old.as_object_mut().expect("an object").shift_remove("event");
    world.log(&[start, old, call(&at(22, 10, 0, 2), with)]);
    let rows = world.rows(Asked::default());
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(row.entry["message"], "kept", "{}", row.line);
    }
}

#[test]
fn an_odd_value_that_the_box_does_not_write_leaves_the_row() {
    let odd = || json!({ "toString": 1 });
    // With a place, the box shows the rule of the history, not `rule`; the reason is that of a refusal only.
    for extra in [
        json!({ "ruleAt": "allow[0]", "rule": odd() }),
        json!({ "reason": odd() }),
    ] {
        let world = World::new();
        world.log(&[call(&at(22, 10, 0, 0), extra.clone())]);
        assert_eq!(world.lines(Asked::default()).len(), 1, "{extra}");
    }
}

#[test]
fn a_started_call_whose_box_cannot_be_made_is_left_out() {
    let world = World::new();
    world.log(&[call(
        &at(22, 10, 0, 0),
        json!({ "event": "call_start", "rule": { "toString": 1 } }),
    )]);
    assert!(world.lines(Asked::default()).is_empty());
}

#[test]
fn the_name_column_is_as_wide_as_the_longest_project_and_target() {
    let world = World::new();
    let long = "a-much-longer-project";
    world.log(&[call(&at(22, 10, 0, 0), json!({ "command": "c" }))]);
    world.log_in(&[call(&at(22, 11, 0, 0), json!({ "command": "c" }))], Some(long), None);
    let asked = Asked {
        projects: &[None, Some(long)],
        several: true,
        ..Asked::default()
    };
    assert_eq!(
        world.lines(asked),
        [
            "          2026-12-22 10:00:00  ssh   default/web1                ok          1.2s  c",
            "          2026-12-22 11:00:00  ssh   a-much-longer-project/web1  ok          1.2s  c",
        ]
    );
}

// `Date.parse` and `new Date` read the number 2026 as a year and as milliseconds: the row is earlier, its date 1970.
#[test]
fn a_ts_that_is_a_number_of_four_digits_is_read_as_node_reads_it() {
    let world = World::new();
    let mut entry = call("", json!({ "command": "c" }));
    entry["ts"] = 2026.into();
    world.log(&[entry]);
    let lines = world.lines(Asked::default());
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("          1970-01-01 "), "{}", lines[0]);
}
