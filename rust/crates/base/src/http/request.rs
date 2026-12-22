//! The strict reader of a request of src/kinds/engines/http.js, and the words of it that rules and a reviewer see.
//! Every field of the request is treated as hostile.

use crate::connection_string::try_decoded;
use crate::shared::{MAX_JSON_DEPTH, too_deep};
use crate::{js, text};
use serde_json::Value;

/// The methods that need no rule to name them; a rule that names another method allows it.
pub const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "DELETE", "PATCH"];
pub const BODY_WORD: &str = "+body";
/// The one method of letters that cannot be sent: it asks for a tunnel and gives no reply.
pub(crate) const UNSENDABLE: &str = "CONNECT";
pub const MAX_PATH_BYTES: usize = 2048;
pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const MAX_QUERY_NAMES: usize = 50;
const MAX_QUERY_NAME: usize = 256;
const MAX_QUERY_VALUE: usize = 2048;
const REQUEST_FIELDS: [&str; 4] = ["method", "path", "query", "body"];
const VHOST_WORD: &str = "/%2F";

/// A request that is refused: the text the agent gets, and its short form for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
    pub short: String,
}

fn refuse<T>(reason: impl Into<String>, short: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal {
        reason: reason.into(),
        short: short.into(),
    })
}

/// A request that passed the reader: the segments of the path as written, the query in the order given, and the body as
/// the JSON text that is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub segments: Vec<String>,
    pub query: Vec<(String, String)>,
    pub body: Option<String>,
}

/// The method in upper case: 1 to 20 letters, never CONNECT. Whether a rule must name it is for the refusals of rules.
fn read_method(method: Option<&Value>) -> Result<String, Refusal> {
    let Some(method) = method.and_then(Value::as_str) else {
        return refuse("method must be a string", "invalid method");
    };
    let upper = js::upper(method);
    if upper == UNSENDABLE {
        return refuse(
            "method CONNECT is not allowed: ksproxy never sends it, as it asks for a tunnel",
            "method not allowed",
        );
    }
    if method.is_empty() || method.len() > 20 || !method.bytes().all(|b| b.is_ascii_alphabetic()) {
        return refuse(
            format!(
                "method {} is not allowed: a method is 1 to 20 letters, and one other than GET, HEAD, POST, PUT, DELETE and PATCH needs a rule that names it",
                text::clip(method, 20)
            ),
            "method not allowed",
        );
    }
    Ok(upper)
}

/// Whether the segment is exactly %2F or %2f, the one encoded slash a kind may opt in to: RabbitMQ's default virtual
/// host "/".
pub(crate) fn is_vhost(segment: &str) -> bool {
    segment.eq_ignore_ascii_case("%2F")
}

/// The two hex digits after each "%", or `None` where one has not two of them.
fn encoded_bytes(path: &str) -> Option<Vec<u8>> {
    path.split('%')
        .skip(1)
        .map(|after| {
            let hex = after.get(..2).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
            u8::from_str_radix(hex, 16).ok()
        })
        .collect()
}

/// Bytes that may not be given percent-encoded: a control character, "%" (a second decoding), ".", "/", ";" and "\".
fn encoded_forbidden(byte: u8) -> bool {
    byte < 0x20 || byte == 0x7f || matches!(byte, b'%' | b'.' | b'/' | b';' | b'\\')
}

fn describe_char(c: char) -> String {
    let code = u32::from(c);
    if (0x21..=0x7e).contains(&code) {
        format!("\"{c}\"")
    } else {
        format!("U+{code:04X}")
    }
}

