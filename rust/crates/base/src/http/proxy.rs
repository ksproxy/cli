//! The proxy of the environment, of src/kinds/engines/http.js: how NO_PROXY is read.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// `net.isIPv6`: an address, with or without a zone behind "%".
fn is_ipv6(text: &str) -> bool {
    let zone_ok = |zone: &str| {
        !zone.is_empty()
            && zone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'))
    };
    match text.split_once('%') {
        Some((address, zone)) => zone_ok(zone) && Ipv6Addr::from_str(address).is_ok(),
        None => Ipv6Addr::from_str(text).is_ok(),
    }
}

fn is_ip(text: &str) -> bool {
    Ipv4Addr::from_str(text).is_ok() || is_ipv6(text)
}

/// A name that a shorter form of a NO_PROXY entry may be: not empty, without "*", not starting with ".", and without
/// ":", which would make it an IPv6 address that was never matched.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['*', ':']) && !name.starts_with('.')
}

/// `name:port`: the name before the last ":" that has only digits behind it.
fn with_port(entry: &str) -> Option<&str> {
    let (name, port) = entry.rsplit_once(':')?;
    (!name.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())).then_some(name)
}

/// The forms of one NO_PROXY entry that make the matching of Node read it as `fetch` read it: "*" stays; "*.name:port"
/// and ".name:port" also give "name:port"; "*.name" also gives "name", and ".name" stays; each only for a plain name;
/// "[v6]" and "[v6]:port" also come without the brackets, unless that form is an IPv6 address of its own; an IP address
/// and an entry with a port stay; a bare name also gives ".name".
fn forms(entry: &str) -> Vec<String> {
    let as_written = vec![entry.to_owned()];
    let and = |more: String| vec![entry.to_owned(), more];
    if entry == "*" {
        return as_written;
    }
    let star_dot = entry.strip_prefix("*.").map(|rest| (true, rest));
    if let Some((star, rest)) = star_dot.or_else(|| entry.strip_prefix('.').map(|rest| (false, rest))) {
        return match with_port(rest) {
            Some(name) if is_plain_name(name) => and(rest.to_owned()),
            Some(_) => as_written,
            None if star && is_plain_name(rest) => and(rest.to_owned()),
            None => as_written,
        };
    }
    let bracketed = entry.strip_prefix('[').and_then(|rest| rest.split_once(']'));
    if let Some((inside, port)) = bracketed
        && !inside.contains(']')
        && (port.is_empty() || with_port(&format!("x{port}")).is_some_and(|x| x == "x"))
    {
        let plain = format!("{inside}{port}");
        return if is_ipv6(inside) && (port.is_empty() || !is_ipv6(&plain)) {
            and(plain)
        } else {
            as_written
        };
    }
    if is_ip(entry) || with_port(entry).is_some() || entry.starts_with('[') {
        return as_written;
    }
    and(format!(".{entry}"))
}

/// A NO_PROXY value as `fetch` read it, for the matching of Node: the entries split on commas and white space, the empty
/// ones dropped, each with its forms, joined by commas. A value without an entry, such as " ", stays as written: Node
/// reads it as it read the original, and does not take the other variable for an empty one.
pub fn widen_no_proxy(value: &str) -> String {
    let entries: Vec<&str> = value
        .split(|c: char| c == ',' || crate::js::is_space(c))
        .filter(|entry| !entry.is_empty())
        .collect();
    if entries.is_empty() {
        return value.to_owned();
    }
    entries.into_iter().flat_map(forms).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests;
