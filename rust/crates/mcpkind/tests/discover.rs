//! The cases of test/oauth-discover.test.js: discovery and the requests under it, against the stand-ins on loopback.

mod common {
    pub mod auth;
    pub mod http;
}

use common::auth::*;
use common::http::*;
use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
use ksp_base::traits::{Boxed, Stop};
use ksp_mcpkind::discover::{DiscoverOptions, Found, HOLDS_HIDDEN, discover, scopes_for};
use ksp_mcpkind::oauth_http::{AskError, AskOptions, MAX_LOGIN_ANSWER_BYTES, ask_json};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const NO_METADATA: &str = "the server names no resource metadata";
const OTHER_RESOURCE: &str = "the resource metadata is for another address";
const NOT_READ: &str = "the authorization server metadata cannot be read";
const OTHER_ISSUER: &str = "the authorization server names another issuer";
const NO_S256: &str = "the authorization server does not offer S256";
const NOT_HTTP: &str = "an address of the login is not an http or https address";
const REDIRECT: &str = "a server of the login answered with a redirect, which is not followed";
const UNREACHABLE: &str = "a server of the login could not be reached";
const UNUSABLE: &str = "a server of the login gave an answer that cannot be used";

async fn pair(auth: Value, mut oauth: Value) -> (AuthServer, McpServer) {
    let auth = AuthServer::new(auth).await;
    oauth["authServer"] = auth.issuer.clone().into();
    let mcp = McpServer::new(json!({ "oauth": oauth })).await;
    (auth, mcp)
}

async fn run(url: &str, fetch: &Loopback) -> Result<Found, AskError> {
    discover(
        url,
        &DiscoverOptions {
            fetch,
            stop: None,
            server_headers: &[],
            hidden: &[],
        },
    )
    .await
}

async fn found_of(url: &str) -> Result<Found, AskError> {
    run(url, &Loopback::default()).await
}

fn error_of(result: Result<Found, AskError>) -> String {
    match result {
        Ok(found) => panic!("found: {found:?}"),
        Err(error) => error.error.to_owned(),
    }
}

fn expected(mcp: &McpServer, auth: &AuthServer) -> Found {
    Found {
        resource: mcp.url.clone(),
        issuer: auth.issuer.clone(),
        authorization: format!("{}/authorize", auth.base),
        token: format!("{}/token", auth.base),
        registration: Some(format!("{}/register", auth.base)),
        revocation: Some(format!("{}/revoke", auth.base)),
        iss_in_answer: true,
        asked_scopes: None,
        listed_scopes: None,
        server_scopes: None,
    }
}

fn names(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|&s| s.to_owned()).collect())
}

fn asked(fetch: &Loopback) -> Vec<String> {
    fetch.asked.lock().unwrap().clone()
}

const PLAIN_PLACE: &str = "/.well-known/oauth-protected-resource";

#[tokio::test]
async fn discover_follows_the_pointer_and_reads_the_metadata_of_the_issuer() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    let fetch = Loopback::default();
    assert_eq!(run(&mcp.url, &fetch).await.unwrap(), expected(&mcp, &auth));
    let places = [
        mcp.url.clone(),
        format!("{}{RESOURCE_METADATA_PATH}", mcp.base),
        format!("{}/.well-known/oauth-authorization-server", auth.base),
    ];
    assert_eq!(asked(&fetch), places);
    let got = mcp.server.got();
    let first = &got[0];
    assert_eq!((first.method.as_str(), first.path.as_str()), ("POST", "/mcp"));
    assert_eq!(first.header("accept"), Some("application/json, text/event-stream"));
    assert_eq!(first.header("content-type"), Some("application/json"));
    assert_eq!(first.header("mcp-protocol-version"), Some("2026-07-28"));
    assert_eq!(first.header("mcp-method"), Some("server/discover"));
    assert_eq!(first.header("authorization"), None);
    let message = ksp_base::js::parse(&first.body).unwrap();
    assert_eq!(message["method"], "server/discover");
    assert_eq!(
        message["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
        "2026-07-28"
    );
    let got = auth.server.got();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].method, "GET");
}

