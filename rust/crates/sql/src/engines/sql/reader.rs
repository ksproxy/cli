//! The words of a text, read unit by unit as the JavaScript reads them: a place is a place in UTF-16 units, and a
//! character above U+FFFF is two units there.

use super::sqlite_names::sqlite_name_at;
use super::{Dialect, LITERAL_STAR, MAX_STATEMENT_BYTES, MYSQL_CLIENT_WORDS, REST, SQLITE_NAME_TEXT};
use ksp_base::allowlist::AllowError;
use ksp_base::js;

/// The most characters of a number and of a word that a refusal shows.
const SHOWN_PART: usize = 20;

pub(super) fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The units as text; only ever whole characters here.
pub(super) fn string(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

/// The unit as an ASCII character; None for any other unit and past the end.
pub(super) fn ascii(text: &[u16], at: usize) -> Option<char> {
    let unit = *text.get(at)?;
    char::from_u32(u32::from(unit)).filter(char::is_ascii)
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The dialects whose statement is one line, with the name of such a statement: their client programs read line by line,
/// also inside a quoted text, and may take a later line as a command of their own. cqlsh ends such a command at the line
/// break, sqlcmd takes GO and its commands at the start of every line, and sqlplus ends a statement at a blank line, at
/// "/" and after a ";".
fn one_line(dialect: Dialect) -> Option<&'static str> {
    match dialect {
        Dialect::Cql => Some("a cql statement"),
        Dialect::Tsql => Some("a tsql statement"),
        Dialect::Oracle => Some("an oracle statement"),
        Dialect::Postgres | Dialect::Mysql | Dialect::Sqlite => None,
    }
}

/// Whether `c` may stand in a word. In oracle $ and # stand only inside a name (v$session, serial#).
fn is_sign(dialect: Dialect, c: char) -> bool {
    is_word(c)
        || match dialect {
            Dialect::Tsql => matches!(c, '@' | '#' | '$'),
            Dialect::Oracle => matches!(c, '$' | '#'),
            _ => false,
        }
}

/// Whether a word starts at `at`. In tsql @a is a variable, #a a temporary table and $action a column of its own.
fn word_starts_at(text: &[u16], at: usize, dialect: Dialect) -> bool {
    ascii(text, at).is_some_and(|c| {
        let letter = |c: char| c.is_ascii_alphabetic() || c == '_';
        is_word(c)
            || dialect == Dialect::Tsql
                && (matches!(c, '@' | '#') || c == '$' && ascii(text, at + 1).is_some_and(letter))
    })
}

/// The end of the word that goes on at `at`.
fn word_end(text: &[u16], at: usize, dialect: Dialect) -> usize {
    let mut end = at;
    while ascii(text, end).is_some_and(|c| is_sign(dialect, c)) {
        end += 1;
    }
    end
}

/// Whether the mark around a text of cql, in which a quote is a character like any other, stands at `at`.
fn dollars_at(text: &[u16], at: usize) -> bool {
    ascii(text, at) == Some('$') && ascii(text, at + 1) == Some('$')
}

fn quotes(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Postgres => "'\"",
        Dialect::Mysql => "'\"`",
        Dialect::Sqlite => "'\"`[",
        Dialect::Cql | Dialect::Oracle => "'\"",
        Dialect::Tsql => "'\"[",
    }
}

fn is_control(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{7f}'..='\u{9f}')
}

pub fn statement_not_text() -> AllowError {
    AllowError::new("the statement must be a string", "invalid statement")
}

fn refused(message: impl Into<String>, short: &str) -> AllowError {
    AllowError::new(message, short)
}

fn describe_unit(unit: u16) -> String {
    match char::from_u32(u32::from(unit)) {
        Some(c) if unit <= 0x7e => format!("\"{c}\""),
        _ => format!("U+{unit:04X}"),
    }
}

