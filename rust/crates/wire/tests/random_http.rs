//! Random request heads against what a Node server with the options of the page server makes of each
//! (`tests/random/http.mjs`).

mod common;

use ksp_wire::http::{Bad, Expect, Head, Parser, Part};
use serde_json::{Value, json};

fn latin1(text: &str) -> Vec<u8> {
    text.chars().map(|c| u8::try_from(c).expect("one byte")).collect()
}

fn shown(head: &Head) -> Value {
    let expect = match head.expect() {
        Expect::Nothing => "Nothing",
        Expect::Continue => "Continue",
        Expect::Other => "Other",
    };
    json!({"expect": expect, "method": head.method, "url": head.url, "host": head.host, "origin": head.origin,
        "authorization": head.authorization, "content_type": head.content_type,
        "content_length": head.content_length})
}

// What is wrong after a head: true for a head that is too long. A byte that no request starts with shows a coding
// that ends nowhere.
fn after(parser: &mut Parser, mut rest: &[u8]) -> Result<(), bool> {
    let mut end = false;
    loop {
        match parser.next(rest) {
            Err(bad) => return Err(bad == Bad::Head),
            Ok((used, part)) => {
                rest = &rest[used..];
                if part.is_none() && rest.is_empty() {
                    if end {
                        return Ok(());
                    }
                    (rest, end) = (b"\x01", true);
                }
            }
        }
    }
}

#[test]
fn random_heads_are_read_as_node_reads_them() {
    let lines = common::random_lines("http");
    assert_eq!(lines.len(), 12_000);
    for line in lines {
        let text = latin1(line["text"].as_str().expect("a text"));
        let mut want = line["got"].clone();
        // Node gives the text of the number.
        if let Some(length) = want.get("content_length").and_then(Value::as_str) {
            want["content_length"] = length.parse::<u64>().expect("a number").into();
        }
        let mut parser = Parser::with_limits(8192, 50);
        let mut rest = text.as_slice();
        let got = loop {
            match parser.next(rest) {
                Err(bad) => break Err(bad),
                Ok((used, Some(Part::Head(head)))) => {
                    rest = &rest[used..];
                    break Ok(Some(head));
                }
                Ok((_, Some(_))) => panic!("a body before its head"),
                Ok((used, None)) => {
                    rest = &rest[used..];
                    if rest.is_empty() {
                        break Ok(None);
                    }
                }
            }
        };
        let shown_text: String = line["text"].to_string().chars().take(300).collect();
        match (want["error"].as_str(), got) {
            (None, Ok(Some(head))) => assert_eq!(shown(&head), want, "{shown_text}"),
            // Node asks a request of HTTP/1.1 for a Host, after its parser.
            (Some("NO_HOST"), Ok(Some(head))) => assert_eq!(head.host, None, "{shown_text}"),
            // Node asks for a Host after its parser, answers 400 itself and reads on: what is seen then is the error of
            // what follows. The same is wrong here, after the head.
            (Some(code), Ok(Some(head))) if head.host.is_none() && code.starts_with("HPE_") => {
                assert_eq!(
                    after(&mut parser, rest),
                    Err(code == "HPE_HEADER_OVERFLOW"),
                    "{shown_text}"
                );
            }
            (Some("HPE_INVALID_EOF_STATE" | "NOTHING"), Ok(None)) => {}
            // Node refuses a wrong Content-Length at its first wrong byte, here when its line ends (DIFFERENCES.md).
            (Some("HPE_INVALID_CONTENT_LENGTH"), Ok(None)) if !text.ends_with(b"\n") => {
                assert_eq!(parser.next(b"\r\n").err(), Some(Bad::Request), "{shown_text}");
            }
            (Some("HPE_HEADER_OVERFLOW"), Err(Bad::Head)) => {}
            (Some(code), Err(Bad::Request))
                if code.starts_with("HPE_") && code != "HPE_HEADER_OVERFLOW" && code != "HPE_INVALID_EOF_STATE" => {}
            // A line that is both too long and broken: Node meets the break first (DIFFERENCES.md). Both refuse it.
            (Some(code), Err(Bad::Head))
                if text.len() >= 8192 && code.starts_with("HPE_") && code != "HPE_INVALID_EOF_STATE" => {}
            (error, got) => {
                let got = got.map(|head| head.map(|head| shown(&head)));
                panic!("{shown_text}\nNode: {error:?} {want}\nRust: {got:?}");
            }
        }
    }
}
