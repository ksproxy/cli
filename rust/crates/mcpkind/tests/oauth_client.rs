//! The cases of test/oauth-client.test.js: the client id, from vault/clients.json or by one registration, against the
//! stand-in of an authorization server on loopback.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

mod common {
    pub mod auth;
    pub mod http;
}

use common::auth::AuthServer;
use common::http::{Loopback, Server, Step, reply};
use ksp_base::{Env, js};
use ksp_mcpkind::oauth_client::{CLIENTS_FILE, ClientOptions, ClientRequest, MAX_CLIENTS, client_id_for};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const NO_REGISTRATION: &str = "the authorization server offers no registration";
const UNUSABLE: &str = "a server of the login gave an answer that cannot be used";
const UNREACHED: &str = "a server of the login could not be reached";
const CALLBACK: &str = "http://127.0.0.1:40001/callback";

/// A state folder of its own, removed when it is dropped.
struct State {
    folder: String,
    env: Env,
    file: String,
}

impl State {
    fn new() -> State {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("ksp-login-{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::SeqCst));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).expect("a folder");
        let folder = std::fs::canonicalize(path)
            .expect("its path")
            .to_string_lossy()
            .into_owned();
        let env = Env::from([("KSPROXY_STATE_DIR".to_owned(), folder.clone())]);
        let file = format!("{folder}/vault/{CLIENTS_FILE}");
        State { folder, env, file }
    }

    fn write(&self, text: &str) {
        std::fs::create_dir_all(format!("{}/vault", self.folder)).unwrap();
        std::fs::write(&self.file, text).unwrap();
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.file).unwrap()
    }

    fn stored(&self) -> Value {
        js::parse(&self.text()).unwrap()
    }

    fn ids(&self) -> Vec<String> {
        let clients = self.stored()["clients"].clone();
        let ids = clients.as_array().unwrap().iter();
        ids.map(|c| c["clientId"].as_str().unwrap().to_owned()).collect()
    }
}

impl Drop for State {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
        std::fs::remove_file(&self.folder).ok();
    }
}

/// One request of a client id.
#[derive(Clone)]
struct Ask {
    issuer: String,
    redirect: String,
    registration: Option<String>,
}

impl Ask {
    fn at(base: &str, redirect: &str) -> Ask {
        Ask {
            issuer: base.to_owned(),
            redirect: redirect.to_owned(),
            registration: Some(format!("{base}/register")),
        }
    }
}

fn input(auth: &AuthServer) -> Ask {
    Ask {
        issuer: auth.issuer.clone(),
        ..Ask::at(&auth.base, CALLBACK)
    }
}

fn port(auth: &AuthServer, port: u32) -> Ask {
    Ask {
        redirect: format!("http://127.0.0.1:{port}/callback"),
        ..input(auth)
    }
}

async fn ask_hiding(state: &State, ask: &Ask, hidden: &[String]) -> Result<String, String> {
    let fetch = Loopback::default();
    let request = ClientRequest {
        issuer: &ask.issuer,
        redirect_uri: &ask.redirect,
        registration: ask.registration.as_deref(),
    };
    let options = ClientOptions {
        env: &state.env,
        fetch: &fetch,
        stop: None,
        hidden,
    };
    client_id_for(&request, &options).await.map_err(|error| error.error)
}

async fn ask(state: &State, ask: &Ask) -> Result<String, String> {
    ask_hiding(state, ask, &[]).await
}

fn registrations(auth: &AuthServer) -> usize {
    auth.paths().iter().filter(|path| *path == "/register").count()
}

