//! `start -i` beside Node 0.32.0: each version on a real terminal of its own, with the same keys, and what both show is
//! compared cell by cell. `ksproxy` in Rust has no command line yet, so a process of this test does what `commands` does
//! for `start -i`. Without Node 24 on the machine, or without src/, nothing is compared.

// openpty, the settings and the size of a terminal, and the controlling terminal of a child are libc's.
#![allow(unsafe_code)]

#[path = "beside/mod.rs"]
mod beside;
#[path = "beside/vt.rs"]
mod vt;

use std::fs;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use beside::{Session, Version, World, Written, lock, masked, modes, node};
use ksp_base::{Env, exec, js};
use serde_json::{Value, json};

#[derive(Debug, PartialEq)]
enum Seen {
    Picture(Vec<String>),
    Modes(bool, bool, bool, bool, bool),
    Settings((bool, bool, bool, bool)),
    Exit(i32),
    Events(Vec<String>),
}
// What one version showed, in order.
struct Run<'w> {
    world: &'w World,
    session: Session,
    seen: Vec<(String, Seen)>,
}

impl Run<'_> {
    fn until(&mut self, text: &str) {
        self.session.until(text);
    }

    fn press(&mut self, keys: &str, text: &str) {
        self.session.press(keys);
        self.session.until(text);
    }

    // The screen as it is now.
    fn picture(&mut self, name: &str) {
        let screen = self.session.vt.screen().iter().map(|line| masked(line)).collect();
        self.seen.push((name.to_owned(), Seen::Picture(screen)));
    }

    // The rows of the table of the last picture, in the order of their text: with several projects the order in which
    // `start` hands the targets to the screen is that of its starts.
    fn sorted(&mut self) {
        if let Some((_, Seen::Picture(rows))) = self.seen.last_mut()
            && let Some(table) = rows.get_mut(2..5)
        {
            table.sort();
        }
    }

    // All lines of the end, in the order of their text.
    fn sorted_end(&mut self) {
        let end = self.seen.iter_mut().find(|(what, _)| what == "the end");
        if let Some((_, Seen::Picture(lines))) = end {
            lines.sort();
        }
    }

    // A line that a call writes to the log while start runs.
    fn call(&self, entry: &Value) {
        self.call_of("", entry);
    }

    fn call_of(&self, project: &str, entry: &Value) {
        let mut log = fs::OpenOptions::new()
            .append(true)
            .open(self.world.file(&format!("s/{project}logs/audit.log")))
            .expect("the log");
        writeln!(log, "{}", js::stringify(entry)).expect("the entry");
    }

    fn events(&self) -> Vec<String> {
        let text = fs::read_to_string(self.world.file("s/logs/audit.log")).unwrap_or_default();
        text.lines()
            .filter_map(|line| js::parse(line).ok())
            .map(|entry| {
                let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
                format!("{} {} {}", text("event"), text("target"), text("reason"))
            })
            .collect()
    }

    // The end: what the terminal shows then, and its modes.
    fn ended(&mut self) {
        let code = self.session.end();
        let vt = &self.session.vt;
        let normal = vt.normal_text().iter().map(|line| masked(line)).collect();
        let shown = Seen::Modes(vt.alternate, vt.cursor_shown, vt.wrap, vt.paste, vt.unknown.is_empty());
        self.seen.push(("the end".to_owned(), Seen::Picture(normal)));
        self.seen.push(("the modes at the end".to_owned(), shown));
        self.seen.push((
            "the settings at the end".to_owned(),
            Seen::Settings(modes(&self.session.side)),
        ));
        self.seen.push(("the exit code".to_owned(), Seen::Exit(code)));
    }
}

// Runs the same steps with each version and compares what they showed.
fn beside(name: &str, inventory: &Value, shop: bool, steps: impl Fn(&mut Run)) {
    beside_with(name, inventory, shop, &[], steps);
}

// As `beside`, with more words on the command line.
fn beside_with(name: &str, inventory: &Value, shop: bool, words: &'static [&'static str], steps: impl Fn(&mut Run)) {
    if node().is_none() {
        eprintln!("{name}: no Node 24 here, or no src/: nothing to compare with");
        return;
    }
    let flag = if shop { "--all-projects" } else { "--all" };
    let seen = |version| {
        let mut world = World::new(name, inventory, shop);
        world.words = words;
        let session = Session::start(version, &world, flag);
        let mut run = Run {
            world: &world,
            session,
            seen: Vec::new(),
        };
        steps(&mut run);
        std::mem::take(&mut run.seen)
    };
    let node = seen(Version::Node);
    let rust = seen(Version::Rust);
    for ((what, node), (_, rust)) in node.iter().zip(&rust) {
        match (node, rust) {
            (Seen::Picture(node), Seen::Picture(rust)) => {
                assert_eq!(rust.join("\n"), node.join("\n"), "{name}: {what}");
            }
            _ => assert_eq!(rust, node, "{name}: {what}"),
        }
    }
    assert_eq!(node.len(), rust.len(), "{name}");
}

