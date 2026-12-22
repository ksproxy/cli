//! The body of a reply of src/kinds/engines/http.js: decoded as `fetch` decoded it, and read up to a limit that counts
//! the decoded bytes. A reply that stops too early gives its text, as Node gives it.

use crate::js;
use flate2::{Crc, Decompress, FlushDecompress, Status};
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

/// The body as text, at most the limit of bytes of it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Body {
    pub text: String,
    /// It reached the limit.
    pub truncated: bool,
    /// It did not decode, or its stream broke.
    pub failed: bool,
}

#[derive(Default)]
struct Sink {
    bytes: Vec<u8>,
    max: usize,
    over: bool,
}

/// The end of the chain of decoders: it keeps up to the limit and then refuses more, which stops a bomb.
#[derive(Clone)]
struct Kept(Arc<Mutex<Sink>>);

impl Kept {
    fn sink(&self) -> std::sync::MutexGuard<'_, Sink> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One decoder of the chain. It takes all of what it is given and hands what that decodes to to the next one.
trait Stage: Send {
    fn write(&mut self, data: &[u8]) -> io::Result<()>;
}

impl Stage for Kept {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let mut sink = self.sink();
        let room = sink.max - sink.bytes.len();
        if data.len() > room {
            sink.bytes.extend_from_slice(&data[..room]);
            sink.over = true;
            return Err(io::Error::other("the reply is larger than the output limit"));
        }
        sink.bytes.extend_from_slice(data);
        Ok(())
    }
}

fn not_valid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the reply does not decode")
}

/// Inflates `data` into `next`, in pieces, so that a bomb is stopped at the limit. The number of bytes taken when the
/// stream ended inside `data`, else `None`.
fn inflate(z: &mut Decompress, data: &[u8], next: &mut dyn Stage) -> io::Result<Option<usize>> {
    let mut piece = vec![0; 32 * 1024];
    let mut taken = 0;
    loop {
        let (before_in, before_out) = (z.total_in(), z.total_out());
        let status = z
            .decompress(&data[taken..], &mut piece, FlushDecompress::None)
            .map_err(|_| not_valid())?;
        let used = usize::try_from(z.total_in() - before_in).map_err(|_| not_valid())?;
        let made = usize::try_from(z.total_out() - before_out).map_err(|_| not_valid())?;
        taken += used;
        next.write(&piece[..made])?;
        if status == Status::StreamEnd {
            return Ok(Some(taken));
        }
        if (taken == data.len() && made < piece.len()) || (used == 0 && made == 0) {
            return Ok(None);
        }
    }
}

/// The deflate of `fetch`: a zlib stream when its first byte says so, else raw deflate. Bytes after its end are left.
struct Inflate {
    z: Option<Decompress>,
    ended: bool,
    next: Box<dyn Stage>,
}

impl Stage for Inflate {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let Some(&first) = data.first() else {
            return Ok(());
        };
        if self.ended {
            return Ok(());
        }
        let z = self.z.get_or_insert_with(|| Decompress::new(first & 15 == 8));
        self.ended = inflate(z, data, self.next.as_mut())?.is_some();
        Ok(())
    }
}

