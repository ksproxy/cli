//! The Node that the tests beside the Node version compare with: the one that the first set variable of the names
//! names, else /opt/node24, else `node` of PATH. Which one it is goes to standard error, also from a test that passes:
//! a run that was meant to compare with one version must not pass beside another one unnoticed.

use std::collections::BTreeSet;
use std::io::Write;
use std::sync::{Mutex, PoisonError};

use ksp_base::{Env, exec, js};

// The lines that this test program has said.
static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

// Straight to the descriptor: the test harness keeps what `eprintln` writes of a test that passes.
fn say(line: String) {
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if !said.contains(&line) {
        std::io::stderr().write_all(format!("{line}\n").as_bytes()).ok();
        said.insert(line);
    }
}

// Its version, when it is one that can be compared with.
fn usable(node: &str) -> Option<String> {
    let env: Env = std::env::vars().collect();
    let output = exec::command(node, &env).arg("--version").output().ok()?;
    let version = js::trim(&String::from_utf8_lossy(&output.stdout)).to_owned();
    (version.starts_with("v24.") || version.starts_with("v26.")).then_some(version)
}

// The first of the variables that names something. An empty one is as unset: `A=x B="$A" command` leaves B empty.
fn named<'n>(names: &[&'n str], read: impl Fn(&str) -> Option<String>) -> Option<(&'n str, String)> {
    let set = |name: &&'n str| Some((*name, read(name).filter(|value| !value.is_empty())?));
    names.iter().find_map(set)
}

#[test]
fn an_empty_variable_names_no_node() {
    let read = |name: &str| (name != "C").then(|| if name == "A" { String::new() } else { "node".to_owned() });
    assert_eq!(named(&["A", "B"], read), Some(("B", "node".to_owned())));
    assert_eq!(named(&["A", "C"], read), None);
}

/// The Node to compare with, or None: there is no Node 24 or 26, or no `source` of the Node version. Panics when a
/// variable names one that cannot be compared with: another one would be taken in its place.
pub fn chosen(names: &[&str], source: &str) -> Option<String> {
    let named = named(names, |name| std::env::var(name).ok());
    let found = match named {
        Some((name, node)) => {
            let version = usable(&node).unwrap_or_else(|| panic!("{name}={node} is no Node 24 or 26"));
            Some((node, version))
        }
        None => ["/opt/node24/bin/node", "node"]
            .into_iter()
            .find_map(|node| Some((node.to_owned(), usable(node)?))),
    };
    let found = found.filter(|_| std::fs::metadata(source).is_ok());
    let variable = names.first().copied().unwrap_or_default();
    say(match &found {
        Some((node, version)) => format!("beside Node: compared with {version} ({node}); {variable} names another"),
        None => format!("beside Node: nothing is compared, there is no Node 24 or 26, or no {source}"),
    });
    found.map(|(node, _)| node)
}
