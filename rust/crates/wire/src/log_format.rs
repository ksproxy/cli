//! The lines of the live log of ksproxy start and of ksproxy log, and of ksproxy doctor (src/log-format.js): the
//! format, read once from the owner's --log-format, and a printer that builds each line with it. Every value comes from
//! `audit::log_fields`, cleaned there; the pattern is read once, at the start, so a value that holds a brace is never
//! read as a field.

use ksp_base::audit::{self, FieldOptions, Fields};
use ksp_base::text::{clip, sanitize_for_terminal};
use ksp_base::traits::Kinds;
use ksp_base::{Object, checks, js, paths};
use serde_json::Value;
use std::sync::{Arc, LazyLock};

#[cfg(test)]
mod tests;

const FLAG: &str = "--log-format";
/// The width of the id of a call.
pub const ID_WIDTH: usize = 8;
const MIN_NAME: usize = 10;
/// The widest that the name column gets, unless a caller lifts it.
pub const MAX_NAME: usize = 40;
// The smallest width of the target field, so that the lines of agent and session line up with short targets.
const MIN_TARGET: usize = 7;

/// Finds the text of the rule of a call line: `audit::RuleText`, for a printer that several tasks use.
pub type RuleFinder = Arc<dyn Fn(&str, &Value, &Value, &str) -> Option<String> + Send + Sync>;

/// A field of a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Id,
    Time,
    Date,
    Kind,
    Project,
    Target,
    Name,
    Status,
    Duration,
    Command,
}

/// Every field, in the order that the texts name them.
pub const FIELDS: [Field; 10] = [
    Field::Id,
    Field::Time,
    Field::Date,
    Field::Kind,
    Field::Project,
    Field::Target,
    Field::Name,
    Field::Status,
    Field::Duration,
    Field::Command,
];

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Field::Id => "id",
            Field::Time => "time",
            Field::Date => "date",
            Field::Kind => "kind",
            Field::Project => "project",
            Field::Target => "target",
            Field::Name => "name",
            Field::Status => "status",
            Field::Duration => "duration",
            Field::Command => "command",
        }
    }

    // The width that the field is padded to when another field follows it; the command is never padded.
    fn width(self, widths: &Widths) -> usize {
        match self {
            Field::Id => ID_WIDTH,
            Field::Time | Field::Status => 8,
            Field::Date => 10,
            Field::Kind => 4,
            Field::Duration => 6,
            Field::Command => 0,
            Field::Project => widths.project,
            Field::Target => widths.target,
            Field::Name => widths.name,
        }
    }
}

/// A piece of a pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Field(Field),
}

/// The format of the lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Format {
    /// Time, kind, name, status, duration and command, two spaces apart. Only this one gets the id column of a terminal
    /// on its own; a pattern shows an id where it names {id}, also one that is written as the default.
    Default,
    /// The default lines with the date before the time and the id first: the earlier rows of the screen of
    /// `start --interactive`.
    Dated,
    /// One JSON object for each line.
    Json,
    Pattern(Vec<Part>),
}

static DEFAULT_PARTS: LazyLock<Vec<Part>> = LazyLock::new(|| {
    use Field::{Command, Duration, Kind, Name, Status, Time};
    spaced(&[Time, Kind, Name, Status, Duration, Command])
});
// The default lines of a terminal, with the id of the call first; blank for a row that is no call.
static ID_PARTS: LazyLock<Vec<Part>> = LazyLock::new(|| {
    use Field::{Command, Duration, Id, Kind, Name, Status, Time};
    spaced(&[Id, Time, Kind, Name, Status, Duration, Command])
});

// The id, the date and the time one space apart, then the rest as the default.
static DATED_PARTS: LazyLock<Vec<Part>> = LazyLock::new(|| {
    use Field::{Date, Id, Time};
    let mut parts = vec![
        Part::Field(Id),
        Part::Text("  ".into()),
        Part::Field(Date),
        Part::Text(" ".into()),
    ];
    debug_assert_eq!(DEFAULT_PARTS.first(), Some(&Part::Field(Time)));
    parts.extend_from_slice(&DEFAULT_PARTS);
    parts
});

