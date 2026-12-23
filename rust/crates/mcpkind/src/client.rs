//! src/kinds/engines/mcp-client.js: the MCP client engine.

pub mod outcome;
pub mod report;
pub mod text;

pub use outcome::{End, HttpError, Outcome};
pub use report::{Again, Report, ReportKind};
pub use text::{clean_line, end_text, shown_text};

#[cfg(test)]
mod tests;
