//! src/start-screen/view.js: the rows of the screen, from the state and the size of the terminal: pure. Every row is at
//! most `columns` places wide. The only codes in them are REVERSE, the colours of a status, KEY, QUIT_KEY, DIM and
//! RESET, which `term` lets through.

use ksp_base::audit::status_color;
use ksp_base::js::{self, Units};

use crate::places::sign_places;
use crate::state::{Focus, Mode, State, Target, count_status, summary_of};

pub const REVERSE: &str = "\u{1b}[7m";
pub const RESET: &str = "\u{1b}[0m";
// The screen behind a box and the hint of an input, with colour.
const DIM: &str = "\u{1b}[2m";
// A key of the keys bar in bold cyan, the key that quits in bold red.
const KEY_CODE: &str = "1;36";
const QUIT_CODE: &str = "1;31";
pub const KEY: &str = "\u{1b}[1;36m";
pub const QUIT_KEY: &str = "\u{1b}[1;31m";
pub const BAR_TABLE: &str = " ↑↓ select  v view  tab switch  t hide table  ? more  q quit";
pub const BAR_LOG: &str = " ↑↓ select  v view  / search  f follow  tab switch  t hide table  ? more  q quit";
pub const BAR_BOX: &str = " ↑↓ PgUp PgDn scroll · v or Esc close";

/// The size of the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub rows: usize,
}

// The logo of a kind in the list of targets, by the label of the kind: a sign of ksproxy's own font, one place. Node
// takes each from its kind (the `glyph` of src/kinds/*/index.js, which names one of src/icons.js; PORT_GLYPH of
// src/audit.js for the ports of the owner); a test holds this table to them. `cmd` and the kinds that the owner defines
// have none.
const LOGOS_OF_KINDS: [(&str, &str); 17] = [
    ("cass", "\u{10000A}"),
    ("es", "\u{100004}"),
    ("fwd", "\u{100010}"),
    ("http", "\u{100003}"),
    ("kfk", "\u{10000E}"),
    ("kube", "\u{100001}"),
    ("loc", "\u{100002}"),
    ("mcp", "\u{10000F}"),
    ("mgo", "\u{10000D}"),
    ("mq", "\u{100005}"),
    ("ms", "\u{10000B}"),
    ("my", "\u{100007}"),
    ("ora", "\u{100009}"),
    ("pg", "\u{100006}"),
    ("rds", "\u{10000C}"),
    ("sqlt", "\u{100008}"),
    ("ssh", "\u{100000}"),
];
const GAP: &str = "  ";
const MAX_NAME: usize = 40;
const MAX_DESCRIPTION: usize = 40;
// The most rows of targets that the list shows at once.
const LIST_ROWS: usize = 10;
const STATUS_WIDTH: usize = 8;
// The box of the key v is always BOX_WIDTH wide with BOX_TEXT rows of text, less in a smaller window. Those of the key a
// and that of the key ? grow with their text: popup_width wide (that of a at least CONNECT_WIDTH) and as high as their
// lines. A smaller screen than these shows no box.
const BOX_WIDTH: usize = 72;
const BOX_TEXT: usize = 15;
pub const CONNECT_WIDTH: usize = 100;
const BOX_MIN_COLUMNS: usize = 20;
const BOX_MIN_ROWS: usize = 5;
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

// The short form of a keys bar, for a window too narrow for all of it: every key stays, with fewer words. A window too
// narrow for that too gets tab without switch.
fn short_bar(bar: &str, columns: usize) -> String {
    let short = bar
        .replacen("↑↓ select", "↑↓", 1)
        .replacen("t hide table", "t table", 1);
    if places_in(&short) <= columns {
        short
    } else {
        short.replacen("tab switch", "tab", 1)
    }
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
        let key = ["↑↓", "PgUp", "PgDn", "?", "a", "v", "Esc"]
            .into_iter()
            .find(|key| rest.starts_with(key) && (!matches!(*key, "a" | "v") || alone));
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
        short_bar(full, columns)
    };
    let text = fit(&bar, columns as i64);
    if !color {
        return text;
    }
    keys(&bar).iter().rev().fold(text, |out, &(at, len, quits)| {
        paint_word(&out, at, len, if quits { QUIT_CODE } else { KEY_CODE })
    })
}

