//! One inventory with an entry of every kind, at random, through `check_common`, `validate` and `decide` of the real
//! kinds, against the Node version (tests/data/make-inventory.mjs records it). The names and the ports are one set for
//! the whole inventory, as the core keeps them. A small file of inventories stands in tests/data; KSPROXY_RANDOM_KINDS_ALL
//! names a folder with larger ones:
//!
//! ```bash
//! node crates/kinds/tests/data/make-inventory.mjs seed-1 5000 > /tmp/r/1.jsonl
//! KSPROXY_RANDOM_KINDS_ALL=/tmp/r cargo test --release -p ksp-kinds --test inventory -- --nocapture
//! ```

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;

use ksp_base::checks::check_common;
use ksp_base::traits::{ForCheckCtx, ValidateCtx};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};

fn files() -> Vec<PathBuf> {
    match std::env::var_os("KSPROXY_RANDOM_KINDS_ALL") {
        Some(dir) => std::fs::read_dir(dir)
            .expect("the folder")
            .map(|entry| entry.expect("a file").path())
            .collect(),
        None => vec![PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/inventory.jsonl.gz"
        ))],
    }
}

fn lines(path: &PathBuf) -> impl Iterator<Item = String> {
    let file = std::fs::File::open(path).expect("the file");
    let reader: Box<dyn Read> = if path.extension().is_some_and(|e| e == "gz") {
        Box::new(flate2::read::GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    BufReader::new(reader).lines().map(|line| line.expect("a line"))
}

/// The folders of one line, under a folder of this test, which goes when it is dropped.
struct Folder(String);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(layout: &Value) -> Folder {
        use std::os::unix::fs::{PermissionsExt, symlink};
        // As short as the folder of the recording or shorter, so that a text that is cut keeps what "@B" stands for
        // whole; the temporary folder of a Mac is too long for that.
        let dir = std::fs::canonicalize("/tmp")
            .expect("the real place of /tmp")
            .join(format!("ksp-k{}", tmp_names::tag()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let real = std::fs::canonicalize(&dir).expect("its real path");
        let base = real.to_str().expect("UTF-8").to_owned();
        let list = |key: &str| layout[key].as_array().expect("a list").clone();
        let at = |name: &Value| format!("{base}/{}", name.as_str().expect("a name"));
        for name in list("dirs") {
            std::fs::create_dir_all(at(&name)).expect("a folder");
        }
        for name in list("files") {
            std::fs::write(at(&name), "x\n").expect("a file");
        }
        for name in list("programs") {
            std::fs::write(at(&name), "#!/bin/sh\nexit 0\n").expect("a program");
            std::fs::set_permissions(at(&name), std::fs::Permissions::from_mode(0o755)).expect("the mode");
        }
        for link in list("links") {
            let to = link[1].as_str().expect("an end").replace("@B", &base);
            symlink(to, at(&link[0])).expect("a link");
        }
        Folder(base)
    }

    /// The value with the folder of this test where the recording says "@B".
    fn here(&self, value: &Value) -> Value {
        js::parse(&js::stringify(value).replace("@B", &self.0)).expect("JSON")
    }

    fn back(&self, text: &str) -> String {
        text.replace(&self.0, "@B")
    }

    fn written(&self, object: Object) -> String {
        self.back(&js::stringify(&Value::Object(object)))
    }
}

/// Left so (DIFFERENCES.md): for a mongodb call that is null, Node refuses without a short text and Rust
/// gives the reason as the short text too.
fn without_short(key: &str, input: &Value, node: &Value) -> bool {
    key == "mongodb" && input.is_null() && node.get("short").is_none()
}

#[test]
fn an_inventory_of_every_kind_answers_as_node() {
    let kinds = ksp_kinds::all();
    let (mut inventories, mut entries) = (0, 0);
    // By kind: the calls allowed, refused, and those where Node threw.
    let mut counts: BTreeMap<String, [u32; 3]> = BTreeMap::new();
    let mut looser = Vec::new();
    let mut other = Vec::new();
    let mut folder: Option<Folder> = None;
    for line in files().iter().flat_map(lines) {
        let line = js::parse(&line).expect("JSON");
        let folder = folder.get_or_insert_with(|| Folder::new(&line["folder"]));
        inventories += 1;
        let env: Env = folder
            .here(&line["env"])
            .as_object()
            .expect("an object")
            .iter()
            .map(|(name, value)| (name.clone(), value.as_str().expect("a text").to_owned()))
            .collect::<BTreeMap<_, _>>()
            .into();
        let (reviewers, mut ports, mut seen) = (Object::new(), BTreeSet::new(), BTreeMap::new());
        for item in line["entries"].as_array().expect("entries") {
            let key = item["kind"].as_str().expect("a kind");
            let kind = kinds.by_key(key).unwrap_or_else(|| panic!("{key} is not in the list"));
            entries += 1;
            let index = usize::try_from(item["index"].as_u64().expect("a number")).expect("an index");
            let entry = folder.here(&item["entry"]);
            let got = check_common(key, &entry, index, &mut seen).and_then(|place| {
                let entry = entry.as_object().expect("check_common took an object");
                let mut ctx = ValidateCtx {
                    reviewers: &reviewers,
                    seen_ports: &mut ports,
                };
                kind.validate(entry, &place, &mut ctx)
            });
            let what = || format!("{key} {}", js::stringify(&item["entry"]));
            let target = match (got, item.get("target")) {
                (Ok(target), Some(node)) => {
                    let ours = folder.written(target.clone());
                    if ours != js::stringify(node) {
                        other.push(format!("validate {}: {ours} | Node {}", what(), js::stringify(node)));
                    }
                    target
                }
                (Ok(target), None) => {
                    looser.push(format!(
                        "validate takes {}: Node {}",
                        what(),
                        js::stringify(&item["error"])
                    ));
                    target
                }
                (Err(error), node) => {
                    let ours = folder.back(&error.0);
                    if node.is_some() || item["error"] != ours {
                        let node = js::stringify(node.unwrap_or(&item["error"]));
                        other.push(format!("validate {}: refused with {ours} | Node {node}", what()));
                    }
                    continue;
                }
            };
            // As `ksproxy check` prepares a target before `decide`; a kind without the hook gives it as it is.
            let secret_files: Vec<String> = folder
                .here(&line["secretFiles"])
                .as_array()
                .expect("files")
                .iter()
                .map(|file| file.as_str().expect("a file").to_owned())
                .collect();
            let ctx = ForCheckCtx {
                env: &env,
                secret_files: &secret_files,
                secret_files_problem: None,
                route: None,
            };
            let target = match (kind.for_check(&target, &ctx), item.get("refusal")) {
                (Ok(checked), None) => {
                    let node = item
                        .get("checked")
                        .map_or_else(|| folder.written(target.clone()), js::stringify);
                    let ours = folder.written(checked.clone());
                    if ours != node {
                        other.push(format!("for_check {}: {ours} | Node {node}", what()));
                    }
                    checked
                }
                (Ok(_), Some(node)) => {
                    looser.push(format!("for_check takes {}: Node {}", what(), js::stringify(node)));
                    continue;
                }
                (Err(refusal), node) => {
                    let node = node.map(js::stringify).unwrap_or_default();
                    if js::stringify(&folder.back(&refusal).into()) != node {
                        other.push(format!("for_check {}: refused with {refusal} | Node {node}", what()));
                    }
                    continue;
                }
            };
            for call in item["calls"].as_array().expect("calls") {
                let input = folder.here(&call[0]);
                // local decides for the system of the recording, so that the file replays on another one.
                let decided = if key == "local" {
                    let platform = line["platform"].as_str().expect("a system");
                    ksp_local::LocalKind.decide_on(&target, &input, &env, platform)
                } else {
                    kind.decide(&target, &input, &env)
                };
                let ours = folder.back(&js::stringify(&decided.to_json()));
                let node = &call[1];
                let count = counts.entry(key.to_owned()).or_default();
                count[usize::from(!decided.is_allowed())] += 1;
                count[2] += u32::from(node.get("e").is_some());
                let said = || {
                    format!(
                        "decide {key} {} on {}: {ours} | Node {}",
                        js::stringify(&call[0]),
                        what(),
                        js::stringify(node)
                    )
                };
                if decided.is_allowed() && node["allowed"] != json!(true) {
                    looser.push(said());
                } else if node.get("e").is_none() && ours != js::stringify(node) && !without_short(key, &call[0], node)
                {
                    other.push(said());
                }
            }
        }
    }
    println!("{inventories} inventories, {entries} entries");
    for (key, [allowed, refused, thrown]) in &counts {
        println!("{key}: {allowed} allowed, {refused} refused, {thrown} thrown by Node");
    }
    let first = |list: &[String]| list.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
    assert!(
        looser.is_empty(),
        "{} allowed here and refused by Node:\n{}",
        looser.len(),
        first(&looser)
    );
    assert!(other.is_empty(), "{} answers differ:\n{}", other.len(), first(&other));
    for kind in kinds.iter() {
        let key = kind.names().key;
        let [allowed, refused, thrown] = counts.get(key).copied().unwrap_or_default();
        assert!(
            allowed > 0 && refused > 0,
            "{key}: {allowed} allowed, {refused} refused"
        );
        assert_eq!(thrown, 0, "{key}: Node threw");
    }
    assert!(entries > 0);
}
