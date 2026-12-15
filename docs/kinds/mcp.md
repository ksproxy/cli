# The mcp kind

An `mcp` target is an MCP server, local or remote. The agent sees each allowed tool of the server as `TARGET__TOOL` in its own tool list (`mcp_call` reaches the same tools), and the word for `ksproxy check` is `mcp`. The fields that every kind shares are in [RULES.md](../RULES.md#the-fields), and the [README](../../README.md#targets-and-rules) has the short version of every kind.

The first section, [In short](#in-short), is the short version. The rest of this page lists every field, rule and limit of the `mcp` kind.

The `mcp` kind proxies an MCP server, local or remote, so that the agent uses the tools of that server without holding its credential. `ksproxy start` starts the server (or connects to it) with the credential it holds, and the allowed tools of the server appear in the agent's own tool list. Every call is checked against your rules (everything not allowed is refused), run, cleaned of secrets and written to the log, as for every other kind.

There is no new command and no new flag: choose `mcp` targets in the picker or with `--all`, like any target.

Before you add a local server, read "What the MCP server changes" in [SECURITY.md](../../SECURITY.md#what-the-mcp-server-changes): it is third-party code that runs as you.

**Contents**

- [In short](#in-short)
- [Adding a server](#adding-a-server)
  - [The server's environment](#the-servers-environment)
  - [`command` and `url` are not secret fields](#command-and-url-are-not-secret-fields)
- [Pinning](#pinning)
- [Rules](#rules)
  - [Pinned arguments](#pinned-arguments)
  - [A rule cannot limit what a query reads](#a-rule-cannot-limit-what-a-query-reads)
- [Block rules](#block-rules)
  - [What a block rule does not see](#what-a-block-rule-does-not-see)
- [What the agent sees](#what-the-agent-sees)
- [What you see at `ksproxy start`](#what-you-see-at-ksproxy-start)
  - [`ksproxy check` and `ksproxy doctor`](#ksproxy-check-and-ksproxy-doctor)
- [After a reconnect](#after-a-reconnect)
- [The OAuth login in a browser](#the-oauth-login-in-a-browser)
  - [Your own OAuth app](#your-own-oauth-app)
- [Remote Atlassian server](#remote-atlassian-server)
- [What is not supported](#what-is-not-supported)
- [Two checks to make by hand](#two-checks-to-make-by-hand)
- [Examples](#examples)

## In short

The agent uses the tools of an MCP server without holding its credential:

```json
{ "mcp": [{ "name": "jira", "command": ["uvx", "mcp-atlassian@0.24.8"],
            "env": { "JIRA_URL": "https://jira.example.com", "JIRA_API_TOKEN": { "fromEnv": "JIRA_TOKEN" } },
            "allow": ["jira_get_issue", { "tool": "jira_add_comment", "arguments": { "issue_key": "regex(SHOP-[0-9]+)" } }] }] }
```

- **Local (`command`) or remote (`url`,** with `login` `none`, `token`, `basic` or `oauth`, a login in your browser). Secrets go in `env` with `fromEnv`, or in `login`.
- **Pin the version:** package runners need an exact version. The pin does not fix the package's dependencies.
- **Tools appear as `TARGET__TOOL`.** Reconnect the agent's ksproxy server once after you add your first `mcp` target.
- **A local server is third-party code that runs as you,** and a rule cannot limit what a query (JQL, a search) reads.

Details: the rest of this page and [SECURITY.md](../../SECURITY.md#what-the-mcp-server-changes).

## Adding a server

```json
{
  "mcp": [
    {
      "name": "jira",
      "description": "Jira of jira.example.com",
      "command": ["uvx", "mcp-atlassian@0.24.8"],
      "env": {
        "JIRA_URL": "https://jira.example.com",
        "JIRA_USERNAME": "someone@example.com",
        "JIRA_API_TOKEN": { "fromEnv": "JIRA_TOKEN" }
      },
      "allow": [
        "jira_get_issue",
        "jira_search",
        { "tool": "jira_add_comment", "arguments": { "issue_key": "regex(SHOP-[0-9]+)" } }
      ]
    },
    {
      "name": "gh",
      "command": ["github-mcp-server", "stdio", "--read-only", "--toolsets", "issues"],
      "env": { "GITHUB_PERSONAL_ACCESS_TOKEN": { "fromEnv": "GH_TOKEN" } },
      "allow": [{ "tool": "list_issues", "arguments": { "owner": "example", "repo": "shop" } }]
    },
    {
      "name": "ghremote",
      "url": "https://api.githubcopilot.com/mcp/x/issues/readonly",
      "login": "token",
      "tokenEnv": "GH_TOKEN",
      "allow": ["list_issues"]
    }
  ]
}
```

Each target has exactly one of `command` and `url`.

| Field | Rule |
|---|---|
| `command` | Runs a local server over stdio: a list of words, started without a shell, in an empty private folder. `uvx`, `npx`, `pipx`, `bunx`, `docker run -i --rm` and a program on your `PATH` all work. The program in `command[0]` is checked the way the `command` kind checks its program, and a package runner must be pinned (see [Pinning](#pinning)). |
| `url` | Connects to a remote server over HTTP. It may be `https` or `http`, for any host: TLS is your choice. With plain `http` to a host other than `localhost`, `127.0.0.1` or `[::1]`, `ksproxy start` and `ksproxy check` warn that the credential and every answer can be read by anyone on the way. Any other scheme is refused. It may not hold a user name or password. A query such as `?tools=all` is allowed. No redirect is followed. |
| `login` | With `url`: `none` (the default), `token` (`tokenEnv` names the variable that holds the token, sent as a bearer token), `basic` (`userEnv` and `tokenEnv`) or `oauth` (a login in your browser, see [The OAuth login in a browser](#the-oauth-login-in-a-browser); it takes no `tokenEnv` or `userEnv`). |
| `scopes` (optional) | Only with `login` `oauth`: a list of 1 to 64 scope names, each 1 to 128 characters without spaces, double quotes or backslashes, for example `["user:read", "dns.read"]`. Left out, the login asks for the scopes the server names in its answer when it refuses the first request, else the scopes its metadata lists, else none; it also adds `offline_access` when the authorization server lists it. |
| `callbackPort` (optional) | Only with `login` `oauth`: an integer from 1024 to 65535, the port on `127.0.0.1` where the browser's answer is waited for. Left out, a free port is used. |
| `clientId` (optional) | Only with `login` `oauth`: the client id of an OAuth app that you registered yourself, 1 to 1,024 printable ASCII characters; see [Your own OAuth app](#your-own-oauth-app). It is no secret. Left out, ksproxy registers itself. |
| `issuer` | Required with `clientId`, and only with it: the address of the authorization server where your app is registered. ksproxy uses the app with that server only. |
| `clientSecretEnv` (optional) | Only with `clientId`: the name of the variable that holds the client secret of your app. It is a secret like a token: asked for at `start`, held, hidden, and sent without the spaces at its ends. |
| `env` | With `command`: the server's environment variables. A value is a plain string, or `{ "fromEnv": "NAME" }` for a value that `ksproxy start` holds in its own environment; that value is treated as a secret and hidden everywhere, also without the spaces and line ends at its ends, as a server that trims it shows it. A name that starts with `LD_` or `DYLD_` is refused, as for the `command` kind. `start` warns when a plain value has a name that looks like a secret (it holds `TOKEN`, `PASSWORD`, `KEY` or `SECRET`): use `fromEnv` for it. |
| `arguments` (optional) | Pins arguments; see [Pinned arguments](#pinned-arguments). |
| `block` (optional) | Rules of the same forms as `allow`. A call that one of them matches is refused, whatever `allow` holds. See [Block rules](#block-rules). |
| `timeoutSeconds` (optional) | 1 to 600, default 60. The time limit of one call. A tool argument named `timeout_seconds` goes to the server unchanged. |
| `review` | Not available for `mcp` targets: it is an inventory error. |

### The server's environment

- The server gets a small environment: `PATH`, `HOME`, `LANG`, `LC_ALL`, `TMPDIR`, the cache folders `XDG_CACHE_HOME`, `UV_CACHE_DIR` and `npm_config_cache` when set, and your `env`.
- No other variable of `ksproxy start` reaches it.
- Proxy and certificate variables reach the server only through `env`.
- The extra CA files of `extraCaFiles` and `--extra-ca-file` are trusted by `ksproxy start` itself, not by a local server, which is a program of its own: give the server the CA through its own setting in `env`, for example the variable that its runtime reads for extra CAs.

### `command` and `url` are not secret fields

- Both are written to `session.json`, and the `OPENING` line (the terminal and the log) shows the command and the URL without its query.
- Put a key in `env` with `fromEnv` for a local server, or use `login` for a remote one.
- `start` and `check` warn when a query name of `url` looks like a secret, and when a word of `command` does: an option such as `--token`, a setting such as `-e GH_TOKEN=...` (write `-e GH_TOKEN` and set it in `env` instead), a header such as `Authorization: Bearer ...`, or a URL with a password.
- A remote server that only takes its key in the URL cannot be given one safely.

## Pinning

A server run by a package runner downloads and runs code at every start, so the version must be exact. The check is made per runner, and an option it does not know is refused (so is a short option group such as `-it`):

| Runner | What is required | What is refused |
|---|---|---|
| `npx`, `bunx` | An exact version on every package, including every `-p` or `--package` value: `name@1.2.3`, `@scope/name@1.2.3`. | A package without an exact version (a range or a tag such as `@latest`); `npx -c` and `--call`. |
| `uvx` | The command word as `name@1.2.3`, or `--from` with an exact version (`name==1.2.3` or `name@1.2.3`); every `--with` exact too. | `@latest`, wildcards such as `==1.2.*`, git, URL and path specs, `--with-requirements`, `--with-editable`. |
| `pipx` | `pipx run`, with an exact version in `--spec` or in the package word (`name==1.2.3`). | Any other `pipx` command; `--pip-args`. |
| `docker run`, `podman run`, `nerdctl run`, `finch run` | An image with a tag other than `latest`, or a digest (`@sha256:...`), and the options `-i` and `--rm`. A tag can be moved by whoever publishes the image; only a digest fixes it. | Any other subcommand; an image with no tag or `latest`; `-t`, `--tty`, `-d`, `--detach`. |

- **How the runner is found.** By the base name of `command[0]`, in any letter case.
- **`go run`** of a module needs an exact version (`path@v1.2.3`).
- **Refused runners.** `npm`, `pnpm`, `pnpx`, `yarn`, `bun`, `uv`, `deno`, `dnx`, `pixi`, `mise` and `corepack` are refused whatever their words, and so are `python -m pipx` and `python -m uv`, because each can download and run a package in a way the check cannot read. Use `npx`, `bunx`, `uvx` or `pipx run` with a pin, or `node` or `python` for a script of your own.
- **Your own program.** Any other program (`github-mcp-server stdio`) is your own program and is not checked.
- An error says how to pin the package.

The pin fixes the package, **not its dependencies**. They are chosen when the package starts. For `uvx`, `--exclude-newer DATE` fixes them to a date: `["uvx", "--exclude-newer", "2026-11-01", "mcp-atlassian@0.24.8"]`.

## Rules

A rule is the name the server gives the tool (for example `jira_get_issue`, not `jira__jira_get_issue`). It is one of these:

- **a string:** allows that tool with any arguments;
- **an object** `{ "tool": NAME, "arguments": { ARG: VALUE, ... } }`: allows the tool only when every named top-level argument is present and matches. A `VALUE` is one of:
  - a JSON string, number or boolean that must be equal;
  - `"*"`: present, any value (`"\\*"` is a literal star);
  - `"regex(...)"`: must match the whole text of the value (a string as it is, anything else as compact JSON with sorted keys), at most 1,000 characters, stopped after 100 ms.

More about rules:

- Arguments a rule does not name are free.
- There is no regex over a whole rule and no dotted path.
- `"any"` is an error for `local`, `command`, `postgres`, `mysql`, `mongodb`, `kafka` and `mcp` targets (and ssh targets with `jumps` or `init`); on ssh the command is sent as written. For an `mcp` target, list the tools.
- When the server's schema lists its arguments, an argument the schema does not declare is refused, and a rule that names an argument the schema lacks gives a warning at start.
- The arguments of a call may be at most 192 KiB of JSON and 64 levels deep, the arguments object counted as the first level. A structured answer of the server that is nested deeper than 1000 levels is not shown.

### Pinned arguments

With `"arguments": { "cloudId": "0123-example" }` on the target, ksproxy adds those values to every call of a tool whose schema declares them, and refuses a call whose own value differs.

- They are removed from the schema that the agent sees.
- Use it where one account reaches several sites or projects.
- A pin is sent only to a tool whose schema declares it. So a rule that names a pinned argument allows a tool that does not declare it no call at all: the call is refused, and `start` warns about such a rule.

### A rule cannot limit what a query reads

A regex on a query-language value (JQL, CQL, a search string) cannot say what the query reads: `project = SHOP OR project = HR` can pass a pattern meant for `SHOP`. Rules choose tools and fixed values. The rights of the account behind the credential limit the data, so give the server an account that has only the rights the agent needs, and read what a server does before you add it.

## Block rules

`block` is a list of rules of the same forms as `allow`: a tool name, or `{ "tool": NAME, "arguments": { ARG: VALUE, ... } }`. A call that a block rule matches is refused, whatever `allow` holds, with `blocked for this target by the rule block[N]: RULE`, and is never sent to the server. N counts from 0. RULE is written as in the allowed list: the tool, then the arguments the rule names as compact JSON. The field in general is in [RULES.md](../RULES.md#block-rules).

```json
{ "name": "jira", "command": ["uvx", "mcp-atlassian@0.24.8"],
  "env": { "JIRA_URL": "https://jira.example.com", "JIRA_API_TOKEN": { "fromEnv": "JIRA_TOKEN" } },
  "allow": ["jira_get_issue", "jira_add_comment", "jira_delete_issue"],
  "block": ["jira_delete_issue", { "tool": "jira_add_comment", "arguments": { "issue_key": "regex(HR-.*)" } }] }
```

Here the agent can read issues and comment on them, but not on `HR` issues, and it cannot delete an issue: `jira_delete_issue` is not in its tool list, and `start` warns that `allow[2]` never allows anything.

**How a block rule matches.** A block rule matches a call when the tool is its tool and every argument it names matches. Arguments it does not name are free, as in `allow`. Where `allow` and `block` differ, `block` always matches more, never less:

- **The tool name in any letter case:** `jira_delete_issue` also blocks `JIRA_DELETE_ISSUE`.
- **An argument the call leaves out, or sends as `null`, counts as matching.** The server may then use a value of its own, which ksproxy cannot see. So `{"tool": "x", "arguments": {"force": true}}` blocks a call of `x` without `force` and a call with `"force": null`, and a value `"*"` blocks every call of the tool, like the bare tool name. A call passes such a rule only when it gives at least one argument the rule names a value that is not `null` and does not match. (In `allow`, `null` is a value like any other.) A number that JSON cannot hold, such as `1e999`, reaches the session as `null`, and `ksproxy check` reads it the same way.
- **A value of another type counts when a server may read it as the same:** a text read as a number (`"5"`, `" 5 "` or `"5.0"` for `5`), a number for its text (`5` for `"5"`), `true` and `false` as `1` and `0`, and as their text in any letter case with spaces around (`"True"`). Two texts are compared as they are.
- **A `regex(...)` value** sees what it sees in `allow`: a text as it is, anything else as compact JSON with its keys sorted, so the order of keys does not matter. In a block rule a dot also matches a line break. A pattern that takes longer than 100 ms on the value, or a value longer than 1,000 characters, counts as matching, and the refusal says why: `blocked for this target: the rule block[N] RULE took longer than 100 ms on the argument ARG, so it counts as matching`, or `blocked for this target: the argument ARG is longer than 1000 characters, so the rule block[N] RULE counts as matching` (RULE clipped to 64 characters).
- **Pinned arguments.** The block list is checked on the arguments with the pinned values put over the call's own, as they would be sent: with the pin `"project": "SANDBOX"`, a call that gives `"project": "PROD"` is judged with `SANDBOX`. The call is checked again on the arguments that are really sent, without the pins the tool does not declare, which then count as left out. A call stopped there answers `blocked for this target by the rule block[N]: RULE; the call was not sent`.

**When it is checked.** The call is first checked for its shape, with the texts of today. Then the block list. Then a pinned argument given another value, then `allow`, as without the list. So with the pin `"project": "SANDBOX"` and `"block": ["delete_issue"]`, a call of `delete_issue` with `"project": "PROD"` gets the block refusal, not `fixed argument differs`. Without `block`, or with `[]`, every decision, warning, tool list and note for the agent is as before.

**What you and the agent see.**

- **Errors.** `block: must be a list of rules: a tool name, or {"tool": NAME, "arguments": {...}}` when it is not a list (`"any"` too), and the errors of an `allow` rule with `block[N]` in place of `allow[N]`. A tool name with a space or another character, or a `regex(...)` as a tool name, is an error, never a rule that blocks nothing.
- **A tool blocked whole is not in the agent's tool list.** That is a block rule that is a tool name, or whose every value is `"*"`. `start` and `check` warn `allow[N]: this rule never allows anything: block[M] blocks every call it matches` for each `allow` rule of that tool. They also warn for an `allow` rule that a block rule of its tool with values makes useless: one that names each argument of the block rule whose value is not `"*"`, with the very same value, but a `regex(...)` value with a negative look-around (`(?!` or `(?<!`), where the dot of the block rule, which also matches a line break, can make it match less. When ksproxy is not sure, there is no warning.
- **Other warnings.** `block[N].arguments.ARG: this pattern can be very slow on some inputs` at `start` and `check`; `block[N]: the MCP server does not list the tool T` (in any letter case) and `block[N]: the tool T declares no argument ARG` when the target opens.
- **The agent** reads `- Blocked tools: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)` under the allowed tools, and `list_targets` gives `block` when the list is not empty.

### What a block rule does not see

`block` is only as strong as `allow` is narrow. With a wide `allow`, the same thing can often be reached in a form the block rule does not see:

- **An argument the server reads in another spelling.** A server that takes `issueKey` as well as `issue_key`: a call with only `issueKey` is blocked by a rule `{"issue_key": "HR-1"}` (`issue_key` is left out), but a call with `issue_key` `SHOP-2` and `issueKey` `HR-1` is not.
- **A tool that does the same as the blocked one.** Blocking `jira_delete_issue` does not block another tool that deletes, or a tool that runs a query or a script. Leave such tools out of `allow` instead.
- **A value written another way.** A block rule knows only the spellings listed under "How a block rule matches". A server may read other spellings as the same value, and the rule does not see them:
  - other words for true and false: `"yes"`, `"on"`, `"y"`, `"t"`, `"enable"` or `2` against `true`; `"n"`, `"f"`, `"no"` or `"off"` against `false`;
  - an empty text `""` against `false`;
  - a value inside a list: `[5]` against `5`, `[true]` against `true`;
  - digits with `_`, such as `"1_0"` against `10`, and full-width digits, such as `"１０"`;
  - against a rule written as a text, every other spelling of that text: against `"5"`, the texts `"05"`, `" 5"` and `"5.0"` (only the number `5` counts); against `"true"`, the text `"TRUE"` and the number `1` (only `true` counts);
  - against `"main"`: `"MAIN"`, `" main"`, `["main"]`, `{"name": "main"}` and `"refs/heads/main"`.

  `regex((?i:.*main.*))` blocks each of the last ones: it finds the word anywhere in the value, also inside a list or an object, in any letter case. Write a block value as a `regex(...)` in the same way when a server may take more than one spelling, such as `regex((?i:true|yes|on|y|t|1))`.
- **What a query reads.** As for `allow`, a rule does not see what a JQL, CQL or search value reads.
- **What the call does not hold.** The site or the account that the server uses by its own setting, such as `JIRA_URL` in `env`, is not in the call, so no rule can block by it.

A tool name with spaces around it or another character is refused before the block list, as an invalid call. A tool name in another letter case is blocked, and is sent only when the server listed that very name.

## What the agent sees

- **`TARGET__TOOL`.** Each allowed tool of a target is in the agent's tool list as `TARGET__TOOL` (for example `jira__jira_get_issue`), with the server's input schema. The description starts with `[from the MCP server "jira"]`, so the agent knows the text comes from the server. The whole name is at most 50 characters.
- **With `ksproxy mcp --all-projects`** the name is `PROJECT__TARGET__TOOL` (for example `shop__jira__jira_get_issue`), and the description starts with `[from the MCP server "shop/jira", tool "jira_get_issue"]`. A name that is too long is shortened. The names, the shortened form and the other changes are in [PROJECTS.md](../PROJECTS.md#one-mcp-entry-for-every-project).
- **A tool is not listed** when:
  - its name has characters outside `A-Za-z0-9_-`;
  - its schema is not an object schema, or has a top-level `oneOf`, `anyOf` or `allOf`;
  - the server lists the name twice;
  - a key or a value of its schema (other than a description or a title) holds a hidden character (a control, format or variation selector character; a newline or a tab is fine);
  - the limits are passed: 200 tools per target, 64 KiB and 64 levels per schema, 1 MiB for all of a session.

  `start` warns for each.
- **Cleaned descriptions.** Descriptions are clipped to 1,000 characters and cleaned of control and hidden characters. `outputSchema` and `annotations` are never passed on.
- **Secrets in a schema.** A secret of the target is hidden in every key, text and number of an input schema. A number holds a secret when its text holds one, or when it equals a secret written as a decimal number and is written with 8 characters or more (JSON keeps only about 17 digits of a number, so a longer one arrives rounded; a shorter number, such as 42 for the secret `00000042`, is not hidden by its value, which would tell the secret). In `default`, `enum`, `const` and `examples` such a number becomes a text with `[hidden]` in it, for example `"default": "[hidden]"`. Anywhere else, such as `maximum` or `maxLength`, the schema needs a number there, so that keyword is left out of the schema the agent sees; the tool stays usable, and the server still checks its own input.
- **When the tools exist.** The tools exist while a session of the project runs, listed after ksproxy's own tools. A call of one goes through the same rules, audit and answer as `mcp_call`, and is logged as `mcp_call`. The agent's arguments are sent as given (an argument named `timeout_seconds` belongs to the server); the time limit is the target's `timeoutSeconds`.
- **When the list changes.** Over the local `ksproxy mcp`, the agent is told within about 2 seconds when the tools appear or go (`list_changed`), when the inventory held an `mcp` target (or could not be read) as the agent connected. After you add your first `mcp` target, reconnect the agent's ksproxy server once (in Claude Code, `/mcp`). With `ksproxy mcp --all-projects`, the agent is always told, also after you add your first `mcp` target. Over the network listener nothing is pushed, so a client sees the tools after it reconnects or asks for the list again.
- **`mcp_call`.** A fixed tool, `mcp_call` with `target`, `tool` and `arguments`, answers when it is called but is not in the tool list. It serves clients that cannot refresh their list.
- **`list_targets`** shows the target, its state, its `block` list when it is not empty and, in `tools`, the names of the exported tools. `AGENT.md` says which tools are exported, lists the blocked tools when there are any, and repeats the warning about queries.
- **Answers are text.** An image, audio or binary part becomes one line such as `[image, image/png, 41213 bytes, not shown]`. An answer that the server marks as an error is an error answer. The usual output limit applies.
- **Requests from the server.** A server that asks the client for something (sampling, elicitation, roots) is told it is not supported, and the call goes on. If the server then says it needs input, the call ends as an error.
- **One call at a time.** Calls to one local server run one at a time.

## What you see at `ksproxy start`

Starting a local server can take a while, because the first `uvx` run downloads the package. The wait is up to 120 seconds for a local server and 30 seconds for a remote one. Ctrl-C ends the wait. A server whose list of tools takes more than 16 MiB over all its pages is skipped.

```text
10:00:01  mcp   jira        OPENING           uvx mcp-atlassian@0.24.8, 3 variables
10:00:09  mcp   jira                          41 tools listed, 3 exported
10:00:09  mcp   jira        UP
```

- **Warnings.** `start` warns when a rule names a tool the server does not list (also a block rule), when a tool is not exported, and for the secret-looking plain values of `env`. It also warns when a secret is shorter than 8 characters, or, for a local server, when a part of it is that short once the spaces and line ends at its ends are taken off: hiding it in output can give it away.
- **The server's stderr.** When a server fails to start or stops, its last lines on stderr (cleaned, with secrets hidden, also a secret that spans lines) are shown **in the `start` terminal only**. The audit log gets a fixed text, and the agent never sees the server's stderr, because it can hold a token. A few cut or escaped pieces of a secret can still show there; see [SECURITY.md](../../SECURITY.md#what-the-mcp-server-changes).
- **A remote server that cannot be reached.** `start` and `doctor` say why, from a fixed list chosen by the error's code only (never its message, which could hold a secret), and a call that fails the same way says it in its answer. The reasons are: the server's certificate is not trusted (set `extraCaFiles`, or `NODE_EXTRA_CA_CERTS` for `start`, to its CA; see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)), the certificate has expired or is not valid yet, the certificate is for another host name, the connection was refused, the host name was not found, the connection timed out, and the connection was closed by the other side. Any other error gives no reason.
- **A server that stops** makes its target `down`. It is not restarted.
- **A token refused while `start` runs.** When the server of a remote target with `login` `token` or `basic` answers `401` to a call or a ping after the target opened, ksproxy gets no new token and sends nothing more to that server for the target, not even the end of its session at the stop. The call that met the refusal answers `the target TARGET is not available: its login must be renewed by the owner`, and every later call is refused at once with `REFUSED (mcp TARGET): the target TARGET is not available: its login must be renewed by the owner`, without a request. The `start` terminal and the audit log get one `DOWN` line with `the server refused the token` at once, and the target is `down` in `session.json` with that reason; the health check passes over it, so no other `DOWN` line and no `UP` follow. ksproxy gets no new token by itself: it does not run the command again, ask in the terminal or read the store. To connect again, give the new value where it comes from (the source of its command, or `ksproxy secrets set NAME` for a value kept in the store), then run `ksproxy reconnect TARGET` (see [RECONNECT.md](../RECONNECT.md)). A value that a variable gives needs a stop of `start` and a new start with the new value. A `401` when the target opens still skips it, as before, and a target with `login` `none` keeps the answer `the MCP server answered HTTP 401`.

### `ksproxy check` and `ksproxy doctor`

- `ksproxy check mcp NAME TOOL` and `ksproxy check mcp NAME TOOL '{"issue_key":"SHOP-1"}'` answer from the rules alone (there is no session). `mcp` here is the kind word, not a flag.
- `ksproxy doctor` starts the server and lists its tools. For a local server it reports `N tools listed, M exported; the credential is checked only by a call`: doctor never calls a tool, so it cannot show that the token works. For a remote server the authenticated list of tools proves the token.

## After a reconnect

`ksproxy reconnect NAME` (see [RECONNECT.md](../RECONNECT.md)) closes one `mcp` target and opens it again while `start` keeps running. At that open the server lists its tools again, so the tools of the target can change. The rules are those of the inventory that `start` loaded: a new tool is exported only when a rule names it.

- **The new list.** `mcp-tools.json` is written again with the new list of that target. The pid and the start time in the file stay the same. For example, with the rules `["search", "fetch"]` and a server that lists `fetch` now too, the agent sees `cloudflare__fetch` beside `cloudflare__search`, and `list_targets` names both.
- **The agent is told.** Over the local `ksproxy mcp`, the agent is told within about 2 seconds that the list changed (`list_changed`). Over the network listener nothing is pushed: a client sees the new list when it asks for the list again.
- **The 1 MiB of a session.** All the `mcp` targets of a session share it. At a reconnect, only the list of the target that was connected again is cut when the room runs out: it gets what the lists of the other targets leave, and `start` says `N more tools are not exported: the tools of a session take at most 1 MiB` for that target only. A reconnect never changes the list of another target, in the file or in `list_targets`: it is not cut, and it does not grow either, also when room is free now. A reconnect of that other target gives it the room that is free then.
- **A reconnect that fails.** The target leaves the file, and the lists of the other targets stay as they were. When no `mcp` target is open any more, the file is removed.

**A new login at a reconnect.** A target with `"login": "oauth"` uses its remembered login at a reconnect, and renews it when it can. When the login has ended or there is none, the running `start` logs in again. It listens for the browser on `127.0.0.1`, as at its begin, and gives `ksproxy reconnect` the login address only. The command prints `open this address in a browser to log in:`, the address and `waiting for the login in the browser`, and opens your browser at it, on macOS, or on Linux with a display. `start` itself opens no browser then, and it needs no terminal: the terminal of `start` shows the address too, and asks `or paste here the address the browser ended on (hidden): ` only when it can ask. When you are logged in, `start` opens the target, then writes the new login to the store, and then the command prints `mcp TARGET UP`. With no answer within 5 minutes, the result is `mcp TARGET SKIPPED the browser login failed: no answer from the browser within 5 minutes`. No token and no code goes to the command. The address holds no token, no code and no verifier: besides the address of the authorization server, it holds the client id, the answer address on `127.0.0.1`, the scopes, the address of the MCP server, the `state` and the PKCE challenge of the login, as the address that `start` prints at its begin. Logins at a reconnect run one at a time: a login holds the terminal of `start` until it ends, so a second login waits for it. See [RECONNECT.md](../RECONNECT.md#a-new-browser-login).

## The OAuth login in a browser

Some remote MCP servers take no token that you make yourself: you log in to them in your browser, once. For such a server, set `"login": "oauth"`:

```json
{ "name": "cloudflare", "url": "https://mcp.example.com/mcp", "login": "oauth",
  "scopes": ["user:read", "dns.read"],
  "allow": ["search"] }
```

`scopes` and `callbackPort` are optional (see [Adding a server](#adding-a-server)). The target has no `tokenEnv` and no `userEnv`: the login is the secret, and ksproxy keeps it. Only an app of your own may have one more secret, `clientSecretEnv` (see [Your own OAuth app](#your-own-oauth-app)).

**The first start.** Run `ksproxy start` in a terminal. ksproxy asks the server without a login, reads where its authorization server is, registers itself there as a client (dynamic registration, a public client with no secret; the client is kept for that authorization server and that answer address, so with a fixed `callbackPort` it is used again) unless the target names an app of your own, then prints the address of the login, one whole line, and opens it in your browser on macOS or on a Linux desktop:

```text
10:00:01  mcp   cloudflare  OPENING           https://mcp.example.com/mcp, browser login
10:00:02  mcp   cloudflare                    open this address in a browser to log in:
https://auth.example.com/authorize?response_type=code&client_id=...
10:00:02  mcp   cloudflare                    waiting for the login in the browser
or paste here the address the browser ended on (hidden): 
10:00:30  mcp   cloudflare                    logged in
10:00:31  mcp   cloudflare                    12 tools listed, 1 exported
10:00:31  mcp   cloudflare  UP
```

Log in and allow ksproxy in the browser. The browser then comes back to ksproxy on `127.0.0.1` and shows `ksproxy: the browser's part of the login is done; you can close this tab.` When the browser runs on another machine (you reached this one over ssh), copy the address it ended on, the one that starts with `http://127.0.0.1`, and paste it at the question `or paste here the address the browser ended on (hidden): `. The wait lasts at most 5 minutes, and Ctrl-C ends it. Once the target is `UP`, the login is remembered in the store (see [Logins](../SECRETS.md#logins)). The address holds no token, and it is never written to the audit log.

**Later starts.** Every open first reads the server's metadata and that of its authorization server, without a login, also when a login is remembered. When the authorization server cannot be reached, the target is skipped with `the browser login failed: a server of the login could not be reached`, although no browser was used. A remembered login is used with no browser and no question of the login (the passphrase of the store may still be asked); only the plain-http warning, or a failed write, says a line. The login holds the short token (the access token) and the long token (the refresh token). The short token is renewed with the long one when it is about to end, also while `start` runs, and once more when the server answers `401`; the request is then sent again, once. A lock file next to the login makes two processes take turns to renew it. In a rare race both may renew; the server then refuses one, and that login ends. A server that gives no long token cannot renew: the login ends at the first `401` after the short token ended, and the next `start` in a terminal logs in again. When the server refuses the remembered login at the start, `start` logs in through the browser again, in a terminal. When the server refuses the short token at a start (`401`), or the connect to the MCP server runs out of its time limit (30 seconds), and the renewal of the login cannot be done now (the authorization server cannot be reached, or answers with an error that is not a refusal), the target is skipped with `the login could not be renewed: REASON`, in a terminal or not: the login is kept as it is, no browser opens and nothing is asked. Start again later: the next start renews the login. When it keeps failing at every start, as with a server that answers a dead login in a way ksproxy does not know as a refusal, run `ksproxy secrets forget PROJECT/TARGET` and start once in a terminal to log in again. REASON is one of `a server of the login could not be reached`, `a server of the login answered with a redirect, which is not followed`, `the token address answered HTTP N` (such as `503`), `a server of the login gave an answer that cannot be used`, `the lock of the login cannot be taken` (another ksproxy held the lock of the renewal for more than 30 seconds, or took it over, or the lock file cannot be made), an error of the store, `the authorization server refused the client id or its secret`, or `the renewal failed`. With the text about the client id, starting again and `secrets forget` do not help: correct the secret first (see [Your own OAuth app](#your-own-oauth-app)).

**When a login ends.** When the authorization server refuses a renewal (the login was taken back, or it was not used for too long), when the login must be renewed and has no long token to renew with, or when the MCP server answers `401` again to a renewed token, ksproxy renews nothing more and sends nothing more to the server for that target. The call that met the refusal answers `the target TARGET is not available: its login must be renewed by the owner`, and every later call is refused at once with `REFUSED (mcp TARGET): ` before that text; any other failure of a call under way keeps its own answer. The `start` terminal and the audit log get one `DOWN` line with `the login ended: log in again` at once, the target is `down` in `session.json` with that reason, and no other `DOWN` line and no `UP` follow. By itself, ksproxy opens no browser and asks nothing while `start` runs. A `401` after a renewal that could not be done now (the authorization server cannot be reached, or answers with an error that is not a refusal), or after a stop, does not end the login: the call answers `the MCP server answered HTTP 401`, and the next request tries the renewal again. To connect again, run `ksproxy reconnect TARGET`: the running `start` logs in again through the browser, see [After a reconnect](#after-a-reconnect). When the authorization server refuses the id or the secret of an app of your own at a renewal, the target goes `DOWN` in the same way at the next `401` of the MCP server, with `the authorization server refused the client id or its secret`, and the login is kept: see [Your own OAuth app](#your-own-oauth-app).

**Permissions.** When the server of an `oauth` target answers `403` with `insufficient_scope`, the call answers `the login does not allow this: the server asks for SCOPES; add them to "scopes" and start again`. SCOPES is the list the server names, or `more scopes` when it names none, more than 20, or a word that is not a scope name; then ask the server's documentation which scopes are needed. Any other `403`, and every `403` of a target with another login (`token`, `basic` or `none`, which take no `scopes`), gives `the MCP server answered HTTP 403`. Without `scopes`, the login asks for the scopes that the server names (see the `scopes` row in [Adding a server](#adding-a-server)). A `403` never opens the browser: you choose what ksproxy asks for. After you add names to `scopes`, the next `start` in a terminal logs in again. A remembered login with more scopes than `scopes` names is still used: to log in again with fewer permissions, run `ksproxy secrets forget PROJECT/TARGET` first.

**One login for each target.** A login belongs to the project, the target's name, its `url` and its `clientId`. Two targets with the same `url` are two logins, so they can be two accounts. A changed `url` makes a new login, and so does a `clientId` that you add, change or remove. `start` with several projects logs in one target at a time. When you run `ksproxy secrets forget PROJECT/TARGET` while `start` runs, the running `start` keeps the login in memory and writes nothing back; when the server took the login back, the next renewal is refused and the target goes `DOWN` with `the login ended: log in again`. The same holds when the folder of the store is removed while `start` runs: the login is renewed in memory with its own long token, and nothing is written.

**Without a terminal.** `start` cannot log in at its begin when it does not run in a terminal. A target with a remembered login opens; one without is skipped with `not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs`. `ksproxy reconnect TARGET` can then log it in, as the command shows the address and opens the browser (see [After a reconnect](#after-a-reconnect)).

**`ksproxy doctor`** uses the remembered login and renews it when it is about to end. It never opens a browser and asks no question of the login (the passphrase of the store may still be asked): without a login it reports `FAIL` with `not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs`, and when the server refuses the short token (`401`), or the connect to the MCP server runs out of its time limit (30 seconds), and the renewal cannot be done now, it reports `FAIL` with `the login could not be renewed: REASON` and keeps the login.

**When the login fails,** a remembered login whose renewal could not be done is skipped with `the login could not be renewed: REASON` and kept (see **Later starts**). Any other failure skips the target with `the browser login failed: REASON`, for example `the authorization server does not offer S256` or `no answer from the browser within 5 minutes`. ksproxy registers itself only by dynamic registration: a server that offers none gives `the authorization server offers no registration`, and a server that needs a client secret refuses the registration (`the registration was refused (HTTP N)`) or the code (`the token address refused the code (HTTP N)`). For such a server, register [your own OAuth app](#your-own-oauth-app), or keep `"login": "token"` with a token you make yourself. With an app of your own, `the authorization server refused the client id or its secret` means what it says: give the right value with `ksproxy secrets set NAME`, then run `ksproxy reconnect TARGET` or start again. `the token address refused the code (HTTP N)` can mean that your app has a secret and the target names no `clientSecretEnv`. `the server uses another authorization server than "issuer" names` means that `issuer` is not the authorization server of your MCP server: check that `issuer` is the authorization server named in the documentation of the provider.

**Plain http.** TLS stays your choice: an address of the login may be plain `http`. For each such host that is not this machine, ksproxy then says once `the browser login: plain http: its tokens travel without TLS, and anyone on the way to HOST can read them; use https when the server has it`, and goes on. With the client secret of an app of your own, the line says `its tokens and the client secret travel`. No request of the login follows a redirect.

### Your own OAuth app

Some authorization servers let no program register itself: the login ends with `the authorization server offers no registration`. For such a server, register an OAuth app by hand at the provider, and name it on the target:

```json
{ "name": "shop", "url": "https://mcp.example.com/mcp", "login": "oauth",
  "issuer": "https://auth.example.com",
  "clientId": "shop-app",
  "clientSecretEnv": "SHOP_CLIENT_SECRET",
  "scopes": ["orders:read"],
  "allow": ["search"] }
```

- **The address to register** (the redirect or callback address) is `http://127.0.0.1/callback`. ksproxy waits for the browser on a free port, and many providers take any port of `127.0.0.1`. A provider that compares the whole address needs a fixed port: set `callbackPort`, for example `8765`, and register `http://127.0.0.1:8765/callback`.
- **`issuer`** is the authorization server of the provider, not the MCP server. ksproxy uses your app only when the MCP server names that same server. Otherwise the target is skipped with `the browser login failed: the server uses another authorization server than "issuer" names`. Check that `issuer` is the authorization server named in the documentation of the provider. An address without a path may differ by its last `/`.
- **The client secret** is asked for, remembered and hidden like a token: see [SECRETS.md](../SECRETS.md). Leave `clientSecretEnv` out when the provider gives none. The secret goes only to the token address of the issuer, in the body of the request. A value with a character that a token may not hold, such as a line end, skips the target with `SHOP_CLIENT_SECRET holds a character that is not allowed`. A value of spaces only skips the target with `SHOP_CLIENT_SECRET holds only spaces`. When the `issuer` is https but its metadata names a token address in plain http, the login fails with `the browser login failed: the token address is not https, so the client secret is not sent` (an `issuer` in plain http is your choice: ksproxy only warns).
- **Name `scopes`.** Without them the login asks for what the MCP server names, and that can be more than you want to give: without `scopes`, the MCP server chooses what your own app grants. The page of the provider shows what is asked for.
- **When the id or the secret is refused,** ksproxy sends them once only. Calls go on with the short token that the login holds until the MCP server answers `401`. At a start, with a remembered login whose renewal is refused, the target opens while its short token is still good; else it is skipped with `the login could not be renewed: the authorization server refused the client id or its secret`. While `start` runs it goes `DOWN` with `the authorization server refused the client id or its secret`. At a first login in the browser it is `the browser login failed: the authorization server refused the client id or its secret`. The login is kept. Give the right value with `ksproxy secrets set SHOP_CLIENT_SECRET`, or correct the command that gives it, then run `ksproxy reconnect shop` or start again. A value that comes from a variable needs a stop of `start` and a new start.
- **`ksproxy secrets forget PROJECT/TARGET`** tells the server with the client id alone, as the stored login holds no client secret; a server that wants the secret there answers with an error, and the command says so, as for any other server.
- **Another app, another login.** After you add, change or remove `clientId`, the next `start` in a terminal logs in again. A new secret alone needs no new login.
- **Google** (for example the BigQuery server, `https://bigquery.googleapis.com/mcp`): register an app of the type "Desktop app", which needs no address to register, and use the issuer `https://accounts.google.com`. A login ends after 7 days while the consent screen of the app is in "Testing", and after 6 months without use. ksproxy does not limit what a query costs: set a quota on the Google project.
- **GitHub**: register an OAuth App with the address `http://127.0.0.1/callback`. An OAuth App with the scope `repo` reaches every repository of your account, also to write; a fine-grained token with `"login": "token"` can be limited to some repositories and to reading, so it stays the better choice.

## Remote Atlassian server

For Atlassian's remote server:

- Add `?tools=all` to the `url` if you want its full tool list.
- Pin `cloudId` with `arguments`, so that a tool that takes `cloudId` cannot reach another site. A pin reaches only the tools whose schema declares it, so check that each tool you allow does.
- Find out first whether your organisation allows API tokens for it:

  ```sh
  curl -s -u someone@example.com:"$JIRA_TOKEN" https://<your-site>.atlassian.net/rest/api/3/myself
  ```

  If this shows your account, API tokens work. If it is refused, try [the OAuth login in a browser](#the-oauth-login-in-a-browser), `"login": "oauth"`: it can work when that server offers dynamic registration to a public client, or when you can register an app of your own there (see When the login fails in [the OAuth login in a browser](#the-oauth-login-in-a-browser)).

## What is not supported

- A new login while `start` runs: after a login ended, start `start` again.
- A Client ID Metadata Document: the browser login uses dynamic registration, or an app that you registered by hand.
- HTTP Basic for the client secret of your own app: the secret goes in the body of the request.
- A device login (a code typed on another device).
- An authorization server other than the first one the server lists.
- Model review of `mcp` calls.
- A whole-rule regex or dotted paths in rules.
- Following a change of the server's tools while the target is open: the list is taken once, when the target opens, and the next `start` takes the new one.
- Restarting a server that stopped.
- Resources, prompts, completions, sampling, elicitation, roots and subscriptions.
- The older HTTP+SSE transport.
- A sandbox for local servers.
- Images passed on as images.

## Two checks to make by hand

These depend on the agent program, not on ksproxy, so try them once in Claude Code:

- that its tool list refreshes during a session after `list_changed` (start the session, then `ksproxy start`);
- that a name with `__`, such as `jira__jira_get_issue`, works in its permission rules.

How the kind and its client are built is in "The mcp kind and its client engine" in [KINDS.md](../KINDS.md#the-mcp-kind-and-its-client-engine).

## Examples

An MCP server, local or remote. Its allowed tools appear in the agent's own tool list as `TARGET__TOOL`. In `ksproxy check` the word is `mcp`, then the tool, then its arguments as one JSON object.

**Read-only:** read Jira issues through a local server.

```json
{
  "name": "jira",
  "description": "Jira of jira.example.com, read only",
  "command": ["uvx", "--exclude-newer", "2026-11-01", "mcp-atlassian@0.24.8"],
  "env": {
    "JIRA_URL": "https://jira.example.com",
    "JIRA_USERNAME": "agent@example.com",
    "JIRA_API_TOKEN": { "fromEnv": "JIRA_READ_TOKEN" }
  },
  "allow": ["jira_get_issue", "jira_search"]
}
```

- **Can do:** read one issue, and search with JQL.
- **Allowed:** `ksproxy check mcp jira jira_get_issue '{"issue_key": "SHOP-42"}'`
- **Refused:** `ksproxy check mcp jira jira_add_comment '{"issue_key": "SHOP-42", "body": "Done"}'`: the tool is not on the list.
- **Safety:** the server is third-party code that runs as you. Pin its exact version (`@0.24.8`); `--exclude-newer` fixes its dependencies to a date. A rule cannot limit what a JQL query reads, so give the server an account that sees only the projects the agent needs.
- **Remote server:** use `url`, `login` and `tokenEnv` in place of `command` and `env`.

**Read and write:** the same reads, and comments may be added to issues of one project.

```json
{
  "name": "jira-rw",
  "description": "Jira of jira.example.com, may comment on SHOP issues",
  "command": ["uvx", "--exclude-newer", "2026-11-01", "mcp-atlassian@0.24.8"],
  "env": {
    "JIRA_URL": "https://jira.example.com",
    "JIRA_USERNAME": "agent@example.com",
    "JIRA_API_TOKEN": { "fromEnv": "JIRA_TOKEN" }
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