// The bottom line of an input with its hint behind it, cut to the width, the hint dim with colour.
fn hinted(held: &str, hint: &str, columns: usize, color: bool) -> String {
    let line = fit(&format!("{held}{GAP} {hint}"), columns as i64);
    let from = js::len(held) + GAP.len() + 1;
    let length = js::len(&line);
    if !color || length <= from {
        return line;
    }
    let part = |start: usize, end: usize| js::slice(&line, start as i64, Some(end as i64));
    format!("{}{DIM}{}{RESET}", part(0, from), part(from, length))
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

// The kind of a row of the list: its logo, one blank place that a wide drawing of the glyph may cover, a space and the
// letters. A kind without a logo has a blank in its place.
fn kind_cell(label: &str) -> String {
    let logo = LOGOS_OF_KINDS.iter().find(|(kind, _)| *kind == label);
    format!("{}  {label}", logo.map_or(" ", |&(_, glyph)| glyph))
}

// The width of a column: at least `least` places, as wide as its longest text.
fn width_of<'a>(least: usize, texts: impl Iterator<Item = &'a str>) -> usize {
    texts.map(places_in).fold(least, usize::max)
}

/// The table: its header and one row per target. The columns are as wide as their longest text among `all`, the whole
/// list, of which `targets` may be the rows in view, so that they do not move while it scrolls (the name and the
/// description at most 40), the last column is never padded. With a bar (a sign for each target) the rows of the
/// targets are cut one place earlier and the sign stands in the last column, outside the reverse video of the selected
/// row. `selected` is -1 for none.
pub fn table_lines(
    targets: &[Target],
    selected: i64,
    columns: usize,
    color: bool,
    bar: Option<&[char]>,
    all: &[Target],
) -> Vec<String> {
    // Each sign takes one place (a test holds that), so no text of a cell is built for the width: the sign or the blank,
    // two spaces and the letters.
    let kind = all.iter().map(|t| 3 + places_in(&t.kind)).fold(4, usize::max);
    let name = MAX_NAME.min(width_of(4, all.iter().map(|t| &*t.name)));
    let description = MAX_DESCRIPTION.min(width_of(11, all.iter().map(|t| &*t.description)));
    let with_description = all.iter().any(|t| !t.description.is_empty());
    let line = |marker: char, k: &str, status: &str, n: &str, d: &str, last: &str, width: i64| {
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
        fit(js::trim_end(&row), width)
    };
    let header = line(' ', "KIND", "STATUS", "NAME", "DESCRIPTION", "ALLOWED", columns as i64);
    let mut lines = vec![header];
    let width = columns as i64 - i64::from(bar.is_some());
    for (i, t) in targets.iter().enumerate() {
        let chosen = i64::try_from(i) == Ok(selected);
        let status = t.status.unwrap_or_default();
        let last = if t.text.is_empty() { &t.count } else { &t.text };
        let marker = if chosen { '>' } else { ' ' };
        let cell = kind_cell(&t.kind);
        let text = line(marker, &cell, status, &t.name, &t.description, last, width);
        let code = t.status.filter(|_| color).and_then(status_color);
        let row = match code {
            _ if chosen => reverse(&text),
            // The place of the status in UTF-16 units: a logo can take two of them for its one place.
            Some(code) => paint_word(&text, 1 + js::len(&pad(&cell, kind)) + GAP.len(), js::len(status), code),
            None => text.clone(),
        };
        lines.push(match bar {
            None => row,
            Some(bar) => {
                let blanks = " ".repeat((width - places_in(&text) as i64).max(0) as usize);
                format!("{row}{blanks}{}", bar.get(i).copied().unwrap_or(' '))
            }
        });
    }
    lines
}

/// The rows of targets that the list shows on a screen of `rows` rows: at most `LIST_ROWS`, and never more than half
/// of the rows, so that the log keeps its place; at least two, but no more than stand below the header of the table, so
/// that the selected one is not cut off.
pub fn list_size(total: usize, rows: usize) -> usize {
    let half = 2.max(rows.saturating_sub(4) / 2);
    total.min(LIST_ROWS).min(half).min(rows.saturating_sub(2).max(1))
}

