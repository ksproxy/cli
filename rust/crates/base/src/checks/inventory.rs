//! The checks of src/checks.js that read rules, and the checks of a connection that two parts share: `sshConnection`,
//! `checkSshOptions`, `checkTunnel` and `kubeConnection`.

use super::{Checked, InventoryError};
use super::{
    check_host, check_identity_file, check_keys, check_kubeconfig_path, check_password_env, check_port, is_target_name,
};
use crate::Object;
use crate::allowlist::{Allow, is_safe_token, tokenize_ssh_command, validate_rule};
use crate::js;
use crate::jumps::{MAX_JUMPS, hop_starts_with_dash, option_settings, parse_jump, zsh_equals_word};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The most ssh settings that `options` may hold.
pub const MAX_SSH_OPTIONS: usize = 16;

/// The field `allow`: no rules when it is left out. `any`: "any" is taken; `program`: each rule must start with the
/// name of a program.
pub fn check_allow(entry: &Object, place: &str, any: bool, program: bool) -> Checked<Allow> {
    let Some(allow) = entry.get("allow") else {
        return Ok(Allow::Rules(Vec::new()));
    };
    if allow == "any" {
        if !any {
            return fail(format!(
                "{place}: allow: \"any\" is not supported for local targets; list the commands"
            ));
        }
        return Ok(Allow::Any);
    }
    let Some(rules) = allow.as_array() else {
        let or_any = if any { "\"any\" or " } else { "" };
        return fail(format!("{place}: allow: must be {or_any}an array of rule strings"));
    };
    let checked = rules.iter().enumerate().map(|(i, rule)| {
        let rule = check_rule(rule, &format!("{place}: allow[{i}]"))?;
        let first = js::split_space(js::trim(&rule)).first().copied();
        if program && matches!(first, Some("*" | "...")) {
            return fail(format!(
                "{place}: allow[{i}]: a local rule must start with the program name"
            ));
        }
        Ok(rule)
    });
    checked.collect::<Checked<Vec<_>>>().map(Allow::Rules)
}

/// The field `block`: no rules when it is left out.
pub fn check_block(entry: &Object, place: &str) -> Checked<Vec<String>> {
    let Some(block) = entry.get("block") else {
        return Ok(Vec::new());
    };
    let Some(rules) = block.as_array() else {
        return fail(format!("{place}: block: must be an array of rule strings"));
    };
    rules
        .iter()
        .enumerate()
        .map(|(i, rule)| check_rule(rule, &format!("{place}: block[{i}]")))
        .collect()
}

/// The name and description of an entry of a kind; gives the place that messages name it by. `seen` maps each name to
/// the kind that holds it.
pub fn check_common(kind: &str, entry: &Value, index: usize, seen: &mut BTreeMap<String, String>) -> Checked<String> {
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| is_target_name(name));
    let place = match name {
        Some(name) => format!("{kind} \"{name}\""),
        None => format!("{kind} #{index}"),
    };
    if !entry.is_object() {
        return fail(format!("{place}: must be an object"));
    }
    let Some(name) = name else {
        return fail(format!("{place}: name: must match /^[a-z0-9][a-z0-9-]{{0,30}}$/"));
    };
    match seen.get(name) {
        Some(holder) if holder == kind => return fail(format!("{place}: name: duplicate name")),
        Some(holder) => {
            return fail(format!(
                "{place}: name: duplicate name: \"{holder}\" already has a target of this name"
            ));
        }
        None => seen.insert(name.into(), kind.into()),
    };
    if entry.get("description").is_some_and(|d| !d.is_string()) {
        return fail(format!("{place}: description: must be a string"));
    }
    Ok(place)
}