fn spaced(fields: &[Field]) -> Vec<Part> {
    let pairs = fields
        .iter()
        .flat_map(|field| [Part::Text("  ".into()), Part::Field(*field)]);
    pairs.skip(1).collect()
}

fn default_parts(with_id: bool) -> &'static [Part] {
    if with_id { &ID_PARTS } else { &DEFAULT_PARTS }
}

/// The id of a call as it is shown: the first `ID_WIDTH` characters of its callId (16 lower-case hex characters), else
/// empty: a row that is no call, or an old entry without a callId.
pub fn id_of(entry: Option<&Object>) -> &str {
    let id = entry.and_then(|entry| entry.get("callId")).and_then(Value::as_str);
    id.filter(|id| id.len() == 16 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
        .and_then(|id| id.get(..ID_WIDTH))
        .unwrap_or_default()
}

fn field_list() -> String {
    let names = FIELDS.map(|field| format!("{{{}}}", field.name()));
    let (last, others) = names
        .split_last()
        .map_or(("", &names[..0]), |(last, others)| (last.as_str(), others));
    format!("the fields are {} and {last}", others.join(", "))
}

/// Reads a pattern from the left: {{ and }} give a brace, {FIELD} a field, any other text stays as it is. The word json
/// alone is `Format::Json`. The error is the whole text, with the name of the flag.
pub fn parse_log_format(text: &str) -> Result<Format, String> {
    if text == "json" {
        return Ok(Format::Json);
    }
    let failed = |why: String| Err(format!("{FLAG}: {why}"));
    let shown = |sign: char| sanitize_for_terminal(sign.encode_utf8(&mut [0; 4]));
    if let Some(sign) = text.chars().find(|sign| shown(*sign) != sign.to_string()) {
        return failed(format!(
            "the pattern holds a sign that a terminal does not show as it is: {}",
            shown(sign)
        ));
    }
    let mut parts = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    // The number of the character where `rest` starts, from 1.
    let place = |rest: &str| js::len(text) - js::len(rest) + 1;
    while let Some(sign) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("{{").or_else(|| rest.strip_prefix("}}")) {
            plain.push(sign);
            rest = after;
        } else if sign == '}' {
            return failed(format!(
                "the }} at character {} has no {{; write }}}} for a brace",
                place(rest)
            ));
        } else if let Some(inside) = rest.strip_prefix('{') {
            let end = inside.split_once('}').filter(|(name, _)| !name.contains('{'));
            let Some((name, after)) = end else {
                return failed(format!(
                    "the {{ at character {} has no }}; write {{{{ for a brace",
                    place(rest)
                ));
            };
            let Some(field) = FIELDS.into_iter().find(|field| field.name() == name) else {
                return failed(format!("unknown field {{{name}}}; {}", field_list()));
            };
            if !plain.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut plain)));
            }
            parts.push(Part::Field(field));
            rest = after;
        } else {
            plain.push(sign);
            rest = rest.strip_prefix(sign).unwrap_or_default();
        }
    }
    if !plain.is_empty() {
        parts.push(Part::Text(plain));
    }
    if !parts.iter().any(|part| matches!(part, Part::Field(_))) {
        return failed(format!("the pattern has no field; {}", field_list()));
    }
    Ok(Format::Pattern(parts))
}

/// A name that the widths of the columns are made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named<'a> {
    /// A chosen target; no project is the default one. One that breaks the rule for target names does not count.
    Target { project: Option<&'a str>, target: &'a str },
    /// A name given whole, which counts for the name column alone.
    Whole(&'a str),
}

#[derive(Debug, Clone, Copy)]
struct Widths {
    project: usize,
    target: usize,
    name: usize,
}

