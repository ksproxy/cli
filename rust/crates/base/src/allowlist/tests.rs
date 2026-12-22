//! The recorded answers of src/allowlist.js, and the cases of its tests that no answer holds (CASES-rules.md).

mod decisions;
mod naming;
mod recorded;

/// The words of a command, split at single spaces.
fn words(command: &str) -> Vec<String> {
    command.split(' ').map(str::to_owned).collect()
}

fn rules(rules: &[&str]) -> super::Allow {
    super::Allow::Rules(rules.iter().map(|rule| (*rule).to_owned()).collect())
}