#[tokio::test]
async fn without_a_pointer_the_two_well_known_places_are_tried_in_order() {
    for challenge in [
        json!({ "resourceMetadata": null }),
        json!({ "raw": null }),
        json!({ "raw": "Basic realm=\"x\"" }),
    ] {
        let (auth, mcp) = pair(
            json!({}),
            json!({ "challenge": challenge, "metadataPaths": [PLAIN_PLACE] }),
        )
        .await;
        let fetch = Loopback::default();
        assert_eq!(run(&mcp.url, &fetch).await.unwrap(), expected(&mcp, &auth));
        let places = [
            mcp.url.clone(),
            format!("{}{PLAIN_PLACE}/mcp", mcp.base),
            format!("{}{PLAIN_PLACE}", mcp.base),
        ];
        assert_eq!(asked(&fetch)[..3], places);
    }
    // A url without a path has one place only.
    let (auth, mcp) = pair(json!({}), json!({ "metadataPaths": [PLAIN_PLACE] })).await;
    let root = format!("{}/", mcp.base);
    mcp.oauth("resourceMetadata", json!({ "resource": root }));
    let fetch = Loopback::default();
    let found = run(&root, &fetch).await.unwrap();
    assert_eq!(
        found,
        Found {
            resource: root.clone(),
            ..expected(&mcp, &auth)
        }
    );
    assert_eq!(asked(&fetch)[..2], [root.clone(), format!("{}{PLAIN_PLACE}", mcp.base)]);
}

#[tokio::test]
async fn a_server_that_asks_for_no_login_names_no_resource_metadata() {
    let mcp = McpServer::new(json!({})).await;
    let fetch = Loopback::default();
    assert_eq!(error_of(run(&mcp.url, &fetch).await), NO_METADATA);
    let places = [
        mcp.url.clone(),
        format!("{}{PLAIN_PLACE}/mcp", mcp.base),
        format!("{}{PLAIN_PLACE}", mcp.base),
    ];
    assert_eq!(asked(&fetch), places);
}

#[tokio::test]
async fn a_pointer_to_another_origin_or_to_no_clean_address_is_not_followed() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    let authority = mcp.base.strip_prefix("http://").unwrap();
    let port = authority.rsplit_once(':').unwrap().1;
    for pointer in [
        format!("{}{RESOURCE_METADATA_PATH}", auth.base),
        format!("http://localhost:{port}{RESOURCE_METADATA_PATH}"),
        "ftp://127.0.0.1/x".to_owned(),
        format!("http://user:pw@{authority}{RESOURCE_METADATA_PATH}"),
        format!(" {}{RESOURCE_METADATA_PATH}", mcp.base),
    ] {
        mcp.oauth("challenge", json!({ "resourceMetadata": pointer }));
        let fetch = Loopback::default();
        assert_eq!(run(&mcp.url, &fetch).await.unwrap(), expected(&mcp, &auth), "{pointer}");
        assert_eq!(
            asked(&fetch)[..2],
            [mcp.url.clone(), format!("{}{RESOURCE_METADATA_PATH}", mcp.base)]
        );
    }
    // A pointer of the same origin is followed, whatever its path, and only it is asked.
    let here = format!("{}/meta/here", mcp.base);
    mcp.oauth("challenge", json!({ "resourceMetadata": here }));
    mcp.oauth("metadataPaths", json!(["/meta/here"]));
    let fetch = Loopback::default();
    assert_eq!(run(&mcp.url, &fetch).await.unwrap(), expected(&mcp, &auth));
    assert_eq!(asked(&fetch)[..2], [mcp.url.clone(), here.clone()]);
    // A pointer that finds nothing is the end.
    mcp.oauth("metadataPaths", json!([]));
    let fetch = Loopback::default();
    assert_eq!(error_of(run(&mcp.url, &fetch).await), NO_METADATA);
    assert_eq!(asked(&fetch), [mcp.url.clone(), here]);
}

#[tokio::test]
async fn the_resource_and_the_issuer_must_match_exactly() {
    for resource in ["/mcp/", "/other"] {
        let (auth, mcp) = pair(json!({}), json!({})).await;
        mcp.oauth(
            "resourceMetadata",
            json!({ "resource": format!("{}{resource}", mcp.base) }),
        );
        assert_eq!(error_of(found_of(&mcp.url).await), OTHER_RESOURCE);
        assert!(auth.server.got().is_empty(), "the authorization server was asked");
    }
    let (_auth, lone) = pair(json!({}), json!({ "resourceMetadata": { "resource": "<none>" } })).await;
    assert_eq!(error_of(found_of(&lone.url).await), UNUSABLE);
    for resource in [format!("{}\u{1b}[2J", lone.url), format!(" {}", lone.url)] {
        lone.oauth("resourceMetadata", json!({ "resource": resource }));
        assert_eq!(error_of(found_of(&lone.url).await), NOT_HTTP);
    }
    let (auth, mcp) = pair(json!({}), json!({})).await;
    assert_eq!(
        found_of(&format!("{}?team=1", mcp.url)).await.unwrap(),
        expected(&mcp, &auth)
    );
    for (issuer, text) in [
        (format!("{}/", auth.issuer), OTHER_ISSUER),
        (format!("{} ", auth.issuer), NOT_HTTP),
        ("<none>".into(), UNUSABLE),
    ] {
        auth.set("metadata", json!({ "issuer": issuer }));
        assert_eq!(error_of(found_of(&mcp.url).await), text);
    }
    for methods in [json!(["plain"]), json!("<none>"), json!("S256")] {
        auth.set("metadata", json!({ "code_challenge_methods_supported": methods }));
        assert_eq!(error_of(found_of(&mcp.url).await), NO_S256);
    }
}

