# Step 2 preview: the log lines and the status rows

Nothing is built. From origin/main 9c7d409e. This folder is removed before any merge.

## A. One list

**Where.** A folder `src/texts/`: `say.js` (prints a text) and one file for each surface, here `status.js`.
Why not one file, or `src/log/texts.js`: later steps add many more texts, and `start` and the listener are not the log.
The web page already keeps its words in one file, `src/web/page/words.js`.

**An entry** is a name and a plain string:

- a named hole: `{name}`
- a plural: `{n} {n|call|calls}`
- an optional part: no syntax; write two entries
- quotes and backticks stand in the entry, not at the call

**Printing.** `say('name', { hole: value })`, about 15 lines. An unknown name, a missing hole or an extra hole throws.
The first argument is always written as a literal, so a test can find it. No new dependency.

**Proof**, in a new `test/texts.test.js`:

1. Every text comes from the list: the existing reader reads the files of this surface. A string of two or more words
   there must be on a short list of non-texts (code, patterns, texts of a later step). That list may only shrink.
2. Every entry is used, and every `say` name exists: compare the literal names with the keys.
3. Every entry follows docs/LANGUAGE.md: the word test already reads all of `src/`. The new test adds what it can check
   on a list: no capital first letter, no full stop on one sentence, `ksproxy ...` commands in backticks.

Limit: the reader skips a text of one word (`terminated`, `model`), so a reviewer still checks those.

One change of the word test is needed: its rule for the summary (`<n> ok, <n> failed, <n> denied`) knows `${}` and
digits, not `{denied}`. Without that, the entry `summaryCalls` fails on "denied". I checked this.

**Five entries**

```js
webStopped:      'WARN the web page stopped',
checkTimedOut:   'the check timed out after {n} {n|second|seconds}',
tunnelGone:      'the shared connection of its tunnel does not answer; if it stays down, run `ksproxy reconnect {name}` or `ksproxy start` again',
reviewerAccepts: 'reviewer {name}, accepts {levels}',
summaryCalls:    '{total} {total|call|calls}: {ok} ok, {failed} failed, {denied} denied',
```

**Their call sites, before and after** (all in `src/start/start.js`)

```js
export const WEB_ENDED = 'WARN the web page has ended';
export const WEB_ENDED = say('webStopped');

detail: `the check did not finish within ${ms / 1000} seconds`
detail: say('checkTimedOut', { n: ms / 1000 })

return `${TUNNEL_NOT_ANSWERING}: if it stays down, run ksproxy reconnect ${name} or ksproxy start again`;
return say('tunnelGone', { name });

message: `reviewer ${reviewer.name}, accepts ${review.accept.join(' and ')}`      // two places
message: say('reviewerAccepts', { name: reviewer.name, levels: review.accept.join(' and ') })

message: `${total} calls: ${counts.ok} ok, ${counts.failed} failed, ${counts.denied} denied`,
message: say('summaryCalls', { total, ...counts }),
```

**What it costs**

- Source: 2 new files; 11 edited (`log/audit.js`, `log/log-read.js`, `start/start.js`, `start-many.js`, `start-table.js`,
  `started.js`, `server/listener-lines.js`, `listen-status.js`, `token.js`, `cli/agent-md.js`, `cli/cli.js`).
- About 108 call sites.
- Tests: up to 58 files of `test/` hold an old text of B (found by pattern), with `test/golden/log-lines.txt`,
  3 files of `e2e/driver/`, and `scripts/test-binary.mjs`.
- Documents: 15 pages of `docs/`, `README.md` and `site/index.html` quote one. `docs/SESSION-AND-LOG.md` was not opened;
  it may quote these texts and is yours to update.
- Old log files keep their old sentences. The patterns in `log-read.js` that hide server names match none of the changed ones.

## B. Every text that would change

Seen by: **P** a person, **S** a script or test of ours that reads the sentence. The agent sees none of them.
`<x>` is a filled-in part. Rows marked Q2 change only if quotes are wanted.

