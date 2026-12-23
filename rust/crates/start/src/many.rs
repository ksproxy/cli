//! `startMany` of src/start-many.js: several projects in one `ksproxy start`.

use ksp_base::Env;

use crate::start::{Host, StartOptions};

pub struct Plan {
    /// None: the default project.
    pub projects: Vec<Option<String>>,
    /// `--all-projects`.
    pub every_project: bool,
    pub options: StartOptions,
}

/// `env` names no project. The exit code, or what Node throws.
pub async fn start_many(plan: Plan, env: Env, host: Host) -> Result<i32, String> {
    todo!()
}
