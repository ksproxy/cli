//! The sessions of test/local-start.test.js: `start` with local folders, alone and beside a server and a cluster.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/kubectl.rs"]
mod kubectl;
#[path = "support/ports.rs"]
mod pick;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::{Arc, Mutex};

use compare::{Call, Script, compare};
use kinds::{call, inventory, logged, ready, row, rows, stop};
use ksp_base::traits::Boxed;
use ksp_inventory::select::Item;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::StartOptions;
use ksp_start::targets::Picker;
use serde_json::{Value, json};
use session::{World, run};

const HOLDS: &str = "folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file \
                     named in an inventory, or the --tls-key file of ksproxy expose)";

#[test]
fn fake_kubectl() {
    kubectl::proxy();
}

/// A world with a folder `proj` that holds `a.txt`.
struct Folders {
    world: World,
    proj: String,
}

fn folders() -> Folders {
    let mut world = World::new(&json!({ "targets": {} }));
    let proj = world.folder.at("proj");
    std::fs::create_dir_all(&proj).expect("made");
    std::fs::write(format!("{proj}/a.txt"), "hello a\n").expect("written");
    let home = world.folder.at("home");
    std::fs::create_dir_all(&home).expect("made");
    world.env.insert("HOME".into(), home);
    world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    Folders { world, proj }
}

impl Folders {
    fn local(&self, extra: &Value) -> Value {
        let mut target =
            json!({ "name": "infra", "cwd": self.proj, "description": "a repo", "allow": ["ls ...", "cat *"] });
        for (key, value) in extra.as_object().into_iter().flatten() {
            target[key] = value.clone();
        }
        target
    }

    fn set(&self, targets: &Value) {
        inventory(&self.world, &json!({ "targets": targets }));
    }

    fn file(&self, name: &str) -> String {
        let file = self.world.folder.at(name);
        std::fs::write(&file, "apiVersion: v1\n").expect("written");
        file
    }

    // The entry of a cluster for an inventory, with a made-up kubectl for its proxy.
    fn cluster(&mut self, name: &str, kubeconfig: &str) -> Value {
        let script = self.world.folder.script("kubectl", kubectl::SCRIPT);
        let own = std::env::current_exe().expect("this program");
        for (key, value) in [
            ("KSPROXY_KUBECTL", script.as_str()),
            ("KSP_EXE", own.to_str().expect("UTF-8")),
            ("KSPROXY_FAKE_SHELL", "1"),
        ] {
            self.world.env.insert(key.to_owned(), value.to_owned());
        }
        let port = pick::free_port();
        json!({ "name": name, "kubeconfig": kubeconfig, "proxyPort": port, "description": "lab cluster", "allow": ["get ..."] })
    }

    fn targets(&self) -> Vec<Value> {
        let session = self.world.session().expect("a session");
        session["targets"].as_array().expect("targets").clone()
    }

    fn session_is_there(&self) -> bool {
        std::path::Path::new(&self.world.state("session/session.json")).exists()
    }
}

fn web1() -> Value {
    json!({ "name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime"] })
}

fn named(names: &[&str]) -> StartOptions {
    let mut options = StartOptions::default();
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    options.named.kinds.insert("local".into(), names);
    options
}

