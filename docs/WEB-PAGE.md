# The web page: `ksproxy start --view`

```
ksproxy start --all-projects --all --view
```

`--view` gives you a page in your browser: projects, targets, logs as they grow, secrets by name, and the text that connects an agent. It only shows and copies; it has no button that acts. This page says how to open it, what it shows, what it never shows and how it stays safe.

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

> [!IMPORTANT]
> The page shows no host, port or other connection of a target, and no secret value, never, also not a hint of one. Only names, sources and dates. See [What is not on the page](#what-is-not-on-the-page).

## How to open it

1. Add `--view` to `ksproxy start`. It works with every other option, such as `--all-projects`, `--extra-ca-file` and `--log-format json`:

   ```text
   $ ksproxy start --all-projects --all --view
   Web page: http://127.0.0.1:52144/#k=4fa9...   (only on this machine, ends with this start)
   ```

2. Copy the address into your browser. The line comes on standard error, before the picker and the first question.

- **Only on this machine.** The page listens on `127.0.0.1`, on a free port.
- **The key is the part after `#`.** It is new for each start. Without it the page shows no data.
- **It ends with this start.** When `start` ends, the page ends. Run `start` again and open the new address.
- **It needs a terminal.** When standard error is no terminal, `start` says `--view needs a terminal` and ends with exit code 1, since the address would stand in a file.

<details>
<summary>Other commands with `--view`</summary>

| Typed | Answer |
| --- | --- |
| `ksproxy start ... --view` | The line above, then the usual start. |
| `ksproxy start --view=anything` | The error of an unknown option, exit code 2. |
| `ksproxy doctor --view` | The error of an unknown option, exit code 2. |
| `ksproxy portforward --view` | `--view is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards`, exit code 2. |

</details>

> [!NOTE]
> When the page cannot start, or says nothing for 5 seconds, `start` prints `WARN the web page could not start: REASON` and goes on. When the page ends by itself, it prints `WARN the web page has ended` and goes on. It does not start the page again.

<details>
<summary>When `start` ends before you close the tab</summary>

When `start` ends by itself (an error, or nothing was opened), the tab says it has no connection and keeps trying; the page ends with `start`.

</details>

## The six screens

| Screen | Shows | Actions |
| --- | --- | --- |
| Overview | What needs you (a target that is down or skipped, a missing secret, a token that ends soon); the projects with their targets and state word; the lanes under `Last 10 minutes`; the logs; port forwards and the listener with its clients. | Click a target name to open its screen; click a log row for its detail. |
| Targets | A list of targets (search, project groups, port forwards as a group of their own); for the chosen target its rules, settings and secret links, its state and since when, calls for each hour and logs. | Fold panels; test a rule; switch Settings between Table and JSON; open denied calls in Logs. |
| Logs | Calls for each minute, the log table. | Search, filters, Pause and Resume, pages. |
| Secrets | Names of secrets, which target uses each, where each comes from (variable, command, store or question), since when, and whether it is set, missing or not used. | Search; filters State and Project; open a secret for the commands to set, reconnect and forget it (each with a copy icon). |
| Agents | The text to connect an agent, and a table of the agents over the network. | Choose Program, Machine and Projects; switch Full paths; copy the text. |
| Commands | Every command and option of `ksproxy --help`. See [Commands](#commands). | Filter; copy a syntax or an example. |

<details>
<summary>Words, layout rules and counts</summary>

- **Settings and rules.** A target shows its `description`, `maxOutputKiB`, the name of its port forward, and a few settings of its kind: the scheme of a URL as `tls` (`https` or `http`), `readOnly`, `writes`, and where each secret comes from (such as `secret NAME`, `env NAME`, `file (password)`, `bash (password)`, or the variable's name of an old field), a plain value as `set`. A setting that has its default is left out. Never a field of a connection, never a credential, and no field that a later version adds. The rules are shown whole, as the agent sees them.
- **A project** has one word for its session:

  | Word | Means |
  | --- | --- |
  | `running here` | This `start` runs it. |
  | `running elsewhere` | A session of another terminal. |
  | `running, takes no requests` | The process lives, but its control socket does not answer. |
  | `opening elsewhere` | Another terminal writes `OPENING` and no `READY` yet. |
  | `closing` | After a `CLOSING` line. |
  | `stopped` | No session. |

  The state of a target comes from `session.json` and from the `target_*` lines of the log. The page runs no `ps`: a process id that another program took over reads as `running, takes no requests`.
- For a project that another terminal runs, the page does not know the source and date of a secret: it says `not known here`.
- **No narrow right column.** On every screen the main area has the full width. On a phone, Overview shows the projects, then the lanes and the log, then the port forwards and the listener; Targets shows the list, then the target, its calls and its log, then the rules and the settings.
- **Headings with counts.** A count is a number with its noun, such as `114 calls`, in the muted colour, on the line of the heading. A count above 0 that needs care (`denied`, `down`, `missing`) is in colour; 0 never is. Logs, Overview and Agents have no counts. Commands counts the commands that match its filter.

</details>

<details>
<summary>Overview: exact layout</summary>

The left column holds the projects, each in two lines of a grid of the same height: the name (cut with an ellipsis, the whole name is the tooltip) and `5 targets` at the right, then a dot for each target (tooltip `name state`) and the state word (`running here`, `opening elsewhere`, `stopped`) at the right, muted; then the port forwards and the listener with its clients when there is one. The main area, at full width, holds the lanes under the heading `Last 10 minutes` and the logs. The lanes are grouped by project: the project once as a small heading with a hairline above (not the first), then one row for each target with only its name (the tooltip says `project/name`; the name is a link to its screen), its chart, its denied calls and its calls, the two counts right-aligned in columns of 5 digits. A target with no call in the 10 minutes is one thin 44 px row with a line in place of the chart.

</details>

<details>
<summary>Targets: exact layout, rules and links</summary>

The left column holds the search, the list of the targets and, under it, the rules (each with the calls it allowed or denied), the settings and the secret links of the chosen target. A row of the list has the columns dot, name (cut with an ellipsis, the tooltip is the name) and kind icon with its label in a column of 64 px of its own, so that every icon starts at the same place; it has no count of calls (the calls are in the heading, the lanes, the chart of the target and the rules). A project heading is a button (chevron, its name cut with an ellipsis, `3 targets` at the right) with a hairline under it; every row is at least 44 px high with one hairline under it and no gap.

The rules are two blocks, **Allow** and **Block**, each with its number of rules: every rule is shown whole (it wraps, never an ellipsis, in the mono font) as a button, with its parts marked inside its text (`*` one word and a closing `...` in blue, a `regex(...)` rule in its own colour); an `allow` list that is `any` shows the line `Everything is allowed`. There are no counts of calls and no bars. Pressing a rule opens [the test of a rule](#folding-panels). Under Block two links without numbers, `No rule` (the call was refused because no rule of the file allows it, or the list is empty) and `ksproxy check` (a check of ksproxy itself: a shell trick, a closed flag, a write on a read-only target, or a word that no rule names), open Logs with the filters Project, Name and Status set to the denied calls of that target (the search of the logs is emptied, page 1); the full explanation is the tooltip. Every panel of the left column [folds](#folding-panels).

The main area, at full width, holds the target: name, kind, state and since when, its description, calls for each hour and its logs. The heading says `● 6 UP  ○ 1 DOWN`, `3 projects`, `114 calls` and `13 denied`.

</details>

<details>
<summary>Secrets: exact texts</summary>

The search looks in name, target, project and source; the filters State and Project stand in one box with a funnel, and there is no Clear button. Since is in your local time, such as `15 Dec 14:03`, with the year only when it is not this year; the whole time is the tooltip. The heading says `3 secrets` and, when some are missing, `1 missing` in red. On a phone (480 px or less) each secret is two lines, with no sideways scroll: its name and state, then its source and since, in the muted colour; Used by is in the panel that opens with a click on the secret.

- **What is listed.** The names of `secret` and `env` sources, and of old fields. A `file` or `bash` source has no name.
- **`missing`.** It comes from a log line of a secret or variable that is not set: `secrets NAME is not set`, `env NAME is not set`, or `NAME is not set` for an old field.

</details>

### Settings: Table and JSON

The header of the Settings panel of a target has a switch `Table` | `JSON` and, in JSON mode only, a copy icon `Copy JSON`. `JSON` shows the entry of the target as written in the inventory, with every value that is not shown as `[hidden]`; the server does the hiding, so a hidden value never reaches the page. The copy icon copies exactly the text shown, `[hidden]` in place.

What the JSON view shows is an allow-list. It shows the `name`, the rules (`allow` and `block`) whole, as the table does (`allow` `any` stays `any`), and each field that the table shows, as it is written: a description, a limit, `readOnly`, `writes` and `tls` of a database, `ping` and `pingEvery` of a `command` target, the name of a port forward, and, of the old fields, the name of a variable (`passwordEnv`, `userEnv`, `uriEnv`, `tokenEnv`, the `Env` names of `auth`, a `{"fromEnv": NAME}` of an environment). Under `credentials`, and in a source object in `env`, `from` shows, and the name of a `secret` or `env` source. A path, the line of `bash` and a plain text show as `[hidden]`.

Every other key is still there, with the value `[hidden]`: the host, port, user, database, URL (not even its scheme, which the table gives as `tls`), folder, file, program, tunnel, jumps, options, headers, init commands, key files, a plain value of an environment, the review, and every field that a later version adds. A key that holds an object keeps its own keys with `[hidden]` for each value, a list is one `[hidden]` (so its length does not show), and a value of the wrong type is `[hidden]` too. The entry of a file that is not valid shows its name only, as the table shows `set` for its fields.

> [!NOTE]
> Hiding keeps the connection out of the page and out of the clipboard, but the names of the keys are shown. A key that you name after a secret (the name of a header, say) is shown by its name.

<details>
<summary>Example of the JSON view for an ssh target `web1`</summary>

```json
{
  "name": "web1",
  "host": "[hidden]",
  "allow": ["uptime", "cat *"],
  "block": ["cat /etc/shadow"]
}
```

</details>

<details>
<summary>Settings JSON: the look and the size cap</summary>

The header is one row of 56 px: the title at the left, and at the right the switch (two buttons of 44 px, `aria-pressed` tells which is on) and the copy icon. `Table` is the rows above. `JSON` is pretty JSON (2 spaces) in the dark code block of the popup: keys muted, text values green, and every value that is not shown as the text `[hidden]` in italic with a dotted underline, with a legend under it, `"[hidden]" = not shown`. The choice is one for the page (not for each target) and stays while the page is open. The size is capped: at most 1,000 keys, 6 levels and 32 KiB for a text.

</details>

### Secrets and Agents

- **A value never reaches the page.** A secret that you open shows the commands to set it, to reconnect its target and to forget it.
- **The page never has the token.** The text for another machine holds the word `TOKEN`.
- **Full paths** is a switch (it shows on or off) that puts the path of `ksproxy` into the text, so that it needs no `PATH`.

<details>
<summary>Agents: the choices and the network table</summary>

- **Agents has three choices:** Program (Claude Code or JSON), Machine (this one or another) and Projects. Under them stands the text to copy, the same that `ksproxy mcp-template` prints.
- **Network table.** It shows each address of `ksproxy expose` with its program, state, last call, calls and projects. A wrong token shows as the state `wrong token`. A project that no `expose` serves shows as `default not listening`.
- Each project in the choice has a dot: filled when the project runs in this `start`, empty when it does not.

</details>

## Commands

The Commands screen (`#/commands`, the last entry of the menu, with a terminal icon beside its word) is a read-only help in the page. It lists every command and option that `ksproxy --help` lists, and the heading says `26 commands`.

<details>
<summary>The groups of commands</summary>

| Group | Entries |
| --- | --- |
| Set up | `init` |
| Run | `start`, `doctor`, `portforward`, `status`, `list`, `reconnect`, `check` |
| Log | `log` |
| Agents | `mcp`, `mcp-template` |
| Network | `expose`, `token`, `token revoke` |
| Secrets | `secrets`, `secrets set`, `secrets forget` |
| Global options | `--help`, `--version`, `--project` |

</details>

- **Copy, never run.** The syntax and each example have a copy icon (44 by 44 pixels). The page never runs anything.
- **Examples use only placeholder names:** `web1`, `db1` and the loopback address, never a host of yours.

<details>
<summary>Sections, filter and copy icons</summary>

- **One section for each command.** One plain sentence, the syntax on one line in a code block, the options with one sentence each, and one or two examples.
- **Copy, never run.** The syntax and each example have a copy icon (44 by 44 pixels, with a name and a tooltip). The text goes to your clipboard; the page never runs anything.
- **The filter.** The field at the top narrows the list as you type. It looks in the name, the syntax, the flags and the text of each command, as plain text in any case (a sign such as `.` or `*` is only a sign). The heading counts what is left (`3 commands`); when nothing is left the screen says `No commands`. The key `/` goes to the field and Escape empties it.
- **Examples use only placeholder names:** `web1`, `db1` and the loopback address, never a host of yours.

</details>

<details>
<summary>Details of the Commands screen</summary>

An option sentence that is the same word for word as one shown before it on the screen is shown once, at its first place: the options after it show only their flag (13 repeats on the whole screen). The page itself opens with `start --view`. The kind flags of `start` (`--ssh`, `--kube`, `--pg` and the rest) stand in one small table with the icon of each kind; `check` has the same table with the names of the kinds. The two `--log-format` entries list their fields (`{time}`, `{date}`, `{kind}`, `{project}`, `{target}`, `{name}`, `{status}`, `{duration}`, `{command}`) and the word `json`.

The text of the screen lives in `src/web/page/commands.js`. A test compares it with the help text of `test/golden/usage.txt`, the kind flags with the kinds of `src/kinds`, and the log fields with `src/log/log-format.js`, so that a command that the help gains or loses has to change there too.

</details>

## Theme

The button at the right of the top bar has three states, and a click goes to the next one:

| State | Icon | Meaning |
| --- | --- | --- |
| System | monitor | The page follows the light or dark setting of your system (the default). |
| Light | sun | Light. |
| Dark | moon | Dark. |

- **A cookie keeps it.** `ksproxy-theme` holds `light` or `dark` (System removes it); ksproxy never reads it.

<details>
<summary>The cookie and the flash</summary>

- **A cookie keeps it.** `ksproxy-theme` holds the word `light` or `dark` (System removes it). The address has a new port at each start, so a storage of the page would forget it; a cookie ignores the port. It lasts one year, is `SameSite=Strict`, and ksproxy never reads it.
- **No flash.** A script file in the head (`theme-init.js`, not inline, so the headers stay as they are) sets the theme before the first draw.

</details>

> [!NOTE]
> Other programs of the machine that use `127.0.0.1` can see the cookie; it holds nothing but the theme.

<details>
<summary>The top bar on a phone</summary>

On a phone (480 px or less) the top bar is a grid: the name at the left and the theme button at the right on the first row, and the menu under them in two rows of three, with every entry at least 44 pixels high (six entries do not fit in one row at 375 px). Light and Dark set `data-theme` on the page, which Pico and our colours follow.

</details>

## Folding panels

Each panel of the left column of Targets folds by its heading, which is one button: a chevron (down when open, right when closed), the title, and a count where there is one (`3 targets` for a project group).

Everything starts open, except that on a phone (480 px or less) Settings and Secrets start closed. What you choose beats that start.

<details>
<summary>The panels, the heading and the keyboard</summary>

| Panel | Folds | Starts |
| --- | --- | --- |
| Project group of the list | yes | open |
| Rules (Allow and Block inside it fold by their own headings) | yes | open |
| Settings | yes | open; closed on a phone (480 px or less) |
| Secrets | yes | open; closed on a phone |
| Search box | never | always shown |

A heading is at least 44 px high, works with the keyboard (Enter or Space), has a visible focus, and says its state with `aria-expanded` and the part it folds with `aria-controls`.

</details>

- **A cookie keeps it.** `ksproxy-panels` is only ever set by the page when you fold a panel; ksproxy never reads it. No name of a project is in the cookie: a project group is the letter `g` and six hex digits of a small hash of the name.

> [!NOTE]
> Other programs of the machine that use `127.0.0.1` can see the cookie; it holds nothing but these keys.

<details>
<summary>The cookie: lifetime and project names</summary>

- It lasts one year, is `Path=/` and `SameSite=Strict`. A browser that gives no cookie keeps the choice until the page is closed.
- No project name is in it: a project group is the letter `g` and six hex digits of a small hash of the name.

</details>

<details>
<summary>The cookie format</summary>

Example: you closed Block and a project group, and opened Settings on a phone:

```text
ksproxy-panels=c:block.c:g3b5bde.o:settings
```

It holds a list of items joined with dots: `c:KEY` for a panel you closed and `o:KEY` for one you opened where the phone closes it at the start. A key is `rules`, `allow`, `block`, `settings` or `secrets`, or for a project group the letter `g` and six hex digits. A panel that you put back to its start state is dropped from the list.

</details>

### The test of a rule

A click on a rule of the Rules panel (Targets) opens a popup, a dialog of the browser like the one of a line, with the test of that target. It runs only for ssh, local, command, kubernetes, http, postgres, mysql, oracle, cassandra, sqlite, redis, kafka and mssql. The rules of elasticsearch, rabbitmq, mongodb and mcp targets, whose input is not a line of text, are plain text with no button, and their log lines have no `Test this`.

1. Type in the monospace field (at most 1,000 characters; a counter such as `912 / 1000` shows from 900). It is labelled `Command`, `Query` or `Request` by the kind, and empty at first, with the examples under it.
2. After 80 ms without a key the page asks `start` (`POST /api/test`, mode `try`, with the kind label of the page and the target's name; one request at a time, and an answer for a text that has changed since is not shown).
3. Read the answer: a pill (`Allowed`, `Refused` or `Reviewer`; the word and the icon say it, not the colour alone), a tag for the place that decided (`allow[2]`, `block[0]`, `no rule`, `ksproxy check`, `reviewer`), the reason of a `ksproxy check` (the only reason shown) and the input with its marks.
4. Close with **Escape**, the X or a click on the dark area; the focus goes back to the rule.

- **Examples.** Three allowed and three refused inputs from the target's own rules; a click on a chip fills the field and tests it at once.
- **Unavailable.** A test that is busy or late (429, 503) is tried once more after a second, then the muted word `Unavailable` stands in place of the answer. Any other failure says the same word; the text of the server is never shown.

<details>
<summary>Examples and the kinds</summary>

- **Kinds.** For kubernetes the field is split on spaces (an argument that holds a space is tested as several). For http it reads `METHOD /path[?query]` and `+body`, the query going to the query of the request.
- The examples come with mode `examples`, once when the popup opens. A kind with none shows none.

</details>

<details>
<summary>The marks and the deciding rule</summary>

The input is drawn from the `text` of the answer: a green underline for what matched (a word, a wildcard), a red underline for what a block rule matched, a red box for what was refused, and, inside a group of a regex rule, the colour of its number on a tinted ground (six colours, then again). The deciding rule stands under the input, whole, in the parts of the panel. When the popup was opened from a rule and another rule decided, one short line at the top names the one that did, such as `allow[0] decides`, and the rule you pressed stands under the input; when it decided, there is no line. A kind with no marks (redis, kafka) shows an info icon of 44 px named `Kind has no marks` (its tooltip and name only; a click shows nothing more).

</details>

### Test this

The popup of a log line that has the version of its rules (`rulesVersion`; every line since the rules history) has a flask icon button, `Test this`, in its head. It opens the same test on top of the popup, with the command of the line in the field, tested at once.

<details>
<summary>Escape and older lines</summary>

**Escape** closes only the test; the next one closes the line, and the focus goes back each time. A line from before has no flask, no rule line and no request.

</details>

### The rule of a line

Under the reason, a muted line says which rule decided the line and since when those rules are in force, such as `allow[3] · 17 Dec 14:02` (in your local time; with no time, the place alone).

<details>
<summary>The marks of a line, and when there are none</summary>

The popup asks the test route for the line (mode `line`) when it opens. When deciding the line again agrees with it, the marks are drawn on the command in the dark block, as it was run, and the Pretty button is not shown (laying the text out would move the marks).

The command is as before, and an info icon of 44 px sits beside the rule line with the reason as its name and tooltip only: `Not highlighted: the result differs now`, `Not highlighted: only part is logged`, `Not highlighted: web1 is not open in this start` (with the name of the target) or `Kind has no marks`. Only the last of the target that is not open is also a line, `web1 is not open in this start`, under the rule line. An answer that comes after the popup was closed or another line was opened is ignored.

</details>

See [The test route](#the-test-route) for the request behind these popups.

## The log table

The table on Overview, Logs and the screen of a target is the line of `ksproxy log`, column for column: Time, Kind, Name, Status, Duration and Command. A refused call shows its reason behind the command, as in the terminal.

A text that names the first server of a tunnel, the server of plain http or the host of a certificate shows without the name, such as `the shared connection of its tunnel does not answer`, also for a line that an older version wrote. An `OPENING` line has no text. `ksproxy log` shows each line as it was written.

<details>
<summary>The Kind column</summary>

The Kind column has the icon of the kind and its short label (`pg`, `kube`, `fwd`); the tooltip is the full name (`postgres`, `kubernetes`, `port forward`). The icons are the page's own drawings, one for each kind; a label without one gets a plain box.

</details>

| Control | Does |
| --- | --- |
| Search (magnifier) | Plain text; `/` goes to it; **Escape** in the field empties it. A sign of a regular expression is only a sign. No Clear button. |
| Filters (funnel) | Project, Name and Status. The first choice of each is its name and means all: choose it to empty that filter. |
| Pause / Resume | Pause holds the table still and counts what comes; Resume lets it in, for example `Resume, 12`. |
| Pages | 100 lines each: previous icon, dropdown `Page 2`, next icon, and the range at the right, such as `101–200 of 250`. |
| Click on a row | Opens its detail in a popup (Enter or Space on a focused row too). |
| Copy / Copy JSON | Copies the text shown / the record as JSON. |

<details>
<summary>How the table behaves</summary>

- **It stands still.** It has a fixed size. More records scroll inside it, below a header row that stays. Nothing moves or flashes when a record comes.
- **The whole line.** The page cuts no cell and writes no `…`. The page process sends the command up to 3,500 characters (a longer one ends in `…`, cut at a character); the click on a row reads the whole record.
- **New records come together,** at most once every 2 seconds. While you have scrolled down, or the pointer or the focus is in the table, they wait.
- **Newest first.** Page 1 is the newest: rows are always sorted by the time of the line, the newest first. The search and the filters apply to all the lines held, then give pages; a change of either goes back to page 1.
- **Memory.** The page process keeps the last 2,000 lines, and a tab keeps up to 4,000 rows. Older lines are read again from the log file by the next page.

</details>

> [!TIP]
> To see why a target refused calls, press `No rule` or `ksproxy check` under Block in Targets: Logs opens with the filters set to the denied calls of that target.

<details>
<summary>Table layout, icons and keys</summary>

Kind, Status and Duration have a fixed width; Time, Name and Command are as wide as their longest text, on one line. The box scrolls sideways and down, and the header row stays on top both ways. On a phone the whole table scrolls sideways, with Time and Kind first.

The button counts waiting records, for example `Resume, 12`. Icons, not buttons with text: the search is a field with a magnifier; the filters stand in one box with a funnel and hold three choices, each with a chevron. **Pause** is two bars; while the table is paused or lines wait it is a play icon with their number, at the same width. Copy is the copy icon (and the word JSON beside it for the record as JSON). Every icon button has a name and a tooltip (`Pause`, `Resume, 12`, `Copy`, `Copy JSON`, `Search`, `Filter`), is at least 44 by 44 pixels, shows a focus outline and takes the colour of the text, light or dark. On the screen of a target the header of the Logs panel is one row of 56 pixels, with the title at the left and the button at the right, both centred.

Each filter is the page's own dropdown (no native select): a button that shows the choice, and a list under it. **Arrow Down** or **Arrow Up** opens it, the arrows, **Home** and **End** move, **Enter** or **Space** chooses, **Escape** closes it, **Tab** leaves it, and letters jump to the option that begins with them (letters typed within half a second go together). A click on an option chooses it, and a click outside closes the list.

</details>

<details>
<summary>Pages and times in detail</summary>

Pages stand under every table (Overview, Logs and the screen of a target). A line that came later is first among the same time, and a line with no usable time goes after all the others. A line that is not from today shows its day before the time, as Since does on Secrets (`16 Dec 23:58:07`, and `16 Dec 2025 23:58:07` when it is not this year), so a list that crosses midnight does not read 00:12, 00:05, 23:58 with no date; the time in the head of the popup says the same. A line of today shows only `hh:mm:ss`. The total is the lines this tab holds so far. The next button on the last page held reads older lines from the log file; when no older line exists it is off. While you are on page 1, new lines come as before. While you are on page 2 or later the rows do not move: the new lines are only counted, in a small pill on the dropdown, `+12`, whose tooltip says `12 new lines are on page 1`, and the total grows. Page 1 shows them.

</details>

<details>
<summary>The popup of a row</summary>

It opens on every screen that has the table and for every kind of line: a call, OPENING, UP, READY, DOWN, WARN, STARTED. The popup is a dialog of the browser: it is as wide as 960 pixels or 92% of the screen, at most 85% of the height, the long text scrolls inside it, and on a phone it fills the screen. The page behind it keeps its place and the table does not move (new lines wait until it closes). Its head shows the status in its colour, the duration, the time and a close button (the X). Then come the kind icon, the kind and the name.

The dark block holds only the command, wrapped, with two icon buttons at its right edge, one above the other. The upper one is **Pretty format** (an icon of lines of text); it is on when the popup first opens, and the command is laid out: SQL (postgres, mysql, oracle, cassandra, sqlite, mssql) by clause, and JSON bodies (http, elasticsearch, mongodb) indented. Only white space changes, and never inside a string, a quoted name or a comment. A click turns it off and shows the command as it was run; the button keeps its name and tells its state with `aria-pressed`. The choice stays while the page is open (for other lines and other screens) and is forgotten when the page is loaded again. The button is not shown when there is nothing to lay out (other kinds, or a command that is already laid out). The table row always shows the line as it was logged. The copy icon (**Copy what is shown**) copies exactly the text in the block.

Below it, one line each: the rule, the size (`out 37B, err 0B`), the reason, the reviewer and where it came from; and the button JSON, which copies the record as JSON, with the command as it was run. The popup shows the cells of the line at once, and the whole record when it is read; a line that the server has no record of shows its cells, never nothing. It closes with **Escape**, with the X, or with a click on the dark area outside it; the focus goes back to the row. While it is open, **Tab** stays inside it.

</details>

## The test route

The page can ask `start` how a rule decides an input, without running anything: `POST /api/test`. It is the one route of the page server that is not GET. The page process checks the request, sends `start` one line on its standard output, and gives back `start`'s answer.

> [!IMPORTANT]
> A test never writes an audit entry (so it is in no count, lane or log line), never runs a program, never asks the reviewer, never changes a rule and only reads the rules history.

<details>
<summary>Which target object `start` decides on</summary>

`start` decides on the very target object that a real call of that target is decided on (the record of the open target: the one `ksproxy mcp` reads back from the session file for ssh, kubernetes and local, and the one of the call service for a brokered kind), with the kind's own decide and the same environment as a brokered call (start's; `ksproxy mcp` may have another `HOME`, which can change a local or kubernetes verdict).

</details>

### The request

`POST /api/test` must carry:

| Needs | Else |
| --- | --- |
| The same `Host` and `Origin` checks as every route, and an `Origin` that must be there | 403 `{"error":"not allowed"}` |
| `Authorization: Bearer KEY` | 401 `{"error":"key needed"}` |
| `Content-Type: application/json` | 415 |
| A body of at most 4,096 bytes (4 KB) | 413, and the connection is closed after the answer |
| A body that is exactly one of the three objects below | 400 `bad_request` |

<details>
<summary>The three bodies</summary>

`project` is a name of the page (`default` for the default project), `kind` the label of the page (`ssh`, `kube`, `loc`, `cmd`, `http`, `pg`, `my`, `sqlt`, ...), `name` the target.

| Mode | Body (exactly these fields) | Does |
| --- | --- | --- |
| `try` | `{"mode":"try","project","kind","name","input"}` | Decides `input` now. `input` is a text (a command, a statement), a list of texts (kubernetes), or an object (`{"method","path","query"?,"body"?}` of http). At most 1,000 characters (a text's length, the words of a list joined by spaces, an object as JSON). |
| `line` | `{"mode":"line","project","at"}` | The line of the log at `at` (device:inode:offset, as `/api/record` takes it), decided again and compared with what the line says. |
| `examples` | `{"mode":"examples","project","kind","name"}` | Inputs made from the target's own rules. |

</details>

**Limits.** One test is with `start` at a time, at most 4 wait behind it, and at most 5 are taken in a second; more get 429 `busy`. A test with no answer within 2 seconds gets 503 `timeout`. `start` takes at most 5 tests a second too.

Example, `try` (the page sends it with the key in the `Authorization` header and its own `Origin`; the body is):

```json
{"mode":"try","project":"default","kind":"ssh","name":"web1","input":"cat /etc/hosts"}
```

With a target `web1` that has `"allow": ["uptime", "cat *"]` and `"block": ["cat /etc/shadow"]`, the answer (200) is:

```json
{"ok":true,"verdict":"allowed","ruleAt":"allow[1]","rule":"cat *","by":"allow","reason":null,"marks":[{"from":0,"to":3,"role":"match"},{"from":4,"to":14,"role":"wild"}],"why":null,"text":"cat /etc/hosts","ts":null}
```

<details>
<summary>More answers: a block rule and the check</summary>

The same target and the input `cat /etc/shadow` give (200):

```json
{"ok":true,"verdict":"refused","ruleAt":"block[0]","rule":"cat /etc/shadow","by":"block","reason":"blocked for this target by the rule block[0]: cat /etc/shadow","marks":[{"from":0,"to":15,"role":"block"}],"why":null,"text":"cat /etc/shadow","ts":null}
```

And `ls; id` is refused by the check, with the refused character marked:

```json
{"ok":true,"verdict":"refused","ruleAt":"check","rule":null,"by":"check","reason":"character \";\" is not allowed: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)","marks":[{"from":2,"to":3,"role":"refuse"}],"why":null,"text":"ls; id","ts":null}
```

</details>

### The answer of try and line

The answer (200) is built field by field, as in the example above.

<details>
<summary>The fields of the answer, and a line</summary>

| Field | Holds |
| --- | --- |
| `verdict` | `allowed`, `refused`, or `reviewer` (try only: the refusal goes to the reviewer of a target with review on; the reviewer is not asked). |
| `ruleAt` | The rule that decided, in the form of the log: `allow[N]`, `block[N]`, `check allow[N]`, `check`, `any`, `programs`, `none`, `reader`, `review` (line only), or null. |
| `by` | Its word: `allow`, `block`, `check`, `any`, `programs`, `none`, `reader`, `review`, or null. |
| `rule` | The text of that rule, or null. For try it is the target's own list; for a line it comes from the rules history of the project, by the line's `rulesVersion`. A version that the history does not have gives the index alone (`rule` null). |
| `reason` | For a refusal, the kind's own text of the refusal, with control characters written out and cut at 500 characters. null when allowed. For a line, only when it was decided again and agrees. |
| `marks` | The places that decided, `{from, to, role, g?}` in UTF-16 units of `text`. At most 32. null when there are none to give. |
| `why` | null, or why `marks` is null: `kind`, `old`, `closed`, `clipped` or `differs`. |
| `text` | The input as the log shows it, the text that `marks` point into; null without marks. |
| `ts` | The time of the history record, for a line (the first start that saw those rules); else null. |

For a line, `verdict` and `ruleAt` are the line's, and the marks come only when deciding it again on the same target agrees with the line: the same rules version, the same `ruleAt`, the same outcome (a line the reviewer approved agrees with a refusal that goes to the reviewer).

</details>

<details>
<summary>The fixed texts of `reason`, the roles of `marks` and the values of `why`</summary>

`reason` is exactly one of: the kind's own text of the refusal; `goes to the reviewer` for `reviewer`; `the check could not be made` when the decision failed; `refused: the reason names a setting of this target, so it is not shown here` when the text holds a value of the target that the page never shows.

`role` of a mark is `match` (a word the rule names), `wild` (taken by `*`, `...` or a pattern), `group` (a group of a regex rule, `g` its number), `block` (matched by the block rule) or `refuse` (the word or character refused).

`why` is `kind` (this kind has no marks: redis, mongodb, kafka, mcp, elasticsearch, rabbitmq), `old` (the line has no `rulesVersion`; it is not decided again), `closed` (the target is not open in this start), `clipped` (the log keeps only part of this call: a command of 2,000 characters that ends in `…`, 50 arguments or an argument of 500 that ends in `…`, an http request with a query or a body, or a method or path at its clip), `differs` (deciding it again now gives another rule or outcome, or the target's rules are not the line's).

</details>

### The answer of examples

The answer (200) is `{"ok":true,"examples":{"allowed":[...],"refused":[...]}}`, each list at most 3 of `{"input","ruleAt","rule"}`, `input` in the form that try takes. Only for ssh, local, command, kubernetes, http, postgres, mysql, oracle, cassandra, sqlite and mssql.

<details>
<summary>Example: the examples of `web1`</summary>

For the target `web1` above, the body `{"mode":"examples","project":"default","kind":"ssh","name":"web1"}` gives:

```json
{"ok":true,"examples":{"allowed":[{"input":"uptime","ruleAt":"allow[0]","rule":"uptime"},{"input":"cat x","ruleAt":"allow[1]","rule":"cat *"}],"refused":[{"input":"cat /etc/shadow","ruleAt":"block[0]","rule":"cat /etc/shadow"},{"input":"uptime; id","ruleAt":"check","rule":null},{"input":"uptime | sh","ruleAt":"check","rule":null}]}}
```

</details>

<details>
<summary>How the examples are made</summary>

They are made from the target's own rules and each is decided as a call would be; one is kept only when the decision is what its list says (allowed by an allow rule; refused by a block rule, a check or no rule, not sent to the reviewer). Regex rules give none. At most 12 decisions for each list, and none after the first second.

Allowed: the simplest input of each word rule of `allow` (a `*` as `x`, `\*` as `*`, `...` left out; http `METHOD /path`, a `*` method as GET, `+body` as an empty body; SQL the rule as a statement, a hole as `0`). Refused: the simplest input of each block rule, then forms a target should refuse (a shell tail `; id` and `| sh`; kubernetes `delete` and `exec`; http `DELETE` and a `/..` path; SQL `drop table x` and a `; delete from x` tail), then an input of no rule.

</details>

### A failure

A failure is `{"ok":false,"code","error"}` with a fixed text, for example `{"ok":false,"code":"too_large","error":"the test is too large"}` for an input of 1,001 characters.

<details>
<summary>The codes, statuses and texts</summary>

| Code | Status | Error text | When |
| --- | --- | --- | --- |
| `bad_request` | 400 | `the test is not valid` | Not a test, a field missing or extra, a wrong type, a place that is no call. |
| `too_large` | 413 | `the test is too large` | The input is over 1,000 characters, or the body over 4,096 bytes. |
| `busy` | 429 | `a test is running; try again in a moment` | A test is running and 4 wait, or 5 were taken in a second. |
| `timeout` | 503 | `the test took too long` | No answer within 2 seconds. |
| `unknown_target` | 404 | `no such target in this start` | A project or target that this start does not run. |
| `closed` | 409 | `the target is not open` | The target is not open. |
| `unsupported` | 422 | `this test is not available for this target` | Examples for a kind without them. |

</details>

> [!IMPORTANT]
> No answer holds a host, port, user, database, URL, folder, program, tunnel, jump, a value of the environment or the text of an error. A `reason` that holds a value of the target that the page never shows is replaced by `refused: the reason names a setting of this target, so it is not shown here`.

### Between the page and `start`

The page writes one line per test. `start` takes no other line from the page: one with another field, a missing one or a wrong type is dropped and counted.

<details>
<summary>The lines between the page and `start`</summary>

The page writes `{"test":{"id","mode","project","kind","name","input","logged"}}`: `kind` is the kind key, `input` null for examples, `logged` (`{"decision","ruleAt","rulesVersion"}`, from the log line that the page process read) only for a line. `start` answers `{"tested":{"id","answer"}}`.

</details>

## What is not on the page

- **No connection of a target.** No host, port, address, URL, user, database, folder, file, program, tunnel or jump. The description of the target stands in its place.
- **No secret value,** never, also not a hint of one. Only names, sources and dates.
- **Reasons only in the log table.** Overview and Targets show the word of a state and its time. A reason can name a host, so it stands only in the log table (Overview, Logs, a target).
- **No warnings of `ksproxy check`.**
- **Ports of a separate `ksproxy portforward`** show only through their log lines (`OPEN`, `CLOSED`).
- **No reviewer settings.** The page does not show which model reviews, or with what key. Its log lines are shown.

> [!WARNING]
> The page shows a description as the owner wrote it, so a host written in a description shows too: keep hosts out of descriptions.

> [!NOTE]
> The one case where paths go to the page: the path of `ksproxy`. The `paths` line goes in the first picture to every tab, and the browser keeps it; only the showing of them on the Agents screen depends on the switch Full paths. See [SECURITY.md](../SECURITY.md#what-the-web-page-changes).

## How it stays light and apart

- **A process of its own.** `start` begins it and ends it with `SIGKILL`, and never waits for it, but for the first 5 seconds at most to get its address. A call never waits for the page.
- **An error of the page is never an error of `start`.** A page that dies, hangs or is stopped does not change a call, a log or an exit code. When `start` itself is killed, the pipe between them closes and the page ends.
- **No effect on calls.** The page reads the files that `start` and `ksproxy mcp` write anyway. `start` sends it a few small lines: project names, secret names with source and date, the word that a stop was asked, and the answers of the test route. It sends no value. The page sends `start` only the tests of the test route, one at a time and at most 5 a second; a test decides and returns, and writes nothing.
- **It is locked.** Before it answers the browser it limits itself: it reads only the files and folders that the page shows, writes nothing, starts no program and makes no network connection. Linux does this with Landlock and seccomp, macOS with its sandbox. Without the lock there is no page.
- **On Linux it needs kernel 5.13 or later** with Landlock. Without it `start` says `the page process ended` and works as usual.
- **On Linux an `inventory.json` that an editor replaces** (by renaming) is no longer read by the page until the next `start`.
- **Folders.** A folder of the page that does not exist is made (mode 0700) when the page starts. A link that leads out of the folders of the page is not followed.
- **Nothing from the internet.** The page is plain files: no package, no build and no outside script, font or picture.

<details>
<summary>Tabs and memory</summary>

- **Without an open tab it reads nothing.** It reads the logs and sessions only while at least one tab is open. At most 4 tabs are served; a fifth gets `too many tabs`.
- **Little memory.** The process has a limit of 256 MiB for its heap and a low priority, and it keeps the last 2,000 lines or 8 MB for all projects, whichever is less.

</details>

## Safety

- **Only `127.0.0.1`.** The page listens on no other address.
- **A key for each start.** It is 32 random bytes in hex. The browser keeps it for that tab and sends it in a header. The key is in no cookie.
- **Two cookies only.** `ksproxy-theme`, only when you choose Light or Dark (see [Theme](#theme)), holds that word and nothing else. `ksproxy-panels`, only when you fold a panel (see [Folding panels](#folding-panels)), holds the names of the panels and a hash of each project name.
- **Host and Origin are checked.** A request with another `Host`, or from the page of another site, gets 403. Another method than GET gets 405, but POST on `/api/test` (the test route), which must carry an `Origin`, the key, a JSON type and at most 4 KB, and only reads.
- **The style sheet loads nothing.** Pico CSS is a fixed file of the package; it has no `data:` images, and the page process serves no other file of its folder.
- **The text of an agent is only text.** A command, a name or a reason can hold HTML. The page sets every text as text and never parses it, and its headers (a content security policy with `default-src 'none'`) forbid any other script or style.

<details>
<summary>The look: Pico CSS</summary>

**The look is Pico CSS,** a style sheet that is a file of the package (`src/web/page/vendor/pico.min.css`, version 2.1.1, MIT licence, with its licence text next to it in `PICO-LICENSE.txt`). It is served as one more fixed file of the page, loads nothing, and has no `data:` images, because the headers allow none. The page process serves no other file of that folder.

</details>

> [!WARNING]
> The key can be seen in your terminal and in the history of your browser. See [SECURITY.md](../SECURITY.md#what-the-web-page-changes) for the rest.

## Limits

The page does not show:

- the agents on this machine that are connected now (an agent on this machine has no name in the log);
- the results of `ksproxy doctor`;
- the certificate of `ksproxy expose`;
- the end date of a CA file.

It has no button that reconnects, stops or changes anything. Use the commands for that ([RECONNECT.md](RECONNECT.md)). It needs a browser on the same machine as `start`.
