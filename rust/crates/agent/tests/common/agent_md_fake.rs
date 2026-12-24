//! Kinds that give agentMdText the texts that the JavaScript kinds give (tests/agent_md/make.mjs).

use super::unpack;
use ksp_base::js;
use ksp_base::traits::{Boxed, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Tool, ValidateCtx};
use ksp_base::{Env, Object, checks};
use serde_json::Value;
use std::sync::Arc;

struct Fake {
    inner: Arc<dyn Kind>,
    bullet: &'static str,
    hint: Option<&'static str>,
    brokered: bool,
    sections: Arc<Value>,
    // What `ownKind` of the JavaScript gave for the own kinds of the recorded sessions.
    own: Arc<Value>,
}

fn kept(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

impl Kind for Fake {
    fn names(&self) -> &'static Names {
        self.inner.names()
    }
    fn tool(&self) -> &'static Tool {
        self.inner.tool()
    }
    fn base_key(&self) -> &'static str {
        self.inner.base_key()
    }
    fn own_kind(
        &self,
        name: &str,
        label: Option<&str>,
        description: Option<&str>,
        definition: &Object,
    ) -> Option<Arc<dyn Kind>> {
        let inner = self.inner.own_kind(name, label, description, definition)?;
        let written = self.own.get(name)?;
        Some(Arc::new(Fake {
            inner,
            bullet: kept(written["bullet"].as_str().expect("a bullet")),
            hint: written["hint"].as_str().map(kept),
            brokered: true,
            sections: self.sections.clone(),
            own: self.own.clone(),
        }))
    }
    fn definition(&self) -> Value {
        self.inner.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        self.bullet
    }
    fn cut_hint(&self) -> Option<&'static str> {
        self.hint
    }
    fn brokered(&self) -> bool {
        self.brokered
    }
    fn agent_section(&self, target: &Object) -> String {
        let key = js::stringify(&Value::Object(target.clone()));
        self.sections[key.as_str()].as_str().expect("a section").to_owned()
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> checks::Checked<Object> {
        self.inner.validate(entry, place, ctx)
    }
    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String {
        self.inner.opening_message(target, extra_ca_bundle)
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        self.inner.open(target, ctx)
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        self.inner.record(opened, ctx)
    }
    fn down_message(&self, target: &Object, state: &str, opened: &Opened) -> String {
        self.inner.down_message(target, state, opened)
    }
    fn back_message(&self) -> &'static str {
        self.inner.back_message()
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        self.inner.decide(target, input, env)
    }
}

/// The kinds, and the data they were made from.
pub fn agent_md_kinds() -> (Kinds, Arc<Value>) {
    let data = js::parse(&unpack(include_bytes!("../agent_md/kinds.json.gz"))).expect("JSON");
    let sections = Arc::new(data["sections"].clone());
    let own = Arc::new(data["own"].clone());
    let stand_ins = ksp_base::stand_ins::kinds();
    let kinds = stand_ins
        .0
        .iter()
        .map(|inner| {
            let written = data["kinds"]
                .as_array()
                .expect("kinds")
                .iter()
                .find(|k| k["key"] == inner.names().key)
                .expect("the kind");
            Arc::new(Fake {
                inner: inner.clone(),
                bullet: kept(written["bullet"].as_str().expect("a bullet")),
                hint: written["hint"].as_str().map(kept),
                brokered: written["brokered"] == true,
                sections: sections.clone(),
                own: own.clone(),
            }) as Arc<dyn Kind>
        })
        .collect();
    (Kinds(kinds), Arc::new(data))
}
