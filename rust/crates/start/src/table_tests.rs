//! test/start-table.test.js, case by case (CASES-rows.md), and rows that the JavaScript drew of random targets and
//! entries (tests/data/table_random.jsonl.gz: makeStartTable of src/start-table.js).

use std::io::Read;
use std::sync::{Arc, Mutex};

use ksp_base::js;
use serde_json::{Value, json};

use super::*;

const TS: &str = "2026-11-20T12:18:40.000Z";

fn name(project: Option<&str>, target: &str, kind: &str, description: Option<&str>) -> ChosenName {
    ChosenName {
        project: project.map(Into::into),
        target: target.into(),
        kind: kind.into(),
        description: description.map(Into::into),
    }
}

fn targets() -> Vec<ChosenName> {
    vec![
        name(None, "shop-live", "my", Some("Shop database, read only")),
        name(None, "jira", "mcp", Some("Jira")),
        name(None, "confluence", "mcp", Some("Confluence")),
        name(None, "grafana", "http", Some("Dashboards")),
    ]
}

fn one(targets: &[ChosenName]) -> StartTable {
    StartTable::new(targets, &[None], false)
}

fn entry(event: &str, kind: &str, target: &str, extra: Value) -> Object {
    let mut entry = json!({"ts": TS, "event": event, "kind": kind, "target": target});
    let object = entry.as_object_mut().unwrap();
    object.extend(extra.as_object().unwrap().clone());
    object.clone()
}

fn row(table: &StartTable, event: &str, kind: &str, target: &str, extra: Value) -> String {
    table.row(&entry(event, kind, target, extra), None, None, false)
}

type Written = Arc<Mutex<Vec<String>>>;

fn writer(written: &Written) -> impl Fn(&str) + Send + Sync + use<> {
    let written = written.clone();
    move |text: &str| written.lock().unwrap().push(text.to_owned())
}

fn taken(written: &Written) -> Vec<String> {
    std::mem::take(&mut *written.lock().unwrap())
}

fn pad(text: &str, spaces: usize) -> String {
    format!("{text}{}", " ".repeat(spaces))
}

async fn finished(table: &StartTable) -> Vec<String> {
    let written = Written::default();
    table.finish(None, &writer(&written)).await;
    taken(&written)
}

#[tokio::test]
async fn the_table_of_the_opening() {
    let table = one(&targets());
    assert!(!table.running());
    let header = table.header(None);
    assert_eq!(
        header.as_deref(),
        Some("KIND  STATUS   NAME        DESCRIPTION               ALLOWED")
    );
    assert_eq!(table.header(None), None, "once");
    assert!(table.running());
    let up = json!({"description": "Shop database, read only", "count": "6 rules"});
    assert_eq!(
        row(&table, "target_up", "mysql", "shop-live", up),
        "my    UP       shop-live   Shop database, read only  6 rules"
    );
    assert_eq!(
        row(&table, "target_up", "mcp", "jira", json!({"count": "10 of 63 tools"})),
        "mcp   UP       jira        Jira                      10 of 63 tools"
    );
    let skipped = json!({"message": "SHOP_GRAFANA_TOKEN is not set"});
    assert_eq!(
        row(&table, "target_skipped", "http", "grafana", skipped),
        "http  SKIPPED  grafana     Dashboards                SHOP_GRAFANA_TOKEN is not set"
    );
    let warn = "allow[1]: the MCP server does not list the tool missing";
    assert_eq!(
        row(&table, "target_warn", "mcp", "jira", json!({"message": warn})),
        pad("mcp   WARN     jira", 34) + warn
    );
    assert_eq!(
        row(
            &table,
            "target_review",
            "mcp",
            "jira",
            json!({"message": "reviewer ops, accepts low"})
        ),
        pad("mcp   REVIEW   jira", 34) + "reviewer ops, accepts low"
    );
    assert_eq!(
        row(
            &table,
            "target_opening",
            "mcp",
            "confluence",
            json!({"message": "Confluence"})
        ),
        "mcp   OPENING  confluence  Confluence"
    );
    let text = format!("open this address in a browser to log in: {}", "x".repeat(300));
    assert_eq!(
        table.said("mcp", "jira", &text, None, None),
        format!("mcp            jira        {text}")
    );
    assert_eq!(finished(&table).await, ["\n3 targets: 2 up, 1 skipped\n\n"]);
    assert!(!table.running());
}

