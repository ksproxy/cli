use super::*;
use flate2::Compression;
use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
use std::io::Write;

fn gz(data: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn raw(data: &[u8]) -> Vec<u8> {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn never() -> bool {
    false
}

/// The body read in pieces of `size` bytes.
fn read_in(codings: &str, body: &[u8], max: usize, size: usize) -> Body {
    let names: Vec<&str> = codings.split(',').collect();
    let mut reader = BodyReader::new(&names, max);
    for chunk in body.chunks(size.max(1)) {
        if !reader.push(chunk, &never) {
            break;
        }
    }
    reader.finish()
}

fn read(codings: &str, body: &[u8]) -> Body {
    read_in(codings, body, 1 << 20, usize::MAX)
}

fn body(text: &str) -> Body {
    Body {
        text: text.into(),
        truncated: false,
        failed: false,
    }
}

fn broken(text: &str) -> Body {
    Body {
        failed: true,
        ..body(text)
    }
}

// test/http-transport.test.js: the encodings fetch decoded
#[test]
fn gzip_and_deflate_are_decoded_the_last_coding_first() {
    for (codings, data, text) in [
        ("gzip", gz(b"hello gzip"), "hello gzip"),
        ("x-gzip", gz(b"x-gzip"), "x-gzip"),
        ("deflate", zlib(b"zlib deflate"), "zlib deflate"),
        ("deflate", raw(b"raw deflate"), "raw deflate"),
        ("deflate", Vec::new(), ""),
        ("deflate, gzip", gz(&zlib(b"two layers")), "two layers"),
        ("gzip,gzip,gzip,gzip,gzip", gz(&gz(&gz(&gz(&gz(b"five"))))), "five"),
        ("gzip", [gz(b"one"), gz(b"two")].concat(), "onetwo"),
    ] {
        assert_eq!(read(codings, &data), body(text), "{codings}");
        assert_eq!(
            read_in(codings, &data, 1 << 20, 1),
            body(text),
            "{codings} byte by byte"
        );
    }
}

#[test]
fn an_unknown_coding_gives_the_body_as_it_came() {
    for codings in ["compress", "gzip, foo", "", "identity"] {
        assert_eq!(read(codings, b"as it came"), body("as it came"), "{codings}");
    }
}

/// What `zlib.gzipSync` of Node writes for the text below, and what Node gives when it is cut after so many bytes.
const BY_NODE: &str = "1f8b08000000000000034b54c8c9cf4b4f2d522849ad285128c9482c51c82c56482e2d51c84f4b53480409a52aa4e6a500004c4973d528000000";

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn a_reply_that_stops_too_early_gives_the_text_that_node_gives() {
    let whole = hex(BY_NODE);
    for (cut, text) in [
        (3, ""),
        (12, "a"),
        (20, "a longer "),
        (25, "a longer text "),
        (30, "a longer text that "),
        (40, "a longer text that is cut off"),
        (54, "a longer text that is cut off at the end"),
        (whole.len(), "a longer text that is cut off at the end"),
    ] {
        assert_eq!(read("gzip", &whole[..cut]), body(text), "{cut}");
        assert_eq!(
            read_in("gzip", &whole[..cut], 1 << 20, 1),
            body(text),
            "{cut} byte by byte"
        );
    }
}

#[test]
fn what_follows_a_stream_is_read_as_node_reads_it() {
    let one = gz(b"one");
    let then = |more: &[u8]| [one.as_slice(), more].concat();
    for more in [&b"\0\0\0"[..], b"\0junk", b"\x1f", b"\x1f\x8b", b"x"] {
        assert_eq!(read("gzip", &then(more)), body("one"), "{more:?}");
    }
    for more in [&b"junk"[..], b"\x1fx"] {
        assert_eq!(read("gzip", &then(more)), broken(""), "{more:?}");
    }
    assert_eq!(read("deflate", &[zlib(b"one"), b"junk".to_vec()].concat()), body("one"));
    assert_eq!(read("deflate", &[raw(b"one"), b"junk".to_vec()].concat()), body("one"));
    // A wrong check sum or length.
    for at in [one.len() - 8, one.len() - 1] {
        let mut bad = one.clone();
        bad[at] ^= 1;
        assert_eq!(read("gzip", &bad), broken(""), "{at}");
    }
    let mut bad = zlib(b"one");
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(read("deflate", &bad), broken(""));
}

#[test]
fn a_gzip_header_may_hold_more_fields() {
    // The flags name an extra field, a file name, a comment and a check sum of the header.
    let plain = gz(b"named");
    let mut named = vec![0x1f, 0x8b, 8, 4 | 8 | 16 | 2, 0, 0, 0, 0, 0, 3];
    named.extend_from_slice(&[2, 0, b'x', b'y']);
    named.extend_from_slice(b"name\0comment\0");
    let mut sum = flate2::Crc::new();
    sum.update(&named);
    let check = sum.sum().to_le_bytes();
    let wrong = [named.clone(), vec![check[0] ^ 1, check[1]], plain[10..].to_vec()].concat();
    assert_eq!(read("gzip", &wrong), broken(""));
    named.extend_from_slice(&check[..2]);
    named.extend_from_slice(&plain[10..]);
    for size in [1, 4096] {
        assert_eq!(read_in("gzip", &named, 100, size), body("named"), "{size}");
    }
    let mut empty_extra = vec![0x1f, 0x8b, 8, 4, 0, 0, 0, 0, 0, 3, 0, 0];
    empty_extra.extend_from_slice(&plain[10..]);
    assert_eq!(read("gzip", &empty_extra), body("named"));
    assert_eq!(read("gzip", &[0x1f, 0x8b, 8, 0xe0, 0, 0, 0, 0, 0, 3]), broken(""));
    assert_eq!(read("gzip", &[0x1f, 0x8b, 7]), broken(""));
}

#[test]
fn a_body_that_does_not_decode_is_cut_off() {
    assert_eq!(read("gzip", b"not gzip at all"), broken(""));
    assert_eq!(read("deflate", &[0x78, 0x9c, 0xff, 0xff, 0xff]), broken(""));
    // What earlier pieces gave is kept.
    let mut reader = BodyReader::new(&["gzip"], 1000);
    assert!(reader.push(&gz(b"one"), &never));
    assert!(!reader.push(b"junk junk junk", &never));
    assert_eq!(reader.finish(), broken("one"));
}

#[test]
fn the_limit_counts_decoded_bytes_and_stops_a_bomb() {
    assert_eq!(read_in("gzip", &gz(b"0123456789"), 10, 64), body("0123456789"));
    let cut = Body {
        truncated: true,
        ..body("0123456789")
    };
    assert_eq!(read_in("gzip", &gz(b"0123456789A"), 10, 64), cut);
    assert_eq!(read_in("compress", b"0123456789A", 10, 3), cut);
    // 50 MiB of one letter in about 50 KiB: the read stops at the limit, long before the end.
    let big = vec![b'a'; 50 * 1024 * 1024];
    for (codings, data) in [("gzip", gz(&big)), ("deflate", zlib(&big))] {
        let got = read(codings, &data[..]);
        assert!(got.truncated || got.text.len() == 1 << 20, "{codings}");
        let small = read_in(codings, &data, 1000, 65536);
        assert_eq!(
            (small.text.as_str(), small.truncated, small.failed),
            (&"a".repeat(1000)[..], true, false)
        );
    }
}

#[test]
fn bytes_that_are_no_utf_8_become_the_replacement_character() {
    assert_eq!(read("", b"a\xffb\xc3"), body("a\u{fffd}b\u{fffd}"));
}

/// A case of a body that only stops too early: it keeps its text, also where it counts as failed.
fn stops(name: &str) -> bool {
    name.contains(" cut")
        || name.contains("check sum gone")
        || name.contains("next frame")
        || name.contains(" after it")
}

/// br and zstd bodies with what Node gives for them: tests/data/make-http-decode-cases.mjs.
#[test]
fn br_and_zstd_replies_are_read_as_node_reads_them() {
    let file = std::env::var("KSP_HTTP_DECODE_CASES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/http-decode-cases.json").to_owned());
    let cases = crate::js::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let text = "hello hello hello ".repeat(70_000);
    let mut odd = Vec::new();
    for case in cases.as_array().unwrap() {
        let name = case[0].as_str().unwrap();
        let codings: Vec<&str> = case[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap())
            .collect();
        let data = crate::js::base64_decode(case[2].as_str().unwrap());
        // No length: the damaged body decodes to another text in Node, and only failure is compared.
        let (length, failed) = (case[3].as_u64().map(|n| n as usize), case[4] == true);
        // A whole body is whole under every limit that its text fits in, and cut at a smaller one.
        if let Some(length) = length.filter(|&length| !failed && length > 0) {
            for limit in [length, length + 1000, length + 61_000, length + 200_000, length - 1] {
                let got = read_in(&codings.join(","), &data, limit, data.len());
                let want = (length.min(limit), limit < length, false);
                if (got.text.len(), got.truncated, got.failed) != want {
                    odd.push(format!(
                        "{name}, limit {limit}: {} {} {}",
                        got.text.len(),
                        got.truncated,
                        got.failed
                    ));
                }
            }
        }
        for piece in [data.len().max(1), 7] {
            let got = read_in(&codings.join(","), &data, 1 << 20, piece);
            if !failed && length.is_some() && !text.starts_with(&got.text) {
                odd.push(format!("{name}: other text"));
            }
            // Where the reply does not decode, how much came before that depends on the pieces.
            // The library of zstd checks less of a damaged block than libzstd does (DIFFERENCES.md): some random bodies
            // with a flipped bit are read where Node says that they are damaged.
            // Random bodies only: the library of zstd reads some damaged bodies that libzstd does not (DIFFERENCES.md).
            if codings == ["zstd"] && name.ends_with(": 1") && failed && !got.failed {
                continue;
            }
            if got.failed != failed
                || ((!failed || stops(name)) && length.is_some_and(|length| got.text.len() != length))
                || got.truncated
            {
                odd.push(format!(
                    "{name}, in pieces of {piece}: {} bytes, failed {}",
                    got.text.len(),
                    got.failed
                ));
            }
        }
    }
    assert!(odd.is_empty(), "{} differ: {:#?}", odd.len(), &odd[..odd.len().min(8)]);
}

/// A frame of zstd of `blocks` blocks of 128 KiB of the letter a: a few bytes each.
fn zstd_bomb(blocks: usize) -> Vec<u8> {
    let mut data = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x38];
    for at in 0..blocks {
        let header: u32 = u32::from(at + 1 == blocks) | (1 << 1) | ((128 * 1024) << 3);
        data.extend_from_slice(&header.to_le_bytes()[..3]);
        data.push(b'a');
    }
    data
}

