//! The kinds of the owner, the key `kinds` of an inventory (test/own-kinds-inventory.test.js). The command kind is a
//! stand-in here: it keeps what it is given, so that what the inventory does with a kind of the owner shows.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::checks::{Checked, InventoryError};
use ksp_base::traits::{
    Boxed, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, stand_ins};
use ksp_inventory::inventory::{load_inventory, sample_inventory, validate_inventory};
use ksp_inventory::raw_inventory::repeated_key_problem;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

struct Command {
    base: Arc<dyn Kind>,
    names: &'static Names,
    own: bool,
    definition: Object,
}

impl Kind for Command {
    fn names(&self) -> &'static Names {
        self.names
    }
    fn base_key(&self) -> &'static str {
        if self.names.key == "command" || self.own {
            "command"
        } else {
            self.names.key
        }
    }
    fn tunnel_way(&self) -> TunnelWay {
        if self.names.key == "command" || self.own {
            TunnelWay::None
        } else {
            TunnelWay::Streams
        }
    }
    fn tool(&self) -> &'static Tool {
        self.base.tool()
    }
    fn definition(&self) -> Value {
        self.base.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn brokered(&self) -> bool {
        true
    }
    fn own_kind(
        &self,
        name: &str,
        label: Option<&str>,
        _description: Option<&str>,
        definition: &Object,
    ) -> Option<Arc<dyn Kind>> {
        let key = ksp_base::own::intern(name);
        let label = label.map_or_else(|| ksp_base::own::default_label(name), str::to_owned);
        let names = Box::leak(Box::new(Names {
            key,
            flag: None,
            label: ksp_base::own::intern(&label),
            word: key,
            noun: key,
            count_noun: key,
        }));
        Some(Arc::new(Command {
            base: self.base.clone(),
            names,
            own: true,
            definition: definition.clone(),
        }))
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        if entry.contains_key("tunnel") {
            return Err(InventoryError(format!("{place}: a tunnel")));
        }
        let mut target = Object::new();
        target.insert("kind".into(), self.names.key.into());
        target.extend(entry.clone());
        if self.own {
            for (key, value) in &self.definition {
                target.insert(key.clone(), value.clone());
            }
        }
        Ok(target)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        let env = target.get("env").and_then(Value::as_object).into_iter().flatten();
        let env = env.filter_map(|(_, value)| value.as_str().map(str::to_owned));
        Secrets {
            env: env.collect(),
            ..Secrets::default()
        }
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        self.base.open(target, ctx)
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        self.base.record(opened, ctx)
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        String::new()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        self.base.decide(target, input, env)
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
}

fn kinds() -> Kinds {
    let kinds = stand_ins::kinds().0.into_iter().map(|base| {
        if base.names().key != "command" {
            return base;
        }
        let names = base.names();
        let command: Arc<dyn Kind> = Arc::new(Command {
            base,
            names,
            own: false,
            definition: Object::new(),
        });
        command
    });
    Kinds(kinds.collect())
}

fn target() -> Value {
    json!({"name": "shop-eu", "allow": ["orders list"]})
}

fn refused(raw: Value, message: &str) {
    let got = validate_inventory(&raw, &kinds()).map(|i| i.targets().clone());
    assert_eq!(got.err().map(|e| e.0).as_deref(), Some(message), "{raw}");
}

fn own_keys(kinds: &Kinds) -> Vec<&'static str> {
    kinds
        .iter()
        .filter(|kind| kind.base_key() != kind.names().key)
        .map(|kind| kind.names().key)
        .collect()
}

#[test]
fn an_inventory_with_a_kind_of_its_own_loads_in_both_forms() {
    let definition = json!({"label": "sh", "program": "shopctl"});
    for raw in [
        json!({"kinds": {"shop": definition}, "targets": {"ssh": [], "shop": [target()]}}),
        json!({"kinds": {"shop": definition}, "shop": [target()]}),
    ] {
        let inventory = validate_inventory(&raw, &kinds()).unwrap();
        assert_eq!(inventory.targets()["shop"][0]["kind"], "shop");
        assert_eq!(inventory.targets()["shop"][0]["program"], "shopctl");
        assert!(inventory.targets().get("kinds").is_none());
        let all = inventory.kinds(&kinds());
        assert_eq!(own_keys(&all), ["shop"]);
        assert_eq!(all.iter().last().unwrap().names().label, "sh");
    }
    let bare = validate_inventory(
        &json!({"kinds": {"shop": {"program": "shopctl"}, "dns": {"program": "dig"}}}),
        &kinds(),
    )
    .unwrap();
    assert_eq!(bare.targets()["shop"], json!([]));
    assert_eq!(own_keys(&bare.kinds(&kinds())), ["shop", "dns"]);
    let sample = sample_inventory(&bare.kinds(&kinds()), &BTreeSet::new());
    assert!(sample["targets"].get("shop").is_none());
}