/// The segments of the path, each as written (percent-encodings kept). The order of the checks is the order a caller
/// sees the refusals in. With `vhost`, a segment that is exactly %2F or %2f is not checked for encodings; every other
/// check still applies to it.
fn read_path(path: Option<&Value>, vhost: bool) -> Result<Vec<String>, Refusal> {
    let Some(path) = path.and_then(Value::as_str) else {
        return refuse("path must be a string", "invalid path");
    };
    if path.len() > MAX_PATH_BYTES {
        return refuse(format!("path is longer than {MAX_PATH_BYTES} bytes"), "path too long");
    }
    if path.contains(|c: char| js::is_space(c) || c.is_control()) {
        return refuse(
            "path may not contain a space or a control character",
            "space or control character",
        );
    }
    if !path.starts_with('/') {
        return refuse(
            "path must start with \"/\": give the path only, the host comes from the target",
            "path not absolute",
        );
    }
    if path.contains(['?', '#']) {
        return refuse(
            "path may not contain \"?\" or \"#\": give the query in query",
            "query in path",
        );
    }
    if path.contains('\\') {
        return refuse("path may not contain a backslash", "backslash in path");
    }
    if path.contains('@') {
        return refuse("path may not contain \"@\"", "at sign in path");
    }
    if path.contains(';') {
        return refuse("path may not contain \";\"", "semicolon in path");
    }
    if path == "/" {
        return Ok(Vec::new());
    }
    let segments: Vec<&str> = path[1..].split('/').collect();
    if segments.contains(&"") {
        return refuse(
            "path may not contain an empty segment: no \"//\" and no \"/\" at the end",
            "empty segment",
        );
    }
    if segments.iter().any(|s| s.bytes().all(|b| b == b'.')) {
        return refuse("path may not contain a \".\" or \"..\" segment", "dot segment");
    }
    if encoded_bytes(path).is_none() {
        return refuse(
            "path has a \"%\" that is not followed by two hex digits",
            "bad percent-encoding",
        );
    }
    let checked: Vec<&str> = segments.iter().filter(|s| !(vhost && is_vhost(s))).copied().collect();
    let encoded = encoded_bytes(&checked.join("/")).unwrap_or_default();
    if encoded.into_iter().any(encoded_forbidden) {
        return refuse(
            "path may not encode \"/\", \"\\\", \".\", \";\", \"%\" or a control character",
            "encoded separator",
        );
    }
    // An overlong form such as %C0%AE for "." is no UTF-8.
    if segments.iter().any(|s| try_decoded(s).is_none()) {
        return refuse(
            "path has a percent-encoding that is not valid UTF-8",
            "invalid UTF-8 encoding",
        );
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || "/-._~!$&'()*+,=:%".contains(c);
    if let Some(odd) = path.chars().find(|&c| !allowed(c)) {
        let shown = describe_char(odd);
        return refuse(
            format!("path may not contain the character {shown}"),
            format!("character {shown} not allowed"),
        );
    }
    Ok(segments.into_iter().map(str::to_owned).collect())
}

fn query_value(name: &str, value: &Value) -> Result<String, Refusal> {
    match value {
        Value::Number(n) => Ok(js::number_text(n.as_f64().unwrap_or(f64::INFINITY))),
        Value::Bool(b) => Ok(b.to_string()),
        Value::String(value) => {
            if js::len(value) > MAX_QUERY_VALUE || value.contains(char::is_control) {
                return refuse(
                    format!("a query value must be at most {MAX_QUERY_VALUE} characters without control characters"),
                    "invalid query",
                );
            }
            Ok(value.clone())
        }
        _ => refuse(
            format!(
                "the query value of {} must be a string, a number, true or false",
                text::clip(name, 40)
            ),
            "invalid query",
        ),
    }
}

/// The query as a list of name and value strings. It is not matched against the rules, but a reviewer sees it.
fn read_query(query: Option<&Value>) -> Result<Vec<(String, String)>, Refusal> {
    let Some(query) = query else {
        return Ok(Vec::new());
    };
    let Some(entries) = query.as_object() else {
        return refuse("query must be an object of names and values", "invalid query");
    };
    if entries.len() > MAX_QUERY_NAMES {
        return refuse(
            format!("query has more than {MAX_QUERY_NAMES} names"),
            "query too large",
        );
    }
    js::object_order(entries.clone())
        .iter()
        .map(|(name, value)| {
            if name.is_empty() || js::len(name) > MAX_QUERY_NAME || name.contains(char::is_control) {
                return refuse(
                    format!("a query name must be 1 to {MAX_QUERY_NAME} characters without control characters"),
                    "invalid query",
                );
            }
            Ok((name.clone(), query_value(name, value)?))
        })
        .collect()
}

/// The body as the JSON text that is sent. A body on GET or HEAD is for the refusals of rules.
fn read_body(body: Option<&Value>) -> Result<Option<String>, Refusal> {
    let Some(body) = body else {
        return Ok(None);
    };
    if !body.is_object() && !body.is_array() {
        return refuse("body must be a JSON object or array", "invalid body");
    }
    if too_deep(body, MAX_JSON_DEPTH) {
        return refuse(
            format!("body is nested more than {MAX_JSON_DEPTH} levels deep"),
            "body too deep",
        );
    }
    let text = js::stringify(body);
    if text.len() > MAX_BODY_BYTES {
        return refuse("body is larger than 64 KiB", "body too large");
    }
    Ok(Some(text))
}

/// What a kind of target opts in to, as the options of the JavaScript functions. A kind holds one value and hands it to
/// the reader, the rules and the decision, so that they cannot differ.
#[derive(Debug, Clone, Copy, Default)]
pub struct RequestOptions {
    /// Lets a path segment be exactly %2F or %2f.
    pub vhost_segment: bool,
}

/// The reader. It checks the form only; what a rule may name (a method outside `METHODS`, a body on GET or HEAD, a
/// method override in the query) is refused by the rules.
pub fn read_request(input: &Value, options: RequestOptions) -> Result<Request, Refusal> {
    let Some(input) = input.as_object() else {
        return refuse("the request must be an object", "invalid request");
    };
    let fields = js::object_order(input.clone());
    if let Some(unknown) = fields.keys().find(|key| !REQUEST_FIELDS.contains(&key.as_str())) {
        return refuse(
            format!(
                "the request has an unknown field {}: a request has method, path, query and body only",
                text::clip(unknown, 40)
            ),
            "unknown field",
        );
    }
    let method = read_method(fields.get("method"))?;
    let segments = read_path(fields.get("path"), options.vhost_segment)?;
    let query = read_query(fields.get("query"))?;
    let body = read_body(fields.get("body"))?;
    Ok(Request {
        method,
        segments,
        query,
        body,
    })
}

/// A path segment as a word: its leading slash and the segment, and /%2F for a whole %2F or %2f.
pub(crate) fn segment_word(segment: &str) -> String {
    if is_vhost(segment) {
        VHOST_WORD.into()
    } else {
        format!("/{segment}")
    }
}

/// The method, one word per path segment written with its leading slash, then +body when a body is sent.
pub fn request_words(request: &Request) -> Vec<String> {
    let mut words = vec![request.method.clone()];
    words.extend(request.segments.iter().map(|s| segment_word(s)));
    if request.body.is_some() {
        words.push(BODY_WORD.into());
    }
    words
}

/// The words a reviewer sees: those of `request_words`, then one word per query name, a question mark and the name and
/// value encoded as they are sent. A word over the reviewer's length limit keeps the call from the reviewer, so nothing
/// is cut.
pub fn review_words(request: &Request) -> Vec<String> {
    let mut words = request_words(request);
    words.extend(
        request
            .query
            .iter()
            .map(|(name, value)| format!("?{}={}", js::encode_form(name), js::encode_form(value))),
    );
    words
}

#[cfg(test)]
mod tests;
