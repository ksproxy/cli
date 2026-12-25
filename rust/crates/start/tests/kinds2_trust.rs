//! test/trust-start.test.js: the extra CA files in `start` and `start --all`: trusted once by the process, before
//! anything opens, kept from local targets and never shown to the agent.
//!
//! The extra CAs of a process are set once, so each case runs in a process of its own: this program again, with the
//! name of the case. The certificates are those of kinds2_data/cas.json, made once by the helper of the JavaScript.
//!
//! Not here, for they give `start` a `tls` module of the test: that of a Node without `setDefaultCACertificates`, and
//! that of an error of the module that is no refusal. A store of the system that cannot be read is made with
//! `SSL_CERT_FILE`.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "support/fake.rs"]
mod fake;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::path::Path;

use ksp_base::local_folder::FOLDER_HOLDS_PROTECTED as HOLDS;
use ksp_base::trust::CaFile;
use ksp_base::{Env, js, paths};
use ksp_start::start::StartOptions;
use ksp_start::targets::Named;
use serde_json::{Value, json};

use said_support::*;
use session::{Running, World};
use term::{Shape, Term, launch_many, project};

const CASE: &str = "KSP_TRUST_CASE";
const OFF_LIMITS: &str = "REFUSED (local infra): ksproxy's own files are off limits";

/// Whether this process is the one of the case `name`. When it is not, it runs that process, with these variables and
/// a home folder of its own, and fails as it fails.
fn in_child(name: &str, more: &[(&str, &str)]) -> bool {
    if std::env::var(CASE).is_ok_and(|case| case == name) {
        return true;
    }
    let home = std::env::temp_dir().join(format!("ksp-trust-home-{}-{name}", tmp_names::tag()));
    std::fs::create_dir_all(home.join("certs")).expect("a home");
    let home = std::fs::canonicalize(home).expect("its real path");
    let mut env: Env = std::env::vars().collect();
    env.insert(CASE.into(), name.into());
    env.insert("HOME".into(), home.to_str().expect("UTF-8").into());
    env.remove("NODE_EXTRA_CA_CERTS");
    env.extend(
        more.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    let exe = std::env::current_exe().expect("this program");
    let mut command = ksp_base::exec::command(exe.to_str().expect("UTF-8"), &env);
    command.args(["--exact", name, "--nocapture"]);
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = ksp_base::started::spawn_alone(|| command.spawn()).expect("the case");
    let ran = child.wait_with_output().expect("its end");
    std::fs::remove_dir_all(&home).ok();
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success() && out.contains("1 passed"), "{out}\n{err}");
    false
}

/// The PEM text of the certificate of this key.
fn pem(key: &str) -> String {
    let all = js::parse(include_str!("kinds2_data/cas.json")).expect("JSON");
    js::to_text(&all[key])
}

fn ca_file(file: &str, key: &str) {
    std::fs::write(file, pem(key)).expect("a CA file");
}

fn trust_line(name: &str, written: &str) -> String {
    format!("[trust] extra CA: {name}, until 2049-12-31 (from {written})")
}

/// `caWorld`: one local folder, infra, and no ssh server; `certs` is a folder outside it for CA files.
struct Ca {
    world: World,
    certs: String,
    proj: String,
}

fn ca_world() -> Ca {
    let mut world = world(json!({}));
    world.env.remove("KSPROXY_PROJECT");
    let (certs, proj) = (world.folder.at("certs"), world.folder.at("proj"));
    for folder in [&certs, &proj] {
        std::fs::create_dir_all(folder).expect("a folder");
    }
    std::fs::write(format!("{proj}/a.txt"), "shop files\n").expect("a file");
    let ca = Ca { world, certs, proj };
    name_cas(&ca, &[]);
    ca
}

fn infra(cwd: &str) -> Value {
    json!({"name": "infra", "cwd": cwd, "description": "a repo", "allow": ["cat *"]})
}

