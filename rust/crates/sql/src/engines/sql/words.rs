//! What the kinds read from the words of a statement.

use ksp_base::js;

/// The name a word stands for: a quoted name without its quotes, a doubled quote made single, lower case. A sqlite name
/// in square brackets has no escape; a lone "[" is the postgres mark, not a name.
pub fn plain_name(word: &str) -> String {
    let inner = |mark: char| {
        let rest = word.strip_prefix(mark).unwrap_or(word);
        // `slice(1, -1)`: the last unit goes, whatever it is.
        let mut chars = rest.chars();
        chars.next_back();
        chars.as_str()
    };
    match word.chars().next() {
        Some('[') if word.len() > 1 => js::lower(inner('[')),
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
