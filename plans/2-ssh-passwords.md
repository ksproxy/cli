# 2. Saved passwords for `ssh` servers

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `ssh-passwords`, tip `3417165`, started from 0.16.0.

**Begin so:** merge `origin/main` into the branch (tried with 0.17.0: no text conflict), then run the whole suite once. Nobody has run it on the result yet. When item 1 is not in `main` yet, merge the branch `wide-support` into it too.

| Step | State |
| --- | --- |
| 0, the trial | Done, in containers with OpenSSH 8.4 and 10.0 |
| 1, the helper and the socket (`08ae320`) | Done and reviewed |
| 2, `openMaster` (`099de7c`, `3417165`) | Done and reviewed |
| 3 `ssh` targets, 4 reconnect, 5 tunnels, 6 documents | **Open. Next is step 3.** Nothing half done exists. |
| 7, a suggestion without the field | Left out |

**Ask the owner first** (the next steps do not wait for it):

1. May Enter alone answer a question that does not look like a password question, for example `LDAP Password:` from a jump? An empty answer is then sent. The plan allows it. Proposal: keep it.
2. An entry under `portforwards` can name a new ssh server, or a new cluster with a `tunnel`. These open with `openMaster` too. May it have `passwordEnv`? Proposal: yes, the same field with the same meaning.

Tell him once that the field is called `passwordEnv`: the plan chose that name, he did not.

**What the trial showed:**

- When the helper fails, `ssh` really sends an empty password. The server's log does not show it, only `ssh -vvv` does. Ending the asking `ssh`, as the plan does, stops it, also at a jump.
- A server that offers both `keyboard-interactive` and `password` asks twice for a wrong password in one login. The rule that a second password question ends the login keeps it to one failure.
- `fail2ban` was not tried.

**Since this plan was written:**

- `ksproxy portforward` and `ksproxy --interactive` are new ways that open an ssh server. In the interactive screen `ssh` cannot ask in the terminal.
- `userEnv` and `uriEnv` exist on the SQL kinds: look at how they read and remember their variables.

**Models:** Sonnet for steps 3 and 6. Opus for steps 4 and 5 (a mistake sends a wrong password several times and locks the account) and for the reviews.

**Goal:** the password of an `ssh` server is typed once, hidden, kept in the ksproxy store, and used again at each `start` and `reconnect`.

**Architecture:** `ssh` can take an answer from a helper program instead of the terminal (`SSH_ASKPASS`). ksproxy gives it a helper that asks `ksproxy start` over a private socket. `start` decides per question: the password of this server gets the saved value, at most once per login; every other question goes to the owner's terminal. The password takes the way of every other secret: variable, `secrets` command, store, hidden question.

**Tech stack:** Node >= 24, no new package. OpenSSH 8.4 or later (2020-09-27) on the owner's machine, for servers that use this.

## Global constraints

- No new command and no new flag. One new field of the inventory, `passwordEnv`, in three places.
- An entry without the field works exactly as before: no helper, same arguments, same questions.
- 100% coverage of lines, branches and functions. Every changed function has its Mermaid diagram in `docs/LOGIC.md` updated in the same step.
- The password is never in an argument, an environment variable, a file in the clear, a log line, an error text, `session.json` or the audit log.
- **No empty password is ever sent to a server**, also when something breaks.
- Made-up values only (`web1.example.com`, `192.0.2.x`, `WEB1_PASSWORD`).

## Why

`openMaster` (`src/kinds/ssh/master.js`) runs `ssh -M -N -f` with the owner's terminal. `ssh` itself asks there, and ksproxy never sees the answer. So the password is typed at every `start`, and a `reconnect` cannot open such a server at all (`-o BatchMode=yes`): it ends `SKIPPED ssh exited with code 255`.

**A key is still the better way.** A password can be typed into a wrong place and guessed; a key cannot. The documents say so first. This plan is for servers where the owner cannot install a key.

## Decisions

