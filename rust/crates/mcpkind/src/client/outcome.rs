//! What one request to an MCP server came to (the outcome objects of mcp-client.js).

use crate::oauth_http::Challenge;
use serde_json::Value;

/// How a server ended: a signal, an exit code, or neither when ksproxy closed the connection (HTTP).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct End {
    pub code: Option<i32>,
    pub signal: Option<String>,
}

/// A status that is no answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HttpError {
    pub status: Option<f64>,
    /// The seconds of `Retry-After`, when there are some.
    pub retry_after: Option<f64>,
    pub challenge: Option<Challenge>,
}

/// One outcome.
#[derive(Clone, PartialEq)]
pub enum Outcome {
    /// An answer with a result object. `truncated`: a reader stopped at its limit.
    Result {
        result: Value,
        truncated: bool,
        /// The size of the message as it was received.
        bytes: usize,
    },
    TimedOut,
    Rpc {
        code: Option<f64>,
        message: String,
    },
    Http(HttpError),
    /// Nothing answered; `reason` is a fixed text. `not_sent`: the request never left ksproxy.
    Unreachable {
        reason: Option<String>,
        not_sent: bool,
    },
    CutOff,
    Ended(End),
    InputRequired,
    TooLarge,
    NotJson,
}

// The texts are the server's: they can repeat a secret.
impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Outcome::Result { .. } => "Result(***)",
            Outcome::TimedOut => "TimedOut",
            Outcome::Rpc { .. } => "Rpc(***)",
            Outcome::Http(_) => "Http",
            Outcome::Unreachable { .. } => "Unreachable",
            Outcome::CutOff => "CutOff",
            Outcome::Ended(_) => "Ended",
            Outcome::InputRequired => "InputRequired",
            Outcome::TooLarge => "TooLarge",
            Outcome::NotJson => "NotJson",
        })
    }
}