| File | Today | After | Rule | Seen by |
|---|---|---|---|---|
| started.js | `ended <n> programs that an earlier run left: <list>` | `stopped <n> programs that an earlier run left: <list>` | word: stop | P S |
| start.js | `WARN the web page has ended` | `WARN the web page stopped` | word: stopped | P S |
| start.js | `Web page: <a>   (only on this machine, ends with this start)` | `web page: <a>  (only on this machine; stops with this session)` | first letter; stopped; session; `;` | P S |
| start.js | `the owner asked to connect this target again` | `you asked to connect this target again` | word: you | P S |
| start.js | `the check did not finish within <n> seconds` | `the check timed out after <n> seconds` (`1 second`) | timed out; plural | P S |
| start.js | `allowlist is empty, every command will be refused` | `the allowlist for this target is empty, so every call is refused` | the example of the page; same words as the MCP refusal | P S |
| start.js | `the reconnect failed inside start` | ``the reconnect failed inside `ksproxy start` `` | backticks | P S |
| start.js | `the store is locked in the running start: stop start and start it again` | ``the store is locked in the running session; stop `ksproxy start` and start it again`` | session; `;`; backticks | P S |
| start.js | `review is off: the running start holds no key of the reviewer <r>` | `review is off: the running session holds no key of the reviewer "<r>"` | session; quotes (Q2) | P S |
| start.js | `<file> cannot be read` | `could not read "<file>"` | could not; quotes (Q2) | P |
| start.js | `<file> is empty` | `"<file>" is empty` | quotes (Q2) | P |
| start.js | `the address of the service could not be found` | `the address of the server could not be found` | word: server | P S |
| start.js | `the service did not answer through the tunnel: <why>` | `the server did not answer through the tunnel: <why>` | word: server | P S |
| start.js | `...tunnel does not answer: if it stays down, run ksproxy reconnect <t> or ksproxy start again` | ``...tunnel does not answer; if it stays down, run `ksproxy reconnect <t>` or `ksproxy start` again`` | `;`; backticks | P S |
| start.js | `the route of portforward <f> does not answer: if it stays down, run ...` | ``the route of the port forward <f> does not answer; if it stays down, run `...` `` | port forward; `;`; backticks | P S |
| start.js | `the route of portforward <f> does not answer` | `the route of the port forward <f> does not answer` | port forward | P S |
| start.js | `portforward <f>` (in questions and way-out lines) | `port forward <f>` | port forward | P |
| start.js | `through portforward <f>` | `through the port forward <f>` | port forward | P S |
| start.js, start-many.js | `nothing selected` | `nothing chosen` | choose (select moves a cursor) | P S |
| start.js | `<n> targets, pid <p>` | `1 target, pid <p>` when n is 1 | plural | P S |
| start.js | `<n> calls: <n> ok, <n> failed, <n> denied` | `1 call: ...` when n is 1; the counts stay | plural | P S |
| start.js | `Session folder: <dir>` | `session folder: <dir>` | first letter | P S |
| start.js | `Leave this running. Ctrl-C closes every connection.` | `leave this running; Ctrl-C closes every connection` | first letter; full stop; `;` | P S |
| start.js | `<t> is not part of the running session` | `"<t>" is not part of the running session` | quotes (Q2) | P S |
| start.js | `<t> is being connected again already` | `"<t>" is already being connected again` | quotes (Q2) | P S |
| start.js | `terminated` (reason of CLOSING) | `SIGTERM` | word: not "terminated" | P S |
| audit.js | `(model)`, `(model: <why>)` | `(reviewer)`, `(reviewer: <why>)` | word: reviewer | P S |
| log-read.js | `last call <time> · 1 calls this session` | `last call <time> · 1 call this session` | plural | P S |
| listen-status.js | `1 calls` (line of a client) | `1 call` | plural | P S |
| listen-status.js | `token file cannot be read` | `could not read the token file` | could not | P S |
| listener-lines.js | `cannot make a new token: <why>` | `could not make a new token: <why>` | could not | P |
| listener-lines.js, token.js | `type new-token to replace the token`; `... to replace it` | ``type `new-token` to replace the token`` (both) | backticks; one wording | P S |
| agent-md.js | `Connect your agent (once): <command>` | ``connect your agent (once): `<command>` `` | first letter; backticks (Q4) | P S |

`terminated` also stands in `doctor.js`, `validate.js` and `portforward-cli.js`, and a second form of
`Leave this running.` in `portforward-cli.js`. Those are other surfaces: they should take the same entry.

**The fields `short` and `reason`.** No file of this surface writes either. All of them come from `src/server/tools.js`,
`src/rules/` and `src/kinds/`, so all wait for the refusals step. This step changes `message` and the printed lines only.

**Left for later steps** (texts in the files of this surface, about 24): `--log-format` errors, the errors of the flags of
`start`, the pre-check errors of `expose`, the three picker questions, and the words that hide server names on the screen
and the web page. Kept as they are: status words, `[trust]`, `[listen]`, the `claude mcp add` line, JSON fields and codes.

## C. Counts

| | |
|---|---|
| texts of this surface | 94 |
| change | 34 (33 rows above; one row holds two) |
| texts written in more than one place | 10, with 14 extra copies |
| known list of the word test | 221 → 216 (1 in `started.js`, 4 in `start.js`) |

The counts are a hand list from reading the files, so take them as good to a few, not exact.

## D. Questions, my pick first

1. Rows also hold texts of other files: the OPENING, UP and DOWN words of each kind, rule warnings, port forwards,
   `expose`. Take them in this step or **later**? Pick: **later** (`later` / `now`).
2. Put names in quotes (`"web1"`) inside sentences, as in the rows marked Q2? Labels such as `port forward db` or
   `reviewer main` stay bare. Pick: **yes**.
3. `ksproxy log` prints `out 12B, err 3B`. The page allows `B` only in columns. Keep it as part of the line, or write
   `bytes`? Pick: **keep**.
4. Backticks around the command in the connect line, though a person copies that line? Pick: **yes**.
5. Change the lines that our scripts wait for (`Leave this running`, `Web page:`, `Session folder:`)? Another program
   of a user may wait for them too. Pick: **yes**.
