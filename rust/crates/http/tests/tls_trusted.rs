//! https with the root of the test added as an extra CA, as `start` and `doctor` add one: every way a kind connects,
//! directly, through a tunnel and through the proxy of the environment. A certificate for another name stays refused.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

mod common;
mod tls;

use ksp_base::exec;
use ksp_base::trust::{CaFile, apply_extra_cas};
use ksp_base::{Env, js};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;
use tls::{SECRET, WAYS, pem, serve};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The root of the test, added once to the CAs of this process from a file of the test.
fn trust() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let file = std::env::temp_dir().join(format!("ksp-http-root-{}.pem", tmp_names::tag()));
        std::fs::write(&file, pem("root", "pem")).expect("the file");
        let path = file.to_str().expect("a path").to_owned();
        let files = [CaFile {
            written: "root.pem".into(),
            path,
        }];
        apply_extra_cas(&files, &Env::default(), &|_| {}).expect("the extra CA");
        std::fs::remove_file(&file).expect("the file goes");
    });
}

#[tokio::test]
async fn every_kind_trusts_the_server_directly_and_through_a_tunnel() {
    trust();
    let (direct, routed) = (serve("address").await, serve("direct").await);
    for way in &WAYS {
        let near = way.opened(&format!("https://127.0.0.1:{}/api/", direct.port), None);
        let far = way.opened("https://web1.example.com/api/", Some(routed.port));
        for (held, server) in [(&near, &direct), (&far, &routed)] {
            let done = way.call(held).await;
            assert_eq!((done.exit_code, done.http_status), (Some(0), Some(200)), "{}", way.name);
            let requests = server.taken();
            let [request] = requests.as_slice() else {
                panic!("{}: {} requests", way.name, requests.len());
            };
            assert!(
                request.starts_with(&format!("GET /api{} HTTP/1.1\r\n", way.path)),
                "{request}"
            );
            assert!(request.contains("authorization: "), "{request}");
            // The doctor check of http is the handshake alone: no request.
            let checkup = way.check(held).await;
            assert_eq!((checkup.ok, checkup.detail.as_str()), (true, way.good), "{}", way.name);
            assert_eq!(server.taken().len(), usize::from(way.name != "http"), "{}", way.name);
        }
    }
}

#[tokio::test]
async fn a_certificate_for_another_name_is_refused_with_a_trusted_root() {
    trust();
    let server = serve("direct").await;
    for way in &WAYS {
        let near = way.opened(&format!("https://127.0.0.1:{}/", server.port), None);
        let far = way.opened("https://db1.example.com/", Some(server.port));
        for held in [&near, &far] {
            assert_eq!(way.call(held).await.stderr, "the service could not be reached\n");
            assert!(!way.check(held).await.ok, "{}", way.name);
        }
    }
    let reach = WAYS[0]
        .check(&WAYS[0].opened("https://db1.example.com/", Some(server.port)))
        .await;
    let detail = "no TLS answer from port 443 through the tunnel (ERR_TLS_CERT_ALTNAME_INVALID)";
    assert_eq!(reach.detail, detail);
    let near = WAYS[0]
        .check(&WAYS[0].opened(&format!("https://127.0.0.1:{}/", server.port), None))
        .await;
    let detail = format!(
        "the TLS handshake with port {} failed (ERR_TLS_CERT_ALTNAME_INVALID)",
        server.port
    );
    assert_eq!(near.detail, detail);
    assert!(server.taken().is_empty());
}

/// A proxy that takes CONNECT and joins the client to the server at `port`, whatever name it asked for.
async fn proxy(port: u16) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let own = listener.local_addr().expect("an address").port();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let seen = lines.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") && client.read(&mut byte).await.unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head);
                seen.lock()
                    .expect("the list")
                    .push(head.lines().next().unwrap_or_default().to_owned());
                let Ok(mut server) = TcpStream::connect(("127.0.0.1", port)).await else {
                    return;
                };
                let _ = client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await;
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });
    (own, lines)
}

/// Run by the test below in a process of its own, with a proxy in the environment: the proxy variables are read once in a
/// process. Prints what the call of each kind gave.
#[tokio::test]
#[ignore = "a child of the_extra_cas_are_trusted_inside_the_tunnel_of_a_proxy"]
async fn child_behind_a_proxy() {
    if std::env::var_os("KSP_TEST_TRUST").is_some() {
        trust();
    }
    for way in &WAYS {
        let done = way.call(&way.opened("https://web1.example.com/api/", None)).await;
        println!(
            "{} {:?} {}",
            way.name,
            done.http_status,
            js::stringify(&done.stderr.into())
        );
    }
}

async fn child(proxy_port: u16, trusted: bool) -> String {
    let mut env = Env::from_process();
    env.insert("NODE_USE_ENV_PROXY".into(), "1".into());
    env.insert("HTTPS_PROXY".into(), format!("http://127.0.0.1:{proxy_port}"));
    for name in [
        "https_proxy",
        "http_proxy",
        "HTTP_PROXY",
        "no_proxy",
        "NO_PROXY",
        "KSP_TEST_TRUST",
    ] {
        env.remove(name);
    }
    if trusted {
        env.insert("KSP_TEST_TRUST".into(), "1".into());
    }
    let own = std::env::current_exe().expect("this program");
    let own = own.to_str().expect("a path");
    let args = [
        "--exact",
        "child_behind_a_proxy",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ];
    let mut options = exec::Options::new(&env);
    options.timeout = Duration::from_secs(120);
    let ran = exec::run(own, &args, options).await;
    assert_eq!(ran.exit_code, Some(0), "the child failed");
    String::from_utf8_lossy(&ran.stdout).into_owned()
}

#[tokio::test]
async fn the_extra_cas_are_trusted_inside_the_tunnel_of_a_proxy() {
    let server = serve("direct").await;
    let (port, lines) = proxy(server.port).await;
    let refused = child(port, false).await;
    for way in &WAYS {
        let line = format!("{} None \"the service could not be reached\\n\"", way.name);
        assert!(refused.contains(&line), "{refused}");
    }
    assert!(server.taken().is_empty());
    let trusted = child(port, true).await;
    for way in &WAYS {
        assert!(trusted.contains(&format!("{} Some(200) \"\"", way.name)), "{trusted}");
    }
    let requests = server.taken();
    assert_eq!(requests.len(), 3);
    // The login of the target goes to the server, inside TLS, and never to the proxy.
    assert!(requests.iter().all(|r| r.contains("authorization: ")));
    let lines = lines.lock().expect("the list");
    assert_eq!(*lines, vec!["CONNECT web1.example.com:443 HTTP/1.1"; 6]);
    assert!(!lines.iter().any(|l| l.contains(SECRET)));
}