#[test]
fn kinds_and_each_entry_must_be_objects_and_a_mistake_names_the_kind() {
    for kinds in [json!(null), json!([]), json!("shop"), json!(7)] {
        refused(json!({"kinds": kinds}), "inventory: kinds: must be an object");
    }
    refused(
        json!({"kinds": {"shop": []}}),
        "inventory: kinds: shop: must be an object",
    );
    refused(
        json!({"kinds": {"shop": {"program": "x", "env": {}}}}),
        "inventory: kinds: shop: unknown key \"env\"",
    );
    refused(
        json!({"kinds": {"ssh": {"program": "x"}}}),
        "inventory: kinds: \"ssh\" is a kind of ksproxy itself; choose another name",
    );
    // The kinds are checked before the lists.
    refused(
        json!({"kinds": 1, "nothing": []}),
        "inventory: kinds: must be an object",
    );
}

#[test]
fn kinds_in_targets_a_list_without_its_kind_and_a_name_twice_are_refused() {
    refused(
        json!({"targets": {"kinds": {}}}),
        "inventory: \"kinds\" is in \"targets\", but it is a setting of the whole file: move it to the top level",
    );
    refused(
        json!({"targets": {"shop": []}}),
        "inventory: targets: unknown key \"shop\"",
    );
    refused(json!({"shop": []}), "inventory: unknown key \"shop\"");
    refused(
        json!({"kinds": {"shop": {"program": "x"}}, "targets": {}, "shop": []}),
        "inventory: \"shop\" is at the top level, but this file has \"targets\": move it into \"targets\"",
    );
    refused(
        json!({"kinds": {"shop": {"program": "x"}}, "targets": {"shop": "x"}}),
        "inventory: targets: shop: must be an array",
    );
    refused(
        json!({"kinds": {"shop": {"program": "x"}}, "targets": {
            "ssh": [{"name": "shop-eu", "host": "web1.example.com"}], "shop": [target()]}}),
        "shop \"shop-eu\": name: duplicate name: \"ssh\" already has a target of this name",
    );
}

#[test]
fn a_target_of_an_own_kind_takes_no_tunnel_and_no_portforward() {
    let inventory = |more: Value| {
        let mut entry = target();
        entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"kinds": {"shop": {"program": "x"}}, "targets": {"shop": [entry]}})
    };
    refused(
        inventory(json!({"tunnel": {"host": "web1"}})),
        "shop \"shop-eu\": this kind cannot use a tunnel",
    );
    refused(
        inventory(json!({"portforward": "x"})),
        "shop \"shop-eu\": this kind cannot use a portforward",
    );
}

#[test]
fn every_source_of_env_gives_the_variables_of_an_own_kind() {
    let env = json!({
        "A_TOKEN": "SHOP_A_TOKEN",
        "E_TOKEN": "SHOP_E_TOKEN",
    });
    let raw = json!({"kinds": {"shop": {"program": "x"}}, "targets": {"shop": [{"name": "shop-eu", "env": env}]}});
    let inventory = validate_inventory(&raw, &kinds()).unwrap();
    // With the kinds of ksproxy, and with those of the inventory: each name once.
    for all in [kinds(), inventory.kinds(&kinds())] {
        let mut names = inventory.credential_variables(&all);
        names.sort();
        assert_eq!(names, ["SHOP_A_TOKEN", "SHOP_E_TOKEN"]);
    }
}

