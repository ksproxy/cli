# The web page: `ksproxy start --web`

```
ksproxy start --all-projects --all --web
```

`--web` gives you a page in your browser. It shows your projects, their targets, the logs as they grow, the secrets by name, and the text that connects an agent. It only shows and copies. It has no button that acts. This page says how to open it, what it shows, what it never shows and how it stays safe.

**Contents**

- [How to open it](#how-to-open-it)
- [The five screens](#the-five-screens)
- [The log table](#the-log-table)
- [What is not on the page](#what-is-not-on-the-page)
- [How it stays light and apart](#how-it-stays-light-and-apart)
- [Safety](#safety)
- [Limits](#limits)

## How to open it

Add `--web` to `ksproxy start`. It works with every other option, such as `--all-projects`, `--listen` and `--log-format json`:

```text
$ ksproxy start --all-projects --all --web
Web page: http://127.0.0.1:52144/#k=4fa9...   (only on this machine, ends with this start)
```

Copy the address into your browser. The line comes on standard error, before the picker and the first question.

- **Only on this machine.** The page listens on `127.0.0.1`, on a free port.
- **The key is the part after `#`.** It is new for each start. Without it the page shows no data.
- **It ends with this start.** When `start` ends, the page ends. Run `start` again and open the new address.
- **It needs a terminal.** When standard error is no terminal, `start` says `--web needs a terminal` and ends with exit code 1, since the address would stand in a file.

| Typed | Answer |
| --- | --- |
| `ksproxy start ... --web` | The line above, then the usual start. |
| `ksproxy start --web=anything` | The error of an unknown option, exit code 2. |
| `ksproxy doctor --web` | The error of an unknown option, exit code 2. |
| `ksproxy portforward --web` | `--web is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards`, exit code 2. |
| `ksproxy --interactive` | No `--web`: it takes no options. See [INTERACTIVE.md](INTERACTIVE.md). |

When the page cannot start, or says nothing for 5 seconds, `start` prints `WARN the web page could not start: REASON` and goes on. When the page ends by itself, it prints `WARN the web page has ended` and goes on. It does not start the page again. When `start` ends by itself (an error, or nothing was opened), the tab says it has no connection and keeps trying; the page ends with `start`.

## The five screens

| Screen | What it shows |
| --- | --- |
| Overview | What needs you (a target that is down or skipped, a missing secret, a token that ends soon), each target with its calls of the last 10 minutes, the logs, the projects, the port forwards, and the listener with its clients when there is one. |
| Targets | One target: name, kind, state and since when, its description, its settings, calls for each hour, each rule with the calls it allowed or denied, its logs, and the names of its secrets. Port forwards are a group of their own. |
| Logs | Calls for each minute, the log table, search, filters, Pause and Resume. |
| Secrets | The names of the secrets, which target uses each, where it comes from (variable, command, store or question), since when, and whether it is set, missing or not used. |
| Agents | The text to connect an agent, and a table of the agents over the network. |

**Settings and rules** are the same as on the [interactive screen](INTERACTIVE.md#what-a-target-shows): the names of the inventory, such as `readOnly` and `maxOutputKiB`.

**A project** has the words of the CLI: `running here`, `running elsewhere`, `stopped` and so on ([the words for a session](INTERACTIVE.md#the-words-for-a-session)).

**Secrets** are found with the search by name, target, project and source. A value never reaches the page. For a project that another terminal runs, the page does not know the source and date: it says `not known here`.

**Agents** has three choices: Program (Claude Code or JSON), Machine (this one or another) and Projects. Under them stands the text to copy, the same that `ksproxy mcp-template` prints. The page never has the token, so the text for another machine holds the word `TOKEN`. **Check** shows the result of `list_targets` as a `LIST` line. **Full paths** puts the paths of `node` and of `ksproxy` into the text, so that it needs no `PATH`. The table Network shows each address of `--listen` with its program, state, last call, calls and projects. A wrong token shows as the state `wrong token`. A project without `--listen` shows as `default not listening`.

## The log table

The table on Overview, Logs and the screen of a target is the line of `ksproxy log`, column for column: Time, Kind, Name, Status, Duration and Command. A refused call shows its reason behind the command, as in the terminal.

- **It stands still.** It has a fixed size. More records scroll inside it, below a header row that stays. Nothing moves or flashes when a record comes.
- **The whole line.** The page cuts no cell and writes no `…`. Time, Kind, Status and Duration have a fixed width; Name and Command are as wide as their longest text, on one line. The box scrolls sideways and down, and the header row stays on top both ways. On a phone the whole table scrolls sideways, with Time and Kind first. The page process sends the command up to 3,500 characters (a longer one ends in `…`, cut at a character); the click on a row reads the whole record.
- **New records come together,** at most once every 2 seconds. While you have scrolled down, or the pointer or the focus is in the table, they wait. The button counts them, for example `Resume, 12`.
- **Icons, not buttons with text.** The search is a field with a magnifier. The filters stand in one box with a funnel and hold three choices, Project, Name and Status, each with a chevron. **Pause** is two bars; while the table is paused or lines wait it is a play icon with their number, at the same width. Copy is the copy icon (and the word JSON beside it for the record as JSON). Every icon button has a name and a tooltip (`Pause`, `Resume, 12`, `Copy`, `Copy JSON`, `Search`, `Filter`), is at least 44 by 44 pixels, shows a focus outline and takes the colour of the text, light or dark. Older keeps its word.
- **Pause** holds the table still and counts what comes. **Resume** lets it in.
- **Search** is a search for plain text. The key `/` goes to it. A sign of a regular expression is only a sign. There is no Clear button: **Escape** in the field empties the search.
- **Filters** have the names of the columns: Project, Name and Status. The first choice of a filter is its name and means all: choose it to empty that filter. Each is the page's own dropdown (no native select): a button that shows the choice, and a list under it. **Arrow Down** or **Arrow Up** opens it, the arrows, **Home** and **End** move, **Enter** or **Space** chooses, **Escape** closes it, **Tab** leaves it, and letters jump to the option that begins with them (letters typed within half a second go together). A click on an option chooses it, and a click outside closes the list.
- **Older** reads the lines before the first one shown.
- **A click on a row** opens its detail, on every screen that has the table (Overview, Logs and the screen of a target) and for every kind of line: a call, OPENING, UP, READY, DOWN, WARN, STARTED. The panel stands beside the table on a wide screen (on Overview in the right column above Projects, on a target above Settings) and under it on a narrow one, and the table does not move. It shows the whole command, wrapped, every field (the rule, the reason, where it came from, the reviewer and the sizes), and copy buttons for the command and for the record as JSON. It shows the cells of the line at once, and the whole record when it is read; a line that the server has no record of shows its cells, never nothing. **Enter** or **Space** on a focused row does the same. **Escape** closes the panel and gives the focus back to the row. Another screen closes it.

The page process keeps the last 2,000 lines, and a tab keeps up to 4,000 rows. Older lines are read again from the log file with Older.

## What is not on the page

- **No connection of a target.** No host, port, address, URL, user, database, folder, file, program, tunnel or jump. The description of the target stands in its place. The page shows it as the owner wrote it, so a host written in a description shows too: keep hosts out of descriptions.
- **No secret value,** never, also not a hint of one. Only names, sources and dates.
- **Reasons only in the log table.** Overview and Targets show the word of a state and its time. A reason can name a host, so it stands only in the log table (Overview, Logs, a target).
- **The warnings of `ksproxy check` are not on it.**
- **Ports of a separate `ksproxy portforward`** show only through their log lines (`OPEN`, `CLOSED`).
- **No reviewer.** The page does not show the settings of the reviewer: which model reviews, or with what key. Its log lines are shown.
- **The one case where paths go to the page:** the paths of `node` and of `ksproxy`. The `paths` line goes in the first picture to every tab, and the browser keeps it; only the showing of them on the Agents screen depends on the toggle Full paths. See [SECURITY.md](../SECURITY.md#what-the-web-page-changes).

## How it stays light and apart

- **A process of its own.** `start` begins it and ends it with `SIGKILL`, and never waits for it, but for the first 5 seconds at most to get its address. A call never waits for the page.
- **An error of the page is never an error of `start`.** A page that dies, hangs or is stopped does not change a call, a log or an exit code. When `start` itself is killed, the pipe between them closes and the page ends.
- **No effect on calls.** The page reads the files that `start` and `ksproxy mcp` write anyway. `start` sends it a few small lines: project names, secret names with source and date, and the word that a stop was asked. It sends no value.
- **Without an open tab it reads nothing.** It reads the logs and sessions only while at least one tab is open. At most 4 tabs are served; a fifth gets `too many tabs`.
- **Little memory.** The process has a limit of 64 MiB for its heap and a low priority, and it keeps the last 2,000 lines or 8 MB for all projects, whichever is less.
- **It may do little.** It runs with Node's permission switch. It reads only the named folders (the code of ksproxy, the inventories, the sessions and the logs), and it cannot write a file or start a program. Without the switch it does not start.
- **Nothing from the internet.** The page is plain files: no package, no build and no outside script, font or picture.

## Safety

- **Only `127.0.0.1`.** The page listens on no other address.
- **A key for each start.** It is 32 random bytes in hex. The browser keeps it for that tab and sends it in a header. There is no cookie.
- **Host and Origin are checked.** A request with another `Host`, or from the page of another site, gets 403. Another method than GET gets 405.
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
