//! test/kind-contract.js, for the kind kubernetes.

use ksp_base::traits::{Detail, Kind, Names, Tool, ValidateCtx};
use ksp_base::{Env, Object, js, stand_ins};
use ksp_kube::KubeKind;
use std::collections::BTreeSet;

#[test]
fn the_kind_keeps_the_contract() {
    let Names {
        key,
        flag,
        label,
        word,
        noun,
        count_noun,
    } = *KubeKind.names();
    let name = |text: &str| {
        text.starts_with(|c: char| c.is_ascii_lowercase())
            && text
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    let flag = flag.expect("a flag");
    assert!(name(key) && name(flag) && name(label) && label.len() <= 4);
    assert!(!["all", "verbose", "help", "version"].contains(&flag));
    assert!([word, noun, count_noun].iter().all(|text| !text.is_empty()));

    // The names that the stand-in list of the 14 kinds holds for this one, and no other kind has them.
    let others = stand_ins::kinds();
    let listed = others.0.iter().find(|k| k.names().key == key).expect("in the list");
    let names = |k: &dyn Kind| {
        let n = k.names();
        (n.key, n.label, n.word, n.noun, n.count_noun, k.tool().name)
    };
    assert_eq!(names(&KubeKind), names(listed.as_ref()));
    for other in others.0.iter().filter(|k| k.names().key != key) {
        for mine in [key, label, KubeKind.tool().name] {
            assert!(![other.names().key, other.names().label, other.tool().name].contains(&mine));
        }
    }

    let Tool {
        name,
        name_key,
        detail_key,
        ref detail,
    } = *KubeKind.tool();
    assert!(matches!(detail, Detail::Words));
    let definition = KubeKind.definition();
    assert_eq!(definition["name"], name);
    for key in [name_key, detail_key] {
        assert!(definition["inputSchema"]["properties"][key].is_object(), "{key}");
    }
    assert!(KubeKind.listed() && !KubeKind.brokered() && KubeKind.has_word_places());
    assert!(KubeKind.tool_bullet().contains(name));
    assert!(!KubeKind.cut_hint().expect("a hint").contains('\n'));
    assert!(!KubeKind.back_message().is_empty());
    let close = KubeKind.close_limit().expect("a close limit");
    assert_eq!((close.name, close.limit.as_millis()), ("kubeCloseMs", 20_000));

    let entries: Vec<Object> = KubeKind.sample();
    assert!(!entries.is_empty());
    for entry in entries {
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let target = KubeKind
            .validate(&entry, "kubernetes \"lab\"", &mut ctx)
            .expect("the sample");
        assert_eq!(target["kind"], key);
        assert_eq!(
            KubeKind
                .prepare(std::slice::from_ref(&target), &Env::new())
                .map(|m| m.len()),
            Ok(0)
        );
    }
}

// test/golden.test.js: the tool and its line, as Node writes them.
#[test]
fn the_tool_and_its_line_are_those_of_the_golden_files() {
    let tools = js::parse(include_str!("../../../../test/golden/tools.json")).expect("JSON");
    let list = tools["tools"].as_array().expect("a list");
    let golden = list.iter().find(|tool| tool["name"] == "kubectl").expect("the tool");
    assert_eq!(js::stringify(&KubeKind.definition()), js::stringify(golden));
    let notes = include_str!("../../../../test/golden/agent-md.txt");
    assert!(notes.contains(KubeKind.tool_bullet()));
}