| Question | Decision | By |
| --- | --- | --- |
| Save the password in the store | Yes, plan it | the owner |
| How a server is marked | A field `passwordEnv` with the name of the secret, as `postgres` and `mysql` have it | proposed |
| Where | `ssh` targets, the `tunnel` of service targets, the `tunnel` of `kubernetes` targets: all three open with `openMaster` | proposed |
| When it is saved | When `ssh` asked for it and the whole target opened, as every typed secret today | proposed |
| A wrong password | Sent once per login, and not again to the same server in the same `start`, so an account is not locked | proposed |
| Keys of the agent | With `passwordEnv` and no `identityFile`, `ssh` goes straight to the password | proposed |
| Unknown host key | Always the owner's answer, never accepted by a setting | proposed |
| Passphrase of a key | Not saved. `ssh-agent` and the macOS keychain do that already | proposed |
| One-time codes | Cannot be saved. Asked in the terminal at each `start`; a `reconnect` stops there | fact |

## 1. The field

```json
{ "name": "web1", "host": "web1.example.com", "passwordEnv": "WEB1_PASSWORD", "allow": ["uptime"] }
```

```json
"tunnel": { "host": "bastion1", "jumps": [], "passwordEnv": "BASTION1_PASSWORD" }
```

- The same rule for the name as `passwordEnv` of `postgres`.
- `ksproxy secrets set WEB1_PASSWORD`, the `secrets` commands of the inventory, the question of `start` and the hint in the list work without a change.
- Two entries may name the same secret: it is asked once.
- Targets behind one first server share one connection, so they must give the same `passwordEnv`, as they must give the same `identityFile` and `options` today (`checkSharedRoute`).
- **The host key.** With `passwordEnv`, `StrictHostKeyChecking` in `options` may only be `yes`, `true` or `ask`, in any letter case, or be left out. `no`, `false`, `off` and `accept-new` are refused: with them `ssh` gives the password to any server that answers at that address, and together with `UserKnownHostsFile=/dev/null` at every login. The owner's own `~/.ssh/config` can still set it; the documents say so.
- `jumps` do not get the field. Their `ssh` runs on the servers, with `BatchMode=yes`.

## 2. The helper

```mermaid
sequenceDiagram
  participant S as ksproxy start
  participant M as ssh -M
  participant H as helper
  S->>M: starts it, SSH_ASKPASS = helper
  M->>H: "root@web1's password: "
  H->>S: token, pid of the asking ssh, the question
  S-->>H: the password, or an answer typed by the owner
  H-->>M: one line
  M-->>S: logged in, goes to the background
```

**What `ssh` does** (read in `readpass.c`, `sshconnect.c`, `sshconnect2.c`, `ssh.c` and `readconf.c` of OpenSSH, December 2026):

- It runs the program of `SSH_ASKPASS` with one argument, the text of the question, and reads its first line, at most 1023 bytes. It cuts the answer at CR or LF.
- With `SSH_ASKPASS_REQUIRE=force` every question that goes through this reader comes to the helper: passwords, passphrases, the PIN of a security key, and the question on an unknown host key. None of them falls back to the terminal.
- **When the helper fails, `ssh` sends an empty password to the server.**
- `BatchMode=yes` switches passwords off, with a helper too.
- An `ssh` that this one starts for a `ProxyJump` gets none of its `-o` settings.

**The parts:**

| File | What it does |
| --- | --- |
| `src/ssh-askpass.js` (new) | The helper. Sends `{ token, pid, prompt }` as one JSON line to the socket. Writes the answer and a line end to stdout, exit 0. Anything else: no output, exit 1. |
| `src/kinds/ssh/askpass.js` (new) | The side of `start`: the socket `ask-sock` in the socket folder, the program file, one token per login, and the decision on each question. |
| `src/paths.js` | `ASK_SOCKET_NAME` and `askSocketPath`. |
| `src/kinds/ssh/master.js` | `openMaster` takes `askpass`; `closeStaleSockets` leaves `ask-sock` alone. |

