//! `new URL` of Node: the WHATWG URL, read by the package `url`, and each part as its JavaScript property gives it.

use crate::connection_string::try_decoded;

/// An address that was read.
#[derive(Clone)]
pub struct Url {
    read: url::Url,
    // The text was rewritten with marks before the package read it: see `with_paths_kept` and `with_labels_kept`.
    marked: bool,
}

// By hand: an address can hold a password.
impl std::fmt::Debug for Url {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Url(***)")
    }
}

// Each stands for a piece that the package would read otherwise than Node, and every part gives the piece back. All
// begin with `MARK`, and a text that holds `MARK` itself is read as it is.
const MARK: &str = "x0--";
const LABEL: &str = "x0--l"; // "xn--" of a host
const EMPTY: &str = "x0--e"; // an empty piece at the start of the path of a file
const COLON: &str = "x0--c"; // the ":" of a piece such as "a:"
const BAR: &str = "x0--b"; // the "|" of one

/// `new URL(text)`; None where it throws.
pub fn parse(text: &str) -> Option<Url> {
    // What the standard takes away before it reads: controls and spaces at the ends, tabs and line ends everywhere.
    let text: String = text
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let unmarked = !text.to_ascii_lowercase().contains(MARK);
    let (text, marked) = match with_paths_kept(&text).filter(|_| unmarked) {
        Some(rewritten) => (rewritten, true),
        None => (text, false),
    };
    match url::Url::parse(&text) {
        // "scheme://@/path": a user part without a host is refused by the standard, which the package lets by.
        Ok(read) if !is_special(read.scheme()) && read.host_str().is_none_or(str::is_empty) && has_user_part(&text) => {
            None
        }
        Ok(read) => Some(Url { read, marked }),
        Err(url::ParseError::IdnaError) if unmarked => with_labels_kept(&text),
        Err(_) => None,
    }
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
fn with_paths_kept(text: &str) -> Option<String> {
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
                out.push_str(COLON);
                changed = true;
            }
            Some("|") if drive => {
                out.push_str(piece.get(..1)?);
                out.push_str(BAR);
                changed = true;
            }
            _ if file && piece.is_empty() && at > 0 && at + 1 < pieces.len() => {
                out.push_str(EMPTY);
                changed = true;
            }
            _ => out.push_str(piece),
        }
        out.push_str(separators.next().unwrap_or_default());
    }
    out.push_str(tail);
    changed.then_some(out)
}

// Node takes a host of ASCII alone as it is, lower-cased, also where a label "xn--" stands for no name; the package
// refuses such a label. So it reads a mark in its place, which each part gives back.
fn with_labels_kept(text: &str) -> Option<Url> {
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
    let marked = [
        text.get(..after_user)?,
        &lower.replace("xn--", LABEL),
        port,
        text.get(end..)?,
    ]
    .concat();
    let read = url::Url::parse(&marked).ok()?;
    Some(Url { read, marked: true })
}

impl Url {
    fn given_back(&self, part: &str) -> String {
        if !self.marked {
            return part.to_owned();
        }
        let part = part.replace(LABEL, "xn--").replace(EMPTY, "");
        part.replace(COLON, ":").replace(BAR, "|")
    }

    pub fn href(&self) -> String {
        let mut href = self.given_back(self.read.as_str());
        if let Some(at) = self.open_end() {
            // The space stands right before the "?" or "#".
            let end = self
                .read
                .as_str()
                .find(self.read.path())
                .map_or(0, |start| start + self.read.path().len());
            href.replace_range(end - at..end, "%20");
        }
        href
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
        self.given_back(self.read.host_str().unwrap_or_default())
    }

    /// Empty for none and for the default port of the scheme.
    pub fn port(&self) -> String {
        self.read.port().map(|port| port.to_string()).unwrap_or_default()
    }

    pub fn pathname(&self) -> String {
        let path = self.given_back(self.read.path());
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
        self.given_back(&self.read.origin().ascii_serialization())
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
        ] {
            assert_eq!(parse(text).map(|url| url.href()).as_deref(), href, "{text}");
        }
    }

    #[test]
    fn an_address_is_not_printed() {
        let url = parse("https://u:secret@web1/?token=abc").unwrap();
        assert_eq!(format!("{url:?}"), "Url(***)");
    }
}
