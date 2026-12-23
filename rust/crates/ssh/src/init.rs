//! src/kinds/ssh/init.js: the field `init` of an ssh target, commands that run on the server before each command of
//! the agent. The first entry goes on the ssh command line in place of the agent's command and opens a shell there; the
//! other entries and the agent's command go to that shell on standard input as one line, joined by " && ".

use crate::tunnel::isolation_args;
use ksp_base::allowlist::tokenize_ssh_command;
use ksp_base::exec::{self, Options};
use ksp_base::jumps::zsh_equals_word;
use ksp_base::traits::Stop;
use ksp_base::{Env, js, paths, text};
use serde_json::Value;
use std::time::Duration;

pub const MAX_INIT: usize = 10;
pub const INIT_OK: &str = "ksproxy-init-ok";
pub const INIT_CHECK_LIMIT: Duration = Duration::from_millis(30_000);

/// The programs a later entry may not start with: each one opens a shell, changes the user or runs another command. A
/// later entry reads an ended standard input, so a shell it opened would end at once and the agent's command would run
/// with the rights from before that entry. Not every such program is known.
pub const NOT_AFTER_FIRST: [&str; 37] = [
    "sudo", "doas", "su", "pkexec", "runuser", "sg", "newgrp", "chroot", "unshare", "nsenter", "setpriv", "capsh",
    "fakeroot", "sh", "bash", "rbash", "dash", "zsh", "ksh", "mksh", "fish", "csh", "tcsh", "ash", "busybox", "ssh",
    "env", "exec", "command", "builtin", "eval", "nohup", "nice", "time", "timeout", "setsid", "script",
];

/// The entries of `init` when it is a list of 1 to `MAX_INIT` of them.
pub fn check_init_list(list: &Value) -> Result<&[Value], String> {
    match list.as_array() {
        Some(entries) if (1..=MAX_INIT).contains(&entries.len()) => Ok(entries),
        _ => Err(format!(
            "init: must be a list of 1 to {MAX_INIT} commands, for example [\"sudo su\"]"
        )),
    }
}

/// Entry `j`, its words joined by single spaces.
fn init_entry(j: usize, entry: &Value) -> Result<String, String> {
    let Some(entry) = entry.as_str().filter(|e| !e.chars().all(|c| c == ' ' || c == '\t')) else {
        return Err(format!("init[{j}]: must be a command, for example \"sudo su\""));
    };
    let words = tokenize_ssh_command(entry).map_err(|error| format!("init[{j}]: {}", error.message))?;
    if words.iter().any(|word| zsh_equals_word(word)) {
        return Err(format!(
            "init[{j}]: a word may not start with \"=\" or contain \"==\" or \":=\""
        ));
    }
    let first = words.first().map_or("", String::as_str);
    let program = first.rsplit('/').next().unwrap_or(first);
    if j > 0 && NOT_AFTER_FIRST.contains(&program) {
        return Err(format!(
            "init[{j}]: only the first entry may open a shell or change the user; {first} is not accepted in a later entry"
        ));
    }
    Ok(words.join(" "))
}

/// The clean list of `init`: the words of each entry joined by single spaces. An error starts with "init: " or
/// "init[J]: ".
pub fn parse_init(list: &Value) -> Result<Vec<String>, String> {
    let entries = check_init_list(list)?.iter().enumerate();
    entries.map(|(j, entry)| init_entry(j, entry)).collect()
}

/// The one way to read `init` of a target, of the inventory and of the session file alike: None without it, else the
/// clean list.
pub fn usable_init(value: Option<&Value>) -> Result<Option<Vec<String>>, String> {
    value.map(parse_init).transpose()
}

/// The text for standard input: the other entries and the command, joined by " && ", and a newline.
pub fn init_input(init: &[String], command: &str) -> String {
    let later = init.iter().skip(1).map(String::as_str);
    format!("{}\n", later.chain([command]).collect::<Vec<_>>().join(" && "))
}

/// The words of the ssh of the check: tied to the shared connection at `socket` and to nothing else, then the first
/// entry, after the prefix of the jumps (empty without jumps).
pub fn init_check_args(socket: &str, host: &str, prefix: &str, first: &str) -> Vec<String> {
    let sent = if prefix.is_empty() {
        first.to_owned()
    } else {
        format!("{prefix} {first}")
    };
    let mut words = isolation_args(socket);
    words.extend(["-T".into(), "--".into(), host.into(), sent]);
    words
}

/// The check of init on an open connection.
pub struct InitCheck<'a> {
    pub socket: &'a str,
    pub host: &'a str,
    /// The prefix of the jumps, empty without jumps.
    pub prefix: &'a str,
    pub init: &'a [String],
    pub stop: Option<Stop>,
    pub limit: Duration,
}

/// Sends `echo ksproxy-init-ok` through init once, over the shared connection: right when a line of standard output is
/// exactly the answer, one CR at its end dropped. It does not close the connection. The text of the server in an error
/// is trimmed and cut, not cleaned: every place that prints the reason cleans it.
pub async fn check_init_runs(check: InitCheck<'_>, env: &Env) -> Result<(), String> {
    let first = check.init.first().map_or("", String::as_str);
    let words = init_check_args(check.socket, check.host, check.prefix, first);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let small = exec::minimal_env(env, &Env::new(), true);
    let options = Options {
        timeout: check.limit,
        stop: check.stop.clone(),
        input: Some(init_input(check.init, &format!("echo {INIT_OK}")).into_bytes()),
        ..Options::new(&small)
    };
    let ran = exec::run(&paths::ssh_bin(env), &words, options).await;
    if check.stop.is_some_and(|stop| *stop.borrow()) {
        return Err("stopped".into());
    }
    if let Some(why) = ran.spawn_error {
        return Err(format!("init could not start: {why}"));
    }
    if ran.timed_out {
        let seconds = js::number_text(check.limit.as_millis() as f64 / 1000.0);
        return Err(format!("init did not finish in {seconds} seconds"));
    }
    let Some(code) = ran.exit_code else {
        let signal = ran.signal.unwrap_or("null");
        return Err(format!("init was ended by signal {signal}"));
    };
    if code != 0 {
        let said = String::from_utf8_lossy(&ran.stderr);
        let line = said.split('\n').map(js::trim).find(|line| !line.is_empty());
        let line = line.map(|line| format!(": {}", text::clip(line, 200)));
        return Err(format!("init failed with code {code}{}", line.unwrap_or_default()));
    }
    let said = String::from_utf8_lossy(&ran.stdout);
    let answered = said
        .split('\n')
        .any(|line| line.strip_suffix('\r').unwrap_or(line) == INIT_OK);
    if !answered {
        return Err("init did not run the check command; its first entry must open a shell that reads commands, for example \"sudo su\"".into());
    }
    Ok(())
}
