//! src/kinds/ssh/master.js: the shared connection to a server (a ControlMaster of ssh), and the words of every ssh.
//! The checks of the owner's words (`parseJump`, `checkSshOptions`, `knownHostsFiles`) are in `ksp_base`.

use ksp_base::allowlist::tokenize_ssh_command;
use ksp_base::jumps::{MAX_JUMPS, parse_jump};
use ksp_base::{Env, js};
use serde_json::Value;

fn owned<const N: usize>(words: [&str; N]) -> impl Iterator<Item = String> {
    words.into_iter().map(str::to_owned)
}

/// The words of one jump without its server, and the server: ssh, ksproxy's fixed options, the owner's options, and
/// the connect timeout after them, so that a value of the owner wins.
pub fn jump_words(jump: &str) -> Result<(Vec<String>, String), String> {
    let jump = parse_jump(&tokenize_ssh_command(jump).map_err(|error| error.message)?)?;
    let words = owned(["ssh", "-T", "-e", "none", "-o", "BatchMode=yes"])
        .chain(jump.options)
        .chain(owned(["-o", "ConnectTimeout=10"]))
        .collect();
    Ok((words, jump.server))
}

/// The text that goes before the agent's command: empty without jumps, None when the jumps cannot be used.
pub fn jump_prefix(jumps: Option<&Value>) -> Option<String> {
    let Some(jumps) = jumps else {
        return Some(String::new());
    };
    let jumps = jumps.as_array().filter(|list| (1..=MAX_JUMPS).contains(&list.len()))?;
    let parts = jumps.iter().map(|jump| {
        let (words, server) = jump_words(jump.as_str()?).ok()?;
        Some(format!("{} {server} --", words.join(" ")))
    });
    Some(parts.collect::<Option<Vec<_>>>()?.join(" "))
}

/// How the ssh that opens a shared connection logs in.
#[derive(Debug, Clone, Copy, Default)]
pub struct Login<'a> {
    pub identity_file: Option<&'a str>,
    /// The owner's settings, each `Key=Value`.
    pub options: &'a [String],
    /// It may ask no question.
    pub batch: bool,
    /// It gets a saved password through the helper.
    pub password: bool,
}

/// The words of the ssh that opens a shared connection. ssh keeps the first value it gets for a setting: so the
/// owner's options and the key come after the settings that the owner can never change and before the others.
///
/// `password` drops `batch`, since BatchMode=yes would switch the password off, and says no, as the owner's ssh config
/// may say yes. Without an identity file it asks for the password before any key of the agent.
pub fn master_args(socket: &str, host: &str, extra: &[String], login: Login<'_>) -> Vec<String> {
    let mut words: Vec<String> = owned(["-M", "-N", "-f"]).collect();
    if login.password {
        words.extend(owned(["-o", "BatchMode=no", "-o", "NumberOfPasswordPrompts=1"]));
    } else if login.batch {
        words.extend(owned(["-o", "BatchMode=yes"]));
    }
    words.extend(["-o".into(), format!("ControlPath={socket}")]);
    words.extend(owned(["-o", "ControlPersist=no", "-o", "ExitOnForwardFailure=yes"]));
    for setting in login.options {
        words.extend(["-o".into(), setting.clone()]);
    }
    if let Some(file) = login.identity_file {
        words.extend(owned(["-i", file, "-o", "IdentitiesOnly=yes"]));
    } else if login.password {
        words.extend(owned(["-o", "PreferredAuthentications=keyboard-interactive,password"]));
    }
    words.extend(owned(["-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=3"]));
    words.extend_from_slice(extra);
    words.extend(owned(["--", host]));
    words
}

/// The words of an ssh that asks the shared connection: `check` or `exit`.
pub fn control_args(socket: &str, op: &str, host: &str) -> Vec<String> {
    owned(["-S", socket, "-O", op, host]).collect()
}

/// The ssh configuration of a session, from the name and the socket of each target: a host that only the shared
/// connection answers for.
pub fn ssh_config_text<'a>(targets: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let hosts = targets.into_iter().map(|(name, socket)| {
        format!(
            "Host {name}
  HostName ksproxy.invalid
  ControlPath {socket}
  ControlMaster no
  BatchMode yes
  IdentityAgent none
  IdentitiesOnly yes
  IdentityFile /dev/null
  PubkeyAuthentication no
  PasswordAuthentication no
  KbdInteractiveAuthentication no
  ProxyCommand /usr/bin/false
  UserKnownHostsFile /dev/null
"
        )
    });
    hosts.collect::<Vec<_>>().join("\n")
}

/// The words of the ssh of one command.
pub fn exec_args(config_file: &str, name: &str, command: &str) -> Vec<String> {
    owned(["-F", config_file, "-T", name, "--", command]).collect()
}

/// The pid of the shared connection in what `ssh -O check` writes on standard error, `Master running (pid=N)`.
pub fn master_pid(text: &str) -> Option<i32> {
    const START: &str = "Master running (pid=";
    let digits = text.match_indices(START).find_map(|(at, _)| {
        let rest = text.get(at + START.len()..)?;
        let end = rest.find(|c| !js::is_digit(c))?;
        (end > 0 && rest.get(end..)?.starts_with(')')).then(|| rest.get(..end))?
    })?;
    digits.parse().ok().filter(|pid| *pid > 0)
}

/// The environment of an ssh that may not ask a question: any question (a password, a passphrase, a host key) goes to
/// /usr/bin/false, which answers nothing, also in an ssh that this ssh starts. OpenSSH 8.4 or later reads it.
pub fn no_question_env(env: &Env) -> Env {
    let mut env = env.clone();
    env.insert("SSH_ASKPASS".into(), "/usr/bin/false".into());
    env.insert("SSH_ASKPASS_REQUIRE".into(), "force".into());
    env
}
