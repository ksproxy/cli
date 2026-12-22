//! What all parts of ksproxy stand on (plans: rust, sections 2 and 3).

pub mod allowlist;
// For tests only: a crate switches it on in its dev-dependencies, so the program does not hold it.
#[cfg(any(test, feature = "answers"))]
pub mod answers;
pub mod audit;
pub mod block;
pub mod block_words;
pub mod checks;
pub mod command;
pub mod connection_string;
pub mod doctor;
pub mod exec;
pub mod file_roots;
pub mod http;
pub mod js;
pub mod json_place;
pub mod local_folder;
pub mod opening_line;
pub mod paths;
pub mod refs;
pub mod resp;
pub mod rules_id;
pub mod self_part;
pub mod server_change;
pub mod session;
pub mod shared;
pub mod spans;
pub mod stand_ins;
pub mod started;
pub mod string_target;
pub mod text;
pub mod traits;
pub mod trust;

/// An environment, as `process.env` of the JavaScript.
pub type Env = std::collections::BTreeMap<String, String>;

/// A JSON object that keeps the order of its keys: a target, a log entry, a record.
pub type Object = serde_json::Map<String, serde_json::Value>;
