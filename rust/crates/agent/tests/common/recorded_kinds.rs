//! Kinds that say what the JavaScript kinds said in the recorded answers of src/tools.js (tests/tools/make.mjs).

use super::unpack;
use ksp_base::traits::{Boxed, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Tool, ValidateCtx};
use ksp_base::{Env, Object, checks, js};
use serde_json::{Value, json};
use std::sync::Arc;

struct Recorded {
    inner: Arc<dyn Kind>,
    data: Arc<Value>,
    written: Value,
}

impl Recorded {
    fn words(&self, argv: &[String], at: usize) -> Option<String> {
        let key = js::stringify(&json!([self.inner.names().key, argv]));
        self.data["words"][key.as_str()][at].as_str().map(str::to_owned)
    }
}

impl Kind for Recorded {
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
        self.inner.own_kind(name, label, description, definition)
    }
    fn definition(&self) -> Value {
        self.written["definition"].clone()
    }
    fn listed(&self) -> bool {
        self.written["listed"] == true
    }
    fn brokered(&self) -> bool {
        self.written["brokered"] == true
    }
    fn words_not_for_review(&self, argv: &[String]) -> Option<String> {
        self.words(argv, 0)
    }
    fn not_for_review(&self, argv: &[String]) -> Option<String> {
        self.words(argv, 1)
    }
    // As src/kinds/local/index.js: the folder of each target, as written and resolved.
    fn scrub_dirs(&self, targets: &[Object]) -> Vec<(String, String)> {
        if self.inner.names().key != "local" {
            return Vec::new();
        }
        let cwd = |t: &Object| t.get("cwd").and_then(Value::as_str).map(str::to_owned);
        targets
            .iter()
            .filter_map(cwd)
            .flat_map(|cwd| [cwd.clone(), js::path::resolve(&[&cwd]).expect("a folder")])
            .map(|dir| (dir, "<folder>".to_owned()))
            .collect()
    }
    fn scrub_text(&self, text: String, targets: &[Object]) -> String {
        if self.inner.names().key != "kubernetes" {
            return text;
        }
        let targets: Vec<Value> = targets.iter().cloned().map(Value::Object).collect();
        let key = js::stringify(&json!([text, targets]));
        self.data["texts"][key.as_str()].as_str().map_or(text, str::to_owned)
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
    fn tool_bullet(&self) -> &'static str {
        self.inner.tool_bullet()
    }
    fn agent_section(&self, target: &Object) -> String {
        self.inner.agent_section(target)
    }
}

pub fn recorded_kinds() -> Kinds {
    let data = Arc::new(js::parse(&unpack(include_bytes!("../tools/kinds.json.gz"))).expect("JSON"));
    let kinds = ksp_base::stand_ins::kinds()
        .0
        .iter()
        .map(|inner| {
            let written = data["kinds"]
                .as_array()
                .expect("kinds")
                .iter()
                .find(|k| k["key"] == inner.names().key)
                .expect("the kind")
                .clone();
            Arc::new(Recorded {
                inner: inner.clone(),
                data: data.clone(),
                written,
            }) as Arc<dyn Kind>
        })
        .collect();
    Kinds(kinds)
}
