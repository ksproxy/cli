//! The cases of the key h of test/start-screen-history.test.js. Those that give the screen its earlier rows as
//! `history::earlier_rows` does need no file; the others write a log file.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::sync::atomic::AtomicUsize;

use ksp_base::{paths, time};

use super::*;
use crate::history::Earlier;
use crate::state::MARKER_ID;

// Local times of December 2026, so that the date and the time that a row shows are the same in every time zone.
fn at_ms(day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    let days = time::days_since_1970(2026, 12, day);
    time::from_local((days * 86_400 + hour * 3600 + minute * 60 + second) * 1000)
}

fn at(day: i64, hour: i64, minute: i64, second: i64) -> String {
    time::iso_string(at_ms(day, hour, minute, second))
}

fn folder() -> String {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let number = MADE.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ksp-screen-h-{}-{number}", tmp_names::tag()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("a folder");
    dir.to_string_lossy().into_owned()
}

struct World {
    w: Fixture,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        let dir = self.env.get("KSPROXY_STATE_DIR");
        dir.map(std::fs::remove_dir_all);
    }
}

struct Want {
    columns: usize,
    rows: usize,
    colour: bool,
    verbose: bool,
}

impl Default for Want {
    fn default() -> Want {
        Want {
            columns: 110,
            rows: 14,
            colour: false,
            verbose: false,
        }
    }
}

fn world_of(want: Want) -> World {
    let state = folder();
    let env = Env::from([("KSPROXY_STATE_DIR".to_owned(), state.clone())]);
    let setup = Setup {
        columns: want.columns,
        rows: want.rows,
        env: if want.colour {
            Vec::new()
        } else {
            vec![("NO_COLOR", "1")]
        },
        state_dir: Some(state),
        began: at_ms(24, 9, 0, 0),
        verbose: want.verbose,
        ..Setup::default()
    };
    let w = setup.make(vec![chosen("web1", "ssh", "")]);
    World { w, env }
}

fn call_at(ts: &str, extra: Value) -> Value {
    let mut entry = object(json!({"ts": ts, "event": "call", "kind": "ssh", "target": "web1",
        "decision": "allowed", "command": "uptime", "exitCode": 0, "durationMs": 1200}));
    entry.extend(object(extra));
    entry.into()
}

fn old_entries() -> [Value; 2] {
    [
        call_at(&at(22, 18, 40, 12), json!({"callId": "a1b2c3d400000000"})),
        call_at(
            &at(22, 18, 41, 3),
            json!({"kind": "postgres", "target": "db1", "decision": "refused", "short": "not on allowlist",
                "query": "drop table t", "callId": "9f8e7d6c00000000"}),
        ),
    ]
}

const OLD_ROWS: [&str; 2] = [
    "  a1b2c3d4  2026-12-22 18:40:12  ssh   web1        ok          1.2s  uptime",
    "  9f8e7d6c  2026-12-22 18:41:03  pg    db1         DENIED            drop table t  [not on allowlist]",
];

const RUN_ROW: &str = "  00000001  09:15:01  ssh   web1    ok          0.8s  df -h";

// The two earlier rows as `earlier_rows` gives them.
fn old() -> Vec<Earlier> {
    old_entries()
        .into_iter()
        .zip(OLD_ROWS)
        .map(|(entry, row)| Earlier {
            line: row.strip_prefix("  ").expect("the lead").to_owned(),
            entry: object(entry),
            project: None,
        })
        .collect()
}

fn mark(columns: usize) -> String {
    let text = format!(" ── earlier runs above · this run below {}", "─".repeat(columns));
    text.chars().take(columns).collect()
}

fn marked(row: &str) -> String {
    format!(">{}", row.chars().skip(1).collect::<String>())
}

impl World {
    // Writes entries to the log file of a project.
    fn log(&self, entries: &[Value], project: Option<&str>) {
        let env = paths::with_project(&self.env, project);
        std::fs::create_dir_all(paths::log_dir(&env).expect("the logs")).expect("the folder of the logs");
        let text: String = entries.iter().map(|entry| format!("{entry}\n")).collect();
        let file = paths::audit_log_path(&env).expect("the log");
        std::fs::write(file, text).expect("the log file");
    }