#[test]
fn a_target_that_the_table_does_not_know_has_no_description_and_no_count_no_last_column() {
    let table = one(&targets());
    table.header(None);
    assert_eq!(
        row(&table, "target_up", "mcp", "other", json!({})),
        "mcp   UP       other"
    );
    // Whatever stands there as the count is shown as text.
    let number = row(&table, "target_up", "mcp", "other", json!({"count": 3}));
    assert_eq!(number, pad("mcp   UP       other", 33) + "3");
    // A kind that is no text, and an event that has no line.
    let odd = entry("target_up", "mcp", "other", json!({"kind": 1}));
    assert_eq!(table.row(&odd, None, None, false), "--    UP       other");
    assert_eq!(row(&table, "nothing", "mcp", "other", json!({})), "");
}

#[tokio::test]
async fn the_summary_of_one_target_and_none_when_nothing_is_up() {
    let table = one(&targets()[..1]);
    table.header(None);
    row(&table, "target_up", "mysql", "shop-live", json!({"count": "6 rules"}));
    assert_eq!(finished(&table).await, ["\n1 target: 1 up\n\n"]);
    let none = one(&targets()[..2]);
    none.header(None);
    row(&none, "target_skipped", "mysql", "shop-live", json!({"message": "no"}));
    row(
        &none,
        "target_warn",
        "mcp",
        "jira",
        json!({"message": "allow[0]: a warning"}),
    );
    row(&none, "target_skipped", "mcp", "jira", json!({"message": "no"}));
    assert!(finished(&none).await.is_empty());
}

#[tokio::test]
async fn the_summary_counts_the_rows_on_the_screen() {
    let chosen: Vec<ChosenName> = ["a", "b", "c", "d", "e", "f"]
        .iter()
        .map(|target| name(None, target, "live", None))
        .collect();
    let table = one(&chosen);
    table.header(None);
    let events = [
        ("target_up", "a"),
        ("target_warn", "b"),
        ("target_warn", "b"),
        ("target_skipped", "c"),
        ("target_warn", "d"),
        ("target_up", "d"),
        ("target_warn", "d"),
        ("target_review", "d"),
        ("target_warn", "e"),
        ("target_skipped", "e"),
        ("target_opening", "f"),
    ];
    for (event, target) in events {
        row(&table, event, "live", target, json!({"message": "text"}));
    }
    assert_eq!(
        finished(&table).await,
        ["\n5 targets: 2 up, 1 with a warning, 2 skipped\n\n"]
    );
    let warned = one(&[name(None, "w", "live", None)]);
    warned.header(None);
    row(
        &warned,
        "target_warn",
        "live",
        "w",
        json!({"message": "opened with a warning"}),
    );
    assert_eq!(finished(&warned).await, ["\n1 target: 1 with a warning\n\n"]);
}

#[test]
fn a_said_line_is_cut_only_at_a_width_that_is_given() {
    let table = one(&targets());
    table.header(None);
    let text = format!("stderr: {}", "x".repeat(100));
    let head = "mcp            jira        ";
    let cut = table.said("mcp", "jira", &text, None, Some(60));
    assert_eq!(cut, format!("{head}stderr: {}…", "x".repeat(60 - head.len() - 9)));
    assert_eq!(js::len(&cut), 60);
    assert_eq!(
        table.said("mcp", "jira", "stderr: a\u{1b}[2Jb", None, Some(60)),
        format!("{head}stderr: a\\u001b[2Jb")
    );
    assert_eq!(table.said("mcp", "jira", &text, None, None), format!("{head}{text}"));
}

