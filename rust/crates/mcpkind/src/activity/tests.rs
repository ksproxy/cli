//! The recorded answers of src/kinds/mcp/activity.js, and `activityOf`.

use super::*;
use ksp_base::answers;
use serde_json::Value;
use std::sync::Mutex;

fn report(value: &Value) -> Report {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let outcome = &value["outcome"];
    let kind = match outcome["kind"].as_str() {
        Some("answered") => ReportKind::Answered,
        Some("tools") => ReportKind::Tools(outcome["count"].as_u64().unwrap() as usize),
        Some("rpc") => ReportKind::Rpc(outcome["code"].as_f64()),
        Some("http") => ReportKind::Http,
        Some("timeout") => ReportKind::Timeout(outcome["limitMs"].as_u64().unwrap()),
        Some("cutOff") => ReportKind::CutOff,
        Some("tooLarge") => ReportKind::TooLarge,
        Some("notJson") => ReportKind::NotJson,
        Some("unreachable") => ReportKind::Unreachable(text(&outcome["reason"])),
        _ => ReportKind::None,
    };
    Report {
        step: value["step"].as_str().unwrap().to_owned(),
        tool: text(&value["tool"]),
        again: match value["again"].as_str() {
            Some("renew") => Some(Again::Renew),
            Some("resend") => Some(Again::Resend),
            _ => None,
        },
        status: value["status"].as_u64().map(|status| status as u16),
        ms: value["ms"].as_u64().unwrap(),
        outcome: kind,
    }
}

#[test]
fn activity_text_answers_as_node() {
    answers::check("kinds.mcp.activity", "activityText", |a| {
        let hidden: Vec<String> = a[1]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        Ok(activity_text(&report(&a[0]), &hidden).into())
    });
}

#[test]
fn a_line_is_said_only_with_v_and_with_what_is_hidden_then() {
    let said = Arc::new(Mutex::new(Vec::new()));
    let lines = said.clone();
    let say: Say = Arc::new(move |text: &str, output: bool| lines.lock().unwrap().push((text.to_owned(), output)));
    let held = Arc::new(Mutex::new(Vec::<String>::new()));
    let now = held.clone();
    let hidden: HiddenNow = Arc::new(move || now.lock().unwrap().clone());
    assert!(activity_of(false, say.clone(), hidden.clone()).is_none());
    let tell = activity_of(true, say, hidden).unwrap();
    let info = report(&serde_json::json!({
        "step": "tools/call", "tool": "tok-12345678", "status": 200, "ms": 1, "outcome": { "kind": "answered" }
    }));
    held.lock().unwrap().push("tok-12345678".to_owned());
    tell(&info);
    assert_eq!(
        *said.lock().unwrap(),
        [(
            "tools/call [hidden]       HTTP 200      1 ms  answered".to_owned(),
            false
        )]
    );
}
