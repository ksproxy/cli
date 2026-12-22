//! test/kind-contract.js, for the SQL kinds, and the golden files of the tool list and the notes.

use ksp_base::traits::{Detail, Kind, Names, Tool, TunnelWay, ValidateCtx};
use ksp_base::{Object, js, stand_ins};
use ksp_sql::sqlite::Sqlite;
use ksp_sql::{mysql, postgres};
use serde_json::json;
use std::collections::BTreeSet;

fn all() -> Vec<Box<dyn Kind>> {
    vec![Box::new(postgres::kind()), Box::new(mysql::kind()), Box::new(Sqlite)]
}

fn keeps_the_contract(kind: &dyn Kind) {
    let Names {
        key,
        flag,
        label,
        word,
        noun,
        count_noun,
    } = *kind.names();
    let name = |text: &str| {
        text.starts_with(|c: char| c.is_ascii_lowercase())
            && text
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    assert!(name(key) && name(label) && label.len() <= 4);
    if let Some(flag) = flag {
        assert!(name(flag) && !["all", "verbose", "help", "version"].contains(&flag));
    }
    assert!([word, noun, count_noun].iter().all(|text| !text.is_empty()));

    // The names that the stand-in list of the 14 kinds holds for this one, and no other kind has them.
    let others = stand_ins::kinds();
    let listed = others.0.iter().find(|k| k.names().key == key).expect("in the list");
    let names = |k: &dyn Kind| {
        let n = k.names();
        (n.key, n.flag, n.label, n.word, n.noun, n.count_noun, k.tool().name)
    };
    assert_eq!(names(kind), names(listed.as_ref()));
    for other in others.0.iter().filter(|k| k.names().key != key) {
        for mine in [key, label, kind.tool().name] {
            assert!(![other.names().key, other.names().label, other.tool().name].contains(&mine));
        }
    }

    let Tool {
        name,
        name_key,
        detail_key,
        ref detail,
    } = *kind.tool();
    assert!(matches!(detail, Detail::Text));
    let definition = kind.definition();
    assert_eq!(definition["name"], name);
    for key in [name_key, detail_key] {
        assert!(definition["inputSchema"]["properties"][key].is_object(), "{key}");
    }
    assert!(kind.listed() && kind.brokered() && kind.has_word_places());
    assert!(kind.tool_bullet().contains(name));
    assert!(!kind.cut_hint().expect("a hint").contains('\n'));
    assert!(!kind.back_message().is_empty());
    assert!(kind.close_limit().is_none());

    // A kind with an empty sample (sqlite) is tried on an entry of its own.
    let mut entries: Vec<Object> = kind.sample();
    if entries.is_empty() {
        let entry = json!({"name": "shop", "file": "/srv/shop/shop.db", "allow": ["select 1"]});
        entries.extend(entry.as_object().cloned());
    }
    for entry in entries {
        assert!(!entry.contains_key("tunnel"));
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let target = kind.validate(&entry, "a \"sample\"", &mut ctx).expect("the sample");
        assert_eq!(target["kind"], key);
        // shownSecrets names only variables of secrets.
        let secrets = kind.secrets(&target);
        assert!(
            kind.shown_secrets(&target)
                .iter()
                .all(|name| secrets.env.contains(name))
        );
    }
}

#[test]
fn the_kinds_keep_the_contract() {
    for kind in all() {
        keeps_the_contract(kind.as_ref());
    }
    assert_eq!(postgres::kind().tunnel_way(), TunnelWay::Listener);
    assert_eq!(Sqlite.tunnel_way(), TunnelWay::Runs);
}

// The tool, its line, the sample and the fixed texts, as Node has them (cases/kinds.json: the golden files of the
// Node version hold no SQL tool).
#[test]
fn the_fixed_parts_of_the_kinds_are_those_of_node() {
    let node = js::parse(include_str!("cases/kinds.json")).expect("JSON");
    for kind in all() {
        let want = &node[kind.names().key];
        let sample: Vec<serde_json::Value> = kind.sample().into_iter().map(Into::into).collect();
        let got = json!({
            "definition": kind.definition(),
            "bullet": kind.tool_bullet(),
            "backMessage": kind.back_message(),
            "cutHint": kind.cut_hint(),
            "sample": sample,
        });
        assert_eq!(js::stringify(&got), js::stringify(want));
    }
}
