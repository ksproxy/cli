//! The part `http` of ksproxy: the kinds `http`, `elasticsearch` and `rabbitmq` (plans: rust, section 2).

mod address;
pub mod block;
pub mod elasticsearch;
pub mod http;
mod pattern;
pub mod rabbitmq;
pub mod service;
