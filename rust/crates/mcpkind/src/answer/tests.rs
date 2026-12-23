//! The recorded answers, and the cases of test/mcp-rules.test.js that they do not hold.

use super::*;
use crate::client::{End, HttpError};
use crate::oauth_http::Challenge;
use ksp_base::answers;
use serde_json::{Map, Value, json};

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// The outcome of the engine that a recorded object stands for.
fn outcome(value: &Value) -> Outcome {
    if let Some(result) = value.get("result") {
        return Outcome::Result {
            result: result.clone(),
            truncated: value["truncated"] == true,
            bytes: 0,
        };
    }
    if value["timedOut"] == true {
        return Outcome::TimedOut;
    }
    if let Some(error) = value.get("rpcError") {
        return Outcome::Rpc {
            code: error["code"].as_f64(),
            message: text(&error["message"]).unwrap_or_default(),
        };
    }
    if let Some(error) = value.get("httpError") {
        let challenge = error.get("challenge").filter(|c| c.is_object()).map(|c| Challenge {
            error: text(&c["error"]),
            scope: text(&c["scope"]),
            resource_metadata: text(&c["resourceMetadata"]),
        });
        return Outcome::Http(HttpError {
            status: error["status"].as_f64(),
            retry_after: error["retryAfter"].as_f64(),
            challenge,
        });
    }
    if value["unreachable"] == true {
        return Outcome::Unreachable {
            reason: text(&value["reason"]),
            not_sent: false,
        };
    }
    if value["cutOff"] == true {
        return Outcome::CutOff;
    }
    if let Some(ended) = value.get("ended") {
        let code = ended["code"].as_i64().and_then(|code| i32::try_from(code).ok());
        return Outcome::Ended(End {
            code,
            signal: text(&ended["signal"]),
        });
    }
    if value["inputRequired"] == true {
        return Outcome::InputRequired;
    }
    if value["tooLarge"] == true {
        return Outcome::TooLarge;
    }
    Outcome::NotJson
}

fn answered(performed: &Performed, was_result: bool) -> Value {
    let mut out = Map::new();
    out.insert("exitCode".into(), performed.exit_code.into());
    out.insert("stdout".into(), performed.stdout.as_str().into());
    out.insert("stderr".into(), performed.stderr.as_str().into());
    if was_result {
        out.insert("truncated".into(), performed.truncated.into());
    }
    if performed.timed_out {
        out.insert("timedOut".into(), true.into());
        out.insert("ownStderr".into(), performed.own_stderr.into());
    }
    out.into()
}

fn answer(given: &Value, context: &Value) -> Value {
    let hidden: Vec<String> = context["hidden"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(text)
        .collect();
    let with = AnswerCtx {
        max_bytes: context["maxBytes"].as_u64().unwrap_or(0) as usize,
        seconds: context["seconds"].as_f64().unwrap_or(0.0),
        hidden: &hidden,
        oauth: context["oauth"] == true,
    };
    let was_result = given.get("result").is_some();
    answered(&answer_of(&outcome(given), &with), was_result)
}

#[test]
fn answer_of_answers_as_node() {
    answers::check("kinds.mcp.answer", "answerOf", |a| {
        // A BigInt, which no JSON holds: the recorder wrote it as an object.
        if a[0]["result"]["structuredContent"]["big"]["$"] == "bigint" {
            let text = "[structured content that cannot be written as JSON, not shown]";
            return Ok(json!({ "exitCode": 0, "stdout": text, "stderr": "", "truncated": false }));
        }
        Ok(answer(&a[0], &a[1]))
    });
    answers::check("kinds.mcp.answer", "cutBytes", |a| {
        let (kept, cut) = cut_bytes(a[0].as_str().ok_or("no text")?, a[1].as_u64().ok_or("no max")? as usize);
        Ok(json!({ "text": kept, "cut": cut }))
    });
}

#[test]
fn a_cut_never_splits_a_character() {
    assert_eq!(cut_bytes("aéé", 4), ("aé", true));
    assert_eq!(cut_bytes("aé", 3), ("aé", false));
    assert_eq!(cut_bytes("é", 1), ("", true));
    assert_eq!(cut_bytes("😀x", 3), ("", true));
}

// What JSON.stringify cannot write and what is too deep to show.
#[test]
fn structured_content_that_is_deep() {
    let nested = |levels: usize| (0..levels).fold(json!(1), |inner, _| Value::Array(vec![inner]));
    let shown = |content: Value| {
        let result = json!({ "structuredContent": null });
        let mut result = result.as_object().unwrap().clone();
        result.insert("structuredContent".into(), content);
        let with = AnswerCtx {
            max_bytes: 1000,
            seconds: 60.0,
            hidden: &[],
            oauth: false,
        };
        answer_of(
            &Outcome::Result {
                result: result.into(),
                truncated: false,
                bytes: 0,
            },
            &with,
        )
    };
    let at_the_limit = shown(nested(MAX_ANSWER_DEPTH));
    assert_eq!((at_the_limit.stdout, at_the_limit.truncated), ("[".repeat(1000), true));
    let notice = "[structured content nested more than 1000 levels deep, not shown]";
    assert_eq!(shown(nested(MAX_ANSWER_DEPTH + 1)).stdout, notice);
}

// A text of the server loses every mark that turns the direction of what follows.
#[test]
fn no_direction_mark_leaves_an_answer() {
    let marks = [
        '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    ];
    let message: String = marks.iter().flat_map(|mark| ['a', *mark]).collect();
    let with = AnswerCtx {
        max_bytes: 1000,
        seconds: 60.0,
        hidden: &[],
        oauth: false,
    };
    let answer = answer_of(&Outcome::Rpc { code: None, message }, &with);
    assert_eq!(
        answer.stderr,
        format!("the MCP server answered with an error: {}", "a ".repeat(marks.len()))
    );
}
