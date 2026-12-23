//! src/web/process.js: the side of `start` of the page process.

use ksp_base::traits::Stop;
use ksp_base::{Env, Object};
use serde_json::Value;
use tokio::sync::mpsc;

/// What the page process tells after its address.
pub enum PageEvent {
    /// One object that it wrote: a rule test.
    Line(Object),
    /// It ended by itself. Not sent after the page was dropped.
    Ended,
}

/// The running page. **Drop:** SIGKILL to the process and both pipes closed; it never waits.
pub struct Page(());

impl Page {
    /// `http://127.0.0.1:PORT/#k=KEY`: it holds the key of the page, so it goes to the owner's terminal only.
    pub fn address(&self) -> &str {
        todo!()
    }

    /// One line to the page; never waits. A page that does not take them is ended.
    pub fn send(&self, line: &Value) {
        todo!()
    }
}

/// `openPage`: starts this program as the page (`KSPROXY_PART=page`) and waits for its address. The error is the reason,
/// without a path or a host. `stop` ends the wait; a future that is dropped ends the process too.
pub async fn open_page(env: &Env, stop: Option<Stop>) -> Result<(Page, mpsc::Receiver<PageEvent>), String> {
    todo!()
}
