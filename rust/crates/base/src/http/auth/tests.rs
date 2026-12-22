use super::*;
use crate::answers::{self, is_undefined};
use crate::js;
use serde_json::{Value, json};

const MODULE: &str = "kinds.engines.http";

fn pairs(value: &Value) -> Vec<(&str, &str)> {
    if is_undefined(value) {
        return Vec::new();
    }
    value
        .as_object()
        .map(|o| o.iter().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?))).collect())
        .unwrap_or_default()
}

fn auth_of(value: &Value) -> Option<Auth> {
    if value.is_null() || is_undefined(value) {
        return None;
    }
    Auth::of(value)
}

fn headers_json(headers: &[(String, String)]) -> Value {
    Value::Object(headers.iter().map(|(k, v)| (k.clone(), v.clone().into())).collect())
}

#[test]
fn the_auth_functions_answer_as_node() {
    answers::check(MODULE, "schemePrefix", |a| {
        Ok(scheme_prefix(a[0].as_str().ok_or("no scheme")?).into())
    });
    answers::check(MODULE, "authVariables", |a| {
        Ok(auth_of(&a[0]).map_or_else(Vec::new, |a| a.variables()).into())
    });
    answers::check(MODULE, "authProblem", |a| {
        let auth = auth_of(&a[0]);
        Ok(auth_problem(auth.as_ref(), &pairs(&a[1])).map_or(Value::Null, Value::from))
    });
    answers::check(MODULE, "authHeader", |a| {
        Ok(headers_json(&auth_header(auth_of(&a[0]).as_ref(), &pairs(&a[1]))))
    });
    answers::check(MODULE, "encodedForms", |a| {
        let more: Vec<String> = a
            .get(2)
            .and_then(Value::as_array)
            .map(|m| m.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        Ok(encoded_forms(auth_of(&a[0]).as_ref(), &pairs(&a[1]), &more).into())
    });
    answers::check(MODULE, "extraHeaders", |a| {
        Ok(headers_json(&extra_headers(
            &pairs(&a[0]["headers"]),
            &pairs(&a[0]["secretHeaders"]),
            &pairs(&a[1]),
        )))
    });
    answers::check(MODULE, "secretHeadersProblem", |a| {
        Ok(secret_headers_problem(&pairs(&a[0]), &pairs(&a[1])).map_or(Value::Null, Value::from))
    });
}

fn owned(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

fn of(value: Value) -> Option<Auth> {
    Auth::of(&value)
}

// test/http-engine.test.js and test/http-wide.test.js
#[test]
fn each_form_of_auth_names_its_variables_and_makes_one_header() {
    let secrets = [
        ("TOK", "tok-1"),
        ("USR", "elastic"),
        ("PWD_X", "p:w ö"),
        ("KEY", "k-1"),
        ("K_VAR", "abc123"),
    ];
    let bearer = of(json!({"bearerEnv": "TOK"}));
    let basic = of(json!({"basicUserEnv": "USR", "basicPasswordEnv": "PWD_X"}));
    let header = of(json!({"headerName": "X-API-Key", "headerEnv": "KEY"}));
    let scheme = of(json!({"scheme": "GenieKey", "tokenEnv": "K_VAR"}));
    assert_eq!(header.as_ref().unwrap().variables(), ["KEY"]);
    assert_eq!(scheme.as_ref().unwrap().variables(), ["K_VAR"]);
    assert_eq!(basic.as_ref().unwrap().variables(), ["USR", "PWD_X"]);
    let head = |auth: &Option<Auth>| auth_header(auth.as_ref(), &secrets);
    assert!(head(&None).is_empty());
    assert_eq!(head(&bearer), owned(&[("authorization", "Bearer tok-1")]));
    let pair = js::base64_encode("elastic:p:w ö".as_bytes());
    assert_eq!(head(&basic), owned(&[("authorization", &format!("Basic {pair}"))]));
    assert_eq!(head(&header), owned(&[("x-api-key", "k-1")]));
    assert_eq!(head(&scheme), owned(&[("authorization", "GenieKey abc123")]));
    assert_eq!(
        head(&of(json!({"scheme": "Token token=", "tokenEnv": "K_VAR"}))),
        owned(&[("authorization", "Token token=abc123")])
    );
    assert_eq!(
        head(&of(json!({"scheme": "", "tokenEnv": "K_VAR"}))),
        owned(&[("authorization", "abc123")])
    );
    assert_eq!(scheme_prefix("GenieKey"), "GenieKey ");
    assert_eq!(scheme_prefix("Token token="), "Token token=");
    assert_eq!(scheme_prefix(""), "");
    for auth in [&None, &bearer, &basic, &header, &scheme] {
        assert_eq!(auth_problem(auth.as_ref(), &secrets), None);
    }
}

#[test]
fn a_secret_that_cannot_go_into_a_header_skips_the_target_and_is_not_told() {
    let bearer = of(json!({"bearerEnv": "TOK"}));
    let header = of(json!({"headerName": "X-Key", "headerEnv": "KEY"}));
    let basic = of(json!({"basicUserEnv": "USR", "basicPasswordEnv": "PWD_X"}));
    let bad = |name: &str| Some(format!("{name} holds a character that is not allowed"));
    for value in ["", "a\r\nb", "café", "a\0b"] {
        assert_eq!(
            auth_problem(bearer.as_ref(), &[("TOK", value)]),
            bad("TOK"),
            "{value:?}"
        );
        assert_eq!(
            auth_problem(header.as_ref(), &[("KEY", value)]),
            bad("KEY"),
            "{value:?}"
        );
    }
    for user in ["a:b", "a\nb", "a\u{85}"] {
        assert_eq!(
            auth_problem(basic.as_ref(), &[("USR", user), ("PWD_X", "p")]),
            bad("USR")
        );
    }
    assert_eq!(
        auth_problem(basic.as_ref(), &[("USR", "u"), ("PWD_X", "p\r\nX-Evil: 1")]),
        bad("PWD_X")
    );
    let genie = of(json!({"scheme": "GenieKey", "tokenEnv": "K_VAR"}));
    let started = Some("K_VAR already starts with \"GenieKey\"; the variable holds the key alone".to_owned());
    for value in ["GenieKey abc", " GenieKey abc", "geniekey abc"] {
        assert_eq!(auth_problem(genie.as_ref(), &[("K_VAR", value)]), started, "{value}");
    }
    assert_eq!(auth_problem(genie.as_ref(), &[("K_VAR", "GenieKeyabc")]), None);
    let alone = of(json!({"scheme": "", "tokenEnv": "K_VAR"}));
    assert_eq!(auth_problem(alone.as_ref(), &[("K_VAR", "GenieKey abc")]), None);

    let headers = [("X-A", "A_VAR"), ("X-B", "B_VAR")];
    let of_headers = |a: &str, b: &str| secret_headers_problem(&headers, &[("A_VAR", a), ("B_VAR", b)]);
    assert_eq!(of_headers("a", "b c"), None);
    assert_eq!(of_headers("a", "b\r\nX: y"), bad("B_VAR"));
    for blank in ["   ", ""] {
        assert_eq!(
            of_headers(blank, "b"),
            Some("A_VAR is empty or holds only spaces".into())
        );
    }
    assert_eq!(of_headers("café", "b"), bad("A_VAR"));
    assert_eq!(of_headers(" \t ", "b"), bad("A_VAR"));
    assert_eq!(secret_headers_problem(&[], &[]), None);
}

#[test]
fn the_forms_to_hide_hold_the_secret_as_it_is_sent_and_as_a_body_shows_it() {
    let bearer = of(json!({"bearerEnv": "T"}));
    let header = of(json!({"headerName": "X-Key", "headerEnv": "H"}));
    let basic = of(json!({"basicUserEnv": "U", "basicPasswordEnv": "P"}));
    let forms = |auth: &Option<Auth>, secrets: &[(&str, &str)]| encoded_forms(auth.as_ref(), secrets, &[]);
    let many = [("U", "user"), ("P", "pass"), ("T", "tok"), ("H", "hv")];
    assert_eq!(forms(&basic, &many), [js::base64_encode(b"user:pass")]);
    for auth in [&bearer, &header, &None] {
        assert!(forms(auth, &many).is_empty());
    }
    assert_eq!(
        forms(&bearer, &[("T", " tok-1  ")]),
        ["tok-1", "%20tok-1%20%20", "+tok-1++"]
    );
    assert_eq!(forms(&header, &[("H", "hv-1 ")]), ["hv-1"]);
    assert_eq!(forms(&header, &[("H", " a ")]), ["a"]);
    assert!(forms(&bearer, &[("T", "   ")]).is_empty());
    assert_eq!(
        forms(&bearer, &[("T", " say \"hi\" ")]),
        [
            "say \"hi\"",
            " say \\\"hi\\\" ",
            "say \\\"hi\\\"",
            "%20say%20%22hi%22%20",
            "+say+%22hi%22+",
            "say%20%22hi%22",
            "say+%22hi%22"
        ]
    );
    assert_eq!(
        forms(&basic, &[("U", " user"), ("P", "pass ")]),
        [js::base64_encode(b" user:pass "), "user".into(), "pass".into()]
    );
    assert_eq!(
        forms(&basic, &[("U", "ann"), ("P", "  ")]),
        [js::base64_encode(b"ann:  ")]
    );
    assert_eq!(trimmed_forms("x"), Vec::<String>::new());
    assert_eq!(trimmed_forms("\r\n x \t"), ["x"]);
}

#[test]
fn the_plain_and_the_secret_headers_come_with_names_in_lower_case() {
    assert!(extra_headers(&[], &[], &[]).is_empty());
    assert_eq!(
        extra_headers(&[("X-A", "a")], &[("X-B", "B_VAR")], &[("B_VAR", "b")]),
        owned(&[("x-a", "a"), ("x-b", "b")])
    );
    // A secret header of the same name takes the place of the plain one.
    assert_eq!(
        extra_headers(&[("X-A", "plain")], &[("x-a", "A_VAR")], &[("A_VAR", "secret")]),
        owned(&[("x-a", "secret")])
    );
}

// Review 5: a variable that has no value must not become an empty login.
#[test]
fn a_variable_without_a_value_skips_the_target() {
    let basic = of(json!({"basicUserEnv": "USR", "basicPasswordEnv": "PWD_X"}));
    let bad = |name: &str| Some(format!("{name} holds a character that is not allowed"));
    assert_eq!(auth_problem(basic.as_ref(), &[("PWD_X", "p")]), bad("USR"));
    assert_eq!(auth_problem(basic.as_ref(), &[("USR", "u")]), bad("PWD_X"));
    // An empty password that is there is one.
    assert_eq!(auth_problem(basic.as_ref(), &[("USR", "u"), ("PWD_X", "")]), None);
}
