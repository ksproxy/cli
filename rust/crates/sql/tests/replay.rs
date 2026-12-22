//! Every call that the JavaScript tests make to the modules of this part (cases/record.sh), against what Node answered.

use std::path::PathBuf;

mod common;

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    let (mut count, mut read) = (0, 0);
    let mut wrong = Vec::new();
    let file = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/cases/kinds.engines.sql.jsonl.gz"
    ));
    common::replay(&file, &mut count, &mut read, &mut wrong);
    println!("{count} answers compared");
    assert!(count > 0 && wrong.is_empty(), "{}", wrong.join("\n"));
}
