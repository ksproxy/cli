//! How the rules of the http engine match a request, of src/kinds/engines/http.js: which words a rule names, the checks
//! that a rule passes only by naming what they test, and the decision.

use crate::allowlist::{
    Allow, Decision, MATCH_TIME, Refusal, Refused, Trace, decide_named_with, is_regex_rule, match_named, match_words,
    trace_when_marking, with_at,
};
use crate::http::request::{BODY_WORD, METHODS, Request, RequestOptions, request_words};
use crate::http::rule::{Split, split_rule};
use crate::{js, text};
use std::cell::RefCell;
use std::time::Instant;

/// Query names that many web frameworks read as the method of the request: a rule that allows a POST could send a
/// DELETE.
pub const METHOD_OVERRIDES: [&str; 4] = [
    "_method",
    "x-http-method-override",
    "x-method-override",
    "x-http-method",
];

/// The ending of the reason of a check that ran with no rule: no rule matched the request, or "any".
const NOT_NAMED: &str = "no rule of this target matches this request and names it";

/// After this long, counted from the start of a decision, no other form of a refused request is tried: the passes only
/// choose the words of the refusal, and a slow regex rule would else run once for each.
const OTHER_FORMS_TIME: std::time::Duration = MATCH_TIME;

/// How much of a rule a refusal shows.
const RULE_CLIP: usize = 64;

/// Whether a rule matches the words of a request, and which words it names. A regex rule sees the words joined by single
/// spaces, +body included, and names the words that its way number `way` of matching writes; a word rule has the one way
/// 0. A word rule matches the method and the path, and allows a body only when it ends in +body, and then requires one;
/// it names the words that its literal method and segments matched, and +body.
pub fn match_request_named(words: &[String], rule: &str, options: RequestOptions, way: usize) -> Option<Vec<bool>> {
    if is_regex_rule(rule) {
        return match_named(words, rule, way);
    }
    let split = split_rule(rule, options)?;
    if way > 0 {
        return None;
    }
    let has_body = words.last().is_some_and(|word| word == BODY_WORD);
    if split.body != has_body {
        return None;
    }
    let path = &words[..words.len() - usize::from(has_body)];
    let found = match_words(path, &split.words)?;
    Some(
        (0..words.len())
            .map(|i| found.literal.contains(&i) || (has_body && i == words.len() - 1))
            .collect(),
    )
}

/// Whether a rule matches the words of a request.
pub fn match_request_rule(words: &[String], rule: &str, options: RequestOptions) -> bool {
    match_request_named(words, rule, options, 0).is_some()
}

/// The +key: and +query: names of a rule that matched. `None` for no rule and for a regex rule, where Node gives empty
/// lists: a kind reads `None` as "names nothing".
pub fn rule_endings(rule: Option<&str>, options: RequestOptions) -> Option<Split> {
    rule.filter(|rule| !is_regex_rule(rule))
        .and_then(|rule| split_rule(rule, options))
}

/// A refusal of a check. `what` is the thing that was refused, for a refusal that a rule can pass by naming it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub refusal: Refusal,
    pub what: Option<String>,
}

/// A refusal that a rule can pass: what it refuses, and the reason that ends in `NOT_NAMED`.
pub fn not_named(what: impl Into<String>, short: impl Into<String>) -> Checked {
    let what = what.into();
    Checked {
        refusal: Refusal::new(format!("{what}: {NOT_NAMED}"), short),
        what: Some(what),
    }
}

fn at_words(checked: Checked, at: Vec<usize>) -> Checked {
    Checked {
        refusal: with_at(checked.refusal, at, None),
        ..checked
    }
}

/// The checks of the reader that a rule passes by naming what they test. `named` holds one boolean per word of
/// `request_words`; `queries` are the +query: names of the rule. A method outside `METHODS` needs the method named; a
/// query name of `METHOD_OVERRIDES`, in any letter case, needs +query: with that exact name; a body on GET or HEAD needs
/// the method and +body named. The first refusal, or `None`.
pub fn request_refusal(request: &Request, named: &[bool], queries: &[String]) -> Option<Checked> {
    let method = request.method.as_str();
    let method_named = named.first() == Some(&true);
    if !METHODS.contains(&method) && !method_named {
        let checked = not_named(format!("method {method} is not allowed"), "method not allowed");
        return Some(at_words(checked, vec![0]));
    }
    let overrides = |name: &String| METHOD_OVERRIDES.contains(&js::lower(name).as_str()) && !queries.contains(name);
    if let Some((name, _)) = request.query.iter().find(|(name, _)| overrides(name)) {
        return Some(not_named(
            format!(
                "the query name {} is refused, as a server may read it as another method",
                text::clip(name, 40)
            ),
            "method override refused",
        ));
    }
    let body_named = method_named && named.last() == Some(&true);
    if request.body.is_some() && (method == "GET" || method == "HEAD") && !body_named {
        let checked = not_named("a GET or HEAD request with a body is not allowed", "body not allowed");
        return Some(at_words(checked, vec![0, named.len().saturating_sub(1)]));
    }
    None
}

/// The check of a kind: the request, its words, which of them are named, and the rule that names them.
pub type Check<'a> = dyn Fn(&Request, &[String], &[bool], Option<&str>) -> Option<Checked> + 'a;

/// The request with its body the other way: none for a body, and a JSON body for none.
fn toggle(request: &Request) -> Request {
    Request {
        body: match request.body {
            None => Some("{}".into()),
            Some(_) => None,
        },
        ..request.clone()
    }
}

