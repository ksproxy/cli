# Trial 0b: can `regex(...)` rules answer in Rust as in Node?

**`regex(...)` rules can answer as today, because a copy of `regress` 0.12.0 with small corrections (135 new lines) gave Node's answer on 45,349,439 pairs of pattern and text, but for 228 in patterns with a flags group that turns on `i`. With the released `regress` 0.12.0 they cannot: it allows texts that Node refuses, and never ends on some harmless patterns.**

Done on 2026-12-22 with ksproxy 0.25.0 (`b8d516c`), Node 24.24.0, Rust 1.97.0, on Linux x86_64 with 4 processors.

The first comparison (0 differences) was right for the patterns it had. The recorded rules hold no nested repeats that go wrong, and little odd syntax. Patterns made at random do.

## What was asked

1. Repeat the comparison, and go further: slow patterns, odd texts, random patterns, JavaScript syntax the tests do not use.
2. Which patterns compile at all.
3. Whether every other use of a regular expression on a rule in `src/allowlist.js` is possible.
4. How to stop a slow pattern after 100 ms.
5. The words of `regex does not compile: ...`.

## What was run

```bash
# As the user tester, on a copy of the tree, with Node 24 first on PATH: the 27 test files of the rules (446 tests, 30 s)
F=$(ls test/*.test.js | grep -E "allowlist|block|rule|spans")
REC_TREE=$PWD REC_OUT=$REC node --import ./test/guard.js --import record.mjs --test $F   # record.mjs: plan 10, appendix A
REC_PAIRS=$PAIRS node --import ./test/guard.js --import tools/watch-matches.mjs --test $F

# In this folder
cargo build --release                                   # with the released regress
tools/changed.sh $WORK                                  # with the changed one
cargo build --release --features quickjs --target-dir $WORK/quick
node tools/jobs.mjs $TREE $REC $PAIRS $JOBS 1           # groups 1 to 8; a second time with the seed 77
node tools/loops.mjs $JOBS 2 40000                      # group 9; with 77: 60000
node tools/pieces.mjs $JOBS 1 40000                     # group 10
RUST=$PROGRAM SIDE=$NAME tools/run.sh $JOBS 1-recorded 2-slow ...
node tools/classify.mjs $TREE JOBS NODE RUST ...        # what the differences have in common
node tools/folds.mjs $PROGRAM $OUT X 0                  # every UTF-16 unit against every other
$PROGRAM time; $PROGRAM steps; $PROGRAM pike 24
node tools/speed.mjs $PROGRAM; node tools/mistakes.mjs $PROGRAM
```

Each pair asks what `src/allowlist.js` asks: does the pattern alone compile, does `^(?:PATTERN)$` compile, does it match within 100 ms, and where are its groups. The Rust side answered every pair through the helper process of question 4. Pattern and text go in as UTF-16 units (`from_unicode`, `find_from_ucs2`), as Node reads them without the flag `u`.

## 1. Answers

"Compared" are the pairs that both sides answered within 100 ms. "Wrong" counts a different answer or different places of the groups.

| Group | Patterns | Compared | Wrong, released `regress` | Wrong, changed `regress` | Wrong, QuickJS |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1. Recorded rules, not marked slow, each with all 1,713 recorded texts | 4,057 | 3,880,245 | 0 | 0 | 0 |
| 2. Recorded rules that `ruleWarning` marks as slow | 622 | 1,013,004 | 0 | 0 | 0 |
| 3. Group 1 as a block rule reads it, `(?s:...)` | 4,057 | 3,938,487 | 0 | 0 | 0 |
| 4. The pairs the tests really ran, those of the naming too | 31,854 | 31,836 | 0 | 0 | 0 |
| 5. Group 1 with 300 odd texts (line ends, U+2028, U+00A0, U+FEFF, emoji, half pairs) | 4,057 | 679,800 | 0 | 0 | 0 |
| 6. A list of JavaScript syntax (`tools/syntax.mjs`) | 410 | 106,898 | 41 | 0 | 0 |
| 7. Random patterns of the whole syntax | 160,000 | 1,614,112 | 1,965 | 107 * | 108 * |
| 8. Pieces of syntax in any order | 400,000 | 896,686 | 731 | 0 | 0 |
| 9. Small nested repeats over `a` and `b`, all texts of up to 5 | 40,000 | 2,519,789 | 912 | 0 | 0 |
| 10. Single characters, escapes and classes, with and without `i` | 40,000 | 11,851,574 | 22,599 | 7 * | 7 * |
| 5, 7, 8, 9, 10 again with other random numbers | 664,057 | 18,817,008 | not run | 114 * | 119 |

