//! The kind `redis` (src/kinds/redis/).

pub mod connection;
mod index;
pub mod words;

pub use index::{RedisKind, check_host_name};