fn mode(path: &str) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn the_first_call_registers_once_and_remembers_the_client_id() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    let id = ask(&state, &input(&auth)).await.unwrap();
    let got = auth.server.got();
    assert_eq!(registrations(&auth), 1);
    assert_eq!(got[0].method, "POST");
    assert_eq!(
        js::parse(&got[0].body).unwrap(),
        json!({
            "client_name": "ksproxy",
            "redirect_uris": [CALLBACK],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        })
    );
    let expected =
        json!({ "version": 1, "clients": [{ "issuer": auth.issuer, "redirectUri": CALLBACK, "clientId": id }] });
    assert_eq!(state.text(), format!("{}\n", js::stringify_pretty(&expected)));
    assert_eq!(mode(&state.file), 0o600);
    assert_eq!(mode(&format!("{}/vault", state.folder)), 0o700);
    assert_eq!(mode(&state.folder), 0o700);
}

#[tokio::test]
async fn the_state_folder_gets_mode_0700_whatever_it_was() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    std::fs::set_permissions(&state.folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    ask(&state, &input(&auth)).await.unwrap();
    assert_eq!(mode(&state.folder), 0o700);
    assert_eq!(mode(&format!("{}/vault", state.folder)), 0o700);
}

#[tokio::test]
async fn registrations_at_the_same_time_do_not_overwrite_each_other() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    let asks = [port(&auth, 40011), port(&auth, 40012), port(&auth, 40013)];
    let (a, b, c) = tokio::join!(ask(&state, &asks[0]), ask(&state, &asks[1]), ask(&state, &asks[2]));
    let mut ids = state.ids();
    ids.sort();
    let mut given = [a.unwrap(), b.unwrap(), c.unwrap()];
    given.sort();
    assert_eq!(ids, given);
}

#[tokio::test]
async fn two_logins_for_the_same_pair_at_once_leave_the_pair_once() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    let one = input(&auth);
    let (a, b) = tokio::join!(ask(&state, &one), ask(&state, &one));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(registrations(&auth), 2);
    assert_ne!(a, b);
    let ids = state.ids();
    assert_eq!(ids.len(), 1);
    assert!(ids[0] == a || ids[0] == b);
    assert_eq!(ask(&state, &one).await.unwrap(), ids[0]);
}

#[tokio::test]
async fn an_entry_that_is_not_well_formed_is_not_written() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    let before = ask(&state, &input(&auth)).await.unwrap();
    let text = state.text();
    let odd = Ask {
        issuer: "not a url".to_owned(),
        ..port(&auth, 40002)
    };
    assert!(!ask(&state, &odd).await.unwrap().is_empty());
    assert_eq!(state.text(), text);
    assert_eq!(ask(&state, &input(&auth)).await.unwrap(), before);
}

#[tokio::test]
async fn a_second_call_registers_nothing_another_port_or_issuer_does() {
    let auth = AuthServer::new(json!({})).await;
    let other = AuthServer::new(json!({ "clientPrefix": "other" })).await;
    let state = State::new();
    let a = ask(&state, &input(&auth)).await.unwrap();
    assert_eq!(ask(&state, &input(&auth)).await.unwrap(), a);
    assert_eq!(registrations(&auth), 1);
    let b = ask(&state, &port(&auth, 40002)).await.unwrap();
    let c = ask(&state, &input(&other)).await.unwrap();
    assert!(a != b && b != c && a != c);
    assert_eq!(registrations(&auth) + registrations(&other), 3);
    assert_eq!(state.ids().len(), 3);
}

#[tokio::test]
async fn a_client_secret_is_never_kept_returned_or_sent() {
    let auth = AuthServer::new(json!({ "clientSecret": true })).await;
    let state = State::new();
    let id = ask(&state, &input(&auth)).await.unwrap();
    let secret = auth
        .given()
        .into_iter()
        .find(|v| v.starts_with("cs-"))
        .expect("a secret");
    assert!(!id.contains(&secret) && !state.text().contains(&secret));
    ask(&state, &port(&auth, 40002)).await.unwrap();
    let sent = auth.server.got();
    assert!(
        sent.iter()
            .all(|got| !got.body.contains(&secret) && !got.path.contains(&secret))
    );
}

