use super::*;
use ksp_base::answers;
use serde_json::{Value, json};

fn chosen(name: &str, project: Option<&str>, kind: &str, description: &str) -> ChosenName {
    ChosenName {
        project: project.map(str::to_owned),
        target: name.to_owned(),
        kind: kind.to_owned(),
        description: Some(description.to_owned()),
    }
}

fn target(name: &str) -> ChosenName {
    chosen(name, None, "ssh", "")
}

fn row(id: u64, text: &str) -> Row {
    Row {
        id,
        text: format!(" {text}"),
        ..Row::default()
    }
}

fn with_targets(names: &[&str]) -> State {
    let mut s = State::new("default", false);
    s.set_targets(&names.iter().map(|name| target(name)).collect::<Vec<_>>());
    s
}

fn empty() -> State {
    State::new("default", false)
}

fn by_name<'a>(s: &'a State, name: &str) -> &'a Target {
    s.targets.iter().find(|one| one.name == name).expect("the target")
}

fn entry(value: Value) -> Object {
    value.as_object().expect("an object").clone()
}

fn apply(s: &mut State, value: Value, project: Option<&str>) {
    s.apply_entry(&entry(value), project);
}

fn ids(s: &State) -> Vec<u64> {
    s.visible().iter().map(|&at| s.rows[at].id).collect()
}

fn selected(s: &State) -> Option<u64> {
    s.selected_row().map(|row| row.id)
}

#[test]
fn summary_of_answers_as_node() {
    answers::check("start-screen.state", "summaryOf", |args| {
        let targets: Vec<Target> = args[0]
            .as_array()
            .ok_or("no list")?
            .iter()
            .map(|one| Target {
                status: one["status"].as_str().map(|status| match status {
                    "UP" => "UP",
                    "DOWN" => "DOWN",
                    "SKIPPED" => "SKIPPED",
                    "WARN" => "WARN",
                    _ => OPENING,
                }),
                ..Target::default()
            })
            .collect();
        Ok(summary_of(&targets).into())
    });
}

#[test]
fn a_new_state_is_empty_and_follows_the_log() {
    let s = State::new("acme", false);
    assert_eq!(s.label, "acme");
    assert!(s.targets.is_empty() && s.rows.is_empty());
    assert_eq!(s.focus, Focus::Log);
    assert!(s.follow && s.sel.is_none() && s.mode.is_none() && s.note.is_empty());
    assert_eq!(s.divider_text(), "following");
    assert_eq!(KEPT_ROWS, 5000);
}

#[test]
fn set_targets_keeps_each_target_once_and_cleans_its_texts() {
    let mut s = empty();
    s.set_targets(&[
        target("web1"),
        target("web1"),
        chosen("web1", Some("acme"), "ssh", ""),
        chosen("db1", None, "postgres", "shop db"),
    ]);
    let seen: Vec<_> = s
        .targets
        .iter()
        .map(|one| (one.project.as_deref(), &*one.name, &*one.kind, &*one.description))
        .collect();
    assert_eq!(
        seen,
        [
            (None, "web1", "ssh", ""),
            (Some("acme"), "web1", "ssh", ""),
            (None, "db1", "postgres", "shop db")
        ]
    );
    assert_eq!(by_name(&s, "db1").status, None);
    s.set_targets(&[chosen("x\u{1b}[2Jy", None, "ssh", "a\rb")]);
    let cleaned = s.targets.last().expect("one");
    assert_eq!((&*cleaned.name, &*cleaned.description), ("x\\u001b[2Jy", "a\\u000db"));
    s.set_targets(&[ChosenName {
        project: None,
        target: "bastion1".into(),
        kind: String::new(),
        description: None,
    }]);
    assert_eq!(
        s.targets.last().map(|one| (&*one.kind, &*one.description)),
        Some(("", ""))
    );
}

#[test]
fn an_entry_sets_the_status_and_the_texts() {
    let mut s = with_targets(&["web1"]);
    apply(&mut s, json!({"event": "target_opening", "target": "web1"}), None);
    assert_eq!(by_name(&s, "web1").status, Some("OPENING"));
    apply(
        &mut s,
        json!({"event": "target_up", "target": "web1", "count": "3 allowed"}),
        None,
    );
    let web1 = by_name(&s, "web1");
    assert_eq!((web1.status, &*web1.count, &*web1.text), (Some("UP"), "3 allowed", ""));
    apply(
        &mut s,
        json!({"event": "target_down", "target": "web1", "message": "connection lost"}),
        None,
    );
    let web1 = by_name(&s, "web1");
    assert_eq!(
        (web1.status, &*web1.reason, &*web1.text),
        (Some("DOWN"), "connection lost", "")
    );
    apply(&mut s, json!({"event": "target_reconnect", "target": "web1"}), None);
    let web1 = by_name(&s, "web1");
    assert_eq!(
        (web1.status, &*web1.text, &*web1.reason),
        (Some("OPENING"), "", "connection lost")
    );
    // up without a count keeps the count, and clears the reason
    apply(&mut s, json!({"event": "target_recovered", "target": "web1"}), None);
    let web1 = by_name(&s, "web1");
    assert_eq!(
        (web1.status, &*web1.count, &*web1.reason),
        (Some("UP"), "3 allowed", "")
    );
    apply(
        &mut s,
        json!({"event": "target_skipped", "target": "web1", "message": "no key"}),
        None,
    );
    let web1 = by_name(&s, "web1");
    assert_eq!(
        (web1.status, &*web1.text, &*web1.reason),
        (Some("SKIPPED"), "no key", "no key")
    );
}

