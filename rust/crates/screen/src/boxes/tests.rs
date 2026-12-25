use super::*;
use crate::state::State;
use crate::view::{BoxView, RESET, REVERSE, Size, box_over, screen_lines, wrap_text};
use ksp_base::{answers, js, time};
use ksp_inventory::inventory::validate_inventory;
use ksp_start::table::ChosenName;
use serde_json::{Value, json};
use std::cell::RefCell;

const TS: &str = "2026-01-02T03:04:05.000Z";
const EVIL: &str = "x\u{1b}[2Jy\u{1b}]0;title\u{7}z\rw";
const EVIL_OUT: &str = "x\\u001b[2Jy\\u001b]0;title\\u0007z\\u000dw";

// A box shows the local time of TS.
fn local_time() -> String {
    let at = time::local(time::date_ms(&TS.into()).expect("a date"));
    format!("{:02}:{:02}:{:02}", at.hour, at.minute, at.second)
}

fn object(value: Value) -> ksp_base::Object {
    value.as_object().expect("an object").clone()
}

fn row_of(value: &Value) -> Row {
    Row {
        id: value["id"].as_u64().unwrap_or_default(),
        text: value["text"].as_str().unwrap_or_default().to_owned(),
        entry: value["entry"].as_object().cloned(),
        said: value["said"].as_object().cloned(),
        project: value["project"].as_str().map(str::to_owned),
        paint: None,
        marker: false,
        earlier: value["earlier"] == true,
    }
}

fn boxed(row: &Row) -> Content {
    row_box(row, &ksp_kinds::all(), false, None)
}

fn lines_of(row: &Row) -> Vec<String> {
    boxed(row).lines
}

fn call(extra: Value) -> Value {
    let mut entry = object(json!({
        "ts": TS, "kind": "ssh", "target": "web1", "decision": "allowed",
        "callId": "aaaaaaaaaaaaaaaa", "command": "uptime",
    }));
    entry.extend(object(extra));
    entry.into()
}

fn row(id: u64, entry: Value) -> Row {
    Row {
        id,
        text: format!(" {id} row"),
        entry: Some(object(entry)),
        ..Row::default()
    }
}

fn result(title: &str, lines: &[&str]) -> Content {
    Content {
        title: title.to_owned(),
        lines: lines.iter().map(|&line| line.to_owned()).collect(),
    }
}

fn title(name: &str) -> String {
    format!("aaaaaaaa  {}  ssh  {name}", local_time())
}

fn has(lines: &[String], line: &str) -> bool {
    lines.iter().any(|one| one == line)
}

#[test]
fn row_box_answers_as_node() {
    let kinds = ksp_kinds::all();
    answers::check("start-screen.boxes", "rowBox", |args| {
        let several = args.get(1).is_some_and(|options| options["several"] == true);
        let got = row_box(&row_of(&args[0]), &kinds, several, None);
        // The recording was made in UTC.
        let title = got.title.replace(&local_time(), "03:04:05");
        Ok(json!({"title": title, "lines": got.lines}))
    });
}

fn status_word(status: &Value) -> Option<&'static str> {
    ["UP", "DOWN", "SKIPPED", "WARN", "OPENING"]
        .into_iter()
        .find(|word| status == word)
}

fn target_of(value: &Value) -> Target {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    Target {
        status: status_word(&value["status"]),
        reason: text("reason"),
        description: text("description"),
        count: text("count"),
        kind: text("kind"),
        name: text("name"),
        ..Target::default()
    }
}

fn item_of_value(value: &Value) -> Option<Item> {
    (!value.is_null()).then(|| Item {
        kind: value["kind"].as_str().unwrap_or_default().to_owned(),
        base: None,
        target: value["target"].as_object().cloned(),
        raw: value["raw"].as_object().cloned(),
        forward: value["forward"].as_str().map(str::to_owned),
    })
}

#[test]
fn target_box_answers_as_node() {
    answers::check("start-screen.boxes", "targetBox", |args| {
        // A status that no target of the port can have, such as a text with escape codes.
        let status = &args[0]["status"];
        if status.is_string() && status_word(status).is_none() {
            let mut got = target_box(&target_of(&args[0]), item_of_value(&args[1]).as_ref());
            got.lines[0] = format!("status: {}", sanitize(status.as_str().unwrap_or_default()));
            return Ok(json!({"title": got.title, "lines": got.lines}));
        }
        let got = target_box(&target_of(&args[0]), item_of_value(&args[1]).as_ref());
        Ok(json!({"title": got.title, "lines": got.lines}))
    });
}

