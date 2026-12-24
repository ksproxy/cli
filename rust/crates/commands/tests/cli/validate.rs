//! `ksproxy validate`: test/validate.

use std::sync::{Arc, Mutex};

use crate::common::{Keep, Ran, World, host, no_terminal};
use ksp_base::traits::{Boxed, Store, StoreRead};
use ksp_base::{Env, js};
use ksp_commands::run_with;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use serde_json::{Value, json};

const PW: &str = "Qshop-S3CR3T-validate-value";
const BASH_ARGS: &str = "printf BASH-ARGS-%s MARK";

// A store that holds items, and notes what it was asked. With `signal`, a read sends it first.
#[derive(Default)]
struct FakeStore {
    items: Vec<(&'static str, String)>,
    error: Option<&'static str>,
    signal: Option<(ProcessSignals, Signal)>,
    calls: Mutex<Vec<String>>,
}

impl Store for FakeStore {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        self.calls.lock().unwrap().push(format!("{kind} {name}"));
        if let Some((signals, signal)) = &self.signal {
            signals.send(match signal {
                Signal::Terminate => Signal::Terminate,
                _ => Signal::Interrupt,
            });
        }
        let value = self
            .items
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value.clone());
        let got = match (self.error, value, &self.signal) {
            (Some(error), ..) => StoreRead::Failed {
                error: error.to_owned(),
                damaged: false,
            },
            (None, Some(value), _) => StoreRead::Value {
                value: value.into(),
                written: "2026-12-01".into(),
            },
            (None, None, Some(_)) => StoreRead::Value {
                value: "a-value".into(),
                written: "2026-12-01".into(),
            },
            (None, None, None) => StoreRead::Missing,
        };
        Box::pin(async { got })
    }
    fn write<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Value) -> Boxed<'a, Result<(), String>> {
        panic!("validate writes nothing")
    }
    fn item_path<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, Result<String, String>> {
        panic!("validate takes no path")
    }
}

