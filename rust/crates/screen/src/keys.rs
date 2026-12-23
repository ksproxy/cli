//! src/start-screen/keys.js: the keys of the screen, read from what the terminal sends in raw mode. Pure: the caller
//! keeps the state between two chunks and owns the timer of a lone esc.

use std::fmt;

use ksp_base::js;

/// A key of the input. A typed sign can be part of a secret: `Debug` hides it, and the text of a paste.
#[derive(Clone, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Enter,
    Esc,
    Tab,
    Backspace,
    Space,
    CtrlC,
    /// A typed sign, one code point.
    Sign(char),
    /// The text of a bracketed paste, with no control sign.
    Paste(String),
}

/// What waits between two chunks: the start of a sequence, and a paste that is open.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct State {
    pub pending: String,
    pub paste: bool,
    pub text: String,
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Key::Up => "Up",
            Key::Down => "Down",
            Key::Left => "Left",
            Key::Right => "Right",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Delete => "Delete",
            Key::Enter => "Enter",
            Key::Esc => "Esc",
            Key::Tab => "Tab",
            Key::Backspace => "Backspace",
            Key::Space => "Space",
            Key::CtrlC => "CtrlC",
            Key::Sign(_) => "Sign(***)",
            Key::Paste(_) => "Paste(***)",
        };
        f.write_str(name)
    }
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "State {{ pending: {:?}, paste: {}, text: *** }}",
            self.pending, self.paste
        )
    }
}

/// A lone esc and the first sign of an arrow are the same: only this long without a next sign makes it esc.
pub const ESC_WAIT_MS: u64 = 50;

const ESC: char = '\u{1b}';
const CTRL_C: &str = "\u{3}";
// The longest start of a sequence that waits for its end, in UTF-16 units: a longer one is dropped, so that no sequence
// that never ends swallows the input for ever.
const MAX_SEQUENCE: usize = 32;
// The most of a paste that is kept, in UTF-16 units.
const MAX_PASTE: usize = 70000;

enum Sequence {
    /// Its end has not come yet.
    Waits,
    /// Reading goes on at `end`; `key` is None for one that is dropped.
    Key { end: usize, key: Option<Key> },
    /// A mark of a bracketed paste.
    Mark { end: usize, starts: bool },
}

fn dropped(end: usize) -> Sequence {
    Sequence::Key { end, key: None }
}

// The keys of ESC [ without parameters, and of ESC O.
fn letter_key(sign: char) -> Option<Key> {
    Some(match sign {
        'A' => Key::Up,
        'B' => Key::Down,
        'C' => Key::Right,
        'D' => Key::Left,
        'H' => Key::Home,
        'F' => Key::End,
        _ => return None,
    })
}

fn printable_ascii(sign: char) -> bool {
    (' '..='~').contains(&sign)
}

// The escape sequence that starts at signs[at], an ESC.
fn sequence_at(signs: &[char], at: usize) -> Sequence {
    let Some(&next) = signs.get(at + 1) else {
        return Sequence::Waits;
    };
    if next == '[' {
        let mut end = at + 2;
        // Parameter and middle signs: from space to question mark.
        while signs.get(end).is_some_and(|sign| (' '..='?').contains(sign)) {
            end += 1;
        }
        let Some(&last) = signs.get(end) else {
            return Sequence::Waits;
        };
        // A sign outside the sequence breaks it: the sequence is dropped, and that sign is read anew.
        if !('@'..='~').contains(&last) {
            return dropped(end);
        }
        let params: String = signs.get(at + 2..end).unwrap_or_default().iter().collect();
        if last != '~' {
            let key = if params.is_empty() { letter_key(last) } else { None };
            return Sequence::Key { end: end + 1, key };
        }
        let key = match params.as_str() {
            "200" => {
                return Sequence::Mark {
                    end: end + 1,
                    starts: true,
                };
            }
            "201" => {
                return Sequence::Mark {
                    end: end + 1,
                    starts: false,
                };
            }
            "1" | "7" => Some(Key::Home),
            "4" | "8" => Some(Key::End),
            "3" => Some(Key::Delete),
            "5" => Some(Key::PageUp),
            "6" => Some(Key::PageDown),
            _ => None,
        };
        return Sequence::Key { end: end + 1, key };
    }
    if next == 'O' {
        let Some(&last) = signs.get(at + 2) else {
            return Sequence::Waits;
        };
        if !printable_ascii(last) {
            return dropped(at + 2);
        }
        return Sequence::Key {
            end: at + 3,
            key: letter_key(last),
        };
    }
    // Alt and a sign: dropped whole.
    if next != ESC && printable_ascii(next) {
        return dropped(at + 2);
    }
    // Two escs, or a control sign or one past ASCII: esc, and that sign is read anew.
    Sequence::Key {
        end: at + 1,
        key: Some(Key::Esc),
    }
}

