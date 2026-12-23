//! src/keychain.js: the keychain programs that keep the key of the store: `security` on macOS and `secret-tool` on
//! Linux. The key, as base64 text, reaches them on standard input only, never as an argument. Every call has a short
//! time limit.

use crate::cleared::Cleared;
use ksp_base::Env;
use ksp_base::exec::{Options, Ran, run};
use ksp_base::paths::{secret_tool_bin, security_bin};
use std::time::Duration;

#[cfg(test)]
mod tests;

pub const KEYCHAIN_SERVICE: &str = "ksproxy";
/// The time limit of one call.
pub const KEYCHAIN_LIMIT: Duration = Duration::from_millis(10_000);
// The exit code of `security find-generic-password` when the item is not there.
const SECURITY_MISSING: i32 = 44;

/// A keychain program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Security,
    SecretTool,
}

impl Program {
    /// Its name, as key.json holds it.
    pub fn name(self) -> &'static str {
        match self {
            Program::Security => "security",
            Program::SecretTool => "secret-tool",
        }
    }

    /// The program of a name.
    pub fn of(name: &str) -> Option<Program> {
        [Program::Security, Program::SecretTool]
            .into_iter()
            .find(|program| program.name() == name)
    }

    fn file(self, env: &Env) -> String {
        match self {
            Program::Security => security_bin(env),
            Program::SecretTool => secret_tool_bin(env),
        }
    }
}

/// The keychain program of this machine: `security` on macOS, `secret-tool` on Linux with a session bus, else none.
pub fn keychain_program(env: &Env, platform: &str) -> Option<Program> {
    let bus = env.get("DBUS_SESSION_BUS_ADDRESS").is_some_and(|bus| !bus.is_empty());
    match platform {
        "darwin" => Some(Program::Security),
        "linux" if bus => Some(Program::SecretTool),
        _ => None,
    }
}

/// What the keychain answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    /// The text of the item, which is the key of the store.
    Text(Cleared),
    /// The keychain says that the item is not there.
    Missing,
    /// Any other answer.
    Unreachable,
}

/// Saves `text` as the item of `account`. Nothing is given back: the caller loads the item to see that it is there.
pub async fn keychain_save(program: Program, account: &str, text: &str, env: &Env) {
    let label = "--label=ksproxy store key";
    let store = ["store", label, "service", KEYCHAIN_SERVICE, "account", account];
    let (args, input) = match program {
        Program::Security => {
            // In one piece, so that no part of the key stays in memory that was given back. The program gets it from
            // `run`, which owns it then.
            let line = [
                "add-generic-password -U -s ",
                KEYCHAIN_SERVICE,
                " -a ",
                account,
                " -w ",
                text,
                "\n",
            ]
            .concat();
            (&["-i"][..], line)
        }
        Program::SecretTool => (&store[..], text.to_owned()),
    };
    call(program, args, Some(input), env, KEYCHAIN_LIMIT).await;
}

/// The item of `account`.
pub async fn keychain_load(program: Program, account: &str, env: &Env) -> Loaded {
    load_within(program, account, env, KEYCHAIN_LIMIT).await
}

async fn load_within(program: Program, account: &str, env: &Env, limit: Duration) -> Loaded {
    let args: &[&str] = match program {
        Program::Security => &["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", account, "-w"],
        Program::SecretTool => &["lookup", "service", KEYCHAIN_SERVICE, "account", account],
    };
    answer_of(program, call(program, args, None, env, limit).await)
}

async fn call(program: Program, args: &[&str], input: Option<String>, env: &Env, limit: Duration) -> Ran {
    let mut options = Options::new(env);
    options.timeout = limit;
    options.input = input.map(String::into_bytes);
    run(&program.file(env), args, options).await
}

// `security` tells a missing item by its exit code. `secret-tool` exits 1 both when the item is not there and when it
// cannot reach the keychain: a missing item is an exit 1 that printed nothing at all.
fn answer_of(program: Program, ran: Ran) -> Loaded {
    let silent = ran.stdout.is_empty() && ran.stderr.is_empty();
    let mut text = Cleared::new(ran.stdout);
    text.drop_line_end();
    match (program, ran.exit_code) {
        (Program::Security, Some(0)) => Loaded::Text(text),
        (Program::Security, Some(SECURITY_MISSING)) => Loaded::Missing,
        (Program::SecretTool, Some(0)) if !text.is_empty() => Loaded::Text(text),
        (Program::SecretTool, Some(1)) if silent => Loaded::Missing,
        _ => Loaded::Unreachable,
    }
}
