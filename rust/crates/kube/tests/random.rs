//! The kind against the Node version on calls made at random (random/make-calls.mjs), with targets that were edited by
//! hand among them: never a call that is allowed here and refused there, never a path that the proxy lets through here
//! and rejects there. KSPROXY_RANDOM names a folder with larger files. One test, as it sets variables of the process.

#![allow(unsafe_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::traits::Kind;
use ksp_base::{Env, allowlist, answers, js};
use ksp_kube::forward::tail_text;
use ksp_kube::{KubeKind, lock};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::symlink;

mod common;
use common::{decide, object, text, texts};

/// As WORLD of random/world.mjs.
const FILES: [&str; 12] = [
    "cwd/file.yaml",
    "cwd/sub/inner.yaml",
    "roots/a.yaml",
    "roots/dir/b.yaml",
    "roots/.env",
    "files/app.properties",
    "files/dir/x.conf",
    "files/id_rsa",
    "files/sub/.env",
    "outside/o.yaml",
    "state/session/private/web1.identityFile",
    "cfg/inventory.json",
];
const LINKS: [(&str, &str); 6] = [
    ("cwd/link", "../outside/o.yaml"),
    ("cwd/st", "../state"),
    ("roots/out", "../outside/o.yaml"),
    ("roots/in", "a.yaml"),
    ("files/out", "../outside"),
    ("files/dir2/l", "../app.properties"),
];

struct World(String);

impl World {
    fn new() -> World {
        // Written as Node wrote it, also where /tmp is a link to /private/tmp: an answer holds places in texts and cuts
        // texts at a length, so the name of the folder has to be as long, and to start the same.
        let path = format!("/tmp/ksp-kube-world-{:06}", tmp_names::tag() % 1_000_000);
        let _ = fs::remove_dir_all(&path);
        let parent = |file: &str| {
            let full = std::path::PathBuf::from(format!("{path}/{file}"));
            fs::create_dir_all(full.parent().expect("a folder")).expect("folders");
            full
        };
        for file in FILES {
            fs::write(parent(file), "x\n").expect("a file");
        }
        for (link, to) in LINKS {
            symlink(to, parent(link)).expect("a link");
        }
        World(path)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir("/");
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The answer of Node for a call that it gave up on after 100 ms can be another one here (DIFFERENCES.md).
fn ran_out_of_time(want: &Value) -> bool {
    let said = js::stringify(want);
    said.contains("took longer than 100 ms") || said.contains("was too slow on this command")
}

/// The answer for a manifest under /proc, which was recorded where there is one: the file is there. A system without
/// /proc, as a Mac, does not find it, and says so at that flag: where Node said it is outside the roots, and also where
/// a root "/" holds it and Node went on to refuse a later `--from-file`. None for every other call.
fn without_proc(target: &Value, command: &[String], want: &Value) -> Option<Value> {
    const FILE: &str = "/proc/self/environ";
    let flag = command.iter().enumerate().find_map(|(i, word)| {
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word.as_str(), command.get(i + 1).map(String::as_str)),
        };
        (["-f", "--filename", "--patch-file"].contains(&name) && value == Some(FILE)).then_some(name)
    })?;
    let reason = want["reason"].as_str()?;
    let every_root = target["manifestRoots"]
        .as_array()
        .is_some_and(|roots| roots.iter().any(|root| root == "/"));
    let outside = reason.ends_with(" path is outside the configured manifestRoots");
    if !(outside || every_root && reason.starts_with("--from-file ")) {
        return None;
    }
    let mut out = want.clone();
    out["reason"] = format!("{flag} path does not exist: {FILE}").into();
    out["short"] = format!("{flag}: file not found").into();
    Some(out)
}

/// The text with the digits of each world folder left out: a text that is cut can keep a part of them.
fn same_world(text: &str) -> String {
    let mut parts = text.split("ksp-kube-world-");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str("ksp-kube-world-");
        out.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit()));
    }
    out
}

/// The paths of a `--reject-paths` value.
fn rejected(value: &str) -> Vec<&str> {
    if value == "^$" {
        Vec::new()
    } else {
        value.split(',').collect()
    }
}

#[derive(Default)]
struct Counts {
    calls: usize,
    allowed: usize,
    opened: usize,
    warned: usize,
    threw: usize,
    slow: usize,
    stricter: usize,
    tails: usize,
    /// The answers that are another one on a system without /proc.
    proc_rows: usize,
    wrong: Vec<String>,
}