#[test]
fn warn_and_review_stand_only_for_a_target_with_no_word_beyond_opening() {
    let mut s = with_targets(&["web1", "db1", "bastion1"]);
    apply(
        &mut s,
        json!({"event": "target_warn", "target": "web1", "message": "slow key"}),
        None,
    );
    assert_eq!(
        (by_name(&s, "web1").status, &*by_name(&s, "web1").text),
        (Some("WARN"), "slow key")
    );
    apply(&mut s, json!({"event": "target_opening", "target": "db1"}), None);
    apply(
        &mut s,
        json!({"event": "target_review", "target": "db1", "message": "review on"}),
        None,
    );
    assert_eq!(
        (by_name(&s, "db1").status, &*by_name(&s, "db1").text),
        (Some("OPENING"), "review on")
    );
    apply(&mut s, json!({"event": "target_up", "target": "bastion1"}), None);
    apply(
        &mut s,
        json!({"event": "target_warn", "target": "bastion1", "message": "late"}),
        None,
    );
    apply(
        &mut s,
        json!({"event": "target_review", "target": "bastion1", "message": "late"}),
        None,
    );
    assert_eq!(
        (by_name(&s, "bastion1").status, &*by_name(&s, "bastion1").text),
        (Some("UP"), "")
    );
}

#[test]
fn an_unknown_target_of_a_status_line_is_added() {
    let mut s = empty();
    for value in [
        json!({"event": "call", "target": "web1"}),
        json!({"event": "target_wat", "target": "web1"}),
        json!({"event": "target_up", "target": 7}),
        json!({"target": "web1"}),
        json!({"event": "session_start"}),
    ] {
        apply(&mut s, value, None);
    }
    assert!(s.targets.is_empty());
    apply(
        &mut s,
        json!({"event": "target_up", "target": "web1", "kind": "ssh"}),
        Some("acme"),
    );
    apply(&mut s, json!({"event": "target_warn", "target": "db1"}), None);
    apply(
        &mut s,
        json!({"event": "target_review", "target": "bastion1", "message": "x\u{1b}]0;t\u{7}"}),
        None,
    );
    let seen: Vec<_> = s
        .targets
        .iter()
        .map(|one| (one.project.as_deref(), &*one.name, &*one.kind, one.status))
        .collect();
    assert_eq!(
        seen,
        [
            (Some("acme"), "web1", "ssh", Some("UP")),
            (None, "db1", "", Some("WARN")),
            (None, "bastion1", "", None)
        ]
    );
    assert_eq!(by_name(&s, "bastion1").text, "x\\u001b]0;t\\u0007");
    apply(&mut s, json!({"event": "call", "target": "web1"}), Some("acme"));
    assert_eq!(s.targets[0].status, Some("UP"));
}

#[test]
fn the_header_counts() {
    let of = |statuses: &[Option<&'static str>]| {
        let targets: Vec<Target> = statuses
            .iter()
            .map(|&status| Target {
                status,
                ..Target::default()
            })
            .collect();
        summary_of(&targets)
    };
    assert_eq!(of(&[]), "0 targets");
    assert_eq!(of(&[None]), "1 target");
    let list = [
        Some("UP"),
        Some("UP"),
        Some("UP"),
        Some("DOWN"),
        Some("SKIPPED"),
        Some("WARN"),
        Some("OPENING"),
        None,
    ];
    assert_eq!(
        of(&list),
        "8 targets: 3 up, 1 down, 1 skipped, 1 with a warning, 1 opening"
    );
    assert_eq!(of(&[Some("UP"), Some("DOWN")]), "2 targets: 1 up, 1 down");
}