impl Widths {
    fn of<'a>(names: impl IntoIterator<Item = Named<'a>>, several: bool, max_name: usize) -> Widths {
        let mut widths = Widths {
            project: 0,
            target: MIN_TARGET,
            name: MIN_NAME,
        };
        for item in names {
            match item {
                Named::Whole(name) => widths.name = widths.name.max(js::len(&sanitize_for_terminal(name))),
                Named::Target { project, target } if checks::is_target_name(target) => {
                    let (owner, target) = (js::len(project.unwrap_or(paths::PROJECT_DEFAULT)), target.len());
                    widths.project = widths.project.max(owner);
                    widths.target = widths.target.max(target);
                    widths.name = widths.name.max(if several { owner + 1 + target } else { target });
                }
                Named::Target { .. } => {}
            }
        }
        widths.name = widths.name.min(max_name);
        widths
    }
}

/// The name of a line in a column of `width` characters; it is never wider, because the agent chooses the target of a
/// refused call, and a name that pushes the status out of its place can pass for the status of a call that ran. A name
/// PROJECT/TARGET whose target passes the rule for target names is cut in its project part, down to the ellipsis alone,
/// so that the target stays whole. Any other name is cut at its end.
pub fn fit_name(name: &str, project: &str, target: &str, width: usize) -> String {
    if js::len(name) <= width {
        return name.to_owned();
    }
    let room = width.saturating_sub(js::len(target) + 1);
    if name != format!("{project}/{target}") || !checks::is_target_name(target) || room < 1 {
        return clip(name, width);
    }
    format!("{}/{target}", clip(project, room))
}

/// A piece of a line; the status is a piece of its own, so that it can be coloured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub status: bool,
}

// The pieces of a line: the text of each part, a field padded to its width unless it is the last field of the pattern.
fn pieces_of(parts: &[Part], fields: &Fields, widths: &Widths, name: Option<&str>) -> Vec<Piece> {
    let last = parts.iter().rposition(|part| matches!(part, Part::Field(_)));
    let mut pieces = Vec::new();
    let mut put = |text: String, status: bool| pieces.push(Piece { text, status });
    for (i, part) in parts.iter().enumerate() {
        let field = match part {
            Part::Text(text) => {
                put(text.clone(), false);
                continue;
            }
            Part::Field(field) => *field,
        };
        let value = match field {
            Field::Id => fields.id.clone().unwrap_or_default(),
            Field::Time => fields.time.clone(),
            Field::Date => fields.date.clone(),
            Field::Kind => fields.kind.clone(),
            Field::Project => fields.project.clone(),
            Field::Target => clip(&fields.target, widths.target),
            Field::Name => name.map_or_else(
                || fit_name(&fields.name, &fields.project, &fields.target, widths.name),
                Into::into,
            ),
            Field::Status => fields.status.clone(),
            Field::Duration => fields.duration.clone(),
            Field::Command => fields.command.clone(),
        };
        let missing = field.width(widths).saturating_sub(js::len(&value));
        let padding = " ".repeat(if Some(i) == last { 0 } else { missing });
        match field {
            Field::Duration => put(padding + &value, false),
            Field::Status => {
                put(value, true);
                put(padding, false);
            }
            _ => put(value + &padding, false),
        }
    }
    pieces
}

// The signs that take two places on a terminal: Hangul Jamo, symbols and arrows, CJK, Hangul, compatibility and
// full-width forms, and from U+10000 the blocks of wide signs: the ideographic symbols, Tangut and Khitan, the kana and
// Nushu, the Tai Xuan Jing and counting rod signs, the emoji and other pictographs, and the ideographs of planes 2 and
// 3. A range is narrow in part, so a line is sometimes cut a little early, which is safe. Not "from U+1100 up": that
// would count Vietnamese letters, the ellipsis and dashes as wide; not "from U+10000 up": that would count the letters
// of old scripts, the signs of music and the private signs as wide.
fn is_wide(sign: char) -> bool {
    matches!(
        sign,
        '\u{1100}'..='\u{115f}'
            | '\u{2300}'..='\u{2bff}'
            | '\u{2e80}'..='\u{a4cf}'
            | '\u{a960}'..='\u{a97f}'
            | '\u{ac00}'..='\u{d7a3}'
            | '\u{f900}'..='\u{faff}'
            | '\u{fe10}'..='\u{fe6f}'
            | '\u{ff00}'..='\u{ff60}'
            | '\u{ffe0}'..='\u{ffe6}'
            | '\u{16fe0}'..='\u{18d7f}'
            | '\u{1aff0}'..='\u{1b2ff}'
            | '\u{1d300}'..='\u{1d37f}'
            | '\u{1f000}'..='\u{1faff}'
            | '\u{20000}'..='\u{3fffd}'
    )
}

