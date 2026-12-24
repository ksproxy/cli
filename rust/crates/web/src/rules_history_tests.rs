// test/rules-history.test.js
use super::*;
use crate::testing::TempDir;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

const VERSION: &str = "0.19.1";
// 2026-12-17T10:00:00.000Z and an hour later.
const NOW: i64 = 1_797_501_600_000;
const LATER: i64 = NOW + 3_600_000;
const NOW_TEXT: &str = "2026-12-17T10:00:00.000Z";
const LATER_TEXT: &str = "2026-12-17T11:00:00.000Z";

fn kinds() -> Kinds {
    ksp_kinds::all()
}

// A state folder with its logs folder, as start makes it.
struct State(TempDir, Env);

fn state() -> State {
    let dir = TempDir::new();
    std::fs::create_dir(dir.join("logs")).unwrap();
    let env = Env::new().with_state_folder(dir.path());
    State(dir, env)
}

impl State {
    fn env(&self) -> &Env {
        &self.1
    }

    fn file(&self) -> String {
        self.0.join("logs/rules.jsonl")
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }

    fn lines(&self) -> Vec<Value> {
        let text = self.text();
        js::trim(&text)
            .split('\n')
            .map(|line| js::parse(line).unwrap())
            .collect()
    }

    fn append(&self, text: &str) {
        let mut all = std::fs::read(self.file()).unwrap();
        all.extend_from_slice(text.as_bytes());
        std::fs::write(self.file(), all).unwrap();
    }

    fn record(&self, inventory: &Value, version: &str, now: i64) -> Result<usize, String> {
        self.record_limit(inventory, version, now, COMPACT_BYTES)
    }

    fn record_limit(&self, inventory: &Value, version: &str, now: i64, limit: u64) -> Result<usize, String> {
        record_with(
            &kinds(),
            self.env(),
            inventory.as_object().unwrap(),
            version,
            now,
            limit,
        )
    }

    fn at(&self, kind: &str, name: &str, v: &str) -> Option<Value> {
        rules_at(&kinds(), self.env(), kind, name, v).map(|set| json!([set.allow, set.block, set.ts, set.version]))
    }

    fn latest(&self, kind: &str, name: &str) -> Option<Value> {
        latest_rules(&kinds(), self.env(), kind, name)
            .map(|(set, v)| json!([set.allow, set.block, set.ts, set.version, v]))
    }

    fn text_at(&self, kind: &str, name: &str, v: &str, at: &str) -> Option<String> {
        rule_text_at(&kinds(), self.env(), kind, name, v, at)
    }

    fn records(&self) -> Vec<Value> {
        history_records(&self.file()).iter().map(Record::to_value).collect()
    }
}

fn id(kind: &str, allow: &Value, block: &Value) -> String {
    ksp_base::rules_id::rules_id(kind, Some(allow), Some(block)).unwrap()
}

// A validated inventory, as load_inventory gives it: every kind has a list, and the targets have connection fields.
fn inventory() -> Value {
    json!({
        "ssh": [
            {"name": "web1", "host": "web1.example.com", "port": 2222, "user": "deploy", "jumps": ["bastion.example.com"],
             "allow": ["uptime", "ls *"], "block": []},
            {"name": "web2", "host": "web2.example.com", "allow": "any"},
        ],
        "local": [{"name": "infra", "cwd": "/srv/infra", "allow": ["make plan"], "block": ["make apply"]}],
        "mcp": [{"name": "jm", "url": "https://mcp.example.com/mcp",
                 "allow": ["get_issue", {"tool": "add_comment", "arguments": {"issue_key": "regex(SHOP-[0-9]+)"}}]}],
    })
}

fn line(name: &str, allow: &Value) -> String {
    let record = json!({"ts": NOW_TEXT, "kind": "ssh", "name": name, "v": id("ssh", allow, &json!([])),
                        "allow": allow, "block": [], "version": VERSION});
    format!("{}\n", js::stringify(&record))
}

