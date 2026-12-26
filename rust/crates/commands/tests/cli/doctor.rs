//! test/doctor.test.js, test/trust-doctor.test.js, the doctor cases of test/trust-cli.test.js and of
//! test/identity-file-protect.test.js. CASES.md says which test covers what.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::stand_ins::{EchoKind, StandInStore, StandInTerminal};
use ksp_base::traits::Kinds;
use ksp_base::{Env, js};
use ksp_commands::{Host, run_with};
use ksp_start::io::{Io, Stream};
use ksp_start::signals::{ProcessSignals, Signal};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::common::{Keep, Ran, World, host};
use crate::ports::free_port;
use crate::vault::{Drill, Vault, lock};

const SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-master.sh");
const VAULT_VAR: &str = "VAULT_SHOP_TOKEN";
const VAULT_VALUE: &str = "Qshop-S3CR3T-doctor-test-value";
const HOLDS: &str = "folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory, or the --tls-key file of ksproxy expose)";

fn kinds(drill: &Arc<Drill>) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(Vault(drill.clone())));
    // A kind without a doctor check of its own.
    kinds.0.push(Arc::new(EchoKind));
    Arc::new(kinds)
}

// The host of a run of doctor: the kinds with the test vault, and a store of its own, so that no keychain is asked.
fn doctor_host(drill: &Arc<Drill>, out: Arc<dyn Stream>, err: Arc<Keep>) -> Host {
    let mut made = host(Arc::default(), err);
    made.kinds = kinds(drill);
    made.io = Io {
        stdout: out,
        stderr: made.io.stderr,
    };
    made.read_store = Some(Arc::new(StandInStore::default()));
    made
}

#[derive(Default)]
struct Set {
    tty: bool,
    columns: Option<u64>,
    check: Option<Duration>,
    signals: Option<ProcessSignals>,
}

async fn run_set(args: &[&str], env: &Env, drill: &Arc<Drill>, set: Set) -> Ran {
    let out = Arc::new(Keep {
        tty: set.tty,
        columns: set.columns,
        ..Keep::default()
    });
    let err = Arc::new(Keep::default());
    let mut made = doctor_host(drill, out.clone(), err.clone());
    if let Some(check) = set.check {
        made.doctor_limits.check = check;
    }
    made.signals = set.signals;
    let mut words = vec!["doctor".to_owned()];
    words.extend(args.iter().map(|word| (*word).to_owned()));
    let code = run_with(words, env.clone(), made).await;
    let out = out.text.lock().unwrap().clone();
    let err = err.text.lock().unwrap().clone();
    Ran { code, out, err }
}

// The default inventory (ssh web1 and the local folder infra), and the projects shop and ops.
struct Bench {
    world: World,
    drill: Arc<Drill>,
}

impl std::ops::Deref for Bench {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Bench {
    fn new() -> Bench {
        Bench::with(&["v1"])
    }

    fn with(vaults: &[&str]) -> Bench {
        let mut world = World::new();
        let env = &mut world.env;
        env.insert("KSPROXY_SSH".into(), SSH.into());
        env.insert("KSPROXY_FAKE_LOG".into(), format!("{}/ssh.log", world.base));
        env.insert(VAULT_VAR.into(), VAULT_VALUE.into());
        env.insert("NO_COLOR".into(), "1".into());
        let bench = Bench {
            world,
            drill: Arc::default(),
        };
        bench.inventory(json!({
            "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
            "local": [bench.local("proj-default")],
        }));
        bench.project("shop", bench.of("shop", vaults));
        bench.project("ops", bench.of("ops", &[]));
        bench
    }

    fn local(&self, folder: &str) -> Value {
        self.dir(folder);
        json!({"name": "infra", "cwd": self.at(folder), "allow": ["cat *"]})
    }

    // An ssh server and a local folder, named alike in every project, and the vault targets named in `vaults`.
    fn of(&self, who: &str, vaults: &[&str]) -> Value {
        let mut inventory = json!({
            "ssh": [{"name": "web1", "host": format!("web1.{who}.example"), "allow": ["uptime"]}],
            "local": [self.local(&format!("proj-{who}"))],
        });
        if !vaults.is_empty() {
            let targets: Vec<Value> = vaults
                .iter()
                .map(|name| json!({"name": name, "tokenEnv": VAULT_VAR, "allow": ["read *"]}))
                .collect();
            inventory["vault"] = targets.into();
        }
        inventory
    }

    fn file(&self, project: &str) -> String {
        self.at(&format!("cfg/projects/{project}.json"))
    }

    fn running(&self, project: &str) {
        let folder = if project == "default" {
            "st/session".to_owned()
        } else {
            format!("st/p/{project}/session")
        };
        self.session(&folder, json!([]));
    }

    async fn doctor(&self, args: &[&str]) -> Ran {
        self.doctor_set(args, Set::default()).await
    }

    async fn doctor_set(&self, args: &[&str], set: Set) -> Ran {
        run_set(args, &self.env, &self.drill, set).await
    }

    fn ssh_calls(&self) -> Vec<Vec<String>> {
        let log = std::fs::read_to_string(self.at("ssh.log")).unwrap_or_default();
        log.lines()
            .map(|line| line.trim_end_matches('|').split('|').map(str::to_owned).collect())
            .collect()
    }

    // The hosts that a shared connection was made to.
    fn masters(&self) -> Vec<String> {
        let calls = self
            .ssh_calls()
            .into_iter()
            .filter(|words| words.iter().any(|word| word == "-M"));
        calls.filter_map(|words| words.last().cloned()).collect()
    }

    fn doctor_folders(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.at("st")).into_iter().flatten().flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        names.filter(|name| name.starts_with("d-")).collect()
    }

    // No session folder, socket folder, log or listener of a project, and no temporary folder left.
    fn nothing_written(&self, state: &str) {
        for folder in ["session", "s", "logs"] {
            assert!(!self.exists(&format!("{state}/{folder}")), "{state}/{folder}");
        }
        assert!(!self.exists("st/listen/listen.json"));
        assert_eq!(self.doctor_folders(), Vec::<String>::new());
    }
}

// The kind, the name, the status and the detail of a line of the log; None for another line.
fn parts(line: &str) -> Option<(&str, &str, &str, &str)> {
    let digits = line.get(..8)?.chars().all(|c| c.is_ascii_digit() || c == ':');
    let rest = line.get(10..).filter(|_| digits)?;
    let (kind, rest) = rest.split_once(' ')?;
    let statuses = [" OK ", " FAIL ", " WARN ", " SKIPPED "];
    let (at, status) = statuses
        .iter()
        .filter_map(|status| rest.find(status).map(|at| (at, *status)))
        .min()?;
    let detail = js::trim_start(&rest[at + status.len()..]);
    Some((kind, js::trim(&rest[..at]), js::trim(status), detail))
}

// Each line as KIND NAME STATUS DETAIL, without the time and the padding; another line as it is.
fn brief(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| match parts(line) {
            Some((kind, name, status, detail)) => format!("{kind} {name} {status} {detail}"),
            None => line.to_owned(),
        })
        .collect()
}

// The targets doctor checked, as LABEL NAME.
fn checked(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(parts)
        .filter(|(kind, _, status, _)| *kind != "--" && ["OK", "FAIL"].contains(status))
        .map(|(kind, name, _, _)| format!("{kind} {name}"))
        .collect()
}

pub(crate) async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..2000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("waited for {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_selection_every_target_is_checked_and_nothing_of_a_session_is_written() {
    let w = Bench::new();
    let r = w.doctor(&[]).await;
    assert_eq!((r.code, r.err.as_str()), (0, ""), "{}", r.out);
    assert_eq!(
        brief(&r.out),
        [
            format!("-- inventory OK loaded {}", w.at("cfg/inventory.json")),
            "-- session OK no session is running".to_owned(),
            "ssh web1 OK connected".to_owned(),
            "loc infra OK folder checks passed".to_owned(),
            "2 of 2 targets OK".to_owned(),
        ]
    );
    w.nothing_written("st");
    // The ssh master was made in the temporary socket folder and closed again.
    let calls = w.ssh_calls();
    let masters: Vec<&Vec<String>> = calls
        .iter()
        .filter(|words| words.iter().any(|word| word == "-M"))
        .collect();
    assert_eq!(masters.len(), 1);
    let control = masters[0]
        .iter()
        .find_map(|word| word.strip_prefix("ControlPath="))
        .unwrap();
    let inside = control.strip_prefix(&w.at("st/d-")).unwrap();
    assert_eq!(&inside[6..], "/s/ssh-web1", "{control}");
    let last = calls
        .iter()
        .rfind(|words| words.iter().any(|word| word == control))
        .unwrap();
    assert_eq!(last[..4], ["-S", control, "-O", "exit"]);
}

