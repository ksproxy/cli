# Network access: `ksproxy expose`

Serve targets you name to an agent on another device of your local network. What it changes for security: [SECURITY.md](../SECURITY.md#what-the-network-listener-changes).

**Contents**

- [Two terminals](#two-terminals)
- [What to name](#what-to-name)
- [Addresses](#addresses)
- [URLs and clients](#urls-and-clients)
- [The token](#the-token)
- [Plain HTTP and TLS](#plain-http-and-tls)
- [What a caller sees](#what-a-caller-sees)
- [What the listener refuses](#what-the-listener-refuses)
- [Seeing who is connected](#seeing-who-is-connected)
- [Stopping and running](#stopping-and-running)
- [Moving from `start --listen`](#moving-from-start---listen)
- [The other way: ssh](#the-other-way-ssh)

> [!IMPORTANT]
> **By default ksproxy opens no network port.** Only `ksproxy expose` does, and it serves only what you name.

## Two terminals

`ksproxy start` opens the targets. `ksproxy expose` serves them to the network and opens nothing: it hands each call to the session that runs.

1. In one terminal, open the targets:

   ```
   ksproxy start --all-projects --all
   ```

2. In a second terminal, serve what the other machine may use:

   ```
   ksproxy expose --all-projects --all --listen 192.0.2.20:7443
   ```

It prints what it serves and, when it makes a token, the line for the other machine:

```
[listen] listening on 192.0.2.20:7443 (http)
[listen] default: all 6 targets
[listen] staging: all 3 targets
[listen] a new token was made; it is shown only now
claude mcp add --transport http ksproxy-default http://192.0.2.20:7443/mcp --header "Authorization: Bearer ksp_..."
claude mcp add --transport http ksproxy-staging http://192.0.2.20:7443/p/staging/mcp --header "Authorization: Bearer ksp_..."
```

- **Agents on this machine** keep everything: `ksproxy mcp` is not changed.
- **The rules stay.** Every rule, refusal, review and limit of a target applies to a call from the network.

## What to name

Name what `expose` serves with the flags of `start`:

```
ksproxy expose --all --listen 192.0.2.20:7443
ksproxy expose --all-projects --all --listen 192.0.2.20:7443
ksproxy expose --project shop,ops --all --listen 192.0.2.20:7443
ksproxy expose --ssh dev,web1 --pg db1 --listen 192.0.2.20:7443
ksproxy expose --project staging --ssh dev --listen 192.0.2.20:7443
```

| Flags | What they serve |
|---|---|
| `--all` | every target of the default project |
| `--all-projects --all` | every target of every project that has an inventory |
| `--project shop,ops --all` | every target of these projects |
| `--ssh dev,web1 --pg db1` | these targets of the default project |
| `--project staging --ssh dev` | these targets of one project |

- **As for `start`:** `--ssh dev --all` is everything of the project. The flag of a kind goes with one project only.
- **A project without a target,** such as one with only port forwards, is left out of several projects.
- **No picker:** `--project` or `--all-projects` alone is not enough. Add `--all` or the flag of a kind.
- **Not taken:** `--portforward`, `--extra-ca-file`, `-i`, `--view`, `-v` and `--log-format`.

Or name a list, in place of these flags:

```
ksproxy expose default/local,default/ssh/dev,staging --listen 192.0.2.20:7443
ksproxy expose staging 'default/local/*' --listen 192.0.2.20:7443
```

Every entry starts with a project. `default` is the default project.

| Entry | What it serves |
|---|---|
| `staging` | every target of the project `staging` |
| `default/local` | every target of one kind of a project |
| `default/ssh/dev` | one target |

- **Kind:** its name in the inventory (`postgres`, `kubernetes`) or its flag of `start` (`pg`, `kube`).
- **One target of a kind without a flag** (`sqlite`, `oracle`, `cassandra`, `mcp`, `mssql` or a kind of your own): `start` has no flag for it, so name it in a list (`default/sqlite/app`).
- **Several entries:** separate them with commas or spaces. An entry given twice counts once.
- **A star:** `'staging/*'` is `staging`, and `'default/local/*'` is `default/local`. A `*` stands only alone and last.
- **An MCP server target** is served as a whole, with all its allowed tools.

> [!TIP]
> In zsh, an unquoted `staging/*` ends with `no matches found` before `ksproxy` runs. Write `staging`, or `'staging/*'` in quotes.

> [!WARNING]
> **A whole project includes what you add to it later,** and so does a whole kind: a new target is served once `start` opened it. Name single targets when a new target must not be served by itself.

- **`--all-projects --all`** is every project that has an inventory when `expose` starts. For a project that you make later, start `expose` again.
- **The names are checked once,** when `expose` starts.
- **A project that does not run** gets `[listen] staging is not running: its calls are refused until you start it`. It is served once `start` runs it.

A name that matches nothing is an error, and nothing is served:

- `default/ssh/dve: project "default" has no ssh target "dve"`
- `prod: project "prod" not found`
- `default/shh/dev: unknown kind: "shh"`
- With the flags of `start`, the text of `start`: `unknown ssh target "dve"; known ssh targets: dev, web1`

<details>
<summary>Other messages</summary>

- Nothing named: `expose needs --all, a flag such as --ssh dev, or a list such as default/ssh/dev`.
- A list beside a flag: `a list and --all cannot be given together`, with the first flag you gave.

</details>

## Addresses

```
ksproxy expose staging --listen 192.0.2.20:7443 --listen 127.0.0.1:7443
```

- **Several:** `--listen` may be given several times.
- **An IP address, never a name.** IPv6 goes in brackets: `[fd00::5]:7443`.
- **Loopback or private only,** and an address of this machine. `0.0.0.0`, `::` and every other address are refused.
- **One at a time:** only one `expose` runs. A second one ends with `another ksproxy expose is listening (pid N)`.

> [!WARNING]
> **Private is about addresses, not about who is near.** A private address on a VPN or overlay interface reaches every peer of that network. A link-local address on an interface such as `awdl0` or `llw0` on macOS can reach nearby Apple devices that are not on your network. Choose the addresses with care, and keep the token secret in every case.

## URLs and clients

- **One URL per project:** `http://192.0.2.20:7443/p/staging/mcp` reaches `staging`; `/mcp` reaches the default project.
- **Only served projects have a URL.** A project of which you named nothing answers `404`.
- **Clients:** Claude Code and other MCP clients that can send a token in a header. Not the Claude app.

`expose` prints one line per project when it makes a token. Run the line on the machine of the agent:

```
claude mcp add --transport http ksproxy-staging http://192.0.2.20:7443/p/staging/mcp --header "Authorization: Bearer ksp_..."
```

The default project is `ksproxy-default`, with the URL `http://HOST:PORT/mcp`.

## The token

> [!IMPORTANT]
> **Keep the token as you keep a password.** Whoever holds it can use every target that `expose` serves, with the rules of each target, until you revoke or replace it.

- **One token for every project,** valid for one year, or until it is revoked or replaced.
- **Only its SHA-256 is kept,** in `listen/token.json` in the state folder.
- **Shown once,** when it is made, and only on a terminal.
- **Look:** `ksproxy token` shows when it was made, when it expires, whether it is revoked, and when and from where it was last used. Never the token.
- **Revoke:** `ksproxy token revoke` ends it at once, from any terminal.
- **Replace:** type `new-token` and Enter in the terminal of `expose`, or start it with `--new-token`. The old token stops at once.
- **Later runs** print the dates of the token and the URLs.
- **In the last 30 days** `expose` warns: `[listen] the token expires on DAY; type new-token to replace the token`.

```
ksproxy expose staging --listen 192.0.2.20:7443 --new-token
ksproxy token revoke
```

<details>
<summary>Messages about the token</summary>

- Output is a file or a pipe and a new token is needed: `expose` ends before it listens and says `a new token is shown only on a terminal`.
- A typed `new-token` then prints `[listen] a new token is shown only on a terminal`.
- The token file could not be read: `expose` ends with `could not read "FILE"`. Run it with `--new-token` to replace the file.

</details>

## Plain HTTP and TLS

> [!WARNING]
> **Plain HTTP is the default.** TLS stays optional. On plain HTTP, anyone who can record the traffic of that network can read the token and every answer.

On a shared network, use TLS with your own certificate. Give both files or neither. The URLs then start with `https`:

```
ksproxy expose staging --listen 192.0.2.20:7443 --tls-cert cert.pem --tls-key key.pem
ksproxy expose staging --listen 192.0.2.20:7443 --tls-cert cert.pem --tls-key <(pass show ksproxy/tls-key)
```

- **Each file:** a regular file of at most 4 MiB, or the pipe of a process substitution (second line above), so the key need not be on the disk.
- **Local targets:** a `local` target whose folder holds the file of `--tls-key` is refused while `expose` runs.

<details>
<summary>TLS messages</summary>

- A folder, a named pipe made with `mkfifo` or a device is refused at once with `--tls-cert: could not read "FILE": is not a regular file` (or `--tls-key: ...`), and a larger file with `: is larger than 4 MiB`.
- A file that cannot be read for another reason, such as a missing file: `--tls-cert: could not read "FILE"`.
- A pair that does not belong together is refused with `--tls-cert and --tls-key cannot be used together: MESSAGE`.

</details>

## What a caller sees

A target that you did not name does not exist for a caller from the network.

- **Lists:** it is in no tool list and not in `list_targets`.
- **Tools:** the tool of a kind is listed only when a target of that kind is served.
- **Calls:** a call to it gets the same answer as a call to a name that no target has. That answer names served targets only.
- **Your log:** the call is `refused`, short `not exposed`, with the target and `from`.

## What the listener refuses

| Request | Answer |
|---|---|
| An `Origin` header, or a `Host` header that does not name the listen address | refused |
| A missing, wrong, revoked or expired token | `401` |
| 10 wrong tokens from an address in a minute | blocked for a minute (`429`) |
| A body over 256 KiB | refused |
| More than 64 open connections, or more than 16 from one address | refused |
| A new call while 16 calls are running | `503`, try again soon |
| A request that does not arrive within 10 seconds | refused |
| A connection idle for 60 seconds | closed |

## Seeing who is connected

- **Terminal of `expose`:** `[listen] 192.0.2.31 claude-code 2.1 connected` when an address first sends a valid request, and `[listen] refused 3 wrong tokens from 192.0.2.50` after wrong tokens. A program that gives no name is shown by its `User-Agent`, or as `unknown`.
- **Status:** `ksproxy status` shows the listen addresses, the token, what is exposed of each project (`exposed default: 2 of 6 targets: local/work, ssh/dev`) and each client with its last call and number of calls.
- **Log:** every call from the network carries `from ADDRESS`. `ksproxy log --from 192.0.2.31` shows only those.
- **Web page:** `ksproxy start --view` shows the listener and its clients on the Overview and Agents screens. The page never shows the token. See [WEB-PAGE.md](WEB-PAGE.md).

> [!NOTE]
> The address and the client name are information, not proof ([SECURITY.md](../SECURITY.md#what-the-network-listener-changes)).

<details>
<summary>Limits of the terminal lines</summary>

- The terminal shows at most 10 such lines a minute. Further addresses are summed up in one line, `[listen] refused 12 wrong tokens from 4 other addresses`.
- The lines `[listen] could not listen: …` and `[listen] could not make a new token: …` go to stderr.
- Wrong tokens show in the web page as the state `wrong token`.

</details>

## Stopping and running

- **Stop `expose`** with Ctrl-C in its terminal. No port stays open. A running `ssh`, `kubectl` or `local` call of the network ends with it. A running call to a database, `http`, `command` or `mcp` target runs in `start`: it goes on to its end or its time limit, as with a local agent. The targets stay open, and agents on this machine notice nothing.
- **Stop `start`** and the targets close. `expose` keeps listening, and each call answers that no session is active.
- **Start `start` again** and `expose` serves the new session. You need not restart `expose`.
- **Without a terminal:** make the token first, in a terminal. Then give `expose` no stdin:

```
ksproxy expose --all-projects --all --listen 192.0.2.20:7443 < /dev/null
```

## Moving from `start --listen`

`ksproxy start` has no `--listen`, `--new-token`, `--tls-cert` or `--tls-key` any more. These options belong to `ksproxy expose`.

| Before | Now: first terminal | Now: second terminal |
|---|---|---|
| `ksproxy start --all --listen 192.0.2.20:7443` | `ksproxy start --all` | `ksproxy expose --all --listen 192.0.2.20:7443` |
| `ksproxy start --project shop,ops --all --listen 192.0.2.20:7443` | `ksproxy start --project shop,ops --all` | `ksproxy expose --project shop,ops --all --listen 192.0.2.20:7443` |
| `ksproxy start --all-projects --all --listen 192.0.2.20:7443` | `ksproxy start --all-projects --all` | `ksproxy expose --all-projects --all --listen 192.0.2.20:7443` |

The token you have stays valid, and the URLs are the same.

## The other way: ssh

An agent on another machine can also use a project of this machine over ssh, with a key limited to one command. That way needs no network port of ksproxy. See [PROJECTS.md](PROJECTS.md#from-another-machine-over-ssh).
