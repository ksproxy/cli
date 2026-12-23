//! What the page of `--view` hears from a run: where each secret came from, never a value.

use ksp_secrets::secret_sources::Origin;
use serde_json::{Value, json};

use super::output::lock;
use super::state::Run;

impl Run {
    pub(super) fn tell_page(&self, line: &Value) {
        if let Some(page) = self.page.get() {
            page.send(line);
        }
    }

    /// Each line holds every name told so far, a later origin of a name replacing the earlier one.
    pub(super) fn tell_secrets(&self, origins: Vec<Origin>) {
        if self.page.get().is_none() {
            return;
        }
        let project = self.out.project.clone();
        let items: Vec<Value> = {
            let mut told = lock(&self.told_origins);
            for one in origins {
                let mut item = json!({ "name": one.name, "source": one.source });
                if let (Some(since), Some(fields)) = (one.since, item.as_object_mut()) {
                    fields.insert("since".into(), since.into());
                }
                told.insert(one.name, item);
            }
            told.values().cloned().collect()
        };
        self.tell_page(&json!({ "secrets": { "project": project, "items": items } }));
    }
}