- `*`: every one is in a pattern with a flags group that turns on `i`. What is behind them is told to the main session only.
- The counts under "Compared" are those of the changed `regress`; the others differ a little, because they refuse other patterns.
- Of the 119 of QuickJS, 1 is in a pattern without such a group; see "Which engine".
- Letter case, all of it: each of the 65,536 units against each other, alone and in a class: 0 wrong with the changed `regress`, 60 units wrong with the released one.

### What the released `regress` does wrong

| What | Example | Node | `regress` 0.12.0 |
| --- | --- | --- | --- |
| **Never ends** on a repeat in a repeat that can match nothing | `(?:(?:a?)+){2}` on `aaba` | no, at once | no end |
| **Wrong answer** for a repeat in a repeat, both ways | `(?:(?:a\|a?)?){2}` on `aaaa` | no | **yes** |
| | `(?:(?:b+){2,}){2,}` on `bbbbb` | yes | no |
| **Wrong answer** for a back reference inside its own group | `((?:[ab]\|\1b))` on `bb` | no | **yes** |
| A name used twice | `(?:(?<y>a)\|(?<y>b))\k<y>` on `a` | no | **yes** |
| `\u{...}` | `\u{61}` on `a` | no: it means `u` 61 times | **yes** |
| Two halves written as escapes | `\ud83d\ude00` on an emoji | yes | no |
| Letter case beyond ASCII | `(?i:s)` on U+017F | no | **yes** |

The first three are plain faults of the engine. Its loop counters and group ends were not put back when it goes back to try another way.

### The changed copy

`tools/regress-0.12.0.patch`, 6 files, 135 new lines, corrects each line of the table, and:

- compiles long lists of alternatives in linear time (3,000 words took 230 ms, so the rule was refused as too slow; 10,000 words 2.7 s),
- takes groups nested up to 20,000 deep instead of 256,
- adds a limit of time or of steps (question 4).

Of `regress`'s own tests, 4 fail with it, and each demands the opposite of the change: 3 want `\u{61}` to mean `a` without the flag `u`, and 1 wants 5,000 nested groups refused. All others pass.

With the crate's feature `prohibit-unsafe`, groups 6 and 9 gave the same result at the same speed. I propose to use it.

## 2. Which patterns compile

| Kind of pattern | Node | Released | Changed | QuickJS |
| --- | --- | --- | --- | --- |
| Groups nested more than about 250 deep | takes them | refuses | takes them | refuses some |
| `\b+`, `\B?` | refuses | takes | refuses | refuses |
| `\u{41}+` | refuses | takes | refuses | refuses |
| `[\c-\u{61}]` | takes | refuses | takes | takes |
| `(?<a>x)[\k]` | refuses | takes | refuses | takes |
| A name outside the first plane, `(?<𝒜>a)` | takes | refuses | takes | takes |
| 65,534 groups and more | refuses | takes 65,535 | refuses | refuses, from fewer groups on |
| `x{1,0` without `}` | takes | takes | takes | refuses |
| `(?<a>b\|(?<\u0061>))` | refuses | refuses | refuses | takes |
| `x*` 70,000 times | takes it, then every match fails | refuses | refuses | takes |

With the changed copy the last line is the only one left: 1 pattern of 1.35 million. ksproxy would refuse that rule at the start instead of at each command.

Node compiles a rule outside its 100 ms. The helper process counts it in.

## 3. The other uses in `src/allowlist.js`

All are possible with the same crate.

| Use | How |
| --- | --- |
| `compileRegexRule`, `validateRule`, `compiles` | `Regex::from_unicode` on the units, twice as today: alone, and in `^(?:...)$` |
| `matchRegexRule`, `testWithin` | the first match, with the limit |
| `groupPlaces` (flag `d`, 20 ms) | the same call gives the places of all groups in UTF-16 units, compared in every group above |
| `namingBatch` (many runs, one guard of 1,000 ms) | one loop with one end time for all runs; the patterns it makes are group 4 |
| `runWays`: `pieceTest`, one piece against one unit, with or without `i` | `Flags { icase }`; group 10 |
| `ruleWarning`: `overlap`, two atoms against 130 characters | two compiled atoms; group 10 |
| `patternSpans`, `readPattern`, `wordPlaces`, `slowPattern`, `patternItems` | they read the pattern as text. Their own fixed patterns are small; those with the flag `y` become a test at the start of the rest of the text, or a few lines of plain Rust |
| Covering, the marks, the words of a rule | no regular expression of a user |