fn two_servers() -> Value {
    json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
        { "name": "web2", "host": "web2.example.com", "allow": ["uptime", "df -h"], "block": ["rm *"] }
    ] } })
}

fn call(call_id: &str, more: Value) -> Value {
    let mut entry = json!({"ts": "2026-01-02T03:04:05.000Z", "kind": "ssh", "target": "web1",
        "decision": "allowed", "callId": call_id, "command": "uptime"});
    let into = entry.as_object_mut().expect("an object");
    into.extend(more.as_object().expect("an object").clone());
    entry
}

fn done(call_id: &str) -> Value {
    call(
        call_id,
        json!({"exitCode": 0, "durationMs": 400, "stdoutBytes": 10, "stderrBytes": 0}),
    )
}

const C1: &str = "1111111111111111";
const C2: &str = "2222222222222222";

#[test]
fn a_reconnect_with_r() {
    beside("reconnect", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.picture("the open screen");
        run.press("\tr", "web1 is up: reconnect? y/n");
        run.picture("the question");
        run.press("y", "2 targets: 2 up");
        run.until("REOPEN");
        run.picture("after the reconnect");
        run.press("\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn a_password_question_over_the_screen() {
    let inventory = json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }],
        "http": [{ "name": "api", "baseUrl": "http://127.0.0.1:1/", "allow": ["GET /x"],
            "credentials": { "token": { "from": "secret", "key": "API_TOKEN" } } }]
    } });
    beside("secret", &inventory, false, |run| {
        run.until("API_TOKEN for api (hidden, Enter to skip):");
        run.press("\r", "1 skipped");
        run.press("\t\u{1b}[B?", "type the missing secret");
        run.picture("the skipped target");
        run.press("s", "API_TOKEN (typed hidden):");
        run.picture("the question of the secret");
        run.press("t0ken-value\r", "passphrase");
        run.picture("the question of the passphrase");
        run.press("one long passphrase\r", "passphrase");
        run.picture("the passphrase again");
        run.press("one long passphrase\r", "2 targets: 2 up");
        run.picture("after the secret");
        run.press("q", "stop ksproxy and close every target? y/n");
        run.picture("the question to stop");
        run.press("y", "CLOSING");
        run.ended();
    });
}

#[test]
fn a_box_open_at_the_end() {
    beside("box", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.press("\tv", "allow:");
        run.picture("the box of a target");
        run.session.signal(libc::SIGTERM);
        run.until("CLOSING");
        run.ended();
    });
}

#[test]
fn a_stop_at_each_view() {
    let views: [(&str, &str, &str); 8] = [
        ("log", "", "following"),
        ("table", "\t", "t hide table"),
        ("search", "/web", " / web"),
        ("id", "/#11", " /# 11"),
        ("row", "v", "status:"),
        ("confirm", "q", "y/n"),
        ("page", "a", "a or Esc close"),
        ("hidden", "t", "following"),
    ];
    for (name, keys, shows) in views {
        for how in ["ctrl-c", "sigint", "sighup"] {
            // A stop by each way at each view would take long: each view takes two ways.
            if (how == "sighup") == (name.len() % 2 == 0) {
                continue;
            }
            beside(&format!("{name}-{how}"), &two_servers(), false, |run| {
                run.until("2 targets: 2 up");
                run.call(&done(C1));
                run.until("uptime");
                run.press(keys, shows);
                run.picture("the view");
                match how {
                    "ctrl-c" => run.session.press("\u{3}"),
                    "sigint" => run.session.signal(libc::SIGINT),
                    _ => run.session.signal(libc::SIGHUP),
                }
                run.until("CLOSING");
                run.ended();
            });
        }
    }
}