fn has(lines: &[String], wanted: &str) {
    assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_is_opened_recorded_with_the_absolute_path_entries_and_closed() {
    let f = folders();
    f.set(&json!({ "local": [f.local(&json!({}))] }));
    let env = f.world.env.clone();
    let running = run(&env, named(&["infra"]), |_| {});
    ready(&running).await;
    assert_eq!(logged(&f.world, "target_opening"), [format!("infra {}", f.proj)]);
    has(&rows(&running.err.text()), "loc UP infra a repo 2 rules");
    let lines = rows(&running.out.text());
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("-- session READY 1 targets, pid ")),
        "{lines:?}"
    );
    // An entry that this user may not look into is not taken: it cannot be told whether it lies in a protected folder.
    let may_see = |entry: &&str| {
        std::fs::metadata(entry).map_or_else(|error| error.kind() != std::io::ErrorKind::PermissionDenied, |_| true)
    };
    let path: Vec<&str> = env["PATH"]
        .split(':')
        .filter(|entry| entry.starts_with('/'))
        .filter(may_see)
        .collect();
    assert_eq!(
        f.targets(),
        [json!({
            "kind": "local", "name": "infra", "description": "a repo", "allow": ["ls ...", "cat *"], "cwd": f.proj,
            "path": path.join(":"), "protected": [env["KSPROXY_STATE_DIR"], env["KSPROXY_CONFIG_DIR"]],
            "state": "up",
        })]
    );
    let notes = std::fs::read_to_string(f.world.state("session/AGENT.md")).expect("the notes");
    assert!(
        notes.lines().any(|line| line == "### Local folder `infra` - a repo"),
        "{notes}"
    );
    assert!(!notes.contains(&f.proj));

    let ask = async |command: &str| call(&env, "local_exec", json!({ "target": "infra", "command": command })).await;
    let (is_error, text) = ask("cat a.txt").await;
    assert!(!is_error && text.contains("hello a"), "{text}");
    assert!(ask("cat /etc/hosts").await.0);
    kinds::until("the call lines", || running.out.text().contains("DENIED")).await;
    let lines = rows(&running.out.text());
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("loc infra ok ") && line.ends_with("cat a.txt")),
        "{lines:?}"
    );
    has(&lines, "loc infra DENIED cat /etc/hosts [not a plain argument]");
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("2 calls: 1 ok, 0 failed, 1 denied"), "{err}");
    assert!(!f.session_is_there());
    let log = f.world.log();
    let started = log.iter().find(|e| e["event"] == "session_start").expect("the start");
    assert_eq!(
        started["targets"],
        json!([{ "kind": "loc", "name": "infra", "state": "up" }])
    );
    assert!(log.iter().filter(|e| e["event"] == "call").all(|e| e["kind"] == "loc"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_edited_to_allow_outside_paths_is_treated_like_any_other() {
    let f = folders();
    f.set(&json!({ "local": [f.local(&json!({}))] }));
    let env = f.world.env.clone();
    let running = run(&env, named(&["infra"]), |_| {});
    ready(&running).await;
    let mut session = f.world.session().expect("a session");
    assert!(session["targets"][0].get("allowOutsidePaths").is_none());
    session["targets"][0]["allowOutsidePaths"] = true.into();
    let file = f.world.state("session/session.json");
    std::fs::write(file, format!("{}\n", ksp_base::js::stringify(&session))).expect("written");
    let ask = async |command: &str| call(&env, "local_exec", json!({ "target": "infra", "command": command })).await;
    let (is_error, text) = ask("cat /etc/hosts").await;
    let start = "REFUSED (local infra): the argument /etc/hosts is not a plain name or path";
    assert!(is_error && text.starts_with(start), "{text}");
    std::os::unix::fs::symlink("/etc/hosts", format!("{}/hostslink", f.proj)).expect("a link");
    let (is_error, text) = ask("cat hostslink").await;
    assert!(
        is_error && text.contains("points outside this target's folder"),
        "{text}"
    );
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_kubeconfig_of_the_inventory_is_protected_and_never_listed_to_the_agent() {
    let f = folders();
    let (first, second) = (f.file("kube.yaml"), f.file("kube-two.yaml"));
    let mut f = f;
    let (lab, other) = (f.cluster("lab", &first), f.cluster("other", &second));
    f.set(&json!({ "kubernetes": [lab, other], "local": [f.local(&json!({}))] }));
    let env = f.world.env.clone();
    let running = run(&env, named(&["infra"]), |_| {});
    ready(&running).await;
    assert_eq!(
        f.targets()[0]["protected"],
        json!([first, second, env["KSPROXY_STATE_DIR"], env["KSPROXY_CONFIG_DIR"]])
    );
    let listed = call(&env, "list_targets", json!({})).await.1;
    assert!(!listed.contains("protected") && !listed.contains(&second), "{listed}");
    for (at, file) in [&first, &second].into_iter().enumerate() {
        std::os::unix::fs::symlink(file, format!("{}/kube-link-{at}", f.proj)).expect("a link");
        let input = json!({ "target": "infra", "command": format!("cat kube-link-{at}") });
        let (is_error, text) = call(&env, "local_exec", input).await;
        assert!(
            is_error && text.contains("ksproxy's own files are off limits"),
            "{text}"
        );
    }
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_recorded_path_is_the_default_without_one_and_has_no_relative_or_inside_entry() {
    let f = folders();
    f.set(&json!({ "local": [f.local(&json!({}))] }));
    let inside = format!(".:{0}/bin::node_modules/.bin:/usr/bin:{0}:/bin", f.proj);
    for path in [None, Some(inside)] {
        let mut env = f.world.env.clone();
        match path {
            None => env.remove("PATH"),
            Some(path) => env.insert("PATH".into(), path),
        };
        let running = run(&env, named(&["infra"]), |_| {});
        ready(&running).await;
        assert_eq!(f.targets()[0]["path"], "/usr/bin:/bin");
        stop(running).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_recorded_path_leaves_out_entries_inside_any_selected_folder() {
    let f = folders();
    let second = f.world.folder.at("second");
    std::fs::create_dir_all(format!("{second}/bin")).expect("made");
    f.set(&json!({ "local": [f.local(&json!({})), f.local(&json!({ "name": "second", "cwd": second }))] }));
    let mut env = f.world.env.clone();
    let elsewhere = f.world.folder.at("elsewhere");
    env.insert(
        "PATH".into(),
        format!("{second}/bin:{}/bin:/usr/bin:{elsewhere}:/bin", f.proj),
    );
    let running = run(&env, named(&["infra", "second"]), |_| {});
    ready(&running).await;
    let targets = f.targets();
    let got: Vec<(&Value, &Value)> = targets.iter().map(|t| (&t["name"], &t["path"])).collect();
    let path = json!(format!("/usr/bin:{elsewhere}:/bin"));
    assert_eq!(got, [(&json!("infra"), &path), (&json!("second"), &path)]);
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_keeps_protecting_its_own_config_folder_from_a_reader_that_does_not_know_it() {
    let f = folders();
    f.set(&json!({ "local": [f.local(&json!({ "allow": ["cat *"] }))] }));
    let env = f.world.env.clone();
    let running = run(&env, named(&["infra"]), |_| {});
    ready(&running).await;
    let mut reader = env.clone();
    reader.remove("KSPROXY_CONFIG_DIR");
    std::os::unix::fs::symlink(&env["KSPROXY_CONFIG_DIR"], format!("{}/cfglink", f.proj)).expect("a link");
    let input = json!({ "target": "infra", "command": "cat cfglink/inventory.json" });
    assert_eq!(
        call(&reader, "local_exec", input).await,
        (
            true,
            "REFUSED (local infra): ksproxy's own files are off limits".to_owned()
        )
    );
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_folder_a_file_and_a_folder_with_a_kubeconfig_are_skipped_with_their_reason() {
    let mut f = folders();
    let good = f.world.folder.at("good-dir");
    std::fs::create_dir_all(&good).expect("made");
    let file = format!("{}/a.txt", f.proj);
    let gone = f.world.folder.at("no-such-folder");
    let targets = json!([
        f.local(&json!({ "name": "gone", "cwd": gone })),
        f.local(&json!({ "name": "file", "cwd": file })),
        f.local(&json!({ "name": "good", "cwd": good })),
        f.local(&json!({ "name": "bad" })),
    ]);
    let kubeconfig = format!("{}/kube-inside.yaml", f.proj);
    let cluster = f.cluster("lab", &kubeconfig);
    f.set(&json!({ "kubernetes": [cluster], "local": targets }));
    let running = run(&f.world.env, named(&["gone", "file", "good", "bad"]), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    has(&lines, &format!("loc SKIPPED gone a repo folder not found: {gone}"));
    has(&lines, &format!("loc SKIPPED file a repo not a directory: {file}"));
    has(&lines, "loc UP good a repo 2 rules");
    let bad = lines
        .iter()
        .find(|line| line.starts_with("loc SKIPPED bad a repo "))
        .expect("skipped");
    assert_eq!(bad, &format!("loc SKIPPED bad a repo {HOLDS}"));
    let names: Vec<Value> = f.targets().iter().map(|t| t["name"].clone()).collect();
    assert_eq!(names, [json!("good")]);
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn when_the_only_folder_cannot_be_opened_nothing_could_be_opened() {
    let f = folders();
    f.set(&json!({ "local": [f.local(&json!({ "cwd": f.world.folder.at("no-such-folder") }))] }));
    let (code, _, err) = run(&f.world.env, named(&["infra"]), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    let lines = rows(&err);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("loc SKIPPED infra a repo folder not found")),
        "{lines:?}"
    );
    assert!(err.ends_with("nothing could be opened\n"), "{err}");
    assert!(!f.session_is_there());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_allow_list_is_warned_about_before_the_folder_opens() {
    let f = folders();
    f.set(&json!({ "local": [f.local(&json!({ "allow": [] }))] }));
    let running = run(&f.world.env, named(&["infra"]), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    has(
        &lines,
        "loc WARN infra allowlist is empty, every command will be refused",
    );
    has(&lines, "loc UP infra a repo no rules");
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn all_opens_local_folders_after_servers_and_clusters() {
    let mut f = folders();
    let kubeconfig = f.file("kube.yaml");
    let cluster = f.cluster("lab", &kubeconfig);
    f.set(&json!({ "ssh": [web1()], "kubernetes": [cluster], "local": [f.local(&json!({}))] }));
    let running = run(&f.world.env, kinds::all(), |_| {});
    ready(&running).await;
    let got: Vec<String> = f
        .targets()
        .iter()
        .map(|t| format!("{}:{}", t["kind"], t["name"]).replace('"', ""))
        .collect();
    assert_eq!(got, ["ssh:web1", "kubernetes:lab", "local:infra"]);
    let lines = rows(&running.out.text());
    assert!(
        lines.iter().any(|line| line.starts_with("-- session READY 3 targets")),
        "{lines:?}"
    );
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("CLOSED"), "{err}");
    let left = std::fs::read_dir(f.world.state("s")).map_or(0, Iterator::count);
    assert_eq!(left, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn local_names_are_checked_against_the_inventory() {
    let f = folders();
    f.set(&json!({ "ssh": [web1()], "local": [f.local(&json!({}))] }));
    let ended = async |options: StartOptions| {
        let (code, _, err) = run(&f.world.env, options, |_| {}).ended().await;
        assert_eq!(code, Ok(1), "{err}");
        err
    };
    assert_eq!(
        ended(named(&["nope"])).await,
        "unknown local target \"nope\"; known local targets: infra\n"
    );
    assert_eq!(ended(named(&[])).await, "nothing selected\n");
    assert_eq!(
        ended(StartOptions::default()).await,
        "no targets selected: use --ssh, --kube, --local or --all when not running in a terminal\n"
    );
    f.set(&json!({ "ssh": [web1()] }));
    assert_eq!(
        ended(named(&["x"])).await,
        "unknown local target \"x\"; known local targets: none\n"
    );
}

// The title of a question and its lines, each with its hint.
type Question = (String, Vec<(String, Option<String>)>);

// Answers each question with the next of its answers and keeps the title and the lines of each.
struct Asked {
    answers: Mutex<Vec<Vec<usize>>>,
    seen: Mutex<Vec<Question>>,
}

impl Picker for Asked {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let items = items
            .iter()
            .map(|item| (item.label.clone(), item.hint.clone()))
            .collect();
        self.seen.lock().expect("a lock").push((title.to_owned(), items));
        let answer = self.answers.lock().expect("a lock").remove(0);
        Box::pin(async move { Ok(Some(answer)) })
    }
}

fn asked(answers: Vec<Vec<usize>>) -> Arc<Asked> {
    Arc::new(Asked {
        answers: Mutex::new(answers),
        seen: Mutex::default(),
    })
}

fn line(label: &str, hint: &str) -> (String, Option<String>) {
    (label.to_owned(), Some(hint.to_owned()))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picker_offers_servers_clusters_and_folders_in_this_order() {
    let mut f = folders();
    let kubeconfig = f.file("kube.yaml");
    let cluster = f.cluster("lab", &kubeconfig);
    let other = f.local(&json!({ "name": "other", "description": "" }));
    f.set(&json!({ "ssh": [web1()], "kubernetes": [cluster], "local": [f.local(&json!({})), other] }));
    let picker = asked(vec![vec![2], vec![1]]);
    let given = picker.clone();
    let running = run(&f.world.env, StartOptions::default(), |host| {
        host.hooks.picker = Some(given)
    });
    ready(&running).await;
    let seen = picker.seen.lock().expect("a lock").clone();
    let titles: Vec<&str> = seen.iter().map(|one| one.0.as_str()).collect();
    assert_eq!(titles, ["Which kinds of proxy?", "Which local targets?"]);
    assert_eq!(
        seen[0].1,
        [
            line("ssh", "1 server(s)"),
            line("kubernetes", "1 cluster(s)"),
            line("local", "2 folder(s)")
        ]
    );
    assert_eq!(seen[1].1[0], line("infra", "a repo"));
    assert_eq!(seen[1].1[1].0, "other");
    let names: Vec<Value> = f.targets().iter().map(|t| t["name"].clone()).collect();
    assert_eq!(names, [json!("other")]);
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_only_local_folders_there_is_no_kind_question() {
    let f = folders();
    f.set(&json!({ "local": [f.local(&json!({}))] }));
    let picker = asked(vec![vec![0]]);
    let given = picker.clone();
    let running = run(&f.world.env, StartOptions::default(), |host| {
        host.hooks.picker = Some(given)
    });
    ready(&running).await;
    let titles: Vec<String> = picker
        .seen
        .lock()
        .expect("a lock")
        .iter()
        .map(|one| one.0.clone())
        .collect();
    assert_eq!(titles, ["Which local targets?"]);
    stop(running).await;
}

// The stderr of a run that gets a Ctrl-C as soon as a row begins with `at`.
struct StopAt {
    inner: Arc<dyn Stream>,
    signals: ProcessSignals,
    at: &'static str,
}

impl Stream for StopAt {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.inner.write(text)?;
        if rows(text).iter().any(|line| line.starts_with(self.at)) {
            self.signals.send(Signal::Interrupt);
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

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_targets_open_skips_the_folders_still_to_open() {
    let f = folders();
    f.set(&json!({ "ssh": [web1()], "local": [f.local(&json!({}))] }));
    let second = folders();
    second.set(&json!({ "local": [second.local(&json!({})), second.local(&json!({ "name": "second" }))] }));
    for (world, at, unopened, said) in [
        (&f, "ssh UP web1", "loc ", "CLOSING"),
        (&second, "loc UP infra", " second", "0 calls"),
    ] {
        let running = run(&world.world.env, kinds::all(), |host| {
            let inner = host.io.stderr.clone();
            host.io.stderr = Arc::new(StopAt {
                inner,
                signals: host.signals.clone(),
                at,
            });
        });
        let (code, _, err) = running.ended().await;
        assert_eq!(code, Ok(0), "{err}");
        assert!(!err.contains(unopened) && err.contains(said), "{err}");
        assert!(!world.session_is_there());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_round_reports_a_folder_that_goes_and_comes_back() {
    let f = folders();
    let watched = f.world.folder.at("watched");
    std::fs::create_dir_all(&watched).expect("made");
    f.set(&json!({ "local": [f.local(&json!({ "cwd": watched }))] }));
    let mut options = named(&["infra"]);
    options.verbose = true;
    let running = run(&f.world.env, options, |_| {});
    ready(&running).await;
    std::fs::remove_dir_all(&watched).expect("removed");
    row(&running, "loc infra DOWN folder is gone").await;
    std::fs::create_dir_all(&watched).expect("made");
    row(&running, "loc infra UP folder is back").await;
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_that_hold_the_folders_of_ksproxy_or_are_too_broad_are_skipped() {
    let f = folders();
    std::fs::create_dir_all(f.world.state("")).expect("made");
    for cwd in [
        f.world.folder.path().to_owned(),
        f.world.folder.at("s"),
        f.world.folder.at("c"),
    ] {
        f.set(&json!({ "local": [f.local(&json!({ "cwd": cwd }))] }));
        let (code, _, err) = run(&f.world.env, named(&["infra"]), |_| {}).ended().await;
        assert_eq!(code, Ok(1), "{err}");
        has(
            &rows(&err),
            "loc SKIPPED infra a repo folder overlaps ksproxy's own files",
        );
        assert!(err.ends_with("nothing could be opened\n"), "{err}");
        assert!(!f.session_is_there());
    }
    // The home of this process, as `os.homedir()` of Node: no variable given to `start` moves it.
    let home = ksp_base::paths::home_dir().expect("a home");
    let dangling = f.world.folder.at("dangling");
    std::os::unix::fs::symlink(f.world.folder.at("no-such-target"), &dangling).expect("a link");
    f.set(&json!({ "local": [
        f.local(&json!({ "name": "home", "cwd": home })),
        f.local(&json!({ "name": "root", "cwd": "/" })),
        f.local(&json!({ "name": "nowhere", "cwd": dangling })),
        f.local(&json!({ "name": "good" })),
    ] }));
    let running = run(&f.world.env, named(&["home", "root", "nowhere", "good"]), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    for wanted in [
        format!("loc SKIPPED home a repo folder is too broad: pick a project folder, not {home}"),
        "loc SKIPPED root a repo folder is too broad: pick a project folder, not /".to_owned(),
        format!("loc SKIPPED nowhere a repo folder not found: {dangling}"),
        "loc UP good a repo 2 rules".to_owned(),
    ] {
        has(&lines, &wanted);
    }
    let names: Vec<Value> = f.targets().iter().map(|t| t["name"].clone()).collect();
    assert_eq!(names, [json!("good")]);
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_local_folders_is_that_of_node() {
    let side = || {
        let f = folders();
        f.set(&json!({ "local": [
            f.local(&json!({ "block": ["ls -R ..."] })),
            f.local(&json!({ "name": "gone", "cwd": f.world.folder.at("gone") })),
            f.local(&json!({ "name": "root", "cwd": "/", "allow": [] })),
        ] }));
        f
    };
    let (ours, theirs) = (side(), side());
    let call = |command: &str| Call {
        kind: "local",
        name: "infra".to_owned(),
        input: json!({ "command": command }),
    };
    let script = Script {
        format: None,
        calls: vec![
            call("cat a.txt"),
            call("cat /etc/hosts"),
            call("ls -R ."),
            call("rm a.txt"),
        ],
        reconnects: ["infra", "gone"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours.world, &theirs.world, &script).await;
}

// test/local-programs.test.js through start.
#[tokio::test(flavor = "multi_thread")]
async fn listed_programs_are_recorded_run_on_the_session_path_and_keep_to_the_paths() {
    let f = folders();
    std::fs::create_dir_all(format!("{}/docs", f.proj)).expect("made");
    std::fs::write(format!("{}/docs/a.md", f.proj), "hello docs\n").expect("written");
    std::fs::write(format!("{}/b.js", f.proj), "secret source\n").expect("written");
    f.set(&json!({ "local": [f.local(&json!({ "allow": [], "programs": ["cat", "python3"], "paths": ["docs", "a.txt"] }))] }));
    let env = f.world.env.clone();
    let running = run(&env, named(&["infra"]), |_| {});
    ready(&running).await;
    let err = running.err.text();
    for part in ["WARN", "act as you", "any arguments", "allowlist is empty"] {
        assert!(!err.contains(part), "{err}");
    }
    let target = f.targets().remove(0);
    assert_eq!(
        [&target["paths"], &target["listedPrograms"]],
        [&json!(["docs", "a.txt"]), &json!(["cat", "python3"])]
    );
    let ask = async |command: &str| call(&env, "local_exec", json!({ "target": "infra", "command": command })).await;
    let (is_error, text) = ask("cat docs/a.md").await;
    assert!(!is_error && text.contains("hello docs"), "{text}");
    let (is_error, text) = ask("cat b.js").await;
    assert!(is_error && !text.contains("secret source"), "{text}");
    assert_eq!(
        text,
        "REFUSED (local infra): the argument b.js is outside the paths this target allows: docs, a.txt"
    );
    stop(running).await;
    let calls: Vec<Value> = f.world.log().into_iter().filter(|e| e["event"] == "call").collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["ruleAt"], "programs");
    assert!(ksp_base::js::stringify(&calls[1]).contains("outside paths"));
}
