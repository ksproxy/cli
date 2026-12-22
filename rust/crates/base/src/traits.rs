//! The interfaces between the parts (rust/INTERFACES.md). Not all written yet.

use std::future::Future;
use std::pin::Pin;

/// The future of a trait function, which `dyn` can hold.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
