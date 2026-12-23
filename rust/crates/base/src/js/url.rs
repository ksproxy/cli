//! `new URL` of Node: the WHATWG URL, read by the package `url`, and each part as its JavaScript property gives it.

use crate::connection_string::try_decoded;

/// An address that was read.
#[derive(Clone)]
pub struct Url {
    read: url::Url,
    // Where the package read a mark in place of a piece: the labels of the host by their places (`with_labels_kept`),
    // and what the marks of the path begin with (`with_paths_kept`). A mark is given back only where it was put, so that an
    // address that spells one itself, as with escapes or wide letters in its host, keeps what it says.
    labels: Vec<usize>,
    paths: Option<String>,
}

// By hand: an address can hold a password.
impl std::fmt::Debug for Url {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Url(***)")
    }
}

// Each mark stands for a piece that the package would read otherwise than Node, and every part gives the piece back.
const LABEL: &str = "x0--l"; // "xn--" at the start of a label of a host
// A mark of a path is what the path does not hold, "x0--" to "x9--", and one of these.
const EMPTY: char = 'e'; // an empty piece at the start of the path of a file
const COLON: char = 'c'; // the ":" of a piece such as "a:"
const BAR: char = 'b'; // the "|" of one

/// `new URL(text)`; None where it throws.
pub fn parse(text: &str) -> Option<Url> {
    // What the standard takes away before it reads: controls and spaces at the ends, tabs and line ends everywhere.
    let text: String = text
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let (text, paths) = match with_paths_kept(&text) {
        Some((rewritten, mark)) => (rewritten, Some(mark)),
        None => (text, None),
    };
    let url = |read, labels| Url {
        read,
        labels,
        paths: paths.clone(),
    };
    match url::Url::parse(&text) {
        // "scheme://@/path": a user part without a host is refused by the standard, which the package lets by.
        Ok(read) if !is_special(read.scheme()) && read.host_str().is_none_or(str::is_empty) && has_user_part(&text) => {
            None
        }
        Ok(read) if wrapped_label(&text, &read) => None,
        Ok(read) => Some(url(read, Vec::new())),
        Err(url::ParseError::IdnaError) => {
            let (read, labels) = with_labels_kept(&text)?;
            Some(url(read, labels))
        }
        Err(_) => None,
    }
}

// A host that needed mapping, with a label "xn--" that stands for a name that begins with "xn--" itself: the standard
// refuses it, and the package takes it.
fn wrapped_label(text: &str, read: &url::Url) -> bool {
    let labels = read.host_str().unwrap_or_default().split('.');
    let mut wrapped = labels.filter_map(|label| label.strip_prefix("xn--")).map(punycode);
    if !is_special(read.scheme()) || !wrapped.any(|name| name.is_some_and(|name| name.starts_with("xn--"))) {
        return false;
    }
    let host = authority(text).and_then(|(start, end)| text.get(start..end));
    let host = host.map(|part| part.rsplit_once('@').map_or(part, |(_, host)| host));
    host.and_then(try_decoded).is_some_and(|host| !host.is_ascii())
}

// The name that a label stands for, without its "xn--" (RFC 3492); None for what is no punycode.
fn punycode(label: &str) -> Option<String> {
    let (basic, coded) = label.rsplit_once('-').unwrap_or(("", label));
    let mut name: Vec<char> = basic.chars().collect();
    let (mut number, mut at, mut bias) = (128u32, 0u32, 72u32);
    let mut digits = coded.bytes().peekable();
    while digits.peek().is_some() {
        let (before, mut weight, mut k) = (at, 1u32, 36u32);
        loop {
            let digit = match digits.next()? {
                c @ b'a'..=b'z' => u32::from(c - b'a'),
                c @ b'0'..=b'9' => u32::from(c - b'0') + 26,
                _ => return None,
            };
            at = at.checked_add(digit.checked_mul(weight)?)?;
            let least = k.saturating_sub(bias).clamp(1, 26);
            if digit < least {
                break;
            }
            weight = weight.checked_mul(36 - least)?;
            k += 36;
        }
        let points = u32::try_from(name.len()).ok()?.checked_add(1)?;
        let mut delta = (at - before) / if before == 0 { 700 } else { 2 };
        delta += delta / points;
        let mut steps = 0;
        while delta > 455 {
            delta /= 35;
            steps += 36;
        }
        bias = steps + 36 * delta / (delta + 38);
        number = number.checked_add(at / points)?;
        at %= points;
        name.insert(usize::try_from(at).ok()?, char::from_u32(number)?);
        at += 1;
    }
    Some(name.into_iter().collect())
}