/// Why a backslash inside a quoted text is refused. In the other dialects the server and its client read it as a plain
/// character, and so does the reader. T-SQL joins two lines at a backslash, but its statements are one line.
fn backslash_why(dialect: Dialect) -> Option<&'static str> {
    Some(match dialect {
        Dialect::Postgres => "postgres reads it as an escape when standard_conforming_strings is off",
        Dialect::Mysql => "mysql reads it as an escape",
        Dialect::Sqlite => {
            "sqlite reads it as a plain character, but postgres and mysql read it as an escape, so a rule could not tell which is meant"
        }
        Dialect::Cql | Dialect::Tsql | Dialect::Oracle => return None,
    })
}

/// The end of the quoted text that starts at `at`: a doubled quote is the only escape, in tsql also
/// a doubled "]" in a name in square brackets; a backslash inside is refused by `backslash_why`. A name of oracle has no
/// escape, so a doubled quote there is refused. A sqlite name in square brackets ends at the first "]" and has no escape,
/// so a "]]" there is refused.
fn quoted_end(text: &[u16], at: usize, dialect: Dialect) -> Result<usize, AllowError> {
    let quote = ascii(text, at).unwrap_or('\'');
    let close = if quote == '[' { ']' } else { quote };
    let mut j = at + 1;
    while j < text.len() {
        if ascii(text, j) == Some(close) {
            if ascii(text, j + 1) != Some(close) {
                return Ok(j + 1);
            }
            if dialect == Dialect::Sqlite && quote == '[' {
                return Err(refused(
                    "a \"]\" inside a name in square brackets is not allowed: sqlite has no escape for it and ends the name at the first \"]\"",
                    "bracket in name",
                ));
            }
            if dialect == Dialect::Oracle && quote == '"' {
                return Err(refused(
                    "a '\"\"' inside a name in double quotes is not allowed: oracle has no escape for a double quote in a name",
                    "quote in name",
                ));
            }
            j += 2;
        } else {
            if ascii(text, j) == Some('\\')
                && let Some(why) = backslash_why(dialect)
            {
                return Err(refused(
                    format!("a backslash inside a quoted text is not allowed: {why}"),
                    "backslash",
                ));
            }
            j += 1;
        }
    }
    Err(refused(
        format!("the quote {quote} is not closed"),
        "unterminated quote",
    ))
}

/// The end of the text of cql that starts at `at` with $$: the next $$ ends it, and nothing in it is an escape.
fn dollar_end(text: &[u16], at: usize) -> Result<usize, AllowError> {
    let close = (at + 2..text.len()).find(|&j| dollars_at(text, j));
    close
        .map(|close| close + 2)
        .ok_or_else(|| refused("the quote $$ is not closed", "unterminated quote"))
}

/// A word that touches a quote is a prefixed string. In sqlite, x and a single quote start a blob literal, one word
/// with the quoted text, and so does N'..' in tsql and oracle, a plain text of Unicode. The end of the word, which starts before `j`.
fn check_prefix(text: &[u16], word: &str, j: usize, dialect: Dialect) -> Result<usize, AllowError> {
    let Some(next) = ascii(text, j) else { return Ok(j) };
    if dialect == Dialect::Sqlite && word == "x" && next == '\'' {
        return quoted_end(text, j, dialect);
    }
    if dialect == Dialect::Cql && dollars_at(text, j) {
        return Err(refused(
            format!("a prefixed string ({word}$$...) is not allowed: write a plain quoted string"),
            "prefixed string",
        ));
    }
    if matches!(dialect, Dialect::Tsql | Dialect::Oracle) && word == "n" && next == '\'' {
        return quoted_end(text, j, dialect);
    }
    if quotes(dialect).contains(next) {
        if dialect == Dialect::Postgres && word == "e" && next == '\'' {
            return Err(refused(
                "an escape string (E'...') is not allowed: write a plain quoted string",
                "escape string",
            ));
        }
        return Err(refused(
            format!("a prefixed string ({word}{next}...) is not allowed: write a plain quoted string"),
            "prefixed string",
        ));
    }
    let quoted = ascii(text, j + 1).is_some_and(|c| quotes(Dialect::Postgres).contains(c));
    if dialect == Dialect::Postgres && word == "u" && next == '&' && quoted {
        return Err(refused(
            "a unicode escape string (U&'...') is not allowed: write a plain quoted string",
            "prefixed string",
        ));
    }
    Ok(j)
}