fn sanitize(text: &str) -> String {
    ksp_base::text::sanitize_for_terminal(text)
}

// The inventories of test/web-fixtures.js, as the part web keeps them.
fn fixtures() -> Value {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/tests/data/fixtures.json");
    js::parse(&std::fs::read_to_string(file).expect("the fixtures")).expect("JSON")
}

// `targetsOf` of test/web-fixtures.js.
fn items(raw: &Value) -> Vec<(String, Item)> {
    let kinds = ksp_kinds::all();
    let inventory = validate_inventory(raw, &kinds).expect("a valid inventory");
    let mut out = Vec::new();
    for kind in kinds.iter() {
        let key = kind.names().key;
        for target in inventory.targets()[key].as_array().expect("a list") {
            let name = target["name"].as_str().expect("a name");
            let item = Item {
                kind: key.to_owned(),
                base: None,
                target: target.as_object().cloned(),
                raw: None,
                forward: inventory.forward_of_target(key, name).map(str::to_owned),
            };
            out.push((name.to_owned(), item));
        }
    }
    out
}

fn item(kind: &str, name: &str) -> Item {
    let all = items(&fixtures()["FULL"]);
    let found = all.into_iter().find(|(n, item)| item.kind == kind && n == name);
    found.expect("the item").1
}

fn named(kind: &str, name: &str, status: &'static str) -> Target {
    Target {
        status: Some(status),
        kind: kind.to_owned(),
        name: name.to_owned(),
        ..Target::default()
    }
}

#[test]
fn a_finished_call() {
    let entry = call(json!({
        "exitCode": 0, "durationMs": 1200, "stdoutBytes": 10, "stderrBytes": 0, "ruleAt": "allow[0]",
        "rule": "uptime", "review": {"reason": "looks fine"},
    }));
    let lines = [
        "status: ok, exit 0, 1.2s",
        "command: uptime",
        "rule: allow[0]",
        "review: looks fine",
        "size: out 10B, err 0B",
    ];
    assert_eq!(boxed(&row(7, entry)), result(&title("web1"), &lines));
}

#[test]
fn the_rule_text_and_the_project() {
    let entry = call(json!({"exitCode": 0, "durationMs": 50, "ruleAt": "allow[1]", "rulesVersion": 3}));
    let seen = RefCell::new(Vec::new());
    let find = |_: &str, target: &Value, _: &Value, _: &str| {
        seen.borrow_mut().push(target.clone());
        Some("df *".to_owned())
    };
    let got = row_box(&row(1, entry), &ksp_kinds::all(), true, Some(&find));
    assert_eq!(got.title, title("default/web1"));
    assert!(has(&got.lines, "rule: allow[1] df *"));
    assert_eq!(*seen.borrow(), [Value::from("web1")]);
    let mut acme = row(2, call(json!({"exitCode": 0, "rule": "uptime"})));
    acme.project = Some("acme".into());
    let got = row_box(&acme, &ksp_kinds::all(), true, None);
    assert_eq!(got.title, title("acme/web1"));
    assert!(has(&got.lines, "rule: uptime"));
}

// The row as start writes it without -v: it ends after the word.
fn state_box(entry: Value, word: &str) -> Vec<String> {
    let mut all = object(json!({"ts": TS, "kind": "mcp", "target": "docs"}));
    all.extend(object(entry));
    let mut row = row(2, all.into());
    row.text = format!("   {}  mcp   docs        {word}", local_time());
    lines_of(&row)
}

