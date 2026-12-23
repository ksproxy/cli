//! The texts of the engine: test/mcp-client.test.js has them through a server; here each alone.

use super::*;

#[test]
fn a_line_loses_terminal_escapes_and_controls() {
    for (given, shown) in [
        ("a\u{1b}[31mred\u{1b}[0m b", "ared b"),
        ("a\u{1b}[?25 qx", "ax"),
        ("a\u{1b}]0;title\u{7}b", "ab"),
        ("a\u{1b}]8;;x\u{1b}\\b", "ab"),
        ("a\u{1b}]never ended", "a"),
        ("a\u{1b}]x\u{1b}[1mb", "ab"),
        ("a\u{1b}Mb\u{1b}_c", "abc"),
        ("a\u{1b}[31", "a31"),
        ("a\u{1b}1b\u{1b}", "a1b"),
        ("a\tb\nc\rd\u{0}e\u{7f}f\u{9f}g", "a bcdefg"),
        (
            "a\u{202a}b\u{202e}c\u{2066}d\u{2069}e\u{200e}f\u{2028}",
            "abcde\u{200e}f\u{2028}",
        ),
    ] {
        assert_eq!(clean_line(given), shown, "{given:?}");
    }
}

#[test]
fn a_text_of_the_server_is_hidden_before_it_is_cleaned_and_clipped() {
    let hidden = ["tok-secret-123".to_owned()];
    let shown = |text: &str, max: usize| shown_text(text, &hidden, max, clean_line);
    assert_eq!(shown("see tok-secret-123.", 100), "see [hidden].");
    // Cleaning joins the pieces of a hidden text.
    assert_eq!(shown("tok-sec\u{0}ret-123", 100), "[hidden]");
    // A clip never shows a piece of one that was whole.
    assert_eq!(shown("abc tok-secret-123", 8), "abc [hi…");
    assert_eq!(shown("abcdefgh", 8), "abcdefgh");
    assert_eq!(shown("abcdefghi", 8), "abcdefg…");
}

#[test]
fn the_end_of_a_server_reads_as_node_says_it() {
    let end = |code, signal: Option<&str>| {
        end_text(&End {
            code,
            signal: signal.map(str::to_owned),
        })
    };
    assert_eq!(end(Some(3), None), "the MCP server stopped (exit 3)");
    assert_eq!(end(None, Some("SIGKILL")), "the MCP server stopped (signal SIGKILL)");
    assert_eq!(end(Some(0), Some("SIGTERM")), "the MCP server stopped (signal SIGTERM)");
    assert_eq!(end(None, None), "the connection to the MCP server was closed");
}

/// The values of Node 24 `Date.parse`, in seconds, for the forms of an HTTP date.
#[test]
fn an_http_date_is_read_as_node_reads_it() {
    for (text, expected) in [
        ("Fri, 01 Jan 2100 00:00:00 GMT", Some(4_102_444_800)),
        ("Sun, 06 Nov 1994 08:49:37 GMT", Some(784_111_777)),
        ("Sunday, 06-Nov-94 08:49:37 GMT", Some(784_111_777)),
        // Read as GMT, as HTTP says; Node reads this form as local time (DIFFERENCES.md).
        ("Sun Nov  6 08:49:37 1994", Some(784_111_777)),
        ("Thu, 29 Feb 2024 23:59:59 GMT", Some(1_709_251_199)),
        ("Wed, 31 Dec 1969 23:59:59 GMT", Some(-1)),
        ("Tue, 01 Mar 2000 00:00:00 GMT", Some(951_868_800)),
        ("Thu, 30 Feb 2023 00:00:00 GMT", Some(1_677_715_200)),
        ("Mon, 01 Jan 2024 24:00:00 GMT", Some(1_704_153_600)),
        ("Mon, 01 Jan 2024 24:00:01 GMT", None),
        ("Mon, 01 Jan 2024 24:01:00 GMT", None),
        ("Mon, 01 Jan 2024 25:00:00 GMT", None),
        ("Mon, 32 Jan 2024 00:00:00 GMT", None),
        ("Sun, 06 Nov 49 00:00:00 GMT", Some(2_519_769_600)),
        ("Sun, 06 Nov 50 00:00:00 GMT", Some(-604_454_400)),
        ("soon", None),
    ] {
        assert_eq!(super::http::http_date(text), expected, "{text}");
    }
}
