//! Random files of token.json, whole and broken, against the answers of Node (`tests/random/token.mjs`).

mod common;

use ksp_base::{Env, js, paths};
use ksp_wire::token::{self, Revoke, Verdict};
use serde_json::{Value, json};
use std::fs;

#[test]
fn random_token_files_answer_as_node() {
    let root = fs::canonicalize("/tmp").unwrap();
    let dir = format!("{}/kw-random-{}", root.display(), paths::random_hex(4).unwrap());
    let env = Env::from([("KSPROXY_STATE_DIR".into(), dir.clone())]);
    let file = token::token_path(&env).unwrap();
    fs::create_dir_all(format!("{dir}/listen")).unwrap();
    let mut counts = std::collections::BTreeMap::new();
    for line in common::random_lines("token") {
        let bytes = js::base64_decode(line["file"].as_str().unwrap());
        let now = line["now"].as_i64().unwrap();
        fs::write(&file, &bytes).unwrap();
        let said = || String::from_utf8_lossy(&bytes);
        let verdict = match token::check_token(&env, line.get("presented").and_then(Value::as_str), now) {
            Verdict::Ok => "ok",
            Verdict::Missing => "missing",
            Verdict::Wrong => "wrong",
            Verdict::Revoked => "revoked",
            Verdict::Expired => "expired",
            Verdict::Unreadable => "unreadable",
        };
        assert_eq!(verdict, line["verdict"], "{line}\n{}", said());
        *counts.entry(verdict).or_insert(0) += 1;
        let state = token::token_state(&env, now);
        let record = state.record();
        let answer = json!({
            "state": state.word(),
            "record": record.map(|record| {
                let (last_used, last_address) = record.last_used.clone().unzip();
                json!({
                    "version": 1,
                    // Not given out; the bytes of the file after a write hold it.
                    "sha256": line["record"]["sha256"],
                    "created": record.created,
                    "expires": record.expires,
                    "revoked": record.revoked,
                    "lastUsed": last_used,
                    "lastAddress": last_address,
                })
            }),
            "lines": record.map(|record| token::token_lines(record, now)),
            "warning": record.and_then(|record| token::expiry_warning(record, now)),
        });
        for (key, value) in answer.as_object().unwrap() {
            assert_eq!(js::stringify(value), js::stringify(&line[key]), "{key}: {}", said());
        }
        let read = || Value::from(js::base64_encode(&fs::read(&file).unwrap()));
        let noted = token::note_use(&env, line.get("address").and_then(Value::as_str), now);
        assert_eq!(noted, line["noted"], "{}", said());
        if noted {
            assert_eq!(read(), line["afterNote"], "{}", said());
        }
        let revoke = match token::revoke_token(&env, now).unwrap() {
            Revoke::Revoked => "revoked",
            Revoke::Already => "already",
            Revoke::None => "none",
            Revoke::Unreadable => "unreadable",
        };
        assert_eq!(revoke, line["revoke"], "{}", said());
        if revoke == "revoked" {
            assert_eq!(read(), line["afterRevoke"], "{}", said());
        }
    }
    fs::remove_dir_all(dir).unwrap();
    // Each answer is there often enough to mean something.
    for verdict in ["ok", "missing", "wrong", "revoked", "expired", "unreadable"] {
        assert!(counts[verdict] > 50, "{counts:?}");
    }
}