#[test]
fn without_a_description_there_is_no_column_for_it() {
    let table = one(&[name(None, "web1", "ssh", None)]);
    assert_eq!(table.header(None).as_deref(), Some("KIND  STATUS   NAME  ALLOWED"));
    assert_eq!(
        row(
            &table,
            "target_up",
            "ssh",
            "web1",
            json!({"count": "everything allowed"})
        ),
        "ssh   UP       web1  everything allowed"
    );
    assert_eq!(
        row(&table, "target_opening", "ssh", "web1", json!({"message": ""})),
        "ssh   OPENING  web1"
    );
    assert_eq!(
        table.said("ssh", "web1", "hello", None, None),
        "ssh            web1  hello"
    );
}

#[test]
fn a_long_name_and_description_are_cut_at_40_and_a_wide_sign_counts_two() {
    let long = format!("n{}", "a".repeat(50));
    let description = "d".repeat(45);
    let table = one(&[
        name(None, &long, "loc", Some(&description)),
        name(None, "x", "loc", Some("数据库")),
    ]);
    let header = format!("{}{}ALLOWED", pad("KIND  STATUS   NAME", 38), pad("DESCRIPTION", 31));
    assert_eq!(table.header(None), Some(header));
    assert_eq!(
        row(&table, "target_up", "local", &long, json!({"count": "1 rule"})),
        format!("loc   UP       n{}…  {}…  1 rule", "a".repeat(38), "d".repeat(39))
    );
    assert_eq!(
        row(&table, "target_up", "local", "x", json!({"count": "2 rules"})),
        format!("{}{}2 rules", pad("loc   UP       x", 41), pad("数据库", 36))
    );
}

#[test]
fn marks_and_tags_take_no_place() {
    let marks = "Cafe\u{301} cre\u{300}me bru\u{302}le\u{301}e";
    let flag = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f} \u{2764}\u{fe0f}";
    let old = "\u{10330}\u{10331}\u{10332}";
    let table = one(&[
        name(None, "a", "loc", Some(marks)),
        name(None, "b", "loc", Some(flag)),
        name(None, "c", "loc", Some(old)),
    ]);
    let header = pad("KIND  STATUS   NAME  DESCRIPTION", 8) + "ALLOWED";
    assert_eq!(table.header(None), Some(header));
    let up = |target| row(&table, "target_up", "local", target, json!({"count": "1 rule"}));
    assert_eq!(up("a"), format!("loc   UP       a     {marks}  1 rule"));
    assert_eq!(up("b"), pad(&format!("loc   UP       b     {flag}"), 14) + "1 rule");
    assert_eq!(up("c"), pad(&format!("loc   UP       c     {old}"), 16) + "1 rule");
}

#[test]
fn a_row_is_cleaned_cut_and_coloured_and_the_header_is_never_coloured() {
    let table = one(&[name(None, "web1", "ssh", Some("Web\u{1b}[31m"))]);
    assert_eq!(table.header(Some(20)).as_deref(), Some("KIND  STATUS   NAME…"));
    let up = entry("target_up", "ssh", "web1", json!({"count": "1\u{7} rule"}));
    assert_eq!(
        table.row(&up, None, None, true),
        "ssh   \u{1b}[32mUP\u{1b}[0m       web1  Web\\u001b[31m  1\\u0007 rule"
    );
    let skipped = entry("target_skipped", "ssh", "web1", json!({"message": "x".repeat(100)}));
    assert_eq!(
        table.row(&skipped, None, Some(40), false),
        format!("ssh   SKIPPED  web1  Web\\u001b[31m  {}…", "x".repeat(3))
    );
}

