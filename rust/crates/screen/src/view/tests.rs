use super::*;
use crate::state::{Focus, Mode, Row};
use ksp_base::answers;
use ksp_start::table::ChosenName;
use serde_json::{Value, json};

// The logo of a kind before its letters in the list of targets: ksproxy's own icon, one cell, then one blank cell.
const LOGOS: [(&str, &str); 17] = [
    ("ssh", "\u{100000}"),
    ("kube", "\u{100001}"),
    ("loc", "\u{100002}"),
    ("http", "\u{100003}"),
    ("es", "\u{100004}"),
    ("mq", "\u{100005}"),
    ("pg", "\u{100006}"),
    ("my", "\u{100007}"),
    ("sqlt", "\u{100008}"),
    ("ora", "\u{100009}"),
    ("cass", "\u{10000A}"),
    ("ms", "\u{10000B}"),
    ("rds", "\u{10000C}"),
    ("mgo", "\u{10000D}"),
    ("kfk", "\u{10000E}"),
    ("mcp", "\u{10000F}"),
    ("fwd", "\u{100010}"),
];
const SSH: &str = "\u{100000}";

fn logo_of(label: &str) -> &'static str {
    LOGOS
        .iter()
        .find(|(kind, _)| *kind == label)
        .map_or("", |&(_, glyph)| glyph)
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn lines_of(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|lines| lines.iter().map(text_of).collect())
        .unwrap_or_default()
}

fn size_of(value: &Value) -> Size {
    let number = |key: &str| value[key].as_u64().unwrap_or(0) as usize;
    Size {
        columns: number("columns"),
        rows: number("rows"),
    }
}

fn target_of(value: &Value) -> Target {
    let status = ["UP", "DOWN", "SKIPPED", "WARN", "OPENING"]
        .into_iter()
        .find(|status| value["status"] == *status);
    Target {
        name: text_of(&value["name"]),
        kind: text_of(&value["kind"]),
        description: text_of(&value["description"]),
        status,
        text: text_of(&value["text"]),
        count: text_of(&value["count"]),
        ..Target::default()
    }
}

#[test]
fn places_in_answers_as_node() {
    answers::check("start-screen.view", "placesIn", |args| {
        Ok((places_in(args[0].as_str().ok_or("no text")?) as u64).into())
    });
}

#[test]
fn fit_answers_as_node() {
    answers::check("start-screen.view", "fit", |args| {
        Ok(fit(args[0].as_str().ok_or("no text")?, args[1].as_i64().ok_or("no max")?).into())
    });
}

#[test]
fn table_lines_answers_as_node() {
    answers::check("start-screen.view", "tableLines", |args| {
        let targets: Vec<Target> = args[0].as_array().ok_or("no list")?.iter().map(target_of).collect();
        let selected = args[1].as_i64().ok_or("no selected")?;
        let columns = args[2].as_u64().ok_or("no columns")? as usize;
        let color = args.get(3).is_some_and(|color| color == &Value::Bool(true));
        Ok(table_lines(&targets, selected, columns, color, None, &targets).into())
    });
}

#[test]
fn box_over_answers_as_node() {
    answers::check("start-screen.view", "boxOver", |args| {
        let box_of = &args[1];
        let color = args[2]["color"] == true;
        let (title, lines) = (text_of(&box_of["title"]), lines_of(&box_of["lines"]));
        let shown = BoxView {
            title: &title,
            lines: &lines,
            scroll: box_of["scroll"].as_i64().ok_or("no scroll")?,
            close: box_of["close"].as_str().and_then(|close| close.chars().next()),
            width: box_of["width"].as_u64().map(|width| width as usize),
            grows: box_of["grows"] == true,
        };
        Ok(box_over(&lines_of(&args[0]), &shown, size_of(&args[2]), color).into())
    });
}

#[test]
fn box_keys_answers_as_node() {
    answers::check("start-screen.view", "boxKeys", |args| {
        let total = args[0].as_u64().ok_or("no total")? as usize;
        let size = size_of(&args[1]);
        let close = args
            .get(2)
            .and_then(Value::as_str)
            .and_then(|close| close.chars().next());
        let width = args.get(3).and_then(Value::as_u64).map(|width| width as usize);
        Ok(box_keys(total, size, close, width).into())
    });
}

#[test]
fn popup_width_answers_as_node() {
    answers::check("start-screen.view", "popupWidth", |args| {
        let columns = args[1].as_u64().ok_or("no columns")? as usize;
        let least = args.get(2).and_then(Value::as_u64).map_or(100, |least| least as usize);
        Ok((popup_width(&lines_of(&args[0]), columns, least) as u64).into())
    });
}

#[test]
fn wrap_text_answers_as_node() {
    answers::check("start-screen.view", "wrapText", |args| {
        let text = ksp_base::js::to_text(&args[0]);
        Ok(wrap_text(&text, args[1].as_i64().ok_or("no width")?).into())
    });
}

fn chosen(name: &str, kind: &str, description: &str) -> ChosenName {
    ChosenName {
        project: None,
        target: name.to_owned(),
        kind: kind.to_owned(),
        description: Some(description.to_owned()),
    }
}

fn web() -> ChosenName {
    chosen("web1", "ssh", "web box")
}

fn db() -> ChosenName {
    chosen("db1", "postgres", "")
}

fn plain_row(id: u64, text: &str) -> Row {
    Row {
        id,
        text: format!(" {text}"),
        ..Row::default()
    }
}

fn build<T: AsRef<str>>(targets: &[ChosenName], rows: &[T]) -> State {
    let mut s = State::new("default", false);
    s.set_targets(targets);
    for (i, text) in rows.iter().enumerate() {
        s.add_row(plain_row(i as u64 + 1, text.as_ref()));
    }
    s
}

const NONE: [&str; 0] = [];

fn entry(s: &mut State, value: Value) {
    s.apply_entry(value.as_object().expect("an object"), None);
}

fn screen(s: &mut State, columns: usize, rows: usize) -> Vec<String> {
    screen_lines(s, Size { columns, rows })
}

fn last(lines: &[String]) -> &str {
    lines.last().map_or("", String::as_str)
}

fn plain(line: &str) -> String {
    line.replace(REVERSE, "").replace(RESET, "")
}

fn width_of(line: &str) -> usize {
    places_in(&plain(line))
}

fn reversed(text: &str) -> String {
    format!("{REVERSE}{text}{RESET}")
}

fn line(count: usize) -> String {
    "─".repeat(count)
}

fn last_word(line: &str) -> String {
    let line = plain(line);
    let mut words = ksp_base::js::split_space(&line).into_iter();
    words.rfind(|word| !word.is_empty()).unwrap_or_default().to_owned()
}

#[test]
fn places_and_the_cut() {
    assert_eq!(places_in("abc"), 3);
    assert_eq!(places_in("a\u{4e2d}b"), 4);
    assert_eq!(fit("abcdef", 10), "abcdef");
    assert_eq!(fit("abcdef", 6), "abcdef");
    assert_eq!(fit("abcdef", 4), "abc…");
    assert_eq!(fit("abcdef", 1), "…");
    assert_eq!(fit("abcdef", 0), "");
    assert_eq!(fit("abcdef", -3), "");
    assert_eq!(fit("ab\u{4e2d}\u{4e2d}", 4), "ab…");
    assert_eq!(places_in(&fit("a\u{4e2d}\u{4e2d}\u{4e2d}", 5)), 4);
}

#[test]
fn wrap_keeps_every_line_of_the_text() {
    assert_eq!(wrap_text("abcdefg", 3), ["abc", "def", "g"]);
    assert_eq!(wrap_text("ab\n\ncd", 10), ["ab", "", "cd"]);
    assert_eq!(wrap_text("", 5), [""]);
    assert_eq!(wrap_text("a\u{4e2d}\u{4e2d}b", 3), ["a\u{4e2d}", "\u{4e2d}b"]);
    assert_eq!(wrap_text("12345", 2), ["12", "34", "5"]);
    let long = "x".repeat(50) + &"\u{4e2d}".repeat(20);
    assert!(wrap_text(&long, 7).iter().all(|line| places_in(line) <= 7));
    // A window too narrow for any sign: as Node, an empty line before each.
    assert_eq!(wrap_text("ab", -1), ["", "a", "b"]);
}