#[test]
fn the_path_is_logs_rules_jsonl_of_the_state_folder_or_of_the_project() {
    assert_eq!(RULES_FILE, "rules.jsonl");
    let env = |pairs: &[(&str, &str)]| -> Env { pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect() };
    assert_eq!(
        history_path(&env(&[]).with_state_folder("/s/p/a")).unwrap(),
        "/s/p/a/logs/rules.jsonl"
    );
    let project = env(&[("KSPROXY_STATE_DIR", "/s"), ("KSPROXY_PROJECT", "a")]);
    assert_eq!(history_path(&project).unwrap(), "/s/p/a/logs/rules.jsonl");
    assert_eq!(
        history_path(&env(&[("KSPROXY_STATE_DIR", "/s")])).unwrap(),
        "/s/logs/rules.jsonl"
    );
}

#[test]
fn one_record_for_every_target_mode_0600_with_allow_and_block_only() {
    let dir = state();
    assert_eq!(dir.record(&inventory(), VERSION, NOW), Ok(4));
    assert_eq!(
        std::fs::metadata(dir.file()).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let written = dir.lines();
    for one in &written {
        let keys: Vec<&String> = one.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["ts", "kind", "name", "v", "allow", "block", "version"]);
    }
    let first = id("ssh", &json!(["uptime", "ls *"]), &json!([]));
    let want = json!({"ts": NOW_TEXT, "kind": "ssh", "name": "web1", "v": first, "allow": ["uptime", "ls *"],
                      "block": [], "version": VERSION});
    assert_eq!(js::stringify(&written[0]), js::stringify(&want));
    let short: Vec<Value> = written
        .iter()
        .map(|r| json!([r["kind"], r["name"], r["allow"], r["block"]]))
        .collect();
    assert_eq!(
        short,
        [
            json!(["ssh", "web1", ["uptime", "ls *"], []]),
            json!(["ssh", "web2", "any", []]),
            json!(["local", "infra", ["make plan"], ["make apply"]]),
            json!(["mcp", "jm", ["get_issue", {"tool": "add_comment", "arguments": {"issue_key": "regex(SHOP-[0-9]+)"}}], []]),
        ]
    );
    for word in ["example.com", "2222", "deploy", "bastion", "/srv/infra"] {
        assert!(!dir.text().contains(word), "{word}");
    }
}

#[test]
fn the_record_of_a_validated_inventory_is_written_by_the_public_function() {
    let dir = state();
    let raw = json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]});
    let kinds = kinds();
    let inventory = ksp_inventory::inventory::validate_inventory(&raw, &kinds).unwrap();
    assert_eq!(record_rules(&kinds, dir.env(), &inventory, VERSION), Ok(1));
    assert_eq!(record_rules(&kinds, dir.env(), &inventory, VERSION), Ok(0));
    assert_eq!(dir.lines()[0]["block"], json!([]));
}

#[test]
fn the_same_rules_write_nothing_a_change_writes_one_record_each() {
    let dir = state();
    dir.record(&inventory(), VERSION, NOW).unwrap();
    assert_eq!(dir.record(&inventory(), "0.20.0", LATER), Ok(0));
    let mut changed = inventory();
    changed["ssh"][0]["allow"] = json!(["uptime"]);
    changed["ssh"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "web3", "allow": ["df -h"]}));
    assert_eq!(dir.record(&changed, "0.20.0", LATER), Ok(2));
    // The rules of web1 come back: their old id, in a new record.
    assert_eq!(dir.record(&inventory(), "0.20.0", LATER), Ok(1));
    let written = dir.lines();
    let later: Vec<Value> = written[4..]
        .iter()
        .map(|r| json!([r["name"], r["allow"], r["version"]]))
        .collect();
    assert_eq!(
        later,
        [
            json!(["web1", ["uptime"], "0.20.0"]),
            json!(["web3", ["df -h"], "0.20.0"]),
            json!(["web1", ["uptime", "ls *"], "0.20.0"]),
        ]
    );
    assert_eq!(written[6]["v"], written[0]["v"]);
    // A removed target keeps its records.
    assert_eq!(dir.record(&json!({"ssh": []}), VERSION, LATER), Ok(0));
    assert_eq!(dir.lines().len(), 7);
    // The same name under another kind is another target.
    let local = json!({"local": [{"name": "web1", "allow": ["uptime", "ls *"]}]});
    assert_eq!(dir.record(&local, VERSION, LATER), Ok(1));
}

