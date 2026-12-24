//! The search of a test in its own memory for a secret that has to be gone. The wipe tests of secrets and of screen
//! use it.

// memchr is libc's.
#![allow(unsafe_code)]

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// What is looked for is given with each byte XOR this: the text itself stands nowhere in the program.
pub const MASK: u8 = 0x5a;

/// What a search reads into, made once before anything is searched for: a search that takes memory and gives it back
/// writes over the very blocks that were freed.
pub struct Search {
    maps: String,
    piece: Vec<u8>,
}

impl Search {
    pub fn new() -> Search {
        Search {
            maps: String::with_capacity(1 << 20),
            piece: vec![0; 1 << 16],
        }
    }

    /// How often each of these stands in the memory that this process can write. One is a step and its signs, masked,
    /// that lie that many bytes apart. It builds no copy of them and takes no memory while it looks.
    pub fn count<const N: usize>(&mut self, looked_for: [(usize, &[u8]); N]) -> [usize; N] {
        let Search { maps, piece } = self;
        maps.clear();
        File::open("/proc/self/maps")
            .and_then(|mut file| file.read_to_string(maps))
            .expect("the maps");
        let mut memory = File::open("/proc/self/mem").expect("the memory");
        // What the search itself read is no copy: the buffer is in the memory that is searched.
        let own = piece.as_ptr() as u64..piece.as_ptr() as u64 + piece.len() as u64;
        let longest = looked_for.iter().map(|(step, hidden)| span(*step, hidden)).max();
        let overlap = longest.expect("something to look for");
        let mut found = [0; N];
        for line in maps.lines() {
            let mut words = line.split(' ');
            let (Some(range), Some(modes)) = (words.next(), words.next()) else {
                continue;
            };
            if !modes.starts_with("rw") {
                continue;
            }
            let (from, to) = range.split_once('-').expect("a range");
            let mut at = u64::from_str_radix(from, 16).expect("a number");
            let to = u64::from_str_radix(to, 16).expect("a number");
            while at < to {
                // Pieces overlap, so that what lies across two is found.
                let length = usize::try_from(to - at).unwrap_or(usize::MAX).min(piece.len());
                let Some(piece) = piece.get_mut(..length) else { break };
                if memory.seek(SeekFrom::Start(at)).is_err() || memory.read_exact(piece).is_err() {
                    break;
                }
                // What starts in the overlap is left to the next piece, which has the whole of it: each place once.
                let last = at + (length as u64) >= to;
                let here = if last { length } else { length - overlap };
                for ((step, hidden), found) in looked_for.iter().zip(&mut found) {
                    *found += places(piece, here, *step, hidden)
                        .filter(|from| !own.contains(&(at + *from as u64)))
                        .count();
                }
                if last {
                    break;
                }
                at += here as u64;
            }
        }
        found
    }
}

// The bytes from the first sign to the last.
fn span(step: usize, hidden: &[u8]) -> usize {
    (hidden.len() - 1) * step + 1
}

// Where in the first `here` bytes of the piece the signs begin, each `step` bytes after the one before. Past the four of
// a sign, a key has bytes of its own. The C library looks for the first sign: a debug build looks at each byte slowly.
fn places<'a>(piece: &'a [u8], here: usize, step: usize, hidden: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let length = span(step, hidden);
    let first = i32::from(hidden[0] ^ MASK);
    let end = here.min((piece.len() + 1).saturating_sub(length));
    let mut from = 0;
    std::iter::from_fn(move || {
        let rest = piece.get(from..end).filter(|rest| !rest.is_empty())?;
        // SAFETY: memchr reads at most the bytes of the slice.
        let found = unsafe { libc::memchr(rest.as_ptr().cast(), first, rest.len()) };
        if found.is_null() {
            return None;
        }
        let at = from + (found as usize - rest.as_ptr() as usize);
        from = at + 1;
        Some(at)
    })
    .filter(move |at| {
        let window = &piece[*at..*at + length];
        window
            .iter()
            .step_by(step)
            .zip(hidden)
            .all(|(byte, hidden)| byte ^ MASK == *hidden)
            && window
                .iter()
                .enumerate()
                .all(|(at, byte)| at % step == 0 || at % step >= 4 || *byte == 0)
    })
}
