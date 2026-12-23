use super::*;
use crate::js;
use serde_json::Value;
use std::io::Read as _;

fn takes(host: &str, dns: &[&str]) -> bool {
    accepts(host, dns, &[])
}

/// Rust may refuse what Node takes only for a host that is no plain ASCII name or address.
fn plain(host: &str) -> bool {
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();
    address || host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
}

/// Random names with what Node says of them: tests/data/make-tls-name-cases.mjs. `KSP_TLS_NAME_CASES` names another
/// file of the same form.
#[test]
fn random_names_are_taken_as_node_takes_them() {
    let file = std::env::var("KSP_TLS_NAME_CASES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tls-name-cases.json.gz").to_owned());
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    let cases = js::parse(&text).unwrap();
    let texts = |v: &Value| -> Vec<String> {
        let list = v.as_array().unwrap();
        list.iter().map(|t| t.as_str().unwrap().to_owned()).collect()
    };
    let (mut wider, mut narrower, mut count) = (Vec::new(), Vec::new(), 0);
    for case in cases.as_array().unwrap() {
        count += 1;
        let host = case[0].as_str().unwrap();
        let dns = texts(&case[1]);
        let dns: Vec<&str> = dns.iter().map(String::as_str).collect();
        let ips: Vec<IpAddr> = texts(&case[2]).iter().map(|ip| ip.parse().unwrap()).collect();
        let (mine, node) = (accepts(host, &dns, &ips), case[3] == true);
        if mine && !node {
            wider.push(case.clone());
        } else if !mine && node && plain(host) {
            narrower.push(case.clone());
        }
    }
    assert!(count >= 4000);
    assert!(
        wider.is_empty(),
        "{} taken that Node refuses: {:?}",
        wider.len(),
        &wider[..wider.len().min(5)]
    );
    assert!(
        narrower.is_empty(),
        "{} refused that Node takes: {:?}",
        narrower.len(),
        &narrower[..narrower.len().min(5)]
    );
}

#[test]
fn a_wildcard_stands_in_the_first_label_of_three_or_more() {
    assert!(takes("web1.example.com", &["*.example.com"]));
    assert!(takes("WEB1.Example.com.", &["*.example.com"]));
    assert!(!takes("example.com", &["*.example.com"]));
    assert!(!takes("a.web1.example.com", &["*.example.com"]));
    assert!(!takes("example.com", &["*.com"]));
    assert!(takes("web1.example.com", &["w*1.example.com"]));
    assert!(!takes("db1.example.com", &["w*.example.com"]));
}

#[test]
fn an_address_needs_an_address_entry_and_another_way_to_write_one_is_refused() {
    let loopback: IpAddr = "::1".parse().unwrap();
    assert!(accepts("::1", &[], &[loopback]));
    assert!(accepts("[::1]", &[], &[loopback]));
    assert!(!accepts("192.0.2.7", &["192.0.2.7"], &[]));
    assert!(!takes("127.1", &["127.1"]));
    assert!(!takes("fe80::1%eth0", &["fe80::1%eth0"]));
}
