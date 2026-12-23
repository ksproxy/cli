//! The body of a reply of src/kinds/engines/http.js: decoded as `fetch` decoded it, and read up to a limit that counts
//! the decoded bytes. A reply that stops too early gives its text, as Node gives it.

mod packed;

use crate::js;
use flate2::{Crc, Decompress, FlushDecompress, Status};
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

/// The body as text, at most the limit of bytes of it.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Body {
    pub text: String,
    /// It reached the limit.
    pub truncated: bool,
    /// It did not decode, or its stream broke.
    pub failed: bool,
}

/// The text may hold a secret, so no message of a failed assert shows it.
impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Body")
            .field("text", &format_args!("*** {} bytes", self.text.len()))
            .field("truncated", &self.truncated)
            .field("failed", &self.failed)
            .finish()
    }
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

/// The work that is left for one reply: the bytes that all stages together may still make, and the question whether the
/// call was ended.
struct Meter<'a> {
    left: &'a mut u64,
    halt: &'a dyn Fn() -> bool,
}

impl Meter<'_> {
    fn spend(&mut self, made: usize) -> io::Result<()> {
        *self.left = self.left.checked_sub(made as u64).ok_or_else(not_valid)?;
        if (self.halt)() {
            return Err(io::Error::other("the call was ended"));
        }
        Ok(())
    }
}

