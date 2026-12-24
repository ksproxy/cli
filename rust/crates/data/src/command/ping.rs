//! The ping of a command target (src/kinds/command/index.js): one command of the owner, run as a call of the target
//! runs, with no rule, review or audit entry, and the line that says why it failed.

use ksp_base::checks::{self, Checked, InventoryError};
use ksp_base::http::hide::hide_secrets;
use ksp_base::traits::{CallCtx, Kind, Opened, Performed, Stop};
use ksp_base::{Env, Object, allowlist, js, paths, text::clip};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::{CommandKind, run};

const MAX_PING_BYTES: usize = 4096;
/// `pingEvery`: its value when it is left out, and its range.
const EVERY: (u64, i64, i64) = (30, 5, 3600);
pub(super) const TIME_LIMIT: Duration = Duration::from_secs(30);
/// The room past the output limit that a ping is read with before it is stopped.
const MARGIN: u64 = 32 * 1024;
pub(super) const MAX_LINE: usize = 300;
/// How long before the time limit of doctor its ping ends, so that the line it printed can still be given.
const DOCTOR_ROOM: Duration = Duration::from_secs(1);
/// What probe gives for a ping that failed, before its line; no other state starts so.
pub(super) const FAILED: &str = "ping: ";

/// `ping` and `pingEvery` of an entry, or nothing without `ping`.
pub(super) fn check(entry: &Object, place: &str) -> Checked<Object> {
    let mut fields = Object::new();
    let Some(ping) = entry.get("ping") else {
        if entry.contains_key("pingEvery") {
            return Err(InventoryError(format!("{place}: pingEvery: needs \"ping\"")));
        }
        return Ok(fields);
    };
    let words = ping.as_str().filter(|words| {
        words.len() <= MAX_PING_BYTES
            && !words.contains(|c: char| c != '\t' && c.is_control())
            && !js::trim(words).is_empty()
    });
    if words.is_none() {
        return Err(InventoryError(format!(
            "{place}: ping: must be the words of a command: a text of at most {MAX_PING_BYTES} bytes, not empty, without control characters"
        )));
    }
    let (fallback, min, max) = EVERY;
    let at = format!("{place}: pingEvery");
    let every = checks::check_integer(entry.get("pingEvery"), fallback.into(), min, max, &at)?;
    fields.insert("ping".into(), ping.clone());
    fields.insert("pingEvery".into(), every);
    Ok(fields)
}

/// The time of the ping of doctor, whose own limit is `limit`.
pub(super) fn doctor_limit(limit: Duration) -> Duration {
    TIME_LIMIT.min(limit - DOCTOR_ROOM.min(limit / 10))
}

/// A ping waits for the one before it of the same target, by state folder and name.
async fn one_at_a_time<T>(key: String, work: impl Future<Output = T>) -> T {
    static RUNNING: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let running = || RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let turn = running().entry(key.clone()).or_default().clone();
    let done = {
        let _turn = turn.lock().await;
        work.await
    };
    let mut running = running();
    // The map and this function hold it: nobody waits.
    if Arc::strong_count(&turn) == 2 {
        running.remove(&key);
    }
    done
}

pub(super) struct Ping<'a> {
    /// The program as open or doctor found it.
    pub program: &'a str,
    pub opened: &'a Opened,
    pub env: &'a Env,
    pub secrets: &'a Env,
    pub time_limit: Duration,
    pub stop: Stop,
}

impl Ping<'_> {
    /// None when the ping ended with 0, else the line that says why not.
    pub(super) async fn run(self) -> Option<String> {
        let name = self.opened.target.get("name").map_or_else(String::new, js::to_text);
        let key = format!("{}\0{name}", paths::state_dir(self.env).unwrap_or_default());
        one_at_a_time(key, self.alone()).await
    }

    async fn alone(self) -> Option<String> {
        let failed = || Some("the ping could not run".to_owned());
        let mut target = self.opened.target.clone();
        target.insert("program".into(), self.program.into());
        let ping = target.get("ping").and_then(Value::as_str).unwrap_or_default();
        let Ok(words) = allowlist::split_command(ping) else {
            return failed();
        };
        let kib = checks::output_kib(&Value::Object(target.clone()));
        let ctx = CallCtx {
            env: self.env,
            secrets: self.secrets,
            time_limit: self.time_limit,
            max_bytes: usize::try_from(kib * 1024 + MARGIN).unwrap_or(usize::MAX),
            stop: self.stop,
            input: &Value::Null,
            opened: self.opened,
        };
        let Ok(result) = run(&target, &words, ctx).await else {
            return failed();
        };
        if result.exit_code == Some(0) && !result.timed_out && !result.truncated {
            return None;
        }
        let mut hidden: Vec<String> = self.secrets.values().cloned().collect();
        hidden.extend(CommandKind.hidden_forms(&target, self.secrets));
        Some(line(&result, &hidden, self.time_limit))
    }
}

/// The text without the colour codes of a terminal: ESC [, its numbers, m.
fn without_colours(text: &str) -> String {
    let mut pieces = text.split("\u{1b}[");
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let rest = piece.trim_start_matches(|c: char| c.is_ascii_digit() || c == ';' || c == ':');
        match rest.strip_prefix('m') {
            Some(after) => out.push_str(after),
            None => {
                out.push_str("\u{1b}[");
                out.push_str(piece);
            }
        }
    }
    out
}

/// Each run of control characters that are no line end is one space.
fn without_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        let control = c != '\n' && c.is_control();
        if !control {
            out.push(c);
        } else if !in_run {
            out.push(' ');
        }
        in_run = control;
    }
    out
}

/// The line of a ping that failed: the first that is not empty of standard error, else of standard output. A stream is
/// hidden whole, then cleaned of colour codes and control characters, then hidden once more, as a secret can then show.
fn line(result: &Performed, hidden: &[String], limit: Duration) -> String {
    // A stream that did not end on its own can end in a part of a secret, which no hiding knows: its last line, when it
    // has no line end, is left out.
    let ended = !result.timed_out && !result.truncated && !result.cut_off;
    let first = [&result.stderr, &result.stdout].into_iter().find_map(|text| {
        let whole = match text.rfind('\n') {
            _ if ended => text.as_str(),
            Some(end) => &text[..=end],
            None => "",
        };
        let cleaned = without_controls(&without_colours(&hide_secrets(whole, hidden, true)));
        let cleaned = hide_secrets(&cleaned, hidden, true);
        let mut lines = cleaned.split('\n').map(js::trim);
        lines.find(|line| !line.is_empty()).map(|line| clip(line, MAX_LINE))
    });
    if let Some(first) = first {
        return first;
    }
    if result.truncated {
        return "the ping printed more than the output limit".to_owned();
    }
    if result.timed_out {
        let seconds = js::number_text(limit.as_secs_f64());
        return format!("the ping did not finish within {seconds} seconds");
    }
    match result.exit_code {
        Some(code) => format!("the ping exited with code {code}"),
        None => "the ping ended without an exit code".to_owned(),
    }
}
