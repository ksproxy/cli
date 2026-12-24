//! src/start-screen/view.js: the rows of the screen, from the state and the size of the terminal: pure. Every row is at
//! most `columns` places wide. The only codes in them are REVERSE, the colours of a status, KEY, QUIT_KEY, DIM and
//! RESET, which `term` lets through.

use ksp_base::audit::status_color;
use ksp_base::js::{self, Units};

use crate::places::sign_places;
use crate::state::{Focus, Mode, State, Target, summary_of};

pub const REVERSE: &str = "\u{1b}[7m";
pub const RESET: &str = "\u{1b}[0m";
// The screen behind a box, with colour.
const DIM: &str = "\u{1b}[2m";
// A key of the keys bar in bold cyan, the key that quits in bold red.
const KEY_CODE: &str = "1;36";
const QUIT_CODE: &str = "1;31";
pub const KEY: &str = "\u{1b}[1;36m";
pub const QUIT_KEY: &str = "\u{1b}[1;31m";
pub const BAR_TABLE: &str = " ↑↓ select  r reconnect  v view  c connect  tab switch  t hide table  q quit";
pub const BAR_TABLE_SECRET: &str =
    " ↑↓ select  r reconnect  s secret  v view  c connect  tab switch  t hide table  q quit";
pub const BAR_LOG: &str = " ↑↓ select  v view  / search  g id  f follow  c connect  tab switch  t hide table  q quit";
pub const BAR_BOX: &str = " ↑↓ PgUp PgDn scroll · v or Esc close";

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
// The box of the key v is at most BOX_WIDTH wide. A smaller screen than these shows no box.
const BOX_WIDTH: usize = 100;
const BOX_MIN_COLUMNS: usize = 20;
const BOX_MIN_ROWS: usize = 5;
// The keys in the bottom line of a box: the first that fits, and the last fits the narrowest box. Only a text longer than
// the box is scrolled.
const SCROLL_KEYS: [&str; 3] = [
    "↑↓ PgUp PgDn scroll · v or Esc close",
    "↑↓ scroll · v or Esc close",
    CLOSE_KEYS,
];
const CLOSE_KEYS: &str = "v or Esc close";
// The emoji form selector: some terminals draw the sign before it two places wide, which would move the edge of a box.
const EMOJI_FORM: char = '\u{fe0f}';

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

// The keys of the bar of a box, which words them in one line, each as its place and length in UTF-16 units.
fn box_keys_in(bar: &str) -> Vec<(usize, usize, bool)> {
    let word = |sign: Option<char>| sign.is_some_and(|sign| sign.is_ascii_alphanumeric() || sign == '_');
    let mut keys = Vec::new();
    let mut skip = 0;
    for (at, _) in bar.char_indices() {
        if at < skip {
            continue;
        }
        let rest = bar.get(at..).unwrap_or_default();
        let before = bar.get(..at).unwrap_or_default();
        let alone = !word(before.chars().next_back()) && !word(rest.chars().nth(1));
        let key = ["↑↓", "PgUp", "PgDn", "v", "Esc"]
            .into_iter()
            .find(|key| rest.starts_with(key) && (*key != "v" || alone));
        if let Some(key) = key {
            keys.push((js::len(before), js::len(key), false));
            skip = at + key.len();
        }
    }
    keys
}

