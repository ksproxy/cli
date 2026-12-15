# Plan: the lines of `ksproxy start`

The owner's words: "when started, please show the kind, status, name, description and number of tools/exports, ... not
the connection". The owner chose a table with a header for the opening part of `start` (template B).

```text
KIND  STATUS   NAME        DESCRIPTION               ALLOWED
my    UP       shop-live   Shop database, read only  6 rules
mcp   UP       jira        Jira                      10 of 63 tools
http  SKIPPED  grafana     Dashboards                SHOP_GRAFANA_TOKEN is not set

3 targets: 2 up, 1 skipped
```

## Steps

| Step | What | State |
| --- | --- | --- |
| 1 | The count of a target: an optional `count` of its kind, else the common one from `allow` | done |
| 2 | `target_up` gets `description` and `count`; outside the table its `{command}` is `Jira, 10 of 63 tools`; no `tools listed` line | done |
| 3 | `OPENING` on the screen only after 2 seconds of the kind's open, at once where an ssh may ask; never in a question; the time of a question does not count; never after a stop | done |
| 4 | The table of one project: header, rows, summary, said lines | done |
| 5 | One table for several projects | done |
| 6 | `ksproxy mcp-template claude` and `json`; the end of `start` names it | done |
| 7 | Documents, review, the whole suite, before and after | done |

## Rules

- The log lines keep their columns: time, kind, name, status, duration, command. Only the opening part of `start` with
  the default format is a table. `--log-format` gives no table.
- The log file keeps everything: `target_opening` with the connection, at once.
- Tests first, small commits, a diagram in `docs/LOGIC.md` for each changed function.
- `docs/SESSION-AND-LOG.md` is not opened: its text goes into the last report.
- No summary when the run stops or fails, or when nothing opened.

## Open points

- The shared connection of a service tunnel (its first server) opens before the first target with a route, for all
  of them at once. Its ssh can ask a question before any line of those targets. The `OPENING` row of a target with a
  route comes at once when its own open begins, after that.
- With several projects, a project whose targets are open waits with its last lines (`Session folder`, `READY`) until
  every project has opened its targets, so that the summary comes before them. Its calls already work then.
- With `--all-projects`, a project that opens nothing is left out. When only one project is left, `start` still
  prints the one hint `ksproxy mcp-template claude --all-projects`.
- The summary leaves out `, 0 skipped` when nothing was skipped.
- The count of an `mcp` target is the tools that its rules allow, of the tools its server lists (`12 of 12 tools`),
  also when some of them are not exported for an unsafe name or schema; a `WARN` row then says which.
