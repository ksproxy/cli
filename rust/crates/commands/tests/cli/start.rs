//! The usage and argument cases of `ksproxy start`, and test/start-no-listen.test.js. The run itself is the part
//! start and the full screen the part screen.

use std::sync::Arc;

use ksp_commands::run_with;

use crate::common::{Keep, Ran, Screen, World, host, run, run_on};

const AT: &str = "192.0.2.10:7443";
const TLS: &str = " --tls-cert FILE --tls-key FILE";

// What was given, the option that the line starts with, and what it says after HOST:PORT: every old option of the line.
fn ways() -> Vec<(Vec<&'static str>, &'static str, String)> {
    let token = " --new-token".to_owned();
    vec![
        (vec!["--listen", AT], "--listen", String::new()),
        (vec!["--listen=192.0.2.10:7443"], "--listen", String::new()),
        (vec!["--listen"], "--listen", String::new()),
        (vec!["--new-token"], "--new-token", token.clone()),
        (
            vec!["--tls-cert", "cert.pem", "--tls-key", "key.pem"],
            "--tls-cert",
            TLS.to_owned(),
        ),
        (vec!["--tls-key=key.pem"], "--tls-key", TLS.to_owned()),
        (vec!["--tls-cert", "cert.pem"], "--tls-cert", TLS.to_owned()),
        (
            vec!["--listen", AT, "--tls-cert", "cert.pem", "--tls-key", "key.pem"],
            "--listen",
            TLS.to_owned(),
        ),
        (
            vec![
                "--new-token",
                "--listen",
                AT,
                "--tls-key=key.pem",
                "--tls-cert=cert.pem",
            ],
            "--new-token",
            format!("{TLS} --new-token"),
        ),
        (
            vec!["--listen", AT, "--listen", "127.0.0.1:7443", "--new-token"],
            "--listen",
            token,
        ),
    ]
}

fn line(command: &str, flag: &str, which: &str, rest: &str) -> String {
    let beside = if command == "start" { "it" } else { "ksproxy start" };
    format!(
        "{command} has no {flag} any more: run \"ksproxy expose {which} --listen HOST:PORT{rest}\" beside {beside}\n"
    )
}

fn world() -> World {
    let w = World::new();
    w.inventory(serde_json::json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]}));
    w
}

async fn answer(w: &World, args: &[&str]) -> (i32, String, String) {
    let Ran { code, out, err } = run(args, &w.env).await;
    (code, out, err)
}

#[tokio::test]
async fn options_of_the_listener_end_with_1_and_one_line_that_serves_the_same_with_every_one_of_them() {
    let w = world();
    for command in ["start", "doctor"] {
        for (given, flag, rest) in ways() {
            let mut args = vec![command, "--all"];
            args.extend(&given);
            let want = (1, String::new(), line(command, flag, "--all", &rest));
            assert_eq!(answer(&w, &args).await, want, "{given:?}");
        }
    }
}

