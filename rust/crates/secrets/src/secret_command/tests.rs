// test/secret-command.test.js

use super::*;
use crate::temp::Temp;
use ksp_base::exec::minimal_env;
use ksp_base::session::pid_gone;
use ksp_base::{answers, js};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::time::Instant;
use tokio::sync::watch;

const NAME: &str = "CLOUDFLARE_API_TOKEN";

fn base() -> Env {
    minimal_env(&Env::from_process(), &Env::new(), false)
}

fn failed(text: &str) -> Result<String, String> {
    Err(format!("{NAME}: the command {text}"))
}

fn unusable() -> Result<String, String> {
    failed("printed more than 64 KiB, a NUL character or text that is not UTF-8")
}

// The command is `sh -c script`, with each of `args` after it.
async fn sh(script: &str, args: &[&str], change: impl FnOnce(&mut SecretRun<'_>)) -> Result<String, String> {
    let words = [&["sh", "-c", script, "sh"], args].concat();
    let command: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
    let env = base();
    let mut run = SecretRun::new(&env);
    change(&mut run);
    run_secret_command(NAME, &command, run).await
}

fn no_terminal(run: &mut SecretRun<'_>) {
    run.terminal = false;
}

async fn until(check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited too long");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn pid_in(file: &str) -> Option<i32> {
    fs::read_to_string(file).ok()?.strip_suffix('\n')?.parse().ok()
}

fn as_json(got: ValueOf) -> Value {
    match got {
        ValueOf::Value(value) => json!({"value": value}),
        ValueOf::Empty => json!({"empty": true}),
        ValueOf::Unusable => json!({"unusable": true}),
    }
}

#[test]
fn the_value_in_the_bytes_of_a_source() {
    answers::check("secret-command", "valueOf", |a| {
        Ok(as_json(value_of(answers::bytes(&a[0]).unwrap())))
    });
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/value_of.jsonl.gz").to_owned();
    // KSPROXY_VALUE_CASES: a larger file of the same script, which is not kept.
    let file = fs::File::open(std::env::var("KSPROXY_VALUE_CASES").unwrap_or(kept)).unwrap();
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        let case = js::parse(&line.unwrap()).unwrap();
        let got = as_json(value_of(js::base64_decode(case[0].as_str().unwrap())));
        assert_eq!(js::stringify(&got), js::stringify(&case[1]));
    }
    let shown = [value_of(b"s3cret".to_vec()), value_of(vec![]), value_of(vec![0])];
    assert_eq!(format!("{shown:?}"), "[Value(***), Empty, Unusable]");
}

#[tokio::test]
async fn the_value_is_the_output_without_one_line_end() {
    assert_eq!((SECRET_COMMAND_LIMIT.as_millis(), SECRET_MAX_BYTES), (120_000, 65_536));
    for (printed, want) in [
        ("abc\\n", Ok("abc")),
        ("abc\\r\\n", Ok("abc")),
        ("abc\\n\\n", Ok("abc\n")),
        (" a b ", Ok(" a b ")),
        ("abc\\r", Ok("abc\r")),
        ("caf\u{e9} \u{1f600}\\n", Ok("caf\u{e9} \u{1f600}")),
        ("", Err("printed nothing")),
        ("\\n", Err("printed nothing")),
        ("\\r\\n", Err("printed nothing")),
    ] {
        for terminal in [true, false] {
            let got = sh(&format!("printf '{printed}'"), &[], |run| run.terminal = terminal).await;
            assert_eq!(got, want.map_or_else(failed, |text| Ok(text.to_owned())), "{printed}");
        }
    }
}

#[tokio::test]
async fn an_output_that_cannot_be_used() {
    for terminal in [true, false] {
        // The number of x, and what comes after them.
        for (count, after, good) in [
            (65_536, "", true),
            (65_536, "\\n", true),
            (65_535, "\\r\\n", true),
            (65_536, "\\r\\n", true),
            (65_537, "", false),
            (65_537, "\\n", false),
            (65_536, "\\n\\n", false),
            (1_048_576, "", false),
            (2, "\\000cd\\n", false),
            (1, "\\377\\376\\n", false),
        ] {
            let script = format!("head -c {count} /dev/zero | tr '\\0' x; printf '{after}'");
            let got = sh(&script, &[], |run| run.terminal = terminal).await;
            let want = if good { Ok("x".repeat(count)) } else { unusable() };
            assert!(got == want, "{count} {after}");
        }
    }
    // Without the terminal the standard error counts as the output does.
    let script = "head -c 70000 /dev/zero >&2; printf good-value; exec sleep 60";
    assert_eq!(sh(script, &[], no_terminal).await, unusable());
}

