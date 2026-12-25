//! Folders of several projects, made at random (cases/world.mjs), against what Node says that the files and sessions of
//! the other projects keep from a command. KSP_RANDOM_WORLDS names a larger run.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

mod common;

use common::{Recorded, beyond_the_parser, kinds, lines};
use ksp_base::{Env, js, paths};
use ksp_inventory::inventory::load_inventory;
use ksp_inventory::projects::{
    Others, UsedPorts, every_credential, every_secret_file, other_inventories, other_secret_files, port_problem,
    port_taken, readable_inventories, used_ports,
};
use serde_json::{Value, json};
use std::sync::{Arc, PoisonError};

fn said(result: Result<Value, String>) -> Value {
    result.unwrap_or_else(|error| json!({"error": error}))
}

fn pairs(list: &[(String, Value)]) -> Value {
    list.iter()
        .map(|(place, raw)| json!({"where": place, "raw": raw}))
        .collect()
}

fn others_of(others: &Others) -> Value {
    json!({"others": pairs(&others.others), "unreadable": others.unreadable, "reason": others.reason})
}

fn ports_of(ports: &UsedPorts) -> Value {
    json!({"used": ports.used, "unreadable": ports.unreadable, "reason": ports.reason})
}

// Writes the files and the sessions of a world into `root`.
fn build(root: &str, world: &Value, env: &Env) {
    for (name, content) in world["files"].as_object().expect("the files") {
        let file = format!("{root}/cfg/{name}");
        std::fs::create_dir_all(js::path::dirname(&file)).expect("a folder");
        if let Some(text) = content.as_str() {
            std::fs::write(&file, text).expect("written");
        } else if content["folder"] == true {
            std::fs::create_dir_all(&file).expect("a folder");
        } else {
            std::os::unix::fs::symlink(content["link"].as_str().expect("a link"), &file).expect("a link");
        }
    }
    for session in world["sessions"].as_array().expect("the sessions") {
        let own = paths::with_project(env, session[0].as_str());
        let folder = paths::session_dir(&own).expect("a folder");
        std::fs::create_dir_all(&folder).expect("a folder");
        let mut record = session[1].clone();
        if record["pid"] == "@PID" {
            record["pid"] = std::process::id().into();
        }
        std::fs::write(format!("{folder}/session.json"), js::stringify(&record)).expect("written");
    }
}