`src/kinds/engines/sql.js` and `src/kinds/kubernetes/cluster.js` also compile single classes of a rule; group 10 covers that form. Halves of surrogate pairs work inside the engine, but Rust text cannot carry them to it (plan 10, section 4).

## 4. The time limit

| | Helper process (`KSPROXY_PART=match`) | Limit inside the changed `regress` | Limit inside QuickJS |
| --- | --- | --- | --- |
| One normal match, compiled each time | 0.055 ms, 99%: 0.11 ms | 0.008 ms, 99%: 0.02 ms | 0.078 ms, measured through the helper |
| Refusal of `(a+)+$` on 1,000 characters | 102.8 ms | 100.01 ms | 95.5 ms (set to 95) |
| The match after it | 2.0 ms (a new process), then 0.15 ms | 0.008 ms | 0.4 ms |
| Memory during a slow match | 3.7 MB, gone afterwards | the same, in ksproxy | 5 MB |
| Stops a pattern that is slow to compile | yes | no, as Node today | no |
| A crash of the engine | refuses the rule, ksproxy goes on | ends ksproxy | ends ksproxy |

`(a*)*b`, `(a|a)*b`, `(?:a{1,1000}){1,1000}b` behaved the same. The next match always worked.

- **`pikevm`, the other backend of `regress`: no.** It takes 0.15 s for `(a+)+$` on 20 characters and 1.9 s on 24, so it does not stop slow patterns. It also reads UTF-8 only.
- **A limit of steps** instead of time gives the same answer on a busy machine too, but the same 5 million steps took from 18 to 40 ms, so it refuses other rules than today.

**My choice: the time limit inside the changed `regress`.** It is exact, 7 times faster than the helper, and needs no process. The helper is the way to go if an engine without a limit is chosen.

**Rust is slower on heavy patterns,** by 3 to 4 times (`.*.*.*x` on 400 characters: 12.6 ms in Node, 46 ms). So a few rules that Node just finishes in 100 ms are refused as too slow in Rust: 9 of 3.9 million pairs in group 1, such as `r [^a]+ [^a]+ ...` ten times over; `ruleWarning` does not mark those. See open question 3.

## Which engine

| Crate | Publisher, newest release | Licence | For | Against |
| --- | --- | --- | --- | --- |
| `regress` 0.12.0, changed | ridiculousfish; 2026-08-23, five releases in 13 months | MIT or Apache-2.0 | 0 differences without `(?i:`, no C, limit inside, +0.05 MB | ksproxy keeps its own copy until the corrections are in a release |
| `rquickjs` 0.15.0 (QuickJS in C) | DelSkayn; 2026-11-27, five releases in 5 months | MIT | unchanged from crates.io, has its own way to stop | reads `[\W-0-C]` as with a range `0-C` (`9` matches, in Node it does not), refuses `x{1,0`; C code reads the text of the agent; a C compiler for each platform; +1.2 MB |
| `memchr` 2.8.4, needed by `regress` | BurntSushi; 2026-12-06 | Unlicense or MIT | | |

Not taken: `fancy-regex` 0.22.0 (2026-12-21, MIT) and `regex` read another syntax than JavaScript; `boa_engine` 0.22.0 uses `regress` itself; `v8` would be Node's own engine, but was not tried.

## 5. The words of a mistake

