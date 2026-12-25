//! Random steps (keys, pastes, rows, resizes, questions) given to the controller here and to that of the Node version
//! (tests/keys.mjs), with the rows of both compared after each step. Without Node 24 or later, or without src/, nothing
//! is compared. More sessions, or one again: `KSC_SEQUENCES=5000 KSC_SEED=1 cargo test -p ksp-screen beside`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use ksp_base::exec;

use super::*;
use crate::history::Earlier;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const BEGAN: i64 = 1_790_000_000_000;

fn node() -> Option<String> {
    let named = std::env::var("KSC_NODE").ok();
    let found = named
        .into_iter()
        .chain(["/opt/node24/bin/node".to_owned(), "node".to_owned()])
        .find(|node| {
            let env: Env = std::env::vars().collect();
            let version = exec::command(node, &env).arg("--version").output();
            version.is_ok_and(|out| out.stdout.starts_with(b"v24.") || out.stdout.starts_with(b"v26."))
        });
    found.filter(|_| std::fs::metadata(format!("{ROOT}/src/cli.js")).is_ok())
}

struct Node {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Node {
    fn start(node: &str) -> Node {
        let env: Env = std::env::vars().collect();
        let mut child = exec::command(node, &env)
            .arg(format!("{}/tests/keys.mjs", env!("CARGO_MANIFEST_DIR")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("node");
        let input = child.stdin.take().expect("its input");
        let output = BufReader::new(child.stdout.take().expect("its output"));
        Node { child, input, output }
    }

    fn step(&mut self, step: &Value) -> Value {
        writeln!(self.input, "{step}").expect("a step");
        let mut line = String::new();
        self.output.read_line(&mut line).expect("a reply");
        js::parse(&line).unwrap_or_else(|e| panic!("no reply of node to {step}: {e}"))
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % limit
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }

    fn text(&mut self, most: usize, pieces: &[&str]) -> String {
        let count = self.below(most + 1);
        (0..count).map(|_| self.pick(pieces)).collect()
    }
}

const ODD: [&str; 28] = [
    "a",
    "b",
    " ",
    "web1",
    "uptime",
    "3f",
    "é",
    "e\u{301}",
    "中",
    "文",
    "한",
    "Ａ",
    "😀",
    "🧪",
    "\u{2764}\u{fe0f}",
    "\u{200d}",
    "\u{fe0f}",
    "İ",
    "Σ",
    "─",
    "│",
    "…",
    "\u{a0}",
    "\u{3000}",
    "\t",
    "\r",
    "\u{1b}[31m",
    "\u{202e}",
];
const COLUMNS: [usize; 22] = [
    10, 11, 14, 19, 20, 21, 24, 30, 40, 47, 60, 69, 70, 76, 77, 79, 80, 100, 101, 120, 200, 300,
];
const ROWS: [usize; 18] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 16, 20, 23, 24, 40, 60];
// Every label with a logo, `cmd`, labels of own kinds, and labels that no kind can have, of odd widths.
const KINDS: [&str; 27] = [
    "ssh",
    "kube",
    "loc",
    "http",
    "es",
    "mq",
    "pg",
    "my",
    "sqlt",
    "ora",
    "cass",
    "ms",
    "rds",
    "mgo",
    "kfk",
    "mcp",
    "fwd",
    "cmd",
    "db-1",
    "x",
    "kubernetes",
    "中",
    "Ａ中",
    "k\u{2764}\u{fe0f}",
    "e\u{301}",
    "",
    "a-very-long-kind",
];

fn size(dice: &mut Dice) -> (usize, usize) {
    let columns = if dice.chance(70) {
        COLUMNS[dice.below(COLUMNS.len())]
    } else {
        10 + dice.below(291)
    };
    let rows = if dice.chance(80) {
        ROWS[dice.below(ROWS.len())]
    } else {
        1 + dice.below(60)
    };
    (columns, rows)
}

fn name(dice: &mut Dice) -> String {
    match dice.below(5) {
        0 => dice.text(30, &ODD),
        _ => format!("web{}", dice.below(70)),
    }
}

fn call_entry(dice: &mut Dice, ts: i64) -> Value {
    let mut entry = object(
        json!({"ts": ksp_base::time::iso_string(ts), "event": "call", "kind": dice.pick(&KINDS),
        "target": format!("web{}", dice.below(8)), "decision": "allowed", "exitCode": 0, "durationMs": dice.below(90000),
        "command": dice.text(20, &ODD),
        "callId": format!("{}{:07x}00000000", dice.pick(&["3", "8", "a"]), dice.below(1 << 20))}),
    );
    match dice.below(6) {
        0 => {
            entry.insert("decision".into(), json!("refused"));
            entry.insert("short".into(), json!(dice.text(5, &ODD)));
            entry.insert("reason".into(), json!(dice.text(30, &ODD)));
        }
        1 => drop(entry.insert("event".into(), json!("call_start"))),
        2 => {
            entry.insert("review".into(), json!({"reason": dice.text(10, &ODD)}));
            entry.insert("ruleAt".into(), json!("allow[0]"));
            entry.insert("stdoutBytes".into(), json!(dice.below(5000)));
        }
        3 => drop(entry.insert("exitCode".into(), json!(dice.below(3)))),
        _ => {}
    }
    entry.into()
}

fn status_entry(dice: &mut Dice, ts: i64, targets: &[String]) -> Value {
    let event = dice.pick(&[
        "target_opening",
        "target_up",
        "target_down",
        "target_skipped",
        "target_warn",
        "target_review",
        "target_reconnect",
        "target_recovered",
    ]);
    let target = match targets.len() {
        0 => name(dice),
        count if dice.chance(90) => targets[dice.below(count)].clone(),
        _ => name(dice),
    };
    let message = if event == "target_skipped" && dice.chance(80) {
        "secrets API_TOKEN is not set; run ksproxy secrets set API_TOKEN".to_owned()
    } else {
        dice.text(20, &ODD)
    };
    json!({"ts": ksp_base::time::iso_string(ts), "event": event, "kind": dice.pick(&KINDS), "target": target,
        "message": message, "count": dice.pick(&["1 rule", "12 of 41 tools"])})
}

// A key as keys.mjs takes it, and as the controller here does.
fn key(dice: &mut Dice) -> (Value, Key) {
    const NAMED: [(&str, Key); 10] = [
        ("up", Key::Up),
        ("down", Key::Down),
        ("pageup", Key::PageUp),
        ("pagedown", Key::PageDown),
        ("home", Key::Home),
        ("end", Key::End),
        ("tab", Key::Tab),
        ("enter", Key::Enter),
        ("esc", Key::Esc),
        ("backspace", Key::Backspace),
    ];
    const SIGNS: [&str; 27] = [
        "a", "c", "v", "q", "y", "n", "r", "s", "t", "f", "h", "g", "/", "#", "0", "3", "8", "a", "F", "x", "中", "😀",
        "e", "ß", "?", "?", "?",
    ];
    match dice.below(100) {
        0..38 => {
            let (word, key) = &NAMED[dice.below(NAMED.len())];
            (json!(word), key.clone())
        }
        38..40 => (json!("space"), Key::Space),
        40..48 => {
            // A paste as the keys give it: no control sign.
            let lead = dice.pick(&["", "#", "#3", "3f", " "]);
            let rest = dice.text(12, &["a", "3", "f", " ", "#", "web1", "中", "😀", "-", "e\u{301}"]);
            let text = format!("{lead}{rest}");
            (json!({"paste": text}), Key::Paste(text.into()))
        }
        _ => {
            let sign = dice.pick(&SIGNS);
            (json!(sign), Key::Sign(sign.chars().next().unwrap_or('a')))
        }
    }
}

// Keys that lead somewhere that single random keys seldom reach.
const MACROS: [&[&str]; 18] = [
    &["esc", "tab", "s"],
    &["esc", "tab", "down", "s"],
    &["esc", "tab", "r"],
    &["esc", "tab", "end", "v"],
    &["esc", "/", "#", "3", "enter"],
    &["esc", "/", "#", "f", "a", "8", "backspace", "enter"],
    &["esc", "h", "up", "up", "v"],
    &["esc", "tab", "pagedown", "pagedown", "up", "t", "t"],
    &["esc", "/", "w", "enter", "h", "home", "h"],
    // The box of ?, in the log and in the table, its keys, and ? with another box open.
    &["esc", "?", "?"],
    &["esc", "?", "h", "up", "?", "h"],
    &["esc", "?", "a", "?", "a"],
    &["esc", "tab", "?", "r", "y"],
    &["esc", "tab", "down", "?", "s", "x", "enter"],
    &["esc", "tab", "end", "?", "down", "pagedown", "s", "esc"],
    &["esc", "v", "?"],
    &["esc", "tab", "v", "?", "esc", "?", "v", "q"],
    &["esc", "/", "?", "enter", "?", "tab", "r", "h"],
];

fn key_of(word: &str) -> (Value, Key) {
    let key = match word {
        "up" => Key::Up,
        "down" => Key::Down,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "home" => Key::Home,
        "end" => Key::End,
        "tab" => Key::Tab,
        "enter" => Key::Enter,
        "esc" => Key::Esc,
        "backspace" => Key::Backspace,
        sign => Key::Sign(sign.chars().next().unwrap_or('a')),
    };
    (json!(word), key)
}

// What a step does here.
type Act = Box<dyn FnOnce(&mut Both)>;

struct Both {
    node: Node,
    w: Fixture,
    ts: i64,
    next: u64,
    calls: Vec<String>,
    targets: Vec<String>,
    asked: Vec<tokio::task::JoinHandle<Typed>>,
    asking: bool,
    // The keys of a macro that are still to come.
    queued: std::collections::VecDeque<&'static str>,
}

impl Both {
    fn info(&mut self, dice: &mut Dice) -> (Value, RowInfo) {
        self.ts += 1000;
        self.next += 1;
        let entry = if dice.chance(30) {
            status_entry(dice, self.ts, &self.targets)
        } else {
            call_entry(dice, self.ts)
        };
        let id = 1_000_000 + self.next;
        let project = dice.chance(20).then_some("shop");
        let info = json!({"id": id, "entry": entry, "project": project, "stream": "stdout"});
        let row = RowInfo {
            id: Some(id),
            entry: Some(object(entry)),
            said: None,
            project: project.map(str::to_owned),
            stream: Which::Stdout,
        };
        (info, row)
    }

