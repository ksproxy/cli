use super::*;
use crate::answers;
use serde_json::{Value, json};

#[test]
fn the_header_name_functions_answer_as_node() {
    answers::check("kinds.engines.http", "headerNameProblem", |a| {
        Ok(header_name_problem(&a[0]).map_or(Value::Null, Value::from))
    });
    answers::check("kinds.engines.http", "headerNameWarnings", |a| {
        let text = |v: &Value| v.as_str().map(str::to_owned).ok_or("no text");
        Ok(header_name_warnings(&text(&a[0])?, &text(&a[1])?).into())
    });
}

const BAD_FORM: &str = "must be letters, digits and \"-\", and not one of host, content-length, transfer-encoding, connection, cookie, authorization, accept, content-type, proxy-authorization, proxy-connection, trailer";

// test/http-engine.test.js
#[test]
fn a_header_that_ksproxy_or_node_sets_itself_is_no_login_header() {
    assert_eq!(header_name_problem(&json!("X-Api-Key")), None);
    let long = "x".repeat(65);
    for name in [
        "Host",
        "content-length",
        "Transfer-Encoding",
        "connection",
        "Cookie",
        "AUTHORIZATION",
        "accept",
        "Content-Type",
        "Proxy-Authorization",
        "proxy-connection",
        "Trailer",
        "X Key",
        "X:Key",
        "",
        &long,
    ] {
        assert_eq!(header_name_problem(&json!(name)), Some(BAD_FORM.to_owned()), "{name}");
    }
    for name in [json!(5), json!(null)] {
        assert_eq!(header_name_problem(&name), Some(BAD_FORM.to_owned()), "{name}");
    }
    // test/http-wide.test.js: a name that changes what the server does is refused with its own text.
    assert_eq!(
        header_name_problem(&json!("X-HTTP-Method-Override")),
        Some("is a name that can make the server use another method, path or host than the rule allowed, so it is refused".to_owned())
    );
}

#[test]
fn a_name_that_is_read_for_another_purpose_gives_a_warning() {
    assert_eq!(
        header_name_warnings("X-Api-Key", "auth.headerName"),
        Vec::<String>::new()
    );
    assert_eq!(
        header_name_warnings("Origin", "auth.headerName"),
        [
            "auth.headerName: this header name is read by ksproxy, the server or a proxy for another purpose than a login; it may not do what you expect"
        ]
    );
}
