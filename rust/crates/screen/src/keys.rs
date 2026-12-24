//! src/start-screen/keys.js: the keys of the screen, read from what the terminal sends in raw mode. Pure: the caller
//! keeps the state between two chunks and owns the timer of a lone esc.

use std::fmt;
use std::hint::black_box;
use std::ops::Deref;

use ksp_base::js;
use ksp_secrets::cleared::Cleared;

/// A text that can be a secret: a paste, or what was typed for a hidden question. Its drop overwrites the whole of its
/// buffer. One that is filled gets its room first (`with_room`), as a buffer that grows leaves the old one behind.
#[derive(Default, PartialEq, Eq)]
pub struct Hidden(String);

impl Hidden {
    pub fn with_room(bytes: usize) -> Hidden {
        Hidden(String::with_capacity(bytes))
    }

    pub fn push(&mut self, sign: char) {
        self.room(sign.len_utf8());
        self.0.push(sign);
    }

    pub fn push_str(&mut self, text: &str) {
        self.room(text.len());
        self.0.push_str(text);
    }

    // Grows into a new buffer, and the old one is overwritten.
    fn room(&mut self, more: usize) {
        let needed = self.0.len() + more;
        if needed > self.0.capacity() {
            let mut grown = String::with_capacity(needed.max(2 * self.0.capacity()));
            grown.push_str(&self.0);
            drop(Hidden(std::mem::replace(&mut self.0, grown)));
        }
    }

    pub fn pop(&mut self) {
        self.0.pop();
    }
}

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl PartialEq<&str> for Hidden {
    fn eq(&self, text: &&str) -> bool {
        self.0 == *text
    }
}

impl Clone for Hidden {
    fn clone(&self) -> Hidden {
        Hidden(self.0.clone())
    }
}

impl Deref for Hidden {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Hidden {
    fn from(text: &str) -> Hidden {
        Hidden(text.to_owned())
    }
}

impl From<String> for Hidden {
    fn from(text: String) -> Hidden {
        Hidden(text)
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        // Also what lies past the end, of a sign that was taken off; no new buffer.
        bytes.resize(bytes.capacity(), 0);
        drop(Cleared::new(bytes));
    }
}

// The signs of a chunk, overwritten when they are dropped.
struct Signs(Vec<char>);

impl Signs {
    fn of(before: &str, text: &str) -> Signs {
        let mut signs = Vec::with_capacity(before.len() + text.len());
        signs.extend(before.chars().chain(text.chars()));
        Signs(signs)
    }
}

impl Drop for Signs {
    fn drop(&mut self) {
        self.0.fill('\0');
        black_box(&mut self.0);
    }
}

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
    Paste(Hidden),
}

/// The keys of one chunk. Where no terminal marks a paste, each sign of it is a key of its own: the drop writes over
/// them. It has its room from the start, as a list that grows leaves the old one behind.
#[derive(Default)]
pub struct Pressed(Vec<Key>);

impl Pressed {
    fn with_room(keys: usize) -> Pressed {
        Pressed(Vec::with_capacity(keys))
    }
}

impl Deref for Pressed {
    type Target = [Key];

    fn deref(&self) -> &[Key] {
        &self.0
    }
}

impl Drop for Pressed {
    fn drop(&mut self) {
        self.0.fill(Key::Enter);
        black_box(&mut self.0);
    }
}

/// What waits between two chunks: the start of a sequence, and a paste that is open.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct State {
    pub pending: Hidden,
    pub paste: bool,
    pub text: Hidden,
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
            &*self.pending, self.paste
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
pub fn read_keys(text: &str, state: &State) -> (Pressed, State) {
    if state.paste && text == CTRL_C {
        return (Pressed(vec![Key::CtrlC]), State::default());
    }
    let chunk = Signs::of(&state.pending, text);
    let signs = &chunk.0;
    // Each turn below takes a sign at least and gives a key at most.
    let mut keys = Pressed::with_room(signs.len() + 1);
    let mut paste = state.paste;
    let room = state.text.len() + text.len();
    let mut pasted = Hidden::with_room(room);
    pasted.push_str(&state.text);
    let mut length = js::len(&pasted);
    let mut pending = Hidden::default();
    let mut at = 0;
    while let Some(&sign) = signs.get(at) {
        if sign != ESC {
            let key = key_of(sign);
            if !paste {
                keys.0.extend(key);
            } else if length < MAX_PASTE && sign >= ' ' && !('\u{7f}'..='\u{9f}').contains(&sign) {
                pasted.push(sign);
                length += sign.len_utf16();
            }
            at += 1;
            continue;
        }
        match sequence_at(signs, at) {
            Sequence::Waits => {
                let rest = signs.get(at..).unwrap_or_default();
                // A start that waits longer than the limit is dropped whole.
                if rest.iter().map(|sign| sign.len_utf16()).sum::<usize>() <= MAX_SEQUENCE {
                    pending = Hidden::with_room(4 * rest.len());
                    rest.iter().for_each(|sign| pending.push(*sign));
                }
                break;
            }
            Sequence::Mark { end, starts } => {
                paste = starts;
                // The end of a paste gives its text as one key; the start of one starts it anew.
                let next = if paste {
                    Hidden::with_room(room)
                } else {
                    Hidden::default()
                };
                let done = std::mem::replace(&mut pasted, next);
                if !paste && !done.is_empty() {
                    keys.0.push(Key::Paste(done));
                }
                length = 0;
                at = end;
            }
            Sequence::Key { end, key } => {
                if !paste {
                    keys.0.extend(key);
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
pub fn flush_keys(state: &State) -> (Pressed, State) {
    let esc = &*state.pending == "\u{1b}" && !state.paste;
    let keys = Pressed(if esc { vec![Key::Esc] } else { Vec::new() });
    (
        keys,
        State {
            pending: Hidden::default(),
            paste: state.paste,
            text: state.text.clone(),
        },
    )
}

#[cfg(test)]
mod tests;
