//! What the agent side reads of the mcp kind (src/kinds/mcp/export.js, index.js, login.js), so that it needs no other
//! part.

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
}
