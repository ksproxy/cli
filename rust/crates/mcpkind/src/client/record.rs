//! A request that is sent, until its report (`beginReport`, `conclude`).

use super::outcome::Outcome;
use super::report::{Again, Report, ReportKind};
use serde_json::Value;
use tokio::time::Instant;

pub(crate) struct Record {
    step: String,
    tool: Option<String>,
    again: Option<Again>,
    limit_ms: Option<u64>,
    /// When it was sent.
    pub at: Instant,
    /// The HTTP status of the response, once there is one.
    pub status: Option<u16>,
}

impl Record {
    pub fn new(method: &str, params: &Value, again: Option<Again>, limit_ms: Option<u64>) -> Record {
        let tool = (method == "tools/call")
            .then(|| params["name"].as_str().map(str::to_owned))
            .flatten();
        Record {
            step: method.to_owned(),
            tool,
            again,
            limit_ms,
            at: Instant::now(),
            status: None,
        }
    }

    /// The report of how it ended; None for a request that was never sent. `by_timeout`: the wait ended at its limit,
    /// not at a stop.
    pub fn over(self, outcome: &Outcome, by_timeout: bool) -> Option<Report> {
        let timeout = |limit: Option<u64>| limit.filter(|_| by_timeout).map(ReportKind::Timeout);
        let kind = match outcome {
            Outcome::Result { result, .. } => match result.get("tools").and_then(Value::as_array) {
                Some(tools) if self.step == "tools/list" => ReportKind::Tools(tools.len()),
                _ => ReportKind::Answered,
            },
            Outcome::Rpc { code, .. } => ReportKind::Rpc(*code),
            Outcome::Http(_) => ReportKind::Http,
            Outcome::Unreachable { not_sent: true, .. } => return None,
            Outcome::TimedOut => timeout(self.limit_ms).unwrap_or(ReportKind::None),
            Outcome::Unreachable { reason, .. } => {
                timeout(self.limit_ms).unwrap_or_else(|| ReportKind::Unreachable(reason.clone()))
            }
            Outcome::TooLarge => ReportKind::TooLarge,
            Outcome::NotJson => ReportKind::NotJson,
            Outcome::CutOff => ReportKind::CutOff,
            Outcome::Ended(_) | Outcome::InputRequired => ReportKind::None,
        };
        Some(Report {
            step: self.step,
            tool: self.tool,
            again: self.again,
            status: self.status,
            ms: u64::try_from(self.at.elapsed().as_millis()).unwrap_or(u64::MAX),
            outcome: kind,
        })
    }
}
