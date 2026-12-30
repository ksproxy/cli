# Step 6d preview: errors and warnings of rules at load time

Preview only. Nothing is built. Base: main at 1f4291af. All counts come from reading the code and from a search, not
from a build.

## A. What 6d holds, and the line with step 7

In 6d: every text that ksproxy makes about a rule of an inventory **when it reads the inventory** (an error) or
**when it looks over a target** (a WARN). Also the six texts that 6c left.

Not in 6d: what a call is refused with at run time, what the agent receives, the DENIED and ALLOWED lines of
`ksproxy check`, and the reviewer. These are step 7.

| file | in 6d (function) | not in 6d (function) |
|---|---|---|
| inventory/checks.js | checkAllow, checkBlock | |
| rules/allowlist.js | validateRule, caseGroupProblem, SLOW_PATTERN, fieldWarnings (the frame) | the reader of a command (characterRefusal and its kin), decisions |
| rules/block.js | blockWarnings | blockRefusal |
| mcp/rules.js | checkRuleValue, the list and tool errors, regexWarnings, mcpBlockWarnings | the texts of a blocked call |
| ssh/index.js | sshRuleWarning, neverMatchesReason, blockRuleWarning | commandRefusal |
| command/block-words.js | neverBlocksText, neverMatchesReason | writeRuleRefusal and the words checks |
| redis/index.js | CASE_WARNING, ownBlockWarnings, ruleWarnings | redis/words.js refusals (only its `needs` text is in 6d) |
| kafka/index.js | firstWordText, openValueWarnings, valueNeeds, WRITES_NEEDED | wordsRefusal |
| mongodb/index.js | endingProblem, keyWarning, deadEndings | document.js refusals (only WRITES_NEEDED, JOINS_NEEDED are in) |
| engines/http-block.js | NO_ENDING, endingWarning, patternWarnings, pathWarning | the refusal by a block rule |
| engines/http.js | parseRule problems, endingProblem | readRequest and the call refusals |
| http, elasticsearch, rabbitmq, engines/http-service.js | the form of a rule, formText, keysText | |
| engines/sql.js, sql-service.js | the seven rule warnings, READ_ONLY_NEEDS, the `allow[i]` frames | the statement reader |
| kubernetes/cluster.js | lockWarnings texts, BLOCK_NEVER, the two `needs` texts | the gate |
| cassandra/index.js | ALWAYS_REFUSED, the frame | ownRefusal |
| ssh/init.js | the three texts left by 6c | |
| mcp/pin.js | the three texts of readOptions | |

**Where one function serves both.** Some load warnings or errors quote a text that a refused call also gets:

1. `NEEDS_INIT` (ssh/index.js): a refusal of a call and a warning.
2. The reader of a command (allowlist.js): a refusal of a call, and the `{problem}` of an ssh jump, of `init` and of
   an SQL or command rule.
3. `readRequest` (engines/http.js): quoted by the warning "every request with this path is refused".
4. The gate of kubernetes (`refusal.reason`): quoted by "this rule never allows anything: ...".
5. `ownRefusal` of cassandra: quoted the same way.

Proposal: 6d moves only the **frame** (for example `allow[{i}]: this rule never allows anything: {reason}`) and leaves
these five reasons for step 7. Then no run-time text and nothing the agent gets changes in 6d.

## B. Texts that would change

The dictionary (docs/LANGUAGE.md line 77) says:
"| refused | ksproxy did not run the call | not allowed, never allowed, not permitted, blocked, blocks, denied, ..."
So a rule **refuses**; "blocks" is not used. The names `block`, `block[i]` and "a block rule" stay (line 55). Line 153:
for a rule, "it never allows anything", not "opens".

All new entries go to one new file, `src/texts/rules.js`.

