//! The sessions of test/ssh-password-start.test.js: `start` with ssh targets that log in with a saved or typed password.

#[path = "support/askpass_ssh.rs"]
mod askpass_ssh;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::Arc;

use askpass_ssh::{Test, asking_ssh};
use kinds::{all, inventory, ready, rows, session_files, stop, until};
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::Typed;
use serde_json::{Value, json};
use session::{Running, World, run};

const NAME: &str = "WEB1_PASSWORD";
const VALUE: &str = "correct horse 42";
const WRONG: &str = "wrong horse 17";

fn entry(more: Value) -> Value {
    let mut entry = json!({ "name": "web1", "host": "web1.example.com", "passwordEnv": NAME, "allow": ["uptime"] });
    for (key, value) in more.as_object().into_iter().flatten() {
        entry[key] = value.clone();
    }
    entry
}

struct Login {
    value: Option<&'static str>,
    steps: &'static str,
    version: &'static str,
    password: &'static str,
}

impl Default for Login {
    fn default() -> Login {
        Login {
            value: Some(VALUE),
            steps: "password",
            version: "OpenSSH_9.6p1\n",
            password: VALUE,
        }
    }
}

fn world(targets: &[Value], login: Login) -> World {
    let mut world = World::new(&json!({}));
    inventory(&world, &json!({ "targets": { "ssh": targets } }));
    asking_ssh(&mut world, login.password, login.steps, login.version);
    if let Some(value) = login.value {
        world.env.insert(NAME.into(), value.into());
    }
    world
}

fn terminal(answers: &[&str]) -> Arc<StandInTerminal> {
    Arc::new(StandInTerminal::new(
        answers.iter().map(|answer| Typed::Text((*answer).to_owned())),
    ))
}

fn start_with(world: &World, terminal: &Arc<StandInTerminal>) -> Running {
    let terminal = terminal.clone();
    run(&world.env, all(), |host| host.terminal = Some(terminal))
}

// The words of each ssh that opened a shared connection, each word followed by `|`.
fn masters(world: &World) -> Vec<String> {
    let log = world.folder.read("ssh.log");
    log.lines()
        .filter(|line| line.starts_with("-M|"))
        .map(str::to_owned)
        .collect()
}

// Each password question: whether the answer was right, and the prompt.
fn asked(world: &World) -> Vec<(bool, String)> {
    let log = world.folder.read("ask.log");
    log.lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once(' ')?;
            let (right, prompt) = rest.split_once(' ')?;
            Some((right == "right", prompt.to_owned()))
        })
        .collect()
}

fn versions(world: &World) -> usize {
    world.folder.read("versions").lines().count()
}

fn has(lines: &[String], wanted: &str) {
    assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
}

// Every text a person or an agent could read after a run.
fn texts(world: &World, out: &str, err: &str) -> Vec<String> {
    let log = std::fs::read_to_string(world.state("logs/audit.log")).unwrap_or_default();
    vec![
        out.to_owned(),
        err.to_owned(),
        log,
        session_files(world),
        world.folder.read("ssh.log"),
    ]
}

fn no_value(texts: &[String], values: &[&str]) {
    for text in texts {
        for value in values {
            assert!(!text.contains(value), "{value} in {}", &text[..text.len().min(600)]);
        }
    }
}

// A run that opens nothing: what it wrote on stderr, with no value anywhere.
async fn refused(running: Running, world: &World) -> String {
    let (code, out, err) = running.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    no_value(&texts(world, &out, &err), &[VALUE, WRONG]);
    err
}