#[tokio::test]
async fn a_root_address_matches_its_resource_with_or_without_the_last_slash() {
    for target in ["", "/"] {
        for written in ["", "/"] {
            let (auth, mcp) = pair(json!({}), json!({ "metadataPaths": [PLAIN_PLACE] })).await;
            let resource = format!("{}{written}", mcp.base);
            mcp.oauth("resourceMetadata", json!({ "resource": resource }));
            let fetch = Loopback::default();
            let found = run(&format!("{}{target}", mcp.base), &fetch).await.unwrap();
            assert_eq!(
                found,
                Found {
                    resource,
                    ..expected(&mcp, &auth)
                },
                "{target} {written}"
            );
            assert_eq!(asked(&fetch)[1], format!("{}{PLAIN_PLACE}", mcp.base));
        }
    }
    let (_auth, mcp) = pair(json!({}), json!({ "metadataPaths": [PLAIN_PLACE] })).await;
    mcp.oauth("resourceMetadata", json!({ "resource": mcp.url }));
    assert_eq!(error_of(found_of(&format!("{}/", mcp.url)).await), OTHER_RESOURCE);
}

/// Sends every request for https://mcp.example.com to the stand-in, on loopback.
struct Named {
    base: String,
    inner: Loopback,
}

impl ksp_base::http::Fetch for Named {
    fn fetch<'a>(
        &'a self,
        request: ksp_base::http::FetchRequest<'a>,
    ) -> ksp_base::traits::Boxed<'a, Result<ksp_base::http::Reply, ksp_base::http::FetchError>> {
        Box::pin(async move {
            let url = request.url.replacen("https://mcp.example.com", &self.base, 1);
            let request = ksp_base::http::FetchRequest { url: &url, ..request };
            self.inner.fetch(request).await
        })
    }
}

#[tokio::test]
async fn any_other_way_of_writing_the_same_address_is_another_address() {
    let (_auth, mcp) = pair(json!({}), json!({ "metadataPaths": [PLAIN_PLACE] })).await;
    let named = Named {
        base: mcp.base.clone(),
        inner: Loopback::default(),
    };
    let discover_named = async |target: &str| {
        discover(
            target,
            &DiscoverOptions {
                fetch: &named,
                stop: None,
                server_headers: &[],
                hidden: &[],
            },
        )
        .await
    };
    for (target, written) in [
        ("https://mcp.example.com/mcp", "https://MCP.example.com/mcp"),
        ("https://mcp.example.com/mcp", "https://mcp.example.com:443/mcp"),
        (
            "https://mcp.example.com/~shop/mcp",
            "https://mcp.example.com/%7eshop/mcp",
        ),
        ("https://mcp.example.com/mcp", "https://mcp.example.com./mcp"),
        ("https://mcp.example.com/", "https://mcp.example.com./"),
    ] {
        mcp.oauth("resourceMetadata", json!({ "resource": written }));
        assert_eq!(error_of(discover_named(target).await), OTHER_RESOURCE, "{written}");
    }
    let same = "https://mcp.example.com/~shop/mcp";
    mcp.oauth("resourceMetadata", json!({ "resource": same }));
    assert_eq!(discover_named(same).await.unwrap().resource, same);
}

#[tokio::test]
async fn an_address_that_is_not_clean_is_refused_wherever_a_server_gives_it() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    auth.set(
        "metadata",
        json!({ "authorization_endpoint": format!(" {}/auth\u{1b}[2Jorize\n ", auth.base) }),
    );
    assert_eq!(error_of(found_of(&mcp.url).await), NOT_HTTP);
    for key in ["token_endpoint", "registration_endpoint", "revocation_endpoint"] {
        let mut metadata = json!({});
        metadata[key] = format!("{}/x\u{200f}", auth.base).into();
        auth.set("metadata", metadata);
        assert_eq!(error_of(found_of(&mcp.url).await), NOT_HTTP, "{key}");
    }
    auth.set("metadata", json!({}));
    mcp.oauth(
        "resourceMetadata",
        json!({ "authorization_servers": [format!(" {}", auth.issuer)] }),
    );
    let fetch = Loopback::default();
    assert_eq!(error_of(run(&mcp.url, &fetch).await), NOT_HTTP);
    assert_eq!(asked(&fetch).len(), 2);
}

