//! `src/kinds/index.js`: the list of all kinds, `pub fn all() -> Kinds`, which `ksproxy`, `start` and `commands` take.
//! It is written by the session that puts the kinds together.

use std::sync::Arc;

use ksp_base::traits::{Kind, Kinds};

/// Every kind, in the order of `KINDS`: the order of opening, of the session file, of the agent notes and of the tools.
pub fn all() -> Kinds {
    let list: Vec<Arc<dyn Kind>> = vec![
        Arc::new(ksp_ssh::SshKind),
        Arc::new(ksp_kube::KubeKind),
        Arc::new(ksp_local::LocalKind),
        Arc::new(ksp_http::http::Http),
        Arc::new(ksp_data::command::CommandKind),
        Arc::new(ksp_http::elasticsearch::ELASTICSEARCH),
        Arc::new(ksp_http::rabbitmq::RABBITMQ),
        Arc::new(ksp_data::redis::RedisKind),
        Arc::new(ksp_sql::postgres::kind()),
        Arc::new(ksp_sql::mysql::kind()),
        Arc::new(ksp_sql::sqlite::Sqlite),
        Arc::new(ksp_sql::oracle::Oracle),
        Arc::new(ksp_data::mongodb::MongodbKind),
        Arc::new(ksp_data::kafka::KafkaKind::default()),
        Arc::new(ksp_sql::cassandra::Cassandra),
        Arc::new(ksp_mcpkind::kind::McpKind::default()),
        Arc::new(ksp_sql::mssql::Mssql),
    ];
    Kinds(list)
}
