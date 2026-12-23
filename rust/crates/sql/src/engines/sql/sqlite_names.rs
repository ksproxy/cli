//! sqlite reads a single-quoted text as a name wherever its grammar wants a name: select * from 'users' reads the table
//! users. So the reader allows a single-quoted text only where sqlite reads a value, and refuses it anywhere else.

/// The marks of an operator, after which a value starts.
const OPERATORS: [&str; 12] = ["=", "<", ">", "!", "+", "-", "*", "/", "%", "|", "&", "~"];
/// The words after which a value starts.
const VALUE_WORDS: [&str; 19] = [
    "select",
    "distinct",
    "all",
    "where",
    "having",
    "on",
    "limit",
    "when",
    "then",
    "else",
    "case",
    "and",
    "or",
    "not",
    "is",
    "between",
    "escape",
    "default",
    "returning",
];
/// Words after which a value starts too, but which sqlite also takes as the name of a column or a table.
const EITHER: [&str; 9] = [
    "by", "like", "glob", "regexp", "match", "offset", "rows", "range", "groups",
];
const LIKE: [&str; 4] = ["like", "glob", "regexp", "match"];
const FRAMES: [&str; 3] = ["rows", "range", "groups"];
/// The words that start a part of a statement; a comma of FROM, SET, WITH or WINDOW separates names.
const CLAUSES: [&str; 15] = [
    "select",
    "from",
    "where",
    "group",
    "having",
    "order",
    "limit",
    "window",
    "values",
    "set",
    "returning",
    "with",
    "union",
    "intersect",
    "except",
];
const NAME_CLAUSES: [&str; 4] = ["from", "set", "with", "window"];
/// What may follow a column alone in a list of keys.
const KEY_ENDS: [&str; 6] = [",", ")", "collate", "asc", "desc", "autoincrement"];

/// What a bracket holds.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Tables,
    Names,
    Columns,
    Keys,
    Window,
    Values,
}

struct Frame<'a> {
    kind: Kind,
    clause: Option<&'a str>,
}

struct Statement<'a> {
    command: Option<&'a str>,
    object: Option<&'a str>,
    /// The index of the ")" that closes each "(", by the index of the "(".
    closes: Vec<Option<usize>>,
}

struct Words<'a>(&'a [String]);

impl<'a> Words<'a> {
    /// The word `back` places before `at`.
    fn before(&self, at: usize, back: usize) -> Option<&'a str> {
        self.get(at.checked_sub(back)?)
    }

    fn get(&self, at: usize) -> Option<&'a str> {
        self.0.get(at).map(String::as_str)
    }
}

fn one_of(word: Option<&str>, list: &[&str]) -> bool {
    word.is_some_and(|w| list.contains(&w))
}

/// The first word of the command, after EXPLAIN or EXPLAIN QUERY PLAN, and for CREATE the kind of object it makes.
fn statement_of<'a>(words: &Words<'a>) -> Statement<'a> {
    let mut head = 0;
    if words.get(0) == Some("explain") {
        head = if words.get(1) == Some("query") && words.get(2) == Some("plan") {
            3
        } else {
            1
        };
    }
    let object = (words.get(head) == Some("create"))
        .then(|| {
            words
                .0
                .iter()
                .skip(head + 1)
                .map(String::as_str)
                .find(|w| !["temp", "temporary", "unique"].contains(w))
        })
        .flatten();
    let mut closes = vec![None; words.0.len()];
    let mut open = Vec::new();
    for (i, word) in words.0.iter().enumerate() {
        if word == "(" {
            open.push(i);
        } else if word == ")"
            && let Some(at) = open.pop()
            && let Some(close) = closes.get_mut(at)
        {
            *close = Some(i);
        }
    }
    Statement {
        command: words.get(head),
        object,
        closes,
    }
}

impl Statement<'_> {
    fn close(&self, open: usize) -> Option<usize> {
        self.closes.get(open).copied().flatten()
    }
}