#[test]
fn the_row_of_a_down_or_up_line_has_the_reason_also_without_v() {
    let at = local_time();
    let first = |word: &str| format!("{at}  mcp   docs        {word}");
    let down = json!({"event": "target_down", "message": "the MCP server did not answer server/discover"});
    assert_eq!(
        state_box(down, "DOWN"),
        [
            first("DOWN"),
            "reason: the MCP server did not answer server/discover".into()
        ]
    );
    let back = json!({"event": "target_recovered", "message": "the MCP server answers again"});
    assert_eq!(
        state_box(back, "UP"),
        [first("UP"), "reason: the MCP server answers again".into()]
    );
    let up = json!({"event": "target_up", "description": "The docs server", "count": "2 of 3 tools"});
    assert_eq!(
        state_box(up, "UP"),
        [first("UP"), "reason: The docs server, 2 of 3 tools".into()]
    );
    // A row that holds the reason, as start -v writes it, does not say it twice; a row that was cut in it does.
    let gone = json!({"event": "target_down", "message": "no answer from the server"});
    let whole = "DOWN              no answer from the server";
    assert_eq!(state_box(gone.clone(), whole), [first(whole)]);
    let cut = "DOWN              no answer fr…";
    assert_eq!(
        state_box(gone, cut),
        [first(cut), "reason: no answer from the server".into()]
    );
    // Nothing behind the word, no line; a raw code never shows; any other state line has no such line.
    assert_eq!(state_box(json!({"event": "target_up"}), "UP"), [first("UP")]);
    let evil = json!({"event": "target_down", "message": EVIL});
    assert_eq!(state_box(evil, "DOWN")[1], format!("reason: {EVIL_OUT}"));
    let warn = json!({"event": "target_warn", "message": "slow"});
    assert_eq!(state_box(warn, "WARN  slow").len(), 1);
}

#[test]
fn a_started_row_shows_what_it_has_so_far() {
    let got = boxed(&row(8, call(json!({"event": "call_start", "exitCode": 0}))));
    assert_eq!(got, result(&title("web1"), &["status: STARTED", "command: uptime"]));
}

#[test]
fn a_refused_call() {
    let entry = call(json!({"decision": "refused", "reason": "blocked by rule rm *", "command": "rm -rf /srv"}));
    assert_eq!(
        lines_of(&row(9, entry)),
        ["status: DENIED", "command: rm -rf /srv", "reason: blocked by rule rm *"]
    );
}

#[test]
fn a_review_reason_or_model_approved() {
    let review = |review: Value| lines_of(&row(1, call(json!({"exitCode": 0, "review": review}))));
    assert!(has(&review(json!({"reason": "checked"})), "review: checked"));
    assert!(has(&review(json!({})), "review: model approved"));
    assert!(has(&review(json!([])), "review: model approved"));
    for plain in [json!(null), json!("x")] {
        assert!(review(plain).iter().all(|line| !line.starts_with("review")));
    }
}

#[test]
fn exit_codes_and_sizes() {
    let failed = lines_of(&row(1, call(json!({"exitCode": 2, "stderrBytes": 5}))));
    let shown: Vec<_> = failed
        .iter()
        .filter(|line| line.starts_with("status") || line.starts_with("size"))
        .collect();
    assert_eq!(shown, ["status: exit 2", "size: err 5B"]);
    let none = lines_of(&row(2, call(json!({"exitCode": null, "stdoutBytes": "many"}))));
    assert_eq!(none, ["status: exit ?", "command: uptime"]);
    let first = lines_of(&row(3, call(json!({"exitCode": 0, "stdoutBytes": 7}))));
    assert!(has(&first, "size: out 7B"));
    assert!(first.iter().any(|line| line.starts_with("status: ok")));
}

#[test]
fn a_line_that_is_no_call_shows_its_whole_text() {
    let mut started = row(10, json!({"ts": TS, "event": "session_start"}));
    started.text = " session started, all of it   ".into();
    let expected = format!("{}  --  session", local_time());
    assert_eq!(boxed(&started), result(&expected, &["session started, all of it"]));
    let down = json!({"ts": TS, "event": "target_down", "kind": "ssh", "target": "web1", "message": "connection lost"});
    let mut down = row(11, down);
    down.text = " web1 is down: connection lost".into();
    let got = boxed(&down);
    assert_eq!(got.title, format!("{}  ssh  web1", local_time()));
    assert_eq!(got.lines, ["web1 is down: connection lost"]);
}

fn said(id: u64, text: &str) -> Row {
    Row {
        id,
        text: text.to_owned(),
        said: Some(object(
            json!({"ts": TS, "kind": "ssh", "target": "web1", "text": text.trim_start_matches(' ')}),
        )),
        ..Row::default()
    }
}

fn bare(id: u64, text: &str) -> Row {
    Row {
        id,
        text: text.to_owned(),
        ..Row::default()
    }
}