    fn register(&self, project: Option<&str>, rule: Option<&'static str>) {
        self.w.core().add_project(Project {
            project: project.map(str::to_owned),
            reconnect: Arc::new(|_, _| Box::pin(async { true })),
            write: Arc::new(|_, _| Box::pin(async { Ok(()) })),
            rule_text: Arc::new(move |_, _, _, _| rule.map(str::to_owned)),
            item: Arc::new(|_| None),
        });
    }

    fn open(&mut self) {
        self.register(None, None);
        self.w.open();
    }

    // A row of this run, as start gives it.
    fn row(&mut self, id: u64, text: &str) {
        let second = (id % 60) as i64;
        let entry = call_at(&at(24, 9, 15, second), json!({"callId": format!("{id:08}00000000")}));
        self.w.info(id, entry);
        self.w.text(Which::Stdout, &format!("{text}\n"), true);
    }

    // The key h, with the earlier rows that `found` gives, when it shows none.
    fn h_with(&mut self, found: impl FnOnce() -> Vec<Earlier>) {
        let shown = lock(&self.w.core().ui).state.shows_history();
        self.w.typed("h");
        if !shown {
            lock(&self.w.core().ui).state.note.clear();
            self.w.core().put_history(found());
            self.w.draw();
        }
    }

    fn h(&mut self) {
        self.h_with(old);
    }

    fn plain(&self) -> Vec<String> {
        self.w
            .lines
            .iter()
            .map(|line| line.replace(REVERSE, "").replace("\u{1b}[0m", ""))
            .collect()
    }

    // The rows of the log, between the rule above it and the divider below it, without the empty ones at the end.
    fn log_rows(&self) -> Vec<String> {
        let lines = self.plain();
        let from = lines.iter().position(|line| is_rule(line));
        let from = from.map_or(0, |at| at + 1);
        let mut out = lines[from..lines.len() - 2].to_vec();
        while out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        out
    }

    fn selected(&self) -> String {
        self.plain()
            .into_iter()
            .find(|line| line.starts_with('>'))
            .unwrap_or_default()
    }

    fn divider(&self) -> String {
        let lines = self.plain();
        lines[lines.len() - 2].clone()
    }

    fn text(&self) -> String {
        self.plain().join("\n")
    }

    fn key(&mut self, keys: &[Key]) {
        self.w.keys(keys);
    }

    fn typed(&mut self, text: &str) {
        self.w.typed(text);
    }

    fn mode_is_none(&self) -> bool {
        lock(&self.w.core().ui).state.mode.is_none()
    }

    fn history(&self) -> bool {
        lock(&self.w.core().ui).state.shows_history()
    }
}

fn two_of(want: Want) -> World {
    let mut w = world_of(want);
    w.open();
    w.row(1, "00000001  09:15:01  ssh   web1    ok          0.8s  df -h");
    w
}

fn two() -> World {
    two_of(Want::default())
}

#[tokio::test]
async fn h_puts_the_earlier_rows_above_and_selects_the_marker() {
    let mut w = two();
    assert_eq!(w.log_rows(), [marked(RUN_ROW)]);
    w.h();
    let expected = [
        OLD_ROWS[0].into(),
        OLD_ROWS[1].into(),
        marked(&mark(110)),
        RUN_ROW.into(),
    ];
    assert_eq!(w.log_rows(), expected as [String; 4]);
    assert!(w.divider().ends_with(" paused, 0 new lines"));
}

#[tokio::test]
async fn h_again_takes_them_away_and_the_screen_is_as_before() {
    let mut w = two();
    let before = w.w.lines.clone();
    w.h();
    w.h();
    assert_eq!(w.w.lines, before);
}

#[tokio::test]
async fn h_again_from_an_earlier_row_gives_back_the_paused_row() {
    let mut w = two();
    w.row(2, "00000002  09:16:01  ssh   web1    ok          0.8s  ls");
    w.key(&[Key::Up]);
    let before = w.w.lines.clone();
    w.h();
    w.key(&[Key::Up]);
    w.h();
    assert_eq!(w.w.lines, before);
}

#[tokio::test]
async fn h_again_from_a_row_of_this_run_keeps_that_row() {
    let mut w = two();
    w.row(2, "00000002  09:16:01  ssh   web1    ok          0.8s  ls");
    w.h();
    w.key(&[Key::Down]);
    w.h();
    assert!(w.selected().contains("09:15:01"));
}

