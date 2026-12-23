//! What a call makes of an outcome when the target is refused, or is being refused by another call.

use super::*;
use ksp_base::mcp_names::REFUSED_REASONS;

const REFUSED: &str = "the target jira is not available: its login must be renewed by the owner";

fn target(login: &str) -> Object {
    let target = json!({ "name": "jira", "url": "https://api.example.com/mcp", "login": login });
    target.as_object().cloned().unwrap_or_default()
}

fn http(status: f64) -> Outcome {
    Outcome::Http(HttpError {
        status: Some(status),
        ..HttpError::default()
    })
}

fn unsent() -> Outcome {
    Outcome::Unreachable {
        reason: None,
        not_sent: true,
    }
}

fn answer(login: &str, refusal: &Refusal, outcome: &Outcome) -> Performed {
    let with = AnswerCtx {
        max_bytes: 100,
        seconds: 1.0,
        hidden: &[],
        oauth: false,
    };
    after_call(&target(login), refusal, outcome, &with)
}

fn refused_already() -> Refusal {
    let refusal = Refusal::default();
    refusal.refuse(TOKEN_REFUSED);
    refusal
}

#[test]
fn only_a_401_or_a_header_never_made_gives_the_fixed_text_once_another_call_refused() {
    for outcome in [http(401.0), unsent()] {
        assert_eq!(answer("token", &refused_already(), &outcome).stderr, REFUSED);
    }
    for (outcome, stderr) in [
        (http(500.0), "the MCP server answered HTTP 500"),
        (http(403.0), "the MCP server answered HTTP 403"),
        (Outcome::CutOff, "the answer of the MCP server was cut off"),
        (Outcome::TooLarge, "the answer of the MCP server was too large to read"),
        (
            Outcome::Unreachable {
                reason: None,
                not_sent: false,
            },
            "the MCP server could not be reached",
        ),
    ] {
        assert_eq!(answer("token", &refused_already(), &outcome).stderr, stderr);
    }
    // A header never made while the target is not refused is a server out of reach.
    assert_eq!(
        answer("token", &Refusal::default(), &unsent()).stderr,
        "the MCP server could not be reached"
    );
}

#[test]
fn a_401_refuses_a_target_with_a_token_or_basic_login_only_and_the_core_is_told_once() {
    for (login, refuses) in [("token", true), ("basic", true), ("none", false)] {
        let told = Arc::new(Mutex::new(Vec::new()));
        let seen = told.clone();
        let refusal = Refusal {
            reason: Mutex::new(None),
            told: Some(Arc::new(move |reason: &str| lock(&seen).push(reason.to_owned()))),
        };
        for _ in 0..2 {
            let got = answer(login, &refusal, &http(401.0));
            assert_eq!(got.stderr == REFUSED, refuses, "{login}");
        }
        assert_eq!(refusal.get().is_some(), refuses);
        assert_eq!(lock(&told).len(), usize::from(refuses));
    }
}

#[test]
fn the_reasons_of_a_refused_target_are_a_closed_list() {
    assert_eq!(
        REFUSED_REASONS,
        [
            "the server refused the token",
            "the login ended: log in again"
        ]
    );
}

#[test]
fn what_a_failed_start_says_hides_every_secret_also_where_the_engine_did_not() {
    let said = Arc::new(Mutex::new(Vec::new()));
    let seen = said.clone();
    let say: Say = Arc::new(move |text: &str, _| lock(&seen).push(text.to_owned()));
    let (_stopper, stop) = tokio::sync::watch::channel(false);
    let hidden = ["s3cret-value".to_owned()];
    let failure = Failure {
        stop: &stop,
        say: &say,
        hidden: &hidden,
        local: false,
        secret: false,
    };
    let failed = failure.of("refused by s3cret-value", None, &["was s3cret-value".to_owned()]);
    assert_eq!(failed.error, UNREACHED);
    assert_eq!(
        *lock(&said),
        ["the MCP server failed: refused by [hidden]", "stderr: was [hidden]"]
    );
}
