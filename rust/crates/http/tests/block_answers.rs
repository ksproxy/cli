//! The functions of http-block.js against the recorded answers of Node.

use ksp_base::allowlist::{Decision, marked};
use ksp_base::answers;
use ksp_base::http::request::{Request, RequestOptions};
use ksp_http::block::{http_block_refusal, http_rule_warnings};
use serde_json::Value;

fn options(value: Option<&Value>) -> RequestOptions {
    RequestOptions {
        vhost_segment: value.and_then(|v| v.get("vhostSegment")) == Some(&Value::Bool(true)),
    }
}

fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

fn request(value: &Value) -> Request {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Request {
        method: text(&value["method"]),
        segments: texts(&value["segments"]),
        query: value["query"]
            .as_array()
            .map(|pairs| pairs.iter().map(|p| (text(&p[0]), text(&p[1]))).collect())
            .unwrap_or_default(),
        body: value.get("body").and_then(Value::as_str).map(str::to_owned),
    }
}

#[test]
fn http_block_refusal_answers_as_node() {
    answers::check_marked("kinds.engines.http-block", "httpBlockRefusal", |a, is_marked| {
        let run = || http_block_refusal(&request(&a[0]), &texts(&a[1]), options(a.get(2)));
        let got = if is_marked { marked(run) } else { run() };
        Ok(got.as_ref().map_or(Value::Null, Decision::to_json))
    });
}

#[test]
fn http_rule_warnings_answer_as_node() {
    answers::check("kinds.engines.http-block", "httpRuleWarnings", |a| {
        let target = a[0].as_object().ok_or("no target")?;
        Ok(http_rule_warnings(target, options(a.get(1))).into())
    });
}
