//! What the tests of all kinds together share.
#![allow(dead_code)] // each test file takes what it needs

use ksp_base::traits::Kinds;

/// The keys of src/kinds/index.js, in its order.
pub const KEYS: [&str; 17] = [
    "ssh",
    "kubernetes",
    "local",
    "http",
    "command",
    "elasticsearch",
    "rabbitmq",
    "redis",
    "postgres",
    "mysql",
    "sqlite",
    "oracle",
    "mongodb",
    "kafka",
    "cassandra",
    "mcp",
    "mssql",
];

/// All kinds of the list.
pub fn full() -> Kinds {
    ksp_kinds::all()
}
