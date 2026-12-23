//! The addresses of the listener: what `--listen` may name, and what a `Host` header may say.

use ksp_base::js;
use std::ffi::{CStr, CString};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};

const FORM: &str = "--listen: write HOST:PORT, such as 192.168.1.20:7443, or [fd00::5]:7443 for IPv6";
const PORT: &str = "--listen: PORT must be a number from 1 to 65535";
const NAME: &str = "--listen: HOST must be an IP address, IPv6 in brackets; a name is not accepted";
const ZONE: &str = "--listen: only a link-local IPv6 address takes an interface after %, such as [fe80::1%en0]:7443";
const NEEDS_ZONE: &str = "--listen: a link-local IPv6 address needs its interface after %, such as [fe80::1%en0]:7443";

/// An address to listen on: an IP address in its one written form, a link-local one with its interface after `%`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub port: u16,
}

impl Address {
    pub fn is_v6(&self) -> bool {
        self.host.contains(':')
    }

    /// The address for the system; None for a host that is none, or an interface that is not there.
    pub(super) fn to_socket(&self) -> Option<SocketAddr> {
        let (host, zone) = split_zone(&self.host);
        let ip: IpAddr = host.parse().ok()?;
        match (ip, zone) {
            (IpAddr::V6(ip), Some(zone)) => {
                let name = CString::new(zone).ok()?;
                // SAFETY: the name ends with a 0 and lives until the call returns.
                let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
                (index != 0).then(|| SocketAddrV6::new(ip, self.port, 0, index).into())
            }
            _ => Some((ip, self.port).into()),
        }
    }

    /// `HOST:PORT` with the port that the system gave.
    pub(super) fn bound(&self, port: u16) -> String {
        if self.is_v6() {
            format!("[{}]:{port}", self.host)
        } else {
            format!("{}:{port}", self.host)
        }
    }
}

/// An address of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub address: IpAddr,
}

/// The address of an entry of the system; None for one that is none of the two families.
///
/// # Safety
///
/// `found` is null, or names an address of the system whose size is that of its family.
unsafe fn ip_of(found: *const libc::sockaddr) -> Option<IpAddr> {
    // SAFETY: as the caller says; each read is of the type of the family.
    unsafe {
        match i32::from(found.as_ref()?.sa_family) {
            libc::AF_INET => {
                let v4 = found.cast::<libc::sockaddr_in>().read_unaligned();
                Some(Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr)).into())
            }
            libc::AF_INET6 => {
                let v6 = found.cast::<libc::sockaddr_in6>().read_unaligned();
                Some(Ipv6Addr::from(v6.sin6_addr.s6_addr).into())
            }
            _ => None,
        }
    }
}

/// The addresses of the interfaces that are up, as `os.networkInterfaces()` gives them.
pub fn own_interfaces() -> Vec<Interface> {
    let mut all = Vec::new();
    let mut first = std::ptr::null_mut();
    // SAFETY: the call writes one pointer, null when it fails.
    unsafe { libc::getifaddrs(&raw mut first) };
    let mut next = first;
    // SAFETY: each pointer of the list is null or names an entry that lives until freeifaddrs, which takes null too;
    // the address of an entry is null or has the size of its family; the name ends with a 0.
    unsafe {
        while let Some(entry) = next.as_ref() {
            next = entry.ifa_next;
            let running = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_uint;
            if let Some(address) = ip_of(entry.ifa_addr).filter(|_| entry.ifa_flags & running == running) {
                all.push(Interface {
                    name: CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned(),
                    address,
                });
            }
        }
        libc::freeifaddrs(first);
    }
    all
}

fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

// The host without the interface after `%`, and that interface.
fn split_zone(host: &str) -> (&str, Option<&str>) {
    host.split_once('%')
        .map_or((host, None), |(host, zone)| (host, Some(zone)))
}

// `HOST:PORT` or `[HOST]:PORT`: the host, whether it had brackets, and the port when there is one. No part is empty.
fn split_port(text: &str) -> Option<(&str, bool, Option<&str>)> {
    let (host, bracketed, rest) = match text.strip_prefix('[') {
        Some(rest) => rest.split_once(']').map(|(host, rest)| (host, true, rest))?,
        None => {
            let (host, rest) = text.split_at(text.find(':').unwrap_or(text.len()));
            (host, false, rest)
        }
    };
    let port = match rest.strip_prefix(':') {
        Some(port) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => Some(port),
        None if rest.is_empty() => None,
        _ => return None,
    };
    let is_host = !host.is_empty() && (bracketed || !host.contains(['[', ']']));
    is_host.then_some((host, bracketed, port))
}