impl Counts {
    fn case(&mut self, case: &Value, world: &str, env: &Env) {
        self.calls += 1;
        let function = text(&case["f"]);
        let here = |text: &str| text.replace("@W", world);
        let raw = case["raw"].as_array().expect("the arguments");
        let args: Vec<Value> = raw.iter().map(|a| js::parse(&here(text(a))).expect("JSON")).collect();
        if function == "logTail" {
            self.tails += 1;
            let got = tail_text(args.first().map_or("", text).as_bytes());
            if case["want"].as_str() != Some(got.as_str()) {
                self.wrong(case, &got.into());
            }
            return;
        }
        let want = case
            .get("want")
            .map(|want| js::parse(&here(&js::stringify(want))).expect("JSON"));
        let first = args.first().unwrap_or(&Value::Null);
        let second = args.get(1).unwrap_or(&Value::Null);
        let got = match function {
            "decide" => {
                let run = || decide(first, second, env);
                if case["marked"] == true {
                    allowlist::marked(run)
                } else {
                    run()
                }
            }
            "rejectPaths" => lock::reject_paths(first, &texts(second), env).into(),
            "lockWarnings" => json!(lock::lock_warnings(first, &texts(second), env)),
            _ => json!(KubeKind.rule_warnings(&object(first)).unwrap_or_default()),
        };
        let got = answers::in_node_words(got);
        let command = if function == "decide" {
            texts(second)
        } else {
            Vec::new()
        };
        let want = want.map(|want| match without_proc(first, &command, &want) {
            Some(elsewhere) => {
                self.proc_rows += 1;
                if std::path::Path::new("/proc/self/environ").exists() {
                    want
                } else {
                    elsewhere
                }
            }
            None => want,
        });
        let Some(want) = want else {
            // Where Node throws, a call is refused here.
            self.threw += 1;
            if function == "decide" && got["allowed"] != false {
                self.wrong(case, &got);
            }
            return;
        };
        self.allowed += usize::from(want["allowed"] == true);
        self.opened += usize::from(function == "rejectPaths" && rejected(text(&want)).len() < 5);
        self.warned += usize::from(function.ends_with("Warnings") && want.as_array().is_some_and(|w| !w.is_empty()));
        if same_world(&js::stringify(&got)) == same_world(&js::stringify(&want)) {
            return;
        }
        // A list of rules that is a text: Node takes each of its characters for a rule, here it allows nothing.
        let odd_list = function == "decide" && first["allow"].as_str().is_some_and(|allow| allow != "any");
        // A list with an entry that is no text allows nothing here, also where an earlier rule of it matches.
        let broken = function == "decide"
            && first["allow"]
                .as_array()
                .is_some_and(|list| list.iter().any(|rule| !rule.is_string()));
        let stricter = function == "decide" && got["allowed"] == false && (odd_list || broken);
        if stricter {
            self.stricter += 1;
        } else if ran_out_of_time(&want) && (function != "decide" || got["allowed"] == false) {
            self.slow += 1;
        } else {
            self.wrong(case, &got);
        }
    }

    fn wrong(&mut self, case: &Value, got: &Value) {
        self.wrong
            .push(format!("{}\n  Rust: {}", js::stringify(case), js::stringify(got)));
    }
}

#[test]
fn random_calls_answer_as_node() {
    let world = World::new();
    let env = Env::from_iter(
        [
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("HOME", "/nonexistent".to_owned()),
            ("KSPROXY_STATE_DIR", format!("{}/state", world.0)),
            ("KSPROXY_CONFIG_DIR", format!("{}/cfg", world.0)),
        ]
        .map(|(name, value)| (name.to_owned(), value)),
    );
    for (name, value) in env.iter() {
        // SAFETY: the one test of this program, before any other thread reads the environment.
        unsafe { std::env::set_var(name, value) };
    }
    let folder = std::env::var("KSPROXY_RANDOM")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random").to_owned());
    let mut files: Vec<_> = fs::read_dir(&folder)
        .expect("the folder of the random calls")
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.to_string_lossy().ends_with(".jsonl.gz"))
        .collect();
    files.sort();
    std::env::set_current_dir(format!("{}/cwd", world.0)).expect("the folder of the calls");
    let mut counts = Counts::default();
    for file in files {
        let file = fs::File::open(file).expect("a file of calls");
        for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
            let line = line.expect("a line");
            counts.case(&js::parse(&line).expect("JSON"), &world.0, &env);
        }
    }
    let Counts {
        calls,
        allowed,
        opened,
        warned,
        threw,
        slow,
        stricter,
        tails,
        proc_rows,
        wrong,
    } = counts;
    // In the recorded sample, so that none is changed for a Mac without being seen.
    if std::env::var_os("KSPROXY_RANDOM").is_none() {
        assert_eq!(proc_rows, 8, "rows of a manifest under /proc");
    }
    println!(
        "{calls} calls: {allowed} allowed, {opened} opened a path, {warned} warned, {threw} where Node throws, {slow} too slow for Node, {stricter} stricter here, {tails} logs"
    );
    assert!(
        wrong.is_empty(),
        "{} of {calls} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(
        calls > 5000 && allowed > 300 && opened > 30,
        "too few: {calls}, {allowed} allowed, {opened} opened"
    );
}
