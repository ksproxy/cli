//! src/server-change.js: the server of a target whose connection comes from a string (uriEnv), kept only in memory, and
//! the line of a reconnect that uses another server.

use crate::js;
use crate::refs::shown_ref;
use std::net::{Ipv4Addr, Ipv6Addr};

/// The kinds whose `tunnelTo` gives the one server of every string they open.
const STRING_SERVER_KINDS: [&str; 3] = ["postgres", "mysql", "redis"];

/// What start keeps for a target with `uriEnv` of such a kind: the address that `address` gives ("host:port" or
/// "[v6]:port"), its host in one spelling; None else, and `address` is then not called. None from `address` is a
/// refusal of the kind.
pub fn server_address_of(
    kind: &str,
    uri_env: Option<&str>,
    address: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let kind_has_one = STRING_SERVER_KINDS.contains(&kind);
    if uri_env.is_none() || !kind_has_one {
        return None;
    }
    let given = address()?;
    let (host, port) = given.rsplit_once(':')?;
    Some(format!("{}:{port}", one_spelling(host)))
}

/// The text of the line when `before` and `now` are two known servers that differ. It names the variable, never a server.
pub fn server_moved(uri_env: &str, before: Option<&str>, now: Option<&str>) -> Option<String> {
    let (before, now) = (before?, now?);
    (before != now).then(|| format!("now connects to another server ({} changed)", shown_ref("uri", uri_env)))
}

// The host as a URL reads it (lower-cased, an IPv4 address in four numbers, an IPv6 address in its shortest form),
// without one dot at the end. A host that a URL does not take is only lower-cased.
fn one_spelling(host: &str) -> String {
    let read = url_host(host).unwrap_or_else(|| js::lower(host));
    read.strip_suffix('.').map(str::to_owned).unwrap_or(read)
}

// The WHATWG reading of a host, without the conversion of a name that is not ASCII (rust/DIFFERENCES.md).
fn url_host(host: &str) -> Option<String> {
    if let Some(inner) = host.strip_prefix('[') {
        let address: Ipv6Addr = inner.strip_suffix(']')?.parse().ok()?;
        return Some(format!("[{}]", ipv6_text(address)));
    }
    let name = js::lower(&String::from_utf8_lossy(&percent_decoded(host)));
    let forbidden = |c: char| c <= ' ' || c == '\u{7f}' || "#/:<>?@[\\]^|%".contains(c);
    if name.is_empty() || name.contains(forbidden) {
        return None;
    }
    let labels = name.strip_suffix('.').unwrap_or(&name);
    let last = labels.rsplit('.').next().unwrap_or_default();
    let numeric = !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit());
    let hex = last
        .strip_prefix("0x")
        .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_hexdigit()));
    // A host that ends in a number is an IPv4 address or no host.
    if numeric || hex {
        return ipv4(labels).map(|address| Ipv4Addr::from(address).to_string());
    }
    Some(name)
}

fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        let pair = bytes
            .get(at + 1..at + 3)
            .filter(|p| b == b'%' && p.iter().all(u8::is_ascii_hexdigit));
        match pair.and_then(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()) {
            Some(decoded) => {
                out.push(decoded);
                at += 3;
            }
            None => {
                out.push(b);
                at += 1;
            }
        }
    }
    out
}

// Up to four numbers, decimal, octal (0...) or hex (0x...), the last one filling the bytes that are left.
fn ipv4(text: &str) -> Option<u32> {
    let mut numbers = Vec::new();
    for part in text.split('.') {
        let (digits, radix) = match part.strip_prefix("0x") {
            Some(rest) => (rest, 16),
            None if part.len() > 1 && part.starts_with('0') => (&part[1..], 8),
            None if part.is_empty() => return None,
            None => (part, 10),
        };
        if !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        let number = if digits.is_empty() {
            0
        } else {
            u64::from_str_radix(digits, radix).ok()?
        };
        numbers.push(number);
    }
    let last = numbers.pop()?;
    if numbers.len() > 3 || numbers.iter().any(|&n| n > 255) || last >= 1 << (8 * (4 - numbers.len())) {
        return None;
    }
    let high = numbers
        .iter()
        .enumerate()
        .fold(0, |all, (i, &n)| all | n << (8 * (3 - i)));
    u32::try_from(high | last).ok()
}

// As a URL writes it: hex groups, the first longest run of zero groups (two or more) as "::", never dotted numbers.
fn ipv6_text(address: Ipv6Addr) -> String {
    let groups = address.segments();
    let mut best = (0, 0);
    let mut start = 0;
    for (i, &group) in groups.iter().enumerate() {
        if group != 0 {
            start = i + 1;
        } else if i + 1 - start > best.1 {
            best = (start, i + 1 - start);
        }
    }
    let written = |part: &[u16]| part.iter().map(|g| format!("{g:x}")).collect::<Vec<_>>().join(":");
    let (from, count) = best;
    if count < 2 {
        return written(&groups);
    }
    let (before, rest) = groups.split_at(from);
    format!(
        "{}::{}",
        written(before),
        written(rest.get(count..).unwrap_or_default())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;
    use serde_json::Value;

    #[test]
    fn server_moved_answers_as_node() {
        answers::check("server-change", "serverMoved", |a| {
            Ok(server_moved(
                a[0]["uriEnv"].as_str().unwrap_or_default(),
                a[1].as_str(),
                a[2].as_str(),
            )
            .map_or(Value::Null, Into::into))
        });
    }

    // test/server-change.test.js: one spelling of a host, against what Node's URL gives
    #[test]
    fn a_host_is_written_as_node_writes_it() {
        let table = js::parse(include_str!("../tests/data/url-hosts.json")).unwrap();
        let table: Vec<(String, String)> = serde_json::from_value(table).unwrap();
        for (host, want) in table {
            let got = server_address_of("postgres", Some("X"), || Some(format!("{host}:5432")));
            assert_eq!(got.unwrap(), format!("{want}:5432"), "{host:?}");
        }
    }

    #[test]
    fn an_address_is_kept_only_for_a_string_of_postgres_mysql_and_redis() {
        for kind in ["postgres", "mysql", "redis"] {
            assert_eq!(
                server_address_of(kind, Some("X"), || Some("DB1:1".into())).as_deref(),
                Some("db1:1")
            );
        }
        for (kind, uri_env) in [("postgres", None), ("mongodb", Some("X")), ("http", Some("X"))] {
            assert_eq!(server_address_of(kind, uri_env, || panic!("asked")), None);
        }
        assert_eq!(server_address_of("postgres", Some("X"), || None), None);
    }
}
