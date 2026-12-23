//! What the two files of the https tests share: a TLS server of the test itself with the certificates that the tests of
//! `ksp-base` made (crates/base/tests/data/make-tls-cases.mjs; the names are under example.com, the keys of no use
//! elsewhere), and every way a kind of this part connects.

#![allow(dead_code)]

use crate::common::{Tunneled, object, opened};
use ksp_base::traits::{CallCtx, CheckCtx, Checkup, Kind, Opened, Performed};
use ksp_base::{Env, js};
use ksp_http::elasticsearch::ELASTICSEARCH;
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;

pub const SECRET: &str = "pw-MARKER-91c4";
const LONG: Duration = Duration::from_secs(20);

pub fn pem(name: &str, part: &str) -> String {
    let all = js::parse(include_str!("../../../base/tests/data/tls-cases.json")).expect("JSON");
    let text = all["certificates"][name][part].as_str().expect("a certificate");
    text.to_owned()
}

/// A server that shows the certificate `name` and answers each request with what the kinds expect.
pub struct Server {
    pub port: u16,
    /// The head of each request that came through the handshake.
    pub requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn taken(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.lock().expect("the list"))
    }
}

fn body_for(request: &str) -> &'static str {
    let path = request.split(' ').nth(1).unwrap_or_default();
    if path.ends_with("/_cluster/health") {
        r#"{"status":"green"}"#
    } else if path.ends_with("/whoami") {
        r#"{"name":"monitoring"}"#
    } else {
        "{}"
    }
}

pub async fn serve(name: &str) -> Server {
    let certificate = CertificateDer::from_pem_slice(pem(name, "pem").as_bytes()).expect("a certificate");
    let key = PrivateKeyDer::from_pem_slice(pem(name, "key").as_bytes()).expect("a key");
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the versions")
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .expect("a server");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (acceptor, seen) = (acceptor.clone(), seen.clone());
            tokio::spawn(async move {
                let Ok(mut stream) = acceptor.accept(socket).await else {
                    return;
                };
                let mut got = Vec::new();
                let mut byte = [0];
                while !got.ends_with(b"\r\n\r\n") && stream.read(&mut byte).await.unwrap_or(0) == 1 {
                    got.push(byte[0]);
                }
                if got.is_empty() {
                    return;
                }
                let request = String::from_utf8_lossy(&got).into_owned();
                let body = body_for(&request);
                seen.lock().expect("the list").push(request);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Server { port, requests }
}

/// One kind with what its calls need.
pub struct Way {
    pub kind: &'static dyn Kind,
    pub name: &'static str,
    auth: &'static str,
    secrets: &'static [(&'static str, &'static str)],
    pub path: &'static str,
    /// The detail of a good doctor check.
    pub good: &'static str,
}

const BASIC: &str = r#"{"basicUserEnv":"U","basicPasswordEnv":"P"}"#;
const BASIC_SECRETS: &[(&str, &str)] = &[("U", "ann"), ("P", SECRET)];

pub static WAYS: [Way; 3] = [
    Way {
        kind: &Http,
        name: "http",
        auth: r#"{"bearerEnv":"T"}"#,
        secrets: &[("T", SECRET)],
        path: "/x",
        good: "host answers",
    },
    Way {
        kind: &ELASTICSEARCH,
        name: "elasticsearch",
        auth: BASIC,
        secrets: BASIC_SECRETS,
        path: "/_cat/indices",
        good: "cluster green",
    },
    Way {
        kind: &RABBITMQ,
        name: "rabbitmq",
        auth: BASIC,
        secrets: BASIC_SECRETS,
        path: "/api/queues/%2F",
        good: "the user is known",
    },
];

impl Way {
    /// The opened target at `base`, through a tunnel to `port` when `tunnel` is set.
    pub fn opened(&self, base: &str, tunnel: Option<u16>) -> Opened {
        let text = format!(
            r#"{{"kind":"{}","name":"s","allow":"any","baseUrl":"{base}","auth":{}}}"#,
            self.name, self.auth
        );
        let mut held = opened(object(&js::parse(&text).expect("JSON")));
        if let Some(port) = tunnel {
            held.tunnel = Some(Arc::new(Tunneled::to(port)));
        }
        held
    }

    fn secrets(&self) -> Env {
        self.secrets
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    pub async fn call(&self, held: &Opened) -> Performed {
        let text = format!(r#"{{"method":"GET","path":"{}"}}"#, self.path);
        let input = js::parse(&text).expect("JSON");
        let (env, secrets) = (Env::default(), self.secrets());
        let decided = self.kind.decide(&held.target, &input, &env);
        let (_send, stop) = watch::channel(false);
        let ctx = CallCtx {
            env: &env,
            secrets: &secrets,
            time_limit: LONG,
            max_bytes: 10_000,
            stop,
            input: &input,
            opened: held,
        };
        self.kind
            .perform(&held.target, &decided, ctx)
            .await
            .expect("an end of the call")
    }

    pub async fn check(&self, held: &Opened) -> Checkup {
        let (env, secrets) = (Env::default(), self.secrets());
        let (_send, stop) = watch::channel(false);
        let ctx = CheckCtx {
            env: &env,
            secrets: &secrets,
            time_limit: LONG,
            stop,
            opened: held,
            extra_ca_bundle: None,
        };
        self.kind.doctor(ctx).await
    }
}
