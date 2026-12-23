//! What of the output of a call the agent gets: the hidden texts, the visible limit, the end part of a cut stream and
//! the lines that say what was cut.

use ksp_base::checks::{DEFAULT_OUTPUT_KIB, END_PART_KIB, MAX_OUTPUT_KIB, output_kib};
use ksp_base::http::hide::hide_secrets;
use ksp_base::text::size_text;
use ksp_base::{broker::MAX_ANSWER_BYTES, js};
use serde_json::Value;

const KIB: usize = 1024;
// The room past the visible limit of a stream that it is read with: a path cut by the read limit is less than
// LONGEST_PATH bytes, and hiding or scrubbing makes each of its bytes at most GROWTH bytes.
const LONGEST_PATH: usize = 4096;
const GROWTH: usize = 8;
const OUTPUT_MARGIN: usize = GROWTH * LONGEST_PATH;

// The end part of a cut stream that was read to its end. For ssh, kubernetes and local, the last END_RING bytes of each
// stream are kept for it.
const END_BYTES: usize = 16 * KIB;
const END_SLACK: usize = 4 * KIB;
pub(super) const END_RING: usize = END_BYTES + OUTPUT_MARGIN + END_SLACK;
const _: () = assert!(END_PART_KIB == 16);
// The room kept in a stream for the line [... N cut here ...] between its two parts.
const MARKER_ROOM: usize = 64;
const LEFT_OUT: &str = "the rest was left out";
const END_LEFT_OUT: &str = "the stream did not end on its own, so its end was left out";

/// The bytes of one stream that a call on this target shows.
pub(super) fn visible_limit(target: &Value) -> usize {
    usize::try_from(output_kib(target)).unwrap_or(0) * KIB
}

/// The longest answer line of a brokered call: the share of MAX_ANSWER_BYTES that its visible limit is of the largest.
pub(super) fn answer_limit(visible: usize) -> usize {
    MAX_ANSWER_BYTES / (usize::try_from(MAX_OUTPUT_KIB).unwrap_or(1) * KIB) * visible
}

const SHORT_SECRET: usize = KIB / GROWTH;
const _: () = assert!(DEFAULT_OUTPUT_KIB == 256);

// How many bytes of the end of a brokered stream that did not end on its own are never shown.
fn cut_room<S: AsRef<str>>(values: &[S]) -> usize {
    let longest = values.iter().map(|v| js::len(v.as_ref())).max().unwrap_or(0);
    if longest <= SHORT_SECRET {
        KIB
    } else {
        GROWTH * KIB * longest.div_ceil(KIB)
    }
}

/// The read limit of a stream.
pub(super) fn read_limit<S: AsRef<str>>(visible: usize, values: &[S]) -> usize {
    visible + OUTPUT_MARGIN + cut_room(values) - KIB
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

// The bytes from the start, at most `count` of them.
fn head(bytes: &[u8], count: usize) -> &[u8] {
    bytes.get(..count).unwrap_or(bytes)
}

// The text cut to `max` bytes, and whether it was cut.
fn cap(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        (text.to_owned(), false)
    } else {
        (lossy(head(text.as_bytes(), max)), true)
    }
}

/// How a call is fitted: what is hidden and scrubbed, the visible limit, and how the streams ended.
pub(super) struct Fit<'a> {
    pub values: &'a [String],
    pub limit: usize,
    /// None: the session was edited so that the JavaScript throws.
    pub scrub: &'a dyn Fn(&str) -> Option<String>,
    pub cut_folder: &'a dyn Fn(&str) -> Option<String>,
    pub visible: usize,
    /// False when the streams did not end on their own.
    pub ended: bool,
}

/// One stream as the call gave it.
pub(super) enum Given<'a> {
    /// ssh, kubernetes and local: `run` counted the bytes and kept the last of them.
    Counted {
        text: &'a str,
        total: u64,
        tail: &'a [u8],
    },
    Brokered(&'a str),
}

/// One fitted stream.
pub(super) struct Stream {
    text: String,
    cut: bool,
    // The words of the line of a cut stream of a brokered call.
    reason: Option<String>,
    total: u64,
    rough: bool,
    // What the end part is made from.
    tail: Option<Vec<u8>>,
}

