//! The ports of the owner: the selection of test/owner-ports.test.js, test/owner-ports-start.test.js and
//! test/portforward-flag.test.js, through start itself where the JavaScript runs it, with the stand-in ssh in stream
//! mode. The usage errors of the command line are of the commands.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/relay.rs"]
mod relay;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

use ksp_base::traits::Boxed;
use ksp_base::{Env, js};
use ksp_inventory::select::Item;
use ksp_start::reconnect_cli::{Reconnect, reconnect_command};
use ksp_start::routes::routes_of;
use ksp_start::start::StartOptions;
use ksp_start::targets::{Named, Picker, Selection, choose_targets, chosen_names};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, launch, plain};

#[test]
fn relay_process() {
    relay::relay();
}

const NO_LOCAL_PORT: &str = "portforward \"billing-pg\" has no localPort, so it opens with the target that uses it";

fn admin() -> Value {
    json!({"name": "admin-ui", "to": "db1.example.com:5433", "host": "bastion1", "localPort": 15433,
        "description": "the admin page"})
}

fn jumped() -> Value {
    json!({"name": "jump-ui", "to": "db1.example.com:5434", "host": "bastion1", "jumps": ["ssh ops@192.0.2.10"],
        "localPort": 15434})
}

fn plain_entry() -> Value {
    json!({"name": "billing-pg", "to": "db1.example.com:5432", "host": "bastion1"})
}

fn pg(forward: &str) -> Value {
    json!({"name": "billing-db", "portforward": forward, "database": "billing", "user": "agent_ro",
        "passwordEnv": "PG_PW", "allow": ["select ..."]})
}

fn inventory_of(value: &Value) -> ksp_inventory::inventory::Inventory {
    let world = World::new(value);
    ksp_start::targets::load_project(&ksp_kinds::all(), None, &world.env)
        .ok()
        .expect("an inventory")
}

fn three() -> ksp_inventory::inventory::Inventory {
    inventory_of(&json!({"portforwards": {"ssh": [admin(), plain_entry(), jumped()]}, "postgres": [pg("admin-ui")]}))
}

fn named(ports: &[&str], kinds: &[(&str, &[&str])]) -> Named {
    let owned = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    Named {
        kinds: kinds
            .iter()
            .map(|(key, names)| ((*key).to_owned(), owned(names)))
            .collect::<BTreeMap<_, _>>(),
        ports: (!ports.is_empty()).then(|| owned(ports)),
    }
}

fn ports_of(selection: &Selection) -> Vec<&str> {
    selection.ports.iter().map(|port| port.name.as_str()).collect()
}

fn targets_of(selection: &Selection) -> Vec<String> {
    selection
        .targets
        .iter()
        .map(|(_, target)| js::to_text(&target["name"]))
        .collect()
}

// The title of a question and its items with their hints.
type Asked = (String, Vec<(String, String)>);

// The picker that gives these answers and notes what it was asked.
#[derive(Default)]
struct Scripted {
    answers: Mutex<VecDeque<Option<Vec<usize>>>>,
    asked: Mutex<Vec<Asked>>,
}

impl Scripted {
    fn new(answers: &[Option<&[usize]>]) -> Scripted {
        Scripted {
            answers: Mutex::new(answers.iter().map(|a| a.map(<[usize]>::to_vec)).collect()),
            asked: Mutex::default(),
        }
    }
}

impl Picker for Scripted {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let items = items
            .iter()
            .map(|i| (i.label.clone(), i.hint.clone().unwrap_or_default()))
            .collect();
        self.asked.lock().unwrap().push((title.into(), items));
        let answer = self.answers.lock().unwrap().pop_front().flatten();
        Box::pin(async move { Ok(answer) })
    }
}

async fn choose(
    inventory: &ksp_inventory::inventory::Inventory,
    all: bool,
    named: &Named,
    picker: Option<&dyn Picker>,
) -> Result<Selection, String> {
    choose_targets(&ksp_kinds::all(), inventory, all, named, picker).await
}

