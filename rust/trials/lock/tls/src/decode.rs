//! Decoders in plain Rust that end as Node's do: a gzip, deflate or br reply that stops too early gives its text without
//! an error, a zstd reply that stops too early or has a wrong check sum gives an error after its text.
use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder, errors::FrameDecoderError, errors::ReadFrameHeaderError};
use serde_json::{Value, json};
use std::io::{ErrorKind, Read};

type Ended = Result<(), String>;

pub fn decode(coding: &str, file: &str, max: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let from = std::fs::read(file)?;
    let max: usize = max.parse()?;
    let mut out = Vec::new();
    let ended = match coding {
        "br" => br(&from, max, &mut out),
        "zstd" => zstd(&from, max, &mut out),
        "gzip" => inflate(flate2::read::MultiGzDecoder::new(&from[..]), max, &mut out),
        _ => inflate(flate2::read::ZlibDecoder::new(&from[..]), max, &mut out),
    };
    out.truncate(max);
    let sum = out
        .iter()
        .fold(0u32, |sum, b| sum.wrapping_mul(31).wrapping_add(u32::from(*b)));
    Ok(json!({ "ok": ended.is_ok(), "bytes": out.len(), "sum": sum, "error": ended.err() }))
}

fn inflate(mut decoder: impl Read, max: usize, out: &mut Vec<u8>) -> Ended {
    let mut piece = [0u8; 16384];
    while out.len() < max {
        match decoder.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&piece[..n]),
            // flate2 has two words for an input that stopped too early.
            Err(e) if e.kind() == ErrorKind::UnexpectedEof || e.to_string() == "incomplete deflate stream" => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn br(from: &[u8], max: usize, out: &mut Vec<u8>) -> Ended {
    let mut state = BrotliState::new(StandardAlloc::default(), StandardAlloc::default(), StandardAlloc::default());
    let (mut left, mut at, mut total) = (from.len(), 0, 0);
    let mut piece = [0u8; 16384];
    while out.len() < max {
        let (mut room, mut used) = (piece.len(), 0);
        let said = BrotliDecompressStream(
            &mut left, &mut at, from, &mut room, &mut used, &mut piece, &mut total, &mut state,
        );
        out.extend_from_slice(&piece[..used]);
        match said {
            BrotliResult::NeedsMoreOutput => {}
            // It gives what it has in pieces, also when the input is at its end.
            BrotliResult::NeedsMoreInput if used > 0 => {}
            BrotliResult::ResultSuccess | BrotliResult::NeedsMoreInput => break,
            BrotliResult::ResultFailure => return Err("not valid br".to_owned()),
        }
    }
    Ok(())
}

fn zstd(mut from: &[u8], max: usize, out: &mut Vec<u8>) -> Ended {
    let mut first = true;
    while first || !from.is_empty() {
        let mut frame = FrameDecoder::new();
        // 128 MiB, the most that Node takes too.
        frame.set_max_window_size(1 << 27);
        match frame.init(&mut from) {
            Ok(()) => {}
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame { length, .. })) => {
                from = from.get(length as usize..).ok_or("cut")?;
                first = false;
                continue;
            }
            // Bytes that are no frame: refused at the start, left out after a frame.
            Err(e) if first => return Err(e.to_string()),
            Err(_) => return Ok(()),
        }
        first = false;
        while !frame.is_finished() {
            let done = frame.decode_blocks(&mut from, BlockDecodingStrategy::UptoBlocks(1));
            if let Some(piece) = frame.collect() {
                out.extend_from_slice(&piece);
            }
            done.map_err(|e| e.to_string())?;
            if out.len() >= max {
                return Ok(());
            }
        }
        if let Some(piece) = frame.collect() {
            out.extend_from_slice(&piece);
        }
        if frame
            .get_checksum_from_data()
            .is_some_and(|sum| Some(sum) != frame.get_calculated_checksum())
        {
            return Err("wrong check sum".to_owned());
        }
    }
    Ok(())
}
