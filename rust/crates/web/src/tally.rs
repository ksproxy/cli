//! src/web/tally.js: what the web page counts and keeps of the lines of a log, besides the lines themselves: for each
//! project its tally, what the lines of the session tell of its targets, and for each target its counts, the calls of the
//! last 24 hours. Both take each entry once, in the order of the log, and hold a bounded amount whatever the log holds.

use std::collections::BTreeMap;

use ksp_base::refs::{NotSet, not_set_name};
use ksp_base::rules_id::{REVIEW_AT, rule_at_place};
use ksp_base::{Object, js, time};
use ksp_wire::log_read::is_call;
use serde_json::{Value, json};

use crate::data::line_state;
use crate::fields::RuleLines;
use crate::rules_history;

/// The calls that run now kept for one project, at most.
pub(crate) const MAX_RUNNING: usize = 1000;
/// The targets and the secrets kept for one project, at most.
pub(crate) const MAX_NAMES: usize = 1000;
/// The name under which the calls to a target that the project does not know are counted: an agent chooses the name.
pub(crate) const UNKNOWN_NAME: &str = "unknown name";
pub(crate) const UNKNOWN_KIND: &str = "--";
/// The shorts of a refusal that says no rule of the file allowed the call.
pub(crate) const NO_RULE_SHORTS: [&str; 2] = ["not on allowlist", "allowlist is empty"];

/// The tally of one project, since the start of its last session.
#[derive(Default)]
pub(crate) struct Tally {
    /// The last of target_opening, session_start, session_closing, session_end.
    pub marker: Option<String>,
    /// KIND LABEL:NAME -> {state, at, reconnect}.
    pub states: Object,
    /// KIND LABEL:NAME -> the name of a secret that is not set; that of a reviewer as "KIND LABEL:NAME review".
    pub missing: Object,
    /// callId -> {key, at}: the calls whose call_start came and whose call did not.
    pub running: Object,
}

// The WARN of a reviewer whose key is missing starts with this; the rest is a text of `not_set_name`.
const REVIEW_OFF: &str = "review is off: ";
// The events that mark where a start is.
const MARKERS: [&str; 4] = ["target_opening", "session_start", "session_closing", "session_end"];
const HOUR_MS: i64 = 60 * 60 * 1000;
const MINUTE_MS: i64 = 60 * 1000;

// Sets key in map, unless map holds MAX_NAMES keys and not this one: the names of the lines are those of the log.
fn keep(map: &mut Object, key: String, value: Value) {
    if map.len() < MAX_NAMES || map.contains_key(&key) {
        map.insert(key, value);
    }
}

// A start begins: what an earlier one said of its targets goes.
fn clear_targets(tally: &mut Tally) {
    tally.states.clear();
    tally.missing.clear();
}

// A missing name as the tally holds it: a variable of "from": "env" as "env NAME", a whole file as "file NAME".
fn missing_text(missing: NotSet) -> Value {
    let name = missing.name;
    if missing.env {
        format!("env {name}").into()
    } else if missing.file {
        format!("file {name}").into()
    } else {
        name.into()
    }
}

// A line about one target: an OPENING after READY, CLOSING, CLOSED or none begins a new start, unless it is the OPENING
// of a reconnect, whose last line is its target_reconnect. So a target_skipped before session_start is kept.
fn target_line(tally: &mut Tally, entry: &Object, key: &str) {
    let text = |name: &str| entry.get(name).and_then(Value::as_str);
    let event = text("event").unwrap_or_default();
    let message = text("message").unwrap_or_default();
    let reconnect = tally.states.get(key).and_then(|state| state.get("reconnect")) == Some(&Value::Bool(true));
    if event == "target_opening" && tally.marker.as_deref() != Some("target_opening") && !reconnect {
        clear_targets(tally);
    }
    let state = if event == "target_opening" {
        Some("connecting")
    } else {
        line_state(event)
    };
    if let Some(state) = state {
        let line = [
            ("state", Value::from(state)),
            ("at", text("ts").into()),
            ("reconnect", (event == "target_reconnect").into()),
        ];
        let line = line.into_iter().map(|(name, value)| (name.to_owned(), value));
        keep(&mut tally.states, key.to_owned(), Value::Object(line.collect()));
        if state == "up" || state == "connecting" {
            tally.missing.shift_remove(key);
            tally.missing.shift_remove(&format!("{key} review"));
        }
    }
    if let Some(missing) = (event == "target_skipped").then(|| not_set_name(message)).flatten() {
        keep(&mut tally.missing, key.to_owned(), missing_text(missing));
    }
    if event == "target_warn"
        && let Some(missing) = message.strip_prefix(REVIEW_OFF).and_then(not_set_name)
    {
        keep(&mut tally.missing, format!("{key} review"), missing_text(missing));
    }
}

