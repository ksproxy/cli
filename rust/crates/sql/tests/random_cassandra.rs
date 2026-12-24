//! The kind cassandra against the Node version on entries, targets and statements made at random, and on the bytes that
//! cqlsh is given: its arguments, standard input, private files and environment (cassandra/record.mjs, with the stand-in
//! cassandra/stand-in.sh on both sides). KSPROXY_RANDOM_CASSANDRA names a larger file:
//!
//! ```bash
//! node cassandra/record.mjs seed-2 200000 5000 | gzip -9n > /tmp/cassandra.jsonl.gz
//! KSPROXY_RANDOM_CASSANDRA=/tmp/cassandra.jsonl.gz cargo test --release -p ksp-sql --test random_cassandra
//! ```

use ksp_base::traits::{Kind, Opened, Tunnel};
use ksp_base::{Env, js};
use ksp_sql::cassandra::Cassandra;
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

#[path = "common/client.rs"]
mod client;
#[path = "common/kinds.rs"]
mod kinds;
use client::Client;
use kinds::{env, object, run, texts};

fn lines() -> impl Iterator<Item = Value> {
    let file = std::env::var("KSPROXY_RANDOM_CASSANDRA")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cassandra/random.jsonl.gz").to_owned());
    let open = fs::File::open(file).expect("the file");
    let read = BufReader::new(flate2::read::MultiGzDecoder::new(open));
    read.lines()
        .map(|line| js::parse(&line.expect("a line")).expect("JSON"))
}

#[test]
fn random_calls_answer_as_node() {
    let (mut count, mut allowed, mut edited) = (0, 0, 0);
    for line in lines().filter(|line| line[0] != "run") {
        let function = line[0].as_str().expect("a function");
        let args: Vec<Value> = texts(&line[1])
            .iter()
            .map(|a| js::parse(a).expect("an argument"))
            .collect();
        let got = run(&Cassandra, function, &args);
        // What only shows things to the owner throws in the JavaScript on a target that was edited by hand, such as one
        // with a rule that the reader refuses, which the inventory never makes; as in random_kinds.rs.
        let decides = matches!(function, "decide" | "markedDecide");
        if function != "validate" && line[2].as_str().is_some_and(|a| a.starts_with("{\"e\"")) {
            // Where the JavaScript throws, a decision is a refusal here.
            assert!(!decides || got["r"]["allowed"] == false, "{function}{}", line[1]);
            edited += 1;
            continue;
        }
        // An "allow" that no inventory gives refuses on both sides, in other words (DIFFERENCES.md).
        let listed = args[0]["allow"]
            .as_array()
            .is_some_and(|a| a.iter().all(Value::is_string));
        if decides && !listed && got.to_string().as_str() != line[2].as_str().unwrap_or_default() {
            let want = js::parse(line[2].as_str().expect("an answer")).expect("JSON");
            assert!(
                got["r"]["allowed"] == false && want["r"]["allowed"] != true,
                "{function}{}",
                line[1]
            );
            edited += 1;
            continue;
        }
        assert_eq!(
            got.to_string(),
            line[2].as_str().expect("an answer"),
            "{function}{}",
            line[1]
        );
        count += 1;
        allowed += u32::from(got["r"]["allowed"] == true);
    }
    assert!(
        count >= 1000 && allowed > 50 && edited * 20 < count,
        "{count} calls, {allowed} allowed, {edited} edited"
    );
}

fn certificate(name: &str, part: &str) -> String {
    let cases = js::parse(include_str!("../../base/tests/data/tls-cases.json")).expect("JSON");
    cases["certificates"][name][part].as_str().expect("a PEM").to_owned()
}

/// A TLS server with the certificate of 127.0.0.1 that takes the handshake and closes.
async fn server() -> u16 {
    let chain = vec![CertificateDer::from_pem_slice(certificate("address", "pem").as_bytes()).expect("a certificate")];
    let key = PrivateKeyDer::from_pem_slice(certificate("address", "key").as_bytes()).expect("a key");
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("a config");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move { acceptor.accept(socket).await.map(drop) });
        }
    });
    port
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let number = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            let letter = LETTERS[(number >> (18 - 6 * i) & 63) as usize];
            out.push(if i <= chunk.len() { char::from(letter) } else { '=' });
        }
    }
    out
}