#[tokio::test]
async fn no_registration_address_or_a_refusal_gives_the_fixed_texts() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    let none = Ask {
        registration: None,
        ..input(&auth)
    };
    assert_eq!(ask(&state, &none).await, Err(NO_REGISTRATION.to_owned()));
    assert!(!std::path::Path::new(&state.file).exists());
    for (status, text) in [
        (400, "the registration was refused (HTTP 400)"),
        (503, "the registration was refused (HTTP 503)"),
    ] {
        auth.set("registerStatus", status.into());
        assert_eq!(ask(&state, &input(&auth)).await, Err(text.to_owned()));
    }
    assert!(!std::path::Path::new(&state.file).exists());
}

/// A server whose /register answers 201 with this body.
async fn answering(body: String) -> Server {
    Server::new(move |_, steps| {
        for step in reply(201, &[("content-type", "application/json")], &body) {
            steps.send(step).ok();
        }
    })
    .await
}

#[tokio::test]
async fn an_answer_without_a_usable_client_id_is_refused_and_nothing_is_remembered() {
    let state = State::new();
    let long = "a".repeat(1025);
    let mut bodies: Vec<String> = [
        json!(7),
        json!(""),
        json!(long),
        json!("two words\n"),
        json!("café"),
        Value::Null,
    ]
    .into_iter()
    .map(|id| js::stringify(&json!({ "client_id": id })))
    .collect();
    bodies.extend(["{}", "x", "[1]", "null"].map(str::to_owned));
    for body in bodies {
        let server = answering(body.clone()).await;
        assert_eq!(
            ask(&state, &Ask::at(&server.base, CALLBACK)).await,
            Err(UNUSABLE.to_owned()),
            "{body}"
        );
    }
    assert!(!std::path::Path::new(&state.file).exists());
    // The longest that is taken.
    let server = answering(js::stringify(&json!({ "client_id": "a".repeat(1024) }))).await;
    assert!(ask(&state, &Ask::at(&server.base, CALLBACK)).await.is_ok());
}

#[tokio::test]
async fn a_registration_address_out_of_reach_gives_the_error_of_the_request() {
    let state = State::new();
    assert_eq!(
        ask(&state, &Ask::at("http://127.0.0.1:9", CALLBACK)).await,
        Err(UNREACHED.to_owned())
    );
}

#[tokio::test]
async fn the_stop_reaches_the_request() {
    let server = Server::new(|_, steps| drop(steps.send(Step::Hold))).await;
    let state = State::new();
    let (stopper, stop) = tokio::sync::watch::channel(false);
    let fetch = Loopback::default();
    let registration = format!("{}/register", server.base);
    let request = ClientRequest {
        issuer: &server.base,
        redirect_uri: CALLBACK,
        registration: Some(&registration),
    };
    let options = ClientOptions {
        env: &state.env,
        fetch: &fetch,
        stop: Some(stop),
        hidden: &[],
    };
    let started = std::time::Instant::now();
    let (got, ()) = tokio::join!(client_id_for(&request, &options), async {
        while server.got().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        stopper.send_replace(true);
    });
    assert_eq!(got.err().map(|e| e.error).as_deref(), Some(UNREACHED));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the stop ended it, not the time limit"
    );
}