#[tokio::test]
async fn the_metadata_of_an_issuer_is_asked_at_the_places_of_the_rules_in_order() {
    let tenant = [
        "/.well-known/oauth-authorization-server/tenant1",
        "/.well-known/openid-configuration/tenant1",
        "/tenant1/.well-known/openid-configuration",
    ];
    let places = async |options: Value| {
        let (auth, mcp) = pair(options, json!({})).await;
        let result = found_of(&mcp.url).await;
        (auth, mcp, result)
    };
    let (auth, _mcp, result) = places(json!({ "path": "/tenant1", "metadataPaths": [] })).await;
    assert_eq!(error_of(result), NOT_READ);
    assert_eq!(auth.paths(), tenant);
    for (at, place) in tenant.iter().enumerate() {
        let (auth, mcp, result) = places(json!({ "path": "/tenant1", "metadataPaths": [place] })).await;
        assert_eq!(result.unwrap(), expected(&mcp, &auth));
        assert_eq!(auth.paths(), tenant[..=at]);
    }
    // The / at the end of an issuer's path is left out of the places.
    let (auth, mcp, result) = places(json!({ "path": "/tenant1/", "metadataPaths": [tenant[1]] })).await;
    assert_eq!(result.unwrap(), expected(&mcp, &auth));
    assert_eq!(auth.issuer, format!("{}/tenant1/", auth.base));
    let root = [
        "/.well-known/oauth-authorization-server",
        "/.well-known/openid-configuration",
    ];
    let (auth, _mcp, result) = places(json!({ "metadataPaths": [] })).await;
    assert_eq!(error_of(result), NOT_READ);
    assert_eq!(auth.paths(), root);
    let (auth, mcp, result) = places(json!({ "metadataPaths": [root[1]] })).await;
    assert_eq!(result.unwrap(), expected(&mcp, &auth));
}

#[tokio::test]
async fn no_request_of_the_login_follows_a_redirect() {
    for status in [307, 304] {
        let (auth, mcp) = pair(json!({}), json!({ "metadataStatus": status })).await;
        assert_eq!(error_of(found_of(&mcp.url).await), REDIRECT);
        assert!(mcp.server.got().iter().all(|got| got.path != "/elsewhere"));
        assert!(auth.server.got().is_empty());
    }
    let (auth, mcp) = pair(json!({ "metadataStatus": 307 }), json!({})).await;
    assert_eq!(error_of(found_of(&mcp.url).await), REDIRECT);
    assert_eq!(auth.paths(), ["/.well-known/oauth-authorization-server"]);
    let moving = McpServer::new(json!({ "redirect": true })).await;
    assert_eq!(error_of(found_of(&moving.url).await), REDIRECT);
    let fetch = Loopback::default();
    let post = AskOptions {
        method: "POST",
        json: Some(json!({ "jsonrpc": "2.0" })),
        ..AskOptions::new(&fetch)
    };
    assert_eq!(ask_json(&moving.url, post).await.err().unwrap().error, REDIRECT);
    let got: Vec<String> = moving
        .server
        .got()
        .iter()
        .map(|g| format!("{} {}", g.method, g.path))
        .collect();
    assert_eq!(got, ["POST /mcp", "POST /mcp"]);
}

#[tokio::test]
async fn plain_http_is_found_and_an_address_is_checked_before_it_is_asked() {
    let (auth, mcp) = pair(
        json!({ "metadata": { "token_endpoint": "ftp://auth.example.com/token" } }),
        json!({}),
    )
    .await;
    let fetch = Loopback::default();
    assert_eq!(error_of(run(&mcp.url, &fetch).await), NOT_HTTP);
    assert!(asked(&fetch).iter().all(|url| !url.contains("auth.example.com")));
    for metadata in [
        json!({ "authorization_endpoint": "not a url" }),
        json!({ "registration_endpoint": "https://user@auth.example.com/register" }),
        json!({ "revocation_endpoint": 42 }),
    ] {
        auth.set("metadata", metadata);
        assert_eq!(error_of(found_of(&mcp.url).await), NOT_HTTP);
    }
    mcp.oauth(
        "resourceMetadata",
        json!({ "authorization_servers": ["ftp://auth.example.com"] }),
    );
    let fetch = Loopback::default();
    assert_eq!(error_of(run(&mcp.url, &fetch).await), NOT_HTTP);
    assert_eq!(asked(&fetch).len(), 2);
}

#[tokio::test]
async fn a_registration_and_a_revocation_address_may_be_left_out() {
    let left = json!({ "metadata": { "registration_endpoint": "<none>", "revocation_endpoint": null } });
    let (auth, mcp) = pair(left, json!({})).await;
    let found = found_of(&mcp.url).await.unwrap();
    assert_eq!(
        found,
        Found {
            registration: None,
            revocation: None,
            ..expected(&mcp, &auth)
        }
    );
    for metadata in [
        json!({ "authorization_endpoint": "<none>" }),
        json!({ "token_endpoint": null }),
    ] {
        auth.set("metadata", metadata);
        assert_eq!(error_of(found_of(&mcp.url).await), UNUSABLE);
    }
}

