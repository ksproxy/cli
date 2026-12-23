//! src/kinds/mcp/activity.js: the line of start -v for one request that ksproxy sent to an MCP server: the step, the
//! HTTP status, the milliseconds and an outcome from a fixed list. The one piece that the server writes is the name of a
//! tool; it is cleaned, clipped and hidden like any server text.

use crate::client::{Again, Report, ReportKind, clean_line, shown_text};
use ksp_base::http::hide::hide_secrets;
use ksp_base::js;
use ksp_base::traits::Say;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

const TOOL_CHARS: usize = 64;
const STEP_WIDTH: usize = 24;
const STATUS_WIDTH: usize = 8;
const MS_WIDTH: usize = 8;

/// The texts to hide at the time of a line: a login adds each token it gets.
pub type HiddenNow = Arc<dyn Fn() -> Vec<String> + Send + Sync>;
/// `onActivity` of a connect.
pub type OnActivity = Arc<dyn Fn(&Report) + Send + Sync>;

/// Tells the caller, as `reporter` of Node does: a callback that panics changes nothing, not the call and not the task
/// that reads the server.
pub(crate) fn tell(on_activity: &OnActivity, report: &Report) {
    let _ = catch_unwind(AssertUnwindSafe(|| on_activity(report)));
}

fn outcome_text(info: &Report) -> String {
    let status = || {
        info.status
            .map_or_else(|| "null".to_owned(), |status| status.to_string())
    };
    match &info.outcome {
        ReportKind::Answered => "answered".to_owned(),
        ReportKind::Tools(1) => "1 tool".to_owned(),
        ReportKind::Tools(count) => format!("{count} tools"),
        ReportKind::Rpc(None) => "JSON-RPC error".to_owned(),
        ReportKind::Rpc(Some(code)) => format!("JSON-RPC error {}", js::number_text(*code)),
        ReportKind::Http => format!("HTTP {}", status()),
        ReportKind::Timeout(limit) => format!("no answer within {} s", limit.div_ceil(1000)),
        ReportKind::CutOff => "answer cut off".to_owned(),
        ReportKind::TooLarge => "answer too large".to_owned(),
        ReportKind::NotJson => "answer not JSON".to_owned(),
        ReportKind::Unreachable(reason) => reason.clone().unwrap_or_else(|| "no response".to_owned()),
        ReportKind::None => "no response".to_owned(),
    }
}

/// The text of the line after the target: STEP  STATUS  MS  OUTCOME.
pub fn activity_text(info: &Report, hidden: &[String]) -> String {
    let mut step = match &info.tool {
        Some(tool) if info.step == "tools/call" => {
            format!("tools/call {}", shown_text(tool, hidden, TOOL_CHARS, clean_line))
        }
        _ => info.step.clone(),
    };
    if let Some(again) = info.again {
        let word = match again {
            Again::Renew => "renew",
            Again::Resend => "resend",
        };
        step = format!("{step} ({word})");
    }
    let status = info
        .status
        .map_or_else(|| "-".to_owned(), |status| format!("HTTP {status}"));
    let line = [
        js::pad_end(&step, STEP_WIDTH, " "),
        js::pad_end(&status, STATUS_WIDTH, " "),
        js::pad_start(&format!("{} ms", info.ms), MS_WIDTH, " "),
        outcome_text(info),
    ]
    .join("  ");
    hide_secrets(&line, hidden, true)
}

/// The `onActivity` of a target's connect: only with -v, so that nothing is built without it.
pub fn activity_of(verbose: bool, say: Say, hidden_now: HiddenNow) -> Option<OnActivity> {
    verbose.then(|| -> OnActivity { Arc::new(move |info: &Report| say(&activity_text(info, &hidden_now()), false)) })
}

#[cfg(test)]
mod tests;
