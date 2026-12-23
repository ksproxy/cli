//! src/kinds/mcp/discover.js: steps 1 and 2 of the browser login: where the server's resource metadata is, what it says,
//! and the metadata of the authorization server it names. Nothing here holds a login.

use crate::client::{MODERN_VERSION, modern_meta};
use crate::oauth_http::{
    Answer, AskError, AskOptions, Challenge, UNUSABLE, ask_json, holds_hidden, is_scope_name, login_url_problem,
    parse_challenge, resource_of,
};
use ksp_base::http::Fetch;
use ksp_base::traits::Stop;
use ksp_base::{Object, js};
use serde_json::{Value, json};

const NO_METADATA: &str = "the server names no resource metadata";
const OTHER_RESOURCE: &str = "the resource metadata is for another address";
const NOT_READ: &str = "the authorization server metadata cannot be read";
const OTHER_ISSUER: &str = "the authorization server names another issuer";
const NO_S256: &str = "the authorization server does not offer S256";
pub const HOLDS_HIDDEN: &str = "an address of the login holds the value of a secret header";
pub const MAX_SCOPES: usize = 64;
/// The longest address of the metadata that is kept.
const MAX_ADDRESS_CHARS: usize = 2048;

pub struct DiscoverOptions<'a> {
    pub fetch: &'a dyn Fetch,
    pub stop: Option<Stop>,
    /// The target's own headers, their names in lower case: they go with step 1 only, to the server's own address.
    pub server_headers: &'a [(String, String)],
    /// The values of the target's secret headers and their forms.
    pub hidden: &'a [String],
}

/// What discovery found. The addresses are those of the metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// As the metadata wrote it.
    pub resource: String,
    pub issuer: String,
    pub authorization: String,
    pub token: String,
    pub registration: Option<String>,
    pub revocation: Option<String>,
    pub iss_in_answer: bool,
    /// The scopes of the 401, of the resource metadata and of the authorization server.
    pub asked_scopes: Option<Vec<String>>,
    pub listed_scopes: Option<Vec<String>>,
    pub server_scopes: Option<Vec<String>>,
}

/// The names of a list that are scope names and hold no hidden text, each once, in order, at most `MAX_SCOPES`.
fn scope_names<'a>(list: impl IntoIterator<Item = &'a str>, hidden: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in list {
        let taken = is_scope_name(name) && !names.iter().any(|one| one == name) && !holds_hidden(name, hidden);
        if names.len() < MAX_SCOPES && taken {
            names.push(name.to_owned());
        }
    }
    names
}

fn server_scopes<'a>(list: impl IntoIterator<Item = &'a str>, hidden: &[String]) -> Option<Vec<String>> {
    Some(scope_names(list, hidden)).filter(|names| !names.is_empty())
}

fn texts_of(value: Option<&Value>) -> impl Iterator<Item = &str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// The places of the resource metadata: the pointer of the 401 when it is an address of the url's own origin that holds
/// no hidden text, else the well-known place with the url's path, then the one without.
fn resource_places(url: &str, pointer: Option<&str>, hidden: &[String]) -> Vec<String> {
    let Some(target) = js::url::parse(url) else {
        return Vec::new();
    };
    let (origin, pathname) = (target.origin(), target.pathname());
    if let Some(pointer) = pointer
        && login_url_problem(&pointer.into()).is_none()
        && js::url::parse(pointer).is_some_and(|url| url.origin() == origin)
        && !holds_hidden(pointer, hidden)
    {
        return vec![pointer.to_owned()];
    }
    let root = format!("{origin}/.well-known/oauth-protected-resource");
    if pathname == "/" {
        vec![root]
    } else {
        vec![format!("{root}{pathname}"), root]
    }
}

