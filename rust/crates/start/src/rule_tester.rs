//! src/rule-tester.js: the rule test of the page, on the side of `start`.

use std::sync::Arc;

use ksp_base::traits::Kinds;
use ksp_base::{Env, Object};
use serde_json::Value;

/// A target of this start, as a test finds it.
pub(crate) enum Tested {
    /// The very record that a call of the target is decided on.
    Open(Object),
    /// The state of one that is not open.
    NotOpen(String),
}

/// `targetOf(kind key, name)`; None: this start does not have it.
pub(crate) type TargetOf = Arc<dyn Fn(&str, &str) -> Option<Tested> + Send + Sync>;

/// `makeTestRouter`. A clone is the same router.
#[derive(Clone)]
pub(crate) struct TestRouter(Arc<()>);

impl TestRouter {
    /// `send`: one line to the page.
    pub(crate) fn new(send: Arc<dyn Fn(Value) + Send + Sync>) -> TestRouter {
        todo!()
    }

    /// One line that the page wrote.
    pub(crate) fn on_line(&self, line: &Object) {
        todo!()
    }

    /// The tester of one project (`default` for the default one), for as long as the guard lives.
    pub(crate) fn register(&self, project: &str, kinds: Arc<Kinds>, env: Env, target_of: TargetOf) -> Registration {
        todo!()
    }
}

/// **Drop** takes the tester of its project away again.
pub(crate) struct Registration(());