#[test]
fn a_small_br_or_zstd_reply_that_unpacks_to_very_much_ends_at_the_limit() {
    // 1 GiB of zstd in 32 KiB, and 64 MiB of br that Node's encoder made a few dozen bytes of.
    let zstd = zstd_bomb(8192);
    for piece in [zstd.len(), 1000] {
        let got = read_in("zstd", &zstd, 1000, piece);
        assert_eq!(
            (got.text.len(), got.truncated, got.failed),
            (1000, true, false),
            "{piece}"
        );
    }
    let br = crate::js::base64_decode(BR_OF_64_MB);
    let got = read_in("br", &br, 1000, br.len());
    assert_eq!((got.text.len(), got.truncated, got.failed), (1000, true, false));
    // Two layers of it: the work of one reply has a limit of its own.
    let got = read_in("zstd,br", &br, 1000, br.len());
    assert!(got.failed || got.truncated);
}

#[test]
fn a_zstd_frame_with_a_block_or_window_that_is_too_large_is_broken() {
    let head = [0x28, 0xb5, 0x2f, 0xfd, 0x00];
    // A block of more than 128 KiB, and a window of 2 GiB.
    let big_block = [&head[..], &[0x38, 0xfb, 0xff, 0xff, b'a']].concat();
    let big_window = [&head[..], &[0xa8, 0x19, 0, 0, b'a', b'b', b'c']].concat();
    for data in [big_block, big_window] {
        assert_eq!(read("zstd", &data), broken(""));
    }
}

