//! What the tests of the part agent share.

#![allow(dead_code, unused_imports)]

use std::io::Read;

pub fn unpack(data: &[u8]) -> String {
    let mut text = String::new();
    flate2::read::GzDecoder::new(data)
        .read_to_string(&mut text)
        .expect("gzip");
    text
}

mod agent_md_fake;
pub use agent_md_fake::agent_md_kinds;
mod world;
pub use world::Scratch;
mod recorded_kinds;
pub use recorded_kinds::recorded_kinds;
mod diff_kinds;
pub use diff_kinds::{BOOM, Counted, Learned, diff_kinds, named_kinds, routed_kinds};
mod call_world;
pub use call_world::{Late, Link, World, approved, refused};
mod own_fake;
pub use own_fake::{TOOL_TEXT, making_own};

use ksp_base::traits::{Detail, Kind, Names, Tool};
use serde_json::Value;
use std::sync::Arc;

/// The stand-in of the kind that `written` of a make.mjs describes, with its names and tool: those of base for a kind
/// that has one there.
pub fn stand_in(written: &Value) -> (Arc<dyn Kind>, &'static Names, &'static Tool) {
    let stand_ins = ksp_base::stand_ins::kinds();
    let key = written["key"].as_str().expect("a key");
    if let Some(inner) = stand_ins.shared(key) {
        let (names, tool) = (inner.names(), inner.tool());
        return (inner, names, tool);
    }
    let text = |value: &Value| ksp_base::own::intern(value.as_str().expect("a text"));
    let names = Box::leak(Box::new(Names {
        key: text(&written["key"]),
        flag: written["flag"].as_str().map(ksp_base::own::intern),
        label: text(&written["label"]),
        word: text(&written["word"]),
        noun: text(&written["noun"]),
        count_noun: text(&written["countNoun"]),
    }));
    let tool = Box::leak(Box::new(Tool {
        name: text(&written["tool"][0]),
        name_key: text(&written["tool"][1]),
        detail_key: text(&written["tool"][2]),
        detail: Detail::Text,
    }));
    (stand_ins.shared("postgres").expect("a stand-in"), names, tool)
}