#[test]
fn rules_that_hold_a_hidden_piece_of_the_address_get_no_record() {
    let dir = state();
    let marker = "ghp_MARKERbase1234567";
    let targets = json!({
        "http": [
            {"name": "g4", "baseUrl": format!("https://api.example.com/{marker}"), "allow": ["GET /echo", format!("GET /hooks/{marker}y")]},
            {"name": "g5", "baseUrl": format!("https://api.example.com/{marker}"), "allow": ["GET /echo"]},
            {"name": "g6", "baseUrl": "https://api.example.com/v1?key=abcdefgh12", "allow": ["GET /v1"], "block": ["GET /x abcdefgh12"]},
            {"name": "g7", "baseUrl": "https://api.example.com/v1", "allow": ["GET /v1"]},
        ],
        "mcp": [{"name": "m1", "url": format!("https://mcp.example.com/{marker}/mcp"), "allow": [{"tool": "get", "arguments": {marker: "*"}}]}],
    });
    assert_eq!(dir.record(&targets, VERSION, NOW), Ok(2));
    let names: Vec<Value> = dir.lines().iter().map(|r| r["name"].clone()).collect();
    assert_eq!(names, ["g5", "g7"]);
    assert!(!dir.text().contains(marker));
    // It is tried at every start, and still writes nothing.
    let again = json!({"http": [{"name": "g4", "baseUrl": format!("https://api.example.com/{marker}"), "allow": [format!("GET /{marker}")]}]});
    assert_eq!(dir.record(&again, VERSION, NOW), Ok(0));
}

#[test]
fn a_file_that_cannot_be_read_or_written_is_an_error() {
    let dir = state();
    std::fs::create_dir(dir.file()).unwrap();
    let error = dir.record(&inventory(), VERSION, NOW).unwrap_err();
    assert_eq!(error, "EISDIR: illegal operation on a directory, read");
    let empty = TempDir::new();
    let env = Env::new().with_state_folder(&empty.join("nothing"));
    let error = record_with(
        &kinds(),
        &env,
        inventory().as_object().unwrap(),
        VERSION,
        NOW,
        COMPACT_BYTES,
    )
    .unwrap_err();
    let file = empty.join("nothing/logs/rules.jsonl");
    assert_eq!(error, format!("ENOENT: no such file or directory, open '{file}'"));
    // A project name that breaks the rule.
    let bad: Env = [("KSPROXY_PROJECT".to_string(), "Bad".to_string())].into();
    let error = record_with(&kinds(), &bad, &Object::new(), VERSION, NOW, COMPACT_BYTES).unwrap_err();
    assert_eq!(error, ksp_base::paths::PROJECT_RULE);
    assert!(rules_at(&kinds(), &bad, "ssh", "web1", "0000000000000000").is_none());
}