/// How many bytes the header of a gzip member takes, or `None` while it is not all there.
fn header_length(bytes: &[u8]) -> io::Result<Option<usize>> {
    let magic = [0x1f, 0x8b, 8];
    if bytes.iter().zip(magic).any(|(&a, b)| a != b) {
        return Err(not_valid());
    }
    let Some(&flags) = bytes.get(3) else {
        return Ok(None);
    };
    if flags & 0xe0 != 0 {
        return Err(not_valid());
    }
    let mut at = 10;
    if flags & 4 != 0 {
        let Some(&[low, high]) = bytes.get(at..at + 2) else {
            return Ok(None);
        };
        at += 2 + usize::from(u16::from_le_bytes([low, high]));
    }
    // A name and then a comment, each ended by a zero byte.
    for flag in [8, 16] {
        if flags & flag != 0 {
            match bytes.get(at..).and_then(|rest| rest.iter().position(|&b| b == 0)) {
                Some(end) => at += end + 1,
                None => return Ok(None),
            }
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    Ok((bytes.len() >= at).then_some(at))
}

enum Gzip {
    Header(Vec<u8>),
    Body(Decompress, Crc),
    /// The check sum and the length that the trailer must hold.
    Trailer(Vec<u8>, u32, u32),
    /// A member ended: another may follow. As Node does, zero bytes and all after them are left.
    After(Vec<u8>),
    Left,
}

struct Gunzip {
    state: Gzip,
    next: Box<dyn Stage>,
}

impl Stage for Gunzip {
    fn write(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            match &mut self.state {
                Gzip::Header(held) => {
                    let before = held.len();
                    held.extend_from_slice(data);
                    let Some(length) = header_length(held)? else {
                        return Ok(());
                    };
                    data = &data[length - before..];
                    self.state = Gzip::Body(Decompress::new(false), Crc::new());
                }
                Gzip::Body(z, crc) => {
                    let mut checked = Checked {
                        crc,
                        next: self.next.as_mut(),
                    };
                    let Some(taken) = inflate(z, data, &mut checked)? else {
                        return Ok(());
                    };
                    data = &data[taken..];
                    self.state = Gzip::Trailer(Vec::new(), crc.sum(), crc.amount());
                }
                Gzip::Trailer(held, sum, amount) => {
                    let take = (8 - held.len()).min(data.len());
                    held.extend_from_slice(&data[..take]);
                    data = &data[take..];
                    if held.len() == 8 {
                        let want = [sum.to_le_bytes(), amount.to_le_bytes()].concat();
                        if *held != want {
                            return Err(not_valid());
                        }
                        self.state = Gzip::After(Vec::new());
                    }
                }
                Gzip::After(held) => {
                    held.push(data[0]);
                    data = &data[1..];
                    if held[0] == 0 {
                        self.state = Gzip::Left;
                    } else if let [first, second] = held[..] {
                        if [first, second] != [0x1f, 0x8b] {
                            return Err(not_valid());
                        }
                        self.state = Gzip::Header(std::mem::take(held));
                    }
                }
                Gzip::Left => return Ok(()),
            }
        }
        Ok(())
    }
}

/// Counts the check sum of what a member gives.
struct Checked<'a> {
    crc: &'a mut Crc,
    next: &'a mut dyn Stage,
}

impl Stage for Checked<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.crc.update(data);
        self.next.write(data)
    }
}

/// A coding that is not built yet: br and zstd wait for their packages.
struct NotBuilt;

impl Stage for NotBuilt {
    fn write(&mut self, _data: &[u8]) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "not built in yet"))
    }
}

const KNOWN: [&str; 5] = ["gzip", "x-gzip", "deflate", "br", "zstd"];

pub struct BodyReader {
    first: Box<dyn Stage>,
    kept: Kept,
    failed: bool,
}

impl BodyReader {
    /// `codings` are those of Content-Encoding in lower case, in the order they were applied. When one is not known, the
    /// body is given as it came.
    pub fn new(codings: &[&str], max_bytes: usize) -> Self {
        let kept = Kept(Arc::new(Mutex::new(Sink {
            max: max_bytes,
            ..Sink::default()
        })));
        let names: Vec<&str> = codings.iter().map(|c| js::trim(c)).collect();
        let mut first: Box<dyn Stage> = Box::new(kept.clone());
        if names.iter().all(|name| KNOWN.contains(name)) {
            // The last coding is decoded first, so the chain is built from the first coding outwards.
            for name in names {
                first = match name {
                    "gzip" | "x-gzip" => Box::new(Gunzip {
                        state: Gzip::Header(Vec::new()),
                        next: first,
                    }),
                    "deflate" => Box::new(Inflate {
                        z: None,
                        ended: false,
                        next: first,
                    }),
                    _ => Box::new(NotBuilt),
                };
            }
        }
        BodyReader {
            first,
            kept,
            failed: false,
        }
    }

    /// Decodes one piece as it came. False when nothing more is to be read: the limit is reached or it does not decode.
    pub fn push(&mut self, chunk: &[u8]) -> bool {
        let before = self.kept.sink().bytes.len();
        let done = self.first.write(chunk);
        let mut sink = self.kept.sink();
        if sink.over {
            return false;
        }
        if done.is_err() {
            // What the broken piece itself gave is not given, as Node's stream stops at the error.
            sink.bytes.truncate(before);
            self.failed = true;
            return false;
        }
        true
    }

    /// The stream of the reply broke: what was read stays.
    pub fn broke(&mut self) {
        self.failed = true;
    }

    /// The text of what was read. The decoders are not asked for the end of their input, so a reply that stops too early
    /// is no error.
    pub fn finish(self) -> Body {
        let sink = self.kept.sink();
        Body {
            text: String::from_utf8_lossy(&sink.bytes).into_owned(),
            truncated: sink.over,
            failed: self.failed,
        }
    }
}

#[cfg(test)]
mod tests;
