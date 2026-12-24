//! What the kinds read from the words of a statement.

use super::{TSQL_STATEMENT_PAIRS, TSQL_STATEMENT_WORDS};
use ksp_base::js;

/// The name a word stands for: a quoted name without its quotes, a doubled quote made single, lower case. A tsql name
/// in square brackets has "]]" for "]"; a sqlite one has no escape and never holds it. A lone "[" is a mark, not a name.
pub fn plain_name(word: &str) -> String {
    let inner = |mark: char| {
        let rest = word.strip_prefix(mark).unwrap_or(word);
        // `slice(1, -1)`: the last unit goes, whatever it is.
        let mut chars = rest.chars();
        chars.next_back();
        chars.as_str()
    };
    match word.chars().next() {
        Some('[') if word.len() > 1 => js::lower(&inner('[').replace("]]", "]")),
        Some(quote @ ('"' | '`')) => {
            let doubled = [quote, quote].iter().collect::<String>();
            js::lower(&inner(quote).replace(&doubled, &quote.to_string()))
        }
        _ => word.to_owned(),
    }
}

fn get(words: &[String], at: usize) -> Option<&str> {
    words.get(at).map(String::as_str)
}

fn before(words: &[String], at: usize, back: usize) -> Option<&str> {
    at.checked_sub(back).and_then(|at| get(words, at))
}

/// Whether the word at `i` is a name because it comes after "@" or ".", and no keyword.
fn name_after_mark(words: &[String], i: usize) -> bool {
    matches!(before(words, i, 1), Some("@" | "."))
}

/// Whether the "(" at `i` opens the empty pair of CURRENT_USER() or CURRENT_ROLE() of a DEFINER.
fn definer_bracket(words: &[String], i: usize) -> bool {
    before(words, i, 3) == Some("definer")
        && before(words, i, 2) == Some("=")
        && matches!(before(words, i, 1), Some("current_user" | "current_role"))
        && get(words, i + 1) == Some(")")
}

/// The words of a create, alter or drop up to the first "(" or "as": where the kind of object is named.
pub fn head_words(words: &[String]) -> Vec<String> {
    let end = words.iter().enumerate().position(|(i, word)| {
        (word == "(" && !definer_bracket(words, i)) || (word == "as" && !name_after_mark(words, i))
    });
    words.get(..end.unwrap_or(words.len())).unwrap_or_default().to_vec()
}

/// The indexes [0, i] of each word i for which `f` is true.
pub fn with_first(words: &[String], f: impl Fn(&str) -> bool) -> Vec<[usize; 2]> {
    let found = words.iter().enumerate().filter(|(_, word)| f(word));
    found.map(|(i, _)| [0, i]).collect()
}

/// What `held_start` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// The words are no SET STATEMENT.
    Not,
    /// Its FOR cannot be found for certain.
    Unsure,
    /// The index of the first word of the statement after FOR.
    At(usize),
}

/// SET STATEMENT name = value [, ...] FOR statement, of MariaDB and Percona Server, runs the statement after FOR with the
/// settings before it. Its FOR cannot be found for certain when a bracket comes before the first FOR, when that FOR
/// follows VALUE, "@" or ".", or when what follows it begins no statement: a keyword, which is letters alone, or "(".
pub fn held_start(words: &[String]) -> Held {
    if get(words, 0) != Some("set") || get(words, 1) != Some("statement") {
        return Held::Not;
    }
    let Some(at) = words.iter().position(|w| w == "for") else {
        return Held::Unsure;
    };
    let next = get(words, at + 1).unwrap_or_default();
    let head = next == "(" || (!next.is_empty() && next.bytes().all(|b| b.is_ascii_lowercase()));
    if before(words, at, 1) == Some("value") || name_after_mark(words, at) || !head {
        return Held::Unsure;
    }
    let bracket = words.iter().take(at).any(|w| w == "(" || w == ")");
    if bracket { Held::Unsure } else { Held::At(at + 1) }
}

/// The indexes [i, i + 1] of each word of `firsts` that a word of `seconds` directly follows.
pub fn pairs_at(words: &[String], firsts: &[&str], seconds: &[&str]) -> Vec<[usize; 2]> {
    let pairs = words.windows(2).enumerate().filter(|(_, pair)| match pair {
        [first, second] => firsts.contains(&first.as_str()) && seconds.contains(&second.as_str()),
        _ => false,
    });
    pairs.map(|(i, _)| [i, i + 1]).collect()
}

/// The index of the ")" that closes each "(", by the index of the "(": none for a bracket that is not closed. Found once,
/// so that a statement of many brackets is read in one pass.
pub(super) fn closes_of(words: &[String]) -> Vec<Option<usize>> {
    let mut closes = vec![None; words.len()];
    let mut open = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if word == "(" {
            open.push(i);
        } else if word == ")"
            && let Some(at) = open.pop()
            && let Some(close) = closes.get_mut(at)
        {
            *close = Some(i);
        }
    }
    closes
}

fn is_row(word: Option<&str>) -> bool {
    matches!(word, Some("row" | "rows"))
}