**The program file** is `ssh-askpass` in the session folder, mode 0700. It is made after `emptyDirectory(sessionDir)` (`src/start.js:1419`) with a mode of its own (`writeFileAtomic` gives 0600), and `close` removes it.

```sh
#!/bin/sh
# Without an argument: the trial of ksproxy. ssh always gives one.
[ "$#" -eq 0 ] && exec 'NODE' --disable-sigusr1 'PATH/ssh-askpass.js'
[ "$SSH_ASKPASS_PROMPT" = none ] && exit 0
'NODE' --disable-sigusr1 'PATH/ssh-askpass.js' "$PPID" "$1" && exit 0
# No answer: the asking ssh is ended, as it would send an empty password.
case "$(ps -o args= -p "$PPID" 2>/dev/null)" in
  ''|*ssh*) [ "$PPID" -gt 1 ] && kill -KILL "$PPID" ;;
esac
exit 1
```

- **`$PPID` is the `ssh` that asks**, also when it is the one of a jump. Ending it is what keeps the promise "no empty password": ksproxy's own signal reaches only the `ssh` it started (`src/exec.js:110-114`), not the one of a jump. It also holds when `start` died, the socket is gone or Node was removed by an upgrade.
- **`ps` looks before the kill**, because that `ssh` may be gone already and its pid free, or another process may have taken over the shell. A machine without `ps` gives nothing, and then the kill still happens.
- **Before each login** ksproxy runs the file once without an argument, as a trial: the helper ends with 0 at once. When that fails the target is skipped: `the ssh helper cannot run in SESSION_FOLDER`. The trial must never reach the kill, since its parent is `ksproxy start`.
- `SSH_ASKPASS_PROMPT=none` is only a notice of `ssh` (touch the security key): it ends quietly.

**The environment of that `ssh`:** `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE=force`, `KSPROXY_ASK_SOCKET`, `KSPROXY_ASK_TOKEN`. `SSH_ASKPASS_PROMPT` of the owner is taken out: `ssh` sets it only for a notice, and an inherited `none` would give an empty password. The token is 32 random bytes, belongs to one login and is worth nothing once that login ended. `ssh` stays in the background with it, so it must not be the password itself.

**The socket** follows `src/control.js`: one line in, at most 4 KiB, one line out, limits on time and number of connections. The limit on the line also keeps the regular expression below fast. It exists only when a chosen target has the field.

**The arguments of this `ssh`:**

- before the owner's `options`: `-o BatchMode=no` (his `~/.ssh/config` may say `yes`) and `-o NumberOfPasswordPrompts=1`;
- after them, without an `identityFile`: `-o PreferredAuthentications=keyboard-interactive,password`. Then no key of the agent, no passphrase and no PIN comes before the password, and a server does not close the login after too many keys. An owner who needs a key and a password gives `identityFile`, or sets `PreferredAuthentications` in `options`, which wins.

**The decision on one question.** `start` gives the password only when all of this is true:

1. The token is the one of a login that runs now.
2. `pid` is the `ssh` that ksproxy started itself. `spawn` gives it at once, and it cannot be reused while `run` waits for it. The `ssh` of a `ProxyJump` has another pid, so a jump never gets the password of the server behind it. The name in the question is no proof: a server writes its own text.
3. The question has the form of a password question:
   ```js
   // "root@web1's password: ", "(root@web1) Password: ", "Password:", "Password for root@web1:"
   const PASSWORD_RE = /^(?:\([^()\s]+@[^()\s]+\) )?(?:\S+@\S+'s )?password(?: for \S+)?: ?$/i;
   ```
   An old or new password, a one-time password, a passphrase and a PIN do not match. Neither do `Enter password:`, `LDAP Password:` or another language: those are asked in the terminal each time, which is safe.
4. The password was not given yet in this login.

| What came | At `start` and `doctor` | At a `reconnect` |
| --- | --- | --- |
| The password question, first time | the saved value | the saved value |
| The password question again | the login ends: `the server refused WEB1_PASSWORD` | the same |
| Any other question of this login (host key, code, passphrase, a jump) | asked in the owner's terminal, hidden; never saved | the login ends: `ssh asked a question that a reconnect cannot answer` |
| The same, and `start` has no terminal | the login ends: `ssh asked a question, and ksproxy start has no terminal` | |
| A wrong token | the connection is closed, nothing is said | the same |