| # | file | today | after | rule | seen by |
|---|---|---|---|---|---|
| 1 | block.js | `allow[i]: this rule never allows anything: block[j] blocks every command it matches` | `... block[j] refuses every command it matches` | refused | person, script, log |
| 2 | mcp/rules.js | the same with `every call` | `... block[j] refuses every call it matches` | refused | person, script, log |
| 3 | ssh, command | `block[i]: this rule never blocks anything: it holds a control character, ...` | `this rule never refuses anything: ...` | refused; one thing, one text | person, script, log |
| 4 | ssh, command | `(... is blocked by every regex rule anyway)` | `(... is refused by every regex rule anyway)` | refused | person, script, log |
| 5 | engines/http-block.js | `a block rule takes no ending: it blocks the request whatever comes with it` | `... it refuses the request ...` | refused | person, web "not valid" |
| 6 | mongodb | `a block rule takes no ending: it blocks the command whatever comes with it` | `... it refuses the command ...` | refused | person, web "not valid" |
| 7 | engines/http-block.js | `this rule never blocks anything: every request with this path is refused before any rule: <reason>` | `this rule never refuses anything: ...` | refused | person, script, log |
| 8 | kafka | `this rule never blocks a command that runs: its first word "X" is not ...` | `this rule never refuses a command that runs: ...` | refused | person, script, log |
| 9 | mongodb | `the ending +key:X never opens anything: <needs>` | `the ending +key:X never allows anything: <needs>` | line 153 | person, script, log |
| 10 | engines/http.js | `the method CONNECT cannot be sent: ... sends one request and reads its reply` | `... reads its answer` | answer | person, web "not valid" |
| 11 | checks.js | `allow: must be "any" or an array of rule strings`; `block: must be an array of rule strings` | `allow: must be "any" or a list of rules`; `block: must be a list of rules` | one thing, one text (as mcp has it) | person, web "not valid" |
| 12 | allowlist.js | `rule must be a string` | `a rule must be a text` | a string is a "text" (6c) | person |
| 13 | allowlist.js | `"..." is only allowed as the last token: <rule>` | `"..." must be the last word of the rule: <rule>` | must; word (line 148) | person |
| 14 | allowlist.js, mcp | `regex pattern is empty` / `the regex pattern is empty` | `the regex pattern is empty` | one thing, one text | person |
| 15 | http forms | `an http rule is a method and a path, ...` / `a rule is a method and a path, ...` | `a rule is a method and a path, ...` | one thing, one text | person |
| 16 | ssh/init.js | `X is not accepted in a later entry` | `X is refused in a later entry` | refused | person |

That is 17 entries with new words (row 11 is two; rows 3, 4 and 14 cover two places each). About 87 more entries move with the
same words. Among them: the other "never matches" warnings of ssh, command, redis, http and kubernetes, the seven SQL
warnings, the endings of mongodb and http, the kubernetes proxy lock warnings, and the three texts of pin.js.

One thing, one text also means: ssh and command each have their own copy of the five "this pattern ... never matches"
texts and of rows 3 and 4. After 6d both use one entry each.

Per file (entries; "stays" means the text is not moved in 6d):

| file | move and reword | move unchanged | stays |
|---|---|---|---|
| inventory/checks.js | 2 | 3 | |
| rules/allowlist.js | 3 | 6 | reader texts (step 7) |
| rules/block.js | 1 | 0 | 4 run-time |
| mcp/rules.js | 1 | 8 | 4 run-time |
| ssh/index.js + command/block-words.js (shared) | 2 | 8 | NEEDS_INIT |
| redis | 0 | 5 | run-time |
| kafka | 1 | 5 | run-time |
| mongodb | 2 | 9 | run-time |
| engines/http-block.js | 2 | 8 | |
| engines/http.js | 1 | 5 | run-time |
| http, elasticsearch, rabbitmq, http-service | 1 | 5 | |
| engines/sql.js, sql-service.js | 0 | 8 | reader texts (step 7) |
| kubernetes/cluster.js | 0 | 10 | 1 (`this rule holds`) |
| cassandra | 0 | 2 | |
| ssh/init.js | 1 | 2 | |
| mcp/pin.js | 0 | 3 | |

