//! What the two sides of the call socket share (src/broker.js): the limits, the fixed texts of a call that failed, and
//! whether a session listens. The server and `askCall` themselves are the part wire.

use crate::js;
use crate::text::clip;
use serde_json::json;

/// The longest answer line of a brokered call.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024 * 1024;

/// The fixed texts of a call that failed (`CALL_FAILED`).
pub mod call_failed {
    pub const NO_ANSWER: &str = "the session did not answer";
    pub const TIMED_OUT: &str = "the session did not answer in time";
    pub const UNSENDABLE: &str = "the call could not be sent";
    pub const REPLY_TOO_LARGE: &str = "the answer is too large";
    pub const BAD_REPLY: &str = "the answer could not be read";
    pub const BAD_REQUEST: &str = "the call could not be read";
    pub const FAILED: &str = "the call failed inside the session";
    pub const NOT_OPEN: &str = "this target is not open in the session";
}

/// The answer of a call, as the line of the socket holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub is_error: bool,
}

/// What `askCall` gives. It never fails: a call that could not be made is a refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallAnswer {
    pub answer: Answer,
    /// Set for a call that never reached the session, so the session cannot audit it: the caller does.
    pub not_sent: Option<NotSent>,
}

/// Why a call was not sent, for the audit log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotSent {
    pub reason: String,
    pub short: String,
}

/// `REFUSED (<word> <name>): <why>`, or without the brackets when no target is known.
pub fn call_refusal(why: &str, target: Option<(&str, &str)>) -> Answer {
    let whose = target.map_or_else(String::new, |(word, name)| format!(" ({word} {})", clip(name, 64)));
    Answer {
        text: format!("REFUSED{whose}: {why}"),
        is_error: true,
    }
}

/// The bytes of the line that holds the answer.
pub fn answer_bytes(answer: &Answer) -> usize {
    let line = json!({"text": answer.text, "isError": answer.is_error});
    js::stringify(&line).len() + 1
}

/// Whether something listens on the socket.
pub async fn call_socket_open(socket: &str) -> bool {
    tokio::net::UnixStream::connect(socket).await.is_ok()
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use crate::answers::{self, Thrown};
    use serde_json::Value;

    #[test]
    fn call_refusal_answers_as_node() {
        answers::check("broker", "callRefusal", |a| {
            let why = a[0].as_str().ok_or("no why")?;
            let target = a.get(1).and_then(Value::as_str).zip(a.get(2).and_then(Value::as_str));
            let got = call_refusal(why, target);
            Ok::<_, Thrown>(json!({"text": got.text, "isError": got.is_error}))
        });
        assert_eq!(
            call_refusal(call_failed::NOT_OPEN, None).text,
            "REFUSED: this target is not open in the session"
        );
        let long = "n".repeat(70);
        let refused = call_refusal("x", Some(("ssh", &long)));
        assert_eq!(refused.text, format!("REFUSED (ssh {}\u{2026}): x", "n".repeat(63)));
    }

    #[test]
    fn answer_bytes_counts_the_line() {
        let answer = Answer {
            text: "a\u{e9}\n".into(),
            is_error: false,
        };
        assert_eq!(
            answer_bytes(&answer),
            "{\"text\":\"a\u{e9}\\n\",\"isError\":false}\n".len()
        );
    }

    #[tokio::test]
    async fn a_socket_is_open_only_while_something_listens() {
        let path = std::env::temp_dir().join(format!("ksp-broker-{}", tmp_names::tag()));
        std::fs::remove_file(&path).ok();
        let path = path.to_str().unwrap();
        assert!(!call_socket_open(path).await);
        let listener = tokio::net::UnixListener::bind(path).unwrap();
        assert!(call_socket_open(path).await);
        drop(listener);
        assert!(!call_socket_open(path).await);
        std::fs::remove_file(path).ok();
    }
}
