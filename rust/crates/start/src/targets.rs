//! The selection of targets and ports (`chooseTargets`, `chosenNames` of src/start.js) and what src/start-many.js has
//! that `doctor` and `expose` take too.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ksp_base::traits::{Boxed, Kind, Kinds};
use ksp_base::{Env, Object};
use ksp_inventory::inventory::Inventory;
use ksp_inventory::select::Item;
use serde_json::Value;

use crate::input::Input;
use crate::io::Io;
use crate::owner_ports::OwnerForward;
use crate::signals::ProcessSignals;
use crate::table::ChosenName;

/// The names given for each kind, by kind key, and for the ports of the owner.
#[derive(Debug, Clone, Default)]
pub struct Named {
    pub kinds: BTreeMap<String, Vec<String>>,
    pub ports: Option<Vec<String>>,
}

/// What a run opens: the targets in the order of the kinds and then of the selection, and the ports of the owner.
#[derive(Clone, Default)]
pub struct Selection {
    pub targets: Vec<(Arc<dyn Kind>, Object)>,
    pub ports: Vec<OwnerForward>,
}

/// The picker of the targets (`pick`).
pub trait Picker: Send + Sync {
    /// None: cancelled.
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>>;
}

/// The picker on the terminal of this process: `checkbox` of src/select.js on the one reader.
pub fn picker(input: &Input, io: &Io, signals: &ProcessSignals) -> Arc<dyn Picker> {
    todo!()
}

/// `chooseTargets`. `picker` None: standard input is no terminal. The error is the line to print.
pub async fn choose_targets(
    kinds: &Kinds,
    inventory: &Inventory,
    all: bool,
    named: &Named,
    picker: Option<&dyn Picker>,
) -> Result<Selection, String> {
    todo!()
}

/// `chosenNames`.
pub fn chosen_names(project: Option<&str>, selection: &Selection) -> Vec<ChosenName> {
    todo!()
}

/// Why `load_project` gave no inventory.
pub enum NotLoaded {
    /// An error of the inventory: its text is printed as it is.
    Inventory(String),
    /// What Node throws, such as a project name that breaks the rule.
    Other(String),
}

/// `loadProject`.
pub fn load_project(kinds: &Kinds, project: Option<&str>, env: &Env) -> Result<Inventory, NotLoaded> {
    todo!()
}

/// `runningSession`: the live session of the project.
pub fn running_session(project: Option<&str>, env: &Env) -> Option<Value> {
    todo!()
}

/// `notRunning`: the projects without a live session; `on_running` gets each other one with the pid of its session.
pub fn not_running(
    projects: &[Option<String>],
    env: &Env,
    on_running: &mut dyn FnMut(Option<&str>, i64),
) -> Vec<Option<String>> {
    todo!()
}

/// `servedEnvs`: what `expose` serves each project with, without the credential variables of every listed project.
pub fn served_envs(
    kinds: &Kinds,
    projects: &[Option<String>],
    inventories: &[&Inventory],
    env: &Env,
) -> HashMap<Option<String>, Env> {
    todo!()
}

/// `nameOf`: `default` for None.
pub fn name_of(project: Option<&str>) -> &str {
    todo!()
}

/// `withoutVariables`.
pub fn without_variables(env: &Env, names: &[String]) -> Env {
    todo!()
}

/// `EVERY_RUNNING` of src/start-many.js.
pub const EVERY_RUNNING: &str = "every project is already running";
