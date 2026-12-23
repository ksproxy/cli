//! src/kinds/http/reach.js: the doctor check of the http kind. Does the host answer on its port (a TCP connection, and for
//! https a TLS handshake that the certificate passes)? No request of the service and no credential is sent.

use ksp_base::http::{tcp, tls};
use ksp_base::js;
use ksp_base::traits::{Checkup, Duplex, Stop, Tunnel, stopped};
use std::io;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The start of the reply that says that a service answered.
const STATUS_LINE: &[u8] = b"HTTP/";

/// The error code of a failed connection as plain text, or "error" when it has none that is safe to show.
pub fn code_of(code: Option<&str>) -> &str {
    let plain = |code: &&str| {
        (1..=64).contains(&code.len())
            && code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    };
    code.filter(plain).unwrap_or("error")
}

fn code_of_error(error: &io::Error) -> &'static str {
    code_of(tcp::code_of(error))
}

fn said(ok: bool, detail: String) -> Checkup {
    Checkup {
        ok,
        detail,
        way_out: None,
    }
}

fn answers() -> Checkup {
    said(true, "host answers".to_owned())
}

/// Where the check goes: the parts of the address that it needs.
struct Place {
    /// The host and port as a Host header names them.
    named: String,
    host: String,
    port: u16,
    secure: bool,
}

fn place(base_url: &str) -> Option<Place> {
    let url = js::url::parse(base_url)?;
    let secure = url.protocol() == "https:";
    let hostname = url.hostname();
    let (named, port) = match url.port() {
        port if port.is_empty() => (hostname.clone(), if secure { 443 } else { 80 }),
        port => (format!("{hostname}:{port}"), port.parse().ok()?),
    };
    let host = hostname.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    let host = host.unwrap_or(&hostname).to_owned();
    Some(Place {
        named,
        host,
        port,
        secure,
    })
}

/// Over plain http an open stream says nothing, so `OPTIONS *` is sent, the request that HTTP names for asking a server
/// about itself: the reply must start with a status line.
async fn asked(mut stream: Box<dyn Duplex>, place: &Place) -> Checkup {
    let failed = |why: &str| {
        said(
            false,
            format!("no HTTP answer from port {} through the tunnel ({why})", place.port),
        )
    };
    let ask = format!(
        "OPTIONS * HTTP/1.1\r\nhost: {}\r\nconnection: close\r\n\r\n",
        place.named
    );
    // A server that answered and closed may refuse the rest of the request: what it sent is still read.
    let sent = match stream.write_all(ask.as_bytes()).await {
        Ok(()) => stream.flush().await,
        error => error,
    };
    let mut head = Vec::new();
    let mut piece = [0; 512];
    while head.len() < STATUS_LINE.len() {
        match stream.read(&mut piece).await {
            Ok(0) => return failed("closed"),
            Ok(n) => head.extend_from_slice(piece.get(..n).unwrap_or_default()),
            Err(error) => return failed(code_of_error(sent.as_ref().err().unwrap_or(&error))),
        }
    }
    if head.starts_with(STATUS_LINE) {
        answers()
    } else {
        failed("not HTTP")
    }
}

/// The check through a tunnel: the connection is one stream of it.
async fn through(tunnel: &dyn Tunnel, place: &Place) -> Checkup {
    let port = place.port;
    let Ok(stream) = tunnel.connect().await else {
        return said(
            false,
            format!("no connection from port {port} through the tunnel (error)"),
        );
    };
    if !place.secure {
        return asked(stream, place).await;
    }
    match tls::connect(stream, &place.host).await {
        Ok(_) => answers(),
        Err(error) => said(
            false,
            format!(
                "no TLS answer from port {port} through the tunnel ({})",
                code_of_error(&error)
            ),
        ),
    }
}

async fn direct(place: &Place) -> Checkup {
    let port = place.port;
    let stream = match tcp::connect_tcp(&place.host, port).await {
        Ok(stream) => stream,
        Err(error) => {
            let code = code_of_error(&error);
            return said(false, format!("the host did not answer on port {port} ({code})"));
        }
    };
    if !place.secure {
        return answers();
    }
    match tls::connect(Box::new(stream), &place.host).await {
        Ok(_) => answers(),
        Err(error) => {
            let code = code_of_error(&error);
            said(false, format!("the TLS handshake with port {port} failed ({code})"))
        }
    }
}

/// The check of the host of `base_url`, ended by `time_limit` or by `stop`. Dropping it closes what it opened.
pub async fn host_answers(base_url: &str, time_limit: Duration, stop: Stop, tunnel: Option<&dyn Tunnel>) -> Checkup {
    let Some(place) = place(base_url) else {
        return said(false, "the address cannot be read".to_owned());
    };
    let check = async {
        match tunnel {
            Some(tunnel) => through(tunnel, &place).await,
            None => direct(&place).await,
        }
    };
    let late = || {
        let port = place.port;
        said(
            false,
            format!("no answer on port {port} in time, or the check was stopped"),
        )
    };
    tokio::select! {
        biased;
        () = stopped(stop) => late(),
        () = tokio::time::sleep(time_limit) => late(),
        checked = check => checked,
    }
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn the_host_is_connected_without_brackets_and_named_with_them() {
        for (url, named, host, port, secure) in [
            ("http://[::1]:8/x", "[::1]:8", "::1", 8, false),
            ("https://[2001:db8::1]/", "[2001:db8::1]", "2001:db8::1", 443, true),
            (
                "http://web1.example.com:80/",
                "web1.example.com",
                "web1.example.com",
                80,
                false,
            ),
        ] {
            let got = place(url).expect("a URL");
            assert_eq!(
                (got.named.as_str(), got.host.as_str(), got.port, got.secure),
                (named, host, port, secure)
            );
        }
        assert!(place("no address").is_none());
    }
}