/// The word before the name that the bracket at `open` follows, NAME ( or SCHEMA . NAME (.
fn name_lead<'a>(words: &Words<'a>, open: usize) -> Option<&'a str> {
    let back = if words.before(open, 2) == Some(".") { 4 } else { 2 };
    words.before(open, back)
}

/// What the bracket opened at `open` holds, by the words before it.
fn group_kind(words: &Words, open: usize, frame: &Frame, statement: &Statement) -> Kind {
    let before = words.before(open, 1);
    if (before == Some("from") && words.before(open, 2) != Some("distinct")) || before == Some("join") {
        return Kind::Tables;
    }
    let listed = matches!(before, Some("," | "("));
    // In a list of tables: after FROM, or in a bracket of tables before any clause word.
    if listed && (frame.clause == Some("from") || (frame.kind == Kind::Tables && frame.clause.is_none())) {
        return Kind::Tables;
    }
    if listed && frame.kind == Kind::Keys {
        let ends = statement
            .close(open)
            .is_some_and(|close| one_of(words.get(close + 1), &KEY_ENDS));
        return if ends { Kind::Keys } else { Kind::Values };
    }
    if before == Some("using")
        || before == Some("set")
        || (before == Some("key") && words.before(open, 2) == Some("foreign"))
    {
        return Kind::Names;
    }
    if before == Some("unique") || (before == Some("key") && words.before(open, 2) == Some("primary")) {
        return Kind::Keys;
    }
    if before == Some("over") || (before == Some("as") && frame.clause == Some("window")) {
        return Kind::Window;
    }
    let lead = name_lead(words, open);
    if one_of(lead, &["into", "references", "with", "recursive"]) || (lead == Some(",") && frame.clause == Some("with"))
    {
        return Kind::Names;
    }
    // Two words before this bracket, not before the AS: as the JavaScript looks.
    if lead == Some("as")
        && open
            .checked_sub(2)
            .is_some_and(|at| name_lead(words, at) == Some("into"))
    {
        return Kind::Names;
    }
    if lead == Some("view") || (lead == Some("exists") && statement.object == Some("view")) {
        return Kind::Names;
    }
    if lead == Some("table") || (lead == Some("exists") && statement.object == Some("table")) {
        return Kind::Columns;
    }
    if lead == Some("on") && statement.object == Some("index") {
        Kind::Keys
    } else {
        Kind::Values
    }
}

/// Whether the word at `at`, one of EITHER, is the keyword and not a name: never right after "."; BY after ORDER,
/// GROUP or PARTITION; ROWS, RANGE or GROUPS right after "("; LIKE, GLOB, REGEXP or MATCH after a NOT that follows the
/// end of a value; any of them right after the end of a value. A statement can hold thousands of these words in a row,
/// so this walks back and does not recurse.
fn keyword_at(words: &Words, mut at: usize) -> bool {
    let mut flipped = false;
    loop {
        match keyword_step(words, at) {
            Step::Answer(keyword) => return keyword != flipped,
            Step::Ask(end) => {
                at = end;
                flipped = !flipped;
            }
        }
    }
}

enum Step {
    /// Whether the word is the keyword.
    Answer(bool),
    /// It is the keyword when the word of EITHER at this place is not.
    Ask(usize),
}

/// One step of `keyword_at`.
fn keyword_step(words: &Words, at: usize) -> Step {
    let word = words.get(at);
    let before = words.before(at, 1);
    if before == Some(".") {
        return Step::Answer(false);
    }
    if word == Some("by") {
        return Step::Answer(one_of(before, &["order", "group", "partition"]));
    }
    if before == Some("(") && one_of(word, &FRAMES) {
        return Step::Answer(true);
    }
    let back = if before == Some("not") && one_of(word, &LIKE) {
        2
    } else {
        1
    };
    let Some(end) = at.checked_sub(back) else {
        return Step::Answer(false);
    };
    match ends_without_keyword(words, end) {
        Some(answer) => Step::Answer(answer),
        None => Step::Ask(end),
    }
}