#[test]
fn the_table_has_a_header_and_a_row_per_target() {
    let mut s = build(&[web(), db()], &NONE);
    entry(
        &mut s,
        json!({"event": "target_up", "target": "web1", "count": "2 allowed"}),
    );
    entry(
        &mut s,
        json!({"event": "target_down", "target": "db1", "message": "refused"}),
    );
    entry(
        &mut s,
        json!({"event": "target_skipped", "target": "bastion1", "kind": "ssh", "message": "no key"}),
    );
    assert_eq!(
        table_lines(&s.targets, 1, 80, false, None, &s.targets),
        [
            " KIND         STATUS    NAME      DESCRIPTION  ALLOWED",
            &format!(" {SSH}  ssh       UP        web1      web box      2 allowed"),
            &reversed(">   postgres  DOWN      db1"),
            &format!(" {SSH}  ssh       SKIPPED   bastion1               no key"),
        ]
    );
    let none = table_lines(&s.targets, -1, 80, false, None, &s.targets);
    assert!(none.iter().all(|line| !line.contains('>') && !line.contains(REVERSE)));
}

#[test]
fn the_table_cuts_long_texts_and_leaves_out_an_empty_column() {
    let s = build(&[chosen(&"n".repeat(60), "ssh", "")], &NONE);
    let lines = table_lines(&s.targets, 0, 200, false, None, &s.targets);
    assert_eq!(
        lines[0],
        " KIND    STATUS    NAME                                      ALLOWED"
    );
    assert!(lines[1].contains(&format!("{}…", "n".repeat(39))));
    let long = build(&[chosen("web1", "ssh", &"d".repeat(80))], &NONE);
    assert!(
        table_lines(&long.targets, -1, 200, false, None, &long.targets)[1].contains(&format!("{}…", "d".repeat(39)))
    );
    assert!(
        table_lines(&long.targets, 0, 30, false, None, &long.targets)
            .iter()
            .all(|line| width_of(line) <= 30)
    );
    let fresh = build(&[web()], &NONE);
    assert_eq!(
        table_lines(&fresh.targets, -1, 80, false, None, &fresh.targets)[1],
        format!(" {SSH}  ssh            web1  web box")
    );
}

#[test]
fn a_screen_has_header_table_log_divider_and_bar() {
    let rows: Vec<String> = (1..=8).map(|i| format!("row {i} uptime")).collect();
    let mut s = build(&[web(), db()], &rows);
    entry(
        &mut s,
        json!({"event": "target_up", "target": "web1", "count": "2 allowed"}),
    );
    entry(&mut s, json!({"event": "target_down", "target": "db1", "message": "x"}));
    let lines = screen(&mut s, 80, 12);
    assert_eq!(lines.len(), 12);
    assert_eq!(lines[0], " ksproxy  default  running  2 targets: 1 up, 1 down");
    assert_eq!(lines[1], " KIND         STATUS    NAME  DESCRIPTION  ALLOWED");
    assert_eq!(
        lines[2],
        format!(" {SSH}  ssh       UP        web1  web box      2 allowed")
    );
    assert_eq!(lines[3], "    postgres  DOWN      db1");
    assert_eq!(lines[4], format!(" 1 up · 1 down {}", line(65)));
    assert_eq!(
        lines[5..10],
        [
            " row 4 uptime",
            " row 5 uptime",
            " row 6 uptime",
            " row 7 uptime",
            &reversed(">row 8 uptime")
        ]
    );
    assert_eq!(lines[10], format!("{} following", line(80 - " following".len())));
    assert_eq!(lines[11], BAR_LOG, "the whole bar at 80 places");
}

#[test]
fn a_focused_table_has_its_bar_and_the_selected_row() {
    let mut s = build(&[web(), db()], &["row 1", "row 2"]);
    s.focus = Focus::Table;
    s.table_sel = 1;
    let lines = screen(&mut s, 120, 12);
    assert_eq!(lines[2], format!(" {SSH}  ssh                 web1  web box"));
    assert!(lines[3].starts_with(&format!("{REVERSE}>   postgres")));
    assert_eq!(last(&lines), BAR_TABLE);
    assert!(lines.iter().skip(5).all(|line| !line.contains(REVERSE)));
    assert!(lines.iter().all(|line| !line.starts_with('>')));
    s.focus = Focus::Log;
    assert_eq!(last(&screen(&mut s, 120, 12)), BAR_LOG);
}

fn a_box() -> Mode {
    Mode::Box {
        of: crate::state::BoxOf::Row(1),
        scroll: 0,
        keys: None,
    }
}

#[test]
fn the_bottom_line_is_the_mode_else_the_note_else_the_bar() {
    let mut s = build(&[web()], &["a"]);
    s.note = "no such id".into();
    assert_eq!(last(&screen(&mut s, 60, 10)), " no such id");
    s.mode = Some(Mode::Search {
        id: None,
        bottom: " /uptime".into(),
        hint: None,
    });
    assert_eq!(last(&screen(&mut s, 60, 10)), " /uptime");
    s.mode = Some(a_box());
    assert_eq!(last(&screen(&mut s, 60, 10)), " no such id");
    s.note.clear();
    assert_eq!(last(&screen(&mut s, 200, 10)), BAR_BOX);
    s.mode = None;
    assert_eq!(last(&screen(&mut s, 200, 10)), BAR_LOG);
}

#[test]
fn the_divider_and_a_hidden_table() {
    let mut s = build(&[], &["row 1", "row 2", "row 3", "row 4"]);
    let lines = screen(&mut s, 40, 8);
    assert_eq!(ksp_base::js::trim(&lines[0]), "ksproxy  default  running  0 targets");
    assert_eq!(lines[1], line(40));
    assert_eq!(lines[2..6], [" row 1", " row 2", " row 3", &reversed(">row 4")]);
    s.move_log(-1);
    s.add_row(plain_row(5, "row 5"));
    let lines = screen(&mut s, 40, 8);
    assert!(lines[lines.len() - 2].ends_with(" paused, 1 new line"));
    let mut hidden = build(&[web()], &["row 1"]);
    hidden.toggle_table();
    let lines = screen(&mut hidden, 40, 6);
    assert_eq!(lines[1], line(40));
    assert_eq!(lines.len(), 6);
    assert_eq!(lines[2], reversed(">row 1"));
    assert_eq!(lines[3], "");
    assert!(lines[4].ends_with(" following"));
}

fn many(count: usize) -> Vec<ChosenName> {
    (1..=count).map(|i| chosen(&format!("web{i}"), "ssh", "")).collect()
}

// The name of a row of the list, without its bar.
fn target_word(line: &str) -> String {
    let line = plain(line);
    let line = line
        .strip_suffix(" █")
        .or_else(|| line.strip_suffix(" ░"))
        .unwrap_or(&line);
    last_word(line)
}

// The rows of the targets: below the header of the table, up to the divider.
fn list_rows(lines: &[String]) -> Vec<String> {
    let end = lines.iter().skip(2).position(|line| line.contains("───"));
    lines[2..2 + end.unwrap_or(lines.len() - 2)].to_vec()
}

fn list_at(count: usize, rows: usize, selected: usize) -> Vec<String> {
    let mut s = build(&many(count), &["one"]);
    s.focus = Focus::Table;
    s.table_sel = selected;
    screen(&mut s, 60, rows)
}

fn count_line(text: &str, columns: usize) -> String {
    format!("{text}{}", line(columns - places_in(text)))
}

fn bar_of_list(lines: &[String]) -> String {
    list_rows(lines).iter().filter_map(|line| line.chars().last()).collect()
}

#[test]
fn more_than_10_targets_show_10_rows_with_a_bar_and_the_count_in_the_divider() {
    let lines = list_at(23, 40, 11);
    let list = list_rows(&lines);
    let shown: Vec<String> = list.iter().map(|line| target_word(line)).collect();
    let expected: Vec<String> = (3..=12).map(|i| format!("web{i}")).collect();
    assert_eq!(shown, expected);
    assert_eq!(bar_of_list(&lines), "░████░░░░░");
    assert!(list.iter().all(|line| width_of(line) == 60));
    assert_eq!(lines[12], count_line(" 3-12 of 23 · 0 up · 0 down ", 60));
    assert!(!lines.iter().any(|line| line.contains("more targets")));
    assert!(!lines[1].contains(['░', '█']), "no bar on the header");
    // The bar stands outside the reverse video of the selected row.
    let selected = format!(">{SSH}  ssh            web12");
    assert_eq!(
        list[9],
        format!("{}{}░", reversed(&selected), " ".repeat(60 - places_in(&selected) - 1))
    );
}

