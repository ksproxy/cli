//! What ksproxy corrected in its copy of regress, see ../KSPROXY.md. Every answer here is that of Node 26.
#![cfg(feature = "utf16")]
use regress::{Flags, Regex};
use std::time::{Duration, Instant};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// As a rule of ksproxy is read: UTF-16 units, no flag.
fn read(pattern: &str) -> Result<Regex, String> {
    Regex::from_unicode(units(pattern).into_iter().map(u32::from), Flags::default())
        .map_err(|e| e.text)
}

fn whole(pattern: &str, text: &str) -> bool {
    let re = read(&format!("^(?:{pattern})$")).unwrap();
    re.find_from_ucs2(&units(text), 0).next().is_some()
}

#[test]
fn loops_and_groups_are_put_back_on_the_way_back() {
    assert!(!whole("(?:(?:a?)+){2}", "aaba"));
    assert!(!whole("(?:(?:a|a?)?){2}", "aaaa"));
    assert!(whole("(?:(?:b+){2,}){2,}", "bbbbb"));
    assert!(!whole("((?:[ab]|\\1b))", "bb"));
    assert!(!whole("(?:(?<y>a)|(?<y>b))\\k<y>", "a"));
}

#[test]
fn escapes_are_read_as_without_the_flag_u() {
    assert!(!whole("\\u{61}", "a"));
    assert!(whole("\\u{3}", "uuu"));
    assert!(whole("\\ud83d\\ude00", "\u{1f600}"));
    // A sign is no hex digit.
    assert!(!whole("\\u+061", "a"));
    assert!(whole("\\u+061", "uu061"));
    assert!(whole("[\\u+061]", "+"));
    assert!(read("(?<\\u+061>a)").is_err());
    assert!(read("(?<\\u{+61}>a)").is_err());
    assert!(read("(?<\\u{61}>a)").is_ok());
}

#[test]
fn letter_case_is_that_of_uppercase() {
    assert!(!whole("(?i:s)", "\u{17f}"));
    assert!(!whole("(?i:k)", "\u{212a}"));
    assert!(whole("(?i:[d]elete)", "DELETE"));
}

#[test]
fn many_alternatives_need_no_deep_stack() {
    // The test runs on a stack of 2 MB, and one call for each alternative does not fit there.
    let words: Vec<String> = (0..60_000).map(|n| format!("w{n}")).collect();
    let pattern = words.join("|");
    assert!(whole(&pattern, "w59999"));
    assert!(!whole(&pattern, "w60000"));
    // The first alternative that fits wins, wherever it stands.
    let re = read("(a)|(ab)|(abc)|(a)(b)").unwrap();
    let found = re.find_from_ucs2(&units("abc"), 0).next().unwrap();
    assert_eq!(found.range(), 0..1);
}

#[test]
fn counts_past_the_largest_are_one_number() {
    assert!(read("a{3000000000,2999999999}").is_ok());
    assert_eq!(
        read("a{2147483646,2147483645}").unwrap_err(),
        "numbers out of order in {} quantifier"
    );
}

#[test]
fn a_group_that_matches_nothing_goes_round_once() {
    assert!(whole("(){2147483648,}<", "<"));
    assert!(whole("((?:b){0}){3000000000,}a", "a"));
    assert!(whole("(?:(?=a)|^|\\b){2147483647}a", "a"));
    assert!(!whole("(?:(?!a)){2147483647}a", "a"));
    let re = read("^(?:(b)|(){3000000000,}a)$").unwrap();
    let found = re.find_from_ucs2(&units("a"), 0).next().unwrap();
    assert_eq!(
        found.groups().collect::<Vec<_>>(),
        [Some(0..1), None, Some(0..0)]
    );
}

#[test]
fn groups_are_at_most_so_deep() {
    let deep = |n: usize| format!("{}a{}", "(".repeat(n), ")".repeat(n));
    let read = |n: usize| {
        Regex::from_ucs2(&units(&deep(n)), 250)
            .map(|_| ())
            .map_err(|e| e.text)
    };
    assert_eq!(read(250), Ok(()));
    assert_eq!(
        read(251),
        Err("more than 250 groups inside each other".to_owned())
    );
    // Also for an end of the pattern that never comes, and named groups, whose places are kept.
    assert_eq!(
        Regex::from_ucs2(&units(&"(?<a>".repeat(100_000)), 250)
            .unwrap_err()
            .text,
        "more than 250 groups inside each other"
    );
    // The deepest pattern with much in each group fits a stack of 2 MB.
    let wide = format!(
        "{}a{}",
        "(?:b|c|d|e|(?=x)|(x".repeat(125),
        ")+|f|g){1,2}".repeat(125)
    );
    assert!(Regex::from_ucs2(&units(&wide), 250).is_ok());
    let row = |n: usize| (0..n).map(|i| format!("w{i}|")).collect::<String>();
    let wide = format!(
        "{}a{}",
        format!("({}", row(100)).repeat(250),
        ")*".repeat(250)
    );
    assert!(Regex::from_ucs2(&units(&wide), 250).is_ok());
    // Each look-around runs inside the one around it.
    let looks = format!("{}a{}", "(?=".repeat(250), ")".repeat(250));
    let re = Regex::from_ucs2(&units(&looks), 250).unwrap();
    let until = Instant::now() + Duration::from_secs(1);
    assert_eq!(
        re.find_ucs2_within(&units("a"), until)
            .unwrap()
            .unwrap()
            .range(),
        0..0
    );
}

