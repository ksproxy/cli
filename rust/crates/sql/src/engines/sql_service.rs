//! src/kinds/engines/sql-service.js: what postgres and mysql share: the inventory fields, the session, the decision and
//! running the client.

mod client;
mod decide;
mod kind;
pub mod relay;

pub use client::{Failure, ServerAsked, tls_failure};
pub use decide::first_writing;
pub(crate) use decide::thrown;
pub use decide::{
    Judgement, READ_ONLY_NEEDS, block_rule_warnings, blocked_line, blocked_statement, check_read_only, check_sql_allow,
    check_sql_block, decide_statement, statement_field_warnings, writes_data,
};
pub use kind::{Ask, ClientCheck, Invocation, NOT_HELD, Run, SqlKind, SqlService, TEXT_LINE, TLS, Tls, second_line};
pub(crate) use kind::{places, read_only, shown, text};

use ksp_base::checks::{Checked, InventoryError};
use ksp_base::js;
use serde_json::Value;

const MAX_HOST: usize = 253;

/// `checkDbHost`: letters, digits, "." and "-", not starting with "-".
pub fn check_db_host(value: Option<&Value>, place: &str) -> Checked<String> {
    let host = value.and_then(Value::as_str).filter(|host| {
        host.len() <= MAX_HOST
            && host.starts_with(|c: char| c.is_ascii_alphanumeric())
            && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    });
    host.map(str::to_owned).ok_or_else(|| {
        InventoryError(format!(
            "{place}: host: must be a host name or address of letters, digits, \".\" and \"-\", at most {MAX_HOST} characters, not starting with \"-\""
        ))
    })
}

/// `checkDbName`: 1 to 63 letters, digits, "_", "-" and ".", not starting with "-". `at` is the field of the message.
pub fn check_db_name(value: Option<&Value>, at: &str) -> Checked<String> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let name = value
        .and_then(Value::as_str)
        .filter(|name| js::len(name) <= 63 && name.starts_with(part) && name.chars().all(|c| part(c) || c == '-'));
    name.map(str::to_owned).ok_or_else(|| {
        InventoryError(format!(
            "{at}: must be 1 to 63 letters, digits, \"_\", \"-\" and \".\", not starting with \"-\""
        ))
    })
}