#[test]
fn bytes_after_a_deflate_stream_that_come_later_are_left() {
    let data = [zlib(b"one"), b"junk".to_vec()].concat();
    assert_eq!(read_in("deflate", &data, 100, 1), body("one"));
}

// test/http-engine.test.js: a reply whose connection breaks keeps what came.
#[test]
fn a_stream_that_breaks_keeps_its_text_and_is_marked() {
    let mut reader = BodyReader::new(&[], 100);
    assert!(reader.push(b"half of it", &never));
    reader.broke();
    assert_eq!(reader.finish(), broken("half of it"));
}

// Review 1: a header is read once, and the name and comment in it are not kept.
#[test]
fn a_header_with_a_very_long_name_takes_no_time_and_no_memory() {
    let mut data = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3];
    data.resize(20 << 20, b'n');
    let started = std::time::Instant::now();
    assert_eq!(read_in("gzip", &data, 1000, 1000), body(""));
    data.extend_from_slice(b"\0");
    data.extend_from_slice(&gz(b"after")[10..]);
    assert_eq!(read_in("gzip", &data, 1000, 1000), body("after"));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

/// Three layers of deflate around very many empty blocks: nearly no input, very much work, no output.
fn empty_blocks() -> Vec<u8> {
    // An empty stored block that is not the last one.
    let inner: Vec<u8> = [0u8, 0, 0, 0xff, 0xff].repeat(2 << 20);
    zlib(&zlib(&inner))
}

