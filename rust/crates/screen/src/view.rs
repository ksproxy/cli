//! src/start-screen/view.js: the rows of the screen, from the state and the size of the terminal: pure. Every row is at
//! most `columns` places wide. The only codes in them are REVERSE, the colours of a status, KEY, QUIT_KEY and RESET,
//! which `term` lets through.

use ksp_base::audit::status_color;
use ksp_base::js::{self, Units};

use crate::places::sign_places;
use crate::state::{Focus, Mode, State, Target, summary_of};

pub const REVERSE: &str = "\u{1b}[7m";
pub const RESET: &str = "\u{1b}[0m";
// A key of the keys bar in bold cyan, the key that quits in bold red.
const KEY_CODE: &str = "1;36";
const QUIT_CODE: &str = "1;31";
pub const KEY: &str = "\u{1b}[1;36m";
pub const QUIT_KEY: &str = "\u{1b}[1;31m";
pub const BAR_TABLE: &str = " ↑↓ select  r reconnect  v view  c connect  tab switch  t hide table  q quit";
pub const BAR_TABLE_SECRET: &str =
    " ↑↓ select  r reconnect  s secret  v view  c connect  tab switch  t hide table  q quit";
pub const BAR_LOG: &str = " ↑↓ select  v view  / search  g id  f follow  c connect  tab switch  t hide table  q quit";
pub const BAR_BOX: &str = " ↑↓ scroll  v hide  esc hide";

/// The size of the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub rows: usize,
}

const GAP: &str = "  ";
const MAX_NAME: usize = 40;
const MAX_DESCRIPTION: usize = 40;
const STATUS_WIDTH: usize = 8;
const BOX_WIDTH: usize = 100;

pub fn places_in(text: &str) -> usize {
    text.chars().map(sign_places).sum()
}

// The first signs of the text that take at most `max` places.
fn head(text: &str, max: usize) -> &str {
    let mut places = 0;
    for (at, sign) in text.char_indices() {
        places += sign_places(sign);
        if places > max {
            return text.get(..at).unwrap_or_default();
        }
    }
    text
}

/// The text cut to `max` places, with an ellipsis in its last place when it was cut; a text that fits stays whole.
pub fn fit(text: &str, max: i64) -> String {
    let Ok(max @ 1..) = usize::try_from(max) else {
        return String::new();
    };
    if places_in(text) <= max {
        return text.to_owned();
    }
    format!("{}…", head(text, max - 1))
}

fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(places_in(text))))
}

// The text cut to `width` places, with no ellipsis, and padded with spaces to that width. A width below 0 keeps no sign,
// not one of no place either.
fn cut_pad(text: &str, width: i64) -> String {
    usize::try_from(width).map_or_else(|_| String::new(), |width| pad(head(text, width), width))
}

fn reverse(text: &str) -> String {
    format!("{REVERSE}{text}{RESET}")
}

// The word at [at, at + len) of an already cut text, in UTF-16 units, in the colour code, when the cut left the whole
// word.
fn paint_word(text: &str, at: usize, len: usize, code: &str) -> String {
    let units = js::len(text);
    let kept = if text.ends_with('…') { units - 1 } else { units };
    if at + len > kept {
        return text.to_owned();
    }
    let part = |from: usize, to: usize| js::slice(text, from as i64, Some(to as i64));
    format!(
        "{}\u{1b}[{code}m{}{RESET}{}",
        part(0, at),
        part(at, at + len),
        part(at + len, units)
    )
}

// The short form of a keys bar, for a window too narrow for all of it: every key stays, with fewer words.
fn short_bar(bar: &str) -> String {
    bar.replacen("↑↓ select", "↑↓", 1)
        .replacen("t hide table", "t table", 1)
}

// The keys of a bar, each as its place and length in UTF-16 units: what stands after the first space of the bar, or
// after two spaces.
fn keys_in(bar: &str) -> Vec<(usize, usize, bool)> {
    let units = Units::new(bar);
    let mut keys = Vec::new();
    let mut at = 0;
    let space = |at: usize| units.at(at) == Some(u16::from(b' '));
    let in_word = |at: usize| {
        let unit = units.at(at);
        unit.is_some_and(|unit| !char::from_u32(u32::from(unit)).is_some_and(js::is_space))
    };
    while at < units.len() {
        let starts = (at == 1 && space(0)) || (at >= 2 && space(at - 1) && space(at - 2));
        if !starts || !in_word(at) {
            at += 1;
            continue;
        }
        let from = at;
        while in_word(at) {
            at += 1;
        }
        keys.push((from, at - from, units.text(from, at) == "q"));
    }
    keys
}

