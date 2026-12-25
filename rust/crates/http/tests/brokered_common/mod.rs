//! One brokered call as `start` makes it, with the real kind: ksp-agent's `answer_call` on an opened target.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_agent::tools::{BrokerContext, OpenState, OpenTarget, Review, answer_call};
use ksp_base::traits::{Kind, Kinds, Opened, Reviewed};
use ksp_base::{Env, js};
use serde_json::{Value, json};
use std::sync::Arc;

/// A state folder, with what the audit log needs, which goes when it is dropped.
pub struct State {
    root: std::path::PathBuf,
    pub env: Env,
}

impl State {
    pub fn new(name: &str) -> State {
        let root = std::env::temp_dir().join(format!("ksp-brokered-{name}-{}", tmp_names::tag()));
        let at = |folder: &str| {
            let folder = root.join(folder);
            std::fs::create_dir_all(&folder).expect("a folder");
            folder.to_str().expect("UTF-8").to_owned()
        };
        std::fs::create_dir_all(root.join("st/logs")).expect("a folder");
        let env = Env::from([
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("HOME".to_owned(), at("home")),
            ("KSPROXY_STATE_DIR".to_owned(), at("st")),
            ("KSPROXY_CONFIG_DIR".to_owned(), at("cfg")),
        ]);
        State { root, env }
    }

    pub fn audit(&self) -> String {
        std::fs::read_to_string(self.root.join("st/logs/audit.log")).unwrap_or_default()
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The answer of a call on `target`, which is both the record and the entry as it was opened.
pub async fn answer(kind: Arc<dyn Kind>, target: &Value, secrets: &Env, input: &Value, state: &State) -> String {
    let entry = target.as_object().expect("a target").clone();
    answer_opened(kind, target, entry, secrets, input, state).await
}

/// The same with another entry than the record, as `start` has both.
pub async fn answer_opened(
    kind: Arc<dyn Kind>,
    target: &Value,
    opened: ksp_base::Object,
    secrets: &Env,
    input: &Value,
    state: &State,
) -> String {
    answer_within(30, kind, target, opened, secrets, input, state).await
}

/// The same with the time limit of the call, in seconds.
pub async fn answer_within(
    seconds: u64,
    kind: Arc<dyn Kind>,
    target: &Value,
    opened: ksp_base::Object,
    secrets: &Env,
    input: &Value,
    state: &State,
) -> String {
    let key = kind.names().key;
    let record = target.as_object().expect("a target").clone();
    let open = Arc::new(OpenTarget {
        target: record,
        secrets: secrets.clone(),
        opened: Arc::new(Opened {
            target: opened,
            ..Opened::default()
        }),
        running: None,
        cut: None,
    });
    let name = target["name"].clone();
    let kinds = Kinds(vec![kind]);
    let session = json!({ "targets": [target] });
    let review: Box<Review> = Box::new(|_| {
        Box::pin(async {
            Reviewed::Not {
                short: "none".to_owned(),
            }
        })
    });
    let stop = tokio::sync::watch::channel(false).0;
    let key_file = |_: &Env| None;
    let ctx = BrokerContext {
        kinds: &kinds,
        session: &session,
        env: &state.env,
        signal: stop.subscribe(),
        review: &*review,
        stderr: &|_| {},
        platform: ksp_base::paths::PLATFORM,
        key_file: &key_file,
    };
    let request = json!({ "kind": key, "name": name, "input": input, "timeoutSeconds": seconds });
    let request = js::parse(&js::stringify(&request)).expect("JSON");
    answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx)
        .await
        .text
}
