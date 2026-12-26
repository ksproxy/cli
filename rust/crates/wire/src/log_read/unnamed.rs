//! Where a text of a log line names a server, and the text without the name: `UNNAMED` of src/log-read.js, whose
//! regexes look ahead and are written out here. A line of the log file can name the first server of a tunnel, the
//! server that plain http goes to, or the host of a certificate, and its text can be cut with … anywhere, so nothing
//! needs what follows the name. Each part that repeats is bounded, for a long line of any file.

use ksp_base::js;

// `{1,300}`, in UTF-16 units.
const MOST_UNITS: usize = 300;

// What a name takes of the text after the words before it. `half`: the limit cut a pair of units, whose second half
// stays in the text of Node.
#[derive(Clone, Copy)]
struct Taken {
    bytes: usize,
    half: bool,
}

// The words before a name, what takes the name after them (None: no match here), and what stands for all of it.
type Unnamed = (&'static str, fn(&str) -> Option<Taken>, &'static str);

// In this order, each on the text that the one before it left.
const UNNAMED: [Unnamed; 5] = [
    (
        "the shared connections to ",
        two_words,
        "the shared connections of two tunnels",
    ),
    ("the shared connection to ", word, "the shared connection of its tunnel"),
    ("the first server ", word, "its first server"),
    ("anyone on the way to ", way, "anyone on the way to the server"),
    ("the host name ", host_name, "the host name of the server"),
];

/// The text without the servers that it names.
pub fn unnamed(text: &str) -> String {
    let mut text = text.to_owned();
    for (words, take, instead) in UNNAMED {
        if text.contains(words) {
            text = replaced(&text, words, take, instead);
        }
    }
    text
}

// `text.replace(regex, instead)` with the flag g. No words here can begin inside themselves, so the search goes on
// after them where the name did not match.
fn replaced(text: &str, words: &str, take: fn(&str) -> Option<Taken>, instead: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(words) {
        out.push_str(before);
        rest = after;
        match take(after) {
            None => out.push_str(words),
            Some(taken) => {
                out.push_str(instead);
                if taken.half {
                    out.push(char::REPLACEMENT_CHARACTER);
                }
                rest = after.get(taken.bytes..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

// The longest run of 1 to 300 units of signs that do not `end` it.
fn run(text: &str, end: impl Fn(char) -> bool) -> Option<Taken> {
    let mut taken = Taken { bytes: 0, half: false };
    let mut left = MOST_UNITS;
    for c in text.chars().take_while(|c| !end(*c)) {
        if left == 0 {
            break;
        }
        taken.bytes += c.len_utf8();
        taken.half = c.len_utf16() > left;
        left = left.saturating_sub(c.len_utf16());
    }
    (taken.bytes > 0).then_some(taken)
}

// `[^\s…]{1,300}`
fn word(text: &str) -> Option<Taken> {
    run(text, |c| js::is_space(c) || c == '…')
}

// `[^\s…]{1,300}(?: and [^\s…]{1,300})?`: what follows the first name never makes it shorter.
fn two_words(text: &str) -> Option<Taken> {
    const AND: &str = " and ";
    let first = word(text)?;
    let after = text.get(first.bytes..).filter(|_| !first.half);
    let second = after.and_then(|after| word(after.strip_prefix(AND)?));
    Some(second.map_or(first, |second| Taken {
        bytes: first.bytes + AND.len() + second.bytes,
        half: second.half,
    }))
}

// Whether the text goes on after `words` with no sign of a word: `words\b`.
fn whole(text: &str, words: &str) -> bool {
    text.strip_prefix(words)
        .is_some_and(|after| !after.starts_with(js::is_word))
}

// `(?!the (?:login )?server\b).{1,300}?(?= can\b|…)`
fn way(text: &str) -> Option<Taken> {
    if whole(text, "the server") || whole(text, "the login server") {
        return None;
    }
    let mut units = 0;
    for (bytes, c) in text.char_indices() {
        let after = text.get(bytes..).unwrap_or_default();
        if units > 0 && (c == '…' || whole(after, " can")) {
            return Some(Taken { bytes, half: false });
        }
        units += c.len_utf16();
        if units > MOST_UNITS || matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
            return None;
        }
    }
    None
}

// `(?!of the server)[^\s;…]{1,300}(?=;|…)`: only the whole run can end before one of these.
fn host_name(text: &str) -> Option<Taken> {
    if text.starts_with("of the server") {
        return None;
    }
    let taken = run(text, |c| js::is_space(c) || matches!(c, ';' | '…'))?;
    let after = text.get(taken.bytes..).filter(|_| !taken.half)?;
    after.starts_with([';', '…']).then_some(taken)
}
