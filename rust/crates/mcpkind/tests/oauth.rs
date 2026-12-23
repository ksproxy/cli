//! The pure functions of the login against Node on random texts (random/oauth.mjs). `KSP_RANDOM_OAUTH=FILE` runs
//! another file.

use flate2::read::GzDecoder;
use ksp_base::checks::LOCAL_HOSTS;
use ksp_base::js;
use ksp_mcpkind::oauth_http::{holds_hidden, login_url_problem, parse_challenge, plain_login_hosts, resource_of};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};

#[test]
fn random_texts_are_read_as_node_reads_them() {
    let committed = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random/oauth.jsonl.gz");
    let path = std::env::var("KSP_RANDOM_OAUTH").unwrap_or_else(|_| committed.to_owned());
    let file = std::fs::File::open(&path).expect("the file of random texts");
    let local = LOCAL_HOSTS.map(str::to_owned);
    let (mut count, mut differences) = (0, Vec::new());
    for line in BufReader::new(GzDecoder::new(file)).lines() {
        // Half a surrogate pair cannot be in these texts: each piece is whole.
        let case = js::parse(&line.expect("a line")).expect("JSON");
        let args = &case[1];
        let text = |i: usize| args[i].as_str().expect("a text");
        let got: Value = match case[0].as_str().expect("a name") {
            "parseChallenge" => parse_challenge(text(0)).map_or(
                Value::Null,
                |c| json!({ "error": c.error, "scope": c.scope, "resourceMetadata": c.resource_metadata }),
            ),
            "holdsHidden" => {
                let hidden: Vec<String> = args[1]
                    .as_array()
                    .expect("a list")
                    .iter()
                    .map(|v| v.as_str().expect("a text").to_owned())
                    .collect();
                holds_hidden(text(0), &hidden).into()
            }
            "loginUrlProblem" => login_url_problem(&args[0]).map_or(Value::Null, Into::into),
            "plainLoginHosts" => plain_login_hosts(args[0].as_array().expect("a list"), &local).into(),
            _ => resource_of(text(0)).into(),
        };
        count += 1;
        if js::stringify(&got) != js::stringify(&case[2]) {
            differences.push(format!("{}\n  Rust {}", js::stringify(&case), js::stringify(&got)));
        }
    }
    let shown: Vec<&str> = differences.iter().take(8).map(String::as_str).collect();
    assert!(
        differences.is_empty(),
        "{} of {count} differ:\n{}",
        differences.len(),
        shown.join("\n")
    );
    assert!(count >= 5_000, "{count}");
}

/// What Node answers for these (holdsHidden of src/kinds/mcp/oauth-http.js, Node 24).
#[test]
fn a_hidden_text_of_under_eight_characters_is_matched_as_a_piece_and_in_any_case_in_a_host() {
    for (text, value, holds) in [
        // 4 characters and 8 bytes: a whole piece only.
        ("https://a.example.com/xééééx", "éééé", false),
        ("https://a.example.com/éééé", "éééé", true),
        ("https://x.abc.example.com/", "Abc", true),
        ("https://ABC.example.com/", "abc", true),
        ("https://xabc.example.com/", "abc", false),
    ] {
        assert_eq!(holds_hidden(text, &[value.to_owned()]), holds, "{text} {value}");
    }
}
