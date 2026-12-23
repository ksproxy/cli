//! What the tests of all kinds together share.
#![allow(dead_code)] // each test file takes what it needs

use ksp_base::stand_ins;
use ksp_base::traits::Kinds;

/// The keys of src/kinds/index.js, in its order.
pub const KEYS: [&str; 14] = [
    "ssh", "kubernetes", "local", "http", "command", "elasticsearch", "rabbitmq", "redis", "postgres", "mysql",
    "sqlite", "mongodb", "kafka", "mcp",
];

/// The kinds that are not in `all()` yet. Their places hold the stand-ins of `ksp-base` here: real names and tools,
/// and nothing else.
pub const OPEN: [&str; 4] = ["kubernetes", "elasticsearch", "rabbitmq", "mcp"];

/// All 14 kinds in the order of the list: the real ones of `all()` and the stand-ins for those that are open.
pub fn full() -> Kinds {
    let real = ksp_kinds::all();
    let stand_in = stand_ins::kinds();
    Kinds(
        KEYS.iter()
            .map(|key| {
                real.shared(key)
                    .or_else(|| stand_in.shared(key))
                    .expect("a kind")
            })
            .collect(),
    )
}
