//! What tls.checkServerIdentity of Node asks of the names of a certificate, asked beside the check of the TLS library.

use std::net::IpAddr;

/// Whether Node takes a certificate with these DNS names and IP addresses for the host `name`. A host that is no address and no
/// plain ASCII name is refused, and the common name of a certificate is never looked at.
pub fn accepts(name: &str, dns: &[&str], ips: &[IpAddr]) -> bool {
    let bare = without_dot(name);
    let unbracketed = bare.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'));
    let address = match unbracketed.map(str::parse) {
        Some(Ok(address @ IpAddr::V6(_))) => Ok(address),
        _ => bare.parse::<IpAddr>(),
    };
    if let Ok(address) = address {
        return ips.contains(&address);
    }
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)) {
        return false;
    }
    // One dot at the end goes, as in the names: not a second one.
    let host = labels(name);
    // Not `js::url`: Node turns the name with `domainToASCII`, which refuses a broken xn-- label where `new URL` takes
    // it as it is.
    // Node turns the name into ASCII first, and what is no name then matches nothing: a broken xn-- label.
    if !matches!(url::Host::parse(name), Ok(url::Host::Domain(domain)) if domain.eq_ignore_ascii_case(name)) {
        return false;
    }
    // Node reads a name whose last label is a number as another spelling of an IPv4 address, or as no name.
    !labels(bare).last().is_some_and(|last| is_number(last)) && dns.iter().any(|pattern| matches(&host, pattern))
}

fn without_dot(name: &str) -> &str {
    name.strip_suffix('.').unwrap_or(name)
}

fn labels(name: &str) -> Vec<String> {
    without_dot(name).split('.').map(str::to_ascii_lowercase).collect()
}

fn is_number(label: &str) -> bool {
    let hex = label.strip_prefix("0x");
    hex.is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))
        || (!label.is_empty() && label.bytes().all(|b| b.is_ascii_digit()))
}

/// `check` of `checkServerIdentity`: the labels behind the first one are equal, and the first is equal or fits the one
/// `*` of the name, which then needs two more labels.
fn matches(host: &[String], pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let pattern = labels(pattern);
    let odd = |label: &String| label.is_empty() || label.bytes().any(|b| !(0x21..=0x7f).contains(&b));
    let (Some((first, rest)), Some((name, others))) = (host.split_first(), pattern.split_first()) else {
        return false;
    };
    if rest != others || pattern.iter().any(odd) {
        return false;
    }
    let Some((prefix, suffix)) = name.split_once('*').filter(|_| !name.contains("xn--")) else {
        return first == name;
    };
    !suffix.contains('*')
        && pattern.len() > 2
        && prefix.len() + suffix.len() <= first.len()
        && first.starts_with(prefix)
        && first.ends_with(suffix)
}

#[cfg(test)]
mod tests;
