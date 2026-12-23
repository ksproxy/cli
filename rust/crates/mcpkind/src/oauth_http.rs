//! src/kinds/mcp/oauth-http.js: what the browser login and the engine share of HTTP.

/// What the `WWW-Authenticate` of a refused request asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    pub error: Option<String>,
    pub scope: Option<String>,
    pub resource_metadata: Option<String>,
}

/// `SCOPE_RE` (RFC 6749): printable ASCII but the space, the double quote and the backslash, 1 to 128 characters.
pub fn is_scope_name(name: &str) -> bool {
    (1..=128).contains(&name.len()) && name.bytes().all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
}
