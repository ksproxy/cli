//! The part `commands` of ksproxy: the command line (src/cli.js) and its commands (doctor, validate, portforward,
//! expose, secrets). See "Wave 2" of rust/INTERFACES.md.

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::Kinds;
use ksp_start::io::Io;

pub mod cli;
mod doctor;
pub mod expose_cli;
mod outer;
pub mod portforward_cli;
pub mod secrets_cli;
mod validate;

pub use doctor::DoctorLimits;
mod visible;

pub use cli::{Host, Stdio, main};
use outer::{Watched, caught};

/// `runCli`: the whole command line, with the words after the program name; the exit code. It prints every error
/// itself. It needs a runtime of several threads.
///
/// What it started is closed when it returns; what runs on a blocking thread may not be (scrypt, up to about 2 s).
pub async fn run(args: Vec<String>, env: Env, kinds: Arc<Kinds>) -> i32 {
    run_with(args, env, Host::new(kinds, Io::own())).await
}

/// `run` with what a test replaces.
pub async fn run_with(args: Vec<String>, env: Env, mut host: Host) -> i32 {
    let stdout = Watched::new(host.io.stdout.clone());
    host.io.stdout = stdout.clone();
    // A panic ends with 1, as an error that nothing caught ends Node.
    let code = match caught(main(&args, env, &host)).await {
        Some(Ok(code)) => code,
        Some(Err(message)) => {
            host.io.stderr.write(&format!("ksproxy: {message}\n")).ok();
            1
        }
        None => 1,
    };
    let Some(error) = stdout.failed() else {
        return code;
    };
    host.io.stderr.write(&format!("ksproxy: {error}\n")).ok();
    1
}
