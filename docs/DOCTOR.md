# Checking your targets with doctor: exact rules

The README has the short version. This page lists every check, message and limit of `ksproxy doctor`. What it changes for security is in "What local listed programs and `ksproxy doctor` change" in [SECURITY.md](../SECURITY.md#what-local-listed-programs-and-ksproxy-doctor-change).

`ksproxy doctor` tells you, target by target, whether your inventory still works: the credential is there, the target can be reached and opened, and one harmless read succeeds. It changes nothing on any target.

When `ksproxy start` fails, run the same line again with `doctor` in place of `start`. `start` stops at the first problem; doctor goes on and shows all of them in one run.

**Contents**

- [Arguments](#arguments)
- [The pre-checks of `start`](#the-pre-checks-of-start)
- [Each target](#each-target)
- [Output](#output)
- [A project with a running session](#a-project-with-a-running-session)
- [What it writes, and what it contacts](#what-it-writes-and-what-it-contacts)

## Arguments

- **Exactly those of `ksproxy start`:** `--project` (one name or a list), `--all`, the kind flags, `-v`, `--listen`, `--tls-cert`, `--tls-key` and `--extra-ca-file` (once for each file).
- **`--new-token`** is accepted with `--listen` only, and then changes nothing. Without `--listen` it is a usage error (exit 2).
- **Target names** may also be given as plain words (`ksproxy doctor web1 shop-db`).
- **With no selection,** doctor checks every target of the selected projects and never shows the picker.
- It has no flag of its own.

## The pre-checks of `start`

Doctor runs them in the order of `start`:

1. The inventory of each project loads.
2. No session of the project runs.
3. The extra CA files are regular files of at most 4 MiB that can be read and hold certificates. Doctor checks this only when some are named, by `extraCaFiles` in an inventory it loaded or by `--extra-ca-file`.
4. The `--listen` values are valid.
5. The TLS files are regular files of at most 4 MiB, or the pipes of a process substitution such as `<(pass show ksproxy/tls-key)`, that can be read and belong together.
6. No other program listens on the address.
7. The token file can be read.

A failed pre-check is printed as `FAIL` with the message of `start`. With `--listen`, doctor also opens each address for a moment and closes it again, without making a token.

## Each target

Targets are checked one after another. For each, doctor:

1. reads its credential from the environment;
2. applies the inventory checks and prints the warnings that `start` prints;
3. opens the target the way a session does;
4. runs **one fixed, read-only check** of its kind;
5. closes it.

The check is fixed by ksproxy. It is never taken from your `allow` rules, and it is never sent to the model reviewer.

| Kind | The check |
|---|---|
| `ssh` | The connection opens. Nothing is run on the server. |
| `kubernetes` | `GET /version` through the opened proxy. |
| `local` | The folder checks. |
| `http` | The host answers on its port (TLS for https). No request is sent. Through a `tunnel` the check is `OPTIONS *` on plain http, and the TLS handshake on https. |
| `command` | The program is found. Nothing is run. |
| `elasticsearch` | `GET /_cluster/health` |
| `rabbitmq` | `GET /api/whoami` |
| `redis` | `PING` |
| `postgres`, `mysql` | `select 1`. With `tls` `verify` or `require`, opening the target already ran one `select 1` to check TLS, and a TLS failure is `FAIL` with its reason. |
| `mongodb` | The `ping` command. |
| `kafka` | List the topics. |
| `mcp` | The server starts and its tools are listed. A local server is never called; see [kinds/mcp.md](kinds/mcp.md#ksproxy-check-and-ksproxy-doctor). |

- **A kind with no check of its own** is `OK` once it has opened.
- **An `elasticsearch` or `rabbitmq` service that is not reached** is `could not connect`, followed by the reason when it is known: `the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)`, `... has expired or is not valid yet`, `... is for another host name`, `the connection was refused`, `the host name was not found`, `the connection timed out` or `the connection was closed by the other side`. The reason is chosen by the code of the error, never by its message.
- **Time limits.** Each target has its open time limit and then 30 seconds for the check, so a dead host does not hang the run.
- **Ctrl-C** stops the run, closes what is open and exits 1.

## Output

```text
$ ksproxy doctor
10:00:01 --   inventory  OK              loaded /home/someone/.config/ksproxy/inventory.json
10:00:01 --   session    OK              no session is running
10:00:01 ssh  web1       OK              connected
10:00:02 kube lab        OK              server v1.31.2
10:00:02 loc  infra      OK              folder checks passed
10:00:03 pg   shop-db    OK              select 1 answered
10:00:03 rds  cache      OK              PONG
10:00:04 es   es-logs    FAIL            HTTP 401 from GET /_cluster/health: authentication failed
5 of 6 targets OK
```

- **Each line has the format of the log:** `OK` or `FAIL` and a short detail, cleaned, with every secret value hidden.
- **The lines that `start` would print** while it opens a target (`WARN`, `SKIPPED`) are printed too.
- **The `extra CAs` line.** It is printed only when an extra CA file is named. Doctor trusts the files of every inventory it loaded and of `--extra-ca-file`, once, as a `start` of several projects does (see [Trusting a proxy's CA](SERVICES.md#trusting-a-proxys-ca)). The line is `OK` with one text for each certificate, joined by `; `, for example `extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)`. A certificate that ends within 30 days still gives `OK`, and its text ends in `, expires within 30 days`. A certificate that has expired gives `FAIL` with the same texts, its own ending in `, expired`, since Node refuses an expired root: the CAs are still trusted for the run, every target is still checked, and doctor exits with 1. A file exported with all the matching certificates of a keychain often holds an old expired root next to the current one: to clear the `FAIL`, remove the expired certificate from the file, or name a file that holds only the current one. A file that is not a regular file, is larger than 4 MiB, cannot be read, holds no certificate or holds one that cannot be read, a Node before 24.5, or system CAs that cannot be read give `FAIL` with the message of `start`, and then no target is checked.
- **A socket path that is too long** is a `FAIL` on a line named `sockets`: the path of an ssh target and the path of the shared connection to the first server of a tunnel, both as `ksproxy start` would build them, and again in the temporary folder.
- **With several projects** each line starts with `[NAME] `, as in `start`.
- **The last line** is `N of M targets OK`.
- **Exit code:** 0 when every checked target is `OK`, 1 otherwise, 2 for a usage error.

## A project with a running session

- It is reported as `FAIL` (`a session of project NAME is running`, with its process number), and its targets are not opened, because a session holds fixed ports and the socket folder.
- Other projects of the same run are checked.
- To look at a running session, use `ksproxy status`.

## What it writes, and what it contacts

- **It writes nothing a session writes.** It uses a temporary socket folder of its own and removes it at the end. With an extra CA file, the bundle of the extra CAs for a `postgres` or `mysql` target with `tls` `verify` and no `caFile` is written into that folder too, and goes with it. It never writes `session.json`, the call socket or the agent files, so no agent can reach a target through it, and it writes nothing to the audit log.
- **If doctor is killed** before it can remove the folder, the next `ksproxy doctor` or `ksproxy start` stops the cluster proxies and ssh connections left in it and removes it. A folder left empty by a doctor killed while it was making it is removed once it is five minutes old.
- **It does contact every checked target** with your credentials, with the one read of its kind, and for a `postgres` or `mysql` target with `tls` `verify` or `require` also with the TLS check of opening.
- **It does not run your `allow` rules** (use `ksproxy check` for that), and it repairs nothing.
