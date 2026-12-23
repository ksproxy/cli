//! src/owner-ports.js: the port forwards with a `localPort`, for the owner's own programs. It is here and not in the
//! commands because `start` opens them too.

use std::sync::Arc;

use ksp_base::opening_line::Opening;
use ksp_base::traits::{Boxed, Stop};
use ksp_base::{Object, audit};
use ksp_inventory::inventory::Inventory;
use ksp_kube::routes::Again;
use ksp_wire::control::Message;
use serde_json::Value;

use crate::routes::Routes;

/// The kind column of their lines.
pub const OWNER_LABEL: &str = audit::PORT_KIND;

#[derive(Clone)]
pub struct OwnerForward {
    pub name: String,
    pub description: String,
    /// None for a forward with a connection of its own and no `localPort`, which `doctor` alone selects, to try it.
    pub local_port: Option<u16>,
    /// Never shown.
    pub route: Object,
}

/// `ownerForwards`: those with a `localPort`.
pub fn owner_forwards(inventory: &Inventory) -> Vec<OwnerForward> {
    todo!()
}

/// `withoutLocalPort`: the refusal of the first of `names` that is a forward without `localPort`.
pub(crate) fn without_local_port(inventory: &Inventory, names: &[String]) -> Option<String> {
    todo!()
}

/// `portBusy`: something holds the port or answers on it.
pub async fn port_busy(port: u16) -> bool {
    todo!()
}

/// `taken(port, again)`: why the port may not open.
pub type Taken = Arc<dyn Fn(u16, bool) -> Boxed<'static, Option<String>> + Send + Sync>;

/// A lifecycle or log entry.
pub type Entry = Arc<dyn Fn(Object) + Send + Sync>;

pub struct PortsSetup {
    pub masters: Arc<Routes>,
    pub lifecycle: Entry,
    /// An entry that is only logged.
    pub record: Entry,
    /// The state of a port changed.
    pub changed: Arc<dyn Fn() + Send + Sync>,
    pub opening: Option<Opening>,
    pub stop: Stop,
    pub taken: Taken,
    /// The DOWN text in place of that of `start`.
    pub gone: Option<String>,
}

/// The ports of one run. **Drop:** every listener and every joined connection ends; `close_all` waits for them.
pub struct OwnerPorts(());

impl OwnerPorts {
    pub fn new(forwards: Vec<OwnerForward>, setup: PortsSetup) -> OwnerPorts {
        todo!()
    }

    /// Each port in order, unless `stopped`.
    pub async fn open_all(&self, stopped: &(dyn Fn() -> bool + Send + Sync)) {
        todo!()
    }

    /// One health round.
    pub async fn check(&self) {
        todo!()
    }

    /// How many are not skipped.
    pub fn count(&self) -> usize {
        todo!()
    }

    /// Whether `name` is a port of this run.
    pub(crate) fn has(&self, name: &str) -> bool {
        todo!()
    }

    /// `{ name, description, state }` of each, for `session.json`.
    pub(crate) fn list(&self) -> Vec<Value> {
        todo!()
    }

    /// Closes the port, opens its route again and then the port; the messages for `ksproxy reconnect`.
    pub(crate) async fn reconnect(&self, name: &str, stop: Stop, again: Option<Again>) -> Vec<Message> {
        todo!()
    }

    pub async fn close_all(&self) {
        todo!()
    }
}