// A kind may leave to its check what open would run, as the command kind its ping: doctor says that it is checking.
#[tokio::test(flavor = "multi_thread")]
async fn every_open_of_doctor_is_told_that_it_is_checking() {
    let w = Bench::new();
    assert_eq!(w.doctor(&["--project", "shop", "--vault", "v1"]).await.code, 0);
    assert_eq!(*lock(&w.drill.checking), [true]);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_argument_form_of_start_selects_the_targets_that_start_opens() {
    let w = Bench::new();
    let forms: &[(&[&str], &[&str])] = &[
        (&["--all"], &["ssh web1", "loc infra"]),
        (&["--ssh", "web1"], &["ssh web1"]),
        (&["--project", "shop", "--all"], &["ssh web1", "loc infra", "vlt v1"]),
        (
            &["--project=shop", "--ssh=web1", "--local", "infra", "-v"],
            &["ssh web1", "loc infra"],
        ),
        (
            &["--project", "shop", "--vault", "v1", "--all"],
            &["ssh web1", "loc infra", "vlt v1"],
        ),
        (
            &["--project", "shop", "--local", "infra", "--vault=v1"],
            &["loc infra", "vlt v1"],
        ),
        (
            &["--project", "shop,ops", "--all"],
            &[
                "ssh shop/web1",
                "loc shop/infra",
                "vlt shop/v1",
                "ssh ops/web1",
                "loc ops/infra",
            ],
        ),
        (
            &["--project", "default,ops", "--all", "--verbose"],
            &["ssh default/web1", "loc default/infra", "ssh ops/web1", "loc ops/infra"],
        ),
        // Without a selection doctor takes every target where start would run the picker.
        (&["--project", "shop"], &["ssh web1", "loc infra", "vlt v1"]),
    ];
    for (args, want) in forms {
        let r = w.doctor(args).await;
        assert_eq!(r.code, 0, "{args:?}: {}", r.out);
        assert_eq!(checked(&r.out), *want, "{args:?}");
    }
    // An empty kind list selects none.
    let none = w.doctor(&["--project", "shop", "--local="]).await;
    assert_eq!(none.code, 1);
    assert_eq!(
        brief(&none.out)[2..],
        ["-- targets FAIL nothing selected", "0 of 0 targets OK"]
    );
    let unknown = w.doctor(&["--project", "shop", "--ssh", "nope"]).await;
    assert_eq!(unknown.code, 1);
    assert_eq!(
        brief(&unknown.out)[2..],
        [
            "-- targets FAIL unknown ssh target \"nope\"; known ssh targets: web1",
            "0 of 0 targets OK"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn every_pre_check_of_start_fails_in_one_run_and_the_targets_it_can_reach_are_checked() {
    let w = Bench::new();
    w.running("ops");
    let before = w.read("st/p/ops/session/session.json");
    let r = w.doctor(&["--project", "shop,nope,ops", "--all"]).await;
    assert_eq!(r.code, 1);
    let pid = std::process::id();
    assert_eq!(
        brief(&r.out),
        [
            format!("-- shop inventory OK loaded {}", w.file("shop")),
            format!(
                "-- nope inventory FAIL inventory not found: {}; run: ksproxy init --project nope",
                w.file("nope")
            ),
            format!("-- ops inventory OK loaded {}", w.file("ops")),
            "-- shop session OK no session is running".to_owned(),
            "-- nope session OK no session is running".to_owned(),
            format!(
                "-- ops session FAIL a session of project ops is running (pid {pid}): start would stop here; see ksproxy status"
            ),
            "ssh shop/web1 OK connected".to_owned(),
            "loc shop/infra OK folder checks passed".to_owned(),
            "vlt shop/v1 OK read 1 secret".to_owned(),
            "3 of 3 targets OK".to_owned(),
        ]
    );
    // The running session is left as it was, and nothing of ops was opened.
    assert_eq!(w.read("st/p/ops/session/session.json"), before);
    assert_eq!(w.masters(), ["web1.shop.example"]);
    assert_eq!(w.doctor_folders(), Vec::<String>::new());
}

// test/ssh-password-start.test.js: doctor: a helper that cannot start is a FAIL line of that project, not the end of the
// run
#[tokio::test(flavor = "multi_thread")]
async fn a_helper_that_cannot_start_is_a_fail_line_of_its_project_and_the_next_is_checked() {
    let mut w = Bench::with(&[]);
    let ssh = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-no-ask.sh");
    w.world.env.insert("KSPROXY_SSH".into(), ssh.into());
    w.world.env.insert(VAULT_VAR.into(), VAULT_VALUE.into());
    w.project(
        "shop",
        json!({"ssh": [{"name": "web1", "host": "web1.shop.example", "credentials": {"password": {"from": "secret", "key": VAULT_VAR}}, "allow": ["uptime"]}]}),
    );
    let r = w.doctor(&["--project", "shop,ops"]).await;
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    let lines = brief(&r.out);
    assert_eq!(lines.len(), 8, "{}", r.out);
    assert!(
        lines[4].starts_with("-- shop sockets FAIL the ssh helper could not start: listen EADDRINUSE"),
        "{}",
        r.out
    );
    assert!(lines[4].ends_with("/s/ask-sock"), "{}", r.out);
    assert_eq!(
        lines[5..],
        [
            "ssh ops/web1 OK connected".to_owned(),
            "loc ops/infra OK folder checks passed".to_owned(),
            "2 of 3 targets OK".to_owned(),
        ]
    );
    // Nothing of the project whose helper failed was opened.
    assert_eq!(w.masters(), ["web1.ops.example"]);
    assert_eq!(w.doctor_folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_checks_the_default_and_every_project_whatever_the_environment_names() {
    let mut w = Bench::new();
    w.world.env.insert("KSPROXY_PROJECT".into(), "ops".into());
    let r = w.doctor(&["--all-projects"]).await;
    assert_eq!((r.code, r.err.as_str()), (0, ""), "{}", r.out);
    assert_eq!(
        brief(&r.out),
        [
            format!("-- default inventory OK loaded {}", w.at("cfg/inventory.json")),
            format!("-- ops inventory OK loaded {}", w.file("ops")),
            format!("-- shop inventory OK loaded {}", w.file("shop")),
            "-- default session OK no session is running".to_owned(),
            "-- ops session OK no session is running".to_owned(),
            "-- shop session OK no session is running".to_owned(),
            "ssh default/web1 OK connected".to_owned(),
            "loc default/infra OK folder checks passed".to_owned(),
            "ssh ops/web1 OK connected".to_owned(),
            "loc ops/infra OK folder checks passed".to_owned(),
            "ssh shop/web1 OK connected".to_owned(),
            "loc shop/infra OK folder checks passed".to_owned(),
            "vlt shop/v1 OK read 1 secret".to_owned(),
            "7 of 7 targets OK".to_owned(),
        ]
    );
    w.nothing_written("st/p/shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_skips_a_running_project_and_loads_nothing_of_it() {
    let w = Bench::with(&[]);
    // The inventory of a project that runs is not loaded: one that is JSON but not valid changes nothing.
    w.project("ops", json!({"ssh": [{"name": "web1"}]}));
    w.running("default");
    w.running("ops");
    let pid = std::process::id();
    let r = w.doctor(&["--all-projects", "--all"]).await;
    assert_eq!(r.code, 0, "{}", r.out);
    assert_eq!(
        brief(&r.out),
        [
            format!("-- default session SKIPPED already running (pid {pid})"),
            format!("-- ops session SKIPPED already running (pid {pid})"),
            format!("-- shop inventory OK loaded {}", w.file("shop")),
            "-- shop session OK no session is running".to_owned(),
            "ssh shop/web1 OK connected".to_owned(),
            "loc shop/infra OK folder checks passed".to_owned(),
            "2 of 2 targets OK".to_owned(),
        ]
    );
    assert_eq!(w.masters(), ["web1.shop.example"]);

    // One that is not JSON still keeps the local targets of the others from opening, as start does.
    w.put("cfg/projects/ops.json", "{ not JSON");
    let unread = w.doctor(&["--all-projects"]).await;
    assert_eq!(unread.code, 1);
    let why = format!("cannot read {} to protect the files it names", w.file("ops"));
    let lines = brief(&unread.out);
    assert_eq!(
        lines[lines.len() - 4..],
        [
            "ssh shop/web1 OK connected".to_owned(),
            format!("loc shop/infra SKIPPED {why}"),
            format!("loc shop/infra FAIL {why}"),
            "1 of 2 targets OK".to_owned(),
        ]
    );

    // A wrong inventory of a project that does not run is a failure, and the others are checked.
    w.project("ops", json!({"ssh": [{"name": "web1"}]}));
    std::fs::remove_file(w.at("st/p/ops/session/session.json")).unwrap();
    let wrong = w.doctor(&["--all-projects"]).await;
    assert_eq!(wrong.code, 1);
    let lines = brief(&wrong.out);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("-- ops inventory FAIL ") && line.contains("host")),
        "{}",
        wrong.out
    );
    assert_eq!(lines.last().unwrap(), "2 of 2 targets OK");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_with_one_project_file_still_names_the_project_in_each_line() {
    let w = Bench::with(&[]);
    std::fs::remove_file(w.at("cfg/inventory.json")).unwrap();
    std::fs::remove_file(w.file("shop")).unwrap();
    let r = w.doctor(&["--all-projects"]).await;
    assert_eq!(r.code, 0, "{}", r.out);
    assert_eq!(
        brief(&r.out),
        [
            format!("-- ops inventory OK loaded {}", w.file("ops")),
            "-- ops session OK no session is running".to_owned(),
            "ssh ops/web1 OK connected".to_owned(),
            "loc ops/infra OK folder checks passed".to_owned(),
            "2 of 2 targets OK".to_owned(),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_with_every_project_running_says_so_and_checks_nothing() {
    let w = Bench::with(&[]);
    for project in ["default", "shop", "ops"] {
        w.running(project);
    }
    let r = w.doctor(&["--all-projects"]).await;
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (0, "every project is already running: nothing to check\n", "")
    );
    assert!(w.ssh_calls().is_empty());
    assert_eq!(w.doctor_folders(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn target_names_select_one_target_each_and_an_unknown_one_opens_nothing() {
    let w = Bench::new();
    w.inventory(json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
        "local": [w.local("a"), {"name": "web2", "cwd": w.at("a"), "allow": ["cat *"]}],
    }));
    let forms: &[(&[&str], &[&str])] = &[
        (&["infra"], &["loc infra"]),
        (&["web1"], &["ssh web1"]),
        (&["web2"], &["loc web2"]),
        (&["--ssh", "web1", "infra"], &["ssh web1", "loc infra"]),
        (&["--local=infra", "web1"], &["ssh web1", "loc infra"]),
        (&["--all", "infra"], &["ssh web1", "loc infra", "loc web2"]),
        (&["--project", "shop", "v1", "web1"], &["ssh web1", "vlt v1"]),
    ];
    for (args, want) in forms {
        let r = w.doctor(args).await;
        assert_eq!(checked(&r.out), *want, "{args:?}: {}", r.out);
    }
    let opened = w.masters().len();
    let unknown = w.doctor(&["infra", "nope"]).await;
    assert_eq!(unknown.code, 1);
    assert_eq!(
        brief(&unknown.out)[2..],
        [
            "-- targets FAIL unknown target \"nope\"; known targets: web1, infra, web2",
            "0 of 0 targets OK"
        ]
    );
    assert_eq!(w.masters().len(), opened, "nothing opened for the unknown name");
    w.project("empty", json!({}));
    let empty = w.doctor(&["--project", "empty", "web1"]).await;
    assert_eq!(
        brief(&empty.out)[2..],
        [
            "-- targets FAIL unknown target \"web1\"; known targets: none",
            "0 of 0 targets OK"
        ]
    );
    let several = w.doctor(&["--project", "shop,ops", "web1"]).await;
    assert_eq!((several.code, several.out.as_str()), (2, ""));
    assert!(
        several.err.starts_with(
            "target names belong to one project; use them with a single --project\nUsage: ksproxy <command>"
        ),
        "{}",
        several.err
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_cannot_open_has_the_skipped_line_of_start_and_fail_and_the_next_are_checked() {
    let mut w = Bench::new();
    w.world
        .env
        .insert("KSPROXY_FAKE_FAIL".into(), "web1.shop.example".into());
    w.world.env.remove(VAULT_VAR);
    let mut shop = w.of("shop", &["v1"]);
    shop["local"] = json!([{"name": "infra", "cwd": w.at("proj-shop"), "allow": []}]);
    w.project("shop", shop);
    let r = w.doctor(&["--project", "shop"]).await;
    assert_eq!(r.code, 1);
    assert_eq!(
        brief(&r.out)[2..],
        [
            "ssh web1 SKIPPED ssh exited with code 255".to_owned(),
            "ssh web1 FAIL ssh exited with code 255".to_owned(),
            "loc infra WARN allowlist is empty, every command will be refused".to_owned(),
            "loc infra OK folder checks passed".to_owned(),
            format!("vlt v1 SKIPPED {VAULT_VAR} is not set"),
            format!("vlt v1 FAIL {VAULT_VAR} is not set"),
            "1 of 3 targets OK".to_owned(),
        ]
    );
    w.nothing_written("st/p/shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_of_a_kind_gives_its_line_within_its_limit_and_no_line_shows_a_secret() {
    let vaults = ["v1", "leaky", "boom", "hang", "shut", "odd", "long"];
    let w = Bench::with(&vaults);
    let list = vaults.join(",");
    let set = Set {
        check: Some(Duration::from_millis(300)),
        ..Set::default()
    };
    let r = w.doctor_set(&["--project", "shop", "--vault", &list], set).await;
    assert_eq!(r.code, 1);
    assert_eq!(
        brief(&r.out)[2..],
        [
            "vlt v1 OK read 1 secret".to_owned(),
            "vlt leaky FAIL refused [hidden] as [hidden]".to_owned(),
            "vlt boom FAIL the check failed".to_owned(),
            "vlt hang FAIL the check did not finish within 0.3 seconds".to_owned(),
            "vlt shut SKIPPED denied with [hidden]".to_owned(),
            "vlt shut FAIL denied with [hidden]".to_owned(),
            "vlt odd OK read 1 secret".to_owned(),
            format!("vlt long OK {}…", "y".repeat(199)),
            "3 of 7 targets OK".to_owned(),
        ]
    );
    assert!(!format!("{}{}", r.out, r.err).contains(VAULT_VALUE));
    let opened = ["v1", "leaky", "boom", "hang", "odd", "long"];
    assert_eq!(
        *lock(&w.drill.closed),
        opened,
        "each opened target is closed, after its check"
    );
    assert_eq!(*lock(&w.drill.checked), opened, "a check only for a target that opened");
    assert_eq!(
        *lock(&w.drill.aborted),
        ["hang"],
        "the check is given up at the time limit"
    );
    // The check ran in the temporary state folder, with the real root and config folders, and no credential in env.
    for seen in lock(&w.drill.seen).iter() {
        assert_eq!(
            seen.state.strip_prefix(&w.at("st/d-")).map(str::len),
            Some(6),
            "{}",
            seen.state
        );
        assert_eq!(seen.inside, ["owner.json", "s", "session"]);
        assert_eq!((&seen.root, &seen.config), (&w.at("st"), &w.at("cfg")));
        assert!(!seen.held);
        assert_eq!(seen.time_limit, Duration::from_millis(300));
    }
    w.nothing_written("st/p/shop");
}

// A doctor run that goes on while the test sends signals.
struct Running {
    signals: ProcessSignals,
    out: Arc<Closing>,
    done: tokio::task::JoinHandle<i32>,
}

// An output that can be closed, as a pipe to head is, or that closes on a text.
#[derive(Default)]
struct Closing {
    text: Mutex<String>,
    closed: AtomicBool,
    on: Mutex<Option<&'static str>>,
    // Sends the signal when a line with this text is written.
    signals_on: Mutex<Option<(&'static str, ProcessSignals, Signal)>>,
    // Makes this file when a line with this text is written.
    makes_on: Mutex<Option<(&'static str, String)>>,
}

impl Stream for Closing {
    fn write(&self, text: &str) -> std::io::Result<()> {
        if lock(&self.on).is_some_and(|on| text.contains(on)) {
            self.closed.store(true, Ordering::SeqCst);
        }
        if self.closed.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        lock(&self.text).push_str(text);
        if let Some((on, file)) = &*lock(&self.makes_on)
            && text.contains(on)
        {
            std::fs::write(file, "")?;
        }
        if let Some((on, signals, signal)) = &*lock(&self.signals_on)
            && text.contains(on)
        {
            signals.send(*signal);
        }
        Ok(())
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

impl Running {
    fn new(w: &Bench, args: &[&str]) -> Running {
        Running::on(w, args, Arc::default())
    }

    fn on(w: &Bench, args: &[&str], out: Arc<Closing>) -> Running {
        Running::with(w, args, out, ProcessSignals::listen().unwrap())
    }

    fn with(w: &Bench, args: &[&str], out: Arc<Closing>, signals: ProcessSignals) -> Running {
        let mut made = doctor_host(&w.drill, out.clone(), Arc::default());
        made.signals = Some(signals.clone());
        let mut words = vec!["doctor".to_owned()];
        words.extend(args.iter().map(|word| (*word).to_owned()));
        let env = w.env.clone();
        let done = tokio::spawn(async move { run_with(words, env, made).await });
        Running { signals, out, done }
    }

    fn text(&self) -> String {
        lock(&self.out.text).clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_while_a_check_runs_closes_the_target_and_opens_nothing_more() {
    let w = Bench::with(&["hang", "v2"]);
    let run = Running::new(&w, &["--project", "shop,ops", "--all"]);
    until("the check to hang", || !lock(&w.drill.hanging).is_empty()).await;
    assert_eq!(
        w.doctor_folders().len(),
        1,
        "the temporary folder is there while the target is open"
    );
    run.signals.send(Signal::Interrupt);
    run.signals.send(Signal::Terminate);
    until("the run to end", || run.done.is_finished()).await;
    assert_eq!(
        brief(&run.text())[4..],
        [
            "ssh shop/web1 OK connected",
            "loc shop/infra OK folder checks passed",
            "-- doctor FAIL stopped: Ctrl-C",
            "2 of 4 targets OK",
        ],
        "the first reason is kept, and ops is not reached"
    );
    assert_eq!(run.done.await.unwrap(), 1);
    assert_eq!(w.masters(), ["web1.shop.example"]);
    assert_eq!(*lock(&w.drill.closed), ["hang"]);
    assert_eq!(*lock(&w.drill.aborted), ["hang"]);
    assert_eq!(
        lock(&w.drill.seen)[0].time_limit,
        Duration::from_secs(30),
        "a check has 30 seconds"
    );
    assert_eq!(*lock(&w.drill.opened), ["hang"], "v2 is not opened");
    w.nothing_written("st/p/shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_while_a_target_opens_closes_it_once_open_ends_and_runs_no_check() {
    let w = Bench::with(&["slow", "v2"]);
    let (release, held) = watch::channel(false);
    *lock(&w.drill.gate) = Some(("slow".to_owned(), held));
    let run = Running::new(&w, &["--project", "shop", "--vault", "slow,v2"]);
    until("the open to wait", || !lock(&w.drill.waiting).is_empty()).await;
    run.signals.send(Signal::Interrupt);
    tokio::time::sleep(Duration::from_millis(50)).await;
    release.send_replace(true);
    until("the run to end", || run.done.is_finished()).await;
    assert_eq!(
        brief(&run.text())[2..],
        ["-- doctor FAIL stopped: Ctrl-C", "0 of 2 targets OK"]
    );
    assert_eq!(run.done.await.unwrap(), 1);
    assert_eq!(*lock(&w.drill.closed), ["slow"]);
    assert!(lock(&w.drill.checked).is_empty());
    w.nothing_written("st/p/shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_and_a_closed_output_stop_the_run() {
    let w = Bench::with(&["hang", "noted"]);
    // The signal comes with the first line: it is heard before any target.
    let signals = ProcessSignals::listen().unwrap();
    let out = Arc::new(Closing::default());
    *lock(&out.signals_on) = Some((" inventory ", signals.clone(), Signal::Terminate));
    let early = Running::with(&w, &["--project", "shop"], out, signals);
    until("the run to end", || early.done.is_finished()).await;
    assert_eq!(
        brief(&early.text())[2..],
        ["-- doctor FAIL stopped: terminated", "0 of 0 targets OK"]
    );
    assert_eq!(early.done.await.unwrap(), 1);
    assert!(w.masters().is_empty(), "nothing opened");

    lock(&w.drill.hanging).clear();
    lock(&w.drill.closed).clear();
    let run = Running::new(&w, &["--project", "shop", "--vault", "hang"]);
    until("the check to hang", || !lock(&w.drill.hanging).is_empty()).await;
    run.signals.send(Signal::HangUp);
    until("the run to end", || run.done.is_finished()).await;
    let lines = brief(&run.text());
    assert_eq!(lines[lines.len() - 2], "-- doctor FAIL stopped: terminal closed");
    assert_eq!(run.done.await.unwrap(), 1);
    assert_eq!(*lock(&w.drill.closed), ["hang"]);

    // A closed output stops the run; nothing more is written: here on the note of an opened target, which is then
    // closed unchecked.
    lock(&w.drill.closed).clear();
    lock(&w.drill.checked).clear();
    let out = Arc::new(Closing::default());
    *lock(&out.on) = Some("a note from open");
    let noted = Running::on(&w, &["--project", "shop", "--vault", "noted"], out);
    until("the run to end", || noted.done.is_finished()).await;
    assert!(!noted.text().contains("stopped"), "{}", noted.text());
    assert_eq!(noted.done.await.unwrap(), 1);
    assert_eq!(*lock(&w.drill.closed), ["noted"]);
    assert!(lock(&w.drill.checked).is_empty());
    w.nothing_written("st/p/shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_path_of_start_over_its_limit_is_reported_and_one_of_the_temporary_folder_stops_the_project() {
    let mut w = Bench::with(&[]);
    let project = "abcdefghijklmnopqrstuvwx";
    w.project(
        project,
        json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]}),
    );
    // The ssh socket of start, root/p/NAME/s/ssh-web1, is over 83 bytes; the temporary one, root/d-XXXXXX/s/ssh-web1,
    // is not.
    let root = |w: &Bench, length: usize| format!("{}/{}", w.base, "x".repeat(length - w.base.len() - 1));
    let short = root(&w, 52);
    w.world.env.insert("KSPROXY_STATE_DIR".into(), short.clone());
    let real = format!("{short}/p/{project}/s/ssh-web1");
    let r = w.doctor(&["--project", project]).await;
    assert_eq!(r.code, 1);
    assert_eq!(
        brief(&r.out)[2..],
        [
            format!(
                "-- sockets FAIL socket path too long ({} bytes, limit 83): {real}; set KSPROXY_STATE_DIR to a shorter directory or use a shorter project name",
                real.len()
            ),
            "ssh web1 OK connected".to_owned(),
            "1 of 1 targets OK".to_owned(),
        ]
    );
    // With a longer root the temporary path is over the limit too: nothing of that project opens.
    let long = root(&w, 70);
    w.world.env.insert("KSPROXY_STATE_DIR".into(), long.clone());
    let longer = w.doctor(&["--project", project]).await;
    assert_eq!(longer.code, 1);
    let lines = brief(&longer.out)[2..].to_vec();
    assert_eq!(lines.len(), 3, "{}", longer.out);
    assert!(
        lines[0].starts_with("-- sockets FAIL socket path too long ("),
        "{}",
        lines[0]
    );
    assert!(
        lines[0].contains("/p/abcdefghijklmnopqrstuvwx/s/ssh-web1; "),
        "{}",
        lines[0]
    );
    assert!(lines[1].contains(&format!("{long}/d-")), "{}", lines[1]);
    assert_eq!(lines[2], "0 of 1 targets OK");
    assert_eq!(w.masters().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_errors_are_those_of_start_with_the_name_of_doctor() {
    let w = Bench::new();
    let cases: &[(&[&str], &str)] = &[
        (&["--bogus"], "unknown option for doctor: --bogus"),
        (
            &["--project", "shop,ops", "--ssh", "web1"],
            "--ssh names targets of one project; use it with a single --project",
        ),
        (&["--project", "shop,shop"], "--project names shop twice"),
        (&["--ssh"], "--ssh needs a comma-separated list of names"),
    ];
    for (args, message) in cases {
        let r = w.doctor(args).await;
        assert_eq!((r.code, r.out.as_str()), (2, ""), "{args:?}");
        assert!(
            r.err.starts_with(&format!("{message}\nUsage: ksproxy <command>")),
            "{}",
            r.err
        );
    }
    for args in [
        &["--extra-ca-file"][..],
        &["--extra-ca-file="],
        &["--extra-ca-file", "certs/ca.pem"],
        &["--extra-ca-file=ca.pem"],
    ] {
        let r = w.doctor(args).await;
        assert_eq!((r.code, r.out.as_str()), (2, ""), "{args:?}");
        assert!(r.err.contains("--extra-ca-file"), "{}", r.err);
    }
    let help = w.run(&["--help"]).await;
    assert!(help.out.contains("\n  doctor ... [NAME...]"), "{}", help.out);
    w.nothing_written("st");
}

// A line as the columns promise it: the kind 4 wide, the name WIDTH wide, the status 8 wide and the duration 6 wide,
// two spaces apart, no space at the end of the line.
fn row(kind: &str, name: &str, status: &str, detail: &str, width: usize) -> String {
    format!("{kind:<4}  {name:<width$}  {status:<8}  {:6}  {detail}", "")
        .trim_end_matches(' ')
        .to_owned()
}

// Each line without its time, the first ten characters; the last line has no time.
fn columns(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| if parts(line).is_some() { &line[10..] } else { line })
        .map(str::to_owned)
        .collect()
}

fn terminal() -> Set {
    Set {
        tty: true,
        columns: Some(240),
        ..Set::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn with_several_projects_every_line_has_the_columns_of_the_log_as_wide_as_the_longest_name() {
    let w = Bench::new();
    let mut shop = w.of("shop", &["v1"]);
    shop["ssh"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "warehouse-eu", "host": "warehouse-eu.shop.example", "allow": ["uptime"]}));
    w.project("shop", shop);
    let r = w.doctor_set(&["--project", "shop,ops", "--all"], terminal()).await;
    assert_eq!((r.code, r.err.as_str()), (0, ""), "{}", r.out);
    assert!(!r.out.contains("[shop]") && !r.out.contains("[ops]"), "{}", r.out);
    let width = "shop/warehouse-eu".len();
    let lines = columns(&r.out);
    let (shop, ops) = (w.file("shop"), w.file("ops"));
    let none = "no session is running";
    assert_eq!(
        lines,
        [
            row("--", "shop inventory", "OK", &format!("loaded {shop}"), width),
            row("--", "ops inventory", "OK", &format!("loaded {ops}"), width),
            row("--", "shop session", "OK", none, width),
            row("--", "ops session", "OK", none, width),
            row("ssh", "shop/web1", "OK", "connected", width),
            row("ssh", "shop/warehouse-eu", "OK", "connected", width),
            row("loc", "shop/infra", "OK", "folder checks passed", width),
            row("vlt", "shop/v1", "OK", "read 1 secret", width),
            row("ssh", "ops/web1", "OK", "connected", width),
            row("loc", "ops/infra", "OK", "folder checks passed", width),
            "6 of 6 targets OK".to_owned(),
        ]
    );
    assert_eq!(
        lines[0],
        format!("--    shop inventory     OK                loaded {shop}")
    );
    assert_eq!(lines[7], "vlt   shop/v1            OK                read 1 secret");
}

#[tokio::test(flavor = "multi_thread")]
async fn names_have_no_upper_width() {
    let w = Bench::with(&[]);
    let (first, second) = ("warehouse-eu-w1", "warehouse-eu-w2");
    let target = format!("long-target-{}", "x".repeat(16));
    for project in [first, second] {
        let mut inventory = w.of(project, &[]);
        inventory["ssh"] = json!([{"name": target, "host": format!("{target}.example"), "allow": ["uptime"]}]);
        w.project(project, inventory);
    }
    let r = w
        .doctor_set(&["--project", &format!("{first},{second}"), "--all"], terminal())
        .await;
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    let width = format!("{first}/{target}").len();
    assert!(width > 40, "longer than the width that start gives its names");
    let none = "no session is running";
    assert_eq!(
        columns(&r.out),
        [
            row(
                "--",
                &format!("{first} inventory"),
                "OK",
                &format!("loaded {}", w.file(first)),
                width
            ),
            row(
                "--",
                &format!("{second} inventory"),
                "OK",
                &format!("loaded {}", w.file(second)),
                width
            ),
            row("--", &format!("{first} session"), "OK", none, width),
            row("--", &format!("{second} session"), "OK", none, width),
            row("ssh", &format!("{first}/{target}"), "OK", "connected", width),
            row("loc", &format!("{first}/infra"), "OK", "folder checks passed", width),
            row("ssh", &format!("{second}/{target}"), "OK", "connected", width),
            row("loc", &format!("{second}/infra"), "OK", "folder checks passed", width),
            "4 of 4 targets OK".to_owned(),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_runs_is_skipped_first_and_its_name_counts_for_the_width() {
    let w = Bench::with(&[]);
    let long = "warehouse-eu";
    w.project(long, w.of(long, &[]));
    w.running(long);
    let r = w.doctor(&["--all-projects", "--all"]).await;
    assert_eq!(r.code, 0, "{}", r.out);
    let width = format!("{long} session").len();
    let file = |p: &str| {
        if p == "default" {
            w.at("cfg/inventory.json")
        } else {
            w.file(p)
        }
    };
    let pid = std::process::id();
    let projects = ["default", "ops", "shop"];
    let mut want = vec![row(
        "--",
        &format!("{long} session"),
        "SKIPPED",
        &format!("already running (pid {pid})"),
        width,
    )];
    for p in projects {
        want.push(row(
            "--",
            &format!("{p} inventory"),
            "OK",
            &format!("loaded {}", file(p)),
            width,
        ));
    }
    for p in projects {
        want.push(row("--", &format!("{p} session"), "OK", "no session is running", width));
    }
    for p in projects {
        want.push(row("ssh", &format!("{p}/web1"), "OK", "connected", width));
        want.push(row("loc", &format!("{p}/infra"), "OK", "folder checks passed", width));
    }
    want.push("6 of 6 targets OK".to_owned());
    assert_eq!(columns(&r.out), want);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_targets_of_a_project_that_runs_do_not_widen_the_columns() {
    let w = Bench::with(&[]);
    let long = "warehouse-eu";
    let name = format!("long-target-{}", "x".repeat(16));
    let mut inventory = w.of(long, &[]);
    inventory["ssh"] = json!([{"name": name, "host": "long.example", "allow": ["uptime"]}]);
    w.project(long, inventory);
    w.running(long);
    let r = w.doctor(&["--project", &format!("shop,{long}"), "--all"]).await;
    assert_eq!(r.code, 1, "{}", r.out);
    let width = format!("{long} inventory").len();
    assert!(format!("{long}/{name}").len() > width);
    assert_eq!(
        columns(&r.out)[..2],
        [
            row(
                "--",
                "shop inventory",
                "OK",
                &format!("loaded {}", w.file("shop")),
                width
            ),
            row(
                "--",
                &format!("{long} inventory"),
                "OK",
                &format!("loaded {}", w.file(long)),
                width
            ),
        ]
    );
    assert!(
        columns(&r.out).contains(&row("ssh", "shop/web1", "OK", "connected", width)),
        "{}",
        r.out
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_line_has_its_own_name_with_an_empty_project_a_wrong_one_and_a_target_named_inventory() {
    let w = Bench::with(&[]);
    w.project("bare", json!({"ssh": []}));
    w.project("broken", json!({"ssh": [{"name": "web1"}]}));
    w.project(
        "tight",
        json!({"ssh": [{"name": "inventory", "host": "inventory.tight.example", "allow": ["uptime"]}]}),
    );
    let r = w.doctor(&["--project", "bare,broken,tight", "--all"]).await;
    assert_eq!(r.code, 1, "{}", r.out);
    let width = "broken inventory".len();
    let mut lines = columns(&r.out);
    let wrong = lines.remove(1);
    let none = "no session is running";
    assert_eq!(
        lines,
        [
            row(
                "--",
                "bare inventory",
                "OK",
                &format!("loaded {}", w.file("bare")),
                width
            ),
            row(
                "--",
                "tight inventory",
                "OK",
                &format!("loaded {}", w.file("tight")),
                width
            ),
            row("--", "bare session", "OK", none, width),
            row("--", "broken session", "OK", none, width),
            row("--", "tight session", "OK", none, width),
            row("--", "bare targets", "FAIL", "nothing selected", width),
            row("ssh", "tight/inventory", "OK", "connected", width),
            "1 of 1 targets OK".to_owned(),
        ]
    );
    assert!(
        wrong.starts_with("--    broken inventory  FAIL              ") && wrong.contains("host"),
        "{wrong}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn with_one_project_the_width_comes_from_its_targets_and_nothing_is_in_front_of_them() {
    let w = Bench::with(&[]);
    let target = "warehouse-eu-primary";
    w.project(
        "solo",
        json!({"ssh": [
            {"name": target, "host": "solo.example", "allow": ["uptime"]},
            {"name": "web1", "host": "web1.solo.example", "allow": ["uptime"]},
        ]}),
    );
    let r = w.doctor(&["--project", "solo", "--all"]).await;
    assert_eq!(r.code, 0, "{}", r.out);
    assert_eq!(
        columns(&r.out),
        [
            row(
                "--",
                "inventory",
                "OK",
                &format!("loaded {}", w.file("solo")),
                target.len()
            ),
            row("--", "session", "OK", "no session is running", target.len()),
            row("ssh", target, "OK", "connected", target.len()),
            row("ssh", "web1", "OK", "connected", target.len()),
            "2 of 2 targets OK".to_owned(),
        ]
    );
    let short = w.doctor(&["--project", "ops", "--all"]).await;
    assert_eq!(
        columns(&short.out)[0],
        format!("--    inventory   OK                loaded {}", w.file("ops"))
    );
    assert_eq!(columns(&short.out)[2], "ssh   web1        OK                connected");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_line_is_cut_to_the_terminal_and_the_status_has_its_colour() {
    let mut w = Bench::with(&[]);
    w.world.env.remove("NO_COLOR");
    w.world.env.insert("TERM".into(), "xterm".into());
    w.project("broken", json!({"ssh": [{"name": "web1"}]}));
    let set = Set {
        columns: Some(20),
        ..terminal()
    };
    let r = w.doctor_set(&["--project", "shop,ops,broken", "--all"], set).await;
    assert_eq!(r.code, 1, "{}", r.out);
    assert!(!r.out.contains('…'), "{}", r.out);
    let loaded = format!(
        "--    shop inventory    \u{1b}[32mOK\u{1b}[0m                loaded {}",
        w.file("shop")
    );
    assert!(
        r.out.lines().any(|line| line.get(10..) == Some(loaded.as_str())),
        "{}",
        r.out
    );
    let failed = "--    broken inventory  \u{1b}[31mFAIL\u{1b}[0m              ";
    assert!(
        r.out
            .lines()
            .any(|line| line.get(10..).is_some_and(|rest| rest.starts_with(failed))),
        "{}",
        r.out
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_secrets_of_a_project_are_hidden_in_each_of_its_lines_with_several_projects() {
    let w = Bench::with(&["leaky"]);
    let r = w.doctor(&["--project", "shop,ops", "--all"]).await;
    assert_eq!(r.code, 1, "{}", r.out);
    assert!(!r.out.contains(VAULT_VALUE), "{}", r.out);
    let width = "shop inventory".len();
    assert!(
        columns(&r.out).contains(&row("vlt", "shop/leaky", "FAIL", "refused [hidden] as [hidden]", width)),
        "{}",
        r.out
    );
    assert_eq!(columns(&r.out).last().unwrap(), "4 of 5 targets OK");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_forward_with_a_new_server_is_tried_and_with_names_it_is_not() {
    let mut w = Bench::with(&[]);
    w.world
        .env
        .insert("KSPROXY_KUBECTL".into(), "/nonexistent/kubectl".into());
    w.put("kube.yaml", "apiVersion: v1\n");
    w.project(
        "fwd",
        json!({
            "targets": {"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]},
            "portforwards": {
                "ssh": [
                    {"name": "db", "host": "bastion1", "to": "db1.example.com:5432", "localPort": free_port()},
                    {"name": "far", "host": "bastion2.example.com", "to": "db1.example.com:5432", "localPort": free_port()},
                    {"name": "through", "target": "web1", "to": "db1.example.com:5432", "localPort": free_port()},
                ],
                "kubernetes": [{"name": "svc", "kubeconfig": w.at("kube.yaml"), "to": "db.shop.svc:5432", "localPort": free_port()}],
            },
        }),
    );
    w.world
        .env
        .insert("KSPROXY_FAKE_FAIL".into(), "bastion2.example.com".into());
    // What ssh says names the server: the line of doctor does not.
    let said = "ssh: connect to host bastion2.example.com port 22: Connection refused\\n";
    w.world.env.insert("KSPROXY_FAKE_SAY".into(), said.into());
    let r = w.doctor(&["--project", "fwd"]).await;
    let lines = brief(&r.out);
    let far = lines
        .iter()
        .find(|line| line.starts_with("fwd far FAIL "))
        .cloned()
        .unwrap_or_default();
    assert!(!far.contains("bastion2"), "{far}");
    assert_eq!(r.code, 1, "{}", r.out);
    assert_eq!(
        lines[2..lines.len() - 1],
        [
            "-- inventory WARN portforward \"svc\": kubeconfig is old; write \"credentials\": { \"kubeconfig\": { \"from\": \"file\", \"key\": \"...\" } }",
            "ssh web1 OK connected",
            "fwd db OK connected",
            far.as_str(),
            "fwd svc FAIL the forwards of svc: the kubectl proxy of the forwards did not start, and said nothing",
        ]
    );
    assert_eq!(lines.last().unwrap(), "1 of 1 targets OK; 1 of 3 port forwards OK");
    for named in [
        &["--project", "fwd", "web1"][..],
        &["--project", "fwd", "--ssh", "web1"],
    ] {
        let r = w.doctor(named).await;
        assert_eq!(brief(&r.out).last().unwrap(), "1 of 1 targets OK", "{}", r.out);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_target_that_holds_a_key_file_of_an_ssh_target_fails() {
    let w = Bench::with(&[]);
    w.put("repo/keys/shop_key", "a made-up key\n");
    w.project(
        "shop",
        json!({
            "ssh": [{"name": "web1", "host": "deploy@192.0.2.10", "identityFile": w.at("repo/keys/shop_key"), "allow": ["uptime"]}],
            "local": [{"name": "infra", "cwd": w.at("repo"), "allow": ["cat *"]}],
        }),
    );
    let r = w.doctor(&["--project", "shop"]).await;
    assert_eq!(r.code, 1, "{}", r.out);
    let lines = brief(&r.out);
    assert_eq!(
        lines[lines.len() - 3..],
        [
            format!("loc infra SKIPPED {HOLDS}"),
            format!("loc infra FAIL {HOLDS}"),
            "1 of 2 targets OK".to_owned(),
        ]
    );
}

// The made-up CA certificates of tests/cli/certs: until 2049-12-31, and old.pem until 2025-12-01.
fn certificate(w: &World, name: &str) -> String {
    let at = format!("certs/{name}.pem");
    let from = format!("{}/tests/cli/certs/{name}.pem", env!("CARGO_MANIFEST_DIR"));
    w.put(&at, std::fs::read_to_string(from).unwrap());
    w.at(&at)
}

// A process trusts extra CAs once: a test that sets some runs in a process of its own, as each file of the JavaScript
// does. True in the first process, which has then run the test.
fn alone(name: &str) -> bool {
    alone_with(name, &[])
}

// As `alone`, with these variables in the process of the test.
fn alone_with(name: &str, more: &[(&str, &str)]) -> bool {
    const MARK: &str = "KSP_ALONE";
    if std::env::var(MARK).is_ok_and(|marked| marked == name) {
        return false;
    }
    let mut env = Env::from_process();
    env.insert(MARK.into(), name.into());
    env.extend(more.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())));
    let program = std::env::current_exe().unwrap();
    let mut command = ksp_base::exec::command(program.to_str().unwrap(), &env);
    command
        .args(["--exact", &format!("doctor::{name}"), "--nocapture"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Under the lock of every spawn: forked beside one, it would hold its pipes until it runs.
    let child = ksp_base::started::spawn_alone(|| command.spawn()).unwrap();
    let ran = child.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && out.contains("1 passed"),
        "{out}{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    true
}

fn trust_text(name: &str, written: &str) -> String {
    format!("extra CA: {name}, until 2049-12-31 (from {written})")
}

// The default inventory and the projects shop and ops, each with a local folder only.
fn local_only() -> Bench {
    let w = Bench::with(&[]);
    w.inventory(json!({"local": [w.local("proj-default")]}));
    for who in ["shop", "ops"] {
        w.project(who, json!({"local": [w.local(&format!("proj-{who}"))]}));
    }
    w
}

#[tokio::test(flavor = "multi_thread")]
async fn the_extra_cas_of_every_project_and_of_the_flag_are_said_in_one_line() {
    if alone("the_extra_cas_of_every_project_and_of_the_flag_are_said_in_one_line") {
        return;
    }
    let w = local_only();
    let [shared, shop, flag] = ["shared", "shop", "flag"].map(|name| certificate(&w, name));
    for (who, cas) in [("shop", vec![&shared, &shop]), ("ops", vec![&shared])] {
        w.project(
            who,
            json!({"local": [w.local(&format!("proj-{who}"))], "extraCaFiles": cas}),
        );
    }
    let r = w
        .doctor(&["--project", "shop,ops", &format!("--extra-ca-file={flag}")])
        .await;
    assert_eq!((r.code, r.err.as_str()), (0, ""), "{}", r.out);
    let said = [
        trust_text("shared CA", &shared),
        trust_text("shop CA", &shop),
        trust_text("flag CA", &flag),
    ]
    .join("; ");
    assert_eq!(
        brief(&r.out)[4..],
        [
            format!("-- extra CAs OK {said}"),
            "loc shop/infra OK folder checks passed".to_owned(),
            "loc ops/infra OK folder checks passed".to_owned(),
            "2 of 2 targets OK".to_owned(),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_extra_ca_file_fails_its_line_and_no_target_is_checked() {
    let w = local_only();
    let missing = w.at("missing.pem");
    let r = w.doctor(&["--extra-ca-file", &missing]).await;
    assert_eq!(r.code, 1);
    assert_eq!(
        brief(&r.out)[2..],
        [
            format!("-- extra CAs FAIL extra CA file {missing}: cannot be read"),
            "0 of 0 targets OK".to_owned(),
        ]
    );
    assert_eq!(w.doctor_folders(), Vec::<String>::new());
    w.put("empty.pem", "not a certificate\n");
    let empty = w.at("empty.pem");
    w.project(
        "shop",
        json!({"local": [w.local("proj-shop")], "extraCaFiles": [empty]}),
    );
    let second = w.doctor(&["--project", "shop"]).await;
    assert_eq!(second.code, 1);
    let line = format!("-- extra CAs FAIL extra CA file {empty}: holds no certificate");
    assert!(brief(&second.out).contains(&line), "{}", second.out);
    assert!(!second.out.contains("folder checks"), "{}", second.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_extra_ca_fails_its_line_and_every_target_is_still_checked() {
    if alone("an_expired_extra_ca_fails_its_line_and_every_target_is_still_checked") {
        return;
    }
    let w = local_only();
    let old = certificate(&w, "old");
    let (soon, soon_text) = soon_certificate(&w);
    let r = w.doctor(&["--extra-ca-file", &old, "--extra-ca-file", &soon]).await;
    assert_eq!(r.code, 1, "{}", r.out);
    let lines = brief(&r.out);
    assert_eq!(
        lines[2..],
        [
            format!(
                "-- extra CAs FAIL extra CA: Old Root CA, until 2025-12-01 (from {old}), expired; {}",
                soon_text(&r.out)
            ),
            "loc infra OK folder checks passed".to_owned(),
            "1 of 1 targets OK".to_owned(),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ca_that_only_expires_within_30_days_is_ok_with_its_warning() {
    if alone("a_ca_that_only_expires_within_30_days_is_ok_with_its_warning") {
        return;
    }
    let w = local_only();
    let (soon, soon_text) = soon_certificate(&w);
    let r = w.doctor(&["--extra-ca-file", &soon]).await;
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(
        brief(&r.out)[2..],
        [
            format!("-- extra CAs OK {}", soon_text(&r.out)),
            "loc infra OK folder checks passed".to_owned(),
            "1 of 1 targets OK".to_owned(),
        ]
    );
}

// A made-up CA that ends 10 days from now, made by openssl as there is no clock of doctor to set, and its text in the
// line of the extra CAs. The day is that of before or after openssl ran, whichever the line has.
fn soon_certificate(w: &World) -> (String, impl Fn(&str) -> String + use<>) {
    const DAYS: i64 = 10;
    w.put("certs/soon.pem", "");
    let file = w.at("certs/soon.pem");
    let day = || {
        let at = ksp_base::time::iso_string(ksp_base::time::now_ms() + DAYS * 24 * 60 * 60 * 1000);
        at[..10].to_owned()
    };
    let before = day();
    let mut command = ksp_base::exec::command("openssl", &Env::from_process());
    command
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
        ])
        .args(["-keyout", "/dev/null", "-out", &file, "-subj", "/CN=Soon Root CA"])
        .args(["-days", &DAYS.to_string()])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = ksp_base::started::spawn_alone(|| command.spawn()).unwrap();
    let ran = child.wait_with_output().unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    let after = day();
    let written = file.clone();
    let text = move |out: &str| {
        let day = if out.contains(&format!("until {after} (from {written})")) {
            &after
        } else {
            &before
        };
        format!("extra CA: Soon Root CA, until {day} (from {written}), expires within 30 days")
    };
    (file, text)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_the_flag_is_protected_from_local_targets_and_without_files_there_is_no_line() {
    if alone("a_file_of_the_flag_is_protected_from_local_targets_and_without_files_there_is_no_line") {
        return;
    }
    let w = local_only();
    let flag = certificate(&w, "flag");
    let inside = w.at("proj-default/flag-root.pem");
    std::fs::copy(&flag, &inside).unwrap();
    let r = w.doctor(&[&format!("--extra-ca-file={inside}")]).await;
    assert_eq!(r.code, 1);
    assert_eq!(
        brief(&r.out)[2..],
        [
            format!("-- extra CAs OK {}", trust_text("flag CA", &inside)),
            format!("loc infra SKIPPED {HOLDS}"),
            format!("loc infra FAIL {HOLDS}"),
            "0 of 1 targets OK".to_owned(),
        ]
    );
    let without = w.doctor(&[]).await;
    assert_eq!(without.code, 0, "{}", without.out);
    assert!(!without.out.contains("extra CA"), "{}", without.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kind_without_a_doctor_check_is_ok_once_its_target_opens() {
    let w = Bench::with(&[]);
    w.project("shop", json!({"echo": [{"name": "say", "allow": ["say *"]}]}));
    let r = w.doctor(&["--project", "shop", "say"]).await;
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(brief(&r.out).contains(&"echo say OK opened".to_owned()), "{}", r.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_that_others_can_write_is_one_fail_line_and_no_target_is_opened() {
    let w = Bench::with(&[]);
    w.chmod("cfg/projects/shop.json", 0o606);
    let r = w.doctor(&["--project", "shop"]).await;
    assert_eq!((r.code, r.err.as_str()), (1, ""), "{}", r.out);
    let file = w.file("shop");
    assert_eq!(
        brief(&r.out),
        [format!(
            "-- inventory FAIL the inventory can be changed by other users, so it is not used: {file}: writable by others; fix: chmod o-w {file}"
        )]
    );
    assert!(!w.exists("st"));
    // Files that only the owner can change give no line about it, with one project or two.
    w.chmod("cfg/projects/shop.json", 0o600);
    let fine = w.doctor(&["--project", "default,shop", "--all"]).await;
    assert!(!fine.out.contains("can change"), "{}", fine.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_hosts_file_that_others_can_write_is_refused_before_anything_opens() {
    let w = Bench::with(&[]);
    w.put("known_hosts", "");
    w.chmod("known_hosts", 0o606);
    let known = w.at("known_hosts");
    w.inventory(json!({"ssh": [{
        "name": "web1", "host": "web1.example.com", "allow": ["uptime"],
        "options": [format!("UserKnownHostsFile={known}")],
    }]}));
    let r = w.doctor(&[]).await;
    assert_eq!(r.code, 1, "{}", r.out);
    let lines = brief(&r.out);
    assert!(
        lines.last().unwrap().starts_with(&format!(
            "-- inventory FAIL a file that the inventory names can be changed by other users, so it is not used: {known}: writable by others"
        )),
        "{}",
        r.out
    );
    assert!(w.ssh_calls().is_empty());
    assert!(!w.exists("st"));
    w.chmod("known_hosts", 0o600);
    let fine = w.doctor(&[]).await;
    assert_eq!(fine.code, 0, "{}", fine.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_two_kinds_use_is_the_inventory_line() {
    let w = Bench::with(&[]);
    w.inventory(json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
        "local": [{"name": "web1", "cwd": "/srv/web1", "allow": ["git status"]}],
    }));
    let r = w.doctor(&["web1"]).await;
    assert_ne!(r.code, 0);
    let text = "local \"web1\": name: duplicate name: \"ssh\" already has a target of this name";
    assert!(format!("{}{}", r.out, r.err).contains(text), "{}{}", r.out, r.err);
}

#[tokio::test(flavor = "multi_thread")]
async fn check_refuses_a_local_folder_that_holds_the_key_of_a_target() {
    let w = Bench::with(&[]);
    w.put("repo/keys/shop_key", "a made-up key\n");
    w.project(
        "shop",
        json!({
            "ssh": [{"name": "web1", "host": "deploy@192.0.2.10", "identityFile": w.at("repo/keys/shop_key"), "allow": ["uptime"]}],
            "local": [{"name": "infra", "cwd": w.at("repo"), "allow": ["cat *"]}],
        }),
    );
    let r = w
        .run(&["check", "--project", "shop", "local", "infra", "cat", "a.txt"])
        .await;
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    assert!(format!("{}{}", r.out, r.err).contains(HOLDS), "{}{}", r.out, r.err);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_behind_a_first_server_opens_through_it_and_its_failure_is_said_so() {
    let mut w = Bench::with(&[]);
    w.world.env.insert(
        "KSPROXY_FAKE_SAY".into(),
        "a line of the ssh of a first server\\n".into(),
    );
    w.world.env.insert("KSPROXY_FAKE_STREAM".into(), "exit 1".into());
    w.project(
        "shop",
        json!({
            "secrets": {"FROM_COMMAND": {"command": ["printf", "Qcommand-S3CR3T-value"]}},
            "targets": {"http": [{"name": "api", "baseUrl": "http://api.example.com/", "allow": ["GET /x"],
                "auth": {"bearerEnv": "FROM_COMMAND"},
                "tunnel": {"host": "deploy@bastion1.example.com"}}]},
        }),
    );
    let through = w.doctor(&["--project", "shop"]).await;
    assert!(!through.out.contains("Qcommand"), "{}", through.out);
    assert!(
        brief(&through.out).iter().any(|line| line.starts_with("http api ")),
        "{}",
        through.out
    );
    assert_eq!(w.masters(), ["deploy@bastion1.example.com"]);
    let closed = w
        .ssh_calls()
        .into_iter()
        .filter(|words| words.iter().any(|word| word == "exit"));
    assert!(
        closed.count() >= 1,
        "the shared connection of the first server is closed"
    );
    w.world
        .env
        .insert("KSPROXY_FAKE_FAIL".into(), "deploy@bastion1.example.com".into());
    let failed = w.doctor(&["--project", "shop"]).await;
    assert_eq!(failed.code, 1);
    assert!(
        brief(&failed.out)
            .iter()
            .any(|line| line.starts_with("http api FAIL its first server failed: ")),
        "{}",
        failed.out
    );
    w.nothing_written("st/p/shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_an_earlier_run_left_is_said_and_cleaned() {
    let w = Bench::with(&[]);
    // Private files of a start that did not end.
    w.put("st/session/private/key", "a made-up key");
    // The folder of a doctor that is gone.
    w.put(
        "st/d-gone01/owner.json",
        "{\"pid\": 1073741824, \"processStartedAt\": null}",
    );
    w.put("st/d-gone01/s/ssh-web1", "");
    let r = w.doctor(&[]).await;
    assert_eq!(r.code, 0, "{}", r.out);
    assert!(
        brief(&r.out)
            .iter()
            .any(|line| line.starts_with("-- session WARN private files of an earlier ksproxy start")),
        "{}",
        r.out
    );
    assert!(!w.exists("st/d-gone01"), "{}", r.out);
}

// test/started.test.js, "doctor says what it ended of an earlier run, and warns of a helper".
#[tokio::test(flavor = "multi_thread")]
async fn doctor_says_what_it_ended_of_an_earlier_run_and_warns_of_a_helper() {
    use std::io::Read as _;
    use std::os::unix::process::CommandExt as _;

    let w = Bench::with(&[]);
    // A program that leads a group of its own: `script` of sh, with its standard output here.
    let leading = |script: &str| {
        let env: Env = [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into_iter().collect();
        let mut command = ksp_base::exec::command("/bin/sh", &env);
        command
            .args(["-c", script])
            .process_group(0)
            .stdout(std::process::Stdio::piped());
        ksp_base::started::spawn_alone(|| command.spawn()).expect("a program")
    };
    let mut stays = leading("exec sleep 300");
    // A group whose leader is gone, with a helper left in it.
    let mut leader = leading("sleep 300 >/dev/null 2>&1 & echo $!");
    let mut out = String::new();
    let piped = leader.stdout.as_mut().expect("piped");
    piped.read_to_string(&mut out).expect("the pid");
    leader.wait().expect("it ends");
    let helper: i32 = out.trim_ascii().parse().expect("a pid");
    let pid = stays.id().cast_signed();
    let program = |pid: i32, started: Option<i64>, name: &str| json!({"pid": pid, "startedAt": started, "program": name, "group": true});
    let list = json!({"version": 1, "mark": ksp_base::session::machine_mark(), "pid": 1_073_741_824,
    "processStartedAt": null, "programs": [
        program(pid, ksp_base::session::process_start_time(pid), "sleep"),
        program(leader.id().cast_signed(), Some(0), "sh"),
    ]});
    w.put("st/started/1073741824-0a1b2c3d.json", js::stringify(&list));
    let r = w.doctor(&[]).await;
    ksp_base::session::signal_group(leader.id().cast_signed(), libc::SIGKILL).ok();
    stays.kill().ok();
    stays.wait().ok();
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    let lines = brief(&r.out);
    for want in [
        format!("-- leftovers OK ended 1 program that an earlier run left: sleep (pid {pid})"),
        format!("-- leftovers WARN a helper of an earlier run may still run: sleep (pid {helper})"),
    ] {
        assert!(lines.contains(&want), "{want}: {}", r.out);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_that_a_target_says_is_a_line_of_doctor_without_its_secrets() {
    let w = Bench::with(&["chatty"]);
    let r = w.doctor(&["--project", "shop", "--vault", "chatty"]).await;
    assert_eq!(r.code, 0, "{}", r.out);
    assert!(r.out.contains("opening with [hidden]\n"), "{}", r.out);
    assert!(!r.out.contains(VAULT_VALUE), "{}", r.out);
}

// A server of a browser login, as far as the discovery asks it: 401, the two documents, and 404 for the rest.
fn login_server() -> u16 {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().unwrap())
                .lines()
                .map_while(Result::ok);
            let first = lines.next().unwrap_or_default();
            lines.take_while(|line| !line.is_empty()).count();
            let path = first.split(' ').nth(1).unwrap_or_default();
            let at = format!("http://127.0.0.1:{port}");
            let (status, challenge, body) = match path {
                "/mcp" => (
                    "401 Unauthorized",
                    format!("WWW-Authenticate: Bearer resource_metadata=\"{at}/meta\"\r\n"),
                    json!({}),
                ),
                "/meta" => (
                    "200 OK",
                    String::new(),
                    json!({"resource": format!("{at}/mcp"), "authorization_servers": [at]}),
                ),
                "/.well-known/oauth-authorization-server" => (
                    "200 OK",
                    String::new(),
                    json!({
                        "issuer": at,
                        "authorization_endpoint": format!("{at}/authorize"),
                        "token_endpoint": format!("{at}/token"),
                        "registration_endpoint": format!("{at}/register"),
                        "code_challenge_methods_supported": ["S256"],
                    }),
                ),
                _ => ("404 Not Found", String::new(), json!({})),
            };
            let body = ksp_base::js::stringify(&body);
            let mut stream = stream;
            write!(
                stream,
                "HTTP/1.1 {status}\r\n{challenge}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .ok();
        }
    });
    port
}

// doctor uses a remembered login and never makes a new one: it asks no address of a browser, at a terminal too.
#[tokio::test(flavor = "multi_thread")]
async fn doctor_never_logs_in_through_a_browser() {
    let w = Bench::with(&[]);
    let url = format!("http://127.0.0.1:{}/mcp", login_server());
    w.project(
        "shop",
        json!({"mcp": [{"name": "jira", "url": url, "login": "oauth", "allow": ["search"]}]}),
    );
    let out = Arc::new(Closing::default());
    let mut made = doctor_host(&w.drill, out.clone(), Arc::default());
    made.terminal = Some(Arc::new(StandInTerminal::default()));
    let words = ["doctor", "--project", "shop"].map(str::to_owned).to_vec();
    assert_eq!(run_with(words, w.env.clone(), made).await, 1);
    let said = lock(&out.text).clone();
    let line = "mcp jira FAIL not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs";
    assert!(brief(&said).contains(&line.to_owned()), "{said}");
    assert!(!said.contains("open this address"), "{said}");
}

// No program stays behind: the run ends only once the shared connection of a first server is closed.
#[tokio::test(flavor = "multi_thread")]
async fn doctor_ends_only_once_the_connection_of_a_first_server_is_closed() {
    let mut w = Bench::with(&[]);
    let wait = w.at("exit-wait");
    w.world.env.insert("KSPROXY_FAKE_EXITWAIT".into(), wait.clone());
    // A port forward through a new server: no target holds its connection.
    w.project(
        "shop",
        json!({"portforwards": {"ssh": [{"name": "db", "host": "bastion1.example.com", "to": "db1.example.com:5432", "localPort": free_port()}]}}),
    );
    // Every close from the OK line of the port forward on waits.
    let out = Arc::new(Closing::default());
    *lock(&out.makes_on) = Some(("connected", wait.clone()));
    let run = Running::on(&w, &["--project", "shop"], out);
    until("the close", || {
        std::path::Path::new(&wait).exists()
            && w.ssh_calls()
                .iter()
                .rev()
                .any(|words| words.iter().any(|word| word == "exit"))
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!run.done.is_finished(), "{}", run.text());
    std::fs::remove_file(&wait).unwrap();
    until("the run to end", || run.done.is_finished()).await;
}

// The names of the variables that the programs of a run got: none of them is one of an inventory file.
fn assert_no_credential(names: &str, what: &str) {
    assert!(names.lines().any(|line| line == "PATH"), "{what} did not run: {names}");
    for credential in [VAULT_VAR, "OTHER_PASSWORD"] {
        assert!(!names.lines().any(|line| line == credential), "{what} got {credential}");
    }
}

// A world with keychain stubs, a value in the store, a `secrets` command that notes the names it got, and a variable
// that only the file of another project names.
async fn with_programs() -> Bench {
    let mut w = Bench::with(&[]);
    let kc = crate::secrets::world();
    for name in ["KSPROXY_SECURITY", "KSPROXY_SECRET_TOOL"] {
        w.world.env.insert(name.into(), kc.env[name].clone());
    }
    w.dir("kc");
    let folder = w.at("kc");
    w.world.env.insert("FAKE_KEYCHAIN".into(), folder);
    w.world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    w.world.env.insert("OTHER_PASSWORD".into(), "Qother-S3CR3T".into());
    let stored = crate::secrets::cli(
        &["set", "STORED_KEY", "Qstored-S3CR3T-value"],
        &w.env,
        crate::secrets::With {
            terminal: Some(crate::secrets::terminal(&[])),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(stored.code, 0, "{}", stored.err);
    std::fs::remove_file(w.at("kc/env")).ok();
    w.project(
        "ops",
        json!({"ssh": [{"name": "web1", "host": "web1.ops.example", "allow": ["uptime"], "passwordEnv": "OTHER_PASSWORD"}]}),
    );
    let command = format!(
        "env | sed 's/=.*//' >> {}; printf Qfound-by-a-command",
        w.at("command-env")
    );
    let target = |name: &str, variable: &str| json!({"name": name, "tokenEnv": variable, "allow": ["read *"]});
    w.project(
        "shop",
        json!({
            "secrets": {"FROM_CMD": {"command": ["/bin/sh", "-c", command]}},
            "targets": {"vault": [
                target("v1", VAULT_VAR),
                target("cmd", "FROM_CMD"),
                target("parrot", VAULT_VAR),
                target("placer", "STORED_KEY"),
            ]},
        }),
    );
    w
}

#[tokio::test(flavor = "multi_thread")]
async fn the_command_and_the_store_get_no_credential_variable_and_what_they_give_is_hidden() {
    let w = with_programs().await;
    let out = Arc::new(Closing::default());
    let mut made = doctor_host(&w.drill, out.clone(), Arc::default());
    made.read_store = None;
    made.terminal = Some(Arc::new(StandInTerminal::default()));
    let words = ["doctor", "--project", "shop"].map(str::to_owned).to_vec();
    let code = run_with(words, w.env.clone(), made).await;
    let said = lock(&out.text).clone();
    assert_eq!(code, 0, "{said}");
    assert_no_credential(&w.read("command-env"), "the command");
    assert_no_credential(&w.read("kc/env"), "the keychain program");
    // A value that the command gave is hidden in the lines of the targets after it.
    assert!(said.contains("the value of the command is [hidden]\n"), "{said}");
    // The path of a private file is not shown.
    assert!(
        said.contains("vlt   placer      OK                the key is at [secret STORED_KEY]"),
        "{said}"
    );
    let placed = lock(&w.drill.placed).clone();
    assert!(!placed.is_empty() && !said.contains(&placed), "{said}");
}

// test/credentials-start.test.js, the doctor half of "start and doctor warn for the old fields, those of a reviewer and
// of a port forward too".
#[tokio::test(flavor = "multi_thread")]
async fn doctor_warns_once_for_each_old_field_those_of_a_reviewer_and_of_a_port_forward_too() {
    let mut w = Bench::with(&[]);
    w.world.env.insert("OLD_A".into(), "made-up-from-env-1".into());
    w.world.env.insert("OLD_KEY".into(), "made-up-from-file-2".into());
    w.inventory(json!({
        "targets": {"command": [{"name": "report", "program": "true", "allow": ["x"], "env": {"A": {"fromEnv": "OLD_A"}},
            "review": {"reviewer": "r1", "policy": "reads only"}}]},
        "reviewers": {"r1": {"baseUrl": "https://web1.example.com", "model": "m", "keyEnv": "OLD_KEY"}},
        "portforwards": {"ssh": [{"name": "pf1", "to": "127.0.0.1:5432", "localPort": free_port(), "host": "web1.example.com",
            "identityFile": "/keys/none"}]},
    }));
    let r = w.doctor(&["--all"]).await;
    let warned: Vec<String> = brief(&r.out)
        .into_iter()
        .filter(|line| line.contains(" WARN "))
        .collect();
    for wanted in [
        "env[\"A\"].fromEnv is old; write \"env\": { \"A\": { \"from\": \"secret\", \"key\": \"OLD_A\" } }",
        "reviewer \"r1\": keyEnv is old; write \"credentials\": { \"apiKey\": ",
        "portforward \"pf1\": identityFile is old; write \"credentials\": ",
    ] {
        assert_eq!(
            warned.iter().filter(|line| line.contains(wanted)).count(),
            1,
            "{wanted} in {}",
            r.out
        );
    }
    let all = format!("{}{}", r.out, r.err);
    assert!(!all.contains("made-up-from-"), "{all}");
}

// test/credentials-start.test.js, "doctor reads a source of credentials".
#[tokio::test(flavor = "multi_thread")]
async fn doctor_reads_a_source_of_credentials() {
    let mut w = Bench::with(&[]);
    w.world.env.insert("SRC_ENV".into(), "made-up-from-env-1".into());
    w.inventory(json!({"targets": {"command": [
        {"name": "report", "program": "true", "allow": ["x"], "env": {"A": {"from": "env", "key": "SRC_ENV"}}},
    ]}}));
    let r = w.doctor(&[]).await;
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(brief(&r.out).last().unwrap(), "1 of 1 targets OK");
    assert!(!r.out.contains("made-up-from-env-1"), "{}", r.out);
    // Without its value the target is not OK: the source was read.
    w.world.env.remove("SRC_ENV");
    let missing = w.doctor(&[]).await;
    assert_eq!(missing.code, 1);
    assert!(missing.out.contains("env SRC_ENV is not set"), "{}", missing.out);
}

// test/trust-doctor.test.js, "a system store that cannot be read is the FAIL line of the extra CAs".
#[tokio::test(flavor = "multi_thread")]
async fn a_store_of_the_system_that_cannot_be_read_fails_the_line_of_the_extra_cas_and_nothing_is_checked() {
    let store = [("SSL_CERT_FILE", "/nonexistent/ksp-no-store"), ("SSL_CERT_DIR", "")];
    if alone_with(
        "a_store_of_the_system_that_cannot_be_read_fails_the_line_of_the_extra_cas_and_nothing_is_checked",
        &store,
    ) {
        return;
    }
    let w = local_only();
    let flag = certificate(&w, "flag");
    let r = w.doctor(&["--extra-ca-file", &flag]).await;
    assert_eq!(r.code, 1, "{}", r.out);
    let lines = brief(&r.out);
    assert_eq!(
        lines[..2],
        [
            format!("-- inventory OK loaded {}", w.at("cfg/inventory.json")),
            "-- session OK no session is running".to_owned(),
        ]
    );
    assert!(
        lines[2].starts_with(
            "-- extra CAs FAIL the system's CAs could not be read for the bundle of psql, mysql and sqlcmd: "
        ),
        "{}",
        r.out
    );
    assert_eq!(lines[3..], ["0 of 0 targets OK"]);
    assert!(w.doctor_folders().is_empty());
}

// The stand-in psql and mysql of the case below: they note the CA file that they are given, when it is a file.
fn sql_stand_in(w: &World, name: &str, log: &str) -> String {
    let file = w.at(name);
    let text = format!(
        r#"#!/bin/sh
file=$PGSSLROOTCERT host= before= verifies=
for word; do
  case $word in
    --ssl-ca=*) file=${{word#--ssl-ca=}} ;;
    --host=*) host=${{word#--host=}} ;;
    --version) echo 'mysql  Ver 8.4.3 for Linux on x86_64 (MySQL Community Server - GPL)'; exit 0 ;;
    --execute=select\ version*) asked=version ;;
  esac
  [ "$before" != --host ] || host=$word
  [ "$before $word" != '--command select version()' ] || asked=version
  before=$word
done
if [ -n "$file" ] && [ "$file" != system ]; then
  printf '%s %s %s\n' "$file" "$(ls -l "$file" | cut -c1-10)" "$(cksum < "$file" | tr ' ' -)" >> '{log}'
fi
case "$host" in bad-cert*) [ "$PGSSLMODE" != verify-full ] || {{ echo 'psql: error: SSL error: certificate verify failed' >&2; exit 2; }} ;; esac
case "$host" in old-libpq*) [ "$PGSSLROOTCERT" != system ] || {{ echo 'root certificate file "system" does not exist' >&2; exit 2; }} ;; esac
[ "$asked" != version ] || {{ printf 'version\n8.4.3\n'; exit 0; }}
echo 1
"#
    );
    ksp_base::started::spawn_alone(|| {
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    });
    file
}

// test/trust-sql.test.js, "doctor writes the bundle in its temporary folder before the targets open".
#[tokio::test(flavor = "multi_thread")]
async fn doctor_writes_the_bundle_in_its_own_folder_uses_it_as_start_does_and_removes_it() {
    if alone("doctor_writes_the_bundle_in_its_own_folder_uses_it_as_start_does_and_removes_it") {
        return;
    }
    let mut w = Bench::with(&[]);
    let flag = certificate(&w, "flag");
    let own = w.at("db-ca.pem");
    w.put("db-ca.pem", "a made-up CA\n");
    let log = w.at("seen.log");
    for (variable, name) in [("KSPROXY_PSQL", "psql"), ("KSPROXY_MYSQL", "mysql")] {
        let program = sql_stand_in(&w, name, &log);
        w.world.env.insert(variable.into(), program);
    }
    w.world.env.insert("SQL_PW".into(), "made-up-sql-password".into());
    let target = |name: &str, more: serde_json::Value| {
        let mut entry = json!({"name": name, "host": "db1.example.com", "database": "shop", "user": "agent_ro",
            "passwordEnv": "SQL_PW", "allow": ["select ..."]});
        for (key, value) in more.as_object().unwrap() {
            entry[key] = value.clone();
        }
        entry
    };
    w.inventory(json!({"targets": {
        "postgres": [
            target("bundled", json!({"tls": "verify"})),
            target("oldpq", json!({"host": "old-libpq.example.com", "tls": "verify"})),
            target("req", json!({"tls": "require"})),
            target("own", json!({"caFile": own})),
            target("badcert", json!({"host": "bad-cert.example.com", "tls": "verify"})),
        ],
        "mysql": [target("myver", json!({"tls": "verify"})), target("myown", json!({"caFile": own}))],
    }, "extraCaFiles": [flag]}));
    let r = w.doctor(&["--all"]).await;
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    let lines = brief(&r.out);
    for name in ["pg bundled", "pg oldpq", "pg req", "pg own", "my myver", "my myown"] {
        let want = format!("{name} OK select 1 answered");
        assert!(lines.contains(&want), "{want}: {}", r.out);
    }
    let way = lines
        .iter()
        .position(|line| line.contains(" badcert ") && line.contains(", the extra CAs and "));
    let failed = lines
        .iter()
        .position(|line| line == "pg badcert FAIL the server's TLS certificate did not verify");
    assert!(way.is_some() && way < failed, "{}", r.out);
    assert_eq!(lines.last().unwrap(), "6 of 7 targets OK");
    // The check of open and then that of doctor for bundled, oldpq and myver, and one for badcert, whose check fails.
    let seen = std::fs::read_to_string(&log).unwrap();
    let used: Vec<Vec<&str>> = seen
        .lines()
        .map(|line| line.split(' ').collect::<Vec<_>>())
        .filter(|line| line[0].ends_with("extra-ca-bundle.pem"))
        .collect();
    assert_eq!(used.len(), 7, "{seen}");
    let file = used[0][0];
    assert!(
        file.starts_with(&w.at("st/d-")) && file.ends_with("/session/extra-ca-bundle.pem"),
        "{file}"
    );
    assert!(
        used.iter()
            .all(|line| line[0] == file && line[1] == "-rw-------" && line[2] == used[0][2]),
        "{seen}"
    );
    assert!(seen.lines().any(|line| line.starts_with(&own)), "{seen}");
    assert!(w.doctor_folders().is_empty() && !std::path::Path::new(file).exists());
    assert!(!w.exists("st/session/extra-ca-bundle.pem"));
}

// test/trust-cli.test.js, "--extra-ca-file without a path, or with one that is neither absolute nor after ~/".
#[tokio::test(flavor = "multi_thread")]
async fn an_extra_ca_file_without_a_path_or_with_a_relative_one_is_a_usage_error_of_start_and_doctor() {
    let w = Bench::with(&[]);
    let relative = "--extra-ca-file: must be an absolute path or start with \"~/\"";
    let needs = "--extra-ca-file needs a path";
    for command in ["start", "doctor"] {
        for (args, message) in [
            (&["--extra-ca-file"][..], needs),
            (&["--extra-ca-file="], needs),
            (&["--extra-ca-file", ""], needs),
            (&["--extra-ca-file", "certs/proxy-root.pem"], relative),
            (&["--extra-ca-file=./proxy-root.pem"], relative),
            (
                &["--extra-ca-file", "/certs/a.pem", "--extra-ca-file", "~certs/b.pem"],
                relative,
            ),
        ] {
            let mut words = vec![command, "--all"];
            words.extend(args);
            let r = w.run(&words).await;
            assert_eq!((r.code, r.out.as_str()), (2, ""), "{command} {args:?}");
            assert!(
                r.err.starts_with(&format!("{message}\nUsage: ksproxy <command>\n")),
                "{command} {args:?}: {}",
                r.err
            );
        }
    }
}

// test/trust-cli.test.js, "start takes --extra-ca-file once, many times and in the = form, ~/ included".
#[tokio::test(flavor = "multi_thread")]
async fn start_takes_the_flag_in_every_form_after_the_files_of_the_inventory_and_each_file_once() {
    const NAME: &str = "start_takes_the_flag_in_every_form_after_the_files_of_the_inventory_and_each_file_once";
    // The home folder is made and removed by the first process; the one of the test has it in HOME.
    if std::env::var("KSP_ALONE").map_or(true, |name| name != NAME) {
        let home = std::env::temp_dir().join(format!("ksp-flag-home-{}", tmp_names::tag()));
        std::fs::create_dir_all(home.join("certs")).unwrap();
        let home = std::fs::canonicalize(home).unwrap();
        assert!(alone_with(NAME, &[("HOME", home.to_str().unwrap())]));
        std::fs::remove_dir_all(&home).ok();
        return;
    }
    let mut w = Bench::with(&[]);
    let home = std::env::var("HOME").unwrap();
    w.world.env.insert("HOME".into(), home.clone());
    let [inventory, flag] = ["shared", "flag"].map(|name| certificate(&w, name));
    std::fs::copy(certificate(&w, "shop"), format!("{home}/certs/home-root.pem")).unwrap();
    w.inventory(json!({"extraCaFiles": [inventory]}));
    let again = format!("{}/./shared.pem", w.at("certs"));
    let twice = format!("--extra-ca-file={flag}");
    let r = w
        .run(&[
            "start",
            "--all",
            "--extra-ca-file",
            &flag,
            "--extra-ca-file=~/certs/home-root.pem",
            "--extra-ca-file",
            &again,
            &twice,
        ])
        .await;
    let line = |name: &str, written: &str| format!("[trust] {}\n", trust_text(name, written));
    let want = [
        line("shared CA", &inventory),
        line("flag CA", &flag),
        line("shop CA", "~/certs/home-root.pem"),
        "nothing selected\n".to_owned(),
    ];
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (1, "", want.concat().as_str())
    );
}

// test/trust-cli.test.js, the same case: "The flag alone, once."
#[tokio::test(flavor = "multi_thread")]
async fn start_takes_the_flag_alone_once() {
    if alone("start_takes_the_flag_alone_once") {
        return;
    }
    let w = Bench::with(&[]);
    w.inventory(json!({}));
    let flag = certificate(&w, "flag");
    let r = w.run(&["start", "--all", &format!("--extra-ca-file={flag}")]).await;
    let want = format!("[trust] {}\nnothing selected\n", trust_text("flag CA", &flag));
    assert_eq!((r.code, r.out.as_str(), r.err.as_str()), (1, "", want.as_str()));
}

// test/trust-cli.test.js, the same case: the CAs are set in the order named, which the bundle of psql shows, after the
// default ones.
#[tokio::test(flavor = "multi_thread")]
async fn start_sets_the_cas_of_the_flag_after_those_of_the_inventory_in_the_order_named() {
    if alone("start_sets_the_cas_of_the_flag_after_those_of_the_inventory_in_the_order_named") {
        return;
    }
    let mut w = Bench::with(&[]);
    let psql = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/psql-keeps-ca.sh");
    w.world.env.insert("KSPROXY_PSQL".into(), psql.into());
    w.world.env.insert(VAULT_VAR.into(), VAULT_VALUE.into());
    let [inventory, flag, home] = ["shared", "flag", "shop"].map(|name| certificate(&w, name));
    w.inventory(json!({"extraCaFiles": [inventory], "postgres": [{
        "name": "db", "host": "db1.example.com", "database": "shop", "user": "agent_ro", "passwordEnv": VAULT_VAR,
        "tls": "verify", "allow": ["select 1"],
    }]}));
    let r = w
        .run(&[
            "start",
            "--all",
            "--extra-ca-file",
            &home,
            "--extra-ca-file",
            &flag,
            "--extra-ca-file",
            &home,
        ])
        .await;
    assert_eq!(r.code, 1, "{}", r.err);
    let bundle = w.read("st/bundle.seen");
    let named: String = [&inventory, &home, &flag]
        .map(|file| std::fs::read_to_string(file).unwrap())
        .concat();
    assert!(bundle.ends_with(&named) && bundle.len() > named.len(), "{}", r.err);
}