#[tokio::test]
async fn all_takes_the_ports_the_flags_none_and_the_picker_has_a_group_of_them() {
    let inventory = three();
    let all = choose(&inventory, true, &Named::default(), None).await.expect("all");
    assert_eq!(ports_of(&all), ["admin-ui", "jump-ui"]);
    let chosen: Vec<String> = chosen_names(None, &all).into_iter().map(|n| n.target).collect();
    assert_eq!(chosen, ["billing-db", "admin-ui", "jump-ui"]);
    let routes: Vec<String> = routes_of(&ksp_kinds::all(), &inventory, &all)
        .into_iter()
        .map(|r| r.0)
        .collect();
    assert_eq!(
        routes,
        ["postgres:billing-db", "portforward:admin-ui", "portforward:jump-ui"]
    );

    let flags = choose(&inventory, false, &named(&[], &[("postgres", &["billing-db"])]), None)
        .await
        .expect("flags");
    assert!(flags.ports.is_empty());
    let jump = choose(&inventory, false, &named(&["jump-ui"], &[]), None)
        .await
        .expect("named");
    assert_eq!((ports_of(&jump), targets_of(&jump)), (vec!["jump-ui"], Vec::new()));
    let unknown = choose(&inventory, false, &named(&["nope"], &[]), None).await;
    let text = "unknown portforward target \"nope\"; known portforward targets: admin-ui, jump-ui";
    assert_eq!(unknown.err().as_deref(), Some(text));
    let no_port = choose(&inventory, false, &named(&["billing-pg"], &[]), None).await;
    assert_eq!(no_port.err().as_deref(), Some(NO_LOCAL_PORT));

    let picker = Scripted::new(&[Some(&[0, 1]), Some(&[0]), Some(&[1])]);
    let picked = choose(&inventory, false, &Named::default(), Some(&picker))
        .await
        .expect("picked");
    let asked = picker.asked.lock().unwrap().clone();
    let titles: Vec<&str> = asked.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Which kinds of proxy?",
            "Which postgres targets?",
            "Which ports for yourself?"
        ]
    );
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        asked[0].1,
        [
            pair("postgres", "1 postgres target(s)"),
            pair("portforward", "2 port(s)")
        ]
    );
    assert_eq!(asked[2].1, [pair("admin-ui", "the admin page"), pair("jump-ui", "")]);
    assert!(
        !format!("{:?}", asked[2].1).contains("bastion1"),
        "the picker never shows the address of a port"
    );
    assert_eq!(
        (ports_of(&picked), targets_of(&picked)),
        (vec!["jump-ui"], vec!["billing-db".to_owned()])
    );

    // The description of a port is cleaned and cut as that of a target is.
    let mut loud = admin();
    loud["description"] = format!("\u{1b}[2Jred\u{202e}\nline {}", "x".repeat(400)).into();
    let loud = inventory_of(&json!({"portforwards": {"ssh": [loud]}}));
    let picker = Scripted::new(&[Some(&[0])]);
    choose(&loud, false, &Named::default(), Some(&picker))
        .await
        .expect("picked");
    let hint = picker.asked.lock().unwrap()[0].1[0].1.clone();
    assert!(!hint.chars().any(|c| c.is_control() || c == '\u{202e}'), "{hint:?}");
    assert!(!hint.is_empty() && hint.chars().count() < 200, "{hint:?}");

    let cancelled = choose(&inventory, false, &Named::default(), Some(&Scripted::new(&[None])))
        .await
        .expect("cancelled");
    assert!(cancelled.ports.is_empty());
    let only = inventory_of(&json!({"portforwards": {"ssh": [admin()]}}));
    let picker = Scripted::new(&[Some(&[0])]);
    let one = choose(&only, false, &Named::default(), Some(&picker))
        .await
        .expect("one");
    assert_eq!(picker.asked.lock().unwrap()[0].0, "Which ports for yourself?");
    assert_eq!(ports_of(&one), ["admin-ui"]);
}

