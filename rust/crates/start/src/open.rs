//! `openTarget`, `openTunnel`, `closeTarget` and `prepareTargets` of src/start.js: one target opened and closed as
//! `start` does it, which `doctor` does too.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ksp_base::opening_line::Opening;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{Askpass, Boxed, Hook, Kind, Kinds, LoginCtx, Opened, Say, Stop};
use ksp_base::{Env, Object};
use ksp_inventory::projects::UsedPorts;
use ksp_secrets::secret_file::PrivateFiles;
use serde_json::Value;

use crate::routes::Routes;
use crate::targets::Selection;

/// The value of a name for one target, or why there is none (`lookup`).
pub type Lookup = Arc<dyn Fn(&str) -> Boxed<'static, Result<Found, NotFound>> + Send + Sync>;

/// What `prepare` of the kinds gave, by `KIND:NAME`.
pub type Prepared = BTreeMap<String, Value>;

/// `prepareTargets`: the socket paths, checked before anything opens; the first error.
pub fn prepare_targets(kinds: &Kinds, selection: &Selection, env: &Env) -> Result<Prepared, String> {
    todo!()
}

/// `context` of `openTarget`. The ssh connections of `OpenCtx` are made inside.
pub struct TargetContext {
    pub env: Env,
    pub session_dir: String,
    pub private_files: Option<Arc<PrivateFiles>>,
    pub secret_files: Vec<String>,
    pub secret_files_problem: Option<String>,
    pub extra_ca_bundle: Option<String>,
    pub prepared: Option<Value>,
    /// `signal`: of this target alone.
    pub stop: Stop,
    pub say: Say,
    pub login: Option<LoginCtx>,
    pub askpass: Option<Arc<dyn Askpass>>,
    pub on_refused: Option<Hook>,
    pub reconnect: bool,
    pub verbose: bool,
    pub in_screen: bool,
}

/// The route of a target with a tunnel.
pub struct TunnelWanted {
    pub route: Object,
    pub masters: Arc<Routes>,
    /// `limits.tunnelStepMs`; None: 10 s.
    pub step: Option<Duration>,
}

pub struct OpenRequest<'a> {
    pub kind: Arc<dyn Kind>,
    pub target: &'a Object,
    pub context: TargetContext,
    pub lookup: Lookup,
    /// The secrets as soon as they are read, before the trial of the tunnel.
    pub on_secrets: Option<&'a (dyn Fn(&Env) + Send + Sync)>,
    pub ports: &'a UsedPorts,
    pub tunnel: Option<TunnelWanted>,
    pub opening: Option<&'a Opening>,
    /// The warnings of the old fields of the entry.
    pub old_fields: &'a [String],
    /// start's lines for the target, one entry at a time.
    pub lifecycle: &'a (dyn Fn(Object) + Send + Sync),
    /// A stop was asked: a target that opens then is closed again and is `Late`.
    pub stopping: Stop,
}

/// An open target and the right to close it. Calls hold `Arc<Opened>`; only this closes.
///
/// **Drop** without `close`: what can be done without waiting: `on_close_timeout` of the kind, the drop of the tunnel
/// and `remove_target` of the private files.
pub struct OpenedTarget(());

impl OpenedTarget {
    pub fn kind(&self) -> &Arc<dyn Kind> {
        todo!()
    }
    /// The inventory target.
    pub fn target(&self) -> &Object {
        todo!()
    }
    pub fn opened(&self) -> &Arc<Opened> {
        todo!()
    }
    pub fn secrets(&self) -> &Env {
        todo!()
    }
    /// The text of the WARN line that replaced UP.
    pub fn warn(&self) -> Option<&str> {
        todo!()
    }
    /// The names that the open says it never used.
    pub fn unused_secrets(&self) -> &[String] {
        todo!()
    }

    /// `closeTarget`: the kind within its limit, its tunnel, its private files. **Await it to its end.**
    pub async fn close(self, env: &Env) {
        todo!()
    }
}

pub enum OpenResult {
    Open(Box<OpenedTarget>),
    Skipped {
        message: String,
        /// The connection to the first server failed.
        first_failed: bool,
    },
    /// A stop came: nothing is open and nothing more is said.
    Late,
}

/// `openTarget`. **Always await it to its end.**
pub async fn open_target(request: OpenRequest<'_>) -> OpenResult {
    todo!()
}

/// `healthEvery`.
pub fn health_every(env: &Env) -> Duration {
    todo!()
}