async fn a_password_from_the_variable_logs_in_without_a_question_and_is_nowhere_else() {
    let world = world(&[entry(json!({}))], Login::default());
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let words = masters(&world)[0].clone();
    for part in [
        "|-o|BatchMode=no|-o|NumberOfPasswordPrompts=1|-o|ControlPath=",
        "|-o|PreferredAuthentications=keyboard-interactive,password|",
    ] {
        assert!(words.contains(part), "{words}");
    }
    let err = running.err.text();
    has(&rows(&err), "ssh UP web1 1 rule");
    assert!(
        !rows(&err)
            .iter()
            .any(|line| line.contains("WARN") && !line.contains(" is old; write ")),
        "{err}"
    );
    assert_eq!(
        asked(&world),
        [(true, "alice@web1.example.com's password: ".to_owned())]
    );
    // The environment of the login names the program, the socket and a token, never the value.
    let env = world.folder.read("master.env");
    let of = |name: &str| env.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
    assert_eq!(of("SSH_ASKPASS_REQUIRE"), Some("force"));
    let program = of("SSH_ASKPASS").expect("a program").to_owned();
    assert!(program.ends_with("ssh-askpass"), "{program}");
    let holds: Vec<&str> = env.lines().filter(|line| line.contains(VALUE)).collect();
    assert!(
        holds.iter().all(|line| line.starts_with("KSPROXY_FAKE_PASSWORD=")),
        "{holds:?}"
    );
    assert_eq!(of(NAME), None);
    let socket = of("KSPROXY_ASK_SOCKET").expect("a socket").to_owned();
    assert!(std::path::Path::new(&program).exists() && std::path::Path::new(&socket).exists());
    let session = world.session().expect("a session");
    let mut fields: Vec<&str> = session["targets"][0]
        .as_object()
        .expect("a target")
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        ["allow", "description", "host", "kind", "name", "socket", "state"]
    );
    for entry in std::fs::read_dir(world.state("session")).expect("the folder").flatten() {
        if entry.path().is_file() && entry.file_name() != "ssh-askpass" {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            assert!(
                !text.contains(NAME) && !text.contains("passwordEnv"),
                "{:?}",
                entry.file_name()
            );
        }
    }
    let said = texts(&world, &running.out.text(), &err);
    stop(running).await;
    // The program file and the socket go with the end of start.
    assert!(!std::path::Path::new(&program).exists() && !std::path::Path::new(&socket).exists());
    no_value(&said, &[VALUE]);
}

async fn a_typed_password_is_asked_once_and_hidden() {
    let world = world(
        &[entry(json!({}))],
        Login {
            value: None,
            ..Login::default()
        },
    );
    let typed = terminal(&[VALUE]);
    let running = start_with(&world, &typed);
    ready(&running).await;
    assert_eq!(typed.said()[0], format!("{NAME} for web1 (hidden, Enter to skip): "));
    assert_eq!(asked(&world).len(), 1);
    assert!(asked(&world)[0].0);
    let said = texts(&world, &running.out.text(), &running.err.text());
    stop(running).await;
    no_value(&said, &[VALUE]);
}

async fn a_wrong_password_skips_the_target_with_the_way_out_of_where_it_came_from() {
    let typed = world(
        &[entry(json!({}))],
        Login {
            value: None,
            ..Login::default()
        },
    );
    let answers = terminal(&[WRONG]);
    let err = refused(start_with(&typed, &answers), &typed).await;
    assert!(
        err.contains(&format!(
            "ssh exited with code 255 after it got {NAME}; if the server refused it, replace it"
        )),
        "{err}"
    );
    let way = err
        .find(&format!("to replace {NAME}, run: ksproxy secrets set {NAME}"))
        .expect("the way out");
    assert!(way < err.find("SKIPPED").expect("skipped"), "{err}");
    assert_eq!(answers.said().len(), 1, "{:?}", answers.said());

    let variable = world(
        &[entry(json!({}))],
        Login {
            value: Some(WRONG),
            ..Login::default()
        },
    );
    let err = refused(run(&variable.env, all(), |_| {}), &variable).await;
    assert!(
        err.contains(&format!(
            "{NAME} came from the variable {NAME}: change it and start again"
        )),
        "{err}"
    );
}

