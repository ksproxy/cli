//! The part `web` of ksproxy: the page of `ksproxy start --view` (src/web/, the page in src/web/page/ unchanged) and the
//! rules history (src/rules-history.js). See "Wave 2" of rust/INTERFACES.md.

// Until the part is ported: its bodies are `todo!()`. The session that ports it takes this line out.
#![allow(unused_variables, dead_code)]

mod data;
pub mod fields;
mod lines;
mod lock;
pub mod page;
mod page_files;
pub mod process;
mod project_lines;
mod read;
pub mod rules_history;
mod state;
mod tally;
mod tester_route;
#[cfg(test)]
mod testing;