#[test]
fn the_thumb_of_the_list_touches_the_top_at_the_first_row_and_the_bottom_at_the_last() {
    assert_eq!(bar_of_list(&list_at(23, 40, 0)), "████░░░░░░");
    assert_eq!(bar_of_list(&list_at(23, 40, 22)), "░░░░░░████");
}

#[test]
fn a_list_of_10_or_fewer_that_fit_has_no_bar_and_a_plain_divider() {
    for count in [1, 8, 10] {
        let lines = list_at(count, 40, 0);
        assert_eq!(list_rows(&lines).len(), count);
        assert!(!lines.join("").contains(['░', '█']));
        assert_eq!(lines[2 + count], count_line(" 0 up · 0 down ", 60));
    }
    assert_eq!(list_rows(&list_at(11, 40, 0)).len(), 10);
}

#[test]
fn the_list_takes_at_most_half_of_the_rows_and_scrolls_with_its_bar() {
    for (rows, shown) in [(5, 2), (14, 5), (20, 8), (23, 9), (24, 10), (60, 10)] {
        let lines = list_at(23, rows, 0);
        assert_eq!(list_rows(&lines).len(), shown.min(rows - 2), "rows {rows}");
        assert_eq!(lines.len(), rows);
    }
    let lines = list_at(9, 20, 8);
    let list = list_rows(&lines);
    let shown: Vec<String> = list.iter().map(|line| target_word(line)).collect();
    assert_eq!(shown, (2..=9).map(|i| format!("web{i}")).collect::<Vec<_>>());
    assert!(list.last().is_some_and(|line| line.ends_with('█')));
    assert_eq!(lines[10], count_line(" 2-9 of 9 · 0 up · 0 down ", 60));
}

#[test]
fn a_row_is_cut_one_place_earlier_so_that_the_bar_does_not_cover_it() {
    let targets: Vec<ChosenName> = (1..=12)
        .map(|i| chosen(&format!("web{i}"), "ssh", &"d".repeat(40)))
        .collect();
    let mut s = build(&targets, &NONE);
    for row in list_rows(&screen(&mut s, 40, 40)) {
        assert_eq!(width_of(&row), 40);
        let row = plain(&row);
        let text = row.strip_suffix('█').or_else(|| row.strip_suffix('░')).expect("a bar");
        assert!(ksp_base::js::trim_end(text).ends_with("d…"), "{row}");
    }
    for columns in [1, 2, 3] {
        let lines = screen(&mut s, columns, 40);
        assert!(
            lines.iter().all(|line| width_of(line) <= columns),
            "{columns}: {lines:?}"
        );
    }
}

#[test]
fn with_colour_the_bar_is_plain_and_the_status_keeps_its_colour() {
    let mut s = build(&many(12), &NONE);
    s.color = true;
    entry(
        &mut s,
        json!({"event": "target_up", "target": "web1", "count": "1 rule"}),
    );
    let first = list_rows(&screen(&mut s, 60, 40)).remove(0);
    assert!(first.contains("\u{1b}[32mUP\u{1b}[0m"), "{first:?}");
    assert!(first.ends_with(" █"), "{first:?}");
}

#[test]
fn a_list_that_grows_while_the_screen_runs_keeps_the_selection_in_view() {
    let mut s = build(&many(10), &NONE);
    s.focus = Focus::Table;
    s.table_sel = 9;
    assert_eq!(list_rows(&screen(&mut s, 60, 40)).len(), 10);
    s.set_targets(&[chosen("db1", "pg", "")]);
    let lines = screen(&mut s, 60, 40);
    let selected = format!("{REVERSE}>{SSH}  ssh");
    assert!(list_rows(&lines).last().is_some_and(|line| line.starts_with(&selected)));
    assert_eq!(lines[12], count_line(" 1-10 of 11 · 0 up · 0 down ", 60));
    assert!(
        list_rows(&screen(&mut s, 60, 12))
            .last()
            .is_some_and(|line| line.starts_with(&selected))
    );
}

#[test]
fn the_columns_do_not_move_while_the_list_scrolls() {
    let mut targets = many(14);
    targets.push(chosen("a-very-long-name", "postgres", "the only description"));
    let mut s = build(&targets, &NONE);
    s.focus = Focus::Table;
    let header = |s: &mut State, selected| {
        s.table_sel = selected;
        screen(s, 100, 40)[1].clone()
    };
    let first = header(&mut s, 0);
    assert_eq!(
        first,
        " KIND         STATUS    NAME              DESCRIPTION           ALLOWED"
    );
    assert_eq!(header(&mut s, 14), first);
    s.table_sel = 0;
    assert!(plain(&list_rows(&screen(&mut s, 100, 40))[0]).starts_with(&format!(">{SSH}  ssh                 web1  ")));
}

#[test]
fn the_selected_target_is_on_the_screen_in_a_window_of_any_height() {
    for rows in 3..=30 {
        for selected in [0, 1, 2, 11, 22] {
            let lines = list_at(23, rows, selected);
            let name = format!("web{}", selected + 1);
            let shown = lines.iter().any(|line| {
                line.starts_with(&format!("{REVERSE}>"))
                    && line.split(RESET).next().is_some_and(|row| last_word(row) == name)
            });
            assert!(shown, "rows {rows}, {name}");
        }
    }
}

#[test]
fn popup_width_is_100_places_wider_when_a_line_needs_it() {
    let lines = |places: usize| vec!["x".to_owned(), "y".repeat(places)];
    assert_eq!(popup_width(&lines(10), 80, 100), 80);
    assert_eq!(popup_width(&lines(10), 120, 100), 100);
    assert_eq!(popup_width(&lines(96), 120, 100), 100);
    assert_eq!(popup_width(&lines(97), 120, 100), 101);
    assert_eq!(popup_width(&lines(200), 120, 100), 120);
    // The box of ? has no least width: it is as wide as its longest line.
    assert_eq!(popup_width(&lines(30), 120, 0), 34);
    assert_eq!(popup_width(&lines(30), 25, 0), 25);
}

#[test]
fn a_box_with_its_own_width_and_closing_key() {
    let size8 = size(120, 8);
    assert_eq!(box_keys(2, size8, Some('a'), Some(110)), "a or Esc close");
    assert_eq!(
        box_keys(20, size8, Some('a'), Some(110)),
        "↑↓ PgUp PgDn scroll · a or Esc close"
    );
    assert_eq!(
        box_keys(20, size(32, 8), Some('a'), Some(32)),
        "↑↓ scroll · a or Esc close"
    );
    assert_eq!(box_keys(20, size(24, 8), Some('a'), Some(24)), "a or Esc close");
    let lines = strings(&["x"]);
    let shown = BoxView {
        title: "t",
        lines: &lines,
        scroll: 0,
        close: Some('a'),
        width: Some(110),
        grows: true,
    };
    let out = box_over(&vec![String::new(); 8], &shown, size8, false);
    assert_eq!(out[2], format!("     {}", top_row("t", 110, "")));
    assert_eq!(out[4], format!("     {}", bottom_row("a or Esc close", 110)));
}

#[test]
fn the_hint_of_an_input_is_dim_with_colour_and_cut_with_the_line() {
    let mode = Mode::Search {
        id: None,
        bottom: " / ▌".into(),
        hint: Some("text to search"),
    };
    let bottom = |columns: usize, color: bool| {
        let mut s = build(&[], &NONE);
        s.color = color;
        s.mode = Some(mode.clone());
        last(&screen(&mut s, columns, 6)).to_owned()
    };
    assert_eq!(bottom(80, true), " / ▌   \u{1b}[2mtext to search\u{1b}[0m");
    assert_eq!(bottom(80, false), " / ▌   text to search");
    assert_eq!(bottom(12, true), " / ▌   \u{1b}[2mtext…\u{1b}[0m");
    assert_eq!(bottom(4, true), " / …");
}

#[test]
fn the_log_scrolls_to_keep_the_selected_row() {
    let rows: Vec<String> = (1..=20).map(|i| format!("row {i}")).collect();
    let mut s = build(&[], &rows);
    s.sel = Some(5);
    s.follow = false;
    let lines = screen(&mut s, 40, 8);
    let shown: Vec<String> = lines[2..6].iter().map(|line| plain(line)).collect();
    assert_eq!(shown, [" row 2", " row 3", " row 4", ">row 5"]);
    assert_eq!(lines[5], reversed(">row 5"));
}

