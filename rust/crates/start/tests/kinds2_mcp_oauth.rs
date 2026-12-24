//! test/mcp-oauth-start.test.js, the cases that run `start` or `start` of several projects: the browser login of an
//! oauth target. Those that call the kind itself are ported in ksp-mcpkind (tests/kind_oauth.rs).
//!
//! Not here: the two cases of `doctor`, which is of the commands. The case of `terminalLabel` is in the case of several
//! projects, which is what gives a label.

#[path = "kinds2_support/auth.rs"]
mod auth;
#[path = "support/fake.rs"]
mod fake;
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[path = "kinds2_support/oauth.rs"]
mod login;
#[path = "../../mcpkind/tests/common/mcp.rs"]
mod mcp_http;
#[path = "../../mcpkind/tests/common/owner.rs"]
#[allow(dead_code)]
mod owner;
#[path = "support/ports.rs"]
mod ports;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;
#[path = "reconnect_support/tty.rs"]
mod tty;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ksp_base::{js, paths};
use ksp_mcpkind::kind::McpKind;
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use ksp_wire::log_format::parse_log_format;
use serde_json::{Value, json};

use login::*;
use said_support::*;
use session::Running;
use term::{Shape, launch, launch_many_typed};

fn issue() -> Value {
    json!({"issue_key": "SHOP-1"})
}

fn got_issue() -> (bool, String) {
    (
        false,
        "exit code: 0\n--- stdout ---\ncalled get_issue with {\"issue_key\":\"SHOP-1\"}".to_owned(),
    )
}

fn not_available() -> (bool, String) {
    (true, format!("exit code: 1\n--- stderr ---\n{REFUSED}"))
}

async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

async fn skipped(run: Running) -> String {
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    err
}

fn no_terminal() -> How {
    How {
        terminal: false,
        ..How::default()
    }
}

fn skipped_row(err: &str, why: &str) -> bool {
    has_row(err, &format!("mcp SKIPPED cloudflare {why}"))
}

fn is_address(oauth: &Oauth, line: &str) -> bool {
    line.starts_with(&format!("{}/authorize?", oauth.auth.base))
}

/// The lines of the screen as they were written: a question has no line end, so a line may follow one.
fn lines(text: &str) -> Vec<String> {
    text.replace(PASTE, &format!("{PASTE}\n"))
        .lines()
        .map(str::to_owned)
        .collect()
}

fn audit(oauth: &Oauth) -> String {
    let file = paths::audit_log_path(oauth.env()).expect("the log");
    std::fs::read_to_string(file).unwrap_or_default()
}

