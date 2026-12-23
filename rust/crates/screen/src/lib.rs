//! The part `screen` of ksproxy: the full screen of `ksproxy start --interactive` (src/start-screen/).
//! See "Wave 2" of rust/INTERFACES.md.

// Until the part is ported: its bodies are `todo!()`. The session that ports it takes this line out.
#![allow(unused_variables, dead_code)]

pub mod boxes;
pub mod connect;
pub mod keys;
pub mod places;
pub mod state;
pub mod term;
#[cfg(test)]
mod testing;
pub mod view;

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::OwnerTerminal;
use ksp_start::input::Input;
use ksp_start::io::Io;
use ksp_start::live::Rows;
use ksp_start::screen_host::{Connect, Registered, ScreenHost};
use ksp_start::signals::ProcessSignals;
use ksp_start::table::ChosenName;

pub struct ScreenOptions {
    pub io: Io,
    pub env: Env,
    pub input: Input,
    pub signals: ProcessSignals,
    /// What the header says of the projects.
    pub label: String,
    /// The names are PROJECT/TARGET.
    pub several: bool,
    /// The flags with which `expose` serves those projects.
    pub serves: String,
}

/// The screen (`makeScreen`). **Drop** and `close` give the terminal back, also in a panic. The sink that `Rows` keeps
/// holds it by `Weak`; `Host::screen` is a strong `Arc` until `start` ends. `close` also forgets every `Registered`. The
/// command line calls `close` and `ksp_ssh::route_master_stderr(None)` on every way out.
pub struct Screen(Arc<()>);

impl Screen {
    pub fn new(options: ScreenOptions) -> Screen {
        todo!()
    }

    /// `host.rows`.
    pub fn rows(&self) -> Rows {
        todo!()
    }

    /// `host.terminal`: the real terminal, guarded by the rows, until the screen is open; then its bottom line.
    pub fn terminal(&self) -> Arc<dyn OwnerTerminal> {
        todo!()
    }

    /// A line that a program wrote on its own, such as the ssh of a connection.
    pub fn say(&self, line: &str) {
        todo!()
    }
}

impl ScreenHost for Screen {
    fn targets(&self, chosen: &[ChosenName]) {
        todo!()
    }
    fn register(&self, project: Registered) {
        todo!()
    }
    fn connect(&self, part: Connect) {
        todo!()
    }
    fn open(&self) -> Result<(), String> {
        todo!()
    }
    fn close(&self) {
        todo!()
    }
}