async fn a_second_target_to_the_same_login_is_not_tried_after_a_refused_password() {
    let targets = [
        entry(json!({})),
        entry(json!({ "name": "web1b" })),
        entry(json!({ "name": "web1c", "options": ["User=bob"] })),
        entry(json!({ "name": "web1d", "options": ["Port=2200"] })),
        entry(json!({ "name": "web2", "host": "web2.example.com" })),
        json!({ "name": "web3", "host": "web1.example.com", "allow": ["uptime"] }),
    ];
    // web3 has no password of its own and its server asks all the same: it fails at the question.
    let world = world(
        &targets,
        Login {
            value: Some(WRONG),
            ..Login::default()
        },
    );
    let err = refused(run(&world.env, all(), |_| {}), &world).await;
    let not_tried = format!("not tried: an earlier login of web1 failed after it got {NAME}");
    assert_eq!(err.matches(&not_tried).count(), 1, "{err}");
    has(&rows(&err), &format!("ssh SKIPPED web1b {not_tried}"));
    assert_eq!(masters(&world).len(), 5);
}

async fn ssh_older_than_8_4_skips_every_target_before_any_question_and_is_looked_at_once() {
    let targets = [
        entry(json!({})),
        entry(json!({ "name": "web2", "host": "web2.example.com" })),
    ];
    let old = "OpenSSH_8.3p1 Ubuntu-1, OpenSSL 1.1.1f  31 Mar 2020\n";
    let world = world(
        &targets,
        Login {
            value: None,
            version: old,
            ..Login::default()
        },
    );
    let typed = terminal(&[VALUE]);
    let err = refused(start_with(&world, &typed), &world).await;
    for name in ["web1", "web2"] {
        let start = format!("ssh SKIPPED {name} a saved password needs OpenSSH 8.4 or later on this machine");
        assert!(rows(&err).iter().any(|line| line.starts_with(&start)), "{err}");
    }
    assert!(typed.said().is_empty());
    assert_eq!((masters(&world).len(), versions(&world)), (0, 1));
}

async fn ssh_8_4_and_an_unreadable_version_open_and_no_version_is_asked_without_the_field() {
    for (version, tried) in [
        ("OpenSSH_8.4p1, OpenSSL\n", true),
        ("OpenSSH_10.0p2\n", true),
        ("not a version\n", true),
        ("", true),
        ("OpenSSH_7.9\n", false),
    ] {
        let world = world(
            &[entry(json!({}))],
            Login {
                version,
                ..Login::default()
            },
        );
        let running = run(&world.env, all(), |_| {});
        if tried {
            ready(&running).await;
            assert_eq!(masters(&world).len(), 1, "{version}");
            stop(running).await;
        } else {
            refused(running, &world).await;
            assert_eq!(masters(&world).len(), 0);
        }
        assert_eq!(versions(&world), 1, "{version}");
    }
    let plain = world(
        &[json!({ "name": "web3", "host": "web3.example.com", "allow": ["uptime"] })],
        Login {
            steps: "",
            ..Login::default()
        },
    );
    let running = run(&plain.env, all(), |_| {});
    ready(&running).await;
    assert_eq!((versions(&plain), masters(&plain).len()), (0, 1));
    stop(running).await;
}

async fn a_value_that_is_not_one_short_line_is_refused_before_ssh_starts() {
    let long: &'static str = Box::leak("x".repeat(1024).into_boxed_str());
    for value in ["correct horse 42\nsecond", long] {
        let world = world(
            &[entry(json!({}))],
            Login {
                value: Some(value),
                ..Login::default()
            },
        );
        let (code, _, err) = run(&world.env, all(), |_| {}).ended().await;
        assert_eq!(code, Ok(1), "{err}");
        let why = format!("{NAME} cannot be an ssh password: it has a line end or is longer than 1023 bytes");
        assert!(err.contains(&why), "{err}");
        assert_eq!(masters(&world).len(), 0);
        no_value(&texts(&world, "", &err), &[VALUE, long]);
    }
}