#[tokio::test]
async fn an_address_of_the_metadata_is_at_most_2048_characters_long() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    let sized = |at: &str, length: usize| {
        let start = format!("{}/{at}?pad=", auth.base);
        format!("{start}{}", "a".repeat(length - start.len()))
    };
    for (key, at) in [
        ("authorization_endpoint", "authorize"),
        ("revocation_endpoint", "revoke"),
    ] {
        let longest = sized(at, 2048);
        let mut metadata = json!({});
        metadata[key] = longest.clone().into();
        auth.set("metadata", metadata.clone());
        let found = found_of(&mcp.url).await.unwrap();
        assert!(
            found.authorization == longest || found.revocation == Some(longest),
            "{key}"
        );
        metadata[key] = sized(at, 2049).into();
        auth.set("metadata", metadata);
        assert_eq!(error_of(found_of(&mcp.url).await), UNUSABLE, "{key}");
    }
}

#[tokio::test]
async fn the_authorization_servers_are_a_list_of_texts_and_the_first_is_the_issuer() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    for servers in [
        json!([]),
        json!([42]),
        json!([auth.issuer, 42]),
        json!("one"),
        json!("<none>"),
    ] {
        mcp.oauth("resourceMetadata", json!({ "authorization_servers": servers }));
        assert_eq!(error_of(found_of(&mcp.url).await), UNUSABLE);
    }
    mcp.oauth(
        "resourceMetadata",
        json!({ "authorization_servers": [auth.issuer, "https://auth.example.com"] }),
    );
    let fetch = Loopback::default();
    assert_eq!(run(&mcp.url, &fetch).await.unwrap(), expected(&mcp, &auth));
    assert!(asked(&fetch).iter().all(|url| !url.contains("auth.example.com")));
}

#[tokio::test]
async fn the_scopes_come_from_the_401_and_from_the_two_documents() {
    let oauth = json!({ "challenge": { "scope": "dns.read  dns.write" }, "resourceMetadata": { "scopes_supported": ["user:read", "dns.read"] } });
    let (auth, mcp) = pair(
        json!({ "scopes": ["user:read", "offline_access"], "iss": false }),
        oauth,
    )
    .await;
    let found = found_of(&mcp.url).await.unwrap();
    let wanted = Found {
        iss_in_answer: false,
        asked_scopes: names(&["dns.read", "dns.write"]),
        listed_scopes: names(&["user:read", "dns.read"]),
        server_scopes: names(&["user:read", "offline_access"]),
        ..expected(&mcp, &auth)
    };
    assert_eq!(found, wanted);
    mcp.oauth("challenge", json!({ "scope": "  " }));
    mcp.oauth("resourceMetadata", json!({ "scopes_supported": "user:read" }));
    auth.set("metadata", json!({ "scopes_supported": ["", "x y", 7, "a\\b", "q\"q", "a".repeat(129)], "authorization_response_iss_parameter_supported": "yes" }));
    let none = found_of(&mcp.url).await.unwrap();
    assert_eq!(
        (
            none.asked_scopes,
            none.listed_scopes,
            none.server_scopes,
            none.iss_in_answer
        ),
        (None, None, None, false)
    );
    let pointer = format!("{}{RESOURCE_METADATA_PATH}", mcp.base);
    let raw = format!("Bearer resource_metadata=\"{pointer}\", scope=\"a\tb c\\\"d dns.read  user:read dns.read\"");
    mcp.oauth("challenge", json!({ "raw": raw }));
    let many: Vec<String> = (0..70).map(|n| format!("s{n}")).collect();
    mcp.oauth(
        "resourceMetadata",
        json!({ "scopes_supported": ["", "x y", "user:read", "user:read", 7, "a".repeat(128), "a".repeat(129)] }),
    );
    auth.set("metadata", json!({ "scopes_supported": many }));
    let kept = found_of(&mcp.url).await.unwrap();
    assert_eq!(kept.asked_scopes, names(&["dns.read", "user:read"]));
    assert_eq!(kept.listed_scopes, names(&["user:read", &"a".repeat(128)]));
    assert_eq!(kept.server_scopes, Some(many[..64].to_vec()));
}