#[tokio::test]
async fn named_ports_open_alone_or_beside_the_flags_and_all_takes_every_one() {
    let inventory = three();
    let none = Scripted::default();
    let alone = choose(&inventory, false, &named(&["jump-ui", "admin-ui"], &[]), Some(&none))
        .await
        .expect("alone");
    assert_eq!(
        (ports_of(&alone), targets_of(&alone)),
        (vec!["admin-ui", "jump-ui"], Vec::new())
    );
    let flags = named(&["admin-ui"], &[("postgres", &["billing-db"])]);
    let both = choose(&inventory, false, &flags, Some(&none)).await.expect("both");
    assert_eq!(
        (ports_of(&both), targets_of(&both)),
        (vec!["admin-ui"], vec!["billing-db".to_owned()])
    );
    // With --all every name is taken: a wrong one is not looked at.
    let wrong = named(&["nope"], &[("postgres", &["nope"])]);
    let all = choose(&inventory, true, &wrong, Some(&none)).await.expect("all");
    assert_eq!(ports_of(&all), ["admin-ui", "jump-ui"]);
    assert!(none.asked.lock().unwrap().is_empty(), "no picker with --portforward");
}

#[tokio::test]
async fn a_wrong_name_is_refused_and_a_start_without_a_terminal_names_the_flag() {
    let inventory = three();
    let unknown = choose(&inventory, false, &named(&["admin-ui", "nope"], &[]), None).await;
    let text = "unknown portforward target \"nope\"; known portforward targets: admin-ui, jump-ui";
    assert_eq!(unknown.err().as_deref(), Some(text));
    let flags = named(&["admin-ui", "billing-pg"], &[("postgres", &["billing-db"])]);
    assert_eq!(
        choose(&inventory, false, &flags, None).await.err().as_deref(),
        Some(NO_LOCAL_PORT)
    );
    let with = choose(&inventory, false, &Named::default(), None).await;
    let text =
        "no targets selected: use --ssh, --kube, --local, --pg, --portforward or --all when not running in a terminal";
    assert_eq!(with.err().as_deref(), Some(text));
    let without = inventory_of(&json!({"portforwards": {"ssh": [plain_entry()]}, "postgres": [pg("billing-pg")]}));
    let text = "no targets selected: use --ssh, --kube, --local, --pg or --all when not running in a terminal";
    assert_eq!(
        choose(&without, false, &Named::default(), None).await.err().as_deref(),
        Some(text)
    );
}

fn ports(count: usize) -> Vec<u16> {
    let held: Vec<_> = (0..count)
        .map(|_| TcpListener::bind("127.0.0.1:0").expect("a port"))
        .collect();
    held.iter()
        .map(|l| l.local_addr().expect("its address").port())
        .collect()
}

