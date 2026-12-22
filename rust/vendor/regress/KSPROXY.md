# The copy of regress in ksproxy

This is [`regress`](https://github.com/ridiculousfish/regress) 0.12.0 by ridiculous_fish, as released on crates.io
(SHA-256 of the file `32eef8b209c3c1c15dbad02c1f30f9539f00dc7253e0cbcdaae442a50a09d7c1`), with the changes below. The
licences are MIT or Apache-2.0, in `LICENSE-MIT` and `LICENSE-APACHE`. The first commit of this folder is the release
without a change, so `git diff` shows every change.

ksproxy decides with it whether a `regex(...)` rule matches a command. So it must answer as `RegExp` of Node 26 does. It is
used with the features `utf16` and `prohibit-unsafe`.

## What was changed

| What | Example |
| --- | --- |
| Loop counters and group ends are put back on the way back | `(?:(?:a?)+){2}`, `((?:[ab]\|\1b))` |
| A name used twice stands for each of its groups | `(?:(?<y>a)\|(?<y>b))\k<y>` |
| A name used twice is a mistake also in two groups beside each other | `(?:a\|(?<y>b))(?:(?<y>c)\|d)` |
| Without the flag `u`: `\u{61}` is `u` 61 times, two halves written as escapes stay two units | `\u{61}`, `\ud83d\ude00` |
| A sign is no hex digit | `\u+061` |
| Without the flag `u`, letter case is that of `toUpperCase` | `(?i:s)` on U+017F |
| `\b+`, `\B?` and `[\k]` beside a named group are mistakes; names may hold characters outside the first plane | `\b+` |
| At most 32,767 capture groups | |
| Counts above 2147483647 are that number | `a{3000000000,2999999999}` |
| A group that never takes a character goes round once, however often it must | `(){2147483647}` |
| A text without a character that each match must hold is no match, without a search | `a*a*a*a*b` on `aaaa` |
| A repeat stops where the rest of the pattern has no room in the text, as in Node: else it tries each way to split the end | `run (?:--all\|[^=]+)+ --name web1` |
| Alternatives form a tree that is halved again and again, and compile in linear time: a list of any length needs no deep stack | 60,000 words |
| `Regex::from_ucs2`: a pattern of UTF-16 units, with the most groups inside each other as a number of the caller | |
| `Regex::find_ucs2_within`: the first match, or `OverLimit` when the time is over, also at its start, or the ways to go back to take over 100 MB | `(a+)+$` |
| The words of a mistake are those of Node, and of two mistakes the one that Node tells | `Unterminated group` |

`tests/ksproxy.rs` holds a test for each. In the tests of `regress` itself only this was changed: `\u{...}` is tested with the
flag `u`, and the texts of mistakes are the new ones.

## Known differences from Node

- A pattern whose references to names that stand more than once make over 100,000 pairs of a reference and a group is refused.
  Node refuses such a pattern too, from another size on (`Stack overflow`).
- Groups more than the given number deep are refused. Node takes thousands.
- A pattern with more than 65,535 repeats is refused. Node takes it, and then every match fails.
- A part that may match nothing, but could take a character, and must go round billions of times, `(?:x?){3000000000,}`, runs
  into the limit. Node answers no.
