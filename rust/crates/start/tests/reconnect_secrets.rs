//! test/reconnect-secrets.test.js: the credential of a reconnect, looked up fresh, through start itself with the
//! stand-in kinds `agn` and `agt`, a terminal on fake streams and a real store.
//!
//! The store of a start is that of the platform it runs on. The cases of the module `passphrase` are Linux only: they
//! are about a store that a passphrase locks, and on a Mac the keychain takes its place, which has none. The others run
//! on both.

#[path = "support/fake.rs"]
mod fake;
#[cfg(target_os = "linux")]
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[cfg(target_os = "linux")]
#[path = "../../mcpkind/tests/common/mcp.rs"]
mod mcp;
#[path = "reconnect_support/mod.rs"]
mod reconnect;
#[path = "support/session.rs"]
mod session;
mod support;
#[cfg(target_os = "linux")]
#[path = "support/term.rs"]
mod term;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ksp_base::traits::Kinds;
use ksp_base::{Env, js};
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::Named;
use ksp_wire::control::Asked;
use reconnect::again::{Control, lock};
use reconnect::tty::Tty;
use reconnect::*;
use serde_json::{Value, json};
use session::{Running, World};

const NAME: &str = "CLOUDFLARE_API_TOKEN";
const BUS: &str = "unix:path=/run/user/1000/bus";
const T16: &str = "passphrase of the ksproxy store (hidden): ";
const PASSPHRASE: &str = "pass-phrase-q7w3";
const SECRET_QUESTION: &str = "(hidden, Enter to skip)";

// The command of the inventory, steered by its environment (test/fixtures/fake-secret-cmd.js).
const COMMAND: &str = r#"#!/bin/sh
[ -n "$FAKE_SECRET_STDIN_FILE" ] && { if [ /dev/stdin -ef /dev/null ]; then echo null; else echo other; fi > "$FAKE_SECRET_STDIN_FILE"; }
if [ -n "$FAKE_SECRET_OUT_FILE" ]; then cat "$FAKE_SECRET_OUT_FILE"; else printf '%s' "$FAKE_SECRET_OUT"; fi
echo asked >&2
exit "${FAKE_SECRET_EXIT:-0}"
"#;

struct Set {
    // Read by the cases of Linux.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    world: World,
    env: Env,
    made: Arc<Control>,
    kinds: Arc<Kinds>,
}

// `makeWorld` with these agn targets; `more` are further keys of the inventory, `commands` the names that run the command.
fn set(targets: Value, mut more: Value, commands: &[&str], vars: &[(&str, &str)]) -> Set {
    let world = world(targets, json!({}));
    let command = world.folder.script("secret-command", COMMAND);
    if !commands.is_empty() {
        let secrets = commands
            .iter()
            .map(|name| ((*name).to_owned(), json!({"command": [command]})));
        more["secrets"] = Value::Object(secrets.collect());
    }
    let file = world.folder.at("c/inventory.json");
    let mut inventory = js::parse(&std::fs::read_to_string(&file).expect("the inventory")).expect("JSON");
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        inventory[&key] = value;
    }
    std::fs::write(&file, js::stringify(&inventory)).expect("written");
    let mut env = environment(&world, vars);
    let stand = |name: &str| format!("{}/../secrets/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"));
    env.insert("KSPROXY_SECRET_TOOL".into(), stand("fake-secret-tool.sh"));
    env.insert("KSPROXY_SECURITY".into(), stand("fake-security.sh"));
    env.insert("FAKE_KEYCHAIN".into(), world.folder.at("keychain"));
    std::fs::create_dir_all(world.folder.at("keychain")).expect("the folder");
    let made = Arc::new(Control::default());
    let kinds = kinds(&made);
    Set {
        world,
        env,
        made,
        kinds,
    }
}

impl Set {
    // A second object of the store, as `ksproxy secrets set` uses one: it types the passphrase when it is asked.
    async fn remember(&self, keychain: bool, name: &str, value: &str) {
        self.keep(keychain, "secret", name, &value.into()).await;
    }

    async fn keep(&self, keychain: bool, kind: &str, name: &str, value: &Value) {
        let tty = Tty::new(true);
        *lock(&tty.enter_at) = None;
        for _ in 0..3 {
            tty.types(&format!("{PASSPHRASE}\r"));
        }
        let err: Arc<support::Kept> = Arc::default();
        let terminal = tty.terminal(err, ksp_start::signals::ProcessSignals::listen().expect("listen"));
        let mut env = self.env.clone();
        if keychain {
            env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
        }
        let settings = Settings {
            // The keychain is that of the machine; only Linux has the passphrase store beside it.
            platform: if cfg!(target_os = "macos") { "darwin" } else { "linux" },
            scrypt: Numbers { n: 1024, r: 8, p: 1 },
            ..Settings::default()
        };
        let store = VaultAccess::with(env, terminal, settings).expect("a store");
        store.write(kind, name, value).await.expect("written");
    }

