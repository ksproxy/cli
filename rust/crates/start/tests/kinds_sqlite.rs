//! test/sqlite-start.test.js and the start case of test/sqlite-extra-ca.test.js: whole sessions of `start` with sqlite
//! targets, one file on this machine and one on a server behind the stand-in ssh, each read by a made-up sqlite3.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;

use compare::{Call, Script, compare};
use kinds::{Client, all, call, logged, ready, row, rows, session_files, stop, until};
use ksp_base::trust::CaFile;
use ksp_start::signals::Signal;
use serde_json::{Value, json};
use session::{Running, World, run};

const VERSION: &str = "3.45.1 2024-01-30 16:01:20 0123456789abcdef (64-bit)\n";
const FIXED: [&str; 5] = ["-init", "/dev/null", "-safe", "-bail", "-batch"];
const REMOTE: &str = "/srv/shop/shop.db";
const JUMP: &str = "ssh -i .ssh/app_key opsuser@192.0.2.10";
const ROUTE_PARTS: [&str; 4] = ["bastion1", "app_key", "opsuser", "192.0.2.10"];

struct Sqlite {
    world: World,
    here: Client,
    server: Client,
    file: String,
}

fn allow() -> Value {
    json!(["select count(\\*) from orders", "select 1", "regex(select .*)"])
}

// The target on the server, whose extra fields are those given.
fn there(extra: &Value) -> Value {
    let mut target = json!({
        "name": "there", "file": REMOTE, "description": "shop data on web1", "allow": allow(),
        "tunnel": { "host": "bastion1", "jumps": [JUMP] },
    });
    for (key, value) in extra.as_object().into_iter().flatten() {
        target[key] = value.clone();
    }
    target
}

fn sqlite(targets: impl FnOnce(&str) -> Value) -> Sqlite {
    let mut world = World::new(&json!({ "targets": {} }));
    let file = world.folder.at("local.db");
    std::fs::write(&file, "made-up database bytes\n").expect("written");
    let inventory = json!({ "targets": { "sqlite": targets(&file) } });
    std::fs::write(world.folder.at("c/inventory.json"), ksp_base::js::stringify(&inventory)).expect("written");
    let here = Client::new(&world.folder, "sqlite3", VERSION, "1\n");
    let server = Client::new(&world.folder, "server-sqlite3", VERSION, "1\n");
    // A run on the server: the stand-in ssh runs the made-up client with the words after `sqlite3`.
    let program = &server.program;
    let remote = format!(
        r#"case "$last" in *sqlite3\ *) set -- ${{last##*sqlite3 }}; [ -x '{program}' ] || {{ echo 'sqlite3: not found' >&2; exit 127; }}; exec '{program}' "$@" ;; esac"#
    );
    let settings = [
        ("KSPROXY_SQLITE3", here.program.clone()),
        ("KSPROXY_FAKE_STREAM", remote),
        ("KSPROXY_HEALTH_MS", "600000".to_owned()),
        ("NO_COLOR", "1".to_owned()),
    ];
    for (name, value) in settings {
        world.env.insert(name.to_owned(), value);
    }
    Sqlite {
        world,
        here,
        server,
        file,
    }
}

fn start_all(world: &World) -> Running {
    run(&world.env, all(), |host| host.limits.opening_ms = 600_000)
}

fn words(list: &[&str], more: &[&str]) -> Vec<String> {
    list.iter().chain(more).map(|word| (*word).to_owned()).collect()
}

fn answer(text: &str) -> String {
    format!("exit code: 0\n--- stdout ---\n{text}")
}

