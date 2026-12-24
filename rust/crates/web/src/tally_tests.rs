// test/web-state-parts.test.js (the tally) and the recorded answers of src/web/tally.js.
use super::*;
use ksp_base::answers::{self, is_undefined};
use serde_json::{Value, json};

fn entry(value: Value) -> Object {
    value.as_object().cloned().unwrap()
}

fn feed(tally: &mut Tally, value: Value, kind: Option<&str>) {
    feed_tally(tally, &entry(value), kind);
}

fn map_of(object: &Object) -> Value {
    json!({"$": "map", "v": object.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>()})
}

fn object_of(map: &Value) -> Object {
    map["v"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| (pair[0].as_str().unwrap().to_owned(), pair[1].clone()))
        .collect()
}

// The recording writes an "at" that is undefined as a value of its own.
fn tally_value(tally: &Tally) -> Value {
    let mut running = tally.running.clone();
    for (_, call) in &mut running {
        if call.get("at").is_none() {
            call["at"] = json!({"$": "undefined"});
        }
    }
    json!({"marker": tally.marker, "states": map_of(&tally.states), "missing": map_of(&tally.missing), "running": map_of(&running)})
}

fn counts_value(counts: &Counts) -> Value {
    let by_time = |map: &BTreeMap<i64, [u64; 2]>| json!({"$": "map", "v": map.iter().map(|(at, pair)| json!([at, pair])).collect::<Vec<_>>()});
    let rules = counts
        .rules
        .iter()
        .map(|(rule, pair)| json!([rule, pair]))
        .collect::<Vec<_>>();
    json!({"hours": by_time(&counts.hours), "minutes": by_time(&counts.minutes), "rules": {"$": "map", "v": rules}})
}

fn counts_from(value: &Value) -> Counts {
    let pair = |v: &Value| [v[0].as_u64().unwrap(), v[1].as_u64().unwrap()];
    let by_time = |map: &Value| {
        map["v"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| (one[0].as_i64().unwrap(), pair(&one[1])))
            .collect()
    };
    let rules = value["rules"]["v"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one[0].as_str().unwrap().to_owned(), pair(&one[1])));
    Counts {
        hours: by_time(&value["hours"]),
        minutes: by_time(&value["minutes"]),
        rules: rules.collect(),
    }
}