**A question in the terminal:**

- `other(text, { stop })` takes `terminal.exclusive` and `terminal.ask(text, { stop })`. `stop` fires when that `ssh` ends, when the helper's connection closes, and when the login ends. Without it the question would outlive the 120 s of `run`, keep the terminal, and stop the other projects of a `start --all`.
- The text of `ssh` has several lines (a fingerprint). It is split into lines first, each one cleaned by `sanitizeForTerminal` and cut, and the first one names the target.
- What the owner types is not shown, also not a `yes` for a host key. The question ends with `(hidden)`.
- Enter alone at a question that matches `PASSWORD_RE` (a jump's password) is no answer: the login ends, and no empty password is sent. At every other question it is an answer, an empty line. A cancelled question is never an answer.

**How a login ends, and what it says.** `openMaster` gives the text of the login before its own `stopped`, and a stop by the owner stays `stopped`.

| What happened | Text |
| --- | --- |
| The password question came twice | `the server refused WEB1_PASSWORD` |
| The value was given, then `ssh` failed | `ssh exited with code 255 after it got WEB1_PASSWORD; if the server refused it, replace it` |
| The question was not answered in time, or was cancelled | `the question of ssh was not answered` |
| The question was longer than 4 KiB or could not be read | `ssh asked a question that ksproxy cannot show` |
| The helper failed in another way | `the ssh helper gave no answer` |
| It failed before the value was asked for | `ssh exited with code 255`, as today |

The row `after it got` counts only when no other row gave a text. It is the usual one for a wrong password: a server with password login only asks once, and `ssh` then ends with 255. It is no proof, since a busy port of a cluster tunnel ends the same way (`ExitOnForwardFailure=yes`). A way out follows on its own line, by where the value came from (`src/secret-sources.js`): `ksproxy secrets set WEB1_PASSWORD` for a typed or stored one, the variable, or the command. For this `readSecrets` passes on `from` (it drops it today, `src/start.js:363-367`), and a way out is printed for a failed `open` (`817-820`) and for a first server (`664`), where today only a failed tunnel has one.

**Not twice to the same server.** An `ssh` target, a cluster tunnel and a service tunnel to one server are three logins. After a login that got the value and failed, every other login to the same server with the same name is skipped in this `start` of this project: `not tried: an earlier login to web1.example.com failed after it got WEB1_PASSWORD`.

- "The same server" is the name of the secret, `host`, and the `User` and `Port` in `options`: another login is another account.
- A value that already logged in to that server in this `start` is never marked as wrong.
- `openCluster` looks at `tunnel.localPort` with `portListening` before the `ssh`, as it does for `proxyPort` (`src/kinds/kubernetes/cluster.js:1302`), when the entry has the field. Else a busy port would look like a wrong password and skip good targets.
- A `reconnect` looks the value up again and may try again.

**The value** must be one line of at most 1023 bytes without CR, LF and NUL. Another one is refused before `ssh` starts: `WEB1_PASSWORD cannot be an ssh password: it has a line end or is longer than 1023 bytes`.

**An older OpenSSH** ignores `SSH_ASKPASS_REQUIRE` and asks in the terminal by itself. `start` and `doctor` run `ssh -V` once when a chosen target has the field. Below 8.4: `SKIPPED passwordEnv needs OpenSSH 8.4 or later on this machine`. A version that cannot be read counts as new enough.

## 3. What the owner sees

First start:

```
WEB1_PASSWORD for web1 (hidden, Enter to skip):
remembered WEB1_PASSWORD
```

Then nothing is asked.

When an entry has `identityFile` too and the key was enough, the typed value was never tried. It is not saved, and a `WARN` says `WEB1_PASSWORD was not needed: ssh logged in without it`.

When the login worked but the target did not open (`init` failed, `kubectl proxy` did not start), the value is not saved either and is asked again at the next `start`, as for every kind today.

## 4. Steps

Each step ends with the whole suite, its diagrams in `docs/LOGIC.md`, and a commit. Steps 1 to 6 are one release.

### Step 0: a trial of what the sources do not answer

**Done, see the state above.** It ran in Linux containers with `sshd`, a made-up user and a made-up password, and the program file of section 2, without code of ksproxy. The points were:

1. The exact text of the password question, with `PasswordAuthentication` and with `KbdInteractiveAuthentication`, on the OpenSSH of Ubuntu 22.04 and 24.04, and on macOS.
2. A server with password login only: one wrong password, and what `ssh` and `sshd` say.
3. The helper gives no answer: the log of `sshd` shows no login with an empty password. The same at the jump server of a `ProxyJump`.
4. How `sshd` logs and counts a login that is ended at the question, and whether a lock-out tool such as `fail2ban` counts it.
5. An unknown host key: the question comes to the helper, and `yes` is taken.
6. An `ssh-agent` with many keys, with and without `PreferredAuthentications`.

### Step 1: the helper and the socket

`src/ssh-askpass.js`, `src/kinds/ssh/askpass.js`, `src/paths.js`, `closeStaleSockets`.

```js
// One per start (or doctor run of a project). login gives the parts of one ssh login.
askpassServer({ env, sessionDir })  // -> { login, close }
login({ target, password, other })
// password: { name, value }; other: async (text, { stop }) => string | null, or null at a reconnect
// -> { env, started(pid), signal, result(), end() }
// result(): { asked: boolean, given: boolean, error: null | text }
// close ends every login that runs, then closes the socket, then removes the program file
```

Tests, each seen failing first: the four rules of the decision one by one; the second question; every row of the tables; a wrong token, two logins at once with each its own token, a token after `end`; a line of more than 4 KiB, no line, a broken line; the helper with no socket, a closed one and no answer, and that the asking process is ended each time (a stand-in named like `ssh`, also as the child of another one), while a process of another name is left alone; the trial with Node gone, which leaves its caller alive; a path with a space and a quote in the program file; its mode; `SSH_ASKPASS_PROMPT=none`; the value in no argument, variable or file.

### Step 2: `openMaster`

- `openMaster({ ..., askpass })`: the trial of the program file, the environment, the arguments, the signal, the pid, the texts. `run` gets `onSpawn(pid)`.
- `test/fixtures/fake-ssh.js`: a mode that runs `SSH_ASKPASS` as `ssh` does, with the texts found in step 0, and one that does it from a child, as a jump.
- Without `askpass` the arguments and the environment are the same as before, byte for byte.

### Step 3: `ssh` targets

- `src/kinds/ssh/index.js`: the field, the rule on `StrictHostKeyChecking`, and `secrets(target)`, which is `{ env: [passwordEnv], files: [] }` or both empty. It is the first kind that is not brokered and has secrets; `docs/KINDS.md:281` allows it.
- `src/start.js`: one `askpassServer` per project, given in the context of `open`; closed at the end. `openTarget` passes on `unusedSecrets: [name]` of `open` (it drops fields it does not know, `836-838`), and `sources.remember` leaves those out.
- The warning on a short secret (`hiding it in output can give it away`) is skipped for a kind that is not brokered: nothing of it is hidden there.
- `src/doctor.js`: the same server in its own folder. Without a value: `WEB1_PASSWORD is not set`, as for every secret there.

### Step 4: reconnect

`openFresh` looks the secret up again. With the field: no `BatchMode=yes`, no `noQuestionEnv`, `other` is `null`. Without it nothing changes. Tests: a saved value opens the server again; a changed password ends with the text "after it got"; a code ends with its text; a stop during the login leaves no `ssh` behind.

### Step 5: the tunnels

- **Service tunnels:** the field in `TUNNEL_KEYS` and `frozenRoute`, and in `checkSharedRoute` (`test/identity-file.test.js:356` pins its text).
- **`credentialVariables`** gets the routes as a second argument where `validateInventory` calls it (`src/inventory.js:211`, before `ROUTES.set`). Every other caller reads `ROUTES`, and it throws when they are missing, as `tunnelRoute` does: a name that is missed quietly would leave the variable in the environment of `kubectl proxy`.
- **`keptValues`** (`src/start.js:316-326`) adds the `passwordEnv` of each route, else a value from a variable is lost for the reconnect.
- **`openFirstServers`** looks the value up before it opens a server, and asks `stopped()` once more after that, as `openTarget` does (`start.js:776`). Only `start` gives it the function that remembers; `doctor` uses the same code and saves nothing. A missing value is kept as the failure of that server, so each target behind it is skipped with the reason. `sharedMasters` passes on `unusedSecrets` too.
- **At a reconnect** the call `masters.openAgain(...)` (`src/start.js:1949`) moves into `openFresh`, inside its credentials and its `ctrlCCancels`: else a Ctrl-C at the passphrase of the store would stop the whole `start`. Two things move with it, in this order: the check on `stopping` after it (`1950-1955`), as `return { late: true }`, and the fresh read of the ports (`1956`), which must stay just before the open of the target. The call gets a function that looks the value up only when a new connection is opened, as a connection that still answers is kept.
- **Cluster tunnels:** the field in `TUNNEL_KEYS` of `src/kinds/kubernetes/index.js`, `secrets(target)`, and `askpass` in `openCluster`.
- Tests: two targets behind one server, one question; a different `passwordEnv` behind the same server is refused; a wrong value is sent to one server once, with all three uses in the inventory; the variable never reaches `kubectl`, a local client or another program.

### Step 6: documents and the test servers

- `docs/kinds/ssh.md` (the sentence "There is no secret in the entry" and what a reconnect does), `docs/kinds/kubernetes.md`, `docs/TUNNELS.md`, `docs/RECONNECT.md`, `docs/SECRETS.md`, `docs/DOCTOR.md`, `docs/AGENT-SETUP.md`, `docs/KINDS.md`, the line on `ssh` passwords in `README.md`, `CHANGELOG.md`.
- A program of the owner's own in place of `ssh` (`KSPROXY_SSH`) must `exec` the real one. Else the pid does not match: the password is asked each time and a reconnect fails.
- `SECURITY.md`: the password is in the memory of `start` while it runs; only the server itself gets it, after `ssh` checked its host key; during a login another process of the same user can read the token, and such a process is out of scope there already; with a store in the keychain it can ask for the value, as for every secret.
- The test servers (`e2e/`): one user with a password on one server, one behind a `ProxyJump`, a wrong password, and a search for the value in every log and file (`e2e/driver/leaks.js`).

### Step 7, only if he wants it: ksproxy suggests it by itself

Without the field ksproxy cannot see that `ssh` asked for a password. It could, if every `ssh` with a terminal went through the helper: every question is then shown by ksproxy, and after a login with a password one line says

```
web1 logged in with a password; add "passwordEnv": "WEB1_PASSWORD" to its entry and ksproxy remembers it
```

This changes how every `ssh` target asks, also for owners who use keys with a passphrase or a security key. So it comes after the first steps are in use, not with them.

## Left out

- Passwords for `jumps`: they run on the servers.
- Passwords for a `ProxyJump` in `options`: asked in the terminal at each `start`.
- Passphrases of keys: `ssh-agent`.
- Windows: which kind of file can be the helper there belongs to the trial of item 7. A `#!/bin/sh` file does not work there.

## Done when

- The suite passes as a normal user with 100% coverage, but for the tests that fail on `origin/main` in the container too.
- A trial in containers through `ksproxy start`, `reconnect`, `portforward` and `doctor` works: a saved password, a wrong one, a changed one, a jump, an unknown host key.
- `scripts/e2e.sh` passes once on the final commit, with the test servers of step 6.
- One Opus review of the whole branch, also as a false ssh server and as a jump that asks for the password, leaves no Critical or Important finding open.
