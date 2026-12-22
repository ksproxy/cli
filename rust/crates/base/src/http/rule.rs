//! How a word rule of the http engine is split, and what is wrong with a rule that cannot be.

use crate::http::request::{BODY_WORD, RequestOptions, UNSENDABLE, is_vhost, segment_word};
use crate::{js, text};

const MAX_ENDING_NAME: usize = 256;

/// A word rule split as a request is: the words of the method and the path, whether it ends in +body, and the names of
/// its +key: and +query: endings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub words: Vec<String>,
    pub body: bool,
    pub keys: Vec<String>,
    pub queries: Vec<String>,
}

enum Parsed {
    Rule(Split),
    /// A wrong ending, +key without +body, or CONNECT.
    Problem(String),
    /// Any other form.
    Other,
}

/// A path segment of a rule as the word rules match: * one segment, ... the rest, \* a literal star segment.
fn rule_word(segment: &str) -> String {
    match segment {
        "*" | "..." => segment.into(),
        "\\*" => "/*".into(),
        other => segment_word(other),
    }
}

/// A rule written as a request line, METHOD /path and then its endings in any order: +body once, and any number of
/// +key:NAME and +query:NAME. A whole %2F segment is a form only with `vhost`.
fn parse(rule: &str, vhost: bool) -> Parsed {
    let mut tokens = rule.split(js::is_space).filter(|t| !t.is_empty());
    let (Some(method), Some(path)) = (tokens.next(), tokens.next()) else {
        return Parsed::Other;
    };
    let upper = (1..=20).contains(&method.len()) && method.bytes().all(|b| b.is_ascii_uppercase());
    if (method != "*" && !upper) || !path.starts_with('/') {
        return Parsed::Other;
    }
    let segments: Vec<&str> = if path == "/" {
        Vec::new()
    } else {
        path[1..].split('/').collect()
    };
    let rest_is_not_last = segments
        .iter()
        .position(|s| *s == "...")
        .is_some_and(|at| at != segments.len() - 1);
    if segments.contains(&"") || (!vhost && segments.iter().any(|s| is_vhost(s))) || rest_is_not_last {
        return Parsed::Other;
    }
    let (mut body, mut keys, mut queries) = (false, Vec::new(), Vec::new());
    for ending in tokens {
        if ending == BODY_WORD {
            if body {
                return Parsed::Problem("+body is given twice".into());
            }
            body = true;
            continue;
        }
        let named = ending
            .strip_prefix("+key:")
            .map(|name| (&mut keys, name))
            .or_else(|| ending.strip_prefix("+query:").map(|name| (&mut queries, name)))
            .filter(|(_, name)| !name.is_empty() && js::len(name) <= MAX_ENDING_NAME);
        let Some((list, name)) = named else {
            return Parsed::Problem(format!(
                "\"{}\" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most {MAX_ENDING_NAME} characters",
                text::clip(ending, 40)
            ));
        };
        list.push(name.to_owned());
    }
    if !keys.is_empty() && !body {
        return Parsed::Problem("a rule with +key:NAME must also end in +body, as the key is in the body".into());
    }
    if method == UNSENDABLE {
        return Parsed::Problem(
            "the method CONNECT cannot be sent: it asks for a tunnel, and ksproxy sends one request and reads its reply"
                .into(),
        );
    }
    let words = std::iter::once(method.to_owned())
        .chain(segments.into_iter().map(rule_word))
        .collect();
    Parsed::Rule(Split {
        words,
        body,
        keys,
        queries,
    })
}

/// The rule split, or `None` when it is not a rule.
pub fn split_rule(rule: &str, options: RequestOptions) -> Option<Split> {
    match parse(rule, options.vhost_segment) {
        Parsed::Rule(split) => Some(split),
        _ => None,
    }
}

/// `None` when a word rule is good, else the text of the inventory error: the problem of the rule, or `form`, the
/// kind's text for a rule that is not a method and a path.
pub fn rule_problem(rule: &str, form: &str, options: RequestOptions) -> Option<String> {
    match parse(rule, options.vhost_segment) {
        Parsed::Rule(_) => None,
        Parsed::Problem(problem) => Some(problem),
        Parsed::Other => Some(form.to_owned()),
    }
}

/// Two names or more joined for a text: a, b and c.
fn listed(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// A +key: or +query: ending of a split rule that names nothing the kind refuses, as the text of the inventory error.
/// `key` says whether the kind refuses that body key; `keys_text` is what a +key: ending may name there; `query_names`
/// are the query names it refuses, in lower case (compared in any letter case).
pub fn ending_problem(
    split: &Split,
    key: &dyn Fn(&str) -> bool,
    keys_text: &str,
    query_names: &[&str],
) -> Option<String> {
    if let Some(lost) = split.keys.iter().find(|name| !key(name)) {
        return Some(format!(
            "+key:{} names nothing that is refused here: {keys_text}",
            text::clip(lost, 40)
        ));
    }
    let odd = split
        .queries
        .iter()
        .find(|name| !query_names.contains(&js::lower(name).as_str()))?;
    Some(format!(
        "+query:{} names nothing that is refused here: a rule may name the query names {}, in any letter case",
        text::clip(odd, 40),
        listed(query_names)
    ))
}

#[cfg(test)]
mod tests;