// The line under the list: the targets in view of a list that scrolls (`range`, else empty), then how many targets are up
// and down, then the divider. In a narrow window the up count goes first, then the range, and then the rest is cut. With
// colour a count above 0 is in the colour of its status.
fn list_divider(range: &str, targets: &[Target], columns: usize, color: bool) -> String {
    let [up, down] = [("UP", "up"), ("DOWN", "down")].map(|(status, word)| {
        let number = count_status(targets, status);
        (number, format!("{number} {word}"), status_color(status))
    });
    let form = |parts: &[&str]| {
        let shown: Vec<&str> = parts.iter().copied().filter(|part| !part.is_empty()).collect();
        format!(" {} ", shown.join(" · "))
    };
    let longer = [form(&[range, &up.1, &down.1]), form(&[range, &down.1])];
    let fitting = longer.into_iter().find(|form| places_in(form) <= columns);
    let full = fitting.unwrap_or_else(|| form(&[&down.1]));
    let text = fit(&full, columns as i64);
    // The down count is painted first: it stands last, so its codes do not move the place of the up count.
    let painted = [&down, &up]
        .into_iter()
        .fold(text.clone(), |out, (number, words, code)| {
            match (full.find(words.as_str()), code) {
                (Some(at), Some(code)) if color && *number > 0 => {
                    let at = js::len(full.get(..at).unwrap_or_default());
                    paint_word(&out, at, js::len(words), code)
                }
                _ => out,
            }
        });
    format!("{painted}{}", "─".repeat(columns.saturating_sub(places_in(&text))))
}

