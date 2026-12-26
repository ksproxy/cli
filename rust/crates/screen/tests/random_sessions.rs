//! Whole random sessions of the program `ksproxy start -i` beside Node: each on a terminal of its own, with the
//! same keys, pastes, resizes and reconnects, and made-up agents that call through `ksproxy mcp`. The screens are
//! compared after each quiet moment, and what the terminal holds after the end.
//!
//! It runs only when it is asked for, since a session takes some seconds:
//!
//!     cargo build -p ksproxy
//!     KSC_PROGRAM=$PWD/target/debug/ksproxy KSC_SESSIONS=100 KSC_SEED=1 cargo test -p ksp-screen --test random_sessions
//!
//! A session that differs is printed with its seed and its steps, and the test fails at the end. The same seed gives the
//! same steps again.

// openpty, the settings and the size of a terminal, and the controlling terminal of a child are libc's.
#![allow(unsafe_code)]

#[path = "beside/mod.rs"]
mod beside;
#[path = "beside/vt.rs"]
mod vt;

use std::fs::{self, File};
use std::io::{BufRead, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, ChildStdin, Stdio};
use std::time::{Duration, Instant};

use beside::{Session, Version, World, lock, masked, modes, node};
use ksp_base::{exec, js, started};
use serde_json::{Value, json};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const DEADLINE: Duration = Duration::from_secs(60);
// Longer than the wait of the follower of the log, so that a row that a call wrote has come.
const QUIET: Duration = Duration::from_millis(1600);

// The numbers of one session: the same seed, the same session.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % limit
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

