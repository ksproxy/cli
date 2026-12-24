//! What all parts of ksproxy stand on (plans: rust, sections 2 and 3).

pub mod allowlist;
// For tests only: a crate switches it on in its dev-dependencies, so the program does not hold it.
#[cfg(any(test, feature = "answers"))]
pub mod answers;
pub mod audit;
pub mod block;
pub mod block_words;
pub mod broker;
pub mod checks;
pub mod command;
pub mod connection_string;
pub mod credentials;
pub mod doctor;
mod env;
pub mod exec;
pub mod file_limits;
pub mod file_roots;
pub mod http;
pub mod js;
pub mod json_place;
pub mod jumps;
pub mod local_folder;
pub mod login_texts;
pub mod mcp_names;
pub mod opening_line;
pub mod own;
pub mod password_login;
pub mod paths;
pub mod projects;
pub mod refs;
pub mod resp;
pub mod rules_id;
pub mod self_part;
pub mod server_change;
pub mod session;
pub mod shared;
pub mod spans;
/// For tests only, as `answers`.
#[cfg(any(test, feature = "answers"))]
pub mod stand_ins;
pub mod started;
pub mod store_file;
pub mod string_target;
pub mod text;
pub mod time;
pub mod traits;
pub mod trust;

pub use env::Env;

/// A JSON object that keeps the order of its keys: a target, a log entry, a record.
pub type Object = serde_json::Map<String, serde_json::Value>;
