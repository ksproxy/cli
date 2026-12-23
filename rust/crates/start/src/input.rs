//! Standard input. The picker (ksp-inventory), the questions (ksp-secrets) and the full screen read it, one after the
//! other: **one** reader owns it, so that no typed key is lost between them and none is left for the shell. A command
//! makes one `Input` and every reader of it comes from there; none uses `Terminal::new` or `select::checkbox`.
//!
//! The descriptor is read **only while a `Chunks` or a `Keys` lives**: else the keys of an ssh or of a credential command
//! that asks on the same terminal would be taken from it. A `Chunks` takes one piece at a time from the `Input`, and what a
//! reader leaves goes back to it, for the next one. What is still unread is taken from the terminal **at the end of a
//! reader** only: what is typed while none lives is the shell's, as with Node.

use std::os::fd::RawFd;
use std::sync::Arc;

use ksp_base::traits::OwnerTerminal;
use ksp_inventory::select::Chunks;
use ksp_secrets::terminal::{Console, Keys};

use crate::io::Io;

/// `interrupt` of a terminal: what a Ctrl-C at a question does to the program.
pub type Interrupt = Arc<dyn Fn() + Send + Sync>;

/// **Drop** of the last clone reads nothing: each reader ended its own reading.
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

    /// The console of this input, for `Terminal::with`; its prompts go to `io.stderr`.
    pub fn console(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn Console> {
        todo!()
    }

    /// `makeTerminal`: `Terminal::with(self.console(io, interrupt))`.
    pub fn terminal(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn OwnerTerminal> {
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