// The number of the JavaScript (NUMBER), a sticky pattern with the flag i: each function gives the end of the longest
// form that it takes from `at`, or None.

fn digit(c: char) -> bool {
    c.is_ascii_digit()
}

fn hex(c: char) -> bool {
    c.is_ascii_hexdigit()
}

fn binary(c: char) -> bool {
    c == '0' || c == '1'
}

fn octal(c: char) -> bool {
    ('0'..='7').contains(&c)
}

/// `X+(?:_X+)*`
fn run(text: &[u16], at: usize, of: fn(char) -> bool) -> Option<usize> {
    let some = |from: usize| {
        let mut end = from;
        while ascii(text, end).is_some_and(of) {
            end += 1;
        }
        (end > from).then_some(end)
    };
    let mut end = some(at)?;
    while ascii(text, end) == Some('_') {
        match some(end + 1) {
            Some(next) => end = next,
            None => break,
        }
    }
    Some(end)
}

/// `e[+-]?DIGIT_RUN`
fn exponent(text: &[u16], at: usize) -> Option<usize> {
    if !matches!(ascii(text, at), Some('e' | 'E')) {
        return None;
    }
    let from = if matches!(ascii(text, at + 1), Some('+' | '-')) {
        at + 2
    } else {
        at + 1
    };
    run(text, from, digit)
}

/// `0x_?[0-9a-f]+(?:_[0-9a-f]+)*` and its binary and octal forms.
fn based(text: &[u16], at: usize, letter: char, of: fn(char) -> bool) -> Option<usize> {
    if ascii(text, at) != Some('0') || !ascii(text, at + 1).is_some_and(|c| c.eq_ignore_ascii_case(&letter)) {
        return None;
    }
    let under = usize::from(ascii(text, at + 2) == Some('_'));
    run(text, at + 2 + under, of)
}

fn decimal(text: &[u16], at: usize) -> Option<usize> {
    let end = if ascii(text, at) == Some('.') {
        run(text, at + 1, digit)?
    } else {
        let mut end = at;
        while ascii(text, end).is_some_and(digit) {
            end += 1;
        }
        if end == at {
            return None;
        }
        if ascii(text, end) == Some('.') {
            run(text, end + 1, digit).unwrap_or(end + 1)
        } else {
            let mut under = end;
            while ascii(text, under) == Some('_') && ascii(text, under + 1).is_some_and(digit) {
                under += 2;
                while ascii(text, under).is_some_and(digit) {
                    under += 1;
                }
            }
            match ascii(text, under) {
                Some('.') => run(text, under + 1, digit)
                    .or_else(|| exponent(text, under + 1).map(|_| under + 1))
                    .unwrap_or(under),
                _ => under,
            }
        }
    };
    Some(exponent(text, end).unwrap_or(end))
}

/// The end of the ASCII characters of `of` that start at `at`.
fn while_is(text: &[u16], at: usize, of: fn(char) -> bool) -> usize {
    let mut end = at;
    while ascii(text, end).is_some_and(of) {
        end += 1;
    }
    end
}

/// The end of a duration of cql, `(?:[0-9]+(?:mo|ms|us|ns|[ywdhms]))+`.
fn duration(text: &[u16], at: usize) -> Option<usize> {
    let mut end = at;
    loop {
        let unit = while_is(text, end, digit);
        let letter = |i: usize| ascii(text, i).map(|c| c.to_ascii_lowercase());
        let size = match (letter(unit), letter(unit + 1)) {
            _ if unit == end => 0,
            (Some('m'), Some('o' | 's')) | (Some('u' | 'n'), Some('s')) => 2,
            (Some('y' | 'w' | 'd' | 'h' | 'm' | 's'), _) => 1,
            _ => 0,
        };
        if size == 0 {
            return (end > at).then_some(end);
        }
        end = unit + size;
    }
}