/// The field `review`: an object with `review` when the entry has one, else an empty one. `programs`: the list of
/// programs of a local target is needed.
pub fn check_review(entry: &Object, place: &str, reviewers: &Object, allow: &Allow, programs: bool) -> Checked<Object> {
    let Some(review) = entry.get("review") else {
        return Ok(Object::new());
    };
    let at = format!("{place}: review");
    let Some(review) = review.as_object() else {
        return fail(format!("{at}: must be an object"));
    };
    check_keys(review, &["reviewer", "policy", "accept", "programs"], &at)?;
    if *allow == Allow::Any {
        return fail(format!("{at}: has no effect with allow: \"any\"; remove one of them"));
    }
    let listed = review.get("programs");
    if programs {
        let names = listed
            .and_then(Value::as_array)
            .filter(|list| (1..=50).contains(&list.len()));
        let ok = names.is_some_and(|list| {
            let mut seen = BTreeSet::new();
            list.iter().all(|p| {
                p.as_str()
                    .is_some_and(|p| is_program_word(p) && p != "..." && seen.insert(p))
            })
        });
        if !ok {
            return fail(format!(
                "{at}.programs: must be a list of 1 to 50 program names or paths without repeats, for example [\"git\", \"ls\"]"
            ));
        }
    } else if listed.is_some() {
        return fail(format!("{at}.programs: is only for local targets"));
    }
    let reviewer = review
        .get("reviewer")
        .and_then(Value::as_str)
        .filter(|name| reviewers.contains_key(*name));
    let Some(reviewer) = reviewer else {
        return fail(format!("{at}.reviewer: must name an entry of \"reviewers\""));
    };
    let policy = review.get("policy").and_then(Value::as_str);
    let Some(policy) = policy.filter(|p| !js::trim(p).is_empty() && js::len(p) <= 1000) else {
        return fail(format!("{at}.policy: must be 1 to 1000 characters"));
    };
    let accept = match review.get("accept") {
        None => json!(["sure"]),
        Some(accept) => {
            let levels = accept.as_array().filter(|list| !list.is_empty());
            let ok = levels.is_some_and(|list| {
                let mut seen = BTreeSet::new();
                list.iter().all(|a| {
                    a.as_str()
                        .is_some_and(|a| ["sure", "likely"].contains(&a) && seen.insert(a))
                })
            });
            if !ok {
                return fail(format!(
                    "{at}.accept: must be a list of \"sure\" and \"likely\", for example [\"sure\"]"
                ));
            }
            accept.clone()
        }
    };
    let mut checked = Object::new();
    checked.insert("reviewer".into(), reviewer.into());
    checked.insert("policy".into(), js::trim(policy).into());
    checked.insert("accept".into(), accept);
    if let Some(listed) = listed {
        checked.insert("programs".into(), listed.clone());
    }
    Ok(Object::from_iter([("review".to_owned(), checked.into())]))
}

/// The optional ssh settings of a connection that start opens, each "Key=Value": none when they are left out.
pub fn check_ssh_options(value: Option<&Value>, place: &str) -> Checked<Vec<String>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Some(items) = value
        .as_array()
        .filter(|items| (1..=MAX_SSH_OPTIONS).contains(&items.len()))
    else {
        return fail(format!(
            "{place}: must be a list of 1 to {MAX_SSH_OPTIONS} ssh settings, each \"Key=Value\""
        ));
    };
    let mut seen = BTreeSet::new();
    let checked = items.iter().enumerate().map(|(j, item)| {
        let at = format!("{place}[{j}]");
        let word = item.as_str().filter(|word| is_safe_token(word));
        let setting = word.and_then(|word| Some((word, word.split_once('=')?)));
        let Some((word, (key, value))) = setting.filter(|(_, (key, value))| !key.is_empty() && !value.is_empty())
        else {
            return fail(format!(
                "{at}: must have the form Key=Value, with only letters, digits and _ @ % + = : , . / -"
            ));
        };
        if zsh_equals_word(word) {
            return fail(format!(
                "{at}: a word may not start with \"=\" or contain \"==\" or \":=\""
            ));
        }
        let small = key.to_ascii_lowercase();
        if small == "identityfile" {
            return fail(format!(
                "{at}: the setting IdentityFile is not supported here; use \"credentials\": {{ \"identityFile\": ... }}"
            ));
        }
        if !option_settings().any(|known| known.eq_ignore_ascii_case(key)) {
            let supported = option_settings().collect::<Vec<_>>().join(" ");
            return fail(format!(
                "{at}: the setting {key} is not supported; supported: {supported}"
            ));
        }
        // A value that ssh could read as an option, also as the login or the host of a hop of ProxyJump.
        if value.starts_with('-') {
            return fail(format!("{at}: the value of {key} may not start with \"-\""));
        }
        if small == "proxyjump" && hop_starts_with_dash(value) {
            return fail(format!("{at}: a hop of {key} may not start with \"-\""));
        }
        if small == "proxyjump" && value.contains('%') {
            return fail(format!("{at}: the value of {key} may not contain \"%\""));
        }
        if !seen.insert(small) {
            return fail(format!("{at}: names {key} twice"));
        }
        Ok(word.to_owned())
    });
    checked.collect()
}

