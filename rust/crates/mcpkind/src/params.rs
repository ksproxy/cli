//! The two ways in which the JavaScript decodes the text of an address: `decodeURIComponent`, and `URLSearchParams`.

/// The bytes of a text with each `%XX` decoded; None for a `%` that no two hex digits follow, when `strict`.
fn percent_decoded(text: &str, strict: bool, plus_is_space: bool) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    let hex = |b: &u8| char::from(*b).to_digit(16);
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte == b'%' {
            if let [high, low, more @ ..] = after
                && let (Some(high), Some(low)) = (hex(high), hex(low))
            {
                out.push((high * 16 + low) as u8);
                rest = more;
                continue;
            }
            if strict {
                return None;
            }
        }
        out.push(if plus_is_space && byte == b'+' { b' ' } else { byte });
    }
    Some(out)
}

/// `decodeURIComponent(text)`, or None where it throws.
pub fn decode_component(text: &str) -> Option<String> {
    String::from_utf8(percent_decoded(text, true, false)?).ok()
}

/// The names and values of a query, with or without its "?", as `URLSearchParams` reads them.
pub fn search_params(search: &str) -> Vec<(String, String)> {
    let decode =
        |text: &str| String::from_utf8_lossy(&percent_decoded(text, false, true).unwrap_or_default()).into_owned();
    let pairs = search
        .strip_prefix('?')
        .unwrap_or(search)
        .split('&')
        .filter(|pair| !pair.is_empty());
    pairs
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect()
}
