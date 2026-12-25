//! src/agent-md.js against the recorded answers, and the cases of test/agent-md-extra.test.js.

use ksp_agent::agent_md::{agent_command, agent_md_text, claude_command, connect_hint, mcp_config, shell_word};
use ksp_base::answers::{self, Thrown};
use ksp_base::traits::Kinds;
use serde_json::{Value, json};

mod common;

fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

#[test]
fn the_guide_answers_as_node() {
    let (kinds, _): (Kinds, _) = common::agent_md_kinds();
    let count = answers::check("agent-md", "agentMdText", |a| {
        Ok::<_, Thrown>(agent_md_text(&kinds, &a[0]).into())
    });
    assert!(count >= 45, "{count}");
}

#[test]
fn the_config_and_the_commands_answer_as_node() {
    answers::check("agent-md", "mcpConfig", |a| {
        let project = a.get(2).and_then(text);
        let every = a.get(3) == Some(&Value::Bool(true));
        Ok::<_, Thrown>(mcp_config(
            text(&a[0]).unwrap(),
            a.get(1).and_then(text),
            project,
            every,
        ))
    });
    answers::check("agent-md", "claudeCommand", |a| {
        let options = a.get(2).cloned().unwrap_or_else(|| json!({}));
        let every = options["everyProject"] == true;
        Ok::<_, Thrown>(
            claude_command(
                text(&a[0]).unwrap(),
                a.get(1).and_then(text),
                options["project"].as_str(),
                every,
            )
            .into(),
        )
    });
    answers::check("agent-md", "agentCommand", |a| {
        let options = a.get(3).cloned().unwrap_or_else(|| json!({}));
        Ok::<_, Thrown>(
            agent_command(
                text(&a[0]).unwrap(),
                text(&a[1]).unwrap(),
                a.get(2).and_then(text),
                options["project"].as_str(),
                options["everyProject"] == true,
            )
            .into(),
        )
    });
    answers::check("agent-md", "connectHint", |a| {
        let options = a.first().cloned().unwrap_or_else(|| json!({}));
        Ok::<_, Thrown>(connect_hint(options["project"].as_str(), options["everyProject"] == true).into())
    });
    answers::check("agent-md", "shellWord", |a| {
        Ok::<_, Thrown>(shell_word(text(&a[0]).unwrap()).into())
    });
}

// The recorded calls of shellWord have no empty word.
#[test]
fn an_empty_word_is_quoted() {
    assert_eq!(shell_word(""), "''");
}

// A session file edited by hand: a kind that no list has, and targets that are no objects.
#[test]
fn a_target_of_no_kind_has_no_section() {
    let (kinds, _) = common::agent_md_kinds();
    let got = agent_md_text(&kinds, &json!({"targets": [{"kind": "none", "name": "x"}, 1, null]}));
    let empty = agent_md_text(&kinds, &json!({"targets": []}));
    assert_eq!(got, empty);
    assert_eq!(agent_md_text(&kinds, &json!({"targets": 1})), empty);
    assert!(
        agent_md_text(&kinds, &json!({"project": null, "targets": []}))
            .starts_with("# ksproxy session: project null\n")
    );
}
