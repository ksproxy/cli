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
