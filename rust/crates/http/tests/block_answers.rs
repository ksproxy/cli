//! The functions of http-block.js against the recorded answers of Node.

mod common;

use common::{request, texts};
use ksp_base::allowlist::{Decision, marked};
use ksp_base::answers;
use ksp_base::http::request::RequestOptions;
use ksp_http::block::{http_block_refusal, http_rule_warnings};
use serde_json::Value;

fn options(value: Option<&Value>) -> RequestOptions {
    RequestOptions {
        vhost_segment: value.and_then(|v| v.get("vhostSegment")) == Some(&Value::Bool(true)),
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