#[derive(Debug, Clone)]
enum Step {
    Keys(String),
    Call(usize, &'static str, &'static str),
    Release,
    Reconnect(&'static str),
    Reviewed(&'static str),
    Resize(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Secret,
    Projects,
}

// How a session ends.
#[derive(Debug, Clone, Copy)]
enum Ending {
    CtrlC,
    Signal(i32),
    Quit,
}

const COMMANDS: [&str; 7] = [
    "uptime",
    "df -h",
    "cat /nonexistent",
    "fail",
    "rm -rf x",
    "hold one",
    "uptime -p",
];
const SIZES: [(usize, usize); 8] = [
    (100, 24),
    (80, 14),
    (60, 12),
    (130, 30),
    (40, 10),
    (20, 8),
    (90, 6),
    (100, 40),
];

// The keys of a step. In a search only signs that no id of a call holds: ids differ from run to run.
fn key(dice: &mut Dice, kind: Kind, searching: &mut bool) -> String {
    const NAMED: [&str; 10] = [
        "\x1b[A", "\x1b[B", "\x1b[C", "\x1b[5~", "\x1b[6~", "\x1b[H", "\x1b[F", "\r", "\x1b", "\x7f",
    ];
    const PLAIN: [&str; 20] = [
        "q", "n", "v", "/", "t", "c", "a", "h", "g", "r", "y", "s", "u", " ", "Y", "x", "p", "?", "?", "?",
    ];
    const TYPED: [&str; 8] = ["u", "p", "t", "o", "m", "w", "s", " "];
    if dice.below(12) == 0 {
        let text: String = (0..dice.below(6)).map(|_| *dice.pick(&TYPED)).collect();
        return format!("\x1b[200~{text}\x1b[201~");
    }
    let chosen = match dice.below(10) {
        0..=2 => (*dice.pick(&NAMED)).to_owned(),
        3 => "\x1b[A".to_owned(),
        4 if kind != Kind::Projects => "\t".to_owned(),
        // The id of a row differs: the input of one is only opened and left.
        5 if dice.below(3) == 0 => "/#".to_owned(),
        _ if *searching => (*dice.pick(&TYPED)).to_owned(),
        6 if !*searching => "f".to_owned(),
        _ => (*dice.pick(&PLAIN)).to_owned(),
    };
    match chosen.as_str() {
        "/" | "/#" => *searching = true,
        "\r" | "\x1b" => *searching = false,
        _ => {}
    }
    chosen
}

fn steps(dice: &mut Dice, kind: Kind) -> (Vec<Step>, Ending) {
    let mut searching = false;
    let count = 8 + dice.below(20);
    let steps = (0..count)
        .map(|_| match dice.below(20) {
            0..=2 => {
                let project = if kind == Kind::Projects { dice.below(2) } else { 0 };
                let server = if project == 1 {
                    "shop1"
                } else {
                    *dice.pick(&["web1", "web2"])
                };
                Step::Call(project, server, dice.pick(&COMMANDS))
            }
            3 => Step::Release,
            4 => {
                let (columns, mut rows) = *dice.pick(&SIZES);
                // A low window shows a part of the table, and moves the cursor that is restored at the end onto a line of
                // the start: with two projects both differ from run to run.
                if kind == Kind::Projects {
                    rows = rows.max(40);
                }
                Step::Resize(columns, rows)
            }
            5 if kind != Kind::Projects && dice.below(2) == 0 => Step::Reconnect(dice.pick(&["web1", "web2", "web9"])),
            6 if dice.below(2) == 0 => Step::Reviewed(dice.pick(&["web1", "web2"])),
            _ => Step::Keys(key(dice, kind, &mut searching)),
        })
        .collect();
    let ending = match dice.below(8) {
        0..=3 => Ending::CtrlC,
        4 => Ending::Signal(libc::SIGINT),
        5 => Ending::Signal(libc::SIGTERM),
        6 => Ending::Signal(libc::SIGHUP),
        _ => Ending::Quit,
    };
    (steps, ending)
}

fn inventory(kind: Kind) -> Value {
    let server = |name: &str, description: &str| {
        json!({ "name": name, "host": format!("{name}.example.com"), "description": description,
            "allow": ["uptime", "uptime -p", "df -h", "cat *", "fail", "hold *"], "block": ["rm *"] })
    };
    let mut inventory = json!({ "targets": { "ssh": [server("web1", "the front"), server("web2", "")] } });
    if kind == Kind::Secret {
        inventory["targets"]["http"] = json!([{ "name": "api", "baseUrl": "http://127.0.0.1:1/", "allow": ["GET /x"],
            "credentials": { "token": { "from": "secret", "key": "API_TOKEN" } } }]);
    }
    inventory
}

fn world(name: &str, kind: Kind) -> World {
    let mut world = World::new(name, &inventory(kind), kind == Kind::Projects);
    let bin = world.dir.join("bin");
    fs::create_dir_all(&bin).expect("a folder");
    let hold = bin.join("hold");
    // A call that runs until the driver lets it go.
    started::spawn_alone(|| {
        let mut out = File::create(&hold).expect("the program");
        out.write_all(b"#!/bin/sh\nwhile [ ! -e \"${0%/*}/go\" ]; do sleep 0.05; done\necho held \"$1\"\n")
            .expect("written");
        out.set_permissions(fs::Permissions::from_mode(0o755))
            .expect("runnable");
    });
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    world.env.insert("PATH".to_owned(), path);
    world.env.insert("KSPROXY_FAKE_SHELL".to_owned(), "1".to_owned());
    world
}

fn program_of(version: Version) -> (String, Vec<String>) {
    match version {
        Version::Node => (node().expect("node"), vec![format!("{ROOT}/bin/ksproxy.js")]),
        Version::Rust => (std::env::var("KSC_PROGRAM").expect("the program"), Vec::new()),
    }
}

// An agent: a `ksproxy mcp` that the driver writes calls to.
struct Agent {
    child: Child,
    input: Option<ChildStdin>,
    answers: std::sync::mpsc::Receiver<String>,
    calls: u64,
    // A call of this agent runs until the driver lets it go.
    held: bool,
}

impl Agent {
    fn new(version: Version, world: &World, project: Option<&str>) -> Agent {
        let (program, mut args) = program_of(version);
        args.push("mcp".to_owned());
        args.extend(
            project
                .iter()
                .flat_map(|name| ["--project".to_owned(), (*name).to_owned()]),
        );
        let mut command = exec::command(&program, &world.env);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = started::spawn_alone(|| command.spawn()).expect("the agent");
        let out = child.stdout.take().expect("its answers");
        let (told, answers) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                told.send(line).ok();
            }
        });
        let input = child.stdin.take();
        let mut agent = Agent {
            child,
            input,
            answers,
            calls: 1,
            held: false,
        };
        agent.send(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "a", "version": "1"}}}));
        agent.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        agent.answered(1);
        agent
    }

    // Waits for the answer of this request: so that the calls of a session come in one order in both versions.
    fn answered(&mut self, id: u64) {
        let started = Instant::now();
        while let Some(left) = DEADLINE.checked_sub(started.elapsed()) {
            let line = self.answers.recv_timeout(left).expect("an answer");
            if js::parse(&line).is_ok_and(|answer| answer["id"] == id) {
                return;
            }
        }
        panic!("no answer to request {id}");
    }

    fn send(&mut self, message: &Value) {
        let input = self.input.as_mut().expect("open");
        writeln!(input, "{}", js::stringify(message)).expect("a request");
    }

    // `let_go`: the driver has let the held calls go.
    fn call(&mut self, server: &str, command: &str, let_go: bool) {
        self.calls += 1;
        let id = self.calls;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "ssh_exec", "arguments": {"server": server, "command": command}}}));
        // A held call answers once it is let go, and the calls of its agent after it wait for it.
        self.held |= command.starts_with("hold") && !let_go;
        if !self.held {
            self.answered(id);
        }
    }

    fn release(&mut self) {
        if std::mem::take(&mut self.held) {
            self.answered(self.calls);
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        // Its input ends, and it ends with it.
        self.input = None;
        let started = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

// One version of a session.
struct Side {
    version: Version,
    // The agents end before the program does.
    agents: Vec<Agent>,
    session: Session,
    world: World,
}

// Also of a session that is given up: a held call would run on for ever.
impl Drop for Side {
    fn drop(&mut self) {
        fs::write(self.world.dir.join("bin/go"), "").ok();
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Side {
    fn open(version: Version, name: &str, kind: Kind) -> Side {
        let letter = if version == Version::Node { "n" } else { "r" };
        let world = world(&format!("{name}-{letter}"), kind);
        let flag = if kind == Kind::Projects {
            "--all-projects"
        } else {
            "--all"
        };
        let session = Session::start(version, &world, flag);
        Side {
            version,
            agents: Vec::new(),
            session,
            world,
        }
    }

    fn do_step(&mut self, step: &Step) {
        match step {
            Step::Keys(keys) => self.session.press(keys),
            Step::Call(project, server, command) => {
                let let_go = self.world.dir.join("bin/go").exists();
                self.agents[*project].call(server, command, let_go);
            }
            Step::Release => {
                fs::write(self.world.dir.join("bin/go"), "").expect("let go");
                self.agents.iter_mut().for_each(Agent::release);
            }
            Step::Reconnect(target) => {
                let (program, mut args) = program_of(self.version);
                args.extend(["reconnect".to_owned(), (*target).to_owned()]);
                let mut command = exec::command(&program, &self.world.env);
                command
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                let mut child = started::spawn_alone(|| command.spawn()).expect("reconnect");
                let started = Instant::now();
                while matches!(child.try_wait(), Ok(None)) && started.elapsed() < DEADLINE {
                    std::thread::sleep(Duration::from_millis(20));
                }
                child.kill().ok();
                child.wait().ok();
            }
            Step::Reviewed(target) => {
                let entry = json!({"ts": "2026-01-02T03:04:05.000Z", "kind": "ssh", "target": target,
                    "decision": "allowed", "callId": "4444444444444444", "command": "uptime", "exitCode": 0,
                    "durationMs": 3, "review": {"reason": "looks fine", "certainty": "sure"}});
                let mut log = fs::OpenOptions::new()
                    .append(true)
                    .open(self.world.file("s/logs/audit.log"))
                    .expect("the log");
                writeln!(log, "{}", js::stringify(&entry)).expect("the entry");
            }
            Step::Resize(columns, rows) => self.session.resize(*columns, *rows),
        }
    }

    fn ended(&mut self) -> bool {
        matches!(self.session.child.try_wait(), Ok(Some(_)))
    }

    fn quiet(&mut self, long: Duration) -> bool {
        self.session.look();
        self.ended() || lock(&self.session.written).last.elapsed() >= long
    }

    // The screen, with what differs from run to run masked.
    // `whole`: of the normal screen all that it got, for what comes in another order from run to run.
    fn picture(&mut self, whole: bool) -> Vec<String> {
        let dir = self
            .world
            .dir
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        let ids = self.call_ids();
        let vt = &self.session.vt;
        let screen = if whole && !vt.alternate {
            vt.normal_text()
        } else {
            vt.screen()
        };
        screen.iter().map(|line| mask(line, &dir, &ids)).collect()
    }

    // The callId of each entry of the logs of this side.
    fn call_ids(&self) -> Vec<String> {
        let logs = ["s/logs/audit.log", "s/p/shop/logs/audit.log"];
        let text = logs.map(|log| fs::read_to_string(self.world.file(log)).unwrap_or_default());
        let entries = text
            .iter()
            .flat_map(|log| log.lines())
            .filter_map(|line| js::parse(line).ok());
        entries
            .filter_map(|entry| entry["callId"].as_str().map(str::to_owned))
            .collect()
    }
}

// The signs of a line that take a place, with where each is in the line: not the marks of the looks, `«…»`.
fn placed(line: &str) -> Vec<(usize, char)> {
    let mut inside = false;
    let shown = line.char_indices().filter(|&(_, sign)| {
        let mark = inside || sign == '«';
        inside = mark && sign != '»';
        !mark
    });
    shown.collect()
}

// The `#` that stands for an id, which is as wide in both versions, with the blanks that keep the width of the line.
fn hidden_id(run: &str) -> String {
    format!("#{}", " ".repeat(run.len() - 1))
}

// The same for a measured value, which may be wider in one version: after two or more blanks it is aligned to the right,
// and its `#` stands at the right end of its places.
fn hidden_value(out: &str, run: &str) -> String {
    let blanks = placed(out).iter().rev().take_while(|(_, sign)| *sign == ' ').count();
    match blanks >= 2 {
        true => format!("{}#", " ".repeat(run.len() - 1)),
        false => hidden_id(run),
    }
}

// What a box left of the id of a call: 1 to 7 signs at place 2 of a row, before the side or a corner of the box. Only
// signs that begin an id of this side's own log are one.
fn without_cut_id(line: &str, ids: &[String]) -> String {
    let signs = placed(line);
    let run: String = signs
        .iter()
        .skip(2)
        .map(|(_, sign)| *sign)
        .take_while(char::is_ascii_hexdigit)
        .collect();
    let boxed = signs.get(2 + run.len()).is_some_and(|(_, sign)| "│╭╰".contains(*sign));
    if !(1..=7).contains(&run.len()) || !boxed || !ids.iter().any(|id| id.starts_with(&run)) {
        return line.to_owned();
    }
    let (from, to) = (signs[2].0, signs[1 + run.len()].0 + 1);
    format!("{}{}{}", &line[..from], hidden_id(&run), &line[to..])
}

// Ids of calls, times, durations, sizes of outputs, process ids and the folder of the run. `ids`: the callId of each
// entry of the logs of this side.
fn mask(line: &str, dir: &str, ids: &[String]) -> String {
    let same = format!("{}X", &dir[..dir.len() - 1]);
    let line = without_cut_id(&masked(&line.replace(dir, &same)), ids);
    let mut out = String::new();
    let mut run = String::new();
    let mut rest = line.chars().peekable();
    let end_run = |run: &mut String, out: &mut String, next: Option<char>| {
        let id = run.len() >= 8 && run.chars().all(|c| c.is_ascii_hexdigit());
        let cut = next == Some('…') && run.chars().all(|c| c.is_ascii_hexdigit());
        let number = run.chars().next().is_some_and(|c| c.is_ascii_digit());
        let measured = number && (run.ends_with('s') || run.ends_with('B') || next == Some('…'));
        if !run.is_empty() && measured {
            let stands = hidden_value(out, run);
            out.push_str(&stands);
        } else if !run.is_empty() && (id || cut) {
            out.push_str(&hidden_id(run));
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    while let Some(c) = rest.next() {
        let dotted = c == '.' && !run.is_empty() && rest.peek().is_some_and(char::is_ascii_digit);
        if c.is_ascii_alphanumeric() || dotted {
            run.push(c);
        } else {
            end_run(&mut run, &mut out, Some(c));
            out.push(c);
        }
    }
    end_run(&mut run, &mut out, None);
    out
}

#[test]
fn a_mask_keeps_the_width_and_hides_only_what_differs() {
    let ids = ["1a2b3c4d5e6f7a8b".to_owned()];
    let line = |text: &str| mask(text, "/tmp/kscb-1-r1-n", &ids);
    assert_eq!(line("> 1a2b3│ rule"), "> #    │ rule");
    assert_eq!(line("«2 »  1«»╭─"), "«2 »  #«»╭─");
    assert_eq!(line("  1a2b3c4╰──"), "  #      ╰──");
    // Not the start of an id of this log, not at place 2, not before a box.
    assert_eq!(line("  9f│"), "  9f│");
    assert_eq!(line("   1a│"), "   1a│");
    assert_eq!(line("  1a2 x"), "  1a2 x");
    // A value that is aligned to the right, and one that is not.
    assert_eq!(line("ok   12ms  10B│"), "ok      #    #│");
    assert_eq!(line("ok 1.5s after"), "ok #    after");
    assert_eq!(line("> 1a2b3c4d  12:00:00"), "> #         tt:tt:tt");
}

// Waits until neither version writes any more.
fn settle(sides: &mut [Side; 2], long: Duration) {
    let started = Instant::now();
    loop {
        let [node, rust] = sides;
        // The step before may not have been drawn yet: a follower of a log reads only twice a second.
        if node.quiet(long) & rust.quiet(long) && started.elapsed() >= long {
            return;
        }
        assert!(started.elapsed() < DEADLINE, "never quiet");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// Both pictures, when they differ also after a longer wait: a slow drawing is no difference.
fn differ(sides: &mut [Side; 2], sorted: bool) -> Option<(Vec<String>, Vec<String>)> {
    let take = |sides: &mut [Side; 2]| {
        let mut both = {
            let [node, rust] = &mut *sides;
            (node.picture(sorted), rust.picture(sorted))
        };
        if sorted {
            // The lines that each start prints on the normal screen come as each gets on. The rows of the table of the
            // full screen are compared in their order.
            for (screen, side) in [&mut both.0, &mut both.1].into_iter().zip(sides.iter()) {
                if !side.session.vt.alternate {
                    screen.sort();
                }
            }
        }
        both
    };
    for wait in [QUIET, Duration::from_secs(3), Duration::from_secs(6)] {
        settle(sides, wait);
        let (node, rust) = take(sides);
        if node == rust {
            return None;
        }
    }
    Some(take(sides))
}

// What the terminal holds after the end, and how it is set.
type Flags = (bool, bool, bool, bool);

fn after(side: &mut Side, sorted: bool) -> (Vec<String>, Flags, Option<Flags>, i32) {
    let code = side.session.end();
    let dir = side
        .world
        .dir
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    let ids = side.call_ids();
    let vt = &side.session.vt;
    let mut normal: Vec<String> = vt.normal_text().iter().map(|line| mask(line, &dir, &ids)).collect();
    if sorted {
        normal.sort();
    }
    let shown = (vt.alternate, vt.cursor_shown, vt.wrap, vt.paste);
    (normal, shown, modes(&side.session.side), code)
}

// One session; the text of the first difference.
fn session(seed: u64) -> Option<String> {
    let mut dice = Dice(seed.wrapping_mul(2654435761));
    let kind = *dice.pick(&[Kind::Plain, Kind::Plain, Kind::Secret, Kind::Projects]);
    let (steps, ending) = steps(&mut dice, kind);
    let name = format!("r{seed}");
    let mut sides = [
        Side::open(Version::Node, &name, kind),
        Side::open(Version::Rust, &name, kind),
    ];
    let sorted = kind == Kind::Projects;
    let told = |at: &str, node: &[String], rust: &[String]| {
        let done = format!("{steps:?}");
        Some(format!(
            "seed {seed} ({kind:?}, {ending:?}) {at}\nsteps: {done}\n--- Node\n{}\n--- Rust\n{}",
            node.join("\n"),
            rust.join("\n")
        ))
    };
    for side in &mut sides {
        if kind == Kind::Secret {
            side.session.until("API_TOKEN for api (hidden, Enter to skip):");
            side.session.press("\r");
        }
        side.session.until("following");
        side.agents.push(Agent::new(side.version, &side.world, None));
        if kind == Kind::Projects {
            side.agents.push(Agent::new(side.version, &side.world, Some("shop")));
        }
    }
    if let Some((node, rust)) = differ(&mut sides, sorted) {
        return told("at the start", &node, &rust);
    }
    for (at, step) in steps.iter().enumerate() {
        for side in &mut sides {
            side.do_step(step);
        }
        let different = differ(&mut sides, sorted);
        // To see how a session came to differ.
        if std::env::var_os("KSC_TRACE").is_some() {
            let [node, rust] = &mut sides;
            println!(
                "after step {at} {step:?}\n--- Node\n{}\n--- Rust\n{}",
                node.picture(false).join("\n"),
                rust.picture(false).join("\n")
            );
        }
        if let Some((node, rust)) = different {
            return told(&format!("after step {at} {step:?}"), &node, &rust);
        }
        let gone = [sides[0].ended(), sides[1].ended()];
        if gone[0] != gone[1] {
            return told(
                &format!("after step {at}: ended {gone:?}"),
                &sides[0].picture(false),
                &sides[1].picture(false),
            );
        }
        if gone[0] {
            break;
        }
    }
    // A call that still runs would hold the end.
    for side in &mut sides {
        fs::write(side.world.dir.join("bin/go"), "").expect("let go");
    }
    if differ(&mut sides, sorted).is_some() {
        let (node, rust) = (sides[0].picture(false), sides[1].picture(false));
        return told("after the calls ended", &node, &rust);
    }
    for side in &mut sides {
        if side.ended() {
            continue;
        }
        match ending {
            Ending::CtrlC => side.session.press("\x03"),
            Ending::Signal(signal) => side.session.signal(signal),
            Ending::Quit => {
                // Out of whatever takes the keys, then q and y.
                for keys in ["\x1b", "\x1b", "\x1b", "q", "y"] {
                    side.session.press(keys);
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    }
    let [node, rust] = &mut sides;
    let node = after(node, sorted);
    let rust = after(rust, sorted);
    if node != rust {
        let at = format!(
            "at the end: modes, settings and exit {:?} / {:?}",
            (node.1, node.2, node.3),
            (rust.1, rust.2, rust.3)
        );
        return told(&at, &node.0, &rust.0);
    }
    None
}

#[test]
fn random_sessions() {
    let number = |name: &str| std::env::var(name).ok().and_then(|value| value.parse::<u64>().ok());
    let Some(count) = number("KSC_SESSIONS") else {
        eprintln!("random_sessions: set KSC_SESSIONS and KSC_PROGRAM to run it");
        return;
    };
    assert!(node().is_some(), "Node 24 and src/");
    assert!(std::env::var_os("KSC_PROGRAM").is_some(), "KSC_PROGRAM");
    let first = number("KSC_SEED").unwrap_or(1);
    let mut differences = Vec::new();
    for seed in first..first + count {
        let done = std::panic::catch_unwind(|| session(seed));
        let found = done.unwrap_or_else(|_| Some(format!("seed {seed}: the driver gave up, see above")));
        match found {
            Some(difference) => {
                println!("DIFFERS seed {seed}\n{difference}\n");
                differences.push(seed);
            }
            None => println!("same seed {seed}"),
        }
    }
    assert!(
        differences.is_empty(),
        "{} of {count} sessions differ: {differences:?}",
        differences.len()
    );
}