/// The end of the number at `at` in a dialect whose server is known to read exactly these. cql: a blob, a duration
/// (1h30m) or a number. tsql: a blob or a number. oracle: a number, with an f or a d after it for its type.
fn own_number(text: &[u16], at: usize, dialect: Dialect) -> usize {
    if dialect != Dialect::Oracle && ascii(text, at) == Some('0') && matches!(ascii(text, at + 1), Some('x' | 'X')) {
        return while_is(text, at + 2, hex);
    }
    if dialect == Dialect::Cql
        && let Some(end) = duration(text, at)
    {
        return end;
    }
    let mut end = while_is(text, at, digit);
    if ascii(text, end) == Some('.') {
        end = while_is(text, end + 1, digit);
    }
    if matches!(ascii(text, end), Some('e' | 'E')) {
        let from = end + 1 + usize::from(matches!(ascii(text, end + 1), Some('+' | '-')));
        let to = while_is(text, from, digit);
        end = if to > from { to } else { end };
    }
    let typed = dialect == Dialect::Oracle
        && matches!(ascii(text, end), Some('f' | 'F' | 'd' | 'D'))
        && !ascii(text, end + 1).is_some_and(|c| is_sign(dialect, c));
    end + usize::from(typed)
}

/// The number that starts at `at`, a digit or a "." before one, and the word that touches it, or None when none does.
/// A server ends a number where its form ends, and reads the letters after it as a word of their own. An e after a "."
/// that starts no exponent counts too: MySQL, and older MariaDB servers, drop such a number and read on. A
/// dialect of `own_number` has its own forms.
pub(super) fn touched_number(text: &[u16], at: usize, dialect: Dialect) -> Option<(usize, usize)> {
    if matches!(dialect, Dialect::Cql | Dialect::Tsql | Dialect::Oracle) {
        let end = own_number(text, at, dialect);
        let word = word_end(text, end, dialect);
        return (word > end).then_some((end, word));
    }
    let end = based(text, at, 'x', hex)
        .or_else(|| based(text, at, 'b', binary))
        .or_else(|| based(text, at, 'o', octal))
        .or_else(|| decimal(text, at))?;
    let next = ascii(text, end);
    let after = match next {
        Some(c) if c.is_ascii_alphabetic() => {
            let second = ascii(text, end + 1);
            let goes_on = second.is_some_and(is_word)
                || (second == Some('&') && matches!(ascii(text, end + 2), Some('\'' | '"')));
            (!goes_on).then_some(Some(c))
        }
        Some(c) if c.is_ascii_digit() => None,
        _ => Some(None),
    };
    if let Some(after) = after {
        let point = (at..end).any(|i| ascii(text, i) == Some('.'));
        if !(point && matches!(after, Some('e' | 'E'))) {
            return None;
        }
    }
    Some((end, word_end(text, end, dialect)))
}

fn quote_a_name(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Postgres => "\"...\"",
        Dialect::Mysql => "backticks",
        Dialect::Sqlite => "\"...\", backticks or [...]",
        Dialect::Cql | Dialect::Oracle => "\"...\"",
        Dialect::Tsql => "[...] or \"...\"",
    }
}

/// Refuses a statement in which the number at `at` touches a word. The text shows the end of a long number and the
/// start of a long word, so the place where they touch is always seen.
fn check_number(text: &[u16], at: usize, dialect: Dialect) -> Result<(), AllowError> {
    match touched_number(text, at, dialect) {
        Some((end, word_end)) => Err(touching(text, at, (end, word_end), dialect)),
        None => Ok(()),
    }
}