/// One `--listen` value: `A.B.C.D:PORT` or `[IPV6]:PORT`, an address that is loopback or private and one of this
/// machine (`own_interfaces`). A link-local IPv6 address takes its interface: `[fe80::1%en0]:7443`.
pub fn parse_listen(text: &str, interfaces: &[Interface]) -> Result<Address, String> {
    let (written, bracketed, Some(port)) = split_port(text).ok_or(FORM)? else {
        return Err(FORM.into());
    };
    let number = port.parse().ok().filter(|port| *port > 0);
    let port: u16 = number.filter(|_| !port.starts_with('0')).ok_or(PORT)?;
    let (host, zone) = split_zone(written);
    let ip: IpAddr = if bracketed {
        host.parse::<Ipv6Addr>().map_err(|_| NAME)?.into()
    } else {
        // An IPv4 address with a zone is an address with a zone, as below.
        host.parse::<Ipv4Addr>().map_err(|_| NAME)?.into()
    };
    let link_local = matches!(ip, IpAddr::V6(ip) if ip.is_unicast_link_local());
    if zone.is_some() && !link_local {
        return Err(ZONE.into());
    }
    if link_local && zone.is_none() {
        return Err(NEEDS_ZONE.into());
    }
    let mut own = interfaces.iter().filter(|i| i.address == ip);
    if !is_private(ip) || !own.any(|i| zone.is_none_or(|zone| i.name == zone)) {
        let given = text.rsplit_once(':').map_or(text, |(host, _)| host);
        return Err(format!(
            "--listen: {given} is not a loopback or private address of this machine"
        ));
    }
    let host = zone.map_or_else(|| ip.to_string(), |zone| format!("{ip}%{zone}"));
    Ok(Address { host, port })
}

/// The `Host` values that a request to this address and port may give, in the form of `host_key`: the address without
/// its interface, and `localhost` for a loopback address.
pub fn allowed_hosts(address: &Address, port: u16) -> Vec<String> {
    let host = split_zone(&address.host).0;
    let ip: Option<IpAddr> = host.parse().ok();
    let key = match ip {
        Some(IpAddr::V6(ip)) => format!("[{ip}]:{port}"),
        _ => format!("{host}:{port}"),
    };
    let mut hosts = vec![key];
    if ip.is_some_and(|ip| ip.is_loopback()) {
        hosts.push(format!("localhost:{port}"));
    }
    hosts
}

/// A `Host` value as HOST:PORT in lower case, an IPv6 address in one form and without its interface, and the port of
/// the scheme when it gives none; None when it is no host with an optional port.
pub(super) fn host_key(value: &str, default_port: &str) -> Option<String> {
    let value = js::lower(value);
    let (host, bracketed, port) = split_port(&value)?;
    let port = port.unwrap_or(default_port);
    if !bracketed {
        return Some(format!("{host}:{port}"));
    }
    let ip: Ipv6Addr = split_zone(host).0.parse().ok()?;
    Some(format!("[{ip}]:{port}"))
}

/// `socket.remoteAddress`: a link-local address has its interface after `%`.
pub(super) fn peer_text(peer: SocketAddr) -> String {
    let text = peer.ip().to_string();
    match peer {
        SocketAddr::V6(v6) if v6.ip().is_unicast_link_local() && v6.scope_id() > 0 => {
            format!("{text}%{}", interface_name(v6.scope_id()))
        }
        _ => text,
    }
}

// The name of an interface, or its number when it has none any more.
fn interface_name(index: u32) -> String {
    let mut name = [0; libc::IF_NAMESIZE];
    // SAFETY: the buffer has the size that the call asks for; what it gives back is null or that buffer, with a 0 at
    // its end.
    unsafe {
        let found = libc::if_indextoname(index, name.as_mut_ptr());
        if found.is_null() {
            return index.to_string();
        }
        CStr::from_ptr(found).to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Not every machine of the tests has an IPv6 address.
    #[test]
    fn an_ipv6_address_of_the_system() {
        // SAFETY: all zeros is a value of this plain C struct.
        let mut found: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
        found.sin6_family = libc::AF_INET6 as libc::sa_family_t;
        let ip: Ipv6Addr = "fd00::5".parse().unwrap();
        found.sin6_addr.s6_addr = ip.octets();
        // SAFETY: the first pointer names a whole address of its family, the second one is null.
        let got = unsafe { [ip_of((&raw const found).cast()), ip_of(std::ptr::null())] };
        assert_eq!(got, [Some(ip.into()), None]);
        let own = Address {
            host: ip.to_string(),
            port: 0,
        };
        assert_eq!(own.bound(7443), "[fd00::5]:7443");
    }
}