#[test]
fn a_search_match_is_in_reverse_video() {
    let mut s = build(&[], &["ssh web1 Uptime and UPTIME", "df -h", "kubectl get pods"]);
    s.search = "uptime".into();
    s.focus = Focus::Table;
    let lines = screen(&mut s, 60, 8);
    assert_eq!(
        lines[2],
        format!(" ssh web1 {} and {}", reversed("Uptime"), reversed("UPTIME"))
    );
    assert_eq!(lines.len(), 8);
    assert!(lines[lines.len() - 2].ends_with(" search \"uptime\": 1 of 3 lines"));
    assert!(lines.iter().all(|line| !line.contains("df -h")));
    s.focus = Focus::Log;
    assert_eq!(screen(&mut s, 60, 8)[2], reversed(">ssh web1 Uptime and UPTIME"));
    s.focus = Focus::Table;
    assert_eq!(plain(&screen(&mut s, 12, 8)[2]), " ssh web1 U…");
}

#[test]
fn a_row_whose_lower_case_has_another_length_is_not_highlighted() {
    let mut s = build(&[], &["\u{130} uptime"]);
    s.search = "uptime".into();
    s.focus = Focus::Table;
    assert_eq!(screen(&mut s, 40, 6)[2], " \u{130} uptime");
}

#[test]
fn no_row_is_wider_than_the_columns() {
    let rows = [
        "x".repeat(300),
        "\u{4e2d}".repeat(100),
        "a\u{4e2d}".repeat(30),
        "ok".to_owned(),
    ];
    let targets = [chosen(&"n".repeat(90), &"k".repeat(30), &"\u{4e2d}".repeat(50)), web()];
    let mut s = build(&targets, &rows);
    s.label = "acme ".repeat(30);
    entry(
        &mut s,
        json!({"event": "target_skipped", "target": "web1", "message": "m".repeat(200)}),
    );
    s.note = "n".repeat(300);
    for focus in [Focus::Log, Focus::Table] {
        s.focus = focus;
        for (columns, rows) in [(10, 6), (20, 8), (40, 12), (80, 24), (200, 10), (3, 3)] {
            let lines = screen(&mut s, columns, rows);
            assert!(lines.len() <= rows);
            assert!(
                lines.iter().all(|line| width_of(line) <= columns),
                "{columns}: {lines:?}"
            );
        }
    }
}

#[test]
fn a_text_with_escape_codes_shows_no_raw_code() {
    let evil = "x\u{1b}[2Jy\u{1b}]0;title\u{7}z\rw\u{1b}[31m";
    let name = format!("web1{evil}");
    let mut s = build(
        &[chosen(&name, "ssh", evil)],
        &[evil.to_owned(), format!("{evil} uptime")],
    );
    entry(&mut s, json!({"event": "target_down", "target": name, "message": evil}));
    entry(
        &mut s,
        json!({"event": "target_skipped", "target": name, "message": evil}),
    );
    s.search = "uptime".into();
    for focus in [Focus::Log, Focus::Table] {
        s.focus = focus;
        for line in screen(&mut s, 300, 12) {
            assert!(!plain(&line).contains(['\u{1b}', '\u{7}', '\r']), "{line:?}");
        }
    }
    let shown = screen(&mut s, 300, 12).join("\n");
    assert!(shown.contains("x\\u001b[2Jy\\u001b]0;title\\u0007z\\u000dw\\u001b[31m"));
}

fn base(count: usize, text: &str) -> Vec<String> {
    vec![text.to_owned(); count]
}

fn strings(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|&text| text.to_owned()).collect()
}

fn shown<'a>(title: &'a str, lines: &'a [String], scroll: i64) -> BoxView<'a> {
    BoxView {
        title,
        lines,
        scroll,
        close: None,
        width: None,
        grows: false,
    }
}

fn size(columns: usize, rows: usize) -> Size {
    Size { columns, rows }
}

// The rows of a box as strings, to say what a test expects: a text row, with the place of the bar in its right edge.
fn text_row(text: &str, width: usize, bar: &str) -> String {
    format!("│ {text}{}{bar}│", " ".repeat(width - 4 - places_in(text)))
}

fn top_row(title: &str, width: usize, count: &str) -> String {
    let head = if title.is_empty() {
        String::new()
    } else {
        format!(" {title} ")
    };
    let tail = if count.is_empty() {
        String::new()
    } else {
        format!(" {count} ─")
    };
    let rule = line(width - 3 - places_in(&head) - places_in(&tail));
    format!("╭─{head}{rule}{tail}╮")
}

fn bottom_row(keys: &str, width: usize) -> String {
    format!("╰─ {keys} {}╯", line(width - 5 - places_in(keys)))
}

const SCROLL_KEYS: &str = "↑↓ PgUp PgDn scroll · v or Esc close";
const CLOSE_KEYS: &str = "v or Esc close";
const DIM: &str = "\u{1b}[2m";

fn dim(text: &str) -> String {
    format!("{DIM}{text}{RESET}")
}

fn numbered(count: usize) -> Vec<String> {
    (1..=count).map(|i| format!("line {i}")).collect()
}

#[test]
fn a_box_has_rounded_corners_the_title_on_top_and_the_keys_below() {
    let base: Vec<String> = (0..12).map(|i| format!("base {i}")).collect();
    let out = box_over(&base, &shown("web1", &strings(&["one", "two"]), 0), size(40, 12), false);
    let mut expected = vec![base[0].clone(), top_row("web1", 40, "")];
    expected.extend([text_row("one", 40, " "), text_row("two", 40, " ")]);
    expected.extend(std::iter::repeat_n(text_row("", 40, " "), 6));
    expected.extend([bottom_row(CLOSE_KEYS, 40), base[11].clone()]);
    assert_eq!(out, expected);
    assert_eq!(out[1], format!("╭─ web1 {}╮", line(31)));
    assert!(out[1..11].iter().all(|row| places_in(row) == 40));
}

// The rows of a box from its top edge to its bottom edge, without what stands left and right of it.
fn framed(out: &[String]) -> Vec<String> {
    let top = out.iter().position(|line| line.contains('╭')).expect("a top");
    let bottom = out.iter().position(|line| line.contains('╰')).expect("a bottom");
    let from = out[top].find('╭').unwrap_or(0);
    let cut = |line: &String| {
        let rest = &line[from..];
        let end = ['│', '╮', '╯']
            .iter()
            .find_map(|&edge| rest.rfind(edge).map(|at| at + edge.len_utf8()));
        rest[..end.unwrap_or(rest.len())].to_owned()
    };
    out[top..=bottom].iter().map(cut).collect()
}

fn at_line(out: &[String], sign: char) -> usize {
    out.iter().position(|line| line.contains(sign)).expect("an edge")
}

#[test]
fn a_box_of_v_is_17_rows_by_72_columns_for_a_short_and_a_long_text() {
    let base = base(30, "");
    for count in [0, 1, 15, 16, 31] {
        let out = box_over(&base, &shown("web1", &numbered(count), 0), size(100, 30), false);
        assert_eq!((at_line(&out, '╭'), at_line(&out, '╰')), (6, 22), "{count}");
        assert!(
            out[6..23]
                .iter()
                .all(|line| line.starts_with(&" ".repeat(14)) && places_in(line) == 86),
            "{count}"
        );
        let boxed = framed(&out);
        assert_eq!(boxed.len(), 17);
        assert!(boxed.iter().all(|line| places_in(line) == 72));
    }
    let boxed = |lines: &[String]| framed(&box_over(&base, &shown("web1", lines, 0), size(100, 30), false));
    let mut short = vec![top_row("web1", 72, ""), text_row("one", 72, " ")];
    short.extend(std::iter::repeat_n(text_row("", 72, " "), 14));
    short.push(bottom_row(CLOSE_KEYS, 72));
    assert_eq!(boxed(&strings(&["one"])), short);
    let mut long = vec![top_row("web1", 72, "1-15 of 31")];
    long.extend((1..=15).map(|i| text_row(&format!("line {i}"), 72, if i <= 7 { "█" } else { "░" })));
    long.push(bottom_row(SCROLL_KEYS, 72));
    assert_eq!(boxed(&numbered(31)), long);
}