/// One entry of the log into the tally. `kind` is the label of the kind that `log_fields` gives a call.
pub(crate) fn feed_tally(tally: &mut Tally, entry: &Object, kind: Option<&str>) {
    let text = |name: &str| entry.get(name).and_then(Value::as_str);
    let event = text("event");
    let call = is_call(entry);
    if let (Some(entry_kind), Some(target)) = (text("kind"), text("target"))
        && !call
        && event != Some("call_start")
    {
        target_line(tally, entry, &format!("{entry_kind}:{target}"));
    }
    if let Some(marker) = event.filter(|event| MARKERS.contains(event)) {
        tally.marker = Some(marker.to_owned());
    }
    if event == Some("session_start") || event == Some("session_end") {
        tally.running.clear();
    }
    if event == Some("session_end") {
        clear_targets(tally);
    }
    let Some(id) = text("callId") else {
        return;
    };
    match text("target") {
        Some(target) if event == Some("call_start") && tally.running.len() < MAX_RUNNING => {
            let mut running = Object::new();
            running.insert("key".into(), format!("{}:{target}", kind.unwrap_or("null")).into());
            if let Some(at) = entry.get("ts") {
                running.insert("at".into(), at.clone());
            }
            tally.running.insert(id.to_owned(), running.into());
        }
        _ if call => {
            tally.running.shift_remove(id);
        }
        _ => {}
    }
}