fn state_files(oauth: &Oauth) -> Vec<(String, String)> {
    fn walk(dir: &str, into: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path().to_string_lossy().into_owned();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                walk(&path, into);
            } else {
                let bytes = std::fs::read(&path).unwrap_or_default();
                into.push((path, String::from_utf8_lossy(&bytes).into_owned()));
            }
        }
    }
    let mut found = Vec::new();
    walk(&paths::state_dir(oauth.env()).expect("the state"), &mut found);
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_start_logs_in_through_the_browser_and_a_second_one_only_uses_the_login() {
    let oauth = oauth(&["cloudflare"]).await;
    // The login begins only once the OPENING row is there: it takes the terminal, and the row would wait behind it.
    let go = Arc::new(AtomicBool::new(false));
    *lock(&oauth.fetch.held) = Some(go.clone());
    let first = oauth.start_with(How::default(), |host| host.limits.opening_ms = 0);
    until("the OPENING row", || {
        has_row(&first.err.text(), "mcp OPENING cloudflare")
    })
    .await;
    go.store(true, Ordering::SeqCst);
    first.ready().await;
    let err = lines(&first.err.text());
    let at = |test: &dyn Fn(&str) -> bool| err.iter().position(|line| test(line));
    let row = |want: String| at(&|line| rows(line).first().is_some_and(|row| *row == want));
    let order = [
        row("mcp OPENING cloudflare".to_owned()),
        row(format!("mcp cloudflare {SAY_OPEN}")),
        at(&|line| is_address(&oauth, line)),
        at(&|line| line.contains(SAY_WAIT)),
        row("mcp cloudflare logged in".to_owned()),
        row("mcp UP cloudflare 1 of 1 tool".to_owned()),
    ];
    assert!(
        order.iter().all(Option::is_some) && order.is_sorted(),
        "{order:?} {err:?}"
    );
    // The connection is in the audit log, not on the screen.
    let said = format!("{}, browser login", oauth.mcp.url);
    assert_eq!(openings_of(oauth.env(), "cloudflare"), std::slice::from_ref(&said));
    assert!(!first.err.text().contains(&said));
    let address = err.iter().find(|line| is_address(&oauth, line)).expect("the address");
    assert_eq!(oauth.opened(), std::slice::from_ref(address));
    assert!(first.err.text().contains(PASTE));
    let item = oauth.item("default/cloudflare").await.expect("the login");
    let issued = oauth.issued();
    let got = [
        &item["url"],
        &item["issuer"],
        &item["accessToken"],
        &item["refreshToken"],
    ]
    .map(js::to_text);
    let want = [
        oauth.mcp.url.clone(),
        oauth.auth.issuer.clone(),
        issued[0].clone(),
        issued[1].clone(),
    ];
    assert_eq!(got, want);
    assert_eq!(oauth.call(issue()).await, got_issue());
    let bearer = format!("Bearer {}", issued[0]);
    assert_eq!(oauth.sent().last(), Some(&bearer));
    stop(first).await;

    let second = oauth.start(How::default());
    second.ready().await;
    let text = second.err.text();
    assert!(has_row(&text, "mcp UP cloudflare 1 of 1 tool"), "{text}");
    assert_eq!(openings_of(oauth.env(), "cloudflare"), [said.clone(), said]);
    for word in [SAY_OPEN, SAY_WAIT, "logged in", PASTE] {
        assert!(!text.contains(word), "{word}");
    }
    assert_eq!(oauth.opened().len(), 1);
    assert_eq!(oauth.grants(), ["authorization_code"]);
    assert_eq!(oauth.call(issue()).await, got_issue());
    assert_eq!(oauth.sent().last(), Some(&bearer));
    stop(second).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_v_the_requests_of_an_oauth_target_are_lines_and_none_holds_a_token_or_the_address() {
    let oauth = oauth(&["cloudflare"]).await;
    let mut how = How::default();
    how.options.verbose = true;
    let run = oauth.start(how);
    run.ready().await;
    oauth.call(issue()).await;
    let timed = |start: &str, outcome: &str| {
        rows(&run.err.text()).iter().any(|row| {
            let rest = row
                .find(start)
                .and_then(|at| row[at + start.len()..].split_once(" ms "));
            rest.is_some_and(|(ms, said)| ms.parse::<u64>().is_ok() && said == outcome)
        })
    };
    until("the line of the call", || {
        timed("mcp cloudflare tools/call get_issue HTTP 200 ", "answered")
    })
    .await;
    assert!(
        timed("mcp cloudflare tools/list HTTP 200 ", "1 tool"),
        "{}",
        run.err.text()
    );
    let err = run.err.text();
    let requests: Vec<&str> = err.lines().filter(|line| line.contains(" ms ")).collect();
    let requests = requests.join("\n");
    for token in oauth.issued() {
        assert!(!requests.contains(&token));
    }
    assert!(
        !requests.contains(&oauth.mcp.url) && !requests.contains("Bearer"),
        "{requests}"
    );
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn on_a_narrow_terminal_a_line_of_the_login_that_the_owner_acts_on_is_never_cut() {
    let oauth = oauth(&["cloudflare"]).await;
    let kinds = oauth.kinds(None, |_| {});
    let browser = oauth.browser(true);
    let shape = Shape {
        columns: 40,
        ..Shape::default()
    };
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let run = launch(oauth.env(), options, shape, move |host, _| {
        host.kinds = kinds;
        host.limits.opening_ms = 600_000;
        host.hooks.open_browser = Some(browser);
        let tty = tty::Tty::new(true);
        host.terminal = Some(tty.terminal(host.io.stderr.clone(), host.signals.clone()));
    });
    run.until("the session", |term| term.out.text().contains("Leave this running"))
        .await;
    let err = lines(&run.err.text());
    let whole = |test: &dyn Fn(&str) -> bool| {
        let line = err.iter().find(|line| test(line)).expect("the line");
        assert!(line.chars().count() > 40, "{line}");
        line.clone()
    };
    whole(&|line| line.starts_with("mcp ") && line.ends_with(SAY_OPEN));
    let address = whole(&|line| is_address(&oauth, line));
    whole(&|line| line.starts_with("mcp ") && line.ends_with(SAY_WAIT));
    assert_eq!(oauth.opened(), [address]);
    let up = err
        .iter()
        .find(|line| rows(line).concat().starts_with("mcp UP "))
        .expect("UP");
    assert!(up.chars().count() <= 40, "{up}");
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn under_a_log_format_without_command_the_lines_of_the_login_come_in_the_default_format() {
    let oauth = oauth(&["cloudflare"]).await;
    let mut how = How::default();
    how.options.log_format = Some(parse_log_format("{time} {status} {name}").expect("a format"));
    let run = oauth.start_with(how, |host| host.limits.opening_ms = 0);
    run.ready().await;
    let timed = |line: &str| line.get(..8).is_some_and(|time| time.split(':').count() == 3);
    let err = lines(&run.err.text());
    for said in [SAY_OPEN, SAY_WAIT, "logged in"] {
        let want = format!("  mcp   cloudflare{}{said}", " ".repeat(20));
        assert!(
            err.iter().any(|line| timed(line) && line[8..] == want),
            "{said}: {err:?}"
        );
    }
    let address = err.iter().find(|line| is_address(&oauth, line)).expect("the address");
    assert_eq!(oauth.opened(), std::slice::from_ref(address));
    for want in [" OPENING  cloudflare", " UP       cloudflare"] {
        assert!(
            err.iter().any(|line| timed(line) && line[8..] == *want),
            "{want}: {err:?}"
        );
    }
    // The last line of the log comes after the last lines of the start.
    until("READY", || {
        run.out
            .text()
            .lines()
            .any(|line| timed(line) && line[8..] == *" READY    session")
    })
    .await;
    let (_, err) = stop(run).await;
    assert!(
        err.lines().any(|line| timed(line) && line[8..] == *" CLOSED   session"),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_terminal_a_target_that_needs_a_login_is_skipped_and_nothing_is_opened_or_registered() {
    let oauth = oauth(&["cloudflare"]).await;
    let err = skipped(oauth.start(no_terminal())).await;
    assert!(skipped_row(&err, NOT_LOGGED_IN), "{err}");
    assert!(oauth.opened().is_empty());
    let asked = oauth.auth.paths();
    assert!(asked.iter().all(|path| path.starts_with("/.well-known/")), "{asked:?}");
}

/// A browser of this machine: a program of the PATH that keeps what it got. The case follows each address.
struct Programs {
    folder: String,
}

impl Programs {
    fn set(oauth: &mut Oauth) -> Programs {
        let folder = oauth.world.folder.at("browser");
        std::fs::create_dir_all(&folder).expect("the folder");
        let script = format!(
            "#!/bin/sh\nenv > '{folder}/env.'$$\nprintf %s \"$1\" > '{folder}/part.'$$\nmv '{folder}/part.'$$ '{folder}/address.'$$\n"
        );
        for name in ["xdg-open", "open"] {
            oauth.world.folder.script(&format!("browser/{name}"), &script);
        }
        let env = &mut oauth.world.env;
        let path = format!("{folder}:{}", env["PATH"]);
        env.insert("PATH".into(), path);
        for (name, value) in [
            ("DISPLAY", ":0"),
            ("WAYLAND_DISPLAY", "wayland-0"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("XDG_DATA_DIRS", "/usr/share"),
        ] {
            env.insert(name.into(), value.into());
        }
        Programs { folder }
    }

    /// Follows each address as it comes, and keeps the environment of each run of the program.
    fn follow(&self) -> Arc<std::sync::Mutex<Vec<String>>> {
        let folder = self.folder.clone();
        let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let envs = seen.clone();
        tokio::spawn(async move {
            let mut done = BTreeSet::new();
            loop {
                for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let Some(pid) = name.strip_prefix("address.") else {
                        continue;
                    };
                    if done.insert(pid.to_owned()) {
                        let env = std::fs::read_to_string(format!("{folder}/env.{pid}")).expect("the env");
                        lock(&envs).push(env);
                        play(&std::fs::read_to_string(entry.path()).expect("the address"));
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        seen
    }
}

fn assert_env(got: &str, oauth: &Oauth, hidden: &[(&str, &str)]) {
    for name in [
        "PATH",
        "HOME",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
    ] {
        let line = format!("{name}={}", oauth.env()[name]);
        assert!(got.lines().any(|one| one == line), "{name}: {got}");
    }
    for (name, value) in hidden {
        assert!(!got.lines().any(|one| one.starts_with(&format!("{name}="))), "{name}");
        assert!(!got.contains(value), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_opener_gets_the_address_alone_and_no_credential_variable() {
    let mut oauth = oauth(&["cloudflare"]).await;
    let keep = oauth.target("keep", json!({"login": "token", "tokenEnv": "SHOP_TOKEN"}));
    oauth.inventory(None, &json!({"mcp": [oauth.target("cloudflare", json!({})), keep]}));
    let secret = "shop-token-made-up-0123";
    oauth.world.env.insert("SHOP_TOKEN".into(), secret.into());
    let programs = Programs::set(&mut oauth);
    let envs = programs.follow();
    // No hook of the case: start runs the program.
    let run = oauth.start_with(How::default(), |host| host.hooks.open_browser = None);
    run.ready().await;
    let envs = lock(&envs).clone();
    assert_eq!(envs.len(), 1);
    assert_env(&envs[0], &oauth, &[("SHOP_TOKEN", secret)]);
    assert!(envs[0].lines().any(|line| line == "XDG_DATA_DIRS=/usr/share"));
    stop(run).await;
}

fn both(oauth: &Oauth) -> term::Term {
    let kinds = oauth.kinds(None, |_| {});
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let projects = [Some("shop"), Some("ops")];
    launch_many_typed(oauth.env(), &projects, options, Shape::default(), move |host, _| {
        host.kinds = kinds;
    })
}

async fn both_ready(run: &term::Term) {
    run.until("both sessions", |term| {
        let out = term.out.text();
        out.contains("[shop] Leave this running") && out.contains("[ops] Leave this running")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_opener_gets_no_credential_variable_of_another_project_or_of_another_inventory_file() {
    let mut oauth = oauth(&[]).await;
    let keep =
        |oauth: &Oauth, name: &str, variable: &str| oauth.target(name, json!({"login": "token", "tokenEnv": variable}));
    let cloudflare = oauth.target("cloudflare", json!({}));
    oauth.inventory(
        Some("shop"),
        &json!({"mcp": [cloudflare, keep(&oauth, "shopkeep", "SHOP_KEY")]}),
    );
    oauth.inventory(
        Some("ops"),
        &json!({"mcp": [cloudflare, keep(&oauth, "opskeep", "OPS_KEY")]}),
    );
    // A project that this start does not run: its variable is a credential of a valid inventory file all the same.
    oauth.inventory(Some("lone"), &json!({"mcp": [keep(&oauth, "lone", "LONE_KEY")]}));
    let values = [
        ("SHOP_KEY", "shop-key-made-up-0123"),
        ("OPS_KEY", "ops-key-made-up-45678"),
        ("LONE_KEY", "lone-key-made-up-9012"),
    ];
    for (name, value) in values {
        oauth.world.env.insert(name.into(), value.into());
    }
    let programs = Programs::set(&mut oauth);
    let envs = programs.follow();
    let run = both(&oauth);
    both_ready(&run).await;
    let envs = lock(&envs).clone();
    assert_eq!(envs.len(), 2);
    for env in &envs {
        assert_env(env, &oauth, &values);
    }
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn of_several_projects_one_login_runs_at_a_time_each_named_by_project_and_target() {
    let mut oauth = oauth(&[]).await;
    for project in ["shop", "ops"] {
        oauth.inventory(Some(project), &json!({"mcp": [oauth.target("cloudflare", json!({}))]}));
    }
    // The sessions of several projects get no hook of the browser from the start that holds them, so the browser is a
    // program, as where ksproxy runs.
    let programs = Programs::set(&mut oauth);
    let envs = programs.follow();
    let run = both(&oauth);
    both_ready(&run).await;
    assert_eq!(lock(&envs).len(), 2);
    let err = run.err.text();
    let all = lines(&err);
    let addresses: Vec<usize> = (0..all.len()).filter(|i| is_address(&oauth, &all[*i])).collect();
    let logged: Vec<usize> = (0..all.len()).filter(|i| all[*i].ends_with("logged in")).collect();
    assert!(
        addresses.len() == 2 && logged.len() == 2 && addresses[1] > logged[0],
        "{all:?}"
    );
    // Each row that a login says is whole, without the prefix of its project, which its name column names.
    for name in ["shop/cloudflare", "ops/cloudflare "] {
        for said in [SAY_OPEN, SAY_WAIT, "logged in"] {
            let whole = format!("mcp{}{name}  {said}", " ".repeat(12));
            assert_eq!(all.iter().filter(|line| **line == whole).count(), 1, "{whole}: {all:?}");
        }
    }
    // The question for the pasted address starts with the label of its terminal.
    for label in ["[shop] ", "[ops] "] {
        assert!(err.contains(&format!("{label}{PASTE}")), "{label}: {err}");
    }
    for name in ["shop/cloudflare", "ops/cloudflare"] {
        assert_eq!(oauth.item(name).await.expect("a login")["url"], json!(oauth.mcp.url));
    }
    assert!(oauth.item("default/cloudflare").await.is_none());
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_request_of_the_login_and_of_its_server_goes_through_the_fetch_of_the_kind() {
    let oauth = oauth(&["cloudflare"]).await;
    let run = oauth.start(How::default());
    run.ready().await;
    stop(run).await;
    let asked = lock(&oauth.fetch.inner.asked).clone();
    let auth = oauth.auth.paths();
    let server = oauth.mcp.requests();
    // All but the one of the browser.
    assert_eq!(asked.len(), auth.len() + server.len() - 1, "{asked:?}");
    let at = |path: &str| auth.iter().position(|one| one == path).expect("asked");
    assert!(at("/register") < at("/token"), "{auth:?}");
    assert!(auth.iter().any(|path| path.starts_with("/.well-known/")));
    let with_login: Vec<String> = oauth
        .mcp
        .posts()
        .into_iter()
        .filter(|(headers, _)| headers.contains_key("authorization"))
        .map(|(_, message)| js::to_text(&message["method"]))
        .collect();
    for method in ["server/discover", "tools/list"] {
        assert!(with_login.iter().any(|one| one == method), "{with_login:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_the_login_waits_for_the_browser_ends_the_start_and_nothing_is_remembered() {
    let oauth = oauth(&["cloudflare"]).await;
    // Far longer than the 5 seconds the start has to end after the stop: only the stop can end this wait in time.
    let how = How {
        plays: false,
        adjust: |mcp: &mut McpKind| mcp.limits.login.login_wait = Duration::from_secs(20),
        ..How::default()
    };
    let run = oauth.start(how);
    run.said(SAY_WAIT).await;
    let address = oauth.opened().remove(0);
    let redirect = address
        .split(['?', '&'])
        .find_map(|pair| pair.strip_prefix("redirect_uri="));
    let redirect = redirect.expect("a redirect").replace("%3A", ":").replace("%2F", "/");
    let port = redirect.rsplit(':').next().and_then(|rest| rest.split('/').next());
    let port: u16 = port.and_then(|port| port.parse().ok()).expect("a port");
    let listener = ports::Listening::at(port);
    let stopped = Instant::now();
    run.signals.send(Signal::Interrupt);
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(stopped.elapsed() < Duration::from_secs(5), "{:?}", stopped.elapsed());
    assert!(oauth.item("default/cloudflare").await.is_none());
    let locks: Vec<String> = state_files(&oauth)
        .into_iter()
        .map(|(file, _)| file)
        .filter(|file| file.ends_with(".lock"))
        .collect();
    assert!(locks.is_empty(), "{locks:?}");
    // The listener for the answer of the browser is closed. Its port, which the system chose, can be another test's now.
    assert!(listener.is_shut(), "{port}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_that_cannot_be_remembered_is_said_on_the_terminal_and_the_target_is_up() {
    let oauth = oauth(&["cloudflare"]).await;
    // A folder takes the place of the file of the login, after the store was read and before the login is written.
    let store = oauth.vault();
    let other = "other-value-made-up-01".into();
    store.write("secret", "OTHER_KEY", &other).await.expect("written");
    let place = store.item_path("login", "default/cloudflare").await.expect("a path");
    let how = How {
        plays: false,
        ..How::default()
    };
    let opened = oauth.opened.clone();
    let run = oauth.start_with(how, move |host| {
        host.hooks.open_browser = Some(Arc::new(move |address: &str| {
            lock(&opened).push(address.to_owned());
            std::fs::create_dir_all(&place).expect("the folder");
            play(address);
        }));
    });
    run.ready().await;
    let err = run.err.text();
    let said = "mcp cloudflare the login was not remembered: the file is not a regular file";
    assert!(has_row(&err, said), "{err}");
    assert!(has_row(&err, "mcp UP cloudflare 1 of 1 tool"), "{err}");
    assert!(!audit(&oauth).contains("not remembered"));
    assert!(!oauth.call(issue()).await.0);
    stop(run).await;
}

/// The login of this start gives tokens of 2 seconds, so that they are due after 1; later ones are long.
async fn short_tokens(oauth: &Oauth) -> Running {
    oauth.auth.set("expiresIn", json!(2));
    let run = oauth.start(How::default());
    run.ready().await;
    oauth.auth.set("expiresIn", json!(3600));
    tokio::time::sleep(Duration::from_millis(1300)).await;
    run
}

fn down_lines(err: &str) -> usize {
    let want = "mcp cloudflare DOWN";
    rows(err).iter().filter(|row| row.ends_with(want)).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn while_open_a_call_renews_first_when_due_a_401_renews_once_and_a_refused_renewal_ends_the_login() {
    let oauth = oauth(&["cloudflare"]).await;
    let run = short_tokens(&oauth).await;
    let first = oauth.issued()[0].clone();
    // The token is due: the call renews first, and the new login is written before use.
    assert_eq!(oauth.call(issue()).await, got_issue());
    let second = oauth.issued()[2].clone();
    assert_eq!(oauth.grants(), ["authorization_code", "refresh_token"]);
    assert_eq!(oauth.sent(), [format!("Bearer {second}")]);
    let item = oauth.item("default/cloudflare").await.expect("a login");
    assert_eq!(item["accessToken"], json!(second));
    assert!(!oauth.sent().contains(&format!("Bearer {first}")));
    // A 401 on a call: one renewal, and the call is sent once more with the new token.
    oauth.refuse(&second);
    assert_eq!(oauth.call(issue()).await, got_issue());
    let third = oauth.issued()[4].clone();
    assert_eq!(oauth.grants(), ["authorization_code", "refresh_token", "refresh_token"]);
    assert_eq!(
        oauth.sent()[1..],
        [format!("Bearer {second}"), format!("Bearer {third}")]
    );
    // A refused renewal ends the login: the call gets the fixed text, and one DOWN line says so at once.
    oauth.refuse(&third);
    let refresh = oauth.issued()[5].clone();
    oauth.revoke(&refresh).await;
    assert_eq!(oauth.call(issue()).await, not_available());
    until("the DOWN line", || down_lines(&run.err.text()) == 1).await;
    assert_eq!(oauth.opened().len(), 1, "no browser for the renewal");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_refused_at_a_header_ends_the_login_and_the_request_is_not_sent() {
    let oauth = oauth(&["cloudflare"]).await;
    let run = short_tokens(&oauth).await;
    let refresh = oauth.issued()[1].clone();
    oauth.revoke(&refresh).await;
    let before = oauth.sent().len();
    assert_eq!(oauth.call(issue()).await, not_available());
    let refused = (true, format!("REFUSED (mcp cloudflare): {REFUSED}"));
    assert_eq!(oauth.call(issue()).await, refused);
    assert_eq!(oauth.sent().len(), before);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_403_insufficient_scope_names_the_scopes_and_the_target_stays_up() {
    let oauth = oauth(&["cloudflare"]).await;
    let run = oauth.start(How::default());
    run.ready().await;
    let given: Vec<String> = oauth.issued();
    lock(&oauth.mcp.tokens).short.extend(given);
    let challenge = json!({"scope": "dns.read dns.write"});
    oauth.mcp.set(
        "oauth",
        json!({"authServer": oauth.auth.issuer, "challenge": challenge}),
    );
    let want = "exit code: 1\n--- stderr ---\nthe login does not allow this: the server asks for dns.read dns.write; \
        add them to \"scopes\" and start again";
    assert_eq!(oauth.call(issue()).await, (true, want.to_owned()));
    let kinds = oauth.kinds(None, |_| {});
    let (_, listed) = call(oauth.env(), &kinds, "list_targets", json!({})).await;
    let listed = js::parse(&listed).expect("JSON");
    let target = &listed["targets"][0];
    assert_eq!(
        [&target["name"], &target["state"]],
        [&json!("cloudflare"), &json!("up")]
    );
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewed_token_is_hidden_in_what_the_agent_sees() {
    let oauth = oauth(&["cloudflare"]).await;
    let run = short_tokens(&oauth).await;
    let answer = oauth
        .call(json!({"issue_key": "SHOP-1", "standIn": {"echoAuth": true}}))
        .await;
    let issued = oauth.issued();
    assert_eq!(oauth.grants(), ["authorization_code", "refresh_token"]);
    let want =
        "exit code: 1\n--- stderr ---\nthe MCP server answered with an error: the credential [hidden] is refused";
    assert_eq!(answer.1, want);
    for token in [&issued[0], &issued[2]] {
        assert!(!answer.1.contains(token));
    }
    stop(run).await;
}

/// The forms in which a result can show a token.
fn forms_of(token: &str) -> [String; 4] {
    let written = js::stringify(&token.into());
    let json = written[1..written.len() - 1].to_owned();
    let slashed = json.replace('/', "\\/");
    let signs = json
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    [token.to_owned(), json, slashed, signs]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_renewed_for_a_call_is_hidden_in_its_result_in_every_form_and_never_reaches_the_log() {
    let oauth = oauth(&["cloudflare"]).await;
    // Tokens with characters that JSON and HTML-safe JSON escape.
    oauth.auth.set("accessPrefix", json!("at\"\\/<&"));
    let run = short_tokens(&oauth).await;
    let echo = json!({"issue_key": "SHOP-1", "standIn": {"echoAuthResult": true}});
    let hidden = format!("exit code: 0\n--- stdout ---\n{}", ["Bearer [hidden]"; 4].join("\n"));
    let first = oauth.call(echo.clone()).await;
    assert_eq!(oauth.grants(), ["authorization_code", "refresh_token"]);
    // The server refuses the new token: the call renews on the 401 and sends again.
    let second_token = oauth.issued()[2].clone();
    oauth.refuse(&second_token);
    let second = oauth.call(echo).await;
    assert_eq!(oauth.grants(), ["authorization_code", "refresh_token", "refresh_token"]);
    let sent = oauth.sent();
    let bearer = |at: usize| format!("Bearer {}", oauth.issued()[at]);
    assert_eq!(sent[sent.len() - 3..], [bearer(2), bearer(2), bearer(4)]);
    assert_eq!([&first, &second], [&(false, hidden.clone()), &(false, hidden)]);
    let (out, err) = stop(run).await;
    let access: Vec<String> = oauth
        .issued()
        .into_iter()
        .filter(|token| token.starts_with("at"))
        .collect();
    assert_eq!(access.len(), 3);
    for text in [format!("{}\n{}", first.1, second.1), audit(&oauth), out, err] {
        for token in &access {
            for form in forms_of(token) {
                assert!(!text.contains(&form), "{form}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_part_of_a_login_is_shown_or_written_in_the_clear() {
    let oauth = oauth(&["cloudflare"]).await;
    let run = oauth.start(How::default());
    run.ready().await;
    let first = oauth.issued()[0].clone();
    oauth.refuse(&first);
    assert_eq!(oauth.call(issue()).await, got_issue());
    assert_eq!(oauth.issued().len(), 4, "a renewal on a 401");
    let dir = paths::session_dir(oauth.env()).expect("the folder");
    let session: Vec<String> = ["session.json", "mcp-tools.json", "AGENT.md"]
        .iter()
        .map(|name| std::fs::read_to_string(format!("{dir}/{name}")).expect("a file"))
        .collect();
    let (out, err) = stop(run).await;
    let got = oauth.auth.server.got();
    let value = |text: &str, name: &str| {
        let mut fields = text.split('&').filter_map(|pair| pair.split_once('='));
        fields
            .find(|(field, _)| *field == name)
            .map(|(_, value)| value.to_owned())
    };
    let exchange = got.iter().find(|g| g.path == "/token").expect("the exchange");
    let code = value(&exchange.body, "code").expect("a code");
    let verifier = value(&exchange.body, "code_verifier").expect("a verifier");
    let asked = got
        .iter()
        .find_map(|g| g.path.strip_prefix("/authorize?"))
        .expect("the address");
    let state = value(asked, "state").expect("a state");
    let mut never = oauth.issued();
    never.extend([code, verifier]);
    let all = lines(&err);
    let address: Vec<&String> = all.iter().filter(|line| is_address(&oauth, line)).collect();
    assert_eq!(address.len(), 1);
    assert_eq!(oauth.opened(), [address[0].clone()]);
    assert!(never.iter().all(|value| !address[0].contains(value)));
    assert!(address[0].contains(&state));
    let vault: Vec<(String, String)> = state_files(&oauth)
        .into_iter()
        .filter(|(file, _)| file.contains("/vault/"))
        .collect();
    assert!(
        vault.iter().any(|(file, _)| file.ends_with("/vault/clients.json")),
        "{vault:?}"
    );
    let rest: Vec<&str> = all
        .iter()
        .filter(|line| !is_address(&oauth, line))
        .map(String::as_str)
        .collect();
    let mut places = vec![out, rest.join("\n"), audit(&oauth)];
    places.extend(session);
    places.extend(vault.into_iter().map(|(_, text)| text));
    never.push(state);
    for text in places {
        for value in &never {
            assert!(!text.contains(value), "a part of the login: {text:.200}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_targets_with_the_same_url_are_two_logins_and_a_changed_url_makes_a_new_login() {
    let oauth = oauth(&["cloudflare", "cloudflare2"]).await;
    let run = oauth.start(How::default());
    run.ready().await;
    assert_eq!(oauth.opened().len(), 2);
    stop(run).await;
    let one = oauth.item("default/cloudflare").await.expect("one");
    let two = oauth.item("default/cloudflare2").await.expect("two");
    assert_ne!(one["accessToken"], two["accessToken"]);
    assert_eq!(one["url"], two["url"]);
    // The same name with the url of another MCP server of the same authorization server.
    let moved = server_of(&oauth.auth, &oauth.refused, json!({})).await;
    let cloudflare = oauth.target("cloudflare", json!({"url": moved.url}));
    oauth.inventory(
        None,
        &json!({"mcp": [cloudflare, oauth.target("cloudflare2", json!({}))]}),
    );
    let run = oauth.start(How::default());
    run.ready().await;
    assert_eq!(oauth.opened().len(), 3);
    let now = oauth.item("default/cloudflare").await.expect("now");
    assert_eq!(now["url"], json!(moved.url));
    let old = format!("Bearer {}", js::to_text(&one["accessToken"]));
    assert!(!moved.requests().iter().any(|r| r.header("authorization") == Some(&old)));
    assert_eq!(oauth.item("default/cloudflare2").await.expect("two"), two);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remembered_login_that_the_server_refuses_leads_to_a_new_login_or_to_not_logged_in() {
    let oauth = oauth(&["cloudflare"]).await;
    oauth.logged_in().await;
    // The renewal is refused: the long token was taken back.
    let issued = oauth.issued();
    let (old_access, old_refresh) = (issued[0].clone(), issued[1].clone());
    oauth.revoke(&old_refresh).await;
    oauth.refuse(&old_access);
    let err = skipped(oauth.start(no_terminal())).await;
    assert!(skipped_row(&err, NOT_LOGGED_IN), "{err}");
    assert_eq!(oauth.opened().len(), 1);

    let run = oauth.start(How::default());
    run.ready().await;
    assert_eq!(oauth.opened().len(), 2);
    assert!(has_row(&run.err.text(), "mcp cloudflare logged in"));
    // The texts of the refused login stay hidden after the new one.
    let answer = oauth
        .call(json!({"issue_key": format!("{old_access} {old_refresh}")}))
        .await;
    let want = "exit code: 0\n--- stdout ---\ncalled get_issue with {\"issue_key\":\"[hidden] [hidden]\"}";
    assert_eq!(answer, (false, want.to_owned()));
    stop(run).await;
    let issued = oauth.issued();
    let fresh = issued[issued.len() - 2].clone();
    let item = oauth.item("default/cloudflare").await.expect("a login");
    assert_eq!(item["accessToken"], json!(fresh));

    // A renewal that works but whose token the server still refuses: also a new login in the browser.
    let logged_in = Arc::new(AtomicBool::new(false));
    let (given, open) = (oauth.auth.giver(), logged_in.clone());
    lock(&oauth.mcp.tokens).accept = Some(Box::new(move |token: &str| {
        open.load(Ordering::SeqCst) && given().iter().any(|one| one == token)
    }));
    let opened = oauth.opened.clone();
    let run = oauth.start_with(How::default(), move |host| {
        host.hooks.open_browser = Some(Arc::new(move |address: &str| {
            lock(&opened).push(address.to_owned());
            logged_in.store(true, Ordering::SeqCst);
            play(address);
        }));
    });
    run.ready().await;
    assert_eq!(oauth.opened().len(), 3);
    assert!(oauth.grants().iter().any(|grant| grant == "refresh_token"));
    stop(run).await;
}

/// The bytes of the stored item of the login, as the file holds them.
async fn item_bytes(oauth: &Oauth) -> Vec<u8> {
    let place = oauth.vault().item_path("login", "default/cloudflare").await;
    std::fs::read(place.expect("a path")).expect("the item")
}

fn login_requests(oauth: &Oauth) -> usize {
    let paths = oauth.auth.paths().into_iter();
    paths.filter(|path| path == "/register" || path == "/authorize").count()
}

fn due(terminal: bool) -> How {
    How {
        terminal,
        renew_before: Some(TWO_HOURS),
        ..How::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_that_fails_without_a_refusal_at_start_skips_the_target_no_browser_the_login_kept() {
    let oauth = oauth(&["cloudflare"]).await;
    oauth.logged_in().await;
    let before = item_bytes(&oauth).await;
    let asked = login_requests(&oauth);
    // The short token is due, the token address answers 503, and the MCP server refuses the old token.
    oauth.auth.set("tokenStatus", json!(503));
    let first = oauth.issued()[0].clone();
    oauth.refuse(&first);
    for terminal in [false, true] {
        let err = skipped(oauth.start(due(terminal))).await;
        let why = format!("{NOT_RENEWED} the token address answered HTTP 503");
        assert!(skipped_row(&err, &why), "{err}");
        for word in [NOT_LOGGED_IN, SAY_OPEN, PASTE] {
            assert!(!err.contains(word), "{word}: {err}");
        }
        assert_eq!(oauth.opened().len(), 1);
        assert_eq!(item_bytes(&oauth).await, before);
        assert_eq!(login_requests(&oauth), asked);
    }
    // The token address works again: the next start renews, the target is UP, and no browser opens.
    oauth.auth.set("tokenStatus", Value::Null);
    let run = oauth.start(due(true));
    run.ready().await;
    assert!(has_row(&run.err.text(), "mcp UP cloudflare 1 of 1 tool"));
    assert_eq!(oauth.opened().len(), 1);
    assert_eq!(oauth.grants().last().map(String::as_str), Some("refresh_token"));
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_address_out_of_reach_at_start_is_said_as_such() {
    let oauth = oauth(&["cloudflare"]).await;
    oauth.logged_in().await;
    let first = oauth.issued()[0].clone();
    oauth.refuse(&first);
    *lock(&oauth.fetch.out_of_reach) = Some(format!("{}/token", oauth.auth.base));
    let err = skipped(oauth.start(due(false))).await;
    let why = format!("{NOT_RENEWED} a server of the login could not be reached");
    assert!(skipped_row(&err, &why), "{err}");
    assert_eq!(oauth.opened().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_that_works_and_a_401_that_stays_is_not_logged_in_without_a_terminal() {
    let oauth = oauth(&["cloudflare"]).await;
    oauth.logged_in().await;
    lock(&oauth.mcp.tokens).accept = Some(Box::new(|_| false));
    let err = skipped(oauth.start(due(false))).await;
    assert!(skipped_row(&err, NOT_LOGGED_IN), "{err}");
    assert!(oauth.grants().iter().any(|grant| grant == "refresh_token"));
    assert_eq!(oauth.opened().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lock_of_another_live_process_at_start_skips_the_target_with_the_reason_of_the_renewal() {
    let oauth = oauth(&["cloudflare"]).await;
    oauth.logged_in().await;
    let place = oauth.vault().item_path("login", "default/cloudflare").await;
    let file = format!("{}.lock", place.expect("a path"));
    let held = format!(
        "{} {}\n",
        std::process::id(),
        ksp_base::time::iso_string(ksp_base::time::now_ms())
    );
    std::fs::write(&file, &held).expect("the lock");
    let before = oauth.mcp.requests().len();
    // The lock is waited for longer than the connect may take: the header of the connect is never ready.
    let how = How {
        adjust: |mcp: &mut McpKind| {
            mcp.limits.login.lock_wait = Duration::from_millis(1500);
            mcp.limits.connect = Duration::from_millis(500);
        },
        ..due(false)
    };
    let err = skipped(oauth.start(how)).await;
    let why = format!("{NOT_RENEWED} the lock of the login cannot be taken");
    assert!(skipped_row(&err, &why), "{err}");
    assert!(!err.contains("did not answer"), "{err}");
    // The renewal still waiting in the header ends too; nothing with a login reached the MCP server.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let after = oauth.mcp.requests().split_off(before);
    assert!(after.iter().all(|r| r.header("authorization").is_none()));
    assert_eq!(std::fs::read_to_string(&file).expect("the lock"), held);
    assert_eq!(oauth.opened().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_that_failed_and_then_a_refused_one_end_the_login() {
    let oauth = oauth(&["cloudflare"]).await;
    oauth.logged_in().await;
    let first = oauth.issued()[0].clone();
    oauth.refuse(&first);
    // Each start: the first renewal gets 503, the next one is refused.
    let script = [(503, "server_error"), (400, "invalid_grant")];
    oauth.auth.renewals(&script);
    let before = oauth.grants().len();
    let err = skipped(oauth.start(due(false))).await;
    assert_eq!(oauth.grants().len() - before, 2);
    assert!(skipped_row(&err, NOT_LOGGED_IN), "{err}");
    assert_eq!(oauth.opened().len(), 1);
    oauth.auth.renewals(&script);
    let run = oauth.start(due(true));
    run.ready().await;
    assert_eq!(oauth.opened().len(), 2);
    assert!(!run.err.text().contains(NOT_RENEWED));
    stop(run).await;
}

/// Two targets of one server, remembered; the server refuses the short token of cloudflare and the authorization
/// server its long one, so that the call that meets it refuses the login.
struct RefusedOpen {
    oauth: Oauth,
    run: Running,
    session: Value,
    cloudflare: Value,
    jira: Value,
}

async fn refused_while_open(adjust: fn(&mut McpKind)) -> RefusedOpen {
    let oauth = oauth(&["cloudflare", "jira"]).await;
    oauth.logged_in().await;
    let how = How {
        adjust,
        ..How::default()
    };
    let run = oauth.start(how);
    run.ready().await;
    let cloudflare = oauth.item("default/cloudflare").await.expect("a login");
    let jira = oauth.item("default/jira").await.expect("a login");
    let session = oauth.world.session().expect("the session");
    // The long token first: a health check between the two would renew with it.
    oauth.revoke(&js::to_text(&cloudflare["refreshToken"])).await;
    oauth.refuse(&js::to_text(&cloudflare["accessToken"]));
    // A health check can meet the refusal before this call does: the call is then refused as of a target that is down.
    let got = oauth.call(issue()).await;
    let down = (true, format!("REFUSED (mcp cloudflare): {REFUSED}"));
    assert!(got == not_available() || got == down, "{got:?}");
    RefusedOpen {
        oauth,
        run,
        session,
        cloudflare,
        jira,
    }
}

fn with_token(oauth: &Oauth, item: &Value) -> usize {
    let bearer = format!("Bearer {}", js::to_text(&item["accessToken"]));
    let all = oauth.mcp.requests().into_iter();
    all.filter(|r| r.header("authorization") == Some(&bearer)).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_refused_while_open_gives_one_down_line_a_down_record_and_later_calls_refused_at_once() {
    let RefusedOpen {
        oauth,
        run,
        session,
        cloudflare,
        ..
    } = refused_while_open(|_| {}).await;
    until("the DOWN line", || down_lines(&run.err.text()) == 1).await;
    let mut expected = session.clone();
    expected["targets"][0]["state"] = json!("down");
    expected["targets"][0]["reason"] = json!(ENDED);
    until("the record", || oauth.world.session().as_ref() == Some(&expected)).await;
    let sent = with_token(&oauth, &cloudflare);
    let refused = (true, format!("REFUSED (mcp cloudflare): {REFUSED}"));
    for _ in 0..2 {
        assert_eq!(oauth.call(issue()).await, refused);
    }
    assert_eq!(with_token(&oauth, &cloudflare), sent);
    let reasons: Vec<String> = entries(oauth.env(), "call")
        .iter()
        .filter(|e| e["short"] == "target down")
        .map(|e| js::to_text(&e["reason"]))
        .collect();
    assert_eq!(reasons, [ENDED, ENDED]);
    let down = entries(oauth.env(), "target_down");
    assert_eq!(down.iter().filter(|e| e["target"] == "cloudflare").count(), 1);
    let (out, err) = stop(run).await;
    assert_eq!(down_lines(&err), 1);
    for token in oauth.issued() {
        for text in [&err, &out, &js::stringify(&expected), &audit(&oauth)] {
            assert!(!text.contains(&token));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_login_is_refused_nothing_is_renewed_asked_opened_or_read_through_three_health_rounds() {
    let RefusedOpen {
        oauth,
        run,
        cloudflare,
        jira,
        ..
    } = refused_while_open(|mcp| mcp.limits.ping_every = Duration::ZERO).await;
    until("the DOWN line", || down_lines(&run.err.text()) == 1).await;
    let grants = oauth.grants().len();
    let store = oauth.world.folder.read("keychain/log").lines().count();
    let opened = oauth.opened().len();
    let sent = with_token(&oauth, &cloudflare);
    let from = with_token(&oauth, &jira);
    until("three more health rounds", || with_token(&oauth, &jira) >= from + 3).await;
    assert_eq!(
        with_token(&oauth, &cloudflare),
        sent,
        "nothing more reached the server for cloudflare"
    );
    assert_eq!(oauth.grants().len(), grants, "the token address saw no new request");
    assert_eq!(
        oauth.world.folder.read("keychain/log").lines().count(),
        store,
        "the store was not used"
    );
    assert_eq!(oauth.opened().len(), opened);
    let err = run.err.text();
    assert!(has_row(&err, "mcp UP cloudflare 1 of 1 tool"), "{err}");
    let down = rows(&err)
        .iter()
        .filter(|row| row.ends_with(" DOWN") && row.contains("cloudflare"))
        .count();
    assert_eq!(down, 1, "{err}");
    stop(run).await;
    assert_eq!(oauth.grants().len(), grants);
}