#[tokio::test]
async fn a_command_that_fails() {
    for terminal in [true, false] {
        let set = |run: &mut SecretRun<'_>| run.terminal = terminal;
        // The output of a failed command is never in the text.
        assert_eq!(
            sh("echo s3cr3t-value; exit 3", &[], set).await,
            failed("failed (exit code 3)")
        );
        assert_eq!(
            sh("echo s3cr3t; kill -KILL $$", &[], set).await,
            failed("failed (signal SIGKILL)")
        );
        let slow = sh("echo s3cr3t; exec sleep 60", &[], |run| {
            run.terminal = terminal;
            run.limit = Duration::from_millis(200);
        });
        assert_eq!(slow.await, failed("took too long"));
        for command in [&["/nonexistent/program".to_owned(), "read".to_owned()][..], &[]] {
            let env = base();
            let mut run = SecretRun::new(&env);
            run.terminal = terminal;
            let got = run_secret_command(NAME, command, run).await;
            assert_eq!(got, failed("failed (it could not start)"));
        }
    }
}

// A stop, and a caller that is dropped, end the command and what it started.
#[tokio::test]
async fn a_command_that_is_stopped_ends_with_its_programs() {
    for terminal in [true, false] {
        for dropped in [true, false] {
            let temp = Temp::new();
            let file = temp.join("pid");
            // The program below refuses SIGTERM.
            let script =
                r#"(trap "" TERM; exec sh -c 'echo $$ > "$0.part"; mv "$0.part" "$0"; exec sleep 300' "$1") | cat"#;
            let (send, stop) = watch::channel(false);
            let args = [file.as_str()];
            let pending = sh(script, &args, |run| {
                run.terminal = terminal;
                run.stop = Some(stop);
            });
            let mut pending = Box::pin(pending);
            tokio::select! {
                got = &mut pending => panic!("it ended: {got:?}"),
                () = until(|| pid_in(&file).is_some()) => {}
            }
            if dropped {
                drop(pending);
            } else {
                send.send(true).unwrap();
                assert_eq!(pending.await, failed("failed (signal SIGKILL)"));
            }
            let pid = pid_in(&file).unwrap();
            until(|| pid_gone(pid)).await;
        }
    }
}

// A child of the command still held the output when the run closed it: what was read may be only a part.
#[tokio::test]
async fn an_output_that_did_not_end_is_not_taken() {
    for terminal in [true, false] {
        let temp = Temp::new();
        let file = temp.join("pid");
        let script = r#"printf first-half; sleep 300 & echo $! > "$1""#;
        let got = sh(script, &[&file], |run| run.terminal = terminal).await;
        assert_eq!(got, failed("failed (its output did not end)"));
        let pid = pid_in(&file).unwrap();
        if terminal {
            // As in Node, one that the command left on its own there goes on.
            ksp_base::session::signal(pid, libc::SIGKILL).ok();
        }
        until(|| pid_gone(pid)).await;
    }
}

// No shell, no variable but those given, and without the terminal /dev/null as the input. That the terminal gives its
// streams is a test of `exec` in ksp-base.
#[tokio::test]
async fn what_the_command_gets() {
    let mut env = base();
    env.insert("JIRA_TOKEN".to_owned(), "jira-secret".to_owned());
    env.remove("JIRA_TOKEN");
    let print = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    let got = run_secret_command(
        NAME,
        &print(&["printf", "%s|", "$HOME", "a b", "*"]),
        SecretRun::new(&env),
    )
    .await;
    assert_eq!(got, Ok("$HOME|a b|*|".to_owned()));
    let got = run_secret_command(NAME, &print(&["env"]), SecretRun::new(&env))
        .await
        .unwrap();
    assert!(got.contains("PATH=") && !got.contains("JIRA_TOKEN"));
    let script = "if [ /dev/stdin -ef /dev/null ]; then echo null; fi; cat; echo stderr-made-up >&2";
    assert_eq!(sh(script, &[], no_terminal).await, Ok("null".to_owned()));
}

// The value is read again at each run.
#[tokio::test]
async fn each_run_reads_the_value() {
    let temp = Temp::new();
    let file = temp.join("out");
    for value in ["bad-value", "good-value"] {
        fs::write(&file, value).unwrap();
        assert_eq!(sh("cat \"$1\"", &[&file], no_terminal).await, Ok(value.to_owned()));
    }
}