#[test]
fn a_reader_ignores_a_bad_line() {
    let dir = state();
    dir.record(&inventory(), VERSION, NOW).unwrap();
    let good = dir.lines()[0].clone();
    let with = |key: &str, value: Value| {
        let mut bad = good.clone();
        bad[key] = value;
        js::stringify(&bad)
    };
    let mut bad: Vec<String> = vec!["not json".into(), "[1]".into(), "null".into()];
    for (key, value) in [
        ("ts", json!(1)),
        ("kind", json!("nosuchkind")),
        ("kind", json!(5)),
        ("name", Value::Null),
        ("v", json!("ABC")),
        ("v", json!(7)),
        ("version", json!(1)),
        ("allow", json!("all")),
        ("block", json!("x")),
        // The lists of another version under the id of this one.
        ("allow", json!(["rm -rf /"])),
    ] {
        bad.push(with(key, value));
    }
    dir.append(&format!("\n  \n{}\n{{\"ts\":", bad.join("\n")));
    let records = dir.records();
    assert_eq!(records.len(), 4);
    assert_eq!(js::stringify(&records[0]), js::stringify(&good));
    let v = good["v"].as_str().unwrap();
    assert_eq!(dir.at("ssh", "web1", v).unwrap()[0], json!(["uptime", "ls *"]));
    // A kind that is none and cannot be an own one has no records, also with a line that is right in every other field.
    // One with the shape of the name of an own kind has: the file of a project can have lost the kind since.
    for kind in ["No-kind", "nosuchkind"] {
        let odd = json!({"ts": NOW_TEXT, "kind": kind, "name": "x", "v": id(kind, &json!("any"), &json!([])),
                         "allow": "any", "block": [], "version": VERSION});
        dir.append(&format!("\n{}\n", js::stringify(&odd)));
    }
    assert_eq!(dir.latest("No-kind", "x"), None);
    assert!(dir.latest("nosuchkind", "x").is_some());
}

#[test]
fn latest_rules_rules_at_and_rule_text_at() {
    let dir = state();
    dir.record(&inventory(), VERSION, NOW).unwrap();
    let mut changed = inventory();
    changed["ssh"][0]["allow"] = json!(["uptime"]);
    changed["ssh"][0]["block"] = json!(["reboot"]);
    dir.record(&changed, "0.20.0", LATER).unwrap();
    let first = id("ssh", &json!(["uptime", "ls *"]), &json!([]));
    let second = id("ssh", &json!(["uptime"]), &json!(["reboot"]));
    assert_eq!(
        dir.latest("ssh", "web1"),
        Some(json!([["uptime"], ["reboot"], LATER_TEXT, "0.20.0", second]))
    );
    assert_eq!(dir.latest("ssh", "nope"), None);
    assert_eq!(
        dir.at("ssh", "web1", &first),
        Some(json!([["uptime", "ls *"], [], NOW_TEXT, VERSION]))
    );
    // The id names lists: a renamed target finds the rules of its old name; another kind does not.
    assert_eq!(dir.at("ssh", "renamed", &first).unwrap()[0], json!(["uptime", "ls *"]));
    assert_eq!(dir.at("local", "web1", &first), None);
    assert_eq!(dir.at("ssh", "web1", "0000000000000000"), None);
    // The environment of a project reads the same file as its state folder.
    let env: Env = [("KSPROXY_STATE_DIR".to_string(), dir.0.path().to_string())].into();
    let by_env = latest_rules(&kinds(), &env, "ssh", "web1").unwrap();
    assert_eq!(by_env.0.allow, json!(["uptime"]));

    assert_eq!(dir.text_at("ssh", "web1", &first, "allow[1]").as_deref(), Some("ls *"));
    assert_eq!(
        dir.text_at("ssh", "web1", &first, "check allow[0]").as_deref(),
        Some("uptime")
    );
    assert_eq!(
        dir.text_at("ssh", "web1", &second, "block[0]").as_deref(),
        Some("reboot")
    );
    let mcp = id("mcp", &inventory()["mcp"][0]["allow"], &json!([]));
    assert_eq!(
        dir.text_at("mcp", "jm", &mcp, "allow[1]").as_deref(),
        Some("add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\"}")
    );
    // No rule: a form without an index, an index past the list, allow any, an id that is not there.
    assert_eq!(dir.text_at("ssh", "web1", &first, "none"), None);
    assert_eq!(dir.text_at("ssh", "web1", &first, "allow[2]"), None);
    assert_eq!(
        dir.text_at("ssh", "web2", &id("ssh", &json!("any"), &json!([])), "allow[0]"),
        None
    );
    assert_eq!(dir.text_at("ssh", "web1", "0000000000000000", "allow[0]"), None);

    let find = rule_lookup(Arc::new(kinds()), dir.env());
    let found = |name: Value, v: Value| find("ssh", &name, &v, "allow[0]");
    assert_eq!(found(json!("web1"), json!(first)).as_deref(), Some("uptime"));
    // An id that is no text; a name that is no text finds the first record of the id.
    assert_eq!(found(json!("web1"), Value::Null), None);
    assert_eq!(found(json!(7), json!(first)).as_deref(), Some("uptime"));
}