#[test]
fn a_said_line_and_a_row_without_an_entry() {
    let title = format!("{}  ssh  web1", local_time());
    assert_eq!(
        boxed(&said(12, " hello from web1")),
        result(&title, &["hello from web1"])
    );
    assert_eq!(boxed(&bare(13, " just text ")), result("row", &["just text"]));
    assert_eq!(boxed(&bare(15, "")), result("row", &[""]));
    let mut unknown = row(14, json!({"ts": TS, "event": "nothing_known"}));
    unknown.text = " ?".into();
    assert_eq!(boxed(&unknown), result("row", &["?"]));
}

fn raw_signs(content: &Content) -> bool {
    let all = format!("{}\n{}", content.title, content.lines.join("\n"));
    all.contains(['\u{1b}', '\u{7}', '\r'])
}

#[test]
fn a_row_box_never_shows_a_raw_code() {
    let entries = [
        call(
            json!({"command": EVIL, "target": format!("web1{EVIL}"), "exitCode": 1, "review": {"reason": EVIL},
            "rule": EVIL, "stdoutBytes": 1}),
        ),
        call(json!({"decision": "refused", "reason": EVIL, "command": EVIL})),
        call(json!({"event": "call_start", "command": EVIL})),
    ];
    for (i, entry) in entries.iter().enumerate() {
        let mut one = row(i as u64, entry.clone());
        one.text = format!(" {EVIL}");
        assert!(!raw_signs(&boxed(&one)));
    }
    let refused = lines_of(&row(1, entries[1].clone()));
    assert!(has(&refused, &format!("reason: {EVIL_OUT}")));
    assert!(has(&refused, &format!("command: {EVIL_OUT}")));
    assert!(has(
        &lines_of(&row(0, entries[0].clone())),
        &format!("review: {EVIL_OUT}")
    ));
    assert!(!raw_signs(&boxed(&said(5, EVIL))));
    assert_eq!(lines_of(&bare(6, &format!(" {EVIL} "))), [EVIL_OUT]);
    let mut s = State::new("default", false);
    let mut one = row(7, entries[0].clone());
    one.text = format!(" {EVIL}");
    s.add_row(one);
    assert!(!raw_signs(&boxed(s.row_of(7).expect("kept"))));
}

#[test]
fn a_target_box_has_status_reason_description_and_what_is_allowed() {
    let target = Target {
        reason: "connection lost".into(),
        description: "web box".into(),
        count: "3 allowed".into(),
        ..named("ssh", "web1", "DOWN")
    };
    let lines = [
        "status: DOWN",
        "reason: connection lost",
        "description: web box",
        "allowed: 3 allowed",
    ];
    assert_eq!(target_box(&target, None), result("ssh  web1", &lines));
    let fresh = Target {
        status: None,
        ..named("ssh", "web1", "UP")
    };
    assert_eq!(target_box(&fresh, None).lines, ["status: not opened"]);
}

fn chosen(name: &str, description: &str) -> ChosenName {
    ChosenName {
        project: None,
        target: name.to_owned(),
        kind: "ssh".to_owned(),
        description: Some(description.to_owned()),
    }
}

