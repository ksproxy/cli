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

/// The arguments of a run of the tests, read as the standard harness reads them.
#[derive(Default)]
struct Wanted {
    filters: Vec<String>,
    skip: Vec<String>,
    exact: bool,
}

impl Wanted {
    /// None: there is nothing to run, as no test here is ignored and none is listed.
    fn of(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut wanted = Self::default();
        // An option that is not known, just before: whether a word after it is its value cannot be told.
        let mut unknown: Option<String> = None;
        while let Some(word) = args.next() {
            let before = unknown.take();
            if !word.starts_with('-') {
                assert!(
                    before.is_none(),
                    "unknown option {before:?} before {word:?}: its value, or the name of a test?"
                );
                wanted.filters.push(word);
                continue;
            }
            let (option, joined) = match word.split_once('=') {
                Some((option, value)) => (option, Some(value.to_owned())),
                None => (word.as_str(), None),
            };
            match option {
                "--ignored" | "--list" => return None,
                "--skip" => wanted.skip.extend(joined.or_else(|| args.next())),
                "--test-threads" | "--color" | "--format" | "--logfile" | "--shuffle-seed" | "-Z" => {
                    if joined.is_none() {
                        args.next();
                    }
                }
                "--exact" => wanted.exact = true,
                "--nocapture" | "--no-capture" | "--show-output" | "--quiet" | "-q" | "--include-ignored"
                | "--test" => {}
                _ if joined.is_none() => unknown = Some(word),
                _ => {}
            }
        }
        Some(wanted)
    }

    fn has(&self, name: &str) -> bool {
        let is = |part: &String| {
            if self.exact {
                name == part
            } else {
                name.contains(part.as_str())
            }
        };
        (self.filters.is_empty() || self.filters.iter().any(is)) && !self.skip.iter().any(is)
    }
}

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
    let Some(wanted) = Wanted::of(std::env::args().skip(1)) else {
        return;
    };
    let chosen = tests.iter().filter(|(name, _)| wanted.has(name));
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
