//! src/expose.js: the list of `ksproxy expose`, the targets that it serves to the network. Each word of the command line
//! is `ENTRY[,ENTRY...]`, and an entry is PROJECT, PROJECT/KIND or PROJECT/KIND/NAME. A `*` stands for the last part
//! only, and says what leaving that part out says. The list opens nothing and allows nothing: it only says which targets
//! a caller of the listener can see.

use ksp_base::traits::Kinds;
use ksp_base::{Object, checks, js, paths};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

const FORM: &str = "write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME";

/// Which targets of a project are exposed, by the key of the kind and the name; `exposedOf` of the JavaScript.
pub type Only = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub text: String,
    /// None for the default project.
    pub project: Option<String>,
    /// The key of a kind.
    pub kind: Option<String>,
    /// The name of a target.
    pub name: Option<String>,
}

impl Entry {
    // Whether the entry, of this project, names the target.
    fn names(&self, kind: &str, name: &str) -> bool {
        self.kind.as_deref().is_none_or(|own| own == kind) && self.name.as_deref().is_none_or(|own| own == name)
    }
}

fn parse_entry(kinds: &Kinds, text: &str) -> Result<Entry, String> {
    let shown = if text.is_empty() { "\"\"" } else { text };
    let malformed = || format!("{shown}: {FORM}");
    let mut parts: Vec<&str> = text.split('/').collect();
    // The parts are counted as written, a * too.
    if parts.len() > 3 {
        return Err(malformed());
    }
    if parts.len() > 1 && parts.last() == Some(&"*") {
        parts.pop();
    }
    let mut parts = parts.into_iter();
    let (project, word, name) = (parts.next().unwrap_or_default(), parts.next(), parts.next());
    let named = |part: Option<&str>| part.is_none_or(checks::is_target_name);
    if !paths::is_project_name(project) || !named(word) || !named(name) {
        return Err(malformed());
    }
    let kind = match word {
        None => None,
        Some(word) => {
            let found = kinds.iter().find(|kind| {
                let names = kind.names();
                names.key == word || names.flag == Some(word)
            });
            let found = found.ok_or_else(|| format!("{text}: {word} is no kind of target"))?;
            Some(found.names().key.to_owned())
        }
    };
    Ok(Entry {
        text: text.to_owned(),
        project: (project != paths::PROJECT_DEFAULT).then(|| project.to_owned()),
        kind,
        name: name.map(str::to_owned),
    })
}

/// The entries of the words of the command line, each entry once however often and however it is written, or the text
/// for the first one that cannot be read.
pub fn parse_expose<S: AsRef<str>>(kinds: &Kinds, words: &[S]) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = Vec::new();
    for text in words.iter().flat_map(|word| word.as_ref().split(',')) {
        let entry = parse_entry(kinds, text)?;
        let same =
            |known: &Entry| (&known.project, &known.kind, &known.name) == (&entry.project, &entry.kind, &entry.name);
        if !entries.iter().any(same) {
            entries.push(entry);
        }
    }
    if entries.is_empty() {
        return Err(format!("nothing is named: {FORM}"));
    }
    Ok(entries)
}

// The targets of a loaded inventory, as the key of the kind and the name.
fn targets_of<'a>(kinds: &Kinds, inventory: &'a Object) -> Vec<(&'static str, &'a str)> {
    let mut targets = Vec::new();
    for kind in kinds.iter() {
        let key = kind.names().key;
        let list = inventory.get(key).and_then(Value::as_array).into_iter().flatten();
        targets.extend(list.map(|target| (key, target.get("name").and_then(Value::as_str).unwrap_or_default())));
    }
    targets
}

/// The text for the first entry that matches no target, else None. `inventories` holds the loaded inventory of each
/// project, None for the default: a project that is not in it does not exist.
pub fn expose_problem(
    kinds: &Kinds,
    entries: &[Entry],
    inventories: &HashMap<Option<String>, Object>,
) -> Option<String> {
    for entry in entries {
        let Entry {
            text,
            project,
            kind,
            name,
        } = entry;
        let shown = project.as_deref().unwrap_or(paths::PROJECT_DEFAULT);
        let Some(inventory) = inventories.get(project) else {
            return Some(format!("{text}: there is no project {shown}"));
        };
        if targets_of(kinds, inventory)
            .iter()
            .any(|(kind, name)| entry.names(kind, name))
        {
            continue;
        }
        let what: Vec<&str> = [kind.as_deref(), Some("target"), name.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        return Some(format!("{text}: the project {shown} has no {}", what.join(" ")));
    }
    None
}

/// What of one project is exposed: None when nothing of it is named. `entries` None means everything, as
/// `--all-projects --all` says.
pub fn exposed_of(entries: Option<&[Entry]>, project: Option<&str>) -> Option<Only> {
    let Some(entries) = entries else {
        return Some(Arc::new(|_, _| true));
    };
    let own: Vec<Entry> = entries
        .iter()
        .filter(|entry| entry.project.as_deref() == project)
        .cloned()
        .collect();
    (!own.is_empty())
        .then(|| Arc::new(move |kind: &str, name: &str| own.iter().any(|entry| entry.names(kind, name))) as Only)
}

/// How much of an inventory `only` exposes: "2 of 6 targets: local/work, ssh/dev", or "all 3 targets".
pub fn count_text(kinds: &Kinds, only: &Only, inventory: &Object) -> String {
    let all = targets_of(kinds, inventory);
    let mut exposed: Vec<String> = all
        .iter()
        .filter(|(kind, name)| only(kind, name))
        .map(|(kind, name)| format!("{kind}/{name}"))
        .collect();
    exposed.sort_by(|a, b| js::compare_units(a, b));
    let noun = if all.len() == 1 { "target" } else { "targets" };
    if exposed.len() == all.len() {
        return format!("all {} {noun}", all.len());
    }
    let count = format!("{} of {} {noun}", exposed.len(), all.len());
    if exposed.is_empty() {
        count
    } else {
        format!("{count}: {}", exposed.join(", "))
    }
}
