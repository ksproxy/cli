//! src/kinds/mcp/answer.js: the answer of one tools/call as the result of perform.
//!
//! Texts of the server that are not the answer itself (a MIME type, a part type, a link, an error message) have every
//! hidden text of the target hidden first, then lose their control characters and are clipped.

use crate::client::{Outcome, end_text, shown_text};
use crate::oauth_http::is_scope_name;
use ksp_base::js;
use ksp_base::shared::too_deep;
use ksp_base::traits::Performed;
use serde_json::{Map, Value};

/// The most levels of a structured answer that is shown.
pub const MAX_ANSWER_DEPTH: usize = 1000;
const ERROR_CHARS: usize = 1000;
const MIME_CHARS: usize = 100;
const LINK_CHARS: usize = 1000;
const MAX_SHOWN_SCOPES: usize = 20;
const SCOPES_CHARS: usize = MAX_SHOWN_SCOPES * 129;
pub const INPUT_REQUIRED: &str = "the server asked for input, which ksproxy does not give";
/// The start of the error the HTTP transport gives, without sending anything, for a value that cannot go in a header.
pub const NOT_SENT: &str = "ksproxy cannot send this call:";

/// What an answer is shown with: the time limit the call had, and the texts to hide. `oauth`: the target has a browser
/// login, the only one whose scopes the inventory takes.
pub struct AnswerCtx<'a> {
    pub max_bytes: usize,
    pub seconds: f64,
    pub hidden: &'a [String],
    pub oauth: bool,
}

fn as_spaces(text: &str) -> String {
    let control = |c: char| matches!(c, '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    text.replace(control, " ")
}

fn plain(text: &str, max: usize, hidden: &[String]) -> String {
    shown_text(text, hidden, max, as_spaces)
}

fn performed(exit_code: Option<i32>, stdout: String, stderr: String) -> Performed {
    Performed {
        exit_code,
        stdout,
        stderr,
        http_status: None,
        timed_out: false,
        truncated: false,
        cut_off: false,
        own_stderr: false,
    }
}

fn failed(stderr: impl Into<String>) -> Performed {
    performed(Some(1), String::new(), stderr.into())
}

/// The bytes that base64 data stands for, without decoding it.
fn decoded_bytes(data: Option<&Value>) -> usize {
    let Some(data) = data.and_then(Value::as_str) else {
        return 0;
    };
    let padding = if data.ends_with("==") {
        2
    } else {
        usize::from(data.ends_with('='))
    };
    (js::len(data) * 3 / 4).saturating_sub(padding)
}

/// A value that is not there or null gives `fallback`, any other as `String` writes it.
fn or_text(value: Option<&Value>, fallback: &str) -> String {
    value
        .filter(|value| !value.is_null())
        .map_or_else(|| fallback.to_owned(), js::to_text)
}

fn mime_of(part: &Map<String, Value>, hidden: &[String]) -> String {
    part.get("mimeType")
        .and_then(Value::as_str)
        .map_or_else(|| "no type".to_owned(), |mime| plain(mime, MIME_CHARS, hidden))
}

/// The text of one content part, or its one line when it is not text.
fn part_text(part: &Value, hidden: &[String]) -> String {
    let Some(part) = part.as_object() else {
        return "[a part that is not an object, not shown]".to_owned();
    };
    let kind = part.get("type").and_then(Value::as_str);
    match kind {
        Some("text") => {
            let text = part.get("text").and_then(Value::as_str);
            return text.map_or_else(|| "[a text part without text, not shown]".to_owned(), str::to_owned);
        }
        Some(binary @ ("image" | "audio")) => {
            let (mime, bytes) = (mime_of(part, hidden), decoded_bytes(part.get("data")));
            return format!("[{binary}, {mime}, {bytes} bytes, not shown]");
        }
        Some("resource") => {
            if let Some(resource) = part.get("resource").and_then(Value::as_object) {
                if let Some(text) = resource.get("text").and_then(Value::as_str) {
                    return text.to_owned();
                }
                let (mime, bytes) = (mime_of(resource, hidden), decoded_bytes(resource.get("blob")));
                return format!("[resource, {mime}, {bytes} bytes, not shown]");
            }
        }
        Some("resource_link") => {
            return format!("[link: {}]", plain(&or_text(part.get("uri"), ""), LINK_CHARS, hidden));
        }
        _ => {}
    }
    let kind = plain(&or_text(part.get("type"), "none"), MIME_CHARS, hidden);
    format!("[a part of type {kind}, not shown]")
}

fn has_text(part: &Value) -> bool {
    match part["type"].as_str() {
        Some("text") => true,
        Some("resource") => part["resource"]["text"].is_string(),
        _ => false,
    }
}

/// The first `max_bytes` bytes of a text, cut before a character that does not fit whole, and whether it was cut.
pub fn cut_bytes(text: &str, max_bytes: usize) -> (&str, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text.get(..end).unwrap_or_default(), true)
}