#[tokio::test(flavor = "multi_thread")]
async fn start_opens_a_file_here_and_one_on_a_server_and_each_statement_goes_on_standard_input() {
    let s = sqlite(|file| json!([{ "name": "here", "file": file, "allow": allow() }, there(&json!({}))]));
    let env = s.world.env.clone();
    let running = start_all(&s.world);
    ready(&running).await;
    let lines = rows(&running.err.text());
    for wanted in [
        "sqlt OPENING there shop data on web1",
        "sqlt UP here 3 rules",
        "sqlt UP there shop data on web1 3 rules",
    ] {
        assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
    }
    assert!(
        !lines.iter().any(|line| line.starts_with("sqlt OPENING here")),
        "{lines:?}"
    );
    let err = running.err.text();
    assert!(!err.contains("bastion1") && !err.contains("/srv/shop"), "{err}");
    let opening = logged(&s.world, "target_opening");
    assert_eq!(
        opening,
        [
            format!("here {}, read-only", s.file),
            format!("there {REMOTE}, read-only, through bastion1, then 1 jump"),
        ]
    );
    // The trial on the server: the version, then `select 1`. Here: the version.
    let version = words(&["-init", "/dev/null", "--version"], &[]);
    let remote_words = words(&FIXED, &["-readonly", REMOTE]);
    let trial: Vec<(Vec<String>, String)> = s.server.ran().into_iter().map(|r| (r.words, r.stdin)).collect();
    assert_eq!(
        trial,
        [
            (version.clone(), String::new()),
            (remote_words.clone(), "select 1".to_owned())
        ]
    );
    assert_eq!(s.here.ran().into_iter().map(|r| r.words).collect::<Vec<_>>(), [version]);

    let statement = "select count(*) from orders\nwhere note = 'a;b $(id) `id`'";
    for name in ["here", "there"] {
        let got = call(&env, "sqlite_query", json!({ "target": name, "query": statement })).await;
        assert_eq!(got, (false, answer("1")), "{name}");
    }
    for (client, file) in [(&s.here, s.file.as_str()), (&s.server, REMOTE)] {
        let last = client.ran().pop().expect("a run");
        assert_eq!(last.words, words(&FIXED, &["-readonly", file]));
        assert_eq!(last.stdin, statement);
        assert!(last.pipe);
    }
    // The command line of the run holds the words of the kind and of the inventory only.
    let ssh = s.world.folder.read("ssh.log");
    let runs: Vec<&str> = ssh.lines().filter(|line| line.starts_with("-F|/dev/null|")).collect();
    let last = runs.last().expect("a run");
    let expected = format!(
        "ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- sqlite3 {}",
        remote_words.join(" ")
    );
    assert!(last.ends_with(&format!("|{expected}|")), "{last}");
    for part in ["note", "$(id)", "orders", "select"] {
        assert!(runs.iter().all(|line| !line.contains(part)), "{part}");
    }

    // A refusal runs nothing.
    let before = s.server.ran().len();
    let refused = call(
        &env,
        "sqlite_query",
        json!({ "target": "there", "query": "select 1\n.shell id" }),
    )
    .await;
    assert_eq!(
        refused,
        (
            true,
            "REFUSED (sqlite there): a line that starts with \".\" is a command of the sqlite3 client, which is one \
             line: a statement that holds one may hold no other line"
                .to_owned()
        )
    );
    assert_eq!(s.server.ran().len(), before);
    let write = call(
        &env,
        "sqlite_query",
        json!({ "target": "here", "query": "delete from orders" }),
    )
    .await;
    assert_eq!(
        write.1,
        "REFUSED (sqlite here): \"delete\" can change data or the schema, and this target is read-only"
    );

    // Nothing of the route reaches the agent.
    let listed = call(&env, "list_targets", json!({})).await.1;
    assert!(listed.contains("\"name\": \"there\""), "{listed}");
    for text in [session_files(&s.world), listed, refused.1, write.1] {
        for part in ROUTE_PARTS.iter().chain(&["tunnel"]) {
            assert!(!text.contains(part), "{part} in {text}");
        }
    }
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_statement_stops_here_and_on_a_server_and_sqlite3_never_runs_for_it() {
    let block = json!(["delete ...", "regex(.*secret.*)"]);
    let s = sqlite(|file| {
        let mut allowed = allow();
        allowed.as_array_mut().expect("a list").push(json!("delete ..."));
        let mut server_block = block.clone();
        server_block
            .as_array_mut()
            .expect("a list")
            .push(json!("regex(.*DROP.*)"));
        json!([
            { "name": "here", "file": file, "allow": allowed, "readOnly": false, "block": block },
            there(&json!({ "block": server_block })),
        ])
    });
    let env = s.world.env.clone();
    let running = start_all(&s.world);
    ready(&running).await;
    let warned = logged(&s.world, "target_warn");
    assert!(
        warned.iter().any(|line| line.starts_with("there block[2]: ")),
        "{warned:?}"
    );
    let ran = (s.here.ran().len(), s.server.ran().len());
    for (name, query, n, rule) in [
        ("here", "DELETE FROM orders", 0, "delete ..."),
        ("here", "select 'secret'", 1, "regex(.*secret.*)"),
        ("there", "delete from orders", 0, "delete ..."),
        ("there", "select secret from t", 1, "regex(.*secret.*)"),
    ] {
        let got = call(&env, "sqlite_query", json!({ "target": name, "query": query })).await;
        let text = format!("REFUSED (sqlite {name}): blocked for this target by the rule block[{n}]: {rule}");
        assert_eq!(got, (true, text), "{query}");
    }
    assert_eq!((s.here.ran().len(), s.server.ran().len()), ran);
    let notes = std::fs::read_to_string(s.world.state("session/AGENT.md")).expect("the notes");
    for list in [
        "delete ...; regex(.*secret.*)",
        "delete ...; regex(.*secret.*); regex(.*DROP.*)",
    ] {
        let line = format!("- Blocked statements: {list} (refused whatever is allowed, and never sent to a reviewer)");
        assert_eq!(notes.split(&line).count(), 2, "{line}: {notes}");
    }
    stop(running).await;
    let short: Vec<Value> = s
        .world
        .log()
        .iter()
        .filter(|entry| entry["event"] == "call")
        .map(|entry| entry["short"].clone())
        .collect();
    assert_eq!(short, vec![json!("blocked"); 4]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_swapped_for_a_link_to_a_protected_path_is_refused_at_the_next_call() {
    let s = sqlite(|file| json!([{ "name": "here", "file": file, "allow": allow() }]));
    let env = s.world.env.clone();
    let running = start_all(&s.world);
    ready(&running).await;
    let asked = json!({ "target": "here", "query": "select 1" });
    assert_eq!(call(&env, "sqlite_query", asked.clone()).await, (false, answer("1")));
    let ran = s.here.ran().len();
    std::fs::remove_file(&s.file).expect("removed");
    std::os::unix::fs::symlink(s.world.state("session/session.json"), &s.file).expect("a link");
    assert_eq!(
        call(&env, "sqlite_query", asked).await,
        (
            true,
            "REFUSED (sqlite here): ksproxy's own files are off limits".to_owned()
        )
    );
    assert_eq!(s.here.ran().len(), ran);
    stop(running).await;
    let entry = s
        .world
        .log()
        .into_iter()
        .rfind(|entry| entry["event"] == "call")
        .expect("a call");
    assert_eq!(
        [&entry["decision"], &entry["reason"], &entry["short"]],
        [
            &json!("refused"),
            &json!("ksproxy's own files are off limits"),
            &json!("ksproxy files")
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_down_line_says_why_the_guard_refuses_a_file_and_up_comes_once_it_is_plain_again() {
    let mut s = sqlite(|file| json!([{ "name": "here", "file": file, "allow": allow() }]));
    s.world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    std::fs::create_dir_all(s.world.state("")).expect("the state folder");
    let inside = s.world.state("audit.db");
    std::fs::write(&inside, "x").expect("written");
    // With -v: the lines say why the target is down, and that it is back.
    let mut options = all();
    options.verbose = true;
    let running = run(&s.world.env, options, |host| host.limits.opening_ms = 600_000);
    ready(&running).await;
    let kept = format!("{}.kept", s.file);
    std::fs::rename(&s.file, &kept).expect("moved");
    std::os::unix::fs::symlink(&inside, &s.file).expect("a link");
    row(&running, "sqlt here DOWN ksproxy's own files are off limits").await;
    std::fs::remove_file(&s.file).expect("removed");
    std::fs::rename(&kept, &s.file).expect("moved back");
    row(&running, "sqlt here UP select 1 answers again").await;
    let err = running.err.text();
    assert!(!err.contains("did not answer"), "{err}");
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_on_a_server_that_the_time_limit_stops_says_so_and_its_run_ends() {
    let s = sqlite(|_| json!([there(&json!({}))]));
    let env = s.world.env.clone();
    let running = start_all(&s.world);
    ready(&running).await;
    s.server.answer("run.hold", "");
    let got = call(
        &env,
        "sqlite_query",
        json!({ "target": "there", "query": "select 1", "timeout_seconds": 1 }),
    )
    .await;
    assert_eq!(got, (true, "timed out after 1s".to_owned()));
    let pid = s.server.held().expect("it ran");
    until("the stopped sqlite3 to end", || ksp_base::session::pid_gone(pid)).await;
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn start_skips_a_server_without_sqlite3_an_old_one_and_a_file_inside_the_state_folder() {
    let s = sqlite(|_| json!([]));
    let inside = s.world.state("audit.db");
    let inventory = json!({ "targets": { "sqlite": [
        there(&json!({})), { "name": "mine", "file": inside, "allow": allow() },
    ] } });
    std::fs::write(
        s.world.folder.at("c/inventory.json"),
        ksp_base::js::stringify(&inventory),
    )
    .expect("written");
    std::fs::remove_file(&s.server.program).expect("removed");
    let (code, _, err) = start_all(&s.world).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert_eq!(
        logged(&s.world, "target_skipped"),
        [
            "there sqlite3 was not found on the server",
            "mine ksproxy's own files are off limits"
        ]
    );
    assert!(s.here.ran().is_empty(), "nothing ran for the file inside");

    let old = sqlite(|_| json!([there(&json!({}))]));
    old.server.answer("version.out", "3.31.1 2020-01-27 x\n");
    let (code, _, err) = start_all(&old.world).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert_eq!(
        logged(&old.world, "target_skipped"),
        ["there sqlite3 3.37 or later is needed for -safe (found 3.31.1)"]
    );
    assert_eq!(old.server.ran().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_is_links_to_or_holds_an_extra_ca_file_is_refused_also_after_a_swap() {
    let s = sqlite(|_| json!([]));
    let plain = s.file.clone();
    let ca = s.world.folder.at("ca.pem");
    let flag_ca = s.world.folder.at("certs/flag.pem");
    let flag_link = s.world.folder.at("flag-link.db");
    let linked = s.world.folder.at("linked.db");
    // A folder that holds an extra CA file.
    let certs = s.world.folder.at("certs");
    // Two made-up certificates of the tests of ksp-base.
    let cases = ksp_base::js::parse(include_str!("../../base/tests/certificates/cases.json")).expect("JSON");
    let mut pems = cases
        .as_array()
        .into_iter()
        .flatten()
        .filter(|case| case["result"].as_array().is_some_and(|list| !list.is_empty()))
        .filter_map(|case| case["result"][0]["pem"].as_str());
    let first = pems.next().expect("a certificate");
    std::fs::write(&ca, first).expect("written");
    let second = pems.find(|pem| *pem != first).expect("another");
    std::fs::create_dir_all(&certs).expect("made");
    std::fs::write(&flag_ca, second).expect("written");
    std::os::unix::fs::symlink(&flag_ca, &flag_link).expect("a link");
    std::os::unix::fs::symlink(&ca, &linked).expect("a link");
    let inventory = json!({ "extraCaFiles": [ca], "targets": { "sqlite": [
        { "name": "plain", "file": plain, "allow": allow() },
        { "name": "same", "file": ca, "allow": allow() },
        { "name": "linked", "file": linked, "allow": allow() },
        { "name": "certs", "file": certs, "allow": allow() },
        { "name": "flagca", "file": flag_ca, "allow": allow() },
        { "name": "flaglink", "file": flag_link, "allow": allow() },
    ] } });
    std::fs::write(
        s.world.folder.at("c/inventory.json"),
        ksp_base::js::stringify(&inventory),
    )
    .expect("written");
    let env = s.world.env.clone();
    let flag = CaFile {
        written: flag_ca.clone(),
        path: flag_ca.clone(),
    };
    let running = run(&s.world.env, all(), |host| {
        host.limits.opening_ms = 600_000;
        host.extra_ca_files = vec![flag];
    });
    ready(&running).await;
    let skipped = logged(&s.world, "target_skipped");
    let names: Vec<&str> = skipped.iter().filter_map(|line| line.split(' ').next()).collect();
    assert_eq!(names, ["same", "linked", "certs", "flagca", "flaglink"], "{skipped:?}");
    assert!(skipped.iter().all(|line| line.ends_with("off limits")), "{skipped:?}");
    std::fs::remove_file(&plain).expect("removed");
    std::os::unix::fs::symlink(&ca, &plain).expect("a link");
    let (is_error, text) = call(&env, "sqlite_query", json!({ "target": "plain", "query": "select 1" })).await;
    assert!(is_error && text.ends_with("off limits"), "{text}");
    std::fs::remove_file(&plain).expect("removed");
    std::os::unix::fs::symlink(&flag_ca, &plain).expect("a link");
    let (is_error, text) = call(&env, "sqlite_query", json!({ "target": "plain", "query": "select 1" })).await;
    assert!(is_error && text.ends_with("off limits"), "{text}");
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_sqlite_targets_is_that_of_node() {
    let side = || {
        sqlite(|file| {
            json!([
                { "name": "here", "file": file, "allow": allow(), "block": ["regex(.*secret.*)"] },
                there(&json!({})),
                { "name": "gone", "file": format!("{file}.gone"), "allow": [] },
            ])
        })
    };
    let (ours, theirs) = (side(), side());
    let call = |name: &str, query: &str| Call {
        kind: "sqlite",
        name: name.to_owned(),
        input: json!({ "query": query }),
    };
    let script = Script {
        format: None,
        calls: vec![
            call("here", "select 1"),
            call("there", "select count(*) from orders"),
            call("here", "select 'secret'"),
            call("there", "delete from orders"),
        ],
        reconnects: ["here", "there"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours.world, &theirs.world, &script).await;
}