// The signs that take no place: they are drawn on the sign before them. Combining marks (not the spacing ones), the
// variation selectors and the tag signs, with which a flag of a region is written.
fn has_no_place(sign: char) -> bool {
    let selector = matches!(sign, '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e007f}' | '\u{e0100}'..='\u{e01ef}');
    selector || js::is_nonspacing_mark(sign) || js::is_enclosing_mark(sign)
}

/// The places of one sign on a terminal: 0, 1 or 2.
pub fn places_of(sign: char) -> usize {
    match sign {
        _ if has_no_place(sign) => 0,
        _ if is_wide(sign) => 2,
        _ => 1,
    }
}

/// The line of the pieces: the spaces at the end removed, cut to `max` places with an ellipsis, so that the line, the
/// ellipsis too, is never wider than the terminal. A cut never leaves half of a sign: the signs of no place after the
/// last sign that is kept stay with it. With `color` each status that stands whole before the cut has its ANSI colour.
pub fn render(pieces: &[Piece], max: Option<usize>, color: bool) -> String {
    let joined: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
    let plain = js::trim_end(&joined);
    let max = max.unwrap_or(usize::MAX);
    let mut places = 0;
    // Where the line is cut if it is too wide: before the first sign that leaves no place for the ellipsis.
    let mut cut = None;
    for (at, sign) in plain.char_indices() {
        places += places_of(sign);
        if cut.is_none() && places >= max {
            cut = Some(at);
        }
    }
    let kept = cut.filter(|_| places > max).unwrap_or(plain.len());
    let ellipsis = if places > max { "…" } else { "" };
    let line = |from: usize, to: usize| plain.get(from..to).unwrap_or_default();
    if !color {
        return format!("{}{ellipsis}", line(0, kept));
    }
    let mut out = String::new();
    let (mut from, mut end) = (0, 0);
    for piece in pieces {
        let start = end;
        end += piece.text.len();
        let code = audit::status_color(&piece.text).filter(|_| piece.status && end <= kept);
        if let Some(code) = code {
            out += &format!("{}\u{1b}[{code}m{}\u{1b}[0m", line(from, start), piece.text);
            from = end;
        }
    }
    out + line(from, kept) + ellipsis
}

/// What a printer is made with.
pub struct PrinterOptions<'a> {
    pub format: Format,
    /// None is the default project.
    pub project: Option<&'a str>,
    /// The run has several projects.
    pub several: bool,
    pub verbose: bool,
    /// The widest that the name column gets: `MAX_NAME`, or `usize::MAX` so that no name is cut.
    pub max_name: usize,
    /// Finds the text of the rule of a newer call line, for `verbose`.
    pub rule_text: Option<RuleFinder>,
}

/// How one line is printed.
#[derive(Debug, Clone, Copy, Default)]
pub struct LineOptions<'a> {
    /// The width of the terminal; None, 0 and 1 mean the default one.
    pub width: Option<u64>,
    pub color: bool,
    /// The text of the name column in place of the one built from the entry.
    pub name: Option<&'a str>,
    pub show_id: bool,
}

/// A line that a target says.
#[derive(Debug, Clone, Copy)]
pub struct Said<'a> {
    pub ts: &'a str,
    pub kind: &'a str,
    pub target: &'a str,
    pub text: &'a str,
}

// The events of a target whose line says UP or DOWN. Without `verbose` the default line ends after that word; the text
// stays in the log file, and every other format gives it.
const BARE_EVENTS: [&str; 3] = ["target_up", "target_recovered", "target_down"];