// A keys bar, or its short form, cut to the width. With colour, each key that `keys` finds is painted when the cut left
// the whole key: from the last to the first, so that the codes of one do not move the place of the next.
fn key_bar(full: &str, columns: usize, color: bool, keys: fn(&str) -> Vec<(usize, usize, bool)>) -> String {
    let bar = if places_in(full) <= columns {
        full.to_owned()
    } else {
        short_bar(full)
    };
    let text = fit(&bar, columns as i64);
    if !color {
        return text;
    }
    keys(&bar).iter().rev().fold(text, |out, &(at, len, quits)| {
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
    let boxed = matches!(s.mode, Some(Mode::Box { .. }));
    let bar = match &s.mode {
        Some(Mode::Box { keys, .. }) => keys.as_deref().unwrap_or(BAR_BOX),
        _ if s.focus != Focus::Table => BAR_LOG,
        _ if s.can_secret.is_some_and(|can| can(s)) => BAR_TABLE_SECRET,
        _ => BAR_TABLE,
    };
    let held = s.mode.as_ref().and_then(Mode::bottom).map(str::to_owned);
    let held = held.or_else(|| (!s.note.is_empty()).then(|| format!(" {}", s.note)));
    out.push(match held {
        Some(held) => fit(&held, wide),
        None => key_bar(bar, columns, s.color, if boxed { box_keys_in } else { keys_in }),
    });
    out.truncate(rows);
    out
}

fn box_width(columns: usize) -> usize {
    columns.min(BOX_WIDTH)
}

fn box_fits(size: Size) -> bool {
    size.columns >= BOX_MIN_COLUMNS && size.rows >= BOX_MIN_ROWS
}

/// The places of the text in a row of a box of a screen of `columns` columns.
pub fn box_inner(columns: usize) -> i64 {
    box_width(columns) as i64 - 4
}

/// The rows of text that a box of a screen of `rows` rows has at most.
pub fn box_room(rows: usize) -> usize {
    rows.saturating_sub(4).max(1)
}

/// The first line shown: not before the first one, and not so far that the box ends below the last one.
pub fn box_scroll(scroll: i64, total: usize, rows: usize) -> usize {
    let last = total as i64 - box_room(rows) as i64;
    usize::try_from(scroll.min(last)).unwrap_or(0)
}

/// The words for the keys of a box whose text has `total` lines, as its bottom line and the keys bar say them. A screen
/// too small for a box scrolls nothing that shows.
pub fn box_keys(total: usize, size: Size) -> &'static str {
    let scrolls = box_fits(size) && total > box_room(size.rows);
    let room = box_width(size.columns) as i64 - 5;
    SCROLL_KEYS
        .into_iter()
        .filter(|_| scrolls)
        .find(|keys| places_in(keys) as i64 <= room)
        .unwrap_or(CLOSE_KEYS)
}

// The bar in the right edge of a box: █ on the part of the text in view, ░ on the rest, always at least one █. It touches
// the bottom only when the last line is in view, and with three rows or more the top only when the first one is; a bar of
// two rows shows the top until the end, and a bar of one row is █. `total` is more than `room`.
fn scroll_bar(total: usize, start: usize, room: usize) -> Vec<char> {
    let part = ((room * room) as f64 / total as f64).round() as usize;
    let size = part.min(room.saturating_sub(2)).max(1);
    let last = total - room;
    let at = if start == last {
        room - size
    } else if start > 0 && room.saturating_sub(size) > 1 {
        let at = (start as f64 / last as f64 * (room - size) as f64).round() as usize;
        at.min(room - size - 1).max(1)
    } else {
        0
    };
    (0..room)
        .map(|i| if i >= at && i < at + size { '█' } else { '░' })
        .collect()
}

// The text without its first `places` places; a wide sign that stands on that edge is a blank after it.
fn skip(text: &str, places: usize) -> String {
    let mut at = 0;
    let mut out = String::new();
    for sign in text.chars() {
        let size = sign_places(sign);
        if at >= places && (!out.is_empty() || size > 0) {
            out.push(sign);
        } else {
            at += size;
            if at > places {
                out += &" ".repeat(at - places);
            }
        }
    }
    out
}

fn dim(text: &str) -> String {
    if js::trim(text).is_empty() {
        text.to_owned()
    } else {
        format!("{DIM}{text}{RESET}")
    }
}

/// The line without its colour codes, ESC [ digits and semicolons m.
pub(crate) fn without_colour(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((before, after)) = rest.split_once("\u{1b}[") {
        out += before;
        let end = after.find(|sign: char| !sign.is_ascii_digit() && sign != ';');
        match end.and_then(|at| after.get(at..)?.strip_prefix('m')) {
            Some(next) => rest = next,
            None => {
                out += "\u{1b}[";
                rest = after;
            }
        }
    }
    out + rest
}

/// A box in the middle of the screen, over the rows of `base`: the title in its top line, the keys in its bottom line,
/// the text of `lines` (cut to `box_inner` by `wrap_text`) scrolled by `scroll` rows, and, when the text is longer than
/// the box, a bar in its right edge and the lines in view in the top line. The first and the last row of the screen, the
/// header and the keys bar, stay in sight. With `color` the screen behind is dimmed. A screen too small for a box is
/// `base` as it is.
pub fn box_over(base: &[String], title: &str, lines: &[String], scroll: i64, size: Size, color: bool) -> Vec<String> {
    let Size { columns, rows } = size;
    if !box_fits(size) {
        return base.iter().take(rows).cloned().collect();
    }
    let width = box_width(columns);
    let height = (rows - 2).min(lines.len() + 2);
    let room = height - 2;
    let start = box_scroll(scroll, lines.len(), rows);
    let scrolls = lines.len() > room;
    let bar = if scrolls {
        scroll_bar(lines.len(), start, room)
    } else {
        Vec::new()
    };
    let mut count = if scrolls {
        format!(" {}-{} of {} ─", start + 1, start + room, lines.len())
    } else {
        String::new()
    };
    if places_in(&count) > width - 7 {
        count.clear();
    }
    let name = title.replace(EMOJI_FORM, "");
    let heading = if name.is_empty() {
        String::new()
    } else {
        let taken = places_in(&count) + usize::from(!count.is_empty());
        fit(&format!(" {name} "), width as i64 - 3 - taken as i64)
    };
    let keys = format!(" {} ", box_keys(lines.len(), size));
    let inner = box_inner(columns);
    let rule = |taken: usize| "─".repeat((width - 3).saturating_sub(taken));
    let top_rule = rule(places_in(&heading) + places_in(&count));
    let mut framed = vec![format!("╭─{heading}{top_rule}{count}╮")];
    let inside = lines.iter().skip(start).take(room).enumerate();
    framed.extend(inside.map(|(i, line)| {
        let text = cut_pad(&line.replace(EMOJI_FORM, ""), inner);
        format!("│ {text}{}│", bar.get(i).copied().unwrap_or(' '))
    }));
    framed.push(format!("╰─{keys}{}╯", rule(places_in(&keys))));
    let left = (columns - width) / 2;
    let behind: Vec<String> = base
        .iter()
        .map(|line| without_colour(line).replace(EMOJI_FORM, ""))
        .collect();
    let mut out: Vec<String> = if color {
        behind.iter().map(|line| dim(line)).collect()
    } else {
        base.to_vec()
    };
    let top = 1 + (rows - 2 - height) / 2;
    for (i, line) in framed.into_iter().enumerate() {
        if out.len() <= top + i {
            out.resize(top + i + 1, String::new());
        }
        let under = behind.get(top + i).map_or("", String::as_str);
        let (before, after) = if color {
            let right = (columns - left - width) as i64;
            (
                dim(&cut_pad(under, left as i64)),
                dim(&cut_pad(&skip(under, left + width), right)),
            )
        } else {
            (" ".repeat(left), String::new())
        };
        if let Some(row) = out.get_mut(top + i) {
            *row = format!("{before}{line}{after}");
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
