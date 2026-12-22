use super::super::naming::next_batch_is_late;
use super::decisions::{SLOW, allowed_by, refused, slow_args};
use super::{rules, words};
use crate::allowlist::*;
use std::time::Duration;

fn named_all(named: Option<Vec<bool>>) -> bool {
    named.is_some_and(|named| !named.contains(&false))
}

/// `r -w1` to `-wN`.
fn dashes(count: usize) -> String {
    (1..=count).map(|k| format!(" -w{k}")).collect()
}

/// A rule that matches `r -w1` to `-wN` but names no flag, since `[^letter]+` can take each.
fn loose(count: usize, letter: char) -> String {
    let flags = (1..=count).map(|k| format!(" (?:-w{k}|[^{letter}]+)"));
    format!("regex(r{})", flags.collect::<String>())
}

fn spelled(count: usize) -> String {
    format!("regex(r{})", dashes(count))
}

/// A matcher that needs every flag named by one way.
fn needs_flags(args: &[String], rule: &str) -> bool {
    let ways = (0..).map_while(|way| match_named(args, rule, way));
    ways.into_iter().any(|named| {
        args.iter()
            .zip(named)
            .all(|(arg, named)| named || !arg.starts_with('-'))
    })
}

#[test]
fn one_count_for_all_the_naming_of_a_decision() {
    // K rules that match but name no flag, then the rule that writes every flag. Each of the K rules is too open: its
    // first runs do not fit, so it names nothing and spends nothing. Past 34 flags the last rule is too long by itself.
    for (count, named) in [(10, true), (30, true), (45, false)] {
        for k in 0..=8 {
            let mut list: Vec<String> = "abcdefgh".chars().take(k).map(|letter| loose(count, letter)).collect();
            list.push(spelled(count));
            let args = words(&format!("r{}", dashes(count)));
            let decision = decide_with(&args, &Allow::Rules(list), needs_flags);
            assert_eq!(decision.is_allowed(), named, "{count} flags after {k} rules");
            if !named {
                let refused = refused(decision);
                assert_eq!(refused.short, "not on allowlist");
                let end = "is too long or too open to name its words on this command, so it named nothing";
                assert!(refused.reason.ends_with(end), "{}", refused.reason);
            }
        }
    }
    assert!(named_all(match_named(
        &words(&format!("r{}", dashes(34))),
        &spelled(34),
        0
    )));
    assert!(!named_all(match_named(
        &words(&format!("r{}", dashes(35))),
        &spelled(35),
        0
    )));
}

#[test]
fn what_an_earlier_rule_spent_is_spent() {
    let args = words(&format!("r{}", dashes(24)));
    let first = format!("regex(zz|r{})", dashes(24));
    let second = spelled(24);
    let check = |_: &[String], named: &[bool], rule: Option<&str>| {
        if rule == Some(first.as_str()) {
            return Some(Refusal::new("not this rule", "first"));
        }
        named[1..]
            .contains(&false)
            .then(|| Refusal::new("a flag is not named", "flag"))
    };
    let decision = refused(decide_named(&args, &rules(&[&first, &second]), check));
    assert_eq!(decision.short, "regex rule too long");
    assert_eq!(
        decision.reason,
        format!(
            "not this rule. The rule {}… is too long or too open to name its words on this command, so it named nothing",
            &second[..63]
        )
    );
    assert_eq!(
        decide_named(&args, &rules(&[&second, &first]), check),
        allowed_by(&second)
    );
    // Outside a decision each call has a count of its own.
    match_named(&args, &first, 0);
    assert!(named_all(match_named(&args, &second, 0)));
}

#[test]
fn a_rule_that_is_too_long_to_name_its_words() {
    let hundred: Vec<String> = (0..100).map(|i| format!("w{i}")).collect();
    let rule = format!("regex({})", hundred.join(" "));
    assert_eq!(match_named(&hundred, &rule, 0), Some(vec![false; 100]));
    let needs =
        |_: &[String], named: &[bool], _: Option<&str>| (!named[0]).then(|| Refusal::new("w0 is not named", "w0"));
    let decision = refused(decide_named(&hundred, &rules(&[&rule]), needs));
    assert_eq!(decision.short, "regex rule too long");
    assert_eq!(
        decide_named(&hundred, &rules(&[&rule]), |_, _, _| None),
        allowed_by(&rule)
    );
    // A matcher of a kind that gives no way when a flag is not named: no rule matched in the end, and it says why.
    let args = words(&format!("r{} --json", dashes(46)));
    let rule = format!("regex(r{}( --json)?)", dashes(46));
    let matches =
        |args: &[String], rule: &str, way: usize| match_named(args, rule, way).filter(|named| !named.contains(&false));
    let decision = refused(decide_named_with(&args, &rules(&[&rule]), |_, _, _| None, matches));
    assert_eq!(
        (decision.short.as_str(), decision.unmatched),
        ("not on allowlist", true)
    );
    assert!(
        decision
            .reason
            .contains(&format!("The rule {}… is too long", &rule[..63])),
        "{}",
        decision.reason
    );
}

