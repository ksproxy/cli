//! The two word lists are those of src/kinds/local/scope.js, word for word: a word that is missing there would be a
//! program or an option that is not warned about or not refused, which no random call would find.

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

#[test]
fn the_acting_programs_are_those_of_node() {
    assert_eq!(ACTING_PROGRAMS, words("ACTING_PROGRAMS"));
    let prefixes = ACTING_PREFIXES.map(|p| format!("'{p}'")).join(", ");
    assert!(JAVASCRIPT.contains(&format!("export const ACTING_PREFIXES = [{prefixes}];")));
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

// local-programs: every program of ACTING_PROGRAMS and ACTING_PREFIXES can act as you, also with a version, in
// capitals or with a g, gnu or bsd prefix
#[test]
fn every_acting_program_acts_also_in_capitals_with_a_version_or_a_prefix() {
    let texts = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    for program in ACTING_PROGRAMS {
        let forms = [(*program).to_owned(), js::upper(program)];
        assert_eq!(acting_programs(&forms), forms, "{program}");
    }
    let others = texts(&[
        "python",
        "python3",
        "python3.12",
        "pythonw",
        "perl5.34",
        "perldoc",
        "php8.2",
        "phpunit",
        "luajit",
        "pip3",
        "pipenv",
        "node20",
        "ruby3.1",
        "bash5",
        "gawk-5.1",
        "gnumake",
        "gtimeout",
        "bsdgit",
        "gm4",
        "sqlite3",
        "GH",
        "gcc-13",
    ]);
    assert_eq!(acting_programs(&others), others);
    let plain = texts(&[
        "cat",
        "grep",
        "sed",
        "gsed",
        "ls",
        "head",
        "wc",
        "find",
        "sort",
        "gsort",
        "split",
        "install",
        "sdiff",
        "diff3",
        "diff",
        "touch",
        "echo",
        "jq",
        "xxd",
        "base64",
        "gzip",
        "gunzip",
        "yaml-lint",
        "json-diff",
    ]);
    assert_eq!(acting_programs(&plain), Vec::<String>::new());
}