#[test]
fn scopes_for_the_target_first_then_the_401_then_the_metadata() {
    let base = Found {
        resource: String::new(),
        issuer: String::new(),
        authorization: String::new(),
        token: String::new(),
        registration: None,
        revocation: None,
        iss_in_answer: false,
        asked_scopes: names(&["dns.read"]),
        listed_scopes: names(&["user:read"]),
        server_scopes: None,
    };
    let scopes = |target: Value, found: &Found| scopes_for(Some(&target), found);
    assert_eq!(scopes(json!(["account:read"]), &base), ["account:read"]);
    assert_eq!(scopes(json!(null), &base), ["dns.read"]);
    let none = Found {
        asked_scopes: None,
        ..base.clone()
    };
    assert_eq!(scopes_for(None, &none), ["user:read"]);
    let empty = Found {
        listed_scopes: None,
        ..none.clone()
    };
    assert!(scopes_for(None, &empty).is_empty());
    let offline = Found {
        server_scopes: names(&["user:read", "offline_access"]),
        ..empty.clone()
    };
    assert_eq!(scopes_for(None, &offline), ["offline_access"]);
    assert_eq!(scopes(json!(["user:read"]), &offline), ["user:read", "offline_access"]);
    assert_eq!(
        scopes(json!(["offline_access", "user:read"]), &offline),
        ["offline_access", "user:read"]
    );
    assert!(
        scopes_for(
            None,
            &Found {
                server_scopes: names(&["user:read"]),
                ..empty
            }
        )
        .is_empty()
    );
    assert_eq!(
        scopes(json!(["user:read", "user:read"]), &offline),
        ["user:read", "offline_access"]
    );
}

fn unreachable_with(reason: Option<&'static str>) -> AskError {
    AskError {
        error: UNREACHABLE,
        reason,
    }
}

#[tokio::test]
async fn an_answer_that_is_too_large_or_no_object_and_a_server_out_of_reach_give_their_text() {
    let big = format!("{{\"issuer\":\"x\",\"pad\":\"{}\"}}", "x".repeat(2 * 1024 * 1024));
    for raw in [big.as_str(), "not json", "[1, 2]", ""] {
        let (_auth, mcp) = pair(json!({ "metadataRaw": raw }), json!({})).await;
        assert_eq!(error_of(found_of(&mcp.url).await), UNUSABLE);
        let (_auth, mcp) = pair(json!({}), json!({ "metadataRaw": raw })).await;
        assert_eq!(error_of(found_of(&mcp.url).await), UNUSABLE);
    }
    let closing = Server::new(|_, steps| drop(steps.send(Step::Close))).await;
    let closed = unreachable_with(Some("the connection was closed by the other side"));
    assert_eq!(found_of(&format!("{}/mcp", closing.base)).await.unwrap_err(), closed);
    let fetch = Loopback::default();
    let at = Server::new(|got, steps| {
        let size = if got.path == "/big" {
            MAX_LOGIN_ANSWER_BYTES + 1
        } else {
            MAX_LOGIN_ANSWER_BYTES
        };
        let steps_of = match got.path.as_str() {
            "/empty" => reply(204, &[], ""),
            "/cut" => {
                let start = format!("{}content-length: 100\r\n\r\n{{\"a\": ", head(200, &[]));
                vec![Step::Write(start.into_bytes()), Step::Close]
            }
            _ => reply(
                500,
                &[("content-type", "application/json")],
                &format!("{{\"p\":\"{}\"}}", "x".repeat(size - 8)),
            ),
        };
        steps_of.into_iter().for_each(|step| drop(steps.send(step)));
    })
    .await;
    let ask = async |path: &str| ask_json(&format!("{}{path}", at.base), AskOptions::new(&fetch)).await;
    let large = ask("/big").await.unwrap();
    assert_eq!((large.status, large.body.is_none()), (500, true));
    let edge = ask("/edge").await.unwrap();
    assert_eq!(
        edge.body.unwrap()["p"].as_str().unwrap().len(),
        MAX_LOGIN_ANSWER_BYTES - 8
    );
    let empty = ask("/empty").await.unwrap();
    assert_eq!((empty.status, empty.body.is_none()), (204, true));
    assert_eq!(ask("/cut").await.err().unwrap().error, UNREACHABLE);
}

