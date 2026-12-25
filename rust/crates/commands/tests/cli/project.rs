//! init, token, mcp and mcp-template, and the refusal of an unsafe inventory. From test/cli, cli-inproc,
//! projects-cli, inventory-access-run, token, listen-status and mcp-template.

use crate::common::{Keep, Ran, Screen, World, host, is_root, run_on};
use ksp_base::{Env, js, paths};
use ksp_commands::{Stdio, run_with};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[track_caller]
fn said(ran: &Ran, code: i32, out: &str, err: &str) {
    assert_eq!((ran.code, ran.out.as_str(), ran.err.as_str()), (code, out, err));
}

#[tokio::test(flavor = "multi_thread")]
async fn init_writes_the_sample_once_and_never_overwrites_it() {
    let world = World::new();
    let file = world.at("cfg/inventory.json");
    said(
        &world.run(&["init"]).await,
        0,
        &format!("wrote {file} — edit it, then run: ksproxy start\n"),
        "",
    );
    let text = world.read("cfg/inventory.json");
    let sample = ksp_inventory::inventory::sample_inventory(&crate::common::kinds(), &Default::default());
    assert_eq!(text, format!("{}\n", js::stringify_pretty(&sample.into())));
    assert_eq!((world.mode("cfg/inventory.json"), world.mode("cfg")), (0o600, 0o700));
    world.put("cfg/inventory.json", "{\"ssh\":[]}");
    said(&world.run(&["init"]).await, 0, &format!("already exists: {file}\n"), "");
    assert_eq!(world.read("cfg/inventory.json"), "{\"ssh\":[]}");
}