#[test]
fn a_smaller_terminal_makes_the_box_of_v_smaller_and_below_20_by_5_there_is_none() {
    let shape = |columns: usize, rows: usize| {
        let out = box_over(
            &base(rows, ""),
            &shown("t", &strings(&["x"]), 0),
            size(columns, rows),
            false,
        );
        if !out.iter().any(|line| line.contains('╭')) {
            return (0, 0);
        }
        let boxed = framed(&out);
        (boxed.len(), places_in(&boxed[0]))
    };
    assert_eq!(shape(100, 30), (17, 72));
    assert_eq!(shape(80, 24), (17, 72));
    assert_eq!(shape(60, 12), (10, 60));
    assert_eq!(shape(30, 8), (6, 30));
    assert_eq!(shape(20, 5), (3, 20));
    assert_eq!(shape(19, 30), (0, 0));
    assert_eq!(shape(100, 4), (0, 0));
}

#[test]
fn a_box_that_grows_is_as_high_as_its_text_and_as_wide_as_told() {
    let lines = strings(&["Web page:", "  http://127.0.0.1:52144/#k=4fa9", "", "This machine:"]);
    let shown = BoxView {
        title: "Connect an agent",
        lines: &lines,
        scroll: 0,
        close: Some('a'),
        width: Some(100),
        grows: true,
    };
    let out = box_over(&base(30, ""), &shown, size(120, 30), false);
    let mut expected = vec![top_row("Connect an agent", 100, "")];
    expected.extend(lines.iter().map(|line| text_row(line, 100, " ")));
    expected.push(bottom_row("a or Esc close", 100));
    assert_eq!(framed(&out), expected);
    assert_eq!(at_line(&out, '╭'), 12);
}

#[test]
fn a_text_longer_than_the_box_has_a_bar_and_the_place_on_top() {
    let base = base(8, "base");
    let at = |scroll: i64| box_over(&base, &shown("t", &numbered(23), scroll), size(50, 8), false)[1..7].to_vec();
    let boxed = |count: &str, first: usize, bars: [&str; 4]| {
        let mut rows = vec![top_row("t", 50, count)];
        let lines = bars.iter().enumerate();
        rows.extend(lines.map(|(i, bar)| text_row(&format!("line {}", first + i), 50, bar)));
        rows.push(bottom_row(SCROLL_KEYS, 50));
        rows
    };
    assert_eq!(at(0), boxed("1-4 of 23", 1, ["█", "░", "░", "░"]));
    assert_eq!(at(10), boxed("11-14 of 23", 11, ["░", "░", "█", "░"]));
    assert_eq!(at(19), boxed("20-23 of 23", 20, ["░", "░", "░", "█"]));
    // A scroll past the end stops with the last line at the bottom; a negative one starts at the top.
    assert_eq!(at(500), at(19));
    assert_eq!(at(-5), at(0));
}

#[test]
fn the_bar_is_as_long_as_the_part_in_view_and_touches_an_end_only_there() {
    let bars = |total: usize, scroll: i64, rows: usize| -> String {
        let base = base(rows, "");
        let out = box_over(&base, &shown("t", &numbered(total), scroll), size(40, rows), false);
        let inside = out.iter().filter(|line| line.starts_with('│'));
        inside.filter_map(|line| line.chars().rev().nth(1)).collect()
    };
    assert_eq!(bars(20, 0, 14), "█████░░░░░");
    assert_eq!(bars(20, 1, 14), "░█████░░░░");
    assert_eq!(bars(20, 9, 14), "░░░░█████░");
    assert_eq!(bars(20, 10, 14), "░░░░░█████");
    // A text a little longer than the box: the bar is short enough to have a place between the top and the bottom.
    assert_eq!(bars(11, 0, 14), "████████░░");
    assert_eq!(bars(11, 1, 14), "░░████████");
    assert_eq!(bars(12, 1, 14), "░████████░");
    assert_eq!(bars(100, 1, 14), "░█░░░░░░░░");
    assert_eq!(bars(100, 89, 14), "░░░░░░░░█░");
    // One row of text: it is the bar. Two rows: the bottom one only when the last line is in view.
    for start in [0, 1, 4, 7, 8] {
        assert_eq!(bars(9, start, 5), "█", "{start}");
    }
    for start in [0, 1, 3, 6] {
        assert_eq!(bars(9, start, 6), "█░", "{start}");
    }
    assert_eq!(bars(9, 7, 6), "░█");
    // Three rows have a middle.
    let three: Vec<String> = [0, 1, 5, 6].iter().map(|&start| bars(9, start, 7)).collect();
    assert_eq!(three, ["█░░", "░█░", "░█░", "░░█"]);
}

#[test]
fn a_narrow_box_has_fewer_words_and_leaves_out_a_count_that_does_not_fit() {
    let base = base(5, "");
    let boxed = |columns: usize, lines: &[String], title: &str| {
        box_over(&base, &shown(title, lines, 0), size(columns, 5), false)[1..4].to_vec()
    };
    assert_eq!(boxed(43, &numbered(9), "t")[2], bottom_row(SCROLL_KEYS, 43));
    assert_eq!(
        boxed(40, &numbered(9), "t")[2],
        bottom_row("↑↓ scroll · v or Esc close", 40)
    );
    assert_eq!(boxed(20, &numbered(9), "t")[2], bottom_row(CLOSE_KEYS, 20));
    assert_eq!(boxed(20, &numbered(9), "t")[0], top_row("t", 20, "1-1 of 9"));
    assert_eq!(boxed(20, &numbered(5000), "t")[0], top_row("t", 20, ""));
    let long = boxed(30, &numbered(9), &"T".repeat(80))[0].clone();
    assert_eq!(long, format!("╭─ {}…─ 1-1 of 9 ─╮", "T".repeat(13)));
    assert_eq!(places_in(&long), 30);
    assert_eq!(boxed(40, &[], "")[0], format!("╭{}╮", line(38)));
}

#[test]
fn the_smallest_screen_of_a_box_is_20_by_5() {
    let base: Vec<String> = (0..5).map(|i| format!("base {i}")).collect();
    let one = strings(&["x"]);
    assert_eq!(
        box_over(&base, &shown("t", &one, 0), size(20, 5), false),
        [
            base[0].clone(),
            top_row("t", 20, ""),
            text_row("x", 20, " "),
            bottom_row(CLOSE_KEYS, 20),
            base[4].clone(),
        ]
    );
    assert_eq!(box_over(&base, &shown("t", &one, 0), size(19, 5), false), base);
    assert_eq!(box_over(&base[1..], &shown("t", &one, 0), size(20, 4), true), base[1..]);
}

#[test]
fn a_box_has_as_many_rows_above_as_below() {
    let place = |count: usize, rows: usize| {
        let out = box_over(
            &base(rows, "base"),
            &shown("t", &numbered(count), 0),
            size(20, rows),
            false,
        );
        assert_eq!(out.len(), rows);
        let top = out.iter().position(|line| line.starts_with('╭')).unwrap_or(0);
        let bottom = out.iter().position(|line| line.starts_with('╰')).unwrap_or(0);
        (top, rows - 1 - bottom)
    };
    assert_eq!(place(2, 19), (1, 1));
    assert_eq!(place(2, 20), (1, 2));
    assert_eq!(place(2, 21), (2, 2));
    assert_eq!(place(50, 24), (3, 4));
    assert_eq!(place(50, 12), (1, 1));
}

#[test]
fn with_colour_the_screen_behind_a_box_is_dimmed() {
    let row = format!("{REVERSE}>{}{RESET}", "b".repeat(119));
    let mut base = vec![format!("\u{1b}[32mUP\u{1b}[0m header")];
    base.extend(std::iter::repeat_n(row, 4));
    base.push(String::new());
    base.push(format!("{KEY}q{RESET} quit"));
    let out = box_over(&base, &shown("t", &strings(&["x"]), 0), size(120, 7), true);
    let left = dim(&format!(">{}", "b".repeat(23)));
    let side = dim(&"b".repeat(24));
    let blank = " ".repeat(24);
    assert_eq!(
        out,
        [
            dim("UP header"),
            format!("{left}{}{side}", top_row("t", 72, "")),
            format!("{left}{}{side}", text_row("x", 72, " ")),
            format!("{left}{}{side}", text_row("", 72, " ")),
            format!("{left}{}{side}", text_row("", 72, " ")),
            format!("{blank}{}{blank}", bottom_row(CLOSE_KEYS, 72)),
            dim("q quit"),
        ]
    );
    // Rows that the screen behind does not have are blank beside the box.
    let only = box_over(&strings(&["only"]), &shown("t", &strings(&["x"]), 0), size(20, 5), true);
    assert_eq!(only[1], top_row("t", 20, ""));
    // Without colour nothing is dimmed, and the rows of the box have blanks beside it.
    let plain = box_over(&base, &shown("t", &strings(&["x"]), 0), size(120, 7), false);
    assert_eq!(plain[0], base[0]);
    assert_eq!(plain[1], format!("{}{}", " ".repeat(24), top_row("t", 72, "")));
}