// The schemes that the standard reads in its own way.
fn is_special(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ftp" | "ws" | "wss" | "file")
}

// Where the authority of an address with a scheme lies: after the colon and its slashes, to the next "/", "?" or "#",
// and for a scheme of the web also "\".
fn authority(text: &str) -> Option<(usize, usize)> {
    let colon = text.find(':')?;
    let scheme = text.get(..colon)?.to_ascii_lowercase();
    let special = is_special(&scheme);
    let rest = text.get(colon + 1..)?;
    let slash = |c: char| c == '/' || (special && c == '\\');
    let slashes = rest.len() - rest.trim_start_matches(slash).len();
    // Without "//" a scheme of no web address has a path and no authority.
    if !special && slashes < 2 {
        return None;
    }
    let start = colon + 1 + if special { slashes } else { 2 };
    let ends = |c: char| slash(c) || c == '?' || c == '#';
    let length = text.get(start..)?.find(ends);
    Some((start, length.map_or(text.len(), |length| start + length)))
}

fn has_user_part(text: &str) -> bool {
    authority(text).is_some_and(|(start, end)| text.get(start..end).is_some_and(|part| part.contains('@')))
}

// Two things that the package does to a path and the standard does not. It takes a piece such as "a:" for a drive of
// Windows in every scheme, so that ".." does not leave it; only a file has drives. And it drops the empty pieces at the
// start of the path of a file, which the standard keeps. None when the text holds neither.
fn with_paths_kept(text: &str) -> Option<(String, String)> {
    let colon = text.find(':')?;
    let scheme = text.get(..colon)?.to_ascii_lowercase();
    let file = scheme == "file";
    let slash = |c: char| c == '/' || (is_special(&scheme) && c == '\\');
    let after = text.get(colon + 1..)?;
    let slashes = after.len() - after.trim_start_matches(slash).len();
    let start = if file && slashes >= 3 {
        colon + 3
    } else if file && slashes < 2 {
        colon + 1
    } else if let Some((_, end)) = authority(text) {
        end
    } else {
        colon + 1
    };
    let rest = text.get(start..)?;
    let (path, tail) = rest.split_at(rest.find(['?', '#']).unwrap_or(rest.len()));
    // Only a path of pieces: one that starts with a slash, or of a scheme of the web.
    if !path.starts_with(slash) && !is_special(&scheme) {
        return None;
    }
    let lower = path.to_ascii_lowercase();
    let mark = (0..10).map(|n| format!("x{n}--")).find(|mark| !lower.contains(mark))?;
    let mut out = text.get(..start)?.to_owned();
    // The package knows a file only by its scheme in small letters.
    let mut changed = file && !text.starts_with("file:");
    if changed {
        out.replace_range(..colon, "file");
    }
    let pieces: Vec<&str> = path.split(slash).collect();
    let mut separators = path.matches(slash);
    for (at, piece) in pieces.iter().enumerate() {
        // Of a file only the first piece is a drive; the package takes a later one for one too.
        let first = file && at == usize::from(path.starts_with(slash));
        let drive = !first && piece.len() == 2 && piece.starts_with(|c: char| c.is_ascii_alphabetic());
        match piece.get(1..) {
            // The drive of a file: the standard writes its "|" as ":".
            Some("|") if first && piece.starts_with(|c: char| c.is_ascii_alphabetic()) => {
                out.push_str(piece.get(..1)?);
                out.push(':');
                changed = true;
            }
            Some(":") if drive => {
                out.push_str(piece.get(..1)?);
                out.push_str(&mark);
                out.push(COLON);
                changed = true;
            }
            Some("|") if drive => {
                out.push_str(piece.get(..1)?);
                out.push_str(&mark);
                out.push(BAR);
                changed = true;
            }
            _ if file && piece.is_empty() && at > 0 && at + 1 < pieces.len() => {
                out.push_str(&mark);
                out.push(EMPTY);
                changed = true;
            }
            _ => out.push_str(piece),
        }
        out.push_str(separators.next().unwrap_or_default());
    }
    out.push_str(tail);
    changed.then_some((out, mark))
}

