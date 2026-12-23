//! The list of refused options is that of src/kinds/local/scope.js, word for word: a word that is missing there would be
//! an option that is not refused, which no random call would find.

use super::*;

const JAVASCRIPT: &str = include_str!("../../../../../src/kinds/local/scope.js");

/// The quoted words of the object that starts with `export const <name> = {`.
fn words(name: &str) -> Vec<&'static str> {
    let start = JAVASCRIPT
        .find(&format!("export const {name} = {{"))
        .expect("the object");
    let body = &JAVASCRIPT[start..];
    let body = &body[..body.find("\n};").expect("its end")];
    body.split('\'').skip(1).step_by(2).collect()
}

// local-programs: REFUSED_OPTIONS lists the programs of decision 7 and those of the second review
#[test]
fn the_refused_options_are_those_of_node() {
    let mine: Vec<&str> = REFUSED_OPTIONS
        .iter()
        .flat_map(|o| o.exact.iter().chain(o.long).chain(o.kept).chain(o.short).copied())
        .collect();
    assert_eq!(mine, words("REFUSED_OPTIONS"));
    let programs: Vec<&str> = REFUSED_OPTIONS.iter().map(|o| o.program).collect();
    assert_eq!(
        programs,
        [
            "find", "tar", "cpio", "pax", "zip", "unzip", "sort", "split", "install", "sdiff", "diff3"
        ]
    );
    let with = |pick: fn(&Options) -> bool| {
        REFUSED_OPTIONS
            .iter()
            .filter(|o| pick(o))
            .map(|o| o.program)
            .collect::<Vec<_>>()
    };
    assert_eq!(with(|o| o.colon), ["tar", "cpio", "pax"]);
    assert_eq!(with(|o| o.old_style), ["tar"]);
}