// test/inventory-repeated-key.test.js: the text of a file, one line break before the second of the two keys.
#[test]
fn a_key_written_twice_in_any_object_is_refused() {
    let ssh = r#""name": "web1", "host": "web1.example.com""#;
    let keep =
        |key: &str, column: usize| format!("\"{key}\" is written twice, again at line 2, column {column}: keep one");
    let long = "k".repeat(100);
    for (text, problem) in [
        (
            format!("{{\"ssh\": [{{{ssh}, \"allow\": [\"uptime\"],\n\"allow\": \"any\"}}]}}"),
            keep("allow", 1),
        ),
        (
            "{\"targets\": {\"command\": [{\"name\": \"c\", \"program\": \"x\", \"env\": {},\n  \"env\": {}}]}}".into(),
            keep("env", 3),
        ),
        (
            "{\"command\": [{\"env\": {\"A\": \"1\",\n\"A\": \"2\"}}]}".into(),
            keep("A", 1),
        ),
        (
            "{\"kinds\": {\"shop\": {\"program\": \"a\",\n\"program\": \"b\"}}}".into(),
            keep("program", 1),
        ),
        ("{\"reviewers\": {\"r1\": {},\n\"r1\": {}}}".into(), keep("r1", 1)),
        (
            "{\"portforwards\": {\"ssh\": [{\"to\": \"192.0.2.1:1\",\n\"to\": \"192.0.2.2:2\"}]}}".into(),
            keep("to", 1),
        ),
        (
            "{\"a\": [[{\"b\": [{\"c\": 1,\n\"\\u0063\": 2}]}]]}".into(),
            keep("c", 1),
        ),
        (
            format!("{{\"ssh\": [{{\"{long}\": 1,\n\"{long}\": 2}}]}}"),
            keep(&format!("{}…", "k".repeat(63)), 1),
        ),
        (
            "{\"ssh\": [{\"\\u001b[31m\": 1,\n\"\\u001b[31m\": 2}]}".into(),
            keep("\\u001b[31m", 1),
        ),
        (
            "{\"kinds\":{\"shop\":{\"program\":\"a\"},\n\"shop\":{\"program\":\"b\"}}}".into(),
            "\"shop\" is written twice in \"kinds\", again at line 2, column 1: put both into one".into(),
        ),
    ] {
        assert_eq!(repeated_key_problem(&text), Some(problem), "{text}");
    }
}

// Node checks every file against the kinds of ksproxy, whatever was read before it.
#[test]
fn the_kinds_of_another_inventory_change_nothing() {
    let raw = json!({"kinds": {"shop": {"program": "x"}}, "shop": [target()]});
    let first = validate_inventory(&raw, &kinds()).unwrap();
    let again = validate_inventory(&raw, &first.kinds(&kinds())).unwrap();
    assert_eq!(again.targets(), first.targets());
    assert_eq!(own_keys(&again.kinds(&first.kinds(&kinds()))), ["shop"]);
}

// src/portforward.js: ADDRESS_KINDS. The three kinds of 0.29.0 take their host and port from "to".
#[test]
fn the_kinds_of_0_29_0_take_their_address_from_a_portforward() {
    for key in ["oracle", "cassandra", "mssql"] {
        let all = kinds().0.into_iter().map(|base| {
            if base.names().key != key {
                return base;
            }
            let names = base.names();
            let brokered: Arc<dyn Kind> = Arc::new(Command {
                base,
                names,
                own: false,
                definition: Object::new(),
            });
            brokered
        });
        let all = Kinds(all.collect());
        let mut raw = json!({
            "portforwards": {"ssh": [{"name": "p", "to": "db1.example.com:1521", "host": "bastion1"}]},
            key: [{"name": "erp-db", "portforward": "p"}],
        });
        let inventory = validate_inventory(&raw, &all).unwrap();
        let target = &inventory.targets()[key][0];
        assert_eq!(
            (&target["host"], &target["port"]),
            (&json!("db1.example.com"), &json!(1521)),
            "{key}"
        );
        raw[key][0]["host"] = "web1.example.com".into();
        let refused = validate_inventory(&raw, &all).err().map(|e| e.0);
        let text = format!("{key} \"erp-db\": host and port come from portforward p; leave them out");
        assert_eq!(refused, Some(text), "{key}");
    }
}

#[test]
fn an_inventory_error_is_cleaned_for_the_terminal() {
    let folder = std::env::temp_dir().join(format!("ksp-own-{}", tmp_names::tag()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("inventory.json");
    for text in [r#"{"ssh": [], "\u001b[31m": 1}"#, r#"{"targets": {"\u001b[31m": []}}"#] {
        std::fs::write(&file, text).unwrap();
        let error = load_inventory(file.to_str().unwrap(), "ksproxy init", &kinds())
            .unwrap_err()
            .0;
        assert!(error.contains("\\u001b[31m") && !error.contains('\u{1b}'), "{error:?}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
