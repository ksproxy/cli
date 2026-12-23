//! src/kinds/ssh/connection-words.js: the text of a line that ssh wrote about a connection, without the connection: the
//! host, the user and the port of the target, of every jump or proxy it uses and of every forward it makes, and any
//! address (ssh prints the addresses it resolved). For the lines of ssh that the screen of `start --interactive` shows.

use ksp_base::js;
use std::collections::HashMap;

pub const HOST_WORD: &str = "[host]";
pub const USER_WORD: &str = "[user]";
pub const PORT_WORD: &str = "[port]";
pub const ADDRESS_WORD: &str = "[address]";

/// Settings of -o (and of the ssh config) whose value names a connection, in lower case.
const SETTINGS: [&str; 8] = [
    "hostname",
    "user",
    "port",
    "proxyjump",
    "proxycommand",
    "localforward",
    "remoteforward",
    "dynamicforward",
];
/// Flags of ssh whose next word names a connection: the port, the user, the jumps and the forwards.
const FLAGS: [&str; 7] = ["-p", "-l", "-J", "-L", "-R", "-D", "-W"];
/// Words of a proxy command that are programs, not names.
const PROGRAMS: [&str; 7] = ["ssh", "nc", "ncat", "exec", "sh", "bash", "netcat"];

/// What a name of a connection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Name {
    Host,
    User,
    Port,
}

fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| js::is_space(c) || ",:@=/[]".contains(c))
        .filter(|piece| !piece.is_empty())
}

/// The words of one value that name a connection: user@host:port, a list of hops, a forward.
fn words_of(value: &str, kind: Name, found: &mut Vec<(String, Name)>) {
    for hop in value.split(',') {
        let (users, rest) = hop.rsplit_once('@').unwrap_or(("", hop));
        found.extend(pieces(users).map(|user| (user.to_owned(), Name::User)));
        for piece in pieces(rest) {
            if piece.starts_with(['-', '%']) || PROGRAMS.contains(&piece) {
                continue;
            }
            let port = piece.chars().all(js::is_digit);
            found.push((piece.to_owned(), if port { Name::Port } else { kind }));
        }
    }
}

/// The key and the value of a setting, `Key=Value` or `Key Value`:
/// `/^\s*([A-Za-z]+)\s*[= ]\s*(.*)$/`.
fn setting_of(setting: &str) -> Option<(&str, &str)> {
    let setting = js::trim_start(setting);
    let end = setting
        .find(|c: char| !c.is_ascii_alphabetic())
        .filter(|end| *end > 0)?;
    let (key, rest) = setting.split_at(end);
    let value = js::trim_start(rest);
    let space = rest.get(..rest.len() - value.len()).unwrap_or_default();
    // A "=" separates; without it a space does, among whatever white space there is.
    let value = match value.strip_prefix('=') {
        Some(value) => js::trim_start(value),
        None if space.contains(' ') => value,
        None => return None,
    };
    let one_line = !value.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    one_line.then_some((key, value))
}

/// The names in the words that give the connection: `host` (a word of the target, possibly user@host), `extra` (the
/// arguments of ssh that the kind adds) and `options` (the -o settings of the target).
pub fn connection_names(host: &str, extra: &[String], options: &[String]) -> Vec<(String, Name)> {
    let mut found = Vec::new();
    words_of(host, Name::Host, &mut found);
    for (flag, value) in extra.iter().zip(extra.iter().skip(1)) {
        if FLAGS.contains(&flag.as_str()) {
            words_of(value, if flag == "-l" { Name::User } else { Name::Host }, &mut found);
        }
    }
    for (key, value) in options.iter().filter_map(|setting| setting_of(setting)) {
        let key = key.to_ascii_lowercase();
        if SETTINGS.contains(&key.as_str()) {
            words_of(value, if key == "user" { Name::User } else { Name::Host }, &mut found);
        }
    }
    found
}

type Units = Vec<u16>;

fn units(text: &str) -> Units {
    text.encode_utf16().collect()
}