#[test]
fn a_known_target_has_its_fields_and_rules() {
    let mut s = State::new("default", false);
    s.set_targets(&[chosen("web1", "web box")]);
    s.apply_entry(
        &object(json!({"event": "target_up", "target": "web1", "count": "2 allowed"})),
        None,
    );
    let got = target_box(&s.targets[0], Some(&item("ssh", "web1")));
    let lines = [
        "status: UP",
        "description: web box",
        "allowed: 2 allowed",
        "maxOutputKiB: 2048",
        "",
        "allow:",
        "  uptime",
        "  df -h",
        "block:",
        "  rm *",
    ];
    assert_eq!(got.lines, lines);
    let any = items(&json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": "any"}]}));
    let free = target_box(&named("ssh", "web1", "UP"), Some(&any[0].1));
    assert_eq!(free.lines, ["status: UP", "", "allow:", "  any", "block:", "  none"]);
    let mcp = target_box(&named("mcp", "jira", "UP"), Some(&item("mcp", "jira")));
    assert!(has(
        &mcp.lines,
        "  jira_add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\"}"
    ));
    assert!(has(&mcp.lines, "  jira_delete"));
}

#[test]
fn a_target_that_is_not_valid_has_no_rules() {
    let item = Item {
        kind: "ssh".into(),
        base: None,
        target: None,
        raw: Some(object(
            json!({"name": "web1", "host": "web1.example.com", "description": "x", "maxOutputKiB": "bad"}),
        )),
        forward: None,
    };
    let target = Target {
        reason: "no key".into(),
        ..named("ssh", "web1", "SKIPPED")
    };
    assert_eq!(
        target_box(&target, Some(&item)).lines,
        ["status: SKIPPED", "reason: no key", "maxOutputKiB: set"]
    );
}

#[test]
fn no_connection_of_a_target_is_shown() {
    let all = fixtures();
    let found = items(&all["FULL"]);
    assert!(found.len() > 14);
    let mut hidden: Vec<String> = vec!["SECRET-MARK".into()];
    hidden.extend(all["CONNECTION"].as_array().expect("pieces").iter().map(js::to_text));
    for (name, item) in &found {
        let got = target_box(&named(&item.kind, name, "UP"), Some(item));
        let shown = format!("{}\n{}", got.title, got.lines.join("\n"));
        for value in &hidden {
            assert!(!shown.contains(value.as_str()), "{} {name}: {value}", item.kind);
        }
    }
    let http = items(
        &json!({"http": [{"name": "api", "baseUrl": "https://web1.example.com/v1",
        "auth": {"headerName": "X-Key", "headerEnv": "API_KEY"}, "description": "shop api"}]}),
    );
    let secret = Item {
        kind: "http".into(),
        base: None,
        target: http[0].1.target.clone(),
        raw: Some(object(
            json!({"name": "api", "url": "https://192.0.2.9:9200", "host": "db1.example.com",
            "token": "tok-1234", "password": "pw-1234"}),
        )),
        forward: None,
    };
    let target = Target {
        description: "shop api".into(),
        ..named("http", "api", "UP")
    };
    let got = target_box(&target, Some(&secret));
    let shown = format!("{}\n{}", got.title, got.lines.join("\n"));
    for value in [
        "web1.example.com",
        "192.0.2.9",
        "db1.example.com",
        "tok-1234",
        "pw-1234",
        "https://",
    ] {
        assert!(!shown.contains(value), "{value}");
    }
}

#[test]
fn a_target_box_never_shows_a_raw_code() {
    let evil = Target {
        reason: EVIL.into(),
        description: EVIL.into(),
        count: EVIL.into(),
        kind: EVIL.into(),
        name: EVIL.into(),
        status: None,
        ..Target::default()
    };
    let got = target_box(&evil, None);
    assert!(!raw_signs(&got));
    assert!(has(&got.lines, &format!("reason: {EVIL_OUT}")));
    assert!(has(&got.lines, &format!("description: {EVIL_OUT}")));
    let mut s = State::new("default", false);
    let name = format!("web1{EVIL}");
    s.set_targets(&[chosen(&name, EVIL)]);
    s.apply_entry(
        &object(json!({"event": "target_down", "target": name, "message": EVIL})),
        None,
    );
    assert!(!raw_signs(&target_box(&s.targets[0], None)));
}

#[test]
fn the_boxes_on_the_screen_show_no_raw_code() {
    let mut s = State::new("default", false);
    s.set_targets(&[chosen("web1", EVIL)]);
    let mut one = row(1, call(json!({"command": EVIL, "exitCode": 0})));
    one.text = format!(" {EVIL}");
    s.add_row(one);
    let size = Size { columns: 60, rows: 14 };
    let base = screen_lines(&mut s, size);
    let got = boxed(s.row_of(1).expect("kept"));
    let lines: Vec<String> = got.lines.iter().flat_map(|line| wrap_text(line, 50)).collect();
    let over = box_over(
        &base,
        &BoxView {
            title: &got.title,
            lines: &lines,
            scroll: 0,
            close: None,
            width: None,
            grows: false,
        },
        size,
        false,
    );
    for line in &over {
        assert!(
            !line
                .replace(REVERSE, "")
                .replace(RESET, "")
                .contains(['\u{1b}', '\u{7}', '\r'])
        );
    }
    assert!(over.iter().any(|line| line.contains("command: x\\u001b[2Jy")));
}