// Review 2: the work of one reply is bounded, whatever comes out, and it can be stopped.
#[test]
fn a_reply_that_is_all_work_is_stopped_and_so_is_a_call_that_is_ended() {
    let data = empty_blocks();
    let got = read_in("deflate,deflate,deflate", &data, 1000, 65536);
    assert_eq!(got, broken(""));
    let mut reader = BodyReader::new(&["deflate", "deflate", "deflate"], 1 << 30);
    let asked = std::cell::Cell::new(0);
    let halt = || {
        asked.set(asked.get() + 1);
        asked.get() > 5
    };
    assert!(!reader.push(&data, &halt));
    assert_eq!(asked.get(), 6);
    assert_eq!(reader.finish(), broken(""));
}

// Review 3: a distance that points before the start of the data is damage, as Node says.
#[test]
fn a_distance_that_points_before_the_start_is_cut_off() {
    // A fixed block: the letter a, then 3 bytes from 2 back.
    let far = [0x4b, 0x04, 0x42, 0x00, 0x00];
    let gzip = [&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3][..], &far, &[0; 8]].concat();
    let zlib_stream = [&[0x78, 0x9c][..], &far, &[0; 4]].concat();
    for (codings, data) in [("deflate", &far[..]), ("deflate", &zlib_stream), ("gzip", &gzip)] {
        assert_eq!(read(codings, data), broken(""), "{codings} {data:?}");
        assert!(read_in(codings, data, 100, 1).failed, "{codings} byte by byte");
    }
    // Far back after much output is right, also across the pieces.
    let text: Vec<u8> = (0..200_000u32)
        .flat_map(|i| (i % 977).to_string().into_bytes())
        .collect();
    let want = String::from_utf8(text.clone()).unwrap();
    for (codings, data) in [("gzip", gz(&text)), ("deflate", zlib(&text)), ("deflate", raw(&text))] {
        for size in [7, 4096, usize::MAX] {
            assert_eq!(read_in(codings, &data, 1 << 20, size), body(&want), "{codings} {size}");
        }
    }
}

