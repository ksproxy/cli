//! `all()` against the list of src/kinds/index.js.

mod common;
use common::{KEYS, OPEN};

#[test]
fn the_kinds_that_are_there_stand_in_the_order_of_the_list() {
    let keys: Vec<&str> = ksp_kinds::all().iter().map(|kind| kind.names().key).collect();
    let expected: Vec<&str> = KEYS.iter().copied().filter(|key| !OPEN.contains(key)).collect();
    assert_eq!(keys, expected);
}

#[test]
#[ignore = "open: kubernetes, elasticsearch, rabbitmq and mcp are not in all() yet"]
fn the_list_holds_all_fourteen_kinds() {
    let keys: Vec<&str> = ksp_kinds::all().iter().map(|kind| kind.names().key).collect();
    assert_eq!(keys, KEYS);
}