/// The whole screen as rows. What is not given (no terminal size) is the caller's concern: columns and rows are positive.
pub fn screen_lines(s: &mut State, size: Size) -> Vec<String> {
    let Size { columns, rows } = size;
    let wide = columns as i64;
    let mut out = Vec::new();
    let states = summary_of(&s.targets);
    out.push(fit(&format!(" ksproxy  {}  running  {states}", s.label), wide));
    let mut divider = "─".repeat(columns);
    if !s.hide_table && !s.targets.is_empty() {
        let total = s.targets.len();
        let shown = list_size(total, rows);
        // The window follows the selection.
        let first = (s.table_sel + 1).saturating_sub(shown).min(total - shown);
        let bar = (shown < total).then(|| scroll_bar(total, first, shown));
        let range = bar
            .as_ref()
            .map(|_| format!("{}-{} of {total}", first + 1, first + shown));
        divider = list_divider(&range.unwrap_or_default(), &s.targets, columns, s.color);
        let window = s.targets.get(first..first + shown).unwrap_or_default();
        let selected = if s.focus == Focus::Table {
            s.table_sel as i64 - first as i64
        } else {
            -1
        };
        out.extend(table_lines(
            window,
            selected,
            columns,
            s.color,
            bar.as_deref(),
            &s.targets,
        ));
    }
    out.push(divider);
    let height = rows.saturating_sub(out.len() + 2).max(1);
    let (list, top, at) = s.window_for(height);
    for (place, &index) in list.iter().enumerate().skip(top).take(height) {
        let Some(row) = s.row_at(index) else {
            continue;
        };
        let marked = s.focus == Focus::Log && at == Some(place);
        // The marker line of the key h is filled to the width, and a search marks nothing in it.
        let whole = if row.marker {
            let filled = "─".repeat(columns.saturating_sub(places_in(&row.text)));
            format!("{}{filled}", row.text)
        } else {
            row.text.clone()
        };
        if marked {
            let rest = js::slice(&whole, 1, None);
            out.push(reverse(&fit(&format!(">{rest}"), wide)));
            continue;
        }
        let text = fit(&whole, wide);
        out.push(match &row.paint {
            _ if !s.search.is_empty() && !row.marker => highlight(&text, &s.search),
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
        _ if s.focus == Focus::Table => BAR_TABLE,
        _ => BAR_LOG,
    };
    let held = s.mode.as_ref().and_then(Mode::bottom).map(str::to_owned);
    let held = held.or_else(|| (!s.note.is_empty()).then(|| format!(" {}", s.note)));
    out.push(match held {
        Some(held) => match s.mode.as_ref().and_then(Mode::hint) {
            Some(hint) => hinted(&held, hint, columns, s.color),
            None => fit(&held, wide),
        },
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

/// The places of the text in a row of the box of `v` of a screen of `columns` columns.
pub fn box_inner(columns: usize) -> i64 {
    box_width(columns) as i64 - 4
}

/// The rows of text that a box of a screen of `rows` rows has at most.
pub fn box_room(rows: usize) -> usize {
    rows.saturating_sub(4).clamp(1, BOX_TEXT)
}

/// The first line shown: not before the first one, and not so far that the box ends below the last one.
pub fn box_scroll(scroll: i64, total: usize, rows: usize) -> usize {
    let last = total as i64 - box_room(rows) as i64;
    usize::try_from(scroll.min(last)).unwrap_or(0)
}

/// The width of a box whose lines are not to be wrapped: as the longest line needs, at least `least`, up to the window.
pub fn popup_width(lines: &[String], columns: usize, least: usize) -> usize {
    let longest = lines.iter().map(|line| places_in(line) + 4);
    longest.fold(least, usize::max).min(columns)
}

/// The words for the keys of a box whose text has `total` lines, as its bottom line and the keys bar say them. A screen
/// too small for a box scrolls nothing that shows. `close` is the key that opened the box and closes it too, `v` without
/// one; `width` the width of the box, that of the box of `v` without one.
pub fn box_keys(total: usize, size: Size, close: Option<char>, width: Option<usize>) -> String {
    let scrolls = box_fits(size) && total > box_room(size.rows);
    let room = width.unwrap_or_else(|| box_width(size.columns)) as i64 - 5;
    let close = format!("{} or Esc close", close.unwrap_or('v'));
    let long = [format!("↑↓ PgUp PgDn scroll · {close}"), format!("↑↓ scroll · {close}")];
    long.into_iter()
        .chain([close.clone()])
        .filter(|_| scrolls)
        .find(|keys| places_in(keys) as i64 <= room)
        .unwrap_or(close)
}

// The bar in the right edge of a box or of the list: █ on the part in view, ░ on the rest, always at least one █. It touches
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

/// What a box shows: its title, its lines (cut by `wrap_text` or `fit` to the width less 4) and the row it starts at.
/// `close` is the key that closes it, and `width` its width, both of the box of `v` without one.
pub struct BoxView<'a> {
    pub title: &'a str,
    pub lines: &'a [String],
    pub scroll: i64,
    pub close: Option<char>,
    pub width: Option<usize>,
    /// The box is as high as its text, else as high as the window allows up to 15 rows of text.
    pub grows: bool,
}

/// A box in the middle of the screen, over the rows of `base`: the title in its top line, the keys in its bottom line,
/// the text of its lines scrolled by its `scroll` rows, and, when the text is longer than
/// the box, a bar in its right edge and the lines in view in the top line. The first and the last row of the screen, the
/// header and the keys bar, stay in sight. With `color` the screen behind is dimmed. A screen too small for a box is
/// `base` as it is.
pub fn box_over(base: &[String], shown: &BoxView, size: Size, color: bool) -> Vec<String> {
    let Size { columns, rows } = size;
    if !box_fits(size) {
        return base.iter().take(rows).cloned().collect();
    }
    let &BoxView {
        title,
        lines,
        scroll,
        close,
        grows,
        ..
    } = shown;
    let width = shown.width.unwrap_or_else(|| box_width(columns));
    let room = if grows {
        (rows - 4).min(lines.len())
    } else {
        box_room(rows)
    };
    let height = room + 2;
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
    let keys = format!(" {} ", box_keys(lines.len(), size, close, Some(width)));
    let inner = width as i64 - 4;
    let rule = |taken: usize| "─".repeat((width - 3).saturating_sub(taken));
    let top_rule = rule(places_in(&heading) + places_in(&count));
    let mut framed = vec![format!("╭─{heading}{top_rule}{count}╮")];
    framed.extend((0..room).map(|i| {
        // A text shorter than the box leaves the rest of it blank.
        let line = lines.get(start + i).map_or("", String::as_str);
        let text = cut_pad(&line.replace(EMOJI_FORM, ""), inner);
        format!("│ {text}{}│", bar.get(i).copied().unwrap_or(' '))
    }));
    framed.push(format!("╰─{keys}{}╯", rule(places_in(&keys))));
    let left = columns.saturating_sub(width) / 2;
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
            let right = columns as i64 - left as i64 - width as i64;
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