fn needs_all(_: &[String], named: &[bool], _: Option<&str>) -> Option<Refusal> {
    named.contains(&false).then(|| Refusal::new("not named", "named"))
}

#[test]
fn the_time_guard_of_the_naming() {
    // The first call takes 1500 ms by the clock: the guard is used up, also for a later rule that would name all.
    let list = rules(&["regex(get secrets|get secrets)", "regex(get (secrets))"]);
    let args = words("get secrets");
    assert!(decide_named(&args, &list, needs_all).is_allowed());
    next_batch_is_late(Duration::from_millis(1500));
    let decision = refused(decide_named(&args, &list, needs_all));
    assert_eq!(decision.short, "regex rule too slow");
    let expected =
        "not named. The rule regex(get secrets|get secrets) was too slow on this command, so it named nothing";
    assert_eq!(decision.reason, expected);
    // The next decision has a guard of its own.
    assert!(decide_named(&args, &list, needs_all).is_allowed());
    // Without a check that refuses, the rule still allows: it matched.
    next_batch_is_late(Duration::from_millis(1500));
    assert!(decide_named(&args, &list, |_, _, _| None).is_allowed());
    // Where every rule must name, the refusal is that of no rule.
    next_batch_is_late(Duration::from_millis(1500));
    let decision = refused(decide_with(
        &words("r -w1 -w2"),
        &rules(&["regex(r -w1 -w2)"]),
        needs_flags,
    ));
    assert_eq!(
        decision.reason,
        "not on the allowlist for this target. Allowed: regex(r -w1 -w2). The naming of the words of this decision took \
         longer than 1000 ms, so the rule regex(r -w1 -w2) named nothing"
    );
    // Outside a decision too: what the runs before it proved is not kept.
    next_batch_is_late(Duration::from_millis(1500));
    assert_eq!(match_named(&args, "regex(get secrets)", 0), Some(vec![false, false]));
}

#[test]
fn the_ways_are_kept_for_each_command_and_not_for_the_rule_alone() {
    let rule = "regex(get secrets|get \\S+)";
    let matches = |args: &[String], rule: &str, way: usize| {
        let _ = match_named(&words("get pods"), rule, way);
        match_named(args, rule, way)
    };
    let decision = decide_named_with(&words("get secrets"), &rules(&[rule]), needs_all, matches);
    assert_eq!(decision, allowed_by(rule));
}

#[test]
fn a_slow_match_is_noted_and_a_long_command_is_named() {
    let matches = |args: &[String], rule: &str, way: usize| {
        if rule == "inner" {
            None
        } else {
            match_named(args, rule, way)
        }
    };
    let decision = refused(decide_named_with(
        &slow_args(),
        &rules(&["inner", SLOW]),
        |_, _, _| None,
        matches,
    ));
    assert_eq!(decision.short, "regex rule too slow");
    let y = "y".repeat(996);
    assert!(named_all(match_named(
        &["get".to_owned(), y.clone()],
        &format!("regex(get {y})"),
        0
    )));
}

#[test]
fn readings_of_a_pattern_are_kept() {
    let source = "get (?:one|two) of-this-test";
    let before = naming_readings();
    for word in ["get", "one", "two", "of-this-test", "none"] {
        assert_eq!(named_in_pattern(word, source), Some(word != "none"));
    }
    assert_eq!(naming_readings(), before + 1);
    // The last 256 sources are kept, the oldest let go first.
    for i in 0..256 {
        named_in_pattern("x", &format!("filler {i}"));
    }
    named_in_pattern("get", source);
    assert_eq!(naming_readings(), before + 258);
    // A source over the limit of size is kept alone, until the next one.
    let large = "a".repeat(1_000_001);
    named_in_pattern("b", &large);
    named_in_pattern("c", &large);
    assert_eq!(naming_readings(), before + 259);
    named_in_pattern("get", source);
    assert_eq!(naming_readings(), before + 260);
}

/// A pattern with very many groups or spaces in a row must not use up the stack: past a limit it is not sure.
#[test]
fn a_very_long_pattern_ends_in_an_answer() {
    for part in [" ?", "( x)?", "(?: |)"] {
        let source = format!("get{}", part.repeat(50_000));
        assert_ne!(named_in_pattern("get", &source), Some(true), "{part}");
        let source = format!("{}get", part.repeat(10_000));
        assert_ne!(named_in_pattern("get", &source), Some(true), "{part}");
    }
    assert_eq!(
        named_in_pattern("get", &format!("get{}", "( x)?".repeat(100))),
        Some(true)
    );
    let open = "(".repeat(200_000);
    assert!(validate_rule(&format!("regex({open})")).is_err());
    assert!(!written_in_pattern("get", &open));
    assert_eq!(run_ways(&open, "a"), f64::INFINITY);
    assert_eq!(rule_warning(&format!("regex({open})")), None);
}