// The key of one sign that is not ESC, or None for a control sign that means nothing here.
fn key_of(sign: char) -> Option<Key> {
    Some(match sign {
        '\r' | '\n' => Key::Enter,
        '\t' => Key::Tab,
        '\u{7f}' | '\u{8}' => Key::Backspace,
        '\u{3}' => Key::CtrlC,
        ' ' => Key::Space,
        '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' => return None,
        sign => Key::Sign(sign),
    })
}

/// The keys of one chunk, read after `state`, and the state after it. Inside a bracketed paste nothing is a key, but for
/// a chunk that is one Ctrl-C alone: a terminal sends the bytes of a paste together with its marks, so that Ctrl-C was
/// typed. It ends a paste whose end mark never came.
pub fn read_keys(text: &str, state: &State) -> (Vec<Key>, State) {
    if state.paste && text == CTRL_C {
        return (vec![Key::CtrlC], State::default());
    }
    let signs: Vec<char> = state.pending.chars().chain(text.chars()).collect();
    let mut keys = Vec::new();
    let mut paste = state.paste;
    let mut pasted = state.text.clone();
    let mut length = js::len(&pasted);
    let mut pending = String::new();
    let mut at = 0;
    while let Some(&sign) = signs.get(at) {
        if sign != ESC {
            let key = key_of(sign);
            if !paste {
                keys.extend(key);
            } else if length < MAX_PASTE && sign >= ' ' && !('\u{7f}'..='\u{9f}').contains(&sign) {
                pasted.push(sign);
                length += sign.len_utf16();
            }
            at += 1;
            continue;
        }
        match sequence_at(&signs, at) {
            Sequence::Waits => {
                let rest = signs.get(at..).unwrap_or_default();
                // A start that waits longer than the limit is dropped whole.
                if rest.iter().map(|sign| sign.len_utf16()).sum::<usize>() <= MAX_SEQUENCE {
                    pending = rest.iter().collect();
                }
                break;
            }
            Sequence::Mark { end, starts } => {
                paste = starts;
                // The end of a paste gives its text as one key; the start of one starts it anew.
                if !paste && !pasted.is_empty() {
                    keys.push(Key::Paste(std::mem::take(&mut pasted)));
                }
                pasted.clear();
                length = 0;
                at = end;
            }
            Sequence::Key { end, key } => {
                if !paste {
                    keys.extend(key);
                }
                at = end;
            }
        }
    }
    (
        keys,
        State {
            pending,
            paste,
            text: pasted,
        },
    )
}

/// The end of the wait for a next sign: a lone esc that waits is esc, unless a paste is open; any other start of a
/// sequence is dropped. A paste stays open: only its end mark ends it.
pub fn flush_keys(state: &State) -> (Vec<Key>, State) {
    let esc = state.pending == "\u{1b}" && !state.paste;
    let keys = if esc { vec![Key::Esc] } else { Vec::new() };
    (
        keys,
        State {
            pending: String::new(),
            paste: state.paste,
            text: state.text.clone(),
        },
    )
}

#[cfg(test)]
mod tests;
