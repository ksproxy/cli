//! src/kinds/engines/doctor.js: the answers of the doctor checks of the brokered kinds: how a result of an engine
//! becomes `ok` and a detail. A detail is short, plain, free of control characters, and never holds a secret value or a
//! hidden form.

use crate::http::hide::hide_secrets;
use crate::{js, text};
use serde_json::Value;
use std::fmt;

pub const DOCTOR_MAX_BYTES: usize = 16384;
const MAX_DETAIL: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub ok: bool,
    pub detail: String,
}

/// What an engine gave for a check.
#[derive(Clone, Copy)]
pub struct Checked<'a> {
    /// `None` when no code came.
    pub exit_code: Option<i32>,
    pub stdout: &'a str,
    pub stderr: &'a str,
    pub timed_out: bool,
    /// The fixed reason of a request that got no reply, when there is one.
    pub reason: Option<&'a str>,
}

/// What it holds of the other side may be a secret, so no message of a failed assert shows it.
impl fmt::Debug for Checked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checked")
            .field("exit_code", &self.exit_code)
            .field("stdout", &format_args!("*** {} bytes", self.stdout.len()))
            .field("stderr", &format_args!("*** {} bytes", self.stderr.len()))
            .field("timed_out", &self.timed_out)
            .field("reason", &self.reason)
            .finish()
    }
}

/// The text of a detail: every hidden text replaced, control characters and runs of spaces made one space, cut short.
pub fn shown<S: AsRef<str>>(value: &str, hidden: &[S]) -> String {
    let clean = hide_secrets(value, hidden, true).replace(char::is_control, " ");
    let words: Vec<&str> = clean.split(js::is_space).filter(|w| !w.is_empty()).collect();
    text::clip(&words.join(" "), MAX_DETAIL)
}

/// Every secret value of the target and the forms the kind hides with them.
pub fn hidden_of<'a>(secrets: impl IntoIterator<Item = &'a str>, forms: &[String]) -> Vec<String> {
    secrets
        .into_iter()
        .map(str::to_owned)
        .chain(forms.iter().cloned())
        .collect()
}

fn answer<S: AsRef<str>>(ok: bool, detail: &str, hidden: &[S]) -> Verdict {
    Verdict {
        ok,
        detail: shown(detail, hidden),
    }
}

/// The short reason a failure text gives, or `None`: authentication first, then a refused connection, then any other.
pub fn reason_of(failure: &str) -> Option<&'static str> {
    let lower = failure.to_ascii_lowercase();
    let holds = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if holds(&[
        "password authentication failed",
        "access denied",
        "authentication fail",
        "not authorized",
        "unauthorized",
        "sasl",
        "authenticat",
        "credentials",
        "noauth",
        "wrongpass",
        "invalid password",
        "forbidden",
        "permission denied",
    ]) {
        Some("authentication failed")
    } else if holds(&["refused"]) {
        Some("connection refused")
    } else if holds(&[
        "could not connect",
        "can't connect",
        "cannot connect",
        "could not be reached",
        "unreachable",
        "connection to server",
        "timeout expired",
        "no route",
        "not known",
        "getaddrinfo",
    ]) {
        Some("could not connect")
    } else {
        None
    }
}

/// The answer of a call that was stopped: the time limit, or Ctrl-C.
pub fn stopped(by_owner: bool) -> &'static str {
    if by_owner { "stopped" } else { "timed out" }
}

/// Why an http check failed, by its status: a 401 is a login that failed or is missing; a 403 refuses the request, not
/// the login, and may come from the role of the user, a proxy or an access policy, so it says no more than that.
fn status_why(status: &str) -> &'static str {
    match status {
        "401" => ": authentication failed",
        "403" => ": not allowed",
        _ => "",
    }
}

/// The status of `HTTP 200\n` at the start of an answer.
fn status_of(stdout: &str) -> Option<&str> {
    let rest = stdout.strip_prefix("HTTP ")?;
    let status = rest.get(..3).filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?;
    rest[3..].starts_with('\n').then_some(status)
}

/// The answer of an http check. `request` names the request, for example GET /api/whoami. `describe` gives the detail
/// of a good answer from the parsed JSON body, or `None` when the answer is not the one expected. `by_owner` is true
/// when Ctrl-C stopped it.
pub fn http_verdict<S: AsRef<str>>(
    result: &Checked<'_>,
    request: &str,
    describe: &dyn Fn(&Value) -> Option<String>,
    hidden: &[S],
    by_owner: bool,
) -> Verdict {
    let say = |ok, detail: &str| answer(ok, detail, hidden);
    if result.timed_out {
        return say(false, stopped(by_owner));
    }
    let status = status_of(result.stdout);
    if result.exit_code != Some(0) {
        return match status {
            None => match result.reason.filter(|r| !r.is_empty()) {
                Some(reason) => say(false, &format!("could not connect: {reason}")),
                None => say(false, "could not connect"),
            },
            Some(status) => say(false, &format!("HTTP {status} from {request}{}", status_why(status))),
        };
    }
    // Without an empty line, JavaScript slices from the second character.
    let body = match result.stdout.find("\n\n") {
        Some(at) => result.stdout.get(at + 2..),
        None => result.stdout.get(1..),
    };
    let detail = body
        .and_then(|body| js::parse(body).ok())
        .and_then(|body| describe(&body));
    match detail {
        Some(detail) => say(true, &detail),
        None => {
            let status = status.unwrap_or("undefined");
            say(
                false,
                &format!("HTTP {status} from {request}, but the answer was not as expected"),
            )
        }
    }
}

/// The answer of a check run through a client program. `name` is the program's name. `describe` gives the detail of a
/// good answer from its output, or `None` when the answer is not the one expected.
pub fn client_verdict<S: AsRef<str>>(
    result: &Checked<'_>,
    name: &str,
    describe: &dyn Fn(&str) -> Option<String>,
    hidden: &[S],
    by_owner: bool,
) -> Verdict {
    let say = |ok, detail: &str| answer(ok, detail, hidden);
    if result.timed_out {
        return say(false, stopped(by_owner));
    }
    if result.stderr.starts_with("could not start the program") {
        return say(false, &format!("{name} could not be started"));
    }
    if result.exit_code != Some(0) {
        let code = result.exit_code.map_or_else(|| "null".into(), |c| c.to_string());
        return match reason_of(result.stderr) {
            Some(reason) => say(false, reason),
            None => say(false, &format!("{name} exited with code {code}")),
        };
    }
    match describe(result.stdout) {
        Some(detail) => say(true, &detail),
        None => say(false, &format!("{name} gave an answer that was not as expected")),
    }
}

/// The answer of the redis check. `result` is that of `exchange`.
pub fn resp_verdict<S: AsRef<str>>(result: &Checked<'_>, hidden: &[S], by_owner: bool) -> Verdict {
    let say = |ok, detail: &str| answer(ok, detail, hidden);
    if result.timed_out {
        return say(false, stopped(by_owner));
    }
    if result.exit_code == Some(0) {
        return if js::trim(result.stdout) == "PONG" {
            say(true, "PONG")
        } else {
            say(false, "the server did not answer PONG")
        };
    }
    let text = format!("{} {}", result.stderr, result.stdout);
    say(false, reason_of(&text).unwrap_or("the server answered with an error"))
}

#[cfg(test)]
mod tests;
