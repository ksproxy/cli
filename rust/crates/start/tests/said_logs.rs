//! test/start-logs.test.js and test/rules-history-start.test.js: the logs folder of a start, the audit log and its old
//! files, and the history of the rules.
//!
//! Not here: what `ksproxy log` prints of a call of the rules history; it is that of the part commands.

#[path = "support/fake.rs"]
mod fake;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, UNIX_EPOCH};

use ksp_base::{audit, js, rules_id::rules_id};
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::Named;
use ksp_web::rules_history::{latest_rules, rule_text_at};
use serde_json::{Value, json};

use said_support::*;
use session::{Running, World};

const NOVEMBER_1: u64 = 1_793_527_200;
const OCTOBER_30: u64 = 1_793_347_750;
const NOVEMBER_20: u64 = 1_795_168_800;

fn made() -> World {
    let mut world = world(json!({"ssh": [web1()]}));
    echo_ssh(&mut world);
    world
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

async fn begin(world: &World, options: StartOptions, adjust: impl FnOnce(&mut Host)) -> Running {
    let run = session::run(&world.env, options, adjust);
    run.ready().await;
    run
}

async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

// A file with this text, last changed at this time.
fn put(file: &str, text: &str, seconds: u64) {
    let folder = std::path::Path::new(file).parent().expect("a folder");
    std::fs::create_dir_all(folder).expect("the folder");
    std::fs::write(file, text).expect("written");
    let changed = UNIX_EPOCH + Duration::from_secs(seconds);
    let handle = std::fs::File::options().write(true).open(file).expect("the file");
    handle
        .set_times(std::fs::FileTimes::new().set_modified(changed))
        .expect("set");
}

fn mode(file: &str) -> u32 {
    std::fs::metadata(file).expect("there").permissions().mode() & 0o777
}

fn read(file: &str) -> String {
    std::fs::read_to_string(file).unwrap_or_default()
}

fn names(folder: &str) -> Vec<String> {
    let entries = std::fs::read_dir(folder).expect("a folder").flatten();
    let mut names: Vec<String> = entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

// The files of the session folder whose name begins with "audit".
fn audits(world: &World) -> Vec<String> {
    let mut found = names(&world.state("session"));
    found.retain(|name| name.starts_with("audit"));
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn start_creates_the_logs_folder_with_mode_0700_and_writes_the_audit_log_there() {
    let world = made();
    let run = begin(&world, all(), |_| {}).await;
    assert_eq!(mode(&world.state("logs")), 0o700);
    assert_eq!(mode(&world.state("logs/audit.log")), 0o600);
    assert!(std::fs::metadata(world.state("session/audit.log")).is_err());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn start_sets_mode_0700_on_a_logs_folder_with_a_looser_mode() {
    let world = made();
    let logs = world.state("logs");
    std::fs::create_dir_all(&logs).expect("the folder");
    std::fs::set_permissions(&logs, std::fs::Permissions::from_mode(0o755)).expect("set");
    let run = begin(&world, all(), |_| {}).await;
    assert_eq!(mode(&logs), 0o700);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_layout_only_audit_log_in_the_session_folder_becomes_the_current_log() {
    let world = made();
    let old = "{\"ts\":\"2026-01-01T00:00:00.000Z\",\"event\":\"list\"}\n";
    put(&world.state("session/audit.log"), old, NOVEMBER_1);
    let run = begin(&world, all(), |_| {}).await;
    assert!(read(&world.state("logs/audit.log")).starts_with("{\"ts\":\"2026-01-01T00:00:00.000Z\""));
    assert_eq!(audit::rotated_logs(&world.state("logs")), Vec::<String>::new());
    assert!(!run.out.text().contains("2026-01-01"));
    assert!(std::fs::metadata(world.state("session/audit.log")).is_err());
    assert!(std::fs::metadata(world.state("session/audit.log.1")).is_err());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_layout_only_audit_log_1_becomes_a_rotated_file_stamped_with_its_time() {
    let world = made();
    put(&world.state("session/audit.log.1"), "old-rotated\n", OCTOBER_30);
    let run = begin(&world, all(), |_| {}).await;
    assert_eq!(audit::rotated_logs(&world.state("logs")), ["audit-20261030-080910.log"]);
    assert_eq!(read(&world.state("logs/audit-20261030-080910.log")), "old-rotated\n");
    assert!(!read(&world.state("logs/audit.log")).contains("old-rotated"));
    assert!(std::fs::metadata(world.state("session/audit.log.1")).is_err());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_layout_both_and_no_new_log_give_a_rotated_file_and_the_current_log() {
    let world = made();
    put(&world.state("session/audit.log.1"), "old-rotated\n", OCTOBER_30);
    put(&world.state("session/audit.log"), "old-current\n", NOVEMBER_1);
    let run = begin(&world, all(), |_| {}).await;
    assert_eq!(audit::rotated_logs(&world.state("logs")), ["audit-20261030-080910.log"]);
    assert!(read(&world.state("logs/audit.log")).starts_with("old-current\n"));
    assert_eq!(audits(&world), Vec::<String>::new());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_layout_both_and_a_new_log_give_two_rotated_files_and_keep_the_new_log() {
    let world = made();
    put(&world.state("logs/audit.log"), "new-current\n", NOVEMBER_20);
    put(&world.state("session/audit.log.1"), "old-rotated\n", OCTOBER_30);
    put(&world.state("session/audit.log"), "old-current\n", NOVEMBER_1);
    let run = begin(&world, all(), |_| {}).await;
    assert_eq!(
        audit::rotated_logs(&world.state("logs")),
        ["audit-20261101-100000.log", "audit-20261030-080910.log"]
    );
    assert_eq!(read(&world.state("logs/audit-20261101-100000.log")), "old-current\n");
    assert_eq!(read(&world.state("logs/audit-20261030-080910.log")), "old-rotated\n");
    assert!(read(&world.state("logs/audit.log")).starts_with("new-current\n"));
    assert_eq!(audits(&world), Vec::<String>::new());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_session_folder_is_emptied_of_a_folder_named_audit_log_too() {
    let world = made();
    let folder = world.state("session/audit.log");
    std::fs::create_dir_all(&folder).expect("the folder");
    std::fs::write(format!("{folder}/inner"), "x").expect("written");
    let run = begin(&world, all(), |_| {}).await;
    assert_eq!(audits(&world), Vec::<String>::new());
    assert!(
        std::fs::metadata(world.state("logs/audit.log"))
            .expect("the log")
            .is_file()
    );
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_log_over_the_limit_at_start_is_rotated_into_the_logs_folder() {
    let world = made();
    put(
        &world.state("logs/audit.log"),
        &format!("{}\n", "x".repeat(2000)),
        NOVEMBER_20,
    );
    let run = begin(&world, all(), |host| host.limits.log_bytes = 1000).await;
    assert_eq!(audit::rotated_logs(&world.state("logs")).len(), 1);
    assert!(std::fs::metadata(world.state("logs/audit.log")).expect("the log").len() < 1000);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn during_a_session_the_log_is_rotated_and_every_call_is_shown_once_and_in_order() {
    let world = made();
    let run = begin(&world, all(), |host| {
        host.limits.log_bytes = 700;
        host.limits.follow = Duration::from_millis(20);
    })
    .await;
    let kinds = ksp_kinds::all();
    let total = 40;
    for i in 0..total {
        let args = json!({"server": "web1", "command": format!("cat file-{i:03}")});
        let (failed, text) = call(&world.env, &kinds, "ssh_exec", args).await;
        assert!(!failed, "{text}");
    }
    let shown = |text: &str| -> Vec<u32> {
        let after = text.split("cat file-").skip(1);
        after.filter_map(|rest| rest.get(..3)?.parse().ok()).collect()
    };
    until("every call line", || shown(&run.out.text()).len() >= total as usize).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(shown(&run.out.text()), (0..total).collect::<Vec<u32>>());
    let (_, err) = stop(run).await;
    assert!(
        rows(&err)
            .iter()
            .any(|row| row.contains(&format!("CLOSED {total} calls: {total} ok"))),
        "{err}"
    );
    // The files are checked once the session has stopped: while it runs, the follower can rotate the log at any tick.
    let logs = world.state("logs");
    let mut rotated = audit::rotated_logs(&logs);
    assert!((1..=5).contains(&rotated.len()), "{rotated:?}");
    assert!(std::fs::metadata(world.state("logs/audit.log")).expect("the log").len() < 1500);
    rotated.extend(["audit.log".to_owned(), "rules.jsonl".to_owned()]);
    rotated.sort();
    assert_eq!(names(&logs), rotated);
}

// --- test/rules-history-start.test.js ---

fn records(world: &World) -> Vec<Value> {
    let text = read(&world.state("logs/rules.jsonl"));
    text.lines().map(|line| js::parse(line).expect("JSON")).collect()
}

fn inventory_with(web2: &[&str], cwd: &str) -> Value {
    json!({"ssh": [
        {"name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime", "fail", "cat *"],
            "block": ["cat /etc/shadow"]},
        {"name": "web2", "host": "web2.example.com", "description": "not opened", "allow": web2},
    ], "local": [{"name": "infra", "cwd": cwd, "description": "a repo", "allow": ["ls ...", "cat *"]}]})
}

fn only_web1() -> StartOptions {
    StartOptions {
        named: Named {
            kinds: [("ssh".to_owned(), vec!["web1".to_owned()])].into(),
            ports: None,
        },
        ..StartOptions::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn start_writes_one_record_for_every_target_of_the_inventory_and_the_call_entries_name_its_ids() {
    let mut world = world(json!({}));
    echo_ssh(&mut world);
    let project = world.folder.at("proj");
    std::fs::create_dir_all(&project).expect("the folder");
    let inventory = world.folder.at("c/inventory.json");
    std::fs::write(&inventory, js::stringify(&inventory_with(&["df -h"], &project))).expect("written");
    let run = begin(&world, only_web1(), |_| {}).await;
    let file = world.state("logs/rules.jsonl");
    assert_eq!(mode(&file), 0o600);
    let version = env!("CARGO_PKG_VERSION");
    let shown = |one: &Value| {
        let of = |key: &str| js::stringify(&one[key]);
        [of("kind"), of("name"), of("allow"), of("block"), of("version")].join(" ")
    };
    let record = |kind: &str, name: &str, allow: &[&str], block: &[&str]| {
        shown(&json!({"kind": kind, "name": name, "allow": allow, "block": block, "version": version}))
    };
    assert_eq!(
        records(&world).iter().map(shown).collect::<Vec<_>>(),
        [
            record("ssh", "web1", &["uptime", "fail", "cat *"], &["cat /etc/shadow"]),
            record("ssh", "web2", &["df -h"], &[]),
            record("local", "infra", &["ls ...", "cat *"], &[]),
        ]
    );
    let text = read(&file);
    for word in ["example.com", "web box", "a repo", &project] {
        assert!(!text.contains(word), "{word}");
    }
    // The record of the session, which ksproxy mcp decides with, gives the id that start wrote.
    let session = world.session().expect("the session");
    let web1 = &session["targets"][0];
    let kinds = ksp_kinds::all();
    let latest = latest_rules(&kinds, &world.env, "ssh", "web1").expect("the rules").1;
    assert_eq!(rules_id("ssh", web1.get("allow"), web1.get("block")), Some(latest));

    let ran = |command: &str| json!({"server": "web1", "command": command});
    assert!(!call(&world.env, &kinds, "ssh_exec", ran("cat a.txt")).await.0);
    assert!(call(&world.env, &kinds, "ssh_exec", ran("cat /etc/shadow")).await.0);
    run.said("DENIED").await;
    stop(run).await;
    let calls = entries(&world.env, "call");
    let id = js::to_text(&records(&world)[0]["v"]);
    let of = |e: &Value| [&e["decision"], &e["ruleAt"], &e["rulesVersion"]].map(js::to_text);
    assert_eq!(
        calls.iter().map(of).collect::<Vec<_>>(),
        [
            ["allowed".to_owned(), "allow[2]".to_owned(), id.clone()],
            ["refused".to_owned(), "block[0]".to_owned(), id.clone()],
        ]
    );
    assert!(calls.iter().all(|entry| entry.get("rule").is_none()));
    let found = rule_text_at(&kinds, &world.env, "ssh", "web1", &id, "allow[2]");
    assert_eq!(found.as_deref(), Some("cat *"));

    // A second start with the same rules writes nothing; a change of one target writes one record.
    stop(begin(&world, only_web1(), |_| {}).await).await;
    assert_eq!(records(&world).len(), 3);
    let changed = inventory_with(&["df -h", "free -m"], &project);
    std::fs::write(&inventory, js::stringify(&changed)).expect("written");
    stop(begin(&world, only_web1(), |_| {}).await).await;
    let added: Vec<String> = records(&world)[3..]
        .iter()
        .map(|one| format!("{} {}", js::to_text(&one["name"]), js::stringify(&one["allow"])))
        .collect();
    assert_eq!(added, ["web2 [\"df -h\",\"free -m\"]"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rules_history_that_cannot_be_written_is_one_warn_and_the_start_goes_on() {
    let world = made();
    std::fs::create_dir_all(world.state("logs/rules.jsonl")).expect("the folder");
    let run = begin(&world, all(), |_| {}).await;
    let kinds = ksp_kinds::all();
    let args = json!({"server": "web1", "command": "uptime"});
    assert!(!call(&world.env, &kinds, "ssh_exec", args).await.0);
    let (out, err) = stop(run).await;
    let both = format!("{out}{err}");
    let warned: Vec<&str> = both.lines().filter(|line| line.contains("rules history")).collect();
    assert_eq!(warned.len(), 1, "{warned:?}");
    let row = rows(warned[0]).concat();
    assert!(row.contains("WARN could not write the rules history: "), "{row}");
    assert!(row.contains("EISDIR"), "{row}");
}
