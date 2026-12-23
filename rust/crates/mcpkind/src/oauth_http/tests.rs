//! The recorded answers of src/kinds/mcp/oauth-http.js, and cases of test/oauth-discover.test.js.

use super::*;
use ksp_base::answers;
use serde_json::{Value, json};
use std::time::Instant;

const MODULE: &str = "kinds.mcp.oauth-http";

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

#[test]
fn the_texts_of_a_login_answer_as_node() {
    answers::check(MODULE, "holdsHidden", |a| {
        Ok(holds_hidden(a[0].as_str().ok_or("no text")?, &texts(&a[1])).into())
    });
    answers::check(MODULE, "loginUrlProblem", |a| {
        Ok(login_url_problem(&a[0]).map_or(Value::Null, Into::into))
    });
    answers::check(MODULE, "plainLoginHosts", |a| {
        let addresses = a[0].as_array().ok_or("no list")?;
        let local = a
            .get(1)
            .map_or_else(|| ksp_base::checks::LOCAL_HOSTS.map(str::to_owned).to_vec(), texts);
        Ok(plain_login_hosts(addresses, &local).into())
    });
    answers::check(MODULE, "resourceOf", |a| {
        Ok(resource_of(a[0].as_str().ok_or("no url")?).into())
    });
    answers::check(MODULE, "parseChallenge", |a| {
        let found = a[0].as_str().and_then(parse_challenge);
        Ok(found.map_or(
            Value::Null,
            |c| json!({ "error": c.error, "scope": c.scope, "resourceMetadata": c.resource_metadata }),
        ))
    });
}

#[test]
fn parse_challenge_stays_fast_on_a_long_header() {
    for header in [
        "a=\"".repeat(70_000),
        "x ".repeat(100_000),
        "Bearer ".repeat(30_000),
        "\\".repeat(200_000),
        "a".repeat(200_000),
    ] {
        let started = Instant::now();
        parse_challenge(&header);
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }
}

#[test]
fn the_port_and_the_host_are_read_as_they_are_written() {
    let holds = |text: &str, value: &str| holds_hidden(text, &[value.to_owned()]);
    assert!(holds("https://HOST1.example:0443/x", "0443"));
    assert!(holds("https://user@[::1]:9/x", "[::1]"));
    assert!(holds("https://Sec.example/x", "SEC"));
    assert!(!holds("https://example.com/token", "to"));
}

#[test]
fn a_scope_name_is_printable_ascii_without_space_quote_and_backslash() {
    assert!(is_scope_name("read:a_b.c-d!#") && is_scope_name(&"a".repeat(128)));
    for bad in ["", "a b", "a\"", "a\\", "é", "a\t", &"a".repeat(129)] {
        assert!(!is_scope_name(bad), "{bad:?}");
    }
}