// Node takes a host of ASCII alone as it is, lower-cased, also where a label "xn--" stands for no name; the package
// refuses such a label. So it reads a mark in its place, which the host gives back: also the places of those labels.
fn with_labels_kept(text: &str) -> Option<(url::Url, Vec<usize>)> {
    let (start, end) = authority(text)?;
    let after_user = text.get(start..end)?.rfind('@').map_or(start, |at| start + at + 1);
    // The host is read with its percent escapes undone; the port stays as it is.
    let with_port = text.get(after_user..end)?;
    let after_bracket = with_port.rfind(']').map_or(0, |at| at + 1);
    let port_at = with_port
        .get(after_bracket..)?
        .find(':')
        .map_or(with_port.len(), |at| after_bracket + at);
    let (written, port) = with_port.split_at(port_at);
    let host = try_decoded(written)?;
    // The package would end the host at some of these, and trim or drop others; the standard refuses each in a host,
    // written or made by an escape.
    let forbidden = |c: char| c <= ' ' || c == '\u{7f}' || "#/:<>?@[\\]^|%".contains(c);
    if host.contains(forbidden) {
        return None;
    }
    let lower = host.to_ascii_lowercase();
    if !host.is_ascii() || !lower.contains("xn--") {
        return None;
    }
    let mut labels = Vec::new();
    let marked_host: Vec<String> = lower
        .split('.')
        .enumerate()
        .map(|(place, label)| match label.strip_prefix("xn--") {
            Some(rest) => {
                labels.push(place);
                format!("{LABEL}{rest}")
            }
            None => label.to_owned(),
        })
        .collect();
    let marked = [text.get(..after_user)?, &marked_host.join("."), port, text.get(end..)?].concat();
    let read = url::Url::parse(&marked).ok()?;
    Some((read, labels))
}

impl Url {
    // The host with each label that was marked as it was written.
    fn host(&self) -> String {
        let host = self.read.host_str().unwrap_or_default();
        if self.labels.is_empty() {
            return host.to_owned();
        }
        let labels = host.split('.').enumerate().map(|(place, label)| {
            let marked = label.strip_prefix(LABEL).filter(|_| self.labels.contains(&place));
            marked.map_or_else(|| label.to_owned(), |rest| format!("xn--{rest}"))
        });
        labels.collect::<Vec<_>>().join(".")
    }

    // The path with the pieces that were marked as they were written.
    fn path(&self) -> String {
        let path = self.read.path();
        let Some(mark) = &self.paths else {
            return path.to_owned();
        };
        [(EMPTY, ""), (COLON, ":"), (BAR, "|")]
            .into_iter()
            .fold(path.to_owned(), |path, (kind, piece)| {
                path.replace(&format!("{mark}{kind}"), piece)
            })
    }

    pub fn href(&self) -> String {
        let read = &self.read;
        let before = &read[..url::Position::BeforeHost];
        let port = &read[url::Position::AfterHost..url::Position::BeforePath];
        let after = &read[url::Position::AfterPath..];
        format!("{before}{}{port}{}{after}", self.host(), self.pathname())
    }

    // A path that is no list of segments ("a:x ?q") keeps its last space only as "%20" before a query or a fragment, so
    // that the address reads the same again; the package leaves the space. The length of that space.
    fn open_end(&self) -> Option<usize> {
        let followed = self.read.query().is_some() || self.read.fragment().is_some();
        (self.read.cannot_be_a_base() && followed && self.read.path().ends_with(' ')).then_some(1)
    }

    /// The scheme with its colon.
    pub fn protocol(&self) -> String {
        format!("{}:", self.read.scheme())
    }

    pub fn username(&self) -> String {
        self.read.username().to_owned()
    }

    pub fn password(&self) -> String {
        self.read.password().unwrap_or_default().to_owned()
    }

    /// The host without its port; an IPv6 address in brackets.
    pub fn hostname(&self) -> String {
        self.host()
    }

    /// Empty for none and for the default port of the scheme.
    pub fn port(&self) -> String {
        self.read.port().map(|port| port.to_string()).unwrap_or_default()
    }

    pub fn pathname(&self) -> String {
        let path = self.path();
        match (self.open_end(), path.strip_suffix(' ')) {
            (Some(_), Some(before)) => format!("{before}%20"),
            _ => path,
        }
    }

    /// The query with its "?", empty when there is none or nothing follows the "?".
    pub fn search(&self) -> String {
        self.read
            .query()
            .filter(|query| !query.is_empty())
            .map(|query| format!("?{query}"))
            .unwrap_or_default()
    }

    /// The fragment with its "#", likewise.
    pub fn hash(&self) -> String {
        self.read
            .fragment()
            .filter(|part| !part.is_empty())
            .map(|part| format!("#{part}"))
            .unwrap_or_default()
    }

