//! What the JavaScript tests assert of the kind beyond its calls, and targets of a session that was edited by hand.

use ksp_base::traits::{CommandCtx, Kind, Opened};
use ksp_base::{Env, Object, jumps, paths};
use ksp_ssh::{SshKind, init};
use serde_json::{Value, json};

mod common;
use common::{call, object};

fn decide(target: Value, command: &str) -> Value {
    call("decide", &[target, command.into(), json!({})]).expect("a decision")
}

// test/ssh-init.test.js
#[test]
fn the_limits_and_the_programs_of_init_are_those_of_node() {
    assert_eq!(init::MAX_INIT, 10);
    let list = "sudo doas su pkexec runuser sg newgrp chroot unshare nsenter setpriv capsh fakeroot sh bash rbash dash zsh ksh mksh fish csh tcsh ash busybox ssh env exec command builtin eval nohup nice time timeout setsid script";
    assert_eq!(init::NOT_AFTER_FIRST.join(" "), list);
    for program in init::NOT_AFTER_FIRST {
        for first in [program.to_owned(), format!("/usr/bin/{program}")] {
            let list = json!(["sudo su", format!("{first} x")]);
            assert_eq!(
                init::parse_init(&list).unwrap_err(),
                format!(
                    "init[1]: only the first entry may open a shell or change the user; {first} is not accepted in a later entry"
                )
            );
            assert!(init::parse_init(&json!([format!("{first} x"), "cd /x"])).is_ok());
        }
    }
    let ten = vec!["cd /x"; 10];
    assert_eq!(
        init::parse_init(&json!(ten)),
        Ok(ten.iter().map(|e| (*e).to_owned()).collect())
    );
    assert!(init::parse_init(&json!(vec!["cd /x"; 11])).is_err());
}

// test/jumps-ssh.test.js
#[test]
fn the_settings_of_a_jump_are_those_of_node() {
    let keys = "Port User IdentityFile IdentitiesOnly StrictHostKeyChecking UserKnownHostsFile HostKeyAlias ConnectTimeout AddressFamily LogLevel ServerAliveInterval ServerAliveCountMax ProxyJump Compression HostKeyAlgorithms PubkeyAcceptedAlgorithms KexAlgorithms Ciphers MACs PreferredAuthentications";
    assert_eq!(jumps::JUMP_SETTINGS.join(" "), keys);
    assert_eq!(jumps::MAX_JUMPS, 5);
    let options: Vec<_> = jumps::option_settings().collect();
    assert_eq!(
        options.join(" "),
        format!("{} WarnWeakCrypto", keys.replace(" IdentityFile", ""))
    );
}

#[test]
fn an_edited_list_of_rules_allows_only_what_stands_before_its_fault() {
    let target = |allow: Value| json!({ "name": "web1", "allow": allow });
    assert_eq!(decide(target(json!(["uptime", 5])), "uptime")["rule"], "uptime");
    for allow in [
        json!([5, "uptime"]),
        json!("uptime"),
        json!("u"),
        json!({}),
        Value::Null,
        json!([["uptime"]]),
    ] {
        let got = decide(target(allow.clone()), "uptime");
        assert_eq!(
            (&got["allowed"], &got["argv"]),
            (&json!(false), &Value::Null),
            "{allow}"
        );
        assert_eq!(got["short"], "allowlist not usable");
    }
    let blocked = decide(json!({ "allow": ["uptime"], "block": ["df", 5] }), "uptime");
    assert_eq!(blocked["reason"], "a block rule must be a string");
}

#[test]
fn a_target_that_cannot_be_used_starts_nothing() {
    let env = Env::new();
    let session = Object::new();
    let ctx = CommandCtx {
        dir: "/run/x",
        env: &env,
        session: &session,
        input: &Value::Null,
    };
    let run = |target: Value, command: Option<&str>| {
        let target = object(&target);
        let mut decided = SshKind.decide(&object(&json!({ "allow": "any" })), &"uptime".into(), &env);
        decided.command = command.map(str::to_owned);
        SshKind.command(&target, &decided, &ctx).map(|spawn| spawn.args)
    };
    assert!(run(json!({ "name": "web1" }), Some("uptime")).is_ok());
    assert_eq!(
        run(json!({ "name": 5 }), Some("uptime")),
        Err("a target without a name".into())
    );
    assert_eq!(run(json!({ "name": "web1" }), None), Err("no command to run".into()));
    assert!(run(json!({ "name": "web1", "init": [] }), Some("uptime")).is_err());
}

#[test]
fn a_path_of_a_socket_that_is_too_long_stops_the_start() {
    let folder = format!("/{}", "x".repeat(100));
    let env: Env = [("KSPROXY_STATE_DIR".to_owned(), folder)].into();
    let target = object(&json!({ "name": "web1" }));
    let problem = SshKind.prepare(&[target], &env).unwrap_err();
    assert_eq!(problem, paths::socket_path("ssh", "web1", &env).unwrap_err());
    assert!(problem.starts_with("socket path too long"));
}

#[test]
fn the_notes_of_a_target_without_its_fields_are_still_a_text() {
    let notes = SshKind.agent_section(&Object::new());
    assert!(notes.starts_with("### ssh server `undefined`\n"));
    let files = SshKind.session_files(&[&Opened::default()], &Env::new());
    assert!(files[0].text.starts_with("Host undefined\n"));
}
