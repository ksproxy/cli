//! What `start` knows of the full screen of `--interactive` (`host.screen`); the part `screen` implements it.

use std::sync::Arc;

use ksp_base::traits::Boxed;
use ksp_secrets::vault_access::VaultAccess;
use ksp_web::fields::Item;
use ksp_wire::control::Message;
use ksp_wire::log_format::RuleFinder;

use crate::table::ChosenName;

/// Takes each message of a reconnect, as `ControlSend::send` does; false when it could not be sent, which ends a browser
/// login that shows its address this way. The screen gives true.
pub type Reply = Arc<dyn Fn(&Message) -> bool + Send + Sync>;

/// `reconnect(name, send)`; false when it failed inside. The reconnect runs as a task of `start`: **a future that is
/// dropped stops nothing.**
pub type Reconnect = Arc<dyn Fn(String, Reply) -> Boxed<'static, bool> + Send + Sync>;

/// The item of a selected target of the session, by name.
pub type ItemOf = Arc<dyn Fn(&str) -> Option<Item> + Send + Sync>;

/// What one project gives the screen once it is ready (`screen.register`). The screen holds it, so its closures hold
/// the state of `start` by `Weak`.
pub struct Registered {
    pub project: Option<String>,
    pub reconnect: Reconnect,
    pub vault: Arc<VaultAccess>,
    pub rule_text: RuleFinder,
    pub item: ItemOf,
}

/// A part of what the page of the key `c` shows.
pub enum Connect {
    /// The address of the web page.
    Web(String),
    WebEnded,
    /// The command for an agent on this machine.
    Local(String),
}

/// None of these calls may wait, and `start` holds no lock while it calls one.
pub trait ScreenHost: Send + Sync {
    /// The chosen targets, for the table.
    fn targets(&self, chosen: &[ChosenName]);
    fn register(&self, project: Registered);
    fn connect(&self, part: Connect);
    /// Takes the terminal and the rows. An error stops the run.
    fn open(&self) -> Result<(), String>;
    /// Gives the terminal back and forgets every `Registered`; more than once is one close.
    fn close(&self);
    /// Ready when the screen's own work failed (a panic): the words of it. The terminal is back by then and
    /// `ksproxy: internal error` is written. Never ready otherwise.
    fn failed(&self) -> Boxed<'static, String> {
        Box::pin(std::future::pending())
    }
}
