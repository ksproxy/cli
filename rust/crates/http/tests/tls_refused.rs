//! https with the built-in CAs alone: a server whose certificate comes from a root of the test is refused by every way a
//! kind connects, before anything of a request is sent. The trusted case is tls_trusted.rs, in a process of its own, as
//! the extra CAs are set once in a process.

mod common;
mod tls;

use tls::{WAYS, serve};

#[tokio::test]
async fn an_untrusted_certificate_is_refused_before_anything_is_sent() {
    let (direct, routed) = (serve("address").await, serve("direct").await);
    for way in &WAYS {
        let near = way.opened(&format!("https://127.0.0.1:{}/api/", direct.port), None);
        let far = way.opened("https://web1.example.com/api/", Some(routed.port));
        for held in [&near, &far] {
            let done = way.call(held).await;
            assert_eq!((done.exit_code, done.stdout.as_str()), (Some(1), ""), "{}", way.name);
            assert_eq!(done.stderr, "the service could not be reached\n");
        }
        for (held, port, tunnelled) in [(&near, direct.port, false), (&far, 443, true)] {
            let checkup = way.check(held).await;
            let detail = match (way.name, tunnelled) {
                ("http", false) => {
                    format!("the TLS handshake with port {port} failed (UNABLE_TO_VERIFY_LEAF_SIGNATURE)")
                }
                ("http", true) => {
                    format!("no TLS answer from port {port} through the tunnel (UNABLE_TO_VERIFY_LEAF_SIGNATURE)")
                }
                _ => "could not connect: the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)".to_owned(),
            };
            assert!(!checkup.ok, "{}", way.name);
            assert_eq!(checkup.detail, detail, "{}", way.name);
        }
    }
    assert!(direct.taken().is_empty() && routed.taken().is_empty());
}
