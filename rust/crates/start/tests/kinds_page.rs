//! The starts with `--view`, with this program as the page process too: it says an address, keeps each line that
//! `start` tells it in the file `page.in` of the home folder, and sends `start` the line of the file `page-ask`.

#[path = "support/askpass_ssh.rs"]
mod askpass_ssh;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "reconnect_support/tty.rs"]
mod tty;

use std::future::Future;
use std::io::{BufRead, Write};
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use kinds::{all, inventory, ready, stop, until};
use ksp_base::self_part::{Part, take_part};
use ksp_base::{Env, exec, js};
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};

// The page process: with `page-hold` in the home folder it never says its address.
fn page(env: &Env) -> ! {
    let at = |name: &str| format!("{}/{name}", env["HOME"]);
    if Path::new(&at("page-hold")).exists() {
        std::fs::write(at("page-started"), "").expect("written");
        std::thread::sleep(Duration::from_secs(60));
        ksp_base::started::exit(1);
    }
    println!("{}", json!({ "ready": { "port": 1, "key": "a".repeat(64) } }));
    let ask = at("page-ask");
    std::thread::spawn(move || {
        loop {
            if let Ok(line) = std::fs::read_to_string(&ask) {
                std::fs::remove_file(&ask).expect("removed");
                println!("{line}");
                std::io::stdout().flush().expect("flushed");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let mut kept = std::fs::File::create(at("page.in")).expect("made");
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        writeln!(kept, "{line}").expect("written");
    }
    ksp_base::started::exit(0);
}

fn main() {
    let mut env = Env::from_process();
    if take_part(&mut env) == Some(Part::Page) {
        exec::at_start();
        page(&env);
    }
    let tests: [askpass_ssh::Test; 4] = [
        (
            "a_ctrl_c_while_the_page_starts_ends_the_run_with_nothing_selected",
            || {
                Box::pin(a_ctrl_c_while_the_page_starts_ends_the_run_with_nothing_selected())
                    as Pin<Box<dyn Future<Output = ()>>>
            },
        ),
        (
            "a_rule_test_of_a_target_that_is_not_open_yet_says_how_far_it_is",
            || Box::pin(a_rule_test_of_a_target_that_is_not_open_yet_says_how_far_it_is()),
        ),
        ("a_rule_test_of_a_target_of_an_own_kind_is_decided_as_a_call", || {
            Box::pin(a_rule_test_of_a_target_of_an_own_kind_is_decided_as_a_call())
        }),
        ("the_page_is_told_when_a_value_of_the_store_was_written", || {
            Box::pin(the_page_is_told_when_a_value_of_the_store_was_written())
        }),
    ];
    askpass_ssh::main(&tests);
}

fn viewed() -> StartOptions {
    StartOptions { web: true, ..all() }
}

// A world whose home folder is where the page keeps its files.
fn world() -> World {
    let mut world = World::new(&json!({}));
    let home = world.folder.path().to_owned();
    world.env.insert("HOME".into(), home);
    world
}

fn web(name: &str) -> Value {
    json!({ "name": name, "host": format!("{name}.example.com"), "allow": ["uptime"] })
}

async fn a_ctrl_c_while_the_page_starts_ends_the_run_with_nothing_selected() {
    let world = world();
    inventory(&world, &json!({ "targets": { "ssh": [web("web1")] } }));
    std::fs::write(world.folder.at("page-hold"), "").expect("written");
    let running = run(&world.env, viewed(), |_| {});
    until("the page process", || {
        Path::new(&world.folder.at("page-started")).exists()
    })
    .await;
    running.signals.send(Signal::Interrupt);
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(err.contains("nothing selected"), "{err}");
    assert!(!err.contains("Web page"), "{err}");
    assert!(!Path::new(&world.folder.at("ssh.log")).exists());
}

// What the page was told so far.
fn told(world: &World) -> Vec<Value> {
    let text = std::fs::read_to_string(world.folder.at("page.in")).unwrap_or_default();
    text.lines().filter_map(|line| js::parse(line).ok()).collect()
}

// The answer of the rule test of `uptime` on a target of ssh.
async fn tested(world: &World, id: u64, name: &str) -> String {
    let line = json!({ "test": { "id": id, "mode": "try", "project": "default", "kind": "ssh", "name": name,
        "input": { "command": "uptime" }, "logged": null } });
    std::fs::write(world.folder.at("page-ask.part"), line.to_string()).expect("written");
    std::fs::rename(world.folder.at("page-ask.part"), world.folder.at("page-ask")).expect("moved");
    let answered = |world: &World| told(world).into_iter().find(|line| line["tested"]["id"] == id);
    until("the answer", || answered(world).is_some()).await;
    answered(world).expect("an answer")["tested"]["answer"].to_string()
}

async fn a_rule_test_of_a_target_that_is_not_open_yet_says_how_far_it_is() {
    let mut world = world();
    let waits = world.folder.at("wait");
    let real = world.env["KSPROXY_SSH"].clone();
    // The shared connection of web2 waits while the file is there.
    let script = world.folder.script(
        "slow-ssh",
        &format!(
            r#"#!/bin/sh
case " $* " in
  *" -M "*web2.example.com*) : > '{waits}.there'; while [ -e '{waits}' ]; do sleep 0.02; done ;;
esac
exec '{real}' "$@"
"#
        ),
    );
    world.env.insert("KSPROXY_SSH".into(), script);
    inventory(&world, &json!({ "targets": { "ssh": [web("web1"), web("web2")] } }));
    std::fs::write(&waits, "").expect("written");
    let running = run(&world.env, viewed(), |_| {});
    until("the second connection", || {
        Path::new(&format!("{waits}.there")).exists()
    })
    .await;
    // One that is open, with no record yet, and one that connects: both are closed to a test.
    let closed = r#"{"ok":false,"code":"closed","error":"the target is not open"}"#;
    assert_eq!(tested(&world, 1, "web1").await, closed);
    assert_eq!(tested(&world, 2, "web2").await, closed);
    std::fs::remove_file(&waits).expect("removed");
    ready(&running).await;
    assert_ne!(tested(&world, 3, "web2").await, closed);
    stop(running).await;
}

// test/own-whole.test.js: the rule test of start decides a call of an own target as the call is decided.
async fn a_rule_test_of_a_target_of_an_own_kind_is_decided_as_a_call() {
    let world = world();
    inventory(
        &world,
        &json!({ "kinds": { "shop": { "program": "/bin/sh" } },
            "targets": { "shop": [{ "name": "shop-eu", "allow": ["orders list"] }] } }),
    );
    let running = run(&world.env, viewed(), |_| {});
    ready(&running).await;
    for (id, input, verdict) in [(1, "orders list", "allowed"), (2, "orders delete", "refused")] {
        let line = json!({ "test": { "id": id, "mode": "try", "project": "default", "kind": "shop",
            "name": "shop-eu", "input": input, "logged": null } });
        std::fs::write(world.folder.at("page-ask.part"), line.to_string()).expect("written");
        std::fs::rename(world.folder.at("page-ask.part"), world.folder.at("page-ask")).expect("moved");
        let answered = |world: &World| told(world).into_iter().find(|line| line["tested"]["id"] == id);
        until("the answer", || answered(&world).is_some()).await;
        let answer = answered(&world).expect("an answer")["tested"]["answer"].clone();
        assert_eq!(answer["verdict"], verdict, "{answer}");
    }
    stop(running).await;
}

async fn the_page_is_told_when_a_value_of_the_store_was_written() {
    let mut world = world();
    let chain = world.folder.at("keychain");
    std::fs::create_dir_all(&chain).expect("made");
    let cases = format!("{}/../secrets/tests/cases", env!("CARGO_MANIFEST_DIR"));
    for (name, value) in [
        ("KSPROXY_SECRET_TOOL", format!("{cases}/fake-secret-tool.sh")),
        ("KSPROXY_SECURITY", format!("{cases}/fake-security.sh")),
        ("FAKE_KEYCHAIN", chain),
    ] {
        world.env.insert(name.to_owned(), value);
    }
    let mut server = web("web1");
    server["credentials"] = json!({ "identityFile": { "from": "secret", "key": "SHOP_KEY" } });
    inventory(&world, &json!({ "targets": { "ssh": [server] } }));
    // A store made here, whose key the keychain keeps.
    let mut env = world.env.clone();
    env.insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/run/user/1000/bus".into());
    let keys = tty::Tty::new(true);
    let terminal = keys.terminal(
        Arc::new(support::Kept::default()),
        ProcessSignals::listen().expect("listen"),
    );
    let settings = Settings {
        platform: if cfg!(target_os = "macos") { "darwin" } else { "linux" },
        scrypt: Numbers { n: 1024, r: 8, p: 1 },
        ..Settings::default()
    };
    let store = VaultAccess::with(env.clone(), terminal, settings).expect("a store");
    let value = "made-up-key-line".into();
    store.write("secret", "SHOP_KEY", &value).await.expect("written");

    let running = run(&env, viewed(), |_| {});
    ready(&running).await;
    until("the sources", || {
        told(&world).iter().any(|line| line.get("secrets").is_some())
    })
    .await;
    let lines = told(&world);
    let items = lines
        .iter()
        .rev()
        .find_map(|line| line["secrets"]["items"].as_array())
        .expect("the items");
    let item = items.iter().find(|item| item["name"] == "SHOP_KEY").expect("the key");
    assert_eq!(item["source"], "store", "{item}");
    assert!(
        item["since"].as_str().is_some_and(|since| since.starts_with("20")),
        "{item}"
    );
    assert!(!lines.iter().any(|line| line.to_string().contains("made-up-key")));
    stop(running).await;
}