#[tokio::test]
async fn the_walk_up_from_the_marker() {
    let mut w = two();
    w.h();
    w.key(&[Key::Up]);
    assert!(w.selected().contains("9f8e7d6c"));
    w.key(&[Key::PageUp]);
    assert!(w.selected().contains("a1b2c3d4"));
    w.key(&[Key::End]);
    assert!(w.selected().contains("09:15:01"));
    assert!(w.divider().ends_with(" following"));
    w.key(&[Key::Home]);
    assert!(w.selected().contains("a1b2c3d4"));
}

// Earlier rows `old N`.
fn numbered_old(count: usize) -> Vec<Earlier> {
    (0..count)
        .map(|i| {
            let id = format!("{i:016x}");
            let entry = call_at(&at(22, 10, 0, 0), json!({"command": format!("old {i}"), "callId": id}));
            Earlier {
                line: format!("2026-12-22 10:00:00  ssh   web1    ok  old {i}"),
                entry: object(entry),
                project: None,
            }
        })
        .collect()
}

// A log longer than the window: earlier rows and rows of this run, in a window of `rows` rows.
fn long(rows: usize, run: u64) -> World {
    let mut w = world_of(Want {
        rows,
        ..Want::default()
    });
    w.open();
    for i in 1..=run {
        w.row(i, &format!("{i:08}  09:15:00  ssh   web1    ok  run {i}"));
    }
    w
}

#[tokio::test]
async fn the_marker_is_in_the_middle_of_the_window() {
    let mut w = long(12, 20);
    w.h_with(|| numbered_old(20));
    let rows = w.log_rows();
    let at = rows
        .iter()
        .position(|line| line.starts_with(">──"))
        .expect("the marker");
    // Both logs are longer than the window, so every row of it is filled: the marker has half of them above it.
    assert_eq!(at, rows.len() / 2, "{rows:?}");
    assert!(rows[at - 1].contains("old 19"));
    assert!(rows[at + 1].contains("run 1"));
}

#[tokio::test]
async fn h_twice_gives_the_same_screen_in_a_long_log() {
    let ups = vec![Key::Up; 25];
    for between in [Vec::new(), vec![Key::PageUp], ups] {
        let mut w = long(27, 200);
        w.key(&vec![Key::Up; 30]);
        w.key(&[const { Key::Down }; 5]);
        let before = w.w.lines.clone();
        w.h_with(|| numbered_old(300));
        w.key(&between);
        w.h_with(Vec::new);
        assert_eq!(w.w.lines, before, "{between:?}");
    }
}

#[tokio::test]
async fn h_again_with_a_row_of_this_run_selected_keeps_the_window_on_it() {
    for search in [None, Some("run"), Some("o")] {
        let mut w = long(27, 200);
        if let Some(text) = search {
            w.typed(&format!("/{text}"));
            w.key(&[Key::Enter]);
        }
        w.h_with(|| numbered_old(300));
        w.key(&[const { Key::Down }; 60]);
        w.key(&[const { Key::Up }; 8]);
        let selected = w.selected();
        let row = w.plain().iter().position(|line| *line == selected);
        w.h_with(Vec::new);
        assert_eq!(w.selected(), selected, "{search:?}");
        assert_eq!(w.plain().iter().position(|line| *line == selected), row, "{search:?}");
    }
}

#[tokio::test]
async fn new_rows_arrive_below_and_f_follows() {
    let mut w = two();
    w.h();
    w.row(2, "00000002  09:16:01  ssh   web1    ok          0.8s  ls");
    assert!(w.divider().ends_with(" paused, 1 new line"));
    assert!(w.log_rows().last().is_some_and(|line| line.contains("ls")));
    w.typed("f");
    assert!(w.selected().contains("ls"));
    w.row(3, "00000003  09:16:02  ssh   web1    ok          0.8s  id");
    assert!(w.selected().contains("id"));
    assert!(w.log_rows()[0].contains("a1b2c3d4"));
}

#[tokio::test]
async fn h_keeps_following_when_the_user_went_back_to_following() {
    let mut w = two();
    w.row(2, "00000002  09:16:01  ssh   web1    ok          0.8s  ls");
    w.key(&[Key::Up]);
    w.h();
    w.typed("f");
    w.h();
    assert!(w.selected().contains("ls"));
    assert!(w.divider().ends_with(" following"));
}

