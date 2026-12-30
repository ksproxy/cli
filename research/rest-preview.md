# Preview: the rest of the language plan, in one round

Nothing is built. This page is for one decision by the owner. Base: `origin/main` at 29fbeca.

Words used: **R** = the words change (mostly also moved to `src/texts/`), **M** = moved or left as it is, **F** = fixed, never changed.
Areas: **7** refusals and run-time reasons, **8** what the agent receives, **9** the rest.

Not looked at: the files of part 6e (`secret-sources.js`, `secret-command.js`, `secret-file.js`, `vault.js`, `password-login.js`, `askpass.js`). `docs/SESSION-AND-LOG.md` was not opened.

## Summary

- Rows in table B: **321** (area 7: 201, area 8: 43, area 9: 77). Rows an agent can read: 180. One row is often one pattern over many kinds.
- Known list: 146 today -> **3** after this build (all 3 are in part 6e files), 0 if part 6e takes them.
- `NOT_IN_THE_LIST`: 14 -> **9**.
- `SURFACE`: 41 files today. See section G.

## A. Inventory per area

Counts were made by hand and by file group, so read M and F as close, not exact. Groups A1 to A3 count texts that are still outside the lists. A4 also counts the texts that are in the lists already.

| group | R | M | F |
|---|---|---|---|
| A1 | 127 | 418 | 34 |
| A2 (with 40 R, 33 M of shared reasons that A1 also counted) | 100 | 295 | 4 |
| A3 | 95 | 439 | 22 |
| A4 | about 45 | most of the rest | about 60 |

### A1. engines, rules, server, port forwards

Counts are distinct literal texts per file (a text written twice counts once). Texts already printed by sayText are not counted. Code, SQL, regex and header values are left out. M includes internal errors and labels that move unchanged. One-word texts were added by eye, so they may not be complete.

| file | function(s) | R | M | F |
|---|---|---|---|---|
| src/kinds/engines/command.js | workRoot, runClient | 0 | 2 | 0 |
| src/kinds/engines/connection-string.js | STRING_TEXTS, otherScheme, optionRefused, unusedNote | 6 | 10 | 0 |
| src/kinds/engines/doctor.js | all (already listed) | 0 | 0 | 0 |
| src/kinds/engines/file-roots.js | fileRootsRefusal | 7 | 13 | 0 |
| src/kinds/engines/http-block.js | blockLines | 1 | 0 | 0 |
| src/kinds/engines/http-service.js | readAuth, authText, firstRefusal, decide, agentSection, tool | 4 | 16 | 2 |
| src/kinds/engines/http.js | readRequest and readers, decideRequest, requestRefusal, auth, send, REASONS | 30 | 55 | 3 |
| src/kinds/engines/mcp-client.js | endText, httpText, failure, connect, headers | 6 | 24 | 0 |
| src/kinds/engines/pod-stream.js | REASONS | 3 | 13 | 0 |
| src/kinds/engines/relay.js | none | 0 | 0 | 0 |
| src/kinds/engines/resp.js | ReplyReader, exchange, formatReply | 4 | 18 | 7 |
| src/kinds/engines/sql-connection.js | option texts, TLS_ASKED, namedAddress | 3 | 14 | 0 |
| src/kinds/engines/sql-service.js | TLS way out, decideStatement, open, agentSection, tool | 5 | 41 | 1 |
| src/kinds/engines/sql.js | reader (quotedEnd, scan, readWords, splitRule) | 21 | 45 | 0 |
| src/kinds/engines/string-target.js | connection string target | 0 | 6 | 0 |
| src/kinds/engines/tunnel.js | checkTunnel, runArgs, streams, masters | 5 | 20 | 0 |
| src/rules/allowlist.js | readers of commands, unmatchedDecision, decideNamed, describeAllow | 5 | 29 | 0 |
| src/rules/block.js | blockRefusal | 5 | 1 | 0 |
| src/rules/review.js | SYSTEM_TEXT, callModel, judge, askReview | 3 | 19 | 1 |
| src/rules/rule-tester.js | TEST_ERRORS, fixed reasons | 1 | 8 | 6 |
| src/rules/rules-history.js | none | 0 | 0 | 0 |
| src/rules/rules-id.js | code values only | 0 | 1 | 0 |
| src/rules/spans.js | none | 0 | 0 | 0 |
| src/server/broker.js | CALL_FAILED, callRefusal, askCall | 1 | 9 | 1 |
| src/server/control.js | BAD_REQUEST | 0 | 1 | 0 |
| src/server/exec.js | none (system error texts only) | 0 | 0 | 0 |
| src/server/expose.js | all already listed | 0 | 0 | 0 |
| src/server/listen-status.js | all already listed | 0 | 0 | 0 |
| src/server/listen.js | parseListen, TOKEN_TEXT, serve, claim | 7 | 16 | 1 |
| src/server/listener-lines.js | addCommand (rest listed) | 0 | 0 | 1 |
| src/server/mcp-all.js | JSON-RPC parse error | 0 | 0 | 1 |
| src/server/mcp.js | instructionsFor, handleMessage | 1 | 2 | 5 |
| src/server/server-change.js | serverMoved | 0 | 1 | 0 |
| src/server/session-tools.js | none | 0 | 0 | 0 |
| src/server/session.js | none | 0 | 0 | 0 |
| src/server/token.js | tokenLines (rest listed) | 0 | 1 | 0 |
| src/server/tools.js | noSessionText, list_targets, fit/cut lines, execTool, answerCall | 8 | 45 | 5 |
| src/ports/portforward.js | checks of entries, warnings, hideRoute | 1 | 8 | 0 |
| **total** | | **127** | **418** | **34** |

Change rows by area: area 7 = 79, area 8 = 18, area 9 = 30 (total 127).

### A2. cassandra, command, elasticsearch, http, kafka, kubernetes, local, own, shared; reasons shared by a warning and a refusal

Counts are texts (a reason and its short text count as two). Field paths used as `{where}` frames, sample rules, code values, SQL and file formats are not counted. The number in brackets is the area. Counts are made by hand and may be off by a few.

| file | function(s) | R | M | F |
|---|---|---|---|---|
| src/kinds/cassandra/index.js | TEXT_LINE, NO_KEYSPACE, notes (8) | 0 | 3 | 0 |
| src/kinds/cassandra/index.js | checkCqlsh: skip reason and way out (9) | 3 | 3 | 0 |
| src/kinds/cassandra/index.js | kind fields, sample description (9) | 0 | 3 | 0 |
| src/kinds/cassandra/index.js | ownRefusal (7) | 1 | 3 | 0 |
| src/kinds/command/index.js | PLAIN_WORDS (8) | 0 | 1 | 0 |
| src/kinds/command/index.js | resolveProgram (9) | 3 | 0 | 0 |
| src/kinds/command/index.js | neverBlocks (9) | 0 | 1 | 0 |
| src/kinds/command/index.js | stateRefusal, repeatedRefusal (7) | 1 | 7 | 0 |
| src/kinds/command/index.js | envText, openingMessage (9) | 1 | 3 | 0 |
| src/kinds/command/index.js | pingLine, runPing (9) | 1 | 4 | 1 |
| src/kinds/command/index.js | doctor, downMessage, backMessage, upMessage (9) | 2 | 3 | 0 |
| src/kinds/command/index.js | TOOL_TEXT, schema, bullet, cutHint (8) | 1 | 4 | 0 |
| src/kinds/command/index.js | agentSection (8) | 1 | 6 | 0 |
| src/kinds/command/index.js | nouns, title, sample (9) | 0 | 3 | 0 |
| src/kinds/command/block-words.js | all texts already in the list | 0 | 0 | 0 |
| src/kinds/own.js | ownKind noun and title (9) | 0 | 1 | 0 |
| src/kinds/shared.js | REVIEWED (8) | 0 | 1 | 0 |
| src/kinds/index.js | no text | 0 | 0 | 0 |
| src/kinds/elasticsearch/index.js | PAIRS, WRITE_PAIRS (7) | 1 | 21 | 0 |
| src/kinds/elasticsearch/index.js | fixedRefusals (7) | 5 | 16 | 0 |
| src/kinds/elasticsearch/index.js | tool bullet and description, refusedNote, endingsNote (8) | 2 | 2 | 0 |
| src/kinds/elasticsearch/index.js | nouns, title, sample, doctor detail (9) | 0 | 4 | 0 |
| src/kinds/http/index.js | HOLDS words of checkAuth (9) | 0 | 5 | 0 |
| src/kinds/http/index.js | NOT_FOR_REVIEW (7) | 0 | 1 | 0 |
| src/kinds/http/index.js | QUERY_NOTE, endingsNote, OVERRIDE_NAMES_NOTE (8) | 1 | 2 | 0 |
| src/kinds/http/index.js | authText (9) | 0 | 5 | 0 |
| src/kinds/http/index.js | downMessage, backMessage (9) | 1 | 1 | 0 |
| src/kinds/http/index.js | toolBullet, agentSection (8) | 1 | 5 | 0 |
| src/kinds/http/index.js | tool definition and schema (8) | 1 | 5 | 0 |
| src/kinds/http/index.js | nouns, sample (9) | 0 | 2 | 0 |
| src/kinds/http/reach.js | hostAnswers, throughTunnel details (9) | 0 | 10 | 1 |
| src/kinds/kafka/index.js | locate, open notes, perform stderr (9) | 3 | 1 | 0 |
| src/kinds/kafka/index.js | wordsRefusal, clientRefusal, writeRuleRefusal (7) | 5 | 16 | 0 |
| src/kinds/kafka/index.js | openingMessage, doctor, down, back, nouns, sample (9) | 2 | 6 | 0 |
| src/kinds/kafka/index.js | toolBullet, cutHint, tool definition (8) | 1 | 4 | 0 |
| src/kinds/kafka/index.js | agentSection (8) | 2 | 7 | 0 |
| src/kinds/kubernetes/cluster.js | HELD warning (9) | 1 | 0 | 0 |
| src/kinds/kubernetes/cluster.js | manifestRefusal (7) | 3 | 11 | 0 |
| src/kinds/kubernetes/cluster.js | fromFileRefusal (7) | 1 | 9 | 0 |
| src/kinds/kubernetes/cluster.js | argsRefusal, verbRefusal (7) | 7 | 9 | 0 |
| src/kinds/kubernetes/cluster.js | localPathRefusal, kustomizeRefusal (7) | 0 | 8 | 0 |
| src/kinds/kubernetes/cluster.js | flagCheck (7) | 2 | 7 | 0 |
| src/kinds/kubernetes/cluster.js | hardRefusalDetail, NOT_NAMED (7) | 2 | 9 | 0 |
| src/kinds/kubernetes/cluster.js | versionCheck, openCluster, tunnelPortInUse (9) | 2 | 10 | 0 |
| src/kinds/kubernetes/cluster.js | kubeconfigText (file content) | 0 | 0 | 1 |
| src/kinds/kubernetes/forward.js | logTail, openForwardProxy (9) | 2 | 4 | 0 |
| src/kinds/kubernetes/index.js | downMessage, backMessage, reapStale, openingMessage (9) | 4 | 2 | 0 |
| src/kinds/kubernetes/index.js | notForReview (7) | 1 | 0 | 0 |
| src/kinds/kubernetes/index.js | agentSection (8) | 3 | 9 | 0 |
| src/kinds/kubernetes/index.js | bullet, cutHint, tool definition (8) | 0 | 5 | 0 |
| src/kinds/kubernetes/index.js | noun, sample (9) | 0 | 2 | 0 |
| src/kinds/kubernetes/routes.js | all texts already in the list; WARN frame | 0 | 0 | 1 |
| src/kinds/local/folder.js | localFolderProblem (9) | 2 | 3 | 0 |
| src/kinds/local/folder.js | valueProblem (7) | 9 | 9 | 0 |
| src/kinds/local/folder.js | pathsProblem, wildcard, written, review (7) | 7 | 4 | 0 |
| src/kinds/local/scope.js | sedProblem, optionProblem, pathProblem (7) | 4 | 5 | 0 |
| src/kinds/local/index.js | folderProblem (9) | 2 | 0 | 0 |
| src/kinds/local/index.js | refusedOptionsText, pathsNotes (8) | 1 | 5 | 0 |
| src/kinds/local/index.js | regexProblem, unlisted, decideLocal (7) | 4 | 5 | 0 |
| src/kinds/local/index.js | count, doctor, down, back, noun, sample (9) | 1 | 5 | 0 |
| src/kinds/local/index.js | bullet, cutHint, tool definition (8) | 1 | 4 | 0 |
| src/kinds/local/index.js | agentSection (8) | 2 | 11 | 0 |
| src/kinds/ssh/index.js | shared reason 1: NEEDS_INIT (7) | 0 | 1 | 0 |
| src/kinds/engines/sql.js | shared reason 2: statement reader (7) | 22 | 12 | 0 |
| src/rules/allowlist.js | shared reason 2: command reader (7) | 3 | 5 | 0 |
| src/kinds/engines/http.js | shared reason 3: request reader (7) | 15 | 15 | 0 |
| (kubernetes, cassandra, kafka) | shared reasons 4 to 6: counted in the rows above | 0 | 0 | 0 |
| **total, my files** | | **100** | **295** | **4** |
| **total, shared reasons outside my files** | | **40** | **33** | **0** |

### A3. mcp, mongodb, mssql, mysql, oracle, postgres, rabbitmq, redis, sqlite, ssh

