use std::sync::Arc;

use http_body_util::{BodyExt, Empty, Limited};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::signal::unix::{SignalKind, signal};

type Failure = Box<dyn std::error::Error + Send + Sync>;

fn main() {
    let found = inherited_signals();
    // SAFETY: sets one signal to be ignored before any thread exists.
    unsafe { libc::signal(libc::SIGUSR1, libc::SIG_IGN) };
    let words: Vec<String> = std::env::args().skip(1).collect();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let code = runtime.block_on(run(&words, found)).unwrap_or_else(|e| {
        eprintln!("ksptrial: {e}");
        1
    });
    std::process::exit(code);
}

/// The signals that arrive ignored or blocked from the program that started this one.
fn inherited_signals() -> Value {
    let (mut ignored, mut blocked) = (Vec::new(), Vec::new());
    // SAFETY: both calls only read; the structures are filled by them before they are used.
    unsafe {
        let mut mask: libc::sigset_t = std::mem::zeroed();
        libc::sigprocmask(libc::SIG_BLOCK, std::ptr::null(), &mut mask);
        for number in 1..32 {
            let mut action: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(number, std::ptr::null(), &mut action) == 0
                && action.sa_sigaction == libc::SIG_IGN
            {
                ignored.push(number);
            }
            if libc::sigismember(&mask, number) == 1 {
                blocked.push(number);
            }
        }
    }
    json!({ "ignored": ignored, "blocked": blocked })
}

async fn run(words: &[String], inherited: Value) -> Result<i32, Failure> {
    let first = words.first().map(String::as_str);
    if first == Some("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    if first == Some("fetch") {
        let url = words.get(1).ok_or("fetch needs an https URL")?;
        println!("{}", fetch(url).await?);
        return Ok(0);
    }
    let code = match words.iter().position(|w| w == "--exit") {
        Some(at) => words.get(at + 1).ok_or("--exit needs a number")?.parse()?,
        None => 0,
    };
    echo(words, inherited).await?;
    Ok(code)
}

/// Says who it is, then echoes standard input until its end. SIGTERM ends it, as a signal, after one line.
async fn echo(words: &[String], inherited: Value) -> Result<(), Failure> {
    let mut term = signal(SignalKind::terminate())?;
    let mut out = tokio::io::stdout();
    // SAFETY: getpid and getppid have no preconditions.
    let (pid, ppid) = unsafe { (libc::getpid(), libc::getppid()) };
    let hello = json!({ "pid": pid, "ppid": ppid, "args": words, "signals": inherited });
    out.write_all(format!("{hello}\n").as_bytes()).await?;
    out.flush().await?;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { return Ok(()) };
                out.write_all(format!("{line}\n").as_bytes()).await?;
                out.flush().await?;
            }
            _ = term.recv() => {
                eprintln!("ksptrial: got SIGTERM");
                // SAFETY: gives SIGTERM its default action again and sends it to this process, which ends it.
                unsafe {
                    libc::signal(libc::SIGTERM, libc::SIG_DFL);
                    libc::raise(libc::SIGTERM);
                }
            }
        }
    }
}

/// The cryptography of rustls. rustls calls ring deprecated: it has no post-quantum key exchange.
#[cfg(not(feature = "aws-lc"))]
#[allow(deprecated)]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

#[cfg(feature = "aws-lc")]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

/// One GET over TLS: hyper, rustls with the certificates of Mozilla, and the name lookup of the C library.
async fn fetch(url: &str) -> Result<Value, Failure> {
    let uri: hyper::Uri = url.parse()?;
    if uri.scheme_str() != Some("https") {
        return Err("fetch needs an https URL".into());
    }
    let host = uri.host().ok_or("no host in the URL")?.to_owned();
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let socket =
        tokio::net::TcpStream::connect((host.as_str(), uri.port_u16().unwrap_or(443))).await?;
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(host.clone().try_into()?, socket)
        .await?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls)).await?;
    tokio::spawn(connection);
    let request = hyper::Request::get(uri.path_and_query().map_or("/", |p| p.as_str()))
        .header(
            "host",
            uri.authority().map_or(host.as_str(), |a| a.as_str()),
        )
        .header("user-agent", "ksptrial")
        .body(Empty::<Bytes>::new())?;
    let response = sender.send_request(request).await?;
    let status = response.status().as_u16();
    let body = Limited::new(response.into_body(), 1 << 20)
        .collect()
        .await?
        .to_bytes();
    Ok(json!({ "status": status, "bytes": body.len() }))
}
