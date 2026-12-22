//! The auth and the plain headers of an http target, of src/kinds/engines/http.js. A secret is named by its variable in
//! every text here, never by its value.

use crate::{js, shared};
use serde_json::Value;

/// The secrets of a target, each the name of its variable and its value.
pub type Secrets<'a> = [(&'a str, &'a str)];

/// The one way a target logs in; a target without auth has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    Bearer { token_env: String },
    Basic { user_env: String, password_env: String },
    Scheme { scheme: String, token_env: String },
    Header { name: String, value_env: String },
}

impl Auth {
    /// The `auth` object of a validated target; `None` for one of no known form.
    pub fn of(value: &Value) -> Option<Auth> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        if let Some(scheme) = text("scheme") {
            return Some(Auth::Scheme {
                scheme,
                token_env: text("tokenEnv")?,
            });
        }
        if let Some(token_env) = text("bearerEnv") {
            return Some(Auth::Bearer { token_env });
        }
        if let Some(user_env) = text("basicUserEnv") {
            return Some(Auth::Basic {
                user_env,
                password_env: text("basicPasswordEnv")?,
            });
        }
        Some(Auth::Header {
            name: text("headerName")?,
            value_env: text("headerEnv")?,
        })
    }

    /// The environment variables that it names, in a fixed order. The user name of basic auth is the first of its two.
    pub fn variables(&self) -> Vec<String> {
        match self {
            Auth::Bearer { token_env } | Auth::Scheme { token_env, .. } => vec![token_env.clone()],
            Auth::Basic { user_env, password_env } => vec![user_env.clone(), password_env.clone()],
            Auth::Header { value_env, .. } => vec![value_env.clone()],
        }
    }
}

fn secret<'a>(secrets: &Secrets<'a>, name: &str) -> &'a str {
    secrets.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v)
}

/// What goes before the key in the header of the scheme form of auth: "GenieKey " for a scheme word, the scheme as it
/// is when it ends in "=" ("Token token="), nothing for the empty scheme, which sends the key alone.
pub fn scheme_prefix(scheme: &str) -> String {
    if scheme.is_empty() || scheme.ends_with('=') {
        scheme.to_owned()
    } else {
        format!("{scheme} ")
    }
}

/// What a secret that goes into a header as it is may hold: printable ASCII, so it cannot split or end a header.
fn is_header_value(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

fn not_allowed(name: &str) -> String {
    format!("{name} holds a character that is not allowed")
}

/// `None` when the secrets can be put into the auth header, else the text that skips the target. No value may hold a
/// character that could split or end a header; a basic user name may not hold ":".
pub fn auth_problem(auth: Option<&Auth>, secrets: &Secrets<'_>) -> Option<String> {
    let auth = auth?;
    let value = |name: &str| secret(secrets, name);
    match auth {
        Auth::Basic { user_env, password_env } => {
            // A variable that has no value must not become an empty login.
            let missing = |name: &&String| !secrets.iter().any(|(n, _)| n == name);
            if let Some(name) = [user_env, password_env].into_iter().find(missing) {
                return Some(not_allowed(name));
            }
            let user = value(user_env);
            if user.contains(char::is_control) || user.contains(':') {
                Some(not_allowed(user_env))
            } else {
                value(password_env)
                    .contains(char::is_control)
                    .then(|| not_allowed(password_env))
            }
        }
        Auth::Bearer { token_env: name } | Auth::Header { value_env: name, .. } => {
            (!is_header_value(value(name))).then(|| not_allowed(name))
        }
        Auth::Scheme { scheme, token_env } => {
            let token = value(token_env);
            if !is_header_value(token) {
                return Some(not_allowed(token_env));
            }
            let prefix = js::lower(&scheme_prefix(scheme));
            (!scheme.is_empty() && js::lower(js::trim_start(token)).starts_with(&prefix))
                .then(|| format!("{token_env} already starts with \"{scheme}\"; the variable holds the key alone"))
        }
    }
}

/// `None` when every variable of the secret headers holds a text that can go into a header (printable ASCII, not only
/// spaces), else the text that skips the target. `headers` are pairs of a header name and its variable.
pub fn secret_headers_problem(headers: &Secrets<'_>, secrets: &Secrets<'_>) -> Option<String> {
    let blank = |variable: &str| secret(secrets, variable).bytes().all(|b| b == b' ');
    if let Some((_, variable)) = headers.iter().find(|(_, v)| blank(v)) {
        return Some(format!("{variable} is empty or holds only spaces"));
    }
    let (_, variable) = headers.iter().find(|(_, v)| !is_header_value(secret(secrets, v)))?;
    Some(not_allowed(variable))
}

/// The headers of the target's plain headers and secret headers for one request, the names in lower case: the plain
/// values, then the secret ones. The auth header is added over them by the caller.
pub fn extra_headers(
    plain: &Secrets<'_>,
    secret_headers: &Secrets<'_>,
    secrets: &Secrets<'_>,
) -> Vec<(String, String)> {
    let secret_values = secret_headers
        .iter()
        .map(|(name, variable)| (*name, secret(secrets, variable)));
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in plain.iter().copied().chain(secret_values) {
        let name = js::lower(name);
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(place) => place.1 = value.to_owned(),
            None => out.push((name, value.to_owned())),
        }
    }
    out
}

