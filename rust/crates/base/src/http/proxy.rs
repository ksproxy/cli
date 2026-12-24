//! The proxy of the environment, of src/kinds/engines/http.js: which proxy a request goes through, as Node 26 chooses it
//! with `NODE_USE_ENV_PROXY`, how NO_PROXY is read, and the logins that a reply may not show.

use crate::connection_string::try_decoded;
use crate::js::url;
use crate::{Env, js};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// The shortest password of a proxy login that is hidden on its own.
const SHORT_PASSWORD: usize = 8;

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

/// The options of NODE_OPTIONS as Node splits them: at spaces, a part in double quotes whole, with a backslash before
/// a sign as that sign. In the name of an option "_" stands for "-".
fn node_options(all: &str) -> Vec<String> {
    let mut options = Vec::new();
    let (mut one, mut quoted) = (String::new(), false);
    let mut signs = all.chars();
    while let Some(c) = signs.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => one.extend(signs.next()),
            ' ' if !quoted => options.push(std::mem::take(&mut one)),
            c => one.push(c),
        }
    }
    options.push(one);
    for option in &mut options {
        let end = option.find('=').unwrap_or(option.len());
        let name = option[..end].replace('_', "-");
        option.replace_range(..end, &name);
    }
    options
}

/// What ends Node before any line of ksproxy runs, with `NODE_USE_ENV_PROXY`: the message of its error. Node reads the
/// addresses three times: for the agent of `http`, for the dispatcher of `fetch`, and for the agent of `https`.
pub fn stops_at_start(env: &Env) -> Option<String> {
    if !switched_on(env) {
        return None;
    }
    let set = |name: &str| env.get(name).map(String::as_str);
    let filled = |name: &str| set(name).filter(|value| !value.is_empty());
    let agent = |lower: &str, upper: &str| filled(lower).or_else(|| filled(upper)).and_then(agent_refuses);
    let fetch = |lower: &str, upper: &str| {
        let address = set(lower).or_else(|| set(upper));
        address.filter(|value| !value.is_empty()).and_then(fetch_refuses)
    };
    // `fetch` is set up only when one of the four names an address.
    let any = ["http_proxy", "HTTP_PROXY", "https_proxy", "HTTPS_PROXY"]
        .iter()
        .any(|name| filled(name).is_some());
    agent("http_proxy", "HTTP_PROXY")
        .or_else(|| any.then(|| fetch("http_proxy", "HTTP_PROXY")).flatten())
        .or_else(|| any.then(|| fetch("https_proxy", "HTTPS_PROXY")).flatten())
        .or_else(|| agent("https_proxy", "HTTPS_PROXY"))
}

/// What the agent of `http` or `https` says to an address.
fn agent_refuses(address: &str) -> Option<String> {
    let unreadable = || Some(format!("Invalid proxy URL: {}", redacted(address)));
    if address.contains(['\r', '\n']) {
        return unreadable();
    }
    // Every other scheme is left alone.
    if !address.starts_with("http://") && !address.starts_with("https://") {
        return None;
    }
    let Some(url) = url::parse(address) else {
        return unreadable();
    };
    let (user, password) = (url.username(), url.password());
    let login = !user.is_empty() || !password.is_empty();
    (login && !decodes(&user, &password)).then(|| URI_MALFORMED.to_owned())
}

/// What the dispatcher of `fetch` says to an address.
fn fetch_refuses(address: &str) -> Option<String> {
    let Some(url) = url::parse(address) else {
        return Some("Invalid URL".to_owned());
    };
    let (user, password) = (url.username(), url.password());
    // Without a user name `fetch` makes no login, and decodes nothing.
    if !user.is_empty() && !decodes(&user, &password) {
        return Some(URI_MALFORMED.to_owned());
    }
    match url.protocol().as_str() {
        "socks5:" | "socks:" => None,
        "http:" | "https:" => {
            let more = url.pathname() != "/" || !url.search().is_empty() || !url.hash().is_empty();
            more.then(|| "invalid url".to_owned())
        }
        _ => Some("Invalid URL protocol: the URL must start with `http:` or `https:`.".to_owned()),
    }
}

const URI_MALFORMED: &str = "URI malformed";

fn decodes(user: &str, password: &str) -> bool {
    try_decoded(user).is_some() && try_decoded(password).is_some()
}

/// `redactProxyUrl` of Node: an address as its message shows it, without the login.
fn redacted(address: &str) -> String {
    let mut shown = address.to_owned();
    if let Some(url) = url::parse(address)
        && !(url.username().is_empty() && url.password().is_empty())
    {
        // In a written address the login has no "@" of its own.
        shown = url.href();
        if let (Some(from), Some(to)) = (shown.find("//"), shown.find('@')) {
            shown.replace_range(from + 2..=to, "");
        }
    }
    let Some(last) = shown.rfind('@') else {
        return shown;
    };
    // What is left before an "@" may be a login that was not read as one: all of it goes, but the scheme and the slashes.
    let scheme = ["https:", "http:"].into_iter().find(|scheme| {
        let start = shown.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    });
    let after = &shown[scheme.map_or(0, str::len)..];
    let rest = after.trim_start_matches(|c: char| c == '/' || c == '\\' || js::is_space(c));
    let kept = &shown[..shown.len() - rest.len()];
    format!("{kept}[redacted]@{}", &shown[last + 1..])
}