fn store(items: &[(&'static str, &str)]) -> Arc<FakeStore> {
    let items = items.iter().map(|(name, value)| (*name, (*value).to_owned())).collect();
    Arc::new(FakeStore {
        items,
        ..FakeStore::default()
    })
}

// A world with these inventories, by project, "default" for inventory.json.
fn world(inventories: &[(&str, Value)]) -> World {
    let world = World::new();
    world.dir("cfg/projects");
    for (project, inventory) in inventories {
        match *project {
            "default" => world.inventory(inventory.clone()),
            name => world.project(name, inventory.clone()),
        }
    }
    world
}

fn one(inventory: Value) -> World {
    world(&[("default", inventory)])
}

async fn run_on(
    env: &Env,
    args: &[&str],
    read: Option<Arc<FakeStore>>,
    out: Arc<dyn Stream>,
    signals: Option<ProcessSignals>,
) -> (i32, String) {
    let err = Arc::new(Keep::default());
    let mut host = host(Arc::new(Keep::default()), err.clone());
    host.io.stdout = out;
    host.terminal = Some(no_terminal());
    host.signals = signals;
    host.read_store = read.map(|store| store as Arc<dyn Store>);
    let words = std::iter::once("validate")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    let code = run_with(words, env.clone(), host).await;
    let err = err.text.lock().unwrap().clone();
    (code, err)
}

async fn run_with_store(env: &Env, args: &[&str], read: Arc<FakeStore>) -> Ran {
    let out = Arc::new(Keep::default());
    let (code, err) = run_on(env, args, Some(read), out.clone(), None).await;
    let out = out.text.lock().unwrap().clone();
    Ran { code, out, err }
}

async fn run(world: &World) -> Ran {
    run_with_store(&world.env, &[], store(&[])).await
}

// The lines as KIND NAME STATUS TEXT with one space.
fn lines(ran: &Ran) -> Vec<String> {
    let squeeze = |line: &str| {
        let mut out = line.to_owned();
        while out.contains("  ") {
            out = out.replace("  ", " ");
        }
        out
    };
    ran.out.lines().filter(|line| !line.is_empty()).map(squeeze).collect()
}

fn secret(key: &str) -> Value {
    json!({"from": "secret", "key": key})
}
fn from_env(key: &str) -> Value {
    json!({"from": "env", "key": key})
}
fn from_bash(args: &str) -> Value {
    json!({"from": "bash", "args": args})
}
fn from_file(key: &str) -> Value {
    json!({"from": "file", "key": key})
}

fn http(name: &str, credentials: Value) -> Value {
    json!({"name": name, "baseUrl": format!("https://{name}.example.com/"), "credentials": credentials, "allow": ["GET /x"]})
}

fn nowhere(ran: &Ran, hidden: &[&str]) {
    for text in hidden {
        assert!(!format!("{}{}", ran.out, ran.err).contains(text), "{text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_source_is_checked_and_no_value_path_or_args_shows() {
    let mut world = world(&[("default", json!({}))]);
    world.put("KEY-PATH-MARK", format!("{}\n", "k".repeat(2000)));
    world.put("TOKEN-PATH-MARK", "file-token-value\n");
    world.inventory(json!({
        "reviewers": {"gpt": {"baseUrl": "https://api.example.com/v1/", "model": "m", "credentials": {"apiKey": secret("REVIEW_KEY")}}},
        "targets": {
            "postgres": [{"name": "shop-db", "host": "db1.example.com", "database": "shop", "allow": ["select 1"], "credentials": {"user": "report", "password": secret("SHOP_DB_PASSWORD")}}],
            "http": [
                http("jira", json!({"token": from_env("JIRA_TOKEN")})),
                http("grafana", json!({"token": from_bash(BASH_ARGS)})),
                http("wiki", json!({"headers": {"X-Key": from_file(&world.at("TOKEN-PATH-MARK"))}})),
            ],
            "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"], "credentials": {"identityFile": from_file(&world.at("KEY-PATH-MARK")), "password": from_env("WEB_PW")}}],
        },
    }));
    world.env.insert("WEB_PW".into(), PW.into());
    let review = format!("{PW}-review");
    let read = store(&[("SHOP_DB_PASSWORD", PW), ("REVIEW_KEY", &review)]);
    let ran = run_with_store(&world.env, &[], read.clone()).await;
    assert_eq!(
        lines(&ran),
        [
            "-- inventory OK loaded, 5 targets, 1 reviewer",
            "-- reviewer gpt OK apiKey: secret REVIEW_KEY, remembered",
            "ssh web1 OK password: env WEB_PW, set; identityFile: file, not checked (start and doctor read it)",
            "http jira FAIL token: env JIRA_TOKEN is not set",
            "http grafana OK token: bash, not run (start and doctor run it)",
            "http wiki OK headers[#1]: file, not checked (start and doctor read it)",
            "pg shop-db OK user: plain; password: secret SHOP_DB_PASSWORD, remembered",
            "4 of 5 targets OK, 0 warnings",
        ]
    );
    assert_eq!(ran.code, 1);
    nowhere(
        &ran,
        &[PW, "file-token-value", "PATH-MARK", "BASH-ARGS", "printf", "report"],
    );
    let mut calls = read.calls.lock().unwrap().clone();
    calls.sort();
    assert_eq!(calls, ["secret REVIEW_KEY", "secret SHOP_DB_PASSWORD"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_secret_and_a_bad_ssh_password_fail_and_no_file_is_read() {
    let mut world = world(&[("default", json!({}))]);
    world.put("empty", "");
    world.dir("folder");
    let ssh = |name: &str, credentials: Value| json!({"name": name, "host": format!("{name}.example.com"), "allow": ["uptime"], "credentials": credentials});
    let empty = world.at("empty");
    world.inventory(json!({"targets": {
        "ssh": [
            ssh("a", json!({"identityFile": from_file(&empty)})),
            ssh("b", json!({"identityFile": from_file(&world.at("gone"))})),
            ssh("c", json!({"identityFile": from_file(&world.at("folder"))})),
            ssh("d", json!({"password": from_env("TWO")})),
        ],
        "http": [
            http("e", json!({"token": secret("NOPE")})),
            http("f", json!({"token": from_bash("echo STDERR-MARK >&2; exit 3")})),
            http("g", json!({"token": from_bash("echo $((")})),
            http("h", json!({"token": from_file(&empty)})),
        ],
    }}));
    world.env.insert("TWO".into(), "one\ntwo".into());
    let ran = run(&world).await;
    let not_checked = "identityFile: file, not checked (start and doctor read it)";
    assert_eq!(
        lines(&ran)[1..],
        [
            format!("ssh a OK {not_checked}"),
            format!("ssh b OK {not_checked}"),
            format!("ssh c OK {not_checked}"),
            "ssh d FAIL password: env TWO cannot be an ssh password: it has a line end or is longer than 1023 bytes"
                .into(),
            "http e FAIL token: secrets NOPE is not set; run ksproxy secrets set NOPE".into(),
            "http f OK token: bash, not run (start and doctor run it)".into(),
            "http g OK token: bash, not run (start and doctor run it)".into(),
            "http h OK token: file, not checked (start and doctor read it)".into(),
            "6 of 8 targets OK, 0 warnings".into(),
        ]
    );
    assert_eq!(ran.code, 1);
    nowhere(&ran, &["STDERR-MARK", "$(("]);
}

#[tokio::test(flavor = "multi_thread")]
async fn old_fields_get_a_warning_with_the_new_form_and_count_as_ok() {
    let mut world = one(json!({
        "secrets": {"CMD_TOKEN": {"command": ["printf", "cmd-value-%s", "CMD-ARG-MARK"]}},
        "reviewers": {"gpt": {"baseUrl": "https://api.example.com/v1/", "model": "m", "keyEnv": "REVIEW_KEY"}},
        "targets": {
            "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"], "passwordEnv": "WEB_PW"}],
            "http": [{"name": "api", "baseUrl": "https://api.example.com/", "auth": {"bearerEnv": "CMD_TOKEN"}, "allow": ["GET /x"]}],
        },
    }));
    world.env.insert("WEB_PW".into(), PW.into());
    let ran = run_with_store(&world.env, &[], store(&[("REVIEW_KEY", &"k".repeat(20))])).await;
    let got = lines(&ran);
    assert_eq!(got[0], "-- inventory OK loaded, 2 targets, 1 reviewer");
    assert!(
        got[1].starts_with("-- reviewer gpt WARN keyEnv is old; write \"credentials\": { \"apiKey\": "),
        "{got:?}"
    );
    assert_eq!(
        got[2],
        "ssh web1 WARN passwordEnv is old; write \"credentials\": { \"password\": { \"from\": \"secret\", \"key\": \"WEB_PW\" } }"
    );
    assert!(got[3].starts_with("http api WARN auth.bearerEnv is old; write "));
    assert_eq!(got.last().unwrap(), "2 of 2 targets OK, 3 warnings");
    assert_eq!(ran.code, 0);
    nowhere(&ran, &[PW, "CMD-ARG-MARK"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_field_that_fails_is_a_fail_line() {
    let world = one(json!({"targets": {"ssh": [
        {"name": "web1", "host": "web1.example.com", "allow": ["uptime"], "passwordEnv": "WEB_PW"},
        {"name": "web2", "host": "web2.example.com", "allow": ["uptime"], "identityFile": "~/no-such-key"},
    ]}}));
    let got = lines(&run(&world).await);
    assert_eq!(got[1], "ssh web1 FAIL password: WEB_PW is not set");
    assert_eq!(
        got[2],
        "ssh web2 WARN identityFile is old; write \"credentials\": { \"identityFile\": { \"from\": \"file\", \"key\": \"...\" } }"
    );
    assert_eq!(got.last().unwrap(), "1 of 2 targets OK, 1 warning");
}

#[tokio::test(flavor = "multi_thread")]
async fn command_and_mcp_variables_a_tunnel_the_port_forwards_and_an_entry_without_credentials() {
    let mut world = one(json!({
        "portforwards": {
            "ssh": [{"name": "pf-db", "host": "bastion2.example.com", "to": "db2.example.com:5432", "localPort": 15432, "credentials": {"password": from_env("PF_PW")}}],
            "kubernetes": [{"name": "pf-lab", "kubeconfig": "~/no-such-kubeconfig", "to": "db.shop.svc:5432", "localPort": 15433,
                "tunnel": {"host": "bastion3.example.com", "localPort": 16443, "remote": "192.0.2.1:6443", "credentials": {"password": from_env("PF_PW")}}}],
        },
        "targets": {
            "command": [{"name": "deploy", "program": "/bin/echo", "env": {"TOKEN": from_env("PF_PW"), "OTHER": "plain-text", "OLD": {"fromEnv": "PF_PW"}}, "args": ["x"], "allow": ["x"]}],
            "mcp": [{"name": "tools", "command": ["/bin/cat"], "env": {"KEY": from_env("PF_PW")}, "allow": ["read_x"]}],
            "redis": [{"name": "cache", "host": "cache.example.com", "tunnel": {"host": "bastion1.example.com", "credentials": {"password": secret("TUN_PW")}}, "allow": ["GET x"]}],
            "local": [{"name": "here", "cwd": "/tmp", "allow": ["cat *"]}],
        },
    }));
    world.env.insert("PF_PW".into(), PW.into());
    let ran = run_with_store(&world.env, &[], store(&[("TUN_PW", PW)])).await;
    let got = lines(&ran);
    assert_eq!(
        got[..6],
        [
            "-- inventory OK loaded, 4 targets",
            "loc here OK no credentials",
            "cmd deploy WARN env[\"OLD\"].fromEnv is old; write \"env\": { \"OLD\": { \"from\": \"secret\", \"key\": \"PF_PW\" } }",
            "rds cache OK tunnel.password: secret TUN_PW, remembered",
            "mcp tools OK env.KEY: env PF_PW, set",
            "fwd pf-db OK password: env PF_PW, set",
        ],
        "{}",
        ran.out
    );
    assert_eq!(
        got[6],
        "fwd pf-lab WARN kubeconfig is old; write \"credentials\": { \"kubeconfig\": { \"from\": \"file\", \"key\": \"...\" } }"
    );
    assert_eq!(got.last().unwrap(), "4 of 4 targets OK, 2 warnings");
    assert_eq!(ran.code, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_cannot_be_read_fails_the_target_and_one_value_is_read_once() {
    let world = one(
        json!({"targets": {"http": [http("a", json!({"token": secret("T")})), http("b", json!({"token": secret("T")}))]}}),
    );
    let read = Arc::new(FakeStore {
        error: Some("the store is locked"),
        ..FakeStore::default()
    });
    let ran = run_with_store(&world.env, &[], read.clone()).await;
    assert_eq!(
        lines(&ran)[1..3],
        [
            "http a FAIL token: the store is locked",
            "http b FAIL token: the store is locked"
        ]
    );
    assert_eq!(read.calls.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_that_does_not_load_or_that_others_can_change_is_one_fail_line() {
    let world = world(&[]);
    world.put("cfg/inventory.json", "{ \"targets\": ");
    let ran = run(&world).await;
    let got = lines(&ran);
    assert!(
        got[0].starts_with("-- inventory FAIL inventory ") && got[0].contains("is not valid JSON"),
        "{got:?}"
    );
    assert_eq!(
        (got.last().unwrap().as_str(), ran.code),
        ("0 of 0 targets OK, 0 warnings", 1)
    );
    world.chmod("cfg/inventory.json", 0o666);
    let ran = run(&world).await;
    assert!(lines(&ran)[0].starts_with("-- inventory FAIL "), "{ran:?}");
    assert_eq!(ran.code, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_the_inventory_names_and_that_others_can_change_fails_its_project() {
    let world = world(&[]);
    world.put("known_hosts", "");
    world.chmod("known_hosts", 0o666);
    let option = format!("UserKnownHostsFile={}", world.at("known_hosts"));
    world.inventory(
        json!({"targets": {"ssh": [{"name": "a", "host": "a.example.com", "allow": ["uptime"], "options": [option]}]}}),
    );
    let ran = run(&world).await;
    assert!(
        lines(&ran)[0].starts_with("-- inventory FAIL a file that the inventory names"),
        "{ran:?}"
    );
    assert_eq!(ran.code, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_project_every_project_and_no_inventory() {
    let here = json!({"targets": {"local": [{"name": "here", "cwd": "/tmp", "allow": ["cat *"]}]}});
    let two = world(&[("default", here.clone()), ("shop", here)]);
    let ran = run_with_store(&two.env, &["--project", "shop"], store(&[])).await;
    assert_eq!(
        (lines(&ran).last().unwrap().as_str(), ran.code),
        ("1 of 1 targets OK, 0 warnings", 0)
    );
    let ran = run_with_store(&two.env, &["--all-projects"], store(&[])).await;
    assert_eq!(
        lines(&ran),
        [
            "-- default inventory OK loaded, 1 target",
            "loc default/here OK no credentials",
            "-- shop inventory OK loaded, 1 target",
            "loc shop/here OK no credentials",
            "2 of 2 targets OK, 0 warnings",
        ]
    );
    let none = world(&[]);
    let ran = run_with_store(&none.env, &["--all-projects"], store(&[])).await;
    assert!(ran.code == 1 && ran.err.contains("ksproxy init"), "{ran:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_error_is_2() {
    let world = world(&[]);
    for args in [
        &["web1"][..],
        &["--project", "a,b"],
        &["--project", "shop", "--all-projects"],
        &["--verbose"],
    ] {
        let ran = run_with_store(&world.env, args, store(&[])).await;
        assert!(ran.code == 2 && ran.err.contains("Usage: ksproxy"), "{args:?}: {ran:?}");
    }
}

async fn stopped_by(world: &World, signal: Signal, args: &[&str]) -> Ran {
    let signals = ProcessSignals::listen().unwrap();
    let read = Arc::new(FakeStore {
        signal: Some((signals.clone(), signal)),
        ..FakeStore::default()
    });
    let out = Arc::new(Keep::default());
    let (code, err) = run_on(&world.env, args, Some(read), out.clone(), Some(signals)).await;
    let out = out.text.lock().unwrap().clone();
    Ran { code, out, err }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_the_checks_and_starts_no_other_project() {
    let world = one(
        json!({"targets": {"http": [http("a", json!({"token": secret("A")})), http("b", json!({"token": secret("B")}))]}}),
    );
    let ran = stopped_by(&world, Signal::Interrupt, &[]).await;
    assert!(ran.code == 1 && ran.out.contains("stopped: Ctrl-C"), "{ran:?}");
    let one = json!({"targets": {"http": [http("a", json!({"token": secret("A")}))]}});
    let two = self::world(&[("default", one.clone()), ("shop", one)]);
    let ran = stopped_by(&two, Signal::Terminate, &["--all-projects"]).await;
    assert!(
        ran.code == 1 && ran.out.contains("stopped: terminated") && !ran.out.contains("shop"),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_store_of_a_test_it_opens_the_store_of_this_machine_and_never_makes_one() {
    let mut world = one(json!({"targets": {"http": [http("a", json!({"token": secret("T")}))]}}));
    world.env.insert("KSPROXY_KEYCHAIN".into(), "off".into());
    let out = Arc::new(Keep::default());
    let (code, _) = run_on(&world.env, &[], None, out.clone(), None).await;
    let out = out.text.lock().unwrap().clone();
    assert!(code == 1 && out.contains("token: secrets T is not set"), "{out}");
    assert!(!world.exists("st/vault"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_without_tunnel_a_tunnel_key_a_plain_user_and_a_reviewer_without_key() {
    let world = world(&[]);
    world.put("CLUSTER-PATH-MARK", "x\n");
    world.put("OTHER-PATH-MARK", "y\n");
    let (file, other) = (world.at("CLUSTER-PATH-MARK"), world.at("OTHER-PATH-MARK"));
    world.inventory(json!({
        "reviewers": {"bare": {"baseUrl": "https://api.example.com/v1/", "model": "m"}},
        "portforwards": {"kubernetes": [{"name": "pf-new", "kubeconfig": other, "to": "db.shop.svc:5432", "localPort": 15433}]},
        "targets": {
            "kubernetes": [
                {"name": "lab", "kubeconfig": file, "proxyPort": 18001, "allow": ["get *"]},
                {"name": "far", "kubeconfig": file, "proxyPort": 18002, "tunnel": {"host": "bastion1.example.com", "localPort": 16443, "remote": "192.0.2.1:6443", "identityFile": file}, "allow": ["get *"]},
            ],
            "http": [http("api", json!({"user": "report", "password": secret("PW")}))],
            "mcp": [{"name": "tools", "command": ["/bin/cat"], "env": {"PLAIN": "text"}, "allow": ["read_x"]}],
        },
    }));
    let ran = run_with_store(&world.env, &[], store(&[("PW", "PW")])).await;
    let got = lines(&ran);
    let old = "kubeconfig is old; write \"credentials\": { \"kubeconfig\": { \"from\": \"file\", \"key\": \"...\" } }";
    assert_eq!(
        got,
        [
            "-- inventory OK loaded, 4 targets, 1 reviewer".to_owned(),
            "-- reviewer bare OK no credentials".into(),
            format!("kube lab WARN {old}"),
            format!(
                "kube far WARN {old}; tunnel.identityFile is old; write \"tunnel\": {{ \"credentials\": {{ \"identityFile\": {{ \"from\": \"file\", \"key\": \"...\" }} }} }}"
            ),
            "http api OK user: plain; password: secret PW, remembered".into(),
            "mcp tools OK no credentials".into(),
            format!("fwd pf-new WARN {old}"),
            "4 of 4 targets OK, 3 warnings".into(),
        ]
    );
    nowhere(&ran, &["report"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_file_from_a_source_is_checked_as_its_source() {
    let mut world = one(json!({
        "portforwards": {
            "ssh": [{"name": "pf", "host": "bastion2.example.com", "to": "db2.example.com:5432", "localPort": 15432, "credentials": {"identityFile": from_env("KEY_VAR")}}],
            "kubernetes": [{"name": "pk", "to": "db.shop.svc:5432", "localPort": 15433, "credentials": {"kubeconfig": from_bash("echo BASH-KUBE-MARK")}}],
        },
        "targets": {
            "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"], "credentials": {"identityFile": secret("WEB1_KEY")}}],
            "kubernetes": [{"name": "lab", "proxyPort": 18001, "allow": ["get *"], "credentials": {"kubeconfig": secret("LAB_KUBECONFIG")},
                "tunnel": {"host": "bastion1.example.com", "localPort": 16443, "remote": "192.0.2.1:6443", "credentials": {"identityFile": secret("MISSING_KEY")}}}],
            "kafka": [{"name": "events", "bootstrap": "kafka1.example.com:9092", "allow": ["topics --list"], "credentials": {"clientConfig": from_env("KEY_VAR")}}],
        },
    }));
    world.env.insert("KEY_VAR".into(), "key-content-MARK".into());
    let ran = run_with_store(
        &world.env,
        &[],
        store(&[("WEB1_KEY", "line1\nline2\n"), ("LAB_KUBECONFIG", "apiVersion: v1")]),
    )
    .await;
    assert_eq!(
        lines(&ran)[1..],
        [
            "ssh web1 OK identityFile: secret WEB1_KEY, remembered",
            "kube lab FAIL tunnel.identityFile: secrets MISSING_KEY is not set; run ksproxy secrets set MISSING_KEY --from-file PATH",
            "kfk events OK clientConfig: env KEY_VAR, set",
            "fwd pf OK identityFile: env KEY_VAR, set",
            "fwd pk OK kubeconfig: bash, not run (start and doctor run it)",
            "2 of 3 targets OK, 0 warnings",
        ]
    );
    nowhere(&ran, &["MARK"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_value_that_start_refuses_before_it_connects_is_a_fail_line_without_the_value() {
    let lines_env = || from_env("LINES");
    let sql = |name: &str, credentials: Value| json!({"name": name, "host": "db1.example.com", "database": "shop", "allow": ["select 1"], "credentials": credentials});
    let mut world = one(json!({"targets": {
        "http": [http("a", json!({"token": lines_env()})), http("b", json!({"headers": {"X-Key": from_env("BLANK")}}))],
        "elasticsearch": [{"name": "es", "url": "https://es.example.com:9200", "allow": ["GET /_cluster/health"], "credentials": {"apiKey": lines_env()}}],
        "redis": [{"name": "cache", "allow": ["GET x"], "credentials": {"uri": from_env("BAD_URI")}}],
        "postgres": [{"name": "pg-uri", "allow": ["select 1"], "credentials": {"uri": from_env("BAD_URI")}}, sql("pg-user", json!({"user": from_env("BAD_USER"), "password": from_env("BLANK")}))],
        "mongodb": [{"name": "orders", "database": "shop", "allow": ["find orders"], "credentials": {"uri": from_env("MONGO")}}],
        "mcp": [{"name": "far", "url": "https://mcp.example.com/mcp", "login": "token", "allow": ["read_x"], "credentials": {"token": lines_env()}}],
    }}));
    for (name, value) in [
        ("LINES", "MARK-one\nMARK-two"),
        ("BAD_URI", "MARK-garbage"),
        ("BAD_USER", "MARK user"),
        ("BLANK", "   "),
        ("MONGO", "MARK://db1"),
    ] {
        world.env.insert(name.into(), value.into());
    }
    let ran = run(&world).await;
    let got = lines(&ran);
    assert_eq!(got.len(), 10, "{}", ran.out);
    for line in &got[1..9] {
        let words: Vec<&str> = js::split_space(line);
        assert_eq!(words[2], "FAIL", "{line}");
        assert!(words[3].ends_with(':'), "{line}");
    }
    assert_eq!(got[9], "0 of 8 targets OK, 0 warnings");
    nowhere(&ran, &["MARK"]);
}

// A stream that takes nothing, and counts what it was given.
#[derive(Default)]
struct Closed(Mutex<usize>);

impl Stream for Closed {
    fn write(&self, _: &str) -> std::io::Result<()> {
        *self.0.lock().unwrap() += 1;
        Err(std::io::ErrorKind::BrokenPipe.into())
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<u64> {
        None
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_output_ends_it_without_a_trace() {
    let world = one(
        json!({"targets": {"http": [http("a", json!({"token": from_bash("echo x")})), http("b", json!({"token": from_bash("echo y")}))]}}),
    );
    let out = Arc::new(Closed::default());
    let (code, err) = run_on(&world.env, &[], Some(store(&[])), out.clone(), None).await;
    assert_eq!((code, err.as_str(), *out.0.lock().unwrap()), (1, "", 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_bash_source_and_no_command_is_run_and_without_bash_a_bash_source_fails() {
    let world = world(&[]);
    let ran_file = world.at("ran");
    world.inventory(json!({
        "secrets": {"CMD_TOKEN": {"command": ["touch", ran_file]}},
        "targets": {"http": [
            http("a", json!({"token": from_bash(&format!("touch '{ran_file}'"))})),
            {"name": "b", "baseUrl": "https://b.example.com/", "auth": {"bearerEnv": "CMD_TOKEN"}, "allow": ["GET /x"]},
        ]},
    }));
    let ran = run(&world).await;
    let got = lines(&ran);
    assert_eq!(got[1], "http a OK token: bash, not run (start and doctor run it)");
    assert!(
        got[2].starts_with("http b WARN auth.bearerEnv is old; write "),
        "{got:?}"
    );
    assert_eq!(ran.code, 0);
    assert!(!world.exists("ran"));
    let mut env = world.env.clone();
    env.insert("PATH".into(), world.base.clone());
    let without = run_with_store(&env, &[], store(&[])).await;
    assert_eq!(lines(&without)[1], "http a FAIL token: bash: not found on PATH");
    assert_eq!(without.code, 1);
    let mut env = world.env.clone();
    env.insert("CMD_TOKEN".into(), "from-env-value".into());
    let set = run_with_store(&env, &[], store(&[])).await;
    assert!(lines(&set)[2].starts_with("http b WARN "), "{set:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_name_with_a_command_is_not_run_when_another_of_its_target_fails() {
    let world = one(json!({
        "secrets": {"CMD_TOKEN": {"command": ["false"]}},
        "targets": {"http": [{"name": "b", "baseUrl": "https://b.example.com/", "auth": {"bearerEnv": "CMD_TOKEN"}, "secretHeaders": {"X-Key": "NOT_SET"}, "allow": ["GET /x"]}]},
    }));
    assert_eq!(
        lines(&run(&world).await)[1],
        "http b FAIL headers[#1]: NOT_SET is not set"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn values_that_the_kinds_take_are_ok_and_a_bad_header_of_an_mcp_server_fails() {
    let mcp = |name: &str, mut more: Value| {
        more["name"] = name.into();
        more["allow"] = json!(["read_x"]);
        more
    };
    let mut world = one(json!({"targets": {
        "postgres": [{"name": "shop-db", "host": "db1.example.com", "database": "shop", "allow": ["select 1"], "credentials": {"user": from_env("GOOD"), "password": secret("PW")}}],
        "mcp": [
            mcp("bad", json!({"url": "https://mcp.example.com/mcp", "credentials": {"headers": {"X-Key": from_env("BLANK")}}})),
            mcp("far", json!({"url": "https://mcp2.example.com/mcp", "login": "token", "credentials": {"token": from_env("GOOD")}})),
            mcp("near", json!({"command": ["/bin/cat"], "env": {"KEY": from_env("GOOD")}})),
        ],
    }}));
    world.env.insert("GOOD".into(), "good-value".into());
    world.env.insert("BLANK".into(), "   ".into());
    let ran = run_with_store(&world.env, &[], store(&[("PW", "a-password")])).await;
    assert_eq!(
        lines(&ran)[1..],
        [
            "pg shop-db OK user: env GOOD, set; password: secret PW, remembered",
            "mcp bad FAIL headers[#1]: env BLANK is empty or holds only spaces",
            "mcp far OK token: env GOOD, set",
            "mcp near OK env.KEY: env GOOD, set",
            "3 of 4 targets OK, 0 warnings",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn one_bash_line_or_variable_for_user_and_password_is_the_fail_of_start() {
    let same = from_bash("echo BASH-SAME-MARK");
    let world = one(
        json!({"targets": {"postgres": [{"name": "shop-db", "host": "db1.example.com", "database": "shop", "allow": ["select 1"], "credentials": {"user": same, "password": same}}]}}),
    );
    let ran = run(&world).await;
    assert_eq!(
        lines(&ran)[0],
        "-- inventory FAIL postgres \"shop-db\": credentials.user and credentials.password use the same bash line; each needs a source of its own"
    );
    assert_eq!(ran.code, 1);
    nowhere(&ran, &["MARK"]);
    let world = one(
        json!({"targets": {"rabbitmq": [{"name": "queue", "url": "https://mq.example.com:15671", "allow": ["GET /api/overview"], "userEnv": "X", "credentials": {"password": from_env("X")}}]}}),
    );
    assert_eq!(
        lines(&run(&world).await)[0],
        "-- inventory FAIL rabbitmq \"queue\": userEnv and credentials.password use the same variable; each needs a source of its own"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn init_writes_the_sample_in_the_new_form() {
    let world = world(&[]);
    assert_eq!(world.run(&["init"]).await.code, 0);
    let ran = run_with_store(&world.env, &[], store(&[])).await;
    assert!(ran.out.contains(", 0 warnings\n"), "{}", ran.out);
    assert!(!world.read("cfg/inventory.json").contains("Env"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_value_that_a_kind_refuses_is_named_with_its_key() {
    let mut world = one(json!({"targets": {
        "http": [http("a", json!({"token": from_env("TOK")})), http("b", json!({"token": secret("T"), "headers": {"X-Key": from_env("BLANK"), "X-Other": from_env("BL")}}))],
        "redis": [{"name": "cache", "allow": ["GET x"], "credentials": {"uri": from_env("URI")}}],
    }}));
    for (name, value) in [
        ("TOK", "MARK-one\nMARK-two"),
        ("BLANK", "  "),
        ("BL", "fine-value"),
        ("URI", "MARK-garbage"),
    ] {
        world.env.insert(name.into(), value.into());
    }
    let ran = run_with_store(&world.env, &[], store(&[("T", "a-token-value")])).await;
    let got = lines(&ran);
    assert_eq!(
        got[1],
        "http a FAIL token: env TOK holds a character that is not allowed"
    );
    assert_eq!(
        got[2],
        "http b FAIL headers[#1]: env BLANK is empty or holds only spaces"
    );
    assert!(
        got[3].starts_with("rds cache FAIL uri: env URI does not hold a connection string"),
        "{got:?}"
    );
    nowhere(&ran, &["MARK"]);
}

// The keychain program of the store gets no credential variable of an inventory file.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_of_the_store_gets_no_credential_variable() {
    let mut world = crate::secrets::world();
    world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    let stored = crate::secrets::cli(
        &["set", "STORED_KEY", "Qstored-S3CR3T-value"],
        &world.env,
        crate::secrets::With {
            terminal: Some(crate::secrets::terminal(&[])),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(stored.code, 0, "{}", stored.err);
    world.inventory(json!({"targets": {"http": [
        http("a", json!({"token": secret("STORED_KEY")})),
        http("b", json!({"token": {"from": "env", "key": "JIRA_TOKEN"}})),
    ]}}));
    world.env.insert("JIRA_TOKEN".into(), "Qjira-S3CR3T".into());
    std::fs::remove_file(world.at("kc/env")).ok();
    let out = Arc::new(Keep::default());
    let (code, _) = run_on(&world.env, &[], None, out.clone(), None).await;
    let out = out.text.lock().unwrap().clone();
    assert_eq!(code, 0, "{out}");
    let names = world.read("kc/env");
    assert!(names.lines().any(|line| line == "PATH"), "{names}");
    assert!(!names.lines().any(|line| line == "JIRA_TOKEN"), "{names}");
}
