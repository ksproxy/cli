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

mod folder;
pub use folder::only_one_in;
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
