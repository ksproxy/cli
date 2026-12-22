//! src/kinds/engines/tunnel.js: the service tunnels.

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
