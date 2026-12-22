//! The part `ssh` of ksproxy: the kind `ssh`, the shared connections, the login with a saved password and the tunnels
//! (src/kinds/ssh/, src/kinds/engines/tunnel.js and src/ssh-askpass.js).

pub mod askpass;
pub mod connection_words;
pub mod init;
mod kind;
pub mod master;
pub mod ssh_askpass;
pub mod tunnel;
mod warnings;

pub use kind::SshKind;