/// The refusal of the number from `at` to `end` that touches the word from there to `word_end`.
fn touching(text: &[u16], at: usize, (end, word_end): (usize, usize), dialect: Dialect) -> AllowError {
    // A "." right after a name, quoted or not: it joins the two names and is no part of the second one (shop.2fa).
    let joins =
        ascii(text, at) == Some('.') && at > 0 && ascii(text, at - 1).is_some_and(|c| is_word(c) || "\"`]".contains(c));
    let from = if joins { at + 1 } else { at };
    let shown_from = from.max(end.saturating_sub(SHOWN_PART));
    let shown_to = word_end.min(end + SHOWN_PART);
    let shown = string(text.get(shown_from..shown_to).unwrap_or_default());
    refused(
        format!(
            "a number that touches a word is not allowed ({shown}): write a space after the number, or, when it is a name, quote it with {}",
            quote_a_name(dialect)
        ),
        "number touches a word",
    )
}

/// The end of the uuid at `at`, one word of cql though it stands without quotes; `hex` says which digits it may have.
pub(super) fn uuid_end(text: &[u16], at: usize, hex: fn(char) -> bool) -> Option<usize> {
    let mut end = at;
    for (i, size) in [8, 4, 4, 4, 12].into_iter().enumerate() {
        if i > 0 {
            if ascii(text, end) != Some('-') {
                return None;
            }
            end += 1;
        }
        if !(end..end + size).all(|j| ascii(text, j).is_some_and(hex)) {
            return None;
        }
        end += size;
    }
    Some(end)
}

/// A hexadecimal digit as the reader gives it.
pub(super) fn small_hex(c: char) -> bool {
    matches!(c, '0'..='9' | 'a'..='f')
}

/// The end of the uuid of cql that starts at `at`, or None. Right after a "-" the server may read the sign and the first
/// digits as one number, and the rest as other words, so there it is refused, as is one that touches a word.
fn uuid_at(text: &[u16], at: usize, dialect: Dialect) -> Result<Option<usize>, AllowError> {
    if dialect != Dialect::Cql {
        return Ok(None);
    }
    let Some(end) = uuid_end(text, at, hex) else {
        return Ok(None);
    };
    if at > 0 && ascii(text, at - 1) == Some('-') {
        return Err(refused(
            "a \"-\" right before a uuid is not allowed: the server may read the sign and the first digits as one number; write a space between them",
            "sign touches a uuid",
        ));
    }
    match word_end(text, end, dialect) {
        word if word > end => Err(touching(text, at, (end, word), dialect)),
        _ => Ok(Some(end)),
    }
}

fn refuse_comment(dialect: Dialect, versioned: bool) -> AllowError {
    if versioned {
        return refused(
            "a comment is not allowed; mysql runs the text of a /*! comment as SQL",
            "comment",
        );
    }
    let statement = one_line(dialect).map_or_else(|| format!("a {} statement", dialect.name()), str::to_owned);
    refused(format!("a comment is not allowed in {statement}"), "comment")
}

/// The length of `$tag$` or `$$` at `at`.
fn dollar_quote(text: &[u16], at: usize) -> bool {
    let mut j = at + 1;
    if ascii(text, j).is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
        while ascii(text, j).is_some_and(is_word) {
            j += 1;
        }
    }
    ascii(text, j) == Some('$')
}

/// The words of `text`. `rule` is true for a rule of the allow list, where \* and ... are rule words. `starts` gets the
/// place where each word starts. A refusal gets the place where the word that it refuses starts.
fn scan(text: &[u16], dialect: Dialect, rule: bool, starts: &mut Vec<usize>) -> Result<Vec<String>, AllowError> {
    scan_words(text, dialect, rule, starts).map_err(|error| match (error.at, starts.last()) {
        (None, Some(&start)) => error.at(start),
        _ => error,
    })
}

