# The web page: `ksproxy start --view`

```
ksproxy start --all-projects --all --view
```

`--view` gives you a page in your browser. It shows your projects, their targets, the logs as they grow, the secrets by name, and the text that connects an agent. It only shows and copies. It has no button that acts. This page says how to open it, what it shows, what it never shows and how it stays safe.

**Contents**

- [How to open it](#how-to-open-it)
- [The six screens](#the-six-screens)
- [Commands](#commands)
- [Theme](#theme)
- [Folding panels](#folding-panels)
- [The log table](#the-log-table)
- [The test route](#the-test-route)
- [What is not on the page](#what-is-not-on-the-page)
- [How it stays light and apart](#how-it-stays-light-and-apart)
- [Safety](#safety)
- [Limits](#limits)

## How to open it

Add `--view` to `ksproxy start`. It works with every other option, such as `--all-projects`, `--listen` and `--log-format json`:

```text
$ ksproxy start --all-projects --all --view
Web page: http://127.0.0.1:52144/#k=4fa9...   (only on this machine, ends with this start)
```

Copy the address into your browser. The line comes on standard error, before the picker and the first question.

- **Only on this machine.** The page listens on `127.0.0.1`, on a free port.
- **The key is the part after `#`.** It is new for each start. Without it the page shows no data.
- **It ends with this start.** When `start` ends, the page ends. Run `start` again and open the new address.
- **It needs a terminal.** When standard error is no terminal, `start` says `--view needs a terminal` and ends with exit code 1, since the address would stand in a file.

| Typed | Answer |
| --- | --- |
| `ksproxy start ... --view` | The line above, then the usual start. |
| `ksproxy start --view=anything` | The error of an unknown option, exit code 2. |
| `ksproxy doctor --view` | The error of an unknown option, exit code 2. |
| `ksproxy portforward --view` | `--view is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards`, exit code 2. |
| `ksproxy --interactive` | No `--view`: it takes no options. See [INTERACTIVE.md](INTERACTIVE.md). |

When the page cannot start, or says nothing for 5 seconds, `start` prints `WARN the web page could not start: REASON` and goes on. When the page ends by itself, it prints `WARN the web page has ended` and goes on. It does not start the page again. When `start` ends by itself (an error, or nothing was opened), the tab says it has no connection and keeps trying; the page ends with `start`.

## The six screens

| Screen | What it shows |
| --- | --- |
| Overview | What needs you (a target that is down or skipped, a missing secret, a token that ends soon). The left column holds the projects, each in two lines of a grid of the same height: the name (cut with an ellipsis, the whole name is the tooltip) and `5 targets` at the right, then a dot for each target (tooltip `name state`) and the state word (`running here`, `opening elsewhere`, `stopped`) at the right, muted; then the port forwards and the listener with its clients when there is one. The main area, at full width, holds the lanes under the heading `Last 10 minutes` and the logs. The lanes are grouped by project: the project once as a small heading with a hairline above (not the first), then one row for each target with only its name (the tooltip says `project/name`; the name is a link to its screen), its chart, its denied calls and its calls, the two counts right-aligned in columns of 5 digits. A target with no call in the 10 minutes is one thin 44 px row with a line in place of the chart. |
| Targets | The left column holds the search, the list of the targets and, under it, the rules (each with the calls it allowed or denied), the settings and the secret links of the chosen target. A row of the list has the columns dot, name (cut with an ellipsis, the tooltip is the name) and kind icon with its label in a column of 64 px of its own, so that every icon starts at the same place; it has no count of calls (the calls are in the heading, the lanes, the chart of the target and the rules). A project heading is a button (chevron, its name cut with an ellipsis, `3 targets` at the right) with a hairline under it; every row is at least 44 px high with one hairline under it and no gap. The rules are two blocks, **Allow** and **Block**, each with its number of rules: every rule is shown whole (it wraps, never an ellipsis, in the mono font) as a button, with its parts marked inside its text (`*` one word and a closing `...` in blue, a `regex(...)` rule in its own colour); an `allow` list that is `any` shows the line `Everything is allowed`. There are no counts of calls and no bars. Pressing a rule does nothing visible yet. Under Block two links without numbers, `No rule` (the call was refused because no rule of the file allows it, or the list is empty) and `ksproxy check` (a check of ksproxy itself: a shell trick, a closed flag, a write on a read-only target, or a word that no rule names), open Logs with the filters Project, Name and Status set to the denied calls of that target (the search of the logs is emptied, page 1); the full explanation is the tooltip. Every panel of the left column [folds](#folding-panels). The main area, at full width, holds the target: name, kind, state and since when, its description, calls for each hour and its logs. Port forwards are a group of their own in the list. The heading says `● 6 UP  ○ 1 DOWN`, `3 projects`, `114 calls` and `13 denied`. |
| Logs | Calls for each minute, the log table, search, filters, Pause and Resume. |
| Secrets | The names of the secrets, which target uses each, where it comes from (variable, command, store or question), since when (in your local time, such as `15 Dec 14:03`, with the year only when it is not this year; the whole time is the tooltip), and whether it is set, missing or not used. The heading says `3 secrets` and, when some are missing, `1 missing` in red. On a phone (480 px or less) each secret is two lines, with no sideways scroll: its name and state, then its source and since, in the muted colour; Used by is in the panel that opens with a click on the secret. |
| Agents | The text to connect an agent, and a table of the agents over the network. |
| Commands | Every command and option that `ksproxy --help` lists, with its syntax, what it does, its options and examples to copy. The heading says `25 commands`. See [Commands](#commands). |

**Headings with counts.** A count is a number with its noun, such as `114 calls`, in the muted colour, on the line of the heading. A count above 0 that needs care (`denied`, `down`, `missing`) is in colour; 0 never is. Logs, Overview and Agents have no counts. Commands counts the commands that match its filter.

**No narrow right column.** On every screen the main area has the full width. On a phone, Overview shows the projects, then the lanes and the log, then the port forwards and the listener; Targets shows the list, then the target, its calls and its log, then the rules and the settings.

**Settings and rules** are the same as on the [interactive screen](INTERACTIVE.md#what-a-target-shows): the names of the inventory, such as `readOnly` and `maxOutputKiB`.

**Settings: Table and JSON.** The header of the Settings panel of a target is one row of 56 px: the title at the left, and at the right a switch `Table` | `JSON` (two buttons of 44 px, `aria-pressed` tells which is on) and, in JSON mode only, a copy icon named `Copy JSON`. `Table` is the rows above. `JSON` shows the entry of the target as it is written in the inventory, as pretty JSON (2 spaces) in the dark code block of the popup: keys muted, text values green, and every value that is not shown as the text `[hidden]` in italic with a dotted underline, with a legend under it, `"[hidden]" = not shown`. The copy icon copies exactly the text that is shown, `[hidden]` in place. The choice is one for the page (not for each target) and stays while the page is open.

What the JSON view shows is an allow-list, and the hiding is done by the server, so that a value that is hidden never reaches the page. It shows the `name`, the rules (`allow` and `block`) whole, as the table does (`allow` `any` stays `any`), and each field that the table shows, as it is written: a description, a limit, `readOnly`, `writes` and `tls` of a database, the name of a port forward, and a credential only as the name of its variable (`passwordEnv`, `userEnv`, `uriEnv`, `tokenEnv`, the `Env` names of `auth`, a `{"fromEnv": NAME}` of an environment). Every other key is still there, with the value `[hidden]`: the host, port, user, database, URL (not even its scheme, which the table gives as `tls`), folder, file, program, tunnel, jumps, options, headers, init commands, key files, a plain value of an environment, the review, and every field that a later version adds. A key that holds an object keeps its own keys with `[hidden]` for each value, a list is one `[hidden]` (so its length does not show), and a value of the wrong type is `[hidden]` too. The entry of a file that is not valid shows its name only, as the table shows `set` for its fields. The size is capped: at most 1,000 keys, 6 levels and 32 KiB for a text. Hiding the values keeps the connection out of the page and out of what the copy puts on the clipboard; the names of the keys are shown, so a key that you name after a secret (the name of a header, say) is shown by its name.

**A project** has the words of the CLI: `running here`, `running elsewhere`, `stopped` and so on ([the words for a session](INTERACTIVE.md#the-words-for-a-session)).

**Secrets** are found with the search by name, target, project and source; the filters State and Project stand in one box with a funnel, and there is no Clear button. A value never reaches the page. A secret that you open shows the commands to set it, to reconnect its target and to forget it, each with a copy icon. For a project that another terminal runs, the page does not know the source and date: it says `not known here`.

**Agents** has three choices: Program (Claude Code or JSON), Machine (this one or another) and Projects. Under them stands the text to copy, the same that `ksproxy mcp-template` prints. The page never has the token, so the text for another machine holds the word `TOKEN`. **Full paths** is a switch (it shows on or off) that puts the paths of `node` and of `ksproxy` into the text, so that it needs no `PATH`. Each project in the choice has a dot: filled when the project runs in this `start`, empty when it does not. The table Network shows each address of `--listen` with its program, state, last call, calls and projects. A wrong token shows as the state `wrong token`. A project without `--listen` shows as `default not listening`.

## Commands

The Commands screen (`#/commands`, the last entry of the menu, with a terminal icon beside its word) is a read-only help in the page. It lists every command and option that `ksproxy --help` lists, in groups: Set up (`init`), Run (`start`, `doctor`, `portforward`, `status`, `list`, `reconnect`, `check`), Log (`log`), Agents (`mcp`, `mcp-template`, `--interactive`), Network (`token`, `token revoke`, `start ... --listen`), Secrets (`secrets`, `secrets set`, `secrets forget`) and Global options (`--help`, `--version`, `--project`). The page itself opens with `start --view`. An option sentence that is the same word for word as one shown before it on the screen is shown once, at its first place: the options after it show only their flag (13 repeats on the whole screen).

- **One section for each command.** It has one plain sentence, the syntax (the line of the help, on one line) in a code block, the options with one sentence each, and one or two examples. The kind flags of `start` (`--ssh`, `--kube`, `--pg` and the rest) stand in one small table with the icon of each kind; `check` has the same table with the names of the kinds. The two `--log-format` entries list their fields (`{time}`, `{date}`, `{kind}`, `{project}`, `{target}`, `{name}`, `{status}`, `{duration}`, `{command}`) and the word `json`.
- **Copy, never run.** The syntax and each example have a copy icon (an icon button, 44 by 44 pixels, with a name and a tooltip). The text goes to your clipboard; the page never runs anything.
- **The filter.** The field at the top narrows the list as you type. It looks in the name, the syntax, the flags and the text of each command, as plain text in any case (a sign such as `.` or `*` is only a sign). The heading counts what is left (`3 commands`), and when nothing is left the screen says `No commands`. The key `/` goes to the field and Escape empties it.
- **Examples use only placeholder names:** `web1`, `db1` and the loopback address, never a host of yours.

The text of the screen lives in `src/web/page/commands.js`. A test compares it with the help text of `test/golden/usage.txt`, the kind flags with the kinds of `src/kinds`, and the log fields with `src/log-format.js`, so that a command that the help gains or loses has to change there too.

## Theme

On a phone (480 px or less) the top bar is a grid: the name at the left and the theme button at the right on the first row, and the menu under them in two rows of three, with every entry at least 44 pixels high (six entries do not fit in one row at 375 px). The button at the right of the top bar has three states: **System** (a monitor; the page follows the light or dark setting of your system, which is the default), **Light** (a sun) and **Dark** (a moon). A click goes to the next one. Light and Dark set `data-theme` on the page, which Pico and our colours follow. The choice is kept in one cookie, `ksproxy-theme`, with the word `light` or `dark` (System removes it): the address of the page has a new port at each start, so a storage of the page would forget it, and a cookie ignores the port. The cookie lasts one year, is `SameSite=Strict`, and ksproxy never reads it. A script file in the head (`theme-init.js`, not inline, so the headers stay as they are) sets the theme before the first draw, so the page does not flash. Other programs of the machine that use `127.0.0.1` can see the cookie; it holds nothing but the theme.

## Folding panels

**The test of a rule.** A click on a rule of the Rules panel (Targets) opens a popup (only for ssh, local, command, kubernetes, http, postgres, mysql, sqlite, redis and kafka: the rules of elasticsearch, rabbitmq, mongodb and mcp targets, whose input is not a line of text, are plain text with no button, and their log lines have no `Test this`), a dialog of the browser like the one of a line, with the test of that target: a monospace field of at most 1,000 characters (a counter, `912 / 1000`, shows from 900), labelled `Command`, `Query` or `Request` by the kind. The field is empty at first, with the examples under it. Typing asks `start` after 80 ms without a key (`POST /api/test`, mode `try`, with the kind label of the page and the target's name; one request at a time, and an answer for a text that has changed since is not shown). The answer is the verdict as a pill, `Allowed`, `Refused` or `Reviewer` (the word and the icon say it, not the colour alone), the place that decided as a tag (`allow[2]`, `block[0]`, `no rule`, `ksproxy check`, `reviewer`), the reason of a `ksproxy check` (the only reason shown: the pill, the tag and the marks say the rest), and the input drawn from the `text` of the answer with its marks: a green underline for what matched (a word, a wildcard), a red underline for what a block rule matched, a red box for what was refused, and, inside a group of a regex rule, the colour of its number on a tinted ground (six colours, then again). The deciding rule stands under the input, whole, in the parts of the panel. When the popup was opened from a rule and another rule decided, one short line at the top names the one that did, such as `allow[0] decides`, and the rule you pressed stands under the input; when it decided, there is no line. A kind with no marks (redis, kafka) shows an info icon of 44 px named `Kind has no marks` (its tooltip and name only; a click shows nothing more). A test that is busy or late (429, 503) is tried once more after a second, then the muted word `Unavailable` stands in place of the answer; any other failure says the same word, and the text of the server is never shown. The examples are three allowed and three refused inputs made from the target's own rules (mode `examples`, once when the popup opens): a click on a chip fills the field and tests it at once; a kind with none shows none. For kubernetes the field is split on spaces (an argument that holds a space is therefore tested as several); for http it reads `METHOD /path[?query]` and `+body`, the query going to the query of the request. **Escape**, the X and a click on the dark area close the popup, and the focus goes back to the rule. See [The test route](#the-test-route).

**Test this.** The popup of a line that has the version of its rules (`rulesVersion`; every line since the rules history) has a flask icon button, `Test this`, in its head: it opens the same test on top of the popup, with the command of the line in the field, tested at once. **Escape** closes only the test; the next one closes the line, and the focus goes back each time. A line from before has no flask, no rule line and no request.

**The rule of a line.** Under the reason, a muted line says which rule decided the line and since when those rules are the ones in force: `allow[3] · 17 Dec 14:02` (in your local time; with no time, the place alone). The popup asks the test route for the line (mode `line`) when it opens, and, when deciding the line again agrees with it, draws its marks on the command in the dark block, as it was run; the Pretty button is then not shown, since laying the text out would move the marks. When there are no marks, the command is as before, and an info icon of 44 px sits beside the rule line with the reason as its name and tooltip only: `Not highlighted: the result differs now`, `Not highlighted: only part is logged`, `Not highlighted: web1 is not open in this start` (with the name of the target) or `Kind has no marks`. Only the last of the target that is not open is also a line, `web1 is not open in this start`, under the rule line. An answer that comes after the popup was closed or another line was opened is ignored.

Each panel of the left column of Targets folds by its heading, which is one button: a chevron (down when open, right when closed), the title, and a count where there is one (`3 targets` for a project group). It is at least 44 px high, works with the keyboard (Enter or Space), has a visible focus, and says its state with `aria-expanded` and the part it folds with `aria-controls`. The folding panels are each project group of the list, Rules (as a whole; Allow and Block inside it fold by their own headings), Settings and Secrets; the search box always stays. Everything starts open, except that on a phone (480 px or less) Settings and Secrets start closed. What you choose beats that start.

The choice is kept in one cookie, `ksproxy-panels`, like the theme (a storage of the page would forget it at the next port). It holds a list of items joined with dots: `c:KEY` for a panel you closed and `o:KEY` for one you opened where the phone closes it at the start, for example `c:block.c:g3b5bde.o:settings`. A key is `rules`, `allow`, `block`, `settings` or `secrets`, or for a project group the letter `g` and six hex digits of a small hash of the project name, so no name of a project is in the cookie. A panel that you put back to its start state is dropped from the list. The cookie lasts one year, is `Path=/` and `SameSite=Strict`, is only ever set by the page when you fold a panel, and ksproxy never reads it. A browser that gives no cookie keeps the choice until the page is closed. Other programs of the machine that use `127.0.0.1` can see it; it holds nothing but these keys.

## The log table

The table on Overview, Logs and the screen of a target is the line of `ksproxy log`, column for column: Time, Kind, Name, Status, Duration and Command. A refused call shows its reason behind the command, as in the terminal. The Kind column has the icon of the kind and its short label (`pg`, `kube`, `fwd`); the tooltip is the full name (`postgres`, `kubernetes`, `port forward`). The icons are the page's own drawings, one for each kind; a label without one gets a plain box.

- **It stands still.** It has a fixed size. More records scroll inside it, below a header row that stays. Nothing moves or flashes when a record comes.
- **The whole line.** The page cuts no cell and writes no `…`. Kind, Status and Duration have a fixed width; Time, Name and Command are as wide as their longest text, on one line. The box scrolls sideways and down, and the header row stays on top both ways. On a phone the whole table scrolls sideways, with Time and Kind first. The page process sends the command up to 3,500 characters (a longer one ends in `…`, cut at a character); the click on a row reads the whole record.
- **New records come together,** at most once every 2 seconds. While you have scrolled down, or the pointer or the focus is in the table, they wait. The button counts them, for example `Resume, 12`.
- **Icons, not buttons with text.** The search is a field with a magnifier. The filters stand in one box with a funnel and hold three choices, Project, Name and Status, each with a chevron. **Pause** is two bars; while the table is paused or lines wait it is a play icon with their number, at the same width. Copy is the copy icon (and the word JSON beside it for the record as JSON). Every icon button has a name and a tooltip (`Pause`, `Resume, 12`, `Copy`, `Copy JSON`, `Search`, `Filter`), is at least 44 by 44 pixels, shows a focus outline and takes the colour of the text, light or dark.
- **Pause** holds the table still and counts what comes. **Resume** lets it in. On the screen of a target the header of the Logs panel is one row of 56 pixels, with the title at the left and the button at the right, both centred.
- **Search** is a search for plain text. The key `/` goes to it. A sign of a regular expression is only a sign. There is no Clear button: **Escape** in the field empties the search.
- **Filters** have the names of the columns: Project, Name and Status. The first choice of a filter is its name and means all: choose it to empty that filter. Each is the page's own dropdown (no native select): a button that shows the choice, and a list under it. **Arrow Down** or **Arrow Up** opens it, the arrows, **Home** and **End** move, **Enter** or **Space** chooses, **Escape** closes it, **Tab** leaves it, and letters jump to the option that begins with them (letters typed within half a second go together). A click on an option chooses it, and a click outside closes the list.
- **Pages, 100 lines each,** stand under every table (Overview, Logs and the screen of a target): an icon button for the previous page, the dropdown `Page 2`, an icon button for the next page, and at the right the range, such as `101–200 of 250`. Page 1 is the newest: the rows are always sorted by the time of the line, the newest first (a line that came later first among the same time), and a line with no usable time goes after all the others. A line that is not from today shows its day before the time, as Since does on Secrets (`16 Dec 23:58:07`, and `16 Dec 2025 23:58:07` when it is not this year), so a list that crosses midnight does not read 00:12, 00:05, 23:58 with no date; the time in the head of the popup says the same. A line of today shows only `hh:mm:ss`. The total is the lines this tab holds so far. The next button on the last page held reads older lines from the log file; when no older line exists it is off. While you are on page 1, new lines come as before. While you are on page 2 or later the rows do not move: the new lines are only counted, in a small pill on the dropdown, `+12`, whose tooltip says `12 new lines are on page 1`, and the total grows. Page 1 shows them. The search and the filters apply to all the lines held and then give pages; a change of either goes back to page 1.
- **A click on a row** opens its detail in a popup, on every screen that has the table (Overview, Logs and the screen of a target) and for every kind of line: a call, OPENING, UP, READY, DOWN, WARN, STARTED. The popup is a dialog of the browser: it is as wide as 960 pixels or 92% of the screen, at most 85% of the height, the long text scrolls inside it, and on a phone it fills the screen. The page behind it keeps its place and the table does not move (new lines wait until it closes). Its head shows the status in its colour, the duration, the time and a close button (the X). Then come the kind icon, the kind and the name. The dark block holds only the command, wrapped, with two icon buttons at its right edge, one above the other. The upper one is **Pretty format** (an icon of lines of text); it is on when the popup first opens, and the command is laid out: SQL (postgres, mysql, sqlite) by clause, and JSON bodies (http, elasticsearch, mongodb) indented. Only white space changes, and never inside a string, a quoted name or a comment. A click turns it off and shows the command as it was run; the button keeps its name and tells its state with `aria-pressed`. The choice stays while the page is open (for other lines and other screens) and is forgotten when the page is loaded again. The button is not shown when there is nothing to lay out (other kinds, or a command that is already laid out). The table row always shows the line as it was logged. The copy icon (**Copy what is shown**) copies exactly the text in the block. Below it, one line each: the rule, the size (`out 37B, err 0B`), the reason, the reviewer and where it came from; and the button JSON, which copies the record as JSON, with the command as it was run. The popup shows the cells of the line at once, and the whole record when it is read; a line that the server has no record of shows its cells, never nothing. **Enter** or **Space** on a focused row opens it too. It closes with **Escape**, with the X, or with a click on the dark area outside it; the focus goes back to the row. While it is open, **Tab** stays inside it.

The page process keeps the last 2,000 lines, and a tab keeps up to 4,000 rows. Older lines are read again from the log file by the next page.

## The test route

The page can ask `start` how a rule decides an input, without running anything: `POST /api/test`. It is the one route of the page server that is not GET. The page process checks the request, sends `start` one line on its standard output, and gives back `start`'s answer. `start` decides on the very target object that a real call of that target is decided on (the record of the open target: the one `ksproxy mcp` reads back from the session file for ssh, kubernetes and local, and the one of the call service for a brokered kind), with the kind's own decide and the same environment as a brokered call (start's; `ksproxy mcp` may have another `HOME`, which can change a local or kubernetes verdict).

A test never writes an audit entry (so it is in no count, lane or log line), never runs a program, never asks the reviewer, never changes a rule and only reads the rules history.

**The request.** `POST /api/test` with:

- the same `Host` and `Origin` checks as every route, and an `Origin` that must be there (403 `{"error":"not allowed"}` else);
- `Authorization: Bearer KEY` (401 `{"error":"key needed"}` else);
- `Content-Type: application/json` (415 else) and a body of at most 4,096 bytes (413, and the connection is closed after the answer);
- a body that is one of these objects, with exactly these fields. `project` is a name of the page (`default` for the default project), `kind` the label of the page (`ssh`, `kube`, `loc`, `cmd`, `http`, `pg`, `my`, `sqlt`, ...), `name` the target:
  - `{"mode":"try","project","kind","name","input"}`: decide `input` now. `input` is a text (a command, a statement), a list of texts (kubernetes), or an object (`{"method","path","query"?,"body"?}` of http). At most 1,000 characters (a text's length, the words of a list joined by spaces, an object as JSON).
  - `{"mode":"line","project","at"}`: the line of the log at `at` (device:inode:offset, as `/api/record` takes it), decided again and compared with what the line says.
  - `{"mode":"examples","project","kind","name"}`: inputs made from the target's own rules.

One test is with `start` at a time, at most 4 wait behind it, and at most 5 are taken in a second; more get 429 `busy`. A test with no answer within 2 seconds gets 503 `timeout`. `start` takes at most 5 tests a second too.

**The answer of try and line** (200), built field by field:

```json
{"ok":true,"verdict":"allowed","ruleAt":"allow[1]","rule":"cat *","by":"allow","reason":null,
 "marks":[{"from":0,"to":3,"role":"match"},{"from":4,"to":14,"role":"wild"}],"why":null,"text":"cat /etc/hosts","ts":null}
```

- `verdict`: `allowed`, `refused`, or `reviewer` (try only: the refusal goes to the reviewer of a target with review on; the reviewer is not asked).
- `ruleAt`: the rule that decided, in the form of the log: `allow[N]`, `block[N]`, `check allow[N]`, `check`, `any`, `programs`, `none`, `reader`, `review` (line only), or null. `by` is its word: `allow`, `block`, `check`, `any`, `programs`, `none`, `reader`, `review`, or null.
- `rule`: the text of that rule, or null. For try it is the target's own list; for a line it comes from the rules history of the project, by the line's `rulesVersion`, and `ts` is the time of that record (the first start that saw those rules). A version that the history does not have gives the index alone (`rule` null).
- `reason`: for a refusal, the kind's own text of the refusal, with control characters written out and cut at 500 characters; `goes to the reviewer` for `reviewer`; `the check could not be made` when the decision failed; `refused: the reason names a setting of this target, so it is not shown here` when the text holds a value of the target that the page never shows. null when allowed. For a line, only when it was decided again and agrees.
- `marks`: the places that decided, `{from, to, role, g?}` in UTF-16 units of `text`; `role` is `match` (a word the rule names), `wild` (taken by `*`, `...` or a pattern), `group` (a group of a regex rule, `g` its number), `block` (matched by the block rule) or `refuse` (the word or character refused). At most 32. null when there are none to give.
- `why`: null, or why `marks` is null: `kind` (this kind has no marks: redis, mongodb, kafka, mcp, elasticsearch, rabbitmq), `old` (the line has no `rulesVersion`; it is not decided again), `closed` (the target is not open in this start), `clipped` (the log keeps only part of this call: a command of 2,000 characters that ends in `…`, 50 arguments or an argument of 500 that ends in `…`, an http request with a query or a body, or a method or path at its clip), `differs` (deciding it again now gives another rule or outcome, or the target's rules are not the line's).
- `text`: the input as the log shows it, the text that `marks` point into; null without marks.
- `ts`: the time of the history record, for a line; else null.

For a line, `verdict` and `ruleAt` are the line's, and the marks come only when deciding it again on the same target agrees with the line: the same rules version, the same `ruleAt`, the same outcome (a line the reviewer approved agrees with a refusal that goes to the reviewer).

**The answer of examples** (200): `{"ok":true,"examples":{"allowed":[...],"refused":[...]}}`, each at most 3 of `{"input","ruleAt","rule"}`, `input` in the form that try takes. They are made from the target's own rules and each is decided as a call would be; one is kept only when the decision is what its list says (allowed by an allow rule; refused by a block rule, a check or no rule, not sent to the reviewer). Allowed: the simplest input of each word rule of `allow` (a `*` as `x`, `\*` as `*`, `...` left out; http `METHOD /path`, a `*` method as GET, `+body` as an empty body; SQL the rule as a statement, a hole as `0`). Refused: the simplest input of each block rule, then forms a target should refuse (a shell tail `; id` and `| sh`; kubernetes `delete` and `exec`; http `DELETE` and a `/..` path; SQL `drop table x` and a `; delete from x` tail), then an input of no rule. Regex rules give none. At most 12 decisions for each list, and none after the first second. Only for ssh, local, command, kubernetes, http, postgres, mysql and sqlite.

**A failure** is `{"ok":false,"code","error"}` with a fixed text: `bad_request` 400 (not a test, a field missing or extra, a wrong type, a place that is no call), `too_large` 413, `busy` 429, `timeout` 503, `unknown_target` 404 (a project or target that this start does not run), `closed` 409 (the target is not open), `unsupported` 422 (examples for a kind without them). No answer holds a host, port, user, database, URL, folder, program, tunnel, jump, a value of the environment or the text of an error.

**Between the page and `start`** the page writes one line per test, `{"test":{"id","mode","project","kind","name","input","logged"}}`: `kind` is the kind key, `input` null for examples, `logged` (`{"decision","ruleAt","rulesVersion"}`, from the log line that the page process read) only for a line. `start` takes no other line from the page: one with another field, a missing one or a wrong type is dropped and counted. It answers `{"tested":{"id","answer"}}`.

## What is not on the page

- **No connection of a target.** No host, port, address, URL, user, database, folder, file, program, tunnel or jump. The description of the target stands in its place. The page shows it as the owner wrote it, so a host written in a description shows too: keep hosts out of descriptions.
- **No secret value,** never, also not a hint of one. Only names, sources and dates.
- **Reasons only in the log table.** Overview and Targets show the word of a state and its time. A reason can name a host, so it stands only in the log table (Overview, Logs, a target).
- **The warnings of `ksproxy check` are not on it.**
- **Ports of a separate `ksproxy portforward`** show only through their log lines (`OPEN`, `CLOSED`).
- **No reviewer.** The page does not show the settings of the reviewer: which model reviews, or with what key. Its log lines are shown.
- **The one case where paths go to the page:** the paths of `node` and of `ksproxy`. The `paths` line goes in the first picture to every tab, and the browser keeps it; only the showing of them on the Agents screen depends on the switch Full paths. See [SECURITY.md](../SECURITY.md#what-the-web-page-changes).

## How it stays light and apart

- **A process of its own.** `start` begins it and ends it with `SIGKILL`, and never waits for it, but for the first 5 seconds at most to get its address. A call never waits for the page.
- **An error of the page is never an error of `start`.** A page that dies, hangs or is stopped does not change a call, a log or an exit code. When `start` itself is killed, the pipe between them closes and the page ends.
- **No effect on calls.** The page reads the files that `start` and `ksproxy mcp` write anyway. `start` sends it a few small lines: project names, secret names with source and date, the word that a stop was asked, and the answers of the test route. It sends no value. The page sends `start` only the tests of the test route, one at a time and at most 5 a second; a test decides and returns, and writes nothing.
- **Without an open tab it reads nothing.** It reads the logs and sessions only while at least one tab is open. At most 4 tabs are served; a fifth gets `too many tabs`.
- **Little memory.** The process has a limit of 64 MiB for its heap and a low priority, and it keeps the last 2,000 lines or 8 MB for all projects, whichever is less.
- **It may do little.** It runs with Node's permission switch. It reads only the named folders (the code of ksproxy, the inventories, the sessions and the logs), and it cannot write a file or start a program. Without the switch it does not start.
- **Nothing from the internet.** The page is plain files: no package, no build and no outside script, font or picture.

## Safety

- **Only `127.0.0.1`.** The page listens on no other address.
- **A key for each start.** It is 32 random bytes in hex. The browser keeps it for that tab and sends it in a header. The key is in no cookie. The page sets two cookies: `ksproxy-theme`, only when you choose Light or Dark (see Theme below), which holds that word and nothing else, and `ksproxy-panels`, only when you fold a panel (see Folding panels), which holds the names of the panels and a hash of each project name.
- **Host and Origin are checked.** A request with another `Host`, or from the page of another site, gets 403. Another method than GET gets 405, but POST on `/api/test` (the test route), which must carry an `Origin`, the key, a JSON type and at most 4 KB, and only reads.
- **The text of an agent is only text.** A command, a name or a reason can hold HTML. The page sets every text as text and never parses it, and its headers (a content security policy with `default-src 'none'`) forbid any other script or style.
- **The look is Pico CSS,** a style sheet that is a file of the package (`src/web/page/vendor/pico.min.css`, version 2.1.1, MIT licence, with its licence text next to it in `PICO-LICENSE.txt`). It is served as one more fixed file of the page, loads nothing, and has no `data:` images, because the headers allow none. The page process serves no other file of that folder.
- **The key can be seen** in your terminal and in the history of your browser. See [SECURITY.md](../SECURITY.md#what-the-web-page-changes) for the rest.

## Limits

The page does not show:

- the agents on this machine that are connected now (an agent on this machine has no name in the log);
- the results of `ksproxy doctor`;
- the certificate of `--listen`;
- the end date of a CA file.

It has no button that reconnects, stops or changes anything. Use the commands for that ([RECONNECT.md](RECONNECT.md), [INTERACTIVE.md](INTERACTIVE.md)). It needs a browser on the same machine as `start`.
