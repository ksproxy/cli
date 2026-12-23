//! The parser of requests as a part of its own (`ksp_wire::http`), with the limits of the page server. Every number and
//! every answer here is that of Node 24.24 with the same options.

use ksp_wire::http::{Bad, Expect, Head, Parser, Part};

// The head of a whole request, None while it is not whole.
fn head_of(parser: &mut Parser, text: &str) -> Result<Option<Box<Head>>, Bad> {
    let mut rest = text.as_bytes();
    loop {
        let (used, part) = parser.next(rest)?;
        rest = &rest[used..];
        match part {
            Some(Part::Head(head)) => return Ok(Some(head)),
            Some(_) => {}
            None => return Ok(None),
        }
    }
}

fn page() -> Parser {
    Parser::with_limits(8192, 50)
}

// The address, the names and the values count; `bytes` of them.
fn of_bytes(bytes: usize) -> String {
    let value = "v".repeat(bytes - "/".len() - "Hosta".len() - "p".len());
    format!("GET / HTTP/1.1\r\nHost: a\r\np: {value}\r\n\r\n")
}

fn of_headers(headers: usize) -> String {
    format!("GET / HTTP/1.1\r\nHost: a\r\n{}\r\n", "a:\r\n".repeat(headers - 1))
}

#[test]
fn the_limits_that_are_given_are_those_of_the_head() {
    let taken = |mut parser: Parser, text: String| head_of(&mut parser, &text).map(|head| head.is_some());
    assert_eq!(taken(page(), of_bytes(8191)), Ok(true));
    assert_eq!(taken(page(), of_bytes(8192)), Err(Bad::Head));
    assert_eq!(taken(page(), of_headers(50)), Ok(true));
    assert_eq!(taken(page(), of_headers(51)), Err(Bad::Head));
    assert_eq!(Bad::Head.status(), 431);
    // Without limits given, those of the listener.
    for parser in [Parser::new, Parser::default] {
        assert_eq!(taken(parser(), of_bytes(16 * 1024 - 1)), Ok(true));
        assert_eq!(taken(parser(), of_bytes(16 * 1024)), Err(Bad::Head));
        assert_eq!(taken(parser(), of_headers(1000)), Ok(true));
        assert_eq!(taken(parser(), of_headers(1001)), Err(Bad::Head));
    }
}

#[test]
fn the_limits_stay_for_the_next_request_of_a_connection() {
    for text in [of_headers(51), of_bytes(8192)] {
        let mut parser = page();
        let first = head_of(&mut parser, &of_headers(2)).map(|head| head.is_some());
        assert_eq!((first, parser.at_rest()), (Ok(true), false));
        assert!(matches!(parser.next(b""), Ok((0, Some(Part::End)))));
        assert!(parser.at_rest());
        assert_eq!(head_of(&mut parser, &text).err(), Some(Bad::Head));
    }
}

#[test]
fn a_header_that_comes_twice_counts_as_in_node() {
    let text = "POST /api/test HTTP/1.1\r\nHost: a\r\nHost: b\r\nOrigin: one\r\nOrigin: two\r\nAuthorization: A\r\n\
                Authorization: B\r\nContent-Type: t1\r\nContent-Type: t2\r\nContent-Length: 3\r\n\r\n";
    let head = head_of(&mut page(), text).expect("taken").expect("whole");
    assert_eq!((head.method.as_str(), head.url.as_str()), ("POST", "/api/test"));
    assert_eq!(head.host.as_deref(), Some("a"));
    assert_eq!(head.authorization.as_deref(), Some("A"));
    assert_eq!(head.content_type.as_deref(), Some("t1"));
    assert_eq!((head.content_length, head.keep_alive), (Some(3), true));
    // All of them, so that a second Origin is never passed over.
    assert_eq!(head.origin.as_deref(), Some("one, two"));
    assert_eq!(head.expect(), Expect::Nothing);
}

// The trailers after a chunked body are held to the same two limits.
#[test]
fn the_trailers_have_the_limits_of_the_head() {
    let read = |trailers: String| {
        let text = format!("POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n{trailers}\r\n");
        let mut parser = page();
        let mut rest = text.as_bytes();
        loop {
            let (used, part) = parser.next(rest)?;
            rest = &rest[used..];
            match part {
                Some(Part::End) => return Ok::<_, Bad>(true),
                Some(_) => {}
                None => return Ok(false),
            }
        }
    };
    let value = |bytes: usize| format!("p: {}\r\n", "v".repeat(bytes - 1));
    assert_eq!(read("a:\r\n".repeat(50)), Ok(true));
    assert_eq!(read("a:\r\n".repeat(51)), Err(Bad::Head));
    assert_eq!(read(value(8191)), Ok(true));
    assert_eq!(read(value(8192)), Err(Bad::Head));
}