/// The connection to a server, the fields of `SSH_CONNECTION_KEYS`: `host`, and `identityFile`, `options`, `jumps`
/// and `passwordEnv` when they are given.
pub fn ssh_connection(entry: &Object, place: &str) -> Checked<Object> {
    let host = check_host(entry.get("host").unwrap_or(&Value::Null), &format!("{place}: host"))?;
    let identity_file = check_identity_file(entry.get("identityFile"), &format!("{place}: identityFile"))?;
    let options = check_ssh_options(entry.get("options"), &format!("{place}: options"))?;
    let jumps = match entry.get("jumps") {
        None => None,
        Some(list) => {
            let list = list.as_array().filter(|list| (1..=MAX_JUMPS).contains(&list.len()));
            let Some(list) = list else {
                return fail(format!(
                    "{place}: jumps: must be a list of 1 to {MAX_JUMPS} ssh commands"
                ));
            };
            Some(check_jumps(list, &format!("{place}: jumps"))?)
        }
    };
    let password_env = check_password_env(entry.get("passwordEnv"), &format!("{place}: passwordEnv"), &options)?;
    let mut connection = Object::new();
    connection.insert("host".into(), host.into());
    add(&mut connection, "identityFile", identity_file.map(Value::from));
    add(
        &mut connection,
        "options",
        (!options.is_empty()).then(|| options.into()),
    );
    add(&mut connection, "jumps", jumps.map(Value::from));
    add(&mut connection, "passwordEnv", password_env.map(Value::from));
    Ok(connection)
}

/// The route of a service target, the field `tunnel`: `host`, `jumps`, and the settings of the shared connection.
pub fn check_tunnel(value: &Value, place: &str) -> Checked<Object> {
    let Some(tunnel) = value.as_object() else {
        return fail(format!(
            "{place}: tunnel: must be an object with \"host\" and optional \"jumps\""
        ));
    };
    check_keys(
        tunnel,
        &["host", "jumps", "identityFile", "options", "passwordEnv"],
        &format!("{place}: tunnel"),
    )?;
    let host = check_host(
        tunnel.get("host").unwrap_or(&Value::Null),
        &format!("{place}: tunnel.host"),
    )?;
    let none = json!([]);
    let list = tunnel
        .get("jumps")
        .unwrap_or(&none)
        .as_array()
        .filter(|list| list.len() <= MAX_JUMPS);
    let Some(list) = list else {
        return fail(format!(
            "{place}: tunnel.jumps: must be a list of 0 to {MAX_JUMPS} ssh commands"
        ));
    };
    let jumps = check_jumps(list, &format!("{place}: tunnel.jumps"))?;
    let mut route = Object::new();
    route.insert("host".into(), host.into());
    route.insert("jumps".into(), jumps.into());
    add_login(&mut route, tunnel, &format!("{place}: tunnel"))?;
    Ok(route)
}

/// The connection to a cluster, the fields of `KUBE_CONNECTION_KEYS`: `kubeconfig` and `tunnel`.
pub fn kube_connection(entry: &Object, place: &str, seen: &mut BTreeSet<u16>) -> Checked<Object> {
    let kubeconfig = check_kubeconfig_path(entry.get("kubeconfig"), place)?;
    let mut connection = Object::new();
    connection.insert("kubeconfig".into(), kubeconfig.into());
    let Some(tunnel) = entry.get("tunnel") else {
        connection.insert("tunnel".into(), Value::Null);
        return Ok(connection);
    };
    let Some(tunnel) = tunnel.as_object() else {
        return fail(format!("{place}: tunnel: must be an object"));
    };
    let keys = ["host", "localPort", "remote", "identityFile", "options", "passwordEnv"];
    check_keys(tunnel, &keys, &format!("{place}: tunnel"))?;
    let host = check_host(
        tunnel.get("host").unwrap_or(&Value::Null),
        &format!("{place}: tunnel.host"),
    )?;
    let port = check_port(
        tunnel.get("localPort").unwrap_or(&Value::Null),
        &format!("{place}: tunnel.localPort"),
        seen,
    )?;
    let remote = tunnel
        .get("remote")
        .and_then(Value::as_str)
        .filter(|remote| is_remote(remote));
    let Some(remote) = remote else {
        return fail(format!("{place}: tunnel.remote: must be host:port"));
    };
    let mut checked = Object::new();
    checked.insert("host".into(), host.into());
    checked.insert("localPort".into(), port.into());
    checked.insert("remote".into(), remote.into());
    add_login(&mut checked, tunnel, &format!("{place}: tunnel"))?;
    connection.insert("tunnel".into(), checked.into());
    Ok(connection)
}