/// structuredContent as compact JSON, not shown when it is nested too deep.
fn structured_text(value: &Value) -> String {
    if too_deep(value, MAX_ANSWER_DEPTH) {
        return format!("[structured content nested more than {MAX_ANSWER_DEPTH} levels deep, not shown]");
    }
    js::stringify(value)
}

fn result_text(result: &Value, truncated: bool, with: &AnswerCtx<'_>) -> Performed {
    let content = result
        .get("content")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let parts: Vec<String> = content.iter().map(|part| part_text(part, with.hidden)).collect();
    let mut text = parts.join("\n");
    if !content.iter().any(has_text)
        && let Some(structured) = result.get("structuredContent")
    {
        let structured = structured_text(structured);
        let pieces: Vec<&str> = [text.as_str(), structured.as_str()]
            .into_iter()
            .filter(|piece| !piece.is_empty())
            .collect();
        text = pieces.join("\n");
    }
    let (kept, cut) = cut_bytes(&text, with.max_bytes);
    let exit_code = i32::from(result.get("isError") == Some(&Value::Bool(true)));
    let kept = kept.to_owned();
    Performed {
        truncated: truncated || cut,
        ..performed(Some(exit_code), kept, String::new())
    }
}

/// The scope names of a 403 for a missing scope, as the answer names them.
fn scopes_text(scope: Option<&str>, hidden: &[String]) -> String {
    let names: Vec<&str> = scope.map_or_else(Vec::new, |scope| {
        scope.split(' ').filter(|name| !name.is_empty()).collect()
    });
    if names.is_empty() || names.len() > MAX_SHOWN_SCOPES || !names.iter().all(|name| is_scope_name(name)) {
        return "more scopes".to_owned();
    }
    plain(&names.join(" "), SCOPES_CHARS, hidden)
}

/// The result of perform for one outcome.
pub fn answer_of(outcome: &Outcome, with: &AnswerCtx<'_>) -> Performed {
    match outcome {
        Outcome::Result { result, truncated, .. } => result_text(result, *truncated, with),
        Outcome::TimedOut => Performed {
            timed_out: true,
            own_stderr: true,
            exit_code: None,
            ..failed(format!(
                "the MCP server did not answer within {} seconds",
                js::number_text(with.seconds)
            ))
        },
        Outcome::Rpc { message, .. } => {
            let message = plain(message, ERROR_CHARS, with.hidden);
            if js::trim(&message).is_empty() {
                failed("the MCP server answered with an error, without a message")
            } else if message.starts_with(NOT_SENT) {
                failed(message)
            } else {
                failed(format!("the MCP server answered with an error: {message}"))
            }
        }
        Outcome::Http(error) => {
            if with.oauth
                && error.status == Some(403.0)
                && let Some(challenge) = &error.challenge
                && challenge.error.as_deref() == Some("insufficient_scope")
            {
                let scopes = scopes_text(challenge.scope.as_deref(), with.hidden);
                return failed(format!(
                    "the login does not allow this: the server asks for {scopes}; add them to \"scopes\" and start again"
                ));
            }
            let whole = |number: &f64| number.fract() == 0.0;
            let retry = error.retry_after.filter(|seconds| whole(seconds) && *seconds >= 0.0);
            let retry = retry.map_or_else(String::new, |s| format!(", retry after {} seconds", js::number_text(s)));
            let status = error
                .status
                .filter(whole)
                .map_or_else(|| "?".to_owned(), js::number_text);
            failed(format!("the MCP server answered HTTP {status}{retry}"))
        }
        Outcome::Unreachable { reason, .. } => {
            let reason = reason.as_ref().map_or_else(String::new, |reason| format!(": {reason}"));
            failed(format!("the MCP server could not be reached{reason}"))
        }
        Outcome::CutOff => failed("the answer of the MCP server was cut off"),
        Outcome::Ended(end) => failed(end_text(end)),
        Outcome::InputRequired => failed(INPUT_REQUIRED),
        Outcome::TooLarge => failed("the answer of the MCP server was too large to read"),
        Outcome::NotJson => failed("the MCP server gave an answer that ksproxy cannot read"),
    }
}

#[cfg(test)]
mod tests;