#[tokio::test]
async fn h_back_to_following_counts_no_old_new_lines() {
    let mut w = two();
    w.h();
    w.row(2, "00000002  09:16:01  ssh   web1    ok          0.8s  ls");
    assert!(w.divider().ends_with(" paused, 1 new line"));
    w.h();
    w.key(&[Key::Up]);
    assert!(w.divider().ends_with(" paused, 0 new lines"), "{}", w.divider());
}

#[tokio::test]
async fn the_earlier_rows_drop_no_row_of_this_run() {
    let mut w = two();
    for i in 2..=crate::state::KEPT_ROWS as u64 {
        lock(&w.w.core().ui).state.add_row(Row {
            id: i,
            text: format!("  run {i}"),
            ..Row::default()
        });
    }
    w.h();
    let mut ui = lock(&w.w.core().ui);
    ui.state.add_row(Row {
        id: crate::state::KEPT_ROWS as u64 + 1,
        text: "  one more".into(),
        ..Row::default()
    });
    assert_eq!(ui.state.rows.len(), crate::state::KEPT_ROWS);
    assert_eq!(ui.state.visible().len(), crate::state::KEPT_ROWS + 1 + 2);
    assert_eq!(ui.state.row_at(2).map(|row| row.id), Some(MARKER_ID));
}

#[tokio::test]
async fn v_opens_the_box_of_an_earlier_row_with_the_date_in_its_title() {
    let mut w = two_of(Want {
        rows: 16,
        ..Want::default()
    });
    w.h();
    w.key(&[Key::Up, Key::Sign('v')]);
    let text = w.text();
    assert!(text.contains("9f8e7d6c  2026-12-22 18:41:03  pg  db1"), "{text}");
    assert!(text.contains("status: DENIED"));
    assert!(text.contains("command: drop table t"));
    w.key(&[Key::Esc]);
    assert!(w.mode_is_none());
}

#[tokio::test]
async fn v_on_the_marker_opens_nothing() {
    let mut w = two();
    w.h();
    w.typed("v");
    assert!(w.mode_is_none());
}

#[tokio::test]
async fn a_search_looks_through_the_earlier_rows_and_does_not_count_the_marker() {
    let mut w = two();
    w.h();
    w.typed("/run");
    w.key(&[Key::Enter]);
    assert_eq!(w.log_rows(), [marked(&mark(110))]);
    assert!(
        w.divider().ends_with(" search \"run\": 0 of 3 lines"),
        "{}",
        w.divider()
    );
    w.key(&[Key::Esc]);
    w.typed("/up");
    w.key(&[Key::Enter]);
    let tails: Vec<String> = w.log_rows().iter().map(|line| line.chars().skip(1).collect()).collect();
    let tail = |line: &str| line.chars().skip(1).collect::<String>();
    assert_eq!(tails, [tail(OLD_ROWS[0]), tail(&mark(110))]);
    assert!(w.divider().ends_with(" search \"up\": 1 of 3 lines"));
}

#[tokio::test]
async fn hash_goes_to_the_id_of_an_earlier_row_and_passes_the_marker() {
    let mut w = two();
    w.h();
    w.typed("/#a1");
    w.key(&[Key::Enter]);
    assert!(w.selected().contains("a1b2c3d4"));
    let mut other = two();
    other.h();
    other.typed("/#ff");
    other.key(&[Key::Enter]);
    assert_eq!(other.w.bottom(), " no row with an id that starts with ff");
    assert!(other.selected().starts_with(">──"));
}

#[tokio::test]
async fn h_does_nothing_while_the_box_of_a_is_open_and_a_search_takes_it_as_a_letter() {
    let mut w = two();
    w.typed("ah");
    assert!(!w.history());
    assert!(w.text().contains("Connect an agent"));
    w.key(&[Key::Esc, Key::Sign('v'), Key::Sign('h')]);
    assert!(!w.history());
    w.key(&[Key::Esc]);
    w.typed("/h");
    assert_eq!(w.w.bottom(), " / h▌");
    assert!(!w.history());
}

#[tokio::test]
async fn h_from_the_table_moves_the_focus_to_the_log() {
    let mut w = two();
    w.key(&[Key::Tab]);
    w.h();
    assert_eq!(lock(&w.w.core().ui).state.focus, Focus::Log);
    assert!(w.selected().starts_with(">──"));
}

