//! Random file systems (cases/access.mjs), made up and on this machine, against what Node's check says of them.
//! KSP_RANDOM_MADE and KSP_RANDOM_REAL name larger runs.

#[path = "common/standin.rs"]
mod standin;

use ksp_base::js;
use ksp_inventory::inventory_access::{
    Checker, Inspected, inspect_files, is_private_group, refusal_lines, refusal_text, unwritable_text,
};
use serde_json::{Value, json};
use standin::StandIn;
use std::io::{BufRead, BufReader};
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;

fn lines(default: &str, variable: &str) -> impl Iterator<Item = Value> {
    let own = format!("{}/tests/cases/{default}", env!("CARGO_MANIFEST_DIR"));
    let path = std::env::var(variable).unwrap_or(own);
    let file = std::fs::File::open(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let lines = BufReader::new(flate2::read::MultiGzDecoder::new(file)).lines();
    lines.map(|line| js::parse(&line.expect("a line")).expect("JSON"))
}

fn files_of(line: &Value) -> Vec<String> {
    let files = line["files"].as_array().expect("the files").iter();
    files.map(|file| file.as_str().expect("a path").to_owned()).collect()
}

fn outcome(inspected: &Inspected, what: &str) -> serde_json::Map<String, Value> {
    let problems: Vec<Value> = inspected
        .problems
        .iter()
        .map(|p| json!({"path": p.path, "reasons": p.reasons, "fixes": p.fixes}))
        .collect();
    let value = json!({
        "problems": problems, "warn": inspected.warn, "lines": refusal_lines(&inspected.problems, what),
        "line": refusal_text(&inspected.problems, what),
    });
    value.as_object().cloned().expect("an object")
}

fn number(value: &Value) -> u32 {
    value.as_u64().and_then(|n| u32::try_from(n).ok()).expect("a number")
}

#[test]
fn made_up_file_systems_are_judged_as_node_judges_them() {
    let mut count = 0;
    for line in lines("access_made.jsonl.gz", "KSP_RANDOM_MADE") {
        count += 1;
        let fs = StandIn {
            tree: line["tree"].clone(),
            failures: line["failures"].clone(),
            files: line["etc"].clone(),
        };
        let (uid, gid) = (number(&line["uid"]), number(&line["gid"]));
        let checker = Checker {
            fs: &fs,
            uid: Some(uid),
            gid: Some(gid),
        };
        let inspected = inspect_files(&files_of(&line), &checker, line["missing"] == true);
        let mut out = outcome(&inspected, line["what"].as_str().expect("a text"));
        out.insert("private".into(), is_private_group(uid, Some(gid), &fs).into());
        let file = line["file"].as_str().expect("a path");
        out.insert(
            "unwritable".into(),
            unwritable_text(file, line["code"].as_str(), &fs).into(),
        );
        let want = line["out"].as_str().expect("an outcome");
        assert_eq!(
            js::stringify(&out.into()),
            want,
            "case {count}: {}",
            js::stringify(&line)
        );
    }
    assert!(count >= 3000, "{count}");
}

// Recorded below /tmp of Linux: a link can lead out of the folder, to what is above it, which another system has not.
#[cfg(target_os = "linux")]
#[test]
fn folders_and_links_of_this_machine_are_judged_as_node_judges_them() {
    // As deep below the temporary folder as the folders of the recording: a link can lead out of one.
    let temp = std::fs::canonicalize(std::env::temp_dir()).expect("the temporary folder");
    let mut count = 0;
    for line in lines("access_real.jsonl.gz", "KSP_RANDOM_REAL") {
        count += 1;
        let root = temp.join(format!("ksp-tree-{}-{count}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir(&root).expect("a folder");
        let text = root.to_str().expect("a path").to_owned();
        let nodes = line["nodes"].as_array().expect("the nodes");
        let at = |node: &Value| root.join(node[1].as_str().expect("a name"));
        for node in nodes {
            match node[0].as_str() {
                Some("d") => std::fs::create_dir(at(node)).expect("a folder"),
                Some("f") => std::fs::write(at(node), "x").expect("a file"),
                _ => {
                    let to = node[2].as_str().expect("a target").replace("@R", &text);
                    std::os::unix::fs::symlink(to, at(node)).expect("a link");
                }
            }
        }
        let modes: Vec<&Value> = nodes.iter().rev().filter(|node| node[0] != "l").collect();
        for node in &modes {
            let own = if node[0] == "d" { 0o700 } else { 0o400 };
            let mode = std::fs::Permissions::from_mode(number(&node[2]) | own);
            std::fs::set_permissions(at(node), mode).expect("the mode");
        }
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).expect("the mode");
        let files: Vec<String> = files_of(&line).iter().map(|file| file.replace("@R", &text)).collect();
        let own = Checker::own();
        let checker = Checker { gid: Some(4242), ..own };
        let inspected = inspect_files(&files, &checker, line["missing"] == true);
        let got = js::stringify(&outcome(&inspected, "the inventory").into());
        let want = line["out"].as_str().expect("an outcome").replace("@R", &text);
        assert_eq!(got, want, "case {count}: {}", js::stringify(&line));
        std::fs::remove_dir_all(&root).expect("removed");
    }
    assert!(count >= 500, "{count}");
}