#[tokio::test]
async fn with_several_projects_the_summary_waits_for_all_of_them() {
    let table = StartTable::new(
        &[
            name(Some("shop"), "db", "pg", None),
            name(None, "web1", "ssh", Some("Web")),
        ],
        &[Some("shop".into()), None],
        true,
    );
    assert_eq!(
        table.header(None).as_deref(),
        Some("KIND  STATUS   NAME          DESCRIPTION  ALLOWED")
    );
    let up = entry("target_up", "postgres", "db", json!({"count": "2 rules"}));
    assert_eq!(
        table.row(&up, Some("shop"), None, false),
        pad("pg    UP       shop/db", 20) + "2 rules"
    );
    assert_eq!(
        row(&table, "target_up", "ssh", "web1", json!({"count": "1 rule"})),
        pad("ssh   UP       default/web1  Web", 10) + "1 rule"
    );
    assert_eq!(
        table.said("ssh", "web1", "hi", None, None),
        "ssh            default/web1  hi"
    );
    row(&table, "target_skipped", "postgres", "db", json!({"message": "no"}));
    let written = Written::default();
    let write = writer(&written);
    let mut first = table.finish(Some("shop"), &write);
    tokio::select! {
        biased;
        () = &mut first => panic!("a project waits for the others"),
        () = std::future::ready(()) => {}
    }
    assert!(table.running());
    table.finish(None, &write).await;
    first.await;
    assert_eq!(taken(&written), ["\n3 targets: 2 up, 1 skipped\n\n"]);
    table.finish(Some("shop"), &write).await;
    assert!(taken(&written).is_empty());
}

#[tokio::test]
async fn a_project_has_finished_also_when_its_wait_is_dropped() {
    let projects = [Some("a".into()), Some("b".into())];
    let table = StartTable::new(&[name(Some("a"), "jira", "mcp", None)], &projects, true);
    table.header(None);
    row(&table, "target_up", "mcp", "jira", json!({}));
    let written = Written::default();
    drop(table.finish(Some("a"), &writer(&written)));
    table.finish(Some("b"), &writer(&written)).await;
    assert_eq!(taken(&written).len(), 1);
}

#[tokio::test]
async fn the_ports_of_the_owner_are_counted_apart() {
    let chosen = vec![
        name(None, "billing-db", "pg", Some("Billing")),
        name(None, "admin-ui", "fwd", Some("The admin page")),
        name(None, "jump-ui", "fwd", Some("")),
    ];
    let table = one(&chosen);
    assert_eq!(
        table.header(None).as_deref(),
        Some("KIND  STATUS   NAME        DESCRIPTION     ALLOWED")
    );
    assert_eq!(
        row(
            &table,
            "target_up",
            "postgres",
            "billing-db",
            json!({"count": "2 rules"})
        ),
        "pg    UP       billing-db  Billing         2 rules"
    );
    assert_eq!(
        row(
            &table,
            "target_opening",
            "fwd",
            "admin-ui",
            json!({"message": "The admin page"})
        ),
        "fwd   OPENING  admin-ui    The admin page"
    );
    assert_eq!(
        row(
            &table,
            "target_up",
            "fwd",
            "admin-ui",
            json!({"count": "127.0.0.1:15432"})
        ),
        "fwd   UP       admin-ui    The admin page  127.0.0.1:15432"
    );
    assert_eq!(
        row(
            &table,
            "target_warn",
            "fwd",
            "admin-ui",
            json!({"message": "a warning"})
        ),
        pad("fwd   WARN     admin-ui", 20) + "a warning"
    );
    let why = "port 15434 could not be opened: EADDRINUSE";
    assert_eq!(
        row(&table, "target_skipped", "fwd", "jump-ui", json!({"message": why})),
        pad("fwd   SKIPPED  jump-ui", 21) + why
    );
    assert_eq!(
        finished(&table).await,
        ["\n1 target: 1 up; 2 ports: 1 up, 1 skipped\n\n"]
    );

    let up = |table: &StartTable| {
        row(
            table,
            "target_up",
            "fwd",
            "admin-ui",
            json!({"count": "127.0.0.1:15432"}),
        )
    };
    let only = one(&chosen[1..2]);
    only.header(None);
    up(&only);
    assert_eq!(finished(&only).await, ["\n1 port: 1 up\n\n"]);
    let beside = one(&chosen);
    beside.header(None);
    row(
        &beside,
        "target_skipped",
        "postgres",
        "billing-db",
        json!({"message": "no"}),
    );
    up(&beside);
    assert_eq!(finished(&beside).await, ["\n1 target: 1 skipped; 1 port: 1 up\n\n"]);
    let none = one(&chosen);
    none.header(None);
    row(&none, "target_skipped", "fwd", "admin-ui", json!({"message": "no"}));
    assert!(finished(&none).await.is_empty());
}

