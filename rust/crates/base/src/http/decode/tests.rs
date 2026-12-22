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

/// The body read in pieces of `size` bytes.
fn read_in(codings: &str, body: &[u8], max: usize, size: usize) -> Body {
    let names: Vec<&str> = codings.split(',').collect();
    let mut reader = BodyReader::new(&names, max);
    for chunk in body.chunks(size.max(1)) {
        if !reader.push(chunk) {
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
    named.extend_from_slice(&[0, 0]);
    named.extend_from_slice(&plain[10..]);
    for size in [1, 4096] {
        assert_eq!(read_in("gzip", &named, 100, size), body("named"), "{size}");
    }
    assert_eq!(read("gzip", &[0x1f, 0x8b, 8, 0xe0, 0, 0, 0, 0, 0, 3]), broken(""));
    assert_eq!(read("gzip", &[0x1f, 0x8b, 7]), broken(""));
}

#[test]
fn a_body_that_does_not_decode_is_cut_off() {
    assert_eq!(read("gzip", b"not gzip at all"), broken(""));
    assert_eq!(read("deflate", &[0x78, 0x9c, 0xff, 0xff, 0xff]), broken(""));
    // What earlier pieces gave is kept.
    let mut reader = BodyReader::new(&["gzip"], 1000);
    assert!(reader.push(&gz(b"one")));
    assert!(!reader.push(b"junk junk junk"));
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

#[test]
fn br_and_zstd_wait_for_their_packages_and_count_as_broken() {
    for codings in ["br", "zstd", "gzip, br"] {
        assert_eq!(read(codings, b"x"), broken(""), "{codings}");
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
    assert!(reader.push(b"half of it"));
    reader.broke();
    assert_eq!(reader.finish(), broken("half of it"));
}