#[test]
fn a_rule_that_is_no_text_and_no_mcp_rule_is_written_as_node_writes_it() {
    for (rule, want) in [
        (json!({"tool": 5}), None),
        (json!(3), None),
        (Value::Null, None),
        (json!(["a"]), None),
        (json!({"tool": "a", "arguments": null}), None),
        (json!({"tool": "a", "arguments": 5}), Some("a")),
        (json!({"tool": "a", "arguments": {}}), Some("a")),
        (json!({"tool": 5, "arguments": {}}), Some("5")),
        (json!({"arguments": {}}), Some("undefined")),
        (json!({"tool": null, "arguments": {}}), None),
        (json!({"tool": {"toString": 1}, "arguments": {}}), None),
        (json!({"tool": "a", "arguments": "xy"}), Some("a \"xy\"")),
        (json!({"tool": "a", "arguments": ""}), Some("a")),
        (json!({"tool": "a", "arguments": [1]}), Some("a [1]")),
        (json!({"arguments": {"k": 1}}), Some("undefined {\"k\":1}")),
        (json!({"tool": {"toString": 1}, "arguments": {"k": 1}}), None),
    ] {
        let dir = state();
        let allow = json!([rule]);
        let v = id("mcp", &allow, &json!([]));
        let record = json!({"ts": NOW_TEXT, "kind": "mcp", "name": "x", "v": v, "allow": allow, "block": [], "version": VERSION});
        std::fs::write(dir.file(), format!("{}\n", js::stringify(&record))).unwrap();
        assert_eq!(dir.text_at("mcp", "x", &v, "allow[0]").as_deref(), want, "{rule}");
    }
}

#[test]
fn read_again_when_the_file_changed_nothing_when_it_cannot_be_read_and_at_most_the_end() {
    let dir = state();
    assert!(history_records(&dir.file()).is_empty());
    dir.record(&inventory(), VERSION, NOW).unwrap();
    let once = history_records(&dir.file());
    assert!(
        Arc::ptr_eq(&once, &history_records(&dir.file())),
        "the same records while the file is the same"
    );
    dir.record(&json!({"ssh": [{"name": "web9", "allow": ["w"]}]}), VERSION, NOW)
        .unwrap();
    assert_eq!(history_records(&dir.file()).len(), 5);
    // More files than are kept: the first ones are read again.
    let others: Vec<State> = (0..33)
        .map(|_| {
            let other = state();
            other
                .record(&json!({"ssh": [{"name": "a", "allow": ["b"]}]}), VERSION, NOW)
                .unwrap();
            other
        })
        .collect();
    for other in &others {
        assert_eq!(history_records(&other.file()).len(), 1);
    }
    assert!(cache_len() <= CACHED_FILES);
    assert_eq!(history_records(&others[0].file()).len(), 1);
    // A folder in the place of the file cannot be read.
    let folder = state();
    std::fs::create_dir(folder.file()).unwrap();
    assert!(history_records(&folder.file()).is_empty());
    // A file larger than READ_BYTES: only its end is read, from the first whole line on.
    let big = state();
    let padding = "x".repeat(READ_BYTES as usize);
    std::fs::write(
        big.file(),
        format!(
            "{}{padding}\n{}",
            line("first", &json!(["x"])),
            line("last", &json!(["x"]))
        ),
    )
    .unwrap();
    let names: Vec<Value> = big.records().iter().map(|r| r["name"].clone()).collect();
    assert_eq!(names, ["last"]);
    // A file of one line larger than READ_BYTES has no whole line in its end.
    std::fs::write(big.file(), "y".repeat(READ_BYTES as usize + 10)).unwrap();
    assert!(history_records(&big.file()).is_empty());
}