// The service behind the streams: each line PING is answered with PONG.
fn service() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    // It ends with the test program.
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.expect("a connection");
            std::thread::spawn(move || {
                let lines = BufReader::new(socket.try_clone().expect("the socket")).lines();
                for _ in lines.map_while(Result::ok) {
                    if socket.write_all(b"PONG\n").is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

fn connect(port: u16) -> std::io::Result<TcpStream> {
    let socket = TcpStream::connect(("127.0.0.1", port))?;
    socket.set_read_timeout(Some(std::time::Duration::from_secs(20)))?;
    Ok(socket)
}

fn ping(socket: &mut TcpStream) -> String {
    socket.write_all(b"PING\n").expect("written");
    let mut answer = [0; 5];
    socket.read_exact(&mut answer).expect("an answer");
    String::from_utf8_lossy(&answer).into_owned()
}

// The other end closed it.
fn closed(socket: &mut TcpStream) -> bool {
    matches!(socket.read(&mut [0; 16]), Ok(0) | Err(_))
}

const VAR: &str = "OWN_START_PG_PASSWORD";

struct Streams {
    world: World,
    env: Env,
}

fn streams(inventory: &Value) -> Streams {
    let mut world = World::new(inventory);
    world.env = world.folder.env_with_streams(service(), relay::SCRIPT);
    let env = env_of(
        &world,
        &[
            (VAR, "own-S3CR3T-51c0de-unmistakable"),
            ("KSPROXY_HEALTH_MS", "600000"),
            ("HOME", world.folder.path()),
        ],
    );
    Streams { world, env }
}

fn options(all: bool, named: Named) -> StartOptions {
    StartOptions {
        all,
        named,
        ..StartOptions::default()
    }
}

fn started(env: &Env, all: bool, named: Named) -> Term {
    launch(env, options(all, named), plain(), |_, _| {})
}

// The row of the table with this kind, status and name, as its words after them.
fn row(err: &str, kind: &str, status: &str, name: &str) -> String {
    err.lines()
        .find_map(|line| {
            let mut words = line.split(' ').filter(|w| !w.is_empty());
            let head = [words.next()?, words.next()?, words.next()?];
            (head == [kind, status, name]).then(|| words.collect::<Vec<_>>().join(" "))
        })
        .unwrap_or_else(|| panic!("no row {kind} {status} {name}\n{err}"))
}

fn has_row(err: &str, kind: &str, status: &str, name: &str) -> bool {
    err.lines().any(|line| {
        line.split(' ')
            .filter(|w| !w.is_empty())
            .take(3)
            .eq([kind, status, name])
    })
}

fn audit(world: &World) -> Vec<Value> {
    world.log()
}

async fn reconnect(env: &Env, name: &str) -> (i32, String, String) {
    let (io, out, err) = support::kept();
    let rest = [name.to_owned()];
    let taken = Reconnect {
        project: None,
        named: false,
        rest: &rest,
    };
    let code = reconnect_command(&ksp_kinds::all(), taken, env, &io)
        .await
        .expect("no usage error");
    (code, out.text(), err.text())
}

#[tokio::test(flavor = "multi_thread")]
async fn all_opens_the_ports_below_the_targets_and_the_agent_never_sees_them() {
    let [admin_port, jump_port] = ports(2)[..] else {
        panic!("two ports")
    };
    let inventory = json!({
        "portforwards": {"ssh": [
            {"name": "admin-ui", "to": "db1.example.com:5433", "host": "bastion1", "localPort": admin_port,
                "description": "the admin page"},
            {"name": "jump-ui", "to": "db1.example.com:5434", "host": "bastion1",
                "jumps": ["ssh -i .ssh/app_key opsuser@192.0.2.10"], "localPort": jump_port},
        ]},
        "postgres": [{"name": "billing-db", "portforward": "admin-ui", "database": "billing", "user": "agent_ro",
            "passwordEnv": VAR, "allow": ["select ..."]}],
    });
    let s = streams(&inventory);
    // The stand-in client of postgres answers the check of the open.
    let mut env = s.env.clone();
    env.insert(
        "KSPROXY_PSQL".into(),
        s.world.folder.script("psql", "#!/bin/sh\necho 1\n"),
    );
    let run = started(&env, true, Named::default());
    run.shows("Leave this running").await;
    let err = run.err.text();
    assert!(!err.contains("SKIPPED"), "{err}");
    let up = |kind: &str, name: &str| {
        err.lines()
            .position(|l| l.split(' ').filter(|w| !w.is_empty()).take(3).eq([kind, "UP", name]))
    };
    assert!(
        up("pg", "billing-db").is_some() && up("fwd", "admin-ui") > up("pg", "billing-db"),
        "{err}"
    );
    assert_eq!(row(&err, "fwd", "OPENING", "admin-ui"), "the admin page");
    assert_eq!(
        row(&err, "fwd", "UP", "admin-ui"),
        format!("the admin page 127.0.0.1:{admin_port}")
    );
    assert_eq!(row(&err, "fwd", "UP", "jump-ui"), format!("127.0.0.1:{jump_port}"));
    // A port with a localPort is what the owner chose: nothing is said about it.
    assert!(
        !err.contains("open to every program") && !err.contains("bind no agent"),
        "{err}"
    );
    assert!(err.contains("\n\n1 target: 1 up; 2 ports: 2 up\n\n"), "{err}");
    // Every row keeps its columns, and no row of a port shows its route or its address.
    let lines: Vec<&str> = err.lines().collect();
    let header = lines.iter().position(|l| l.starts_with("KIND ")).expect("the header");
    let end = lines
        .iter()
        .position(|l| *l == "1 target: 1 up; 2 ports: 2 up")
        .expect("the counts")
        - 1;
    let at = lines[header].find("NAME").expect("NAME");
    for line in &lines[header..end] {
        let name = line[at..].split(' ').next().unwrap_or_default();
        assert!(["NAME", "billing-db", "admin-ui", "jump-ui"].contains(&name), "{line}");
    }
    let rows: Vec<&&str> = lines.iter().filter(|l| l.starts_with("fwd ")).collect();
    assert_eq!(rows.len(), 4, "{err}");
    for line in rows {
        for part in ["bastion1", "db1", "app_key", "opsuser", "192.0.2.10"] {
            assert!(!line.contains(part), "{line}");
        }
    }

    // The port works without any call.
    let calls = audit(&s.world).iter().filter(|e| e.get("tool").is_some()).count();
    let mut socket = connect(admin_port).expect("the port");
    assert_eq!(ping(&mut socket), "PONG\n");
    drop(socket);
    assert_eq!(
        audit(&s.world).iter().filter(|e| e.get("tool").is_some()).count(),
        calls
    );
    // Through jumps two connections at once; a third is closed at once.
    let mut first = connect(jump_port).expect("the port");
    let mut second = connect(jump_port).expect("the port");
    assert_eq!(
        (ping(&mut first), ping(&mut second)),
        ("PONG\n".to_owned(), "PONG\n".to_owned())
    );
    let mut third = connect(jump_port).expect("the port");
    assert!(closed(&mut third));
    drop((first, second));

    // The log: the size of each connection, never what was sent.
    let of_admin = || {
        audit(&s.world)
            .into_iter()
            .find(|e| e["event"] == "forward_connection" && e["target"] == "admin-ui")
    };
    run.until("the log entry of the connection", |_| of_admin().is_some())
        .await;
    let entry = of_admin().expect("the entry");
    let mut keys: Vec<&str> = entry
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["bytesIn", "bytesOut", "event", "kind", "ms", "target", "ts"]);
    assert_eq!((&entry["bytesIn"], &entry["bytesOut"]), (&json!(5), &json!(5)));
    assert!(!format!("{:?}", audit(&s.world)).contains("PING"));

    let session = s.world.session().expect("a session");
    let forwards = json!([{"name": "admin-ui", "description": "the admin page", "state": "up"},
        {"name": "jump-ui", "description": "", "state": "up"}]);
    assert_eq!(session["forwards"], forwards);
    assert_eq!(session["forwardPorts"], json!([admin_port, jump_port]));
    let agent = std::fs::read_to_string(s.world.state("session/AGENT.md")).expect("AGENT.md");
    for part in [
        "admin-ui".to_owned(),
        "jump-ui".into(),
        admin_port.to_string(),
        jump_port.to_string(),
    ] {
        assert!(!agent.contains(&part), "{part} in {agent}");
    }

    // ksproxy reconnect of a port: closed and opened again.
    let (code, out, err) = reconnect(&env, "admin-ui").await;
    assert_eq!(
        (code, out),
        (0, format!("fwd admin-ui UP on 127.0.0.1:{admin_port}\n")),
        "{err}"
    );
    let mut later = connect(admin_port).expect("the port");
    assert_eq!(ping(&mut later), "PONG\n");
    drop(later);
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(connect(admin_port).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_with_only_ports_starts_and_one_taken_is_skipped() {
    let port = ports(1)[0];
    let s = streams(&json!({"portforwards": {"ssh": [
        {"name": "admin-ui", "to": "db1.example.com:5433", "host": "bastion1", "localPort": port}]}}));
    let run = started(&s.env, false, named(&["admin-ui"], &[]));
    run.shows("Leave this running").await;
    let err = run.err.text();
    assert!(has_row(&err, "fwd", "OPENING", "admin-ui"), "{err}");
    assert!(err.contains("\n\n1 port: 1 up\n\n"), "{err}");
    let mut socket = connect(port).expect("the port");
    assert_eq!(ping(&mut socket), "PONG\n");
    drop(socket);
    assert_eq!(run.stop().await.0, Ok(0));

    let busy = TcpListener::bind(("127.0.0.1", port)).expect("the port is free again");
    let (code, _, err) = started(&s.env, true, Named::default()).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(
        row(&err, "fwd", "SKIPPED", "admin-ui"),
        format!("port {port} could not be opened: EADDRINUSE")
    );
    assert!(err.contains("nothing could be opened"), "{err}");
    drop(busy);
    let empty = Named {
        kinds: BTreeMap::new(),
        ports: Some(Vec::new()),
    };
    let (code, _, err) = started(&s.env, false, empty).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("nothing selected"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_named_port_opens_alone_with_no_target_and_beside_the_flag_of_a_kind() {
    let [admin_port, other_port] = ports(2)[..] else {
        panic!("two ports")
    };
    let s = streams(&json!({
        "portforwards": {"ssh": [
            {"name": "admin-ui", "to": "db1.example.com:5433", "host": "bastion1", "localPort": admin_port},
            {"name": "other-ui", "to": "db1.example.com:5434", "host": "bastion1", "localPort": other_port},
        ]},
        "postgres": [{"name": "billing-db", "portforward": "admin-ui", "database": "billing", "user": "agent_ro",
            "passwordEnv": VAR, "allow": ["select ..."]}],
    }));
    let mut env = s.env.clone();
    env.insert(
        "KSPROXY_PSQL".into(),
        s.world.folder.script("psql", "#!/bin/sh\necho 1\n"),
    );
    let alone = started(&env, false, named(&["admin-ui"], &[]));
    alone.shows("Leave this running").await;
    let err = alone.err.text();
    assert_eq!(row(&err, "fwd", "UP", "admin-ui"), format!("127.0.0.1:{admin_port}"));
    assert!(!err.contains("other-ui") && !err.contains("billing-db"), "{err}");
    let mut socket = connect(admin_port).expect("the port");
    assert_eq!(ping(&mut socket), "PONG\n");
    drop(socket);
    assert!(connect(other_port).is_err());
    let session = s.world.session().expect("a session");
    assert_eq!(
        session["forwards"],
        json!([{"name": "admin-ui", "description": "", "state": "up"}])
    );
    assert_eq!(alone.stop().await.0, Ok(0));

    let both = started(&env, false, named(&["other-ui"], &[("postgres", &["billing-db"])]));
    both.shows("Leave this running").await;
    let err = both.err.text();
    assert_eq!(row(&err, "pg", "UP", "billing-db"), "1 rule");
    assert_eq!(row(&err, "fwd", "UP", "other-ui"), format!("127.0.0.1:{other_port}"));
    assert!(
        !has_row(&err, "fwd", "UP", "admin-ui") && !has_row(&err, "fwd", "OPENING", "admin-ui"),
        "{err}"
    );
    assert_eq!(both.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_port_name_or_one_without_a_local_port_stops_start_before_a_session() {
    let world = World::new(&json!({"portforwards": {"ssh": [
        {"name": "admin-ui", "to": "db1.example.com:5433", "host": "bastion1", "localPort": 15433},
        {"name": "billing-pg", "to": "db1.example.com:5432", "host": "bastion1"}]}}));
    let env = env_of(&world, &[]);
    let (code, _, err) = started(&env, false, named(&["admin-ui", "nope", "other"], &[]))
        .ended()
        .await;
    assert_eq!(code, Ok(1));
    assert_eq!(
        err,
        "unknown portforward target \"nope\"; known portforward targets: admin-ui\n"
    );
    let (code, _, err) = started(&env, false, named(&["admin-ui", "billing-pg"], &[]))
        .ended()
        .await;
    assert_eq!(code, Ok(1));
    assert_eq!(
        err,
        "portforward \"billing-pg\" has no localPort, so it opens with the target that uses it\n"
    );
    assert!(
        !std::path::Path::new(&world.state("session")).exists(),
        "no session was made"
    );
}

fn projects(list: &[(&str, Value)], extra: &[(&str, &str)]) -> Streams {
    let mut s = streams(&json!({}));
    for (name, inventory) in list {
        term::project(&s.world, name, inventory);
    }
    s.env.extend(
        extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    s.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    s
}

fn every(env: &Env) -> Term {
    let projects = [None, Some("ops"), Some("shop")];
    term::launch_many(
        env,
        &projects,
        true,
        options(true, Named::default()),
        plain(),
        |_, _| {},
    )
}

fn entry(name: &str, local: u16) -> Value {
    json!({"name": name, "to": "db1.example.com:5433", "host": "bastion1", "localPort": local})
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ports_of_every_project_are_rows_of_one_table_which_stays_as_it_is() {
    let [admin_port, ops_port, busy_port] = ports(3)[..] else {
        panic!("three ports")
    };
    let mut admin = entry("admin-ui", admin_port);
    admin["description"] = "the admin page".into();
    admin["host"] = "bastion2".into();
    let shop = json!({
        "portforwards": {"ssh": [admin, {"name": "billing-pg", "to": "db1.example.com:5432", "host": "bastion1"}]},
        "postgres": [{"name": "billing-db", "portforward": "billing-pg", "database": "billing", "user": "agent_ro",
            "passwordEnv": VAR, "description": "Billing", "allow": ["select ..."]}],
    });
    let ops = json!({"portforwards": {"ssh": [entry("ops-ui", ops_port), entry("busy-ui", busy_port)]}});
    let mut s = projects(&[("shop", shop), ("ops", ops)], &[]);
    s.env.insert(
        "KSPROXY_PSQL".into(),
        s.world.folder.script("psql", "#!/bin/sh\necho 1\n"),
    );
    let fail_once = s.world.folder.at("fail-once");
    // The next check of the route through bastion2 fails once.
    let ssh = s.env["KSPROXY_SSH"].clone();
    let wrapper = format!(
        "#!/bin/sh\nfor last; do :; done\ncase \"$*\" in *'-O check'*) [ \"$last\" = bastion2 ] && rm '{fail_once}' 2>/dev/null \\\n  && exit 255 ;; esac\nexec '{ssh}' \"$@\"\n"
    );
    s.env
        .insert("KSPROXY_SSH".into(), s.world.folder.script("ssh-once", &wrapper));
    let busy = TcpListener::bind(("127.0.0.1", busy_port)).expect("the port");
    let run = every(&s.env);
    for name in ["shop", "ops"] {
        run.shows(&format!("[{name}] Leave this running")).await;
    }
    let opened = run.err.text();
    let left: Vec<&str> = opened.lines().filter(|l| l.ends_with("left out")).collect();
    assert_eq!(left, ["[default] nothing to open: left out"], "{opened}");
    assert_eq!(
        row(&opened, "fwd", "UP", "shop/admin-ui"),
        format!("the admin page 127.0.0.1:{admin_port}")
    );
    assert_eq!(row(&opened, "fwd", "UP", "ops/ops-ui"), format!("127.0.0.1:{ops_port}"));
    let why = format!("port {busy_port} could not be opened: EADDRINUSE");
    assert_eq!(row(&opened, "fwd", "SKIPPED", "ops/busy-ui"), why);
    let summary = "1 target: 1 up; 3 ports: 2 up, 1 skipped";
    assert_eq!(opened.matches(&format!("\n\n{summary}\n\n")).count(), 1, "{opened}");
    let table = |text: &str| -> Vec<String> {
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.iter().position(|l| l.starts_with("KIND ")).expect("the header");
        let end = lines.iter().position(|l| *l == summary).expect("the counts") - 1;
        lines[start..end].iter().map(|l| (*l).to_owned()).collect()
    };
    // One header, and the name and the last column begin at the same place in every row.
    let before = table(&opened);
    let at = before[0].find("NAME").expect("NAME");
    let last = before[0].find("ALLOWED").expect("ALLOWED");
    for line in &before[1..] {
        assert!(
            line[at..].starts_with("shop/") || line[at..].starts_with("ops/"),
            "{line}"
        );
        if line.len() > last {
            assert!(line[..last].ends_with("  ") && !line[last..].starts_with(' '), "{line}");
        }
    }
    for line in &before {
        assert!(
            ["bastion", "db1", "5432", "5433"]
                .iter()
                .all(|part| !line.contains(part)),
            "{line}"
        );
    }
    assert_eq!(ping(&mut connect(ops_port).expect("the port")), "PONG\n");

    // The health round: the port goes down, and comes back. Both are log lines after the table.
    std::fs::write(&fail_once, "bastion2").expect("written");
    let said = |term: &Term, status: &str, end: &str| {
        let text = term.err.text();
        text.lines()
            .any(|l| l.contains("fwd   shop/admin-ui") && l.contains(status) && l.ends_with(end))
    };
    run.until("the port to come back", |term| {
        said(term, " UP ", "its route answers again")
    })
    .await;
    let gone = "its route does not answer: if it stays down, run ksproxy reconnect admin-ui or ksproxy start again";
    assert!(said(&run, " DOWN ", gone), "{}", run.err.text());
    assert!(
        run.err.text().starts_with(&opened),
        "nothing of the table was written again"
    );
    assert_eq!(table(&run.err.text()), before);
    assert_eq!(run.stop().await.0, Ok(0));
    drop(busy);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_with_only_ports_that_ends_on_its_own_stops_the_others() {
    let port = ports(1)[0];
    let ops = json!({"portforwards": {"ssh": [entry("ops-ui", port)]}});
    let shop = json!({"http": [{"name": "api", "baseUrl": "https://api.example.com/", "allow": ["GET /x"]}]});
    let s = projects(&[("ops", ops), ("shop", shop)], &[]);
    let run = every(&s.env);
    // Once the port is up, the session folder of ops cannot be written.
    let blocked = s.world.state("p/ops/session/mcp.json/x");
    run.err.on_write(Box::new(move |text, _| {
        if text
            .lines()
            .any(|l| l.starts_with("fwd ") && l.contains(" UP ") && l.contains("ops/ops-ui"))
        {
            std::fs::create_dir_all(&blocked).expect("the folder");
        }
        Ok(())
    }));
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let closing = |name: &str, end: &str| {
        err.lines()
            .any(|l| l.contains(&format!("--    {name} ")) && l.contains("CLOSING ") && l.contains(end))
    };
    assert!(
        closing("ops", " error: E") && closing("shop", "another project stopped"),
        "{err}"
    );
    assert!(!err.contains("[ops] nothing to open: left out"), "{err}");
}