#[tokio::test]
async fn close_ends_the_table_and_frees_every_wait() {
    let projects = [Some("a".into()), Some("b".into())];
    let table = StartTable::new(&targets(), &projects, true);
    table.header(None);
    let written = Written::default();
    let write = writer(&written);
    row(&table, "target_up", "mcp", "jira", json!({}));
    let mut waiting = table.finish(Some("a"), &write);
    tokio::select! {
        biased;
        () = &mut waiting => panic!("it waits"),
        () = std::future::ready(()) => {}
    }
    table.clone().close();
    waiting.await;
    assert!(!table.running());
    table.finish(Some("b"), &write).await;
    assert!(taken(&written).is_empty());
    let early = one(&targets());
    early.close();
    early.close();
    assert_eq!(early.header(None), None);
    assert!(!early.running());
}

fn text_of(value: &Value) -> Option<&str> {
    value.as_str()
}

#[tokio::test]
async fn random_targets_and_entries_are_drawn_as_node_draws_them() {
    let data = include_bytes!("../tests/data/table_random.jsonl.gz");
    let mut lines = String::new();
    flate2::read::GzDecoder::new(&data[..])
        .read_to_string(&mut lines)
        .unwrap();
    let mut cases = 0;
    for line in lines.lines() {
        // Node can cut a pair in two (the `from` of an entry): U+FFFD here and on a terminal (DIFFERENCES.md).
        let case = js::parse_lossy(line).unwrap();
        let project = |value: &Value| value.as_str().map(str::to_owned);
        let chosen: Vec<ChosenName> = case["targets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                name(
                    text_of(&t["project"]),
                    text_of(&t["target"]).unwrap(),
                    text_of(&t["kind"]).unwrap(),
                    text_of(&t["description"]),
                )
            })
            .collect();
        let shown: Vec<String> = chosen
            .iter()
            .map(|t| shown_description(t.description.as_deref()))
            .collect();
        assert_eq!(json!(shown), case["shown"], "{line}");
        let projects: Vec<_> = case["projects"].as_array().unwrap().iter().map(project).collect();
        let table = StartTable::new(&chosen, &projects, case["several"] == true);
        let width = |value: &Value| value.as_u64().map(|w| usize::try_from(w).unwrap());
        assert_eq!(
            json!(table.header(width(&case["headerWidth"]))),
            case["header"],
            "{line}"
        );
        for step in case["steps"].as_array().unwrap() {
            let (project, width) = (text_of(&step["project"]), width(&step["width"]));
            let drawn = match step.get("said") {
                Some(said) => table.said(
                    text_of(&said["kind"]).unwrap(),
                    text_of(&said["target"]).unwrap(),
                    text_of(&said["text"]).unwrap(),
                    project,
                    width,
                ),
                None => table.row(
                    step["entry"].as_object().unwrap(),
                    project,
                    width,
                    step["color"] == true,
                ),
            };
            assert_eq!(drawn, text_of(&step["out"]).unwrap(), "{step} of {line}");
        }
        let written = Written::default();
        let write = writer(&written);
        let ends: Vec<_> = projects.iter().map(|p| table.finish(p.as_deref(), &write)).collect();
        for end in ends {
            end.await;
        }
        assert_eq!(json!(taken(&written).first()), case["summary"], "{line}");
        cases += 1;
    }
    assert_eq!(cases, 1500);
}

#[tokio::test]
async fn the_finish_of_a_part_that_leaves_counts_at_its_release() {
    let table = StartTable::new(&targets(), &[Some("shop".into())], true);
    table.header(None);
    let written = Written::default();
    let part = Part::new(Box::new(writer(&written)));
    let of_part = table.part(part.clone());
    part.leave();
    let finish = of_part.finish(Some("shop"), &|_| panic!("its summary goes to the part"));
    assert!(table.running(), "not before the release");
    of_part.release();
    finish.await;
    assert!(!table.running());
    // A table with no part has nothing to release.
    table.release();
}
