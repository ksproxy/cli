//! The calls that the JavaScript tests make to the kafka kind (cases/record.sh kafka), against what Node answered.
//! CASES.md names the JavaScript tests.

// Recorded on Linux: another system resolves the folders, and compares their names, in its own way.
#![cfg(target_os = "linux")]

mod common;
mod kafka_calls;
mod replay_common;
use common::node_ran_out_of_time;
use kafka_calls::call;
use ksp_base::answers;

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    replay_common::replay("kafka", &call, &|function, args, got, _| {
        let from_a_source = args[0]["clientConfig"]
            .as_str()
            .is_some_and(|file| !file.starts_with('/'));
        match function {
            "decide" => Some(node_ran_out_of_time(&args[0], &args[1], got)),
            // The private file of a source is that of the part secrets: `kafka_cases` has its own stand-in.
            "open" if from_a_source && got["ok"] == true => None,
            // `undefined` in a list is `null` in the recording.
            "secretFiles" => Some(
                got.as_array()
                    .map(|list| {
                        list.iter()
                            .map(|v| {
                                if answers::is_undefined(v) {
                                    serde_json::Value::Null
                                } else {
                                    v.clone()
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            _ => Some(got),
        }
    });
}
