//! `parseJump` of src/kinds/ssh/master.js, with what it needs: the checks of the inventory and the `ssh` part read a
//! jump the same way.

use crate::checks::is_host;

/// The most jumps of a connection.
pub const MAX_JUMPS: usize = 5;
const JUMP_OPTIONS: [&str; 5] = ["-i", "-p", "-l", "-o", "-J"];
/// The settings that `-o` of a jump may give.
pub const JUMP_SETTINGS: [&str; 20] = [
    "Port",
    "User",
    "IdentityFile",
    "IdentitiesOnly",
    "StrictHostKeyChecking",
    "UserKnownHostsFile",
    "HostKeyAlias",
    "ConnectTimeout",
    "AddressFamily",
    "LogLevel",
    "ServerAliveInterval",
    "ServerAliveCountMax",
    "ProxyJump",
    "Compression",
    "HostKeyAlgorithms",
    "PubkeyAcceptedAlgorithms",
    "KexAlgorithms",
    "Ciphers",
    "MACs",
    "PreferredAuthentications",
];

/// The keys that `options` of a connection may hold: the settings of a jump but IdentityFile (it has its own field),
/// and WarnWeakCrypto, a setting for the ssh of this machine.
pub fn option_settings() -> impl Iterator<Item = &'static str> {
    JUMP_SETTINGS
        .into_iter()
        .filter(|setting| *setting != "IdentityFile")
        .chain(["WarnWeakCrypto"])
}

/// A word that zsh may rewrite with a non-default setting: a leading "=", "==" or ":=".
pub fn zsh_equals_word(word: &str) -> bool {
    word.starts_with('=') || word.contains("==") || word.contains(":=")
}

/// Whether a ProxyJump or -J value starts the login or the host of a later hop with "-", which ssh would read as an
/// option.
pub fn hop_starts_with_dash(value: &str) -> bool {
    [",-", "@-", "//-"].iter().any(|start| value.contains(start))
}

/// One jump: its options (flags and values, in order) and its server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub options: Vec<String>,
    pub server: String,
}

/// Checks the words of one jump.
pub fn parse_jump(words: &[String]) -> Result<Jump, String> {
    if words.first().map(String::as_str) != Some("ssh") {
        return Err("must start with \"ssh\"".into());
    }
    if words.iter().any(|word| zsh_equals_word(word)) {
        return Err("a word may not start with \"=\" or contain \"==\" or \":=\"".into());
    }
    let mut options = Vec::new();
    let mut rest = words.iter().skip(1).peekable();
    while let Some(flag) = rest.next_if(|word| word.starts_with('-')) {
        if !JUMP_OPTIONS.contains(&flag.as_str()) {
            return Err(format!(
                "option {flag} is not supported; the supported options are {}, each followed by its value as a separate word; for other settings use -o Key=Value",
                JUMP_OPTIONS.join(" ")
            ));
        }
        let value = rest.next().ok_or_else(|| format!("option {flag} needs a value"))?;
        if value.starts_with('-') {
            return Err(format!("the value of {flag} may not start with \"-\""));
        }
        if flag == "-J" && hop_starts_with_dash(value) {
            return Err("a hop of -J may not start with \"-\"".into());
        }
        if flag == "-o" {
            check_setting(value)?;
        }
        options.extend([flag.clone(), value.clone()]);
    }
    let server = rest.next().ok_or("needs a server after the options")?;
    if !is_host(server) {
        return Err("server must match /^[A-Za-z0-9][A-Za-z0-9._@-]*$/ (no leading \"-\")".into());
    }
    if rest.next().is_some() {
        return Err("nothing may follow the server; the command comes from the allow list".into());
    }
    Ok(Jump {
        options,
        server: server.clone(),
    })
}

// One -o value of a jump, Key=Value, and for ProxyJump what its hops start with.
fn check_setting(value: &str) -> Result<(), String> {
    let setting = value
        .split_once('=')
        .filter(|(key, rest)| !key.is_empty() && !rest.is_empty());
    let (key, rest) = setting.ok_or("the value of -o must have the form Key=Value")?;
    if !JUMP_SETTINGS.iter().any(|known| known.eq_ignore_ascii_case(key)) {
        return Err(format!(
            "the setting {key} is not supported in a jump; supported: {}",
            JUMP_SETTINGS.join(" ")
        ));
    }
    if !key.eq_ignore_ascii_case("proxyjump") {
        return Ok(());
    }
    if rest.starts_with('-') {
        return Err(format!("the value of {key} may not start with \"-\""));
    }
    if hop_starts_with_dash(rest) {
        return Err(format!("a hop of {key} may not start with \"-\""));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jump(text: &str) -> Result<Jump, String> {
        parse_jump(&text.split(' ').map(String::from).collect::<Vec<_>>())
    }

    // The rules of test/jumps-inventory.test.js and test/jumps-ssh.test.js.
    #[test]
    fn a_jump_is_ssh_options_and_one_server() {
        let ok = jump("ssh -i .ssh/key -p 2222 -o ProxyJump=a@b,c -J d me@web1").unwrap();
        assert_eq!(ok.server, "me@web1");
        assert_eq!(
            ok.options,
            ["-i", ".ssh/key", "-p", "2222", "-o", "ProxyJump=a@b,c", "-J", "d"]
        );
        for (text, message) in [
            ("scp web1", "must start with \"ssh\""),
            (
                "ssh =web1",
                "a word may not start with \"=\" or contain \"==\" or \":=\"",
            ),
            (
                "ssh -A web1",
                "option -A is not supported; the supported options are -i -p -l -o -J, each followed by its value as a separate word; for other settings use -o Key=Value",
            ),
            ("ssh -p", "option -p needs a value"),
            ("ssh -l -x web1", "the value of -l may not start with \"-\""),
            ("ssh -J a,-b web1", "a hop of -J may not start with \"-\""),
            ("ssh -o Port web1", "the value of -o must have the form Key=Value"),
            (
                "ssh -o ProxyCommand=x web1",
                "the setting ProxyCommand is not supported in a jump; supported: Port User IdentityFile IdentitiesOnly StrictHostKeyChecking UserKnownHostsFile HostKeyAlias ConnectTimeout AddressFamily LogLevel ServerAliveInterval ServerAliveCountMax ProxyJump Compression HostKeyAlgorithms PubkeyAcceptedAlgorithms KexAlgorithms Ciphers MACs PreferredAuthentications",
            ),
            (
                "ssh -o proxyjump=-x web1",
                "the value of proxyjump may not start with \"-\"",
            ),
            (
                "ssh -o ProxyJump=a@-x web1",
                "a hop of ProxyJump may not start with \"-\"",
            ),
            ("ssh -p 22", "needs a server after the options"),
            (
                "ssh a_b!",
                "server must match /^[A-Za-z0-9][A-Za-z0-9._@-]*$/ (no leading \"-\")",
            ),
            (
                "ssh web1 uptime",
                "nothing may follow the server; the command comes from the allow list",
            ),
        ] {
            assert_eq!(jump(text).unwrap_err(), message, "{text}");
        }
        assert_eq!(option_settings().count(), 20);
        assert!(option_settings().any(|s| s == "WarnWeakCrypto") && option_settings().all(|s| s != "IdentityFile"));
    }

    #[test]
    fn a_setting_of_a_jump_that_is_no_proxy_is_taken() {
        let words = ["ssh", "-o", "User=deploy", "bastion1"].map(str::to_owned);
        assert!(parse_jump(&words).is_ok());
    }
}
