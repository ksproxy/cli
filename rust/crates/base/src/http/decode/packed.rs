//! br and zstd, as the decoders of Node read them in a reply: what decoded before a cut stays, what follows the end of
//! a br stream or of the zstd frames is left.

use super::{MEMBER_COST, Meter, STEP, Stage, not_valid};
use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};
use ruzstd::decoding::errors::FrameDecoderError;
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use std::io::{self, Read};

type Brotlis = BrotliState<StandardAlloc, StandardAlloc, StandardAlloc>;

pub(super) struct Brotli {
    state: Box<Brotlis>,
    done: bool,
    next: Box<dyn Stage>,
}

impl Brotli {
    pub(super) fn new(next: Box<dyn Stage>) -> Self {
        let alloc = StandardAlloc::default();
        Brotli {
            // Strict: no window larger than the format allows, as Node.
            state: Box::new(BrotliState::new_strict(alloc, alloc, alloc)),
            done: false,
            next,
        }
    }
}

impl Stage for Brotli {
    fn write(&mut self, data: &[u8], meter: &mut Meter<'_>) -> io::Result<()> {
        let mut out = vec![0; STEP];
        let (mut left, mut at, mut total) = (data.len(), 0, 0);
        while !self.done {
            let (mut room, mut made) = (out.len(), 0);
            let result = BrotliDecompressStream(
                &mut left,
                &mut at,
                data,
                &mut room,
                &mut made,
                &mut out,
                &mut total,
                &mut self.state,
            );
            meter.spend(made)?;
            self.next.write(out.get(..made).unwrap_or_default(), meter)?;
            match result {
                BrotliResult::ResultSuccess => self.done = true,
                // Node asks again while its buffer comes back full, whatever the decoder says it needs.
                BrotliResult::NeedsMoreInput if made < out.len() => break,
                BrotliResult::NeedsMoreInput | BrotliResult::NeedsMoreOutput => {}
                BrotliResult::ResultFailure => return Err(not_valid()),
            }
        }
        Ok(())
    }

    fn end(&mut self, meter: &mut Meter<'_>) -> io::Result<()> {
        self.next.end(meter)
    }
}

const MAGIC: u32 = 0xfd2f_b528;
/// The largest block of the format, and the largest window that Node takes.
const MAX_BLOCK: usize = 128 * 1024;
const MAX_WINDOW: u64 = 1 << 27;

enum State {
    /// Before a frame: its magic number and header.
    Header,
    /// The blocks of a frame, which ends in a check sum or not.
    Blocks { summed: bool },
    /// The rest of a frame that holds nothing for a decoder.
    Skip(usize),
    /// Something else follows the frames.
    Done,
}

pub(super) struct Zstd {
    frame: Box<FrameDecoder>,
    /// What is not decoded yet: less than a header or a block.
    held: Vec<u8>,
    state: State,
    first: bool,
    /// The size that the header of the frame says, and what its blocks gave so far.
    size: Option<u64>,
    made: u64,
    /// The output limit, when what this decoder gives is the text of the reply.
    limit: Option<u64>,
    /// How much all blocks so far gave at least: exact for blocks of bytes as they are, or of one byte.
    sure: u64,
    next: Box<dyn Stage>,
}

/// Whether these bytes, fewer than a whole header, can be the start of a frame or of one to skip.
fn begins_a_frame(held: &[u8]) -> bool {
    let start = held.get(..4).unwrap_or(held);
    let magic = MAGIC.to_le_bytes();
    let skipped = |(at, &byte): (usize, &u8)| match at {
        0 => byte & 0xf0 == 0x50,
        _ => [0x2a, 0x4d, 0x18].get(at - 1) == Some(&byte),
    };
    magic.starts_with(start) || start.iter().enumerate().all(skipped)
}

/// The bytes of the header of a frame with this descriptor, the magic number included.
fn header_length(descriptor: u8) -> usize {
    let single = descriptor & 0x20 != 0;
    let dictionary = [0, 1, 2, 4][usize::from(descriptor & 3)];
    let size = [usize::from(single), 2, 4, 8][usize::from(descriptor >> 6)];
    4 + 1 + usize::from(!single) + dictionary + size
}