#[test]
fn a_slow_match_ends_at_the_limit_and_the_next_one_works() {
    let mut text = "a".repeat(999);
    text.push('!');
    let text = units(&text);
    let limit = Duration::from_millis(50);
    // Each ends in one of two characters: without a single one that must be there, the search would end at once.
    // The last one grows the stack of the ways back instead of trying ways.
    for slow in [
        "(a+)+$",
        "(a*)*[bc]",
        "(a|a)*[bc]",
        "(?:a{1,1000}){1,1000}[bc]",
        "(?=(a+)+$)a",
        "(?!(a+)+$)a",
        "(?:a?){2147483647}",
    ] {
        let re = Regex::from_ucs2(&units(&format!("^(?:{slow})$")), 250).unwrap();
        let start = Instant::now();
        assert!(re.find_ucs2_within(&text, start + limit).is_err(), "{slow}");
        assert!(
            start.elapsed() < limit * 10,
            "{slow}: {:?}",
            start.elapsed()
        );
    }
    let re = Regex::from_ucs2(&units("^(?:a+!)$"), 250).unwrap();
    assert_eq!(
        re.find_ucs2_within(&text, Instant::now() + limit)
            .unwrap()
            .unwrap()
            .range(),
        0..1000
    );
    let re = Regex::from_ucs2(&units("^(?:a+)$"), 250).unwrap();
    assert!(
        re.find_ucs2_within(&text, Instant::now() + limit)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_repeat_stops_where_the_rest_of_the_pattern_has_no_room() {
    let text = "run job --name web1 --tail 100";
    let within = |pattern: &str, text: &str| {
        let re = Regex::from_ucs2(&units(&format!("^(?:{pattern})$")), 250).unwrap();
        re.find_ucs2_within(&units(text), Instant::now() + Duration::from_millis(40))
            .map(|found| found.is_some())
    };
    for repeat in [
        "(?:--all|[^=]+)+",
        "(?:[^=]+)+",
        "(?:[^=]+|--all)+",
        "([^=]*?)+",
        "(?:(?:[^=]+)+)+",
    ] {
        assert_eq!(
            within(&format!("run {repeat} --name web1 --tail 100"), text),
            Ok(true),
            "{repeat}"
        );
        assert_eq!(
            within(&format!("run {repeat} --name web1 --tail 101"), text),
            Ok(false),
            "{repeat}"
        );
    }
    // What can be left out needs no room, and a look-around has an end of its own.
    assert_eq!(within("(?:ab?)+(?:c|)(?:d{0,3}|e)(?=$)", "aba"), Ok(true));
    assert_eq!(within("(?=(?:ab)+$)a(?:b|a)+", "abab"), Ok(true));
    assert_eq!(within("(?:a|b)+(?<=(?:a|b)+b)", "aab"), Ok(true));
    assert_eq!(within("(a)(?:b)+\\1?", "abb"), Ok(true));
    assert_eq!(within("(?:a(?:b)+){2,}c", "abbabc"), Ok(true));
}

#[test]
fn a_text_without_a_character_that_must_be_there_is_no_match_at_once() {
    let find = |pattern: &str, text: &str| {
        let re = Regex::from_ucs2(&units(&format!("^(?:{pattern})$")), 250).unwrap();
        re.find_ucs2_within(&units(text), Instant::now() + Duration::from_millis(100))
            .map(|found| found.is_some())
    };
    let long = "a".repeat(995);
    for pattern in [
        "a*a*a*a*b",
        ".*.*.*.*x",
        "(?:(.*)*b){1,3}",
        "(a+)+(?:c|d)?b",
    ] {
        assert_eq!(find(pattern, &long), Ok(false), "{pattern}");
    }
    // Not asked for: what may be left out, one of several, either letter case, and what a look-around holds.
    for (pattern, text) in [
        ("ab?", "a"),
        ("a(?:bc){0,2}", "a"),
        ("a|b", "a"),
        ("(?i:ab)", "AB"),
        ("a(?!b)", "a"),
        ("a(?<!b)", "a"),
        ("(?:(b)|a)\\1", "a"),
        ("(?:ab)+", "abab"),
        ("\u{1f600}x?", "\u{1f600}"),
    ] {
        let expected = read(&format!("^(?:{pattern})$"))
            .unwrap()
            .find_from_ucs2(&units(text), 0)
            .next()
            .is_some();
        assert_eq!(find(pattern, text), Ok(expected), "{pattern}");
    }
}

#[test]
fn a_short_search_looks_at_the_clock_too() {
    // Many short searches under one end: each must see that it is over.
    let re = Regex::from_ucs2(&units("^(?:a+b)$"), 250).unwrap();
    let over = Instant::now();
    assert!(re.find_ucs2_within(&units("aaaa"), over).is_err());
    let re = Regex::from_ucs2(&units("a"), 250).unwrap();
    assert!(re.find_ucs2_within(&units("a"), over).is_err());
}

/// The ways to go back to of a search that waits for a look-around inside it count too. The time that the first level
/// needs says how much it keeps: with 40 levels the search must end long before each has as much.
#[test]
fn the_memory_of_look_arounds_inside_each_other_is_one_sum() {
    let nested = |levels: usize| {
        let pattern = format!(
            "{}x{}",
            "(?:a?){600000}(?=".repeat(levels),
            ")".repeat(levels)
        );
        let re = Regex::from_ucs2(&units(&pattern), 250).unwrap();
        let start = Instant::now();
        assert!(
            re.find_ucs2_within(&[], start + Duration::from_secs(20))
                .is_err(),
            "{levels}"
        );
        start.elapsed()
    };
    let (few, many) = (nested(4), nested(40));
    assert!(
        many < few * 3 + Duration::from_millis(200),
        "4 levels {few:?}, 40 levels {many:?}"
    );
}

#[test]
fn groups_are_at_most_as_many_as_in_node() {
    assert!(read(&"()".repeat(32_767)).is_ok());
    assert_eq!(read(&"()".repeat(32_768)).unwrap_err(), "Too many captures");
}

#[test]
fn one_name_may_stand_in_each_alternative_of_one_group() {
    for pattern in [
        "(?<y>a)|(?<y>b)",
        "x(?:(?<y>a)|b(?:c|(?<y>d)))",
        "(?:(?<y>a)|(?:(?<y>b)|(?<y>c)))",
    ] {
        assert!(read(pattern).is_ok(), "{pattern}");
    }
}

#[test]
fn names_used_often_do_not_multiply_without_end() {
    let pattern = |n: usize| {
        let groups: Vec<_> = (0..n).map(|_| "(?<a>x)").collect();
        format!("(?:{})(?:{})", groups.join("|"), "\\k<a>".repeat(n))
    };
    assert!(read(&pattern(100)).is_ok());
    assert_eq!(
        read(&pattern(4800)).unwrap_err(),
        "too many references to a name that stands more than once"
    );
}

#[test]
fn the_words_of_a_mistake_are_those_of_node() {
    for (pattern, words) in [
        ("get (pods|svc", "Unterminated group"),
        ("get pods|svc)", "Unmatched ')'"),
        ("tail /var/log/[a-z", "Unterminated character class"),
        ("*.log", "Nothing to repeat"),
        ("ls **", "Nothing to repeat"),
        ("[z-a]+", "Range out of order in character class"),
        ("tail -n \\d{4,1}", "numbers out of order in {} quantifier"),
        ("(?i)select .*", "Invalid group"),
        ("(?P<name>web1)", "Invalid group"),
        ("C:\\logs\\", "\\ at end of pattern"),
        ("(?<y>a)(?<y>b)", "Duplicate capture group name"),
        ("(?<y>a)\\k<z>", "Invalid named capture referenced"),
        ("\\b+x", "Nothing to repeat"),
        ("(?<1a>x)", "Invalid capture group name"),
        ("a{1}{2}", "Nothing to repeat"),
        ("(?>a)", "Invalid group"),
        ("(?<=a)+", "Invalid quantifier"),
        ("(?ii:a)", "Repeated flag in flag group"),
        ("(?i--s:a)", "Multiple dashes in flag group"),
        ("(?-:a)", "Invalid flag group"),
        ("(?<\\u+061>a)", "Invalid Unicode escape"),
        ("(?<y>a)\\k", "Invalid named reference"),
        ("(?<y>a)[\\k]", "Invalid escape"),
        // Alternatives of two groups are no alternatives of each other.
        ("(?:a|(?<y>b))(?<y>c)", "Duplicate capture group name"),
        ("(?:a|(?<y>b))(?:(?<y>c)|d)", "Duplicate capture group name"),
        ("(?:(?<y>b)|a)(?:a|(?<y>c))", "Duplicate capture group name"),
        ("(?<y>a(?<y>b(?<y>c)", "Duplicate capture group name"),
        // Of two mistakes: the first one, a name used twice where its group ends, a missing name last.
        ("(?<y>a)(?<y>[", "Unterminated character class"),
        ("(?<y>a)(?<y>b)[", "Duplicate capture group name"),
        ("(?<y>a)\\k<z>[", "Unterminated character class"),
    ] {
        assert_eq!(read(pattern).err().as_deref(), Some(words), "{pattern}");
    }
}
