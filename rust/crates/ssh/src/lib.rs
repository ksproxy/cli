//! The part `ssh` of ksproxy: the kind `ssh`, the shared connections, the login with a saved password and the tunnels
//! (src/kinds/ssh/, src/kinds/engines/tunnel.js and src/ssh-askpass.js).

#[cfg(test)]
mod alone;
pub mod askpass;
pub mod connection_words;
mod error_lines;
mod fault;
pub mod init;
mod kind;
pub mod listener;
pub mod master;
mod password_login;
mod repeat;
pub mod shared;
pub mod ssh_askpass;
pub mod stream;
pub mod tunnel;
mod warnings;

pub use error_lines::{Route, route_master_stderr};
pub use kind::SshKind;