/// The size of the content that a whole header of a frame says, when it says one.
fn content_size(header: &[u8]) -> Option<u64> {
    let descriptor = *header.get(4)?;
    let length = [usize::from(descriptor & 0x20 != 0), 2, 4, 8][usize::from(descriptor >> 6)];
    let mut bytes = [0; 8];
    bytes
        .get_mut(..length)?
        .copy_from_slice(header.get(header.len().checked_sub(length)?..)?);
    let size = u64::from_le_bytes(bytes);
    // Two bytes count from 256.
    (length > 0).then(|| if length == 2 { size + 256 } else { size })
}

/// The first block of `data`: whether it is the last of its frame, and the bytes of its header and content.
fn block(data: &[u8]) -> io::Result<Option<(bool, usize)>> {
    let Some(&[a, b, c]) = data.get(..3) else {
        return Ok(None);
    };
    let header = u32::from_le_bytes([a, b, c, 0]);
    let size = (header >> 3) as usize;
    if size > MAX_BLOCK {
        return Err(not_valid());
    }
    // A block of one repeated byte holds that byte.
    let content = if (header >> 1) & 3 == 1 { 1 } else { size };
    Ok(Some((header & 1 == 1, 3 + content)))
}

impl Zstd {
    pub(super) fn new(next: Box<dyn Stage>, limit: Option<usize>) -> Self {
        let mut frame = Box::new(FrameDecoder::new());
        frame.set_max_window_size(MAX_WINDOW);
        Zstd {
            frame,
            held: Vec::new(),
            state: State::Header,
            first: true,
            size: None,
            made: 0,
            limit: limit.map(|limit| limit as u64),
            sure: 0,
            next,
        }
    }

    /// Gives on what the frame decoder holds beyond its window, or all of it after the last block.
    fn drain(&mut self, meter: &mut Meter<'_>) -> io::Result<()> {
        let mut out = vec![0; STEP];
        loop {
            let made = self.frame.read(&mut out)?;
            meter.spend(made)?;
            if made == 0 {
                return Ok(());
            }
            self.made += made as u64;
            self.next.write(out.get(..made).unwrap_or_default(), meter)?;
        }
    }

    fn decode(&mut self, block: &[u8], meter: &mut Meter<'_>) -> io::Result<()> {
        self.one_block(block, BlockDecodingStrategy::UptoBlocks(1))?;
        self.drain(meter)
    }

    fn one_block(&mut self, block: &[u8], until: BlockDecodingStrategy) -> io::Result<()> {
        match self.frame.decode_blocks(block, until) {
            // Asked for more bytes than the block gave, it goes on to a next one, which is not there: nothing is lost.
            Ok(_) | Err(FrameDecoderError::FailedToReadBlockHeader(_)) => Ok(()),
            Err(_) => Err(not_valid()),
        }
    }

    /// Decodes a block and counts what it surely gave. A compressed block says nothing of its size, but the decoder
    /// says whether it gave a number of bytes: asked for what is missing to pass the limit, or for a whole block.
    fn counted(&mut self, block: &[u8], meter: &mut Meter<'_>) -> io::Result<()> {
        let Some(&[a, b, c]) = block.get(..3) else {
            return Err(not_valid());
        };
        let header = u32::from_le_bytes([a, b, c, 0]);
        let Some(limit) = self.limit.filter(|_| (header >> 1) & 3 == 2) else {
            self.sure += u64::from(header >> 3);
            return self.decode(block, meter);
        };
        let wanted = (limit.saturating_sub(self.sure) + 1).min(MAX_BLOCK as u64);
        let before = self.frame.blocks_decoded();
        // Ends when the block gave that much; else it asks for the next block.
        let given = self
            .frame
            .decode_blocks(block, BlockDecodingStrategy::UptoBytes(wanted as usize));
        match given {
            Ok(_) => self.sure += wanted,
            Err(FrameDecoderError::FailedToReadBlockHeader(_)) if self.frame.blocks_decoded() > before => {}
            Err(_) => return Err(not_valid()),
        }
        self.drain(meter)
    }

