//! The part `commands` of ksproxy: the command line (src/cli.js) and its commands (doctor, validate, portforward,
//! expose, secrets). See "Wave 2" of rust/INTERFACES.md.

// Until the part is ported: some bodies are `todo!()`. The last step takes this line out.
#![allow(unused_variables, dead_code)]

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::Kinds;
use ksp_start::io::Io;

pub mod cli;
mod doctor;
pub mod expose_cli;
pub mod portforward_cli;
pub mod secrets_cli;
mod validate;

pub use doctor::DoctorLimits;
mod visible;

pub use cli::{Host, Stdio, main};

/// `runCli`: the whole command line, with the words after the program name; the exit code. It prints every error
/// itself. It needs a runtime of several threads.
///
/// What it started is closed when it returns; what runs on a blocking thread may not be (scrypt, up to about 2 s).
pub async fn run(args: Vec<String>, env: Env, kinds: Arc<Kinds>) -> i32 {
    run_with(args, env, Host::new(kinds, Io::own())).await
}

/// `run` with what a test replaces.
pub async fn run_with(args: Vec<String>, env: Env, host: Host) -> i32 {
    match main(&args, env, &host).await {
        Ok(code) => code,
        Err(message) => {
            host.io.stderr.write(&format!("ksproxy: {message}\n")).ok();
            1
        }
    }
}