/// The places of the authorization server metadata, in the order of the rules.
fn issuer_places(issuer: &str) -> Vec<String> {
    let Some(url) = js::url::parse(issuer) else {
        return Vec::new();
    };
    let (origin, pathname) = (url.origin(), url.pathname());
    let path = pathname.trim_end_matches('/');
    if path.is_empty() {
        return vec![
            format!("{origin}/.well-known/oauth-authorization-server"),
            format!("{origin}/.well-known/openid-configuration"),
        ];
    }
    vec![
        format!("{origin}/.well-known/oauth-authorization-server{path}"),
        format!("{origin}/.well-known/openid-configuration{path}"),
        format!("{origin}{path}/.well-known/openid-configuration"),
    ]
}

async fn ask(url: &str, with: &DiscoverOptions<'_>) -> Result<Answer, AskError> {
    ask_json(
        url,
        AskOptions {
            stop: with.stop.clone(),
            ..AskOptions::new(with.fetch)
        },
    )
    .await
}

/// The body of the first place that answers 200; None when none does.
async fn first_found(places: &[String], with: &DiscoverOptions<'_>) -> Result<Option<Object>, AskError> {
    for place in places {
        let answer = ask(place, with).await?;
        if answer.status == 200 {
            return answer.body.map(Some).ok_or_else(|| UNUSABLE.into());
        }
    }
    Ok(None)
}

/// The target's url and the resource the metadata wrote are the same address.
fn same_resource(url: &str, written: &str) -> bool {
    let resource = resource_of(url);
    let root = js::url::parse(url).is_some_and(|url| url.pathname() == "/");
    written == resource || (root && resource.strip_suffix('/') == Some(written))
}

/// An address of the metadata; None for an optional one that is not there.
fn address_of(value: Option<&Value>, required: bool, hidden: &[String]) -> Result<Option<String>, &'static str> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return if required { Err(UNUSABLE) } else { Ok(None) };
    };
    if value.as_str().is_some_and(|text| js::len(text) > MAX_ADDRESS_CHARS) {
        return Err(UNUSABLE);
    }
    if let Some(problem) = login_url_problem(value) {
        return Err(problem);
    }
    let text = value.as_str().unwrap_or_default();
    if holds_hidden(text, hidden) {
        Err(HOLDS_HIDDEN)
    } else {
        Ok(Some(text.to_owned()))
    }
}

struct Named {
    resource: String,
    issuer: String,
    listed_scopes: Option<Vec<String>>,
}

async fn read_resource(
    url: &str,
    challenge: Option<&Challenge>,
    with: &DiscoverOptions<'_>,
) -> Result<Named, AskError> {
    let pointer = challenge.and_then(|challenge| challenge.resource_metadata.as_deref());
    let body = first_found(&resource_places(url, pointer, with.hidden), with)
        .await?
        .ok_or(AskError::from(NO_METADATA))?;
    let resource = address_of(body.get("resource"), true, &[])?.unwrap_or_default();
    if !same_resource(url, &resource) {
        return Err(OTHER_RESOURCE.into());
    }
    let servers = body.get("authorization_servers").and_then(Value::as_array);
    let servers = servers.filter(|servers| servers.iter().all(Value::is_string));
    let Some(issuer) = servers.and_then(|servers| servers.first()).and_then(Value::as_str) else {
        return Err(UNUSABLE.into());
    };
    if let Some(problem) = login_url_problem(&issuer.into()) {
        return Err(problem.into());
    }
    if holds_hidden(issuer, with.hidden) {
        return Err(HOLDS_HIDDEN.into());
    }
    let listed_scopes = server_scopes(texts_of(body.get("scopes_supported")), with.hidden);
    Ok(Named {
        resource,
        issuer: issuer.to_owned(),
        listed_scopes,
    })
}