fn fail<T>(text: String) -> Checked<T> {
    Err(InventoryError(text))
}

fn add(object: &mut Object, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        object.insert(key.into(), value);
    }
}

// The settings of the ssh of a tunnel: identityFile, options and passwordEnv, each only when it is given.
fn add_login(out: &mut Object, tunnel: &Object, place: &str) -> Checked<()> {
    let identity_file = check_identity_file(tunnel.get("identityFile"), &format!("{place}.identityFile"))?;
    let options = check_ssh_options(tunnel.get("options"), &format!("{place}.options"))?;
    let password_env = check_password_env(tunnel.get("passwordEnv"), &format!("{place}.passwordEnv"), &options)?;
    add(out, "identityFile", identity_file.map(Value::from));
    add(out, "options", (!options.is_empty()).then(|| options.into()));
    add(out, "passwordEnv", password_env.map(Value::from));
    Ok(())
}

fn check_rule(rule: &Value, at: &str) -> Checked<String> {
    let checked = rule.as_str().ok_or_else(|| "rule must be a string".to_owned());
    match checked.and_then(|rule| validate_rule(rule).map(|()| rule.to_owned())) {
        Ok(rule) => Ok(rule),
        Err(why) => fail(format!("{at}: {why}")),
    }
}

// The jump texts, their words joined by single spaces.
fn check_jumps(list: &[Value], place: &str) -> Checked<Vec<String>> {
    let checked = list.iter().enumerate().map(|(j, jump)| {
        let at = format!("{place}[{j}]");
        let Some(jump) = jump.as_str().filter(|jump| !js::trim(jump).is_empty()) else {
            return fail(format!(
                "{at}: must be an ssh command, for example \"ssh -i .ssh/key user@server\""
            ));
        };
        if jump.contains('~') {
            return fail(format!(
                "{at}: \"~\" is not allowed; a path without a leading \"/\" starts in the home folder of that login"
            ));
        }
        let words = tokenize_ssh_command(jump).map_err(|error| InventoryError(format!("{at}: {}", error.message)))?;
        parse_jump(&words).map_err(|why| InventoryError(format!("{at}: {why}")))?;
        Ok(words.join(" "))
    });
    checked.collect()
}

// /^[A-Za-z0-9_./][A-Za-z0-9_./-]{0,199}$/
fn is_program_word(word: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_./".contains(&b);
    word.len() <= 200 && word.bytes().next().is_some_and(plain) && word.bytes().all(|b| plain(b) || b == b'-')
}