// A keys bar, or its short form, cut to the width. With colour, the key that starts each of its parts is painted when
// the cut left the whole key: from the last to the first, so that the codes of one do not move the place of the next.
fn key_bar(full: &str, columns: usize, color: bool) -> String {
    let bar = if places_in(full) <= columns {
        full.to_owned()
    } else {
        short_bar(full)
    };
    let text = fit(&bar, columns as i64);
    if !color {
        return text;
    }
    keys_in(&bar).iter().rev().fold(text, |out, &(at, len, quits)| {
        paint_word(&out, at, len, if quits { QUIT_CODE } else { KEY_CODE })
    })
}

// The text with every place of `needle` (any case) in reverse video.
fn highlight(text: &str, needle: &str) -> String {
    let low = js::lower(text);
    let find = js::lower(needle);
    // A change of case that changes the length would move the places: such a row is shown without the highlight.
    if js::len(&low) != js::len(text) {
        return text.to_owned();
    }
    let (units, low) = (Units::new(text), Units::new(&low));
    let length = js::len(&find);
    let mut out = String::new();
    let mut from = 0;
    while let Some(at) = low.index_of(&find, from).filter(|_| length > 0) {
        out += &units.text(from, at);
        out += &reverse(&units.text(at, at + length));
        from = at + length;
    }
    out + &units.text(from, units.len())
}

// The width of a column: at least `least` places, as wide as its longest text.
fn width_of<'a>(least: usize, texts: impl Iterator<Item = &'a str>) -> usize {
    texts.map(places_in).fold(least, usize::max)
}

/// The table: its header and one row per target. The columns are as wide as their longest text (the name and the
/// description at most 40), the last column is never padded. `selected` is -1 for none.
pub fn table_lines(targets: &[Target], selected: i64, columns: usize, color: bool) -> Vec<String> {
    let kind = width_of(4, targets.iter().map(|t| &*t.kind));
    let name = MAX_NAME.min(width_of(4, targets.iter().map(|t| &*t.name)));
    let description = MAX_DESCRIPTION.min(width_of(11, targets.iter().map(|t| &*t.description)));
    let with_description = targets.iter().any(|t| !t.description.is_empty());
    let line = |marker: char, k: &str, status: &str, n: &str, d: &str, last: &str| {
        let middle = if with_description {
            format!("{}{GAP}", pad(&fit(d, description as i64), description))
        } else {
            String::new()
        };
        let row = format!(
            "{marker}{}{GAP}{}{GAP}{}{GAP}{middle}{last}",
            pad(k, kind),
            pad(status, STATUS_WIDTH),
            pad(&fit(n, name as i64), name)
        );
        fit(js::trim_end(&row), columns as i64)
    };
    let mut lines = vec![line(' ', "KIND", "STATUS", "NAME", "DESCRIPTION", "ALLOWED")];
    for (i, t) in targets.iter().enumerate() {
        let chosen = i64::try_from(i) == Ok(selected);
        let status = t.status.unwrap_or_default();
        let last = if t.text.is_empty() { &t.count } else { &t.text };
        let marker = if chosen { '>' } else { ' ' };
        let text = line(marker, &t.kind, status, &t.name, &t.description, last);
        let code = t.status.filter(|_| color).and_then(status_color);
        lines.push(match code {
            _ if chosen => reverse(&text),
            Some(code) => paint_word(&text, 1 + kind + GAP.len(), js::len(status), code),
            None => text,
        });
    }
    lines
}