/// One decoder of the chain. It takes all of what it is given and hands what that decodes to to the next one.
trait Stage: Send {
    fn write(&mut self, data: &[u8], meter: &mut Meter<'_>) -> io::Result<()>;

    /// The reply is over: what was not looked at yet is looked at, here and in the stages behind this one.
    fn end(&mut self, _meter: &mut Meter<'_>) -> io::Result<()> {
        Ok(())
    }
}

impl Stage for Kept {
    fn write(&mut self, data: &[u8], _meter: &mut Meter<'_>) -> io::Result<()> {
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

/// The most input one step of a decoder takes, so that the work and the call are looked at between the steps.
const STEP: usize = 16 * 1024;

/// After this much output every distance of a deflate stream points into it.
const WINDOW: usize = 32 * 1024;

/// The most input that is kept to look at the start of a stream.
const START_KEPT: usize = 64 * 1024;

/// Looks at the start of a stream for a distance that points before its first byte. The inflate that gives the output
/// reads such a distance as zero bytes and goes on, where Node says that the reply is damaged. It does check the
/// distances when it is asked for the whole output at once, so the start is inflated a second time like that, until
/// there is so much output that no distance can point before it.
struct Start {
    held: Vec<u8>,
    /// How much must be held before it is looked at again.
    next: usize,
    done: bool,
    /// The second inflate and its output, kept for the streams that follow: a gzip reply can have very many.
    z: Option<Decompress>,
    out: Vec<u8>,
}

impl Start {
    fn new() -> Self {
        Start {
            held: Vec::new(),
            next: 0,
            done: false,
            z: None,
            out: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.held.clear();
        (self.next, self.done) = (0, false);
    }

    /// `data` is what the stream took just now. With `last` there is no later look: the stream or the reply is over.
    fn look(&mut self, data: &[u8], zlib: bool, last: bool) -> io::Result<()> {
        if self.done {
            return Ok(());
        }
        let room = START_KEPT - self.held.len();
        self.held.extend_from_slice(&data[..data.len().min(room)]);
        let full = self.held.len() == START_KEPT;
        if self.held.len() < self.next && !full && !last {
            return Ok(());
        }
        // Every time while it is small, then each time it grew by a quarter.
        self.next = if self.held.len() < 1024 {
            0
        } else {
            self.held.len() + self.held.len() / 4
        };
        let z = self.z.get_or_insert_with(|| Decompress::new(zlib));
        z.reset(zlib);
        self.out.resize(2 * WINDOW, 0);
        let status = z
            .decompress(&self.held, &mut self.out, FlushDecompress::Finish)
            .map_err(|_| not_valid())?;
        self.done = full || last || status == Status::StreamEnd || z.total_out() >= WINDOW as u64;
        Ok(())
    }
}

/// A deflate stream, with or without the zlib header.
struct Stream {
    z: Decompress,
    zlib: bool,
    start: Start,
    piece: Vec<u8>,
}

impl Stream {
    fn new(zlib: bool) -> Self {
        Stream {
            z: Decompress::new(zlib),
            zlib,
            start: Start::new(),
            piece: Vec::new(),
        }
    }

    /// Ready for another stream, with the same memory.
    fn reset(&mut self) {
        self.z.reset(self.zlib);
        self.start.reset();
    }

    /// The reply ends inside this stream.
    fn end(&mut self) -> io::Result<()> {
        // A stream that gave nothing has no distance to be wrong.
        if self.z.total_out() == 0 {
            return Ok(());
        }
        self.start.look(&[], self.zlib, true)
    }

    /// Inflates `data` into `next`, in pieces, so that a bomb is stopped at the limit. The number of bytes taken when
    /// the stream ended inside `data`, else `None`.
    fn inflate(&mut self, data: &[u8], next: &mut dyn Stage, meter: &mut Meter<'_>) -> io::Result<Option<usize>> {
        self.piece.resize(WINDOW, 0);
        let mut taken = 0;
        loop {
            let input = &data[taken..data.len().min(taken + STEP)];
            let (before_in, before_out) = (self.z.total_in(), self.z.total_out());
            let status = self
                .z
                .decompress(input, &mut self.piece, FlushDecompress::None)
                .map_err(|_| not_valid())?;
            let used = usize::try_from(self.z.total_in() - before_in).map_err(|_| not_valid())?;
            let made = usize::try_from(self.z.total_out() - before_out).map_err(|_| not_valid())?;
            taken += used;
            let ended = status == Status::StreamEnd;
            // Before what was made goes on: a damaged start fails the piece that shows it.
            if self.z.total_out() > 0 {
                self.start.look(&input[..used], self.zlib, ended)?;
            } else if !ended {
                // Nothing made yet: kept, to be looked at with what follows.
                self.start
                    .held
                    .extend_from_slice(&input[..used.min(START_KEPT - self.start.held.len())]);
            }
            meter.spend(made)?;
            next.write(&self.piece[..made], meter)?;
            if ended {
                return Ok(Some(taken));
            }
            if (taken == data.len() && made < self.piece.len()) || (used == 0 && made == 0) {
                return Ok(None);
            }
        }
    }
}

/// The deflate of `fetch`: a zlib stream when its first byte says so, else raw deflate. Bytes after its end are left.
struct Inflate {
    stream: Option<Stream>,
    ended: bool,
    next: Box<dyn Stage>,
}

impl Stage for Inflate {
    fn write(&mut self, data: &[u8], meter: &mut Meter<'_>) -> io::Result<()> {
        let Some(&first) = data.first() else {
            return Ok(());
        };
        if self.ended {
            return Ok(());
        }
        let stream = self.stream.get_or_insert_with(|| Stream::new(first & 15 == 8));
        self.ended = stream.inflate(data, self.next.as_mut(), meter)?.is_some();
        Ok(())
    }

    fn end(&mut self, meter: &mut Meter<'_>) -> io::Result<()> {
        if let Some(stream) = self.stream.as_mut().filter(|_| !self.ended) {
            stream.end()?;
        }
        self.next.end(meter)
    }
}

/// Where the reading of a gzip header stands. It is read byte by byte, so that the name and the comment in it, which
/// have no limit, are dropped as they come.
enum Field {
    /// The first ten bytes.
    Fixed,
    ExtraLength(Option<u8>),
    Extra(u16),
    Name,
    Comment,
    /// The check sum of the header so far, and what has come of the two bytes that hold it.
    Check(u16, Option<u8>),
}

struct Header {
    field: Field,
    /// How many of the ten fixed bytes were read.
    read: u8,
    flags: u8,
    sum: Crc,
}

impl Header {
    fn new() -> Self {
        Header {
            field: Field::Fixed,
            read: 0,
            flags: 0,
            sum: Crc::new(),
        }
    }

    /// The field that comes after those with the flags below `done`, or `None` when the header is at its end.
    fn after(&self, done: u8) -> Option<Field> {
        let has = |flag: u8| flag > done && self.flags & flag != 0;
        if has(4) {
            Some(Field::ExtraLength(None))
        } else if has(8) {
            Some(Field::Name)
        } else if has(16) {
            Some(Field::Comment)
        } else if self.flags & 2 != 0 {
            let low = self.sum.sum().to_le_bytes();
            Some(Field::Check(u16::from_le_bytes([low[0], low[1]]), None))
        } else {
            None
        }
    }

    /// Takes all of the name or the comment that is in `data` at once, but for the zero that ends it. How many bytes.
    fn skip(&mut self, data: &[u8]) -> usize {
        if !matches!(self.field, Field::Name | Field::Comment) {
            return 0;
        }
        let text = data.iter().position(|&b| b == 0).unwrap_or(data.len());
        self.sum.update(&data[..text]);
        text
    }

    /// Reads one byte. True when it was the last of the header.
    fn byte(&mut self, byte: u8) -> io::Result<bool> {
        if !matches!(self.field, Field::Check(..)) {
            self.sum.update(&[byte]);
        }
        let next = match &mut self.field {
            Field::Fixed => {
                let wrong = match self.read {
                    0 => byte != 0x1f,
                    1 => byte != 0x8b,
                    2 => byte != 8,
                    3 => byte & 0xe0 != 0,
                    _ => false,
                };
                if wrong {
                    return Err(not_valid());
                }
                if self.read == 3 {
                    self.flags = byte;
                }
                self.read += 1;
                if self.read < 10 {
                    return Ok(false);
                }
                self.after(0)
            }
            Field::ExtraLength(low) => match *low {
                None => {
                    *low = Some(byte);
                    return Ok(false);
                }
                Some(low) => match u16::from_le_bytes([low, byte]) {
                    0 => self.after(4),
                    length => Some(Field::Extra(length)),
                },
            },
            Field::Extra(left) => {
                *left -= 1;
                if *left > 0 {
                    return Ok(false);
                }
                self.after(4)
            }
            Field::Name if byte != 0 => return Ok(false),
            Field::Name => self.after(8),
            Field::Comment if byte != 0 => return Ok(false),
            Field::Comment => self.after(16),
            Field::Check(want, low) => match *low {
                None => {
                    *low = Some(byte);
                    return Ok(false);
                }
                Some(low) if u16::from_le_bytes([low, byte]) == *want => None,
                Some(_) => return Err(not_valid()),
            },
        };
        match next {
            Some(field) => {
                self.field = field;
                Ok(false)
            }
            None => Ok(true),
        }
    }
}

enum Gzip {
    Header(Header),
    Body(Crc),
    /// The check sum and the length that the trailer must hold.
    Trailer(Vec<u8>, u32, u32),
    /// A member ended: another may follow. As Node does, zero bytes and all after them are left.
    After(Vec<u8>),
    Left,
}

/// What one member costs, beside what it gives: an empty one is work too.
const MEMBER_COST: usize = 256;

struct Gunzip {
    state: Gzip,
    /// One for all members.
    stream: Box<Stream>,
    next: Box<dyn Stage>,
}

impl Stage for Gunzip {
    fn write(&mut self, mut data: &[u8], meter: &mut Meter<'_>) -> io::Result<()> {
        while !data.is_empty() {
            match &mut self.state {
                Gzip::Header(header) => {
                    data = &data[header.skip(data)..];
                    let Some((&byte, rest)) = data.split_first() else {
                        return Ok(());
                    };
                    data = rest;
                    if header.byte(byte)? {
                        meter.spend(MEMBER_COST)?;
                        self.stream.reset();
                        self.state = Gzip::Body(Crc::new());
                    }
                }
                Gzip::Body(crc) => {
                    let mut checked = Checked {
                        crc,
                        next: self.next.as_mut(),
                    };
                    let Some(taken) = self.stream.inflate(data, &mut checked, meter)? else {
                        return Ok(());
                    };
                    data = &data[taken..];
                    self.state = Gzip::Trailer(Vec::new(), crc.sum(), crc.amount());
                }
                Gzip::Trailer(held, sum, amount) => {
                    let take = (8 - held.len()).min(data.len());
                    held.extend_from_slice(&data[..take]);
                    data = &data[take..];
                    // The check sum is compared as soon as it is there, as Node does, then the length.
                    if held.len() >= 4 && held[..4] != sum.to_le_bytes() {
                        return Err(not_valid());
                    }
                    if held.len() == 8 {
                        if held[4..] != amount.to_le_bytes() {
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
                        let mut header = Header::new();
                        header.byte(first)?;
                        header.byte(second)?;
                        self.state = Gzip::Header(header);
                    }
                }
                Gzip::Left => return Ok(()),
            }
        }
        Ok(())
    }

    fn end(&mut self, meter: &mut Meter<'_>) -> io::Result<()> {
        if matches!(self.state, Gzip::Body(_)) {
            self.stream.end()?;
        }
        self.next.end(meter)
    }
}

/// Counts the check sum of what a member gives.
struct Checked<'a> {
    crc: &'a mut Crc,
    next: &'a mut dyn Stage,
}

impl Stage for Checked<'_> {
    fn write(&mut self, data: &[u8], meter: &mut Meter<'_>) -> io::Result<()> {
        self.crc.update(data);
        self.next.write(data, meter)
    }
}

const KNOWN: [&str; 5] = ["gzip", "x-gzip", "deflate", "br", "zstd"];

/// The most that one call of `piece` may give and make: the largest window of a zstd frame that is taken.
const PIECE_MOST: usize = 1 << 27;
const PIECE_WORK: u64 = 4 * PIECE_MOST as u64;

pub struct BodyReader {
    first: Box<dyn Stage>,
    kept: Kept,
    failed: bool,
    /// The bytes that the stages may still make.
    work: u64,
}

impl BodyReader {
    /// `codings` are those of Content-Encoding in lower case, in the order they were applied. When one is not known, the
    /// body is given as it came.
    pub fn new(codings: &[&str], max_bytes: usize) -> Self {
        Self::reading(codings, max_bytes, Some(max_bytes))
    }

    /// For `piece`: a body with no limit of its own.
    pub(crate) fn streaming(codings: &[&str]) -> Self {
        Self::reading(codings, PIECE_MOST, None)
    }

    /// `text_limit`: where the text of the reply is cut, for a decoder that holds some back.
    fn reading(codings: &[&str], max_bytes: usize, text_limit: Option<usize>) -> Self {
        let kept = Kept(Arc::new(Mutex::new(Sink {
            max: max_bytes,
            ..Sink::default()
        })));
        let names: Vec<&str> = codings.iter().map(|c| js::trim(c)).collect();
        let mut first: Box<dyn Stage> = Box::new(kept.clone());
        if names.iter().all(|name| KNOWN.contains(name)) {
            // The last coding is decoded first, so the chain is built from the first coding outwards.
            for (at, name) in names.into_iter().enumerate() {
                // The first coding is decoded last: what it gives is the text, which the limit counts.
                let limit = text_limit.filter(|_| at == 0);
                first = match name {
                    "gzip" | "x-gzip" => Box::new(Gunzip {
                        state: Gzip::Header(Header::new()),
                        stream: Box::new(Stream::new(false)),
                        next: first,
                    }),
                    "deflate" => Box::new(Inflate {
                        stream: None,
                        ended: false,
                        next: first,
                    }),
                    "br" => Box::new(packed::Brotli::new(first)),
                    _ => Box::new(packed::Zstd::new(first, limit)),
                };
            }
        }
        BodyReader {
            first,
            kept,
            failed: false,
            work: (max_bytes as u64).saturating_mul(64).saturating_add(1 << 20),
        }
    }

    /// Decodes one piece as it came. False when nothing more is to be read: the limit is reached, it does not decode, the
    /// work of the reply is used up, or `halt` says that the call was ended (its time is over, or it was stopped). `halt`
    /// is asked between small steps.
    pub fn push(&mut self, chunk: &[u8], halt: &dyn Fn() -> bool) -> bool {
        let before = self.kept.sink().bytes.len();
        let mut meter = Meter {
            left: &mut self.work,
            halt,
        };
        let done = self.first.write(chunk, &mut meter);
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

    /// For a body that is read piece by piece and may have no end (a stream of events): decodes `data`, a part of one
    /// piece, and gives what it decoded to. Each call has a limit of its own, not the reply; `None` when it does not
    /// decode or unpacks past that.
    pub(crate) fn piece(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        self.work = PIECE_WORK;
        let done = self.first.write(
            data,
            &mut Meter {
                left: &mut self.work,
                halt: &|| false,
            },
        );
        let mut sink = self.kept.sink();
        (done.is_ok() && !sink.over).then(|| std::mem::take(&mut sink.bytes))
    }

    /// The last of such a body: what a decoder still held, which is at most the window of a zstd frame, and whether the
    /// body was whole.
    pub(crate) fn last_piece(&mut self) -> (Vec<u8>, bool) {
        self.work = PIECE_WORK;
        let done = self.first.end(&mut Meter {
            left: &mut self.work,
            halt: &|| false,
        });
        let mut sink = self.kept.sink();
        let whole = done.is_ok() && !sink.over;
        (std::mem::take(&mut sink.bytes), whole)
    }

    /// The stream of the reply broke: what was read stays.
    pub fn broke(&mut self) {
        self.failed = true;
    }

    /// The text of what was read. The decoders are not asked for the end of their input, so a reply that stops too early
    /// is no error.
    pub fn finish(mut self) -> Body {
        // Also after a break: a decoder may hold text that it has not given yet.
        let mut meter = Meter {
            left: &mut self.work,
            halt: &|| false,
        };
        if !self.kept.sink().over && self.first.end(&mut meter).is_err() && !self.kept.sink().over {
            self.failed = true;
        }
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