#[test]
fn a_body_prints_no_text_with_debug() {
    let shown = format!("{:?}", body("SHOWN"));
    assert!(!shown.contains("SHOWN") && shown.contains("***"), "{shown}");
}

// Review: members that give nothing must cost something, or a few thousand bytes keep the reader busy.
// The work of one reply has a limit, so past it the length of the reply hardly counts; a number of seconds would depend
// on the machine.
#[test]
fn millions_of_empty_members_are_stopped_soon() {
    let timed = |members: usize| {
        let data = zlib(&gz(b"").repeat(members));
        let started = std::time::Instant::now();
        assert_eq!(read_in("gzip,deflate", &data, 256 * 1024, 16 * 1024), broken(""));
        started.elapsed()
    };
    let (small, large) = (timed(1 << 17), timed(1 << 20));
    assert!(
        large < small * 3 + std::time::Duration::from_secs(1),
        "{small:?} {large:?}"
    );
    assert!(large < std::time::Duration::from_secs(60), "{large:?}");
}

/// A stored block of `before` letters and then a match of 3 bytes from `distance` back, which ends the stream.
fn far_after(before: u16, distance: u16) -> Vec<u8> {
    let mut out = vec![0];
    out.extend_from_slice(&before.to_le_bytes());
    out.extend_from_slice(&(!before).to_le_bytes());
    out.extend(std::iter::repeat_n(b'a', usize::from(before)));
    // The bits of a fixed block, the first one lowest: a Huffman code from its highest bit, extra bits from the lowest.
    let mut bits = Vec::new();
    let mut plain = |value: u32, count: u32| bits.extend((0..count).map(|i| value >> i & 1));
    plain(1, 1);
    plain(1, 2);
    let mut code = |value: u32, count: u32| (0..count).rev().for_each(|i| plain(value >> i & 1, 1));
    code(1, 7);
    // Distance code 26 starts at 8193 and takes 12 more bits.
    code(26, 5);
    plain(u32::from(distance) - 8193, 12);
    plain(0, 7);
    out.extend(
        bits.chunks(8)
            .map(|byte| byte.iter().enumerate().fold(0u8, |n, (i, &b)| n | (b as u8) << i)),
    );
    out
}

// Review: damage in the last part of a stream is seen, whatever the pieces it came in.
#[test]
fn a_distance_before_the_start_is_seen_at_the_end_of_a_stream_too() {
    let data = far_after(2000, 10_000);
    for size in [1, 100, 512, usize::MAX] {
        assert!(read_in("deflate", &data, 1 << 20, size).failed, "raw {size}");
    }
    // The same where the reply stops before the stream says that it ended.
    let cut = &data[..data.len() - 1];
    for size in [1, 100, usize::MAX] {
        assert!(read_in("deflate", cut, 1 << 20, size).failed, "cut {size}");
    }
    let gzip = [&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3][..], &data].concat();
    for size in [100, usize::MAX] {
        assert!(read_in("gzip", &gzip, 1 << 20, size).failed, "gzip {size}");
    }
}

// Review: the check sum of a gzip member is compared as soon as it is there.
#[test]
fn a_wrong_check_sum_is_seen_before_the_length_has_come() {
    let whole = gz(b"one");
    let cut = &whole[..whole.len() - 4];
    assert_eq!(read("gzip", cut), body("one"));
    let mut wrong = cut.to_vec();
    *wrong.last_mut().unwrap() ^= 1;
    assert_eq!(read("gzip", &wrong), broken(""));
    assert!(read_in("gzip", &wrong, 100, 1).failed);
}

#[test]
fn a_reply_that_stops_before_a_stream_gave_anything_is_no_error() {
    assert_eq!(read("deflate", &zlib(b"one")[..2]), body(""));
    assert_eq!(read("gzip", &gz(b"one")[..10]), body(""));
}

const BR_OF_64_MB: &str = "y///P/glwuKxQCD3/o///3/wSwDEYRGA7v0f////4JcAiMMCAN37P/7//8EvARCHBQC693/8//+DXwIgDgsAdO//+P//B78EQBwWAOje//H//w9+CYA4LADQvf/L//8//BIAcVgAoHv/Bw==";

