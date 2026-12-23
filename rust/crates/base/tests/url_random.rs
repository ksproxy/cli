//! `js::url` against `new URL` of Node on addresses made at random (urls/make.mjs). A small file of them stands in
//! urls/; KSPROXY_RANDOM_URLS names a folder with larger ones:
//!
//! ```bash
//! node urls/make.mjs /tmp/urls/1.jsonl.gz seed-1 400000
//! KSPROXY_RANDOM_URLS=/tmp/urls cargo test --release -p ksp-base --test url_random -- --nocapture
//! ```

use ksp_base::checks::{
    address_findings, address_hidden, check_service_url, plain_http_warnings, query_values, shown_address,
};
use ksp_base::js::{self, url};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

fn parts(text: &str) -> Value {
    url::parse(text).map_or(Value::Null, |url| {
        json!([
            url.href(),
            url.protocol(),
            url.username(),
            url.password(),
            url.hostname(),
            url.port(),
            url.pathname(),
            url.search(),
            url.hash(),
            url.origin(),
        ])
    })
}

// The same functions of `src/checks.js` as make.mjs calls.
fn checks(text: &str) -> Value {
    let service = check_service_url(&text.into(), "e").map_or_else(|e| json!({"error": e.0}), Value::from);
    let findings = address_findings(text)
        .into_iter()
        .map(|one| json!({"at": one.at, "hide": one.hide}));
    json!([
        service,
        plain_http_warnings(text, "u").len(),
        findings.collect::<Vec<_>>(),
        shown_address(text),
        query_values(text),
        address_hidden(text),
    ])
}

#[test]
fn addresses_at_random_are_read_as_node_reads_them() {
    let folder = std::env::var("KSPROXY_RANDOM_URLS").map_or_else(
        |_| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/urls")),
        PathBuf::from,
    );
    let (mut count, mut different) = (0, Vec::new());
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".jsonl.gz") {
            continue;
        }
        let file = std::fs::File::open(&path).unwrap();
        for line in BufReader::new(flate2::read::MultiGzDecoder::new(file)).lines() {
            let pair = js::parse(&line.unwrap()).unwrap();
            let text = pair[0].as_str().unwrap();
            let got = parts(text);
            count += 1;
            let checked = if pair[1].is_null() { Value::Null } else { checks(text) };
            for (got, want) in [(&got, &pair[1]), (&checked, &pair[2])] {
                if js::stringify(got) != js::stringify(want) {
                    different.push(format!(
                        "{text:?}\n  Node {}\n  Rust {}",
                        js::stringify(want),
                        js::stringify(got)
                    ));
                    break;
                }
            }
        }
    }
    println!("{count} addresses, {} read otherwise", different.len());
    assert!(count >= 3000);
    if let Ok(out) = std::env::var("KSP_URL_DIFF") {
        std::fs::write(out, different.join("\n")).unwrap();
    }
    let first: Vec<_> = different.iter().take(8).collect();
    assert!(different.is_empty(), "{} of {count}: {first:#?}", different.len());
}