/// The whole screen as rows. What is not given (no terminal size) is the caller's concern: columns and rows are positive.
pub fn screen_lines(s: &mut State, size: Size) -> Vec<String> {
    let Size { columns, rows } = size;
    let wide = columns as i64;
    let mut out = Vec::new();
    let states = summary_of(&s.targets);
    out.push(fit(&format!(" ksproxy  {}  running  {states}", s.label), wide));
    if !s.hide_table && !s.targets.is_empty() {
        // The table never takes more than half of the rows: the others are one line, and the window follows the
        // selection.
        let count = s.targets.len();
        let room = 2.max(rows.saturating_sub(4) / 2);
        let shown = if count > room { room - 1 } else { count };
        let first = (s.table_sel + 1).saturating_sub(shown).min(count - shown);
        let window = s.targets.get(first..first + shown).unwrap_or_default();
        let selected = if s.focus == Focus::Table {
            s.table_sel as i64 - first as i64
        } else {
            -1
        };
        out.extend(table_lines(window, selected, columns, s.color));
        if shown < count {
            out.push(fit(&format!("   … {} more targets", count - shown), wide));
        }
    }
    out.push("─".repeat(columns));
    let height = rows.saturating_sub(out.len() + 2).max(1);
    let (list, top, at) = s.window_for(height);
    for (place, &index) in list.iter().enumerate().skip(top).take(height) {
        let Some(row) = s.rows.get(index) else {
            continue;
        };
        let marked = s.focus == Focus::Log && at == Some(place);
        if marked {
            let rest = js::slice(&row.text, 1, None);
            out.push(reverse(&fit(&format!(">{rest}"), wide)));
            continue;
        }
        let text = fit(&row.text, wide);
        out.push(match &row.paint {
            _ if !s.search.is_empty() => highlight(&text, &s.search),
            Some(paint) if s.color => paint_word(&text, paint.at, paint.len, &paint.code),
            _ => text,
        });
    }
    while out.len() + 2 < rows {
        out.push(String::new());
    }
    let right = format!(" {}", s.divider_text());
    let left = "─".repeat(columns.saturating_sub(places_in(&right)));
    out.push(format!("{left}{}", fit(&right, wide)));
    let bar = match &s.mode {
        Some(Mode::Box { .. }) => BAR_BOX,
        _ if s.focus != Focus::Table => BAR_LOG,
        _ if s.can_secret.is_some_and(|can| can(s)) => BAR_TABLE_SECRET,
        _ => BAR_TABLE,
    };
    let held = s.mode.as_ref().and_then(Mode::bottom).map(str::to_owned);
    let held = held.or_else(|| (!s.note.is_empty()).then(|| format!(" {}", s.note)));
    out.push(match held {
        Some(held) => fit(&held, wide),
        None => key_bar(bar, columns, s.color),
    });
    out.truncate(rows);
    out
}

// `list.slice(from, to)` of JavaScript, where a `to` below 0 counts from the end.
fn slice_of(list: &[String], from: i64, to: i64) -> &[String] {
    let length = list.len() as i64;
    let place = |at: i64| (if at < 0 { length + at } else { at }).clamp(0, length) as usize;
    list.get(place(from)..place(to)).unwrap_or_default()
}

/// A box in the middle of the screen: a title and lines (already cut to the room by `wrap_text`), scrolled by `scroll`
/// rows. The first and the last row, the header and the keys bar, stay in sight.
pub fn box_over(base: &[String], title: &str, lines: &[String], scroll: i64, size: Size) -> Vec<String> {
    let Size { columns, rows } = size;
    let width = columns.min(BOX_WIDTH);
    let inner = width as i64 - 4;
    let (count, tall) = (lines.len() as i64, rows as i64);
    let height = (tall - 2).min(count + 2);
    let room = height - 2;
    let start = scroll.min((count - room).max(0)).max(0);
    let left = " ".repeat((columns - width) / 2);
    let between = width.saturating_sub(2);
    let heading = fit(&format!(" {title} "), width as i64 - 2);
    let rule = "─".repeat(between.saturating_sub(places_in(&heading)));
    let mut framed = vec![format!("{left}┌{heading}{rule}┐")];
    let inside = slice_of(lines, start, start + room).iter();
    framed.extend(inside.map(|line| format!("{left}│ {} │", cut_pad(line, inner))));
    framed.push(format!("{left}└{}┘", "─".repeat(between)));
    let mut out = base.to_vec();
    let top = (1 + (tall - 2 - height).div_euclid(2)).max(0) as usize;
    for (i, line) in framed.into_iter().enumerate() {
        if out.len() <= top + i {
            out.resize(top + i + 1, String::new());
        }
        if let Some(row) = out.get_mut(top + i) {
            *row = line;
        }
    }
    out.truncate(rows);
    out
}

/// The text cut into lines of at most `width` places, at the signs, keeping each line of the text.
pub fn wrap_text(text: &str, width: i64) -> Vec<String> {
    let mut lines = Vec::new();
    for part in text.split('\n') {
        let mut line = String::new();
        let mut places = 0;
        for sign in part.chars() {
            let size = sign_places(sign) as i64;
            if places + size > width {
                lines.push(std::mem::take(&mut line));
                places = 0;
            }
            line.push(sign);
            places += size;
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests;
