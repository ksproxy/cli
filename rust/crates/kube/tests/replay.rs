//! The calls that the JavaScript tests of the kind make (cases/record.sh), each with the files that were there, against
//! what Node answered. One test, as it sets HOME and the folder of the process; CASES.md names the JavaScript tests.

#![allow(unsafe_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{allowlist, js};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::os::unix::fs::{PermissionsExt, symlink};

mod common;
use common::{call, node_ran_out_of_time, text};

/// As long as `/var/tmp/ksp-kube-record.XXXXXX`, where record.sh makes `tmp` and `tree`.
struct Base(String);

impl Base {
    fn new() -> Base {
        let tmp = fs::canonicalize("/var/tmp").expect("/var/tmp");
        // The real name, as Node had it, and in all as long as the record's: an answer holds places in texts, and on a
        // Mac the real name of /var/tmp is /private/var/tmp.
        let width = "/var/tmp/ksp-kube-record.XXXXXX".len() - tmp.as_os_str().len() - "/ksp-kr.".len();
        let path = format!("{}/ksp-kr.{:0width$}", tmp.display(), tmp_names::tag());
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a folder");
        Base(path)
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir("/");
        unlock(std::path::Path::new(&self.0));
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unlock(dir: &std::path::Path) {
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            unlock(&entry.path());
        }
    }
}

fn build(folder: &str, entries: &Value) {
    let _ = std::env::set_current_dir("/");
    unlock(std::path::Path::new(folder));
    let _ = fs::remove_dir_all(folder);
    fs::create_dir_all(folder).expect("a folder");
    let entries = entries.as_array().map(Vec::as_slice).unwrap_or_default();
    for entry in entries {
        let at = format!("{folder}/{}", text(&entry[1]));
        match text(&entry[0]) {
            "d" => fs::create_dir_all(at).expect("a folder"),
            "f" => fs::write(at, "x\n").expect("a file"),
            _ => symlink(text(&entry[2]).replace("@B", folder), at).expect("a link"),
        }
    }
    // After the entries: a folder may be one that cannot be read.
    for entry in entries.iter().rev().filter(|e| e[0] != "l") {
        let mode = u32::try_from(entry[2].as_u64().unwrap_or(0o755)).unwrap_or(0o755);
        let at = format!("{folder}/{}", text(&entry[1]));
        fs::set_permissions(at, fs::Permissions::from_mode(mode)).expect("the mode");
    }
}

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    let mut file = String::new();
    let packed = fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/calls.jsonl.gz")).expect("the calls");
    flate2::read::GzDecoder::new(packed)
        .read_to_string(&mut file)
        .expect("the calls");
    let base = Base::new();
    let folder = format!("{}/tmp", base.0);
    let tree = format!("{}/tree", base.0);
    let mut values = Vec::new();
    let mut lines = Vec::new();
    let number = |v: &Value| {
        v.get("$")
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).expect("a place"))
    };
    for line in file.lines() {
        let line = js::parse(line).expect("JSON");
        match line.get("value") {
            Some(value) => values.push(js::stringify(value)),
            None => lines.push(line),
        }
    }
    // Every layout is built once.
    lines.sort_by_key(|line| number(&line["tree"]));
    let mut built = None;
    let (mut calls, mut tests, mut wrong) = (0, BTreeSet::new(), Vec::new());
    let (mut as_another_user, mut root) = (0, false);
    // SAFETY: geteuid takes nothing and cannot fail.
    root |= unsafe { libc::geteuid() } == 0;
    for line in &lines {
        let here = |v: &Value| {
            let written = number(v).map_or_else(|| js::stringify(v), |id| values[id].clone());
            js::parse(&written.replace("@B", &folder).replace("@T", &tree)).expect("JSON")
        };
        let layout = (number(&line["tree"]), js::stringify(&line["tree"]));
        if built.as_ref() != Some(&layout) {
            build(&folder, &here(&line["tree"]));
            built = Some(layout);
        }
        let function = format!("default.{}", text(&line["f"]));
        let mut args: Vec<Value> = line["a"].as_array().expect("the arguments").iter().map(here).collect();
        let from = text(&here(&line["cwd"])).to_owned();
        fs::create_dir_all(&from).expect("the folder of the call");
        std::env::set_current_dir(&from).expect("the folder of the call");
        // SAFETY: the one test of this program, which starts no thread, so nothing reads the environment meanwhile.
        unsafe { std::env::set_var("HOME", text(&here(&line["home"]))) };
        // Node marked the call when its answer has a trace.
        let marking = line.get("r").is_some_and(|r| here(r).get("trace").is_some());
        let mut run = || call(&function, &mut args);
        let got = if marking { allowlist::marked(&mut run) } else { run() };
        let got = got.map(|got| match function.as_str() {
            "default.decide" => node_ran_out_of_time(&args[0], &args[1], got),
            _ => got,
        });
        calls += 1;
        tests.insert(format!("{}: {}", text(&line["file"]), text(&line["test"])));
        let same = match (line.get("r"), &got) {
            (Some(want), Ok(got)) => js::stringify(got) == js::stringify(&here(want)),
            (None, Ok(got)) => function == "default.decide" && got["allowed"] == false,
            (None, Err(message)) => here(&line["threw"]).as_str() == Some(message.as_str()),
            (Some(_), Err(_)) => false,
        };
        // Root reads a folder that its owner may not: what Node answered as another user cannot be had.
        if !same && root && js::stringify(&line["a"]).contains("locked") {
            as_another_user += 1;
        } else if !same {
            wrong.push(format!(
                "{} / {}: {function} {}\n  Node: {}\n  Rust: {got:?}",
                text(&line["file"]),
                text(&line["test"]),
                js::stringify(&Value::from(args.clone())),
                line.get("r")
                    .map_or_else(|| js::stringify(&line["threw"]), |r| js::stringify(&here(r))),
            ));
        }
    }
    println!(
        "{calls} calls of {} tests; {as_another_user} that root cannot make",
        tests.len()
    );
    assert!(
        wrong.is_empty(),
        "{} of {calls} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(calls > 1000, "too few calls: {calls}");
}