#[test]
fn wide_signs_keep_the_edges_of_a_box_in_their_places() {
    let wide = "\u{4e2d}".repeat(60);
    let base = vec![wide.clone(), wide.clone(), format!("a{wide}"), format!("a{wide}"), wide];
    let lines = ["\u{4e2d}".repeat(34), "e\u{fe0f}".to_owned()];
    let out = box_over(&base, &shown("\u{4e2d}", &lines, 0), size(74, 6), true);
    for line in &out[1..5] {
        assert_eq!(width_of(&line.replace(DIM, "")), 74, "{line:?}");
    }
    assert!(out[1].starts_with(" ╭─ \u{4e2d} "), "{}", out[1]);
    // A wide sign that the edge of the box would cut is a blank there; no emoji form sign is left.
    assert!(out[2].starts_with(&format!("{}│ ", dim("a"))), "{}", out[2]);
    assert!(out[3].contains("│ e "));
    assert!(!out.concat().contains('\u{fe0f}'));
}

#[test]
fn the_keys_of_a_box_say_what_fits_and_what_scrolls() {
    use crate::view::{box_inner, box_keys, box_room, box_scroll};
    assert_eq!(box_keys(28, size(80, 24), None, None), SCROLL_KEYS);
    assert_eq!(box_keys(28, size(40, 12), None, None), "↑↓ scroll · v or Esc close");
    assert_eq!(box_keys(15, size(80, 24), None, None), CLOSE_KEYS);
    assert_eq!(box_keys(28, size(19, 24), None, None), CLOSE_KEYS);
    assert_eq!(box_keys(28, size(10, 24), None, None), CLOSE_KEYS);
    assert_eq!([140, 72, 71, 20, 2].map(box_inner), [68, 68, 67, 16, -2]);
    assert_eq!(
        [50, 30, 24, 19, 18, 12, 5, 1].map(box_room),
        [15, 15, 15, 15, 14, 8, 1, 1]
    );
    assert_eq!(box_keys(16, size(100, 30), None, None), SCROLL_KEYS);
    assert_eq!(box_keys(15, size(100, 30), None, None), CLOSE_KEYS);
    assert_eq!(box_scroll(i64::MAX, 31, 30), 16);
    assert_eq!(box_scroll(i64::MAX, 15, 30), 0);
    assert_eq!(box_scroll(100, 28, 24), 13);
    assert_eq!(box_scroll(-3, 28, 24), 0);
    assert_eq!(box_scroll(5, 3, 24), 0);
}

#[test]
fn the_keys_bars() {
    assert_eq!(
        BAR_TABLE,
        " ↑↓ select  v view  tab switch  t hide table  ? more  q quit"
    );
    assert_eq!(
        BAR_LOG,
        " ↑↓ select  v view  / search  f follow  tab switch  t hide table  ? more  q quit"
    );
    assert_eq!(BAR_BOX, " ↑↓ PgUp PgDn scroll · v or Esc close");
}

fn cyan(key: &str) -> String {
    format!("{KEY}{key}{RESET}")
}

fn red(key: &str) -> String {
    format!("{QUIT_KEY}{key}{RESET}")
}

#[derive(Default)]
struct Bar {
    plain: bool,
    table: bool,
    mode: Option<Mode>,
    note: &'static str,
}

fn bar_of(columns: usize, bar: Bar) -> String {
    let mut s = State::new("default", !bar.plain);
    if bar.table {
        s.focus = Focus::Table;
    }
    s.mode = bar.mode;
    s.note = bar.note.to_owned();
    last(&screen(&mut s, columns, 8)).to_owned()
}

fn plain_bar() -> Bar {
    Bar {
        plain: true,
        ..Bar::default()
    }
}

#[test]
fn a_window_too_narrow_for_a_bar_gets_its_short_form() {
    let at = |columns: usize, table: bool| bar_of(columns, Bar { table, ..plain_bar() });
    let short = " ↑↓  v view  / search  f follow  tab switch  t table  ? more  q quit";
    let shortest = " ↑↓  v view  / search  f follow  tab  t table  ? more  q quit";
    assert_eq!(at(80, false), BAR_LOG);
    assert_eq!(at(79, false), short);
    assert_eq!(at(68, false), short);
    assert_eq!(at(67, false), shortest);
    assert_eq!(at(61, false), shortest);
    assert!(at(60, false).ends_with("q qu…"), "{}", at(60, false));
    assert_eq!(at(60, true), BAR_TABLE);
    assert_eq!(at(59, true), " ↑↓  v view  tab switch  t table  ? more  q quit");
    assert_eq!(at(47, true), " ↑↓  v view  tab  t table  ? more  q quit");
    assert_eq!(at(41, true), " ↑↓  v view  tab  t table  ? more  q quit");
    assert!(at(40, true).ends_with('…'));
    assert!(bar_of(61, Bar::default()).ends_with(&format!("{} more  {} quit", cyan("?"), red("q"))));
}

#[test]
fn every_key_of_a_bar_is_painted() {
    assert_eq!(KEY, "\u{1b}[1;36m");
    assert_eq!(QUIT_KEY, "\u{1b}[1;31m");
    assert_eq!(
        bar_of(100, Bar::default()),
        format!(
            " {} select  {} view  {} search  {} follow  {} switch  {} hide table  {} more  {} quit",
            cyan("↑↓"),
            cyan("v"),
            cyan("/"),
            cyan("f"),
            cyan("tab"),
            cyan("t"),
            cyan("?"),
            red("q")
        )
    );
    assert_eq!(
        bar_of(
            100,
            Bar {
                table: true,
                ..Bar::default()
            }
        ),
        format!(
            " {} select  {} view  {} switch  {} hide table  {} more  {} quit",
            cyan("↑↓"),
            cyan("v"),
            cyan("tab"),
            cyan("t"),
            cyan("?"),
            red("q")
        )
    );
    assert_eq!(
        bar_of(
            100,
            Bar {
                mode: Some(a_box()),
                ..Bar::default()
            }
        ),
        format!(
            " {} {} {} scroll · {} or {} close",
            cyan("↑↓"),
            cyan("PgUp"),
            cyan("PgDn"),
            cyan("v"),
            cyan("Esc")
        )
    );
    let more = Mode::Box {
        of: crate::state::BoxOf::Row(1),
        scroll: 0,
        keys: Some(" ? or Esc close".into()),
    };
    assert_eq!(
        bar_of(
            100,
            Bar {
                mode: Some(more),
                ..Bar::default()
            }
        ),
        format!(" {} or {} close", cyan("?"), cyan("Esc"))
    );
    // The controller gives the words that the box itself shows.
    let words = Mode::Box {
        of: crate::state::BoxOf::Row(1),
        scroll: 0,
        keys: Some(" v or Esc close".into()),
    };
    assert_eq!(
        bar_of(
            100,
            Bar {
                mode: Some(words),
                ..Bar::default()
            }
        ),
        format!(" {} or {} close", cyan("v"), cyan("Esc"))
    );
    assert_eq!(bar_of(101, plain_bar()), BAR_LOG);
    assert_eq!(
        bar_of(
            100,
            Bar {
                mode: Some(a_box()),
                ..plain_bar()
            }
        ),
        BAR_BOX
    );
}

