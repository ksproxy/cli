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

/// Run by the test below, fourteen hours ahead of UTC.
#[test]
fn helper_with_a_date_without_a_zone() {
    if std::env::var_os("KSP_DATE_HELPER").is_some() {
        println!("read {:?}", super::http::http_date("Sun Nov  6 08:49:37 1994"));
    }
}

// The one form of an HTTP date that names no zone: `Date.parse` reads it as local time.
#[test]
#[allow(clippy::disallowed_methods)]
fn an_http_date_without_a_zone_is_local_time_as_in_node() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "client::tests::helper_with_a_date_without_a_zone",
            "--exact",
            "--nocapture",
        ])
        .env("KSP_DATE_HELPER", "1")
        .env("TZ", "Etc/GMT-14")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let want = format!("read Some({})", 784_111_777 - 14 * 3600);
    assert!(text.contains(&want), "{text}");
}

/// What is on the way to the writer.
fn written(lines: &mut tokio::sync::mpsc::UnboundedReceiver<super::session::Write>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(super::session::Write::Line(line)) = lines.try_recv() {
        out.push(line);
    }
    out
}

#[tokio::test]
async fn an_answer_counts_for_a_request_that_was_sent_and_with_a_whole_number_as_its_id() {
    use super::session::{RequestOptions, Session};
    let (out, mut lines) = tokio::sync::mpsc::unbounded_channel();
    let session = Session::new(out, None);
    let answer = |id: Value, text: &str| json!({ "jsonrpc": "2.0", "id": id, "result": { "said": text } });
    let said = |outcome: Outcome| match outcome {
        Outcome::Result { result, .. } => result["said"].clone(),
        other => panic!("{other:?}"),
    };
    let first = session.request("one", json!({}), RequestOptions::default());
    let second = session.request("two", json!({}), RequestOptions::default());
    let server = async {
        tokio::task::yield_now().await;
        assert_eq!(written(&mut lines).len(), 1, "the second waits its turn");
        // Neither an id as a text, nor the id of a request that was not sent.
        session.receive(&answer(json!("1"), "as a text"), 10);
        session.receive(&answer(json!(2), "too early"), 10);
        session.receive(&answer(json!(1), "one"), 10);
        assert_eq!(written(&mut lines).len(), 1);
        session.receive(&answer(json!(2), "two"), 10);
    };
    let (first, second, ()) = tokio::join!(biased; first, second, server);
    assert_eq!((said(first), said(second)), (json!("one"), json!("two")));
}

#[test]
fn a_line_of_the_limit_is_read_and_one_byte_more_is_left_out() {
    let mut lines = super::lines::Lines::new(4);
    let (mut read, mut skipped) = (Vec::new(), 0);
    lines.push(b"abcd\nabcde\nab\n", |line| read.push(line.to_vec()), || skipped += 1);
    assert_eq!((read, skipped), (vec![b"abcd".to_vec(), b"ab".to_vec()], 1));
}

#[test]
fn what_debug_shows_of_an_outcome_a_report_and_a_failed_connect_holds_no_text_of_the_server() {
    let secret = "t0ken-of-the-server-9f3c";
    let outcomes = [
        Outcome::Result {
            result: json!({ "said": secret }),
            truncated: false,
            bytes: 1,
        },
        Outcome::Rpc {
            code: None,
            message: secret.to_owned(),
        },
        Outcome::Unreachable {
            reason: Some(secret.to_owned()),
            not_sent: false,
        },
        Outcome::TimedOut,
        Outcome::Http(HttpError::default()),
        Outcome::CutOff,
        Outcome::Ended(End::default()),
        Outcome::InputRequired,
        Outcome::TooLarge,
        Outcome::NotJson,
    ];
    assert!(!format!("{outcomes:?}").contains(secret));
    let report = Report {
        step: "tools/call".to_owned(),
        tool: Some(secret.to_owned()),
        again: None,
        status: None,
        ms: 1,
        outcome: ReportKind::Answered,
    };
    assert!(!format!("{report:?}").contains(secret));
    let failed = ConnectError::new(secret);
    assert!(!format!("{failed:?}").contains(secret));
}