#[tokio::test]
async fn h_with_nothing_to_show_says_so_and_changes_nothing_else() {
    for make in [0, 1, 2, 3] {
        let mut w = world_of(Want::default());
        match make {
            1 => w.log(&[], None),
            2 => {
                let file = paths::audit_log_path(&w.env).expect("the log");
                std::fs::create_dir_all(file).expect("a folder in the place of the log");
            }
            3 => w.log(&[json!("not json"), call_at(&at(24, 9, 5, 0), json!({}))], None),
            _ => {}
        }
        w.open();
        w.row(1, "00000001  09:15:01  ssh   web1    ok          0.8s  df -h");
        let before = w.w.lines[..w.w.lines.len() - 1].to_vec();
        w.typed("h");
        assert_eq!(w.w.bottom(), " no earlier rows in the log", "{make}");
        assert_eq!(w.w.lines[..w.w.lines.len() - 1], before, "{make}");
        w.key(&[Key::Down]);
        assert!(w.w.bottom().contains("? more"));
    }
}

#[tokio::test]
async fn a_project_that_registers_again_keeps_its_place() {
    let w = world_of(Want::default());
    for project in [None, Some("shop"), None] {
        w.register(project, None);
    }
    let ui = lock(&w.w.core().ui);
    let projects: Vec<Option<&str>> = ui.projects.iter().map(|one| one.project.as_deref()).collect();
    assert_eq!(projects, [None, Some("shop")]);
}

#[tokio::test]
async fn h_twice_with_no_draw_between_gives_the_same_screen() {
    let mut w = long(27, 200);
    w.key(&vec![Key::Up; 30]);
    w.key(&[const { Key::Down }; 5]);
    let before = w.w.lines.clone();
    w.w.core().on_key(Key::Sign('h'));
    w.w.core().put_history(numbered_old(300));
    w.typed("h");
    assert_eq!(w.w.lines, before);
}

#[tokio::test]
async fn after_h_the_window_moves_only_as_the_selection_needs() {
    let mut w = long(27, 200);
    w.h_with(|| numbered_old(300));
    let mark = |w: &World| w.plain().iter().position(|line| line.contains("earlier runs above"));
    let at = mark(&w);
    w.key(&[Key::Up, Key::Up]);
    assert_eq!(mark(&w), at);
}

#[tokio::test]
async fn search_and_the_box_see_a_command_past_the_width_of_the_window() {
    let mut w = world_of(Want::default());
    w.open();
    let command = format!("echo {} tailword", "x".repeat(400));
    w.h_with(|| {
        vec![Earlier {
            line: format!("2026-12-22 10:00:00  ssh   web1    ok  {command}"),
            entry: object(call_at(&at(22, 10, 0, 0), json!({"command": command.clone()}))),
            project: None,
        }]
    });
    w.typed("/tailword");
    w.key(&[Key::Enter]);
    assert!(
        w.divider().ends_with(" search \"tailword\": 1 of 1 lines"),
        "{}",
        w.divider()
    );
    w.key(&[Key::Up, Key::Sign('v')]);
    assert!(w.text().contains("tailword"));
}

// The cases below read log files.

#[tokio::test]
async fn from_the_log_h_shows_the_rows_of_the_log_file() {
    let mut w = two();
    let mut entries = old_entries().to_vec();
    entries.push(call_at(&at(24, 9, 0, 0), json!({"command": "this run"})));
    entries.push(call_at(&at(24, 9, 5, 0), json!({"command": "this run"})));
    entries.push(call_at("no date", json!({"command": "no date"})));
    w.log(&entries, None);
    w.typed("h");
    let expected = [
        OLD_ROWS[0].into(),
        OLD_ROWS[1].into(),
        marked(&mark(110)),
        RUN_ROW.into(),
    ];
    assert_eq!(w.log_rows(), expected as [String; 4]);
}

