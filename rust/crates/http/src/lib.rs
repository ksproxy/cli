//! The part `http` of ksproxy: the kinds `http`, `elasticsearch` and `rabbitmq` (plans: rust, section 2).

pub mod block;
pub mod elasticsearch;
pub mod http;
mod pattern;
pub mod rabbitmq;
pub mod reach;
pub mod service;
