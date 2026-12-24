//! `all()` against the list of src/kinds/index.js.

mod common;
use common::KEYS;

#[test]
fn the_list_holds_all_seventeen_kinds_in_the_order_of_the_list() {
    let keys: Vec<&str> = ksp_kinds::all().iter().map(|kind| kind.names().key).collect();
    assert_eq!(keys, KEYS);
}