#[test]
fn rows_are_kept_cleaned_in_order_and_changed_in_place() {
    let mut s = empty();
    s.add_row(row(1, "one"));
    s.add_row(row(2, "two\nlines\u{1b}[2J"));
    let texts: Vec<_> = s.rows.iter().map(|row| row.text.clone()).collect();
    assert_eq!(texts, [" one", " two lines\\u001b[2J"]);
    s.add_row(Row {
        entry: Some(entry(json!({"event": "call"}))),
        ..row(1, "one: finished")
    });
    assert_eq!(s.rows.len(), 2);
    assert_eq!(s.rows[0].text, " one: finished");
    assert_eq!(s.rows[0].entry, Some(entry(json!({"event": "call"}))));
    assert_eq!(s.row_of(2).map(|row| &*row.text), Some(" two lines\\u001b[2J"));
    assert!(s.row_of(99).is_none());
}

#[test]
fn only_the_last_rows_are_kept() {
    let mut s = empty();
    let kept = KEPT_ROWS as u64;
    for id in 1..=kept + 3 {
        s.add_row(row(id, &format!("line {id}")));
    }
    assert_eq!(s.rows.len(), KEPT_ROWS);
    assert_eq!(s.rows.front().map(|row| row.id), Some(4));
    assert_eq!(s.rows.back().map(|row| row.id), Some(kept + 3));
}

#[test]
fn fresh_lines_are_counted_while_paused() {
    let mut s = empty();
    s.add_row(row(1, "uptime web1"));
    assert_eq!(s.fresh, 0);
    s.move_log(-1);
    assert!(!s.follow);
    s.add_row(row(2, "df -h web1"));
    s.add_row(row(3, "uptime db1"));
    assert_eq!(s.fresh, 2);
    assert_eq!(s.divider_text(), "paused, 2 new lines");
    s.search = "UPTIME".into();
    s.add_row(row(4, "df -h db1"));
    assert_eq!(s.fresh, 2);
    s.add_row(row(5, "Uptime bastion1"));
    assert_eq!(s.fresh, 3);
    s.set_follow(true);
    assert_eq!(s.fresh, 0);
}

#[test]
fn follow_on_goes_to_the_newest_row_and_off_keeps_it() {
    let mut s = empty();
    s.set_follow(false);
    assert_eq!(s.sel, None);
    assert_eq!(s.divider_text(), "paused, 0 new lines");
    s.add_row(row(1, "a"));
    s.add_row(row(2, "b"));
    assert_eq!(s.divider_text(), "paused, 2 new lines");
    s.set_follow(true);
    assert_eq!(s.divider_text(), "following");
    s.set_follow(false);
    assert_eq!(s.sel, Some(2));
    assert_eq!(s.divider_text(), "paused, 0 new lines");
    s.add_row(row(3, "c"));
    assert_eq!(s.divider_text(), "paused, 1 new line");
    s.set_follow(false);
    assert_eq!(s.sel, Some(2));
    s.set_follow(true);
    assert!(s.sel.is_none() && s.follow);
    assert_eq!(selected(&s), Some(3));
}

#[test]
fn moves_in_the_log() {
    let mut s = empty();
    s.move_log(1);
    assert_eq!(s.sel, None);
    for id in 1..=3 {
        s.add_row(row(id, &format!("row {id}")));
    }
    assert_eq!(selected(&s), Some(3));
    s.move_log(-1);
    assert!(!s.follow);
    assert_eq!(s.sel, Some(2));
    s.move_log(-10);
    assert_eq!(s.sel, Some(1));
    s.move_log(1);
    assert_eq!(s.sel, Some(2));
    s.move_log(5);
    assert_eq!(s.sel, Some(3));
    assert!(!s.follow);
    s.set_follow(true);
    s.move_log(1);
    assert!(s.sel.is_none() && s.follow);
    // The key home.
    s.move_log(i64::MIN);
    assert_eq!(s.sel, Some(1));
}

#[test]
fn a_selected_id_that_is_gone_selects_the_last_row() {
    let mut s = empty();
    assert_eq!(selected(&s), None);
    for (id, text) in [(1, "web1 uptime"), (2, "db1 df"), (3, "web1 df")] {
        s.add_row(row(id, text));
    }
    s.sel = Some(99);
    assert_eq!(selected(&s), Some(3));
    s.sel = None;
    s.search = "WEB1".into();
    assert_eq!(ids(&s), [1, 3]);
    s.move_log(-1);
    assert_eq!(s.sel, Some(1));
}

#[test]
fn a_search_is_in_any_case_over_the_whole_row() {
    let mut s = empty();
    s.add_row(row(1, "ssh web1 uptime"));
    s.add_row(row(2, "ssh DB1 DF"));
    s.add_row(row(3, "kubectl get pods"));
    assert_eq!(ids(&s).len(), 3);
    for (text, expected) in [
        ("db1", vec![2]),
        ("SSH", vec![1, 2]),
        ("get PODS", vec![3]),
        ("nothing", vec![]),
    ] {
        s.search = text.into();
        assert_eq!(ids(&s), expected, "{text}");
    }
    s.search = "ssh".into();
    assert_eq!(s.divider_text(), "search \"ssh\": 2 of 3 lines");
    s.follow = false;
    assert_eq!(s.divider_text(), "search \"ssh\": 2 of 3 lines");
}