    /// Takes one step with what is held; false when more is needed.
    fn step(&mut self, meter: &mut Meter<'_>) -> io::Result<bool> {
        match self.state {
            State::Header => {
                let Some(&[a, b, c, d]) = self.held.get(..4) else {
                    return Ok(false);
                };
                let magic = u32::from_le_bytes([a, b, c, d]);
                if magic & 0xffff_fff0 == 0x184d_2a50 {
                    let Some(&[a, b, c, d]) = self.held.get(4..8) else {
                        return Ok(false);
                    };
                    self.held.drain(..8);
                    self.state = State::Skip(u32::from_le_bytes([a, b, c, d]) as usize);
                } else if magic == MAGIC {
                    let Some(&descriptor) = self.held.get(4) else {
                        return Ok(false);
                    };
                    let length = header_length(descriptor);
                    let Some(header) = self.held.get(..length) else {
                        return Ok(false);
                    };
                    self.frame.reset(header).map_err(|_| not_valid())?;
                    (self.size, self.made) = (content_size(header), 0);
                    self.held.drain(..length);
                    self.state = State::Blocks {
                        summed: descriptor & 4 != 0,
                    };
                } else if self.first {
                    return Err(not_valid());
                } else {
                    self.state = State::Done;
                }
                self.first = false;
                meter.spend(MEMBER_COST)?;
            }
            State::Blocks { summed } => {
                let Some((last, mut length)) = block(&self.held)? else {
                    return Ok(false);
                };
                if last && summed {
                    length += 4;
                }
                if self.held.len() < length {
                    return Ok(false);
                }
                let taken: Vec<u8> = self.held.drain(..length).collect();
                meter.spend(0)?;
                self.counted(&taken, meter)?;
                // Past the limit the end of the frame is not waited for: an empty last block makes it give what it
                // holds, which ends the reading.
                if !last && self.limit.is_some_and(|limit| self.sure > limit) {
                    self.state = State::Done;
                    let mut end = vec![1, 0, 0];
                    if summed {
                        end.extend_from_slice(&[0; 4]);
                    }
                    self.decode(&end, meter)?;
                } else if last {
                    let given = self.frame.get_checksum_from_data();
                    let other_size = self.size.is_some_and(|size| size != self.made);
                    if other_size || (summed && given != self.frame.get_calculated_checksum()) {
                        return Err(not_valid());
                    }
                    self.state = State::Header;
                }
            }
            State::Skip(left) => {
                let taken = left.min(self.held.len());
                self.held.drain(..taken);
                if left > taken {
                    self.state = State::Skip(left - taken);
                    return Ok(false);
                }
                self.state = State::Header;
            }
            State::Done => {
                self.held.clear();
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Stage for Zstd {
    fn write(&mut self, data: &[u8], meter: &mut Meter<'_>) -> io::Result<()> {
        // In steps, so that no more than a step and a block are held.
        for piece in data.chunks(STEP) {
            self.held.extend_from_slice(piece);
            while self.step(meter)? {}
        }
        Ok(())
    }

    /// The frame decoder holds back as much as the window of its frame. In a frame that was cut, an empty last block
    /// makes it give that: what the blocks before the cut decoded to. Then the cut is an error, as for Node: a frame
    /// that is not over, a header or a frame to skip that is not whole. What is behind the last frame and can begin no
    /// frame is left.
    fn end(&mut self, meter: &mut Meter<'_>) -> io::Result<()> {
        let stops = match self.state {
            State::Blocks { summed } => {
                self.state = State::Done;
                // The last block may be here without its check sum.
                let mut last = match block(&self.held)? {
                    Some((true, length)) => self.held.get(..length).map(<[u8]>::to_vec),
                    _ => None,
                }
                .unwrap_or_else(|| vec![1, 0, 0]);
                if summed {
                    last.extend_from_slice(&[0; 4]);
                }
                self.decode(&last, meter)?;
                true
            }
            State::Header => !self.held.is_empty() && (self.first || begins_a_frame(&self.held)),
            State::Skip(_) => true,
            State::Done => false,
        };
        self.next.end(meter)?;
        if stops { Err(not_valid()) } else { Ok(()) }
    }
}
