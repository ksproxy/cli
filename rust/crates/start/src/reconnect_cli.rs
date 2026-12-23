//! src/reconnect-cli.js: `ksproxy reconnect`.

use ksp_base::Env;
use ksp_base::traits::Kinds;

use crate::io::Io;

pub const RECONNECT_USAGE: &str = "usage: ksproxy reconnect [--project NAME] TARGET";

/// What `takeProject` gave.
pub struct Reconnect<'a> {
    pub project: Option<&'a str>,
    /// `--project` was given.
    pub named: bool,
    pub rest: &'a [String],
}

/// The exit code, or the message of a usage error, which the command line prints with the usage (exit 2).
pub async fn reconnect_command(kinds: &Kinds, taken: Reconnect<'_>, env: &Env, io: &Io) -> Result<i32, String> {
    todo!()
}
