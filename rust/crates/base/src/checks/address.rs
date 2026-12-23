//! The addresses of `src/checks.js`: the URL of a service, and what of an address looks like a secret, so that it can
//! be hidden.

use super::{Checked, InventoryError, secret_like};
use crate::connection_string::try_decoded;
use crate::js::url;
use serde_json::Value;
use std::collections::HashSet;

/// A piece of an address that looks like a secret: `at` is `path[N]` or `query[N]`, `hide` its texts as written and
/// decoded.
struct Finding {
    at: String,
    hide: Vec<String>,
}

/// `checkServiceUrl`: the address of a service that ksproxy sends requests to (the `href` of the URL). http or https:
/// TLS is the owner's choice, never required. No user name, password, query or
/// fragment.
pub fn check_service_url(value: &Value, at: &str) -> Checked<String> {
    let refused = |why: &str| Err(InventoryError(format!("{at}: {why}")));
    let Some(url) = value.as_str().and_then(url::parse) else {
        return refused("must be a URL");
    };
    if !matches!(url.protocol().as_str(), "https:" | "http:") {
        return refused("must use http or https");
    }
    if [url.username(), url.password(), url.search(), url.hash()]
        .iter()
        .any(|part| !part.is_empty())
    {
        return refused("must not contain a user name, a password, a query or a fragment");
    }
    Ok(url.href())
}

// `decodeURIComponent`, or the text as it is where that throws.
fn unescaped(text: &str) -> String {
    try_decoded(text).unwrap_or_else(|| text.to_owned())
}

// Each text once, in the order it came.
fn once(texts: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    texts.into_iter().filter(|text| seen.insert(text.clone())).collect()
}

// The pairs of the query, with the empty ones, as `url.search.slice(1).split('&')` gives them.
fn pairs(search: &str) -> impl Iterator<Item = &str> {
    search.strip_prefix('?').unwrap_or(search).split('&')
}

/// The pieces of the path and the values of the query of an address that look like a secret; N counts the non-empty
/// pieces, and the pairs, in order. A path piece has no name; a query value is checked with its name. Nothing for what
/// is no URL.
fn address_findings(href: &str) -> Vec<Finding> {
    let Some(url) = url::parse(href) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (n, piece) in url.pathname().split('/').filter(|piece| !piece.is_empty()).enumerate() {
        let plain = unescaped(piece);
        if secret_like("", &plain).is_some() || secret_like("", piece).is_some() {
            let hide = once([piece.to_owned(), plain]);
            found.push(Finding {
                at: format!("path[{n}]"),
                hide,
            });
        }
    }
    let search = url.search();
    for (n, pair) in pairs(&search).filter(|pair| !pair.is_empty()).enumerate() {
        let (name, raw) = pair.split_once('=').unwrap_or((pair, ""));
        let plain = unescaped(&raw.replace('+', " "));
        if secret_like(&unescaped(name), &plain).is_some() {
            let hide = once([raw.to_owned(), plain]);
            found.push(Finding {
                at: format!("query[{n}]"),
                hide: hide.into_iter().filter(|text| !text.is_empty()).collect(),
            });
        }
    }
    found
}

/// The address without its query, and each path piece that looks like a secret written as `[hidden]`: what the log and
/// session.json hold. None for what is no URL, where Node throws.
pub fn shown_address(href: &str) -> Option<String> {
    let url = url::parse(href)?;
    let found = address_findings(href);
    let hidden: HashSet<&str> = found
        .iter()
        .filter(|one| one.at.starts_with("path"))
        .filter_map(|one| one.hide.first().map(String::as_str))
        .collect();
    let path = url.pathname();
    let shown: Vec<&str> = path
        .split('/')
        .map(|piece| if hidden.contains(piece) { "[hidden]" } else { piece })
        .collect();
    Some(format!("{}{}", url.origin(), shown.join("/")))
}

/// The values of the query of an address of 8 characters or more, as written and decoded: the texts that an answer may
/// repeat, and that a call hides.
pub fn query_values(href: &str) -> Vec<String> {
    let search = url::parse(href).map(|url| url.search()).unwrap_or_default();
    let values = pairs(&search).map(|pair| pair.split_once('=').map_or("", |(_, value)| value));
    let both = values.flat_map(|raw| [raw.to_owned(), unescaped(&raw.replace('+', " "))]);
    once(both)
        .into_iter()
        .filter(|text| text.chars().count() >= 8)
        .collect()
}

/// Every text of an address to hide in an answer: the pieces of the path that look like a secret and the values of the
/// query of 8 characters or more.
pub fn address_hidden(href: &str) -> Vec<String> {
    let path = address_findings(href)
        .into_iter()
        .filter(|one| one.at.starts_with("path"))
        .flat_map(|one| one.hide);
    once(path.chain(query_values(href)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, is_undefined};
    use serde_json::json;

    // A call without an address, as Node is given undefined, has nothing to find.
    fn href(a: &[Value]) -> &str {
        a.first()
            .filter(|v| !is_undefined(v))
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    #[test]
    fn addresses_answer_as_node() {
        answers::check("checks", "shownAddress", |a| Ok(shown_address(href(a)).unwrap().into()));
        answers::check("checks", "queryValues", |a| Ok(query_values(href(a)).into()));
        answers::check("checks", "addressHidden", |a| Ok(address_hidden(href(a)).into()));
    }

    // test/secret-like.test.js
    #[test]
    fn a_piece_of_an_address_that_looks_like_a_secret_is_hidden() {
        let marker = "ghp_MARKERMARKER1234";
        let href = format!(
            "https://web1.example.com/hooks/{marker}/v1?tools=all&api_key=short&page=2&x=abcdefghij0123456789&e=%E2%9C%93%E2%9C%93%E2%9C%93&bad=%E0%A4%A&&n"
        );
        assert_eq!(
            address_hidden("https://web1.example.com/a%2Fb0123456789012345678901/x").len(),
            2
        );
        assert_eq!(
            shown_address(&href).as_deref(),
            Some("https://web1.example.com/hooks/[hidden]/v1")
        );
        assert_eq!(
            query_values(&href),
            ["abcdefghij0123456789", "%E2%9C%93%E2%9C%93%E2%9C%93", "%E0%A4%A"]
        );
        assert!(address_hidden(&href).iter().any(|one| one == marker));
        assert!(address_hidden("").is_empty());
    }

    // test/inventory.test.js and src/checks.js: what a URL of a service may hold.
    #[test]
    fn the_url_of_a_service_is_plain() {
        let of = |value: Value| check_service_url(&value, "e").map_err(|e| e.0);
        assert_eq!(of(json!("HTTPS://Web1:443/a/../b")), Ok("https://web1/b".into()));
        for (value, why) in [
            (json!(1), "e: must be a URL"),
            (json!("web1"), "e: must be a URL"),
            (json!("ftp://web1/"), "e: must use http or https"),
        ] {
            assert_eq!(of(value.clone()), Err(why.into()), "{value}");
        }
        for url in [
            "https://u@web1/",
            "https://:p@web1/",
            "https://web1/?a",
            "https://web1/#a",
        ] {
            let why = "e: must not contain a user name, a password, a query or a fragment";
            assert_eq!(of(json!(url)), Err(why.into()), "{url}");
        }
        assert_eq!(of(json!("https://web1/?#")), Ok("https://web1/?#".into()));
    }
}
