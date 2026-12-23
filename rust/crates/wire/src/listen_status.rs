//! What `ksproxy status` shows of the network listener (src/listen-status.js). The listener writes listen.json;
//! another process of the user can write it too, so the shape is checked and every text is cleaned before it is
//! printed.

use crate::token::{State, token_state};
use ksp_base::text::sanitize_for_terminal;
use ksp_base::{Env, Object, js, paths, session, time, trust};
use serde_json::Value;

#[cfg(test)]
mod tests;

fn is_count(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_f64)
        .is_some_and(|count| count.fract() == 0.0 && count >= 0.0)
}

fn is_text(value: Option<&Value>) -> bool {
    value.is_some_and(Value::is_string)
}

fn is_time_or_null(value: Option<&Value>) -> bool {
    value.is_some_and(|value| value.is_null() || (value.is_string() && time::date_ms(value).is_some()))
}

fn is_texts(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().all(Value::is_string))
}

fn is_client(client: &Value) -> bool {
    let of = |key: &str| client.get(key);
    is_text(of("from"))
        && is_text(of("client"))
        && is_time_or_null(of("firstSeen"))
        && is_time_or_null(of("lastCall"))
        && ["calls", "open", "wrong"].iter().all(|key| is_count(of(key)))
        && is_texts(of("projects"))
}

fn is_shaped(record: &Object) -> bool {
    let list = |key: &str| record.get(key).and_then(Value::as_array);
    record.get("version").and_then(Value::as_f64) == Some(1.0)
        && is_texts(record.get("addresses"))
        && list("addresses").is_some_and(|addresses| !addresses.is_empty())
        && record.get("tls").is_some_and(Value::is_boolean)
        && list("clients").is_some_and(|clients| clients.iter().all(is_client))
}

/// The record of listen.json when it has the shape that the listener writes and its process is live. The file is read
/// without waiting, a regular file only, at most 4 MiB. `live` gets `{ pid, processStartedAt }`: `session::is_live`,
/// which may run ps; the web page gives one that sends signal 0 alone.
pub fn read_listener(env: &Env, live: impl FnOnce(&Value) -> bool) -> Option<Object> {
    let file = js::path::join(&[&paths::listen_dir(env).ok()?, "listen.json"]);
    let bytes = trust::read_limited_file(&file, false, trust::MAX_FILE_BYTES).ok()?;
    let record = js::parse(&String::from_utf8_lossy(&bytes)).ok()?;
    let record = record.as_object().filter(|record| is_shaped(record))?;
    let process = ["pid", "processStartedAt"].iter();
    let process: Object = process
        .filter_map(|key| Some(((*key).to_owned(), record.get(*key)?.clone())))
        .collect();
    live(&process.into()).then(|| record.clone())
}

// A time as YYYY-MM-DD HH:MM:SS in local time.
fn stamp(at: i64) -> String {
    let at = time::local(at);
    let (day, clock) = ((at.month, at.day), (at.hour, at.minute, at.second));
    format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}",
        at.year, day.0, day.1, clock.0, clock.1, clock.2
    )
}

// The day of a time kept in token.json, in UTC, as `ksproxy token` shows it.
fn day_of(time: &str) -> String {
    js::slice(time, 0, Some(10))
}

fn token_line(env: &Env, now: i64) -> String {
    match token_state(env, now) {
        State::Ok(record) => format!(
            "token from {}, expires {}",
            day_of(&record.created),
            day_of(&record.expires)
        ),
        State::None => "no token".into(),
        State::Unreadable => "token file cannot be read".into(),
        state => format!("token {}", state.word()),
    }
}

// The texts of a list, cleaned.
fn cleaned(list: Option<&Value>) -> String {
    let texts = list
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    texts.map(sanitize_for_terminal).collect::<Vec<_>>().join(", ")
}

/// The TLS key file of a listener that runs, as listen.json names it, or None. The live check sends signal 0 alone, so no
/// ps starts. `ksproxy mcp` and `ksproxy start` keep it from every target.
pub fn key_file(env: &Env) -> Option<String> {
    let alive = |process: &Value| {
        let pid = process.get("pid").and_then(session::pid_of);
        pid.is_some_and(session::pid_alive)
    };
    let record = read_listener(env, alive)?;
    record.get("keyFile")?.as_str().map(str::to_owned)
}

// What `ksproxy expose` serves of each project, when the record has it in the shape it writes, else no line.
fn count_lines(record: &Object) -> Vec<String> {
    let line = |count: &Value| {
        let text = |key: &str| count.get(key)?.as_str().map(sanitize_for_terminal);
        Some(format!("exposed {}: {}", text("project")?, text("targets")?))
    };
    let counts = record.get("counts").and_then(Value::as_array);
    let lines = counts.and_then(|counts| counts.iter().map(line).collect());
    lines.unwrap_or_default()
}

/// The lines of status for the listener, or none when no live listener has written a file of the right shape. `now` is
/// in milliseconds since 1970.
pub fn listener_lines(env: &Env, now: i64) -> Vec<String> {
    let Some(record) = read_listener(env, session::is_live) else {
        return Vec::new();
    };
    let scheme = if record.get("tls") == Some(&Value::Bool(true)) {
        "https"
    } else {
        "http"
    };
    let mut lines = vec![
        format!("listening on {} ({scheme})", cleaned(record.get("addresses"))),
        token_line(env, now),
    ];
    lines.extend(count_lines(&record));
    let mut refused = Vec::new();
    for client in record.get("clients").and_then(Value::as_array).into_iter().flatten() {
        let text = |key: &str| sanitize_for_terminal(client.get(key).and_then(Value::as_str).unwrap_or_default());
        let count = |key: &str| client.get(key).and_then(Value::as_f64).unwrap_or_default();
        let from = text("from");
        let connected = if count("open") > 0.0 {
            "connected"
        } else {
            "not connected"
        };
        let last = client
            .get("lastCall")
            .filter(|time| !time.is_null())
            .and_then(time::date_ms);
        let last = last.map_or_else(|| "never".into(), stamp);
        let calls = js::number_text(count("calls"));
        let mut line = format!(
            "  {from}  {}  {connected}  last call {last}  {calls} calls",
            text("client")
        );
        let projects = client.get("projects");
        if projects
            .and_then(Value::as_array)
            .is_some_and(|projects| !projects.is_empty())
        {
            line += &format!("  projects {}", cleaned(projects));
        }
        lines.push(line);
        let wrong = count("wrong");
        if wrong > 0.0 {
            let tokens = if wrong == 1.0 { "token" } else { "tokens" };
            refused.push(format!(
                "  refused {} wrong {tokens} from {from}",
                js::number_text(wrong)
            ));
        }
    }
    lines.append(&mut refused);
    lines
}