// The number N of the first "block[N]" of a reason, of 1 to 4 digits, where "block" is a word of its own.
fn block_named(reason: &str) -> Option<usize> {
    reason.match_indices("block[").find_map(|(at, found)| {
        let (before, rest) = reason.split_at(at);
        if before.chars().next_back().is_some_and(js::is_word) {
            return None;
        }
        let (digits, _) = rest.strip_prefix(found)?.split_once(']')?;
        let number = (1..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
        digits.parse().ok().filter(|_| number)
    })
}

/// The rule a call is counted under: allow[N] for the rule that allowed it (allow when none of them is it), reviewer for
/// a call the reviewer allowed or refused, block[N] for a refusal of a block rule (block when the session has other
/// rules than the file, so N would name another rule, or when N is no rule of the file), no-rule for a refusal because
/// no rule allows the call or the list is empty, and built-in, a check of ksproxy itself, for any other refusal. A line
/// of 0.19.1 and before is counted by the text of its rule and the index in its reason; a newer one by its ruleAt, at the
/// index of the file when its rulesVersion is `version`, else by the text that `text_of` finds in the rules history.
pub(crate) fn rule_of(
    entry: &Object,
    rules: Option<&RuleLines>,
    other_rules: bool,
    version: Option<&str>,
    text_of: impl Fn(&Object) -> Option<String>,
) -> String {
    let text = |name: &str| entry.get(name).and_then(Value::as_str);
    let rule_at = text("ruleAt");
    let place = rule_at.and_then(rule_at_place);
    // The row of a newer line for the list and the index that its ruleAt names.
    let placed = |list: &str, index: u32| {
        let Some(rules) = rules else {
            return list.to_owned();
        };
        let file = if list == "block" { &rules.block } else { &rules.allow };
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        if version.is_some() && text("rulesVersion") == version && index < file.len() {
            return format!("{list}[{index}]");
        }
        let text = (!other_rules).then(|| text_of(entry)).flatten();
        let at = text.and_then(|text| file.iter().position(|rule| *rule == text));
        at.map_or_else(|| list.to_owned(), |at| format!("{list}[{at}]"))
    };
    let same_rules = rules.filter(|_| !other_rules);
    if text("decision") != Some("refused") {
        if text("rule") == Some("review") || rule_at == Some(REVIEW_AT) {
            return "reviewer".into();
        }
        if rule_at.is_some() {
            return match place {
                Some(("allow", index)) => placed("allow", index),
                _ => "allow".into(),
            };
        }
        let rule = entry.get("rule").and_then(rules_history::rule_text);
        let at = same_rules
            .zip(rule)
            .and_then(|(rules, rule)| rules.allow.iter().position(|one| *one == rule));
        return at.map_or_else(|| "allow".into(), |at| format!("allow[{at}]"));
    }
    if text("short") == Some("blocked") {
        if let Some(("block", index)) = place {
            return placed("block", index);
        }
        let named = text("reason").and_then(block_named);
        let at = same_rules.zip(named).filter(|(rules, at)| *at < rules.block.len());
        return at.map_or_else(|| "block".into(), |(_, at)| format!("block[{at}]"));
    }
    let short = text("short");
    if short.is_some_and(|short| short.starts_with("review ") || short.starts_with("model ")) {
        return "reviewer".into();
    }
    let no_rule = short.is_some_and(|short| NO_RULE_SHORTS.contains(&short));
    if no_rule { "no-rule" } else { "built-in" }.into()
}

/// The counts of one target: hours and minutes by their start in ms, and rules, each with the allowed and the denied.
#[derive(Default)]
pub(crate) struct Counts {
    hours: BTreeMap<i64, [u64; 2]>,
    minutes: BTreeMap<i64, [u64; 2]>,
    rules: Vec<(String, [u64; 2])>,
}

type Local = fn(i64) -> time::Broken;

// The start of the hour of a time, in local time, in ms. The hour is that of the time itself: the minutes of a date set
// to 0 would take the first of two hours of the same name when the clock goes back, as it does once a year.
fn hour_of(ms: i64, local: Local) -> i64 {
    let at = local(ms);
    let into = i64::from(at.minute) * MINUTE_MS + i64::from(at.second) * 1000 + ms.rem_euclid(1000);
    ms - into
}

fn minute_of(ms: i64) -> i64 {
    ms - ms % MINUTE_MS
}

// The first ms that counts: the start of the hour 23 hours before the hour of now, so that 24 hours are shown.
fn first_counted(now: i64, local: Local) -> i64 {
    hour_of(now, local) - 23 * HOUR_MS
}

fn add(pair: &mut [u64; 2], allowed: bool) {
    let [yes, no] = pair;
    *if allowed { yes } else { no } += 1;
}

fn count_call_in(counts: &mut Counts, ms: Option<i64>, allowed: bool, rule: &str, now: i64, local: Local) -> bool {
    let first = first_counted(now, local);
    // A call before the first hour that counts, or more than an hour after now (a ts that is no real time), is not
    // counted, so the maps stay small.
    let Some(ms) = ms.filter(|ms| *ms >= first && *ms <= now + HOUR_MS) else {
        return false;
    };
    add(counts.hours.entry(hour_of(ms, local)).or_default(), allowed);
    add(counts.minutes.entry(minute_of(ms)).or_default(), allowed);
    match counts.rules.iter_mut().find(|(known, _)| known == rule) {
        Some((_, pair)) => add(pair, allowed),
        None => {
            let mut pair = [0, 0];
            add(&mut pair, allowed);
            counts.rules.push((rule.to_owned(), pair));
        }
    }
    counts.hours.retain(|at, _| *at >= first);
    counts.minutes.retain(|at, _| *at >= minute_of(now) - HOUR_MS);
    true
}

/// One call into the counts, at `ms` (None: a ts that is no time): allowed or denied, under its rule. Whether it was
/// counted.
pub(crate) fn count_call(counts: &mut Counts, ms: Option<i64>, allowed: bool, rule: &str, now: i64) -> bool {
    count_call_in(counts, ms, allowed, rule, now, time::local)
}

fn counts_of_in(counts: &Counts, now: i64, local: Local) -> Value {
    let since = |map: &BTreeMap<i64, [u64; 2]>, from: i64| {
        let kept = map
            .range(from..)
            .map(|(at, [allowed, denied])| json!([at, allowed, denied]));
        Value::Array(kept.collect())
    };
    let rules = counts
        .rules
        .iter()
        .map(|(rule, [allowed, denied])| json!([rule, allowed, denied]));
    json!({
        "hours": since(&counts.hours, first_counted(now, local)),
        "minutes": since(&counts.minutes, minute_of(now) - 59 * MINUTE_MS),
        "rules": rules.collect::<Vec<_>>(),
    })
}

/// The counts as lists for `counts_line`, oldest first: the 24 hours up to the hour of now, the 60 minutes up to the
/// minute of now, each that has a call, and every rule, with every call counted since the reading began.
pub(crate) fn counts_of(counts: &Counts, now: i64) -> Value {
    counts_of_in(counts, now, time::local)
}

#[cfg(test)]
#[path = "tally_tests.rs"]
mod tests;