/// Takes the connection out of a line: each name as plain text, in any case, the longest first, as a fixed word (a port
/// only as a whole number), then every IPv4 and IPv6 address.
pub struct ConnectionMask {
    words: Vec<(Units, &'static str)>,
    ports: Vec<Units>,
}

impl ConnectionMask {
    pub fn new(host: &str, extra: &[String], options: &[String]) -> Self {
        let mut words: Vec<(Units, &'static str)> = Vec::new();
        let mut places: HashMap<Units, usize> = HashMap::new();
        let mut ports: Vec<Units> = Vec::new();
        for (text, name) in connection_names(host, extra, options) {
            let shown = match name {
                Name::Host => HOST_WORD,
                Name::User => USER_WORD,
                Name::Port => {
                    let port = units(&text);
                    if !ports.contains(&port) {
                        ports.push(port);
                    }
                    continue;
                }
            };
            let word = units(&js::lower(&text));
            // A word that stands twice keeps its first place and gets the last meaning.
            let place = *places.entry(word.clone()).or_insert(words.len());
            match words.get_mut(place) {
                Some(known) => known.1 = shown,
                None => words.push((word, shown)),
            }
        }
        words.sort_by_key(|(word, _)| std::cmp::Reverse(word.len()));
        ConnectionMask { words, ports }
    }

    pub fn apply(&self, line: &str) -> String {
        // In UTF-16 units, and with the places of the lower-case line, as the JavaScript cuts it.
        let mut text = units(line);
        for (word, shown) in &self.words {
            text = without_word(&text, word, shown);
        }
        for port in &self.ports {
            let outside = |unit: Option<u16>| !unit.is_some_and(|u| is_word(u) || u == DOT);
            text = replaced(&text, PORT_WORD, |text, at| {
                let end = at + port.len();
                let found = text.get(at..end) == Some(port.as_slice());
                (found && outside(before(text, at)) && outside(text.get(end).copied())).then_some(end)
            });
        }
        text = replaced(&text, ADDRESS_WORD, ipv6_end);
        text = replaced(&text, ADDRESS_WORD, ipv4_end);
        String::from_utf16_lossy(&text)
    }
}

const DOT: u16 = b'.' as u16;
const COLON: u16 = b':' as u16;

fn ascii(unit: u16) -> Option<char> {
    u8::try_from(unit).ok().filter(u8::is_ascii).map(char::from)
}

fn is_word(unit: u16) -> bool {
    ascii(unit).is_some_and(js::is_word)
}

fn before(text: &[u16], at: usize) -> Option<u16> {
    at.checked_sub(1).and_then(|at| text.get(at)).copied()
}

fn without_word(text: &[u16], word: &[u16], shown: &str) -> Units {
    let low = units(&js::lower(&String::from_utf16_lossy(text)));
    let mut out = Units::new();
    let mut from = 0;
    while let Some(at) = low
        .get(from..)
        .and_then(|rest| rest.windows(word.len()).position(|window| window == word))
        .map(|at| at + from)
    {
        // The lower-case line can be longer than the line.
        out.extend_from_slice(text.get(from..at.min(text.len())).unwrap_or_default());
        out.extend(shown.encode_utf16());
        from = at + word.len();
    }
    out.extend_from_slice(text.get(from..).unwrap_or_default());
    out
}

/// The text with `word` in place of each match, from left to right; `end_of(text, at)` is the end of a match at `at`.
fn replaced(text: &[u16], word: &str, end_of: impl Fn(&[u16], usize) -> Option<usize>) -> Units {
    let mut out = Units::new();
    let mut at = 0;
    while let Some(unit) = text.get(at) {
        match end_of(text, at) {
            Some(end) => {
                out.extend(word.encode_utf16());
                at = end;
            }
            None => {
                out.push(*unit);
                at += 1;
            }
        }
    }
    out
}

/// How many units from `at` on fit, at most `most`.
fn run(text: &[u16], at: usize, most: usize, fits: impl Fn(char) -> bool) -> usize {
    let rest = text.get(at..).unwrap_or_default();
    rest.iter()
        .take(most)
        .take_while(|unit| ascii(**unit).is_some_and(&fits))
        .count()
}

/// `/(?<![\w:])(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}(?![\w:])/gi`: the pieces have one reading, so nothing is tried twice.
fn ipv6_end(text: &[u16], start: usize) -> Option<usize> {
    let outside = |unit: Option<u16>| !unit.is_some_and(|u| is_word(u) || u == COLON);
    if !outside(before(text, start)) {
        return None;
    }
    let hex = |at| at + run(text, at, 4, |c| c.is_ascii_hexdigit());
    let mut at = start;
    let mut groups = 0;
    while groups < 7 && text.get(hex(at)) == Some(&COLON) {
        at = hex(at) + 1;
        groups += 1;
    }
    let end = hex(at);
    (groups >= 2 && outside(text.get(end).copied())).then_some(end)
}

/// `/\b\d{1,3}(?:\.\d{1,3}){3}\b/g`.
fn ipv4_end(text: &[u16], start: usize) -> Option<usize> {
    let outside = |unit: Option<u16>| !unit.is_some_and(is_word);
    if !outside(before(text, start)) {
        return None;
    }
    let mut at = start;
    for part in 0..4 {
        if part > 0 {
            at = (text.get(at) == Some(&DOT)).then_some(at + 1)?;
        }
        let digits = run(text, at, 3, js::is_digit);
        at = (digits > 0).then_some(at + digits)?;
    }
    outside(text.get(at).copied()).then_some(at)
}
