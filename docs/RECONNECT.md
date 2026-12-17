# Connect one target again: `ksproxy reconnect`

Close one target of a running `ksproxy start` and open it again, with a new credential if you have one. It is a command for your own terminal.

```
ksproxy reconnect [--project NAME] TARGET
```

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [When to use it](#when-to-use-it)
- [The same name in more than one place](#the-same-name-in-more-than-one-place)
- [Which targets](#which-targets)
- [What it prints, and the exit code](#what-it-prints-and-the-exit-code)
- [What `start` does](#what-start-does)
- [Where the credential comes from](#where-the-credential-comes-from)
- [A target through a cluster](#a-target-through-a-cluster)
- [What the agent sees](#what-the-agent-sees)
- [What it never does](#what-it-never-does)

## In short

- **One target, one command.** Only the target you name is closed and opened. It comes back at the same address: the same record, the same socket or port, and a new connection behind it.
- **Only you can ask.** The command talks to a private socket of your own session. The agent has no tool for it.
- **It never asks for a secret.** The credential is looked up again from its sources. A name that no source gives is `NAME is not set`, and the target is `SKIPPED`.
- **The agent waits.** While the target is `connecting`, a call to it is refused at once, and the agent may try again a little later.

> [!IMPORTANT]
> A reconnect happens only when you run the command. The listener of `--listen` has no way to ask for it.

## Set it up

Nothing to set up: `ksproxy start` must run, and the command works from any other terminal.

1. Look at the terminal of `start`. A target that fails shows `DOWN` with a reason.
2. Fix the cause. For a token that the store keeps, run `ksproxy secrets set NAME`.
3. Connect the target again:

   ```
   ksproxy reconnect web1
   ```

4. Read the result line: `ssh web1 UP` (exit 0), a `WARN` line such as `mcp cloudflare WARN review is off: the review service is not running` (also exit 0, as the target is open), or a `SKIPPED` line (exit 1).

```
19:02:41  mcp   cloudflare  DOWN              the server refused the token   (terminal of start)

$ ksproxy secrets set CLOUDFLARE_API_TOKEN                                (another terminal)
remembered CLOUDFLARE_API_TOKEN, ab***z
$ ksproxy reconnect cloudflare
mcp cloudflare UP
```

> [!TIP]
> A target whose server was down needs only `ksproxy reconnect`, once the server is back.

## When to use it

A target stops working while `start` runs, for example because its token was replaced on the server, or its server was restarted.

| You want | Run |
|---|---|
| A new token that the store keeps | `ksproxy secrets set NAME`, then `ksproxy reconnect TARGET` |
| The server is back | `ksproxy reconnect TARGET` |
| A port for yourself (a port forward with a `localPort`) | `ksproxy reconnect web1-ui`: it closes the port, opens its route again and then the port |
| The same from a screen | `r` on a target in `ksproxy --interactive`, also for a project of another terminal ([INTERACTIVE.md](INTERACTIVE.md)) |

The ports of `ksproxy portforward` (without a start) have no reconnect: end it with Ctrl-C and run it again ([TUNNELS.md](TUNNELS.md#ksproxy-portforward-your-ports-without-a-start)).

The command takes one target name, of any kind, and `--project NAME` as the other commands do (`default` is the default inventory). A name is as the inventory rule allows it: lower case letters, digits and `-`, 1 to 31 characters, the first one a letter or a digit. A list of projects such as `--project a,b` is refused, as for every command but `start`, `doctor` and `portforward`.

<details>
<summary>Usage errors, word for word</summary>

Any other line of arguments (no name, two names, a word that starts with `-`) is a usage error: the text, then the usage of ksproxy, and exit code 2.

```text
$ ksproxy reconnect
usage: ksproxy reconnect [--project NAME] TARGET
$ ksproxy reconnect --project a,b web1
a list of projects works only with start
```

</details>

## The same name in more than one place

- **`--project NAME` names the project.** Only that project's running session is looked at.
- **Without `--project`,** the command looks at every running session, as `ksproxy status` does. When exactly one of them selects a target of that name, the request goes to that one.
- **More than one project has the name:** nothing is sent, exit code 1. The projects are listed with `default` first and the others by name, in the order of `ksproxy status`.
- **No project has it:** exit code 1.
- **It never guesses.** Inside one project a name is one target (the inventory file allows a name once, whatever the kind), so a name and a project always mean one target. Two projects may use the same name, and then `--project` tells them apart.

```
ksproxy reconnect --project shop web1
```

| Case | Text on stderr |
|---|---|
| More than one project | `web1 is in more than one running project (default, ops, shop): add --project NAME` |
| None, without `--project` | `no running session has a target named web1` |
| None, with `--project` | `web1 is not part of the running session` |

<details>
<summary>Sockets and what is remembered</summary>

- **Each project has its own control socket,** in its own state folder, also when one `start` runs several projects (`--project shop,ops`). A reconnect of `web1` of `shop` closes and opens nothing of `ops`. When one session stops, the control socket of a session of another `start` still answers.
- **A value remembered in the store** is kept by its variable name for the whole user, so a reconnect in any project reads the same value for that name.
- **A browser login** is kept for its project and its target: `cloudflare` in `shop` and `cloudflare` in `ops` are two logins.

</details>

## Which targets

The command asks for the targets in the list `selected` of the file `session.json` of the running session: the whole selection, in its order, with the kind and the name of each. It does not read the inventory to find the target. It reads the inventory files only to keep credential variables out of the environment of the browser opener ([A new browser login](#a-new-browser-login)).

- **In `selected`:** asked for, also when it is not among the `targets` of the file.
- **Not in `selected`:** refused by the command itself, before anything is sent.
- **No `selected` list in the session file:** cannot be asked. With one session found, or with `--project`, the text is `the running start does not take reconnect requests: stop it and start it again`, exit code 1. Among several sessions, one without the list counts as a session that selects nothing.
- **No session at all:** `no session — run: ksproxy start`, or `ksproxy start --project NAME` for a project, exit code 1 (the text of `ksproxy status`).

```text
$ ksproxy reconnect web1
no session — run: ksproxy start
$ ksproxy reconnect --project shop web1
no session — run: ksproxy start --project shop
```

## What it prints, and the exit code

The command opens the private socket of the session, `s/ctl-sock` in the state folder of the project, sends one line with the target name, and waits for the answer. It has no time limit of its own. Ctrl-C ends the command. Each line of the answer is one of these:

| The answer | What the command does |
|---|---|
| A result line, such as `ssh web1 UP` | Prints it on stdout. |
| An error text, also a `WARN` line before the result ([What `start` does](#what-start-does)) | Prints it on stderr. |
| A wait for the passphrase | Prints `waiting for the passphrase of the store in the terminal of start` on stderr. |
| A login address ([A new browser login](#a-new-browser-login)) | Prints `open this address in a browser to log in:`, the address and `waiting for the login in the browser` on stderr, and opens the browser at the address. |
| The end, 0 or 1 | Stops, with that exit code. |

Other endings, all with exit code 1 and a text on stderr:

| Cause | Text |
|---|---|
| No program listens on the socket, or the path of the socket is too long | `the running start does not take reconnect requests: stop it and start it again` |
| The connection closes before the end, a line is not one that the command knows, or a login address is not an `http` or `https` address that can be shown | `the running start stopped before the reconnect ended` |
| More than 8 requests are open at once on the control socket of a session | The same text, though `start` still runs. Run the command again in a moment. |

> [!IMPORTANT]
> An address that is not an `http` or `https` address is not printed and not opened. Every text of the answer is shown with each control character written out as `\uXXXX`, by the rule for the log lines shown in a terminal (`ksproxy log` and the terminal of `start`). So nothing it prints can move the cursor, change a colour or set the title of the terminal.

## What `start` does

The running `start` opens its control socket, `s/ctl-sock` (mode 0600), once the session is ready, after its `READY` line. For one request, it does this:

1. **Finds the target** among the targets selected at the start. A name that is not one of them gets `web1 is not part of the running session`. A target that is being connected again already gets `web1 is being connected again already`. Both end with exit code 1, and nothing is done.
2. **Writes `target_reconnect`** to the audit log, with the message `the owner asked to connect this target again`. The terminal of `start` and `ksproxy log` show it as `REOPEN`.
3. **Marks the target `connecting`.** A new call of the agent to it is refused at once ([What the agent sees](#what-the-agent-sees)). The health check leaves it alone.
4. **Ends running calls.** A call of a brokered kind that already runs gets up to 3 seconds to end. A call still running then is cut.
5. **Closes the target,** with its own tunnel when it has one. A shared ssh connection under several targets is not closed when it answers ([TUNNELS.md](TUNNELS.md#when-the-shared-connection-drops)).
6. **Opens it again** as `start` opens a target, with the credentials looked up again ([Where the credential comes from](#where-the-credential-comes-from)).
7. **Writes the session record again:** `session.json`, `AGENT.md`, and the files of the target's kind (for example `ssh_config` for an ssh target). The other targets keep their records as they were.
8. **Sends the result line,** such as `ssh web1 UP`, then the end: exit code 0 when the target is open, else 1.

> [!IMPORTANT]
> `OPENING` shows the description and never the connection. A warning about a short secret names the variable or the file, never the value. When a step fails inside `start`, the error itself is not shown.

The terminal of `start` shows the same lines as at `start`, after its table:

```text
19:03:10  mcp   cloudflare  REOPEN            the owner asked to connect this target again
19:03:12  mcp   cloudflare  UP                Cloudflare, 1 of 12 tools
```

> [!WARNING]
> A reconnect does not work out again the files that ksproxy protects: it uses the ones that `start` found when it began. If another inventory file could not be read as `start` began, fixing it and a reconnect are not enough: a Kubernetes target with `fileRoots` opens but `--from-file` is refused with `--from-file is refused: the files that ksproxy protects could not be worked out`. Stop `start` and start it again.

When the open fails, the target is as a target skipped at the start, and stays in `selected`, so it can be connected again.

<details>
<summary>A target that failed to open</summary>

> [!WARNING]
> A reconnect does not work out again the files that ksproxy protects: it uses the ones that `start` found when it began. If another inventory file could not be read as `start` began, fixing it and a reconnect are not enough: a Kubernetes target with `fileRoots` opens but `--from-file` is refused with `--from-file is refused: the files that ksproxy protects could not be worked out`. Stop `start` and start it again.

When the open fails, the target is as a target skipped at the start: it leaves `session.json`, `AGENT.md` and the files of its kind (a file of the kind that no longer has a target, such as `mcp-tools.json`, is removed), the health check and the calls. It stays in `selected`, so it can be connected again. A target that was skipped at the start and now opens joins the session in its place in the order of the selection.

</details>

> [!NOTE]
> If you end the command with Ctrl-C, the reconnect goes on inside `start` all the same.

<details>
<summary>When the control socket cannot be opened, or several projects start</summary>

- **Socket not opened:** `start` says `reconnect is off: the control socket could not be opened` in its terminal and runs on without it. The command then says that the running `start` does not take reconnect requests. A `start` that could open nothing ends with `nothing could be opened`, and opens no control socket.
- **Several projects** (`--project shop,ops`): each project opens its socket once it is ready. A reconnect asked while another project of the same `start` is still starting waits until every project is ready. Until then nothing is changed, nothing is sent, and the target keeps working. A stop ends that wait at once.
- **At a stop:** the stop is asked first, and then the control socket is closed before the other steps of the clean-up.

</details>

<details>
<summary>Step 3 and 4: calls that run, and what the agent gets</summary>

- **Step 3.** When the target was open, its record in `session.json` gets `"state": "connecting"`, and a new call of the agent to the target, of any kind, is refused at once, for example `REFUSED (mcp cloudflare): this target is being connected again by the owner; try again in a moment`. The result of a health check that was running when the reconnect began is dropped: it gives no `DOWN` or `UP` line.
- **Step 4.** A call that ends in 3 seconds is answered as usual. A call still running then is cut: the agent gets, for example, `REFUSED (mcp cloudflare): the call failed inside the session`. Its entry in the audit log has the reason `the target was connected again during the call` and the short reason `target reconnected`. `start` then waits up to 3 seconds more for the cut call to end. A call to any other target runs as usual.
- **Calls run by `ksproxy mcp` itself** (an ssh, Kubernetes or local target) are neither waited for nor cut. A call of ssh or Kubernetes ends when the connection under it is closed in step 5. A command of a local target runs on until it ends or reaches its time limit, as a local target has nothing to close.

</details>

<details>
<summary>Step 5: when the close does not end</summary>

When the close of the kind fails in a way that it reports later, or does not end within the time limit of its kind, it counts as done, as it does when `start` stops, and the reconnect goes on to open the target. A close that throws ends the reconnect (see the fold about a failure inside `start`). A shared ssh connection that does not answer is closed and opened again, once ([TUNNELS.md](TUNNELS.md#when-the-shared-connection-drops)).

</details>

<details>
<summary>Step 6: the lines of the open</summary>

- **Audit log:** `target_opening` with the connection, then `target_up`, a `target_warn` in place of it, or `target_skipped` with the reason.
- **Terminal:** `UP` with the description and the count of the target, a `WARN` in place of `UP`, or `SKIPPED` with the reason.
- **`OPENING`** shows the description and never the connection. It appears only when the target is still opening after 2 seconds, or at once for an ssh target, a target with a `tunnel` and a Kubernetes target with its own ssh tunnel.
- **A refusal once the target is open** (for example a browser login that has already ended): the reconnect fails, the new connection is closed, and `start` writes `SKIPPED` with the reason of the refusal, such as `mcp cloudflare SKIPPED the login ended: log in again`. It writes no `DOWN` line. The terminal shows `UP` first, then that `SKIPPED` line, and the audit log `target_up`, then `target_skipped`: the target had opened before the refusal was known, as an open of `start` itself shows `UP` first.
- **A server that answers `401` at the open itself** (a credential that is still bad) is not such a refusal. The open fails, and the result is `SKIPPED` with the general text of an open that failed, as at `start`, for example `mcp cloudflare SKIPPED the MCP server could not be reached; the reason is in the start terminal`. Only a refusal that comes once the target is open has the texts of a refused credential.

</details>

<details>
<summary>Step 8: the result line and the warnings</summary>

- **A target that opened:** the result is the last `WARN` line of this list that `start` wrote for it: the `WARN` in place of `UP`, `WARN review is off: ...`, `WARN calls are off: ...`. With none of them, it is `UP`.
- **More than one `WARN`:** each earlier one is sent first as an error text, such as `mcp cloudflare WARN review is off: the review service is not running`, so the command prints it on stderr before the result, in the order `start` wrote the lines.
- **A short secret.** A warning that a credential holds a secret shorter than 8 characters, such as `mcp cloudflare WARN CLOUDFLARE_API_TOKEN holds a secret shorter than 8 characters: hiding it in output can give it away`, or a secret with a part shorter than 8 characters (`... holds a secret with a part shorter than 8 characters: ...`), is never the result. When `start` wrote one for this open, it is sent as an error text too. The text names the variable or the file, never the value.
- **No other line is sent,** such as a warning of the rules.
- **A target that did not open:** the result is the `SKIPPED` line, and no warning is sent.

</details>

<details>
<summary>When a step fails inside `start`</summary>

A step can fail in a way that is not a failed open: for example the session folder cannot be written, or the close of the kind throws. Then `start`:

1. ends the brokered calls that still run on the target, as in step 4, when that step had not run yet;
2. tries a close of the connection it holds (one more time for a connection whose own close threw);
3. skips the target and writes `SKIPPED the reconnect failed inside start` for it.

The result line is `KIND TARGET SKIPPED the reconnect failed inside start` with exit code 1. When that close throws too, the connection stays as it is: nothing more can be done for it. The error itself is not shown.

The target can be connected again: run `ksproxy reconnect` again once the cause is gone. When it keeps failing, stop `start` and start it again. When the session folder cannot be written, `session.json` keeps what it said before, for example `"state": "up"` or `"state": "connecting"`: the record is written again at the next write that works.

</details>

<details>
<summary>After a successful open: health, logins, review, calls, protected files</summary>

- **Health.** The health check checks the new connection from its next round. A target that was `down` because its credential was refused is `up` again: its new record has no `reason`, and a refusal that still comes from the closed connection changes nothing.
- **A renewal of a browser login** that was under way on the closed connection writes its new tokens to the store only when the store still holds the login it started from. The new connection then takes them at its next renewal. When the store holds another login, such as the one the reconnect made in the browser, it writes nothing. It also writes nothing when the remembered login was removed from the store while that renewal was under way: by hand, or by `ksproxy secrets forget PROJECT/TARGET` once it gave up waiting 30 seconds for the lock of the renewal.
- **A server that takes a long token only once:** the new connection then holds a used one and goes `DOWN` with `the login ended: log in again` at its next renewal. Run `ksproxy reconnect TARGET` again: with no remembered login, it logs in through the browser.
- **Review.** A target with `review` gets its review again when the review service of `start` runs and `start` holds the key of its reviewer, or the reviewer needs none. `start` writes the `REVIEW` line after the `UP` line, or after the `WARN` line in its place. The key is not looked up again. Else `start` writes `WARN review is off: the review service is not running` or `WARN review is off: the running start holds no key of the reviewer REVIEWER` after it, and the target runs with its allow list only ([MODEL-REVIEW.md](MODEL-REVIEW.md#after-a-reconnect)). The `REVIEW` line is never the result.
- **Calls.** When the call service of `start` could not start, a brokered target that opens gets the line `WARN calls are off: could not start the call service` again, as at the start.
- **The result shows it.** The last of these `WARN` lines is the result, so the command shows that review or calls are off: for example `mcp cloudflare WARN review is off: the review service is not running` on stdout, with exit code 0, as the target is open. The terminal of `start` and the audit log show `UP` and then these lines.
- **Protected files.** A reconnect does not work out again the files that ksproxy protects: it uses the ones that `start` found when it began. So when another inventory file could not be read as `start` began, fixing that file and a reconnect are not enough. A `local` target and a `sqlite` file on this machine stay `SKIPPED` with `cannot read FILE to protect the files it names`, which still names that file. A Kubernetes target with `fileRoots` opens, but `--from-file` is refused with `--from-file is refused: the files that ksproxy protects could not be worked out` ([kubernetes.md](kinds/kubernetes.md#at-a-reconnect)). Stop `start` and start it again.

</details>

### When `start` stops during a reconnect

When `start` stops while a reconnect runs (Ctrl-C in its terminal, for example), it closes its control socket first. The command says `the running start stopped before the reconnect ended`, and a new request finds nothing listening. Then, as at every stop, `start` closes its call service: no new call of the agent is taken. A call that runs, on the reconnected target as on any other, is ended by the stop and audited with the short reason `session stopped`. Then `start` waits for the reconnect, at most 30 seconds. Nothing is opened once the stop began. Then `start` closes its other targets as usual, so no connection of the reconnect is left open.

<details>
<summary>What the wait does</summary>

- A wait for a running call ends once the stop ended that call, or after at most 3 seconds.
- A close that has begun is waited for.
- An open that has begun is told to stop, as the opens of `start` are at a stop. A connection that still opens then is closed again.
- An open that fails once it was told to stop writes no line and no audit entry, for every kind, also when it fails in its tunnel step. A fault inside `start` itself, `the reconnect failed inside start`, is still written.
- A question for the passphrase of the store that the reconnect asks ends at once. So do the wait and the question of a browser login.
- No line that the open says once the stop began is written, such as `the login was not remembered: ...` after a stop at the question for a new passphrase.

Then `start` closes its other targets as usual, so no connection of the reconnect is left open, and it writes nothing about the reconnect after its `CLOSED` line. Should an open or a close of a kind not end within those 30 seconds, `start` goes on without it and writes nothing more about it. A connection that such an open gives later is closed when it comes.

</details>

## Where the credential comes from

A reconnect looks the secrets of the target up again, in this order:

1. The value that its variable had when `start` began.
2. The command that the inventory names for it, run again without the terminal.
3. The value remembered in the store, read again.

It never asks for a secret: a name that no source gives is `NAME is not set`, and the target is `SKIPPED`.

| Your credential comes from | At a reconnect |
|---|---|
| The store | Run `ksproxy secrets set NAME`, then `ksproxy reconnect TARGET`. |
| A command | It runs again, so a new value in your password manager is used. Its input is not the terminal and its stderr is not shown, so a command that must ask you something fails. |
| A variable | It keeps the value it had when `start` began: a variable cannot change while `start` runs. Stop `start` and start it again with the new value. |

```
ksproxy secrets set CLOUDFLARE_API_TOKEN
ksproxy reconnect cloudflare
```

> [!IMPORTANT]
> A one-time code cannot be saved, so a server that asks one is not opened again by a reconnect: run `ksproxy start` again.

<details>
<summary>A saved ssh password</summary>

It applies to `passwordEnv` of an `ssh` target, of the `tunnel` of a service target or a `kubernetes` target, or of an entry under `portforwards` ([A saved password](kinds/ssh.md#a-saved-password)). It is looked up again by the same three sources, and given once to the ssh that logs in, without `-o BatchMode=yes`.

- **Any other question of that ssh** (a host key, a one-time code, a question of a jump) ends the login with `ssh asked a question that a reconnect cannot answer`, since a reconnect cannot ask.
- **With an `identityFile` and no value found,** the reconnect tries the key alone; the text of a failure then adds why the password was not given. `start` does the same when it cannot ask for the value.
- **Without an `identityFile`,** a missing value is `NAME is not set` and the target is `SKIPPED`.
- **A value that the server refused** ends `ssh exited with code 255 after it got NAME; if the server refused it, replace it`, with the way to replace it on the next line: `ksproxy secrets set NAME` for a stored value, then `ksproxy reconnect TARGET` again. A reconnect may try a value again, also one that the server refused at `start`, since you may have replaced it.

</details>

### When the store needs its passphrase

When the store needs its passphrase and the running `start` has not unlocked it yet, `start` asks for it in its own terminal, and the command prints `waiting for the passphrase of the store in the terminal of start`. The target is closed while `start` waits.

| What happens | Result line |
|---|---|
| Ctrl-C at the question: it cancels only the question, and `start` keeps running | `KIND TARGET SKIPPED the store is locked` |
| `start` has no terminal to ask on | `KIND TARGET SKIPPED the store is locked in the running start: stop start and start it again` |

For a target whose credential is a value (a `token` or `basic` login, a database password, a key), this is the only question a reconnect can lead to. ssh cannot ask one ([TUNNELS.md](TUNNELS.md#when-the-shared-connection-drops)); an ssh started for a `ProxyJump` cannot either, with OpenSSH 8.4 or later. A server with a saved password gets it (fold above). A browser login that has ended logs in again ([A new browser login](#a-new-browser-login)). See also [SECRETS.md](SECRETS.md#at-a-reconnect).

### A new browser login

An `mcp` target with `"login": "oauth"` uses its remembered login at a reconnect, and renews it when it can. When the login has ended (the authorization server refused the renewal, for example) or there is none, the running `start` logs in again:

```
$ ksproxy reconnect cloudflare
open this address in a browser to log in:
https://auth.example.com/authorize?response_type=code&client_id=...
waiting for the login in the browser
mcp cloudflare UP
```

1. **`start` listens** for the answer of the browser, on a port of `127.0.0.1`, as at its begin, and gives the command only the login address.
2. **The command prints it** on stderr and opens your browser at it, with the same opener as `start` uses (`open` on macOS, `xdg-open` on Linux with a display), started without the credential variables of the inventory.
3. **You log in.** The browser comes back to the listener of `start`, which trades the code for the login, opens the target, writes the login to the store, and then sends the result line.

> [!IMPORTANT]
> No secret goes between the two programs. The address holds no token, no code and no verifier: besides the address of the authorization server, it holds the client id, the answer address on `127.0.0.1`, the scopes, the address of the MCP server, the `state` and the PKCE challenge of the login, as the address that `start` prints at its begin. The code comes to the listener of `start`; the tokens stay in `start` and in the store.

- **`start` itself does not open a browser at a reconnect,** and needs no terminal: without one it logs in again this way too. Its terminal shows the address too, and when it can ask, the question `or paste here the address the browser ended on (hidden): ` (for a browser on another machine). Ctrl-C there cancels only the question: the answer of the browser still counts, and `start` keeps running.
- **The wait** is the wait of the login, 5 minutes. A stop of `start` ends the wait at once, and the port is free again.
- **Logins run one at a time.** A browser login holds the terminal of `start` for its whole wait, up to 5 minutes, as at the begin of `start`, also when `start` has no terminal. Finish the login in the browser first, then the next one. Or wait: each login ends at the latest when its wait of 5 minutes runs out.

> [!WARNING]
> While a browser login waits, a store passphrase typed in the terminal of `start` goes into the question for the browser address. It is never shown and is answered `that address is not the answer of this login`. Type the passphrase only at its own question ([details](#a-browser-login)).

<details>
<summary>Texts of a failed login, and the store at a login</summary>

- **No answer in 5 minutes:** `mcp cloudflare SKIPPED the browser login failed: no answer from the browser within 5 minutes`.
- **The address cannot be given to the command,** because the command has left or the message with the address is longer than a line of the control socket (16 KiB): the login ends at once. The result is `mcp cloudflare SKIPPED the browser login failed: the login address could not be given to ksproxy reconnect`, in the terminal of `start` and, when the command still waits, on its stdout, with exit code 1. Run `ksproxy reconnect` again, and let it run until it prints its result.
- **The store does not exist yet:** the new login makes it, as at `start`. With the keychain no question is asked. Else `start` asks for a new passphrase twice in its terminal, and the command first prints `waiting for the passphrase of the store in the terminal of start`. A locked store asks its passphrase the same way, after the same wait line.
- **Ctrl-C at that question** cancels only the question: the target is up, and the terminal of `start` says `the login was not remembered: the store is locked`.
- **Without a terminal,** nothing is asked: the target is up, and the terminal of `start` says `the login was not remembered: the store is locked in the running start: stop start and start it again`.

</details>

<details>
<summary>Two logins at the same moment</summary>

- **Two targets with a browser login:** only one command prints its address. The other prints nothing at all until the first login ended (you logged in, or its wait ran out); then it prints its address, and its login works as usual.
- **Passphrase typed in the wrong place.** A passphrase typed at that question is never shown.
- **Another target that needs the passphrase of the store, during a login:** its command prints `waiting for the passphrase of the store in the terminal of start` at once, but `start` asks for the passphrase only once the login ended. Until then the terminal of `start` shows the question for the address the browser ended on. A passphrase typed there goes into that question, is never shown, and is answered `that address is not the answer of this login`, after which the question is asked again.
- **Ctrl-C at the question for the address** ends only that question: the login still waits for the browser and keeps the terminal, so the other reconnects still wait.

</details>

## A target through a cluster

A service target can reach its service through a cluster, with a port forward of the list `kubernetes` of the section `portforwards` ([The portforwards section](TUNNELS.md#the-portforwards-section)). `start` then runs a second `kubectl proxy` for the cluster. Every health round asks it. When the proxy is gone, or the login has ended, each target through it is `DOWN`:

```text
its cluster k8s-dev is down: run ksproxy reconnect k8s-dev
```

| You run | It does |
|---|---|
| `ksproxy reconnect k8s-dev` (the cluster) | First ends the second proxy, so its streams end. Then reconnects the cluster ([kubernetes.md](kinds/kubernetes.md#at-a-reconnect)) and opens the second proxy again. Each target through it comes back `UP` at its next health check. |
| `ksproxy reconnect billing-db` (one target) | Opens the second proxy again when it does not answer, and asks the namespace of the target again. |

<details>
<summary>A cluster that is open for the port forwards only</summary>

A new cluster, or a kubernetes target that is not picked, has no line of its own. When it does not answer, each target and port through it is `DOWN` with `its cluster does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`, where `NAME` is the target or port of the line. `ksproxy reconnect NAME` of one of them opens the cluster again: its ssh tunnel, when it has one, and its second proxy. `ksproxy reconnect k8s-dev` of a kubernetes target that is not picked is refused, as it is no target of this start.

</details>

## What the agent sees

While a target is `connecting`:

- **A call is refused at once,** of every kind: whether `start` runs it (a database, an HTTP API, an MCP server and the like) or `ksproxy mcp` runs it itself (ssh, Kubernetes, local). So is a tool of an MCP server that `ksproxy mcp` lists as `TARGET__TOOL`. The answer is always `REFUSED (WORD TARGET): this target is being connected again by the owner; try again in a moment`. The agent may try again a little later. A call to any other target runs as usual.
- **`list_targets` shows `"state": "connecting"`** for the target. It is listed as before, and `AGENT.md` still lists it.
- **Its configuration does not change.** The agent's own MCP configuration is the same before, during and after the reconnect.

```text
REFUSED (ssh web1): this target is being connected again by the owner; try again in a moment
```

> [!IMPORTANT]
> Nothing is sent to the target, no program is run and the reviewer is not asked. The audit entry of the call has the decision `refused` and the short reason `target reconnecting`, and there is no `call_start`.

`ksproxy status` shows the target as `connecting` while the reconnect runs, and exits with 1, as it does for a target that is `down`:

```
session pid 4321, started 2026-12-05T10:00:00.000Z
  connecting ssh   web1
  up    kube  lab
  skipped mcp   cloudflare
```

`status` lists every target of the selection, in the order of `selected`. A target that is not open (skipped at the start, or closed by a reconnect that failed) is a line `skipped`. It has no reason on its line, and it does not change the exit code.

<details>
<summary>The tool list and a skipped target</summary>

- **`mcp-tools.json`.** The tools of an MCP server that `ksproxy mcp` lists as `TARGET__TOOL` come from this file. When `start` writes it again with a different list, `ksproxy mcp` tells the agent with a `list_changed` notice and the agent asks for the list again. That notice is sent by `ksproxy mcp` over standard input and output only: the listener of `--listen` never sends it.
- **A target that was skipped at the start** has no record in `session.json` until it is open, so for the agent it is an unknown target (`unknown ... "NAME". Open targets: ...`) until its reconnect ends. `ksproxy status` shows it as `skipped`.

</details>

## What it never does

> [!IMPORTANT]
> - **It sends only the target name.** No credential, no path, no inventory text.
> - **It talks only to a local socket of the same user.** It makes no request to another host and downloads nothing. The one program it may start is the opener of the browser, for a login address of a browser login, without the credential variables of the inventory.
> - **It prints only what the running `start` answered,** with control characters written out, and its own fixed texts above. A login address is printed only when it is an `http` or `https` address, in its plain form.
> - **It never changes another target, the selection, the allow lists or the addresses.** Only the target you name is closed and opened; no other target is closed, opened or written differently, and the session keeps the same targets, allow lists and addresses.
> - **It starts nothing by itself.** A reconnect happens only when you run the command. It is not a tool of `ksproxy mcp`, and the listener of `--listen` has no way to ask for it.