#[tokio::test]
async fn the_line_names_the_projects_of_the_line_and_all_with_all_projects_only() {
    let w = world();
    let projects: &[(&[&str], &str)] = &[
        (&[], "--all"),
        (&["--project", "default"], "--all"),
        (&["--project", "shop"], "--project shop --all"),
        (&["--project=shop,ops"], "--project shop,ops --all"),
        (&["--project", "default,shop"], "--project default,shop --all"),
        (&["--all-projects"], "--all-projects --all"),
    ];
    for command in ["start", "doctor"] {
        for (given, which) in projects {
            let mut before = vec![command];
            before.extend(*given);
            before.extend(["--all", "--listen", AT]);
            let mut after = vec![command, "--listen", AT];
            after.extend(*given);
            after.push("--all");
            for args in [before, after] {
                let want = (1, String::new(), line(command, "--listen", which, ""));
                assert_eq!(answer(&w, &args).await, want, "{args:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_wrong_project_is_the_usage_error_as_before_and_portforward_knows_no_option_of_the_listener() {
    let w = world();
    for args in [
        &["start", "--listen", AT, "--project"][..],
        &["doctor", "--project", "Shop", "--listen", AT],
    ] {
        let (code, _, err) = answer(&w, args).await;
        assert_eq!(code, 2, "{args:?}");
        assert!(err.starts_with("--project"), "{err}");
    }
    for flag in ["--listen", "--new-token", "--tls-cert", "--tls-key"] {
        let (code, _, err) = answer(&w, &["portforward", flag]).await;
        assert_eq!(code, 2, "{flag}");
        assert_eq!(
            err.split('\n').next(),
            Some(format!("unknown option for portforward: {flag}").as_str())
        );
    }
}

#[tokio::test]
async fn the_usage_names_the_listener_for_expose_only() {
    let w = world();
    let (_, out, _) = answer(&w, &["--help"]).await;
    let lines: Vec<&str> = out
        .split('\n')
        .filter(|line| {
            ["--listen", "--new-token", "--tls-"]
                .iter()
                .any(|one| line.contains(one))
        })
        .collect();
    assert_eq!(
        lines,
        [
            "  expose (--all | --ssh a,b ... | ENTRY[,ENTRY...]) --listen HOST:PORT",
            "        [--project a,b | --all-projects] [--new-token]",
            "        [--tls-cert FILE --tls-key FILE]",
        ]
    );
}

// A start on a terminal whose standard input, standard error or both are terminals.
async fn on(w: &World, args: &[&str], stdin: bool, stderr: bool) -> (i32, String) {
    let err = Arc::new(Keep {
        tty: stderr,
        ..Keep::default()
    });
    let mut made = host(Arc::default(), err.clone());
    made.input_tty = Some(stdin);
    let words = args.iter().map(|word| (*word).to_owned()).collect();
    let code = run_with(words, w.env.clone(), made).await;
    let err = err.text.lock().unwrap().clone();
    (code, err)
}

#[tokio::test]
async fn interactive_needs_a_terminal_on_input_and_error_and_takes_no_log_format() {
    let mut w = world();
    for flag in ["--interactive", "-i"] {
        let (code, err) = on(&w, &["start", "--all", flag, "--log-format", "json"], true, true).await;
        assert_eq!(code, 2);
        assert!(
            err.starts_with("--interactive cannot be used with --log-format\nUsage: ksproxy"),
            "{err}"
        );
        for (stdin, stderr) in [(false, false), (true, false), (false, true)] {
            let (code, err) = on(&w, &["start", "--all", flag], stdin, stderr).await;
            assert_eq!(code, 2);
            assert!(
                err.starts_with("--interactive needs a terminal\nUsage: ksproxy"),
                "{err}"
            );
        }
    }
    w.env.insert("TERM".into(), "dumb".into());
    for flag in ["--interactive", "-i"] {
        let (code, err) = on(&w, &["start", "--all", flag], true, true).await;
        assert_eq!(code, 2);
        assert!(err.starts_with("--interactive needs a terminal\n"), "{err}");
    }
    let (_, _, err) = answer(&w, &["doctor", "-i"]).await;
    assert!(err.starts_with("unknown option for doctor: -i\n"), "{err}");
}

#[tokio::test]
async fn view_needs_a_terminal_on_standard_error() {
    let w = world();
    for tty in [false, true] {
        // Standard output as a terminal is not enough.
        let r = run_on(
            &["start", "--all", "--view"],
            &w.env,
            Screen {
                tty: false,
                stdin: tty,
                ..Screen::default()
            },
        )
        .await;
        assert_eq!(
            (r.code, r.out.as_str(), r.err.as_str()),
            (1, "", "--view needs a terminal\n")
        );
    }
    for (args, text) in [
        (
            &["start", "--all", "--view=yes"][..],
            "unknown option for start: --view=yes",
        ),
        (&["start", "--all", "--view="], "unknown option for start: --view="),
        (&["doctor", "--all", "--view"], "unknown option for doctor: --view"),
    ] {
        let (code, _, err) = answer(&w, args).await;
        assert_eq!(code, 2, "{args:?}");
        assert!(err.starts_with(&format!("{text}\nUsage: ksproxy <command>")), "{err}");
    }
}

#[tokio::test]
async fn log_and_check_refuse_extra_ca_file_as_any_flag_they_do_not_know() {
    let w = world();
    let (code, _, err) = answer(&w, &["log", "--extra-ca-file", "/certs/proxy-root.pem"]).await;
    assert_eq!(code, 2);
    assert!(
        err.starts_with("unknown option for log: --extra-ca-file\nUsage:"),
        "{err}"
    );
    let (code, out, err) = answer(
        &w,
        &[
            "check",
            "--extra-ca-file",
            "/certs/proxy-root.pem",
            "ssh",
            "web1",
            "uptime",
        ],
    )
    .await;
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(err.starts_with("usage: ksproxy check [--project NAME] <"), "{err}");
}