    pub fn origin(&self) -> String {
        let origin = self.read.origin().ascii_serialization();
        match self.read.host_str().filter(|_| !self.labels.is_empty()) {
            Some(read) => origin.replacen(read, &self.host(), 1),
            None => origin,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What the package alone reads otherwise, each with what `new URL` of Node 26 gives (tests/url_random.rs tries far
    // more).
    #[test]
    fn what_the_package_reads_otherwise_is_read_as_node_reads_it() {
        for (text, href) in [
            ("http://XN--a:8080/x", Some("http://xn--a:8080/x")),
            ("https://u:p@xn--zz-:655%35/", None),
            ("https://@%78n--a/", Some("https://xn--a/")),
            ("amqps://:@/a", None),
            ("amqps:///a", Some("amqps:///a")),
            ("http://web1/a:/../b", Some("http://web1/b")),
            ("data://web1/x|/..", Some("data://web1/")),
            ("file:////a//b", Some("file:////a//b")),
            ("File://web1/..//d", Some("file://web1//d")),
            ("file:///C|/..", Some("file:///C:/")),
            ("a:x y ?q", Some("a:x y%20?q")),
            ("a:x y ", Some("a:x y")),
            ("http://web1/x0--c", Some("http://web1/x0--c")),
            ("http://web1/x0--c/X1--c/a:/..", Some("http://web1/x0--c/X1--c/")),
            // A sign that no host holds, escaped in a host with a label "xn--".
            ("http://xn--a.example%20", None),
            ("http://xn--nxasmq6b.example.%20", None),
            ("http://xn--nxasmq6b.example+%20", None),
            ("http://%41xn--nxasmq6b.example%20", None),
            ("http://xn--a%00", None),
            ("http://%09xn--a", None),
            ("http://xn--a%0A.b", None),
            ("http://xn--a%7F:80/", None),
            ("http://xn--a%5E", None),
            ("http://%7Cxn--a", None),
            ("http://xn--a%3C/", None),
            ("http://xn--a%2B", Some("http://xn--a+/")),
            // Beside a label that needs mapping each "xn--" label is checked: one that decodes to "xn--..." is refused.
            // Node 24 refuses "xn--0x7f" there too; Node 26, which the release is built with, takes it.
            ("http://xn--xn--a--gua.ß/", None),
            ("http://xn--xn--a--gua.de/", Some("http://xn--xn--a--gua.de/")),
            ("http://ａ.XN--xn---ooa/", None),
            ("http://xn--xn---koa.ß/", Some("http://xn--xn---koa.xn--zca/")),
            ("http://xn--0x7f.1ß/", Some("http://xn--0x7f.xn--1-qfa/")),
        ] {
            assert_eq!(parse(text).map(|url| url.href()).as_deref(), href, "{text}");
        }
    }

    // The package undoes escapes and wide letters in a host, so an address can spell a mark there, which is its own and
    // stays: each mark is given back only where it was put.
    #[test]
    fn a_host_that_spells_a_mark_is_the_one_that_was_written() {
        for (text, href, hostname) in [
            (
                "http://x0-%2Dl1.example.com/a:/x",
                "http://x0--l1.example.com/a:/x",
                "x0--l1.example.com",
            ),
            (
                "https://x0-%2Dc.example.com/a:/x",
                "https://x0--c.example.com/a:/x",
                "x0--c.example.com",
            ),
            ("http:/x%30--e//a:/../", "http://x0--e//", "x0--e"),
            (
                "https://ｘ0--c.example.com/a:/x",
                "https://x0--c.example.com/a:/x",
                "x0--c.example.com",
            ),
            (
                "https://x０--b.example.com/a:/x",
                "https://x0--b.example.com/a:/x",
                "x0--b.example.com",
            ),
            ("http://xn--a.x0-%2Dl/x", "http://xn--a.x0--l/x", "xn--a.x0--l"),
            ("file://x0-%2De//a", "file://x0--e//a", "x0--e"),
            ("http://X0%2D-L.xn--a/a:/..", "http://x0--l.xn--a/", "x0--l.xn--a"),
        ] {
            let url = parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(
                (url.href().as_str(), url.hostname().as_str()),
                (href, hostname),
                "{text}"
            );
            if url.protocol() != "file:" {
                let origin = format!("{}//{hostname}", url.protocol());
                assert_eq!(url.origin(), origin, "{text}");
            }
        }
    }

    #[test]
    fn an_address_is_not_printed() {
        let url = parse("https://u:secret@web1/?token=abc").unwrap();
        assert_eq!(format!("{url:?}"), "Url(***)");
    }
}