#[test]
fn what_other_projects_keep_is_what_node_says() {
    let own = format!("{}/tests/cases/worlds.jsonl.gz", env!("CARGO_MANIFEST_DIR"));
    let large = std::env::var("KSP_RANDOM_WORLDS").ok();
    let recorded = Arc::new(Recorded::default());
    let mut lines = lines(large.as_deref().unwrap_or(&own));
    let attrs = lines.next().expect("the kinds")["attrs"].clone();
    let kinds = kinds(&attrs, &recorded);
    let base = std::env::temp_dir().join(format!("ksp-worlds-{}", tmp_names::tag()));
    let base = base.to_str().expect("a path");
    let (mut count, mut stricter, mut wrong) = (0, 0, Vec::new());
    for line in lines {
        count += 1;
        if line.is_null() {
            stricter += 1;
            continue;
        }
        let root = format!("{base}/{count}");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).expect("a folder");
        let root = std::fs::canonicalize(&root).expect("the folder");
        let root = root.to_str().expect("a path");
        let env: Env = [("KSPROXY_CONFIG_DIR", "cfg"), ("KSPROXY_STATE_DIR", "st")]
            .map(|(key, folder)| (key.to_owned(), format!("{root}/{folder}")))
            .into_iter()
            .collect();
        let world = &line["world"];
        let project = world["own"].as_str();
        let env = paths::with_project(&env, project);
        build(root, world, &env);
        let calls = js::stringify(&line["kinds"]).replace("@R", root);
        recorded.load(&js::parse(&calls).expect("JSON"));
        let want = line["out"].as_str().expect("an outcome").replace("@R", root);

        let mut out = serde_json::Map::new();
        match other_inventories(&env) {
            Err(error) => drop(out.insert("others".into(), json!({"error": error}))),
            Ok(others) => {
                out.insert("others".into(), others_of(&others));
                let ports = used_ports(&env, &others, &kinds);
                out.insert(
                    "readable".into(),
                    said(readable_inventories(&env).map(|list| pairs(&list))),
                );
                out.insert("used".into(), said(ports.as_ref().map(ports_of).map_err(Clone::clone)));
                out.insert(
                    "secretFiles".into(),
                    said(other_secret_files(&others, &kinds).map(Into::into)),
                );
                let variables = every_credential(&env, &others, &kinds);
                out.insert("variables".into(), said(variables.map(Into::into)));
                if let Ok(ports) = ports {
                    let asked = [None, Some(9999)]
                        .into_iter()
                        .chain([3000, 3001, 8001, 8002, 15432, 16443, 16444, 16445, 18080, 27017].map(Some));
                    let taken: Vec<Value> = asked.map(|port| json!(port_taken(port, &ports))).collect();
                    out.insert("taken".into(), taken.into());
                    let name = match project {
                        None | Some("default") => "inventory.json".to_owned(),
                        Some(project) => format!("projects/{project}.json"),
                    };
                    let file = format!("{root}/cfg/{name}");
                    let own = match load_inventory(&file, "ksproxy init", &kinds) {
                        Err(error) => json!({"error": error.0}),
                        Ok(own) => {
                            let every = every_secret_file(&own, &others, &kinds)
                                .map(|every| json!({"files": every.files, "problem": every.problem}));
                            let problems: Vec<Value> = kinds
                                .0
                                .iter()
                                .flat_map(|kind| {
                                    let list = own.targets()[kind.names().key].as_array();
                                    list.into_iter().flatten().map(|target| {
                                        let target = target.as_object().expect("a target");
                                        json!(port_problem(kind.as_ref(), target, &ports))
                                    })
                                })
                                .collect();
                            json!({"every": said(every), "problems": problems})
                        }
                    };
                    out.insert("own".into(), own);
                }
            }
        }
        let got = js::stringify(&out.into());
        let unknown = recorded.unknown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if got != want || !unknown.is_empty() {
            // What Node reads and the parser does not: here such a file cannot be read, so more is refused.
            let beyond = world["files"].as_object().is_some_and(|files| {
                let texts = files.values().filter_map(Value::as_str);
                texts
                    .into_iter()
                    .any(|text| beyond_the_parser(text) && js::parse(text).is_err())
            });
            if beyond && (got.contains("not valid JSON") || got.contains(r#""unreadable":""#)) {
                stricter += 1;
                // Refusing more is the difference; a variable that Node takes away and Rust lets through is none.
                let names = |text: &str| {
                    let out = js::parse(text).unwrap_or_default();
                    let list = out["variables"].as_array().cloned().unwrap_or_default();
                    list.into_iter().collect::<Vec<_>>()
                };
                let kept = names(&got);
                // Or Rust says that it cannot name them, and then nothing is run.
                let refused = js::parse(&got).is_ok_and(|out| out["variables"]["error"].is_string());
                let missing: Vec<Value> = names(&want).into_iter().filter(|name| !kept.contains(name)).collect();
                assert!(refused || missing.is_empty(), "case {count}: not named: {missing:?}");
            } else {
                let at = got.bytes().zip(want.bytes()).take_while(|(a, b)| a == b).count();
                let around = |text: &str| {
                    String::from_utf8_lossy(&text.as_bytes()[at.saturating_sub(200)..(at + 200).min(text.len())])
                        .into_owned()
                };
                wrong.push(format!(
                    "case {count}\n  world: {:.700}\n  Node: {}\n  Rust: {}\n  unknown: {:.300}",
                    js::stringify(world),
                    around(&want),
                    around(&got),
                    unknown.join(" | ")
                ));
            }
        }
        std::fs::remove_dir_all(root).ok();
    }
    std::fs::remove_dir_all(base).ok();
    println!("{count} worlds, {stricter} beyond the parser");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(4).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(count >= 400, "{count}");
}