/// A printer of log lines for one project.
pub struct LogPrinter {
    kinds: Kinds,
    format: Format,
    project: Option<String>,
    several: bool,
    verbose: bool,
    max_name: usize,
    rule_text: Option<RuleFinder>,
    widths: Widths,
}

impl LogPrinter {
    pub fn new(kinds: &Kinds, options: PrinterOptions<'_>) -> LogPrinter {
        LogPrinter {
            kinds: Kinds(kinds.0.clone()),
            widths: Widths::of([], options.several, options.max_name),
            format: options.format,
            project: options.project.map(Into::into),
            several: options.several,
            verbose: options.verbose,
            max_name: options.max_name,
            rule_text: options.rule_text,
        }
    }

    /// Gives the widths of project, target and name; before it is called they are the smallest ones.
    pub fn set_names<'a>(&mut self, names: impl IntoIterator<Item = Named<'a>>) {
        self.widths = Widths::of(names, self.several, self.max_name);
    }

    /// The line of an entry, or None for an event that has no line. Without `verbose` the default line of a target ends
    /// after UP or DOWN.
    pub fn line(&self, entry: &Object, how: LineOptions<'_>) -> Option<String> {
        let mut fields = self.fields(entry, id_of(Some(entry)), false)?;
        let parts = match &self.format {
            Format::Json => return Some(self.json_line(audit::clip_entry(entry))),
            Format::Default => default_parts(how.show_id),
            Format::Dated => &DATED_PARTS,
            Format::Pattern(parts) => parts,
        };
        let event = entry.get("event").and_then(Value::as_str);
        if !self.verbose
            && matches!(self.format, Format::Default | Format::Dated)
            && event.is_some_and(|event| BARE_EVENTS.contains(&event))
        {
            fields.command.clear();
        }
        let max = how.width.filter(|width| *width >= 2).unwrap_or(audit::DEFAULT_WIDTH);
        let name = how.name.map(sanitize_for_terminal);
        let pieces = pieces_of(parts, &fields, &self.widths, name.as_deref());
        Some(render(&pieces, usize::try_from(max).ok(), how.color))
    }

    /// The line that a target says: never coloured, cut only at a width that it gets, in the default format when the
    /// pattern has no command.
    pub fn said(&self, said: Said<'_>, width: Option<usize>, show_id: bool) -> String {
        let mut entry = Object::new();
        let mut put = |key: &str, value: &str| entry.insert(key.into(), value.into());
        put("ts", said.ts);
        if self.format == Format::Json {
            put("event", "said");
            put("kind", said.kind);
            put("target", said.target);
            put("message", said.text);
            return self.json_line(entry);
        }
        put("kind", said.kind);
        put("target", said.target);
        put("text", said.text);
        let parts = match &self.format {
            Format::Pattern(parts) if parts.contains(&Part::Field(Field::Command)) => parts,
            _ => default_parts(show_id),
        };
        let fields = self.fields(&entry, "", true);
        let pieces = fields.map(|fields| pieces_of(parts, &fields, &self.widths, None));
        render(&pieces.unwrap_or_default(), width, false)
    }

    fn fields(&self, entry: &Object, id: &str, said: bool) -> Option<Fields> {
        let options = FieldOptions {
            project: self.project.as_deref(),
            several: self.several,
            verbose: self.verbose,
            said,
            plain: false,
            rule_text: self.rule_text.as_ref().map(|find| &**find as _),
            id: Some(id),
        };
        audit::log_fields(&self.kinds, entry, options)
    }

    // One JSON line: the project first, once, then the rest of the entry; the finished line cleaned, as ksproxy log
    // --json cleans the line of the file, so that a value reads back as it was.
    fn json_line(&self, mut rest: Object) -> String {
        rest.shift_remove("project");
        let mut line = Object::new();
        let owner = self.project.as_deref().unwrap_or(paths::PROJECT_DEFAULT);
        line.insert("project".into(), owner.into());
        line.extend(rest);
        sanitize_for_terminal(&js::stringify(&line.into()))
    }
}
