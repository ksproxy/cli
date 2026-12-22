//! src/text.js: short forms of text and sizes, and text that is safe on a terminal.

use crate::js;

/// The text, or its first `max - 1` UTF-16 units and `…` when it is longer than `max`.
pub fn clip(text: &str, max: usize) -> String {
    if js::len(text) <= max {
        return text.to_owned();
    }
    format!("{}…", js::slice(text, 0, Some(max as i64 - 1)))
}

/// A number of bytes in a short form: 900 B, 1.5 KiB, 9.4 MiB. One decimal below 10 (none when it is 0), none from
/// 10 up; GiB however large it is.
pub fn size_text(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let rounded = |value: f64| {
        let text = if value < 10.0 {
            js::to_fixed1(value)
        } else {
            format!("{}", (value + 0.5).floor())
        };
        text.strip_suffix(".0").unwrap_or(&text).to_owned()
    };
    let mut value = bytes as f64 / 1024.0;
    let mut unit = "KiB";
    for next in ["MiB", "GiB"] {
        if rounded(value).parse::<f64>().is_ok_and(|shown| shown < 1024.0) {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    format!("{} {unit}", rounded(value))
}

/// The text with each character that could change what a terminal shows written as `\uXXXX`.
pub fn sanitize_for_terminal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\0'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;

    #[test]
    fn clip_answers_as_node() {
        answers::check("text", "clip", |a| {
            Ok(clip(
                a[0].as_str().ok_or("not text")?,
                a[1].as_u64().ok_or("no max")? as usize,
            )
            .into())
        });
    }

    #[test]
    fn size_text_answers_as_node() {
        answers::check("text", "sizeText", |a| {
            Ok(size_text(a[0].as_u64().ok_or("no bytes")?).into())
        });
    }

    // test/audit.test.js: clip
    #[test]
    fn clip_keeps_the_length() {
        assert_eq!(clip(&"x".repeat(1000), 64), format!("{}…", "x".repeat(63)));
        assert_eq!(clip("abc", 0), "ab…");
        assert_eq!(clip("a😀b", 3), "a\u{fffd}…");
    }

    // test/cut-help.test.js: sizeText
    #[test]
    fn size_text_gives_one_decimal_below_10_and_none_from_10_up() {
        const KIB: u64 = 1024;
        for (bytes, text) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1 KiB"),
            (1536, "1.5 KiB"),
            (10 * KIB - 1, "10 KiB"),
            (256 * KIB, "256 KiB"),
            (288 * KIB, "288 KiB"),
            (9_856_614, "9.4 MiB"),
            (3 * KIB.pow(3), "3 GiB"),
            (5 * KIB.pow(4), "5120 GiB"),
            (KIB * KIB - 10, "1 MiB"),
            (KIB * KIB + 100 * KIB, "1.1 MiB"),
            (1280, "1.3 KiB"),
            (KIB * KIB - 512, "1 MiB"),
        ] {
            assert_eq!(size_text(bytes), text, "{bytes}");
        }
    }

    // test/audit.test.js: the two tests of sanitizeForTerminal
    #[test]
    fn sanitize_escapes_bidi_marks_zero_width_characters_and_the_bom() {
        assert_eq!(sanitize_for_terminal("a\u{1b}b\u{202e}c"), "a\\u001bb\\u202ec");
        assert_eq!(sanitize_for_terminal("plain text é 😀"), "plain text é 😀");
        let unsafe_chars = [
            '\0', '\n', '\u{1f}', '\u{7f}', '\u{9f}', '\u{61c}', '\u{200b}', '\u{200f}', '\u{2028}', '\u{2029}',
            '\u{202a}', '\u{202e}', '\u{2060}', '\u{2064}', '\u{2066}', '\u{2069}', '\u{feff}',
        ];
        for c in unsafe_chars {
            assert_eq!(sanitize_for_terminal(&c.to_string()), format!("\\u{:04x}", c as u32));
        }
        for c in [
            ' ', '~', '\u{a0}', '\u{61b}', '\u{200a}', '\u{2010}', '\u{202f}', '\u{205f}', '\u{2065}', '\u{206a}',
        ] {
            assert_eq!(sanitize_for_terminal(&c.to_string()), c.to_string());
        }
    }
}