fn scan_words(text: &[u16], dialect: Dialect, rule: bool, starts: &mut Vec<usize>) -> Result<Vec<String>, AllowError> {
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let ch = ascii(text, i);
        let next = ascii(text, i + 1);
        let space = matches!(ch, Some(' ' | '\t' | '\n' | '\r'));
        if !space {
            starts.truncate(words.len());
            starts.push(i);
        }
        let uuid = uuid_at(text, i, dialect)?;
        if uuid.is_some() {
            // One word, whatever its digits would be as numbers.
        } else if ch.is_some_and(digit) || (ch == Some('.') && next.is_some_and(digit)) {
            check_number(text, i, dialect)?;
        }
        let Some(ch) = ch else {
            let unit = text.get(i).copied().unwrap_or_default();
            return Err(not_allowed(unit));
        };
        if space {
            i += 1;
        } else if quotes(dialect).contains(ch) {
            let end = quoted_end(text, i, dialect)?;
            words.push(string(text.get(i..end).unwrap_or_default()));
            i = end;
        } else if word_starts_at(text, i, dialect) {
            let j = word_end(text, uuid.unwrap_or(i), dialect);
            let word = string(text.get(i..j).unwrap_or_default()).to_ascii_lowercase();
            let end = check_prefix(text, &word, j, dialect)?;
            words.push(word + &string(text.get(j..end).unwrap_or_default()));
            i = end;
        } else if ch == '\\' {
            if !rule || next != Some('*') {
                return Err(refused(
                    "a backslash is not allowed outside a quoted string: the database client reads it as its own command",
                    "backslash",
                ));
            }
            words.push(LITERAL_STAR.to_owned());
            i += 2;
        } else if dialect == Dialect::Cql && dollars_at(text, i) {
            let end = dollar_end(text, i)?;
            words.push(string(text.get(i..end).unwrap_or_default()));
            i = end;
        } else if ch == '$' && dialect == Dialect::Tsql {
            // The mark of money ($5), or the start of a variable of sqlcmd, $(NAME): a word that a rule can see.
            words.push(ch.to_string());
            i += 1;
        } else if dialect == Dialect::Oracle && matches!(ch, '$' | '#') {
            return Err(refused(
                format!("\"{ch}\" is allowed only inside a name or a quoted text"),
                "sign outside a name",
            ));
        } else if ch == '$' {
            if dialect == Dialect::Postgres && dollar_quote(text, i) {
                return Err(refused(
                    "dollar-quoted text is not allowed: write a plain quoted string",
                    "dollar quote",
                ));
            }
            return Err(refused("\"$\" is not allowed outside a quoted string", "dollar sign"));
        } else if (ch == '-' && next == Some('-'))
            || (ch == '/' && next == Some('*'))
            || (ch == '#' && dialect == Dialect::Mysql)
            || (ch == '/' && next == Some('/') && dialect == Dialect::Cql)
        {
            let versioned = ch == '/' && dialect == Dialect::Mysql && ascii(text, i + 2) == Some('!');
            return Err(refuse_comment(dialect, versioned));
        } else if rule && ch == '.' && next == Some('.') && ascii(text, i + 2) == Some('.') {
            words.push(REST.to_owned());
            i += REST.len();
        } else if ch == '[' && dialect == Dialect::Mysql {
            return Err(refused(
                "\"[\" is not allowed outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks",
                "square bracket",
            ));
        } else if "(),.=<>+-*/%!|&^~:;[]{}?@#".contains(ch)
            // Marks that start a parameter in sqlite. Its name(...) form takes every character up to ")" or a blank.
            && !(dialect == Dialect::Sqlite && "@:#".contains(ch))
        {
            words.push(ch.to_string());
            i += 1;
        } else {
            return Err(not_allowed(text.get(i).copied().unwrap_or_default()));
        }
    }
    Ok(words)
}

fn not_allowed(unit: u16) -> AllowError {
    refused(
        format!("character {} is not allowed outside a quoted text", describe_unit(unit)),
        "character not allowed",
    )
}