/// The one auth header; none without auth.
pub fn auth_header(auth: Option<&Auth>, secrets: &Secrets<'_>) -> Vec<(String, String)> {
    let Some(auth) = auth else {
        return Vec::new();
    };
    let value = |name: &str| secret(secrets, name);
    let authorization = |text: String| vec![("authorization".to_owned(), text)];
    match auth {
        Auth::Bearer { token_env } => authorization(format!("Bearer {}", value(token_env))),
        Auth::Scheme { scheme, token_env } => authorization(format!("{}{}", scheme_prefix(scheme), value(token_env))),
        Auth::Basic { user_env, password_env } => {
            let pair = format!("{}:{}", value(user_env), value(password_env));
            authorization(format!("Basic {}", js::base64_encode(pair.as_bytes())))
        }
        Auth::Header { name, value_env } => vec![(js::lower(name), value(value_env).to_owned())],
    }
}

/// A header value as it goes on the wire: without the spaces, tabs and line ends at its ends.
pub(crate) fn sent_value(value: &str) -> &str {
    value.trim_matches(['\t', '\n', '\r', ' '])
}

/// The value as it is sent, in a list: empty when that is the value itself or empty. A server that trims a secret, as
/// most clients do, shows it in this form.
pub fn trimmed_forms(value: &str) -> Vec<String> {
    let sent = sent_value(value);
    if sent.is_empty() || sent == value {
        Vec::new()
    } else {
        vec![sent.to_owned()]
    }
}

/// The forms of the secrets that are not a secret value as it is: the base64 credential that basic auth sends with the
/// user name and the password each without the spaces at its ends, or the bearer token or header value as it is sent,
/// and each value and that form as a JSON body shows it, and the forms a server may print. The core hides them with the
/// values.
pub fn encoded_forms(auth: Option<&Auth>, secrets: &Secrets<'_>, more: &[String]) -> Vec<String> {
    let mut own = more.to_vec();
    let value = |name: &str| secret(secrets, name);
    let values: Vec<&str> = secrets.iter().map(|(_, v)| *v).collect();
    match auth {
        Some(Auth::Basic { user_env, password_env }) => {
            own.extend(
                auth_header(auth, secrets)
                    .into_iter()
                    .map(|(_, header)| header.strip_prefix("Basic ").unwrap_or(&header).to_owned()),
            );
            own.extend(trimmed_forms(value(user_env)));
            own.extend(trimmed_forms(value(password_env)));
        }
        Some(Auth::Scheme { token_env, .. }) => {
            let mut forms = Vec::new();
            for (_, header) in auth_header(auth, secrets) {
                forms.extend(trimmed_forms(&header));
                forms.insert(0, header);
            }
            forms.extend(trimmed_forms(value(token_env)));
            let mut seen = Vec::new();
            for form in forms {
                if !seen.contains(&form) {
                    seen.push(form);
                }
            }
            own.extend(seen.into_iter().filter(|form| !values.contains(&form.as_str())));
        }
        Some(Auth::Bearer { token_env: name } | Auth::Header { value_env: name, .. }) => {
            own.extend(trimmed_forms(value(name)));
        }
        None => {}
    }
    let shown: Vec<&str> = values.iter().copied().chain(own.iter().map(String::as_str)).collect();
    let in_body = shared::json_body_forms(&shown);
    let echoed: Vec<String> = values.iter().flat_map(|v| shared::echo_forms(v)).collect();
    own.into_iter().chain(in_body).chain(echoed).collect()
}

#[cfg(test)]
mod tests;