Not a rule text, so not in 6d: headerNameWarnings (engines/http.js), a warning about a header name in `auth`. I can
add it if you want it closed with 6d.

## C. Who reads these texts as data

**By the start `block[` or `allow[`** (the `[i]:` start stays byte for byte, so none of these changes):
ssh ruleWarnings, redis ruleWarnings, httpRuleWarnings (engines/http-block.js), mongodb ruleWarnings and
deadEndings, kubernetes deadRules and ruleWarnings, command, kafka and local ruleWarnings.

**By more than the start:** cassandra ruleWarnings cuts each warning at the first `:` and then matches
`<rule>: this rule never allows anything` (the constant NEVER_ALLOWS). The words do not change in 6d. In the build the
constant must come from the same entry as the frame, so that they cannot differ.

**Run-time readers, not touched:** web/tally.js ruleOf and engines/http-block.js blockIndex read `allow[N]` and
`block[N]` from a refusal reason.

**`needs` texts** are used only for warnings: the code tests them only with `!== undefined`.

**e2e, site, scripts, test helpers:** none of them matches a rule warning. e2e counts "1 warning" only.

**Where the texts reach:**

- Terminal: `ksproxy start` (a `WARN` row and the screen), `doctor`, the rows of `validate`,
  `WARN <kind> "<name>": <warning>` of `ksproxy check`, and the `WARN` lines of a reconnect.
- JSON log: event `target_warn`, field `message`, holds the warning word for word. Rows 1 to 4 and 7 to 9 change it.
- A load **error** of a rule: the terminal. The web page shows only that the project is not valid.
- **The agent gets none of these texts.** list_targets and the agent notes show rules as written, no warnings.
- **The web page shows no rule warning** (src/web/fields.js says why: one can name the host). Its rule tester shows
  refusal reasons of calls only.

So a script that matches the words "blocks every" or "never blocks" in the log or in the output of `check` would have
to change.

## D. What stays fixed

- A rule as written: always byte for byte, also inside a warning.
- `allow[i]`, `block[i]`, `allow: "any"`, `+body`, `+key:NAME`, `+query:NAME`, `regex(...)`, `*`, `...`, `\*`.
- Field names: `init`, `writes`, `joins`, `readOnly`, `manifestRoots`, `fileRoots`.
- Example rules (`GET /api/search`, `get ... -n shop`).
- The message of Node in `regex does not compile: <message>`.
- Event name `target_warn` and its fields; `WARN`; exit codes.

## E. Counts and cost

- Known list: 157 -> about 146. Eleven entries leave (block-words 2, ssh 2, block.js 1, mcp/rules 1, mongodb 1,
  http-block 2, http.js 1, kafka 1). `this rule holds ...` of kubernetes stays listed: there "end" means a place in a
  pattern.
- NOT_IN_THE_LIST: 14 -> 14.
- The 20 exceptions of the sayText test (rule errors): 20 -> 0, so the list and its scanner rule can be removed.
- SURFACE: inventory/checks.js can probably join. The other files keep run-time texts until step 7. The build checks
  this file by file.
- Cost: one new file (src/texts/rules.js), about 17 source files, about 25 test files (about 100 lines hold old
  words; only some change), about 15 documents (about 80 lines; 28 in docs/LOGIC.md). Proof as in 6c: the same
  inventories through main and through the branch, with only the rows of B as differences. It is larger than 6c.

## F. Questions (my pick first)

1. Follow the dictionary: a rule "refuses", not "blocks" (rows 1 to 8)? **Yes.** The other choice is to add to the
   dictionary that "a block rule blocks", and then rows 1 to 8 stay as they are.
2. The five reasons that a refused call also gets: **leave them for step 7 and move only the frame now**, or change
   warning and refusal together in 6d?
3. ssh and command have two copies of the same "never matches" code. **Share the text entries only**, or also make it
   one function?
4. headerNameWarnings: **leave it for step 7**, or move it in 6d?
