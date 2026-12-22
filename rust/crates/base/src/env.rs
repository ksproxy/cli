//! `process.env`, with the one thing that the JavaScript keeps in it under a symbol: the state folder of a run.

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};

/// An environment: the variables, a map to every reader, and the state folder that a run is given in place of its own.
/// The folder is no variable, so no variable of the system can set it, and no program gets it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Env {
    vars: BTreeMap<String, String>,
    state_folder: Option<String>,
}

impl Env {
    /// The value with nothing set, or made from what is given.
    pub fn new() -> Self {
        Self::default()
    }

    /// The environment of this process. A name or value that is no UTF-8 is read with U+FFFD, as Node reads it.
    pub fn from_process() -> Self {
        let lossy = |text: std::ffi::OsString| text.to_string_lossy().into_owned();
        std::env::vars_os()
            .map(|(name, value)| (lossy(name), lossy(value)))
            .collect()
    }

    /// A copy for a run with a state folder of its own (`ksproxy doctor` opens its targets in a temporary one).
    /// `root_state_dir` and `config_dir` never follow it, so the guards keep using the real folders.
    pub fn with_state_folder(&self, folder: &str) -> Self {
        Env {
            state_folder: Some(folder.into()),
            ..self.clone()
        }
    }

    /// The state folder of this run, when it has one of its own.
    pub fn state_folder(&self) -> Option<&str> {
        self.state_folder.as_deref()
    }
}

// The values can be credentials: the names only.
impl std::fmt::Debug for Env {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let vars: BTreeMap<&str, &str> = self.vars.keys().map(|name| (name.as_str(), "***")).collect();
        let mut shown = f.debug_struct("Env");
        shown
            .field("vars", &vars)
            .field("state_folder", &self.state_folder)
            .finish()
    }
}

impl Deref for Env {
    type Target = BTreeMap<String, String>;

    fn deref(&self) -> &Self::Target {
        &self.vars
    }
}

impl DerefMut for Env {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.vars
    }
}

impl From<BTreeMap<String, String>> for Env {
    fn from(vars: BTreeMap<String, String>) -> Self {
        Env {
            vars,
            state_folder: None,
        }
    }
}

impl<const N: usize> From<[(String, String); N]> for Env {
    fn from(vars: [(String, String); N]) -> Self {
        BTreeMap::from(vars).into()
    }
}

impl FromIterator<(String, String)> for Env {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(vars: I) -> Self {
        BTreeMap::from_iter(vars).into()
    }
}

impl Extend<(String, String)> for Env {
    fn extend<I: IntoIterator<Item = (String, String)>>(&mut self, vars: I) {
        self.vars.extend(vars);
    }
}

impl<'a> IntoIterator for &'a Env {
    type Item = (&'a String, &'a String);
    type IntoIter = std::collections::btree_map::Iter<'a, String, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.vars.iter()
    }
}

impl IntoIterator for Env {
    type Item = (String, String);
    type IntoIter = std::collections::btree_map::IntoIter<String, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.vars.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_never_sets_the_state_folder() {
        let env = Env::from([
            ("=state-folder".into(), "/evil".into()),
            ("TOKEN".into(), "s3cret".into()),
        ]);
        assert_eq!(env.state_folder(), None);
        let run = env.with_state_folder("/t");
        assert_eq!(run.state_folder(), Some("/t"));
        assert_eq!(run.clone().state_folder(), Some("/t"));
        assert_eq!(run.get("TOKEN").map(String::as_str), Some("s3cret"));
        assert!(run.iter().all(|(_, value)| value != "/t"));
        assert_eq!(Env::new().len(), 0);
    }

    #[test]
    fn debug_shows_names_and_no_value() {
        let env = Env::from([("TOKEN".into(), "s3cret".into())]).with_state_folder("/t");
        let shown = format!("{env:?}");
        assert_eq!(shown, r#"Env { vars: {"TOKEN": "***"}, state_folder: Some("/t") }"#);
    }

    #[test]
    fn the_environment_of_the_process_is_read() {
        assert_eq!(Env::from_process().get("PATH"), std::env::var("PATH").ok().as_ref());
    }
}
