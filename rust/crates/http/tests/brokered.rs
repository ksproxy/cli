//! The brokered calls of test/hidden-forms.test.js (the http kinds) and test/secret-wiring.test.js, through ksp-agent:
//! the forms of a secret that a kind sends are hidden before any cut, so that a piece of one is never shown.

mod brokered_common;
use brokered_common::{State, answer};

use ksp_base::traits::{Kind, RecordCtx, Stop, ValidateCtx};
use ksp_base::{Env, Object, js};
use ksp_http::elasticsearch::ELASTICSEARCH;
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const VISIBLE: usize = 262_144;
const AT_LIMIT: &str = "\n[stdout cut at 256 KiB: the rest was left out]\n";
const END_LEFT_OUT: &str = "\n[stdout cut: the stream did not end on its own, so its end was left out]\n";
const STEP: usize = 4;
/// How many bytes of a form come before the visible limit.
const INTO: [usize; 5] = [1, 5, 10, 20, 30];

/// What a server read: the path of each request.
type Seen = Arc<Mutex<Vec<String>>>;

/// A web server of the test: `reply` gives the body of each request from its path and its headers.
async fn server(reply: impl Fn(&str, &[(String, String)]) -> String + Send + Sync + 'static) -> (u16, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let seen = Seen::default();
    let (kept, reply) = (seen.clone(), Arc::new(reply));
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (kept, reply) = (kept.clone(), reply.clone());
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut piece = [0; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut piece).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => got.extend_from_slice(&piece[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&got);
                let mut lines = request.split("\r\n");
                let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or_default();
                let headers: Vec<(String, String)> = lines
                    .take_while(|line| !line.is_empty())
                    .filter_map(|line| line.split_once(": "))
                    .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
                    .collect();
                kept.lock().expect("the paths").push(path.to_owned());
                let body = reply(path, &headers);
                let kind = if body.starts_with('{') {
                    "application/json"
                } else {
                    "text/plain"
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (port, seen)
}

fn secrets(pairs: &[(&str, &str)]) -> Env {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

fn kind_of(key: &str) -> Arc<dyn Kind> {
    match key {
        "http" => Arc::new(Http),
        "elasticsearch" => Arc::new(ELASTICSEARCH),
        _ => Arc::new(RABBITMQ),
    }
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(SET[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// No piece of the form of four characters or more is shown, the whole form included.
fn assert_no_piece(text: &str, form: &str, what: &str) {
    assert!(
        !text.contains(&form[..4]),
        "{what}: the first characters of the form are shown"
    );
}

fn stdout_of(text: &str) -> &str {
    let from = text.find("--- stdout ---\n").expect("a stdout") + 15;
    let end = text[from..]
        .find("\n--- stderr ---")
        .map_or(text.len(), |end| from + end);
    &text[from..end]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_base64_credential_that_a_limit_cuts_is_never_shown_in_part() {
    const USER: &str = "forms-user-UNMISTAKABLE";
    const PASSWORD: &str = "forms-pass-UNMISTAKABLE-41c9";
    let basic = base64(format!("{USER}:{PASSWORD}").as_bytes());
    let head = "HTTP 200\ncontent-type: text/plain\n\n";
    let (port, _) = server(|path, headers| {
        let lead = path.split("lead=").nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
        let sent = headers.iter().find(|(name, _)| name == "authorization");
        let line = format!("{}\n", sent.map(|(_, v)| v.as_str()).unwrap_or_default());
        let times = if path.starts_with("/once") {
            1
        } else {
            (4 * VISIBLE).div_ceil(line.len())
        };
        format!("{}{}", "x".repeat(lead), line.repeat(times))
    })
    .await;
    let target = json!({
        "kind": "http", "name": "echo", "description": "", "allow": ["GET /many", "GET /once"],
        "baseUrl": format!("http://127.0.0.1:{port}/"),
        "auth": { "basicUserEnv": "FORMS_USER", "basicPasswordEnv": "FORMS_PASSWORD" }, "state": "up",
    });
    let secrets = secrets(&[("FORMS_USER", USER), ("FORMS_PASSWORD", PASSWORD)]);
    let state = State::new("basic");
    let call = async |path: &str, lead: usize| {
        let input = json!({ "method": "GET", "path": path, "query": { "lead": lead } });
        answer(kind_of("http"), &target, &secrets, &input, &state).await
    };

    // Past the read limit: hidden, the stream is shorter than the visible limit, so it shows whole lines only.
    let unit = format!("Basic {basic}\n").len();
    for lead in (0..unit).step_by(STEP) {
        let text = call("/many", lead).await;
        assert_no_piece(&text, &basic, &format!("lead {lead}"));
        assert!(
            text.contains(END_LEFT_OUT),
            "lead {lead}: {text:.300} AUDIT {}",
            state.audit()
        );
        let shown = stdout_of(&text);
        let rest = shown
            .strip_prefix(&format!("{head}{}", "x".repeat(lead)))
            .expect("the start");
        assert!(rest.split('\n').all(|line| line == "Basic [hidden]"), "lead {lead}");
    }

    // Across the visible limit: hidden whole before the cut.
    for into in INTO {
        let text = call("/once", VISIBLE - head.len() - "Basic ".len() - into).await;
        assert_no_piece(&text, &basic, &format!("{into} bytes in"));
        let end = if into < 9 { &"[hidden]"[..into] } else { "[hidden]" };
        assert!(text.ends_with(&format!("xBasic {end}")), "{into} bytes in");
        assert_eq!(text.contains(AT_LIMIT), into < 9, "{into} bytes in");
        assert_eq!(text.contains("[stdout cut"), into < 9, "{into} bytes in");
    }
    assert_no_piece(&state.audit(), &basic, "the audit log");
}

/// What the case is, the kind, its auth and the secrets.
type Case<'a> = (&'a str, &'a str, Value, &'a [(&'a str, &'a str)]);

const CORE: &str = "edge-\"T0K\"-UNMISTAKABLE";

/// The server of the edge spaces: `/api/echo` gives each header, then all as JSON, then the decoded basic credential;
/// `/api/trimmed` gives its user and password without the spaces at their ends.
async fn echo() -> u16 {
    let (port, _) = server(|path, headers| {
        let basic = headers
            .iter()
            .find(|(name, _)| name == "authorization")
            .and_then(|(_, v)| v.strip_prefix("Basic "))
            .map(decoded)
            .unwrap_or_default();
        if path == "/api/trimmed" {
            let (user, password) = basic.split_once(':').unwrap_or_default();
            let parts = json!({ "user": js::trim(user), "password": js::trim(password) });
            return format!(
                "{}\n{}\n{}\n",
                js::trim(user),
                js::trim(password),
                js::stringify(&parts)
            );
        }
        let lines: String = headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\n"))
            .collect();
        let all: Object = headers.iter().map(|(n, v)| (n.clone(), v.clone().into())).collect();
        format!("{lines}{}\n{basic}\n", js::stringify(&Value::Object(all)))
    })
    .await;
    port
}

fn decoded(text: &str) -> String {
    const SET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut have, mut out) = (0_u32, 0, Vec::new());
    for c in text.chars().filter_map(|c| SET.find(c)) {
        bits = (bits << 6) | u32::try_from(c).expect("six bits");
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn edge_target(port: u16, key: &str, auth: Value) -> Value {
    json!({
        "kind": key, "name": "echo", "description": "", "allow": ["GET /api/echo", "GET /api/trimmed"],
        "baseUrl": format!("http://127.0.0.1:{port}/"), "auth": auth, "state": "up",
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_credential_with_spaces_at_its_ends_is_hidden_in_the_form_the_server_shows_back() {
    let port = echo().await;
    let given = format!("  {CORE} ");
    let password = format!(" pw-{CORE} ");
    let basic = json!({ "basicUserEnv": "EDGE_U", "basicPasswordEnv": "EDGE_P" });
    let both = [("EDGE_U", "ops"), ("EDGE_P", password.as_str())];
    let cases: [Case<'_>; 6] = [
        (
            "http bearer",
            "http",
            json!({ "bearerEnv": "EDGE_T" }),
            &[("EDGE_T", &given)],
        ),
        (
            "http header",
            "http",
            json!({ "headerName": "X-Shop-Key", "headerEnv": "EDGE_H" }),
            &[("EDGE_H", &given)],
        ),
        ("http basic", "http", basic.clone(), &both),
        (
            "elasticsearch API key",
            "elasticsearch",
            json!({ "apiKeyEnv": "EDGE_K" }),
            &[("EDGE_K", &given)],
        ),
        ("elasticsearch basic", "elasticsearch", basic.clone(), &both),
        ("rabbitmq basic", "rabbitmq", basic.clone(), &both),
    ];
    let state = State::new("edges");
    for (what, key, auth, held) in cases {
        let input = json!({ "method": "GET", "path": "/api/echo" });
        let text = answer(
            kind_of(key),
            &edge_target(port, key, auth),
            &secrets(held),
            &input,
            &state,
        )
        .await;
        assert!(
            text.starts_with("exit code: 0\n--- stdout ---\nHTTP 200\n"),
            "{what}: {text}"
        );
        assert!(text.contains("[hidden]"), "{what}: {text}");
        assert!(!text.contains("UNMISTAKABLE"), "{what}: {text}");
    }
    assert!(!state.audit().contains("UNMISTAKABLE"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_basic_user_and_password_with_spaces_are_hidden_when_a_server_trims_them() {
    let port = echo().await;
    let (user, password) = (format!(" u-{CORE}  "), format!(" pw-{CORE} "));
    let state = State::new("trimmed");
    for key in ["http", "elasticsearch", "rabbitmq"] {
        let target = edge_target(
            port,
            key,
            json!({ "basicUserEnv": "EDGE_U", "basicPasswordEnv": "EDGE_P" }),
        );
        let held = secrets(&[("EDGE_U", &user), ("EDGE_P", &password)]);
        let input = json!({ "method": "GET", "path": "/api/trimmed" });
        let text = answer(kind_of(key), &target, &held, &input, &state).await;
        assert!(
            text.starts_with("exit code: 0\n--- stdout ---\nHTTP 200\n"),
            "{key}: {text}"
        );
        let hidden = "[hidden]\n[hidden]\n{\"user\":\"[hidden]\",\"password\":\"[hidden]\"}";
        assert!(text.contains(hidden), "{key}: {text}");
        assert!(!text.contains("UNMISTAKABLE"), "{key}: {text}");
    }
    assert!(!state.audit().contains("UNMISTAKABLE"));
}

const PIECE: &str = "ghp_MARKERpiece1234";

/// As `answer`, with a record that differs from the entry as it was opened.
async fn call_with_record(kind: Arc<dyn Kind>, record: Object, entry: Object, input: &Value, state: &State) -> String {
    let target = Value::Object(record);
    brokered_common::answer_opened(kind, &target, entry, &Env::new(), input, state).await
}

fn validated(key: &str, entry: Value) -> Result<Object, String> {
    let entry = entry.as_object().expect("an entry").clone();
    let (reviewers, mut ports) = (Object::new(), BTreeSet::new());
    let mut ctx = ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut ports,
    };
    let name = entry["name"].as_str().expect("a name");
    let place = format!("{key} \"{name}\"");
    kind_of(key).validate(&entry, &place, &mut ctx).map_err(|e| e.0)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_in_the_path_of_an_address_is_hidden_in_what_is_said_sent_as_written_and_hidden_in_answers() {
    let (port, seen) = server(|path, _| {
        if path.ends_with("/_cluster/health") {
            js::stringify(&json!({ "status": "green", "note": path }))
        } else if path.ends_with("/api/whoami") {
            js::stringify(&json!({ "name": "someone", "note": path }))
        } else {
            format!("you asked {path}")
        }
    })
    .await;
    let base = format!("http://127.0.0.1:{port}");
    let state = State::new("path");
    for (key, field, doctor) in [
        ("http", "baseUrl", false),
        ("elasticsearch", "url", true),
        ("rabbitmq", "url", true),
    ] {
        let kind = kind_of(key);
        let mut entry = json!({ "name": "t1", "allow": ["GET /ping"] });
        entry[field] = format!("{base}/svc/{PIECE}/").into();
        let target = validated(key, entry).expect("a target");
        // Nothing is said about the piece: the owner wrote the address.
        assert_eq!(kind.rule_warnings(&target), Some(Vec::new()), "{key}");
        let line = kind.opening_message(&target, None);
        assert!(
            !line.contains(PIECE) && line.contains("/svc/[hidden]/"),
            "{key}: {line}"
        );
        let opened = ksp_base::traits::Opened {
            target: target.clone(),
            ..Default::default()
        };
        let record = kind.record(
            &opened,
            &RecordCtx {
                env: &state.env,
                selected: &[],
                secret_files: &[],
                reviewed: false,
            },
        );
        assert_eq!(record["baseUrl"], format!("{base}/svc/[hidden]/"), "{key}");
        assert!(!js::stringify(&Value::Object(record.clone())).contains(PIECE), "{key}");
        assert_eq!(kind.hidden_now(&opened), [PIECE], "{key}");

        // The call reads the address from the opened entry, and the record holds it hidden.
        let input = json!({ "method": "GET", "path": "/ping" });
        let text = call_with_record(kind.clone(), record, target.clone(), &input, &state).await;
        assert_eq!(
            seen.lock().expect("the paths").last().map(String::as_str),
            Some(format!("/svc/{PIECE}/ping").as_str())
        );
        assert!(text.contains("you asked /svc/[hidden]/ping"), "{key}: {text}");
        assert!(!text.contains(PIECE), "{key}");
        if doctor {
            let secrets = Env::new();
            let stop: Stop = tokio::sync::watch::channel(false).0.subscribe();
            let checked = kind
                .doctor(ksp_base::traits::CheckCtx {
                    opened: &opened,
                    env: &state.env,
                    secrets: &secrets,
                    stop,
                    time_limit: std::time::Duration::from_secs(5),
                    extra_ca_bundle: None,
                })
                .await;
            assert!(!checked.detail.contains(PIECE), "{key}: {}", checked.detail);
        }
    }
}

#[test]
fn a_header_name_that_changes_the_request_is_refused_and_one_read_for_another_purpose_warns() {
    let entry = |auth: Value| {
        let mut entry = json!({ "name": "g", "baseUrl": "https://grafana.example.com", "allow": ["GET /x"] });
        if !auth.is_null() {
            entry["auth"] = auth;
        }
        entry
    };
    let with = |name: &str| entry(json!({ "headerName": name, "headerEnv": "K" }));
    for name in [
        "X-HTTP-Method-Override",
        "x-http-method",
        "X-Method-Override",
        "x-original-method",
        "X-Original-URL",
        "x-original-uri",
        "X-Rewrite-URL",
        "x-http-host-override",
        "X-Original-Host",
        "X-Host",
    ] {
        assert_eq!(
            validated("http", with(name)).err().as_deref(),
            Some(
                "http \"g\": auth.headerName: is a name that can make the server use another method, path or host than the rule allowed, so it is refused"
            ),
            "{name}"
        );
    }
    let warned = "auth.headerName: this header name is read by ksproxy, the server or a proxy for another purpose than a login; it may not do what you expect";
    let warnings = |auth: Value| {
        let target = validated("http", entry(auth)).expect("a target");
        Http.rule_warnings(&target).expect("warnings")
    };
    for name in [
        "Keep-Alive",
        "TE",
        "Upgrade",
        "Expect",
        "Proxy-Foo",
        "Accept-Encoding",
        "Content-Encoding",
        "Range",
        "Cookie2",
        "Set-Cookie",
        "Origin",
        "Referer",
        "Forwarded",
        "Via",
        "X-Real-IP",
        "X-Forwarded-For",
        "Sec-Fetch-Mode",
    ] {
        assert_eq!(
            warnings(json!({ "headerName": name, "headerEnv": "K" })),
            [warned],
            "{name}"
        );
    }
    assert!(warnings(json!({ "headerName": "X-Api-Key", "headerEnv": "K" })).is_empty());
    assert!(warnings(json!({ "bearerEnv": "K" })).is_empty());
    assert!(warnings(Value::Null).is_empty());
}