// The default inventory of the world, with these extraCaFiles.
fn name_cas(ca: &Ca, files: &[&str]) {
    let mut inventory = json!({"ssh": [], "local": [infra(&ca.proj)]});
    if !files.is_empty() {
        inventory["extraCaFiles"] = json!(files);
    }
    std::fs::write(ca.world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
}

fn local_infra() -> StartOptions {
    let mut named = Named::default();
    named.kinds.insert("local".into(), vec!["infra".into()]);
    StartOptions {
        named,
        ..StartOptions::default()
    }
}

/// `start` with `--local infra` and these files of `--extra-ca-file`, each as written and its path.
fn run(ca: &Ca, flags: &[(&str, &str)]) -> Running {
    let files: Vec<CaFile> = flags
        .iter()
        .map(|(written, path)| CaFile {
            written: (*written).to_owned(),
            path: (*path).to_owned(),
        })
        .collect();
    let kinds = kinds_with(Vec::new());
    session::run(&ca.world.env, local_infra(), move |host| {
        host.kinds = kinds;
        host.extra_ca_files = files;
    })
}

fn read_session(env: &Env) -> Value {
    let dir = paths::session_dir(env).expect("the folder");
    let text = std::fs::read_to_string(format!("{dir}/session.json")).expect("the session");
    js::parse(&text).expect("JSON")
}

fn protected(env: &Env) -> Vec<String> {
    let session = read_session(env);
    let list = session["targets"][0]["protected"].as_array().expect("protected");
    list.iter().map(js::to_text).collect()
}

/// What the agent can see of a session never holds any of the texts.
async fn assert_hidden(env: &Env, texts: &[&str]) {
    let kinds = kinds_with(Vec::new());
    let mut shown = read_session(env);
    for target in shown["targets"].as_array_mut().expect("targets") {
        target.as_object_mut().expect("a target").shift_remove("protected");
    }
    let (_, listed) = call(env, &kinds, "list_targets", json!({})).await;
    let args = json!({"target": "infra", "command": "cat a.txt"});
    let (failed, answer) = call(env, &kinds, "local_exec", args).await;
    assert!(!failed, "{answer}");
    let dir = paths::session_dir(env).expect("the folder");
    let agent = std::fs::read_to_string(format!("{dir}/AGENT.md")).expect("AGENT.md");
    let log = std::fs::read_to_string(paths::audit_log_path(env).expect("the log")).expect("the log");
    let seen = [
        ("session", js::stringify(&shown)),
        ("agent_md", agent),
        ("listed", listed),
        ("answer", answer),
        ("log", log),
    ];
    for (place, text) in &seen {
        for hidden in texts {
            assert!(!text.contains(hidden), "{place} shows {hidden}");
        }
    }
}

// A link in the folder of infra to the file, which a call through it is refused.
async fn assert_refused_through_link(env: &Env, proj: &str, file: &str, name: &str) {
    std::os::unix::fs::symlink(file, format!("{proj}/{name}")).expect("a link");
    let kinds = kinds_with(Vec::new());
    let args = json!({"target": "infra", "command": format!("cat {name}")});
    let (failed, text) = call(env, &kinds, "local_exec", args).await;
    assert!(failed, "{text}");
    assert_eq!(text, OFF_LIMITS);
}

async fn stop(run: Running) -> String {
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    err
}

fn state_written(env: &Env) -> bool {
    Path::new(&paths::state_dir(env).expect("the state folder")).exists()
}

#[tokio::test(flavor = "multi_thread")]
async fn start_trusts_the_files_of_the_inventory_once_says_so_first_and_keeps_them_from_the_agent() {
    if !in_child(
        "start_trusts_the_files_of_the_inventory_once_says_so_first_and_keeps_them_from_the_agent",
        &[],
    ) {
        return;
    }
    let ca = ca_world();
    let root = format!("{}/proxy-root.pem", ca.certs);
    let home_root = format!("{}/certs/start-root.pem", std::env::var("HOME").expect("HOME"));
    ca_file(&root, "proxy");
    ca_file(&home_root, "home");
    name_cas(&ca, &[&root, "~/certs/start-root.pem"]);
    let started = run(&ca, &[]);
    started.ready().await;
    let err = started.err.text();
    let first = format!(
        "{}\n{}\n",
        trust_line("Proxy Root CA", &root),
        trust_line("Home Root CA", "~/certs/start-root.pem")
    );
    assert!(err.starts_with(&first), "{err}");
    assert_eq!(err.find("KIND  STATUS"), Some(first.len()), "{err}");
    assert!(has_row(&err, "loc UP infra a repo 1 rule"), "{err}");
    let env = &ca.world.env;
    assert_eq!(protected(env)[..2], [root.clone(), home_root.clone()]);
    let texts = [
        root.as_str(),
        home_root.as_str(),
        "proxy-root",
        "start-root",
        "Proxy Root CA",
        "Home Root CA",
    ];
    assert_hidden(env, &texts).await;
    assert_refused_through_link(env, &ca.proj, &root, "ca-link").await;
    assert_refused_through_link(env, &ca.proj, &home_root, "home-link").await;
    let err = stop(started).await;
    assert_eq!(err.matches("[trust]").count(), 2, "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn files_of_the_flag_come_after_those_of_the_inventory_one_in_both_once_and_are_protected() {
    if !in_child(
        "files_of_the_flag_come_after_those_of_the_inventory_one_in_both_once_and_are_protected",
        &[],
    ) {
        return;
    }
    let ca = ca_world();
    let root = format!("{}/proxy-root.pem", ca.certs);
    let flag = format!("{}/flag-root.pem", ca.certs);
    ca_file(&root, "proxy");
    ca_file(&flag, "flag");
    name_cas(&ca, &[&root]);
    let again = format!("{}/./proxy-root.pem", ca.certs);
    let started = run(&ca, &[(&flag, &flag), (&again, &root)]);
    started.ready().await;
    let err = started.err.text();
    let first = format!(
        "{}\n{}\n",
        trust_line("Proxy Root CA", &root),
        trust_line("Flag Root CA", &flag)
    );
    assert!(err.starts_with(&first), "{err}");
    assert_eq!(err.matches("[trust]").count(), 2, "{err}");
    let env = &ca.world.env;
    assert!(protected(env).contains(&flag));
    assert_hidden(env, &[&root, &flag, "flag-root", "Flag Root CA"]).await;
    assert_refused_through_link(env, &ca.proj, &flag, "flag-link").await;
    stop(started).await;
}

const TRICKY_SHOWN: &str = "Proxy\\u009b Root\\u202e CA";

fn assert_cleaned(err: &str) {
    assert!(!err.contains(['\u{9b}', '\u{202e}']), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_trust_line_is_cleaned_for_the_terminal() {
    if !in_child("each_trust_line_is_cleaned_for_the_terminal", &[]) {
        return;
    }
    let ca = ca_world();
    let root = format!("{}/proxy-root.pem", ca.certs);
    ca_file(&root, "tricky");
    name_cas(&ca, &[&root]);
    let started = run(&ca, &[]);
    started.ready().await;
    let err = started.err.text();
    assert!(
        err.starts_with(&format!("{}\n", trust_line(TRICKY_SHOWN, &root))),
        "{err}"
    );
    assert_cleaned(&err);
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_file_stops_start_before_anything_opens_with_its_text() {
    if !in_child("a_bad_file_stops_start_before_anything_opens_with_its_text", &[]) {
        return;
    }
    let ca = ca_world();
    let missing = format!("{}/missing.pem", ca.certs);
    name_cas(&ca, &[&missing]);
    let (code, out, err) = run(&ca, &[]).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, format!("extra CA file {missing}: cannot be read\n"));
    assert_eq!(out, "");
    assert!(!state_written(&ca.world.env), "nothing of a session is written");

    let good = format!("{}/proxy-root.pem", ca.certs);
    ca_file(&good, "proxy");
    name_cas(&ca, &[&good]);
    let empty = format!("{}/empty.pem", ca.certs);
    std::fs::write(&empty, "").expect("a file");
    let (code, _, err) = run(&ca, &[(&empty, &empty)]).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, format!("extra CA file {empty}: holds no certificate\n"));
    assert!(!state_written(&ca.world.env));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_of_the_system_that_cannot_be_read_stops_start_after_the_lines_of_the_files() {
    let more = [("SSL_CERT_FILE", "/nonexistent/ksp-no-store"), ("SSL_CERT_DIR", "")];
    if !in_child(
        "a_store_of_the_system_that_cannot_be_read_stops_start_after_the_lines_of_the_files",
        &more,
    ) {
        return;
    }
    let ca = ca_world();
    let root = format!("{}/proxy-root.pem", ca.certs);
    ca_file(&root, "proxy");
    name_cas(&ca, &[&root]);
    let (code, out, err) = run(&ca, &[]).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let want = format!(
        "{}\nthe system's CAs could not be read for the bundle of psql, mysql and sqlcmd: ",
        trust_line("Proxy Root CA", &root)
    );
    assert!(err.starts_with(&want) && err.lines().count() == 2, "{err}");
    assert_eq!(out, "");
    assert!(!state_written(&ca.world.env), "nothing of a session is written");
}

async fn not_opened(ca: &Ca, flags: &[(&str, &str)]) {
    let (code, _, err) = run(ca, flags).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(has_row(&err, &format!("loc SKIPPED infra a repo {HOLDS}")), "{err}");
    assert!(err.ends_with("nothing could be opened\n"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_folder_that_holds_a_file_of_the_inventory_is_not_opened() {
    if !in_child("a_local_folder_that_holds_a_file_of_the_inventory_is_not_opened", &[]) {
        return;
    }
    let ca = ca_world();
    let inside = format!("{}/proxy-root.pem", ca.proj);
    ca_file(&inside, "proxy");
    name_cas(&ca, &[&inside]);
    not_opened(&ca, &[]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_folder_that_holds_a_file_of_the_flag_is_not_opened() {
    if !in_child("a_local_folder_that_holds_a_file_of_the_flag_is_not_opened", &[]) {
        return;
    }
    let ca = ca_world();
    let inside = format!("{}/proxy-root.pem", ca.proj);
    ca_file(&inside, "proxy");
    not_opened(&ca, &[(&inside, &inside)]).await;
}

// Two projects, shop and ops, each with a local folder infra of its own.
fn two_projects(ca: &Ca, shop: &[&str], ops: &[&str]) {
    for (who, cas) in [("shop", shop), ("ops", ops)] {
        let cwd = ca.world.folder.at(&format!("proj-{who}"));
        std::fs::create_dir_all(&cwd).expect("a folder");
        std::fs::write(format!("{cwd}/a.txt"), format!("{who} files\n")).expect("a file");
        let mut inventory = json!({"local": [infra(&cwd)]});
        if !cas.is_empty() {
            inventory["extraCaFiles"] = json!(cas);
        }
        project(&ca.world, who, &inventory);
    }
}

fn start_both(ca: &Ca, flags: Vec<CaFile>) -> Term {
    let kinds = kinds_with(Vec::new());
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let projects = [Some("shop"), Some("ops")];
    launch_many(
        &ca.world.env,
        &projects,
        false,
        options,
        Shape::default(),
        move |host, _| {
            host.kinds = kinds;
            host.extra_ca_files = flags;
        },
    )
}

async fn both_ready(started: &Term) {
    started
        .until("both sessions", |term| {
            let out = term.out.text();
            out.contains("[shop] Leave this running") && out.contains("[ops] Leave this running")
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_start_in_one_process_refuses_a_second_set_of_extra_cas() {
    if !in_child("a_second_start_in_one_process_refuses_a_second_set_of_extra_cas", &[]) {
        return;
    }
    let ca = ca_world();
    let shop_file = format!("{}/shop-root.pem", ca.certs);
    let ops_file = format!("{}/ops-root.pem", ca.certs);
    ca_file(&shop_file, "shop");
    ca_file(&ops_file, "ops");
    two_projects(&ca, &[&shop_file], &[&ops_file]);
    let start = |name: &str| {
        let env = paths::with_project(&ca.world.env, Some(name));
        let kinds = kinds_with(Vec::new());
        session::run(&env, local_infra(), move |host| host.kinds = kinds)
    };
    let shop = start("shop");
    shop.ready().await;
    let (code, _, err) = start("ops").ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let want = format!("{}\nextra CAs were already set\n", trust_line("ops CA", &ops_file));
    assert_eq!(err, want);
    assert!(!state_written(&paths::with_project(&ca.world.env, Some("ops"))));
    stop(shop).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn start_all_trusts_the_files_of_every_project_and_of_the_flag_once_before_any_session() {
    if !in_child(
        "start_all_trusts_the_files_of_every_project_and_of_the_flag_once_before_any_session",
        &[],
    ) {
        return;
    }
    let ca = ca_world();
    let file = |who: &str| format!("{}/{who}-root.pem", ca.certs);
    let [shared, shop, ops, flag] = ["shared", "shop", "ops", "flag"].map(file);
    for (path, key) in [(&shared, "shared"), (&shop, "shop"), (&ops, "ops"), (&flag, "flag")] {
        ca_file(path, key);
    }
    let shared_again = format!("{}/./shared-root.pem", ca.certs);
    two_projects(&ca, &[&shared, &shop], &[&shared_again, &ops]);
    let flags = vec![CaFile {
        written: flag.clone(),
        path: flag.clone(),
    }];
    let started = start_both(&ca, flags);
    both_ready(&started).await;
    let err = started.err.text();
    let lines: Vec<&str> = err.lines().collect();
    let said = [
        trust_line("shared CA", &shared),
        trust_line("shop CA", &shop),
        trust_line("ops CA", &ops),
        trust_line("Flag Root CA", &flag),
    ];
    assert!(
        !lines.iter().any(|line| line.contains("can change the inventory")),
        "{err}"
    );
    assert_eq!(lines[..4], said, "{err}");
    assert_eq!(err.matches("[trust]").count(), 4, "{err}");
    for who in ["shop", "ops"] {
        let env = paths::with_project(&ca.world.env, Some(who));
        let kept = protected(&env);
        for file in [&shared, &shop, &ops, &flag] {
            assert!(kept.contains(file), "{who} protects {file}: {kept:?}");
        }
        assert_hidden(&env, &[&shared, &shop, &ops, &flag, "shared-root", "Flag Root CA"]).await;
    }
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_of_several_projects_cleans_each_trust_line_as_start_does() {
    if !in_child("a_start_of_several_projects_cleans_each_trust_line_as_start_does", &[]) {
        return;
    }
    let ca = ca_world();
    let root = format!("{}/proxy-root.pem", ca.certs);
    ca_file(&root, "tricky");
    two_projects(&ca, &[&root], &[]);
    let started = start_both(&ca, Vec::new());
    both_ready(&started).await;
    let err = started.err.text();
    assert!(
        err.starts_with(&format!("{}\n", trust_line(TRICKY_SHOWN, &root))),
        "{err}"
    );
    assert_cleaned(&err);
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_file_of_one_project_stops_start_all_before_any_session() {
    if !in_child("a_bad_file_of_one_project_stops_start_all_before_any_session", &[]) {
        return;
    }
    let ca = ca_world();
    let good = format!("{}/proxy-root.pem", ca.certs);
    ca_file(&good, "proxy");
    let missing = format!("{}/missing.pem", ca.certs);
    two_projects(&ca, &[&good], &[&missing]);
    let (code, out, err) = start_both(&ca, Vec::new()).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert_eq!(err, format!("extra CA file {missing}: cannot be read\n"));
    assert_eq!(out, "");
    for who in ["shop", "ops"] {
        assert!(!state_written(&paths::with_project(&ca.world.env, Some(who))), "{who}");
    }
}