/// Whether Node was told to use the proxy variables: the option counts before the variable, and of the two options the
/// last one.
fn switched_on(env: &Env) -> bool {
    let options = env.get("NODE_OPTIONS").map_or_else(Vec::new, |all| node_options(all));
    let switched = options.iter().rev().find_map(|one| match one.as_str() {
        "--use-env-proxy" => Some(true),
        "--no-use-env-proxy" => Some(false),
        _ => None,
    });
    switched.unwrap_or_else(|| env.get("NODE_USE_ENV_PROXY").is_some_and(|value| value == "1"))
}

/// A proxy to send through. It holds the login, so it derives no `Debug`.
pub(crate) struct Proxy {
    /// The connection to the proxy is TLS.
    pub tls: bool,
    pub host: String,
    pub port: u16,
    /// The value of `proxy-authorization`.
    pub authorization: Option<String>,
}

/// A proxy address that Node cannot read: it sends nothing with it.
pub(crate) struct Unusable;

/// The proxy variables of the process, none when Node is not told to use them. They hold logins: no `Debug`.
#[derive(Default)]
pub(crate) struct Proxies {
    http_lower: Option<String>,
    http_upper: Option<String>,
    https_lower: Option<String>,
    https_upper: Option<String>,
    no_lower: Option<String>,
    no_upper: Option<String>,
}

/// The one of a pair that counts: the lower-case one whenever it is set, also to an empty text, as `fetch` took it.
fn counted<'a>(lower: &'a Option<String>, upper: &'a Option<String>) -> Option<&'a str> {
    lower.as_deref().or(upper.as_deref())
}

impl Proxy {
    /// The proxy that an address names, with its login or, without `login`, with none. A login that does not decode
    /// makes Node fail.
    fn of(url: &url::Url, login: bool) -> Result<Proxy, Unusable> {
        let authorization = if !login || url.username().is_empty() && url.password().is_empty() {
            None
        } else {
            let user = try_decoded(&url.username()).ok_or(Unusable)?;
            let password = try_decoded(&url.password()).ok_or(Unusable)?;
            let login = js::base64_encode(format!("{user}:{password}").as_bytes());
            Some(format!("Basic {login}"))
        };
        let secure = url.protocol() == "https:";
        let name = url.hostname();
        let name = name
            .strip_prefix('[')
            .and_then(|n| n.strip_suffix(']'))
            .unwrap_or(&name);
        Ok(Proxy {
            tls: secure,
            host: name.to_owned(),
            port: url.port().parse().unwrap_or(if secure { 443 } else { 80 }),
            authorization,
        })
    }
}

/// NO_PROXY as `fetch` reads it: `*` alone, or entries split at commas and white space; a name, `.name` or `*.name`
/// covers the name and every name under it, on one port where the entry names one. It takes what Node 24 takes and what
/// Node 26 takes beside it: one dot at the end and brackets count for nothing, on either side, `*` is an entry also in
/// a list, and two colons make an address with no port.
fn fetch_goes_direct(no_proxy: &str, hostname: &str, port: u16) -> bool {
    let plain = |name: &str| {
        let name = name.strip_suffix('.').unwrap_or(name);
        let inner = name.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'));
        js::lower(inner.unwrap_or(name))
    };
    let host = plain(hostname);
    let raw = js::lower(hostname);
    let entries = no_proxy
        .split(|c: char| c == ',' || js::is_space(c))
        .filter(|entry| !entry.is_empty());
    entries.map(js::lower).any(|entry| {
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        // An address without brackets has no port; one in brackets has the port behind them.
        let has_port = entry.starts_with('[') || entry.matches(':').count() < 2;
        let (name, wanted) = match entry.rsplit_once(':') {
            Some((name, number)) if has_port && !name.is_empty() && digits(number) => {
                // The port 0 counts as no port.
                let number = number.parse::<u16>().ok();
                (name, if number == Some(0) { Some(port) } else { number })
            }
            _ => (entry.as_str(), Some(port)),
        };
        // In Node 26 an entry that began with "*." covers only what is under the name, not the name itself.
        let under_only = name.starts_with("*.");
        let name = name
            .strip_prefix("*.")
            .or_else(|| name.strip_prefix('.'))
            .unwrap_or(name);
        let covers = |host: &str, name: &str| {
            let before = host.strip_suffix(name);
            before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
        };
        // As Node 24, on the texts as they are (an empty name there covers a host that ends in a dot), and as Node 26.
        let older = if name.is_empty() {
            raw.ends_with('.')
        } else {
            covers(&raw, name)
        };
        let name = plain(name);
        let itself = under_only && host == name;
        let newer = name == "*" || (!name.is_empty() && !itself && covers(&host, &name));
        wanted == Some(port) && (older || newer)
    })
}

