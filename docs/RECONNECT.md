# Connect one target again: `ksproxy reconnect`

```
ksproxy reconnect [--project NAME] TARGET
```

`ksproxy reconnect` asks the running `ksproxy start` of a project to close one target and open it again. It is a command for your own terminal. This page says what the command does: how it finds the running `start`, what it sends, what it prints and which exit code it gives.

**Contents**

- [When to use it](#when-to-use-it)
- [The same name in more than one place](#the-same-name-in-more-than-one-place)
- [Which targets](#which-targets)
- [What it prints, and the exit code](#what-it-prints-and-the-exit-code)
- [What `start` does](#what-start-does)
- [Where the credential comes from](#where-the-credential-comes-from)
- [A target through a cluster](#a-target-through-a-cluster)
- [What the agent sees](#what-the-agent-sees)
- [What it never does](#what-it-never-does)

## When to use it

A target stops working while `start` runs, for example because its token was replaced on the server, or its server was restarted. The terminal of `start` shows it. You give the new credential and ask for the target again, from any other terminal:

```
19:02:41  mcp   cloudflare  DOWN              the server refused the token   (terminal of start)

$ ksproxy secrets set CLOUDFLARE_API_TOKEN                                (another terminal)
remembered CLOUDFLARE_API_TOKEN, ab***z
$ ksproxy reconnect cloudflare
mcp cloudflare UP
```

A target whose server was down needs only `ksproxy reconnect`, once the server is back. See [Where the credential comes from](#where-the-credential-comes-from).

The screen of `ksproxy --interactive` has the same action: `r` on a target asks, then connects it again, also for a project of another terminal. See [INTERACTIVE.md](INTERACTIVE.md).

The command works for a port for yourself too (a port forward with a `localPort`): `ksproxy reconnect web1-ui` closes the port, opens its route again and then the port. This is for a port that a running `ksproxy start` holds. The ports of `ksproxy portforward` (without a start) have no reconnect: end it with Ctrl-C and run it again (see [TUNNELS.md](TUNNELS.md#ksproxy-portforward-your-ports-without-a-start)).

The command takes one target name, of any kind, and `--project NAME` as the other commands do (`default` is the default inventory). The name is a target name as the inventory rule allows it: lower case letters, digits and `-`, 1 to 31 characters, the first one a letter or a digit. Any other line of arguments (no name, two names, a word that starts with `-`) is a usage error: the text `usage: ksproxy reconnect [--project NAME] TARGET`, then the usage of ksproxy, and exit code 2. A list of projects such as `--project a,b` is refused, as for every command but `start` and `doctor`.

## The same name in more than one place

- **`--project NAME` names the project.** Only that project's running session is looked at.
- **Without `--project`,** the command looks at every running session, as `ksproxy status` does. When exactly one of them selects a target of that name, the request goes to that one.
- **When more than one does,** nothing is sent: `web1 is in more than one running project (default, ops, shop): add --project NAME`, exit code 1. The projects are listed with `default` first and the others by name, in the order of `ksproxy status`.
- **When none does:** `no running session has a target named web1`, exit code 1. With `--project`, the text is `web1 is not part of the running session`.
- **It never guesses.** Inside one project a name is one target (the inventory file allows a name once, whatever the kind), so a name and a project always mean one target. Two projects may use the same name, and then `--project` tells them apart.
- **Each project has its own control socket,** in its own state folder, also when one `start` runs several projects (`--project shop,ops`). A reconnect of `web1` of `shop` closes and opens nothing of `ops`. When one session stops, the control socket of a session of another `start` still answers.
- **What is remembered:** a value remembered in the store is kept by its variable name for the whole user, so a reconnect in any project reads the same value for that name. A browser login is kept for its project and its target: `cloudflare` in `shop` and `cloudflare` in `ops` are two logins.

## Which targets

The command asks for the targets in the list `selected` of the file `session.json` of the running session: the whole selection, in its order, with the kind and the name of each. It does not read the inventory to find the target. It reads the inventory files only to keep credential variables out of the environment of the browser opener, when a login address comes (see [A new browser login](#a-new-browser-login)).

- A target that is in `selected` is asked for, also when it is not among the `targets` of the file.
- A name that is not in `selected` is refused by the command itself, before anything is sent.
- A session file without a `selected` list cannot be asked. With one session found, or with `--project`, the text is `the running start does not take reconnect requests: stop it and start it again`, exit code 1. Among several sessions, one without the list counts as a session that selects nothing.
- No session at all: `no session — run: ksproxy start`, or `ksproxy start --project NAME` for a project, exit code 1, the text of `ksproxy status`.

## What it prints, and the exit code

The command opens the private socket of the session, `s/ctl-sock` in the state folder of the project, sends one line with the target name, and waits for the answer. It has no time limit of its own. Each line of the answer is one of these:

| The answer | What the command does |
|---|---|
| a result line, such as `ssh web1 UP` | prints it on stdout |
| an error text, also a `WARN` line before the result (see [What `start` does](#what-start-does)) | prints it on stderr |
| a wait for the passphrase | prints `waiting for the passphrase of the store in the terminal of start` on stderr |
| a login address, see [A new browser login](#a-new-browser-login) | prints `open this address in a browser to log in:`, the address and `waiting for the login in the browser` on stderr, and opens the browser at the address |
| the end, 0 or 1 | stops, with that exit code |

Other endings, all with exit code 1 and a text on stderr:

- No program listens on the socket, or the path of the socket is too long: `the running start does not take reconnect requests: stop it and start it again`.
- The connection closes before the end, a line is not one that the command knows, or a login address is not an `http` or `https` address that can be shown: `the running start stopped before the reconnect ended`. Such an address is not printed and not opened.
- When more than 8 requests are open at once on the control socket of a session, a further one is turned away with the same text, `the running start stopped before the reconnect ended`, though `start` still runs. Run the command again in a moment.

Every text of the answer is shown with each control character written out as `\uXXXX`, by the rule for the log lines shown in a terminal (by `ksproxy log` and in the terminal of `start`). So nothing it prints can move the cursor, change a colour or set the title of the terminal. Ctrl-C ends the command.

## What `start` does

The running `start` opens its control socket, `s/ctl-sock` (mode 0600), once the session is ready, after its `READY` line. When the socket cannot be opened, `start` says `reconnect is off: the control socket could not be opened` in its terminal and runs on without it; the command then says that the running `start` does not take reconnect requests. A `start` that could open nothing ends with `nothing could be opened`, as before, and opens no control socket. When one `start` runs several projects (`--project shop,ops`), each project opens its socket once it is ready, and a reconnect asked while another project of the same `start` is still starting waits until every project is ready: until then nothing is changed, nothing is sent, and the target keeps working. A stop ends that wait at once. When `start` stops, the stop is asked first, and then the control socket is closed before the other steps of the clean-up.

For one request, `start` does this:

1. It finds the target of that name among the targets selected at the start. A name that is not one of them gets the error `web1 is not part of the running session`, and nothing is done. A target that is being connected again already gets `web1 is being connected again already`. Both end with exit code 1.
2. It writes an entry `target_reconnect` to the audit log, with the message `the owner asked to connect this target again`. The terminal of `start` and `ksproxy log` show it with the status `REOPEN`, for example `19:03:10  mcp   cloudflare  REOPEN            the owner asked to connect this target again`.
3. The target is `connecting`. When it was open, its record in `session.json` gets `"state": "connecting"`, and a new call of the agent to the target, of any kind, is refused at once, see [What the agent sees](#what-the-agent-sees), for example `REFUSED (mcp cloudflare): this target is being connected again by the owner; try again in a moment`. The health check leaves the target alone, and the result of a check that was running when the reconnect began is dropped: it gives no `DOWN` or `UP` line.
4. A call of the agent to a target of a brokered kind that is already running gets up to 3 seconds to end. A call that ends in that time is answered as usual. A call still running then is cut: the agent gets, for example, `REFUSED (mcp cloudflare): the call failed inside the session`, and its entry in the audit log has the reason `the target was connected again during the call` and the short reason `target reconnected`. `start` then waits up to 3 seconds more for the cut call to end. A call to any other target runs as usual. A call that already runs on the target through `ksproxy mcp` itself (an ssh, Kubernetes or local target) is neither waited for nor cut: a call of ssh or Kubernetes ends when the connection under it is closed in step 5, and a command of a local target runs on until it ends or reaches its time limit, as a local target has nothing to close.
5. It closes the target, with its own tunnel when it has one. A shared ssh connection under several targets is not closed when it answers; one that does not answer is closed and opened again, once, see [TUNNELS.md](TUNNELS.md#when-the-shared-connection-drops). When the close of the kind fails in a way that it reports later, or does not end within the time limit of its kind, it counts as done, as it does when `start` stops, and the reconnect goes on to open the target; a close that throws ends the reconnect, see below.
6. It opens the target again as `start` opens a target. Its credentials are looked up again (see [Where the credential comes from](#where-the-credential-comes-from)). The audit log gets the same entries: `target_opening` with the connection, then `target_up`, a `target_warn` in place of it, or `target_skipped` with the reason. The terminal shows the same lines as at `start`, after its table: `UP` with the description and the count of the target (for example `19:03:12  mcp   cloudflare  UP                Cloudflare, 1 of 12 tools`), a `WARN` in place of `UP`, or `SKIPPED` with the reason. It shows `OPENING`, with the description and never the connection, only when the target is still opening after 2 seconds, or at once for an ssh target, a target with a `tunnel` and a Kubernetes target with its own ssh tunnel. The server may refuse the credential during this open (for example a browser login that has already ended). Then the reconnect fails: the new connection is closed, and `start` writes `SKIPPED` with the reason of the refusal for it, such as `mcp cloudflare SKIPPED the login ended: log in again`. It writes no `DOWN` line. The terminal of `start` then shows `UP`, then that `SKIPPED` line, and the audit log `target_up`, then `target_skipped`. The target had opened before the refusal was known, as an open of `start` itself shows `UP` first. A server that answers `401` at the open itself (a credential that is still bad) is not such a refusal. There the open fails, and the result is `SKIPPED` with the general text of an open that failed, as at `start`, for example `mcp cloudflare SKIPPED the MCP server could not be reached; the reason is in the start terminal`. Only a refusal that comes once the target is open has the texts of a refused credential.
7. It writes the session record again: `session.json`, `AGENT.md`, and the files of the target's kind (for example `ssh_config` for an ssh target). The other targets keep their records as they were.
8. It sends the result line, such as `ssh web1 UP`, then the end: exit code 0 when the target is open, else 1. For a target that opened, the result is the last `WARN` line of this list that `start` wrote for it: the `WARN` in place of `UP`, `WARN review is off: ...`, `WARN calls are off: ...` (see below). With none of them, it is `UP`. When `start` wrote more than one of them, each earlier one is sent first as an error text, such as `mcp cloudflare WARN review is off: the review service is not running`, so the command prints it on stderr before the result. A warning that a credential holds a secret shorter than 8 characters, such as `mcp cloudflare WARN CLOUDFLARE_API_TOKEN holds a secret shorter than 8 characters: hiding it in output can give it away`, or a secret with a part shorter than 8 characters (`... holds a secret with a part shorter than 8 characters: ...`), is never the result: when `start` wrote one for this open, it is sent as an error text too. No other line is sent, such as a warning of the rules. The command prints these error texts in the order `start` wrote the lines. The text names the variable or the file, never the value. For a target that did not open, the result is the `SKIPPED` line, and no warning is sent.

When a step of the reconnect fails inside `start` in a way that is not a failed open (for example the session folder cannot be written, or the close of the kind throws), `start` first ends the brokered calls that still run on the target, as in step 4, when that step had not run yet. Then it tries a close of the connection it holds (one more time for a connection whose own close threw), skips the target, writes `SKIPPED the reconnect failed inside start` for it, and the result line is `KIND TARGET SKIPPED the reconnect failed inside start` with exit code 1. When that close throws too, the connection stays as it is: nothing more can be done for it. The error itself is not shown. The target can be connected again: run `ksproxy reconnect` again once the cause is gone, for example once the session folder can be written. When it keeps failing, stop `start` and start it again. When the session folder cannot be written, `session.json` keeps what it said before, for example `"state": "up"` or `"state": "connecting"`: the record is written again when it can be, at the next write that works.

When the target opens, it comes back at the same address: the same record, the same socket or port, and a new connection behind it. The health check checks the new connection from its next round. A target that was `down` because its credential was refused is `up` again: its new record has no `reason`, and a refusal that still comes from the closed connection changes nothing. A renewal of a browser login that was under way on the closed connection writes its new tokens to the store only when the store still holds the login it started from; the new connection then takes them at its next renewal. When the store holds another login, such as the one the reconnect made in the browser, it writes nothing. It also writes nothing when the remembered login was removed from the store while that renewal was under way: by hand, or by `ksproxy secrets forget PROJECT/TARGET` once it gave up waiting 30 seconds for the lock of the renewal. When the server takes a long token only once, the new connection then holds a used one and goes `DOWN` with `the login ended: log in again` at its next renewal. Run `ksproxy reconnect TARGET` again: with no remembered login, it logs in through the browser. A target with `review` gets its review again when the review service of `start` runs and `start` holds the key of its reviewer, or the reviewer needs none: `start` writes the `REVIEW` line after the `UP` line, or after the `WARN` line in its place. The key is not looked up again. Else `start` writes `WARN review is off: the review service is not running` or `WARN review is off: the running start holds no key of the reviewer REVIEWER` after it, and the target runs with its allow list only; see [MODEL-REVIEW.md](MODEL-REVIEW.md#after-a-reconnect). When the call service of `start` could not start, a brokered target that opens gets the line `WARN calls are off: could not start the call service` again, as at the start. The `REVIEW` line is never the result. The last of these `WARN` lines is the result, as step 8 says, so the command shows that review or calls are off: for example `mcp cloudflare WARN review is off: the review service is not running` on stdout, with exit code 0, as the target is open. The terminal of `start` and the audit log show `UP` and then these lines, as before. A reconnect does not work out again the files that ksproxy protects: it uses the ones that `start` found when it began. So when another inventory file could not be read as `start` began, fixing that file and a reconnect are not enough. A `local` target and a `sqlite` file on this machine stay `SKIPPED` with `cannot read FILE to protect the files it names`, which still names that file. A Kubernetes target with `fileRoots` opens, but `--from-file` is refused with `--from-file is refused: the files that ksproxy protects could not be worked out`; see [kubernetes.md](kinds/kubernetes.md#at-a-reconnect). Stop `start` and start it again.

When the open fails, the target is as a target skipped at the start: it leaves `session.json`, `AGENT.md` and the files of its kind (a file of the kind that no longer has a target, such as `mcp-tools.json`, is removed), the health check and the calls. It stays in `selected`, so it can be connected again. A target that was skipped at the start and now opens joins the session in its place in the order of the selection.

If you end the command with Ctrl-C, the reconnect goes on inside `start` all the same.

When `start` stops while a reconnect runs (Ctrl-C in its terminal, for example), it closes its control socket first. The command says `the running start stopped before the reconnect ended`, and a new request finds nothing listening. Then, as at every stop, `start` closes its call service: no new call of the agent is taken. A call that runs, on the reconnected target as on any other, is ended by the stop and audited with the short reason `session stopped`. Then `start` waits for the reconnect, at most 30 seconds:

- A wait for a running call ends once the stop ended that call, or after at most 3 seconds.
- A close that has begun is waited for.
- An open that has begun is told to stop, as the opens of `start` are at a stop. A connection that still opens then is closed again.
- An open that fails once it was told to stop writes no line and no audit entry, for every kind, also when it fails in its tunnel step. A fault inside `start` itself, `the reconnect failed inside start`, is still written.
- A question for the passphrase of the store that the reconnect asks ends at once. So do the wait and the question of a browser login.
- No line that the open says once the stop began is written, such as `the login was not remembered: ...` after a stop at the question for a new passphrase.
- Nothing is opened once the stop began.

Then `start` closes its other targets as usual, so no connection of the reconnect is left open, and it writes nothing about the reconnect after its `CLOSED` line. Should an open or a close of a kind not end within those 30 seconds, `start` goes on without it and writes nothing more about it. A connection that such an open gives later is closed when it comes.

## Where the credential comes from

A reconnect looks the secrets of the target up again, in this order: the value that its variable had when `start` began; the command that the inventory names for it, run again without the terminal; the value remembered in the store, read again. It never asks for a secret: a name that no source gives is `NAME is not set`, and the target is `SKIPPED`.

- **To renew a token** that the store keeps, run `ksproxy secrets set NAME`, then `ksproxy reconnect TARGET`.
- **A token that a command gives** is read again from the command, so a new value in your password manager is used. The command runs without the terminal: its input is not the terminal and what it writes to stderr is not shown, so a command that must ask you something fails at a reconnect.
- **A token that a variable gives** keeps the value that the variable had when `start` began: a variable cannot change while `start` runs. Stop `start` and start it again with the new value.
- **A saved ssh password** (`passwordEnv` of an `ssh` target, of the `tunnel` of a service target or a `kubernetes` target, or of an entry under `portforwards`, see [A saved password](kinds/ssh.md#a-saved-password)) is looked up again by these three sources, and given once to the ssh that logs in, without `-o BatchMode=yes`. Any other question of that ssh (a host key, a one-time code, a question of a jump) ends the login with `ssh asked a question that a reconnect cannot answer`, since a reconnect cannot ask. With an `identityFile` and no value found, the reconnect tries the key alone, as it did before the field; the text of a failure then adds why the password was not given. `start` does the same when it cannot ask for the value (see [A saved password](kinds/ssh.md#a-saved-password)). Without an `identityFile` a missing value is `NAME is not set` and the target is `SKIPPED`. A value that the server refused ends `ssh exited with code 255 after it got NAME; if the server refused it, replace it`, with the way to replace it on the next line: `ksproxy secrets set NAME` for a stored value, then `ksproxy reconnect TARGET` again. A reconnect may try a value again, also one that the server refused at `start`, since you may have replaced it. A one-time code cannot be saved, so such a server is not opened again by a reconnect: run `ksproxy start` again.

When the store needs its passphrase and the running `start` has not unlocked it yet, `start` asks for it in its own terminal, and the command prints `waiting for the passphrase of the store in the terminal of start`. The target is closed while `start` waits for the passphrase. Ctrl-C there cancels only the question: `start` keeps running, and the result is `KIND TARGET SKIPPED the store is locked`. When `start` has no terminal to ask on, the result is `KIND TARGET SKIPPED the store is locked in the running start: stop start and start it again`. For a target whose credential is a value (a `token` or `basic` login, a database password, a key), this is the only question a reconnect can lead to: ssh cannot ask one at a reconnect, as [TUNNELS.md](TUNNELS.md#when-the-shared-connection-drops) says (an ssh that it starts for a `ProxyJump` cannot ask either, with OpenSSH 8.4 or later), except that a server with a saved password gets it (see the list above). An `mcp` target with a browser login whose remembered login has ended logs in again: see [A new browser login](#a-new-browser-login). See also [SECRETS.md](SECRETS.md#at-a-reconnect).

### A new browser login

An `mcp` target with `"login": "oauth"` uses its remembered login at a reconnect, and renews it when it can. When the login has ended (the authorization server refused the renewal, for example) or there is none, the running `start` logs in again:

```
$ ksproxy reconnect cloudflare
open this address in a browser to log in:
https://auth.example.com/authorize?response_type=code&client_id=...
waiting for the login in the browser
mcp cloudflare UP
```

- **`start` listens for the answer of the browser,** on a port of `127.0.0.1`, as at its begin, and gives the command only the login address. The command prints it on stderr and opens your browser at it, with the same opener as `start` uses (`open` on macOS, `xdg-open` on Linux with a display), started without the credential variables of the inventory. You log in; the browser comes back to the listener of `start`, which trades the code for the login, opens the target, then writes the login to the store, and then sends the result line.
- **`start` itself does not open a browser at a reconnect,** and needs no terminal for it: a `start` that runs without a terminal logs in again this way too. Its terminal shows the address too, and when it can ask, the question `or paste here the address the browser ended on (hidden): ` (for a browser on another machine). Ctrl-C there cancels only the question: the answer of the browser still counts, and `start` keeps running.
- **The wait** is the wait of the login, 5 minutes. With no answer by then, the result is `mcp cloudflare SKIPPED the browser login failed: no answer from the browser within 5 minutes`. A stop of `start` ends the wait at once, and the port is free again.
- **When the address cannot be given to the command,** because the command has left or the message with the address is longer than a line of the control socket (16 KiB), the login ends at once. The result is `mcp cloudflare SKIPPED the browser login failed: the login address could not be given to ksproxy reconnect`, in the terminal of `start` and, when the command still waits, on its stdout, with exit code 1. Run `ksproxy reconnect` again, and let it run until it prints its result.
- **When the store does not exist yet,** the new login makes it, as at `start`: with the keychain no question is asked. Else `start` asks for a new passphrase twice in its terminal, and the command first prints `waiting for the passphrase of the store in the terminal of start`. Ctrl-C there cancels only the question: the target is up, and the terminal of `start` says `the login was not remembered: the store is locked`. Without a terminal, nothing is asked: the target is up, and the terminal of `start` says `the login was not remembered: the store is locked in the running start: stop start and start it again`. A locked store asks its passphrase the same way, after the same wait line.
- **No secret goes between the two programs.** The address holds no token, no code and no verifier: besides the address of the authorization server, it holds the client id, the answer address on `127.0.0.1`, the scopes, the address of the MCP server, the `state` and the PKCE challenge of the login, as the address that `start` prints at its begin. The code comes to the listener of `start`; the tokens stay in `start` and in the store.
- **Logins run one at a time.** A browser login holds the terminal of `start` for its whole wait, up to 5 minutes, as at the begin of `start`, also when `start` has no terminal. So:
  - When you reconnect two targets with a browser login at the same moment, only one command prints its address. The other prints nothing at all until the first login ended (you logged in, or its wait ran out); then it prints its address, and its login works as usual.
  - When, during a login, you reconnect another target that needs the passphrase of the store, its command prints `waiting for the passphrase of the store in the terminal of start` at once, but `start` asks for the passphrase only once the login ended. Until then the terminal of `start` shows the question for the address the browser ended on: a passphrase typed there goes into that question, is never shown, and is answered `that address is not the answer of this login`, after which the question is asked again.
  - Ctrl-C at the question for the address the browser ended on ends only that question: the login still waits for the browser and keeps the terminal, so the other reconnects still wait.
  - So finish the login in the browser first, then the next one. Or wait: each login ends at the latest when its wait of 5 minutes runs out.

## A target through a cluster

A service target can reach its service through a cluster, with a port forward of the list `kubernetes` of the section `portforwards` (see [The portforwards section](TUNNELS.md#the-portforwards-section)). `start` then runs a second `kubectl proxy` for the cluster. Every health round asks it. When the proxy is gone, or the login has ended, each target through it is `DOWN`:

```text
its cluster k8s-dev is down: run ksproxy reconnect k8s-dev
```

- **`ksproxy reconnect k8s-dev`** (the cluster) first ends the second proxy, so its streams end. It then reconnects the cluster, as [kubernetes.md](kinds/kubernetes.md#at-a-reconnect) says, and opens the second proxy again. Each target through it comes back `UP` at its next health check.
- **`ksproxy reconnect billing-db`** (one target) opens the second proxy again when it does not answer, and asks the namespace of the target again.
- **A cluster that is open for the port forwards only** (a new cluster, or a kubernetes target that is not picked) has no line of its own. When it does not answer, each target and port through it is `DOWN` with `its cluster does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`, where `NAME` is the target or port of the line. `ksproxy reconnect NAME` of one of them opens the cluster again: its ssh tunnel, when it has one, and its second proxy. `ksproxy reconnect k8s-dev` of a kubernetes target that is not picked is refused, as it is no target of this start.

## What the agent sees

While a target is `connecting`, the agent sees this (a brokered call that was already running when the reconnect began is answered as step 4 of [What `start` does](#what-start-does) says):

- **A call to the target is refused at once,** of every kind, whether `start` runs it (a database, an HTTP API, an MCP server and the like) or `ksproxy mcp` runs it itself (ssh, Kubernetes, local), and a tool of an MCP server that `ksproxy mcp` lists as `TARGET__TOOL` too. The answer is always `REFUSED (WORD TARGET): this target is being connected again by the owner; try again in a moment`, for example `REFUSED (ssh web1): this target is being connected again by the owner; try again in a moment`. Nothing is sent to the target, no program is run and the reviewer is not asked. The audit entry of the call has the decision `refused` and the short reason `target reconnecting`, and there is no `call_start`. The agent may try again a little later. A call to any other target runs as usual.
- **`list_targets` shows `"state": "connecting"`** for the target. The target is listed as before, and `AGENT.md` still lists it: it is back in a moment.
- **Its configuration does not change.** The agent's own MCP configuration is the same before, during and after the reconnect. The tools of an MCP server that `ksproxy mcp` lists as `TARGET__TOOL` come from the file `mcp-tools.json`; when `start` writes that file again with a different list, `ksproxy mcp` tells the agent with a `list_changed` notice and the agent asks for the list again. That notice is sent by `ksproxy mcp` over standard input and output only: the listener of `--listen` never sends it.
- **A target that was skipped at the start has no record** in `session.json` until it is open, so for the agent it is an unknown target (`unknown ... "NAME". Open targets: ...`) until its reconnect ends. `ksproxy status` shows it as `skipped`.

`ksproxy status` shows the target as `connecting` while the reconnect runs, and exits with 1, as it does for a target that is `down`:

```
session pid 4321, started 2026-12-05T10:00:00.000Z
  connecting ssh   web1
  up    kube  lab
  skipped mcp   cloudflare
```

`status` lists every target of the selection, in the order of `selected`: a target that is not open, skipped at the start or closed by a reconnect that failed, is a line `skipped`. It has no reason on its line, and it does not change the exit code.

## What it never does

- **It sends only the target name.** No credential, no path, no inventory text.
- **It talks only to a local socket of the same user.** It makes no request to another host and downloads nothing. The one program it may start is the opener of the browser, for a login address of a browser login, without the credential variables of the inventory.
- **It prints only what the running `start` answered,** with control characters written out, and its own fixed texts above. A login address is printed only when it is an `http` or `https` address, in its plain form.
- **It never changes another target, the selection, the allow lists or the addresses.** Only the target you name is closed and opened; no other target is closed, opened or written differently, and the session keeps the same targets, allow lists and addresses.
- **It starts nothing by itself.** A reconnect happens only when you run the command. It is not a tool of `ksproxy mcp`, and the listener of `--listen` has no way to ask for it.
