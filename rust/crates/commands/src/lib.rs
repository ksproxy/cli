//! The part `commands` of ksproxy: the command line (src/cli.js) and its commands (doctor, validate, portforward,
//! expose, secrets). See "Wave 2" of rust/INTERFACES.md.

// Until the part is ported: its bodies are `todo!()`. The session that ports it takes this line out.
#![allow(unused_variables, dead_code)]

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::Kinds;

/// `runCli`: the whole command line, with the words after the program name; the exit code. It prints every error
/// itself. It needs a runtime of several threads.
///
/// What it started is closed when it returns; what runs on a blocking thread may not be (scrypt, up to about 2 s).
pub async fn run(args: Vec<String>, env: Env, kinds: Arc<Kinds>) -> i32 {
    todo!()
}
