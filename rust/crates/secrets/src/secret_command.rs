//! src/secret-command.js: a credential command that the owner names in the inventory, and the value in the bytes of a
//! source.

use crate::cleared::Cleared;
use ksp_base::Env;
use ksp_base::exec::{Options, run};
use ksp_base::traits::Stop;
use std::time::Duration;

#[cfg(test)]
mod tests;

/// The time limit of a credential command.
pub const SECRET_COMMAND_LIMIT: Duration = Duration::from_millis(120_000);
/// The most bytes that a value may have.
pub const SECRET_MAX_BYTES: usize = 65_536;

/// What a value that cannot be used holds, as a text says it after its source: the command printed ..., the file holds
/// ...
pub const UNUSABLE_VALUE: &str = "more than 64 KiB, a NUL character or text that is not UTF-8";

/// What the bytes of a source hold.
#[derive(PartialEq, Eq)]
pub enum ValueOf {
    /// 1 byte to 64 KiB.
    Value(String),
    Empty,
    /// More bytes, a NUL character or bytes that are not UTF-8.
    Unusable,
}

impl std::fmt::Debug for ValueOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ValueOf::Value(_) => "Value(***)",
            ValueOf::Empty => "Empty",
            ValueOf::Unusable => "Unusable",
        })
    }
}

/// The value in the bytes of a source: one line end, LF or CR LF, at the very end is taken off, and the rest is kept, a
/// byte order mark too. Bytes that cannot be used are cleared.
pub fn value_of(bytes: Vec<u8>) -> ValueOf {
    let mut text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            drop(Cleared::new(error.into_bytes()));
            return ValueOf::Unusable;
        }
    };
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    if text.is_empty() {
        return ValueOf::Empty;
    }
    if text.contains('\0') || text.len() > SECRET_MAX_BYTES {
        drop(Cleared::from(text));
        return ValueOf::Unusable;
    }
    ValueOf::Value(text)
}

/// How a credential command runs.
pub struct SecretRun<'a> {
    /// Its whole environment: that of start without the credential variables.
    pub env: &'a Env,
    pub stop: Option<Stop>,
    pub limit: Duration,
    /// It has the terminal for its questions, and one that is stopped ends with the programs below it. False for a
    /// reconnect: its standard input is /dev/null, so it cannot ask a question, its standard error is collected, counts
    /// towards the output limit and is never shown, and it runs in a group of its own.
    pub terminal: bool,
}

impl<'a> SecretRun<'a> {
    /// With the terminal, the time limit of a credential command and no stop.
    pub fn new(env: &'a Env) -> Self {
        SecretRun {
            env,
            stop: None,
            limit: SECRET_COMMAND_LIMIT,
            terminal: true,
        }
    }
}

/// Runs the command of one secret, the program and its arguments, without a shell. The value is its standard output, as
/// `value_of` takes it; the error is a text that never holds the output. A call that is dropped ends the command, as a
/// stop does.
pub async fn run_secret_command(name: &str, command: &[String], how: SecretRun<'_>) -> Result<String, String> {
    let failed = |why: &str| Err(format!("{name}: the command {why}"));
    let Some((program, args)) = command.split_first() else {
        return failed("failed (it could not start)");
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut options = Options::new(how.env);
    options.timeout = how.limit;
    options.stop = how.stop;
    options.terminal = how.terminal;
    options.tree = how.terminal;
    // Room for the value and a line end of two bytes; a longer value is refused after the line end is taken off.
    options.max_bytes = SECRET_MAX_BYTES + 2;
    options.stop_at_limit = true;
    let ran = run(program, &args, options).await;
    let output = Cleared::new(ran.stdout);
    drop(Cleared::new(ran.stderr));
    if ran.spawn_error.is_some() {
        return failed("failed (it could not start)");
    }
    if ran.timed_out {
        return failed("took too long");
    }
    // `run` itself kills a command that prints past the limit, so its signal then is not the command's failure.
    if ran.truncated {
        return failed(&format!("printed {UNUSABLE_VALUE}"));
    }
    if let Some(signal) = ran.signal {
        return failed(&format!("failed (signal {signal})"));
    }
    if ran.exit_code != Some(0) {
        let code = ran.exit_code.map_or_else(|| "null".to_owned(), |code| code.to_string());
        return failed(&format!("failed (exit code {code})"));
    }
    // A child of the command still held standard output when `run` closed it: what was read may be only a part.
    if ran.cut_off {
        return failed("failed (its output did not end)");
    }
    match value_of(output.into_bytes()) {
        ValueOf::Value(value) => Ok(value),
        ValueOf::Empty => failed("printed nothing"),
        ValueOf::Unusable => failed(&format!("printed {UNUSABLE_VALUE}")),
    }
}
