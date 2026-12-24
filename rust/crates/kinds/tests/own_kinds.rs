//! `src/kinds/own.js` with the list of all kinds: the recorded answers of the Node version, and the kind it makes.

use ksp_base::answers;
use ksp_base::own;
use serde_json::{Value, json};

#[test]
fn own_name_of_tool_answers_as_node() {
    let kinds = ksp_kinds::all();
    answers::check("kinds.own", "ownNameOfTool", |a| {
        Ok(json!(
            a[0].as_str().and_then(|tool| own::own_name_of_tool(&kinds, tool))
        ))
    });
}

#[test]
fn a_checked_kind_is_a_command_kind_under_its_own_name() {
    let kinds = ksp_kinds::all();
    let kind = own::checked_kind(&kinds, "shop", &json!({ "program": "/usr/bin/env" })).unwrap();
    assert_eq!(
        (kind.base_key(), kind.names().key, kind.names().label),
        ("command", "shop", "shop")
    );

    let all = kinds.with_own(&[kind]);
    let session = own::session_kinds(&all, &[json!({ "kind": "shop", "name": "one" })]);
    assert_eq!(session, Some(json!([{ "name": "shop", "label": "shop" }])));

    let read_back = own::kinds_of_session(&kinds, &json!({ "kinds": session }));
    assert_eq!(read_back.by_key("shop").map(|kind| kind.base_key()), Some("command"));
    // A name of ksproxy in a session file gets no other meaning.
    let changed = json!({ "kinds": [{ "name": "kafka", "label": "x" }] });
    let kafka = own::kinds_of_session(&kinds, &changed)
        .by_key("kafka")
        .map(|kind| kind.base_key());
    assert_eq!(kafka, Some::<&str>("kafka"));
}

#[test]
fn no_own_kind_when_the_session_names_none() {
    let kinds = ksp_kinds::all();
    assert_eq!(own::session_kinds(&kinds, &[]), None::<Value>);
}
