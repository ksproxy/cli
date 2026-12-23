//! The texts of a server as ksproxy shows them.

use super::outcome::End;
use ksp_base::http::hide::hide_secrets;
use ksp_base::js;

const ESC: char = '\u{1b}';

/// The line without terminal escape sequences (`ESCAPES`).
fn without_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(ESC) {
        out.push_str(before);
        rest = after_escape(after);
    }
    out.push_str(rest);
    out
}

/// What follows the sequence that an ESC begins.
fn after_escape(text: &str) -> &str {
    if let Some(body) = text.strip_prefix('[') {
        // CSI: parameters, then intermediates, then one final character.
        let body = body
            .trim_start_matches(|c| ('0'..='?').contains(&c))
            .trim_start_matches(|c| (' '..='/').contains(&c));
        if let Some(rest) = body.strip_prefix(|c| ('@'..='~').contains(&c)) {
            return rest;
        }
    }
    if let Some(body) = text.strip_prefix(']') {
        // OSC: up to BEL, or ESC \, or the next ESC.
        let rest = body.trim_start_matches(|c| c != '\u{7}' && c != ESC);
        return rest
            .strip_prefix('\u{7}')
            .or_else(|| rest.strip_prefix("\u{1b}\\"))
            .unwrap_or(rest);
    }
    text.strip_prefix(|c| ('@'..='_').contains(&c)).unwrap_or(text)
}

/// One line of the server's text without terminal escapes, control characters or direction marks; a tab is a space.
pub fn clean_line(text: &str) -> String {
    let control = |c: char| matches!(c, '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    without_escapes(text).replace('\t', " ").replace(control, "")
}

/// A text of the server as ksproxy may show it, at most `max` units: every hidden text hidden, then cleaned, hidden
/// again (cleaning can join the pieces of one), and only then clipped.
pub fn shown_text(text: &str, hidden: &[String], max: usize, clean: impl Fn(&str) -> String) -> String {
    let whole = hide_secrets(&clean(&hide_secrets(text, hidden, false)), hidden, true);
    if js::len(&whole) <= max {
        return whole;
    }
    format!("{}…", js::slice(&whole, 0, Some(max as i64 - 1)))
}

/// How the end of a server reads.
pub fn end_text(end: &End) -> String {
    match end {
        End {
            signal: Some(signal), ..
        } => format!("the MCP server stopped (signal {signal})"),
        End { code: Some(code), .. } => format!("the MCP server stopped (exit {code})"),
        End { .. } => "the connection to the MCP server was closed".to_owned(),
    }
}
