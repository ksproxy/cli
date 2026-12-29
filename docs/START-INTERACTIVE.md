# The screen of start --interactive

One full screen for a running `ksproxy start`: its targets, its log with the id of each call, and keys to look, search and reconnect.

**Contents**

- [The screen](#the-screen)
- [The icons](#the-icons)
- [Keys in the table](#keys-in-the-table)
- [Keys in the log](#keys-in-the-log)
- [Old sessions](#old-sessions)
- [The box](#the-box)
- [The box to connect](#the-box-to-connect)
- [The box of more](#the-box-of-more)
- [What it never shows](#what-it-never-shows)
- [Ids and STARTED rows](#ids-and-started-rows)

## The screen

Start it like any `start`. It takes the other options of `start`, but not `--log-format`.

```
ksproxy start --all --interactive
```

`-i` is the short form: `ksproxy start --all -i`. Only `start` has it.

- **Questions first, on the normal screen.** `start` asks which targets to open, an ssh password and a secret as ever. The screen opens once `start` is ready.
- **Questions later, on the bottom line.** A question after that, such as the passphrase of the store, shows there. You type it hidden.
- **Every way out gives the terminal back.** That holds for `q`, Ctrl-C, an error and a signal. After the screen closes, the closing rows print as usual.
- **A resize redraws it.**
- **Options.** `--all`, the kind flags, `--project`, `--all-projects`, `-v`, `--view`, `--extra-ca-file` and `--portforward` all work. With several projects, the log names a target as `PROJECT/TARGET`.

> [!NOTE]
> An example. Names and numbers here are made up. The icon cells are left blank: this page does not have the font of ksproxy.

```
 ksproxy  default  running  4 targets: 3 up, 1 down
 KIND    STATUS    NAME    DESCRIPTION       ALLOWED
    ssh  UP        web1    web servers       2 rules
    pg   UP        db1     orders database   1 rule
    mcp  UP        github  GitHub, one repo  12 of 41 tools
    mcp  DOWN      wiki    team wiki         5 of 9 tools
 3 up · 1 down ─────────────────────────────────────────────────────────────────
  3f9a1c0b  14:19:58  ssh   web1    ok          0.4s  uptime
            14:20:03  mcp   wiki    DOWN
  8e21d0f4  14:20:05  pg    db1     ok          1.2s  select count(*) from orde…
  9d04e7a2  14:20:09  ssh   web1    ok          2.1s  tail -n 200 /var/log/ngin…
> c51b8f3e  14:20:10  mcp   github  STARTED           push_files
────────────────────────────────────────────────────────────────────── following
 ↑↓ select  v view  / search  f follow  tab switch  t hide table  ? more  q quit
```

- **Header.** The project (or `all projects`), `running`, and the targets counted by state.
- **Table.** The columns and texts of the table of `start`. STATUS changes in place.
- **Icons.** In this table, KIND shows the [icon](#the-icons) of the kind before the letters. They show without colour too.
- **A long list.** It shows at most 10 targets, and never takes more than half of the window. See [a long list](#a-long-list).
- **Under the list.** The line says how many targets are up and down: `21 up · 2 down`.
  - Both counts are those of the header, and both show also at `0`.
  - `skipped`, `opening` and `with a warning` show only in the header.
  - With colour, `up` is green and `down` is red when the count is above 0.
  - In a narrow window the up count goes first, then the range of a long list. The down count stays longest.
- **Log.** One row per line of `start`, newest at the bottom. A row is cut with `…` at the window width, so there is no sideways scroll. The last 5,000 rows are kept.
- **Divider.** `following`, `paused, N new lines`, or `search "TEXT": N of M lines`.
- **Colour.** A status is in colour as in plain `start`, in the table and in the log. On the keys bar each key is bold cyan, `q` bold red, and the words stay plain. A question, a note or an input on the bottom line has no colour. The hint of an empty search line is dim. The selected row stays in reverse video. With `NO_COLOR` or `TERM=dumb` there is no colour.
- **Other programs.** What the ssh of a connection says on its standard error is a row of the log (`ssh: ...`), never text on the screen. The ssh keeps writing there for as long as its connection lives; a message that comes late shows as a row too, and the box (`v`) of the DOWN row of the target gives the reason, as the row itself does with `-v`. At most 50 lines of one connection show, then a row says that more were not shown. Each row has the connection taken out: the host, user and port of the target, of its jumps and of its forwards, as `[host]`, `[user]` and `[port]`, and any IP address as `[address]`.
- **Keys bar.** It follows the part that holds the selection. It names `?` for the keys that it has no room for: [the box of more](#the-box-of-more). In a narrow window it uses fewer words. Every key of the log bar still shows from 61 columns, and of the table bar from 41. `>` and reverse video mark it. While a box is open it says the keys as the bottom line of the box does: `↑↓ PgUp PgDn scroll · v or Esc close`, or `v or Esc close` for a short text. The box of `a` says `a` in place of `v`: `a or Esc close`. The box of `?` says `? or Esc close`.

| Key | What it does |
|---|---|
| `tab` | Move the selection between the table and the log. |
| `t` | Hide or show the table. |
| `a` | Open the [box to connect](#the-box-to-connect): the address of the web page and the lines for an agent. |
| `?` | Open [the box of more](#the-box-of-more): the keys that the keys bar does not name. |
| `q` | Ask `stop ksproxy and close every target? y/n`. `y` stops, any other key cancels. |
| Ctrl-C | Stop at once, without asking. |

## The icons

ksproxy brings its own small font, `ksproxy icons`, with one drawing for each kind. You need no other font.

| KIND | Icon |
|---|---|
| `ssh` | a key |
| `kube` | a ship wheel |
| `loc` | a prompt |
| `http` | a globe |
| `es` | a search glass |
| `mq` | a queue |
| `pg` | an elephant |
| `my` | a fin over water |
| `sqlt` | a feather |
| `ora` | a ring |
| `cass` | an eye |
| `ms` | a database |
| `rds` | a stack |
| `mgo` | a leaf |
| `kfk` | linked nodes |
| `mcp` | a plug |
| `fwd` | two arrows |

- **No icon.** `cmd` and a kind that you define have only a blank there.
- **Only here.** The log, the boxes, `start`, `list`, `status` and the web page have no icons. No option turns them off.
- **Where the font goes.** `start --interactive` writes it before the screen opens, and prints `installed the font for the icons: "PATH"`.
  - macOS: `~/Library/Fonts/ksproxy-icons.ttf`.
  - Linux: `$XDG_DATA_HOME/fonts/ksproxy-icons.ttf` when that variable is an absolute path, else `~/.local/share/fonts/ksproxy-icons.ttf`.
- **Only when needed.** A file with the same bytes stays as it is, with no line. ksproxy replaces other bytes under that name.
- **What it leaves alone.** A link or a folder of that name stays. When the font cannot be written, the screen opens as usual, with no message.
- **A terminal that is already open** shows the icons after you close it and open it again.
- **Boxes or blanks still.** A few terminals do not look for other fonts by themselves. Choose `ksproxy icons` there as a fallback font. The letters stay readable.
- **Over ssh,** the font must be on the machine that draws your terminal, not on the one that runs ksproxy.
- **In WSL,** the font lands in the Linux home, while a Windows terminal draws the screen. That terminal does not get the icons from there.
- **To remove it,** delete the file, at the path that ksproxy printed. The next `start --interactive` writes it again:

  ```
  # Linux
  rm ~/.local/share/fonts/ksproxy-icons.ttf
  # macOS
  rm ~/Library/Fonts/ksproxy-icons.ttf
  ```

## Keys in the table

| Key | What it does |
|---|---|
| `↑` `↓` | Select a target. |
| `PgUp` `PgDn` | Move the selection by the targets that the list shows. |
| `Home` `End` | Select the first or the last target. |
| `r` | Reconnect it, as `ksproxy reconnect NAME` does. The row shows `OPENING`, then its new state. |
| `s` | Set the secret it was skipped for. |
| `v` | Open a [box](#the-box) with the target, or close it. |

- **`r` on a target that is not up** reconnects at once.
- **`r` on an `UP` target** asks `NAME is up: reconnect? y/n` first.
- **`s` works only for a target `SKIPPED` for a missing secret that you can type:** a `secret` source, or an [old field](SECRETS.md#the-old-fields). Not for an `env` variable or a whole file. It asks `VAR (typed hidden): ` on the bottom line and echoes nothing. It saves the value in the store, as `ksproxy secrets set VAR` does ([SECRETS.md](SECRETS.md)). Then it reconnects the target.
- **The box of a target** shows its status and reason, its description and how much it allows. It also shows where its secrets come from, its limits, and its `allow` and `block` rules as texts.

### A long list

When the list cannot show every target, it scrolls, and the selection stays in view.

> [!NOTE]
> An example. Names and rules here are made up. The icon cells are left blank, as above.

```
 KIND     STATUS    NAME     DESCRIPTION   ALLOWED
    ssh   UP        web3     shop front    12 rules                            ░
    ssh   UP        web4     shop front    12 rules                            █
    kube  UP        k8s-dev  dev cluster   3 rules                             █
    pg    UP        db1      orders        2 rules                             █
    pg    DOWN      db2      billing                                           █
    my    UP        db3      stock         2 rules                             ░
    rds   UP        cache1   sessions      4 rules                             ░
    mgo   UP        docs1    catalogue     1 rule                              ░
    http  UP        api1     payments      3 rules                             ░
>   kfk   UP        events1  click stream  2 rules                             ░
 3-12 of 23 · 21 up · 2 down ───────────────────────────────────────────────────
```

- **The bar.** At the right of the targets: `█` for the part in view, `░` for the rest.
- **The range.** The line under the list says first which targets show, such as `3-12 of 23`.
- **A list that fits** has no bar and no range. The line shows only the counts, such as `21 up · 2 down`.

## Keys in the log

| Key | What it does |
|---|---|
| `↑` `↓`, `PgUp` `PgDn`, `Home` | Move the selection. Going up pauses the following. |
| `End` | Jump to the newest row and follow. |
| `f` | Follow on or off. |
| `v` | Open a [box](#the-box) with the selected row, or close it. |
| `/` | Search. `/#` goes to a row by its id. |
| `h` | Show the [old sessions](#old-sessions), or take them away. It works from the table too. |
| `esc` | Clear the search. |

- **Following.** Off, the view stays still and the divider counts the new rows. On, it jumps to the newest row.
- **Scrolling.** The terminal sends the wheel and the trackpad as `↑` `↓`, and a swipe goes on for a moment. `f` or `End` ends a scroll up: the rest of it moves nothing.
- **Search.** `/ TEXT▌` shows on the bottom line. While it is empty it says `text to search, or #id to go to a call`. The log shows only the rows that contain TEXT, in any case, as plain text. It looks over the whole row, also the part that `…` cuts off. It looks over what the row shows, so without `-v` it does not find the reason of a `DOWN` or `UP` row.
- **In a search,** the match is highlighted and new matching rows come in live. `enter` keeps the search, so you can move and open rows in the results. `esc` clears it.
- **Go to an id.** Type `#` first: `/# 3f9▌`. Then type the first characters of an id, one to 8 (`0`-`9` and `a`-`f`). `enter` selects the newest row whose id starts with them. When none does, the bottom line says `no line id starts with "3f9"`. After `/#` you can paste an id, with or without its `#`; into the empty line of `/`, paste it with the `#`. With a search kept, clear it first (`esc`). `backspace` over the `#` is a text search again. A text search cannot start with `#`.
- **The box of a row** has the title `ID  TIME  KIND  NAME`, with no id for a row that is no call. Its lines are in the table below.
- **A STARTED row in its box** updates when the call ends.
- **Any other row** shows its whole text in the box.
- **The row of a `DOWN` or `UP` line** also shows `reason:`, the text that [`start -v`](COMMANDS.md#the-log) prints behind the word. With `-v` the row holds it already, so the box says it once.

| Line of the box | What it holds |
|---|---|
| `status` | The word, the exit code and the duration. |
| `command` | The whole command, wrapped. |
| `rule` | The rule that allowed it, as `-v` shows it. |
| `review` | The reason of a model review, or `approved` when it gave none. |
| `reason` | The whole reason of a refusal. |
| `size` | The output, as `out NB, err NB`. |

## Old sessions

The log starts with the rows of this session. `h` puts the rows of old sessions above them.

> [!NOTE]
> An example. Names and numbers here are made up.

```
  a1b2c3d4  2026-12-22 18:40:12  ssh   web1  ok          1.2s  uptime
  9f8e7d6c  2026-12-22 18:41:03  pg    db1   DENIED            drop table t  [not on allowlist]
            2026-12-22 18:45:10  pg    db1   DOWN
>── old sessions above · this one below ─────────────────────────────────────
            09:15:01  ssh   web1    UP
  5e6f7a8b  09:16:20  ssh   web1    ok          0.8s  df -h
```

- **What they are.** The last 500 rows of the log files from before this `start`, of every project that it runs. Several projects are merged by time.
- **How they read.** As the rows of this session, with the date before the time.
- **No text of a target.** An earlier row of a target or of `CLOSING` ends after its word, also with `-v`, and its box has no `reason:`. Such a text can name a server. `ksproxy log` shows it. The `UP` row of an open is the exception: it keeps its description and count (with `-v`, and in its box).
- **Not shown.** The ports of `ksproxy portforward`, and a line with a field of a wrong type.
- **The marker line.** The selection goes to it, so `↑` and `PgUp` walk back from there. It is no call: `v` and `/#` pass it by. A search keeps it and does not count it.
- **The other keys** work on an earlier row as on any row. The box of an earlier call shows what the log file holds. The box of every earlier row has the date in its title.
- **New rows** of this session still arrive below, and `f` follows them.
- **`h` again** takes the old rows away.
- **No old rows.** A log that is missing, empty or unreadable gives `no old lines in the log` on the bottom line.

## The box

`v` opens a box in the middle of the screen. The screen behind it is dimmed. The box is always 72 columns wide and shows 15 lines of text, with its edges 17 rows.

> [!NOTE]
> An example. Names and rules here are made up.

```
╭─ ssh  web1 ───────────────────────────────────────────── 1-15 of 31 ─╮
│ status: UP                                                          █│
│ description: web server, read-only diagnostics                      █│
│ allowed: 23 rules                                                   █│
│                                                                     █│
│ allow:                                                              █│
│   uptime                                                            █│
│   df -h                                                             █│
│   free -m                                                           ░│
│   whoami                                                            ░│
│   hostname                                                          ░│
│   date                                                              ░│
│   uname -a                                                          ░│
│   ls /var/log                                                       ░│
│   ls /srv                                                           ░│
│   cat /etc/os-release                                               ░│
╰─ ↑↓ PgUp PgDn scroll · v or Esc close ───────────────────────────────╯
```

| Key | What it does |
|---|---|
| `↑` `↓`, the wheel | Move the text by a line. |
| `PgUp` `PgDn` | Move the text by the lines that the box shows. |
| `Home` `End` | Go to the first or the last line. |
| `v`, `esc` | Close the box. |

- **Only the box moves.** The keys scroll its text, never the table or the log behind it. The log goes on there.
- **The bar.** A text longer than the box has a bar at the right: `█` for the part in view, `░` for the rest. The top line says `1-15 of 31`.
- **A short text** leaves the rest of the box blank. It has no bar and no count, and the bottom line says `v or Esc close`.
- **Long lines** are wrapped to the width of the box.
- **A small terminal** makes the box smaller: it is as wide as the window at most, and it leaves the first and the last row of the screen in sight. Below 20 columns or 5 rows no box shows; `v` or `esc` still closes it.
- **No colour.** With `NO_COLOR` or `TERM=dumb` nothing is dimmed.

## The box to connect

`a` opens a box over the screen, which looks like [the box of `v`](#the-box). Its size follows its text.

> [!NOTE]
> An example. The port and the key here are made up.

```
╭─ Connect an agent ───────────────────────────────────────────────────╮
│ Web page:                                                            │
│   http://127.0.0.1:52144/#k=4fa9...                                  │
│                                                                      │
│ This machine:                                                        │
│   ksproxy mcp-template claude                                        │
│                                                                      │
│ Other machines:                                                      │
│   ksproxy expose --all --listen HOST:PORT                            │
│   in a second terminal                                               │
╰─ a or Esc close ─────────────────────────────────────────────────────╯
```

| Part | What it is for |
|---|---|
| `Web page` | The page of [`--view`](WEB-PAGE.md), for a browser on this machine. |
| `This machine` | The command that prints the line for an agent on this machine. |
| `Other machines` | The command that serves targets to another machine. Run it in a second terminal: [network access](NETWORK-ACCESS.md). |

- **Other machines** names the projects of this start: `--all`, `--project shop --all` or `--all-projects --all`.
- **Without `--view`** the web page says `none; start with --view`. Once the web page stopped by itself, it says `stopped`.
- **No token is in this box.** `ksproxy expose` shows the token in its own terminal.
- **`a` or `esc`** closes it. The log goes on behind it. A question hides it until you answer.
- **Long lines** are never wrapped, so that you can copy a command or an address whole. The box is 100 columns wide, or wider when a line needs it, up to the width of the window. A line that still does not fit is cut with `…`.
- **A small terminal** makes the box smaller: a text longer than the window scrolls with the keys of the box of `v`, and below 20 columns or 5 rows no box shows.

> [!WARNING]
> The box shows the address of the web page with its key. Do not press `a` while you share your screen. `start --view` also prints this address before the screen opens, so it stays in the scrollback of your terminal.

## The box of more

`?` opens a small box in the middle of the screen, with the keys that the keys bar does not name. The screen behind it is dimmed.

> [!NOTE]
> An example, with a target of the table selected.

```
╭─ more ────────────────────────────╮
│ h  history    old sessions        │
│ a  agent      connect an agent    │
│ r  reconnect  the selected target │
╰─ ? or Esc close ──────────────────╯
```

| Line | What the key does | When it shows |
|---|---|---|
| `h  history` | Shows the [old sessions](#old-sessions), or takes them away. | Always. |
| `a  agent` | Opens the [box to connect](#the-box-to-connect). | Always. |
| `r  reconnect` | Reconnects the selected target. | A target of the table is selected. |
| `s  secret` | Asks for the missing secret: `type the missing secret`. | The selected target is `SKIPPED` for a missing secret that you can type. |

- **A key of a line** closes the box and does what it does from the screen. `h`, `a`, `r` and `s` also work without the box.
- **`?` or `esc`** closes it with nothing done. Every other key does nothing.
- **Its size** follows its text. A small terminal makes it smaller: a line that does not fit is cut with `…`, and a text longer than the window scrolls with the keys of [the box of `v`](#the-box). Below 20 columns or 5 rows no box shows.

## What it never shows

> [!IMPORTANT]
> The screen never shows the answer of a call, because the log does not keep it. It never shows a secret of a target, and no box shows a connection: no host, port, user, database or URL. On the full screen, only the [box to connect](#the-box-to-connect) shows the address of the web page, with its key, and only while it is open. `start --view` also prints this address before the screen opens, so it stays in the scrollback of your terminal.
>
> The value you type for `s` never appears in a row, a box, an error or any file but the store.
>
> What a program or a server says, such as the reason of a `DOWN` target in its box, shows as `start -v` shows it. It can name a host.
>
> Nothing the agent sends can reach a key or a question: every text of the agent or of a server is cleaned as the lines of `start` are.

## Ids and STARTED rows

The screen shows what `start` prints on a terminal. [COMMANDS.md](COMMANDS.md#ids-and-started-rows) owns the facts about ids, STARTED rows and the `{id}` field.
