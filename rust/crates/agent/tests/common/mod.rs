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
