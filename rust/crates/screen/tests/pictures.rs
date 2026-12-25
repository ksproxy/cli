//! Random states, drawn by the screen of the Node version (pictures.mjs) and drawn again here, to the letter.

use std::io::Read;

use ksp_base::js;
use ksp_screen::state::{Focus, Mode, Paint, Row, State};
use ksp_screen::term::fit_row;
use ksp_screen::view::{BoxView, Size, box_inner, box_over, box_scroll, screen_lines, wrap_text};
use ksp_start::table::ChosenName;
use serde_json::Value;

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn texts(value: &Value) -> Vec<String> {
    list(value).iter().map(text).collect()
}

fn number(value: &Value) -> i64 {
    value.as_i64().unwrap_or_default()
}

fn size(value: &Value) -> Size {
    Size {
        columns: number(&value["columns"]) as usize,
        rows: number(&value["rows"]) as usize,
    }
}

fn row(value: &Value) -> Row {
    let paint = value.get("paint").map(|paint| Paint {
        at: number(&paint["at"]) as usize,
        len: number(&paint["len"]) as usize,
        code: text(&paint["code"]),
    });
    Row {
        id: number(&value["id"]) as u64,
        text: text(&value["text"]),
        entry: value.get("entry").and_then(Value::as_object).cloned(),
        paint,
        ..Row::default()
    }
}

fn make_move(s: &mut State, step: &Value) {
    let arg = &step[1];
    match step[0].as_str().unwrap_or_default() {
        "moveLog" => s.move_log(number(arg)),
        "moveTable" => s.move_table(number(arg)),
        "setFollow" => s.set_follow(arg == &Value::Bool(true)),
        "selectIdStart" => {
            s.select_id_start(&text(arg));
        }
        "toggleTable" => s.toggle_table(),
        _ => s.focus_next(),
    }
}

fn mode(value: &Value) -> Option<Mode> {
    let bottom = text(&value["bottom"]);
    Some(match value["type"].as_str()? {
        "box" => Mode::Box {
            of: ksp_screen::state::BoxOf::Row(0),
            scroll: 0,
            keys: value["keys"].as_str().map(str::to_owned),
        },
        "search" => Mode::Search {
            id: None,
            bottom,
            hint: None,
        },
        _ => Mode::Confirm {
            bottom,
            yes: ksp_screen::state::Confirm::Quit,
        },
    })
}

#[test]
fn random_states_are_drawn_as_node_draws_them() {
    let mut all = String::new();
    let data = include_bytes!("pictures.jsonl.gz");
    flate2::read::GzDecoder::new(data.as_slice())
        .read_to_string(&mut all)
        .expect("the pictures");
    let mut count = 0;
    for line in all.lines() {
        let case = js::parse(line).expect("a picture");
        let mut s = State::new(&text(&case["label"]), case["color"] == true);
        let chosen: Vec<ChosenName> = list(&case["chosen"])
            .iter()
            .map(|one| ChosenName {
                project: one["project"].as_str().map(str::to_owned),
                target: text(&one["target"]),
                kind: text(&one["kind"]),
                description: Some(text(&one["description"])),
            })
            .collect();
        s.set_targets(&chosen);
        for one in list(&case["entries"]) {
            let entry = one[0].as_object().expect("an entry");
            s.apply_entry(entry, one[1].as_str());
        }
        let rows = list(&case["rows"]);
        let half = number(&case["half"]) as usize;
        for one in &rows[..half] {
            s.add_row(row(one));
        }
        let set = &case["set"];
        s.focus = if set["focus"] == "table" {
            Focus::Table
        } else {
            Focus::Log
        };
        s.note = text(&set["note"]);
        s.mode = mode(&set["mode"]);
        s.hide_table = set["hideTable"] == true;
        s.search = text(&set["search"]);
        list(&case["moves"]).iter().for_each(|step| make_move(&mut s, step));
        for one in &rows[half..] {
            s.add_row(row(one));
        }
        list(&case["later"]).iter().for_each(|step| make_move(&mut s, step));
        s.can_secret = if case["canSecret"] == true {
            Some(|_| true)
        } else {
            Some(|_| false)
        };
        screen_lines(&mut s, size(&case["first"]));
        list(&case["again"]).iter().for_each(|step| make_move(&mut s, step));
        let drawn = screen_lines(&mut s, size(&case["size"]));
        assert_eq!(drawn, texts(&case["lines"]), "picture {count}: {line}");
        assert_eq!(s.top as i64, number(&case["top"]), "the top of picture {count}: {line}");
        if let Some(boxed) = case.get("box") {
            let size = size(&case["size"]);
            let inner = box_inner(size.columns);
            let wrapped: Vec<String> = texts(&boxed["raw"])
                .iter()
                .flat_map(|line| wrap_text(line, inner))
                .collect();
            let scroll = box_scroll(number(&boxed["scroll"]), wrapped.len(), size.rows);
            let color = case["color"] == true;
            let title = text(&boxed["title"]);
            let shown = BoxView {
                title: &title,
                lines: &wrapped,
                scroll: scroll as i64,
                close: None,
                width: None,
            };
            let over = box_over(&drawn, &shown, size, color);
            assert_eq!(over, texts(&case["over"]), "the box of picture {count}: {line}");
        }
        let columns = size(&case["size"]).columns;
        for one in list(&case["dirty"]) {
            assert_eq!(
                fit_row(&text(&one[0]), columns),
                text(&one[1]),
                "picture {count}: {one}"
            );
            assert_eq!(
                fit_row(&text(&one[0]), number(&one[2]) as usize),
                text(&one[3]),
                "picture {count}: {one}"
            );
        }
        let written: Vec<String> = drawn.iter().map(|line| fit_row(line, columns)).collect();
        assert_eq!(written, texts(&case["written"]), "as written, picture {count}: {line}");
        count += 1;
    }
    assert_eq!(count, 1500);
}