impl Proxies {
    pub fn from_env(env: &Env) -> Proxies {
        if !switched_on(env) {
            return Proxies::default();
        }
        let read = |name: &str| env.get(name).cloned();
        Proxies {
            http_lower: read("http_proxy"),
            http_upper: read("HTTP_PROXY"),
            https_lower: read("https_proxy"),
            https_upper: read("HTTPS_PROXY"),
            no_lower: read("no_proxy"),
            no_upper: read("NO_PROXY"),
        }
    }

    /// The proxy for a request to `host`, without brackets, at `port`; `None` for a request that goes direct. For https
    /// the http proxy counts when no https proxy is given.
    pub fn choose(&self, https: bool, host: &str, port: u16) -> Result<Option<Proxy>, Unusable> {
        let http = counted(&self.http_lower, &self.http_upper);
        let chosen = if https {
            counted(&self.https_lower, &self.https_upper)
                .filter(|value| !value.is_empty())
                .or(http)
        } else {
            http
        };
        let Some(address) = chosen.filter(|value| !value.is_empty()) else {
            return Ok(None);
        };
        if address.contains(['\r', '\n']) {
            return Err(Unusable);
        }
        if !address.starts_with("http://") && !address.starts_with("https://") {
            return Ok(None);
        }
        let url = url::parse(address).ok_or(Unusable)?;
        let proxy = Proxy::of(&url, true)?;
        let no_proxy = counted(&self.no_lower, &self.no_upper).map(widen_no_proxy);
        if no_proxy.is_some_and(|list| !list.is_empty() && bypasses(&list, host, port)) {
            return Ok(None);
        }
        Ok(Some(proxy))
    }

    /// The proxy of `fetch` for a request to `hostname`, an IPv6 address in brackets, at `port`: as undici 7 reads the
    /// variables, which is what `send` imitates for `http` of Node. Loopback hosts go through the proxy too.
    pub fn choose_for_fetch(
        &self,
        https: bool,
        hostname: &str,
        port: u16,
    ) -> Result<Option<Proxy>, Option<&'static str>> {
        let http = counted(&self.http_lower, &self.http_upper).filter(|value| !value.is_empty());
        let chosen = if https {
            counted(&self.https_lower, &self.https_upper)
                .filter(|value| !value.is_empty())
                .or(http)
        } else {
            http
        };
        let Some(address) = chosen else {
            return Ok(None);
        };
        let no_proxy = counted(&self.no_lower, &self.no_upper).unwrap_or_default();
        if fetch_goes_direct(no_proxy, &js::lower(hostname), port) {
            return Ok(None);
        }
        // Unlike `http`, `fetch` takes the scheme in any case and fails on every other address.
        let url = url::parse(address).ok_or(None)?;
        // Node speaks SOCKS with such a proxy. It is not gone around: the request fails, and says why.
        let socks = url.protocol().starts_with("socks");
        if url.protocol() != "http:" && url.protocol() != "https:" {
            let why = socks.then_some("the proxy is a SOCKS proxy, which ksproxy cannot use");
            return Err(why);
        }
        // `fetch` of Node leaves a login without a user name out, and reads nothing of it.
        let login = !url.username().is_empty();
        Proxy::of(&url, login).map(Some).map_err(|_| None)
    }

    /// The forms of the logins of every proxy variable that a reply may show: the base64 of user and password that is
    /// sent, and the password (the user name when there is none) when it is long enough to be told from other text.
    pub fn login_forms(&self) -> Vec<String> {
        let variables = [&self.http_upper, &self.http_lower, &self.https_upper, &self.https_lower];
        let mut forms = Vec::new();
        for url in variables.into_iter().flatten().filter_map(|value| url::parse(value)) {
            let (user, password) = (url.username(), url.password());
            if user.is_empty() && password.is_empty() {
                continue;
            }
            let decoded = |part: &str| try_decoded(part).unwrap_or_else(|| part.to_owned());
            let (user, password) = (decoded(&user), decoded(&password));
            forms.push(js::base64_encode(format!("{user}:{password}").as_bytes()));
            let secret = if password.is_empty() { user } else { password };
            if js::len(&secret) >= SHORT_PASSWORD {
                forms.push(secret);
            }
        }
        forms
    }
}

/// `shouldUseProxy` of Node, turned round: whether an entry of NO_PROXY keeps this host from the proxy.
fn bypasses(list: &str, host: &str, port: u16) -> bool {
    let host = js::lower(host);
    let with_port = format!("{host}:{port}");
    list.split(',').map(|entry| js::lower(js::trim(entry))).any(|entry| {
        if entry == "*" || entry == host || entry == with_port {
            return true;
        }
        if let Some(suffix) = entry.strip_prefix('.')
            && host
                .strip_suffix(suffix)
                .is_some_and(|before| before.is_empty() || before.ends_with('.'))
        {
            return true;
        }
        if entry.starts_with("*.") && host.ends_with(&entry[1..]) {
            return true;
        }
        let mut ends = entry.split('-').map(|end| Ipv4Addr::from_str(js::trim(end)).ok());
        match (Ipv4Addr::from_str(&host), ends.next(), ends.next()) {
            (Ok(address), Some(Some(first)), Some(Some(last))) => first <= address && address <= last,
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests;