// Review 41d: a frame holds its text back up to its window; past the limit it is not waited for.
#[test]
fn a_zstd_reply_that_stays_open_ends_once_it_is_past_the_limit() {
    // A window of 128 MB, blocks of one repeated byte, and no last block.
    let mut data = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x88];
    for _ in 0..1000 {
        data.extend_from_slice(&((1u32 << 1) | ((128 * 1024) << 3)).to_le_bytes()[..3]);
        data.push(b'a');
    }
    let mut reader = BodyReader::new(&["zstd"], 1000);
    assert!(!reader.push(&data[..6 + 4 * 3], &never), "past the limit");
    let got = reader.finish();
    assert_eq!((got.text.len(), got.truncated, got.failed), (1000, true, false));
    // Compressed blocks, as an encoder makes them: 262144 bytes are held, of which 200000 pass the limit.
    let cases = crate::js::parse(include_str!("../../../tests/data/http-decode-cases.json")).unwrap();
    let case = cases
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case[0] == "zstd, cut")
        .unwrap();
    let data = crate::js::base64_decode(case[2].as_str().unwrap());
    for (limit, over) in [(200_000, true), (262_143, true), (262_144, false)] {
        let mut reader = BodyReader::new(&["zstd"], limit);
        assert_eq!(!reader.push(&data, &never), over, "{limit}");
    }
}

/// Bodies with one to three changed bytes, read in pieces: nothing panics. `KSP_DAMAGED` says how many (the suite
/// takes 20,000), `KSP_DAMAGED_SEED` which.
#[test]
fn no_damaged_body_makes_a_decoder_panic() {
    let seeds = crate::js::parse(include_str!("../../../tests/data/http-damage-seeds.json")).unwrap();
    let seeds: Vec<(String, Vec<u8>)> = seeds
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            let body = crate::js::base64_decode(one[1].as_str().unwrap());
            (one[0].as_str().unwrap().to_owned(), body)
        })
        .collect();
    let number = |name: &str, other: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(other);
    let mut state = number("KSP_DAMAGED_SEED", 1);
    let mut random = move |below: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (state >> 33) as usize % below
    };
    for at in 0..number("KSP_DAMAGED", 20_000) {
        let (coding, body) = &seeds[random(seeds.len())];
        let mut data = body.clone();
        for _ in 0..=random(3) {
            let place = random(data.len());
            data[place] = random(256) as u8;
        }
        let piece = [data.len(), 7, 200][random(3)];
        let read = std::panic::catch_unwind(|| read_in(coding, &data, 1 << 20, piece));
        assert!(
            read.is_ok(),
            "case {at}: {coding}, {} bytes, in pieces of {piece}: {}",
            data.len(),
            crate::js::base64_encode(&data)
        );
        // The wall around the library caught none either.
        assert_eq!(
            packed::panics::caught(),
            0,
            "case {at}: {}",
            crate::js::base64_encode(&data)
        );
    }
}

/// A block fails and leaves a table of the library half built; the next block, held already, is not decoded with it.
#[test]
fn a_damaged_zstd_body_ends_at_its_damage() {
    let data = crate::js::base64_decode(DAMAGED);
    for piece in [data.len(), 200] {
        let got = read_in("zstd", &data, 1 << 20, piece);
        assert!(got.failed, "{piece}");
    }
}

