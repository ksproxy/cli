//! test/kind-contract.js, for the kind ssh.

use ksp_base::traits::{Detail, Kind, Names, Tool, ValidateCtx};
use ksp_base::{Object, js, stand_ins};
use ksp_ssh::SshKind;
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
    } = *SshKind.names();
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
        (n.key, n.label, n.word, k.tool().name)
    };
    assert_eq!(names(&SshKind), names(listed.as_ref()));
    for other in others.0.iter().filter(|k| k.names().key != key) {
        for mine in [key, label, SshKind.tool().name] {
            assert!(![other.names().key, other.names().label, other.tool().name].contains(&mine));
        }
    }

    let Tool {
        name,
        name_key,
        detail_key,
        ref detail,
    } = *SshKind.tool();
    assert!(matches!(detail, Detail::Text));
    let definition = SshKind.definition();
    assert_eq!(definition["name"], name);
    for key in [name_key, detail_key] {
        assert!(definition["inputSchema"]["properties"][key].is_object(), "{key}");
    }
    assert!(SshKind.listed() && !SshKind.brokered());
    assert!(SshKind.tool_bullet().contains(name));
    assert!(!SshKind.cut_hint().expect("a hint").contains('\n'));
    assert!(!SshKind.back_message().is_empty());
    let close = SshKind.close_limit().expect("a limit");
    assert_eq!((close.name, close.limit.as_millis()), ("sshCloseMs", 15_000));
    assert!(SshKind.has_word_places());

    let entries: Vec<Object> = SshKind.sample();
    assert!(!entries.is_empty());
    for entry in entries {
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let target = SshKind.validate(&entry, "ssh \"web1\"", &mut ctx).expect("the sample");
        assert_eq!(target["kind"], key);
    }
}

// test/golden.test.js: the tool list and the notes for the agent, as Node writes them.
#[test]
fn the_tool_and_its_line_are_those_of_the_golden_files() {
    let tools = js::parse(include_str!("../../../../test/golden/tools.json")).expect("JSON");
    let list = tools["tools"].as_array().expect("a list");
    let golden = list
        .iter()
        .find(|t| t["name"] == SshKind.tool().name)
        .expect("ssh_exec");
    assert_eq!(js::stringify(&SshKind.definition()), js::stringify(golden));
    let notes = include_str!("../../../../test/golden/agent-md.txt");
    assert!(notes.lines().any(|line| line == SshKind.tool_bullet()));
}