#[tokio::test(flavor = "multi_thread")]
async fn init_of_a_project_writes_into_the_project_folder() {
    let world = World::new();
    let file = world.at("cfg/projects/shop.json");
    said(
        &world.run(&["init", "--project", "shop"]).await,
        0,
        &format!("wrote {file} — edit it, then run: ksproxy start --project shop\n"),
        "",
    );
    assert_eq!(world.mode("cfg/projects/shop.json"), 0o600);
    assert!(!world.exists("cfg/inventory.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn init_takes_ports_that_no_other_inventory_uses() {
    let world = World::new();
    world.run(&["init"]).await;
    world.run(&["init", "--project", "shop"]).await;
    let port = |file: &str| js::parse(&world.read(file)).unwrap()["targets"]["kubernetes"][0]["proxyPort"].clone();
    assert_ne!(port("cfg/inventory.json"), port("cfg/projects/shop.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn init_leaves_a_folder_that_is_there_and_says_which_file_it_could_not_write() {
    let world = World::new();
    world.dir("cfg");
    world.chmod("cfg", 0o755);
    assert_eq!(world.run(&["init"]).await.code, 0);
    assert_eq!(world.mode("cfg"), 0o755);
    if !is_root() {
        std::fs::remove_file(world.at("cfg/inventory.json")).unwrap();
        world.chmod("cfg", 0o500);
        let file = world.at("cfg/inventory.json");
        said(
            &world.run(&["init"]).await,
            1,
            "",
            &format!(
                "cannot write {file}: no permission to write in {} (EACCES)\n",
                world.at("cfg")
            ),
        );
        world.chmod("cfg", 0o700);
    }
    // Any other error is not turned into such a text.
    world.put("plain", "");
    let mut env = world.env.clone();
    env.insert("KSPROXY_CONFIG_DIR".into(), world.at("plain/x"));
    let ran = crate::common::run(&["init"], &env).await;
    assert!(ran.code == 1 && ran.err.starts_with("ksproxy: ENOTDIR"), "{ran:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn init_in_a_folder_of_root_says_that_it_needs_sudo() {
    let world = World::new();
    // Root writes there, so there is nothing to show.
    if is_root() {
        return;
    }
    let mut env = world.env.clone();
    env.insert("KSPROXY_CONFIG_DIR".into(), "/etc/ksproxy-test-init".into());
    let ran = crate::common::run(&["init"], &env).await;
    assert_eq!(ran.code, 1);
    assert!(ran.err.starts_with("cannot write /etc/ksproxy-test-init/inventory.json: /etc is owned by root and you cannot write there, so it needs sudo to change"), "{ran:?}");
}

const NO_TOKEN: &str = "no token yet: run ksproxy expose to make one\n";
const HINT: &str = "run expose with --new-token to replace it";

fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn token_prints_the_dates_never_the_token_and_says_when_there_is_none() {
    let world = World::new();
    said(&world.run(&["token"]).await, 0, NO_TOKEN, "");
    assert!(!world.exists("st/listen"));
    let token = ksp_wire::token::new_token(&world.env, now()).unwrap();
    let ran = world.run(&["token"]).await;
    assert!(
        ran.code == 0
            && ran.out.starts_with("created ")
            && ran.out.ends_with("\nrevoked no\nlast used never\n")
            && ran.lines().len() == 4,
        "{ran:?}"
    );
    assert!(!ran.out.contains(token.as_str()));
    let mut env = world.env.clone();
    env.insert(paths::PROJECT_KEY.into(), "shop".into());
    assert_eq!(crate::common::run(&["token"], &env).await, ran);
}

#[tokio::test(flavor = "multi_thread")]
async fn token_revoke_says_revoked_already_and_none() {
    let world = World::new();
    said(&world.run(&["token", "revoke"]).await, 0, "there is no token\n", "");
    ksp_wire::token::new_token(&world.env, now()).unwrap();
    said(
        &world.run(&["token", "revoke"]).await,
        0,
        &format!("the token is revoked; {HINT}\n"),
        "",
    );
    said(
        &world.run(&["token", "revoke"]).await,
        0,
        &format!("the token was already revoked; {HINT}\n"),
        "",
    );
    assert!(world.run(&["token"]).await.out.contains("\nrevoked 2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn token_with_a_file_that_cannot_be_read_says_so() {
    let world = World::new();
    world.put("st/listen/token.json", "not json");
    let file = world.at("st/listen/token.json");
    let text = format!("cannot read {file}: no request is let in while it cannot be read; {HINT}\n");
    said(&world.run(&["token"]).await, 1, "", &text);
    said(&world.run(&["token", "revoke"]).await, 1, "", &text);
    assert_eq!(world.read("st/listen/token.json"), "not json");
}

#[tokio::test(flavor = "multi_thread")]
async fn any_other_word_after_token_is_a_usage_error() {
    let world = World::new();
    let message = "usage: ksproxy token [revoke]; the token serves every project, so it takes no --project\nUsage: ksproxy <command>";
    for args in [
        &["new"][..],
        &["revoke", "now"],
        &["--project", "shop"],
        &["--project=default"],
        &["revoke", "--project", "shop"],
        &["--help"],
        &["Revoke"],
    ] {
        let line: Vec<&str> = std::iter::once("token").chain(args.iter().copied()).collect();
        let ran = world.run(&line).await;
        assert!(
            ran.code == 2 && ran.out.is_empty() && ran.err.starts_with(message),
            "{args:?}: {ran:?}"
        );
    }
    assert!(!world.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_lists_the_token_commands_and_the_name_default() {
    let out = World::new().run(&["--help"]).await.out;
    assert!(out.contains(&format!(
        "\n  token{}show when the network token was made, expires and was last used\n",
        " ".repeat(37)
    )));
    assert!(out.contains(&format!(
        "\n  token revoke{}revoke the network token at once\n",
        " ".repeat(30)
    )));
    assert!(out.contains(&format!(
        "\n  --project NAME{}use the project NAME (projects/NAME.json), or default (inventory.json)\n",
        " ".repeat(28)
    )));
}

#[tokio::test(flavor = "multi_thread")]
async fn status_prints_the_listener_after_the_sessions() {
    let world = World::new();
    world.session("st/session", json!([]));
    ksp_wire::token::new_token(&world.env, now()).unwrap();
    world.put(
        "st/listen/listen.json",
        js::stringify(&json!({"version": 1, "pid": std::process::id(),
        "addresses": ["192.0.2.20:7777"], "tls": false, "clients": []})),
    );
    let lines = ksp_wire::listen_status::listener_lines(&world.env, now());
    assert!(!lines.is_empty());
    let ran = world.run(&["status"]).await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert_eq!(ran.lines()[1..], lines);
    assert_eq!(world.run(&["status", "--project", "default"]).await, ran);
}

async fn template(args: &[&str]) -> Ran {
    let line: Vec<&str> = std::iter::once("mcp-template").chain(args.iter().copied()).collect();
    crate::common::run(&line, &Env::new()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_template_claude_prints_one_line() {
    let words = "/opt/ksproxy/ksproxy mcp";
    said(
        &template(&["claude"]).await,
        0,
        &format!("claude mcp add ksproxy -- {words}\n"),
        "",
    );
    for args in [&["claude", "--project", "shop"][..], &["--project=shop", "claude"]] {
        assert_eq!(
            template(args).await.out,
            format!("claude mcp add ksproxy -- {words} --project shop\n")
        );
    }
    assert_eq!(
        template(&["claude", "--project", "default"]).await.out,
        format!("claude mcp add ksproxy -- {words}\n")
    );
    assert_eq!(
        template(&["claude", "--all-projects"]).await.out,
        format!("claude mcp add -s user ksproxy -- {words} --all-projects\n")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_template_codex_gemini_and_cline_print_the_add_command_of_that_program() {
    let words = "/opt/ksproxy/ksproxy mcp";
    for (agent, start, user) in [
        ("codex", "codex mcp add ksproxy --", "codex mcp add ksproxy --"),
        ("gemini", "gemini mcp add ksproxy", "gemini mcp add -s user ksproxy"),
        (
            "cline",
            "cline mcp add ksproxy --yes --",
            "cline mcp add ksproxy --yes --",
        ),
    ] {
        said(&template(&[agent]).await, 0, &format!("{start} {words}\n"), "");
        assert_eq!(
            template(&[agent, "--project", "shop"]).await.out,
            format!("{start} {words} --project shop\n")
        );
        assert_eq!(
            template(&[agent, "--all-projects"]).await.out,
            format!("{user} {words} --all-projects\n")
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_template_json_prints_the_object() {
    for (args, more) in [
        (&["json"][..], &[][..]),
        (&["json", "--project", "shop"], &["--project", "shop"]),
        (&["json", "--all-projects"], &["--all-projects"]),
    ] {
        let words: Vec<&str> = std::iter::once("mcp").chain(more.iter().copied()).collect();
        let want = json!({"mcpServers": {"ksproxy": {"command": "/opt/ksproxy/ksproxy", "args": words}}});
        said(
            &template(args).await,
            0,
            &format!("{}\n", js::stringify_pretty(&want)),
            "",
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_template_quotes_a_word_for_the_shell_and_not_in_the_json() {
    let program = "/opt/my dir/it's/ksproxy";
    let word = "'/opt/my dir/it'\\''s/ksproxy'";
    for (agent, start) in [
        ("claude", "claude mcp add ksproxy --"),
        ("codex", "codex mcp add ksproxy --"),
        ("gemini", "gemini mcp add ksproxy"),
        ("cline", "cline mcp add ksproxy --yes --"),
        ("json", ""),
    ] {
        let out = Arc::new(Keep::default());
        let mut host = host(out.clone(), Arc::new(Keep::default()));
        host.exec_path = program.into();
        assert_eq!(
            run_with(vec!["mcp-template".into(), agent.into()], Env::new(), host).await,
            0
        );
        let out = out.text.lock().unwrap().clone();
        match agent {
            "json" => assert_eq!(js::parse(&out).unwrap()["mcpServers"]["ksproxy"]["command"], program),
            _ => assert_eq!(out, format!("{start} {word} mcp\n")),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_template_checks_the_project_and_the_agent() {
    for (args, message) in [
        (&["claude", "--project", "Bad Name"][..], paths::PROJECT_RULE),
        (&["claude", "--project"], "--project needs a project name"),
        (&["json", "--project", "a", "--project", "b"], "--project given twice"),
        (
            &["claude", "--all-projects", "--project", "shop"],
            "--all-projects and --project cannot be given together",
        ),
        (
            &["claude", "--all-projects", "--all-projects"],
            "--all-projects given twice",
        ),
        (
            &["claude", "--project", "a,b"],
            "a list of projects works only with start",
        ),
        (&[], "no agent given: use claude, codex, gemini, cline or json"),
        (
            &["--project", "shop"],
            "no agent given: use claude, codex, gemini, cline or json",
        ),
        (
            &["cursor"],
            "unknown agent: cursor: use claude, codex, gemini, cline or json",
        ),
        (
            &["\u{1b}[31mred"],
            "unknown agent: \\u001b[31mred: use claude, codex, gemini, cline or json",
        ),
        (
            &["claude", "json"],
            "unexpected word: json: use claude, codex, gemini, cline or json",
        ),
        (
            &["constructor"],
            "unknown agent: constructor: use claude, codex, gemini, cline or json",
        ),
        (
            &["Codex"],
            "unknown agent: Codex: use claude, codex, gemini, cline or json",
        ),
        (
            &["codex "],
            "unknown agent: codex : use claude, codex, gemini, cline or json",
        ),
        (
            &["codexx"],
            "unknown agent: codexx: use claude, codex, gemini, cline or json",
        ),
        (
            &["json", "\u{1b}[2Jx"],
            "unexpected word: \\u001b[2Jx: use claude, codex, gemini, cline or json",
        ),
    ] {
        let ran = template(args).await;
        assert!(
            ran.code == 2 && ran.out.is_empty() && ran.err.starts_with(&format!("{message}\nUsage: ksproxy <command>")),
            "{args:?}: {ran:?}"
        );
        assert!(!ran.err.contains('\u{1b}'));
    }
}

// Serves `lines` to `ksproxy mcp ARGS`; gives what ran and what came back on the output of mcp.
async fn mcp(args: &[&str], env: &Env, lines: &[Value]) -> (Ran, Vec<Value>) {
    let (mut client_in, server_in) = tokio::io::duplex(1 << 16);
    let (server_out, mut client_out) = tokio::io::duplex(1 << 16);
    let (_send, signals) = tokio::sync::mpsc::unbounded_channel();
    for line in lines {
        client_in
            .write_all(format!("{}\n", js::stringify(line)).as_bytes())
            .await
            .unwrap();
    }
    drop(client_in);
    let (out, err) = (Arc::new(Keep::default()), Arc::new(Keep::default()));
    let host = host(out.clone(), err.clone());
    *host.stdio.lock().unwrap() = Some(Stdio {
        input: Box::new(server_in),
        output: Box::new(server_out),
        signals,
    });
    let words = std::iter::once("mcp")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    let code = run_with(words, env.clone(), host).await;
    let mut written = String::new();
    client_out.read_to_string(&mut written).await.unwrap();
    let ran = Ran {
        code,
        out: out.text.lock().unwrap().clone(),
        err: err.text.lock().unwrap().clone(),
    };
    (ran, written.lines().map(|line| js::parse(line).unwrap()).collect())
}

fn list_targets() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "list_targets", "arguments": {}}})
}

fn names(answers: &[Value]) -> Vec<String> {
    let text = answers[0]["result"]["content"][0]["text"].as_str().unwrap();
    js::parse(text).unwrap()["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

// Live sessions of the default project and of shop, each with one local target.
fn serving() -> World {
    let world = World::new();
    world.dir("st/logs");
    world.dir("st/p/shop/logs");
    world.session(
        "st/session",
        json!([{"kind": "local", "name": "web0", "cwd": "/tmp", "allow": [], "state": "up"}]),
    );
    world.session(
        "st/p/shop/session",
        json!([{"kind": "local", "name": "web1", "cwd": "/tmp", "allow": [], "state": "up"}]),
    );
    world
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_serves_the_protocol_on_the_given_input_and_output() {
    let world = World::new();
    let (ran, answers) = mcp(&[], &world.env, &[json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})]).await;
    said(&ran, 0, "", "");
    assert_eq!(answers, [json!({"jsonrpc": "2.0", "id": 1, "result": {}})]);
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_serves_one_project_or_all_and_an_inherited_project_chooses_nothing() {
    for inherited in [None, Some("ops"), Some("Bad Name")] {
        let world = serving();
        let mut env = world.env.clone();
        if let Some(name) = inherited {
            env.insert(paths::PROJECT_KEY.into(), name.into());
        }
        for (args, want) in [
            (&["--all-projects"][..], &["default/web0", "shop/web1"][..]),
            (
                &["-v", "--all-projects", "word", "--al", "-all", "all-projects", "--ALL"],
                &["default/web0", "shop/web1"],
            ),
            (&[], &["web0"]),
            (&["--project", "shop"], &["web1"]),
            (&["--project=default", "-v", "word", "--al", "all-projects"], &["web0"]),
        ] {
            let (ran, answers) = mcp(args, &env, &[list_targets()]).await;
            said(&ran, 0, "", "");
            assert_eq!(names(&answers), want, "{args:?} {inherited:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_refuses_a_near_miss_of_all_projects() {
    let world = World::new();
    let near = |word: &str| format!("unknown option: {word} (did you mean --all-projects?)");
    let together = "--all-projects and --project cannot be given together".to_owned();
    for (args, message) in [
        (&["--all-project"][..], near("--all-project")),
        (&["--all"], near("--all")),
        (&["--all-projects=shop"], near("--all-projects=shop")),
        (&["--allprojects", "--all"], near("--allprojects")),
        (&["-v", "--all-projects", "--all-project"], near("--all-project")),
        (&["--project", "shop", "--all-project"], near("--all-project")),
        (&["--all-projects", "--project", "shop"], together.clone()),
        (&["--project=default", "--all-projects"], together),
        (
            &["--all-projects", "--all-projects"],
            "--all-projects given twice".to_owned(),
        ),
    ] {
        let (ran, answers) = mcp(args, &world.env, &[list_targets()]).await;
        assert!(
            ran.code == 2 && answers.is_empty() && ran.err.starts_with(&format!("{message}\nUsage: ksproxy <command>")),
            "{args:?}: {ran:?}"
        );
    }
    assert!(!world.exists("cfg") && !world.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inherited_project_variable_never_chooses_a_project() {
    let world = serving();
    let one = |name: &str| json!({"ssh": [{"name": name, "host": format!("{name}.example.com"), "allow": ["uptime"]}]});
    world.inventory(one("web1"));
    world.project("ops", one("other"));
    let call = |command: &str| json!({"event": "call", "kind": "ssh", "target": "web1", "command": command, "decision": "allowed", "exitCode": 0});
    world.log("st/logs/audit.log", &[call("df-default")]);
    world.log("st/p/ops/logs/audit.log", &[call("df-ops")]);
    for inherited in ["ops", "Bad Name"] {
        let mut env = world.env.clone();
        env.insert(paths::PROJECT_KEY.into(), inherited.into());
        let run = async |args: &[&str]| crate::common::run(args, &env).await;
        let log = run(&["log"]).await;
        assert!(log.out.contains("df-default") && !log.out.contains("df-ops"), "{log:?}");
        assert!(run(&["status"]).await.out.starts_with("session pid "));
        said(
            &run(&["check", "ssh", "web1", "uptime"]).await,
            0,
            "ALLOWED by rule: uptime\n",
            "",
        );
        assert_eq!(run(&["check", "ssh", "other", "uptime"]).await.code, 2);
        said(
            &run(&["check", "--project", "ops", "ssh", "other", "uptime"]).await,
            0,
            "ALLOWED by rule: uptime\n",
            "",
        );
        for (args, code) in [
            (&["--help"][..], 0),
            (&["-h"], 0),
            (&[], 0),
            (&["--version"], 0),
            (&["frobnicate"], 2),
            (&["log", "-n", "0"], 2),
            (&["start", "--bogus"], 2),
        ] {
            assert_eq!(run(args).await.code, code, "{args:?}");
        }
    }
    let mut env = World::new().env.clone();
    env.insert(paths::PROJECT_KEY.into(), "ops".into());
    let ran = run_on(&["init"], &env, Screen::default()).await;
    assert!(
        ran.out
            .ends_with("/cfg/inventory.json — edit it, then run: ksproxy start\n"),
        "{ran:?}"
    );
}

// These end before anything is opened.
#[tokio::test(flavor = "multi_thread")]
async fn start_and_doctor_with_all_projects_say_that_there_is_no_inventory() {
    let none = "no inventory \u{2014} run: ksproxy init\n";
    for command in ["start", "doctor"] {
        let world = World::new();
        said(&world.run(&[command, "--all-projects"]).await, 1, "", none);
        world.project("default", json!({"ssh": []}));
        said(&world.run(&[command, "--all-projects"]).await, 1, "", none);
        world.inventory(json!({}));
        std::fs::remove_dir_all(world.at("cfg/projects")).unwrap();
        world.link("projects", "cfg/projects");
        let ran = world.run(&[command, "--all-projects"]).await;
        assert!(
            ran.code == 1 && ran.out.is_empty() && ran.err.starts_with("cannot read ") && ran.err.lines().count() == 1,
            "{ran:?}"
        );
    }
    let world = World::new();
    world.inventory(json!({}));
    world.dir("st/p/default");
    let ran = world.run(&["doctor", "--all-projects"]).await;
    assert!(
        ran.code == 2 && ran.err.starts_with("--project default now means inventory.json"),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn secrets_and_reconnect_refuse_an_inventory_that_others_can_write() {
    let world = World::new();
    let one = json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]});
    world.inventory(one.clone());
    world.project("shop", one);
    // By others only: the group of a Mac user has members, so a write bit of the group would be said too.
    world.chmod("cfg/projects/shop.json", 0o602);
    for args in [&["secrets", "list"][..], &["reconnect", "--project", "shop", "web1"]] {
        let ran = world.run(args).await;
        assert_eq!((ran.code, ran.out.as_str()), (1, ""), "{ran:?}");
        assert!(
            ran.err.contains("shop.json: writable by others; fix: chmod o-w "),
            "{ran:?}"
        );
    }
    for args in [
        &["list"][..],
        &["check", "ssh", "web1", "uptime"],
        &["mcp-template", "claude"],
    ] {
        assert!(!world.run(args).await.err.contains("writable by others"), "{args:?}");
    }
    assert!(!world.exists("st"));
}

// The TLS key file of a listener that runs is kept from the local targets that mcp runs, too.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_keeps_the_key_file_of_a_listener_from_local_targets() {
    let world = World::new();
    world.dir("st/logs");
    world.put("work/listener-tls.txt", "a made-up key\n");
    world.session(
        "st/session",
        json!([{"kind": "local", "name": "infra", "cwd": world.at("work"), "allow": ["cat *"], "protected": [], "state": "up"}]),
    );
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "local_exec", "arguments": {"target": "infra", "command": "cat listener-tls.txt"}}});
    let (_, before) = mcp(&[], &world.env, std::slice::from_ref(&call)).await;
    assert!(js::stringify(&before[0]).contains("a made-up key"), "{before:?}");
    let record = json!({"version": 1, "pid": std::process::id(), "addresses": ["127.0.0.1:1"], "tls": true, "keyFile": world.at("work/listener-tls.txt"), "clients": []});
    world.put("st/listen/listen.json", js::stringify(&record));
    let (_, during) = mcp(&[], &world.env, &[call]).await;
    let answer = js::stringify(&during[0]);
    assert!(
        !answer.contains("a made-up key") && answer.contains("REFUSED (local infra)"),
        "{answer}"
    );
}