#[test]
fn a_cut_bar_keeps_a_cut_key_plain() {
    let unpainted = |line: &str| line.replace(KEY, "").replace(QUIT_KEY, "").replace(RESET, "");
    for boxed in [false, true] {
        let mode = || boxed.then(a_box);
        for columns in 1..=90 {
            let painted = bar_of(
                columns,
                Bar {
                    mode: mode(),
                    ..Bar::default()
                },
            );
            let bare = bar_of(
                columns,
                Bar {
                    mode: mode(),
                    ..plain_bar()
                },
            );
            assert_eq!(unpainted(&painted), bare, "{columns}");
            let opened = painted.matches(KEY).count() + painted.matches(QUIT_KEY).count();
            assert_eq!(opened, painted.matches(RESET).count(), "{columns}");
        }
    }
    assert_eq!(bar_of(3, Bar::default()), " ↑…");
    assert_eq!(bar_of(4, Bar::default()), format!(" {}…", cyan("↑↓")));
    // The narrowest form, cut.
    let bare = bar_of(69, plain_bar());
    let tab = ksp_base::js::Units::new(&bare).index_of("tab", 0).expect("tab");
    assert!(bar_of(tab + 3, Bar::default()).ends_with("  ta…"));
    assert!(bar_of(tab + 4, Bar::default()).ends_with(&format!("  {}…", cyan("tab"))));
}

#[test]
fn a_question_a_note_and_an_input_stay_plain() {
    let with = |mode: Option<Mode>, note: &'static str| {
        bar_of(
            80,
            Bar {
                mode,
                note,
                ..Bar::default()
            },
        )
    };
    let prompt = Mode::Prompt {
        bottom: " q v esc: ".into(),
        number: 1,
    };
    assert_eq!(with(Some(prompt), ""), " q v esc: ");
    assert_eq!(with(None, "v q"), " v q");
    assert_eq!(with(Some(a_box()), "v q"), " v q");
    let search = Mode::Search {
        id: None,
        bottom: " / q▌".into(),
        hint: None,
    };
    assert_eq!(with(Some(search), ""), " / q▌");
}

// The line under the list: the counts of the targets that are up and down, after the range of a list that scrolls.
const GREEN: &str = "\u{1b}[32m";
const RED: &str = "\u{1b}[31m";

// A screen of `count` targets of which the first `down` are DOWN and all others UP.
#[derive(Clone, Copy)]
struct Counted {
    count: usize,
    down: usize,
    columns: usize,
    color: bool,
    selected: usize,
}

const COUNTED: Counted = Counted {
    count: 23,
    down: 2,
    columns: 80,
    color: false,
    selected: 11,
};

impl Counted {
    fn state(self) -> State {
        let mut s = State::new("default", self.color);
        s.set_targets(&many(self.count));
        for i in 0..self.count {
            let event = if i < self.down { "target_down" } else { "target_up" };
            entry(&mut s, json!({"event": event, "target": format!("web{}", i + 1)}));
        }
        s.focus_next();
        s.table_sel = self.selected.min(self.count.saturating_sub(1));
        s
    }

    fn under(self) -> String {
        screen(&mut self.state(), self.columns, 30)[2 + self.count.min(10)].clone()
    }
}

fn three(down: usize) -> Counted {
    Counted {
        count: 3,
        down,
        selected: 0,
        ..COUNTED
    }
}

fn wide(columns: usize) -> Counted {
    Counted { columns, ..COUNTED }
}

#[test]
fn the_line_under_a_list_that_scrolls_has_the_range_then_the_counts() {
    assert_eq!(COUNTED.under(), count_line(" 3-12 of 23 · 21 up · 2 down ", 80));
}

#[test]
fn the_line_under_a_list_that_fits_has_the_counts_without_a_range() {
    assert_eq!(three(1).under(), count_line(" 2 up · 1 down ", 80));
    assert_eq!(three(0).under(), count_line(" 3 up · 0 down ", 80));
    assert_eq!(three(3).under(), count_line(" 0 up · 3 down ", 80));
}

#[test]
fn skipped_opening_and_warn_are_neither_up_nor_down_under_the_list() {
    let mut s = build(&many(6), &NONE);
    let events = [
        "target_up",
        "target_down",
        "target_skipped",
        "target_opening",
        "target_warn",
    ];
    for (i, event) in events.into_iter().enumerate() {
        entry(
            &mut s,
            json!({"event": event, "target": format!("web{}", i + 1), "message": "x"}),
        );
    }
    let lines = screen(&mut s, 100, 30);
    assert_eq!(
        lines[0],
        " ksproxy  default  running  6 targets: 1 up, 1 down, 1 skipped, 1 with a warning, 1 opening"
    );
    assert_eq!(lines[8], count_line(" 1 up · 1 down ", 100));
}

#[test]
fn the_counts_under_the_list_follow_a_target_that_goes_down_and_comes_back() {
    let mut s = three(0).state();
    let under = |s: &mut State| screen(s, 80, 30)[5].clone();
    entry(
        &mut s,
        json!({"event": "target_down", "target": "web2", "message": "gone"}),
    );
    assert_eq!(under(&mut s), count_line(" 2 up · 1 down ", 80));
    entry(&mut s, json!({"event": "target_recovered", "target": "web2"}));
    assert_eq!(under(&mut s), count_line(" 3 up · 0 down ", 80));
}

#[test]
fn a_narrow_window_drops_the_up_count_then_the_range_and_then_cuts() {
    let at = |columns| wide(columns).under();
    assert_eq!(at(29), " 3-12 of 23 · 21 up · 2 down ");
    assert_eq!(at(28), count_line(" 3-12 of 23 · 2 down ", 28));
    assert_eq!(at(21), " 3-12 of 23 · 2 down ");
    assert_eq!(at(20), count_line(" 2 down ", 20));
    assert_eq!(at(8), " 2 down ");
    assert_eq!(at(7), " 2 dow…");
    let fits = |columns| Counted { columns, ..three(1) }.under();
    assert_eq!(fits(15), " 2 up · 1 down ");
    assert_eq!(fits(14), count_line(" 1 down ", 14));
}

#[test]
fn with_colour_up_is_green_and_down_is_red_when_above_0() {
    let colored = |one: Counted| Counted { color: true, ..one }.under();
    assert_eq!(
        colored(COUNTED),
        format!(" 3-12 of 23 · {GREEN}21 up{RESET} · {RED}2 down{RESET} {}", line(51))
    );
    assert_eq!(colored(three(0)), format!(" {GREEN}3 up{RESET} · 0 down {}", line(65)));
    assert_eq!(colored(three(3)), format!(" 0 up · {RED}3 down{RESET} {}", line(65)));
    assert_eq!(
        colored(wide(28)),
        format!(" 3-12 of 23 · {RED}2 down{RESET} {}", line(7))
    );
    // A count that the cut touched stays plain.
    assert_eq!(colored(wide(7)), " 2 dow…");
}

#[test]
fn the_line_under_the_list_is_as_wide_as_the_columns_with_and_without_colour() {
    for columns in 10..=140 {
        for (count, down, selected) in [(23, 2, 11), (23, 23, 22), (23, 0, 0), (3, 1, 0)] {
            let one = Counted {
                count,
                down,
                selected,
                columns,
                color: false,
            };
            let plain_line = one.under();
            let painted = Counted { color: true, ..one }.under();
            assert_eq!(places_in(&plain_line), columns, "{columns}: {plain_line}");
            assert_eq!(without_colour(&painted), plain_line, "{columns}");
            assert!(plain_line.contains(&format!("{down} down")), "{columns}: {plain_line}");
        }
    }
}

#[test]
fn a_hidden_table_and_a_screen_without_targets_have_the_plain_line() {
    let mut s = COUNTED.state();
    s.toggle_table();
    assert_eq!(screen(&mut s, 80, 30)[1], line(80));
    assert_eq!(screen(&mut build(&[], &NONE), 40, 8)[1], line(40));
}

fn of_kind(kinds: &[&str]) -> Vec<ChosenName> {
    kinds
        .iter()
        .enumerate()
        .map(|(i, kind)| chosen(&format!("t{}", i + 1), kind, "d"))
        .collect()
}

#[test]
fn the_logo_stands_before_the_letters_and_a_kind_without_one_has_a_blank() {
    let s = build(&of_kind(&["ssh", "kube", "cmd", "fwd"]), &NONE);
    assert_eq!(
        table_lines(&s.targets, -1, 80, false, None, &s.targets),
        [
            " KIND     STATUS    NAME  DESCRIPTION  ALLOWED".to_owned(),
            format!(" {SSH}  ssh             t1    d"),
            format!(" {}  kube            t2    d", logo_of("kube")),
            "    cmd             t3    d".to_owned(),
            format!(" {}  fwd             t4    d", logo_of("fwd")),
        ]
    );
}

