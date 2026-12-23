//! Stand-ins of an authorization server and of an MCP server that wants a login, on loopback: what
//! test/fixtures/mcp-server.js does for the tests of the login, as far as the Rust tests use it. Their options are JSON
//! that a test may change between requests; the text "<none>" for a key leaves the key out.

#![allow(dead_code)]

use super::http::{Got, Server, reply};
use ksp_base::js;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const RESOURCE_METADATA_PATH: &str = "/.well-known/oauth-protected-resource/mcp";
pub const ERROR_BODY: &str = "the stand-in error body mcp-B0DY-9f3c-unmistakable";

pub type Options = Arc<Mutex<Value>>;

fn overlaid(mut document: Value, over: &Value) -> Value {
    if let (Some(document), Some(over)) = (document.as_object_mut(), over.as_object()) {
        for (key, value) in over {
            if value == "<none>" {
                document.shift_remove(key);
            } else {
                document.insert(key.clone(), value.clone());
            }
        }
    }
    document
}

fn paths_hold(options: &Value, path: &str, default: &str) -> bool {
    match options["metadataPaths"].as_array() {
        Some(paths) => paths.iter().any(|one| one == path),
        None => path == default,
    }
}

fn form_of(text: &str) -> HashMap<String, String> {
    let url = js::url::parse(&format!("http://form.invalid/?{text}"));
    let search = url.map_or_else(String::new, |url| url.search());
    let decode = |text: &str| {
        let mut out = Vec::new();
        let mut bytes = text.bytes();
        while let Some(byte) = bytes.next() {
            match byte {
                b'+' => out.push(b' '),
                b'%' => {
                    let hex: String = [bytes.next(), bytes.next()]
                        .into_iter()
                        .flatten()
                        .map(char::from)
                        .collect();
                    out.push(u8::from_str_radix(&hex, 16).unwrap_or(b'?'));
                }
                other => out.push(other),
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    let pairs = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='));
    pairs.map(|(name, value)| (decode(name), decode(value))).collect()
}

fn json_reply(status: u16, value: &Value) -> Vec<super::http::Step> {
    reply(
        status,
        &[("content-type", "application/json"), ("cache-control", "no-store")],
        &js::stringify(value),
    )
}

#[derive(Default)]
struct Issued {
    count: u32,
    clients: HashMap<String, Vec<String>>,
    codes: HashMap<String, HashMap<String, String>>,
    refreshes: HashMap<String, HashMap<String, String>>,
    given: Vec<String>,
}

impl Issued {
    fn unique(&mut self, prefix: &str) -> String {
        self.count += 1;
        format!(
            "{prefix}-{}-{:012x}",
            self.count,
            self.count * 7919 + std::process::id()
        )
    }
}

pub struct AuthServer {
    pub server: Server,
    pub base: String,
    pub issuer: String,
    pub options: Options,
    issued: Arc<Mutex<Issued>>,
}

fn answer_auth(got: &Got, base: &str, issuer: &str, options: &Value, issued: &mut Issued) -> Vec<super::http::Step> {
    let path_of_issuer = options["path"].as_str().unwrap_or_default();
    let metadata_path = format!("/.well-known/oauth-authorization-server{path_of_issuer}");
    let (path, query) = got.path.split_once('?').unwrap_or((&got.path, ""));
    let form = form_of(&got.body);
    let field = |form: &HashMap<String, String>, name: &str| form.get(name).cloned().unwrap_or_default();
    if paths_hold(options, path, &metadata_path) && got.method == "GET" {
        if let Some(status) = options["metadataStatus"].as_u64() {
            return reply(status as u16, &[("location", &format!("{base}/elsewhere"))], ERROR_BODY);
        }
        if let Some(raw) = options["metadataRaw"].as_str() {
            return reply(200, &[("content-type", "application/json")], raw);
        }
        let mut document = json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "registration_endpoint": format!("{base}/register"),
            "revocation_endpoint": format!("{base}/revoke"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "token_endpoint_auth_methods_supported": ["none"],
            "code_challenge_methods_supported": ["S256"],
            "authorization_response_iss_parameter_supported": options["iss"] != false,
        });
        if let Some(scopes) = options.get("scopes") {
            document["scopes_supported"] = scopes.clone();
        }
        return json_reply(200, &overlaid(document, &options["metadata"]));
    }
    match (got.method.as_str(), path) {
        ("POST", "/register") => {
            if let Some(status) = options["registerStatus"].as_u64() {
                return json_reply(status as u16, &json!({ "error": "invalid_client_metadata" }));
            }
            if let Some(raw) = options["registerRaw"].as_str() {
                return reply(201, &[("content-type", "application/json")], raw);
            }
            let id = issued.unique(options["clientPrefix"].as_str().unwrap_or("client"));
            let body = js::parse(&got.body).unwrap_or_default();
            let uris: Vec<String> = body["redirect_uris"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|u| u.as_str().map(str::to_owned))
                .collect();
            issued.clients.insert(id.clone(), uris.clone());
            let mut answer = json!({ "client_id": id, "redirect_uris": uris, "token_endpoint_auth_method": "none" });
            if options["clientSecret"] == true {
                let secret = issued.unique("cs");
                answer["client_secret"] = secret.clone().into();
                issued.given.push(secret);
            }
            json_reply(201, &overlaid(answer, &options["register"]))
        }
        ("GET", "/authorize") => {
            let query = form_of(query);
            let known = issued.clients.get(&field(&query, "client_id"));
            if !known.is_some_and(|uris| uris.contains(&field(&query, "redirect_uri"))) {
                return reply(
                    400,
                    &[("content-type", "text/plain")],
                    "unknown client or redirect address",
                );
            }
            let mut back = field(&query, "redirect_uri") + "?";
            if let Some(error) = options["authorizeError"].as_str() {
                back.push_str(&format!("error={}", js::encode_form(error)));
            } else {
                let code = issued.unique("code");
                issued.codes.insert(code.clone(), query.clone());
                back.push_str(&format!("code={code}"));
            }
            if let Some(state) = query.get("state") {
                back.push_str(&format!("&state={}", js::encode_form(state)));
            }
            if options["iss"] != false {
                back.push_str(&format!("&iss={}", js::encode_form(issuer)));
            }
            reply(302, &[("location", &back)], "")
        }
        ("POST", "/token") => {
            if options["refuse"] == true {
                return json_reply(400, &json!({ "error": "invalid_grant" }));
            }
            if let Some(status) = options["tokenStatus"].as_u64() {
                return json_reply(status as u16, &json!({ "error": "server_error" }));
            }
            let entry = match field(&form, "grant_type").as_str() {
                "authorization_code" => {
                    let entry = issued.codes.remove(&field(&form, "code"));
                    let proof = {
                        use sha2::Digest;
                        let digest = sha2::Sha256::digest(field(&form, "code_verifier").as_bytes());
                        js::base64_encode(&digest)
                            .replace('+', "-")
                            .replace('/', "_")
                            .replace('=', "")
                    };
                    entry.filter(|entry| {
                        ["client_id", "redirect_uri", "resource"]
                            .iter()
                            .all(|key| field(entry, key) == field(&form, key))
                            && field(entry, "code_challenge_method") == "S256"
                            && field(entry, "code_challenge") == proof
                    })
                }
                "refresh_token" => {
                    let entry = issued.refreshes.remove(&field(&form, "refresh_token"));
                    entry.filter(|entry| field(entry, "client_id") == field(&form, "client_id"))
                }
                _ => return json_reply(400, &json!({ "error": "unsupported_grant_type" })),
            };
            let Some(entry) = entry else {
                return json_reply(400, &json!({ "error": "invalid_grant" }));
            };
            let access = issued.unique(options["accessPrefix"].as_str().unwrap_or("at"));
            let refresh = issued.unique("rt");
            issued.given.extend([access.clone(), refresh.clone()]);
            let mut answer = json!({ "access_token": access, "token_type": "Bearer", "refresh_token": refresh });
            let expires = options.get("expiresIn").cloned().unwrap_or_else(|| 3600.into());
            if !expires.is_null() {
                answer["expires_in"] = expires;
            }
            if !field(&entry, "scope").is_empty() {
                answer["scope"] = field(&entry, "scope").into();
            }
            issued.refreshes.insert(refresh, entry);
            json_reply(200, &overlaid(answer, &options["token"]))
        }
        ("POST", "/revoke") => {
            issued.refreshes.remove(&field(&form, "token"));
            reply(options["revokeStatus"].as_u64().unwrap_or(200) as u16, &[], "")
        }
        _ => reply(404, &[], ERROR_BODY),
    }
}

impl AuthServer {
    pub async fn new(options: Value) -> AuthServer {
        let options: Options = Arc::new(Mutex::new(options));
        let issued = Arc::new(Mutex::new(Issued::default()));
        let base = Arc::new(Mutex::new(String::new()));
        let (held, given, at) = (options.clone(), issued.clone(), base.clone());
        let server = Server::new(move |got, steps| {
            let options = held.lock().unwrap().clone();
            let base = at.lock().unwrap().clone();
            let issuer = format!("{base}{}", options["path"].as_str().unwrap_or_default());
            let answer = answer_auth(got, &base, &issuer, &options, &mut given.lock().unwrap());
            if got.path == "/token"
                && let Some(delay) = options["delayMs"].as_u64()
            {
                steps
                    .send(super::http::Step::Wait(std::time::Duration::from_millis(delay)))
                    .ok();
            }
            answer.into_iter().for_each(|step| drop(steps.send(step)));
        })
        .await;
        base.lock().unwrap().clone_from(&server.base);
        let base = server.base.clone();
        let issuer = format!("{base}{}", options.lock().unwrap()["path"].as_str().unwrap_or_default());
        AuthServer {
            server,
            base,
            issuer,
            options,
            issued,
        }
    }

    pub fn set(&self, key: &str, value: Value) {
        self.options.lock().unwrap()[key] = value;
    }

    /// `given` as a function of its own, for a server that asks it.
    pub fn giver(&self) -> impl Fn() -> Vec<String> + Send + Sync + 'static {
        let issued = self.issued.clone();
        move || issued.lock().unwrap().given.clone()
    }

    /// Every token and secret given out.
    pub fn given(&self) -> Vec<String> {
        self.issued.lock().unwrap().given.clone()
    }

    pub fn paths(&self) -> Vec<String> {
        self.server
            .got()
            .iter()
            .map(|got| got.path.split('?').next().unwrap_or_default().to_owned())
            .collect()
    }
}

/// An MCP server at /mcp that answers server/discover, with `oauth` only for a token that "accept" lists.
pub struct McpServer {
    pub server: Server,
    pub base: String,
    pub url: String,
    pub options: Options,
}

fn answer_mcp(got: &Got, base: &str, options: &Value) -> Vec<super::http::Step> {
    if options["redirect"] == true {
        return reply(307, &[("location", &format!("{base}/elsewhere"))], ERROR_BODY);
    }
    let message = js::parse(&got.body).unwrap_or_default();
    let answer = json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "resultType": "complete" } });
    let Some(oauth) = options.get("oauth") else {
        return if got.path == "/mcp" {
            json_reply(200, &answer)
        } else {
            reply(404, &[], ERROR_BODY)
        };
    };
    if paths_hold(oauth, &got.path, RESOURCE_METADATA_PATH) {
        if let Some(status) = oauth["metadataStatus"].as_u64() {
            return reply(status as u16, &[("location", &format!("{base}/elsewhere"))], ERROR_BODY);
        }
        if let Some(raw) = oauth["metadataRaw"].as_str() {
            return reply(200, &[("content-type", "application/json")], raw);
        }
        let document = json!({ "resource": format!("{base}/mcp"), "authorization_servers": [oauth["authServer"]] });
        return json_reply(200, &overlaid(document, &oauth["resourceMetadata"]));
    }
    if got.path != "/mcp" {
        return reply(404, &[], ERROR_BODY);
    }
    let token = got
        .header("authorization")
        .and_then(|value| value.strip_prefix("Bearer "));
    let accepted = |token: &str| {
        oauth["accept"]
            .as_array()
            .is_some_and(|all| all.iter().any(|one| one == token))
    };
    if token.is_some_and(accepted) {
        return json_reply(200, &answer);
    }
    let none = Map::new();
    let challenge = oauth["challenge"].as_object().unwrap_or(&none);
    let pointer = match challenge.get("resourceMetadata") {
        None => Some(format!("{base}{RESOURCE_METADATA_PATH}")),
        Some(other) => other.as_str().map(str::to_owned),
    };
    let mut parts: Vec<String> = Vec::new();
    if token.is_some() {
        parts.push("error=\"invalid_token\"".to_owned());
    }
    parts.extend(pointer.map(|pointer| format!("resource_metadata=\"{pointer}\"")));
    if let Some(scope) = challenge.get("scope").and_then(Value::as_str) {
        parts.push(format!("scope=\"{scope}\""));
    }
    let header = match challenge.get("raw") {
        Some(raw) => raw.as_str().map(str::to_owned),
        None if parts.is_empty() => Some("Bearer".to_owned()),
        None => Some(format!("Bearer {}", parts.join(", "))),
    };
    match header {
        Some(header) => reply(401, &[("www-authenticate", &header)], ERROR_BODY),
        None => reply(401, &[], ERROR_BODY),
    }
}

impl McpServer {
    pub async fn new(options: Value) -> McpServer {
        let options: Options = Arc::new(Mutex::new(options));
        let base = Arc::new(Mutex::new(String::new()));
        let (held, at) = (options.clone(), base.clone());
        let server = Server::new(move |got, steps| {
            let options = held.lock().unwrap().clone();
            let base = at.lock().unwrap().clone();
            answer_mcp(got, &base, &options)
                .into_iter()
                .for_each(|step| drop(steps.send(step)));
        })
        .await;
        base.lock().unwrap().clone_from(&server.base);
        let base = server.base.clone();
        let url = format!("{base}/mcp");
        McpServer {
            server,
            base,
            url,
            options,
        }
    }

    /// Sets a key of `oauth`.
    pub fn oauth(&self, key: &str, value: Value) {
        self.options.lock().unwrap()["oauth"][key] = value;
    }
}