// The start of a hidden text of more than `visible` bytes, scrubbed: what the scrub of the first `visible` bytes and of
// the first `visible` and LONGEST_PATH bytes have in common from their start.
fn first_bytes(bytes: &[u8], fit: &Fit<'_>) -> Option<String> {
    let short = (fit.scrub)(&lossy(head(bytes, fit.visible)))?;
    let long = (fit.scrub)(&lossy(head(bytes, fit.visible + LONGEST_PATH)))?;
    let short: Vec<u16> = short.encode_utf16().collect();
    let same = short
        .iter()
        .zip(long.encode_utf16())
        .take_while(|(a, b)| **a == *b)
        .count();
    Some(cap(&String::from_utf16_lossy(short.get(..same)?), fit.visible).0)
}

fn fit_brokered(text: &str, fit: &Fit<'_>, stopped: bool) -> Option<Stream> {
    let hidden = hide_secrets(text, fit.values, true);
    let bytes = hidden.as_bytes();
    let stream = |text: String, cut: bool, reason: String, total: u64| Stream {
        text,
        cut,
        reason: cut.then_some(reason),
        total,
        rough: false,
        tail: None,
    };
    let at_limit = format!("cut at {}: {LEFT_OUT}", size_text(fit.visible as u64));
    if fit.ended && text.len() < fit.limit {
        if bytes.len() > fit.visible {
            return Some(stream(first_bytes(bytes, fit)?, true, at_limit, 0));
        }
        let whole = (fit.scrub)(&hidden)?;
        let (shown, cut) = cap(&whole, fit.visible);
        return Some(stream(shown, cut, at_limit, whole.len() as u64));
    }
    let keep = bytes.len().saturating_sub(cut_room(fit.values));
    if keep >= fit.visible + LONGEST_PATH {
        return Some(stream(first_bytes(bytes, fit)?, true, at_limit, 0));
    }
    let line = head(bytes, keep)
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |at| at + 1);
    let shown = cap(&(fit.scrub)(&lossy(head(bytes, line)))?, fit.visible).0;
    Some(stream(
        shown,
        stopped || !bytes.is_empty(),
        format!("cut: {END_LEFT_OUT}"),
        0,
    ))
}

// One stream of ssh, kubernetes or local, from a text read with the read limit.
fn fit_counted(text: &str, total: u64, tail: &[u8], fit: &Fit<'_>) -> Option<Stream> {
    let reached = text.len() >= fit.visible + OUTPUT_MARGIN;
    let scrubbed = if fit.ended {
        (fit.scrub)(text)?
    } else {
        (fit.scrub)(&(fit.cut_folder)(text)?)?
    };
    let kept = if reached {
        lossy(head(scrubbed.as_bytes(), scrubbed.len().saturating_sub(OUTPUT_MARGIN)))
    } else {
        scrubbed
    };
    let (shown, cut) = cap(&kept, fit.visible);
    Some(Stream {
        text: shown,
        cut: reached || cut,
        reason: None,
        total,
        rough: true,
        tail: Some(tail.to_vec()),
    })
}

pub(super) fn fit_stream(given: &Given<'_>, fit: &Fit<'_>, stopped: bool) -> Option<Stream> {
    match given {
        Given::Counted { text, total, tail } => fit_counted(text, *total, tail, fit),
        Given::Brokered(text) => fit_brokered(text, fit, stopped),
    }
}

// The end of a text longer than END_BYTES, in at most that many bytes, without its trailing white space: from the start
// of a line when a newline follows the cut, else from the first whole character after it.
fn last_lines(text: &str) -> String {
    let buffer = text.as_bytes();
    let cut = buffer.len().saturating_sub(END_BYTES);
    let end = js::trim_end(text).len();
    let newline = head(buffer, end)
        .iter()
        .enumerate()
        .skip(cut.saturating_sub(1))
        .find(|(_, b)| **b == b'\n')
        .map(|(at, _)| at);
    let mut from = newline.map_or(cut, |at| at + 1);
    while buffer.get(from).is_some_and(|b| b & 0xc0 == 0x80) {
        from += 1;
    }
    lossy(buffer.get(from..end).unwrap_or_default())
}