#[tokio::test]
async fn a_file_that_cannot_be_used_counts_as_empty_and_is_written_again_whole() {
    let auth = AuthServer::new(json!({})).await;
    let good = json!({ "issuer": auth.issuer, "redirectUri": "http://127.0.0.1:40009/callback", "clientId": "old" });
    let with = |key: &str, value: Value| {
        let mut entry = good.clone();
        entry[key] = value;
        entry
    };
    let file = |clients: Value| js::stringify(&json!({ "version": 1, "clients": clients }));
    let cases = [
        "not json".to_owned(),
        js::stringify(&json!({ "version": 2, "clients": [good] })),
        js::stringify(&json!({ "version": "1", "clients": [good] })),
        js::stringify(&json!({ "clients": [good] })),
        file(json!("x")),
        js::stringify(&json!([good])),
        "null".to_owned(),
        "7".to_owned(),
        file(json!([good, with("clientId", json!(5))])),
        file(json!([with("clientId", json!(""))])),
        file(json!([with("clientId", json!("a\nb"))])),
        file(json!([with("issuer", json!("ftp://x"))])),
        file(json!([with("issuer", json!(5))])),
        file(json!([with("redirectUri", json!("a b"))])),
        file(json!([Value::Null])),
        file(json!([["a", "b", "c"]])),
        file(json!([with("extra", json!(1))])),
        file(json!([{ "issuer": auth.issuer, "clientId": "old" }])),
        file(json!(vec![good.clone(); MAX_CLIENTS + 1])),
        format!("\u{feff}{}", file(json!([good]))),
    ];
    for text in cases {
        let state = State::new();
        state.write(&text);
        let id = ask(&state, &port(&auth, 40009)).await.unwrap();
        assert_ne!(id, "old", "{text}");
        assert_eq!(state.ids(), [id], "{text}");
    }
    // 1.0 is the number 1, as Node reads it.
    let state = State::new();
    state.write(&file(json!([good])).replace("\"version\":1", "\"version\":1.0"));
    assert_eq!(ask(&state, &port(&auth, 40009)).await.unwrap(), "old");
}

#[tokio::test]
async fn a_file_that_cannot_be_read_counts_as_empty() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    std::fs::create_dir_all(&state.file).unwrap();
    assert!(ask(&state, &input(&auth)).await.is_ok());
    assert_eq!(registrations(&auth), 1);
}

#[tokio::test]
async fn an_entry_of_the_file_is_found_and_a_write_that_fails_still_gives_the_id() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    state.write(&js::stringify(
        &json!({ "version": 1, "clients": [{ "issuer": auth.issuer, "redirectUri": CALLBACK, "clientId": "kept-1" }] }),
    ));
    assert_eq!(ask(&state, &input(&auth)).await.unwrap(), "kept-1");
    assert_eq!(registrations(&auth), 0);
    let blocked = State::new();
    std::fs::remove_dir_all(&blocked.folder).unwrap();
    std::fs::write(&blocked.folder, "x").unwrap();
    assert!(ask(&blocked, &input(&auth)).await.is_ok());
}

#[tokio::test]
async fn after_101_registrations_the_file_holds_the_newest_100() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    let mut ids = Vec::new();
    for n in 0..=MAX_CLIENTS as u32 {
        ids.push(ask(&state, &port(&auth, 41000 + n)).await.unwrap());
    }
    assert_eq!(ids.len(), 101);
    assert_eq!(state.ids(), ids[1..]);
    assert_eq!((CLIENTS_FILE, MAX_CLIENTS), ("clients.json", 100));
}

#[tokio::test]
async fn a_client_id_that_holds_a_hidden_text_is_not_used() {
    let state = State::new();
    let server = answering(js::stringify(&json!({ "client_id": "client-tnt-MARKER-1" }))).await;
    let one = Ask::at(&server.base, CALLBACK);
    let hidden = ["tnt-MARKER".to_owned()];
    assert_eq!(ask_hiding(&state, &one, &hidden).await, Err(UNUSABLE.to_owned()));
    assert!(!std::path::Path::new(&state.file).exists());
    assert_eq!(ask(&state, &one).await.unwrap(), "client-tnt-MARKER-1");
    assert_eq!(ask_hiding(&state, &one, &hidden).await, Err(UNUSABLE.to_owned()));
    assert_eq!(
        ask_hiding(&state, &one, &["other".to_owned()]).await.unwrap(),
        "client-tnt-MARKER-1"
    );
}

#[tokio::test]
async fn a_registration_answered_with_a_status_of_300_to_399_is_not_taken() {
    let auth = AuthServer::new(json!({})).await;
    let state = State::new();
    for status in [300, 302, 399] {
        auth.set("registerStatus", status.into());
        let error = ask(&state, &input(&auth)).await.expect_err("refused");
        assert!(error.contains("redirect"), "{status}: {error}");
    }
    assert!(!std::path::Path::new(&state.file).exists());
}