// A world with one entry with an identityFile, which ssh never reads here.
fn keyed(login: Login) -> World {
    let mut world = World::new(&json!({}));
    let key = world.folder.at("id_web1");
    std::fs::write(&key, "not a key\n").expect("written");
    inventory(
        &world,
        &json!({ "targets": { "ssh": [entry(json!({ "identityFile": key }))] } }),
    );
    asking_ssh(&mut world, login.password, login.steps, login.version);
    if let Some(value) = login.value {
        world.env.insert(NAME.into(), value.into());
    }
    world
}

fn no_key_login() -> Login {
    Login {
        value: None,
        steps: "",
        ..Login::default()
    }
}

async fn with_a_key_that_was_enough_the_typed_value_is_said_not_needed() {
    let world = keyed(no_key_login());
    let typed = terminal(&[VALUE]);
    let running = start_with(&world, &typed);
    ready(&running).await;
    let err = running.err.text();
    has(
        &rows(&err),
        &format!("ssh WARN web1 {NAME} was not needed: ssh logged in without it"),
    );
    assert!(!err.contains("remembered"), "{err}");
    assert!(!masters(&world)[0].contains("PreferredAuthentications"));
    let said = texts(&world, &running.out.text(), &err);
    stop(running).await;
    no_value(&said, &[VALUE]);
}

async fn with_a_key_no_value_and_no_terminal_the_key_alone_is_tried_in_batch() {
    let world = keyed(no_key_login());
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    has(&rows(&err), "ssh UP web1 1 rule");
    let warned = rows(&err).iter().any(|line| {
        !line.contains(" is old; write ") && ["WARN", "SKIPPED", "is not set"].iter().any(|part| line.contains(part))
    });
    assert!(!warned, "{err}");
    let words = masters(&world)[0].clone();
    assert!(words.contains("|BatchMode=yes|"), "{words}");
    for part in ["BatchMode=no", "NumberOfPasswordPrompts=1", "PreferredAuthentications"] {
        assert!(!words.contains(part), "{words}");
    }
    let env = world.folder.read("master.env");
    assert!(env.lines().any(|line| line == "SSH_ASKPASS=/usr/bin/false"), "{env}");
    assert!(
        !env.contains("KSPROXY_ASK_TOKEN=") && !env.contains("KSPROXY_ASK_SOCKET="),
        "{env}"
    );
    assert!(asked(&world).is_empty());
    stop(running).await;

    // A key that the server refuses.
    let world = keyed(Login {
        value: None,
        ..Login::default()
    });
    let err = refused(run(&world.env, all(), |_| {}), &world).await;
    has(
        &rows(&err),
        &format!("ssh SKIPPED web1 ssh exited with code 255; the key alone was tried: {NAME} is not set"),
    );
    assert!(masters(&world)[0].contains("|BatchMode=yes|"));
    assert!(asked(&world).is_empty());
}

async fn without_a_value_a_terminal_is_asked_and_enter_or_no_terminal_skips_the_target() {
    let with_key = keyed(no_key_login());
    let enter = terminal(&[""]);
    let err = refused(start_with(&with_key, &enter), &with_key).await;
    assert_eq!(enter.said()[0], format!("{NAME} for web1 (hidden, Enter to skip): "));
    has(&rows(&err), &format!("ssh SKIPPED web1 {NAME} is not set"));
    assert_eq!(masters(&with_key).len(), 0);

    let bare = world(
        &[entry(json!({}))],
        Login {
            value: None,
            ..Login::default()
        },
    );
    let err = refused(run(&bare.env, all(), |_| {}), &bare).await;
    has(&rows(&err), &format!("ssh SKIPPED web1 {NAME} is not set"));
    assert_eq!(masters(&bare).len(), 0);
}

