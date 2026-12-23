//! test/reconnect-projects.test.js: a reconnect when several projects run, through start itself with the stand-in kind
//! `agn`.

#[path = "support/fake.rs"]
mod fake;
#[path = "reconnect_support/mod.rs"]
mod reconnect;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::sync::Arc;

use ksp_base::{Env, paths};
use ksp_start::start::{Host, StartOptions};
use ksp_wire::control::Asked;
use reconnect::again::{Control, lock};
use reconnect::{Said, command, control, kinds, logged, nonce_behind, target, until};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, launch_many, plain, project};

fn world(projects: &[(&str, Value)]) -> World {
    let world = World::new(&json!({}));
    for (name, targets) in projects {
        project(&world, name, &json!({"agn": targets}));
    }
    world
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn many(env: &Env, names: &[Option<&str>], every: bool, made: &Arc<Control>) -> Term {
    let kinds = kinds(made);
    launch_many(env, names, every, all(), plain(), move |host: &mut Host, _| {
        host.kinds = kinds
    })
}

fn socket_there(env: &Env) -> bool {
    let socket = paths::control_socket_path(env).expect("the socket");
    std::fs::metadata(socket).is_ok()
}

const C3: &str = "web1 is in more than one running project (ops, shop): add --project NAME";

#[tokio::test(flavor = "multi_thread")]
async fn two_projects_in_one_start_each_have_their_socket_and_a_reconnect_touches_one() {
    let made = Arc::new(Control::default());
    let world = world(&[("shop", json!([target("web1")])), ("ops", json!([target("web1")]))]);
    let env = env_of(&world, &[]);
    let run = many(&env, &[Some("shop"), Some("ops")], false, &made);
    let (shop, ops) = (
        paths::with_project(&env, Some("shop")),
        paths::with_project(&env, Some("ops")),
    );
    for name in ["shop", "ops"] {
        run.shows(&format!("[{name}] Leave this running")).await;
    }
    assert_ne!(paths::control_socket_path(&shop), paths::control_socket_path(&ops));
    assert!(socket_there(&shop) && socket_there(&ops));
    // Each project has its own entry web1: the nonce in the answer of a call tells them apart.
    let before = (nonce_behind(&shop, "web1").await, nonce_behind(&ops, "web1").await);
    assert_ne!(before.0, before.1);
    let opens = lock(&made.opened).len();
    let kinds = kinds(&made);
    let reconnects = || {
        (
            logged(&shop, "target_reconnect").len(),
            logged(&ops, "target_reconnect").len(),
        )
    };

    let answer = command(&kinds, &env, None, &["web1"]).await;
    assert_eq!(answer, (Ok(1), String::new(), format!("{C3}\n")));
    assert_eq!(lock(&made.opened).len(), opens, "nothing was opened");
    assert!(lock(&made.closed).is_empty(), "nothing was closed");
    assert_eq!(reconnects(), (0, 0), "no request reached a project");

    let answer = command(&kinds, &env, Some("shop"), &["web1"]).await;
    assert_eq!(answer, (Ok(0), "agn web1 UP\n".to_owned(), String::new()));
    let now = (nonce_behind(&shop, "web1").await, nonce_behind(&ops, "web1").await);
    assert_ne!(now.0, before.0, "web1 of shop was opened again");
    assert_eq!(now.1, before.1, "web1 of ops was not touched");
    let closed: Vec<String> = lock(&made.closed).iter().map(|o| o.1.clone()).collect();
    assert_eq!(closed, [before.0], "only web1 of shop was closed");
    assert_eq!(reconnects(), (1, 0));
    run.until("the REOPEN line", |term| {
        term.err.text().lines().any(|line| {
            let words: Vec<&str> = line.split(' ').filter(|word| !word.is_empty()).collect();
            words.len() > 4
                && words[1..4] == ["agn", "shop/web1", "REOPEN"]
                && line.ends_with("the owner asked to connect this target again")
        })
    })
    .await;
    assert!(
        !run.err
            .text()
            .lines()
            .any(|l| l.contains("ops/web1") && l.contains("REOPEN"))
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_that_waits_for_every_project_goes_on_once_one_is_left_out() {
    let made = Arc::new(Control::default());
    let needing = json!({"name": "o1", "description": "the o1 box", "allow": ["ping"], "needs": true,
        "tokenEnv": "AGN_VAR_TOKEN"});
    let world = world(&[("shop", json!([target("s1")])), ("ops", json!([needing]))]);
    let env = env_of(&world, &[("AGN_VAR_TOKEN", "refused-value")]);
    lock(&made.slow).insert("o1".into());
    let run = many(&env, &[None, Some("ops"), Some("shop")], true, &made);
    let (shop, ops) = (
        paths::with_project(&env, Some("shop")),
        paths::with_project(&env, Some("ops")),
    );
    // shop has opened its target and its control socket; its last lines wait for the summary of the table, which comes
    // once ops is done.
    run.until("the control socket of shop", |_| socket_there(&shop)).await;
    until("the open of o1", || made.open.waiting() == 1).await;
    let asking = {
        let shop = shop.clone();
        tokio::spawn(async move { control(&shop, "s1").await })
    };
    // Nothing shows that the request waits; a reconnect that did not wait would have closed s1 long before this ends.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!asking.is_finished(), "the reconnect waits for every project");
    assert!(
        lock(&made.closed).is_empty(),
        "nothing of shop is closed while ops opens"
    );
    let so_far = run.out.text();
    assert!(!so_far.contains("Leave this running"), "ops still opens");
    assert!(
        !so_far.contains("mcp-template claude --all-projects"),
        "ops still opens"
    );
    made.open.let_go(true);
    let (said, ended) = asking.await.expect("the request");
    assert_eq!((said, ended), (vec![Said::Line("agn s1 UP".into())], Asked::End(true)));
    run.until("the line of ops", |term| {
        term.err.text().contains("[ops] nothing to open: left out\n")
    })
    .await;
    run.shows("[shop] Leave this running").await;
    assert!(!run.err.text().contains("CLOSING"));
    // ops never ran: its control socket is gone, and shop is the one project of this start.
    assert!(!socket_there(&ops));
    let connect = "Connect your agent (once): ksproxy mcp-template claude --all-projects\n";
    run.shows(connect).await;
    assert_eq!(run.out.text().matches(connect).count(), 1);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_starts_on_one_state_folder_each_have_their_socket_and_stopping_one_leaves_the_other() {
    let made = Arc::new(Control::default());
    let world = world(&[("shop", json!([target("s1")])), ("ops", json!([target("o1")]))]);
    let env = env_of(&world, &[]);
    let (shop, ops) = (
        paths::with_project(&env, Some("shop")),
        paths::with_project(&env, Some("ops")),
    );
    let kinds = kinds(&made);
    let begin = |env: &Env| {
        let kinds = kinds.clone();
        session::run(env, all(), move |host: &mut Host| host.kinds = kinds)
    };
    let (shop_run, ops_run) = (begin(&shop), begin(&ops));
    for (run, env) in [(&shop_run, &shop), (&ops_run, &ops)] {
        run.ready().await;
        until("a control socket", || socket_there(env)).await;
    }
    let up = |line: &str| (vec![Said::Line(line.into())], Asked::End(true));
    // The socket of shop serves shop only: o1 is not part of its session.
    let not_part = Said::Error("o1 is not part of the running session".into());
    assert_eq!(control(&shop, "o1").await, (vec![not_part], Asked::End(false)));
    assert_eq!(control(&ops, "o1").await, up("agn o1 UP"));
    let answer = command(&kinds, &env, None, &["s1"]).await;
    assert_eq!(answer, (Ok(0), "agn s1 UP\n".to_owned(), String::new()));

    // Stopping shop closes its control socket; ops still answers on its own.
    assert_eq!(shop_run.stop().await.0, Ok(0));
    assert!(!socket_there(&shop));
    assert_eq!(control(&shop, "s1").await, (Vec::new(), Asked::Refused));
    let nonce = nonce_behind(&ops, "o1").await;
    let answer = command(&kinds, &env, None, &["o1"]).await;
    assert_eq!(answer, (Ok(0), "agn o1 UP\n".to_owned(), String::new()));
    assert_ne!(nonce_behind(&ops, "o1").await, nonce);
    let answer = command(&kinds, &env, None, &["s1"]).await;
    let none = "no running session has a target named s1\n".to_owned();
    assert_eq!(answer, (Ok(1), String::new(), none));
    let mut closed = Control::names(&made.closed);
    closed.sort();
    assert_eq!(closed, ["o1", "o1", "s1", "s1"]);
    assert_eq!(ops_run.stop().await.0, Ok(0));
}
