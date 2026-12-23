//! src/tools.js against the recorded answers.

use ksp_agent::session_tools::SessionTool;
use ksp_agent::tools::{
    ReviewRoute, direct_tools, drop_cut_folder, no_session_text, review_route, review_words_problem, scrub_output,
    tool_definitions, tunnel_control,
};
use ksp_base::answers::{self, Thrown, is_undefined, undefined};
use ksp_base::traits::{Kind, Kinds, Opened};
use ksp_base::{Env, paths};
use serde_json::{Value, json};

mod common;
use common::recorded_kinds;

fn text(value: &Value) -> Result<&str, Thrown> {
    value.as_str().ok_or_else(|| "not a text".into())
}

fn env(value: &Value) -> Env {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}

fn words(value: &Value) -> Option<Vec<String>> {
    let list = value.as_array()?;
    Some(list.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect())
}

// A recorded call may name a kind that is none: its words are refused before the kind is asked.
fn any_kind<'a>(kinds: &'a Kinds, key: &str) -> &'a dyn Kind {
    kinds.by_key(key).or_else(|| kinds.by_key("ssh")).expect("a kind")
}

#[test]
fn the_lists_and_the_texts_answer_as_node() {
    let kinds = recorded_kinds();
    let count = answers::check("tools", "toolDefinitions", |a| {
        // Without an argument the inventory is empty; null is one that could not be read.
        let empty = json!({});
        let inventory = match a.first() {
            Some(Value::Null) => None,
            Some(given) if !is_undefined(given) => Some(given.clone()),
            _ => Some(empty),
        };
        let direct: Vec<SessionTool> = a
            .get(1)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|item| SessionTool {
                target: String::new(),
                tool: String::new(),
                timeout_seconds: 60,
                definition: item["definition"].clone(),
            })
            .collect();
        Ok::<_, Thrown>(tool_definitions(&kinds, inventory.as_ref(), &direct, None).into())
    });
    assert!(count >= 16);
    answers::check("tools", "noSessionText", |a| {
        Ok::<_, Thrown>(no_session_text(&env(&a[0]))?.into())
    });
    answers::check("tools", "directTools", |a| {
        let tools = direct_tools(&kinds, &env(&a[0]), None);
        Ok::<_, Thrown>(tools.iter().map(|t| t.definition.clone()).collect::<Vec<_>>().into())
    });
    answers::check("tools", "tunnelControl", |a| {
        let opened = (!is_undefined(&a[0])).then(Opened::default);
        Ok::<_, Thrown>(tunnel_control(opened.as_ref()).map_or_else(undefined, |_| json!({})))
    });
}

#[test]
fn the_way_to_the_reviewer_answers_as_node() {
    let kinds = recorded_kinds();
    let count = answers::check("tools", "reviewRoute", |a| {
        let kind = any_kind(&kinds, text(&a[0])?);
        let decision = &a[1];
        let argv = words(&decision["argv"]);
        let route = review_route(
            kind,
            decision["allowed"] == true,
            decision["unmatched"] == true,
            decision["notReviewed"].as_str(),
            argv.as_deref(),
            a[2] == true,
        );
        Ok::<_, Thrown>(match route {
            None => Value::Null,
            Some(ReviewRoute::Argv(argv)) => json!({"argv": argv}),
            Some(ReviewRoute::Note(note)) => json!({"note": note}),
        })
    });
    assert!(count >= 500);
    answers::check("tools", "reviewWordsProblem", |a| {
        let kind = any_kind(&kinds, text(&a[0])?);
        let argv = words(&a[1]).ok_or("no words")?;
        Ok::<_, Thrown>(review_words_problem(kind, &argv).map_or(Value::Null, Into::into))
    });
}

#[test]
fn the_scrub_answers_as_node() {
    let kinds = recorded_kinds();
    let call = |a: &mut [Value], cut: bool| {
        let insensitive = a.get(3).and_then(Value::as_bool);
        let insensitive = insensitive.unwrap_or_else(|| paths::is_case_insensitive("linux"));
        let platform = a.get(4).and_then(Value::as_str).unwrap_or("linux").to_owned();
        let function = if cut { drop_cut_folder } else { scrub_output };
        let out = function(&kinds, text(&a[0])?, &a[1], &env(&a[2]), insensitive, &platform);
        Ok::<_, Thrown>(Value::from(out.ok_or("threw")?))
    };
    let scrubbed = answers::check("tools", "scrubOutput", |a| call(a, false));
    let cut = answers::check("tools", "dropCutFolder", |a| call(a, true));
    assert!(scrubbed >= 33 && cut >= 13);
}

// test/review-hook-order.test.js, with the stand-in kind that both of its checks refuse for a first word "both".
#[test]
fn the_word_check_of_a_kind_comes_after_those_of_every_kind_and_before_its_own() {
    let kinds = common::diff_kinds();
    let kind = kinds.by_key("fake").expect("a kind");
    let route = |words: &[&str]| {
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        review_route(kind, false, true, None, Some(&words), true)
    };
    let note = |why: &str| Some(ReviewRoute::Note(format!("It was not sent to the reviewer: {why}.")));
    assert_eq!(route(&["both", "pods"]), note("the fake words"));
    assert_eq!(route(&["hidden", "pods"]), note("the fake kind"));
    let loose = "a word contains a space, a control character or a double quote";
    assert_eq!(
        review_words_problem(kind, &["both".into(), "a b".into()]).as_deref(),
        Some(loose)
    );
    assert_eq!(route(&["both", "a b"]), note(loose));
}