    // `begin`: start with a terminal on a fake TTY; a question for a secret at its begin is answered with Enter.
    async fn begin(&self, is_tty: bool, keychain: bool, options: StartOptions) -> (Running, Arc<Tty>) {
        self.begin_with(is_tty, keychain, options, |_| {}).await
    }

    async fn begin_with(
        &self,
        is_tty: bool,
        keychain: bool,
        options: StartOptions,
        adjust: impl FnOnce(&mut Host),
    ) -> (Running, Arc<Tty>) {
        let tty = Tty::new(is_tty);
        *lock(&tty.enter_at) = Some(SECRET_QUESTION);
        let mut env = self.env.clone();
        if keychain {
            env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
        }
        let (kinds, used) = (self.kinds.clone(), tty.clone());
        let run = session::run(&env, options, move |host| {
            host.kinds = kinds;
            host.limits.follow = Duration::from_millis(50);
            host.limits.opening_ms = 600_000;
            host.limits.reconnect_stop = Duration::from_secs(20);
            host.terminal = Some(used.terminal(host.io.stderr.clone(), host.signals.clone()));
            adjust(host);
        });
        ready_all(&run, &self.env).await;
        tty.ready.store(true, Ordering::SeqCst);
        (run, tty)
    }

    fn lengths(&self, name: &str) -> Vec<usize> {
        let lengths = lock(&self.made.secret_lengths);
        lengths.iter().filter(|s| s.0 == name).map(|s| s.1).collect()
    }
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn needing(name: &str, token_env: &str) -> Value {
    let mut one = target(name);
    one["tokenEnv"] = token_env.into();
    one["needs"] = true.into();
    one
}

fn skipped(name: &str, why: &str, mut said: Vec<Said>) -> (Vec<Said>, Asked) {
    said.push(line(&format!("agn {name} SKIPPED {why}")));
    (said, Asked::End(false))
}

fn count(run: &Running, text: &str) -> usize {
    run.err.text().matches(text).count()
}

// The raw mode of the terminal ends with off: it is never left raw.
fn raw_off(tty: &Tty) {
    assert!(!tty.raw.load(Ordering::SeqCst), "raw mode is off");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_variable_has_at_a_reconnect_the_value_it_had_when_start_began() {
    let targets = json!([needing("a1", NAME), needing("a2", "AGN_OTHER_TOKEN")]);
    let set = set(
        targets,
        json!({}),
        &[],
        &[(NAME, "good-value"), ("AGN_OTHER_TOKEN", "good-value")],
    );
    // Only a1 is selected: a2 and its variable are not part of the session.
    let options = StartOptions {
        named: Named {
            kinds: [("agn".to_owned(), vec!["a1".to_owned()])].into(),
            ports: None,
        },
        ..StartOptions::default()
    };
    let (run, _tty) = set.begin(false, false, options).await;
    assert_eq!(reconnect(&set.env, "a1").await, up("a1"));
    assert_eq!(set.lengths("a1"), [10, 10]);
    let not_part = vec![Said::Error("a2 is not part of the running session".into())];
    assert_eq!(reconnect(&set.env, "a2").await, (not_part, Asked::End(false)));
    assert!(set.lengths("a2").is_empty());
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_again_at_a_reconnect_without_the_terminal_and_its_new_value_opens_the_target() {
    let made = fake::Folder::new();
    let (value, stdin) = (made.at("value"), made.at("stdin"));
    std::fs::write(&value, "bad-value").expect("written");
    let vars = [
        ("FAKE_SECRET_OUT_FILE", value.as_str()),
        ("FAKE_SECRET_STDIN_FILE", stdin.as_str()),
    ];
    let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[NAME], &vars);
    let (run, tty) = set.begin(true, false, all()).await;
    assert!(
        has_row(&run.err.text(), "agn SKIPPED a1 the a1 box the token was refused"),
        "{}",
        run.err.text()
    );
    assert!(std::fs::metadata(&stdin).is_ok(), "the command ran at start");
    std::fs::remove_file(&stdin).expect("removed");
    std::fs::write(&value, "good-value").expect("written");
    let raws = tty.raws.load(Ordering::SeqCst);
    assert_eq!(reconnect(&set.env, "a1").await, up("a1"));
    assert_eq!(made.read("stdin"), "null\n", "its input is /dev/null");
    assert_eq!(tty.raws.load(Ordering::SeqCst), raws, "the terminal was not touched");
    assert_eq!(count(&run, SECRET_QUESTION), 0, "no question for a secret");
    assert_eq!(set.lengths("a1"), [9, 10]);
    raw_off(&tty);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_exits_3_at_a_reconnect_gives_its_text() {
    let made = fake::Folder::new();
    let stdin = made.at("stdin");
    let vars = [("FAKE_SECRET_EXIT", "3"), ("FAKE_SECRET_STDIN_FILE", stdin.as_str())];
    let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[NAME], &vars);
    let (run, _tty) = set.begin(true, false, all()).await;
    let why = format!("{NAME}: the command failed (exit code 3)");
    assert!(run.err.text().contains(&why), "{}", run.err.text());
    std::fs::remove_file(&stdin).expect("removed");
    assert_eq!(reconnect(&set.env, "a1").await, skipped("a1", &why, Vec::new()));
    assert!(std::fs::metadata(&stdin).is_ok(), "the command ran again");
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_value_remembered_after_the_begin_opens_at_a_reconnect_and_a_keychain_asks_nothing() {
    let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[], &[]);
    set.remember(true, NAME, "bad-value").await;
    let (run, tty) = set.begin(true, true, all()).await;
    assert!(
        has_row(&run.err.text(), "agn SKIPPED a1 the a1 box the token was refused"),
        "{}",
        run.err.text()
    );
    set.remember(true, NAME, "good-value").await;
    assert_eq!(reconnect(&set.env, "a1").await, up("a1"));
    assert_eq!((count(&run, T16), count(&run, SECRET_QUESTION)), (0, 0));
    raw_off(&tty);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_nothing_gives_is_not_set_at_a_reconnect_and_nothing_is_asked() {
    let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[], &[]);
    let (run, tty) = set.begin(true, false, all()).await;
    assert_eq!(count(&run, SECRET_QUESTION), 1, "start asked once, at its begin");
    let raws = tty.raws.load(Ordering::SeqCst);
    let want = skipped("a1", &format!("{NAME} is not set"), Vec::new());
    assert_eq!(reconnect(&set.env, "a1").await, want);
    assert_eq!(count(&run, SECRET_QUESTION), 1, "no question at the reconnect");
    assert_eq!(tty.raws.load(Ordering::SeqCst), raws, "the terminal was not touched");
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_runs_no_command_of_another_target_and_asks_nothing_for_it() {
    let made = fake::Folder::new();
    let stdin = made.at("stdin");
    let vars = [
        (NAME, "good-value"),
        ("FAKE_SECRET_OUT", "cmd-value-k4"),
        ("FAKE_SECRET_STDIN_FILE", stdin.as_str()),
    ];
    let mut other = target("a2");
    other["tokenEnv"] = "AGN_CMD_TOKEN".into();
    let set = set(
        json!([needing("a1", NAME), other]),
        json!({}),
        &["AGN_CMD_TOKEN"],
        &vars,
    );
    let (run, _tty) = set.begin(true, false, all()).await;
    std::fs::remove_file(&stdin).expect("removed");
    assert_eq!(reconnect(&set.env, "a1").await, up("a1"));
    assert!(std::fs::metadata(&stdin).is_err(), "the command of a2 did not run");
    assert_eq!(set.lengths("a2"), ["cmd-value-k4".len()]);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_whose_new_value_is_short_says_up_alone() {
    let made = fake::Folder::new();
    let value = made.at("value");
    std::fs::write(&value, "bad-value").expect("written");
    let set = set(
        json!([needing("a1", NAME), target("a2")]),
        json!({}),
        &[NAME],
        &[("FAKE_SECRET_OUT_FILE", &value)],
    );
    let (run, _tty) = set.begin(false, false, all()).await;
    assert!(
        has_row(&run.err.text(), "agn SKIPPED a1 the a1 box the token was refused"),
        "{}",
        run.err.text()
    );
    assert!(!run.err.text().contains("shorter than 8"));
    let short = "sv-4kq";
    std::fs::write(&value, short).expect("written");
    *lock(&set.made.good) = short.into();
    let from = run.err.text().len();
    let (code, out, err) = command(&set.kinds, &set.env, None, &["a1"]).await;
    assert_eq!((code, out.as_str(), err.as_str()), (Ok(0), "agn a1 UP\n", ""));
    // The terminal of start says UP, and no warning.
    assert_eq!(
        rows(&run.err.text()[from..]).last().map(String::as_str),
        Some("agn a1 UP the a1 box, 1 rule")
    );
    assert_eq!(set.lengths("a1"), [9, short.len()]);
    // The next reconnect with a value that is not short sends nothing more than its result.
    std::fs::write(&value, "good-value").expect("written");
    *lock(&set.made.good) = "good-value".into();
    assert_eq!(reconnect(&set.env, "a1").await, up("a1"));
    assert!(!format!("{out}{err}").contains(short));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_value_that_is_refused_gets_no_warning() {
    let made = fake::Folder::new();
    let value = made.at("value");
    std::fs::write(&value, "sv-4kq").expect("written");
    let set = set(
        json!([needing("a1", NAME), target("a2")]),
        json!({}),
        &[NAME],
        &[("FAKE_SECRET_OUT_FILE", &value)],
    );
    let (run, _tty) = set.begin(false, false, all()).await;
    assert_eq!(
        reconnect(&set.env, "a1").await,
        skipped("a1", "the token was refused", Vec::new())
    );
    assert!(!run.err.text().contains("shorter than 8"));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[cfg(target_os = "linux")]
mod passphrase {
    use std::sync::Mutex;

    use super::*;
    use crate::term::{Term, env_of, launch_many, plain, project};
    use crate::{http, mcp};
    use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
    use ksp_base::paths;
    use ksp_base::traits::Boxed;
    use ksp_mcpkind::kind::McpKind;
    use ksp_secrets::vault_access::WRONG_PASSPHRASE;
    use ksp_start::signals::Signal;
    use std::sync::atomic::AtomicBool;

    const C9: &str = "waiting for the passphrase of the store in the terminal of start";
    const C10: &str = "the store is locked in the running start: stop start and start it again";
    fn waited() -> Said {
        Said::Other("wait".into())
    }

    fn waited_then_up(name: &str) -> (Vec<Said>, Asked) {
        (vec![waited(), line(&format!("agn {name} UP"))], Asked::End(true))
    }

    async fn questions(run: &Running, wanted: usize) {
        until("a passphrase question", || count(run, T16) >= wanted).await;
    }

    fn asking(env: &Env, name: &str) -> tokio::task::JoinHandle<(Vec<Said>, Asked)> {
        let (env, name) = (env.clone(), name.to_owned());
        tokio::spawn(async move { reconnect(&env, &name).await })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_passphrase_is_asked_in_the_terminal_of_start_and_the_store_stays_unlocked() {
        let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[], &[]);
        let (run, tty) = set.begin(true, false, all()).await;
        // The passphrase store is made after start began, with the value.
        set.remember(false, NAME, "good-value").await;
        // The wait reaches the command while the question is still open.
        let socket = paths::control_socket_path(&set.env).expect("the socket");
        let (told, mut hear) = tokio::sync::mpsc::unbounded_channel();
        let going = tokio::spawn(async move {
            ksp_wire::control::ask_control(&socket, "a1", |message| told.send(message).is_ok()).await
        });
        let first = tokio::time::timeout(Duration::from_secs(60), hear.recv())
            .await
            .expect("a message");
        assert!(matches!(first, Some(ksp_wire::control::Message::Wait)));
        questions(&run, 1).await;
        tty.types(&format!("{PASSPHRASE}\r"));
        assert_eq!(going.await.expect("the request"), Asked::End(true));
        let rest: Vec<String> = std::iter::from_fn(|| hear.try_recv().ok())
            .filter_map(|message| match message {
                ksp_wire::control::Message::Line(line) => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(rest, ["agn a1 UP"]);
        raw_off(&tty);
        // The store stays unlocked for this start: the next reconnect asks nothing and sends no wait.
        assert_eq!(reconnect(&set.env, "a1").await, up("a1"));
        assert_eq!(count(&run, T16), 1);
        assert_eq!(run.stop().await.0, Ok(0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_a_terminal_a_locked_store_is_said_with_no_wait() {
        let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[], &[]);
        let (run, _tty) = set.begin(false, false, all()).await;
        set.remember(false, NAME, "good-value").await;
        for _ in 0..2 {
            assert_eq!(reconnect(&set.env, "a1").await, skipped("a1", C10, Vec::new()));
        }
        assert_eq!(count(&run, T16), 0);
        assert_eq!(run.stop().await.0, Ok(0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn three_wrong_answers_lock_the_store_and_the_next_reconnect_asks_again() {
        let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[], &[]);
        let (run, tty) = set.begin(true, false, all()).await;
        set.remember(false, NAME, "good-value").await;
        let going = asking(&set.env, "a1");
        for i in 1..=3 {
            questions(&run, i).await;
            tty.types(&format!("wrong-{i}\r"));
        }
        let locked = skipped("a1", "the store is locked", vec![waited()]);
        assert_eq!(going.await.expect("the request"), locked);
        assert_eq!(count(&run, WRONG_PASSPHRASE), 3);
        raw_off(&tty);
        let again = asking(&set.env, "a1");
        questions(&run, 4).await;
        tty.types(&format!("{PASSPHRASE}\r"));
        assert_eq!(again.await.expect("the request"), waited_then_up("a1"));
        raw_off(&tty);
        assert_eq!(run.stop().await.0, Ok(0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_ctrl_c_at_the_passphrase_cancels_only_the_question() {
        let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[], &[]);
        let (run, tty) = set.begin(true, false, all()).await;
        set.remember(false, NAME, "good-value").await;
        let going = asking(&set.env, "a1");
        questions(&run, 1).await;
        tty.types("\u{3}");
        let locked = skipped("a1", "the store is locked", vec![waited()]);
        assert_eq!(going.await.expect("the request"), locked);
        assert_eq!(tty.interrupts.load(Ordering::SeqCst), 0, "no SIGINT");
        assert!(!run.err.text().contains("CLOSING"));
        raw_off(&tty);
        let answer = ask(&set.env, "a2").await;
        assert_eq!(
            answer.text,
            format!("exit code: 0\n--- stdout ---\na2 reached {}", set.made.nonce("a2"))
        );
        // The cancelled question is forgotten at the next reconnect, which asks again.
        let again = asking(&set.env, "a1");
        questions(&run, 2).await;
        tty.types(&format!("{PASSPHRASE}\r"));
        assert_eq!(again.await.expect("the request"), waited_then_up("a1"));
        assert_eq!(run.stop().await.0, Ok(0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_ends_a_passphrase_question_of_a_reconnect_at_once() {
        let set = set(json!([needing("a1", NAME), target("a2")]), json!({}), &[], &[]);
        let (run, tty) = set.begin(true, false, all()).await;
        set.remember(false, NAME, "good-value").await;
        let going = asking(&set.env, "a1");
        questions(&run, 1).await;
        let from = std::time::Instant::now();
        run.signals.send(Signal::Terminate);
        let (code, _, err) = run.ended().await;
        assert_eq!(code, Ok(0));
        // Well within the wait of the stop for the reconnects, which is 20 s here.
        assert!(from.elapsed() < Duration::from_secs(15), "{:?}", from.elapsed());
        let (said, ended) = going.await.expect("the request");
        // The command gets the wait and nothing more: the reconnect that the stop cut reaches no command.
        assert_eq!(said, [waited()]);
        assert_eq!(ended, Asked::Closed);
        raw_off(&tty);
        assert!(rows(&err).last().is_some_and(|row| row.contains("CLOSED")), "{err}");
        let sorted = |list: &std::sync::Mutex<Vec<(String, String)>>| {
            let mut nonces: Vec<String> = lock(list).iter().map(|o| o.1.clone()).collect();
            nonces.sort();
            nonces
        };
        assert_eq!(
            sorted(&set.made.closed),
            sorted(&set.made.opened),
            "every entry opened was closed"
        );
        let sockets = paths::socket_dir(&set.env).expect("the folder");
        assert_eq!(
            std::fs::read_dir(sockets).expect("the folder").count(),
            0,
            "no socket file is left"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_target_that_needs_two_names_from_the_store_gets_one_wait_and_one_question() {
        let set = set(json!([target("a2")]), json!({"agt": [needing("t1", NAME)]}), &[], &[]);
        let (run, tty) = set.begin(true, false, all()).await;
        set.remember(false, NAME, "good-value").await;
        set.remember(false, "AGN_OTHER_TOKEN", "other-value").await;
        let going = asking(&set.env, "t1");
        questions(&run, 1).await;
        tty.types(&format!("{PASSPHRASE}\r"));
        let want = (vec![waited(), line("agt t1 UP")], Asked::End(true));
        assert_eq!(going.await.expect("the request"), want);
        assert_eq!(count(&run, T16), 1);
        assert_eq!(run.stop().await.0, Ok(0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_reconnects_from_a_locked_store_get_one_question_that_answers_both() {
        for ctrl_c in [false, true] {
            let targets = json!([needing("a1", NAME), needing("a3", "AGN_OTHER_TOKEN"), target("a2")]);
            let set = set(targets, json!({}), &[], &[]);
            let (run, tty) = set.begin(true, false, all()).await;
            set.remember(false, NAME, "good-value").await;
            set.remember(false, "AGN_OTHER_TOKEN", "good-value").await;
            // Each command is told to wait once its reconnect has come to the store. Before that the answer of the one
            // question is not for it: it would ask one of its own, as in Node.
            let waiting = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let asking = |name: &'static str| {
                let (env, waiting) = (set.env.clone(), waiting.clone());
                tokio::spawn(async move {
                    control_telling(&env, name, |message| {
                        if matches!(message, ksp_wire::control::Message::Wait) {
                            waiting.fetch_add(1, Ordering::SeqCst);
                        }
                    })
                    .await
                })
            };
            let (first, second) = (asking("a1"), asking("a3"));
            questions(&run, 1).await;
            until("both reconnects", || waiting.load(Ordering::SeqCst) == 2).await;
            tty.types(&if ctrl_c {
                "\u{3}".to_owned()
            } else {
                format!("{PASSPHRASE}\r")
            });
            let answers = [first.await.expect("the request"), second.await.expect("the request")];
            assert_eq!(count(&run, T16), 1, "one question");
            let want = ["a1", "a3"].map(|name| match ctrl_c {
                true => skipped(name, "the store is locked", vec![waited()]),
                false => waited_then_up(name),
            });
            assert_eq!(answers, want);
            assert_eq!(tty.interrupts.load(Ordering::SeqCst), 0);
            assert!(!run.err.text().contains("CLOSING"));
            raw_off(&tty);
            assert_eq!(run.stop().await.0, Ok(0));
        }
    }

    fn files_under(folder: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files_under(&path, found);
            } else if path.is_file() {
                found.push(String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned());
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_secret_is_on_the_control_socket_in_an_output_or_in_a_file() {
        let (var, command_value, stored) = ("var-value-Hq2m8Zr", "cmd-value-Wd5t1Lp", "store-value-Nb6y3Kc");
        let of = |name: &str, env_name: &str| {
            let mut one = target(name);
            one["tokenEnv"] = env_name.into();
            one
        };
        let targets = json!([of("a1", "AGN_VAR_TOKEN"), of("a2", "AGN_CMD_TOKEN"), of("a3", NAME)]);
        let vars = [("AGN_VAR_TOKEN", var), ("FAKE_SECRET_OUT", command_value)];
        let set = set(targets, json!({}), &["AGN_CMD_TOKEN"], &vars);
        let (run, tty) = set.begin(true, false, all()).await;
        assert!(
            has_row(&run.err.text(), &format!("agn SKIPPED a3 the a3 box {NAME} is not set")),
            "{}",
            run.err.text()
        );
        set.remember(false, NAME, stored).await;
        // Every byte that the socket carries back.
        let raw = |name: &str| {
            let socket = paths::control_socket_path(&set.env).expect("the socket");
            let request = js::stringify(&json!({"reconnect": name})) + "\n";
            tokio::task::spawn_blocking(move || {
                use std::io::{Read, Write};
                let mut stream = std::os::unix::net::UnixStream::connect(socket).expect("the socket");
                let limit = Some(std::time::Duration::from_secs(60));
                stream.set_read_timeout(limit).expect("set");
                stream.write_all(request.as_bytes()).expect("sent");
                let mut text = String::new();
                stream.read_to_string(&mut text).ok();
                text
            })
        };
        let mut seen = vec![raw("a1").await.expect("read"), raw("a2").await.expect("read")];
        // The store and its passphrase through the command itself.
        let going = {
            let (kinds, env) = (set.kinds.clone(), set.env.clone());
            tokio::spawn(async move { command(&kinds, &env, None, &["a3"]).await })
        };
        questions(&run, 1).await;
        tty.types(&format!("{PASSPHRASE}\r"));
        let (code, out, err) = going.await.expect("the command");
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (Ok(0), "agn a3 UP\n", &*format!("{C9}\n"))
        );
        seen.push(raw("a3").await.expect("read"));
        for (text, name) in seen.iter().zip(["a1", "a2", "a3"]) {
            let lines: Vec<Value> = text.lines().map(|l| js::parse(l).expect("JSON")).collect();
            assert_eq!(lines, [json!({"line": format!("agn {name} UP")}), json!({"end": 0})]);
        }
        assert_eq!(set.lengths("a3"), [stored.len(), stored.len()]);
        let session = paths::session_dir(&set.env).expect("the folder");
        files_under(std::path::Path::new(&session), &mut seen);
        let (code, stdout, stderr) = run.stop().await;
        assert_eq!(code, Ok(0));
        seen.extend([stdout, stderr, out, err]);
        files_under(std::path::Path::new(&set.world.folder.at("s")), &mut seen);
        for secret in [var, command_value, stored, PASSPHRASE] {
            for part in [secret, &secret[..9], &secret[secret.len() - 7..]] {
                for text in &seen {
                    assert!(!text.contains(part), "{part} is nowhere");
                }
            }
        }
    }

    struct Many {
        set: Set,
        run: Term,
        tty: Arc<Tty>,
        shop: Env,
        a1: tokio::task::JoinHandle<(Vec<Said>, Asked)>,
        a3: tokio::task::JoinHandle<(Vec<Said>, Asked)>,
    }

    // `manyInBegin`: two projects in one start; shop is up, ops is at the passphrase question of its begin, and two
    // reconnects of shop are asked.
    async fn many_in_begin() -> Many {
        let set = set(json!([]), json!({}), &[], &[("FAKE_SECRET_OUT", "good-value")]);
        let command = set.world.folder.script("secret-command", COMMAND);
        let shop_has = json!({"agn": [needing("a1", NAME), needing("a3", "AGN_VAR_TOKEN")],
            "secrets": {(NAME): {"command": [command]}}});
        project(&set.world, "shop", &shop_has);
        let ops_has = json!({"agn": [target("o1"), needing("o2", "AGN_OTHER_TOKEN")]});
        project(&set.world, "ops", &ops_has);
        lock(&set.made.slow).insert("o1".into());
        let tty = Tty::new(true);
        *lock(&tty.enter_at) = Some(SECRET_QUESTION);
        let env = env_of(&set.world, &[]);
        let mut env_start = set.env.clone();
        env_start.insert("TERM".into(), env["TERM"].clone());
        let (kinds, used) = (set.kinds.clone(), tty.clone());
        let run = launch_many(
            &env_start,
            &[Some("shop"), Some("ops")],
            false,
            all(),
            plain(),
            move |host, _| {
                host.kinds = kinds;
                host.limits.follow = Duration::from_millis(50);
                host.limits.reconnect_stop = Duration::from_secs(20);
                host.terminal = Some(used.terminal(host.io.stderr.clone(), host.signals.clone()));
            },
        );
        let shop = paths::with_project(&set.env, Some("shop"));
        let socket = paths::control_socket_path(&shop).expect("the socket");
        run.until("the control socket of shop", |_| {
            std::os::unix::net::UnixStream::connect(&socket).is_ok()
        })
        .await;
        tty.ready.store(true, Ordering::SeqCst);
        set.remember(false, "AGN_VAR_TOKEN", "good-value").await;
        set.remember(false, "AGN_OTHER_TOKEN", "good-value").await;
        until("the open of o1", || set.made.open.waiting() == 1).await;
        set.made.open.let_go(true);
        run.until("the passphrase question", |run| run.err.text().contains(T16))
            .await;
        let (a1, a3) = (asking(&shop, "a1"), asking(&shop, "a3"));
        // A request that would begin has begun well within this time: it would be audited, connecting and waiting.
        tokio::time::sleep(Duration::from_millis(500)).await;
        Many {
            set,
            run,
            tty,
            shop,
            a1,
            a3,
        }
    }

    fn states(env: &Env) -> Vec<(String, String)> {
        let session = session_of(env);
        let targets = session["targets"].as_array().expect("targets").iter();
        targets
            .map(|t| (js::to_text(&t["name"]), js::to_text(&t["state"])))
            .collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reconnect_waits_for_the_begin_of_another_project_and_runs_once_all_are_ready() {
        let many = many_in_begin().await;
        let Many {
            set,
            run,
            tty,
            shop,
            a1,
            a3,
        } = many;
        assert!(!a1.is_finished() && !a3.is_finished(), "no message");
        assert!(logged(&shop, "target_reconnect").is_empty());
        assert_eq!(states(&shop), [("a1".to_owned(), "up".to_owned())]);
        let nonce = set.made.nonce("a1");
        let answer = ask(&shop, "a1").await;
        assert_eq!(answer.text, format!("exit code: 0\n--- stdout ---\na1 reached {nonce}"));
        // The right passphrase ends the begin of ops; a3 then comes from the store that is open, with no question.
        tty.types(&format!("{PASSPHRASE}\r"));
        assert_eq!(a1.await.expect("a1"), up("a1"));
        assert_eq!(a3.await.expect("a3"), up("a3"));
        assert_eq!(run.err.text().matches(T16).count(), 1);
        assert_eq!(logged(&shop, "target_reconnect").len(), 2);
        let up = |name: &str| (name.to_owned(), "up".to_owned());
        assert_eq!(states(&shop), [up("a1"), up("a3")]);
        assert!(!run.err.text().contains("CLOSING"));
        assert_eq!(run.stop().await.0, Ok(0));
    }

    // A Ctrl-C at the question of a begin stops start, and so does SIGTERM: every project closes, the commands get no end,
    // and no reconnect begins.
    async fn stopped_while_it_waits(ctrl_c: bool, why: &str) {
        let many = many_in_begin().await;
        let Many {
            run,
            tty,
            shop,
            a1,
            a3,
            set: _set,
        } = many;
        let from = std::time::Instant::now();
        if ctrl_c {
            tty.types("\u{3}");
        } else {
            run.signals.send(Signal::Terminate);
        }
        let (code, _, err) = run.ended().await;
        assert_eq!(code, Ok(0), "{err}");
        let took = from.elapsed();
        assert!(took < Duration::from_secs(10), "start ended after {took:?}");
        assert_eq!(tty.interrupts.load(Ordering::SeqCst), usize::from(ctrl_c));
        for project in ["shop", "ops"] {
            let closing = format!("-- {project} CLOSING {why}");
            assert!(has_row(&err, &closing), "{err}");
        }
        for asked in [a1, a3] {
            assert_eq!(asked.await.expect("asked"), (Vec::new(), Asked::Closed));
        }
        assert!(logged(&shop, "target_reconnect").is_empty());
        raw_off(&tty);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_ctrl_c_while_a_reconnect_waits_for_another_project_ends_everything_at_once() {
        stopped_while_it_waits(true, "Ctrl-C").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_sigterm_while_a_reconnect_waits_for_another_project_ends_everything_at_once() {
        stopped_while_it_waits(false, "terminated").await;
    }

    /// The network of the mcp kind: nothing is reached until `reachable` is on, then every request goes to 127.0.0.1.
    #[derive(Default)]
    struct Switched {
        reachable: AtomicBool,
        there: http::Loopback,
    }

    impl Fetch for Switched {
        fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
            if self.reachable.load(Ordering::SeqCst) {
                return self.there.fetch(request);
            }
            Box::pin(async {
                Err(FetchError {
                    reason: Some("the connection was refused"),
                })
            })
        }
    }

    // The authorization server of the remembered login: only its metadata, which is read before the store. Its token is
    // still good, so nothing else of it is ever asked.
    async fn auth_server() -> http::Server {
        let issuer: Arc<Mutex<String>> = Arc::default();
        let known = issuer.clone();
        let server = http::Server::new(move |_, steps| {
            let base = lock(&known).clone();
            let metadata = js::stringify(&json!({"issuer": base,
                "authorization_endpoint": format!("{base}/authorize"), "token_endpoint": format!("{base}/token"),
                "registration_endpoint": format!("{base}/register"), "response_types_supported": ["code"],
                "code_challenge_methods_supported": ["S256"], "token_endpoint_auth_methods_supported": ["none"]}));
            for step in http::reply(200, &[("content-type", "application/json")], &metadata) {
                steps.send(step).ok();
            }
        })
        .await;
        lock(&issuer).clone_from(&server.base);
        server
    }

    // An mcp target whose browser login is remembered in a passphrase store. At the begin of start no server of the login
    // can be reached, so the target is skipped before the store is used; then the login is written to the store, and the
    // reconnect reads it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_browser_login_in_a_locked_store_is_opened_by_the_passphrase_of_a_reconnect() {
        let auth = auth_server().await;
        let tools = json!([{"name": "get_issue", "description": "Get one issue", "inputSchema": {"type": "object"}}]);
        let server = mcp::McpHttp::new(json!({"tools": tools, "oauth": {"authServer": auth.base}})).await;
        lock(&server.tokens).accept = Some(Box::new(|_| true));
        let entry = json!({"name": "cloudflare", "url": server.url, "login": "oauth", "allow": ["get_issue"]});
        let mut set = set(json!([target("a2")]), json!({"mcp": [entry]}), &[], &[]);
        let network = Arc::new(Switched::default());
        let mut kinds = Kinds(set.kinds.0.clone());
        kinds.0.retain(|kind| kind.names().key != "mcp");
        kinds.0.push(Arc::new(McpKind::new(network.clone())));
        set.kinds = Arc::new(kinds);
        let opened: Arc<Mutex<Vec<String>>> = Arc::default();
        let browser = |host: &mut Host| {
            let opened = opened.clone();
            host.hooks.open_browser = Some(Arc::new(move |address: &str| lock(&opened).push(address.to_owned())));
        };

        let (run, tty) = set.begin_with(true, false, all(), browser).await;
        assert!(
            rows(&run.err.text())
                .iter()
                .any(|row| row.starts_with("mcp SKIPPED cloudflare the browser login failed")),
            "{}",
            run.err.text()
        );
        let login = json!({"version": 1, "url": server.url, "issuer": auth.base, "clientId": "client-q7w3",
            "scopes": [], "accessToken": "access-q7w3", "refreshToken": null, "expiresAt": null});
        set.keep(false, "login", "default/cloudflare", &login).await;
        network.reachable.store(true, Ordering::SeqCst);

        let going = asking(&set.env, "cloudflare");
        questions(&run, 1).await;
        tty.types("\u{3}");
        let locked = (
            vec![waited(), line("mcp cloudflare SKIPPED the store is locked")],
            Asked::End(false),
        );
        assert_eq!(going.await.expect("asked"), locked);
        assert_eq!(tty.interrupts.load(Ordering::SeqCst), 0, "no SIGINT");
        assert!(!run.err.text().contains("CLOSING"));
        raw_off(&tty);
        let again = asking(&set.env, "cloudflare");
        questions(&run, 2).await;
        tty.types(&format!("{PASSPHRASE}\r"));
        let up = (vec![waited(), line("mcp cloudflare UP")], Asked::End(true));
        assert_eq!(again.await.expect("asked"), up);
        raw_off(&tty);
        assert_eq!(run.stop().await.0, Ok(0));

        // Without a terminal: the text for a locked store, and no wait.
        network.reachable.store(false, Ordering::SeqCst);
        let (alone, _tty) = set.begin_with(false, false, all(), browser).await;
        network.reachable.store(true, Ordering::SeqCst);
        let refused = (vec![line(&format!("mcp cloudflare SKIPPED {C10}"))], Asked::End(false));
        assert_eq!(reconnect(&set.env, "cloudflare").await, refused);
        assert_eq!(count(&alone, T16), 0);
        assert!(lock(&opened).is_empty(), "no browser");
        assert_eq!(alone.stop().await.0, Ok(0));
    }
}
