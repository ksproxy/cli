//! The last lines of a server's stderr, for the owner's terminal only (`stderrLines`).

use super::text::clean_line;
use ksp_base::http::hide::hide_secrets;
use ksp_base::js;

/// The shortest piece of a cut hidden text that is taken away.
const CUT_PIECE: usize = 4;

/// Without the piece at one end that is a cut hidden text: at the start one that ends a hidden text, at the end one
/// that starts it. The longest such piece goes.
fn drop_cut(text: &str, hidden: &[String], at_start: bool) -> String {
    let units = js::Units::new(text);
    let values: Vec<js::Units> = hidden.iter().map(|value| js::Units::new(value)).collect();
    let longest = values.iter().map(js::Units::len).max().unwrap_or(0);
    let mut size = units.len().min(longest.saturating_sub(1));
    while size >= CUT_PIECE {
        let piece = if at_start {
            units.slice(0, size)
        } else {
            units.slice(units.len() - size, units.len())
        };
        let cut = values.iter().any(|value| {
            let all = value.slice(0, value.len());
            value.len() > size
                && if at_start {
                    all.ends_with(piece)
                } else {
                    all.starts_with(piece)
                }
        });
        if cut {
            return if at_start {
                units.text(size, units.len())
            } else {
                units.text(0, units.len() - size)
            };
        }
        size -= 1;
    }
    text.to_owned()
}

/// A text cleaned line by line, its line ends kept: a carriage return and a newline are one line end.
fn clean_lines(text: &str) -> String {
    let lines = text
        .split('\n')
        .map(|line| clean_line(line.strip_suffix('\r').unwrap_or(line)));
    lines.collect::<Vec<_>>().join("\n")
}

/// The last `count` lines. The replacement characters at the very start and end, of a character that was cut in two,
/// are left out. Every hidden text is hidden in the whole text, the whole is cleaned and hidden again, then a cut one is
/// dropped at the start, where the ring may have cut it, and at the end, where the server may still be writing it.
pub(crate) fn stderr_lines(text: &str, hidden: &[String], count: usize) -> Vec<String> {
    let mut forms: Vec<String> = hidden.to_vec();
    forms.extend(hidden.iter().map(|value| clean_lines(value)));
    let text = text.trim_matches('\u{fffd}');
    let cleaned = hide_secrets(&clean_lines(&hide_secrets(text, hidden, false)), &forms, false);
    let kept = drop_cut(&drop_cut(&cleaned, &forms, true), &forms, false);
    // Single lines of a value are hidden only now: hidden before, they would keep a cut value from being known.
    let shown = hide_secrets(&kept, &forms, true);
    let lines: Vec<&str> = shown.split('\n').filter(|line| !js::trim(line).is_empty()).collect();
    let from = lines.len().saturating_sub(count);
    lines.into_iter().skip(from).map(str::to_owned).collect()
}
