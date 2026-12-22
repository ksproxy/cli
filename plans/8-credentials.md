# 8. One way to give credentials, files included

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `credentials`, made from `origin/main` (0.23.0, `0c25bf5`).

**Released as 0.24.0 on 2026-12-22** (`ff4f99b`). Changed after this plan was approved, by the owner: `ksproxy validate` checks only the inventory, `secret` and `env` ("Env and secrets only"), runs no `bash` source and reads no `file` source; nothing was added that he did not ask for. The review also brought: one source for the two parts of a login is refused; `command` and `kubernetes` words into `/proc`, `/dev/fd` and `/sys` are refused unless a rule writes them ("Fix in 0.24.0"); `ps` start times are read in UTC ("Fix time zone first"). The text about `validate` below is the plan as first approved.

**Goal, three parts:**

1. **One `credentials` object in every entry**, with the same keys in every kind, and one form for where a value comes from: `{ "from": "secret" | "env" | "file", "key": ... }` or `{ "from": "bash", "args": "..." }`.
2. **A whole file as a secret:** a kubeconfig, an ssh key or the client file of Kafka can come from `ksproxy secrets`. ksproxy writes it to a private file only while the target is open.
3. **`ksproxy validate`:** checks a project offline: the inventory, the rules and every credential source, without contacting any target and without showing a value.

**Why:** today the names differ by kind (`passwordEnv`, `auth.basicPasswordEnv`, `auth.bearerEnv`, `apiKeyEnv`, `keyEnv`, `fromEnv`), the source of a value is a hidden order (variable, command, store, question), and the files that hold credentials must lie in the clear on disk.

**Models:** Sonnet for every step. Opus for the reviews, and for steps 1 and 5: a mistake there puts a credential in the clear or hands it to another program.

**Tech stack:** Node >= 24, no new package. `bash` for the source `bash`.

**New command, flag and field, by the owner's word:** `ksproxy validate`, `ksproxy secrets set NAME --from-file PATH`, `credentials`. Nothing else new.

## The form (agreed with the owner, 2026-12-22)

```json
"credentials": {
  "user": "report",
  "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" }
}
```

| `from` | Field | The value |
| --- | --- | --- |
| `secret` | `key`: a name | from `ksproxy secrets` (the store). Not remembered: `start` in a terminal asks once and remembers; `doctor` and a reconnect skip with `secrets SHOP_DB_PASSWORD is not set; run ksproxy secrets set SHOP_DB_PASSWORD` |
| `env` | `key`: a variable name | that variable, and nothing else |
| `file` | `key`: a path | the content of the file, one last line end taken off |
| `bash` | `args`: one line | the output of `bash -c "<args>"`, one last line end taken off; 120 seconds; without the credential variables in its environment |

- Every value: 1 byte to 64 KiB of UTF-8 without NUL, hidden in every answer, log and error.
- **A plain text only for `user`.** Any other key with a plain text is refused, without repeating it: `shop-db: credentials.password must be { from, key }, never the password itself`.
- **The old fields keep working**, with today's order of sources, and `start` and `doctor` warn once per field: `passwordEnv is old; write "credentials": { "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } }`. Old and new for the same key in one entry are refused.

## The keys

| Kind | Today | `credentials` |
| --- | --- | --- |
| `ssh` | `passwordEnv`, `identityFile` | `password`, `identityFile` |
| `kubernetes` | `kubeconfig` | `kubeconfig` |
| every `tunnel` (`kubernetes`, the service kinds, `portforwards`) | `tunnel.passwordEnv`, `tunnel.identityFile` | `tunnel.credentials.password`, `tunnel.credentials.identityFile` |
| `postgres`, `mysql`, `redis` | `uriEnv`, `user`, `userEnv`, `passwordEnv` | `uri`, `user`, `password` |
| `mongodb` | `uriEnv` | `uri` |
| `elasticsearch` | `userEnv`, `passwordEnv`, `apiKeyEnv` | `user`, `password`, `apiKey` |
| `rabbitmq` | `userEnv`, `passwordEnv` | `user`, `password` |
| `http` | `auth.bearerEnv`; `auth.scheme` + `auth.tokenEnv`; `auth.basicUserEnv` + `auth.basicPasswordEnv`; `auth.headerName` + `auth.headerEnv`; `secretHeaders` | `token` (+ `scheme`, `Bearer` when left out); `user` + `password`; `headers` (name to source) |
| `mcp`, remote | `tokenEnv`, `userEnv`, `secretHeaders` (`login` stays outside) | `token`, `user`, `headers` |
| `mcp`, local, and `command` | `env.NAME.fromEnv` | `env.NAME` takes a source object directly |
| `kafka` | `clientConfig` | `clientConfig` |
| a reviewer | `keyEnv` | `apiKey` |

The rules of today stay with the new keys: a `uri` refuses `host` and `port` beside it, a `user` with a `uri` needs a `password`, one source for two keys is refused, and so on.

## Files as secrets

