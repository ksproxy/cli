//! The recorded answers of src/allowlist.js, and the cases of its tests that no answer holds (CASES-rules.md).

mod decisions;
mod naming;
mod recorded;

/// The words of a command, split at single spaces.
fn words(command: &str) -> Vec<String> {
    command.split(' ').map(str::to_owned).collect()
}

fn rules(rules: &[&str]) -> super::Allow {
    super::Allow::Rules(rules.iter().map(|rule| (*rule).to_owned()).collect())
}

/// The rules of recorded calls that Node gives up on after 100 ms, where the answer is known here at once: no match, since
/// the text lacks the `x` or `b` that the pattern needs. Beside each, one that is too slow here too.
const SLOW_IN_NODE: [(&str, &str); 4] = [
    (
        "regex(show .*.*.*.*.*.*.*.*.*.*.*.*x)",
        "regex(show .*.*.*.*.*.*.*.*.*.*.*.*[xy])",
    ),
    (
        "regex(get .*.*.*.*.*.*.*.*.*.*.*.*x)",
        "regex(get .*.*.*.*.*.*.*.*.*.*.*.*[xy])",
    ),
    (
        "regex(get .*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*x)",
        "regex(get .*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*.*[xy])",
    ),
    ("regex((a+)+b)", "regex((a+)+[bc])"),
];

/// What `answer` gives, in the words of Node for the recorded calls on which it gives up on one of these rules: the answer
/// of the rule beside it, on a text that is slow here too. First our own answer is looked at: it must not blame the rule.
pub(crate) fn as_node_gives_up(
    args: &[String],
    rules: &[String],
    answer: impl Fn(&[String], &[String]) -> Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    let is_slow = |rule: &String| SLOW_IN_NODE.iter().find(|(node, _)| node == rule);
    let Some((node, here)) = rules.iter().find_map(is_slow) else {
        return answer(args, rules);
    };
    let needed = if node.ends_with("x)") { 'x' } else { 'b' };
    // Node finishes on a short text and on one that begins otherwise, and tries no rule on a long one.
    let begins = needed == 'b'
        || args
            .first()
            .is_some_and(|first| node.starts_with(&format!("regex({first} ")));
    let length = args.join(" ").len();
    if args.iter().any(|arg| arg.contains(needed)) || !begins || !(12..=1000).contains(&length) {
        return answer(args, rules);
    }
    let ours = answer(args, rules);
    assert!(
        ours.as_ref()
            .is_none_or(|ours| ours["blocked"] != true || !ours["reason"].to_string().contains(node))
    );
    let slow: Vec<String> = rules
        .iter()
        .map(|rule| if rule == node { (*here).to_owned() } else { rule.clone() })
        .collect();
    let args = if needed == 'x' {
        vec![args[0].clone(), "a".repeat(995)]
    } else {
        args.to_vec()
    };
    let mut given = answer(&args, &slow)?;
    if let Some(reason) = given["reason"].as_str() {
        given["reason"] = reason.replace(here, node).into();
    }
    Some(given)
}
