//! What the MCP transport and the browser login need of `fetch`: one request, the status and headers of its reply, and
//! the body chunk by chunk. A redirect is given as it is, never followed. No time limit of its own: whoever calls drops
//! the future, or the reply, and that closes the connection.
//!
//! The one real implementation comes with the streaming fetch of ksp-base; this is its shape.

use ksp_base::traits::Boxed;

/// One request. The headers hold the credential, so it has no `Debug`.
pub struct FetchRequest<'a> {
    pub method: &'a str,
    pub url: &'a str,
    /// The names in lower case, each once.
    pub headers: &'a [(String, String)],
    pub body: Option<&'a [u8]>,
}

/// A request that got no reply, or a body that broke off. `reason`: the fixed text of the code of the error
/// (`reachReason`), when it has one; never a text of the error.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FetchError {
    pub reason: Option<&'static str>,
}

/// The body of a reply.
pub trait Chunks: Send {
    /// The next piece, or None at the end.
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>>;
}

pub struct Reply {
    pub status: u16,
    /// The names in lower case, in the order they came.
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Chunks>,
}

impl Reply {
    /// `headers.get(name)`: the values of a name joined by ", ", or None.
    pub fn header(&self, name: &str) -> Option<String> {
        header_of(&self.headers, name)
    }
}

/// `headers.get(name)` of a list of headers.
pub fn header_of(headers: &[(String, String)], name: &str) -> Option<String> {
    let values: Vec<&str> = headers
        .iter()
        .filter(|(n, _)| n == name)
        .map(|(_, value)| value.as_str())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

pub trait Fetch: Send + Sync {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>>;
}