/// Step 1, one POST of server/discover without a login.
async fn step_one(url: &str, with: &DiscoverOptions<'_>) -> Result<Answer, AskError> {
    let mut headers = with.server_headers.to_vec();
    for (name, value) in [
        ("accept", "application/json, text/event-stream"),
        ("mcp-protocol-version", MODERN_VERSION),
        ("mcp-method", "server/discover"),
    ] {
        headers.retain(|(known, _)| known != name);
        headers.push((name.to_owned(), value.to_owned()));
    }
    let message =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": { "_meta": modern_meta() } });
    let options = AskOptions {
        method: "POST",
        json: Some(message),
        headers: &headers,
        stop: with.stop.clone(),
        ..AskOptions::new(with.fetch)
    };
    ask_json(url, options).await
}

/// Steps 1 and 2 for the target's url.
pub async fn discover(url: &str, with: &DiscoverOptions<'_>) -> Result<Found, AskError> {
    let first = step_one(url, with).await?;
    let challenge = (first.status == 401)
        .then(|| first.header("www-authenticate"))
        .flatten();
    let challenge = challenge.as_deref().and_then(parse_challenge);
    let named = read_resource(url, challenge.as_ref(), with).await?;
    let body = first_found(&issuer_places(&named.issuer), with)
        .await?
        .ok_or(AskError::from(NOT_READ))?;
    let issuer = address_of(body.get("issuer"), true, &[])?;
    if issuer.as_deref() != Some(named.issuer.as_str()) {
        return Err(OTHER_ISSUER.into());
    }
    if !texts_of(body.get("code_challenge_methods_supported")).any(|method| method == "S256") {
        return Err(NO_S256.into());
    }
    let address = |key: &str, required: bool| address_of(body.get(key), required, with.hidden);
    let authorization = address("authorization_endpoint", true)?.unwrap_or_default();
    let token = address("token_endpoint", true)?.unwrap_or_default();
    let registration = address("registration_endpoint", false)?;
    let revocation = address("revocation_endpoint", false)?;
    let asked = challenge
        .as_ref()
        .and_then(|challenge| challenge.scope.as_deref())
        .unwrap_or_default();
    Ok(Found {
        resource: named.resource,
        issuer: named.issuer,
        authorization,
        token,
        registration,
        revocation,
        iss_in_answer: body.get("authorization_response_iss_parameter_supported") == Some(&Value::Bool(true)),
        asked_scopes: server_scopes(asked.split(' '), with.hidden),
        listed_scopes: named.listed_scopes,
        server_scopes: server_scopes(texts_of(body.get("scopes_supported")), with.hidden),
    })
}

/// The scopes a login asks for: the target's, else those of the 401, else those of the resource metadata, else none;
/// then offline_access when the authorization server lists it.
pub fn scopes_for(target_scopes: Option<&Value>, found: &Found) -> Vec<String> {
    let mut scopes = match target_scopes.filter(|scopes| !scopes.is_null()) {
        Some(scopes) => scope_names(texts_of(Some(scopes)), &[]),
        None => {
            let listed = found.asked_scopes.as_ref().or(found.listed_scopes.as_ref());
            scope_names(listed.into_iter().flatten().map(String::as_str), &[])
        }
    };
    let offline = |name: &String| name == "offline_access";
    if found
        .server_scopes
        .as_ref()
        .is_some_and(|names| names.iter().any(offline))
        && !scopes.iter().any(offline)
    {
        scopes.push("offline_access".to_owned());
    }
    scopes
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksp_base::answers;

    #[test]
    fn scopes_for_answers_as_node() {
        answers::check("kinds.mcp.discover", "scopesFor", |a| {
            let list = |key: &str| {
                let list = a[1][key].as_array();
                list.map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect::<Vec<_>>()
                })
            };
            let found = Found {
                resource: String::new(),
                issuer: String::new(),
                authorization: String::new(),
                token: String::new(),
                registration: None,
                revocation: None,
                iss_in_answer: false,
                asked_scopes: list("askedScopes"),
                listed_scopes: list("listedScopes"),
                server_scopes: list("serverScopes"),
            };
            Ok(scopes_for(a[0].get("scopes"), &found).into())
        });
    }
}