#[test]
fn the_column_of_an_own_kind_stands_in_line_without_any_logo_in_the_list() {
    let s = build(&of_kind(&["cmd"]), &NONE);
    assert_eq!(
        table_lines(&s.targets, -1, 80, false, None, &s.targets)[1],
        "    cmd            t1    d"
    );
}

// An own kind has no sign, also when its name is the start of a label with a sign, or starts with one.
#[test]
fn an_own_kind_whose_name_is_near_that_of_a_kind_with_a_sign_has_a_blank() {
    let s = build(&of_kind(&["ss", "kub", "sshx", "ssh", "p", "esx"]), &NONE);
    let lines = table_lines(&s.targets, -1, 80, false, None, &s.targets);
    assert_eq!(
        lines[1..],
        [
            "    ss              t1    d".to_owned(),
            "    kub             t2    d".to_owned(),
            "    sshx            t3    d".to_owned(),
            format!(" {SSH}  ssh             t4    d"),
            "    p               t5    d".to_owned(),
            "    esx             t6    d".to_owned(),
        ]
    );
}

#[test]
fn the_status_keeps_its_colour_after_a_logo_of_two_code_units() {
    let mut s = build(&of_kind(&["http", "ssh", "mcp"]), &NONE);
    for (target, event) in [("t1", "target_up"), ("t2", "target_down"), ("t3", "target_up")] {
        entry(&mut s, json!({"event": event, "target": target}));
    }
    let lines = table_lines(&s.targets, -1, 80, true, None, &s.targets);
    let [http, mcp] = [logo_of("http"), logo_of("mcp")];
    assert_eq!(lines[1], format!(" {http}  http  {GREEN}UP{RESET}        t1    d"));
    assert_eq!(lines[2], format!(" {SSH}  ssh   {RED}DOWN{RESET}      t2    d"));
    assert_eq!(lines[3], format!(" {mcp}  mcp   {GREEN}UP{RESET}        t3    d"));
}

fn private(line: &str) -> bool {
    line.chars()
        .any(|c| matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{FFFFD}' | '\u{100000}'..='\u{10FFFD}'))
}

#[test]
fn the_logos_stand_only_in_the_list_of_targets_and_no_line_is_too_wide() {
    let mut kinds: Vec<&str> = LOGOS.iter().map(|(kind, _)| *kind).collect();
    kinds.push("cmd");
    for count in [0, 1, 3, 10, 11, 23] {
        let targets: Vec<ChosenName> = (0..count)
            .map(|i| {
                chosen(
                    &format!("target{}", i + 1),
                    kinds[i % kinds.len()],
                    "a long description of it",
                )
            })
            .collect();
        let mut s = build(&targets, &["10:00:00  ssh  web1  ok"]);
        for i in 0..count {
            let event = if i % 3 == 0 { "target_down" } else { "target_up" };
            entry(&mut s, json!({"event": event, "target": format!("target{}", i + 1)}));
        }
        s.focus = Focus::Table;
        s.table_sel = count / 2;
        for columns in 10..=140 {
            for color in [false, true] {
                s.color = color;
                let lines = screen(&mut s, columns, 30);
                for line in &lines {
                    assert!(
                        places_in(&without_colour(line)) <= columns,
                        "{count} targets, {columns}: {line}"
                    );
                }
                let with_logo = lines.iter().filter(|line| private(line)).count();
                // At 10 columns or more every row in view keeps its logo.
                let list = lines.iter().skip(2).take(count.min(10));
                assert_eq!(with_logo, list.filter(|line| private(line)).count());
                assert!(count == 0 || private(&lines[2]));
            }
        }
    }
}

#[test]
fn every_logo_takes_one_place() {
    // The width of the column of the kinds is taken without building its texts: every sign has one place.
    for (_, glyph) in LOGOS_OF_KINDS.into_iter().chain(LOGOS) {
        assert_eq!(places_in(glyph), 1);
        assert_eq!(glyph.chars().count(), 1);
    }
}

// The quoted text after `name: ` on a line of its own.
fn field<'a>(file: &'a str, name: &str) -> Option<&'a str> {
    let start = format!("{name}: '");
    let found = file
        .lines()
        .find_map(|line| ksp_base::js::trim(line).strip_prefix(&start))?;
    found.split('\'').next()
}

// Every .js file below a folder.
fn scripts(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            scripts(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "js") {
            found.push(path);
        }
    }
}

// The word `glyph` in a line that is no comment.
fn says_glyph(line: &str) -> bool {
    let part = |sign: Option<char>| sign.is_some_and(|sign| sign.is_alphanumeric() || sign == '_');
    !ksp_base::js::trim_start(line).starts_with("//")
        && line
            .match_indices("glyph")
            .any(|(at, word)| !part(line[..at].chars().next_back()) && !part(line[at + word.len()..].chars().next()))
}

// The signs of src/icons.js: each name of ICON_NAMES and its sign.
fn icons(src: &str) -> std::collections::BTreeMap<String, String> {
    let text = std::fs::read_to_string(format!("{src}/kinds/icons.js")).expect("src/kinds/icons.js");
    let part = |from: &str, to: &str| {
        let (_, rest) = text
            .split_once(from)
            .unwrap_or_else(|| panic!("src/kinds/icons.js has no {from}"));
        rest.split_once(to).expect("its end").0.to_owned()
    };
    let first = part("const FIRST = 0x", ";");
    let first = u32::from_str_radix(&first, 16).expect("the first code");
    assert!(
        text.contains("ICON_NAMES.map((name, i) => [name, String.fromCodePoint(FIRST + i)])"),
        "src/kinds/icons.js gives its signs another way"
    );
    let names = part("export const ICON_NAMES = Object.freeze([", "]");
    let names = names.split(',').map(ksp_base::js::trim).filter(|name| !name.is_empty());
    let sign = |at: usize| char::from_u32(first + at as u32).expect("a sign").to_string();
    names
        .enumerate()
        .map(|(at, name)| (name.trim_matches('\'').to_owned(), sign(at)))
        .collect()
}

#[test]
fn the_table_of_logos_holds_just_those_of_src() {
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src");
    let icons = icons(src);
    let sign = |name: &str| icons.get(name).unwrap_or_else(|| panic!("no icon {name}")).clone();
    let mut declared = std::collections::BTreeMap::new();
    let mut files = Vec::new();
    scripts(std::path::Path::new(&format!("{src}/kinds")), &mut files);
    for path in files {
        let file = std::fs::read_to_string(&path).expect("a file");
        for line in file.lines().filter(|line| says_glyph(line)) {
            // The engines hand on the sign that a kind gave them. Any other way to write it fails here.
            if ksp_base::js::trim(line) == "glyph: spec.glyph," {
                continue;
            }
            let name = ksp_base::js::trim(line)
                .strip_prefix("glyph: ICONS.")
                .and_then(|rest| rest.strip_suffix(','));
            let name = name.unwrap_or_else(|| panic!("{path:?}: a sign that this test cannot read: {line}"));
            let label = field(&file, "label").unwrap_or_else(|| panic!("{path:?}: a sign without a label"));
            assert!(declared.insert(label.to_owned(), sign(name)).is_none(), "{label}");
        }
    }
    let audit = std::fs::read_to_string(format!("{src}/log/audit.js")).expect("src/log/audit.js");
    assert!(
        audit.lines().any(|line| line == "export const PORT_GLYPH = ICONS.fwd;"),
        "PORT_GLYPH"
    );
    declared.insert(field_of_export(&audit, "PORT_KIND"), sign("fwd"));
    let table: std::collections::BTreeMap<String, String> = LOGOS_OF_KINDS
        .iter()
        .map(|(label, glyph)| ((*label).to_owned(), (*glyph).to_owned()))
        .collect();
    assert_eq!(table, declared, "the table of signs is not that of src");
    assert_eq!(LOGOS_OF_KINDS.len(), table.len(), "a label stands twice");
    let mut signs: Vec<&String> = table.values().collect();
    let mut named: Vec<&String> = icons.values().collect();
    signs.sort();
    named.sort();
    assert_eq!(signs, named, "each icon of src/kinds/icons.js has one label");
}

fn field_of_export(file: &str, name: &str) -> String {
    let start = format!("export const {name} = '");
    let found = file.lines().find_map(|line| line.strip_prefix(&start));
    let found = found.and_then(|rest| rest.split('\'').next());
    found.expect("an export").to_owned()
}