/// An octal escape has up to three digits: read shorter, its last digit would count as a character of its own.
#[test]
fn an_octal_escape_is_one_piece_of_a_count() {
    assert_eq!(run_ways("\\052+", "***"), 4.0);
    assert_eq!(run_ways("(?:\\052+)*", "***"), 40.0);
    assert_eq!(run_ways("(?:\\060+)+b", "0000"), 1364.0);
}

#[test]
fn a_decision_inside_a_check_shares_the_count_of_the_one_around_it() {
    let args = words(&format!("r{}", dashes(24)));
    let flags = |named: &[bool]| {
        named[1..]
            .contains(&false)
            .then(|| Refusal::new("a flag is not named", "flag"))
    };
    let inner = format!("regex(yy|r{})", dashes(24));
    let list = rules(&["regex(r .*)", &spelled(24)]);
    let decide_around = |decides_inside: bool| {
        decide_named(&args, &list, |args: &[String], named: &[bool], rule: Option<&str>| {
            if rule != Some("regex(r .*)") {
                return flags(named);
            }
            if decides_inside {
                let decision = decide_named(args, &rules(&[&inner]), |_, named, _| flags(named));
                assert_eq!(decision, allowed_by(&inner));
            }
            Some(Refusal::new("not this rule", "wide"))
        })
    };
    assert_eq!(refused(decide_around(true)).short, "regex rule too long");
    assert_eq!(decide_around(false), allowed_by(&spelled(24)));
}

#[test]
fn the_time_guard_does_not_count_the_checks() {
    let first = std::cell::Cell::new(true);
    let check = |_: &[String], named: &[bool], _: Option<&str>| {
        if first.replace(false) {
            std::thread::sleep(Duration::from_millis(1100));
            return Some(Refusal::new("not this rule", "first"));
        }
        needs_all(&[], named, None)
    };
    let second = "regex(get (secrets))";
    assert_eq!(
        decide_named(&words("get secrets"), &rules(&["regex(get .*)", second]), check),
        allowed_by(second)
    );
}

#[test]
fn the_work_of_counting_ways_has_a_cap() {
    use super::super::ways::counted_ways;
    let ways = |source: &str, text: &str| {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        counted_ways(&units(source), &units(text))
    };
    assert_eq!(ways(&"a".repeat(1_100_000), "a"), (f64::INFINITY, 400_001));
    for (depth, found) in [(200, 1.0), (201, f64::INFINITY), (10_000, f64::INFINITY)] {
        let source = format!("r {}-f{}", "(?:".repeat(depth), ")".repeat(depth));
        let (ways, steps) = ways(&source, "r -f");
        assert_eq!(ways, found, "{depth}");
        assert!(steps < 3000, "{depth}: {steps}");
    }
    // A written beginning that ends on half of a character starts one that holds the whole of it. Rust text cannot hold
    // the half, a pattern can.
    let emoji: Vec<u16> = "\u{1f600}".encode_utf16().collect();
    let around = |open: &str, unit: &[u16], rest: &str| {
        [
            open.encode_utf16().collect(),
            unit.to_vec(),
            rest.encode_utf16().collect::<Vec<_>>(),
        ]
        .concat()
    };
    let source = around("(?:", &emoji[..1], "|\u{1f600}x)");
    assert_eq!(counted_ways(&source, &around("", &emoji, "x")).0, 2.0);
    // At most 16 written beginnings are read of a row: with one more, it meets every alternative beside it.
    let beside = |count: u8| {
        let words: Vec<String> = (0..count).map(|i| format!("a{}", char::from(b'a' + i))).collect();
        run_ways(&format!("(?:(?:{})|ab|b)", words.join("|")), "ab")
    };
    assert_eq!((beside(16), beside(17)), (2.0, 3.0));
    // The pieces kept are the last 256: a pattern of 300 classes lets the oldest go, and they are read again.
    let classes: String = (0..300).map(|k| format!("[a{k}]")).collect();
    assert_eq!(run_ways(&classes, "a"), 1.0);
    assert_eq!(run_ways("[a0]+", "a"), 2.0);
}

#[test]
fn every_word_that_a_rule_names_is_named_in_its_pattern() {
    for (command, rule) in [
        ("get secrets -n shop", "regex(get (pods|secrets) -n \\S+)"),
        ("DELETE /logs-old", "regex(\\S+ /logs-old|DELETE \\S+)"),
        ("ls -l -a", "regex(ls( -l| -a)+)"),
        ("--force --force x", "regex((?:--force )+x)"),
        ("echo || |", "regex(echo \\|\\| \\||echo \\|\\| .)"),
        ("cat .env", "regex(cat \\.env)"),
        ("a b c", "regex((?:a b \\S+|\\S+ b c))"),
        ("say \u{1f600}", "regex(say (\u{1f600}|x))"),
    ] {
        let args = words(command);
        let mut ways = 0;
        while let Some(named) = match_named(&args, rule, ways) {
            for (arg, named) in args.iter().zip(named) {
                assert!(
                    !named || named_in_pattern(arg, regex_source(rule)) == Some(true),
                    "{arg} in {rule}"
                );
            }
            ways += 1;
        }
        assert!(ways > 0, "{rule}");
    }
}