- `kubeconfig`, `identityFile` and `clientConfig` take any source. `{ "from": "file", "key": "~/.kube/lab.yaml" }` is today's plain path: the file is given as it is. Every other source gives the content.
- `ksproxy secrets set NAME --from-file PATH` remembers a file. `ksproxy secrets` shows such a value by its size (`2.1 KiB`).
- At `start` the content goes to a private file: the session folder of the project (folder 0700, file 0600), with one line end at its end (OpenSSH refuses a key without it). It is removed when the target closes, at the end of `start`, and at the next `start`. A reconnect writes it again. After a crash it stays until the next `start`, and `doctor` says so.
- A kubeconfig that names another file by a relative path (`certificate-authority: ca.crt`, a `tokenFile`, an exec command `./get-token`) is refused at `start`, with the key: `LAB_KUBECONFIG: users[0].user.client-key is a relative path; use client-key-data or an absolute path`. Read with `kubectl config view -o json`, without `--raw`, so no secret is read.
- The agent never gets the path or the content; the session folder is already closed to `fileRoots` and to every rule.

## `ksproxy validate` (asked by the owner, 2026-12-22)

```text
$ ksproxy validate --project shop
--    inventory   OK      loaded, 5 targets, 1 reviewer
pg    shop-db     OK      user: plain; password: secret SHOP_DB_PASSWORD, remembered
http  jira        FAIL    token: env JIRA_TOKEN is not set
kube  lab         FAIL    kubeconfig: secret LAB_KUBECONFIG: users[0].user.client-key is a relative path
ssh   web1        WARN    passwordEnv is old; write credentials.password
http  grafana     OK      token: bash, ran, 41 bytes
3 of 5 targets OK, 1 warning
```

- **Checks:** the inventory loads (JSON, fields, `allow` and `block`, reviewers; an error is one `FAIL` line with the text of `start`); every credential of every target, reviewer and `tunnel`: `secret` remembered, `env` set and not empty, `file` readable with its size and form, a kubeconfig without relative paths; old fields get a `WARN` with the new form.
- **Runs** each `bash` source once (120 seconds, output hidden, only its size shown), so a password manager may ask to unlock. **Opens the store** to see what is remembered: no question with the keychain, one with a passphrase.
- **Never** contacts a target, opens a tunnel or a cluster, shows a value, or writes anything.
- **Arguments:** `--project NAME`, `--all-projects`, or none for the default project. Exit code 0 when every target is `OK` (a `WARN` counts as OK), 1 otherwise, 2 for a usage error.
- `doctor` stays the check that also connects.

## Decided by the owner (2026-12-22)

He approved this plan with these four answers:

1. The top-level `secrets` section (commands by name) stays for the old fields only; new entries use `{ "from": "bash" }`.
2. `ksproxy init`, the examples and the web page write the new form from this version on.
3. The old fields keep working, with the warning, until 1.0.
4. Build it now, before item 4, as the next minor version (0.24.0), released only after his yes.

## Steps

### Step 0: a trial

In throw-away containers of the `e2e` servers: `kubectl proxy` with a copy of a k3s kubeconfig in a 0600 file; `ssh` with a key file without its last line end; `kafka-topics` with `--command-config` on a copy; `bash -c` with a pipe and a failing command.

### Step 1: the sources

One module for `{ from, key }` and `{ from, args }`: the checks, reading each source, the `bash` run, the hiding, the texts of a missing or failed value. The old fields go through it too, with their own order.

### Step 2: the keys

`credentials` in every kind and in `tunnel`, `env` of `command` and of a local `mcp`, a reviewer; `credentialVariables`; the warning for old fields; the refusal of a plain secret.

### Step 3: the owner's commands

`ksproxy validate`; `ksproxy secrets set NAME --from-file PATH`; the size in `ksproxy secrets`; `ksproxy init`; `doctor`, a reconnect, `start -i` and the web page (names of secrets only).

### Step 4: files

The private file of `kubeconfig`, `identityFile` and `clientConfig`: writing, the last line end, removing, a reconnect, the check of relative paths.

### Step 5: review of steps 1 and 4 by Opus

As an agent that tries to read the private file, the output of a `bash` source, or a variable.

### Step 6: documents and test servers

`docs/SECRETS.md` first, then `docs/COMMANDS.md` (`validate`), every `docs/kinds/*.md`, `docs/TUNNELS.md`, `docs/PORTFORWARDS.md`, `docs/LOGIC.md`, `README.md`, `site/index.html`, `CHANGELOG.md`. In `scripts/e2e.sh`: each kind once with the new form, k3s with a kubeconfig from `ksproxy secrets`, OpenSSH with a key from `ksproxy secrets`, Kafka with its client file from `ksproxy secrets`, one `bash` source.

## Left out

- A plain value for any key but `user`.
- CA files (`caFile`, `extraCaFiles`): not secrets.
- Binary files (PKCS12 and JKS keystores): stay plain files.
- Windows: item 7 (also for `bash`).

## Done when

- The whole suite passes twice as a normal user with 100% coverage, but for the tests that fail on `origin/main` in the container too.
- Every old inventory of the tests still loads and works, with the warning.
- A trial through `validate`, `start`, `start -i`, `reconnect`, `doctor` and `portforward` works with each source and each file; a missing value; a failing `bash`; `kill -9` of `start`, then the next `start`.
- `scripts/e2e.sh` passes once on the final commit, with the test servers of step 6.
- One Opus review of the whole branch leaves no Critical or Important finding open.
- Released as a normal minor version (0.24.0) after the owner's yes.