#[test]
fn named_versions_of_the_current_and_the_rotated_logs() {
    let dir = state();
    let logs = dir.0.join("logs");
    assert!(named_versions(&logs).is_empty());
    let entry = |v: &str| format!("{}\n", js::stringify(&json!({"rulesVersion": v})));
    std::fs::write(format!("{logs}/audit.log"), entry("aaaaaaaaaaaaaaaa")).unwrap();
    let old = format!(
        "{}{{\"rulesVersion\":\"cccc\"}}\n\"rulesVersion\":\"dddddddddddddddd",
        entry("bbbbbbbbbbbbbbbb")
    );
    std::fs::write(format!("{logs}/audit-20261201-100000.log"), old).unwrap();
    // A rotated name that cannot be read is passed over.
    std::fs::create_dir(format!("{logs}/audit-20261101-100000.log")).unwrap();
    let mut named: Vec<String> = named_versions(&logs).into_iter().collect();
    named.sort();
    assert_eq!(named, ["aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb"]);
}

#[test]
fn compacted_keeps_the_newest_of_each_target_and_the_first_of_a_named_id() {
    let record = |name: &str, v: &str, n: usize| Record {
        ts: n.to_string(),
        kind: "ssh".into(),
        name: name.into(),
        v: v.into(),
        allow: json!("any"),
        block: json!([]),
        version: VERSION.into(),
    };
    let records: Vec<Record> = [
        ("a", "1"),
        ("a", "2"),
        ("b", "1"),
        ("a", "1"),
        ("a", "3"),
        ("a", "2"),
        ("a", "4"),
        ("b", "5"),
    ]
    .iter()
    .enumerate()
    .map(|(n, (name, v))| record(name, v, n))
    .collect();
    let kept = |named: &[&str]| {
        let named = named.iter().map(|v| (*v).to_string()).collect();
        compacted(&records, &named)
            .iter()
            .map(|one| one.ts.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(&["1", "2"]), ["0", "1", "2", "6", "7"]);
    assert_eq!(kept(&[]), ["6", "7"]);
}

#[test]
fn a_history_over_the_limit_is_compacted_at_start() {
    let dir = state();
    let many = |n: u32| json!({"ssh": [{"name": "web1", "allow": [format!("step {n}")]}], "local": [{"name": "infra", "allow": [format!("plan {n}")]}]});
    for n in 0..6 {
        dir.record(&many(n), VERSION, NOW).unwrap();
    }
    assert_eq!(dir.lines().len(), 12);
    let named = id("ssh", &json!(["step 1"]), &json!([]));
    let entry = json!({"event": "call", "ruleAt": "allow[0]", "rulesVersion": named});
    std::fs::write(
        dir.0.join("logs/audit-20261201-100000.log"),
        format!("{}\n", js::stringify(&entry)),
    )
    .unwrap();
    // Under the limit nothing is compacted.
    dir.record(&many(5), VERSION, LATER).unwrap();
    assert_eq!(dir.lines().len(), 12);
    dir.record_limit(&many(6), VERSION, LATER, 100).unwrap();
    let short: Vec<Value> = dir.lines().iter().map(|r| json!([r["name"], r["allow"][0]])).collect();
    assert_eq!(
        short,
        [
            json!(["web1", "step 1"]),
            json!(["web1", "step 5"]),
            json!(["infra", "plan 5"]),
            json!(["web1", "step 6"]),
            json!(["infra", "plan 6"]),
        ]
    );
    assert_eq!(
        std::fs::metadata(dir.file()).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        dir.text_at("ssh", "web1", &named, "allow[0]").as_deref(),
        Some("step 1")
    );
    // A garbled line goes with the compaction.
    dir.append("garbled\n");
    dir.record_limit(&many(6), VERSION, LATER, 100).unwrap();
    assert!(!dir.text().contains("garbled"));
}

#[test]
fn a_torn_last_line_does_not_swallow_the_next_record() {
    let dir = state();
    dir.record(&inventory(), VERSION, NOW).unwrap();
    dir.append("{\"ts\":\"2026-12-17T10:30:00.000Z\",\"kind\":\"ssh\",\"na");
    let mut changed = inventory();
    changed["ssh"][0]["allow"] = json!(["uptime", "df -h"]);
    assert_eq!(dir.record(&changed, VERSION, LATER), Ok(1));
    let start = format!("{{\"ts\":\"{LATER_TEXT}\"");
    assert!(
        dir.text().split('\n').any(|line| line.starts_with(&start)),
        "the new record has its own line"
    );
    assert!(dir.records().iter().any(|r| r["allow"] == json!(["uptime", "df -h"])));
    // An empty file and a file that ends in a newline get no extra newline.
    let empty = state();
    std::fs::write(empty.file(), "").unwrap();
    empty.record(&inventory(), VERSION, NOW).unwrap();
    assert!(!empty.text().starts_with('\n'));
    empty.record(&changed, VERSION, LATER).unwrap();
    assert!(!empty.text().contains("\n\n"));
}

#[test]
fn a_rule_with_a_number_is_searched_for_the_hidden_pieces_too() {
    let dir = state();
    let targets = json!({"mcp": [{"name": "m", "url": "https://mcp.example.com/mcp", "allow": [{"tool": "get", "arguments": {"n": 1, "b": true}}]}]});
    assert_eq!(dir.record(&targets, VERSION, NOW), Ok(1));
}

#[test]
fn the_rules_of_a_target_of_an_own_kind_are_recorded_and_read() {
    // The kinds of an inventory with a kind of the owner; a reader has those of ksproxy only.
    let kinds = kinds();
    let command = kinds.by_key("command").unwrap();
    let shop = command.own_kind("shop", None, None, &Object::new()).unwrap();
    let own = kinds.with_own(&[shop]);
    let dir = state();
    let targets = json!({"shop": [{"name": "shop-eu", "allow": ["orders list"]}]});
    let written = record_with(
        &own,
        dir.env(),
        targets.as_object().unwrap(),
        VERSION,
        NOW,
        COMPACT_BYTES,
    );
    assert_eq!(written, Ok(1));
    let v = id("shop", &json!(["orders list"]), &json!([]));
    let text = rule_text_at(&kinds, dir.env(), "shop", "shop-eu", &v, "allow[0]");
    assert_eq!(text.as_deref(), Some("orders list"));
    assert_eq!(latest_rules(&kinds, dir.env(), "shop", "shop-eu").unwrap().1, v);
}

#[test]
fn a_compaction_keeps_the_records_of_an_own_kind_with_no_inventory_to_say_that_it_is_one() {
    let dir = state();
    let record = |kind: &str, name: &str, rule: &str| {
        let line = json!({"ts": NOW_TEXT, "kind": kind, "name": name, "v": id(kind, &json!([rule]), &json!([])),
            "allow": [rule], "block": [], "version": VERSION});
        format!("{}\n", js::stringify(&line))
    };
    let file = history_path(dir.env()).unwrap();
    let text = record("shop", "shop-eu", "orders list") + &record("Shop", "x", "y");
    std::fs::write(&file, text).unwrap();
    assert_eq!(record_with(&kinds(), dir.env(), &Object::new(), VERSION, NOW, 1), Ok(0));
    let text = std::fs::read_to_string(&file).unwrap();
    let kept: Vec<Value> = text
        .lines()
        .map(|line| js::parse(line).unwrap()["kind"].clone())
        .collect();
    assert_eq!(kept, [json!("shop")]);
}
