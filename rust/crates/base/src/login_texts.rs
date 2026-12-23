//! src/kinds/ssh/login-texts.js and the texts of src/kinds/ssh/password-login.js: how an ssh login with a saved
//! password ends. The `ssh` part and the parts that open a tunnel say the same.

use crate::refs::secret_name_of;

/// How a login ends: the question was not answered.
pub const NOT_ANSWERED: &str = "the question of ssh was not answered";
/// How a login ends: a question that cannot be shown.
pub const CANNOT_SHOW: &str = "ssh asked a question that ksproxy cannot show";
/// How a login ends: the helper gave no answer.
pub const HELPER_NO_ANSWER: &str = "the ssh helper gave no answer";
/// How a login ends: a question and no terminal.
pub const NO_TERMINAL: &str = "ssh asked a question, and ksproxy start has no terminal";
/// How a login ends: a question at a reconnect.
pub const RECONNECT_CANNOT: &str = "ssh asked a question that a reconnect cannot answer";

/// The text for what was refused.
pub fn refused_text(name: &str) -> String {
    format!("the server refused {name}")
}

// The exit code as the JavaScript writes it: a program that a signal ended has none.
fn code_word(code: Option<i32>) -> String {
    code.map_or_else(|| "null".to_owned(), |code| code.to_string())
}

/// For openMaster: ssh failed after this login gave it the value.
pub fn after_it_got_text(code: Option<i32>, name: &str) -> String {
    let code = code_word(code);
    format!("ssh exited with code {code} after it got {name}; if the server refused it, replace it")
}

/// The text of a login whose ssh exited with `code`: the login's own error first, then the value it gave, then the code.
pub fn end_text(error: Option<&str>, given: bool, name: &str, code: Option<i32>) -> String {
    match error {
        Some(error) => error.into(),
        None if given => after_it_got_text(code, name),
        None => format!("ssh exited with code {}", code_word(code)),
    }
}

/// The line that tells how to replace a secret that a server refused, by where its value came from: "file", "bash",
/// "env", "command", or else the store. Never the value.
pub fn way_out_of(reference: &str, from: &str) -> String {
    match from {
        "file" => return "the password came from its file in \"credentials\": change the file and start again".into(),
        "bash" => {
            return "the password came from its bash source in \"credentials\": change what it gives and start again"
                .into();
        }
        _ => {}
    }
    // A reference of credentials names its variable or secret after its first word. null is a source with no name.
    let name = secret_name_of(reference).unwrap_or("null");
    match from {
        "env" => format!("{name} came from the variable {name}: change it and start again"),
        "command" => {
            format!("{name} came from its command in \"secrets\": change what the command gives and start again")
        }
        _ => format!("to replace {name}, run: ksproxy secrets set {name}"),
    }
}

/// Whether the error of a failed login is one of the two that say the server may have refused the value it got.
pub fn refused_by_server(error: &str, name: &str) -> bool {
    let after = format!(" after it got {name}; if the server refused it, replace it");
    error == refused_text(name) || (error.starts_with("ssh exited with code ") && error.ends_with(&after))
}

/// The error of an open that tried the key alone, as the value was not found.
pub fn key_alone_text(error: &str, missing: &str) -> String {
    format!("{error}; the key alone was tried: {missing}")
}

/// The text of a login that got its value and never needed it.
pub fn not_needed(name: &str) -> String {
    format!("{name} was not needed: ssh logged in without it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, Thrown};
    use serde_json::Value;

    fn text(value: &Value) -> Result<&str, Thrown> {
        value.as_str().ok_or_else(|| "not text".into())
    }

    #[test]
    fn texts_answer_as_node() {
        answers::check("kinds.ssh.login-texts", "refusedText", |a| {
            Ok(refused_text(text(&a[0])?).into())
        });
        answers::check("kinds.ssh.password-login", "notNeeded", |a| {
            Ok(not_needed(text(&a[0])?).into())
        });
        answers::check("kinds.ssh.password-login", "refusedByServer", |a| {
            Ok(refused_by_server(text(&a[0])?, text(&a[1])?).into())
        });
        answers::check("kinds.ssh.password-login", "wayOutOf", |a| {
            // A source that is not known, or none, is the store.
            Ok(way_out_of(text(&a[0])?, a.get(1).and_then(Value::as_str).unwrap_or_default()).into())
        });
    }

    #[test]
    fn a_login_ends_with_its_own_error_then_the_value_then_the_code() {
        assert_eq!(end_text(Some("own"), true, "P", Some(1)), "own");
        assert_eq!(
            end_text(None, true, "P", Some(5)),
            "ssh exited with code 5 after it got P; if the server refused it, replace it"
        );
        assert_eq!(end_text(None, false, "P", Some(255)), "ssh exited with code 255");
        assert!(refused_by_server(&after_it_got_text(Some(5), "P"), "P"));
        assert_eq!(key_alone_text("e", "m"), "e; the key alone was tried: m");
        // A program that a signal ended has no code.
        assert_eq!(end_text(None, false, "P", None), "ssh exited with code null");
        assert!(refused_by_server(&end_text(None, true, "P", None), "P"));
    }

    #[test]
    fn a_value_from_a_command_names_the_command() {
        assert_eq!(
            way_out_of("secret KEY", "command"),
            "KEY came from its command in \"secrets\": change what the command gives and start again"
        );
    }
}
