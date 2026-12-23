//! Standard input. The picker (ksp-inventory), the questions (ksp-secrets) and the full screen read it, one after the
//! other: **one** reader owns it, so that no typed key is lost between them and none is left for the shell. A command
//! makes one `Input` and every reader of it comes from there; none uses `Terminal::new` or `select::checkbox`.

use std::os::fd::RawFd;
use std::sync::Arc;

use ksp_base::traits::OwnerTerminal;
use ksp_inventory::select::Chunks;
use ksp_secrets::terminal::{Console, Keys};

/// `interrupt` of a terminal: what a Ctrl-C at a question does to the program.
pub type Interrupt = Arc<dyn Fn() + Send + Sync>;

/// **Drop** of the last clone ends the reading thread and takes what is still unread from the terminal.
#[derive(Clone)]
pub struct Input(Arc<()>);

impl Input {
    pub fn own() -> Input {
        todo!()
    }

    /// An input on another descriptor, which stays open while the `Input` lives: the tests give a pipe or a terminal of
    /// their own.
    pub fn from_fd(fd: RawFd) -> Input {
        todo!()
    }

    pub fn is_tty(&self) -> bool {
        todo!()
    }

    /// The console of this input, for `Terminal::with`; its prompts go to standard error.
    pub fn console(&self, interrupt: Interrupt) -> Arc<dyn Console> {
        todo!()
    }

    /// `makeTerminal`: `Terminal::with(self.console(interrupt))`.
    pub fn terminal(&self, interrupt: Interrupt) -> Arc<dyn OwnerTerminal> {
        todo!()
    }

    /// The pieces as `raw_checkbox` and `line_checkbox` take them.
    pub fn chunks(&self) -> Chunks {
        todo!()
    }

    /// The pieces as the full screen reads them.
    pub fn keys(&self) -> std::io::Result<Box<dyn Keys>> {
        todo!()
    }
}
