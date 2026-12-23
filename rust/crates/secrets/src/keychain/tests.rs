// test/keychain.test.js

use super::*;
use crate::fakes::{BUS, env, items, log};
use crate::temp::Temp;
use ksp_base::answers;
use serde_json::Value;
use std::time::Instant;

const ACCOUNT: &str = "store-0123456789abcdef";
const KEY_TEXT: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const BOTH: [Program; 2] = [Program::Security, Program::SecretTool];

fn text(text: &str) -> Loaded {
    Loaded::Text(text.to_owned().into())
}

#[test]
fn the_program_of_a_machine() {
    answers::check("keychain", "keychainProgram", |a| {
        let env: Env = a[0]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
            .collect();
        let program = keychain_program(&env, a[1].as_str().unwrap());
        Ok(program.map_or(Value::Null, |program| program.name().into()))
    });
    assert_eq!(BOTH.map(|program| Program::of(program.name())), BOTH.map(Some));
    assert_eq!(Program::of("other"), None);
    assert_eq!((KEYCHAIN_SERVICE, KEYCHAIN_LIMIT.as_millis()), ("ksproxy", 10_000));
}

#[tokio::test]
async fn a_saved_key_is_loaded_back() {
    for program in BOTH {
        let temp = Temp::new();
        let env = env(&temp, &[]);
        assert_eq!(keychain_load(program, ACCOUNT, &env).await, Loaded::Missing);
        keychain_save(program, ACCOUNT, KEY_TEXT, &env).await;
        assert_eq!(items(&temp), [(format!("ksproxy {ACCOUNT}"), KEY_TEXT.to_owned())]);
        assert_eq!(keychain_load(program, ACCOUNT, &env).await, text(KEY_TEXT));
        assert_eq!(
            keychain_load(program, "store-ffffffffffffffff", &env).await,
            Loaded::Missing
        );
    }
}

#[tokio::test]
async fn a_keychain_that_does_not_answer_is_unreachable() {
    let none = ("KSPROXY_SECURITY", "/nonexistent/security");
    let none_too = ("KSPROXY_SECRET_TOOL", "/nonexistent/secret-tool");
    for more in [&[("FAKE_KEYCHAIN_MODE", "unreachable")][..], &[none, none_too][..]] {
        for program in BOTH {
            let temp = Temp::new();
            let env = env(&temp, more);
            keychain_save(program, ACCOUNT, KEY_TEXT, &env).await;
            assert_eq!(keychain_load(program, ACCOUNT, &env).await, Loaded::Unreachable);
        }
    }
}

#[tokio::test]
async fn the_key_is_on_standard_input_only() {
    let temp = Temp::new();
    let env = env(&temp, &[("DBUS_SESSION_BUS_ADDRESS", BUS)]);
    for program in BOTH {
        keychain_save(program, ACCOUNT, KEY_TEXT, &env).await;
        keychain_load(program, ACCOUNT, &env).await;
    }
    assert_eq!(
        log(&temp),
        [
            format!("security|-i|=add-generic-password -U -s ksproxy -a {ACCOUNT} -w {KEY_TEXT}"),
            format!("security|find-generic-password|-s|ksproxy|-a|{ACCOUNT}|-w|="),
            format!("secret-tool|store|--label=ksproxy store key|service|ksproxy|account|{ACCOUNT}|={KEY_TEXT}"),
            format!("secret-tool|lookup|service|ksproxy|account|{ACCOUNT}|="),
        ]
    );
}

#[tokio::test]
async fn a_program_that_hangs_is_ended_at_the_limit() {
    let temp = Temp::new();
    let env = env(&temp, &[("FAKE_KEYCHAIN_MODE", "hang")]);
    let started = Instant::now();
    for program in BOTH {
        let loaded = load_within(program, ACCOUNT, &env, Duration::from_millis(300)).await;
        assert_eq!(loaded, Loaded::Unreachable);
    }
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[test]
fn the_answers_of_the_programs() {
    let load = |program, exit_code: Option<i32>, stdout: &str, stderr: &str| {
        let ran = Ran {
            exit_code,
            stdout: stdout.into(),
            stderr: stderr.into(),
            ..Ran::default()
        };
        answer_of(program, ran)
    };
    let [security, tool] = BOTH;
    assert_eq!(load(security, Some(0), "abc\n", ""), text("abc"));
    assert_eq!(load(security, Some(0), "abc", ""), text("abc"));
    assert_eq!(load(security, Some(0), "abc\n\n", ""), text("abc\n"));
    assert_eq!(load(security, Some(0), "", ""), text(""));
    assert_eq!(load(security, Some(44), "", ""), Loaded::Missing);
    assert_eq!(load(security, Some(36), "", ""), Loaded::Unreachable);
    assert_eq!(load(security, None, "", ""), Loaded::Unreachable);
    assert_eq!(load(tool, Some(0), "abc", ""), text("abc"));
    assert_eq!(load(tool, Some(0), "abc\n", ""), text("abc"));
    assert_eq!(load(tool, Some(0), "", ""), Loaded::Unreachable);
    assert_eq!(load(tool, Some(0), "\n", ""), Loaded::Unreachable);
    assert_eq!(load(tool, Some(1), "", ""), Loaded::Missing);
    assert_eq!(load(tool, Some(1), "", "no bus\n"), Loaded::Unreachable);
    assert_eq!(load(tool, Some(1), "abc", ""), Loaded::Unreachable);
    assert_eq!(load(tool, Some(2), "", ""), Loaded::Unreachable);
    assert_eq!(load(tool, None, "", ""), Loaded::Unreachable);
    assert_eq!(format!("{:?}", text("abc")), "Text(Cleared(3 bytes))");
}
