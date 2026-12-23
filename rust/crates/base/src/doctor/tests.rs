use super::*;
use crate::answers;
use serde_json::Value;

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

#[test]
fn shown_and_hidden_of_answer_as_node() {
    answers::check("kinds.engines.doctor", "shown", |a| {
        let text = a[0].as_str().map_or_else(|| a[0].to_string(), str::to_owned);
        Ok(shown(&text, &strings(&a[1])).into())
    });
    answers::check("kinds.engines.doctor", "hiddenOf", |a| {
        let secrets = a[0].as_object().ok_or("no secrets")?;
        let values = secrets.values().filter_map(Value::as_str);
        Ok(hidden_of(values, &strings(&a[1])).into())
    });
}

const SECRET: &str = "S3CR3T-doctor-hooks-b-unmistakable-91c4";

fn texts(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn no(detail: &str) -> Verdict {
    Verdict {
        ok: false,
        detail: detail.into(),
    }
}

fn yes(detail: &str) -> Verdict {
    Verdict {
        ok: true,
        detail: detail.into(),
    }
}

// test/doctor-hooks-services.test.js: shown
#[test]
fn a_detail_hides_the_secrets_has_no_control_character_and_is_short() {
    let text = format!("a {SECRET}\u{0}\u{1b}[31m  b\tc");
    assert_eq!(shown(&text, &texts(&[SECRET])), "a [hidden] [31m b c");
    assert_eq!(
        shown("xx abc abcdef", &texts(&["abc", "abcdef"])),
        "xx [hidden] [hidden]"
    );
    assert_eq!(shown("left alone", &texts(&[""])), "left alone");
    assert_eq!(shown("a\u{85}\u{9f}\u{7f}b\u{2028}c", &[] as &[String]), "a b c");
    assert_eq!(shown(&"y".repeat(300), &[] as &[String]).len(), 160 + 2);
}

#[test]
fn the_reason_of_a_failure_text_is_the_login_then_a_refusal_then_any_other() {
    for text in [
        "FATAL: password authentication failed for user",
        "ERROR 1045: Access denied",
        "Authentication failed",
        "not authorized on shop",
        "401 Unauthorized",
        "SASL error",
        "bad credentials",
        "NOAUTH",
        "WRONGPASS invalid password",
        "Forbidden",
        "permission denied for table",
        "connection refused: authentication",
    ] {
        assert_eq!(reason_of(text), Some("authentication failed"), "{text}");
    }
    assert_eq!(reason_of("Connection REFUSED"), Some("connection refused"));
    for text in [
        "could not connect to server",
        "Can't connect to MySQL",
        "cannot connect",
        "the server could not be reached",
        "host unreachable",
        "connection to server at x",
        "timeout expired",
        "No route to host",
        "name not known",
        "getaddrinfo ENOTFOUND",
    ] {
        assert_eq!(reason_of(text), Some("could not connect"), "{text}");
    }
    assert_eq!(reason_of("syntax error"), None);
}

fn result(exit_code: Option<i32>, stdout: &'static str, stderr: &'static str) -> Checked<'static> {
    Checked {
        exit_code,
        stdout,
        stderr,
        timed_out: false,
        reason: None,
    }
}

fn http(result: &Checked<'_>, stop: bool) -> Verdict {
    let describe = |body: &Value| body["status"].as_str().map(|s| format!("cluster {s}"));
    http_verdict(result, "GET /_cluster/health", &describe, &texts(&[SECRET]), stop)
}

#[test]
fn an_http_check_says_the_status_and_no_more() {
    let ok = result(Some(0), "HTTP 200\ncontent-type: a\n\n{\"status\":\"green\"}", "");
    assert_eq!(http(&ok, false), yes("cluster green"));
    let odd = "HTTP 200 from GET /_cluster/health, but the answer was not as expected";
    for body in ["HTTP 200\nx\n\nnot json", "HTTP 200\nx\n\n{}", "HTTP 200\n"] {
        assert_eq!(http(&result(Some(0), body, ""), false), no(odd), "{body:?}");
    }
    for (status, why) in [
        ("401", ": authentication failed"),
        ("403", ": not allowed"),
        ("500", ""),
    ] {
        let stdout: &'static str = format!("HTTP {status}\ncontent-type: a\n\nx").leak();
        let want = format!("HTTP {status} from GET /_cluster/health{why}");
        assert_eq!(http(&result(Some(1), stdout, ""), false), no(&want));
    }
    let unreached = result(Some(1), "", "the service could not be reached\n");
    assert_eq!(http(&unreached, false), no("could not connect"));
    let named = Checked {
        reason: Some("the server's certificate is for another host name"),
        ..result(Some(1), "", "")
    };
    assert_eq!(
        http(&named, false),
        no("could not connect: the server's certificate is for another host name")
    );
    let empty = Checked {
        reason: Some(""),
        ..result(Some(1), "", "")
    };
    assert_eq!(http(&empty, false), no("could not connect"));
    let late = Checked {
        timed_out: true,
        ..result(None, "", "")
    };
    assert_eq!(http(&late, false), no("timed out"));
    assert_eq!(http(&late, true), no("stopped"));
}

#[test]
fn a_client_check_says_what_went_wrong_without_the_text_of_the_program() {
    let describe = |out: &str| (out.trim_ascii() == "1").then(|| "connected".to_owned());
    let of = |r: &Checked<'_>| client_verdict(r, "psql", &describe, &[] as &[String], false);
    assert_eq!(of(&result(Some(0), "1\n", "")), yes("connected"));
    assert_eq!(
        of(&result(Some(0), "2", "")),
        no("psql gave an answer that was not as expected")
    );
    assert_eq!(
        of(&result(None, "", "could not start the program: nope")),
        no("psql could not be started")
    );
    assert_eq!(of(&result(Some(2), "", "Access denied")), no("authentication failed"));
    assert_eq!(of(&result(Some(2), "", "odd")), no("psql exited with code 2"));
    assert_eq!(of(&result(None, "", "odd")), no("psql exited with code null"));
    let late = Checked {
        timed_out: true,
        ..result(None, "", "")
    };
    assert_eq!(of(&late), no("timed out"));
}

#[test]
fn a_redis_check_wants_pong() {
    let of = |r: &Checked<'_>| resp_verdict(r, &texts(&[SECRET]), false);
    assert_eq!(of(&result(Some(0), "PONG\n", "")), yes("PONG"));
    assert_eq!(of(&result(Some(0), "OK\n", "")), no("the server did not answer PONG"));
    let refused = result(Some(1), "", "the server did not accept the credentials\n");
    assert_eq!(of(&refused), no("authentication failed"));
    let error = result(Some(1), "(error) WRONGPASS\n", "");
    assert_eq!(of(&error), no("authentication failed"));
    let other = result(Some(1), "(error) ERR x\n", "");
    assert_eq!(of(&other), no("the server answered with an error"));
    let late = Checked {
        timed_out: true,
        ..result(None, "", "")
    };
    assert_eq!(of(&late), no("timed out"));
}

#[test]
fn the_debug_text_of_what_was_checked_holds_no_output() {
    let checked = Checked {
        exit_code: Some(1),
        stdout: "hunter2",
        stderr: "hunter2",
        timed_out: false,
        reason: None,
    };
    let text = format!("{checked:?}");
    assert!(!text.contains("hunter2") && text.contains("*** 7 bytes"), "{text}");
}