#[tokio::test]
async fn ask_json_sends_a_form_or_json_stops_and_gives_the_headers() {
    let auth = AuthServer::new(json!({})).await;
    let fetch = Loopback::default();
    let form = vec![
        ("grant_type".to_owned(), "refresh_token".to_owned()),
        ("refresh_token".to_owned(), "rt made-up&".to_owned()),
    ];
    let answer = ask_json(
        &format!("{}/token", auth.base),
        AskOptions {
            method: "POST",
            form: Some(form),
            ..AskOptions::new(&fetch)
        },
    )
    .await
    .unwrap();
    assert_eq!(
        (answer.status, answer.body.clone().map(Value::from)),
        (400, Some(json!({ "error": "invalid_grant" })))
    );
    assert_eq!(answer.header("cache-control").as_deref(), Some("no-store"));
    let sent = auth.server.got().pop().unwrap();
    assert_eq!(sent.header("content-type"), Some("application/x-www-form-urlencoded"));
    assert_eq!(sent.header("accept"), Some("application/json"));
    assert_eq!(sent.body, "grant_type=refresh_token&refresh_token=rt+made-up%26");
    let extra = [("x-made-up".to_owned(), "yes".to_owned())];
    let options = AskOptions {
        method: "POST",
        json: Some(json!({ "redirect_uris": ["http://127.0.0.1:9/callback"] })),
        headers: &extra,
        ..AskOptions::new(&fetch)
    };
    let answer = ask_json(&format!("{}/register", auth.base), options).await.unwrap();
    assert_eq!(answer.status, 201);
    assert!(
        answer.body.unwrap()["client_id"]
            .as_str()
            .unwrap()
            .starts_with("client-")
    );
    let sent = auth.server.got().pop().unwrap();
    assert_eq!(
        (sent.header("content-type"), sent.header("x-made-up")),
        (Some("application/json"), Some("yes"))
    );
    let hanging = Server::new(|_, steps| drop(steps.send(Step::Hold))).await;
    let (send, stop): (watch::Sender<bool>, Stop) = watch::channel(false);
    let url = format!("{}/x", hanging.base);
    let (got, ()) = tokio::join!(
        ask_json(
            &url,
            AskOptions {
                stop: Some(stop),
                ..AskOptions::new(&fetch)
            }
        ),
        async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            send.send(true).unwrap();
        }
    );
    assert_eq!(got.err().unwrap(), unreachable_with(None));
}

#[tokio::test]
async fn the_time_limit_ends_a_server_that_sends_nothing_stops_or_trickles() {
    let server = Server::new(|got, steps| {
        let start = format!("{}content-type: application/json\r\n\r\n", head(200, &[]));
        if got.path == "/nothing" {
            drop(steps.send(Step::Hold));
            return;
        }
        drop(steps.send(Step::Write(start.into_bytes())));
        if got.path == "/trickle" {
            for _ in 0..2000 {
                drop(steps.send(Step::Write(b" ".to_vec())));
                drop(steps.send(Step::Wait(Duration::from_millis(20))));
            }
        }
        drop(steps.send(Step::Hold));
    })
    .await;
    let fetch = Loopback::default();
    for path in ["/nothing", "/head", "/trickle"] {
        let started = Instant::now();
        let options = AskOptions {
            limit: Duration::from_millis(200),
            ..AskOptions::new(&fetch)
        };
        let got = ask_json(&format!("{}{path}", server.base), options).await;
        assert_eq!(got.err().unwrap().error, UNREACHABLE, "{path}");
        let took = started.elapsed();
        assert!(
            took >= Duration::from_millis(150) && took < Duration::from_secs(10),
            "{path}: {took:?}"
        );
    }
}

const HIDDEN_VALUE: &str = "edge-key-9f3c2a7b";

async fn run_hiding(url: &str, fetch: &dyn Fetch, server_headers: &[(String, String)]) -> Result<Found, AskError> {
    let hidden = [HIDDEN_VALUE.to_owned()];
    discover(
        url,
        &DiscoverOptions {
            fetch,
            stop: None,
            server_headers,
            hidden: &hidden,
        },
    )
    .await
}

#[tokio::test]
async fn the_headers_of_the_target_go_with_the_first_request_only_and_those_of_ksproxy_win() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    let own = [
        ("x-team", "shop"),
        ("accept", "text/evil"),
        ("mcp-method", "evil/method"),
    ];
    let own = own.map(|(name, value)| (name.to_owned(), value.to_owned()));
    run_hiding(&mcp.url, &Loopback::default(), &own).await.unwrap();
    let got = mcp.server.got();
    assert_eq!(got[0].header("x-team"), Some("shop"));
    assert_eq!(got[0].header("accept"), Some("application/json, text/event-stream"));
    assert_eq!(got[0].header("mcp-method"), Some("server/discover"));
    let later = got[1..].iter().chain(&auth.server.got()).cloned().collect::<Vec<_>>();
    assert!(later.len() >= 2, "both documents were asked");
    assert!(later.iter().all(|request| request.header("x-team").is_none()));
}

#[tokio::test]
async fn a_pointer_that_holds_a_secret_header_is_not_followed() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    let path = format!("/meta/{HIDDEN_VALUE}");
    mcp.oauth(
        "challenge",
        json!({ "resourceMetadata": format!("{}{path}", mcp.base) }),
    );
    mcp.oauth("metadataPaths", json!([path, RESOURCE_METADATA_PATH]));
    let fetch = Loopback::default();
    run_hiding(&mcp.url, &fetch, &[]).await.unwrap();
    assert_eq!(asked(&fetch)[1], format!("{}{RESOURCE_METADATA_PATH}", mcp.base));
    drop(auth);
}