#[test]
fn a_resize_while_calls_run() {
    beside("resize", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.call(&call(C1, json!({"event": "call_start"})));
        run.until("STARTED");
        run.picture("a call that runs");
        run.session.resize(60, 14);
        // Each size is waited for by what only its own drawing has: the old one, cut by the terminal, lacks it.
        run.until("f follow  tab  t");
        run.picture("small");
        run.call(&call(
            C2,
            json!({"event": "call_start", "command": "df -h", "target": "web2"}),
        ));
        run.until("22222222");
        run.call(&done(C1));
        run.until("0.4s");
        run.picture("one call ended");
        run.session.resize(130, 30);
        run.until("t hide table  ? more  q quit");
        run.picture("wide");
        run.session.resize(20, 8);
        // The ellipsis is of the new drawing: the old one, cut by the terminal itself, has none.
        run.until("default  …");
        run.picture("narrow");
        run.session.resize(100, 24);
        // The narrow drawing ends in "following" too: these words are only of a new one. A key before it would be
        // answered at the old width, which cuts "CLOSING" off.
        run.until("t hide table  ? more  q quit");
        run.press("\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn two_projects() {
    beside("projects", &two_servers(), true, |run| {
        run.until("3 targets: 3 up");
        // The rows of the table are compared as a set: see `sorted`.
        run.picture("both projects");
        run.sorted();
        let entry = json!({"ts": "2026-01-02T03:04:05.000Z", "kind": "ssh", "target": "shop1", "decision": "allowed",
            "callId": C1, "command": "ls", "exitCode": 0, "durationMs": 7});
        run.call_of("p/shop/", &entry);
        run.until("shop/shop1");
        run.picture("a call of the project");
        run.sorted();
        // Without the table, whose rows the box would cut and whose order differs from run to run.
        run.press("tv", "status:");
        run.picture("the box of a call of the project");
        run.sorted();
        run.press("va", "a or Esc close");
        run.picture("the box to connect of two projects");
        run.sorted();
        run.press("\u{1b}", "3 targets");
        run.press("qy", "CLOSING");
        run.ended();
        // The starts of the projects print as each gets on, which differs from run to run.
        run.sorted_end();
    });
}

#[test]
fn the_box_of_a() {
    beside("page", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.press("a", "a or Esc close");
        run.picture("the box");
        run.call(&done(C1));
        run.press("xc", "a or Esc close");
        run.picture("the box while a row came");
        run.press("\u{1b}", "uptime");
        run.picture("back");
        run.press("a", "a or Esc close");
        run.session.resize(130, 12);
        run.until("↑↓ PgUp PgDn scroll · a");
        run.picture("a box that scrolls");
        run.press("\u{1b}[F", "of 9");
        run.picture("its end");
        run.press("\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn the_box_of_a_call_with_its_rule() {
    beside("rule", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        let history = fs::read_to_string(run.world.file("s/logs/rules.jsonl")).expect("the history of the rules");
        let version = history
            .lines()
            .filter_map(|line| js::parse(line).ok())
            .find(|record| record["name"] == "web2")
            .map(|record| record["rulesVersion"].clone())
            .expect("a version of web2");
        let refused = call(
            C2,
            json!({"target": "web2", "command": "rm -rf /srv", "decision": "refused",
            "reason": "blocked by rule rm *", "ruleAt": "block[0]", "rulesVersion": version}),
        );
        let allowed = call(
            C1,
            json!({"target": "web2", "command": "df -h", "exitCode": 0, "durationMs": 5,
            "ruleAt": "allow[1]", "rulesVersion": version, "review": {"reason": "looks fine"}}),
        );
        run.call(&allowed);
        run.call(&refused);
        run.until("DENIED");
        run.picture("the rows");
        run.press("v", "status: DENIED");
        run.picture("the box of the refused call");
        run.press("v\u{1b}[Av", "status: ok");
        run.picture("the box of the allowed call");
        run.press("v\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn a_terminal_that_is_closed() {
    beside("closed", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.press("\tv", "allow:");
        // The test side of the terminal goes: the kernel sends SIGHUP and the input ends.
        lock(&run.session.written).last = Instant::now();
        drop(run.session.own.take());
        run.session.written = Arc::new(Mutex::new(Written {
            bytes: Vec::new(),
            last: Instant::now(),
        }));
        let code = run.session.end();
        run.seen.push(("the exit code".to_owned(), Seen::Exit(code)));
        let events = run.events();
        run.seen.push(("the log".to_owned(), Seen::Events(events)));
    });
}

#[test]
fn the_box_of_a_with_view() {
    // The process of the page is the program itself: the test as the program has none.
    if std::env::var_os("KSC_PROGRAM").is_none() {
        // Straight to the descriptor, so that a passing test says it too: rust/tools/compared.sh fails on this line.
        std::io::Write::write_all(
            &mut std::io::stderr(),
            b"beside Node: skipped: the_box_of_a_with_view, KSC_PROGRAM is not set\n",
        )
        .ok();
        return;
    }
    beside_with("view", &two_servers(), false, &["--view"], |run| {
        run.until("2 targets: 2 up");
        run.press("a", "a or Esc close");
        run.picture("the box with the address");
        // The page ends on its own: its process is the one child of this start that stays.
        let pid = run.session.child.id().to_string();
        let env: Env = std::env::vars().collect();
        let killed = exec::command("pkill", &env)
            .args(["-9", "-P", &pid])
            .status()
            .expect("pkill");
        assert!(killed.success(), "no page process");
        std::thread::sleep(std::time::Duration::from_secs(1));
        run.until("ended");
        run.picture("the box after the page ended");
        run.press("\u{3}", "CLOSING");
        run.ended();
    });
}