fn call(id: u64, call_id: &str) -> Row {
    Row {
        entry: Some(entry(json!({"event": "call", "callId": call_id}))),
        ..row(id, &format!("call {id}"))
    }
}

#[test]
fn select_id_start_takes_the_newest_shown_row() {
    let mut s = empty();
    s.add_row(call(1, "3f9a1c0b00000001"));
    s.add_row(call(2, "3f9a1c0b00000002"));
    s.add_row(call(3, "8e21d0f400000003"));
    s.add_row(row(4, "a row that is no call"));
    s.add_row(Row {
        entry: Some(entry(json!({"event": "call"}))),
        ..row(5, "an old entry")
    });
    assert!(s.select_id_start("3f9a"));
    assert_eq!(s.sel, Some(2));
    assert!(!s.follow);
    assert!(s.select_id_start("8e"));
    assert_eq!(s.sel, Some(3));
    assert!(s.select_id_start("3f9a1c0b"));
    assert_eq!(s.sel, Some(2));
    assert!(!s.select_id_start("9"));
    assert!(!s.select_id_start("3f9a1c0b00000001"));
    s.search = "call 3".into();
    assert!(!s.select_id_start("3f9a"));
    assert!(s.select_id_start("8e21"));
}

#[test]
fn the_window_follows_the_end_or_keeps_the_selection_in_view() {
    let mut s = empty();
    for id in 1..=10 {
        s.add_row(row(id, &format!("row {id}")));
    }
    let win = |s: &mut State, height| {
        let (_, top, at) = s.window_for(height);
        (top, at)
    };
    assert_eq!(s.window_for(4).0.len(), 10);
    assert_eq!(win(&mut s, 4), (6, Some(9)));
    assert_eq!(win(&mut s, 20).0, 0);
    s.follow = false;
    for (sel, top, at) in [(9, 5, 8), (2, 1, 1), (3, 1, 2), (6, 2, 5), (7, 3, 6)] {
        s.sel = Some(sel);
        assert_eq!(win(&mut s, 4), (top, Some(at)), "{sel}");
    }
    assert_eq!(win(&mut s, 50).0, 0);
    s.sel = None;
    assert_eq!(win(&mut s, 4).0, 6);
    // Paused with a selection and no row left to show.
    s.sel = Some(1);
    s.search = "nothing".into();
    assert_eq!(s.window_for(4), (vec![], 0, None));
}

#[test]
fn moves_in_the_table_and_the_focus() {
    let mut s = with_targets(&["web1", "db1", "bastion1"]);
    let name = |s: &State| s.selected_target().map(|one| one.name.clone()).unwrap_or_default();
    assert_eq!(name(&s), "web1");
    s.move_table(1);
    s.move_table(5);
    assert_eq!(name(&s), "bastion1");
    s.move_table(-9);
    assert_eq!(s.table_sel, 0);
    assert_eq!(s.focus, Focus::Log);
    s.focus_next();
    assert_eq!(s.focus, Focus::Table);
    s.focus_next();
    assert_eq!(s.focus, Focus::Log);
    s.focus_next();
    s.toggle_table();
    assert!(s.hide_table);
    assert_eq!(s.focus, Focus::Log);
    s.focus_next();
    assert_eq!(s.focus, Focus::Log);
    s.toggle_table();
    assert!(!s.hide_table);
    s.focus_next();
    assert_eq!(s.focus, Focus::Table);
    let mut none = empty();
    none.move_table(1);
    assert_eq!(none.table_sel, 0);
    assert!(none.selected_target().is_none());
}

#[test]
fn the_bottom_line_of_each_mode() {
    assert_eq!(Mode::Search { bottom: "a".into() }.bottom(), Some("a"));
    assert_eq!(
        Mode::Id {
            text: "1".into(),
            bottom: "b".into()
        }
        .bottom(),
        Some("b")
    );
    assert_eq!(
        Mode::Confirm {
            bottom: "c".into(),
            yes: Confirm::Quit
        }
        .bottom(),
        Some("c")
    );
    assert_eq!(
        Mode::Prompt {
            bottom: "d".into(),
            number: 1
        }
        .bottom(),
        Some("d")
    );
    assert_eq!(
        Mode::Box {
            of: BoxOf::Row(1),
            scroll: 0,
            keys: None
        }
        .bottom(),
        None
    );
    assert_eq!(Mode::Page.bottom(), None);
}