async fn no_short_secret_warning_for_a_password_that_ssh_alone_gets() {
    let world = world(
        &[entry(json!({}))],
        Login {
            value: Some("pw"),
            password: "pw",
            ..Login::default()
        },
    );
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    assert!(!err.contains("hiding it in output"), "{err}");
    has(&rows(&err), "ssh UP web1 1 rule");
    stop(running).await;
}

async fn another_question_of_ssh_goes_to_the_terminal_hidden_and_enter_alone_is_an_answer() {
    let steps = Login {
        steps: "hostkey,password",
        ..Login::default()
    };
    let world_yes = world(&[entry(json!({}))], steps);
    let yes = terminal(&["yes"]);
    let running = start_with(&world_yes, &yes);
    ready(&running).await;
    let said = yes.said();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("ssh of web1: The authenticity of host") && said[0].ends_with("(hidden) "),
        "{said:?}"
    );
    stop(running).await;

    let world_enter = world(
        &[entry(json!({}))],
        Login {
            steps: "hostkey,password",
            ..Login::default()
        },
    );
    let enter = terminal(&[""]);
    let err = refused(start_with(&world_enter, &enter), &world_enter).await;
    has(&rows(&err), "ssh SKIPPED web1 ssh exited with code 255");

    let no_terminal = world(
        &[entry(json!({}))],
        Login {
            steps: "hostkey,password",
            ..Login::default()
        },
    );
    let err = refused(run(&no_terminal.env, all(), |_| {}), &no_terminal).await;
    assert!(
        err.contains("ssh asked a question, and ksproxy start has no terminal"),
        "{err}"
    );
}

async fn a_stop_during_the_login_ends_the_ssh_and_says_nothing_of_the_value() {
    let world = world(
        &[entry(json!({}))],
        Login {
            steps: "password,hang",
            ..Login::default()
        },
    );
    let mut env = world.env.clone();
    env.insert("KSPROXY_FAKE_PIDLOG".into(), world.folder.at("pids"));
    let running = run(&env, all(), |_| {});
    until("the question", || !asked(&world).is_empty()).await;
    until("the ssh", || !world.folder.pids().is_empty()).await;
    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(
        !err.contains("after it got") && !err.contains("ksproxy secrets set"),
        "{err}"
    );
    no_value(&texts(&world, &out, &err), &[VALUE]);
    until("every ssh to end", || {
        world.folder.pids().into_iter().all(ksp_base::session::pid_gone)
    })
    .await;
}

fn main() {
    macro_rules! tests {
        ($($name:ident),*) => {{
            const TESTS: &[Test] = &[$((stringify!($name), || Box::pin($name()))),*];
            TESTS
        }};
    }
    askpass_ssh::main(tests!(
        a_password_from_the_variable_logs_in_without_a_question_and_is_nowhere_else,
        a_typed_password_is_asked_once_and_hidden,
        a_wrong_password_skips_the_target_with_the_way_out_of_where_it_came_from,
        a_second_target_to_the_same_login_is_not_tried_after_a_refused_password,
        ssh_older_than_8_4_skips_every_target_before_any_question_and_is_looked_at_once,
        ssh_8_4_and_an_unreadable_version_open_and_no_version_is_asked_without_the_field,
        a_value_that_is_not_one_short_line_is_refused_before_ssh_starts,
        with_a_key_that_was_enough_the_typed_value_is_said_not_needed,
        with_a_key_no_value_and_no_terminal_the_key_alone_is_tried_in_batch,
        without_a_value_a_terminal_is_asked_and_enter_or_no_terminal_skips_the_target,
        no_short_secret_warning_for_a_password_that_ssh_alone_gets,
        another_question_of_ssh_goes_to_the_terminal_hidden_and_enter_alone_is_an_answer,
        a_stop_during_the_login_ends_the_ssh_and_says_nothing_of_the_value
    ));
}