const DAMAGED: &str = "KLUv/QBoPAkA0kwlG6A5B/9ZVfnD9da/qpsWOv0X2C1Fdvda/e9/1gEQC+D5tlqWzqq91dWr96xt3WLMi6VlpW5CUbo+t8q6oOhtaWNvNW3GXis7Xj431n1eqvVq1c9Z/0DRm711+1RbGgYyy6MCieVpfr6p5fZQdERKZTg8Djh8lal7DhkpHDKGjE+fjoxIcdYr1eyeB0AsgM9DIjHgoShJqHGWkSqJucXMASACohBk5gEgSuAyLBQ6JKmFIzLmCzzUx4LysthVmme0fATSAEM5cbvUee9+tf5QsNrdd0p6MHm9cBuu95VdPS3rx5OycRJ0I8ltgI4JZm7O7VOWwzSYUzi3IBY/QFl+Y+Qczl3h/81JAVIsejDouiK5915/gajTy6isIHi5QPPEV6OwGmQHACIKFgzgbQCmJFd29wZPOhZQ+/yFGwoGSlhjbOSwL7pbU0d0cikmMuDjd/dcwr0aH0yuGTJanT13M7KQ+1hlD9HYeZ2KFb/iyNlJTeFjkWax/ltUqAZ7W1CL7BxBqGEaEcIpSNJyEBABUQoZPhAoI6EqTDpAScBvh6ZJyP1XTBQedbqloIteQhyey1OST3f15EyDRTQVvycLK8hGbyNgtERAceKQEXzCIrLKQzaBaJHnd4WHtT6I1mNbNdUdDh1Wxi0zI54A4de1wy8cF+RFuA5HlItc0rQFxWB1Uv4PmZp5ebTaNYkiaHkt8xQBnAYAckgTDNA9CtBYwsgNpwsmDuS8616+SeOtLC+W9sq7T4xIZWIDJznYfGR2WWHWlMtmCAq6NGahrAMFv3BixP7fmIqVNgyaQuybD2K+LhGt5AI+6CBCoxg68gEQKCKdUKBmOcXvACnUL6f8RxT2lu4BYjUgKlLdPtgOrX3ogPadxhuljG6oGA/rcJmvFh5w//kxy3XYvWFiovCyDJb+hHndk5DljrB9Cf5YYvP6Mup1nVLVvFkBLQoUA+GJLrgO3OVXCOyeHcyR9mXdsBNDAXiBRB3OrdQGANIFEBHAtwHeM1v+z1ty5eYmcf8sAcIUMoBW2lR16LMdUHtfKdV+gwP2dXso87ZSmhEP81//yhTpfqc3s3+Ia5p1DAFJ6BAco1TZeRFADJgKUJBBFdIaKcAU3cxt3YJqQ1wmgqwU7VsFgW3A9XZJZ2Y3zhplzxIZg7c3XZfvSAJoGjqyMpN2Uw0Gbii3TtKNQdSTbg/G0TL3glU0lUd80PrSIX5XEjOjHlC0YS3bn3us5+mIhyEYI1Sk0BQG9y0VL/T+wkJfk74NggFV5OvRkgXqZF8QFeDToWolFAcAoscRDNA9CtBYUoQwfaooE0t0xztVDX1Oji6H7gJW4xulDkn2WRkNpJAozEnu36TZjz7/GQcTFWy05DmtanyUztMqwtzwWL1uUhpG6CBCQwxitx4QKIG6gFRbDH76Z2otU3y1hykIDxJALNQ+5u015lasb8fYiV7j+leVUw9RQCzMI1IVKua2ELene5fbyOJUYyfdBfm06D4onDvihrS1vLdZ98MQpUSXUKjaU3w3vEK+8cFLBoUbqfDBmSIo7hAA81Kof1ai3RrYU5XdVhZ7IpwxZPiQU83Sh/HP6bVoT+3hBdUFADNFCqYXDeLRzEYpMi6U/w5SKEMBLXELScyGMhCgc1R7clmGJJlBnN9HN0MBQvgRYASiJlhw02E3XYOOR2GQhA0xcbDP0VuCzIIAo1+7pDqYsu0yQ3O8rl3gi5pAcV7BK7KxaKC7x8bO1fw2sKbYTuikSGEQJrIypAXPjRhHoFJCmIPMAcSYQ1p7Y/t3INZzOv4A4fh+OyVmKQsRN6xkzF1DUku+JU7OEIYtSF8fS668DKNuWnp/oXVUFA==";