| file | function(s) | R | M | F |
|---|---|---|---|---|
| mcp/activity.js | outcomeText, activityText | 2 | 6 | 4 |
| mcp/answer.js | partText, structuredText, scopesText, answerOf | 3 | 17 | 1 |
| mcp/browser-login.js | constants, listenForAnswer, browserLogin, outcomeOf | 5 | 9 | 1 |
| mcp/discover.js | constants, discover | 1 | 5 | 0 |
| mcp/oauth-client.js, oauth-http.js | constants, askJson, loginUrlProblem | 0 | 6 | 0 |
| mcp/login.js | constants, makeLogin, openLogin | 3 | 5 | 0 |
| mcp/index.js | validate, open*, failure, finishOpen, count, doctor, downMessage, sessionFiles | 3 | 25 | 1 |
| mcp/index.js | refusedText, perform, agentLines, tool definition | 7 | 13 | 0 |
| mcp/export.js | definitionOf, blockNotes, exportTools, fitTools | 9 | 5 | 3 |
| mcp/pin.js | hints, go, REFUSED_PROGRAMS, PYTHON_MODULES (texts outside the list) | 0 | 12 | 0 |
| mcp/rules.js | checkRule, checkMcpAllow, describeRules, countedText, blockReason, readCall, decideCall | 6 | 16 | 3 |
| mongodb/document.js | readers, commandRefusal, closedRefusal, TUNNEL_REFUSALS: reasons | 12 | 23 | 0 |
| mongodb/document.js | the same: short codes | 6 | 13 | 0 |
| mongodb/index.js | checks, open, notes, doctor, status texts | 1 | 15 | 0 |
| mongodb/index.js | agentLines, tool definition | 4 | 14 | 0 |
| mongodb/script.js | FIXED_SCRIPT (stderr notes) | 1 | 2 | 1 |
| mssql/index.js | failures, decide, findings, macCaFile, labels | 0 | 16 | 3 |
| mssql/index.js | TEXT_LINE, READ_ONLY_LINE, NOTES | 0 | 4 | 0 |
| mysql/index.js | findings, clientFamily, noopAdvice, labels | 2 | 28 | 0 |
| mysql/index.js | notes | 0 | 2 | 0 |
| postgres/index.js | findings, psqlAdvice, labels | 1 | 17 | 1 |
| postgres/index.js | notes | 0 | 2 | 0 |
| oracle/index.js | characterRefusal, sqlplusRefusal, passwordProblem, CHECK_NOTE, labels | 4 | 9 | 1 |
| oracle/index.js | textLine, notes | 0 | 3 | 0 |
| rabbitmq/index.js | fixedRefusals, doctorDescribe, labels | 0 | 16 | 0 |
| rabbitmq/index.js | tool texts, refusedNote, vhostNote, ending hole | 0 | 5 | 0 |
| sqlite/index.js | findings, file guard, version check, doctor, probe, labels | 2 | 30 | 0 |
| sqlite/index.js | agentSection, tool definition | 0 | 14 | 0 |
| redis/words.js | readCommand, wordsRefusal, noReply, fixedRefusal | 10 | 26 | 2 |
| redis/connection.js, index.js | opening lines, checks, down and back, labels | 1 | 12 | 1 |
| redis/index.js | agentSection, tool definition | 4 | 11 | 0 |
| ssh/index.js | decideSsh, commandRefusal, review words, checkInit, doctor, checkExtra, labels | 1 | 25 | 0 |
| ssh/index.js | agentSection, tool definition | 1 | 13 | 0 |
| ssh/init.js | initWords, checkInitRuns (initList, initCommand, initLater are already in the list) | 2 | 5 | 0 |
| ssh/master.js | identityProblem, openOnce, followErrors | 3 | 4 | 0 |
| ssh/login-texts.js | constants, endText | 1 | 7 | 0 |
| ssh/connection-words.js | connectionMask words | 0 | 4 | 0 |
| mssql/marker.js, mssql/statements.js | only code and SQL words | 0 | 0 | 0 |
| **total** | | **95** | **439** | **22** |

Changes by area: 7 = 67, 8 = 12, 9 = 16.

### A4. command line, web page, inventory, start, log, lists of texts, agent guide, documents

`src/texts/*` holds what most of my files print, so it is counted here. values.js, rules.js and inventory.js also serve src/kinds: another part may list the same rows, so merge them.

