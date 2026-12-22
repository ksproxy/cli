//! A trial of the page process of `ksproxy start --view`: it serves one page on 127.0.0.1, reads lines from standard
//! input, and locks itself before it reads anything. A line {"try": NAME, ...} makes it try one thing from inside.
mod cap;
mod lock;
mod tries;

use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

#[global_allocator]
static HEAP: cap::Cap = cap::Cap;

fn say(line: &Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn folder(name: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_else(|| {
        eprintln!("{name} is not set");
        std::process::exit(2)
    })
}

fn main() {
    let config = folder("KSPROXY_CONFIG_DIR");
    let state = folder("KSPROXY_STATE_DIR");
    // The one socket of the network is made before the lock, which then forbids a new one.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let mut folders: Vec<PathBuf> = ["session", "logs", "p", "listen"].iter().map(|n| state.join(n)).collect();
    // The proposal of RESULT.md: the whole folder of the configuration, so that a replaced inventory.json is read too.
    let whole = std::env::var_os("TRIAL_WHOLE_CONFIG").is_some();
    folders.push(if whole { config.clone() } else { config.join("projects") });
    let wish = lock::Wish {
        folders,
        files: vec![config.join("inventory.json")],
        // Of the default session, and of each project (p/NAME/s).
        sockets: vec![state.join("s"), state.join("p")],
        port,
    };
    let locked = match lock::lock(&wish) {
        Ok(text) => text,
        Err(text) => {
            eprintln!("no lock: {text}");
            std::process::exit(1)
        }
    };
    cap::limit(64 * 1024 * 1024);
    let mut key = [0u8; 32];
    // SAFETY: the buffer is 32 bytes long.
    #[cfg(target_os = "linux")]
    let got = unsafe { libc::getrandom(key.as_mut_ptr().cast(), key.len(), 0) } == 32;
    // SAFETY: as above.
    #[cfg(not(target_os = "linux"))]
    let got = unsafe { libc::getentropy(key.as_mut_ptr().cast(), key.len()) } == 0;
    assert!(got, "random bytes");
    let key: String = key.iter().map(|b| format!("{b:02x}")).collect();
    let log = state.join("logs").join("audit.log");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async move {
        listener.set_nonblocking(true).expect("not blocking");
        let listener = tokio::net::TcpListener::from_std(listener).expect("a listener");
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, log.clone()));
            }
        });
        say(&json!({ "ready": { "port": port, "key": key }, "locked": locked }));
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(line) = serde_json::from_str::<Value>(&line) {
                say(&tries::run(&line));
            }
        }
    });
    std::process::exit(0);
}

async fn serve(mut stream: tokio::net::TcpStream, log: PathBuf) {
    let mut head = [0u8; 1024];
    let n = stream.read(&mut head).await.unwrap_or(0);
    // The log is read at the request, so after the lock.
    let body = if head[..n].starts_with(b"GET /log ") {
        std::fs::read_to_string(log).unwrap_or_else(|e| format!("error {e}"))
    } else {
        "<!doctype html>\n<title>ksproxy</title>\n".to_owned()
    };
    let reply = format!(
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes()).await;
}