/// Whether the FETCH at `i` is that of a page, OFFSET n ROWS FETCH NEXT m ROWS ONLY, and no statement: it stands right
/// after ROW or ROWS, NEXT or FIRST and one word or one pair of brackets follow, and then ROW or ROWS and ONLY. The FETCH
/// of a cursor has no ONLY at that place.
fn page_fetch(words: &[String], i: usize, closes: &[Option<usize>]) -> bool {
    if !is_row(before(words, i, 1)) || !matches!(get(words, i + 1), Some("next" | "first")) {
        return false;
    }
    let count = if get(words, i + 2) == Some("(") {
        closes.get(i + 2).copied().flatten()
    } else {
        Some(i + 2)
    };
    count.is_some_and(|end| is_row(get(words, end + 1)) && get(words, end + 2) == Some("only"))
}

/// The indexes of the words of a tsql statement that may begin a statement, a list [i] for each, at any place outside
/// quotes, as T-SQL needs no ";" between two statements; [i, i + 1] for each of `TSQL_STATEMENT_PAIRS`; and
/// [i, i + 1, i + 2] for each NEXT VALUE FOR, which moves a sequence inside a SELECT. A word that is only a part of its
/// statement (the SET of UPDATE) or a column counts too, also after a ".": in "select 1. kill 5" the "." belongs to the
/// number. Only the FETCH of a page (`page_fetch`) does not.
pub fn tsql_statements_at(words: &[String]) -> Vec<Vec<usize>> {
    let closes = closes_of(words);
    let found = words.iter().enumerate().filter_map(|(i, word)| {
        let next = get(words, i + 1);
        if word == "next" && next == Some("value") && get(words, i + 2) == Some("for") {
            return Some(vec![i, i + 1, i + 2]);
        }
        let pair = |[first, second]: &[&str; 2]| word == first && next == Some(second);
        if TSQL_STATEMENT_PAIRS.iter().any(pair) {
            return Some(vec![i, i + 1]);
        }
        let begins = TSQL_STATEMENT_WORDS.contains(&word.as_str());
        (begins && !(word == "fetch" && page_fetch(words, i, &closes))).then(|| vec![i])
    });
    found.collect()
}

/// The first word of a statement that is no "(", or None: the SELECT of (select 1) union (select 2).
pub fn first_in_brackets(words: &[String]) -> Option<&str> {
    words.iter().map(String::as_str).find(|word| *word != "(")
}

/// The indexes [i, i + 1] of each FOR UPDATE of an oracle statement, which locks the rows that it reads.
pub fn for_update_at(words: &[String]) -> Vec<[usize; 2]> {
    pairs_at(words, &["for"], &["update"])
}

/// The index [i] of each NEXTVAL of an oracle statement, which moves a sequence inside a SELECT: right after a ".", also
/// in double quotes. CURRVAL only reads.
pub fn sequence_next_at(words: &[String]) -> Vec<[usize; 1]> {
    let found = words
        .iter()
        .enumerate()
        .filter(|(i, word)| before(words, *i, 1) == Some(".") && plain_name(word) == "nextval");
    found.map(|(i, _)| [i]).collect()
}

/// The indexes [i, i + 1] of each WITH FUNCTION or WITH PROCEDURE of an oracle statement, PL/SQL code that the statement
/// brings with it. At its start the reader refuses it; this finds it anywhere, as in a query in brackets.
pub fn inline_routine_at(words: &[String]) -> Vec<[usize; 2]> {
    pairs_at(words, &["with"], &["function", "procedure"])
}

/// Each function called (a word followed by "(") whose plain name, alone or after its schema and a dot, is one of
/// `names` or starts with one of `prefixes`, in order: the name, with its schema when it has one, and the index of the
/// name, and of the schema too when only the name with its schema is listed. With `columns`, a listed name after a dot
/// without "(" counts too, unless it is one of them: postgres also calls a function f as x.f.
pub fn called_functions(
    words: &[String],
    names: &[&str],
    prefixes: &[&str],
    columns: Option<&[&str]>,
) -> Vec<(String, Vec<usize>)> {
    let listed = |name: &str| names.contains(&name) || prefixes.iter().any(|p| name.starts_with(p));
    let mut called = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if get(words, i + 1) != Some("(") {
            if let Some(columns) = columns
                && before(words, i, 1) == Some(".")
            {
                let name = plain_name(word);
                if listed(&name) && !columns.contains(&name.as_str()) {
                    called.push((name, vec![i]));
                }
            }
            continue;
        }
        let name = plain_name(word);
        let schema = if before(words, i, 1) == Some(".") {
            before(words, i, 2)
        } else {
            None
        };
        let qualified = match schema {
            Some(schema) => format!("{}.{name}", plain_name(schema)),
            None => name.clone(),
        };
        if listed(&name) {
            called.push((qualified, vec![i]));
        } else if listed(&qualified) {
            // Without a schema the two names are one, so there is a schema two places back here.
            called.push((qualified, vec![i.saturating_sub(2), i]));
        }
    }
    called
}

/// The name of the first of `called_functions`.
pub fn called_function(words: &[String], names: &[&str], prefixes: &[&str]) -> Option<String> {
    called_functions(words, names, prefixes, None)
        .into_iter()
        .next()
        .map(|(name, _)| name)
}