| File | Function or group | R | M | F | Area |
|---|---|---|---|---|---|
| src/texts/cli.js | CLI_TEXTS, CLI_LABELS (cli, expose, secrets, store, portforward, reconnect, pickers, severalNeedAll) | 8 | 147 | 0 | 7, 9 |
| src/texts/status.js | STATUS_TEXTS (log output, status, start) | 4 | 120 | 0 | 7, 9 |
| src/texts/status.js | FIXED_TEXTS | 0 | 0 | 15 | 9 |
| src/texts/screen.js | SCREEN_TEXTS, SCREEN_LABELS | 1 | 62 | 0 | 9 |
| src/texts/doctor.js | DOCTOR_TEXTS | 2 | 27 | 0 | 7, 9 |
| src/texts/validate.js | VALIDATE_TEXTS | 0 | 14 | 0 | 9 |
| src/texts/inventory.js | INVENTORY_TEXTS, INVENTORY_FIXED | 1 | 59 | 2 | 7 |
| src/texts/values.js | VALUE_TEXTS | 4 | 202 | 0 | 7 |
| src/texts/rules.js | RULE_TEXTS | 10 | 93 | 0 | 7 |
| src/texts/help.js | HELP_TEXTS | 0 | 5 | 0 | 9 |
| src/web/page/words.js | WORDS, PROJECT_ERRORS, SHARED | 0 | 157 | 0 | 9 |
| src/web/page/commands.js | Commands screen (sentences, options, kind phrases) | 1 | about 80 | syntax and examples | 9 |
| src/cli/agent-md.js | agent guide (outputLine, cutSection, agentMdText) | 4 | 16 | 0 | 8 |
| src/cli/agent-md.js | ADD_COMMANDS, connectCommand | 0 | 0 | 7 | 9 |
| src/cli/cli.js, doctor.js | one-word holes: `it` (cli.js:201), `none` (cli.js:558, doctor.js:81), `opened` (doctor.js:108). The word test does not see them | 0 | 4 | 0 | 9 |
| src/cli/* other | every other text is already in the list | 0 | 0 | 0 | |
| src/inventory/all-projects.js | MCP server for all projects: instructions, argument descriptions, errors | 4 | 8 | 4 (`REFUSED (`, `[from the MCP server`) | 7, 8 |
| src/inventory/paths.js | PROJECT_RULE, socketPath; command makers | 2 | 0 | 6 | 7 |
| src/inventory/checks.js | hole words (`the secret`, `the key`, `the header value`, `local targets`, `commands`) | 0 | 5 | 0 | 7 |
| src/inventory/inventory.js | place labels for `{where}` (`reviewer "{name}"`, `inventory: secrets` …) 9; programmer errors 4 | 0 | 13 | 1 (`ksproxy init`) | 7 |
| src/inventory other | all through sayText | 0 | 0 | 0 | |
| src/secrets/credentials.js | HOLDS, SOURCE_WORDS, `header value`, `credentials.token, credentials.user or credentials.password` | 0 | 9 | about 10 (JSON forms, `about` prefixes read as code) | 7 |
| src/secrets/keychain.js | keyring item label `ksproxy store key` (seen in the keyring app); security command | 0 | 1 | 1 | 9 |
| src/start/start.js | `stopped` (after SKIPPED, and trial detail); `WARN`/`SKIPPED` frames; `tunnel gone`, `no check` | 0 | 1 | 7 | 7 |
| src/start other | all through sayText (history.js `earlier {i}` is an id) | 0 | 0 | 1 | |
| src/start/screen/term.js | programmer error `the screen was opened before`; code value `input closed` | 0 | 1 | 1 | 9 |
| src/log/* | 3 log-format patterns, `exit {code}`, `not a file` (never seen) | 0 | 0 | 5 | 9 |
| src/kinds/icons.js | no texts (icon names only) | 0 | 0 | 0 | |
| src/web/data.js, tally.js, page/icons.js | session words (`running here` … 6), `unknown name`, `port forward`: shown on the page, not in words.js | 0 | 8 | 0 | 9 |
| src/web/server.js, tester-route.js | error texts of the HTTP API (the page does not show them) | 1 | 9 | 2 (`not allowed`, `no such target in this start`) | 7 |
| src/web/server.js, page/dom.js, page/icons.js | programmer errors (`the key must be 64 hex characters`, `not JSON`, `attribute refused: {name}`, `only a place of this page can be a link`, `unknown icon: {name}`) | 0 | 5 | 0 | 9 |
| src/web/page/agent-text.js | commands to copy | 0 | 0 | 3 | 9 |
| docs/AGENTS.md | setup page | 3 | rest | commands, their output | 9 |
| README.md | dictionary only | see Changes | | | 9 |
| site/index.html | dictionary only | see Changes | | | 9 |

## B. Every text that would change

`{x}` is a filled part. `{n|a|b}` is a plural. `\|` in a cell is a real `|` or a choice.

| # | area | file:function | today | after | rule | seen by | agent: what it does after; facts |
|---|---|---|---|---|---|---|---|
| 1 | 7 | kinds/engines/file-roots.js:fileRootsRefusal (l.130) | {flag} is refused because this target has no fileRoots configured | {flag} is refused: this target has no "fileRoots" | <what> is refused: <why>; field in quotes | agent, log, web page | use another path or ask the user; same facts |
| 2 | 7 | kinds/engines/file-roots.js:fileRootsRefusal (l.142) | {flag} path may not pass through /proc, /dev or /sys | {flag} path must not pass through "/proc", "/dev" or "/sys" | must not; paths in quotes | agent, log, web page | use another path or ask the user; same facts |
| 3 | 7 | kinds/engines/file-roots.js:fileRootsRefusal (l.145) | {flag} path does not exist: {path} | {flag} path not found: "{path}" | not found; path in quotes | agent, log, web page | use another path or ask the user; same facts |
| 4 | 7 | kinds/engines/file-roots.js:fileRootsRefusal (l.149) | {flag} path is outside the configured fileRoots | {flag} path is outside the "fileRoots" of this target | field in quotes | agent, log, web page | use another path or ask the user; same facts |
| 5 | 7 | kinds/engines/file-roots.js:fileRootsRefusal (l.157) | {flag} is refused: the fileRoots folder that holds this path cannot be used: {problem} | {flag} is refused: the "fileRoots" folder that holds this path cannot be used: {problem} | field in quotes | agent, log, web page | use another path or ask the user; same facts |
| 6 | 7 | kinds/engines/file-roots.js:fileRootsRefusal (l.162) | {flag} is refused: {name} looks like a file that holds secrets | {flag} is refused: "{name}" looks like a file that holds secrets | name in quotes | agent, log, web page | use another path or ask the user; same facts |
| 7 | 7 | kinds/engines/file-roots.js:fileRootsRefusal (l.168) | {flag} must name a file or a folder inside the configured fileRoots | {flag} must name a file or a folder inside the "fileRoots" of this target | field in quotes | agent, log, web page | use another path or ask the user; same facts |
| 8 | 7 | kinds/engines/http-service.js:firstRefusal (l.92) | {what} is refused for every {word} target, whatever the rules say. | {what} is refused for every {word} target, whatever the rules say | no full stop | agent, log, web page | no rule can open it; same facts |
| 9 | 7 | kinds/engines/http-service.js:firstRefusal (also feeds decideRequest) (l.93) | {what} is not allowed here | {what} is refused | refused; <what> is refused | agent, log, web page | needs a rule that names it (the text after it says so); same facts |
| 10 | 7 | kinds/engines/http.js:readMethod (l.122) | method CONNECT is not allowed: ksproxy never sends it, as it asks for a tunnel | method CONNECT is refused: ksproxy never sends it, as it asks for a tunnel | refused | agent, log, web page | change the request; same facts |
| 11 | 7 | kinds/engines/http.js:readMethod (l.124) | method {m} is not allowed: a method is 1 to 20 letters, and one other than GET, HEAD, POST, PUT, DELETE and PATCH needs a rule that names it | method "{m}" is refused: a method is 1 to 20 letters, and one other than GET, HEAD, POST, PUT, DELETE and PATCH needs a rule that names it | refused; quotes | agent, log, web page | change the request; same facts |
| 12 | 7 | kinds/engines/http.js:readMethod, requestRefusal (short) (l.122,124,444) | method not allowed | method refused | refused | log, web page |  |
| 13 | 7 | kinds/engines/http.js:readPath (l.145) | path may not contain a space or a control character | path must not contain a space or a control character | must not | agent, log, web page | change the request; same facts |
| 14 | 7 | kinds/engines/http.js:readPath (l.146) | path must start with "/": give the path only, the host comes from the target | path must start with "/"; give the path only, the host comes from the target | `;` between reason and fix | agent, log, web page | change the request; same facts |
| 15 | 7 | kinds/engines/http.js:readPath (l.147) | path may not contain "?" or "#": give the query in query | path must not contain "?" or "#"; give the query in "query" | must not; `;`; field in quotes | agent, log, web page | change the request; same facts |
| 16 | 7 | kinds/engines/http.js:readPath (l.148) | path may not contain a backslash | path must not contain a backslash | must not | agent, log, web page | change the request; same facts |
| 17 | 7 | kinds/engines/http.js:readPath (l.149) | path may not contain "@" | path must not contain "@" | must not | agent, log, web page | change the request; same facts |
| 18 | 7 | kinds/engines/http.js:readPath (l.150) | path may not contain ";" | path must not contain ";" | must not | agent, log, web page | change the request; same facts |
| 19 | 7 | kinds/engines/http.js:readPath (l.153) | path may not contain an empty segment: no "//" and no "/" at the end | path must not contain an empty segment: no "//" and no "/" at the end | must not | agent, log, web page | change the request; same facts |
| 20 | 7 | kinds/engines/http.js:readPath (l.154) | path may not contain a "." or ".." segment | path must not contain a "." or ".." segment | must not | agent, log, web page | change the request; same facts |
| 21 | 7 | kinds/engines/http.js:readPath (l.159) | path may not encode "/", "\", ".", ";", "%" or a control character | path must not encode "/", "\", ".", ";", "%" or a control character | must not | agent, log, web page | change the request; same facts |
| 22 | 7 | kinds/engines/http.js:readPath (l.164) | path may not contain the character {c} | path must not contain the character {c} | must not | agent, log, web page | change the request; same facts |
| 23 | 7 | kinds/engines/http.js:readPath (short) (l.164) | character {c} not allowed | character {c} refused | refused | log, web page |  |
| 24 | 7 | kinds/engines/http.js:queryValue (l.172) | the query value of {name} must be a string, a number, true or false | the query value of "{name}" must be a string, a number, true or false | quotes | agent, log, web page | change the request; same facts |
| 25 | 7 | kinds/engines/http.js:readRequest (l.219) | the request has an unknown field {name}: a request has method, path, query and body only | the request has an unknown field "{name}": a request has method, path, query and body only | quotes | agent, log, web page | change the request; same facts |
| 26 | 7 | kinds/engines/http.js:bodyRefusal (l.414) | a JSON body is needed: the rule {rule} ends in +body, so it allows this request only with one | the request needs a JSON body: the rule "{rule}" ends in +body, so it allows this request only with one | needs, not is needed; quotes | agent, log, web page | change the request; same facts |
| 27 | 7 | kinds/engines/http.js:bodyRefusal (l.418) | a body is not allowed: the rule {rule} allows this request only without one, as it does not end in +body | a body is refused: the rule "{rule}" allows this request only without one, as it does not end in +body | refused; quotes | agent, log, web page | change the request; same facts |
| 28 | 7 | kinds/engines/http.js:bodyRefusal, requestRefusal (short) (l.418,452) | body not allowed | body refused | refused | log, web page |  |
| 29 | 7 | kinds/engines/http.js:requestRefusal (l.444) | method {m} is not allowed | method "{m}" is refused | refused; quotes | agent, log, web page | change the request; same facts |
| 30 | 7 | kinds/engines/http.js:requestRefusal (l.448) | the query name {name} is refused, as a server may read it as another method | the query name "{name}" is refused, as a server may read it as another method | quotes | agent, log, web page | change the request; same facts |
| 31 | 7 | kinds/engines/http.js:requestRefusal (l.452) | a GET or HEAD request with a body is not allowed | a GET or HEAD request with a body is refused | refused | agent, log, web page | change the request; same facts |
| 32 | 7 | kinds/engines/http.js:decideRequest (l.369) | {what}: the rule {rule} {ending} | {what}: the rule "{rule}" {ending} | quotes | agent, log, web page | change the request; same facts |
| 33 | 7 | kinds/engines/http.js:REASONS (certificate) (l.781) | the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA) | the server's certificate is not trusted; set "extraCaFiles", or NODE_EXTRA_CA_CERTS for start, to its CA | `;` reason and fix; field in quotes | person, log |  |
| 34 | 7 | kinds/engines/pod-stream.js:REASONS.slow (l.29) | the cluster did not answer in time | the cluster did not answer: timed out after {n} {n\|second\|seconds} | timed out after N seconds | person, log |  |
| 35 | 7 | kinds/engines/pod-stream.js:REASONS.forbidden (l.31) | the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md | the login of the cluster cannot do this; see the role in docs/kinds/kubernetes.md | "may not" is not used | person, log |  |
| 36 | 7 | kinds/engines/pod-stream.js:REASONS.noPort (l.35) | the service has no such port | the port was not found in the service | not found, not "no such" | person, log |  |
| 37 | 7 | kinds/engines/sql.js:quotedEnd (l.155) | a "]" inside a name in square brackets is not allowed: sqlite has no escape for it and ends the name at the first "]" | a "]" inside a name in square brackets is refused: sqlite has no escape for it and ends the name at the first "]" | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 38 | 7 | kinds/engines/sql.js:quotedEnd (l.158) | a '""' inside a name in double quotes is not allowed: oracle has no escape for a double quote in a name | a '""' inside a name in double quotes is refused: oracle has no escape for a double quote in a name | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 39 | 7 | kinds/engines/sql.js:quotedEnd (l.163) | a backslash inside a quoted text is not allowed: {x} | a backslash inside a quoted text is refused: {x} | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 40 | 7 | kinds/engines/sql.js:prefix checks (2 places) (l.185,192) | a prefixed string ({x}{x}...) is not allowed: write a plain quoted string | a prefixed string ({x}{x}...) is refused; write a plain quoted string | refused; `;` before the fix | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 41 | 7 | kinds/engines/sql.js:prefix checks (l.190) | an escape string (E'...') is not allowed: write a plain quoted string | an escape string (E'...') is refused; write a plain quoted string | refused; `;` before the fix | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 42 | 7 | kinds/engines/sql.js:prefix checks (l.195) | a unicode escape string (U&'...') is not allowed: write a plain quoted string | a unicode escape string (U&'...') is refused; write a plain quoted string | refused; `;` before the fix | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 43 | 7 | kinds/engines/sql.js:touchedNumber (l.233) | a number that touches a word is not allowed ({word}): write a space after the number, or, when it is a name, quote it with {quotes} | a number that touches a word is refused: "{word}"; write a space after the number, or, when it is a name, quote it with {quotes} | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 44 | 7 | kinds/engines/sql.js:uuid check (l.242) | a "-" right before a uuid is not allowed: the server may read the sign and the first digits as one number; write a space between them | a "-" right before a uuid is refused: the server may read the sign and the first digits as one number; write a space between them | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 45 | 7 | kinds/engines/sql.js:refuseComment (l.251) | a comment is not allowed; mysql runs the text of a /*! comment as SQL | a comment is refused: mysql runs the text of a /*! comment as SQL | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 46 | 7 | kinds/engines/sql.js:refuseComment (l.253) | a comment is not allowed in {x} | a comment is refused in {x} | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 47 | 7 | kinds/engines/sql.js:scan (l.294) | a backslash is not allowed outside a quoted string: the database client reads it as its own command | a backslash is refused outside a quoted string: the database client reads it as its own command | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 48 | 7 | kinds/engines/sql.js:scan (l.310) | dollar-quoted text is not allowed: write a plain quoted string | dollar-quoted text is refused; write a plain quoted string | refused; `;` before the fix | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 49 | 7 | kinds/engines/sql.js:scan (l.312) | "$" is not allowed outside a quoted string | "$" is refused outside a quoted string | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 50 | 7 | kinds/engines/sql.js:scan (l.319) | "[" is not allowed outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks | "[" is refused outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 51 | 7 | kinds/engines/sql.js:scan (l.324) | character {x} is not allowed outside a quoted text | character {x} is refused outside a quoted text | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 52 | 7 | kinds/engines/sql.js:checkOneLine (l.361) | a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is not allowed: sqlplus runs one only after a line with "/", so nothing would run | a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is refused: sqlplus runs one only after a line with "/", so nothing would run | refused | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 53 | 7 | kinds/engines/sql.js:scan (short) (l.324) | character not allowed | character refused | refused | agent, log, web page; person (inventory rule error) | code word or short text: nothing to do; same facts |
| 54 | 7 | kinds/engines/sql.js:readWords (l.340) | only one statement is allowed: ";" may only end it | only one statement is allowed: ";" can only be at the end | "end" only as a place | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 55 | 7 | kinds/engines/sql.js:checkOneLine (l.358) | an oracle statement may not end with "-": sqlplus reads such a line as one that goes on | an Oracle statement must not end with "-": sqlplus reads such a line as one that goes on | must not | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 56 | 7 | kinds/engines/sql.js:readStatement (l.379) | a line of a mysql statement may not start with "delimiter": the mysql client reads such a line in its own way; write a space before it | a line of a mysql statement must not start with "delimiter": the mysql client reads such a line in its own way; write a space before it | must not | agent, log, web page; person (inventory rule error) | rewrite the statement; same facts |
| 57 | 7 | kinds/engines/sql.js:splitRule (l.565) | "..." is only allowed as the last word | "..." must be the last word of the rule | one thing, one text (the other kinds say this) | agent, log, web page; person (inventory rule error) | code word or short text: nothing to do; same facts |
| 58 | 7 | kinds/engines/tunnel.js:ZSH_WORD (l.148) | a word of a command on a server may not start with "=" or contain "==" or ":=" | a word of a command on a server must not start with "=" or contain "==" or ":=" | must not | person, log |  |
| 59 | 7 | kinds/engines/tunnel.js:NO_PROXY_JUMP (l.149) | a jump of a run cannot use -J or ProxyJump; list each server in jumps instead | a jump of a run cannot use -J or "ProxyJump"; list each server in "jumps" instead | ssh setting and field names in quotes | person, log |  |
| 60 | 7 | kinds/engines/tunnel.js:child close (l.319) | ssh ended with signal {signal} | ssh stopped with signal {signal} | stop, not end | person, log, agent | report; same facts |
| 61 | 7 | rules/allowlist.js:characterRefusal (l.1348) | character {c} is not allowed: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax) | character {c} is refused: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax) | refused | agent, log, web page | rewrite as a plain command; same facts |
| 62 | 7 | rules/allowlist.js:characterRefusal (short) (l.1350) | character {c} not allowed | character {c} refused | refused | log, web page |  |
| 63 | 7 | rules/allowlist.js:plainWordsRefusal, checkRawSshCommand (2 places) (l.1396,1411) | command may not start with "-" | command must not start with "-" | must not | agent, log, web page | rewrite the command; same facts |
| 64 | 7 | rules/allowlist.js:unmatchedDecision (l.1485) | The naming of the words of this decision took longer than {n} ms, so the rule {rule} named nothing | The naming of the words of this decision timed out after {n} milliseconds, so the rule "{rule}" named nothing | timed out after; units | agent, log, web page | tell the user the rule is slow; same facts |
| 65 | 7 | rules/allowlist.js:unmatchedDecision (l.1486) | The rule {rule} took longer than {n} ms on this command, so it was treated as not matching | The rule "{rule}" timed out after {n} milliseconds on this command, so it was treated as not matching | timed out after; units | agent, log, web page | same; same facts |
| 66 | 7 | rules/block.js:blockRefusal (l.61) | blocked for this target: the command is longer than {max} characters, so the rule block[{i}] {rule} counts as matching | refused for this target: the command is longer than {max} characters, so the rule block[{i}] "{rule}" counts as matching | refused; value in quotes | agent, log, web page | do not retry this command; shorten it; same facts |
| 67 | 7 | rules/block.js:blockRefusal (l.64) | blocked for this target: the rule block[{i}] {rule} cannot be tried, so it counts as matching | refused for this target: the rule block[{i}] "{rule}" cannot be tried, so it counts as matching | refused; quotes | agent, log, web page | tell the user; same facts |
| 68 | 7 | rules/block.js:blockRefusal (l.70) | blocked for this target by the rule block[{i}]: {rule} | refused for this target by the rule block[{i}]: {rule} | refused | agent, log, web page | do not try a way around; same facts |
| 69 | 7 | rules/block.js:blockRefusal (l.75) | blocked for this target: the rule block[{i}] {rule} took longer than 100 ms on this command, so it counts as matching | refused for this target: the rule block[{i}] "{rule}" timed out after 100 milliseconds on this command, so it counts as matching | refused; timed out after; units | agent, log, web page | a shorter command may pass; same facts |
| 70 | 7 | rules/review.js:callModel (l.90) | reviewer unreachable | reviewer did not answer | does not answer | agent, log, web page | the command was not approved; same facts |
| 71 | 7 | rules/review.js:judge (l.129) | model only {certainty} | reviewer only {certainty} | reviewer, not model (tally.js must change too) | log, web page |  |
| 72 | 7 | rules/review.js:judge (l.129) | model refused | reviewer refused | reviewer, not model (tally.js must change too) | log, web page |  |
| 73 | 7 | rules/rule-tester.js:HIDDEN_REASON (l.53) | refused: the reason names a setting of this target, so it is not shown here | refused: the reason names a field of this target, so it is not shown here | field ("setting" is inventory-file wording) | web page (HTTP API) |  |
| 74 | 7 | server/broker.js:CALL_FAILED.timedOut (l.39) | the session did not answer in time | the session did not answer: timed out | timed out after N seconds | agent, log | treat the call as maybe run; look at the log; same facts |
| 75 | 7 | server/listen.js:TOKEN_TEXT (l.66) | the token file cannot be read | the token file could not be read | could not = this try | agent program (HTTP 401 body) | report to the user; same facts |
| 76 | 7 | server/listen.js:serve (l.505) | the Host header does not name this listener | the HTTP Host header does not name this listener | "HTTP Host header", for the header | agent program (HTTP 421 body) | fix the address it calls; same facts |
| 77 | 7 | server/tools.js:CONNECTING_WHY (l.960) | this target is being connected again by the owner; try again in a moment | this target is being connected again by the user; try again in a moment | the user, not the owner | agent, log | wait and retry; same facts |
| 78 | 7 | server/tools.js:execTool short (l.825) | folder not allowed | folder refused | refused | log, web page |  |
| 79 | 7 | src/kinds/command/index.js:stateRefusal; kubernetes/cluster.js:manifestRefusal, hardRefusalDetail; local/folder.js:valueProblem (4 texts) | ... which are off limits: no rule of this target writes it / ... which are off limits: no rule of this cluster writes it / {flag}: ksproxy's own files are off limits / ksproxy's own files are off limits | "off limits" becomes "refused": ..., which is refused: no rule ... / {flag}: ksproxy's own files are refused / ksproxy's own files are refused | dictionary: refused; one thing, one text | agent, log, person, web page | do not try another way to these files; same facts |
| 80 | 7 | src/kinds/local/folder.js:valueProblem, pathsProblem, writtenProblem, reviewProblem, wildcardProblem (11 texts) | the argument {value} contains ".." (the same start in 10 more: goes through a link, points outside, is, lies inside or contains, names a file or folder that usually holds secrets, is outside the paths, is not a plain name or path, starts with "~", is neither, and the program {name} is not one the reviewer may approve) | the argument "{value}" ... / the program "{name}" ... | rules of form 3: values in quotes | agent, log, person, web page | change or drop the named argument; same facts |
| 81 | 7 | src/kinds/local/folder.js:wildcardProblem | ...; a wildcard in a local rule only matches those. Flags and anything else must be written into the rule literally | ...; a wildcard in a local rule only matches those; flags and anything else must be written into the rule literally | small first letter, `;` joins | agent, log, person, web page | write a plain path, or ask for a rule; same facts |
| 82 | 7 | src/kinds/local/folder.js:writtenProblem | the argument {value} starts with "~", which a program may read as your home folder: write the path out in full, or use a word rule | the argument "{value}" starts with "~", which a program may read as the home folder of the user; write the path out in full, or use a word rule | the user (agent reads); `;` before the fix | agent, log, person, web page | write the full path; same facts |
| 83 | 7 | src/kinds/local/folder.js:valueProblem | the argument {value} is a link that cannot be resolved | the argument "{value}" is a link that could not be resolved | could not: this try | agent, log, person, web page | use another path; same facts |
| 84 | 7 | src/kinds/local/folder.js:valueProblem (reason and short) | the argument {value} cannot be examined / cannot be examined | the argument "{value}" could not be examined / could not be examined | could not: this try | agent, log, person, web page | use another path; same facts |
| 85 | 7 | src/kinds/local/folder.js:reviewProblem (reason and short) | this target's folder does not exist / folder missing | this target's folder was not found / folder not found | not found | agent, log, person, web page | tell the user; same facts |
| 86 | 7 | src/kinds/local/scope.js:sedProblem, optionProblem, pathProblem (4 texts) | the sed script {script} ... / the option {option} of {program} ... / the argument {value} holds ":", which {program} ... / the argument {value} is not a plain relative path: ... | the same, with {script}, {option}, {program} and {value} in quotes | values in quotes | agent, log, person, web page | drop the named option or argument; same facts |
| 87 | 7 | src/kinds/local/index.js:regexProblem, unlisted (2 texts) | the command must start with {program}, the program this rule names / ... the program {program} is not one of its programs: {list} | the command must start with "{program}", ... / ... the program "{program}" is not one of its programs: {list} | values in quotes | agent, log, person, web page | use an allowed program; same facts |
| 88 | 7 | src/kinds/local/index.js:decideLocal (reason and short); src/server/tools.js:825 has the same short | this target's folder is not acceptable; ask the user to run "{command} local {name}" / folder not allowed | this target's folder is refused; ask the user to run "{command} local {name}" / folder refused | dictionary: refused | agent, log, person, web page | stop and ask the user to run the command; same facts |
| 89 | 7 | src/kinds/kafka/index.js:wordsRefusal | ... a first word that a rule names must start with a lower case letter or a digit and hold only lower case letters, digits and "-" | ... a first word that a rule names must start with a small letter or a digit and hold only small letters, digits and "-" | one thing, one text (rules.js says "small letters") | agent, log, person, web page (also in a rule warning) | use a known first word; same facts |
| 90 | 7 | src/kinds/kafka/index.js:clientRefusal (2 texts) | the client {client} was not found when this target opened, so {word} cannot be used / the client {client} was not found, so {word} cannot be used | the same with "{word}" in quotes | values in quotes | agent, log, person, web page | that client is absent; tell the user; same facts |
| 91 | 7 | src/kinds/kafka/index.js:writeRuleRefusal | "{word}" is a write flag that the rule does not name where it stands: write it at that place of the rule | "{word}" is a write flag that the rule does not name where it stands; write it at that place of the rule | `;` between reason and fix | agent, log, person, web page | a rule must name the flag at its place; same facts |
| 92 | 7 | src/kinds/kafka/index.js:wordsRefusal | "{word}" changes the server or the client configuration, or names a file, a configuration or a property: a rule must write the option and its value | "{word}" changes the server or the client configuration, or names a file, a configuration or a property; a rule must write the option and its value | ";" before the fix (Kafka keeps its own word "configuration": one new exception in test/language-words.js) | agent, log, person, web page | ask for a rule; same facts |
| 93 | 7 | src/kinds/kubernetes/cluster.js:manifestRefusal | {flag} path does not exist: {value} | {flag} path not found: "{value}" | not found; values in quotes | agent, log, person, web page | fix the path; same facts |
| 94 | 7 | src/kinds/kubernetes/cluster.js:manifestRefusal | {flag} must name a single file inside the configured manifestRoots, not a directory | {flag} must name a single file inside the configured manifestRoots, not a folder | folder | agent, log, person, web page | give one file; same facts |
| 95 | 7 | src/kinds/kubernetes/cluster.js:fromFileRefusal | --from-file takes one path: a comma or a double quote is not allowed in it | --from-file takes one path: a comma or a double quote in it is refused | dictionary: refused | agent, log, person, web page | give one path without comma or quote; same facts |
| 96 | 7 | src/kinds/kubernetes/cluster.js:verbRefusal (reason and short) | the "config" command is not available through this proxy: it works on ... / verb "config" unavailable | the "config" command is refused through this proxy: it works on ... / verb "config" refused | dictionary: refused | agent, log, person, web page (also in a rule warning) | do not use config; same facts |
| 97 | 7 | src/kinds/kubernetes/cluster.js:verbRefusal (reason and short) | the "{verb}" command is not allowed here: no rule of this target names it / verb "{verb}" unavailable | the "{verb}" command is refused here: no rule of this target names it / verb "{verb}" refused | dictionary: refused | agent, log, person, web page | use an allowed verb; same facts |
| 98 | 7 | src/kinds/kubernetes/cluster.js:verbRefusal (3 texts) | "create token" is not allowed here: ... / "cluster-info dump" is not allowed here: ... / "apply edit-last-applied" is not allowed here: ... | "create token" is refused here: ... / "cluster-info dump" is refused here: ... / "apply edit-last-applied" is refused here: ... | dictionary: refused | agent, log, person, web page | do not try the command; same facts |
| 99 | 7 | src/kinds/kubernetes/cluster.js:flagCheck, hardRefusalDetail (2 texts) | the flag {flag} is not allowed here: ... / a secret resource is not allowed here: ... | the flag {flag} is refused here: ... / a secret resource is refused here: ... | dictionary: refused | agent, log, person, web page | drop the flag or the resource; same facts |
| 100 | 7 | src/kinds/kubernetes/cluster.js:flagCheck (short, 2 places) | flag {flag} unavailable | flag {flag} refused | dictionary: refused | log, web page |  |
| 101 | 7 | src/kinds/kubernetes/index.js:notForReview | only read verbs are reviewed, and {verb} is not one | only read verbs are reviewed, and "{verb}" is not one | values in quotes | log, person, web page |  |
| 102 | 7 | src/kinds/elasticsearch/index.js:WRITE_PAIRS | changing the settings of the query plugin | changing the query settings | settings (only "query settings" is an exception) | agent, log, person, web page | do not change these settings; same facts |
| 103 | 7 | src/kinds/elasticsearch/index.js:fixedRefusals (4 texts) | a "remove_index" key in the body, which deletes an index, / a "{key}" key in the body, a search pipeline, / a "{key}" key in the body, a query written as base64 text that is not checked, / a "{key}" key in the body | the same with "field" for "key" | field, not key | agent, log, person, web page | take that field out of the body; same facts |
| 104 | 7 | src/kinds/elasticsearch/index.js:fixedRefusals (short, 2 places) | read-only endpoint | read-only path | target, not endpoint | log, web page |  |
| 105 | 7 | src/kinds/cassandra/index.js:ownRefusal | a cql statement must start with a word of letters | a CQL statement must start with a word of letters | names keep their spelling | agent, log, person, web page (also in a rule warning) | start with a CQL word; same facts |
| 106 | 7 | src/kinds/engines/sql.js:ONE_LINE (3 values, 1 text) | a cql statement / a tsql statement / an oracle statement | a CQL statement / a T-SQL statement / an Oracle statement | names keep their spelling | agent, log, person, web page | write it on one line; same facts |
| 107 | 7 | mcp/activity.js:outcomeText | no answer within {n} s | timed out after {n} {n\|second\|seconds} | "timed out after N seconds"; "s" only in columns | person (start -v) |  |
| 108 | 7 | mcp/activity.js:outcomeText (2 places) | no response | no answer | answer, not response | person (start -v) |  |
| 109 | 7 | mcp/answer.js:answerOf | the MCP server did not answer within {seconds} seconds | the MCP server did not answer: timed out after {seconds} {seconds\|second\|seconds} | "timed out after N seconds"; real plural | agent | stop waiting, narrow or retry; same facts |
| 110 | 7 | mcp/answer.js:answerOf | the login does not allow this: the server asks for {scopes}; add them to "scopes" and start again | the login does not allow this: the server asks for {scopes}; ask the user to add them to "scopes" and run ksproxy start again | the user (agent reads); "run <command>" | agent | tell the user, do not retry; ask the owner (question 3) |
| 111 | 7 | mcp/answer.js:answerOf | the MCP server answered HTTP {status}, retry after {n} seconds | the MCP server answered HTTP {status}, retry after {n} {n\|second\|seconds} | real plural (words change only for 1) | agent | wait before a retry; same facts |
| 112 | 7 | mcp/browser-login.js:NO_ANSWER | no answer from the browser within 5 minutes | timed out after 5 minutes: no answer from the browser | "timed out after" | person, log |  |
| 113 | 7 | mcp/browser-login.js:listenForAnswer | the port {port} for the answer of the browser cannot be used | could not use the port {port} for the answer of the browser | could not = this try | person, log |  |
| 114 | 7 | mcp/discover.js:NOT_READ | the authorization server metadata cannot be read | could not read the metadata of the authorization server | could not = this try | person, log |  |
| 115 | 7 | mcp/login.js:LOGIN_ENDED | the login ended: log in again | the login expired or was revoked; log in again | expired/revoked, not ended; ";" before the fix | person, log, web page |  |
| 116 | 7 | mcp/login.js:NOT_LOGGED_IN | not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs | not logged in; run ksproxy start in a terminal once, or ksproxy reconnect for this target while the session runs | ";" before the fix; session | person, log |  |
| 117 | 7 | mcp/login.js:LOCK_NOT_TAKEN | the lock of the login cannot be taken | could not take the lock of the login | could not = this try | person, log |  |
| 118 | 7 | mcp/index.js:FAILED | the MCP server failed; its last lines are in the start terminal | the MCP server failed; its last lines are in the terminal of the session | session; one thing, one text (reconnectWaiting) | person, log, web page |  |
| 119 | 7 | mcp/index.js:UNREACHED | the MCP server could not be reached; the reason is in the start terminal | the MCP server could not be reached; the reason is in the terminal of the session | same | person, log, web page |  |
| 120 | 7 | mcp/index.js:refusedText | the target {name} is not available: its login must be renewed by the owner | the target "{name}" is not available: the user must renew its login | the user; quotes | agent | stop calling the target and tell the user; same facts |
| 121 | 7 | mcp/index.js:perform | the MCP server did not list the tool {tool} when the target opened | the MCP server did not list the tool "{tool}" when the target opened | quotes | agent, log | use another tool; same facts |
| 122 | 7 | mcp/index.js:perform | the MCP server lists the tool {tool} more than once | the MCP server lists the tool "{tool}" more than once | quotes | agent, log | do not retry; same facts |
| 123 | 7 | mcp/index.js:perform | the tool {tool} declares no argument {argument} | the tool "{tool}" declares no argument {argument} | quotes (argument is already JSON quoted) | agent, log | drop the argument; same facts |
| 124 | 7 | mcp/index.js:perform | no rule allows {tool} without the pinned arguments it does not declare ({left}), which ksproxy does not send | no rule allows "{tool}" without the pinned arguments it does not declare ({left}), which ksproxy does not send | quotes | agent, log | do not retry; same facts |
| 125 | 7 | mcp/rules.js:countedText SLOW | blocked for this target: the rule block[{i}] {rule} took longer than 100 ms on the argument {name}, so it counts as matching | refused for this target: the rule block[{i}] {rule} timed out after 100 milliseconds on the argument "{name}", so it counts as matching | refused, not blocked; timed out after; quotes ; same words as src/rules/block.js | agent, person, log, web page | do not retry; same facts |
| 126 | 7 | mcp/rules.js:countedText LONG | blocked for this target: the argument {name} is longer than {max} characters, so the rule block[{i}] {rule} counts as matching | refused for this target: the argument "{name}" is longer than {max} characters, so the rule block[{i}] {rule} counts as matching | refused, not blocked; timed out after; quotes ; same words as src/rules/block.js | agent, person, log, web page | do not retry; same facts |
| 127 | 7 | mcp/rules.js:countedText UNTRIED | blocked for this target: the rule block[{i}] {rule} cannot be tried, so it counts as matching | refused for this target: the rule block[{i}] {rule} cannot be tried, so it counts as matching | refused, not blocked; timed out after; quotes ; same words as src/rules/block.js | agent, person, log, web page | do not retry; same facts |
| 128 | 7 | mcp/rules.js:blockReason | blocked for this target by the rule block[{i}]: {rule} | refused for this target by the rule block[{i}]: {rule} | refused; keep "block[N]" (tally reads it) | agent, person, log, web page | do not retry; same facts |
| 129 | 7 | mcp/rules.js:decideCall | the argument {name} is fixed to {value} for this target; leave it out | the argument "{name}" is fixed to {value} for this target; leave it out | quotes | agent, person, log | drop the argument and retry; same facts |
| 130 | 7 | mcp/rules.js:decideCall (2 entries: with and without " with these arguments") | no rule allows {tool}[ with these arguments]. Allowed: {rules} | no rule allows "{tool}"[ with these arguments]; allowed: {rules} | ";" join; quotes; no optional part | agent, person, log | use an allowed tool or ask the user; same facts |
| 131 | 7 | mongodb/document.js:copyValue | the key __proto__ is not accepted | the field __proto__ is refused | field; refused | agent, person, log | remove the field; same facts |
| 132 | 7 | mongodb/document.js:copyValue | a key holds a NUL character | a field name holds a NUL character | field, not key | agent, person, log | fix the name; same facts |
| 133 | 7 | mongodb/document.js:commandName | the command document is empty: its first key names the command | the command document is empty: its first field names the command | field, not key | agent, person, log | send a command; same facts |
| 134 | 7 | mongodb/document.js:commandName | the command name {name} is not accepted | the command name {name} is refused | refused | agent, person, log | use another name; same facts |
| 135 | 7 | mongodb/document.js:commandRefusal (2 entries: with and without the writes part) | the command {name} is not allowed here: [it needs "writes": true on the target, and ]no rule of this target names it | the command {name} is refused here: [it needs "writes": true on the target, and ]no rule of this target names it | refused; no optional part | agent, person, log | do not retry, ask the user; same facts |
| 136 | 7 | mongodb/document.js:checkPipeline | each stage of the pipeline must be an object with exactly one key, the stage name | each stage of the pipeline must be an object with exactly one field, the stage name | field, not key | agent, person, log | fix the pipeline; same facts |
| 137 | 7 | mongodb/document.js:checkProtocolKeys | the key {key} is not allowed at the top of a command: the client sets the database, the session and the transaction | the field {key} is refused at the top of a command: the client sets the database, the session and the transaction | field; refused | agent, person, log | remove the field; same facts |
| 138 | 7 | mongodb/document.js:judgeOne | explain may not hold another explain | explain must not hold another explain | must not | agent, person, log | fix the command; same facts |
| 139 | 7 | mongodb/document.js:closedRefusal | the key {key} is not allowed here: it runs JavaScript on the server or writes to a collection, and no rule of this target names it | the field {key} is refused here: it runs JavaScript on the server or writes to a collection, and no rule of this target names it | field; refused | agent, person, log | do not use the field; same facts |
| 140 | 7 | mongodb/document.js:closedRefusal | the stage {stage} is not allowed here: no rule of this target names it | the stage {stage} is refused here: no rule of this target names it | refused | agent, person, log | do not use the stage; same facts |
| 141 | 7 | mongodb/document.js:closedRefusal | the key {key} writes to a collection, and this target does not allow writes | the field {key} writes to a collection, and this target does not allow writes | field, not key | agent, person, log | do not write; same facts |
| 142 | 7 | mongodb/document.js:closedRefusal (2 entries: with and without " of create") | the key {view}[ of create] makes a view that reads another collection than the one the rules see, and this target does not set "joins": true | the field {view}[ of create] makes a view that reads another collection than the one the rules see, and this target does not set "joins": true | field, not key; no optional part | agent, person, log | do not make the view; same facts |
| 143 | 7 | mongodb/document.js:copyValue (short) | bad key | bad field | field, not key | person, log, web page |  |
| 144 | 7 | mongodb/document.js:commandRefusal (short) | command never allowed | command refused | refused | person, log, web page |  |
| 145 | 7 | mongodb/document.js:commandRefusal (short) | command not allowed | command refused | refused; one thing, one text | person, log, web page |  |
| 146 | 7 | mongodb/document.js:checkProtocolKeys (short) | protocol key | protocol field | field, not key | person, log, web page |  |
| 147 | 7 | mongodb/document.js:closedRefusal (short) | forbidden key | refused field | refused; field | person, log, web page |  |
| 148 | 7 | mongodb/document.js:closedRefusal (short) | forbidden stage | refused stage | refused | person, log, web page |  |
| 149 | 7 | mysql/index.js:SETTING | changing a global setting, a password, the transaction or the read-only setting is not allowed: no rule of this target names it | changing a global setting, a password, the transaction or the read-only setting is refused: no rule of this target names it | refused | agent, person, log | do not retry; same facts |
| 150 | 7 | mysql/index.js:statementFindings | the function {name} waits, repeats work or takes a lock on the server, and the time limit may not stop it there | the function {name} waits, repeats work or takes a lock on the server, and the time limit does not always stop it there | no "may not" | agent, person, log | do not call it; same facts |
| 151 | 7 | postgres/index.js:postgresFindings | changing the role, the transaction or the read-only setting is not allowed: no rule of this target names it | changing the role, the transaction or the read-only setting is refused: no rule of this target names it | refused | agent, person, log | do not retry; same facts |
| 152 | 7 | oracle/index.js:characterRefusal | a character outside ASCII is not allowed: ksproxy could not ask the database which characters it reads as a quote | a character outside ASCII is refused: ksproxy could not ask the database which characters it reads as a quote | refused | agent, person, log | use ASCII only; same facts |
| 153 | 7 | oracle/index.js:characterRefusal | the character {name} is not allowed: the database has the character set {set} and reads it as a quote | the character {name} is refused: the database has the character set {set} and reads it as a quote | refused | agent, person, log | remove the character; same facts |
| 154 | 7 | oracle/index.js:characterRefusal (short, 2 places) | character not allowed | character refused | refused | person, log, web page |  |
| 155 | 7 | sqlite/index.js:OWN_FILES | ksproxy's own files are off limits | ksproxy's own files are refused | refused; same text as local/folder.js:234 | agent, person, log | do not try this file; same facts |
| 156 | 7 | sqlite/index.js:fileProblem | file cannot be resolved: {file} | could not resolve the file "{file}" | could not = this try; quotes | agent, person, log | tell the user; same facts |
| 157 | 7 | redis/words.js:characterRefusal | character {c} is not allowed: {why} | character {c} is refused: {why} | refused | agent, person, log | remove the character; same facts |
| 158 | 7 | redis/words.js:characterRefusal (short) | character {c} not allowed | character {c} refused | refused | person, log, web page |  |
| 159 | 7 | redis/words.js:GROUPS.blocking.why | it blocks or never returns | it waits for data or never returns | "blocks" means refused only | agent, person, log | do not run it; same facts |
| 160 | 7 | redis/words.js:NO_REPLY | the server sends no reply to it | the server sends no answer to it | answer | agent, person | do not run it; same facts |
| 161 | 7 | redis/words.js:NO_REPLY_SHORT | no single reply | no single answer | answer | person, log, web page |  |
| 162 | 7 | redis/words.js:noReply | the server answers it with a raw copy of its data, not with a reply | the server sends back a raw copy of its data, not an answer | answer, not reply | agent, person | do not run it; same facts |
| 163 | 7 | redis/words.js:fixedRefusal | {what} is never allowed on a redis target, whatever the rules say: ksproxy reads one reply to each command, and {why} | {what} is refused on every redis target, whatever the rules say: ksproxy reads one answer to each command, and {why} | refused; answer | agent, person, log | never retry; same facts |
| 164 | 7 | redis/words.js:fixedRefusal closed() | {what} is not allowed here: {why}, and no rule of this target names it | {what} is refused here: {why}, and no rule of this target names it | refused | agent, person, log | do not retry, ask the user; same facts |
| 165 | 7 | redis/words.js:fixedRefusal (subcommand) | of {name} only {list} {is\|are} open to every rule | of {name} only {list} {n\|needs\|need} no rule that names the subcommand | "open" is for a target or port | agent, person, log | use a listed subcommand; same facts |
| 166 | 7 | redis/words.js:fixedRefusal (short) | subcommand not allowed | subcommand refused | refused | person, log, web page |  |
| 167 | 7 | ssh/index.js:commandRefusal (runtime twin of valJumpWord) | a word may not start with "=" or contain "==" or ":=" on a target with {jumps\|init} | a word must not start with "=" or contain "==" or ":=" on a target with {jumps\|init} | must not; "not there yet" item | agent, person, log | rewrite the word; same facts |
| 168 | 7 | ssh/init.js:checkInitRuns | init did not finish in {s} seconds | init timed out after {s} seconds | "timed out after" | person, log |  |
| 169 | 7 | ssh/init.js:checkInitRuns | init was ended by signal {signal} | init was stopped by signal {signal} | stopped, not ended | person, log |  |
| 170 | 7 | ssh/master.js:identityProblem | identity file not found: {file} | identity file not found: "{file}" | quotes | person, log |  |
| 171 | 7 | ssh/master.js:identityProblem | identity file is not a regular file: {file} | identity file is not a regular file: "{file}" | quotes | person, log |  |
| 172 | 7 | ssh/master.js:openOnce | the ssh helper cannot run in {dir} | the ssh helper cannot run in "{dir}" | quotes | person, log |  |
| 173 | 7 | ssh/login-texts.js:HELPER_NO_ANSWER | the ssh helper gave no answer | the ssh helper did not answer | "did not answer" for one try | person, log |  |
| 174 | 7 | texts/cli severalNeedAll | several projects need --all when not running in a terminal | several projects need --all without a terminal | one thing, one text (noTargetsChosen says "without a terminal"); "running" means a session. Tests assert the old text: start-many.test.js 603, 907; start-web.test.js 438 | person, script |  |
| 175 | 7 | cli tokenFileUnreadable | cannot read "{file}": no request is let in while it cannot be read; run expose with --new-token to replace it | could not read "{file}": every request is refused while it cannot be read; run expose with --new-token to replace it | could not (this try); refused | person, script |  |
| 176 | 7 | cli tokenFileReplace | cannot read "{file}"; run expose with --new-token to replace it | could not read "{file}"; run expose with --new-token to replace it | could not | person |  |
| 177 | 7 | cli tlsFileUnreadable | {flag}: cannot read "{file}"{why} | {flag}: could not read "{file}"{why} | could not | person |  |
| 178 | 7 | cli exposeCannotListen | {listen}cannot listen: {message} | {listen}could not listen: {message} | could not | person, script |  |
| 179 | 7 | cli storeNotMade | the store cannot be made: "vault/key.json" cannot be written | could not make the store: "vault/key.json" could not be written | could not | person |  |
| 180 | 7 | cli storeNotWritten | the store cannot be written | could not write the store | could not; same form as storeNotRead | person |  |
| 181 | 7 | cli secretDamaged | a damaged entry: "vault/{file}" | a damaged file of the store: "vault/{file}" | "entry" is an item of a list in the inventory | person |  |
| 182 | 7 | status pageNoCode | the code folder cannot be read | the code folder could not be read | could not | person, log |  |
| 183 | 7 | status pageNoAddress | no address within {n} {n\|second\|seconds} | timed out after {n} {n\|second\|seconds} with no address | timed out after | person, log |  |
| 184 | 7 | doctor programUnexpected | {name} gave an answer that was not as expected | {name} printed output that was not as expected | a program prints output | person |  |
| 185 | 7 | inventory invSettingInTargets | inventory: "{key}" is in "targets", but it is a setting of the whole file; move it to the top level | …, but it is a field of the whole file; move it to the top level | field | person |  |
| 186 | 7 | values valPortRange | {where}: must be an integer between 1024 and 65535 | {where}: must be an integer from 1024 to 65535 | one thing, one text (valIntegerRange) | person |  |
| 187 | 7 | values valAuthScheme | …and then, when the service wants it, one space and name=… | …and then, when the server wants it, one space and name=… | not "service" | person |  |
| 188 | 7 | values valBadTo | the service address must be host:port or [IPv6]:port | the server address must be host:port or [IPv6]:port | not "service" (see Doubts) | person |  |
| 189 | 7 | values valJumpsIpv | an IPv6 service address cannot be used with jumps | an IPv6 server address cannot be used with jumps | same | person |  |
| 190 | 7 | rules kubeLockSecrets | …if a command of this rule should read secrets, write… | …if a command of this rule is meant to read secrets, write… | "should"; same word as kubeLockVerb "is meant as" | person |  |
| 191 | 7 | rules kubeLockToken | …if a command of this rule should make a token, write… | …if a command of this rule is meant to make a token, write… | same | person |  |
| 192 | 7 | rules kubeBlockControl | …is refused before the block list, so it matches nothing | …is refused before the block rules, so it matches nothing | block rule | person |  |
| 193 | 7 | rules redisUnread | ksproxy cannot read the answer to {what} | ksproxy could not read the answer to {what} | could not | person |  |
| 194 | 7 | rules httpRuleForm, httpFormKeyQuery, httpScriptKeys, httpKeyNeedsBody (4) | "a key of the body", "the key is in the body" | "a field of the body", "the field is in the body" | field for a name in JSON; `+key:` stays | person |  |
| 195 | 7 | rules httpNoBodyKey | {word} target refuses no key of the body, so a rule takes no +key: | {word} target refuses no field of the body, so a rule takes no +key: | same | person |  |
| 196 | 7 | rules mongoKeyName | an ending +key:NAME needs a key name, {example} | an ending +key:NAME needs a field name, {example} | same | person |  |
| 197 | 7 | inventory/paths PROJECT_RULE | --project: a project name is 1 to 24 characters: lower-case letters, digits, "-" and "_", starting with a letter or a digit | --project: a project name must be 1 to 24 characters: lower-case letters, digits, "-" and "_", starting with a letter or a digit | must | person, script |  |
| 198 | 7 | inventory/paths socketPath (2 entries: with and without the last part) | socket path too long ({bytes} bytes, limit {limit}): {p}; set KSPROXY_STATE_DIR to a shorter directory[ or use a shorter project name] | the socket path is too long ({bytes} bytes, limit {limit}): "{path}"; set KSPROXY_STATE_DIR to a shorter folder[ or use a shorter project name] | folder; value in quotes | person |  |
| 199 | 7 | all-projects INVALID_TARGET | invalid target: …for example "shop/web1". Call list_targets for the names. | invalid target: …for example "shop/web1"; call list_targets for the names | `;` before the fix, no full stop | agent | Call list_targets. Same facts |
| 200 | 7 | all-projects NONE_RUNNING | No project is running. Ask the user to run `ksproxy start --all-projects` in their terminal, or `ksproxy start --project NAME` for one project. | no project is running; ask the user to run "ksproxy start --all-projects" in their terminal, or "ksproxy start --project NAME" for one project | small letter, `;`, quotes, no backtick in a message | agent | Ask the user. Same facts |
| 201 | 7 | all-projects notRunningText | {who} is not running. Ask the user to run `{command}` in their terminal. | {who} is not running; ask the user to run "{command}" in their terminal | same | agent | Same facts. src/server/tools.js:33 "No active session…" should take the same form |
| 202 | 8 | kinds/engines/http-service.js:agentSection (l.260) | - You cannot set headers, and redirects are not followed. {queryNote} The reply is the status, the content type and the body as text. | - You cannot set headers, and redirects are not followed. {queryNote} The answer is the status, the content type and the body as text. | answer | agent | read the answer the same way; same facts |
| 203 | 8 | kinds/engines/http.js:REACH_FAILED (l.65) | the service could not be reached | the server could not be reached | server, not service | agent | stop retrying, report; same facts |
| 204 | 8 | kinds/engines/http.js:CUT_OFF (l.66) | the reply was cut off | the answer was cut off | answer | agent | treat the body as partial; same facts |
| 205 | 8 | kinds/engines/http.js:REDIRECT (l.67) | the service answered with a redirect, which is not followed | the server answered with a redirect, which is not followed | server | agent | do not expect the redirect target; same facts |
| 206 | 8 | kinds/engines/resp.js:OVER_LIMIT, exchange (l.33) | the reply is larger than the output limit (also, at l.405, with " and was cut off" after it) | the answer is larger than the output limit (at l.405 with " and was cut off" after it) | answer, not reply | agent | report or narrow the command; same facts |
| 207 | 8 | kinds/engines/resp.js:element (l.140) | the reply has an unknown type byte 0x{hex} | the answer has an unknown type byte 0x{hex} | answer, not reply | agent | report or narrow the command; same facts |
| 208 | 8 | kinds/engines/resp.js:aggregate (l.187) | the reply is nested deeper than {n} levels | the answer is nested deeper than {n} levels | answer, not reply | agent | report or narrow the command; same facts |
| 209 | 8 | kinds/engines/resp.js:exchange (l.406) | the reply could not be read: {why} | the answer could not be read: {why} | answer, not reply | agent | report or narrow the command; same facts |
| 210 | 8 | kinds/engines/tunnel.js:RUN_FAILED (l.199) | the route to the server failed, or the program there ended with code 255 | the route to the server failed, or the program there stopped with exit code 255 | stop, not end | agent | check the target; do not assume the command did not run; same facts |
| 211 | 8 | server/mcp.js:instructionsFor (l.21) | If there is no active session, ask the user to run "{command}". | If no session is running, ask the user to run "{command}". | session is running (long text, keeps capital and stop) | agent | ask the user to start; same facts |
| 212 | 8 | server/tools.js:noSessionText (l.33) | No active session. Ask the user to run `{command}` in their terminal. | no session is running; ask the user to run "{command}" in a terminal | session is running; small letter; `;`; quotes, no backticks; no full stop | agent | ask the user to run that command; same facts |
| 213 | 8 | server/tools.js:LEFT_OUT / fitBrokered (l.61) | cut at {size}: the rest was left out | cut at {size}: the rest is not shown | cut; "left out" is for a target | agent | narrow the call or work with the first part; same facts |
| 214 | 8 | server/tools.js:END_LEFT_OUT / fitBrokered (l.62) | cut: the stream did not end on its own, so its end was left out | cut: the stream did not stop on its own, so its end is cut too | stop, not end; cut; "end of the stream" is a place | agent | make the call finish on its own; same facts |
| 215 | 8 | server/tools.js:formatResult (l.528) | timed out after {n}s | timed out after {n} {n\|second\|seconds} | rule 7, units | agent | use a longer timeout_seconds or a smaller call; same facts |
| 216 | 8 | server/tools.js:showingOf (l.484) | {a} B of {b} B | {a} bytes of {b} bytes | short units only in columns | agent | know how much is shown; same facts |
| 217 | 8 | server/tools.js:execTool unknown (l.802) | unknown {label} "{name}". Open targets: {list} | unknown {label}: "{name}"; open targets: {list} | error form; `;`; same shape as doctor unknownName | agent, log | call list_targets or use an open name; same facts |
| 218 | 8 | src/kinds/command/index.js:TOOL_TEXT; kafka and local tool definition; elasticsearch and http have no such part (3 texts) | shell syntax is not accepted. | shell syntax is refused. | dictionary: refused | agent | send plain words; same facts |
| 219 | 8 | src/kinds/local/index.js:agentSection | ... and the tails of a short flag such as `-ofile`) may not start with `~` and must still pass ... | ... must not start with `~` and must still pass ... | must not | agent | no leading ~; same facts |
| 220 | 8 | src/kinds/local/index.js:pathsNotes | these options are refused, also inside a group of short flags or shortened: | these options are refused, also inside a group of short flags or abbreviated: | shortened means cut | agent | no short forms of these options; same facts |
| 221 | 8 | src/kinds/http/index.js:agentSection | The reply is the status, the content type and the body as text. | The answer is the status, the content type and the body as text. | answer, not reply | agent | read the answer as before; same facts |
| 222 | 8 | src/kinds/http/index.js:schema of body | A JSON body, only for a request that a rule ending in +body allows | A JSON body, only for a request that a rule that ends in +body allows | "ending" is kept for the part of a rule | agent | send a body only then; same facts |
| 223 | 8 | src/kinds/http/index.js:OVERRIDE_NAMES_NOTE | no body key is refused, so a rule takes no `+key:`. | no field of the body is refused, so a rule takes no `+key:`. | field, not key | agent | no +key: here; same facts |
| 224 | 8 | src/kinds/elasticsearch/index.js:refusedNote | a body with a key whose name holds `script` in any letter case, or a key `runtime_mappings`, ... | a body with a field whose name holds `script` in any letter case, or a field `runtime_mappings`, ... | field, not key | agent | leave these fields out; same facts |
| 225 | 8 | src/kinds/elasticsearch/index.js:endingsNote | `+key:NAME` names a key of the body that holds ... and that body is not checked for those keys. | `+key:NAME` names a field of the body that holds ... and that body is not checked for those fields. | field, not key | agent | +key:NAME stays as written; same facts |
| 226 | 8 | src/kinds/kubernetes/index.js:agentSection | no rule opens `config`, `--kubeconfig`, ... | no rule opens the "config" command, `--kubeconfig`, ... | exception for the "config" command | agent | never use these; same facts |
| 227 | 8 | src/kinds/kubernetes/index.js:agentSection | each take one regular file (not a directory) inside: {folders} | each take one regular file (not a folder) inside: {folders} | folder | agent | give one file; same facts |
| 228 | 8 | mcp/index.js:agentLines | - Answers are text: an image or a binary part is named, not shown. A call stops after {n} seconds. | - Answers are text: an image or a binary part is named, not shown. A call stops after {n} {n\|second\|seconds}. | real plural (words change only for 1) | agent | keep calls short; same facts |
| 229 | 8 | mongodb/index.js:agentLines | ... names them with an ending, such as `find orders +key:$where`: the keys {keys} and the stages {stages} anywhere in the document. {writeNote} | the same with "the fields {keys}" | field, not key | agent | needs an ending in the rule; same facts |
| 230 | 8 | mongodb/index.js:agentLines | ... a top-level key that starts with `$`, and {keys}, are refused. | ... a top-level field that starts with `$`, and {keys}, are refused. | field, not key | agent | do not send them; same facts |
| 231 | 8 | mongodb/index.js:agentLines | ... An open cursor is closed, or, when the close fails or another server of the set answers it, left to end on the server by itself; a line on stderr says ... | ... An open cursor is closed, or, when the close fails or another server of the set answers it, left for the server to close by itself; a line on stderr says ... | "end" is for a place; close | agent | nothing to do; same facts |
| 232 | 8 | mongodb/script.js:FIXED_SCRIPT | more results exist: only the first batch is shown; the cursor ends on the server by itself | more results exist: only the first batch is shown; the server closes the cursor by itself | "end" is for a place; close | agent | narrow the filter or use skip; same facts |
| 233 | 8 | redis/index.js:agentSection (2 entries for the start) | ... commands that block or never return (MONITOR, SUBSCRIBE, blocking pops, XREAD with BLOCK, WAIT), ... | ... commands that wait for data or never return (MONITOR, SUBSCRIBE, the pop commands that wait, XREAD with BLOCK, WAIT), ... | "block" means refused only | agent | same list; same facts |
| 234 | 8 | redis/index.js:agentSection | - Never allowed, whatever the rules say: SYNC, ... because ksproxy reads one reply to each command and the server sends none that it can read to these. | - Refused whatever the rules say: SYNC, ... because ksproxy reads one answer to each command and the server sends none that it can read to these. | refused; answer | agent | never run them; same facts |
| 235 | 8 | redis/index.js:agentSection | - The reply is shown as the usual client shows it: ... | - The answer is shown as the usual client shows it: ... | answer | agent | read the output; same facts |
| 236 | 8 | cli/agent-md cutSection (line 86) | …the line says `cut at {n} KiB: the rest was left out`. | …the line says `cut at {n} KiB: the rest is not shown`. | cut; "left out" is for a target | agent | Narrow the call. Same facts, if tools.js changes too |
| 237 | 8 | cli/agent-md cutSection (line 87) | a call that did not end on its own (…, a reply that broke off, …) also loses… The line then says `its end was left out`. Make such a call end on its own, … | a call that did not stop on its own (…, an answer that broke off, …) also loses… The line then says `its end is cut too`. Make such a call stop on its own, … | answer; stop/"end"; cut | agent | set a limit or a shorter wait; same facts |
| 238 | 8 | cli/agent-md Off limits (line 119) | never a flag that picks another cluster | never a flag that chooses another cluster | choose | agent | Never use that flag. Same facts |
| 239 | 8 | cli/agent-md Off limits (line 121) | If a command you need is not allowed, say so and ask the user; | If no rule allows a command you need, say so and ask the user; | refused | agent | tell the user, no way around the list; same facts |
| 240 | 8 | inventory/all-projects INSTRUCTIONS | …local folders and service targets (databases, queues and HTTP APIs) of every project… | …local folders, and database, queue and HTTP API targets of every project… | not "service" | agent | Same facts. Change with src/server/mcp.js:19 and tools.js:81 |
| 241 | 8 | agent guide section of each kind: command, engines/http-block, engines/sql-service, kafka, kubernetes, local, mcp, mongodb, redis, ssh (10) | - Blocked {commands\|requests\|statements\|tools}: {list} (refused whatever is allowed, and never sent to a reviewer) | - Block rules: {list} (a {command\|request\|statement\|call} that matches one is refused whatever is allowed, and is never sent to a reviewer) | block rule; "blocked" is not used | agent | do not send what matches; same facts |
| 242 | 8 | kinds/postgres/index.js:agentSection | - COPY with a file, a directory or a program, DO, … | - COPY with a file, a folder or a program, DO, … | folder | agent | same things refused; same facts |
| 243 | 8 | kinds/mysql/index.js:agentSection | … another statement may go on at the server until it ends. | … another statement may go on at the server until the server finishes it. | stop/close, not "end" | agent | the statement may still run; same facts |
| 244 | 8 | kinds/kafka/index.js:agentSection and tool description (2) | The first word picks the client program: … / The first word picks the client (…) | The first word chooses the client program: … / The first word chooses the client (…) | choose | agent | same use of the tool; same facts |
| 245 | 9 | kinds/engines/connection-string.js:STRING_TEXTS.laterForm (l.30) | {name} holds a connection string in a form that ksproxy does not read; use a URL, or "host" with credentials.user and credentials.password | {name} holds a connection string in a form that ksproxy does not read; use a URL, or "host" with "credentials.user" and "credentials.password" | field names in quotes | person, log |  |
| 246 | 9 | kinds/engines/connection-string.js:STRING_TEXTS.noUser (l.35) | {name} names no user; the target needs credentials.user and credentials.password | {name} names no user; the target needs "credentials.user" and "credentials.password" | field names in quotes | person, log |  |
| 247 | 9 | kinds/engines/connection-string.js:STRING_TEXTS.noPassword (l.36) | {name} holds no password; add credentials.password to the target | {name} holds no password; add "credentials.password" to the target | field names in quotes | person, log |  |
| 248 | 9 | kinds/engines/connection-string.js:STRING_TEXTS.userWithoutPassword (l.38) | {name} names a user without a password; add credentials.password to the target | {name} names a user without a password; add "credentials.password" to the target | field names in quotes | person, log |  |
| 249 | 9 | kinds/engines/connection-string.js:otherScheme (l.47) | {name} does not hold a connection string that starts with {schemes} (each as scheme://) | {name} does not hold a connection string that starts with {schemes} (each as "scheme://") | typed values in quotes | person, log |  |
| 250 | 9 | kinds/engines/connection-string.js:optionRefused (l.49) | {name} sets the option {option}, which ksproxy does not take from a string | {name} sets the option "{option}", which ksproxy does not take from a string | name in a sentence in quotes | person, log |  |
| 251 | 9 | kinds/engines/http.js:headerNameWarnings (l.501) | {field}: this header name is read by ksproxy, the server or a proxy for another purpose than a login; it may not do what you expect | {field}: this header name is read by ksproxy, the server or a proxy for another purpose than a login; it might not work as you expect | "may not" is read as a ban; move to the list (LANGUAGE: not there yet) | person |  |
| 252 | 9 | kinds/engines/http.js:authProblem, secretHeadersProblem (2 places) (l.508,531) | {name} holds a character that is not allowed | {name} holds a character that cannot be used in a header | "not allowed"; cannot = never | person, log |  |
| 253 | 9 | kinds/engines/http.js:authProblem (l.519) | {name} already starts with "{scheme}"; the variable holds the key alone | {name} already starts with "{scheme}"; the variable must hold the key alone | must (a value breaks a rule) | person, log |  |
| 254 | 9 | kinds/engines/mcp-client.js:httpText (l.179) | , retry after {n} seconds | , retry after {n} {n\|second\|seconds} | real plurals | person, log, agent | code word or short text: nothing to do; same facts |
| 255 | 9 | kinds/engines/mcp-client.js:failure (l.191) | the answer of the MCP server to {what} ended early | the answer of the MCP server to {what} was cut off | cut; not "end" | person, log |  |
| 256 | 9 | kinds/engines/mcp-client.js:headerRefusal (l.666) | ksproxy cannot send this call: the MCP server wants {what} in a header, and its value is not printable ASCII of at most 1000 characters without a space at either end | ksproxy cannot send this call: the MCP server wants {what} in a header, and its value is not printable ASCII of at most 1000 characters without a space at the start or at the end | "end" only as "at the end" | agent, log | change the argument value; same facts |
| 257 | 9 | kinds/engines/mcp-client.js:headerRefusal (l.676) | the argument {name} | the argument "{name}" | name in a sentence in quotes | agent, log | change that argument; same facts |
| 258 | 9 | kinds/engines/mcp-client.js:connectStdio (l.614) | the MCP server was not ready within {n} seconds | the MCP server was not ready: timed out after {n} {n\|second\|seconds} | timed out after N seconds | person, log |  |
| 259 | 9 | kinds/engines/mcp-client.js:connectHttp (l.1082) | the MCP server did not answer within {n} seconds | the MCP server did not answer: timed out after {n} {n\|second\|seconds} | timed out after N seconds (same text in kinds/mcp/answer.js:111) | person, log |  |
| 260 | 9 | kinds/engines/sql-connection.js:CHANNEL_BINDING_UNKNOWN (l.54) | {name} sets the option channel_binding to a value that ksproxy does not know; use require, prefer or disable | {name} sets the option channel_binding to a value that ksproxy does not know; use "require", "prefer" or "disable" | typed values in quotes | person, log |  |
| 261 | 9 | kinds/engines/sql-connection.js:REQUIRE_AUTH_UNKNOWN (l.55) | {name} sets the option require_auth to a value that ksproxy does not know; list password, md5, gss, sspi, scram-sha-256 or none, each once, with a "!" in front of all of them or of none | {name} sets the option require_auth to a value that ksproxy does not know; list "password", "md5", "gss", "sspi", "scram-sha-256" or "none", each once, with a "!" in front of all of them or of none | typed values in quotes | person, log |  |
| 262 | 9 | kinds/engines/sql-connection.js:GSS_REQUIRED (l.56) | {name} sets the option gssencmode to require, which ksproxy does not take from a string; for an encrypted connection set "tls" on the target | {name} sets the option gssencmode to "require", which ksproxy does not take from a string; for an encrypted connection set "tls" on the target | typed values in quotes | person, log |  |
| 263 | 9 | kinds/engines/sql-service.js:NOT_HELD (l.34) | this server does not hold read-only: use an account that may only read | this server does not hold read-only; use an account that can only read | `;` reason and fix; "may" | person, log |  |
| 264 | 9 | kinds/engines/sql-service.js:caFileError (l.143) | caFile {file} is not a file that can be read | "caFile" is not a file that can be read: "{file}" | field and path in quotes | person, log |  |
| 265 | 9 | kinds/engines/sql-service.js:checkedHost (l.177) | the host in "to" of portforward {name} | the host in "to" of the port forward "{name}" | port forward; name in quotes | person, log |  |
| 266 | 9 | kinds/engines/tunnel.js:masters.entry (l.507) | the shared connections to {a} and {b} would use the same socket; write one of them in another form | the shared connections to "{a}" and "{b}" would use the same socket; write one of them in another form | values in quotes | person, log |  |
| 267 | 9 | ports/portforward.js:forwardWarnings (l.453) | {section}.{kind} "{name}": no target uses it and it has no localPort, so it does nothing | {section}.{kind} "{name}": no target uses it and it has no "localPort", so it does nothing | field in quotes | person |  |
| 268 | 9 | server/listen.js:parseListen (l.54) | --listen: write HOST:PORT, such as 192.168.1.20:7443, or [fd00::5]:7443 for IPv6 | --listen: write HOST:PORT, such as "192.168.1.20:7443", or "[fd00::5]:7443" for IPv6 | values in quotes | person |  |
| 269 | 9 | server/listen.js:parseListen (l.57) | --listen: only a link-local IPv6 address takes an interface after %, such as [fe80::1%en0]:7443 | --listen: only a link-local IPv6 address takes an interface after "%", such as "[fe80::1%en0]:7443" | values in quotes | person |  |
| 270 | 9 | server/listen.js:parseListen (l.58) | --listen: a link-local IPv6 address needs its interface after %, such as [fe80::1%en0]:7443 | --listen: a link-local IPv6 address needs its interface after "%", such as "[fe80::1%en0]:7443" | values in quotes | person |  |
| 271 | 9 | server/listen.js:parseListen (l.125) | --listen: {host} is not a loopback or private address of this machine | --listen: "{host}" is not a loopback or private address of this machine | values in quotes | person |  |
| 272 | 9 | server/listen.js:cannotWrite (l.343) | cannot write {file}: {why} | could not write "{file}": {why} | could not; path in quotes | person |  |
| 273 | 9 | src/kinds/cassandra/index.js:checkCqlsh (2 texts) | could not run {program} --help / ksproxy reads the help of cqlsh to know which program it is; check that {program} runs | could not run "{program}" --help / ... check that "{program}" runs | paths in quotes | person, web page, log |  |
| 274 | 9 | src/kinds/cassandra/index.js:checkCqlsh | ..., not scylla-cqlsh: install it, or name it in KSPROXY_CQLSH | ..., not scylla-cqlsh; install it, or name it in KSPROXY_CQLSH | `;` between reason and fix | person, web page, log |  |
| 275 | 9 | src/kinds/command/index.js:resolveProgram (3 texts) | program {program} was not found on PATH / program {program} is not an executable file / program {program} is inside ksproxy's own folders | program "{program}" ... (3) | values and paths in quotes | person, web page, log (also ksproxy check and doctor) |  |
| 276 | 9 | src/kinds/command/index.js:openingMessage | {program}, {n} fixed arguments, {env} | {program}, {n} fixed {n\|argument\|arguments}, {env} | real plurals | person, log, web page |  |
| 277 | 9 | src/kinds/command/index.js:pingLine | the ping timed out after {seconds} seconds | the ping timed out after {n} {n\|second\|seconds} | real plurals | person, web page, log |  |
| 278 | 9 | src/kinds/command/index.js:doctor | ping passed | the ping passed | one thing, one text | person, script |  |
| 279 | 9 | src/kinds/kafka/index.js:locate | clientConfig {file} is not a regular file that exists | clientConfig "{file}" is not a regular file that exists | paths in quotes | person, web page, log |  |
| 280 | 9 | src/kinds/kafka/index.js:locate | none of the Kafka client programs was found {on PATH \| in {folder}} | two entries: none of the Kafka client programs was found on PATH / none of the Kafka client programs was found in "{folder}" | no optional part; paths in quotes | person, web page, log |  |
| 281 | 9 | src/kinds/kafka/index.js:open (note), doctor (2 texts) | {name} was not found: calls that need it are refused / kafka-topics was not found | the client {name} was not found; calls that need it are refused / the client kafka-topics was not found | one thing, one text; `;` | person, script, log |  |
| 282 | 9 | src/kinds/kubernetes/index.js:downMessage | token rejected by the cluster | the cluster refused the token | refused | person, web page, log |  |
| 283 | 9 | src/kinds/kubernetes/index.js:downMessage | cluster did not answer, see kube-{name}.log | the cluster does not answer; see "kube-{name}.log" | does not answer; `;`; paths in quotes | person, web page, log |  |
| 284 | 9 | src/kinds/kubernetes/index.js:downMessage | proxy is not answering | the proxy does not answer | does not answer; same text as versionCheck | person, web page, log |  |
| 285 | 9 | src/kinds/kubernetes/index.js:reapStale | closed {n} proxy process(es) left by an earlier run | closed {n} proxy {n\|process\|processes} left by an earlier session | no "(s)"; session, not run | person, log |  |
| 286 | 9 | src/kinds/kubernetes/cluster.js:openCluster (2 texts) | kubeconfig not found: {file} / kubectl proxy did not start; see {log} | kubeconfig not found: "{file}" / kubectl proxy did not start; see "{log}" | paths in quotes | person, web page, log |  |
| 287 | 9 | src/kinds/kubernetes/forward.js:logTail, openForwardProxy (2 texts) | , and said nothing / ; see {log} | , and printed nothing / ; see "{log}" | print; paths in quotes | person, script |  |
| 288 | 9 | src/kinds/kubernetes/cluster.js:HELD | ..., with a plain space or an end of the pattern on each side, or a plain "," between resources | ..., with a plain space, or at the start or at the end of the pattern, on each side, or a plain "," between resources | "end" only as a place | person, web page |  |
| 289 | 9 | src/kinds/local/folder.js:localFolderProblem | folder cannot be resolved | folder could not be resolved | could not: this try | person, web page, log, agent (ksproxy check) | tell the user; same facts |
| 290 | 9 | src/kinds/local/folder.js:localFolderProblem; local/index.js:folderProblem (3 texts) | folder is too broad: choose a project folder, not {cwd} / folder not found: {cwd} / not a directory: {cwd} | folder is too broad: choose a project folder, not "{cwd}" / folder not found: "{cwd}" / not a folder: "{cwd}" | folder; paths in quotes | person, web page, log |  |
| 291 | 9 | src/kinds/local/index.js:downMessage | folder is gone | folder not found | "gone" is not used; not found | person, web page, log |  |
| 292 | 9 | mcp/browser-login.js:DONE_PAGE | ksproxy: the browser's part of the login is done; you can close this tab. | ksproxy: the browser's part of the login is done; you can close this tab | no full stop | web page |  |
| 293 | 9 | mcp/browser-login.js:FAILED_PAGE | ksproxy: the login did not succeed; see the terminal. | ksproxy: the login failed; see the terminal | failed; no full stop | web page |  |
| 294 | 9 | mcp/browser-login.js:WRONG_PAGE | ksproxy: this is not the answer this login waits for. | ksproxy: this is not the answer this login waits for | no full stop | web page |  |
| 295 | 9 | mcp/index.js:sessionFiles | {count} more tools are not exported: the tools of a session take at most 1 MiB | {count} more {count\|tool is\|tools are} not exported: the tools of a session take at most 1 MiB | real plural | person, log |  |
| 296 | 9 | mcp/export.js:HIDDEN_REASON | its input schema holds a hidden character (a control, format or variation selector character) in a key or in a value other than a description or a title | its input schema holds a hidden character (a control, format or variation selector character) in a field name or in a value other than a description or a title | field, not key | person, log |  |
| 297 | 9 | mcp/export.js:definitionOf | {full} is longer than {max} characters | "{full}" is longer than {max} characters | quotes | person, log |  |
| 298 | 9 | mcp/export.js:blockNotes, exportTools (allow and block) (x2) | {list}[{i}]: the MCP server does not list the tool {name} | {list}[{i}]: the MCP server does not list the tool "{name}" | quotes; "not there yet" item, to RULE_TEXTS | person, log |  |
| 299 | 9 | mcp/export.js:blockNotes, exportTools (allow and block) (x2) | {list}[{i}]: the tool {name} declares no argument {a} | {list}[{i}]: the tool "{name}" declares no argument "{a}" | quotes; "not there yet" item | person, log |  |
| 300 | 9 | mcp/export.js:exportTools (2 texts) (x2) | tool {name} is not exported: the MCP server lists it more than once / tool {name} is not exported: {reason} | the same with "{name}" in quotes | quotes | person, log |  |
| 301 | 9 | mcp/export.js:exportTools | {over} more tools that the rules name are not exported: a target exports at most {max} | {over} more {over\|tool that the rules name is\|tools that the rules name are} not exported: a target exports at most {max} | real plural | person, log |  |
| 302 | 9 | oracle/index.js:CHECK_NOTE | note: ksproxy check does not connect, so it cannot tell whether the database reads a character outside ASCII as a quote; a running ksproxy refuses one that it does | note: ksproxy check does not connect, so it cannot tell whether the database reads a character outside ASCII as a quote; a session refuses one that it does | session | person |  |
| 303 | 9 | status programsStopped | stopped {n} {n\|program\|programs} that an earlier run left: {programs} | stopped {n} {n\|program\|programs} that an earlier session left: {programs} | run is a verb; one start is a "session" | person, log |  |
| 304 | 9 | status helperMayRun | WARN a helper of an earlier run may still run: {programs} | WARN a helper of an earlier session may still be running: {programs} | same | person, log |  |
| 305 | 9 | doctor sessionOpen | …: start would stop here; see ksproxy status | …: start would stop here; run ksproxy status to see it | "run <command> to …" | person, script |  |
| 306 | 9 | web/page/commands KIND_ROWS http | a web service | an HTTP API | not "service"; same words as the MCP instructions | web page |  |
| 307 | 9 | docs/AGENTS.md (Cline, LM Studio: 2) | pick the provider in Cline; Pick one of those. | choose the provider in Cline; Choose one of those. | choose | person |  |
| 308 | 9 | docs/AGENTS.md (Codex) | rewrites the entry and drops `env_vars` | rewrites the entry and removes `env_vars` | remove | person |  |
| 309 | 9 | README.md 3, 8, 160, 195, 211, 214 (6); site/index.html 355 (1) | allow list | allowlist | allowlist | person |  |
| 310 | 9 | README.md 8 | Default deny. … Anything not allowed is refused. | Refused by default. … A call that no rule allows is refused. | refused (site 157 already has the second sentence) | person |  |
| 311 | 9 | site/index.html 157 | Default deny. | Refused by default. | refused | person |  |
| 312 | 9 | README.md 93 (note) | `start` refuses while one is live | `start` refuses while one is running | not "live" | person |  |
| 313 | 9 | README.md 144 | a blocked call is never sent to a reviewer | a refused call is never sent to a reviewer | refused | person |  |
| 314 | 9 | README.md 93; site/index.html 317 | ends with `start` | stops with `start` | stop. The fixed line "ends with this start" stays | person |  |
| 315 | 9 | site/index.html 210 | Ctrl-C ends the session. | Ctrl-C stops the session. | stop | person |  |
| 316 | 9 | site/index.html 208, 332 (2) | pick the targets; pick targets | choose the targets; choose targets | choose | person |  |
| 317 | 9 | README.md 134; site/index.html 260 | Settings of the whole file | Fields of the whole file | field; not "settings" | person |  |
| 318 | 9 | README.md (Targets section, 2 places) | move the keys; a key written twice | move the fields; a field written twice | field | person |  |
| 319 | 9 | README.md 195 | a model you choose (any OpenAI-compatible API) can approve …; The model judges words | a reviewer (a model of any OpenAI-compatible API) can approve …; The reviewer judges words | reviewer | person |  |
| 320 | 9 | site/index.html 337 | prints the config | prints the JSON | not "config" | person |  |
| 321 | 9 | downMessage of command, http, kafka, mongodb, redis, engines/http-service, engines/sql-service (7) | the call service is not answering | the call service does not answer | does not answer; one thing, one text | person, log, web page |  |

## C. Fixed lines (never changed)

The list of the task, checked, plus what was also found:

| line | where | who reads it |
|---|---|---|
| status words `REFUSED` `DENIED` `ALLOWED` `NOT ON THE ALLOWLIST` and the others of LANGUAGE.md | all | scripts, agent |
| `REFUSED (<kind> <target>): ` frame | `server/broker.js`, `server/tools.js`; `inventory/all-projects.js` matches it byte for byte | agent |
| `[from the MCP server "<target>"]` | `kinds/mcp/export.js`; all-projects matches it | agent |
| `exit code: N`, `--- stdout ---`, `--- stderr ---`, `[stdout cut at …` head | `server/tools.js` (only the words after `cut at N:` change, row for `LEFT_OUT`) | agent, scripts that drive MCP, e2e |
| `HTTP <status>` and `content-type:` head | `engines/http.js`; `engines/doctor.js` reads `^HTTP (\d{3})` | agent, code |
| `(nil)`, `(empty array)`, `(integer) n`, `(error) …` and the like | `engines/resp.js` | agent (form of redis-cli) |
| `Parse error`, `Invalid Request`, `Invalid params`, `Method not found: …`, `Internal error: …` | `server/mcp.js`, `mcp-all.js`, `listen.js` | MCP client (JSON-RPC) |
| `claude mcp add …`, `codex mcp add …`, `gemini mcp add …`, `cline mcp add …` | `listener-lines.js`, `agent-md.js`, `web/page/agent-text.js` | person who copies, scripts |
| `--hidden` marks: `[hidden]`, `<hidden>`, `<proxy>`, `<folder>` | http, port forwards, kubernetes, local | agent, person |
| `ping: ` marker, lines of the kubeconfig and of the cqlsh file | command, kubernetes, cassandra | code, another program |
| short codes `blocked`, `not on allowlist`, `allowlist is empty` in the log field `short` | `rules/block.js`, `mcp/rules.js`, `rules/allowlist.js`, `local/index.js` | `web/tally.js`, `local/index.js`, old logs. **Kept: they are read as codes** |
| `tunnel gone` | `start/start.js` | code (a state value, never printed) |
| the messages of the two fixed HTTP API errors, and the other rule-test API errors | `web/server.js`, `web/tester-route.js`, `rules/rule-tester.js` | programs. Kept |
| the reviewer's prompt `SYSTEM_TEXT` | `rules/review.js` | the model. Kept: new words could change its verdicts |
| the lines of LANGUAGE.md: the two `Leave this running.` lines, `Web page:`, `Session folder:`, `Connect your agent (once):`, `terminated`, `N of M targets OK`, `remembered …`, `secret …`, hidden and passphrase questions, chmod/chown, `is not set` | `texts/status.js` and others | scripts, person |

## D. Who reads these texts as data

"Split" = give the code its own constant or code value, apart from the words. "Keep" = the words that code reads do not change. "Both" = change writer and reader together.

| # | reader | what it reads | what I propose |
|---|---|---|---|
| D1 | `web/tally.js:25,141` | `/^(review \|model )/` on the log `short` | Both: `/^(review \|reviewer \|model )/`. Keep `model ` for old logs. Without it a reviewer refusal is counted as `built-in` |
| D2 | `web/tally.js:135` | `short === 'blocked'` | Keep the code `blocked` |
| D3 | `web/tally.js:27,142`, `kinds/local/index.js:202` | `not on allowlist`, `allowlist is empty` | Keep |
| D4 | `web/tally.js:28,137` | `block[N]` in `reason` | Keep `block[N]` in every new block text |
| D5 | `web/tally.js:21,75` | `review is off: ` | Keep (no change) |
| D6 | `log/log-read.js:17-24` | hides server names by sentence patterns: `the shared connection(s) to X`, `the first server X`, `anyone on the way to X`, `the host name X` | Keep these words. Only the row for the two shared connections adds quotes; the patterns still match. The build needs a test: each pattern against each new text. **A miss shows a server name on the screen and the web page** |
| D7 | `ports/portforward.js` `hideRoute` (`SHOWN`, `NAMING`, `SMALL_WORD`) | every word of a route reason | A new quote, dot or word can turn into `<hidden>`, or (worse) show a name. The build runs every old and new route reason through it and compares |
| D8 | `ports/portforward.js:365` | starts `{where}: host`, `{where}: port` | Keep |
| D9 | `kinds/kubernetes/cluster.js:488` | `/too long\|too open\|too slow/` on a reason of `rules/allowlist.js` | Keep these words (row 64/65 changes other reasons only; the build checks it) |
| D10 | `kinds/cassandra/index.js:155,168,170` | `:{port}/null,` in an opening line; short `client command`; text before the first `:`; start `allow[N]: this rule never allows anything` | Keep |
| D11 | `kinds/local/index.js:238` | short `not a plain argument` | Keep |
| D12 | warnings `startsWith('block[')`, `/^allow\[(\d+)\]/` (ssh, redis, mongodb, kubernetes, command, kafka, local, http-block) | the start of a rule warning | Keep |
| D13 | `server/tools.js:741` | `=== FOLDER_HOLDS_PROTECTED` | Keep it one constant |
| D14 | `server/tools.js:825` | writes the short `folder not allowed` itself | Split: one constant for it and for `local/index.js` |
| D15 | `kinds/kubernetes/forward.js:123,327` | `=== REASONS.notFound`, `REASONS.proxyGone` | Keep the constants. A reason that gets a number is no longer one constant: compare by key |
| D16 | `kinds/ssh/password-login.js:26` (part 6e file) | `refusedText(name)`, and the sentence `ssh exited with code … after it got <NAME>; if the server refused it, replace it` | Keep `login-texts.js` sentences. Tell part 6e: if it words this text, both move together |
| D17 | `kinds/mssql/index.js` `macWayOut` | `.replace` of two pieces of a text of `engines/sql-service.js` | Keep those pieces, or split into two texts. A reword fails silently on macOS |
| D18 | `kinds/engines/doctor.js:13-31` | `^could not start the program`, `could not be reached`, words as `credentials`, `authenticat`, `access denied` | Keep these words. The build compares doctor verdicts |
| D19 | `kinds/mcp/answer.js:25,115` | `startsWith('ksproxy cannot send this call:')` | Keep |
| D20 | `cli/cli.js:437`, `start/start.js:1483` | `REFUSED_REASONS.includes(reason)`; the reason comes from the session record | Add the old `the login ended: log in again` to the list, so a session started by the old version still shows its reason |
| D21 | `inventory/all-projects.js` | `REFUSED (word target): `, `unknown tool: …` compared with the session's answer | Both: the two sides change together |
| D22 | `start/start.js:1577,1590` | `tunnel gone` | Keep |
| D23 | `web/project-lines.js:181,210`, `secrets/credentials.js` (`about` prefixes, `{where}: ` renames) | code values and the `{where}: ` start | Keep |
| D24 | `secrets/secret-sources.js` `notSetName` (part 6e) with tally, portforward, the start screen | `… is not set` texts | Keep |
| D25 | `server/broker.js`, `log/audit.js:190`, `boxes.js:37`, `routes.js:320`, `doctor.js:518` | `WARN `, `exit ` | Status words: fixed |
| D26 | `e2e/driver/elasticsearch.js:81,85,104,107` | four `… is not allowed here: …` reasons | Both: change in the same build |
| D27 | `e2e/driver/kubernetes.js:23,24,26,218`, `redis.js:54`, `rabbitmq.js:57,80`, `command.js:59` | `not allowed` reasons | Both |
| D28 | `e2e/driver/ssh.js:77` | `a word may not start with "=" …` | Both |
| D29 | `e2e/driver/sqlite.js:256` | first line `timed out after 10s` | Both (row for `formatResult`) |
| D30 | `e2e/driver/postgres.js:100` | `[stdout cut at 256 KiB: the rest was left out]` | Both |
| D31 | `cli/agent-md.js:86-87` | quotes the two cut lines of `server/tools.js` | Both |
| D32 | `test/*.test.js`, `test/golden/*` | many old sentences | Both. A golden file changes only with a list of the changed lines |

No file in `bin/`, `scripts/` or `site/` compares any of these texts. The e2e run needs real servers: it was not run.

### Agent-facing rows

The last column of table B says for each row what the agent does after reading it. In every row but one the new words keep each fact and each instruction. The one row marked "ask the owner" is question 3.
Three patterns change how a text sounds, not what it says:

- `not allowed` -> `refused` (dictionary). The `REFUSED (…): ` frame stays in front, so a refusal can read "REFUSED … is refused".
- `- Blocked commands:` -> `- Block rules: … (a command that one matches is refused …)`.
- `the reply` -> `the answer`.

## E. Designed pages (`design/`) that change in the same build

| file | text |
|---|---|
| `design/pages/project/Site.dc.html` | `Default deny`, `pick the targets`, `pick targets`, `Ctrl-C ends`, `ends with start`, `allow list`, `<code>allow</code> list` (stays if `allow` is the field), `settings of the whole file`, `prints the config` |
| `design/pages/project/SitePhone.dc.html` | `Default deny`, `pick the targets`, `Ctrl-C ends` |
| `design/pages/project/SitePhoneMore.dc.html` | `pick targets`, `ends with start`, `allow list`, `settings of the whole file`, `prints the config` |
| `design/pages/project/Commands.dc.html` | `a web service` (web page, Commands screen) |
| `design/system/project/components/Rules/README.md` | `An allow list of any` |

So two artifacts must change too: the site pages and the web page (Commands).
The terminal screen words do not change. `design/…/TerminalBox/preview.html` keeps `the selected target` (the cursor).

Found on the way, not caused by this plan: many designed log pages show `[blocked by block[0]]`, but a real log line shows `[blocked]`. No change is needed for this build. It can be fixed with the pages if the owner wants.

## F. Risk and proof plan for the build

Risks, largest first: a hidden server name shows (D6, D7); the web page counts a refusal under another rule (D1 to D4); an agent reads a changed instruction; a doctor verdict changes (D18); a refusal turns into an allow. No decision code should change.

Proof:

1. **Two trees**, `main` and the branch, each copied for a non-root user, Node 24, clean environment, 15-minute limit. No test skipped.
2. **Decisions of every kind:** run the same calls (the golden corpus and the rule tests) on both. `allowed`, `short` code values, `ruleAt`, `argv` must be equal. Only `reason` and reworded `short` may differ, and each difference must be a row of table B.
3. **Tool answers through a real `mcp`:** `tools/list`, `list_targets`, one allowed, one refused and one failed call per kind, against local stand-ins. Compare the outputs line by line.
4. **`ksproxy check`, `validate`, `doctor`** on fixture inventories: exit codes equal; lines differ only as in table B.
5. **The rule tester** (web API) and **the log**: write a log with `main`, read it with the branch (`ksproxy log`, the web tally). Counts per rule must be equal.
6. **Golden files** (`test/golden/`): regenerate, then read the whole diff against table B.
7. **Mutation:** break each reader of section D on purpose (old pattern only, new pattern only, one server-name pattern removed) and see a test fail.
8. A scan: every row of table B appears in the diff, and no changed string is outside it.

## G. Counts

| what | today | after | what stays, and why |
|---|---|---|---|
| known list | 146 | 3 (0 with part 6e) | `askpass.js` (a comment in a shell script), `secret-command.js`, `secret-file.js`: part 6e files. With "keep" on question 2 it is 4 |
| `NOT_IN_THE_LIST` | 14 | 9 | move: the `WARN {why}` and `SKIPPED {why}` frames (5). Stay: `exit {code}`, `not a file`, three log patterns, the EADDRINUSE copy, `no check`, `tunnel gone`, the `claude mcp add` command. Two more (`no check`, `not a file`) could leave by a small code change |
| `SURFACE` | 41 files | about 41 + the files that hold only messages | with question 1 = pick: every file that prints a message joins; the kind files keep long agent texts in place |

New language exceptions needed: one (Kafka's own word "configuration"). New text lists: likely `src/texts/reasons.js` (refusals) and `src/texts/kinds.js` (run-time messages of kinds).

Not certain: the "six value texts of ssh init and mcp pin" of the task could not be named. All texts of those two files that are still outside the list were counted as M. LANGUAGE.md says a warning quotes the command reader; none was found.

## H. Questions for the owner

My pick is first.

**1. Long agent texts (guide sections, tool descriptions): reword them where they are, or move them to `src/texts/` too?**

- Pick: reword in place; move only messages. Less risk. The word test and the golden files hold them.
- Other: move all. The list test then holds every text, but the long texts need many holes.

**2. The hidden paste prompt of the MCP browser login.**

- Pick: reword. `…or paste here the address where the browser stopped (hidden): `
- Other: keep as fixed. `…or paste here the address the browser ended on (hidden): ` (needs an exception)

**3. The agent reads a missing scope. Who should the text name?**

- Pick: `…the server asks for {scopes}; ask the user to add them to "scopes" and run ksproxy start again`
- Today: `…the server asks for {scopes}; add them to "scopes" and start again`

**4. Block refusals: which words?**

- Pick: `refused for this target by the rule block[0]: <rule>`
- Other: `the rule block[0] refuses it for this target: <rule>`
- Today: `blocked for this target by the rule block[0]: <rule>`

**5. MongoDB and HTTP bodies: "key" or "field"?**

- Pick: `field` (dictionary). The ending `+key:` keeps its name. `the field $where is refused here: …`
- Other: keep `key`, because the ending is `+key:`. `the key $where is refused here: …`

**6. Lines of the log and the agent with a time: write `seconds` everywhere?**

- Pick: yes. `timed out after 30 seconds` (the first line of an agent's answer changes; one e2e check moves with it)
- Other: keep the short form. `timed out after 30s`

