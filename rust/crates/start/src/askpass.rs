//! `openAskpass` and `loginMemory` of src/start.js: the helper of the saved ssh passwords of one project.

use std::sync::Arc;

use ksp_base::traits::{Askpass, OwnerTerminal};
use ksp_base::{Env, Object};

use crate::routes::RouteList;
use crate::targets::Selection;

pub struct AskpassWanted<'a> {
    pub env: &'a Env,
    pub session_dir: &'a str,
    pub terminal: Arc<dyn OwnerTerminal>,
    pub selection: &'a Selection,
    pub routes: &'a RouteList,
    /// Of `clusters_of`.
    pub clusters: &'a [Object],
}

/// The open helper. **Drop:** its socket and program file go and its connections end; `close` waits for them.
pub struct AskpassRun(());

impl AskpassRun {
    /// `ctx.askpass`, with the memory of the logins of this run.
    pub fn askpass(&self) -> Arc<dyn Askpass> {
        todo!()
    }

    pub async fn close(&self) {
        todo!()
    }
}

/// None when no login of the run would use a saved password.
pub async fn open_askpass(wanted: AskpassWanted<'_>) -> Result<Option<AskpassRun>, String> {
    todo!()
}
