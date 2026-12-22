//! src/kinds/engines/string-target.js: what the kinds that take a connection string from a variable (`uriEnv`) share,
//! whatever they connect to: the rules of the entry, the stand-in host, the hidden texts as secrets, and the fixed error
//! of a call.

use crate::Object;
use crate::checks::{InventoryError, check_secret_variable};
use crate::traits::Opened;
use serde_json::Value;
use std::borrow::Cow;

/// The host that a kind checks an entry with `uriEnv` with, which names none; the target gets null there at once.
pub const STAND_IN_HOST: &str = "host";

/// What a call says when the secrets of a target no longer make its connection, after an open that checked them.
pub const NO_CONNECTION: &str = "the secrets of this target no longer give a connection that ksproxy can use";

/// The fields that name a login, where a kind names none of its own.
pub const LOGINS: [&str; 2] = ["user", "userEnv"];

/// An entry that takes its connection string from a variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UriEnv {
    pub uri_env: String,
    /// The entry says itself whether it uses TLS.
    pub tls_named: bool,
}

/// `===` of JavaScript for two fields of an entry: two objects or two lists are never the same one.
fn same(one: Option<&Value>, other: Option<&Value>) -> bool {
    one == other && !matches!(one, Some(Value::Object(_) | Value::Array(_)))
}

/// The string of an entry that takes it from a variable, after the rules of the entry, else `None`. The string names the
/// server, so host and port are refused; one variable in two places would show the password as another part; a login of
/// the entry (a field of `logins`) needs passwordEnv, since a password in the string belongs to the user in the string.
pub fn check_uri_env(entry: &Object, place: &str, logins: &[&str]) -> Result<Option<UriEnv>, InventoryError> {
    let Some(value) = entry.get("uriEnv") else {
        return Ok(None);
    };
    let refuse = |what: String| Err(InventoryError(format!("{place}: {what}")));
    for field in ["host", "port"] {
        if entry.contains_key(field) {
            return refuse(format!("give uriEnv or {field}, not both"));
        }
    }
    let uri_env = check_secret_variable(value, &format!("{place}: uriEnv"), "the connection string")?;
    for (field, holds) in [("passwordEnv", "the password"), ("userEnv", "the user name")] {
        if entry.get(field).and_then(Value::as_str) == Some(&uri_env) {
            return refuse(format!(
                "uriEnv: names the same variable as {field}; the connection string and {holds} each need a variable of their own"
            ));
        }
    }
    let user_env = entry.get("userEnv");
    if user_env.is_some() && same(user_env, entry.get("passwordEnv")) {
        return refuse(
            "userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own"
                .into(),
        );
    }
    if let Some(login) = logins.iter().find(|field| entry.contains_key(**field))
        && !entry.contains_key("passwordEnv")
    {
        return refuse(format!(
            "{login} next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string"
        ));
    }
    Ok(Some(UriEnv {
        uri_env,
        tls_named: entry.contains_key("tls"),
    }))
}

/// The texts to hide for the string of `uriEnv` under names that are no variable, for the secrets of the kind that runs
/// the connection: its doctor check hides every value of its secrets.
pub fn hidden_entries(uri_env: &str, texts: &[String]) -> Vec<(String, String)> {
    texts
        .iter()
        .enumerate()
        .map(|(i, text)| (format!("{uri_env} hidden {i}"), text.clone()))
        .collect()
}

/// The opened entry with the filled target (`withTarget`): the entry itself when the target is the same, else a copy
/// with it that keeps everything else, the tunnel and the live things too.
pub fn with_target<'a>(opened: &'a Opened, target: &Object) -> Cow<'a, Opened> {
    if *target == opened.target {
        return Cow::Borrowed(opened);
    }
    Cow::Owned(Opened {
        target: target.clone(),
        ..opened.clone()
    })
}

#[cfg(test)]
mod tests;
