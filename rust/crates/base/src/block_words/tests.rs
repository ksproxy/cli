//! The warnings of block rules for words, as test/command-block.test.js and test/kafka-block.test.js have them
//! (CASES-rules.md).

use super::*;

/// Patterns that surely never match, with what the warning says of each.
const NEVER: [(&str, &str); 19] = [
    ("regex( usage.*)", "starts with a space"),
    ("regex(^ usage.*)", "starts with a space"),
    ("regex(\\ usage.*)", "starts with a space"),
    ("regex(( )usage.*)", "starts with a space"),
    ("regex(usage.* )", "ends with a space"),
    ("regex(usage.* $)", "ends with a space"),
    ("regex(usage disk\\ )", "ends with a space"),
    ("regex(usage  disk)", "writes two spaces in a row"),
    ("regex(usage disk +? x)", "writes two spaces in a row"),
    ("regex(usage {1,2}? x)", "writes two spaces in a row"),
    ("regex(usage\\ \\ x)", "writes two spaces in a row"),
    ("regex(usage {2}x)", "writes two spaces in a row"),
    ("regex(x(?: a  b)y)", "writes two spaces in a row"),
    ("regex(usage\\tdisk)", "writes a tab"),
    ("regex(usage\tdisk)", "writes a tab"),
    ("regex(x(?:\\t)y.*)", "writes a tab"),
    ("regex(usage\\ndisk)", "writes a line break"),
    ("regex(usage\\rdisk.*)", "writes a line break"),
    ("regex(usage\ndisk)", "writes a line break"),
];

/// Patterns that do match a command, or that may.
const SILENT: [&str; 32] = [
    "regex(usage .*)",
    "regex(.*orders.*)",
    "regex(usage disk)",
    "regex(usage  *disk)",
    "regex(usage( |x)disk)",
    "regex(( |x)usage.*)",
    "regex( ?usage.*)",
    "regex(usage.* ?)",
    "regex(usage( )?disk)",
    "regex(usage[ ]{2}disk)",
    "regex(usage disk|usage  x)",
    "regex((?: a)?usage.*)",
    "regex(usage(?= ) disk)",
    "regex(usage +disk)",
    "regex(usage\\s+disk)",
    "regex(usage\\\\t)",
    "regex(usage\\.x)",
    "regex(usage\\x20\\x20x)",
    "regex(usage\\ disk)",
    "regex([\\t]usage)",
    "regex(usage(\\t)?disk)",
    "regex(usage(?:\\n)*disk)",
    "usage \\ta",
    "usage disk",
    "regex(usage\\ {0,2}disk)",
    "regex(( x  )?usage.*)",
    "regex(usage disk+?)",
    "regex(x(?:  |y)z.*)",
    "regex(usage(  )?.*)",
    "regex(usage(?!  ).*)",
    "regex(usage [^ ]+)",
    "regex(usage [^\\]]+)",
];

#[test]
fn a_pattern_that_surely_never_matches() {
    for (rule, says) in NEVER {
        let text = never_blocks_text(rule).unwrap_or_else(|| panic!("no warning for {rule}"));
        assert!(
            text.starts_with(&format!("this pattern {says}, which never match")),
            "{rule}: {text}"
        );
        let end = " (a command whose words joined are over 1000 characters is blocked by every regex rule anyway)";
        assert!(text.ends_with(end), "{text}");
    }
    for rule in SILENT {
        assert_eq!(never_blocks_text(rule), None, "{rule}");
    }
    // The first fault is told, in the order start, end, two spaces, tab, line break.
    assert!(never_blocks_text("regex( usage  x )").unwrap().contains("starts with"));
    assert!(never_blocks_text("regex(usage\\t\\n)").unwrap().contains("a tab"));
    // A pattern that does not compile, which no inventory holds.
    assert_eq!(never_blocks_text("regex( (a)"), None);
    assert_eq!(never_blocks_text(&format!("regex({})", "(".repeat(100_000))), None);
}

/// The warning is true: such a rule blocks none of these commands.
#[test]
fn no_warned_pattern_matches_a_command() {
    let words = ["usage", "disk", "summary", "x", "a.b", "x=1", "-x"];
    let mut commands: Vec<Vec<String>> = Vec::new();
    for one in words {
        commands.push(vec![one.to_owned()]);
        for two in words {
            commands.push(vec![one.to_owned(), two.to_owned()]);
            commands.push(vec![one.to_owned(), two.to_owned(), "a".to_owned()]);
        }
    }
    let block: Vec<String> = NEVER.iter().map(|(rule, _)| (*rule).to_owned()).collect();
    for command in commands {
        assert_eq!(crate::block::block_refusal(&command, &block), None, "{command:?}");
    }
}

#[test]
fn a_control_character_in_a_word_rule() {
    let text = "this rule never blocks anything: it holds a control character, and a command with a control character is refused";
    for rule in ["usage \u{1}a", "usage \u{1b}[0m ...", "\u{85}"] {
        assert_eq!(never_blocks_text(rule).as_deref(), Some(text), "{rule:?}");
    }
    for rule in ["usage\ndisk", "usage\tdisk", "regex(.*\u{1}.*)", ""] {
        assert_eq!(never_blocks_text(rule), None, "{rule:?}");
    }
    assert_eq!(rule_words("  usage   disk\t...  "), ["usage", "disk", "..."]);
    assert_eq!(rule_words(" "), [""]);
}