| Rule | Node today | `regress` |
| --- | --- | --- |
| `get (pods\|svc` | Invalid regular expression: /get (pods\|svc/: Unterminated group | Unbalanced parenthesis |
| `get pods\|svc)` | ...: Unmatched ')' | Unbalanced parenthesis |
| `tail /var/log/[a-z` | ...: Unterminated character class | Unbalanced bracket |
| `*.log` | ...: Nothing to repeat | Invalid atom character |
| `[z-a]+` | ...: Range out of order in character class | Range values reversed, start char code is greater than end char code. |
| `tail -n \d{4,1}` | ...: numbers out of order in {} quantifier | Invalid quantifier |
| `(?i)select .*` | ...: Invalid group | Invalid group modifier |
| `(?P<name>web1)` | ...: Invalid group | Invalid group modifier |
| `C:\logs\` | ...: \ at end of pattern | Incomplete escape |
| `(?<y>a)(?<y>b)` | ...: Duplicate capture group name | Duplicate capture group name |
| `(?<y>a)\k<z>` | ...: Invalid named capture referenced | Backreference to invalid named capture group: z |
| `\b+x` | ...: Nothing to repeat | Quantifier not allowed here |

Eight test files hold Node's exact words `Invalid regular expression: /(a/: Unterminated group`. In our own copy, `regress` can say Node's words at each place where it finds the mistake. A pattern with two mistakes may then name the other one first. This was not built.

## 6. Against Node 26.15.1

The program files of ksproxy hold Node 26.15.1 (`scripts/build-binary.mjs`), so the changed `regress` was compared with that version too: Linux x64 from nodejs.org, checked against its `SHASUMS256.txt`. The patterns and texts are those of question 1, with the same random numbers. The parts above are against Node 24.24.0.

```bash
NODE=$NODE26 RUST=$PROGRAM SIDE=$NAME tools/run.sh $JOBS 1-recorded 2-slow 3-dot-all 4-really-run 6-syntax 7-random 10-pieces
```

| Group | Compared | Wrong, changed `regress` | Too slow only in Rust |
| --- | ---: | ---: | ---: |
| 1. Recorded rules, not marked slow | 3,880,245 | 0 | 9 |
| 2. Recorded rules marked as slow | 1,013,004 | 0 | 4 |
| 3. Group 1 in `(?s:...)` | 3,938,487 | 0 | 9 |
| 4. The pairs the tests really ran | 31,836 | 0 | 0 |
| 6. The list of JavaScript syntax | 106,898 | 0 | 0 |
| 7. Random patterns | 1,614,113 | 0 | 33 |
| 7. again with other random numbers | 1,612,363 | 0 | 32 |
| 10. Single characters, escapes and classes | 11,851,574 | 0 | 0 |
| 10. again with other random numbers | 11,845,554 | 0 | 0 |
| **Together** | **35,894,074** | **0** | **87** |

- "Wrong" counts a different answer or different places of the groups. None is left.
- **Compiling:** the same 1 pattern differs, `x*` 70,000 times.
- **Speed:** the pairs that are too slow only in Rust belong to open question 3.
- **Not run against 26.15.1:** groups 5, 8 and 9, the letter case of every unit, the released `regress`, QuickJS, and the words of mistakes.

## Open questions for the owner

1. **Decided by the owner on 2026-12-22: use the corrected copy.** The question was: may ksproxy carry its own corrected copy of `regress`? Without it, the released engine would allow commands that a rule does not allow. Proposal: yes, in `rust/vendor/regress`, with its licences and the feature `prohibit-unsafe`. Offer the corrections to its author, and go back to the released crate when they are in. If not: QuickJS, with the two rare forms above refused at the start.
2. **Patterns with a flags group that turns on `i`.** The main session has the details and the proposal.
3. **Decided by the owner on 2026-12-22: 400 ms in Rust.** The question was: 100 ms, or more? Rust needs 3 to 4 times as long for heavy patterns. Proposal: 400 ms in Rust, so that no rule that works today is refused. A slow rule then holds a decision 0.3 s longer.
4. **Decided by the owner on 2026-12-22: the proposal.** The words of a mistake. Proposal: the same words as today.
5. **Decided by the owner on 2026-12-22: the proposal.** Nested groups. Proposal: at most 250 deep, as the released crate has it, with a plain error at the start. No real rule comes near it, and the program then needs no larger stack. Two recorded rules of the tests are nested deeper, so their recorded answers would go to the list of differences.

## Not checked

- macOS, arm64 and the static Linux build (musl): only Linux x86_64 with glibc.
- The whole decision (`decideNamed` and so on) in Rust: only the engine and the questions that the code asks it.
- Whether the author of `regress` takes the corrections. Nothing was sent.
- Random patterns cannot prove that no difference is left. Before step 1 ends, `tools/run.sh` should run again on new random numbers.
