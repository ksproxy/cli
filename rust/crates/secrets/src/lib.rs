//! The part `secrets` of ksproxy (plans: rust, section 2): the encrypted store and its key, the keychain, the sources of
//! a credential, the private files of a session and the questions at the terminal.

pub mod cleared;
#[cfg(test)]
mod fakes;
pub mod keychain;
pub mod secret_command;
pub mod secret_file;
pub mod secret_sources;
#[cfg(test)]
mod temp;
pub mod terminal;
pub mod vault;
pub mod vault_access;