/// Whether the word at `at` can end a value or a name, so that an operator may follow it; None for a word of EITHER,
/// where that depends on whether it is the keyword there.
fn ends_without_keyword(words: &Words, at: usize) -> Option<bool> {
    let Some(word) = words.get(at) else { return Some(false) };
    if word == "(" || word == "," || OPERATORS.contains(&word) {
        return Some(false);
    }
    if VALUE_WORDS.contains(&word) || ["from", "join", "in", "collate", "as"].contains(&word) {
        return Some(false);
    }
    if word == "over" && words.before(at, 1) == Some(")") {
        return Some(false);
    }
    (!EITHER.contains(&word)).then_some(true)
}

/// Whether the word at `i` starts a part of a statement: a word of CLAUSES, but not the FROM of IS DISTINCT FROM, a
/// WITH that NAME AS or NAME (...) AS does not follow (after RECURSIVE when it comes next), or a WINDOW that NAME AS
/// does not follow: sqlite takes such a WITH or WINDOW as a column name, a table or an alias.
fn clause_at(words: &Words, i: usize, statement: &Statement) -> bool {
    match words.get(i) {
        Some("from") => words.before(i, 1) != Some("distinct"),
        Some("with") => {
            let name = if words.get(i + 1) == Some("recursive") {
                i + 2
            } else {
                i + 1
            };
            let as_at = if words.get(name + 1) == Some("(") {
                statement.close(name + 1).map(|close| close + 1)
            } else {
                Some(name + 1)
            };
            as_at.and_then(|at| words.get(at)) == Some("as")
        }
        Some("window") => words.get(i + 2) == Some("as"),
        word => one_of(word, &CLAUSES),
    }
}

/// Whether a single-quoted text right after "(" or "," is a value, by the bracket around it.
fn item_value(words: &Words, i: usize, frame: &Frame) -> bool {
    let before = words.before(i, 1);
    match frame.kind {
        Kind::Names | Kind::Columns => false,
        Kind::Tables => before == Some(",") && frame.clause.is_some_and(|clause| !NAME_CLAUSES.contains(&clause)),
        Kind::Keys => !one_of(words.get(i + 1), &KEY_ENDS),
        Kind::Window if before == Some("(") => false,
        Kind::Window | Kind::Values => before == Some("(") || !frame.clause.is_some_and(|c| NAME_CLAUSES.contains(&c)),
    }
}

/// Whether sqlite reads the single-quoted text at `i` as a value.
fn quoted_value(words: &Words, i: usize, frame: &Frame, statement: &Statement) -> bool {
    let before = words.before(i, 1);
    let next = words.get(i + 1);
    if before == Some(".") || next == Some(".") || next == Some("(") {
        return false;
    }
    match before {
        Some("(" | ",") => item_value(words, i, frame),
        Some(word) if OPERATORS.contains(&word) || VALUE_WORDS.contains(&word) => true,
        Some("from") => words.before(i, 2) == Some("distinct"),
        Some("into") => statement.command == Some("vacuum"),
        word => one_of(word, &EITHER) && i > 0 && keyword_at(words, i - 1),
    }
}

/// The index of the first single-quoted text of the words of a sqlite statement that sqlite does not read as a value. A
/// stack holds each open bracket. ATTACH and DETACH take only values.
pub fn sqlite_name_at(words: &[String]) -> Option<usize> {
    let all = Words(words);
    let statement = statement_of(&all);
    if matches!(statement.command, Some("attach" | "detach")) {
        return None;
    }
    let mut base = Frame {
        kind: Kind::Values,
        clause: None,
    };
    let mut frames: Vec<Frame> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let inside = !frames.is_empty();
        let frame = frames.last_mut().unwrap_or(&mut base);
        if word == "(" {
            let kind = group_kind(&all, i, frame, &statement);
            frames.push(Frame { kind, clause: None });
        } else if word == ")" && inside {
            frames.pop();
        } else if clause_at(&all, i, &statement) {
            frame.clause = Some(word);
        } else if word.starts_with('\'') && !quoted_value(&all, i, frame, &statement) {
            return Some(i);
        }
    }
    None
}
