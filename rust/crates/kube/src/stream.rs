//! A stream to the service of a route through a cluster.

use ksp_base::traits::{Boxed, Duplex};

/// A stream that can say why it failed, as `stream.reason` and `stream.exited` of the JavaScript.
pub trait RouteStream: Duplex {
    /// Once the socket is gone: the fixed reason of a failure, or None when it ended well.
    fn exited(&self) -> Boxed<'static, Option<String>>;
}
