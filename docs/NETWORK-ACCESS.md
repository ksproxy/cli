# Network access: exact rules and limits

Serve your projects to an agent on another device of your local network, or on this machine. What it changes for security: [SECURITY.md](../SECURITY.md#what-the-network-listener-changes).

**Contents**

- [Addresses](#addresses)
- [URLs and clients](#urls-and-clients)
- [The token](#the-token)
- [Plain HTTP and TLS](#plain-http-and-tls)
- [What the listener refuses](#what-the-listener-refuses)
- [Seeing who is connected](#seeing-who-is-connected)
- [Stopping and running](#stopping-and-running)
- [The other way: ssh](#the-other-way-ssh)

> [!IMPORTANT]
> **By default ksproxy opens no network port.** With `--listen`, `ksproxy start` serves its projects over HTTP, in one terminal:
>
> ```
> ksproxy start --project shop,ops --all --listen 192.168.1.20:7443 --listen 127.0.0.1:7443
> ```

## Addresses

- **Several:** `--listen` may be given several times.
- **An IP address, never a name.** IPv6 goes in brackets: `[fd00::5]:7443`.
- **Loopback or private only,** and an address of this machine. `0.0.0.0`, `::` and every other address are refused before anything opens.
- **One at a time:** only one `start` with `--listen` runs.

> [!WARNING]
> **Private is about addresses, not about who is near.** A private address on a VPN or overlay interface reaches every peer of that network. A link-local address on an interface such as `awdl0` or `llw0` on macOS can reach nearby Apple devices that are not on your network. Choose the addresses with care, and keep the token secret in every case.

## URLs and clients

- **One URL per project:** `POST http://192.168.1.20:7443/p/shop/mcp` reaches `shop`; `/mcp` reaches the default project. A project that this `start` does not run answers `404`.
- **No URL for every project.** With `--all-projects`, each project that `start` opened has its URL. A project that was skipped or left out has no URL here and answers `404`. `ksproxy mcp --all-projects` is for an agent on this machine only: see [PROJECTS.md](PROJECTS.md#one-mcp-entry-for-every-project).
- **Clients:** Claude Code and other MCP clients that can send a token in a header. Not the Claude app.

When `start` makes a token, it prints it once, with one line per project. Run the line on the machine of the agent. Any listen address works in it:

```
claude mcp add --transport http ksproxy-shop http://192.168.1.20:7443/p/shop/mcp --header "Authorization: Bearer ksp_…"
```

The default project is `ksproxy-default`, with the URL `http://HOST:PORT/mcp`.

## The token

> [!IMPORTANT]
> **Keep the token as you keep a password.** Whoever holds it can use every project of that `start`, with the rules of each target, until you revoke or replace it.

- **One token for every project,** valid for one year, or until it is revoked or replaced.
- **Only its SHA-256 is kept,** in `listen/token.json` in the state folder.
- **Look:** `ksproxy token` shows when it was made, when it expires, whether it is revoked, and when and from where it was last used. Never the token.
- **Revoke:** `ksproxy token revoke` ends it at once, from any terminal.
- **Replace:** a new token is made, and shown, only when the output of `start` is a terminal. Type `new-token` and Enter, or start with `--new-token`. With `--interactive`, press `c`, then `n`. The old token stops at once.
- **See it again:** only with `--interactive`, in the start that made it: press `c` ([START-INTERACTIVE.md](START-INTERACTIVE.md#the-page-to-connect)). That start keeps the text in memory, never in a file.
- **Later starts** print only `token from 2026-11-22, expires 2027-11-22`, and warn in the last 30 days.

```
ksproxy start --project shop --listen 192.168.1.20:7443 --new-token
ksproxy token revoke
```

<details>
<summary>Messages about the token</summary>

- Output is a file or a pipe and a new token is needed: `start` refuses before anything opens with `a new token is shown only on a terminal: run this start once with its output on a terminal`.
- A typed `new-token` then prints `[listen] a new token is shown only on a terminal`.
- The token file cannot be read: `start --listen` stops with `cannot read FILE: start with --new-token to replace it`.

</details>

## Plain HTTP and TLS

> [!WARNING]
> **Plain HTTP is the default.** TLS stays optional. On plain HTTP, anyone who can record the traffic of that network can read the token and every answer.

On a shared network, use TLS with your own certificate. Both files or neither, only with `--listen`. The URLs then start with `https`:

```
ksproxy start --project shop --listen 192.168.1.20:7443 --tls-cert cert.pem --tls-key key.pem
ksproxy start --project shop --listen 192.168.1.20:7443 --tls-cert cert.pem --tls-key <(pass show ksproxy/tls-key)
```

- **Each file:** a regular file of at most 4 MiB, or the pipe of a process substitution (second line above), so the key need not be on the disk.
- **Never reachable:** the key file is read once, and a local target can never reach it. `ksproxy check` cannot know about this file.

<details>
<summary>TLS messages</summary>

- A folder, a named pipe made with `mkfifo` or a device is refused at once with `--tls-cert: cannot read FILE: is not a regular file` (or `--tls-key: ...`), and a larger file with `: is larger than 4 MiB`.
- A file that cannot be read for another reason, such as a missing file: `--tls-cert: cannot read FILE`.
- A pair that does not belong together is refused before anything opens with `--tls-cert and --tls-key cannot be used together: MESSAGE`.

</details>

## What the listener refuses

Every rule, refusal, review and limit of `ksproxy mcp` applies to these calls unchanged.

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

- **Terminal:** `[listen] 192.168.1.31 claude-code 2.1 connected` when an address first sends a valid request (a program that gives no name is shown by its `User-Agent`, or as `unknown`), and `[listen] refused 3 wrong tokens from 192.168.1.50` after wrong tokens.
- **Status:** `ksproxy status` shows the listen addresses, the token and each client with its last call and number of calls.
- **Log:** every call from the network carries `from ADDRESS`. `ksproxy log --from 192.168.1.31` shows only those.
- **Web page:** `ksproxy start --listen ... --view` shows the listener and its clients on the Overview and Agents screens: each address, program, state, last call and number of calls. The page never shows the token. See [WEB-PAGE.md](WEB-PAGE.md).

> [!NOTE]
> The address and the client name are information, not proof ([SECURITY.md](../SECURITY.md#what-the-network-listener-changes)).

<details>
<summary>Limits of the terminal lines</summary>

- The terminal shows at most 10 such lines a minute. Further addresses are summed up in one line, `[listen] refused 12 wrong tokens from 4 other addresses`.
- The lines `[listen] cannot listen: …` and `[listen] cannot make a new token: …` go to stderr.
- Wrong tokens show in the web page as the state `wrong token`.

</details>

## Stopping and running

- **Stopping:** Ctrl-C, or closing the terminal, ends every running call, network calls too: the listener stops their programs and waits at most 5 seconds.
- **Foreground only.** `start --listen` must run in the foreground of a terminal. As a background job (`&`) the system stops `start --listen` when it reads the terminal for `new-token`.
- **Without a terminal:** make the token first, in a terminal. Then give `start` no stdin:

```
ksproxy start --project shop --all --listen 192.168.1.20:7443 < /dev/null
```

## The other way: ssh

An agent on another machine can also use a project of this machine over ssh, with a key limited to one command. That way needs no network port of ksproxy. See [PROJECTS.md](PROJECTS.md#from-another-machine-over-ssh).
