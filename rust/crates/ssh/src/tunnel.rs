//! src/kinds/engines/tunnel.js: the words of the service tunnels. A tunnel is one ssh per connection to a service, a
//! plain byte stream (`-W`) over a shared connection to the first server, through the jumps of the route when it has
//! some. The same route can run a client on its last server instead: one ssh per run, with only the words of the kind on
//! its command line and the agent's text on its standard input.
//!
//! The streams are in `stream`, the loopback port in `listener`, the shared connections in `shared`.

use crate::master::jump_words;
use ksp_base::jumps::{MAX_JUMPS, zsh_equals_word};
use ksp_base::{checks, js};
use serde_json::Value;

/// The name that every ssh of a tunnel is given: the shared connection answers for it, and `HostName=ksproxy.invalid`
/// with `ProxyCommand=/usr/bin/false` keeps it from ever reaching a host by itself.
pub const TUNNEL_DESTINATION: &str = "ksproxy-tunnel";

/// The options that tie an ssh to the shared connection at `socket` and to nothing else: no configuration file of the
/// owner, no key, no agent, no prompt, and no connection of its own when the socket is gone.
pub fn isolation_args(socket: &str) -> Vec<String> {
    let control = format!("ControlPath={socket}");
    let settings = [
        control.as_str(),
        "ControlMaster=no",
        "HostName=ksproxy.invalid",
        "ProxyCommand=/usr/bin/false",
        "BatchMode=yes",
        "UserKnownHostsFile=/dev/null",
        "IdentityAgent=none",
        "IdentitiesOnly=yes",
        "IdentityFile=/dev/null",
        "PubkeyAuthentication=no",
        "PasswordAuthentication=no",
        "KbdInteractiveAuthentication=no",
    ];
    ["-F", "/dev/null"]
        .into_iter()
        .chain(settings.into_iter().flat_map(|setting| ["-o", setting]))
        .map(str::to_owned)
        .collect()
}

fn jumps_text() -> String {
    format!("jumps must be a list of 0 to {MAX_JUMPS} ssh commands")
}

/// The jumps of a route from JSON.
pub fn jumps_of(jumps: &Value) -> Result<Vec<String>, String> {
    let list = jumps
        .as_array()
        .filter(|list| list.len() <= MAX_JUMPS)
        .ok_or_else(jumps_text)?;
    let jumps = list.iter().map(|jump| jump.as_str().map(str::to_owned));
    jumps.collect::<Option<_>>().ok_or_else(jumps_text)
}

fn tied(own: Vec<String>, how: &[&str]) -> Vec<String> {
    let end = how.iter().copied().chain(["--", TUNNEL_DESTINATION]).map(str::to_owned);
    own.into_iter().chain(end).collect()
}

/// The words of one stream. Without jumps the shared connection itself connects to the address. With jumps the first
/// server runs the nested command: each jump's words, its server and `--`, and for the last jump `-W` before its server
/// and nothing after it. The shell of each server on the way reads that command, so every word in it is plain: the
/// tokenizer keeps only plain characters, and `check_to` allows no bracket with jumps.
pub fn stream_args(socket: &str, jumps: &[String], to: &str) -> Result<Vec<String>, String> {
    if jumps.len() > MAX_JUMPS {
        return Err(jumps_text());
    }
    checks::check_to(&to.into(), !jumps.is_empty())?;
    let own = isolation_args(socket);
    let Some((last, before)) = jumps.split_last() else {
        return Ok(tied(own, &["-W", to]));
    };
    let mut nested = Vec::new();
    for jump in before {
        let (words, server) = jump_words(jump)?;
        nested.extend(words);
        nested.extend([server, "--".into()]);
    }
    let (words, server) = jump_words(last)?;
    nested.extend(words);
    nested.extend(["-W".into(), to.into(), server]);
    let mut words = tied(own, &["-T", "-e", "none"]);
    words.push(nested.join(" "));
    Ok(words)
}

/// The words of one ssh of a run with `-o LogLevel=ERROR` right after its `BatchMode=yes`. What ssh notes below ERROR,
/// such as a host key added to a known hosts file, can name a server of the route, and would reach the agent with the
/// standard error of the client. ssh keeps the first value of an option, so a LogLevel of the owner's jump, which comes
/// later, does not count.
pub fn quieted(mut words: Vec<String>) -> Result<Vec<String>, String> {
    let at = words
        .iter()
        .position(|word| word == "BatchMode=yes")
        .ok_or("an ssh of a run has no BatchMode=yes to put LogLevel=ERROR after")?;
    words.splice(at + 1..at + 1, ["-o".into(), "LogLevel=ERROR".into()]);
    Ok(words)
}

/// Whether a jump uses `-J` or ProxyJump in any written form. ssh then starts one more ssh of its own, which gets no
/// LogLevel, so what it notes could name that server.
fn proxied(jump: &str) -> bool {
    // /^(?:-o)?proxyjump(?:=|$)/i
    let names = |word: &str| {
        let word = js::lower(word);
        let rest = word.strip_prefix("-o").unwrap_or(&word).strip_prefix("proxyjump");
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    };
    jump.split(js::is_space)
        .any(|word| word.starts_with("-J") || names(word))
}

/// `/^[A-Za-z0-9_./:@%+=,-]+$/`: a word that no shell on the way reads in another way.
fn is_plain(word: &str) -> bool {
    !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./:@%+=,-".contains(&b))
}

/// The words of one ssh that runs `words` on the last server of a route. Every word comes from the kind or the
/// inventory, never from the agent, whose text goes on standard input only. Without a word ssh would start a login shell
/// that reads its standard input, so at least one is needed. No error text holds a word or a jump.
pub fn run_args(socket: &str, jumps: &[String], words: &[String]) -> Result<Vec<String>, String> {
    if jumps.len() > MAX_JUMPS {
        return Err(jumps_text());
    }
    if words.is_empty() {
        return Err("a command on a server needs at least one word".into());
    }
    for word in words {
        if !is_plain(word) {
            return Err(
                "every word of a command on a server must be plain: letters, digits and _ . / : @ % + = , -".into(),
            );
        }
        if zsh_equals_word(word) {
            return Err("a word of a command on a server may not start with \"=\" or contain \"==\" or \":=\"".into());
        }
    }
    let mut head = tied(quieted(isolation_args(socket))?, &["-T", "-e", "none"]);
    if jumps.is_empty() {
        head.extend_from_slice(words);
        return Ok(head);
    }
    let mut nested = Vec::new();
    for jump in jumps {
        if proxied(jump) {
            return Err("a jump of a run cannot use -J or ProxyJump; list each server in jumps instead".into());
        }
        let (hop, server) = jump_words(jump)?;
        nested.extend(quieted(hop)?);
        nested.extend([server, "--".into()]);
    }
    nested.extend_from_slice(words);
    head.push(nested.join(" "));
    Ok(head)
}

/// The failure of a route with a saved password or a key from a source, without the helper of the run or a lookup of
/// its value: no ssh starts then.
pub fn not_looked_up(name: &str) -> String {
    format!("{name} was not looked up for this connection")
}