/// The checks on the whole text, the words, then: a ";" only as the very last word, which is dropped; not empty.
fn read_words(text: &str, dialect: Dialect, rule: bool) -> Result<Vec<String>, AllowError> {
    if text.len() > MAX_STATEMENT_BYTES {
        return Err(refused(
            format!("the statement is longer than {MAX_STATEMENT_BYTES} bytes"),
            "statement too long",
        ));
    }
    let text = units(text);
    let control = text
        .iter()
        .position(|&u| char::from_u32(u32::from(u)).is_some_and(is_control));
    if let Some(at) = control {
        return Err(refused("the statement contains a control character", "control character").at(at));
    }
    let mut words = scan(&text, dialect, rule, &mut Vec::new())?;
    if let Some(semicolon) = words.iter().position(|w| w == ";") {
        if semicolon + 1 != words.len() {
            return Err(refused(
                "only one statement is allowed: \";\" may only end it",
                "more than one statement",
            ));
        }
        words.pop();
    }
    if words.is_empty() {
        return Err(refused("the statement is empty", "empty statement"));
    }
    Ok(words)
}

/// A line that the sqlite3 client takes as the end of a statement, as if it were ";".
fn is_end_line(line: &str) -> bool {
    let line = line.trim_matches([' ', '\t', '\r']);
    line == "/" || line.eq_ignore_ascii_case("go")
}

const DELIMITER_LINE_TEXT: &str = "a line of a mysql statement may not start with \"delimiter\": the mysql client reads such a line in its own way; write a space before it";

fn starts_with_delimiter(text: &str) -> bool {
    const WORD: &[u8] = b"delimiter";
    text.as_bytes()
        .get(..WORD.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(WORD))
}

/// The place, in UTF-16 units, of the first "delimiter" that the mysql client may read as its command: the first word
/// of the text when a line follows it, with any white space before it, or the start of a later line, also inside quotes.
fn delimiter_line(text: &str) -> Option<usize> {
    let first = js::trim_start(text);
    if starts_with_delimiter(first) && first.contains('\n') {
        return Some(js::len(text) - js::len(first));
    }
    text.match_indices('\n')
        .map(|(at, _)| text.split_at(at + 1))
        .find(|(_, after)| starts_with_delimiter(after))
        .map(|(before, _)| js::len(before))
}

/// Whether the words start a block of PL/SQL, which sqlplus reads up to a line with only "/": BEGIN, DECLARE, WITH
/// FUNCTION, WITH PROCEDURE, or CREATE [OR REPLACE] of a kind of code.
fn plsql_start(words: &[String]) -> bool {
    let mut rest = words.iter().map(String::as_str).peekable();
    match rest.next() {
        Some("begin" | "declare") => return true,
        Some("with") => return matches!(rest.next(), Some("function" | "procedure")),
        Some("create") => {}
        _ => return false,
    }
    if rest.next_if_eq(&"or").is_some() && rest.next() != Some("replace") {
        return false;
    }
    match rest.next() {
        Some("editionable" | "noneditionable") => is_code(rest.next()),
        Some("and") => {
            matches!(rest.next(), Some("resolve" | "compile")) && {
                rest.next_if_eq(&"noforce");
                rest.next() == Some("java")
            }
        }
        Some("noforce") => rest.next() == Some("java"),
        word => word == Some("java") || is_code(word),
    }
}

fn is_code(word: Option<&str>) -> bool {
    matches!(
        word,
        Some("procedure" | "function" | "type" | "trigger" | "package" | "library")
    )
}

