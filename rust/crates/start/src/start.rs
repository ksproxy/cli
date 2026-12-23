//! `start` of src/start.js.

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::{Kinds, OwnerTerminal};
use ksp_base::trust::CaFile;
use ksp_wire::log_format::Format;

use crate::input::Input;
use crate::io::Io;
use crate::live::Rows;
use crate::screen_host::ScreenHost;
use crate::signals::ProcessSignals;
use crate::targets::Named;

#[derive(Default)]
pub struct StartOptions {
    pub all: bool,
    pub verbose: bool,
    /// `--view`.
    pub web: bool,
    pub named: Named,
    /// `--log-format`; with one there is no table.
    pub log_format: Option<Format>,
}

/// `host` of `start` and `startMany`, as the command line gives it. The part adds what its own tests replace.
#[non_exhaustive]
pub struct Host {
    pub kinds: Arc<Kinds>,
    pub io: Io,
    pub input: Input,
    pub signals: ProcessSignals,
    /// The full screen of `--interactive`; its rows and its terminal then go in the two fields below.
    pub screen: Option<Arc<dyn ScreenHost>>,
    pub rows: Option<Rows>,
    pub terminal: Option<Arc<dyn OwnerTerminal>>,
    pub extra_ca_files: Vec<CaFile>,
}

impl Host {
    pub fn new(kinds: Arc<Kinds>, io: Io, input: Input, signals: ProcessSignals) -> Host {
        Host {
            kinds,
            io,
            input,
            signals,
            screen: None,
            rows: None,
            terminal: None,
            extra_ca_files: Vec::new(),
        }
    }
}

/// `start` of one project; `env` names it. The exit code, or what Node throws.
pub async fn start(options: StartOptions, env: Env, host: Host) -> Result<i32, String> {
    todo!()
}