/// What the client got in each run of one case, as record.mjs writes it.
fn runs_of(dir: &str, relayed: bool) -> Vec<Value> {
    let mut runs = Vec::new();
    for n in 1.. {
        let folder = format!("{dir}/run-{n}");
        if !std::path::Path::new(&folder).exists() {
            break;
        }
        let read = |name: &str| fs::read(format!("{folder}/{name}")).unwrap_or_default();
        let text = |name: &str| String::from_utf8_lossy(&read(name)).into_owned();
        let nul_ended = |name: &str| -> Vec<String> { text(name).split_terminator('\0').map(str::to_owned).collect() };
        let mut argv = nul_ended("argv");
        if relayed
            && argv.first().is_some_and(|a| a != "--help")
            && let Some(last) = argv.last_mut()
        {
            "RELAY".clone_into(last);
        }
        let home_is_cwd = std::path::Path::new(&format!("{folder}/home-is-cwd")).exists();
        let mut variables: Vec<String> = nul_ended("env")
            .into_iter()
            .filter(|line| {
                let name = line.split('=').next().unwrap_or_default();
                !line.is_empty() && !["PWD", "SHLVL", "OLDPWD", "_"].contains(&name)
            })
            .map(|line| {
                if line.starts_with("HOME=") && home_is_cwd {
                    "HOME=CWD".to_owned()
                } else {
                    line
                }
            })
            .collect();
        variables.sort();
        let mut modes: Vec<String> = text("modes").lines().map(str::to_owned).collect();
        modes.sort();
        let files: Vec<Value> = modes
            .iter()
            .filter_map(|line| line.split_once(' '))
            .map(|(mode, name)| json!({"name": name, "mode": mode, "text": base64(&read(&format!("file-{name}")))}))
            .collect();
        let cwd = text("cwd");
        runs.push(json!({
            "argv": argv,
            "stdin": base64(&read("stdin")),
            "env": variables,
            "homeIsCwd": home_is_cwd,
            "files": files,
            "removed": !std::path::Path::new(cwd.trim_end_matches('\n')).exists(),
        }));
        fs::remove_dir_all(&folder).expect("removed");
    }
    runs
}

struct At(u16);

impl Tunnel for At {
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        Some(("127.0.0.1".to_owned(), self.0, None))
    }
}

#[tokio::test]
async fn cqlsh_is_given_what_node_gives_it() {
    let mut client = Client::new("cqlsh", "KSPROXY_CQLSH");
    client.put("cqlsh", include_str!("cassandra/stand-in.sh"));
    client.put("root.pem", &certificate("root", "pem"));
    let port = server().await;
    let mut count = 0;
    for line in lines().filter(|line| line[0] == "run") {
        let made = &line[1];
        let how = made["how"].as_str().expect("a way");
        let mut target = object(&made["target"]);
        if target["port"] == "SERVER" {
            target.insert("port".to_owned(), port.into());
        }
        if target["caFile"] == "ROOT" {
            target.insert("caFile".to_owned(), format!("{}/root.pem", client.dir).into());
        }
        let mut environment = env(&made["env"]);
        for (name, value) in [
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("KSPROXY_STATE_DIR", format!("{}/state", client.dir)),
            ("KSPROXY_CQLSH", client.program.clone()),
        ] {
            environment.insert(name.to_owned(), value);
        }
        client.env = environment;
        let secrets = Env::from([("DB_PASSWORD".to_owned(), js::to_text(&made["password"]))]);
        let time = Duration::from_millis(made["timeoutMs"].as_u64().expect("a time"));
        let tunnel = made["tunnel"].as_u64().map(|p| u16::try_from(p).expect("a port"));
        let tunnel = tunnel.or_else(|| (made["tunnel"] == "SERVER").then_some(port));
        let tunnel = tunnel.map(|port| Arc::new(At(port)) as Arc<dyn Tunnel>);
        client.said.lock().expect("the lines").clear();
        let result = match how {
            "perform" => {
                target.insert("program".to_owned(), client.program.clone().into());
                let opened = Opened {
                    target: target.clone(),
                    tunnel,
                    ..Opened::default()
                };
                let input = made["statement"].clone();
                let decided = Cassandra.decide(&target, &json!("select 1"), &Env::new());
                let mut ctx = client.call_ctx(&secrets, &input, &opened);
                ctx.time_limit = time;
                ctx.max_bytes = 65536;
                let done = Cassandra.perform(&target, &decided, ctx).await.expect("a run");
                json!({"exitCode": done.exit_code, "stdout": done.stdout, "stderr": done.stderr})
            }
            "open" => {
                let mut ctx = client.open_ctx(&secrets);
                ctx.tunnel = tunnel;
                let opened = Cassandra.open(&target, ctx).await;
                let said = client.said.lock().expect("the lines").clone();
                let error = opened.as_ref().err().map(|e| e.error.clone());
                json!({"ok": opened.is_ok(), "error": error, "said": said})
            }
            _ => {
                let opened = Opened {
                    target: target.clone(),
                    tunnel,
                    ..Opened::default()
                };
                let mut ctx = client.check_ctx(&secrets, &opened);
                ctx.time_limit = time;
                let checked = Cassandra.doctor(ctx).await;
                json!({"ok": checked.ok, "detail": checked.detail, "wayOut": checked.way_out})
            }
        };
        let got = json!({"result": result, "runs": runs_of(&client.dir, target["tls"] != "off")});
        let got = got.to_string().replace(&client.dir, "DIR");
        assert_eq!(got, line[2].to_string(), "{made}");
        assert_eq!(client.work_folders(), 0);
        count += 1;
    }
    assert!(count >= 200, "{count} runs");
}
