//! src/kinds/mcp/oauth-client.js. Step 3 of the browser login: the client id of ksproxy at one authorization server.
//! It is registered once (dynamic registration, a public client) and kept in vault/clients.json, which is plain JSON:
//! it holds no secret. A client secret that a server gives is never kept, returned or sent.

use crate::oauth_http::{AskError, AskOptions, UNUSABLE, ask_json, holds_hidden, login_url_problem};
use ksp_base::http::Fetch;
use ksp_base::store_file::read_file_of_store;
use ksp_base::traits::Stop;
use ksp_base::{Env, js, paths};
use serde_json::{Value, json};

pub const CLIENTS_FILE: &str = "clients.json";
pub const MAX_CLIENTS: usize = 100;

const NO_REGISTRATION: &str = "the authorization server offers no registration";

/// A login that gets no client id: the text, and the fixed reason of a server out of reach.
#[derive(Debug, PartialEq, Eq)]
pub struct ClientError {
    pub error: String,
    pub reason: Option<&'static str>,
}

fn fail(error: impl Into<String>) -> ClientError {
    ClientError {
        error: error.into(),
        reason: None,
    }
}

/// The pair a client id is for, and where to register one.
pub struct ClientRequest<'a> {
    pub issuer: &'a str,
    pub redirect_uri: &'a str,
    /// None: the server offers no registration. `discover` has checked the address.
    pub registration: Option<&'a str>,
}

pub struct ClientOptions<'a> {
    pub env: &'a Env,
    pub fetch: &'a dyn Fetch,
    pub stop: Option<Stop>,
    /// The values of the secret headers of the target and their forms.
    pub hidden: &'a [String],
}

/// The characters RFC 6749 allows in a client id, 1 to 1,024 of them.
pub fn is_client_id(text: &str) -> bool {
    (1..=1024).contains(&text.len()) && text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

fn well_formed(entry: &Value) -> bool {
    let Some(fields) = entry.as_object().filter(|fields| fields.len() == 3) else {
        return false;
    };
    let url = |key: &str| login_url_problem(fields.get(key).unwrap_or(&Value::Null)).is_none();
    url("issuer") && url("redirectUri") && fields.get("clientId").and_then(Value::as_str).is_some_and(is_client_id)
}

/// The remembered clients, oldest first. A file that is missing, cannot be read, is not JSON, is of another version or
/// has one malformed entry counts as empty, and is written again whole at the next registration.
fn read_clients(file: &str) -> Vec<Value> {
    let Ok(Some(bytes)) = read_file_of_store(file) else {
        return Vec::new();
    };
    let Ok(mut document) = js::parse(&String::from_utf8_lossy(&bytes)) else {
        return Vec::new();
    };
    if document.get("version").and_then(Value::as_f64) != Some(1.0) {
        return Vec::new();
    }
    match document.get_mut("clients").map(Value::take) {
        Some(Value::Array(list)) if list.len() <= MAX_CLIENTS && list.iter().all(well_formed) => list,
        _ => Vec::new(),
    }
}

/// Whether the entry is the one of this pair.
fn is_for(entry: &Value, request: &ClientRequest<'_>) -> bool {
    entry["issuer"] == request.issuer && entry["redirectUri"] == request.redirect_uri
}

fn remember(env: &Env, file: &str, clients: Vec<Value>) -> Result<(), String> {
    paths::ensure_dir(&paths::root_state_dir(env)?)?;
    paths::ensure_dir(&paths::vault_dir(env)?)?;
    let text = format!(
        "{}\n",
        js::stringify_pretty(&json!({ "version": 1, "clients": clients }))
    );
    paths::write_file_atomic(file, text.as_bytes(), || true)?;
    Ok(())
}

/// The client id for this issuer and redirect address: from the file, or from one registration that is then remembered
/// (the newest `MAX_CLIENTS` entries are kept). A write that fails does not lose the id: the next login registers again.
/// A client id that holds a hidden text is not used: it would go into the browser address and the store.
pub async fn client_id_for(request: &ClientRequest<'_>, with: &ClientOptions<'_>) -> Result<String, ClientError> {
    let folder = paths::vault_dir(with.env).map_err(|_| fail(UNUSABLE))?;
    let file = format!("{folder}/{CLIENTS_FILE}");
    let known = read_clients(&file).into_iter().find(|entry| is_for(entry, request));
    if let Some(id) = known.as_ref().and_then(|entry| entry["clientId"].as_str()) {
        if holds_hidden(id, with.hidden) {
            return Err(fail(UNUSABLE));
        }
        return Ok(id.to_owned());
    }
    let Some(registration) = request.registration else {
        return Err(fail(NO_REGISTRATION));
    };
    let body = json!({
        "client_name": "ksproxy",
        "redirect_uris": [request.redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    let options = AskOptions {
        method: "POST",
        json: Some(body),
        stop: with.stop.clone(),
        ..AskOptions::new(with.fetch)
    };
    let answer = ask_json(registration, options)
        .await
        .map_err(|AskError { error, reason }| ClientError {
            error: error.to_owned(),
            reason,
        })?;
    if !(200..=299).contains(&answer.status) {
        return Err(fail(format!("the registration was refused (HTTP {})", answer.status)));
    }
    let id = answer
        .body
        .as_ref()
        .and_then(|body| body.get("client_id"))
        .and_then(Value::as_str);
    let Some(id) = id.filter(|id| is_client_id(id) && !holds_hidden(id, with.hidden)) else {
        return Err(fail(UNUSABLE));
    };
    let entry = json!({ "issuer": request.issuer, "redirectUri": request.redirect_uri, "clientId": id });
    if well_formed(&entry) {
        // The file is read again: the request may have taken long, and another login may have written meanwhile.
        let mut clients = read_clients(&file);
        clients.retain(|old| !is_for(old, request));
        clients.push(entry);
        let drop = clients.len().saturating_sub(MAX_CLIENTS);
        clients.drain(..drop);
        // Not remembered: the next login registers again.
        remember(with.env, &file, clients).ok();
    }
    Ok(id.to_owned())
}