#[tokio::test]
async fn from_the_log_the_rows_of_several_projects_are_merged_by_time() {
    let mut w = world_of(Want {
        columns: 120,
        ..Want::default()
    });
    w.log(
        &[
            call_at(&at(22, 10, 0, 0), json!({"command": "a"})),
            call_at(&at(22, 12, 0, 0), json!({"command": "c"})),
        ],
        None,
    );
    w.log(&[call_at(&at(22, 11, 0, 0), json!({"command": "b"}))], Some("shop"));
    w.log(
        &[call_at(&at(22, 9, 0, 0), json!({"command": "not run here"}))],
        Some("other"),
    );
    w.register(Some("shop"), None);
    w.open();
    w.typed("h");
    let rows = w.log_rows();
    let commands: Vec<&str> = rows
        .iter()
        .filter_map(|row| {
            ksp_base::js::split_space(row)
                .into_iter()
                .rfind(|word| !word.is_empty())
        })
        .collect();
    assert_eq!(commands.get(..3), Some(["a", "b", "c"].as_slice()), "{rows:?}");
}

#[tokio::test]
async fn from_the_log_an_earlier_row_has_its_status_in_colour() {
    let mut w = world_of(Want {
        colour: true,
        ..Want::default()
    });
    w.log(&old_entries(), None);
    w.open();
    w.typed("h");
    assert!(w.w.lines.iter().any(|line| line.contains("\u{1b}[32mok\u{1b}[0m")));
    assert!(w.w.lines.iter().any(|line| line.contains("\u{1b}[31mDENIED\u{1b}[0m")));
}

#[tokio::test]
async fn from_the_log_an_earlier_opening_row_never_says_where_the_target_leads() {
    let mut w = world_of(Want::default());
    w.log(
        &[
            json!({"ts": at(22, 10, 0, 0), "event": "target_opening", "kind": "ssh", "target": "web1",
            "message": "deploy@192.0.2.7:22"}),
        ],
        None,
    );
    w.open();
    w.typed("h");
    w.key(&[Key::Up]);
    assert!(w.selected().ends_with("web1        OPENING"), "{}", w.selected());
    w.typed("v");
    assert!(!w.text().contains("192.0.2.7"), "{}", w.text());
}

#[tokio::test]
async fn from_the_log_the_rule_of_a_call_shows_with_its_text() {
    let mut w = world_of(Want::default());
    w.log(&[call_at(&at(22, 10, 0, 1), json!({"ruleAt": "allow[0]"}))], None);
    w.open();
    w.register(None, Some("uptime *"));
    w.typed("h");
    w.key(&[Key::Up, Key::Sign('v')]);
    assert!(w.text().contains("rule: allow[0] uptime *"), "{}", w.text());
}

#[tokio::test]
async fn a_search_marks_no_text_in_the_marker_line() {
    let mut w = two();
    w.h();
    w.typed("/run");
    // With the table selected, the marker line is not the selected one.
    w.key(&[Key::Enter, Key::Tab]);
    let line = w.w.lines.iter().find(|line| line.contains("earlier runs above"));
    assert_eq!(line, Some(&mark(110)));
}

#[tokio::test]
async fn from_the_log_v_keeps_the_text_of_an_earlier_line() {
    let mut w = world_of(Want {
        columns: 140,
        verbose: true,
        ..Want::default()
    });
    w.log(&[call_at(&at(22, 10, 0, 1), json!({"ruleAt": "allow[0]"}))], None);
    w.open();
    w.register(None, Some("uptime *"));
    w.typed("h");
    w.key(&[Key::Up]);
    assert!(w.selected().ends_with("(rule: allow[0] uptime *)"), "{}", w.selected());
}

#[tokio::test]
async fn from_the_log_the_box_of_an_earlier_row_asks_the_rules_of_its_project() {
    let mut w = world_of(Want::default());
    w.log(
        &[call_at(&at(22, 10, 0, 0), json!({"ruleAt": "allow[0]"}))],
        Some("shop"),
    );
    w.open();
    w.register(None, Some("of the default"));
    w.register(Some("shop"), Some("of the shop"));
    w.typed("h");
    w.key(&[Key::Up, Key::Sign('v')]);
    assert!(w.text().contains("rule: allow[0] of the shop"), "{}", w.text());
}

// What stands after the counts of up and down of the line under the list.
fn after_counts(line: &str) -> Option<&str> {
    let (up, rest) = line.strip_prefix(' ')?.split_once(" up · ")?;
    let (down, rest) = rest.split_once(" down ")?;
    let number = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    (number(up) && number(down)).then_some(rest)
}

// The line under the list, with or without its counts.
fn is_rule(line: &str) -> bool {
    let rule = after_counts(line).unwrap_or(line);
    !rule.is_empty() && rule.chars().all(|c| c == '─')
}
