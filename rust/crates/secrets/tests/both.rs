//! Node and Rust on one store, as two processes: in turn and at the same moment. It needs Node, so it runs only when
//! asked:
//!   KSPROXY_NODE=/path/to/node cargo test -p ksp-secrets --test both -- --ignored

use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{StoreRead, Typed};
use ksp_base::{Env, exec, js, paths};
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::Arc;

#[allow(dead_code)]
#[path = "../src/fakes.rs"]
mod fakes;
#[path = "../src/temp.rs"]
mod temp;

struct Node {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Node {
    fn start() -> Node {
        let here = env!("CARGO_MANIFEST_DIR");
        let node = std::env::var("KSPROXY_NODE").expect("KSPROXY_NODE names a Node");
        let mut child = exec::command(&node, &Env::from_process())
            .args([
                format!("{here}/tests/cases/both.mjs"),
                format!("{here}/../../../src/secrets/vault-access.js"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("Node starts");
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let output = BufReader::new(output);
        Node { child, input, output }
    }

    fn send(&mut self, call: &Value) {
        writeln!(self.input, "{}", js::stringify(call)).unwrap();
    }

    fn answer(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        js::parse(&line).expect("an answer of Node")
    }

    fn call(&mut self, call: &Value) -> Value {
        self.send(call);
        self.answer()
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

fn open(env: &Env, platform: &'static str) -> VaultAccess {
    let answers = (0..6).map(|_| Typed::Text("pw \u{e9}".to_owned()));
    let settings = Settings {
        platform,
        scrypt: Numbers { n: 1024, r: 8, p: 1 },
        ..Settings::default()
    };
    VaultAccess::with(env.clone(), Arc::new(StandInTerminal::new(answers)), settings).unwrap()
}

// As `burst` of both.mjs.
async fn burst(vault: &VaultAccess, who: &str, times: usize, damaged: usize) -> usize {
    let mut bad = 0;
    for i in 0..times {
        let (own, shared) = (format!("{who}_{i}"), format!("SHARED_{}", i % 3));
        let value: Value = format!("{who} {i}").into();
        bad += usize::from(vault.write("secret", &own, &value).await.is_err());
        bad += usize::from(vault.write("secret", &shared, &value).await.is_err());
        bad += usize::from(!matches!(vault.read("secret", &shared).await, StoreRead::Value { .. }));
        if i % 4 == 0 {
            bad += usize::from(vault.remove("secret", &own).await != Ok(true));
        }
        if i % 10 == 0 {
            bad += usize::from(!vault.list().await.is_ok_and(|listed| listed.damaged.len() == damaged));
        }
    }
    bad
}

fn random(below: usize) -> usize {
    let bytes = paths::random_bytes(4).unwrap();
    usize::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3], 0, 0, 0, 0]) % below
}

type Model = BTreeMap<(String, String), Value>;

// What each side lists: the entries of the model, and the same damaged files.
async fn compare(node: &mut Node, vault: &VaultAccess, model: &Model, damaged: usize) {
    let theirs = node.call(&json!({"f": "list"}));
    let ours = vault.list().await.unwrap();
    let items = theirs["items"].as_array().unwrap();
    let theirs_as_model: Model = items
        .iter()
        .map(|item| {
            let text = |field: &str| item[field].as_str().unwrap().to_owned();
            ((text("type"), text("name")), item["value"].clone())
        })
        .collect();
    assert_eq!(&theirs_as_model, model);
    let written: Vec<&Value> = items.iter().map(|item| &item["written"]).collect();
    assert_eq!(written, ours.items.iter().map(|item| &item.written).collect::<Vec<_>>());
    let ours_as_model: Model = ours
        .items
        .into_iter()
        .map(|mut item| ((item.kind.clone(), item.name.clone()), item.take_value()))
        .collect();
    assert_eq!(&ours_as_model, model);
    assert_eq!(json!(ours.damaged), theirs["damaged"]);
    assert_eq!(ours.damaged.len(), damaged);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn node_and_rust_share_a_store() {
    let mut node = Node::start();
    for round in 0..16 {
        let temp = temp::Temp::new();
        let platform = if round % 2 == 0 { "linux" } else { "darwin" };
        let env = fakes::env(&temp, &[]);
        let own: serde_json::Map<String, Value> = env.iter().map(|(k, v)| (k.clone(), v.as_str().into())).collect();
        let start = json!({"f": "open", "env": own, "platform": platform});
        let mut damaged = 0;
        // Two keys, one after the other: the second is made when key.json is gone.
        for key in 0..2 {
            node.call(&start);
            let vault = open(&env, platform);
            let mut model = Model::new();
            // Both make the store at the same moment: one key.json, and each reads what the other wrote.
            node.send(&json!({"f": "write", "kind": "secret", "name": "BY_NODE", "value": "n"}));
            assert_eq!(vault.write("secret", "BY_RUST", &"r".into()).await, Ok(()));
            assert_eq!(node.answer(), json!({"ok": true}));
            model.insert(("secret".into(), "BY_NODE".into()), "n".into());
            model.insert(("secret".into(), "BY_RUST".into()), "r".into());
            compare(&mut node, &vault, &model, damaged).await;
            // In turn: one call on a side chosen at random, and the read of the other side after it.
            for step in 0..60 {
                let kind = ["secret", "login"][random(2)];
                let name = ["A", "x\ny", "\u{1f600}", "shop/jira", "", "\u{0}"][random(6)];
                let value = [
                    json!("v\u{e9}\n"),
                    json!({"b": 1, "2": [null, 1.5e300], "1": {}}),
                    json!(step),
                    json!(""),
                ][random(4)]
                .clone();
                let at = (kind.to_owned(), name.to_owned());
                let (by_node, removes) = (random(2) == 0, random(4) == 0);
                let mut call = json!({"f": "remove", "kind": kind, "name": name});
                if removes {
                    let had = model.remove(&at).is_some();
                    if by_node {
                        assert_eq!(node.call(&call), json!({"removed": had}));
                    } else {
                        assert_eq!(vault.remove(kind, name).await, Ok(had));
                    }
                } else {
                    model.insert(at.clone(), value.clone());
                    if by_node {
                        call["f"] = "write".into();
                        call["value"] = value;
                        assert_eq!(node.call(&call), json!({"ok": true}));
                    } else {
                        assert_eq!(vault.write(kind, name, &value).await, Ok(()));
                    }
                }
                call["f"] = "read".into();
                let theirs = node.call(&call);
                let want = model.get(&at);
                assert_eq!(theirs.get("value").map(js::stringify), want.map(js::stringify));
                match vault.read(kind, name).await {
                    StoreRead::Value { value, written } => {
                        assert_eq!(Some(js::stringify(&value)), want.map(js::stringify));
                        assert_eq!(theirs["written"], written);
                    }
                    other => assert_eq!((other, want), (StoreRead::Missing, None)),
                }
            }
            compare(&mut node, &vault, &model, damaged).await;
            // At the same moment.
            node.send(&json!({"f": "burst", "who": "NODE", "times": 80, "damaged": damaged}));
            assert_eq!(burst(&vault, "RUST", 80, damaged).await, 0);
            assert_eq!(node.answer(), json!({"bad": 0}));
            for i in 0..80 {
                for who in ["NODE", "RUST"] {
                    if i % 4 != 0 {
                        model.insert(("secret".into(), format!("{who}_{i}")), format!("{who} {i}").into());
                    }
                }
            }
            for i in 0..3 {
                let StoreRead::Value { value, .. } = vault.read("secret", &format!("SHARED_{i}")).await else {
                    panic!("a shared entry is there");
                };
                model.insert(("secret".into(), format!("SHARED_{i}")), value);
            }
            compare(&mut node, &vault, &model, damaged).await;
            let folder = paths::vault_dir(&env).unwrap();
            let files = std::fs::read_dir(&folder).unwrap().count();
            assert_eq!(files, 1 + model.len() + damaged, "no temporary file");
            // An object that opens the store anew, on each side.
            node.call(&start);
            compare(&mut node, &open(&env, platform), &model, damaged).await;
            if key == 0 {
                damaged = model.len();
                std::fs::remove_file(format!("{folder}/key.json")).unwrap();
            }
        }
    }
}
