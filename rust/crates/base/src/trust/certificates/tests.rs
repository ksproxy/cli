use super::*;
use crate::answers;
use serde_json::{Value, json};

fn file(path: &str) -> CaFile {
    CaFile {
        written: "ca.pem".into(),
        path: path.into(),
    }
}

fn shown(result: Result<Vec<Certificate>, TrustError>) -> Value {
    match result {
        Ok(found) => found
            .iter()
            .map(|c| json!({"pem": c.pem, "name": c.name, "notAfter": c.not_after}))
            .collect::<Vec<_>>()
            .into(),
        Err(error) => json!({"error": error.message}),
    }
}

// Certificates with names of many shapes and texts around them, each with what src/trust.js of Node 26 makes of it
// (tests/certificates/make.mjs). KSPROXY_CERTIFICATES names a larger file.
#[test]
fn the_certificates_of_a_file_are_read_as_node_reads_them() {
    let cases = std::env::var("KSPROXY_CERTIFICATES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/certificates/cases.json").into());
    let cases = js::parse(&std::fs::read_to_string(cases).unwrap()).unwrap();
    let cases = cases.as_array().unwrap();
    assert!(cases.len() >= 250);
    let mut different = Vec::new();
    for case in cases {
        let text = case["text"].as_str().unwrap();
        let got = shown(read_extra_cas(&[file("/ca.pem")], |_| Ok(text.to_owned())));
        if js::stringify(&got) != js::stringify(&case["result"]) {
            different.push(format!("{text}\n  Node {}\n  Rust {got}", case["result"]));
        }
    }
    let first: Vec<_> = different.iter().take(5).collect();
    assert!(
        different.is_empty(),
        "{} of {}: {first:#?}",
        different.len(),
        cases.len()
    );
}

// The file of NODE_EXTRA_CA_CERTS, each text with what `tls.getCACertificates("extra")` of Node 26 gives for it
// (tests/certificates/make-extra.mjs).
#[test]
fn the_file_of_node_extra_ca_certs_is_read_as_node_reads_it() {
    let cases = js::parse(include_str!("../../../tests/certificates/extra.json")).unwrap();
    let mut different = Vec::new();
    for case in cases.as_array().unwrap() {
        let got: Vec<String> = extra_cas(case["text"].as_str().unwrap())
            .iter()
            .map(|der| pem_of_der(der))
            .collect();
        let want: Vec<&str> = case["got"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        if got != want {
            different.push(format!("{}: Node {} Rust {}", case["name"], want.len(), got.len()));
        }
    }
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn a_file_that_cannot_be_read_is_named_as_written() {
    for (path, why) in [
        ("/nonexistent/ca.pem", "cannot be read"),
        ("/dev/null", "is not a regular file"),
    ] {
        let got = read_extra_cas(&[file(path)], read_ca_text).unwrap_err();
        assert_eq!(got.to_string(), format!("extra CA file ca.pem: {why}"));
    }
}

#[test]
fn a_line_says_until_when_a_certificate_holds() {
    let certificate = |not_after| Certificate {
        pem: String::new(),
        name: "Root".into(),
        not_after,
        written: "ca.pem".into(),
    };
    let day = 86_400_000;
    let now = 1_800_000_000_000;
    let lines = trust_lines(
        &[
            certificate(now - 1),
            certificate(now + 30 * day),
            certificate(now + 31 * day),
        ],
        now,
    );
    assert_eq!(
        lines,
        [
            "extra CA: Root, until 2027-01-15 (from ca.pem), expired",
            "extra CA: Root, until 2027-02-14 (from ca.pem), expires within 30 days",
            "extra CA: Root, until 2027-02-15 (from ca.pem)",
        ]
    );
}

#[test]
fn the_bundle_holds_each_certificate_once_and_answers_as_node() {
    let texts = |value: &Value| -> Vec<String> {
        let one = |one: &Value| one.as_str().or_else(|| one["pem"].as_str()).unwrap().to_owned();
        value.as_array().unwrap().iter().map(one).collect()
    };
    let trusted = |value: &Value| Trusted {
        before: texts(&value["before"]),
        system: texts(&value["system"]),
        certificates: texts(&value["certificates"]),
    };
    answers::check("trust", "bundleText", |a| Ok(bundle_text(&trusted(&a[0])).into()));
    answers::check_in_real_tmp("trust", "writeBundle", |a| {
        let result = (a[1].is_object() && !answers::is_undefined(&a[1])).then(|| trusted(&a[1]));
        let written = write_bundle(a[0].as_str().unwrap(), result.as_ref())?;
        Ok(written.map_or(Value::Null, Into::into))
    });
    answers::check_in_real_tmp("trust", "removeBundle", |a| {
        remove_bundle(a[0].as_str().unwrap());
        Ok(answers::undefined())
    });
    answers::check("trust", "readExtraCas", |a| {
        assert!(a[0].as_array().unwrap().is_empty());
        Ok(shown(read_extra_cas(&[], read_ca_text)))
    });
    answers::check("trust", "trustExtraCas", |_| {
        let none = apply_extra_cas(&[], &Env::new(), &|_| {});
        Ok(if none == Ok(None) {
            Value::Null
        } else {
            "not nothing".into()
        })
    });
}