// /^[A-Za-z0-9.-]+:\d{1,5}$/ with a port from 1.
fn is_remote(remote: &str) -> bool {
    remote.split_once(':').is_some_and(|(host, port)| {
        let plain = !host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b));
        let digits = port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit());
        plain && digits && port.parse::<u16>().is_ok_and(|port| port > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, Thrown};

    fn thrown(error: InventoryError) -> Thrown {
        error.0.into()
    }

    fn object(value: &Value) -> Result<&Object, Thrown> {
        value.as_object().ok_or_else(|| "no object".into())
    }

    fn text(value: &Value) -> Result<&str, Thrown> {
        value.as_str().ok_or_else(|| "not text".into())
    }

    fn written(allow: &Allow) -> Value {
        match allow {
            Allow::Any => json!("any"),
            Allow::Rules(rules) => rules.clone().into(),
        }
    }

    #[test]
    fn inventory_checks_answer_as_node() {
        answers::check("checks", "checkAllow", |a| {
            let option = |name| a.get(2).and_then(|o| o.get(name)).and_then(Value::as_bool);
            let allow = check_allow(
                object(&a[0])?,
                text(&a[1])?,
                option("any").unwrap_or(true),
                option("program").unwrap_or(false),
            );
            Ok(written(&allow.map_err(thrown)?))
        });
        answers::check("checks", "checkBlock", |a| {
            Ok(check_block(object(&a[0])?, text(&a[1])?).map_err(thrown)?.into())
        });
        answers::check("checks", "checkReview", |a| {
            let allow = Allow::read(&a[3]).map_err(Thrown::from)?;
            let programs = a[4]["programs"] == true;
            let review = check_review(object(&a[0])?, text(&a[1])?, object(&a[2])?, &allow, programs);
            Ok(review.map_err(thrown)?.into())
        });
    }

    fn message<T: std::fmt::Debug>(checked: Checked<T>) -> String {
        checked.unwrap_err().0
    }

    #[test]
    fn a_name_is_used_once() {
        let mut seen = BTreeMap::new();
        assert_eq!(
            check_common("ssh", &json!({"name": "web1"}), 0, &mut seen),
            Ok("ssh \"web1\"".into())
        );
        assert_eq!(
            message(check_common("ssh", &json!({"name": "web1"}), 1, &mut seen)),
            "ssh \"web1\": name: duplicate name"
        );
        assert_eq!(
            message(check_common("redis", &json!({"name": "web1"}), 0, &mut seen)),
            "redis \"web1\": name: duplicate name: \"ssh\" already has a target of this name"
        );
        assert_eq!(
            message(check_common("ssh", &json!(7), 2, &mut seen)),
            "ssh #2: must be an object"
        );
        assert_eq!(
            message(check_common("ssh", &json!({"name": "A"}), 3, &mut seen)),
            "ssh #3: name: must match /^[a-z0-9][a-z0-9-]{0,30}$/"
        );
        assert_eq!(
            message(check_common(
                "ssh",
                &json!({"name": "db1", "description": 1}),
                0,
                &mut seen
            )),
            "ssh \"db1\": description: must be a string"
        );
    }

    #[test]
    fn a_local_rule_starts_with_its_program() {
        let entry = |allow: Value| json!({"allow": allow}).as_object().unwrap().clone();
        assert_eq!(
            check_allow(&entry(Value::Null), "w", true, false)
                .map(|a| written(&a))
                .unwrap_err()
                .0,
            "w: allow: must be \"any\" or an array of rule strings"
        );
        assert_eq!(
            check_allow(&Object::new(), "w", true, false),
            Ok(Allow::Rules(Vec::new()))
        );
        assert_eq!(
            message(check_allow(&entry(json!("any")), "w", false, false)),
            "w: allow: \"any\" is not supported for local targets; list the commands"
        );
        assert_eq!(
            message(check_allow(&entry(json!([1])), "w", true, false)),
            "w: allow[0]: rule must be a string"
        );
        for rule in ["*", "...", "  * x"] {
            assert_eq!(
                message(check_allow(&entry(json!(["ls", rule])), "w", true, true)),
                "w: allow[1]: a local rule must start with the program name",
                "{rule}"
            );
        }
        assert_eq!(
            message(check_block(&json!({"block": [""]}).as_object().unwrap().clone(), "w")),
            "w: block[0]: rule is empty"
        );
    }

    // test/ssh.test.js, test/ssh-extra.test.js, test/jumps-inventory.test.js, test/tunnel-inventory.test.js
    #[test]
    fn ssh_settings_are_of_the_list_and_named_once() {
        assert_eq!(check_ssh_options(None, "o"), Ok(Vec::new()));
        let ok = json!(["Port=22", "ProxyJump=a@b,c", "UserKnownHostsFile=/x/%h"]);
        assert_eq!(check_ssh_options(Some(&ok), "o").unwrap().len(), 3);
        for (value, want) in [
            (
                json!([]),
                "o: must be a list of 1 to 16 ssh settings, each \"Key=Value\"",
            ),
            (
                json!(["Port 22"]),
                "o[0]: must have the form Key=Value, with only letters, digits and _ @ % + = : , . / -",
            ),
            (
                json!([1]),
                "o[0]: must have the form Key=Value, with only letters, digits and _ @ % + = : , . / -",
            ),
            (
                json!(["=x"]),
                "o[0]: must have the form Key=Value, with only letters, digits and _ @ % + = : , . / -",
            ),
            (
                json!(["User==x"]),
                "o[0]: a word may not start with \"=\" or contain \"==\" or \":=\"",
            ),
            (
                json!(["identityFile=/k"]),
                "o[0]: the setting IdentityFile is not supported here; use \"credentials\": { \"identityFile\": ... }",
            ),
            (
                json!(["LocalCommand=x"]),
                "o[0]: the setting LocalCommand is not supported; supported: Port User IdentitiesOnly StrictHostKeyChecking UserKnownHostsFile HostKeyAlias ConnectTimeout AddressFamily LogLevel ServerAliveInterval ServerAliveCountMax ProxyJump Compression HostKeyAlgorithms PubkeyAcceptedAlgorithms KexAlgorithms Ciphers MACs PreferredAuthentications WarnWeakCrypto",
            ),
            (
                json!(["ProxyJump=-oX"]),
                "o[0]: the value of ProxyJump may not start with \"-\"",
            ),
            (
                json!(["ProxyJump=a,-b"]),
                "o[0]: a hop of ProxyJump may not start with \"-\"",
            ),
            (
                json!(["ProxyJump=%h"]),
                "o[0]: the value of ProxyJump may not contain \"%\"",
            ),
            (json!(["Port=1", "port=2"]), "o[1]: names port twice"),
        ] {
            assert_eq!(message(check_ssh_options(Some(&value), "o")), want, "{value}");
        }
    }

    #[test]
    fn a_connection_keeps_what_is_given() {
        let entry = |value: Value| value.as_object().unwrap().clone();
        let full = json!({"host": "web1", "identityFile": "/k", "options": ["Port=22"], "jumps": ["ssh   -p 2  b1"], "passwordEnv": "P", "name": "x"});
        assert_eq!(
            Value::from(ssh_connection(&entry(full), "w").unwrap()),
            json!({"host": "web1", "identityFile": "/k", "options": ["Port=22"], "jumps": ["ssh -p 2 b1"], "passwordEnv": "P"})
        );
        assert_eq!(
            Value::from(ssh_connection(&entry(json!({"host": "web1"})), "w").unwrap()),
            json!({"host": "web1"})
        );
        for (jumps, want) in [
            (json!([]), "w: jumps: must be a list of 1 to 5 ssh commands"),
            (
                json!([" "]),
                "w: jumps[0]: must be an ssh command, for example \"ssh -i .ssh/key user@server\"",
            ),
            (
                json!(["ssh -i ~/k b"]),
                "w: jumps[0]: \"~\" is not allowed; a path without a leading \"/\" starts in the home folder of that login",
            ),
            (json!(["scp b"]), "w: jumps[0]: must start with \"ssh\""),
        ] {
            assert_eq!(
                message(ssh_connection(&entry(json!({"host": "web1", "jumps": jumps})), "w")),
                want
            );
        }
        assert_eq!(
            Value::from(check_tunnel(&json!({"host": "bastion1"}), "w").unwrap()),
            json!({"host": "bastion1", "jumps": []})
        );
        assert_eq!(
            message(check_tunnel(&json!([]), "w")),
            "w: tunnel: must be an object with \"host\" and optional \"jumps\""
        );
        assert_eq!(
            message(check_tunnel(&json!({"host": "b", "x": 1}), "w")),
            "w: tunnel: unknown key \"x\""
        );
        assert_eq!(
            message(check_tunnel(&json!({"host": "b", "jumps": null}), "w")),
            "w: tunnel.jumps: must be a list of 0 to 5 ssh commands"
        );
    }

    #[test]
    fn a_cluster_has_a_kubeconfig_and_maybe_a_tunnel() {
        let mut seen = BTreeSet::new();
        let connect = |value: Value, seen: &mut BTreeSet<u16>| kube_connection(value.as_object().unwrap(), "w", seen);
        assert_eq!(
            Value::from(connect(json!({"kubeconfig": "/k"}), &mut seen).unwrap()),
            json!({"kubeconfig": "/k", "tunnel": null})
        );
        let tunnel = json!({"host": "b", "localPort": 6443, "remote": "10.0.0.1:6443"});
        assert_eq!(
            Value::from(connect(json!({"kubeconfig": "/k", "tunnel": tunnel}), &mut seen).unwrap()),
            json!({"kubeconfig": "/k", "tunnel": tunnel})
        );
        assert_eq!(
            message(connect(json!({"kubeconfig": "/k", "tunnel": tunnel}), &mut seen)),
            "w: tunnel.localPort: port 6443 is already used elsewhere in the inventory"
        );
        for remote in [
            json!("x"),
            json!("a:0"),
            json!("a:65536"),
            json!(1),
            json!("a b:1"),
            json!("a:123456"),
        ] {
            let entry = json!({"kubeconfig": "/k", "tunnel": {"host": "b", "localPort": 7000, "remote": remote}});
            assert_eq!(
                message(connect(entry, &mut BTreeSet::new())),
                "w: tunnel.remote: must be host:port",
                "{remote}"
            );
        }
        assert_eq!(
            message(connect(json!({"kubeconfig": "/k", "tunnel": 1}), &mut seen)),
            "w: tunnel: must be an object"
        );
    }

    #[test]
    fn a_review_that_is_wrong_is_refused() {
        let reviewers = object(&json!({"r": {}})).unwrap().clone();
        let rules = Allow::Rules(vec!["ls".into()]);
        let check = |review: Value, allow: &Allow, programs: bool| {
            let entry = object(&json!({"review": review})).unwrap().clone();
            message(check_review(&entry, "e", &reviewers, allow, programs))
        };
        for (review, programs, text) in [
            (json!(1), false, "e: review: must be an object"),
            (
                json!({"reviewer": "r", "policy": "p", "programs": ["ls"]}),
                false,
                "e: review.programs: is only for local targets",
            ),
            (
                json!({"reviewer": "x", "policy": "p"}),
                false,
                "e: review.reviewer: must name an entry of \"reviewers\"",
            ),
            (
                json!({"reviewer": "r", "policy": " "}),
                false,
                "e: review.policy: must be 1 to 1000 characters",
            ),
        ] {
            assert_eq!(check(review, &rules, programs), text);
        }
        for programs in [
            json!([]),
            json!(["ls", "ls"]),
            json!(["..."]),
            json!(["-x"]),
            json!([1]),
        ] {
            let got = check(
                json!({"reviewer": "r", "policy": "p", "programs": programs}),
                &rules,
                true,
            );
            assert!(got.starts_with("e: review.programs: must be a list"), "{got}");
        }
        for accept in [json!([]), json!(["yes"]), json!(["sure", "sure"]), json!("sure")] {
            let got = check(json!({"reviewer": "r", "policy": "p", "accept": accept}), &rules, false);
            assert!(got.starts_with("e: review.accept: must be a list"), "{got}");
        }
        let any = check(json!({"reviewer": "r", "policy": "p"}), &Allow::Any, false);
        assert_eq!(any, "e: review: has no effect with allow: \"any\"; remove one of them");
        let entry =
            object(&json!({"review": {"reviewer": "r", "policy": " p ", "accept": ["likely"], "programs": ["ls"]}}))
                .unwrap()
                .clone();
        let got = check_review(&entry, "e", &reviewers, &rules, true).unwrap();
        assert_eq!(
            Value::from(got),
            json!({"review": {"reviewer": "r", "policy": "p", "accept": ["likely"], "programs": ["ls"]}})
        );
        assert_eq!(
            check_allow(object(&json!({"allow": "any"})).unwrap(), "e", true, false),
            Ok(Allow::Any)
        );
    }

    #[test]
    fn an_unknown_key_of_a_tunnel_is_refused() {
        let tunnel = json!({"host": "bastion1", "port": 1});
        assert!(message(check_tunnel(&tunnel, "e")).starts_with("e: tunnel: "));
        let entry = object(&json!({"kubeconfig": "/k", "tunnel": tunnel})).unwrap().clone();
        assert!(message(kube_connection(&entry, "e", &mut BTreeSet::new())).starts_with("e: tunnel: "));
    }
}