    // A line as start writes it, with the colour of its status now and then.
    fn line(dice: &mut Dice) -> String {
        let status = dice.pick(&[
            "ok",
            "DENIED",
            "UP",
            "DOWN",
            "\u{1b}[32mok\u{1b}[0m",
            "\u{1b}[31mDOWN\u{1b}[0m",
        ]);
        format!(
            "{:08x}  14:20:10  ssh   web{}    {status}  {}",
            dice.below(1 << 30),
            dice.below(9),
            dice.text(40, &ODD)
        )
    }

    // One step on both sides.
    async fn step(&mut self, dice: &mut Dice) -> Value {
        if self.queued.is_empty() && dice.chance(5) {
            self.queued.extend(MACROS[dice.below(MACROS.len())].iter());
        }
        let queued = self.queued.pop_front();
        let kind = if queued.is_some() { 0 } else { dice.below(100) };
        let (step, rust): (Value, Act) = match kind {
            0..62 => {
                let (word, key) = queued.map_or_else(|| key(dice), key_of);
                (
                    json!({"op": "key", "key": word}),
                    Box::new(move |b| b.w.core().on_key(key)),
                )
            }
            62..72 => {
                let (info, row) = self.info(dice);
                let text = format!("{}\n", Both::line(dice));
                let told = json!({"op": "record", "info": info});
                let reply = self.node.step(&told);
                self.w.core().observe(row);
                self.compare(&reply, &told);
                (
                    json!({"op": "text", "name": "stdout", "text": text, "whole": true}),
                    Box::new(move |b| b.w.core().text(Which::Stdout, &text, true)),
                )
            }
            72..76 => {
                let name = dice.pick(&["stdout", "stderr"]);
                let end = dice.pick(&["", "\n", "\n\n"]);
                let text = format!("{}{end}", dice.text(20, &ODD));
                let which = if name == "stdout" { Which::Stdout } else { Which::Stderr };
                (
                    json!({"op": "text", "name": name, "text": text, "whole": false}),
                    Box::new(move |b| b.w.core().text(which, &text, false)),
                )
            }
            76..79 => {
                self.ts += 1000;
                self.next += 1;
                let (id, call) = (1_000_000 + self.next, format!("{:016x}", self.next));
                self.calls.push(call.clone());
                let text = Both::line(dice);
                let row = json!({"callId": call, "id": id, "text": text, "ts": ksp_base::time::iso_string(self.ts)});
                let started = Started {
                    call_id: call,
                    id,
                    text,
                    ts: None,
                };
                (
                    json!({"op": "started", "row": row}),
                    Box::new(move |b| b.w.core().started(started)),
                )
            }
            79..81 if !self.calls.is_empty() => {
                let call = self.calls.swap_remove(dice.below(self.calls.len()));
                let (info, row) = self.info(dice);
                let text = Both::line(dice);
                (
                    json!({"op": "take", "callId": call, "info": info, "text": text}),
                    Box::new(move |b| {
                        if let Some(slot) = b.w.core().take(&call) {
                            b.w.core().observe(RowInfo {
                                id: Some(slot.id),
                                ..row
                            });
                            (slot.replace)(&text);
                        }
                    }),
                )
            }
            81..86 => {
                let (columns, rows) = size(dice);
                (
                    json!({"op": "resize", "columns": columns, "rows": rows}),
                    Box::new(move |b| b.w.output.resize(columns, rows)),
                )
            }
            86..90 => {
                let ms = [50, 299, 300, 1000][dice.below(4)];
                (json!({"op": "pass", "ms": ms}), Box::new(move |b| b.w.pass(ms)))
            }
            90..93 => {
                let (part, connect) = match dice.below(4) {
                    0 => (json!({"web": "ended"}), Connect::WebEnded),
                    1 => {
                        let web = format!("http://127.0.0.1:52144/#k={}", "4fa9".repeat(dice.below(40)));
                        (json!({"web": web}), Connect::Web(web))
                    }
                    _ => {
                        let local = format!("ksproxy mcp-template claude {}", dice.text(30, &ODD));
                        (json!({"local": local}), Connect::Local(local))
                    }
                };
                (
                    json!({"op": "connect", "part": part}),
                    Box::new(move |b| b.w.screen.connect(connect)),
                )
            }
            93..95 if !self.asking => {
                let prompt = format!("{} (hidden): ", dice.text(12, &ODD));
                let asked: &'static str = prompt.clone().leak();
                (
                    json!({"op": "ask", "prompt": prompt}),
                    Box::new(move |b| {
                        let answer = ask(&turns(&b.w), asked, None);
                        b.asked.push(answer);
                    }),
                )
            }
            95..97 => {
                let text = dice.text(20, &ODD);
                (
                    json!({"op": "say", "text": text}),
                    Box::new(move |b| b.w.screen.say(&text)),
                )
            }
            _ => {
                let (info, row) = self.info(dice);
                (
                    json!({"op": "record", "info": info}),
                    Box::new(move |b| b.w.core().observe(row)),
                )
            }
        };
        let reply = self.node.step(&step);
        rust(self);
        // The question, and what its answer starts.
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        self.asking = !lock(&self.w.core().ui).prompts.is_empty();
        if reply["shows"] == true {
            let found: Vec<Earlier> = reply["earlier"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(|one| Earlier {
                    line: one["line"].as_str().unwrap_or_default().to_owned(),
                    entry: object(one["entry"].clone()),
                    project: one["project"].as_str().map(str::to_owned),
                })
                .collect();
            // With the leaf history in, the key has put them there already.
            let shown = lock(&self.w.core().ui).state.shows_history();
            if !shown {
                lock(&self.w.core().ui).state.note.clear();
                self.w.core().put_history(found);
            }
        }
        step
    }

    fn compare(&mut self, reply: &Value, step: &Value) -> bool {
        self.w.draw();
        let node: Vec<&str> = reply["lines"]
            .as_array()
            .map(|lines| lines.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let same = self.w.lines == node;
        if !same {
            println!(
                "after {step}\n--- Node\n{}\n--- Rust\n{}",
                node.join("\n"),
                self.w.lines.join("\n")
            );
            for (at, (a, b)) in node.iter().zip(&self.w.lines).enumerate() {
                if a != b {
                    println!("first differing row {at}:\n{a:?}\n{b:?}");
                    break;
                }
            }
        }
        same
    }
}

async fn session(node: Node, seed: u64) -> (Node, bool) {
    let mut node = node;
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    dice.below(2);
    let (columns, rows) = size(&mut dice);
    let colour = dice.chance(60);
    let several = dice.chance(20);
    let verbose = dice.chance(30);
    let label: &'static str = if dice.chance(85) {
        "default"
    } else {
        dice.text(30, &ODD).leak()
    };
    let serves = if several { "--all-projects --all" } else { "--all" };
    let count = match dice.below(10) {
        0 => 0,
        1..4 => 11 + dice.below(50),
        _ => 1 + dice.below(10),
    };
    let chosen: Vec<ChosenName> = (0..count)
        .map(|at| ChosenName {
            project: dice.chance(10).then(|| "shop".to_owned()),
            target: if dice.chance(80) {
                format!("web{}", at + 1)
            } else {
                name(&mut dice)
            },
            kind: dice.pick(&KINDS).to_owned(),
            description: Some(if dice.chance(50) {
                String::new()
            } else {
                dice.text(30, &ODD)
            }),
        })
        .collect();
    let targets: Vec<String> = chosen.iter().map(|one| one.target.clone()).collect();
    let state_dir = std::env::temp_dir().join(format!("ksp-screen-b-{}-{seed}", std::process::id()));
    std::fs::remove_dir_all(&state_dir).ok();
    std::fs::create_dir_all(&state_dir).expect("a folder");
    let state_dir = state_dir.to_string_lossy().into_owned();
    let projects = [None, Some("shop")];
    let logs: Vec<Value> = projects
        .iter()
        .map(|project| {
            let count = if dice.chance(30) { 0 } else { dice.below(40) };
            let entries: Vec<Value> = (0..count)
                .map(|at| {
                    let ts = BEGAN - 100_000_000 + (at * 1000 + dice.below(5000)) as i64;
                    if dice.chance(20) {
                        status_entry(&mut dice, ts, &targets)
                    } else {
                        call_entry(&mut dice, ts)
                    }
                })
                .collect();
            json!({"project": project, "entries": entries})
        })
        .collect();
    let mut env = vec![("KSPROXY_STATE_DIR".to_owned(), state_dir.clone())];
    if !colour {
        env.push(("NO_COLOR".to_owned(), "1".to_owned()));
    }
    let chosen_of: Vec<Value> = chosen
        .iter()
        .map(|one| json!({"project": one.project, "target": one.target, "kind": one.kind, "description": one.description}))
        .collect();
    let env_of: Object = env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let new = json!({"op": "new", "columns": columns, "rows": rows, "env": env_of, "label": label, "several": several,
        "serves": serves, "verbose": verbose, "began": BEGAN, "chosen": chosen_of, "logs": logs});
    node.step(&new);
    let w = Setup {
        columns,
        rows,
        env: if colour { Vec::new() } else { vec![("NO_COLOR", "1")] },
        state_dir: Some(state_dir.clone()),
        began: BEGAN,
        label,
        several,
        serves,
        verbose,
        ..Setup::default()
    }
    .make(chosen);
    let mut both = Both {
        node,
        w,
        ts: BEGAN,
        next: 0,
        calls: Vec::new(),
        targets: targets.clone(),
        asked: Vec::new(),
        asking: false,
        queued: std::collections::VecDeque::new(),
    };
    for project in projects {
        let rule = dice.chance(50).then_some("uptime *");
        let step = json!({"op": "register", "project": project, "rule": rule});
        let reply = both.node.step(&step);
        both.w.core().add_project(Project {
            project: project.map(str::to_owned),
            reconnect: Arc::new(|name: String, send: Reply| {
                send(&Message::Line(format!("ssh {name} UP")));
                send(&Message::Error("WARN slow".into()));
                send(&Message::Wait);
                Box::pin(async { true })
            }),
            write: Arc::new(|_, _| Box::pin(async { Ok(()) })),
            rule_text: Arc::new(move |_, _, _, _| rule.map(str::to_owned)),
            item: Arc::new(|_| None),
        });
        both.compare(&reply, &step);
    }
    let mut steps = Vec::new();
    let reply = both.node.step(&json!({"op": "open"}));
    both.w.screen.open().expect("open");
    let mut same = both.compare(&reply, &json!("open"));
    // The targets get their status, one mix for each session: all of one, or each its own, some none at all.
    let events = [
        "target_up",
        "target_down",
        "target_skipped",
        "target_opening",
        "target_warn",
    ];
    let mix = dice.below(events.len() + 3);
    for target in &targets {
        let event = match events.get(mix) {
            Some(event) => event,
            None if mix == events.len() => continue,
            None if dice.chance(15) => continue,
            None => dice.pick(&events),
        };
        let (mut info, mut row) = both.info(&mut dice);
        let message = if event == "target_skipped" && dice.chance(50) {
            "secrets API_TOKEN is not set; run ksproxy secrets set API_TOKEN"
        } else {
            "no key"
        };
        let entry = json!({"ts": ksp_base::time::iso_string(both.ts), "event": event, "kind": "ssh",
            "target": target, "message": message, "count": "1 rule"});
        info["entry"] = entry.clone();
        info["project"] = Value::Null;
        row.entry = Some(object(entry));
        row.project = None;
        both.node.step(&json!({"op": "record", "info": info}));
        both.w.core().observe(row);
        both.w.draw();
    }
    // Some rows of the run first, so that the keys have something to move on.
    let before = dice.below(30);
    for _ in 0..before {
        let (info, row) = both.info(&mut dice);
        let text = format!("{}\n", Both::line(&mut dice));
        both.node.step(&json!({"op": "record", "info": info}));
        both.w.core().observe(row);
        both.w.draw();
        both.node
            .step(&json!({"op": "text", "name": "stdout", "text": text, "whole": true}));
        both.w.core().text(Which::Stdout, &text, true);
        both.w.draw();
    }
    for at in 0..200 {
        if !same || !both.w.core().showing() {
            break;
        }
        let step = both.step(&mut dice).await;
        // The reply of the step again, after what the step started here.
        let reply = both.node.step(&json!({"op": "pass", "ms": 0}));
        steps.push(step.clone());
        same = both.compare(&reply, &step);
        if !same {
            println!("seed {seed}, step {at}, {columns}x{rows}, {count} targets");
        }
    }
    std::fs::remove_dir_all(&state_dir).ok();
    (both.node, same)
}

#[tokio::test]
async fn random_steps_are_drawn_as_node_draws_them() {
    let Some(found) = node() else { return };
    let number = |name: &str, or: u64| {
        std::env::var(name)
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(or)
    };
    let (first, count) = (number("KSC_SEED", 1), number("KSC_SEQUENCES", 120));
    let mut node = Node::start(&found);
    let mut differ = Vec::new();
    for seed in first..first + count {
        let (back, same) = session(node, seed).await;
        node = back;
        if !same {
            differ.push(seed);
        }
        if differ.len() >= 3 {
            break;
        }
    }
    assert!(differ.is_empty(), "sessions that differ: {differ:?}");
}
