//! `src/kinds/cassandra/`: not ported yet (rust/PORT-029.md, leaf rust-029-cassandra). Until then the kind is registered
//! with its names and its tool, and refuses every target.

use ksp_base::checks::{Checked, InventoryError};
use ksp_base::traits::{
    Boxed, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Tool, ValidateCtx,
};
use ksp_base::{Env, Object};
use serde_json::{Value, json};

static NAMES: Names = Names {
    key: "cassandra",
    flag: None,
    label: "cass",
    word: "cassandra",
    noun: "cassandra target",
    count_noun: "cassandra target(s)",
};

static TOOL: Tool = Tool {
    name: "cassandra_query",
    name_key: "target",
    detail_key: "query",
    detail: Detail::Text,
};

const NOT_BUILT: &str = "cassandra targets are not built yet";

#[derive(Debug, Clone, Copy, Default)]
pub struct Cassandra;

impl Kind for Cassandra {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({ "name": "cassandra_query" })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `cassandra_query { target, query, timeout_seconds? }` - not built yet."
    }

    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }

    fn validate(&self, _: &Object, place: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        Err(InventoryError(format!("{place}: {NOT_BUILT}")))
    }

    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        NOT_BUILT.to_owned()
    }

    fn open<'a>(&'a self, _: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async { Err(OpenFailed::from(NOT_BUILT.to_owned())) })
    }

    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        opened.target.clone()
    }

    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        state.to_owned()
    }

    fn back_message(&self) -> &'static str {
        NOT_BUILT
    }

    fn decide(&self, _: &Object, _: &Value, _: &Env) -> Decided {
        Decided::from(ksp_base::allowlist::AllowError {
            message: NOT_BUILT.to_owned(),
            short: NOT_BUILT.to_owned(),
            at: None,
        })
    }

    fn brokered(&self) -> bool {
        true
    }

    fn agent_section(&self, _: &Object) -> String {
        NOT_BUILT.to_owned()
    }
}
