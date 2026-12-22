//! The interfaces between the parts (rust/INTERFACES.md). Not all written yet.

use crate::Object;
use std::future::Future;
use std::pin::Pin;
use tokio::io::{AsyncRead, AsyncWrite};

/// The future of a trait function, which `dyn` can hold.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The names of a kind, as docs/KINDS.md lists them.
#[derive(Debug)]
pub struct Names {
    /// The inventory key, and `kind` in the session file.
    pub key: &'static str,
    /// `--<flag>` of start and doctor, or none.
    pub flag: Option<&'static str>,
    /// The kind column of a log line, at most 4 signs.
    pub label: &'static str,
    /// The word of `REFUSED (<word> <name>)`.
    pub word: &'static str,
    /// The word of `unknown <noun> "x"`.
    pub noun: &'static str,
    /// The word of the menu hint, such as "cluster(s)".
    pub count_noun: &'static str,
}

/// The MCP tool of a kind.
#[derive(Debug)]
pub struct Tool {
    pub name: &'static str,
    /// The argument that names the target.
    pub name_key: &'static str,
    /// The argument that holds the call, and the field of the audit entry that records it.
    pub detail_key: &'static str,
    /// The call is a list of words (`args`), not a text.
    pub detail_is_array: bool,
}

/// A kind of target. More of it is added with the rest of the interface (rust/INTERFACES.md).
pub trait Kind: Send + Sync {
    fn names(&self) -> &'static Names;

    fn tool(&self) -> &'static Tool;

    /// The text of a call in a log line, for a kind whose call is an object, from what the audit entry keeps of it; it
    /// takes any value, since the log can be edited. None for every other kind.
    fn detail_text(&self, recorded: &Object) -> Option<String> {
        let _ = recorded;
        None
    }
}

/// The list of kinds, in the order of src/kinds/index.js. Every function that reads `KINDS` there takes it.
pub struct Kinds(pub Vec<Box<dyn Kind>>);

impl Kinds {
    pub fn by_key(&self, key: &str) -> Option<&dyn Kind> {
        self.0.iter().map(|kind| &**kind).find(|kind| kind.names().key == key)
    }
}

/// A stream both ways: a socket, or a stream over a shared ssh connection.
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_is_a_duplex() {
        let (one, _other) = tokio::io::duplex(8);
        let _boxed: Box<dyn Duplex> = Box::new(one);
    }
}
