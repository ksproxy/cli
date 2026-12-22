//! What the agent side reads of the mcp kind (src/kinds/mcp/export.js, index.js, login.js), so that it needs no other
//! part.

use crate::js;
use serde_json::Value;

/// The most characters of the name of a tool that the agent gets.
pub const MAX_NAME: usize = 50;
/// The most bytes of the tools of a session.
pub const SESSION_BUDGET: usize = 1024 * 1024;
/// The file of the session that holds them.
pub const TOOLS_FILE: &str = "mcp-tools.json";

/// The reason of a refused token.
pub const TOKEN_REFUSED: &str = "the server refused the token";
/// The reason of an ended browser login.
pub const LOGIN_ENDED: &str = "the login ended: log in again";
/// The closed list of the reasons of a target whose credential the server refused after the open.
pub const REFUSED_REASONS: [&str; 2] = [TOKEN_REFUSED, LOGIN_ENDED];

/// The one text the agent gets for a refused target.
pub fn refused_text(target: &str) -> String {
    format!("the target {target} is not available: its login must be renewed by the owner")
}

/// `describeRule` of src/kinds/mcp/rules.js: a rule as one line, the tool and then its named arguments as compact JSON.
pub fn describe_rule(rule: &Value) -> String {
    let Some(tool) = rule.get("tool") else {
        return js::to_text(rule);
    };
    let tool = js::to_text(tool);
    match rule.get("arguments").and_then(Value::as_object) {
        Some(named) if !named.is_empty() => format!("{tool} {}", js::stringify(&Value::Object(named.clone()))),
        _ => tool,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;

    #[test]
    fn refused_text_answers_as_node() {
        answers::check("kinds.mcp.index", "refusedText", |a| {
            Ok(refused_text(a[0].as_str().ok_or("not text")?).into())
        });
    }

    #[test]
    fn describe_rule_answers_as_node() {
        answers::check("kinds.mcp.rules", "describeRule", |a| {
            Ok::<_, crate::answers::Thrown>(describe_rule(&a[0]).into())
        });
        let rule = crate::js::parse(r#"{"tool":"query","arguments":{"database":"shop"}}"#).unwrap();
        assert_eq!(describe_rule(&rule), r#"query {"database":"shop"}"#);
        assert_eq!(describe_rule(&"query".into()), "query");
    }
}