// The end part of a stream of ssh, kubernetes or local from the last bytes that were kept, or "" when none can be
// shown: only when the scrubbed tail is longer than OUTPUT_MARGIN and END_BYTES.
fn fit_end(tail: &[u8], fit: &Fit<'_>) -> Option<String> {
    let text = lossy(tail);
    let whole = if fit.ended {
        (fit.scrub)(&text)?
    } else {
        (fit.scrub)(&(fit.cut_folder)(&text)?)?
    };
    if whole.len() <= OUTPUT_MARGIN + END_BYTES {
        return Some(String::new());
    }
    Some(last_lines(&whole))
}

fn size_of(bytes: u64, rough: bool) -> String {
    if rough && bytes < 1024 {
        "under 1 KiB".to_owned()
    } else {
        size_text(bytes)
    }
}

// Two sizes as "X of Y" in the short form, or in bytes when the two would look the same in it.
fn showing_of(shown: u64, total: u64, rough: bool) -> String {
    let (a, b) = (size_of(shown, rough), size_of(total, rough));
    if a == b && !rough {
        format!("{shown} B of {total} B")
    } else {
        format!("{a} of {b}")
    }
}

// One fitted stream within `budget` bytes: the text, and the line of a cut one.
fn shown_stream(name: &str, stream: &Stream, budget: usize, fit: &Fit<'_>) -> Option<(String, Option<String>)> {
    let (first, first_cut) = cap(&stream.text, budget);
    if !stream.cut && !first_cut {
        return Some((stream.text.clone(), None));
    }
    let only_start = |line: String| Some((first.clone(), Some(line)));
    if let Some(reason) = &stream.reason {
        let shown = if first_cut {
            format!("; showing {}", size_text(first.len() as u64))
        } else {
            String::new()
        };
        return only_start(format!("[{name} {reason}{shown}]"));
    }
    let end = match &stream.tail {
        Some(tail) => fit_end(tail, fit)?,
        None => String::new(),
    };
    if end.is_empty() {
        let showing = showing_of(first.len() as u64, stream.total, stream.rough);
        return only_start(format!("[{name} cut: showing {showing}]"));
    }
    let shown = cap(&stream.text, budget.saturating_sub(end.len() + MARKER_ROOM)).0;
    let showing = (shown.len() + end.len()) as u64;
    let gap = size_of(stream.total.saturating_sub(showing), stream.rough);
    let shown = shown.strip_suffix('\n').unwrap_or(&shown);
    Some((
        format!("{shown}\n[... {gap} cut here ...]\n{end}"),
        Some(format!(
            "[{name} cut: showing {}]",
            showing_of(showing, stream.total, stream.rough)
        )),
    ))
}

/// How a call ended, for the first line of its answer.
pub(super) struct Ended<'a> {
    pub spawn_error: Option<&'a str>,
    pub timed_out: bool,
    pub exit_code: Option<i32>,
}

/// The first line, the lines of `notes`, then each stream that is not empty.
pub(super) fn format_result(ended: &Ended<'_>, stdout: &str, stderr: &str, seconds: u64, notes: &[String]) -> String {
    let first = match ended.spawn_error.filter(|e| !e.is_empty()) {
        Some(error) => format!("could not start: {error}"),
        None if ended.timed_out => format!("timed out after {seconds}s"),
        None => format!(
            "exit code: {}",
            ended.exit_code.map_or_else(|| "null".to_owned(), |c| c.to_string())
        ),
    };
    let mut parts = vec![first];
    parts.extend_from_slice(notes);
    for (name, text) in [("stdout", stdout), ("stderr", stderr)] {
        if !text.is_empty() {
            parts.push(format!("--- {name} ---\n{}", js::trim_end(text)));
        }
    }
    parts.join("\n")
}

/// The answer text of a call that ran, with each stream within `budget` bytes.
pub(super) fn streams_text(
    ended: &Ended<'_>,
    streams: &[Stream; 2],
    budget: usize,
    hint: Option<&str>,
    seconds: u64,
    fit: &Fit<'_>,
) -> Option<String> {
    let [stdout, stderr] = streams;
    let out = shown_stream("stdout", stdout, budget, fit)?;
    let err = shown_stream("stderr", stderr, budget, fit)?;
    let mut lines: Vec<String> = [out.1, err.1].into_iter().flatten().collect();
    if let Some(hint) = hint.filter(|_| !lines.is_empty()) {
        lines.push(format!("narrow it: {hint}"));
    }
    Some(format_result(ended, &out.0, &err.0, seconds, &lines))
}