/// Refuses what a client program of `one_line` would cut in another way than the reader, or would never run: a line break
/// anywhere, the line and paragraph separators of Unicode too; a batch of cql that does not end with APPLY BATCH, for
/// which cqlsh waits; and for sqlplus a "-" at the end, which joins the next line, and a block of PL/SQL.
fn check_one_line(text: &str, words: &[String], dialect: Dialect, name: &str) -> Result<(), AllowError> {
    if let Some((before, _)) = text.split_once(['\r', '\n', '\u{2028}', '\u{2029}']) {
        let message = format!("{name} is one line: write it without a line break");
        return Err(refused(message, "line break").at(js::len(before)));
    }
    let first = words.first().map(String::as_str);
    if dialect == Dialect::Cql && first == Some("begin") && !words.ends_with(&["apply".to_owned(), "batch".to_owned()])
    {
        return Err(refused(
            "a statement that starts with BEGIN must end with APPLY BATCH: cqlsh waits for the end of the batch and runs nothing",
            "unfinished batch",
        ));
    }
    if dialect == Dialect::Oracle && words.last().is_some_and(|word| word == "-") {
        return Err(refused(
            "an oracle statement may not end with \"-\": sqlplus reads such a line as one that goes on",
            "line continuation",
        ));
    }
    if dialect == Dialect::Oracle && plsql_start(words) {
        return Err(refused(
            "a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is not allowed: sqlplus runs one only after a line with \"/\", so nothing would run",
            "plsql block",
        ));
    }
    Ok(())
}

/// The words of one statement: unquoted words lower-cased, a quoted string or name one word as written, each
/// punctuation mark one word. A command of the mysql client is one line, and the client reads the rest of the line as
/// its arguments: a mysql statement whose first word is a client word may hold no line break. The
/// other checks of a client program are those of `check_one_line`.
pub fn read_statement(text: &str, dialect: Dialect) -> Result<Vec<String>, AllowError> {
    let words = read_words(text, dialect, false)?;
    let first = words.first().map(String::as_str).unwrap_or_default();
    if dialect == Dialect::Mysql && MYSQL_CLIENT_WORDS.contains(&first) && text.contains(['\r', '\n']) {
        return Err(refused(
            format!(
                "a statement that starts with a word of the mysql client (\"{first}\") is one line: write it without a line break"
            ),
            "client command line",
        ));
    }
    if dialect == Dialect::Mysql
        && let Some(at) = delimiter_line(text)
    {
        return Err(refused(DELIMITER_LINE_TEXT, "client command line").at(at));
    }
    if let Some(name) = one_line(dialect) {
        check_one_line(text, &words, dialect, name)?;
    }
    if dialect == Dialect::Sqlite && text.split('\n').any(is_end_line) {
        return Err(refused(
            "only one statement is allowed: the sqlite3 client ends a statement at a line of only \"go\" or \"/\"",
            "more than one statement",
        ));
    }
    if dialect == Dialect::Sqlite && sqlite_name_at(&words).is_some() {
        return Err(refused(SQLITE_NAME_TEXT, "string as name"));
    }
    Ok(words)
}

/// The place in the text, in UTF-16 units, where each word of `read_statement` starts, for a text that it read.
pub fn word_starts(text: &str, dialect: Dialect) -> Result<Vec<usize>, AllowError> {
    let mut starts = Vec::new();
    scan(&units(text), dialect, false, &mut starts)?;
    Ok(starts)
}

/// A word rule split by the same reader: * is one word, \* the SQL star, ... the rest, only as the last word.
pub fn split_rule(rule: &str, dialect: Dialect) -> Result<Vec<String>, AllowError> {
    let words = read_words(rule, dialect, true)?;
    if words
        .iter()
        .position(|w| w == REST)
        .is_some_and(|at| at + 1 != words.len())
    {
        return Err(refused("\"...\" is only allowed as the last word", "rest not last"));
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::delimiter_line;

    // No text reaches this through read_statement, which refuses such a blank first; the place is in UTF-16 units all
    // the same.
    #[test]
    fn the_place_after_a_blank_beyond_ascii_is_in_utf16_units() {
        assert_eq!(delimiter_line("\u{a0}delimiter\nx"), Some(1));
        assert_eq!(delimiter_line("\u{2028}\u{a0}delimiter\nx"), Some(2));
    }
}