#[tokio::test]
async fn an_issuer_that_holds_a_secret_header_is_not_asked() {
    let (auth, mcp) = pair(json!({ "path": format!("/{HIDDEN_VALUE}") }), json!({})).await;
    assert!(auth.issuer.contains(HIDDEN_VALUE));
    let error = error_of(run_hiding(&mcp.url, &Loopback::default(), &[]).await);
    assert_eq!(error, HOLDS_HIDDEN);
    assert_eq!(auth.server.got().len(), 0);
}

#[tokio::test]
async fn an_endpoint_that_holds_a_secret_header_is_refused() {
    for key in [
        "authorization_endpoint",
        "token_endpoint",
        "registration_endpoint",
        "revocation_endpoint",
    ] {
        let (auth, mcp) = pair(json!({}), json!({})).await;
        let mut metadata = json!({});
        metadata[key] = format!("{}/at?key={HIDDEN_VALUE}", auth.base).into();
        auth.set("metadata", metadata);
        let error = error_of(run_hiding(&mcp.url, &Loopback::default(), &[]).await);
        assert_eq!(error, HOLDS_HIDDEN, "{key}");
    }
}

#[tokio::test]
async fn a_scope_that_holds_a_secret_header_is_left_out_wherever_it_comes_from() {
    let scopes = json!([HIDDEN_VALUE, "read"]);
    let oauth = json!({
        "challenge": { "scope": format!("{HIDDEN_VALUE} write") },
        "resourceMetadata": { "scopes_supported": scopes },
    });
    let (auth, mcp) = pair(json!({ "scopes": scopes }), oauth).await;
    let found = run_hiding(&mcp.url, &Loopback::default(), &[]).await.unwrap();
    assert_eq!(found.asked_scopes, names(&["write"]));
    assert_eq!(found.listed_scopes, names(&["read"]));
    assert_eq!(found.server_scopes, names(&["read"]));
    drop(auth);
}

#[tokio::test]
async fn the_challenge_is_read_from_a_401_only() {
    // A 403 that names a place of the metadata: the well-known place is asked all the same.
    let server = common::http::Server::new(|got, steps| {
        let pointer = format!(
            "Bearer resource_metadata=\"http://{}/meta/here\"",
            got.header("host").unwrap_or_default()
        );
        let status = if got.method == "POST" { 403 } else { 404 };
        for step in common::http::reply(status, &[("www-authenticate", &pointer)], "") {
            steps.send(step).ok();
        }
    })
    .await;
    let fetch = Loopback::default();
    let url = format!("{}/mcp", server.base);
    assert_eq!(error_of(run(&url, &fetch).await), NO_METADATA);
    assert_eq!(asked(&fetch)[1], format!("{}{PLAIN_PLACE}/mcp", server.base));
}

/// Loopback, and a stop once the first answer is there.
struct StopsAfterOne {
    loopback: Loopback,
    stop: watch::Sender<bool>,
}

impl Fetch for StopsAfterOne {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        Box::pin(async move {
            let reply = self.loopback.fetch(request).await;
            self.stop.send_replace(true);
            reply
        })
    }
}

#[tokio::test]
async fn a_stop_ends_every_request_of_the_discovery() {
    let (auth, mcp) = pair(json!({}), json!({})).await;
    let fetch = StopsAfterOne {
        loopback: Loopback::default(),
        stop: watch::channel(false).0,
    };
    let options = DiscoverOptions {
        fetch: &fetch,
        stop: Some(fetch.stop.subscribe()),
        server_headers: &[],
        hidden: &[],
    };
    assert_eq!(error_of(discover(&mcp.url, &options).await), UNREACHABLE);
    assert_eq!(asked(&fetch.loopback).len(), 1);
    drop(auth);
}

/// A body of 64 KiB pieces that counts how many were read.
struct Endless(Arc<AtomicUsize>);

impl ksp_base::http::Chunks for Endless {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        let read = self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok((read < 1000).then(|| vec![b' '; 65536])) })
    }
}

struct Large(Arc<AtomicUsize>);

impl Fetch for Large {
    fn fetch<'a>(&'a self, _: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        let reply = Reply {
            status: 200,
            headers: Vec::new(),
            body: Box::new(Endless(self.0.clone())),
        };
        Box::pin(async move { Ok(reply) })
    }
}

#[tokio::test]
async fn an_answer_past_the_limit_is_not_read_to_its_end() {
    let read = Arc::new(AtomicUsize::new(0));
    let fetch = Large(read.clone());
    let answer = ask_json("https://auth.example.com/x", AskOptions::new(&fetch)).await;
    assert!(answer.unwrap().body.is_none());
    assert!(read.load(Ordering::SeqCst) < 100, "{read:?}");
}