/// Each way of each rule of the list that matches the request with its body toggled, in order: `visit(rule, named, own)`
/// with `named` for the toggled request and `own` for the request as sent, +body named when it has a body. The first
/// result of `visit`, or `None`. "any" has no rules. No way is started from `until` on.
fn toggled_ways<T>(
    request: &Request,
    allow: &Allow,
    options: RequestOptions,
    until: Instant,
    visit: impl Fn(&str, &[bool], &[bool]) -> Option<T>,
) -> Option<T> {
    let Allow::Rules(rules) = allow else {
        return None;
    };
    let words = request_words(&toggle(request));
    for rule in rules {
        let mut previous: Option<Vec<bool>> = None;
        for way in 0.. {
            if Instant::now() >= until {
                return None;
            }
            let Some(named) = match_request_named(&words, rule, options, way) else {
                break;
            };
            if previous.as_ref() == Some(&named) {
                break;
            }
            let own = match request.body {
                None => named[..named.len().saturating_sub(1)].to_vec(),
                Some(_) => named.iter().copied().chain([true]).collect(),
            };
            if let Some(result) = visit(rule, &named, &own) {
                return Some(result);
            }
            previous = Some(named);
        }
    }
    None
}

fn refused(reason: String, short: String) -> Decision {
    Decision::Refused(Refused {
        reason,
        short,
        trace: trace_when_marking(|| Trace::new("check", None, Vec::new())),
        ..Refused::default()
    })
}

/// The refusal of a request that a rule of the list would allow with a body and not without one, or the other way round:
/// the first rule with a way that matches the request with the body toggled, passes the checks of that request, and
/// whose names, with +body named, also pass the checks of the request as it was sent.
fn body_refusal(
    request: &Request,
    allow: &Allow,
    check: &Check<'_>,
    options: RequestOptions,
    until: Instant,
) -> Option<Decision> {
    let toggled = toggle(request);
    let (words, sent) = (request_words(&toggled), request_words(request));
    let rule = toggled_ways(request, allow, options, until, |rule, named, own| {
        let passed =
            check(&toggled, &words, named, Some(rule)).is_none() && check(request, &sent, own, Some(rule)).is_none();
        passed.then(|| text::clip(rule, RULE_CLIP))
    })?;
    Some(match request.body {
        None => refused(
            format!("a JSON body is needed: the rule {rule} ends in +body, so it allows this request only with one"),
            "body needed".into(),
        ),
        Some(_) => refused(
            format!(
                "a body is not allowed: the rule {rule} allows this request only without one, as it does not end in +body"
            ),
            "body not allowed".into(),
        ),
    })
}

/// For a request that no rule matched: the first refusal, that a rule can pass, of the request as sent under the names of
/// the first way of a rule that matches it with the body toggled. Its reason ends in `NOT_NAMED`, which is true, as no
/// rule matched.
fn toggled_refusal(
    request: &Request,
    allow: &Allow,
    check: &Check<'_>,
    options: RequestOptions,
    until: Instant,
) -> Option<Checked> {
    let sent = request_words(request);
    toggled_ways(request, allow, options, until, |rule, _, own| {
        check(request, &sent, own, Some(rule)).filter(|checked| checked.what.is_some())
    })
}

/// The decision of a request on the http engine: the decision of the allow list with the check of the kind, every way of
/// a regex rule included. A refusal that a rule can pass names what it refuses. The decision is never changed, only the
/// reason of a refusal by a check: when a rule would allow the request with its body the other way, the refusal says so;
/// else a refusal that came from a rule that matched the request names that rule; else, when a rule matches the request
/// with its body the other way, the refusal is the one of the request under that rule. None of these is `unmatched`, so
/// none reaches a reviewer, as the refusal they replace did not. The rules are matched with the other form only while
/// `OTHER_FORMS_TIME` lasts.
pub fn decide_request(request: &Request, allow: &Allow, check: &Check<'_>, options: RequestOptions) -> Decision {
    let until = Instant::now() + OTHER_FORMS_TIME;
    let words = request_words(request);
    // The first refusal of the check, and the rule it was made under.
    let first: RefCell<Option<(Checked, Option<String>)>> = RefCell::new(None);
    let decision = decide_named_with(
        &words,
        allow,
        |args, named, rule| {
            let checked = check(request, args, named, rule)?;
            let refusal = checked.refusal.clone();
            first
                .borrow_mut()
                .get_or_insert_with(|| (checked, rule.map(str::to_owned)));
            Some(refusal)
        },
        |args, rule, way| match_request_named(args, rule, options, way),
    );
    match &decision {
        Decision::Refused(found) if !found.unmatched => {}
        _ => return decision,
    }
    if let Some(body) = body_refusal(request, allow, check, options, until) {
        return body;
    }
    if let Some((checked, Some(rule))) = first.into_inner() {
        let Some(what) = checked.what else {
            return decision;
        };
        let matched = if is_regex_rule(&rule) {
            "matches this request, but not in a way that names it"
        } else {
            "matches this request and does not name it"
        };
        return Decision::Refused(Refused {
            reason: format!("{what}: the rule {} {matched}", text::clip(&rule, RULE_CLIP)),
            short: checked.refusal.short,
            trace: decision.trace().cloned(),
            ..Refused::default()
        });
    }
    match toggled_refusal(request, allow, check, options, until) {
        Some(checked) => refused(checked.refusal.reason, checked.refusal.short),
        None => decision,
    }
}

#[cfg(test)]
mod tests;