fn lines(value: &Value) -> Option<RuleLines> {
    let list = |key: &str| {
        value[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    };
    (!value.is_null()).then(|| RuleLines {
        allow: list("allow"),
        block: list("block"),
    })
}

fn of(value: Value, rules: Option<&RuleLines>, other: bool) -> String {
    rule_of(&entry(value), rules, other, None, |_| None)
}

#[test]
fn answers_as_node() {
    answers::check("web.tally", "newTally", |_| Ok(tally_value(&Tally::default())));
    answers::check("web.tally", "newCounts", |_| Ok(counts_value(&Counts::default())));
    answers::check("web.tally", "feedTally", |a| {
        let value = &a[0];
        let mut tally = Tally {
            marker: value["marker"].as_str().map(str::to_owned),
            states: object_of(&value["states"]),
            missing: object_of(&value["missing"]),
            running: object_of(&value["running"]),
        };
        for (_, call) in &mut tally.running {
            if call.get("at").is_some_and(is_undefined) {
                call.as_object_mut().unwrap().shift_remove("at");
            }
        }
        feed_tally(&mut tally, &entry(a[1].clone()), a[2].as_str());
        a[0] = tally_value(&tally);
        Ok(json!({"$": "undefined"}))
    });
    answers::check("web.tally", "countCall", |a| {
        let mut counts = counts_from(&a[0]);
        let call = &a[1];
        let counted = count_call(
            &mut counts,
            call["ms"].as_i64(),
            call["allowed"] == true,
            call["rule"].as_str().unwrap(),
            a[2].as_i64().unwrap(),
        );
        a[0] = counts_value(&counts);
        Ok(counted.into())
    });
    answers::check("web.tally", "countsOf", |a| {
        Ok(counts_of(&counts_from(&a[0]), a[1].as_i64().unwrap()))
    });
    answers::check("web.tally", "ruleOf", |a| {
        let mut call = entry(a[0].clone());
        call.retain(|_, value| !is_undefined(value));
        Ok(rule_of(&call, lines(&a[1]).as_ref(), a[2] == true, None, |_| None).into())
    });
}

#[test]
fn a_line_without_a_ts_a_running_call_of_another_start_and_at_most_max_running_calls() {
    let mut tally = Tally::default();
    feed(
        &mut tally,
        json!({"event": "target_up", "kind": "ssh", "target": "web1"}),
        Some("ssh"),
    );
    assert_eq!(
        tally.states["ssh:web1"],
        json!({"state": "up", "at": null, "reconnect": false})
    );
    for i in 0..MAX_RUNNING + 5 {
        feed(
            &mut tally,
            json!({"event": "call_start", "target": "web1", "callId": format!("c{i}")}),
            Some("ssh"),
        );
    }
    assert_eq!(tally.running.len(), MAX_RUNNING);
    feed(&mut tally, json!({"event": "call_start", "callId": "x"}), Some("ssh"));
    feed(&mut tally, json!({"event": "list", "callId": "c1"}), None);
    assert_eq!(tally.running.len(), MAX_RUNNING);
    feed(&mut tally, json!({"event": "call", "callId": "c1"}), Some("ssh"));
    assert_eq!(tally.running.len(), MAX_RUNNING - 1);
    feed(&mut tally, json!({"event": "session_start"}), None);
    assert_eq!(tally.running.len(), 0);
}

#[test]
fn rule_of_each_call() {
    let rules = RuleLines {
        allow: vec![
            "uptime".into(),
            "jira_add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\"}".into(),
        ],
        block: vec!["rm *".into()],
    };
    let r = Some(&rules);
    assert_eq!(of(json!({"rule": "uptime"}), r, false), "allow[0]");
    assert_eq!(
        of(
            json!({"rule": {"tool": "jira_add_comment", "arguments": {"issue_key": "regex(SHOP-[0-9]+)"}}}),
            r,
            false
        ),
        "allow[1]"
    );
    assert_eq!(of(json!({"rule": 5}), r, false), "allow");
    assert_eq!(of(json!({"rule": "uptime"}), None, false), "allow");
    assert_eq!(of(json!({"rule": "uptime"}), r, true), "allow");
    assert_eq!(of(json!({"rule": "review"}), r, false), "reviewer");
    let blocked = json!({"decision": "refused", "short": "blocked", "reason": "blocked by block[0]: rm *"});
    assert_eq!(of(blocked.clone(), r, false), "block[0]");
    assert_eq!(of(blocked.clone(), r, true), "block");
    assert_eq!(of(blocked.clone(), None, false), "block");
    let mut odd = blocked.clone();
    odd["reason"] = json!(5);
    assert_eq!(of(odd, r, false), "block");
    // What no block rule of the file is: a number past the list, or a word before it.
    for reason in ["block[1]", "xblock[0]", "block[12345]", "block[]", "block[0"] {
        let mut other = blocked.clone();
        other["reason"] = json!(reason);
        assert_eq!(of(other, r, false), "block", "{reason}");
    }
    for (short, want) in [
        (json!("review limit reached"), "reviewer"),
        (json!("model refused: no"), "reviewer"),
        (json!(5), "built-in"),
        (json!("option set by ksproxy"), "built-in"),
        (json!("not on allowlist"), "no-rule"),
    ] {
        assert_eq!(of(json!({"decision": "refused", "short": short}), r, false), want);
    }
    assert_eq!(
        of(
            json!({"decision": "refused", "short": "allowlist is empty"}),
            None,
            true
        ),
        "no-rule"
    );
}

#[test]
fn a_newer_line_is_counted_by_its_rule_at() {
    let rules = RuleLines {
        allow: vec!["uptime".into(), "ls *".into()],
        block: vec!["rm *".into(), "reboot".into()],
    };
    let (version, older) = ("aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb");
    let text_of = |entry: &Object| -> Option<String> {
        if entry["rulesVersion"] != older {
            return None;
        }
        let (list, index) = ksp_base::rules_id::rule_at_place(entry["ruleAt"].as_str()?)?;
        let lists: &[&str] = if list == "allow" {
            &["ls *", "uptime", "gone"]
        } else {
            &["reboot"]
        };
        lists.get(index as usize).map(|text| (*text).to_string())
    };
    let ruled = |value: Value, other: bool| rule_of(&entry(value), Some(&rules), other, Some(version), text_of);
    let none = |value: Value| rule_of(&entry(value), None, false, Some(version), text_of);
    let allowed = |at: &str, v: &str| json!({"decision": "allowed", "ruleAt": at, "rulesVersion": v});
    assert_eq!(ruled(allowed("allow[1]", version), false), "allow[1]");
    assert_eq!(ruled(allowed("allow[0]", older), false), "allow[1]");
    assert_eq!(ruled(allowed("allow[2]", older), false), "allow");
    assert_eq!(ruled(allowed("allow[0]", "cccccccccccccccc"), false), "allow");
    assert_eq!(ruled(allowed("allow[0]", older), true), "allow");
    assert_eq!(ruled(allowed("allow[5]", version), false), "allow");
    assert_eq!(none(allowed("allow[1]", version)), "allow");
    assert_eq!(
        of(allowed("allow[1]", version), Some(&rules), false),
        "allow",
        "no version and no history given"
    );
    for form in ["any", "programs"] {
        assert_eq!(ruled(allowed(form, version), false), "allow");
    }
    assert_eq!(ruled(allowed("review", version), false), "reviewer");
    let blocked = |at: &str, v: &str| json!({"decision": "refused", "short": "blocked", "reason": "blocked for this target by the rule block[0]: rm *", "ruleAt": at, "rulesVersion": v});
    assert_eq!(ruled(blocked("block[1]", version), false), "block[1]");
    assert_eq!(ruled(blocked("block[0]", older), false), "block[1]");
    assert_eq!(none(blocked("block[0]", version)), "block");
    assert_eq!(ruled(blocked("none", version), false), "block[0]");
    for (short, at, want) in [
        ("not on allowlist", "none", "no-rule"),
        ("review not available", "none", "reviewer"),
        ("unsafe \"=\" word", "check allow[0]", "built-in"),
        ("target down", "allow[0]", "built-in"),
    ] {
        assert_eq!(
            ruled(json!({"decision": "refused", "short": short, "ruleAt": at}), false),
            want
        );
    }
}

#[test]
fn the_hour_of_a_call_is_its_own_local_hour_also_when_the_clock_goes_back() {
    fn new_york(ms: i64) -> time::Broken {
        let zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let at = zone.to_datetime(jiff::Timestamp::from_millisecond(ms).unwrap());
        time::Broken {
            year: i64::from(at.year()),
            month: at.month() as u32,
            day: at.day() as u32,
            hour: at.hour() as u32,
            minute: at.minute() as u32,
            second: at.second() as u32,
        }
    }
    let ms = |text: &str| ksp_base::time::date_ms(&json!(text)).unwrap();
    // 01:30 summer time, then 01:30 winter time, on the night the clock goes back.
    let (first, second, now) = (
        ms("2026-11-01T05:30:00Z"),
        ms("2026-11-01T06:30:00Z"),
        ms("2026-11-01T07:00:00Z"),
    );
    let mut counts = Counts::default();
    count_call_in(&mut counts, Some(first), true, "allow", now, new_york);
    count_call_in(&mut counts, Some(second), false, "allow", now, new_york);
    assert_eq!(
        counts_of_in(&counts, now, new_york)["hours"],
        json!([[ms("2026-11-01T05:00:00Z"), 1, 0], [ms("2026-11-01T06:00:00Z"), 0, 1]])
    );
}

#[test]
fn a_call_that_is_no_real_time_or_too_old_is_not_counted() {
    let now = 1_800_000_000_000;
    let mut counts = Counts::default();
    for ms in [None, Some(now - 25 * 3_600_000), Some(now + 3_600_001)] {
        assert!(!count_call(&mut counts, ms, true, "allow", now));
    }
    assert!(count_call(&mut counts, Some(now + 3_600_000), true, "allow", now));
    // What fell out of the last 24 hours goes, and minutes older than an hour.
    assert!(count_call(&mut counts, Some(now - 2 * 3_600_000), false, "block", now));
    assert!(count_call(
        &mut counts,
        Some(now + 30 * 3_600_000),
        true,
        "allow",
        now + 30 * 3_600_000
    ));
    let lists = counts_of(&counts, now + 30 * 3_600_000);
    assert_eq!(lists["hours"].as_array().unwrap().len(), 1);
    assert_eq!(lists["minutes"].as_array().unwrap().len(), 1);
    assert_eq!(lists["rules"], json!([["allow", 2, 0], ["block", 0, 1]]));
}

#[test]
fn at_most_max_names_and_a_missing_secret_only_from_the_exact_text() {
    let mut tally = Tally::default();
    for i in 0..MAX_NAMES + 5 {
        feed(
            &mut tally,
            json!({"event": "target_skipped", "kind": "ssh", "target": format!("t{i}"), "message": "PG_PASS is not set"}),
            None,
        );
        feed(
            &mut tally,
            json!({"event": "target_up", "kind": "fwd", "target": format!("p{i}")}),
            None,
        );
    }
    assert_eq!(tally.states.len(), MAX_NAMES);
    assert_eq!(tally.missing.len(), MAX_NAMES);
    feed(
        &mut tally,
        json!({"event": "target_skipped", "kind": "ssh", "target": "t0", "message": "PG_USER is not set"}),
        None,
    );
    assert_eq!(tally.missing["ssh:t0"], "PG_USER");
    let mut other = Tally::default();
    for (event, target, message) in [
        ("target_skipped", "a", "it said PG_PASS is not set here"),
        ("target_skipped", "b", "PG_PASS is not set, or so"),
        ("target_warn", "c", "note: review is off: KEY is not set"),
    ] {
        feed(
            &mut other,
            json!({"event": event, "kind": "ssh", "target": target, "message": message}),
            None,
        );
    }
    assert!(other.missing.is_empty());
}

#[test]
fn a_missing_secret_is_also_read_from_the_login_that_tried_the_key_alone() {
    let mut tally = Tally::default();
    for (target, message) in [
        (
            "a",
            "ssh exited with code 255; the key alone was tried: SSH_PASS is not set",
        ),
        ("b", "the key alone was tried: SSH_PASS is not set"),
        (
            "c",
            "ssh exited with code 255; the key alone was tried: SSH_PASS is not set and so on",
        ),
        (
            "d",
            "ssh exited with code 255; the key alone was tried: SSH_PASS is not set\nNEXT is not set",
        ),
        (
            "e",
            "ssh exited with code 255\nlater; the key alone was tried: SSH_PASS is not set",
        ),
        ("f", "ssh exited; the key was tried: SSH_PASS is not set"),
        ("g", "ssh exited; the key alone was tried: two words is not set"),
        ("h", "PLAIN is not set"),
    ] {
        feed(
            &mut tally,
            json!({"event": "target_skipped", "kind": "ssh", "target": target, "message": message}),
            None,
        );
    }
    assert_eq!(js_pairs(&tally.missing), [("ssh:a", "SSH_PASS"), ("ssh:h", "PLAIN")]);
}

fn js_pairs(object: &Object) -> Vec<(&str, &str)> {
    object.iter().map(|(k, v)| (k.as_str(), v.as_str().unwrap())).collect()
}

#[test]
fn a_start_clears_what_an_earlier_one_said() {
    let mut tally = Tally::default();
    feed(
        &mut tally,
        json!({"event": "target_skipped", "kind": "ssh", "target": "a", "message": "env AK is not set"}),
        None,
    );
    feed(
        &mut tally,
        json!({"event": "target_warn", "kind": "ssh", "target": "a", "message": "review is off: secrets CK is not set; run ksproxy secrets set CK --from-file PATH"}),
        None,
    );
    assert_eq!(
        js_pairs(&tally.missing),
        [("ssh:a", "env AK"), ("ssh:a review", "file CK")]
    );
    // An OPENING begins a new start, unless it is that of a reconnect.
    feed(
        &mut tally,
        json!({"event": "target_reconnect", "kind": "ssh", "target": "b"}),
        None,
    );
    feed(&mut tally, json!({"event": "session_start"}), None);
    feed(
        &mut tally,
        json!({"event": "target_opening", "kind": "ssh", "target": "b"}),
        None,
    );
    assert_eq!(tally.missing.len(), 2);
    feed(&mut tally, json!({"event": "session_end"}), None);
    assert!(tally.missing.is_empty() && tally.states.is_empty());
}

#[test]
fn a_target_that_is_up_has_no_missing_secret_and_one_that_is_closed_keeps_it() {
    let mut tally = Tally::default();
    let line =
        |event: &str, message: &str| json!({"event": event, "kind": "ssh", "target": "web1", "message": message});
    feed(&mut tally, line("target_warn", "review is off: KEY is not set"), None);
    feed(&mut tally, line("target_skipped", "PASS is not set"), None);
    feed(&mut tally, line("target_closed", ""), None);
    assert_eq!(tally.missing.len(), 2, "{:?}", tally.missing);
    feed(&mut tally, line("target_up", ""), None);
    assert!(tally.missing.is_empty(), "{:?}", tally.missing);
}

#[test]
fn a_running_call_keeps_the_ts_of_its_start() {
    let mut tally = Tally::default();
    let line = json!({"event": "call_start", "target": "web1", "callId": "c1", "ts": "2026-01-02T03:04:05Z"});
    feed(&mut tally, line, Some("ssh"));
    assert_eq!(
        tally.running["c1"],
        json!({"key": "ssh:web1", "at": "2026-01-02T03:04:05Z"})
    );
}

#[test]
fn a_block_rule_is_named_by_one_to_four_digits_of_a_word_of_its_own() {
    assert_eq!(block_named("block[1] says no"), Some(1));
    assert_eq!(block_named("by block[0042]"), Some(42));
    assert_eq!(block_named("unblock[1]"), None);
    assert_eq!(block_named("block[+1]"), None);
    assert_eq!(block_named("block[00001]"), None);
}

#[test]
fn an_index_one_past_the_rules_of_the_file_is_no_rule_of_it() {
    let rules = RuleLines {
        allow: vec!["uptime".into()],
        block: vec![],
    };
    let call = entry(json!({"decision": "allowed", "ruleAt": "allow[1]", "rulesVersion": "v1"}));
    assert_eq!(rule_of(&call, Some(&rules), false, Some("v1"), |_| None), "allow");
}

#[test]
fn what_is_too_old_leaves_the_counts_and_the_first_of_what_counts_stays() {
    fn utc(ms: i64) -> time::Broken {
        time::Broken {
            minute: u32::try_from(ms / MINUTE_MS % 60).unwrap(),
            second: u32::try_from(ms / 1000 % 60).unwrap(),
            ..time::local(ms)
        }
    }
    let now = 1000 * HOUR_MS;
    let first = now - 23 * HOUR_MS;
    let mut counts = Counts::default();
    assert!(count_call_in(&mut counts, Some(first), true, "allow", now, utc));
    assert!(count_call_in(&mut counts, Some(now - HOUR_MS), true, "allow", now, utc));
    let hours = |counts: &Counts| counts.hours.keys().copied().collect::<Vec<_>>();
    let minutes = |counts: &Counts| counts.minutes.keys().copied().collect::<Vec<_>>();
    assert_eq!(hours(&counts), [first, now - HOUR_MS]);
    assert_eq!(minutes(&counts), [now - HOUR_MS]);
    let later = now + HOUR_MS;
    assert!(count_call_in(&mut counts, Some(later), true, "allow", later, utc));
    assert_eq!(hours(&counts), [now - HOUR_MS, later]);
    assert_eq!(minutes(&counts), [later]);
}
