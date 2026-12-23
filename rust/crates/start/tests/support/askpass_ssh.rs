//! A stand-in ssh that asks for a password through `SSH_ASKPASS`.
//!
//! The program file that ssh runs names `current_exe()`, here the test program. So a test file that uses this has no
//! harness of its own: its `main` is the helper when it is started as that part, as `ksproxy` itself is, and runs the tests
//! only when cargo started it. Under the usual harness each such start would run every test again, without end.

#![allow(dead_code)]

use std::future::Future;
use std::pin::Pin;

use ksp_base::{Env, exec, self_part};

use crate::session::World;

pub type Test = (&'static str, fn() -> Pin<Box<dyn Future<Output = ()>>>);

/// The `main` of such a test file.
pub fn main(tests: &[Test]) {
    let mut env = Env::from_process();
    exec::at_start();
    if self_part::take_part(&mut env) == Some(self_part::Part::Askpass) {
        let words: Vec<String> = std::env::args().skip(1).collect();
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let code = runtime.block_on(ksp_ssh::ssh_askpass::main(&words, &env, |text| {
            use std::io::Write;
            std::io::stdout().write_all(text.as_bytes()).expect("the output");
        }));
        ksp_base::started::exit(code);
    }
    // Only a run of the tests: what `start` starts never has the variables of cargo.
    if std::env::var_os("CARGO_MANIFEST_DIR").is_none() {
        ksp_base::started::exit(1);
    }
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    if wanted.iter().any(|word| word == "--ignored" || word == "--list") {
        return;
    }
    let filter: Vec<&String> = wanted.iter().filter(|word| !word.starts_with('-')).collect();
    let chosen = tests
        .iter()
        .filter(|(name, _)| filter.is_empty() || filter.iter().any(|part| name.contains(part.as_str())));
    let (mut passed, mut failed) = (0_u32, 0_u32);
    // One after the other: each starts programs.
    for (name, test) in chosen {
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(test());
        }));
        let word = if ran.is_ok() {
            passed += 1;
            "ok"
        } else {
            failed += 1;
            "FAILED"
        };
        println!("test {name} ... {word}");
    }
    println!(
        "test result: {}. {passed} passed; {failed} failed",
        if failed == 0 { "ok" } else { "FAILED" }
    );
    if failed > 0 {
        ksp_base::started::exit(101);
    }
}

/// Puts the asking stand-in in place of the ssh of the world. The right password is `password`; the questions of a login
/// are `steps` (see `fake-ssh.sh`), and `ssh -V` says `version`.
pub fn asking_ssh(world: &mut World, password: &str, steps: &str, version: &str) {
    let real = world.env["KSPROXY_SSH"].clone();
    let log = world.folder.at("versions");
    let envs = world.folder.at("master.env");
    let said = world.folder.at("version");
    std::fs::write(&said, version).expect("written");
    let script = world.folder.script(
        "asking-ssh",
        &format!(
            r#"#!/bin/sh
[ "$#$1" != 1-V ] || {{ echo V >> '{log}'; cat '{said}' >&2; exit 0; }}
for word in "$@"; do [ "$word" != -M ] || env > '{envs}'; done
exec '{real}' "$@"
"#
        ),
    );
    world.env.insert("KSPROXY_SSH".into(), script);
    std::fs::write(world.folder.at("ask"), steps.replace(',', " ")).expect("written");
    for (name, value) in [
        ("KSPROXY_FAKE_PASSWORD", password.to_owned()),
        ("KSPROXY_FAKE_ASKLOG", world.folder.at("ask.log")),
    ] {
        world.env.insert(name.to_owned(), value);
    }
}
