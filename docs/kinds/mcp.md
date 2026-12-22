# The mcp kind

Use the tools of an MCP server, local or remote, without holding its credential. The agent sees each allowed tool as `TARGET__TOOL` (`mcp_call` reaches the same tools). The word for `ksproxy check` is `mcp`. Shared fields: [RULES.md](../RULES.md#the-fields). Block rules in general: [RULES.md](../RULES.md#block-rules).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
  - [The server's environment](#the-servers-environment)
  - [`command` and `url` are not secret fields](#command-and-url-are-not-secret-fields)
- [How a call arrives](#how-a-call-arrives)
  - [Rules](#rules)
  - [Pinned arguments](#pinned-arguments)
  - [A rule cannot limit what a query reads](#a-rule-cannot-limit-what-a-query-reads)
  - [What the agent sees](#what-the-agent-sees)
- [The parts of this kind](#the-parts-of-this-kind)
  - [Pinning](#pinning)
  - [What you see at `ksproxy start`](#what-you-see-at-ksproxy-start)
  - [The health check](#the-health-check)
  - [See the requests: `-v`](#see-the-requests--v)
  - [`ksproxy check` and `ksproxy doctor`](#ksproxy-check-and-ksproxy-doctor)
  - [After a reconnect](#after-a-reconnect)
  - [The OAuth login in a browser](#the-oauth-login-in-a-browser)
  - [Remote Atlassian server](#remote-atlassian-server)
  - [What is not supported](#what-is-not-supported)
- [Block rules](#block-rules)
  - [What a block rule does not see](#what-a-block-rule-does-not-see)
- [Examples](#examples)

## In short

- **Local (`command`) or remote (`url`).** A remote server takes `login` `none`, `token`, `basic` or `oauth` (a login in your browser). Secrets go in `env` as a source object (local), or in `credentials` (remote). [SECRETS.md](../SECRETS.md#the-four-sources) has the sources.
- **Every call is checked.** `ksproxy start` starts the server (or connects) with the credential it holds. Each call is checked against your rules (everything not allowed is refused), run, cleaned of secrets and logged.
- **No new command and no new flag.** Choose `mcp` targets in the picker or with `--all`, like any target.
- **Tools appear as `TARGET__TOOL`.** After you add your first `mcp` target, reconnect the agent's ksproxy server once (in Claude Code, `/mcp`). After its table, `ksproxy start` prints the hint `ksproxy mcp-template claude`, the command that prints the line that adds ksproxy to Claude Code ([PROJECTS.md](../PROJECTS.md#one-mcp-entry-for-every-project)).

> [!WARNING]
> **A local MCP server is third-party code that runs as you.** Read [what the MCP server changes](../../SECURITY.md#what-the-mcp-server-changes) before you add one. Pin its exact version ([Pinning](#pinning)): the pin does not fix the package's dependencies.

> [!WARNING]
> **A local server's tools can read any file that the server process can,** the [private files](../SECRETS.md#files-as-secrets) of ksproxy included. ksproxy cannot tell which argument of a tool is a path.

> [!IMPORTANT]
> A rule cannot limit what a query (JQL, a search) reads. The rights of the account behind the credential are the real boundary ([details](#a-rule-cannot-limit-what-a-query-reads)).

## Set it up

1. Add the server under `mcp` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "mcp": [
         {
           "name": "jira",
           "command": ["uvx", "mcp-atlassian@0.24.8"],
           "env": {
             "JIRA_URL": "https://jira.example.com",
             "JIRA_API_TOKEN": { "from": "secret", "key": "JIRA_TOKEN" }
           },
           "allow": ["jira_get_issue", { "tool": "jira_add_comment", "arguments": { "issue_key": "regex(SHOP-[0-9]+)" } }]
         }
       ]
     }
   }
   ```

2. Test a rule. Nothing is opened: `ksproxy check mcp jira jira_get_issue '{"issue_key":"SHOP-1"}'`
3. Check the server: `ksproxy doctor --all`
4. Open it: pick it in `ksproxy start`, or `ksproxy start --all`. The first `uvx` run downloads the package, so it can take a while.

> [!TIP]
> A remote server needs `url`, `login` and `credentials` in place of `command` and `env`: see the examples at the end.

## The fields

Each target has exactly one of `command` and `url`.

| Field | Takes |
|---|---|
| `command` | A local server over stdio: a list of words, started without a shell, in an empty private folder. `uvx`, `npx`, `pipx`, `bunx`, `docker run -i --rm` and a program on your `PATH` all work. `command[0]` is checked as the `command` kind checks its program, and a package runner must be pinned ([Pinning](#pinning)). |
| `url` | A remote server over HTTP. `https` or `http`, any host: TLS is your choice. Any other scheme, a user name or a password in it is refused. A query such as `?tools=all` is allowed. No redirect is followed. Plain `http` to a host other than `localhost`, `127.0.0.1` or `[::1]` gives a warning at `start` and `check`: anyone on the way can read the credential and every answer. |
| `login` | With `url`: `none` (default), `token` (`credentials.token`, sent as a bearer token), `basic` (`credentials.user` and `credentials.token`) or `oauth` ([a login in your browser](#the-oauth-login-in-a-browser); no `credentials.token` or `user`). |
| `credentials` | Only with `url`: the keys below. |
| `headers` | Only with `url`, with any `login`: 1 to 16 header names to a plain text. Secret headers go in `credentials.headers`. Details below. |
| `pingTimeoutSeconds` | Only with `url`: 1 to 60, default 10. How long `start` waits for the answer of its [health check](#the-health-check) before it counts the check as failed. The 5-minute ping interval and `timeoutSeconds` do not change. A long wait delays the health checks of the targets after it in that round. |
| `scopes` | Only with `login` `oauth`: 1 to 64 scope names, each 1 to 128 characters without spaces, double quotes or backslashes, such as `["user:read", "dns.read"]`. Left out, the login asks for the scopes the server names when it refuses the first request, else those its metadata lists, else none, and adds `offline_access` when the authorization server lists it. |
| `callbackPort` | Only with `login` `oauth`: an integer from 1024 to 65535, the port on `127.0.0.1` where the browser's answer is waited for. Left out, a free port is used. |
| `env` | With `command`: the server's environment variables. A plain string, or a source object such as `{ "from": "secret", "key": "NAME" }`: it is a secret, hidden everywhere (also without the spaces and line ends at its ends, as a server that trims it shows it). A name that starts with `LD_` or `DYLD_` is refused, as for the `command` kind. |
| `arguments` | Pins arguments: [Pinned arguments](#pinned-arguments). |
| `block` | Rules that refuse a call whatever `allow` holds: [Block rules](#block-rules). |
| `timeoutSeconds` | 1 to 600, default 60. The time limit of one call. A tool argument named `timeout_seconds` goes to the server unchanged. |
| `review` | Not available for `mcp`: it is an inventory error. |

- **`start` warns** when a plain `env` value looks like a secret (a name with `TOKEN`, `PASSWORD`, `KEY` or `SECRET`, or such a value): use a source object. The warning writes it as `{"fromEnv": NAME}`, the old form.
- **Short secret header values.** A value shorter than 8 characters is matched as a whole piece of an address (a host label in any letter case, the port, a query name or value, a path part) or as a whole scope word, client id or token, not inside a longer word, and fails the login. A shorter value that holds `.`, `/`, `=`, `&`, `?` or `:` is matched anywhere. Such an address ends the login with `an address of the login holds the value of a secret header`.
- **`headers` and `credentials.headers`** follow the rules, the weak-match warning and the refused names of the [http kind](http.md#the-fields), and also refuse `Mcp-*`, `Last-Event-ID` and `Accept`. They go only to the address of the server itself, also with the first request that looks for its login, and never to an address of the login (metadata, issuer, token, registration, revocation), to the browser or to a redirect. ksproxy's own headers and the `Authorization` of the login win. A header such as `X-Gitlab-Mcp-Server-Read-Only: true` is a help, not the lock: the lock is the `allow` list.

<details>
<summary>More on secret headers, and the warnings about secrets</summary>

- **A browser login** drops a scope word of its servers that holds a secret header value, and uses no address, client id or token that holds one. Such an address ends the login with `an address of the login holds the value of a secret header`.
- **Matching.** Values of 8 or more characters are hidden everywhere. A shorter value is matched as a whole piece of an address (a host label in any letter case, the port, a query name or value, a path part) or as a whole scope word, client id or token, not inside a longer word, and fails the login. A shorter value that holds `.`, `/`, `=`, `&`, `?` or `:` is matched anywhere.
- **A `401` or `403` at the open** skips the target as refused, also with `login` `none`; a ping that gets one refuses it. A call that gets a `403` keeps that status.

</details>

**The keys of `credentials`** (remote servers):

| Key | Takes |
|---|---|
| `token` | a source; the token of `login` `token`, or the second half of `basic` |
| `user` | a plain text or a source; the user of `login` `basic` |
| `headers` | 1 to 8 header names, each to a source. Hidden everywhere. |

```json
{ "name": "tickets", "url": "https://mcp.example.com/mcp", "login": "basic",
  "credentials": { "user": "agent@example.com", "token": { "from": "secret", "key": "TICKETS_TOKEN" } },
  "allow": ["search"] }
```

A local server takes its secrets in `env`, never in `credentials`.

Old fields: `tokenEnv`, `userEnv`, `secretHeaders` and `env.NAME.fromEnv` still work with a warning until 1.0: [The old fields](../SECRETS.md#the-old-fields).

### The server's environment

- **Only a small environment.** `PATH`, `HOME`, `LANG`, `LC_ALL`, `TMPDIR`, the cache folders `XDG_CACHE_HOME`, `UV_CACHE_DIR` and `npm_config_cache` when set, and your `env`.
- **Nothing else** of `ksproxy start` reaches it. Proxy and certificate variables reach the server only through `env`.
- **Extra CAs** are not passed on: give a local server the CA through its own setting in `env`.

### `command` and `url` are not secret fields

> [!WARNING]
> `start` and `check` warn when a part of the path of `url`, a query name or a query value looks like a secret, and when a word of `command` does: an option such as `--token`, a setting such as `-e GH_TOKEN=...` (write `-e GH_TOKEN` and set it in `env` instead), a header such as `Authorization: Bearer ...`, or a URL with a password.

- **Shown:** `session.json` and the `OPENING` entry of the log show the command. For a remote server they show the origin and the path of the URL only, never its query; a part of the path that looks like a secret shows as `[hidden]`. The terminal shows neither: its `OPENING` row has the description.
- **Put keys elsewhere:** a source object in `env` for a local server; `credentials` for a remote one. `session.json` and the log hold the names of the headers only.

> [!WARNING]
> A remote server that only takes its key in the URL cannot be given one safely.

## How a call arrives

### Rules

A rule is the name the server gives the tool (`jira_get_issue`, not `jira__jira_get_issue`). It is one of:

- **A string:** allows that tool with any arguments.
- **An object** `{ "tool": NAME, "arguments": { ARG: VALUE } }`: allows the tool only when every named top-level argument is present and matches. A `VALUE` is:
  - a JSON string, number or boolean that must be equal;
  - `"*"`: present, any value (`"\\*"` is a literal star);
  - `"regex(...)"`: must match the whole text of the value (a string as it is, anything else as compact JSON with sorted keys), at most 1,000 characters, stopped after 100 ms.

- **Free arguments.** Arguments a rule does not name are free.
- **No `"any"`.** `"allow": "any"` is an error for `mcp`: list the tools. There is no regex over a whole rule and no dotted path.
- **Schema.** When the server's schema lists its arguments, an argument the schema does not declare is refused, and a rule that names an argument the schema lacks gives a warning at start.
- **Size.** The arguments of a call are at most 192 KiB of JSON and 64 levels deep, the arguments object counted as the first level. A structured answer nested deeper than 1000 levels is not shown.

### Pinned arguments

`"arguments": { "cloudId": "0123-example" }` on the target adds those values to every call of a tool whose schema declares them, and refuses a call whose own value differs.

- **Hidden from the agent:** they are removed from the schema it sees. Use it where one account reaches several sites or projects.
- **Only where declared.** A pin goes only to a tool whose schema declares it. A rule that names a pinned argument allows a tool that does not declare it no call at all: the call is refused, and `start` warns about such a rule.

### A rule cannot limit what a query reads

A regex on a query-language value (JQL, CQL, a search string) cannot say what the query reads: `project = SHOP OR project = HR` can pass a pattern meant for `SHOP`.

> [!IMPORTANT]
> Rules choose tools and fixed values. The rights of the account behind the credential limit the data: give the server an account with only the rights the agent needs, and read what a server does before you add it.

### What the agent sees

- **`TARGET__TOOL`.** For example `jira__jira_get_issue`, with the server's input schema. The description starts with `[from the MCP server "jira"]`, so the agent knows the text comes from the server. The tools exist while a session of the project runs, listed after ksproxy's own tools. The whole name is at most 50 characters.
- **`--all-projects`:** the name is `PROJECT__TARGET__TOOL` (for example `shop__jira__jira_get_issue`), and the description starts with `[from the MCP server "shop/jira", tool "jira_get_issue"]`. A name that is too long is shortened ([PROJECTS.md](../PROJECTS.md#one-mcp-entry-for-every-project)).
- **`mcp_call`.** A fixed tool with `target`, `tool` and `arguments` answers when called, but is not in the tool list. It serves clients that cannot refresh their list. Calls go through the same rules, audit and answer, logged as `mcp_call`. The agent's arguments are sent as given; the time limit is `timeoutSeconds`.
- **`list_targets`** shows the target, its state, its `block` list when not empty and, in `tools`, the exported tool names. `AGENT.md` says which tools are exported, lists the blocked ones and repeats the warning about queries.
- **When the list changes.** Over the local `ksproxy mcp`, the agent is told within about 2 seconds (`list_changed`) when tools appear or go, if the inventory held an `mcp` target (or could not be read) as the agent connected. With `--all-projects` it is always told. Over the network listener nothing is pushed: a client sees the tools after it reconnects or asks again.

> [!NOTE]
> **Secrets in a schema.** A secret of the target is hidden in every key, text and number of an input schema. A number holds a secret when its text holds one, or when it equals a secret written as a decimal number and is written with 8 characters or more (JSON keeps only about 17 digits of a number, so a longer one arrives rounded; a shorter number, such as 42 for the secret `00000042`, is not hidden by its value, which would tell the secret). In `default`, `enum`, `const` and `examples` such a number becomes a text with `[hidden]` in it, for example `"default": "[hidden]"`. Anywhere else, such as `maximum` or `maxLength`, the schema needs a number there, so that keyword is left out of the schema the agent sees; the tool stays usable, and the server still checks its own input.

<details>
<summary>More about the tool list</summary>

- **Answers are text.** An image, audio or binary part becomes one line such as `[image, image/png, 41213 bytes, not shown]`. An answer the server marks as an error is an error answer. The usual output limit applies.
- **One at a time.** Calls to one local server run one at a time.
- **Cleaned descriptions.** Clipped to 1,000 characters, control and hidden characters removed. `outputSchema` and `annotations` are never passed on.
- **Requests from the server** (sampling, elicitation, roots) are told they are not supported, and the call goes on. If the server then says it needs input, the call ends as an error.

A tool is **not listed** when:

- its name has characters outside `A-Za-z0-9_-`;
- its schema is not an object schema, or has a top-level `oneOf`, `anyOf` or `allOf`;
- the server lists the name twice;
- a key or a value of its schema (other than a description or a title) holds a hidden character (a control, format or variation selector character; a newline or a tab is fine);
- a limit is passed: 200 tools per target, 64 KiB and 64 levels per schema, 1 MiB for all of a session.

`start` warns for each.

</details>


## The parts of this kind

### Pinning

A server run by a package runner downloads and runs code at every start, so the version must be exact. The check is made per runner. An option the check does not know is refused (so is a short option group such as `-it`).

| Runner | Required | Refused |
|---|---|---|
| `npx`, `bunx` | An exact version on every package, every `-p` or `--package` value too: `name@1.2.3`, `@scope/name@1.2.3`. | A package with no exact version (a range, or a tag such as `@latest`); `npx -c` and `--call`. |
| `uvx` | The command word as `name@1.2.3`, or `--from` with an exact version (`name==1.2.3` or `name@1.2.3`); every `--with` exact too. | `@latest`, wildcards such as `==1.2.*`, git, URL and path specs, `--with-requirements`, `--with-editable`. |
| `pipx` | `pipx run`, with an exact version in `--spec` or in the package word (`name==1.2.3`). | Any other `pipx` command; `--pip-args`. |
| `docker run`, `podman run`, `nerdctl run`, `finch run` | An image with a tag other than `latest`, or a digest (`@sha256:...`), and the options `-i` and `--rm`. | Any other subcommand; an image with no tag or `latest`; `-t`, `--tty`, `-d`, `--detach`. |

- **Digest beats tag.** Whoever publishes an image can move a tag; only a digest fixes it.
- **The runner** is found by the base name of `command[0]`, in any letter case. `go run` of a module needs an exact version (`path@v1.2.3`).
- **Refused runners,** whatever their words: `npm`, `pnpm`, `pnpx`, `yarn`, `bun`, `uv`, `deno`, `dnx`, `pixi`, `mise`, `corepack`, `python -m pipx` and `python -m uv`: each can download and run a package in a way the check cannot read. Use `npx`, `bunx`, `uvx` or `pipx run` with a pin, or `node` or `python` for a script of your own.
- **Your own program** (`github-mcp-server stdio`) is not checked. An error says how to pin the package.

> [!IMPORTANT]
> The pin fixes the package, **not its dependencies**. They are chosen when the package starts. For `uvx`, `--exclude-newer DATE` fixes them to a date: `["uvx", "--exclude-newer", "2026-11-01", "mcp-atlassian@0.24.8"]`.

### What you see at `ksproxy start`

```text
KIND  STATUS   NAME  DESCRIPTION               ALLOWED
mcp   OPENING  jira  Jira of jira.example.com
mcp   UP       jira  Jira of jira.example.com  3 of 41 tools
```

- **`3 of 41 tools`:** the agent gets 3 of the 41 tools the server lists: those the target exports, less those the 1 MiB of a session leaves out. `OPENING` shows only when the start takes more than 2 seconds. The audit log keeps the command and the number of variables in its `OPENING` entry.
<details>
<summary>Waiting time and warnings</summary>

- **Waiting.** Up to 120 seconds for a local server, 30 for a remote one. Ctrl-C ends the wait. A server whose tool list takes more than 16 MiB over all its pages is skipped.
- **Warnings.** A rule (also a block rule) names a tool the server does not list; a tool is not exported; a plain `env` value looks like a secret; a secret is shorter than 8 characters (or, for a local server, a part of it is once its end spaces are cut): hiding it can give it away.

</details>

- **A short secret** (under 8 characters, or for a local server a part of it once its end spaces are cut) gives a `WARN` at `start`: hiding it can give it away.
- **A server that stops** makes its target `down`. It is not restarted.
- **A remote server that cannot be reached** is explained from a fixed list chosen by the error's code only, never its message, which could hold a secret.
- **A token refused while `start` runs** (`401` to a call or a ping after the target opened): ksproxy gets no new token and sends nothing more to that server for the target, not even the end of its session at the stop. The full texts are in the fold below.
- **The server's stderr** (last lines, cleaned, secrets hidden, also one that spans lines) shows **in the `start` terminal only**. The audit log gets a fixed text, and the agent never sees it, because it can hold a token. A few cut or escaped pieces of a secret can still show there: [SECURITY.md](../../SECURITY.md#what-the-mcp-server-changes).

<details>
<summary>A remote server that cannot be reached, and a token refused while start runs</summary>

**Cannot be reached.** `start` and `doctor` say why, from a fixed list chosen by the error's code only (never its message, which could hold a secret), and a call that fails the same way says it in its answer. The reasons: the server's certificate is not trusted (set `extraCaFiles`, or `NODE_EXTRA_CA_CERTS` for `start`, to its CA; see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)), the certificate has expired or is not valid yet, the certificate is for another host name, the connection was refused, the host name was not found, the connection timed out, and the connection was closed by the other side. Any other error gives no reason.

**A token refused while `start` runs.** When the server of a remote target with `login` `token` or `basic` answers `401` to a call or a ping after the target opened, ksproxy gets no new token and sends nothing more to that server for the target, not even the end of its session at the stop. The call that met the refusal answers `the target TARGET is not available: its login must be renewed by the owner`, and every later call is refused at once with `REFUSED (mcp TARGET): the target TARGET is not available: its login must be renewed by the owner`, without a request. The `start` terminal and the audit log get one `DOWN` line with `the server refused the token` at once, and the target is `down` in `session.json` with that reason; the health check passes over it, so no other `DOWN` line and no `UP` follow. ksproxy gets no new token by itself: it does not run the command again, ask in the terminal or read the store. To connect again, give the new value where it comes from (the source of its command, or `ksproxy secrets set NAME` for a value kept in the store), then run `ksproxy reconnect TARGET` (see [RECONNECT.md](../RECONNECT.md)). A value that a variable gives needs a stop of `start` and a new start with the new value. A `401` when the target opens still skips it, and a target with `login` `none` keeps the answer `the MCP server answered HTTP 401`.

</details>

### The health check

`start` checks a remote server every 5 minutes. A server of the 2026-07-28 version gets `server/discover`, as at the open, because that version has no `ping`. An older server gets `ping`. Any answer, a JSON-RPC error and `429` too, counts as up; `401` and `403` are refusals as above where they refuse the target, and down where they do not; anything else is down. The content of the answer is not used.

A down target says why, in one of these fixed texts (never a text from the server):

- `the MCP server did not answer a ping` or `the MCP server did not answer server/discover`: no answer or no response.
- `the MCP server answered the ping with HTTP N` or `the MCP server answered server/discover with HTTP N`: an HTTP status that is not 2xx.

When it answers again, the row says `the MCP server answers again`.

### See the requests: `-v`

`ksproxy start -v` prints one line for each request that ksproxy makes to the server of an open `mcp` target. Use it to see why a health check failed. The line shows the time, the kind, the target, the step, the HTTP status, the milliseconds from the send to the outcome, and the outcome.

An example (not real output):

```text
14:15:03  mcp  github-acme  initialize             HTTP 200    210 ms  answered
14:20:03  mcp  github-acme  ping                   HTTP 502     95 ms  HTTP 502
14:26:40  mcp  github-acme  tools/call push_files  HTTP 200   1830 ms  answered
14:31:12  mcp  github-acme  ping                   -         10000 ms  no answer within 10 s
```

- **Steps.** `server/discover`, `initialize`, `tools/list` (each page), `ping` (older servers; `server/discover` again for a 2026-07-28 server), `tools/call TOOL`, the `initialize (renew)` of a session that expired, a request sent again (`(resend)`, after a renewal or a renewed token), and the `DELETE` that ends a session at the stop. Notifications have no line.
- **Status.** `HTTP 200` and so on for a remote server. `-` for a local server, and when no response came.
- **Outcome.** One of: `answered`, `N tools` (a page of `tools/list`), `JSON-RPC error CODE`, `HTTP N`, `no answer within N s`, `answer cut off`, `answer too large`, `answer not JSON`, a reason such as `the connection was refused`, or `no response`. It is never a text from the server.
- **Reconnect.** `ksproxy reconnect` of a target while `start -v` runs prints its requests in the `start` terminal as well.

> [!IMPORTANT]
> The lines go to the `start` terminal only: never to the audit log, `session.json`, the web page, `ksproxy log`, the listener or the agent. They hold no address, header, token, tool argument, answer or server error text. Without `-v` nothing is printed.

Under `--log-format`, the step, status, time and outcome are in `{command}`. With `json` each line is one object with `"event":"said"` and the same text as `message`.

### `ksproxy check` and `ksproxy doctor`

- **`ksproxy check mcp NAME TOOL`** and `ksproxy check mcp NAME TOOL '{"issue_key":"SHOP-1"}'` answer from the rules alone (there is no session). `mcp` is the kind word, not a flag.
- **`ksproxy doctor`** starts the server and lists its tools. For a local server it reports `N tools listed, M exported; the credential is checked only by a call`: doctor never calls a tool, so it cannot show that the token works. For a remote server the authenticated tool list proves the token.

### After a reconnect

`ksproxy reconnect NAME` ([RECONNECT.md](../RECONNECT.md)) closes one `mcp` target and opens it again while `start` runs. The server lists its tools again, so they can change. The rules are those `start` loaded: a new tool is exported only when a rule names it.

- **The new list.** `mcp-tools.json` is written again with the new list of that target; the pid and start time stay. With the rules `["search", "fetch"]` and a server that now lists `fetch` too, the agent sees `cloudflare__fetch` beside `cloudflare__search`.
- **The agent is told** within about 2 seconds over the local `ksproxy mcp` (`list_changed`). Over the network listener nothing is pushed: a client sees the new list when it asks for the list again.
- **Room.** A reconnect of that other target gives it the room that is free then. `list_targets` names both.
<details>
<summary>Failed reconnects and the 1 MiB of a session</summary>

- **A reconnect that fails.** The target leaves the file, and the other lists stay as they were. When no `mcp` target is open any more, the file is removed.
- **The 1 MiB of a session** is shared by all `mcp` targets. At a reconnect only the list of the reconnected target is cut when room runs out, and `start` says `N more tools are not exported: the tools of a session take at most 1 MiB` for it only. A reconnect never changes the list of another target: it is not cut, and it does not grow either, also when room is free now.

</details>

<details>
<summary>A new login at a reconnect</summary>

A target with `"login": "oauth"` uses its remembered login at a reconnect, and renews it when it can. When the login has ended or there is none, the running `start` logs in again. It listens for the browser on `127.0.0.1`, as at its begin, and gives `ksproxy reconnect` the login address only. The command prints `open this address in a browser to log in:`, the address and `waiting for the login in the browser`, and opens your browser at it, on macOS, or on Linux with a display. `start` itself opens no browser then, and it needs no terminal: the terminal of `start` shows the address too, and asks `or paste here the address the browser ended on (hidden): ` only when it can ask. When you are logged in, `start` opens the target, then writes the new login to the store, and then the command prints `mcp TARGET UP`. With no answer within 5 minutes, the result is `mcp TARGET SKIPPED the browser login failed: no answer from the browser within 5 minutes`. No token and no code goes to the command. The address holds no token, no code and no verifier: besides the address of the authorization server, it holds the client id, the answer address on `127.0.0.1`, the scopes, the address of the MCP server, the `state` and the PKCE challenge of the login, as the address that `start` prints at its begin. Logins at a reconnect run one at a time: a login holds the terminal of `start` until it ends, so a second login waits for it. See [RECONNECT.md](../RECONNECT.md#a-new-browser-login).

</details>

### The OAuth login in a browser

Some remote servers take no token you make yourself: you log in in your browser, once. Set `"login": "oauth"`; the target has no `credentials.token` or `user`, since the login is the secret and ksproxy keeps it.

1. Run `ksproxy start` in a terminal.
2. ksproxy asks the server without a login, finds its authorization server, registers itself there (dynamic registration, a public client with no secret; the client is kept for that authorization server and answer address, so a fixed `callbackPort` reuses it), prints the login address as one whole line and opens it in your browser (macOS, or a Linux desktop).
3. Log in and allow ksproxy. The browser comes back to `127.0.0.1` and shows `ksproxy: the browser's part of the login is done; you can close this tab.`
4. On another machine (you reached this one over ssh), copy the address the browser ended on (it starts with `http://127.0.0.1`) and paste it at `or paste here the address the browser ended on (hidden): `. The wait lasts at most 5 minutes, and Ctrl-C ends it.

```text
KIND  STATUS   NAME        ALLOWED
mcp            cloudflare  open this address in a browser to log in:
https://auth.example.com/authorize?response_type=code&client_id=...
mcp            cloudflare  waiting for the login in the browser
or paste here the address the browser ended on (hidden): 
mcp            cloudflare  logged in
mcp   UP       cloudflare  1 of 12 tools
```

- **Remembered.** Once `UP`, the login is kept in the store ([Logins](../SECRETS.md#logins)). The address holds no token and is never written to the audit log.
- **Later starts** use the remembered login with no browser. The short token (access token) is renewed with the long one (refresh token) when it is about to end, also while `start` runs, and once more after a `401`, with the request sent again once.
- **When a login ends** ksproxy renews nothing more and sends nothing to that server for the target; the `start` terminal and the audit log get one `DOWN` line at once: `the login ended: log in again`. By itself, ksproxy opens no browser and asks nothing while `start` runs. To log in again: `ksproxy reconnect TARGET` ([After a reconnect](#after-a-reconnect)).
- **Dynamic registration only.** A server that offers none gives `the authorization server offers no registration`; a server that needs a client secret refuses the registration or the code. For such a server keep `"login": "token"` with a token you make yourself.

> [!NOTE]
> TLS stays your choice: an address of the login may be plain `http`. On a host that is not this machine, ksproxy says once that its tokens travel without TLS, and goes on. No request of the login follows a redirect.

<details>
<summary>Logins: more cases and the exact texts</summary>

- **When a login ends** (renewal refused, no long token to renew with, or `401` again after a renewal), ksproxy renews nothing more and sends nothing to that server for the target. The call answers `the target TARGET is not available: its login must be renewed by the owner`, later calls are refused at once, and one `DOWN` line says `the login ended: log in again`. ksproxy opens no browser by itself while `start` runs. To log in again: `ksproxy reconnect TARGET` ([After a reconnect](#after-a-reconnect)).
- **Permissions.** On `403` with `insufficient_scope`, the call answers `the login does not allow this: the server asks for SCOPES; add them to "scopes" and start again`. A `403` never opens the browser: you choose what ksproxy asks for.
- **One login for each target.** It belongs to the project, the target name and its `url`: two targets with the same `url` are two logins (two accounts); a changed `url` makes a new login.
- **Without a terminal,** a target with a remembered login opens; one without is skipped with `not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs`.
- **`ksproxy doctor`** uses the remembered login, renews it when it is about to end, never opens a browser and asks no question of the login (the passphrase of the store may still be asked). Without a login it reports `FAIL` with that same text.

**Later starts.** Every open first reads the server's metadata and that of its authorization server, without a login, also when a login is remembered. When the authorization server cannot be reached, the target is skipped with `the browser login failed: a server of the login could not be reached`, although no browser was used. A remembered login is used with no browser and no question of the login (the passphrase of the store may still be asked); only the plain-http warning, or a failed write, says a line. A lock file next to the login makes two processes take turns to renew it. In a rare race both may renew; the server then refuses one, and that login ends. A server that gives no long token cannot renew: the login ends at the first `401` after the short token ended, and the next `start` in a terminal logs in again. When the server refuses the remembered login at the start, `start` logs in through the browser again, in a terminal. When the server refuses the short token at a start (`401`), or the connect to the MCP server runs out of its time limit (30 seconds), and the renewal of the login cannot be done now (the authorization server cannot be reached, or answers with an error that is not a refusal), the target is skipped with `the login could not be renewed: REASON`, in a terminal or not: the login is kept as it is, no browser opens and nothing is asked. Start again later: the next start renews the login. When it keeps failing at every start, as with a server that answers a dead login in a way ksproxy does not know as a refusal, run `ksproxy secrets forget PROJECT/TARGET` and start once in a terminal to log in again. REASON is one of `a server of the login could not be reached`, `a server of the login answered with a redirect, which is not followed`, `the token address answered HTTP N` (such as `503`), `a server of the login gave an answer that cannot be used`, `the lock of the login cannot be taken` (another ksproxy held the lock of the renewal for more than 30 seconds, or took it over, or the lock file cannot be made), an error of the store, or `the renewal failed`.

**When a login ends.** Every later call is refused at once with `REFUSED (mcp TARGET): ` before the text above; any other failure of a call under way keeps its own answer. The target is `down` in `session.json` with that reason, and no other `DOWN` line and no `UP` follow. A `401` after a renewal that could not be done now (the authorization server cannot be reached, or answers with an error that is not a refusal), or after a stop, does not end the login: the call answers `the MCP server answered HTTP 401`, and the next request tries the renewal again.

**Permissions.** SCOPES is the list the server names, or `more scopes` when it names none, more than 20, or a word that is not a scope name; then ask the server's documentation which scopes are needed. Any other `403`, and every `403` of a target with another login (`token`, `basic` or `none`, which take no `scopes`), gives `the MCP server answered HTTP 403`. Without `scopes`, the login asks for the scopes the server names (see the `scopes` row in [The fields](#the-fields)). After you add names to `scopes`, the next `start` in a terminal logs in again. A remembered login with more scopes than `scopes` names is still used: to log in again with fewer permissions, run `ksproxy secrets forget PROJECT/TARGET` first.

**Forgetting while `start` runs.** When you run `ksproxy secrets forget PROJECT/TARGET` while `start` runs, the running `start` keeps the login in memory and writes nothing back; when the server took the login back, the next renewal is refused and the target goes `DOWN` with `the login ended: log in again`. The same holds when the folder of the store is removed while `start` runs: the login is renewed in memory with its own long token, and nothing is written. `start` with several projects logs in one target at a time.

**`ksproxy doctor`** reports `FAIL` with `the login could not be renewed: REASON` and keeps the login, when the server refuses the short token (`401`), or the connect runs out of its time limit (30 seconds), and the renewal cannot be done now.

**When the login fails.** A remembered login whose renewal could not be done is skipped with `the login could not be renewed: REASON` and kept. Any other failure skips the target with `the browser login failed: REASON`, for example `the authorization server does not offer S256` or `no answer from the browser within 5 minutes`. A server that needs a client secret refuses the registration (`the registration was refused (HTTP N)`) or the code (`the token address refused the code (HTTP N)`).

**Plain http.** The warning reads `the browser login: plain http at its ADDRESSES: its tokens travel without TLS, and anyone on the way to the login server can read them; use https when the server has it`. ADDRESSES names the addresses that use plain http, such as `issuer and token address`; the host is not named, as `ksproxy start` shows no connection.

</details>

### Remote Atlassian server

- **`?tools=all`:** add it to the `url` for the full tool list.
- **Pin `cloudId`** with `arguments`, so a tool that takes `cloudId` cannot reach another site. A pin reaches only tools whose schema declares it, so check that each tool you allow does.
- **Find out first** whether your organisation allows API tokens for it:

  ```sh
  curl -s -u someone@example.com:"$JIRA_TOKEN" https://<your-site>.atlassian.net/rest/api/3/myself
  ```

  If this shows your account, API tokens work. If it is refused, try [the OAuth login](#the-oauth-login-in-a-browser) (`"login": "oauth"`): it can work when that server offers dynamic registration to a public client.

### What is not supported

> [!IMPORTANT]
> **There is no sandbox for local servers, and no model review of `mcp` calls.** A local server runs as you ([In short](#in-short)); only your rules decide what a call may do.

<details>
<summary>What is not supported</summary>

- A new login while `start` runs: after a login ended, start `start` again.
- A Client ID Metadata Document, a client you registered by hand, a client secret, and a device login (a code typed on another device): the browser login uses dynamic registration only.
- An authorization server other than the first one the server lists.
- Model review of `mcp` calls.
- A whole-rule regex or dotted paths in rules.
- Following a change of the server's tools while the target is open: the list is taken once, when the target opens, and the next `start` takes the new one.
- Restarting a server that stopped.
- Resources, prompts, completions, sampling, elicitation, roots and subscriptions.
- The older HTTP+SSE transport.
- A sandbox for local servers.
- Images passed on as images.

</details>

<details>
<summary>Two checks to make by hand</summary>

These depend on the agent program, not on ksproxy, so try them once in Claude Code: that its tool list refreshes during a session after `list_changed` (start the session, then `ksproxy start`), and that a name with `__`, such as `jira__jira_get_issue`, works in its permission rules. How the kind and its client are built: [KINDS.md](../KINDS.md#the-mcp-kind-and-its-client-engine).

</details>

## Block rules

`block` is a list of rules of the same forms as `allow`: a tool name, or `{ "tool": NAME, "arguments": { ARG: VALUE } }`. A call that a block rule matches is refused whatever `allow` holds, with `blocked for this target by the rule block[N]: RULE`, and is never sent to the server. N counts from 0; RULE is the tool, then the arguments the rule names as compact JSON.

```json
{ "name": "jira", "command": ["uvx", "mcp-atlassian@0.24.8"],
  "env": { "JIRA_URL": "https://jira.example.com", "JIRA_API_TOKEN": { "from": "secret", "key": "JIRA_TOKEN" } },
  "allow": ["jira_get_issue", "jira_add_comment", "jira_delete_issue"],
  "block": ["jira_delete_issue", { "tool": "jira_add_comment", "arguments": { "issue_key": "regex(HR-.*)" } }] }
```

The agent can read issues and comment on them, but not on `HR` issues, and it cannot delete an issue: `jira_delete_issue` is not in its tool list, and `start` warns that `allow[2]` never allows anything.

A block rule matches when the tool is its tool and every argument it names matches. Arguments it does not name are free. Where `allow` and `block` differ, `block` always matches more, never less:

- **Tool name in any letter case:** `jira_delete_issue` also blocks `JIRA_DELETE_ISSUE`.
- **A missing or `null` argument counts as matching,** because the server may use a value of its own. `{"tool": "x", "arguments": {"force": true}}` blocks a call of `x` without `force` and one with `"force": null`; a value `"*"` blocks every call of the tool. A call passes only when it gives at least one named argument a value that is not `null` and does not match. (In `allow`, `null` is a value like any other.) A number JSON cannot hold, such as `1e999`, reaches the session as `null`, and `ksproxy check` reads it the same way.
- **Other types and patterns.** A text read as a number (`"5"` for `5`), a number for its text, `true` and `false` as `1` and `0` all count as the same value. A `regex(...)` value that takes longer than 100 ms, or a value longer than 1,000 characters, counts as matching.
- **Pinned arguments.** The block list is checked with the pinned values put over the call's own.
- **Order.** Shape of the call, then the block list, then a pinned argument given another value, then `allow`.
- **The agent** reads `- Blocked tools: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)` under the allowed tools, and `list_targets` gives `block` when the list is not empty. Without `block`, or with `[]`, every decision, warning, tool list and note for the agent is as before.

<details>
<summary>Exact matching rules, errors, warnings and refusal texts</summary>

- **Another type counts when a server may read it as the same:** a text read as a number (`"5"`, `" 5 "` or `"5.0"` for `5`), a number for its text (`5` for `"5"`), `true` and `false` as `1` and `0`, and as their text in any letter case with spaces around (`"True"`). Two texts are compared as they are.
- **A `regex(...)` value** sees a text as it is, anything else as compact JSON with sorted keys. In a block rule a dot also matches a line break. A pattern that takes longer than 100 ms, or a value longer than 1,000 characters, counts as matching.
- **Pinned arguments.** The block list is checked on the arguments with the pinned values put over the call's own: with the pin `"project": "SANDBOX"`, a call that gives `"project": "PROD"` is judged with `SANDBOX`. It is checked again on the arguments really sent, without the pins the tool does not declare, which then count as left out.
- **Order.** Shape of the call, then the block list, then a pinned argument given another value, then `allow`. With the pin `"project": "SANDBOX"` and `"block": ["delete_issue"]`, a `delete_issue` call with `"project": "PROD"` gets the block refusal, not `fixed argument differs`.

- **Slow or long.** `blocked for this target: the rule block[N] RULE took longer than 100 ms on the argument ARG, so it counts as matching`, or `blocked for this target: the argument ARG is longer than 1000 characters, so the rule block[N] RULE counts as matching` (RULE clipped to 64 characters).
- **Stopped after the pins:** `blocked for this target by the rule block[N]: RULE; the call was not sent`.
- **Errors.** `block: must be a list of rules: a tool name, or {"tool": NAME, "arguments": {...}}` when it is not a list (`"any"` too), and the errors of an `allow` rule with `block[N]` in place of `allow[N]`. A tool name with a space or another character, or a `regex(...)` as a tool name, is an error, never a rule that blocks nothing.
- **A tool blocked whole** (a block rule that is a tool name, or whose every value is `"*"`) is not in the agent's tool list. `start` and `check` warn `allow[N]: this rule never allows anything: block[M] blocks every call it matches` for each `allow` rule of that tool. They also warn for an `allow` rule that a block rule of its tool with values makes useless: one that names each argument of the block rule whose value is not `"*"`, with the very same value, but a `regex(...)` value with a negative look-around (`(?!` or `(?<!`), where the dot of the block rule, which also matches a line break, can make it match less. When ksproxy is not sure, there is no warning.
- **Other warnings.** `block[N].arguments.ARG: this pattern can be very slow on some inputs` at `start` and `check`; `block[N]: the MCP server does not list the tool T` (in any letter case) and `block[N]: the tool T declares no argument ARG` when the target opens.

</details>

### What a block rule does not see

> [!WARNING]
> `block` is only as strong as `allow` is narrow. With a wide `allow`, the same thing can often be reached in a form the block rule does not see.

- **An argument in another spelling.** A server that takes `issueKey` as well as `issue_key`: a call with only `issueKey` is blocked by `{"issue_key": "HR-1"}`, but a call with `issue_key` `SHOP-2` and `issueKey` `HR-1` is not.
- **A tool that does the same.** Blocking `jira_delete_issue` does not block another tool that deletes, or one that runs a query or a script. Leave such tools out of `allow`.
- **A query.** As for `allow`, a rule does not see what a JQL, CQL or search value reads.
- **What the call does not hold.** The site or account the server uses by its own setting, such as `JIRA_URL` in `env`, is not in the call: no rule can block by it.
- **A tool name** with spaces around it or another character is refused before the block list, as an invalid call. A name in another letter case is blocked, and is sent only when the server listed that very name.
- **A value written another way.** A block rule knows only the spellings above. Write the value as a `regex(...)` when a server may take more than one: `regex((?i:true|yes|on|y|t|1))`, or before Node.js 26 [with both letters](../RULES.md#regex-rules): `regex([Tt][Rr][Uu][Ee]|[Yy][Ee][Ss]|[Oo][Nn]|[Yy]|[Tt]|1)`.

<details>
<summary>The spellings a block rule does not know</summary>

- other words for true and false: `"yes"`, `"on"`, `"y"`, `"t"`, `"enable"` or `2` against `true`; `"n"`, `"f"`, `"no"` or `"off"` against `false`;
- an empty text `""` against `false`;
- a value inside a list: `[5]` against `5`, `[true]` against `true`;
- digits with `_`, such as `"1_0"` against `10`, and full-width digits, such as `"１０"`;
- against a rule written as a text, every other spelling of that text: against `"5"`, the texts `"05"`, `" 5"` and `"5.0"` (only the number `5` counts); against `"true"`, the text `"TRUE"` and the number `1` (only `true` counts);
- against `"main"`: `"MAIN"`, `" main"`, `["main"]`, `{"name": "main"}` and `"refs/heads/main"`.

`regex(.*[Mm][Aa][Ii][Nn].*)` blocks each of the last ones: it finds the word anywhere in the value, also inside a list or an object, in any letter case.

</details>

## Examples

An allowed tool appears as `TARGET__TOOL`. In `ksproxy check` the word is `mcp`, then the tool, then its arguments as one JSON object.

**Read-only:** read Jira issues through a local server.

```json
{
  "name": "jira",
  "description": "Jira of jira.example.com, read only",
  "command": ["uvx", "--exclude-newer", "2026-11-01", "mcp-atlassian@0.24.8"],
  "env": {
    "JIRA_URL": "https://jira.example.com",
    "JIRA_USERNAME": "agent@example.com",
    "JIRA_API_TOKEN": { "from": "secret", "key": "JIRA_READ_TOKEN" }
  },
  "allow": ["jira_get_issue", "jira_search"]
}
```

- **Can do:** read one issue, and search with JQL.
- **Allowed:** `ksproxy check mcp jira jira_get_issue '{"issue_key": "SHOP-42"}'`
- **Refused:** `ksproxy check mcp jira jira_add_comment '{"issue_key": "SHOP-42", "body": "Done"}'`: the tool is not on the list.
- **Safety:** the server is third-party code that runs as you. Pin its exact version (`@0.24.8`); `--exclude-newer` fixes its dependencies to a date. A rule cannot limit what a JQL query reads, so give the server an account that sees only the projects the agent needs.

**Read and write:** the same reads, and comments may be added to issues of one project.

```json
{
  "name": "jira-rw",
  "description": "Jira of jira.example.com, may comment on SHOP issues",
  "command": ["uvx", "--exclude-newer", "2026-11-01", "mcp-atlassian@0.24.8"],
  "env": {
    "JIRA_URL": "https://jira.example.com",
    "JIRA_USERNAME": "agent@example.com",
    "JIRA_API_TOKEN": { "from": "secret", "key": "JIRA_TOKEN" }
  },
  "allow": [
    "jira_get_issue",
    "jira_search",
    { "tool": "jira_add_comment", "arguments": { "issue_key": "regex(SHOP-[0-9]+)" } }
  ]
}
```

- **Can do:** the reads above, and add a comment to an issue of the project `SHOP`.
- **Allowed:** `ksproxy check mcp jira-rw jira_add_comment '{"issue_key": "SHOP-42", "body": "Fixed in build 512"}'`
- **Refused:** `ksproxy check mcp jira-rw jira_add_comment '{"issue_key": "HR-7", "body": "Done"}'`: the pattern allows `SHOP-` issues only.
- **Safety:** an argument that a rule does not name is free, so the text of the comment can be anything. Give the account the right to comment only where the agent may.

**Another example:** a remote server with a token, read-only (GitHub's issues endpoint).

```json
{
  "name": "ghremote",
  "description": "GitHub issues, read only",
  "url": "https://api.githubcopilot.com/mcp/x/issues/readonly",
  "login": "token",
  "credentials": { "token": { "from": "secret", "key": "GH_TOKEN" } },
  "allow": ["list_issues"]
}
```

- **Can do:** list issues. The token never reaches the agent.
- **Allowed:** `ksproxy check mcp ghremote list_issues '{"owner": "example", "repo": "shop"}'`
- **Refused:** `ksproxy check mcp ghremote create_issue '{"owner": "example", "repo": "shop", "title": "x"}'`: the tool is not on the list.
- **Safety:** the path `/readonly` and a read-only token are a help, not the lock: the lock is the `allow` list.

**Another example:** a local server with fixed values, so the agent can only list issues of one repository.

```json
{
  "name": "gh",
  "description": "GitHub issues of example/shop, read only",
  "command": ["github-mcp-server", "stdio", "--read-only", "--toolsets", "issues"],
  "env": { "GITHUB_PERSONAL_ACCESS_TOKEN": { "from": "secret", "key": "GH_TOKEN" } },
  "allow": [{ "tool": "list_issues", "arguments": { "owner": "example", "repo": "shop" } }]
}
```

- **Can do:** list the issues of `example/shop` only.
- **Allowed:** `ksproxy check mcp gh list_issues '{"owner": "example", "repo": "shop"}'`
- **Refused:** `ksproxy check mcp gh list_issues '{"owner": "example", "repo": "other"}'`: the rule fixes `repo`.
- **Safety:** `github-mcp-server` is your own program here, so ksproxy does not check its version. Pin or build it yourself.

**Another example:** the Atlassian remote server, one site only, and a block rule that keeps `HR` issues out.

```json
{
  "name": "atlassian",
  "description": "Atlassian site 0123-example",
  "url": "https://atlassian-mcp.example.com/v1/mcp?tools=all",
  "login": "basic",
  "credentials": {
    "user": { "from": "env", "key": "ATLASSIAN_USER" },
    "token": { "from": "secret", "key": "ATLASSIAN_TOKEN" }
  },
  "arguments": { "cloudId": "0123-example" },
  "allow": ["getJiraIssue", "searchJiraIssuesUsingJql", "addCommentToJiraIssue"],
  "block": [{ "tool": "addCommentToJiraIssue", "arguments": { "issueIdOrKey": "regex(HR-.*)" } }]
}
```

- **Can do:** read and search issues, and comment on any but `HR` issues, on the one site named by the pin.
- **Allowed:** `ksproxy check mcp atlassian addCommentToJiraIssue '{"issueIdOrKey": "SHOP-1", "commentBody": "ok"}'`
- **Refused:** `ksproxy check mcp atlassian addCommentToJiraIssue '{"issueIdOrKey": "HR-1", "commentBody": "ok"}'`: the block rule matches, whatever `allow` holds.
- **Safety:** a pin reaches only tools whose schema declares `cloudId`; check each tool you allow. A search query still reads whatever the account may read.

**Another example:** a remote server with a login in your browser.

```json
{
  "name": "cloudflare",
  "description": "Cloudflare, read only",
  "url": "https://mcp.example.com/mcp",
  "login": "oauth",
  "scopes": ["user:read", "dns.read"],
  "allow": ["search"]
}
```

- **Can do:** call `search`. Run `ksproxy start` in a terminal once to log in ([The OAuth login in a browser](#the-oauth-login-in-a-browser)).
- **Allowed:** `ksproxy check mcp cloudflare search '{"query": "zones"}'`
- **Refused:** `ksproxy check mcp cloudflare execute '{"code": "x"}'`: the tool is not on the list.
- **Safety:** `scopes` is what ksproxy asks for. A `403` never opens the browser; add the scopes the server names and start again.
