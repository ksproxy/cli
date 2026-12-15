# Text for the page about the session and the log

This text is for the owner to add to the page about the session and the log, `docs/SESSION-AND-LOG.md`. It is kept here because the task that wrote it did not open that page. The links in the text are written for a page in `docs/`. The text has two `##` sections, so the contents list of the page needs two new lines. When it is added, remove this file.

## What the interactive screen reads

To show a project, `ksproxy --interactive` only reads the files of its session and of its log. A project that you start in the screen writes them, as `ksproxy start` does. See [INTERACTIVE.md](INTERACTIVE.md).

- **`session.json`.** It gives the process id of the session, the targets that were open when it opened, their states, and the `selected` list. A project counts as running when this file is there, its process lives (signal 0, no program is started), and its control socket answers.
- **The control socket.** The screen asks the socket `s/ctl-sock` with a probe that does nothing: it only sees whether the session answers. A project whose process lives but whose socket does not answer is shown as `running, takes no requests`.
- **The log files.** The screen reads the log of each project once, then follows it every 0.5 seconds. It reads the current file and the older files that rotation made, newest first, at most the last 8 MiB of each file, and keeps the last 2,000 entries of each project. When another process renames the log, up to half a second of lines can be missing on the screen. They are in the file.
- **The state of a target.** `session.json` gives the state at the last open. The log lines `target_down`, `target_recovered`, `target_up`, `target_skipped` and `target_reconnect` after the last `session_start` change it, also when that line is in an older log file. The calls are counted from the last `session_start`.
- **No program is started to read them.** The screen runs neither `ps` nor `ssh -O check`, which `ksproxy status` runs. A process id that another program took over reads as `running, takes no requests`.

## Lines that a session says and does not log

A session says some lines on its terminal that it does not write to the log, for example a login that was not remembered, the last lines of an `mcp` server, and a hint of what to change when a target could not open. While the screen is full, every other line that a start writes, such as a `[trust]` line, is kept the same way. When a project runs in the screen, the screen keeps these lines in memory, the last 200 for each project, and shows them in the Log screen with the mark `* `. They are not written to any file, and they are gone when the screen closes. A line that a session logs is in the log file as always.
