# Security policy

What ksproxy protects, what each feature changes, what it does not protect against, and how to report a vulnerability.

**Contents**

- [In short](#in-short)
- [Reporting a vulnerability](#reporting-a-vulnerability)
- [Supported versions](#supported-versions)
- [What is in scope](#what-is-in-scope)
- [What the broker changes](#what-the-broker-changes)
- [What a rule that names a closed word changes](#what-a-rule-that-names-a-closed-word-changes)
- [Block rules](#block-rules)
- [What the MCP server changes](#what-the-mcp-server-changes)
- [What local listed programs and `ksproxy doctor` change](#what-local-listed-programs-and-ksproxy-doctor-change)
- [What the network listener changes](#what-the-network-listener-changes)
- [What the encrypted store changes](#what-the-encrypted-store-changes)
- [What one MCP entry for every project changes](#what-one-mcp-entry-for-every-project-changes)
- [What the web page changes](#what-the-web-page-changes)
- [What a portforward through a cluster changes](#what-a-portforward-through-a-cluster-changes)
- [What `ksproxy portforward` changes](#what-ksproxy-portforward-changes)
- [What a saved ssh password changes](#what-a-saved-ssh-password-changes)
- [What the program file changes](#what-the-program-file-changes)
- [Inventory permissions](#inventory-permissions)
- [What is not in scope](#what-is-not-in-scope)
- [Hardening the agent](#hardening-the-agent)

## In short

ksproxy is a gate between an agent and your targets. Rules decide every call that comes through the MCP tools. It holds the credentials, and hides them in what the agent sees (with the limits listed below).

> [!IMPORTANT]
> The allowlist binds only the MCP path. An agent that also has a shell of the user who runs ksproxy can reach the sockets, the proxy ports, the session files and the memory of `ksproxy start`. Give the agent no shell of that user: use a sandbox or another user ([Hardening the agent](#hardening-the-agent)).

Do these, in this order:

1. **Take the shell away.** No general shell, a sandboxed shell, or a shell of another user ([Hardening the agent](#hardening-the-agent)).
2. **Make the inventory need sudo,** so an agent that runs as you, has no sudo and is not told otherwise cannot change your rules ([Inventory permissions](#inventory-permissions)).
3. **Keep `allow` narrow and the account small.** The rights of the account behind a target are the real boundary.
4. **Turn TLS on** wherever the server offers it ([What the broker changes](#what-the-broker-changes)).
5. **Name a closed word in a rule only on purpose** ([closed words](#what-a-rule-that-names-a-closed-word-changes)).

<details>
<summary>Which section to read, by what you use</summary>

| If you use | Read |
|---|---|
| a database, a queue or an HTTP API | [broker](#what-the-broker-changes) |
| `block` | [Block rules](#block-rules) |
| an `mcp` target | [MCP server](#what-the-mcp-server-changes) |
| `ksproxy expose` | [network listener](#what-the-network-listener-changes) |
| saved secrets | [encrypted store](#what-the-encrypted-store-changes) |
| `--all-projects` | [one MCP entry](#what-one-mcp-entry-for-every-project-changes) |
| `--view` | [web page](#what-the-web-page-changes) |
| a port forward | [through a cluster](#what-a-portforward-through-a-cluster-changes), [`ksproxy portforward`](#what-ksproxy-portforward-changes) |
| an ssh password | [saved ssh password](#what-a-saved-ssh-password-changes) |

</details>

## Reporting a vulnerability

Report vulnerabilities privately through GitHub private vulnerability reporting:

1. Open https://github.com/ksproxy/cli.
2. Go to the **Security** tab.
3. Choose **Report a vulnerability** and describe the problem.

> [!IMPORTANT]
> Do not open a public issue for a suspected vulnerability.

Include the version (`ksproxy --version`), the inventory rule or command involved, and the steps to reproduce. You get a reply through the same private thread.

## Supported versions

Only the latest 0.x release is supported. Fixes are released as a new 0.x version.

## What is in scope

- A command or kubectl argument that the allowlist should refuse but runs.
- A thing that a kind keeps closed that runs although no rule of the target names it, or a second lock that opens more than the rules name.
- Shell syntax, option injection or a path check bypass that gets through the ssh tokeniser or the kubectl gate.
- A way for the agent, using only the MCP tools, to obtain a credential or to reach a target that was not selected.
- A request that reaches a project without a valid token, or before the `Origin`, `Host` and block checks of the network listener, or a way to read the token from ksproxy's files, output or log.
- Session files, sockets or the audit log created with wrong permissions, or connections and proxies left running after a clean shutdown.
- Log or output handling that lets target-supplied text forge or hide log lines.
- A value of the encrypted store (apart from the hint of `ksproxy secrets`), its key or the passphrase that is written in the clear, shown, logged, or passed to a program as an argument.

## What the broker changes

**Who:** everyone with a service kind (databases, queues, HTTP APIs; see [docs/SERVICES.md](docs/SERVICES.md)).

**What changes:**

- **Credentials live only in the memory of `ksproxy start`.** It reads them from the environment, removes them from the environment of everything else it runs, and never writes them to the log or an error text. It writes none to the session folder, with one exception: a `kubeconfig`, `identityFile` or `clientConfig` from a source other than `file` goes to a private file (mode 0600) in `private/` of the session folder. It is removed when the target closes, at the end of `start` and at the next `start` ([files as secrets](docs/SECRETS.md#files-as-secrets)).
- **One private socket.** `ksproxy mcp` only forwards a call to `start` over a private Unix socket (mode 0600). `start` decides from its own list of open targets, never from `session.json`, so a rule added to the session file changes nothing.
- **Every secret becomes `[hidden]` before any cut,** and a stream that did not end on its own loses at least its last 1 KiB (details in the fold of this section).
- **Kafka client file.** The Kafka client program reads it; ksproxy reads it only to hide the values of its password, secret and token properties in output. The rest of its contents is not hidden. ksproxy also keeps the agent from naming it and local targets from reading it.
- **Failures are fixed texts:** no socket, a time limit, a reply that is too large or malformed, a stopped session. No error text reaches the agent.

> [!WARNING]
> **TLS is your choice for every kind and is never required.** With plain `http` (an `http`, `elasticsearch`, `rabbitmq` or `mcp` target, or a reviewer), a `postgres` or `mysql` target on `prefer` (the default: TLS when the server offers it, no certificate check), or `redis` with `tls` false (the default), anyone on the way can read any credential, request and answer, and change the connection. Turn TLS on: `https`, `"tls": "verify"`, or `"tls": true`.

- **What warns.** `ksproxy start`, `doctor` and `check` warn about plain `http` to another host. Nothing warns for a reviewer, a SQL target on `prefer` or a `redis` target without `tls`: only the `target_opening` entry of a SQL target in the audit log (`ksproxy log`) says `TLS prefer`; the terminal of `start` does not.

> [!WARNING]
> **An extra CA widens what ksproxy trusts:** every TLS connection of the process (and `postgres` and `mysql` targets with `"tls": "verify"` and no `caFile`) trusts a file of `extraCaFiles` or `--extra-ca-file`. A proxy whose root CA you name can read and change that traffic. Name only a CA you trust and keep the file writable by you only.

- **Extra CA files are kept from local targets,** so an agent cannot swap in a CA of its own. A CA named only by `--extra-ca-file` is kept only during that run; for a setup that lasts, use `extraCaFiles`.
- **The agent never sees the paths or the certificates.** The paths appear in `session.json` only in the list of paths that local and `sqlite` targets with a file on this machine are refused. See [Trusting a proxy's CA](docs/SERVICES.md#trusting-a-proxys-ca).

**`sqlite` targets:**

- **Read-only** starts `sqlite3` with `-readonly`, so the library refuses every write, and ksproxy refuses the write words before the rules. `sqlite3` and the file enforce it, not the rules. With `"readOnly": false` a rule can allow a named write, and nothing more.
- **A file on a server is always read-only:** `"readOnly": false` with a `tunnel` is refused, because a statement cut short on its way would run in part.
- **A line that starts with `.` is refused unless a rule names it** (on `sqlite3` 3.50.4, `.trace FILE` passes `-safe` and creates the file). `ATTACH`, `DETACH`, `VACUUM`, a PRAGMA with a value and the functions that reach files or run SQL given as text are refused too, unless the rule writes them out; such a call runs without `-safe`.
- **Never lifted:** a second statement, and a dot line with any other line, are refused whatever the rules say. No reviewer lifts these. The list is in [docs/kinds/sqlite.md](docs/kinds/sqlite.md). ksproxy never changes the statement: it reaches `sqlite3` on standard input as written, with nothing added.
- **A `sqlite` file may not be, lie inside or hold ksproxy's own files** or the other files kept from local targets. The check runs at open, on every call and right before `sqlite3` starts.

> [!WARNING]
> For `sqlite`, the rights of the user that runs `sqlite3` on the file are still the real limit: give it read access only.

**Do:** turn TLS on; name only the CA of a proxy you trust; give the `sqlite3` user read access only.

<details>
<summary>How much a cut stream loses</summary>

A stream that did not end on its own (the time limit, a broken reply, a program stopped at the read limit) loses its last 1 KiB at least, by count and never by what it holds, back to the end of a line, so a secret that its end cut shows no piece. That is 1 KiB while the longest secret of the target has at most 128 characters, and 8 KiB for each 1024 characters of it when it is longer; so how much is left out tells only whether the longest secret is over 128 characters, and then its length in steps of 1024 characters. The read limit grows by the same amount. A long stream shows its first bytes up to the output limit, counted before paths are removed, with a line that names that limit, not the raw size it was read to; a path that crosses the limit is left out whole. There is no end part. No rule looks at what the text ends with, neither for a piece of a secret nor for the start of one of your own folders.

</details>

<details>
<summary>More detail</summary>

- **Output is hidden first.** Every secret value and every form of one becomes `[hidden]` in the whole stream before anything is cut. Every rule that decides what to show reads the stream after that, and counts its bytes before your own paths are removed. No rule looks at what the text ends with. A stream that ended on its own drops nothing at its end.

- **A stream that did not end on its own** (time limit, broken reply, read limit) loses its last 1 KiB at least, back to the end of a line, so a cut secret shows no piece: 1 KiB while the longest secret of the target has at most 128 characters, else 8 KiB for each 1024 characters of it (the read limit grows by the same amount). A path that crosses the output limit is left out whole. A long stream shows its first bytes up to the output limit; there is no end part. Details in the fold of this section.

</details>

<details>
<summary>The full text of the points above</summary>

- **Kept from local targets,** as a `caFile` is, so an agent cannot swap in a CA of its own: the `extraCaFiles` of every inventory file it reads, and the `--extra-ca-file` files only during the run that names them. Another project's session, or a later run without the flag, does not keep a file that only the flag named; for a setup that lasts, use `extraCaFiles`.

- **A line that starts with `.` is refused unless a rule names it.** `sqlite3` reads it as a command, and `-safe` does not stop all of them: on `sqlite3` 3.50.4, `.trace FILE` passes `-safe` and creates the file. ksproxy checks every line, also inside a quoted string, and refuses `ATTACH`, `DETACH`, `VACUUM`, a PRAGMA with a value, and the functions and table functions that reach files or run SQL given as text, unless the rule that allows the statement writes out the words the check tests; such a call runs without `-safe`.

- **Files of this machine are kept from `sqlite` as from `local` targets:** a `sqlite` file may not be, lie inside or hold ksproxy's own files, a kubeconfig, a Kafka client file, a `caFile`, an `identityFile`, a known hosts file of `options`, an extra CA file or, while `ksproxy expose` runs, the file of its `--tls-key`. The check runs at open, on every call and right before `sqlite3` starts.

</details>

<details>
<summary>More of the points above</summary>

- **One private socket.** `ksproxy mcp` only checks the shape of a call and forwards it to `ksproxy start` over a private Unix socket (`call-sock`, mode 0600) in the socket folder of the state folder. `start` decides from its own list of open targets, never from `session.json`, so a rule added to the session file changes nothing.

**An extra CA widens what ksproxy trusts.** A file in `extraCaFiles`, or named with `--extra-ca-file`, makes every TLS connection of the whole process trust its certificates in addition to the usual CAs, and the bundle of `postgres` and `mysql` targets with `"tls": "verify"` and no `caFile` holds them too. A proxy whose root CA you name can show any certificate to those connections and read and change their traffic. Name only the CA of a proxy you trust, and make sure only you can change the file.

</details>

<details>
<summary>Further points</summary>

- **Kafka client file.** The Kafka client program reads it; ksproxy reads it only to hide the values of its password, secret and token properties in output. The rest of its contents is not hidden. ksproxy also keeps the agent from naming it and local targets from reading it.

</details>

## What a rule that names a closed word changes

**Who:** anyone who writes a rule that names a thing a kind keeps closed.

**What changes:** a rule that names a closed thing allows it (kubectl `exec` or a secret, Redis `FLUSHDB`, a `sqlite3` dot command, a `mysql` word such as `system`, an Elasticsearch `_bulk`, a Kafka option that names a file, and so on). A wildcard, a `regex(...)` part that is not written out and `"allow": "any"` name nothing. See [What a rule opens](docs/RULES.md#what-a-rule-opens).

> [!WARNING]
> **A named word gives the agent that power,** with the rights of the account the target uses. Beyond the checks below, ksproxy does not judge what the word does. Some words act on this machine, with your account: a `sqlite3` dot command such as `.shell`, the `mysql` words `system`, `source`, `tee`, `pager`, `edit` and `connect`, `LOAD DATA LOCAL`, the kubectl verbs `proxy`, `port-forward`, `kustomize` and `cp`, and a Kafka option that names a file. The page of each kind says what each word costs you.

> [!WARNING]
> **A wildcard next to a named word lets the agent choose the rest.** `exec ...` lets it run any command in any pod, and `copy orders to program *` lets it choose the program the database server runs. Write the words out where you can.

- **Other checks still apply** after a name: values, paths, `manifestRoots`, `fileRoots`, `protect` and the target's fields still decide what they cover.
- **An unknown client or program is judged by its words only:** ksproxy does not know the options of a Kafka client such as `run-class`, but still refuses a value that points at a file unless the rule writes it.
- **The second locks open to match, and no further.** `kubectl proxy` stops rejecting the path of pod exec, attach, port-forward, secrets or service account tokens only for a cluster whose rules name them, and then that path is open to every program on this machine that reaches the proxy port. `sqlite3` runs without `-safe`, and `mysql` with `--local-infile=1` (the server then asks for a file: trust it too), only for a call whose rule allows it.
- **No rule opens** the fields of the target, the limits of size, time and output, the checks of shape, kubectl `config` and the flags that pick another cluster, server or login, Kafka `--bootstrap-server` and `--command-config`, and the Redis commands whose answer a call cannot read. A reviewer never opens a closed thing.
- **A `regex(...)` rule too long or too open to name its words names nothing,** so the kind decides as for a command in which nothing is named, never wider than before (a Kafka write flag that such a rule writes whole is now refused). Numbers: [What a rule opens](docs/RULES.md#what-a-rule-opens).

**Do:** name a closed word only when you accept that power; write out the rest; keep the account small.

<details>
<summary>The full text of the points above</summary>

**What changes:** a rule of the target that names a closed thing allows it: kubectl `exec` or a secret, Redis `FLUSHDB` or `CONFIG GET requirepass`, a SQL function that reads files, a `sqlite3` dot command, a `mysql` client word such as `system`, an Elasticsearch `_bulk`, a Kafka option that names a server or a file, a flag of a `command` program, a secret-looking file of a `local` target. A wildcard, a `regex(...)` part that is not written out and `"allow": "any"` name nothing, so they open nothing. See [What a rule opens](docs/RULES.md#what-a-rule-opens).

- **Other checks still apply.** A Kafka option opens only together with its value, which the rule must write too. After kubectl `cp` a path of this machine, and for `kustomize` every non-flag word, must be written in the rule. `-f` stays inside `manifestRoots`, `--from-file` inside `fileRoots`. A word that a `regex` rule of a `local` target writes out is still checked as a path, inside the folder and outside `protect`. `readOnly`, `writes`, `joins`, `paths` and `programs` still decide what they cover.

- **An unknown client or program is judged by its words only.** A Kafka rule may name any client, such as `run-class`, and ksproxy does not know its options: `run-class kafka.admin.ReassignPartitionsCommand --generate --topic * --broker-list 1,2` runs a tool that reads `--topic` as the name of a file. ksproxy still refuses a value that points at a file, such as `/etc/secret.json` or `../x`, unless the rule writes it (see [kafka](docs/kinds/kafka.md)).

- **The second locks open to match, and no further.** `kubectl proxy` stops rejecting the path of pod exec, attach, port-forward, secrets or service account tokens only for a cluster whose rules name the verb or the resource, and then that path is open to every program on this machine that reaches the proxy port, not only to the agent. `sqlite3` runs without `-safe` only for a call whose rule passed one of the lists of the kind. The `mysql` client runs with `--local-infile=1` only for a call whose rule passed `LOAD DATA` with the word `local`, and then sends the file the server asks for, so trust the server too. Every other call keeps the lock.

- **What no rule opens:** the fields of the target (`readOnly`, `writes`, `joins`, `manifestRoots`, `fileRoots`, `paths`, `protect`, `programs`), the limits of size, time and output, the checks of shape, and a short list on some kinds: kubectl `config` and the flags that pick another cluster, server or login, Kafka `--bootstrap-server` and `--command-config`, and the Redis commands whose answer a call cannot read. A reviewer never opens a closed thing.

- **The naming has limits.** A `regex(...)` rule too long or too open for ksproxy to name its words in the count of one decision names nothing, so the kind decides as for a command in which nothing is named, never wider than before. It can be narrower: a Kafka write flag that such a rule writes whole is now refused. Numbers: [What a rule opens](docs/RULES.md#what-a-rule-opens).

</details>

## Block rules

**Who:** anyone who uses the field `block`.

**What changes:** `block` is an optional list of rules that refuse a command whatever `allow` holds: also a rule that names a closed word, `"allow": "any"` and `review`. A blocked command is never sent to a reviewer. See [Block rules](docs/RULES.md#block-rules).

- **`block` only takes away.** Without it, or with `[]`, every decision is as before. With it, a command is refused or decided as without it. It opens nothing.
- **A slow or a long pattern blocks:** a `regex(...)` block rule over 100 ms, or a command over 1000 characters, counts as matching, so it refuses: a block rule can refuse more than you meant, never less because of time or length.

> [!WARNING]
> **`block` is only as strong as `allow` is narrow.** A block rule matches the words of the command, as `allow` does. With a wide `allow`, the same thing can often be reached in a form the block rule does not see. Use `block` against mistakes and to take a few commands out of a wide rule; keep `allow` narrow and the rights of the account small.

**Not seen by a block rule:** another spelling of a flag or resource, a program by another path, a query or a body, a statement inside another, a command inside a script. For ssh under `"allow": "any"` a block list is a help against mistakes, not a guard; for kubernetes `block` limits `kubectl`, not the `kubectl proxy` port. The table by kind is in the fold below, and each kind page lists them in full (for example [kubernetes](docs/kinds/kubernetes.md#block-rules)).

**Do:** treat `block` as a seatbelt, not a wall.

<details>
<summary>The full text of the points above</summary>

- **A slow or a long pattern blocks.** A `regex(...)` block rule that takes longer than 100 ms, or meets a command whose words, joined by single spaces, are longer than 1000 characters (on mcp, an argument longer than 1000 characters that the rule names with a pattern), counts as matching, so it refuses: a block rule can refuse more than you meant, never less because of time or length.

</details>

<details>
<summary>What a block rule does not see, by kind</summary>

**Not seen by a block rule, by kind** (full lists on each kind's page):

| Kind | Not seen |
|---|---|
| [kubernetes](docs/kinds/kubernetes.md#block-rules) | `block` limits `kubectl`, not the port of `kubectl proxy`: a block rule that covers only some commands of an `allow` rule leaves that rule's path open at the proxy, for every program on this machine. Another spelling of a resource (`secret`, `secret/db`, a short name), a flag in another form, a path of `--raw`. |
| [ssh](docs/kinds/ssh.md#block-rules) | Under `"allow": "any"` the server's shell reads quotes, backslashes, variables and `;` after the block rules looked, so `"rm" -rf x` passes `"block": ["rm ..."]`: there a block list is a help against mistakes, not a guard. A program called by another path or through another program. |
| [local](docs/kinds/local.md#block-rules) | The same file by another path, a program by its full path, a program that runs another. |
| [kafka](docs/kinds/kafka.md#block-rules), [command](docs/kinds/command.md#block-rules) | Other spellings of a flag (`--x=v` against `--x v`, a short form, one dash against two, another letter case), another order of flags, a value read from a file. |
| [http](docs/kinds/http.md#block-rules), elasticsearch, rabbitmq | A block rule sees the method and the path, never the query, the body or the headers: a delete inside a `_bulk` body of elasticsearch is not seen. A segment with a percent code is another word. |
| [postgres](docs/kinds/postgres.md#block-rules), mysql, sqlite | A statement inside another (`with x as (delete ...)`), a function or trigger that changes data, a quoted against a bare name, a name with its schema. `readOnly` and the rights of the database user stay the main guards. |
| [redis](docs/kinds/redis.md#block-rules) | A command inside a script (`EVAL`), another command that reaches the same key; keys are compared as written. |
| [mongodb](docs/kinds/mongodb.md#block-rules) | A write inside `applyOps` or `bulkWrite`, a pipeline stage, a collection read by `$lookup`. |
| [mcp](docs/kinds/mcp.md#block-rules) | An argument the server also reads in another spelling, a value written another way, another tool that does the same. |

</details>

## What the MCP server changes

**Who:** anyone with an `mcp` target (see [docs/kinds/mcp.md](docs/kinds/mcp.md)). It runs or reaches an MCP server that holds the credential.

> [!WARNING]
> **A local server is third-party code, run as you, without a sandbox.** It gets the credential it needs and no other variable of `ksproxy start` (only `PATH`, `HOME`, `LANG`, `LC_ALL`, `TMPDIR`, some cache folders and the target's `env`), but it runs as your user: it can read your files (`~/.ssh`, kubeconfigs, the secret files of other targets) and connect to the sockets and proxies of this session. ksproxy's rules check what the agent asks, not what the server's code does. Read what a server does before you add it, and give it an account with only the rights the agent needs.

> [!WARNING]
> **A rule chooses tools and fixed values; it does not limit what a query reads.** A pattern on a JQL, CQL or search string can be passed by a query that reads more. The rights of the account are the boundary. Pinned `arguments`, an undeclared argument being refused and the refusal of `"allow": "any"` narrow what a rule allows, and nothing more.

**What changes:**

- **Pinned versions.** A package run by `npx`, `bunx`, `uvx`, `pipx`, `docker run` or `podman run` must name an exact version or image tag. A tag can still be moved by its publisher; only a digest (`@sha256:...`) fixes it. `go run` of a module needs an exact version.
- **Refused as the program:** `npm`, `pnpm`, `yarn`, `bun`, `uv`, `deno` and other runners that can download and run a package in a way the check cannot read. Any other program is yours and is not checked. A package's dependencies are not pinned (`uvx --exclude-newer DATE` fixes them to a date).
- **Secrets:** `command` and `url` are not secret fields. Put a key in `env` as a source (`{ "from": "secret", ... }`; old: `fromEnv`), or in `login`.
- **Size limits:** 16 MiB for a message and for the list of tools; 1 MiB for answers to a local server that does not read its input.
- **The server's stderr never reaches the agent or the audit log.** It can hold a token; its cleaned last lines show only in the `start` terminal.
- **Nothing is dropped for being the start of a secret,** since a drop would tell whether an agent's guess is right. The tool list comes only from the live session, and a `TARGET__TOOL` name widens nothing.
- **No request of the browser login follows a redirect;** its address may be plain http, and then tokens travel without TLS.
- **A remote server** is reached over https or http (your choice; `start` and `check` warn about plain http to another host) with a token, basic login or browser login, without redirects. It sees what the agent sends and decides what it answers.
- **The server is started by `ksproxy start`,** which holds the other credentials, so a server that runs as you can reach the files and memory of that process, as any process of yours can (see [What is not in scope](#what-is-not-in-scope)).

> [!WARNING]
> Four things can still show of the stderr in the `start` terminal: a cut piece of 1 to 3 characters at either end; the rest of a cut secret when the cut falls inside a terminal escape written inside it; a whole secret with a sequence inside it that starts with a single C1 control character; and a secret with a malformed escape inside it that takes in some of the secret's own characters. Examples are in the details below.

**The browser login (`"login": "oauth"`)** follows the MCP authorization rules.

- **The login address is printed on the terminal only, as one whole line. The access token goes to the MCP server only.**
- **Never logged, shown or written in the clear:** the tokens, the code and the PKCE verifier. Every token, also a renewed one, is hidden in everything the agent sees from the moment it exists, and in the terminal.
- **The login gives the agent what you allowed in the browser.** A rule still chooses the tools; the `scopes` you name are what the login asks for; the authorization server decides what it grants. What is sent where is in the details below.

> [!IMPORTANT]
> The login is refused without `S256`. It registers as a public client with no secret. The answer listener is on `127.0.0.1` only, for at most 5 minutes; `state` is checked, and `iss` is required when the authorization server says it sends it. The PKCE verifier goes to the token address only. The login address holds no token and is never written to the audit log.

> [!WARNING]
> **A known limit of the browser login.** Another user of the same machine can read the login address while the program that opens the browser runs, and often while the browser it starts runs, since the address is their argument (seen by `ps`, on Linux in `/proc/PID/cmdline`). It holds the `state` and the PKCE challenge, but no token and no code. Any program of the machine can also send an answer to the listener on `127.0.0.1`. So another user, at the moment of your login, could finish it with an account of their own before you do; ksproxy would hold a login of that account and could not tell, and the agent would work in an account the other user controls. The same user can also make your login fail. Log in on a machine whose users you trust.

**A credential the server refuses, and a reconnect:**

- **Never replaced on its own.** When a remote server refuses its credential, ksproxy by itself sends nothing more, asks nothing and opens no browser. It writes one `DOWN` line and refuses later calls with a fixed text. You fix the value, then run `ksproxy reconnect TARGET` (a value from a variable needs a stop and a new start of `ksproxy start`); a browser login needs only `reconnect`.
- **A reconnect asks for no secret value.** No secret or passphrase crosses its control socket (mode 0600, private folder). A program that runs as you can reach it, which is outside what ksproxy protects against.

> [!WARNING]
> Descriptions and answers come from the server and can try to steer the agent, as any output can. A number shorter than 8 characters in a tool schema is matched only by its text, so `00000042` written as `42` shows.

**Do:** read a local server before you add it; pin versions and digests; keep keys in `env` as a source or in `login`; log in on a machine whose users you trust.

<details>
<summary>MCP server size limits</summary>

- **Size limits.** A server cannot make one answer or its list of tools grow past 16 MiB: a message is read up to 16 MiB, the list of tools up to 16 MiB over all its pages, and answers to a local server that does not read its input are dropped past 1 MiB. Calls to a remote server run at the same time, so many large answers at once still use memory in proportion.

</details>

<details>
<summary>Exported tools</summary>

- **Exported tools** are limited and cleaned (names, schemas, control and hidden characters). A tool whose schema holds a hidden character in a key or in a value the server checks is not exported. Each description says which server it comes from. Descriptions and answers come from the server and can try to steer the agent, as any output can.

</details>

<details>
<summary>The stderr leaks, word for word</summary>

A secret is hidden in the whole kept text before it is split into lines, and again after terminal escapes and control characters are taken out, so a secret that spans lines (such as a key, also with `\r\n` line ends) or that has an escape written inside it is hidden too. ksproxy keeps the last 64 KiB of stderr, so a secret can be cut at the start of what is kept, or at the end when the server stops while it writes one; a cut piece is left out, also when the cut splits a character in two. Four things can still show in the terminal: a cut piece of 1 to 3 characters at either end; the rest of a cut secret when the cut falls inside a terminal escape that the server wrote inside that secret, as part of the escape stays in front of or behind the piece; and a whole secret with a sequence inside it that starts with a single control character of the C1 range (such as `\u009b` followed by `0m`), as cleaning takes out that character and leaves the rest of the sequence inside the secret; and a secret with a malformed escape inside it that takes in some of the secret's own characters (such as `\x1b[` before an `e`), as cleaning takes those characters out with the escape.

</details>

<details>
<summary>How a secret in a tool schema is hidden</summary>

A secret in a schema is hidden also when the server wrote it as a number, or as a number of 8 characters or more that JSON rounded (a shorter number is matched only by its text, so `00000042` written as `42` shows; in `default`, `enum`, `const` and `examples` the number becomes the text with `[hidden]` in it; anywhere else, where the schema needs a number, the keyword is left out of the schema the agent sees, and the server still checks its own input).

</details>

<details>
<summary>What the browser login sends, and where</summary>

**The browser login (`"login": "oauth"`)** follows the MCP authorization rules. What it sends, and where:

- **To the MCP server and its host:** requests without a login, to find and read its metadata; then every request with the short token (access token), to that server only. A login is kept for one project, one target and one `url`; a remembered login is never sent to another server, and when the server names another authorization server than the remembered one, the remembered login is not used.
- **To the authorization server:** the reading of its metadata, which must name the issuer the server named; a registration as a public client with no secret (a client secret it gives back is never kept or sent); the trade of the code for the tokens; each renewal, with the long token (refresh token). The metadata must list `S256`, else the login is refused.
- **To your browser:** the login address, which holds the client id, the answer address, a random `state`, the PKCE challenge, the server's address and the scopes, and no token or secret. It is printed on the terminal only, as one whole line, and given to `open` or `xdg-open` as one argument, without a shell, with an environment that has none of the credential variables of your inventories. It is never written to the audit log.
- **The answer** comes to a listener on `127.0.0.1` only, open only while that login runs (the registration, then at most 5 minutes of waiting). An answer with another `state` gets `400` and the wait goes on. `iss` is compared with the issuer and is required when the authorization server says it sends it. The code is traded with the PKCE verifier, which goes to the token address only.
- **Tokens** are kept in the encrypted store ([docs/SECRETS.md](docs/SECRETS.md#logins)). `vault/clients.json` holds the client ids, which are not secret, in plain JSON.
- **`ksproxy secrets forget PROJECT/TARGET`** sends the long token (the short one when there is none), its type and the client id once to the revocation address kept with the login, without following a redirect, then removes the login.

</details>

<details>
<summary>How a reconnect works</summary>

- **A reconnect asks for no secret value.** `ksproxy reconnect`, which only you run, makes the running `start` run the inventory's credential command (`bash`, or of `secrets`) again, without the terminal (its input is not the terminal and its stderr is not shown). It reads the store again, and when the store is locked asks its passphrase in the terminal of `start`.
- **A browser login done again** is done by the running `start`: it listens on its own port of `127.0.0.1`, as at its begin, and gives the command only the login address, which the command prints and opens in your browser, with the opener started without the credential variables of the inventory. The code comes back to the listener of `start`; tokens stay in `start` and the store.
- **The control socket** carries no secret and no passphrase: the name of the target, a fixed wait message, the login address (no token, code or verifier; it holds the authorization server's address, the client id, the answer address, the scopes, the MCP server's address, the `state` and the PKCE challenge), an error line or the result line, and the end. The command prints and opens only an `http` or `https` address. The socket is private to your user (mode 0600, in a private folder), and the agent has no tool that reaches it; a program that runs as you can reach it, which is outside what ksproxy protects against.

</details>

<details>
<summary>More detail</summary>

- **What the agent receives is cleaned.** Every server text that ksproxy shortens (an error message, a link, a MIME type, a description) has the target's secrets hidden first (also their JSON-escaped forms, the base64 of basic auth, and each secret without the spaces and line ends at its ends), then is shortened. Nothing is dropped for being the start of a secret, since a server can repeat a guess of the agent and such a drop would tell whether the guess is right; an answer is cut only at its end, and the core then leaves out the end of it.

- **Exported tools** are limited and cleaned. A tool whose schema holds a hidden character in a key or in a value the server checks is not exported. Descriptions and answers come from the server and can try to steer the agent, as any output can. A secret in a schema is hidden also when the server wrote it as a number; a number shorter than 8 characters is matched only by its text, so `00000042` written as `42` shows.

- **The tool list comes only from the live session.** `ksproxy mcp` and the listener list the tools of `mcp-tools.json` only when its pid and start time are those of the live `session.json`, each project only its own. With `--all-projects` the list holds the tools of every running project, each from its own live session. A call of `TARGET__TOOL` becomes a call of `mcp_call` for a tool `start` exported, which `start` decides again by its rules, so the direct names widen nothing.

- **No request of the login follows a redirect,** and a login is kept for one project, one target and one `url`: a remembered login is never sent to another server. TLS stays your choice; a login address may be plain http, and on a host that is not this machine the login says in one line which of its addresses use plain http and that tokens travel without TLS (the line does not name the host).

</details>

<details>
<summary>The full text of the points above</summary>

- **Refused as the program:** `npm`, `pnpm`, `pnpx`, `yarn`, `bun`, `uv`, `deno`, `dnx`, `pixi`, `mise`, `corepack`, `python -m pipx` and `python -m uv`, because each can download and run a package in a way the check cannot read. This is the list of runners ksproxy knows: any other program is yours and is not checked. A package's dependencies are not pinned; `uvx --exclude-newer DATE` fixes them to a date.

- **Size limits:** a message and the list of tools are read up to 16 MiB each, and answers to a local server that does not read its input are dropped past 1 MiB. Calls to a remote server run at the same time, so many large answers at once still use memory in proportion. More in the fold of this section.

- **The server's stderr never reaches the agent or the audit log.** It can hold a token. Its last lines, cleaned and with secrets hidden, show only in the `start` terminal when a server fails or stops; the log gets a fixed text. ksproxy keeps the last 64 KiB of stderr; a cut piece of a secret is left out.

The login is refused when the authorization server's metadata does not list `S256`; the metadata must name the issuer the server named. It registers as a public client with no secret (a client secret it gives back is never kept or sent). The answer listener is on `127.0.0.1` only and open only while the login runs (at most 5 minutes of waiting); an answer with another `state` gets `400`, and `iss` is checked. The PKCE verifier goes to the token address only. The login address holds no token or secret, is never written to the audit log, and goes to `open` or `xdg-open` as one argument, without a shell, with none of the credential variables of your inventories. A remembered login is not used when the server names another authorization server.

- **Never replaced on its own.** When the server of a remote target refuses its token, basic login or browser login after the target opened, ksproxy by itself sends nothing more to that server or its token address, runs no credential command again, asks nothing, reads no store and opens no browser. It writes one `DOWN` line with a fixed reason and refuses every later call with a fixed text; neither holds a credential or a variable name.

- **A reconnect asks for no secret value.** `ksproxy reconnect`, which only you run, makes the running `start` look the credential up again. No secret and no passphrase crosses the control socket. It is private to your user (mode 0600, in a private folder) and the agent has no tool that reaches it; a program that runs as you can reach it, which is outside what ksproxy protects against. The command prints and opens only an `http` or `https` address.

</details>

<details>
<summary>Further points</summary>

- **You fix it.** Token or basic login: give the new value where it comes from, then run `ksproxy reconnect TARGET` (a value from a variable needs a stop and a new start of `ksproxy start`). Browser login: run `ksproxy reconnect TARGET`, and the running `start` logs in again through the browser.

</details>

## What local listed programs and `ksproxy doctor` change

**Who:** anyone with a local target that has `programs` and `paths` lists, and anyone who runs `ksproxy doctor`.

**Local listed programs:**

- **Trust.** The agent runs the programs you list, with any arguments, inside those paths, as you. This is trust in the agent with those programs inside those paths.
- **ksproxy runs only exactly listed bare names** found on a clean `PATH`, checks every path, and refuses a best-effort list of options that run code or reach outside the paths (`find -exec`, `tar -P`, and others). No program is refused for being listed.

> [!WARNING]
> A listed program that can run other code, reach the network, read other processes, use your saved logins or unpack archives (an interpreter, `ps`, `gh`, `aws`, `security`, `tar`) can act with your whole account. `ksproxy start` and `check` warn when you list one.

> [!WARNING]
> ksproxy does not stop an argument that is not a path (a program can create or read a file named by a search word in `cwd`), what a program opens by itself, a file the agent wrote and another program then reads as instructions, archive members (an unpacked archive can hold links that point anywhere, so a program that follows links can read any file of yours), or a secret in the output.

**`ksproxy doctor`:**

- **It opens every checked target with your credentials,** as `start` does, and runs one fixed read-only check of its kind (a connection, `GET /version`, `select 1`, `PING`, and so on). ksproxy fixes the check; it is not taken from the rules and not sent to the reviewer.
- **It does contact each target** and can show that a host or a credential exists. A project with a running session is reported and not opened.

- If `doctor` is killed first, the cluster proxies and ssh connections it left run until the next `doctor` or `start` stops them.

**Do:** know that a listed program that can run other code acts with your whole account; keep `paths` small.

<details>
<summary>The full text of the points above</summary>

- **What ksproxy does.** It runs only a program word that is exactly one of the listed bare names, found on a clean `PATH`; checks every path a command names (inside `cwd` and `paths`, not `protect`ed, not a secret-looking name, not ksproxy's files); refuses a best-effort list of options that run code or reach outside the paths (such as `find -exec`, `tar -P`, `tar -C`, `tar --to-command`, `cpio --insecure`, `sort --compress-program`, `split --filter`, an archive name with `:`, `unzip -:` and sed scripts with `e` or `w`); and checks every path of a reviewed command against `paths` too. No program is refused for being listed.

</details>

<details>
<summary>Further points</summary>

- **It changes nothing on a target,** uses a temporary socket folder that it removes, never writes `session.json`, the call socket or the audit log, and prints no secret value. If doctor is killed first, the cluster proxies and ssh connections left in that folder run until the next `doctor` or `start` stops them and removes it.

</details>

## What the network listener changes

**Who:** anyone who runs `ksproxy expose`. It serves the targets that you name over HTTP on loopback or private addresses of this machine, from the sessions that `ksproxy start` runs ([Network access](docs/NETWORK-ACCESS.md)).

> [!WARNING]
> **Every program that runs as you can open your session to the network, an agent with a shell too.** It can run `ksproxy expose` beside a session whose passwords you typed. It needs no password of its own. For an agent with a shell, add `ksproxy expose` to its deny rules ([Hardening the agent](#hardening-the-agent)).

> [!WARNING]
> **One global token opens every target that `expose` serves,** with the rules of each target, until it is revoked or replaced. It is not one token per device or per project, and one device cannot be revoked alone.

> [!WARNING]
> **A whole project includes what you add to it later.** `--all`, a project and a kind of a project serve a new target once `start` opened it. Name single targets when that is not what you want.

> [!WARNING]
> **Plain HTTP is the default.** Anyone who can record the traffic of that network can read the token and every answer, and use the token. With `--tls-cert` and `--tls-key` (your own certificate) the traffic is encrypted, and an address that records traffic can no longer read it. TLS does not say who holds the token: it still opens every served target, and a certificate the client does not check does not protect against a false server. Use TLS on a shared network.

> [!WARNING]
> **Private is about addresses, not about who is near.** A private address on a VPN or overlay interface reaches every peer of that network, and a link-local address on an interface such as `awdl0` or `llw0` on macOS can reach nearby Apple devices that are not on your network. Each can try the token: keep it secret and choose the listen addresses with care.

**What changes:**

- **Only what you name is served.** To a caller from the network, any other target does not exist: it is in no list, and a call to it gets the answer of an unknown name. Agents on this machine keep every target.
- **What an answer hides does not shrink:** the folders of `local` targets and the proxy addresses of clusters are taken out of an answer, of targets that are not served too.
- **Only the SHA-256 of the token is kept** (`listen/token.json`, mode 0600). It is shown once, only on a terminal, and never written to a file, the log or an error text. It expires after one year; a revoke counts at once.
- **Limits:** 10 wrong tokens in a minute block the address for a minute. Bodies over 256 KiB, more than 64 connections (16 from one address), a new call while 16 run, a request that does not arrive within 10 seconds and a connection idle for 60 seconds are refused or closed.
- **The TLS key file:** a `local` target whose folder holds the file of `--tls-key` is refused while `expose` runs.
- **A process of the same user** can revoke the token (which only takes access away), read `token.json` (a hash, no token), and replace it with the digest of a token it chose, as it can do anything the user can do. `expose` shows a new token only on a terminal. Such a process can also stop `expose` or `ksproxy start`, or read the files they keep.
- **The log:** `from` (address) and `client` (client name) are information, not proof. The client says its name itself, and a local process that talks to the call socket could write other values.
- **A call goes on** when its client leaves and counts toward the 16; a token file that cannot be read refuses every request.

**Do:** serve only what the other machine needs; keep the token secret; use TLS on a shared network; choose listen addresses with care.

<details>
<summary>The token file</summary>

The token file (mode 0600, folder mode 0700) keeps the dates it was made, expires (one year later) and was revoked, and the time and address of its last use. The token is compared as a digest in constant time, and the file is read on every request, so a revoke or a new token counts at once.

</details>

<details>
<summary>More detail</summary>

- **Same user, same rules.** `expose` runs as the user, like `ksproxy mcp`. It opens no target: brokered calls go to each session's call socket, and `ssh`, `kubectl` and `local` calls run in the `expose` process. Each call gets an environment without the credential variables of every inventory that `expose` serves. Every rule, refusal, review and limit applies unchanged.
- **Where the separation lies.** The passwords that you typed into `start` are in another process. A variable that is set in the shell of `expose` is in the memory of `expose`, but not in the environment of a call.
- **Checks and limits.** A request passes the address block, the `Origin` and `Host` checks and the token before its body is read.

</details>

## What the encrypted store changes

**Who:** anyone who lets ksproxy remember a secret, in the folder `vault` of the root state folder (see [docs/SECRETS.md](docs/SECRETS.md#the-store)).

**What changes:** values are encrypted with AES-256-GCM under a key of 32 random bytes, kept by the system keychain or locked with a passphrase (scrypt). The key reaches a keychain program on standard input only, never as an argument, and is never written in the clear.

- **It protects against** a copy of the disk, a backup, and a file read by another user or by a target given too wide a folder. With a passphrase it also protects against a program that runs as the owner while `start` is not running.

> [!WARNING]
> **It does not protect against:** with the keychain, a program that runs as the owner can ask the keychain for the key. With a passphrase, a program that runs as the owner while `start` runs can read the memory of `start`, as it can read the credentials it holds. Someone who can write the files of the store can put back an older copy of the file of a value, and ksproxy accepts it, as it opens with the same key. The length of a value can be guessed from the size of its file. The rule stays: the agent must not have a shell of the owner's user.

- **A forgotten passphrase cannot be recovered:** the owner removes the folder `vault` and remembers the values again.
- **A hint** (`ab***z`, or `***` under 12 characters) shows in the list and in `secrets set`, only on a terminal, and never in the audit log or the session folder, No MCP tool gives a hint to an agent. An agent with your shell can make a terminal of its own, and with a keychain store nothing asks you.

> [!WARNING]
> Three characters of a value are on the owner's screen, and the text of `set` goes to stderr, so `ksproxy secrets set NAME 2>FILE` writes the hint into FILE. Mind that before you share a screenshot, a file or the output.

> [!WARNING]
> **A value given on the command line** (`ksproxy secrets set NAME VALUE`) is in the shell history, and other programs on this machine can see it in the list of running programs while the command runs. This is a documented limit: leave `VALUE` out to type it hidden.

- **A command in the inventory** (a `bash` source, or one of `secrets`) runs as you, on your terminal. An AI agent can never make it run unless it can write the inventory file or the folders above it ([Inventory permissions](#inventory-permissions); an agent that runs as you can write a file you own). It gets no credential variables of any project or valid inventory file (if the projects folder cannot be listed, a variable that only other project files name is not kept from it), and its output is never shown. A keychain program gets none either, and not `NAME` in `secrets set NAME`; it has a ten-second limit.
- **A secret that is a file** (`kubeconfig`, `identityFile`, `clientConfig` from `secret`, `env` or `bash`) is written to disk while its target is open: a file of mode 0600 in `private/` of the session folder. A program that runs as you can read it then, and after a crash of `start` until the next `start` of the same project. ksproxy does not give the agent its path or content, but a tool of a local `mcp` server, or a rule that writes a path into ksproxy's folder, can read it ([files as secrets](docs/SECRETS.md#files-as-secrets)).
- **Prompts and the passphrase go to your terminal only,** never to the audit log, the session folder or the agent. After a stop of `start`, nothing is asked or remembered, and no command or keychain program starts.

**Do:** give the agent no shell of the owner's user; leave `VALUE` out of `secrets set`; use a passphrase to protect values while `start` is not running.

<details>
<summary>More on the hint</summary>

- **The hint of `ksproxy secrets`.** The list and the text of `ksproxy secrets set` show the first two characters and the last character of each remembered secret, such as `ab***z`, or only `***` for a value of fewer than 12 characters. It is made when shown and not stored. It never goes to the audit log or the session folder, and `ksproxy start` shows no hint. The list shows it only when its output is a terminal, and no MCP tool gives a hint to an agent; a program that runs the list without a terminal, as an agent's shell usually does, gets none. That is no protection: an agent with a shell of the owner's user can make a terminal of its own, and with a store in the keychain nothing asks the owner.

</details>

<details>
<summary>What a secrets command gets, and when a value is remembered</summary>

- **What it gets:** the environment of `start` without the credential variables of every project of that `start` and of every other valid inventory file (a file that cannot be read or is not valid is skipped), so it never gets another credential a valid inventory names; its output is never shown, not even in an error. A keychain program gets none of those variables either, in `start`, `doctor` and `ksproxy secrets`; in `ksproxy secrets set NAME` it does not get `NAME` either, even when no inventory names it. When the projects folder cannot be listed, the other project files cannot be found, so a variable only they name is not kept from a command or keychain program.
- **When a value is remembered.** A typed value is remembered only after its target opened, a reviewer's key at once. After a stop of `start` (such as Ctrl-C), or, with several projects, as soon as one project begins to end on its own (with `--all-projects`, only a project that opened a target), nothing is asked or remembered in any project, no store is made, and no command or keychain program starts. A running command is stopped; a running keychain program is left to end (ten-second limit) and its answer is dropped. The question, the passphrase and the line `remembered NAME` go to the owner's terminal only, never to the audit log, the session folder or the agent.

</details>

<details>
<summary>The full text of the points above</summary>

**What changes:** each value is encrypted with AES-256-GCM under a key of 32 random bytes. The system keychain (`security` on macOS, `secret-tool` on Linux with a session bus) keeps that key, or a passphrase locks it through scrypt. The key reaches a keychain program on its standard input only, never as an argument, and neither the key nor the passphrase is ever written in the clear.

- **The hint of `ksproxy secrets`** (the list and the text of `set`) shows the first two characters and the last character of a remembered secret (only when the output is a terminal, made when shown and not stored), such as `ab***z`, or only `***` for a value of fewer than 12 characters. It never goes to the audit log or the session folder, and `ksproxy start` shows no hint. No MCP tool gives a hint to an agent. That is no protection against an agent with a shell of the owner's user, which can make a terminal of its own, and with a store in the keychain nothing asks the owner. More below.

- **A command in the inventory** runs as the owner, at `start`, `doctor` and `ksproxy portforward`, on the owner's terminal: a `bash` source, and a command of `secrets` (old fields only) when its variable is not set. An AI agent can never make it run: it cannot name a command in a call, and it cannot change the inventory when it cannot write the file and the folders above it (see [Inventory permissions](#inventory-permissions); an agent that runs as you can write a file you own). It runs on the owner's terminal, so a password manager can ask there. It never gets the credential variables of every project of that `start` or of any other valid inventory file (a file that cannot be read or is not valid is skipped, and when the projects folder cannot be listed a variable that only other projects name is not kept from it, nor from a keychain program), and its output is never shown, not even in an error. A keychain program gets none of those variables either, and in `ksproxy secrets set NAME` not `NAME` either; it has a ten-second limit.

- **A typed value is remembered only after its target opened,** a reviewer's key at once. After a stop of `start`, nothing is asked or remembered, and no command or keychain program starts. The question, the passphrase and the line `remembered NAME` go to the owner's terminal only, never to the audit log, the session folder or the agent. More below.

</details>

## What one MCP entry for every project changes

**Who:** anyone who runs `ksproxy mcp --all-projects`, which serves every running project (see [docs/PROJECTS.md](docs/PROJECTS.md#one-mcp-entry-for-every-project)).

> [!WARNING]
> **The agent is offered every project that runs,** and no setting hides one. The rules, review, limits and log of each target stay those of its project, and a call uses the environment of its one project. For an agent that must not be offered a project, use an entry with `--project NAME`.

> [!WARNING]
> **An approval by tool name covers every running project,** also projects you start or create later. When you tell the client to always allow a tool, such as `kubectl`, Claude Code keeps the approval by the name of the entry and tool (`mcp__ksproxy__kubectl`), and it cannot be limited to one target. An approval you gave to an older entry named `ksproxy` also counts for the new one. Check your rules with `/permissions` and remove those that must not cover every project.

**What changes:**

- **When the MCP server stops** (a signal, or the client is gone), waiting calls are dropped. A call that already runs is not always stopped:
  - `ssh`, `kubernetes` or `local` target: the call runs in the MCP server, which kills the process group of its program. A program that moved itself to its own session goes on. For `ssh`, only the local program is certainly gone: the command on the server can go on.
  - Any other kind (databases, queues, HTTP APIs, `command`, `sqlite`, `mcp`): the call runs in `ksproxy start` and goes on until it ends or reaches its time limit; `start` writes its end in the log.
  - A client that was killed may first only end the input. Then a running call goes on to its own time limit, at most 600 seconds, as with every entry.

- The extra CA files of a project that did not open stay trusted in that `start`.

**Do:** use `--project NAME` for an agent that must see one project only.

<details>
<summary>Further points</summary>

- **Extra CA files of a project that did not open stay trusted** in that `start`: a project that has targets adds its `extraCaFiles` also when nothing was picked for it or none of its targets opened. A project skipped because it runs adds none.

</details>

## What the web page changes

**Who:** anyone who runs `ksproxy start --view` (see [docs/WEB-PAGE.md](docs/WEB-PAGE.md)). The page only shows and copies: it has no button that acts and no tool for an agent. It runs in a process of its own that `start` begins and ends. Nothing on it widens access, and it cannot change anything.

> [!WARNING]
> **An agent with your shell** can read the log files anyway.

**What changes:**

- **Where the key shows:** in your terminal (the line `Web page:` on standard error) and in your browser history. A program that may read your terminal sees it too. ksproxy starts no browser and no helper with the address, so the key is not in a list of processes through ksproxy.
- **Other sites** get 403 (`Origin`) and non-GET requests get 405, except `POST /api/test` (it must carry an `Origin` of the page, the key and JSON, at most 4 KB). The page listens on `127.0.0.1` only, the `Host` must be `127.0.0.1` or `localhost`, and its key is new for each start.
- **The test route only reads:** it never writes an audit entry, runs a program, asks the reviewer or changes a rule (one test at a time, at most 5 a second). It can show whether a path exists, which the agent already learns through its own calls.
- **The text of an agent is only text.** A command, name or reason in the log can hold HTML. The page never parses it, and its security headers forbid any other script, style or connection.
- **Full paths** never go to the log, the agent or any file. The page holds the absolute path of `node` and of the `ksproxy` script; the `paths` line goes in the first picture to every tab behind the key, and the browser keeps it. More below.

> [!WARNING]
> **The permission switch** limits the page to reading the named folders, but it follows a symlink placed inside an allowed folder: do not let an agent put a symlink in your session, log or inventory folders. A program of your user can still signal the page.

- **A stopped page:** when `start` dies, also by `kill -9`, the page ends by itself. Only a page stopped with `SIGSTOP` at that moment outlives `start`; it holds no secret.
- **What never leaves:** the value of a secret, and the host, port, address, URL, user, database, folder, file, program, tunnel or jump of a target. Some log lines (`WARN`, `SKIPPED`, `DOWN`) can still name a host or a file, as in `ksproxy log`; that is accepted in the log table (Overview, Logs, a target), with its Command column, and nowhere else.

**Do:** keep the key to yourself; do not put a host in a description if the page is shown to others; let no agent put a symlink in your session, log or inventory folders.

<details>
<summary>Full paths on the web page</summary>

- **Full paths.** The page holds the absolute path of `node` and of the `ksproxy` script (`process.execPath` and `bin/ksproxy.js`), so the command you copy needs no `PATH`. The `paths` line goes in the first picture to every tab behind the key, and the browser keeps it; only the showing of paths on the Agents screen depends on the toggle **Full paths**. They never go to the log, the agent or any file.

</details>

<details>
<summary>A page that is stopped</summary>

- **A page that is stopped.** When `start` dies, also by `kill -9`, the page ends by itself, since its end of the pipe closes. Only a page stopped with `SIGSTOP` at that moment outlives `start`. It holds no secret and ends when it runs again.

</details>

<details>
<summary>The test route</summary>

`POST /api/test` asks `start` how a target's rules decide an input, decides a log line again, or makes examples from the rules. `start` takes exactly one shape of line from the page and drops any other, decides with the kind's own code as a call would be decided, and answers with the verdict, the rule, the reason and the places that decided. A slow regex rule can hold `start` for its time limits only. A reason that holds a value of the target the page never shows is replaced by a fixed text.

</details>

<details>
<summary>More detail</summary>

- **The key.** The page listens on `127.0.0.1` only, and its data needs a key that is new for each start. The key stands after `#` in the address, so the browser does not send it in a request. The page takes it from the address bar at once and keeps it for its tab. It is in no cookie, and it ends with the start.

- **Two cookies,** same site only (`SameSite=Strict`), one year, never read by ksproxy: `ksproxy-theme` (`light` or `dark`) and `ksproxy-panels` (the names of the panels you folded and a short hash of each folded project name).

- **What may leave the process:** names and states of projects and targets; descriptions (as the owner wrote them: a host written in a description shows on the page); the settings and rules of the lists in `src/web/fields.js` (in the JSON view of a target, the entry as written with every value outside that list replaced by `[hidden]` before it leaves the process); log lines after the text of an `OPENING` line (which holds the host and the route) is taken out; the names of secrets with their source and date.

</details>

<details>
<summary>The full text of the points above</summary>

- **Other web pages.** A request needs the right `Host` (`127.0.0.1` or `localhost` with the port); an `Origin` of another site gets 403. A method other than GET gets 405, except POST on `/api/test`, which must carry an `Origin` of the page, the key, `Content-Type: application/json` and at most 4 KB.

- **The test route only reads.** `POST /api/test` (see [The test route](docs/WEB-PAGE.md#the-test-route)) never writes an audit entry, runs a program, asks the reviewer or changes a rule. One test runs at a time, at most 5 a second. It is an existence oracle for paths (a local or kubernetes rule checks files) that the agent already has through its own calls. A reason that holds a value of the target the page never shows is replaced by a fixed text. Details in the fold of this section.

**The permission switch.** The page runs with Node's permission switch: it reads only the named folders and cannot write a file or start a program. The switch follows a symlink placed inside an allowed folder, so do not let an agent put a symlink in the folders of your sessions, logs or inventories. It does not stop signals: a program of your user can still signal the page, and the page can signal a process id (signal 0 is how it sees whether a session lives).

</details>

## What a portforward through a cluster changes

**Who:** anyone whose service target, or a port for yourself, reaches its service through a Kubernetes cluster, with an entry of the list `kubernetes` of the section `portforwards` (see [docs/TUNNELS.md](docs/PORTFORWARDS.md#in-short)). The entry goes through a kubernetes target of the file (`"target": "NAME"`) or a cluster of its own (`"kubeconfig"`, and an optional `tunnel`).

> [!WARNING]
> **A moved service can give the password to a pod of the agent.** The traffic goes to the pod the service names. An agent that may change the service can point it at a pod of its own, and that pod gets what the client sends, the password too. Check the certificate of the service (`"tls": "verify"` for postgres, `tls` for redis, an `https` URL for http, elasticsearch and rabbitmq; a mysql target never silences the warning), or give the cluster only read rules.

> [!WARNING]
> **Read rules bind only an agent without a shell.** An agent with a shell can send any call to the API server through the kubectl proxy of its own cluster target, so with such an agent only the certificate check keeps the password from a moved service.

> [!WARNING]
> **A `localPort` is open to every program on this machine,** with no gate, rule or log, also for an agent with a shell. Do not give one to a service without a login of its own (Redis without a password, a database with `trust`) while an agent runs here, nor to one whose login is a browser cookie or that does not check `Host`: a web page in your browser can reach `127.0.0.1:PORT`.

**What changes:**

- **Who can read the traffic.** It passes the API server and the kubelet, so a target that does not check the certificate gets the `NO_CERTIFICATE` warning, as a target behind a server does. TLS stays your choice. With an ssh route, every server on it can read and change the traffic ([docs/TUNNELS.md](docs/TUNNELS.md#who-can-read-the-traffic)).
- **The second proxy is narrow:** a socket file in a private folder, `KUBERC` off, `POST`, `PUT`, `PATCH` and `DELETE` refused, and `port-forward` stays refused for the agent. The agent never reaches it.
- **The cluster login can do more than the route needs.** The second proxy limits paths, not the login. The rights of the kubeconfig stay the boundary: give it the role in [docs/kinds/kubernetes.md](docs/kinds/kubernetes.md#the-role-that-the-forwards-need) and nothing wider than you accept.
- **An open stream outlives the token.** It keeps working after the login token ends; new streams then fail.
- **The agent learns nothing of the route from ksproxy.** The rows never show the host, jumps, identity file, options or `to`; failed routes give fixed texts. Only `session.json` and the `target_opening` entry hold the host, port, user and database, and what ssh itself writes can name the host.

- A cluster of its own gets no moved-service warning; its login is the boundary. Kubeconfigs are compared by path, so another file name for the same API server is not found.

**Do:** check the service certificate; give the cluster only read rules and the role the forwards need; give no `localPort` to a service without its own login.

<details>
<summary>A cluster that only you use</summary>

- **A cluster that only you use.** A cluster of its own, and a kubernetes target that is not picked, open for the port forwards only. They give the agent no proxy, `proxyPort`, kubeconfig, tool, line in AGENT.md, entry in `list_targets` or record it can read. Their kubeconfig, and the identity file and known hosts files of their tunnel, are kept from the local targets of this project and of every other project, also when the other inventory file is not valid. Their ports count as used for every other project. A cluster of its own has no rules, so it gets no warning about a moved service; its login is the boundary. A kubernetes target that is not picked is still reached through a picked target on the same kubeconfig file: then the next warning comes.

</details>

<details>
<summary>The start warning</summary>

- **When `ksproxy start` warns.** For a target through a cluster that does not check the service certificate, and for a port for yourself through a cluster, when a picked kubernetes target on that cluster's kubeconfig file (the cluster itself or another target on the same file) lets an agent do more than read (a verb that is not one of `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events` and `cluster-info`, any `regex(...)` rule, or `"allow": "any"`) or has a reviewer: `the rules of k8s-dev let an agent move the service of portforward NAME to a pod of its own, which then gets the password`. `ksproxy check` of such a target gives the same warning, for every kubernetes target of the file. Files are compared by path: a kubeconfig of another name for the same API server is not found.

</details>

<details>
<summary>Where the route can still show</summary>

The rows, the log, doctor, check and list of ksproxy show the name and the description of a port forward, never its server, its kubeconfig or its route, and its `to` only as the address of a target that uses it, in the `OPENING` entry of the log and in `session.json`: ksproxy writes `<hidden>` in place of a host, an address or a path in the reason of a failed route. `list_targets` shows of a target only its kind, name, description, state, rules and limits (and the tools of an `mcp` target), never a host, port, database, user or URL. Only the session files (`session.json`) and the `target_opening` entry of the log file hold what a target with that host and port would show (for postgres and mysql the host, port, database and user, for http the `baseUrl`; for postgres, mysql and redis the host and port come from `to`). What ssh itself writes to the terminal of `ksproxy start`, `ksproxy doctor` and `ksproxy portforward` stays as ssh wrote it and can name the host: with a wrong host, ssh writes its own line (`ssh: Could not resolve hostname ...`) above the rows of ksproxy.

</details>

<details>
<summary>The paths of the second proxy</summary>

Its `--accept-paths` let through only, for a service entry, a GET of the service, the list of the pods of its namespace and the port-forward of a pod of that namespace, and, for a pod entry, a GET of that pod and its port-forward (no pod list).

</details>

<details>
<summary>More detail</summary>

- **A cluster that only you use** (a cluster of its own, and a kubernetes target that is not picked) opens for the port forwards only and gives the agent no proxy, tool, entry in `list_targets` or record it can read. It has no rules, so it gets no warning about a moved service; its login is the boundary. A kubernetes target that is not picked is still reached through a picked target on the same kubeconfig file. Their kubeconfig, and the identity and known hosts files of their tunnel, are kept from the local targets of every project. Details in the fold of this section.

- **`ksproxy start` warns** for a target through a cluster that does not check the service certificate, and for a port for yourself through a cluster, when a picked kubernetes target on that cluster's kubeconfig lets an agent do more than read (any verb outside `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events` and `cluster-info`, any `regex(...)` rule, or `"allow": "any"`) or has a reviewer. Files are compared by path: a kubeconfig of another name for the same API server is not found. `ksproxy check` gives the same warning for every kubernetes target of the file. The exact text is below.

</details>

<details>
<summary>The full text of the points above</summary>

- **The second proxy is narrow.** The streams go through a second `kubectl proxy`, not the agent's, on a socket file in the private socket folder of the session (no port), with `KUBERC` off. `POST`, `PUT`, `PATCH` and `DELETE` are refused. The agent never reaches it, its own proxy is unchanged, and `port-forward` stays refused for the agent. A process that runs as the same user is outside what ksproxy protects against ([What is not in scope](#what-is-not-in-scope)). Its allowed paths are in the details below.

- **The agent learns nothing of the route from ksproxy** (what ssh itself writes can still name the host, and `session.json` and the `target_opening` entry hold the host, port, user and database; see the details below). The table of `start` does not show the `to` of a port forward or the host, port, user, database or URL of a target. The reasons of a failed route are fixed texts, never the text of the cluster. The rows of ksproxy never show the route: not the ssh host, the jumps, the identity file or the options, and, through a cluster, nothing of the place beyond what the target shows.

</details>

<details>
<summary>More of the points above</summary>

**A `localPort` is open to every program on this machine.** A port forward with a `localPort` listens on `127.0.0.1` with no gate, no rule and no log of what is sent, also for an agent with a shell. Do not give a `localPort` to a service without a login of its own, such as Redis without a password or a database with `trust`, while an agent runs on this machine. A web page in your browser can send requests to `127.0.0.1:PORT` too, so a service whose login is a browser cookie, or that does not check the `Host` header, should not get one either ([docs/TUNNELS.md](docs/PORTFORWARDS.md#a-port-for-yourself-localport)).

</details>

## What `ksproxy portforward` changes

**Who:** anyone who runs `ksproxy portforward`, which opens your ports for yourself without `ksproxy start` (see [docs/TUNNELS.md](docs/PORTFORWARDS.md#ksproxy-portforward-your-ports-without-a-start)).

> [!WARNING]
> **The check for a terminal is no wall.** Its input must be a terminal, also with names or `--all`. A program can make a terminal, so an agent with a shell of the user who runs ksproxy could open the ports, as it could run `ksproxy start`. The check only keeps a program from running it by mistake. The agent must not have such a shell ([Hardening the agent](#hardening-the-agent)).

> [!WARNING]
> **Its ports are open to every program on this machine,** as a `localPort` of `start` is (see the section above).

- A process that runs as you can reach its state folder (mode 0700). Nothing of what is sent is logged.

<details>
<summary>More detail</summary>

- **Nothing for an agent.** It writes no `session.json`, AGENT.md, call socket or control socket, and starts no proxy of an agent. No tool and no `list_targets` names its ports, and a running `start` does not change. Each cluster opens for the port forwards only, as a kubernetes target `start` did not pick. What an agent gets back from a command does not change.

- **Its state folder.** Each project of a run gets a temporary folder in the state folder, `f-` and six random characters, private to your user (mode 0700), with the sockets and pid files of its routes. A process that runs as you can reach them, as it can reach those of `start`. The run removes it at its end. What a killed run left is stopped and removed by the next `portforward`, `start` or `doctor`, only once the process that made it is gone.

- **Credentials.** Every command that opens a route, ssh and kubectl, gets the environment without the credential variables of every valid inventory file, as in `start`.

- **The access log** of each project gets an entry when a port opens and one when it closes, with the name of the port and the pid of the run. Nothing of what is sent is logged, and there is no entry for each connection.

</details>

## What a saved ssh password changes

**Who:** anyone who uses `credentials.password` of an ssh server, or the old field `passwordEnv` (see [docs/kinds/ssh.md](docs/kinds/ssh.md#a-saved-password)), for a server where you cannot install a key.

> [!TIP]
> A key is still the better way: a password can be typed into a wrong place and guessed, a key cannot.

- **The password is in the memory of `ksproxy start` while it runs,** as every credential it holds. It is not an argument, a variable of `ssh`, a file, a line of a log or an error text, and the agent never sees it.
- **Only the final server gets it,** after `ssh` checked its host key, through a private socket. A jump, a `ProxyJump` and every other question never get it.
- **`StrictHostKeyChecking`** in `options` may only be `yes`, `true` or `ask` with a saved password. Your own `~/.ssh/config` can still set a weaker value: ksproxy does not read that file.
- **A refused value is sent once** per server in one `start` of one project (separate `start --project` runs, `doctor` and `portforward` each may send it once), so a wrong password does not lock the account.
- **Enter alone at a question that does not look like a password question** (such as `LDAP Password:` of a jump, or a prompt in another language) sends an empty answer to that question: this is the owner's decision, and it is kept. The saved password itself is never sent empty.
- **Another process of the same user can read the login token** during a login; it is worth nothing after it, and that process is already out of scope.

> [!IMPORTANT]
> **No empty saved password is sent.** When the helper cannot answer, the asking `ssh` is ended.
>
> **A program of your own in place of `ssh`** (`KSPROXY_SSH`) must `exec` the real `ssh`. The kill of the asking `ssh` relies on `ps` showing `ssh` in its command line, so a wrapper that does not `exec` cannot be relied on. Otherwise the helper does not know the `ssh` that asks: the value is not given, the question is asked in your terminal, and a reconnect fails.

- The same server under another host alias, or with an explicit `Port`, counts as another server for the send-once limit.
- With a store in the keychain a program that runs as you can read the saved value.

**Do:** prefer a key; keep `StrictHostKeyChecking` at `yes`, `true` or `ask`; `exec` the real `ssh` in a `KSPROXY_SSH` wrapper.

<details>
<summary>The full text of the points above</summary>

- **Only the server itself gets it, after `ssh` checked its host key.** `start` gives the value to the one `ssh` it started for that server, through a private socket, and only when that `ssh` asks the password question. A jump, the `ssh` that a `ProxyJump` starts, a question that only looks like a password question and every other question (an unknown host key, a one-time code, a passphrase) never get it: they are asked in your terminal, hidden, or end the login.

- **During a login another process of the same user can read the token** that ties a question to that login. Such a process is out of scope already ([What is not in scope](#what-is-not-in-scope)): it can read the memory of `start` and the files of the same user. The token is not the password, belongs to one login and is worth nothing after it.

</details>

<details>
<summary>More of the points above</summary>

- **A refused value is sent once** to a server in one `start` of one project, so a wrong password does not lock the account. Separate `start --project` runs, `ksproxy doctor` and `ksproxy portforward` each may send it once. The same server under another host alias, or with an explicit `Port`, counts as another server.

</details>

<details>
<summary>Further points</summary>

- **No empty saved password is sent.** When the helper cannot answer, the asking `ssh` is ended.

- **A key and no value.** With an `identityFile` and no value found where nothing can ask, `start` tries the key alone: `ssh` runs with `BatchMode=yes`, with no helper and no password, so none can be sent, empty or not. A refused key fails the target with a text that names the secret or variable, never a value.

- **With a store in the keychain** a program that runs as you can ask the keychain for the key and read the remembered value, as for every secret ([What the encrypted store changes](#what-the-encrypted-store-changes)).

</details>

## What the program file changes

The program file of a release is Node.js's own program with ksproxy inside ([docs/INSTALL.md](docs/INSTALL.md)). Rules, secrets and logs are the same as with npm.

- **It holds its own Node.js.** A security fix of Node.js reaches you only with a new ksproxy release. Update by running the install line again.
- **The download.** `install.sh` checks the file against `SHA256SUMS` of the same release. That finds a broken download, not a replaced release. The file carries no signature of ksproxy; on macOS it is signed ad hoc and not notarized.
- **Variables.** `NODE_OPTIONS` reaches the file as it reaches `node`. ksproxy starts its own page process and ssh password helper with `KSPROXY_PART`, and takes it out before any other program starts.

## Inventory permissions

**Who:** everyone. The inventory decides what ksproxy runs: which commands, hosts and rules. An agent that can change the file can change the rules before your next `ksproxy start`. So ksproxy looks at who can change the inventory before it opens anything, as `ssh` does with its key files (`StrictModes`).

**The rule.** The inventory file (`inventory.json`, or `projects/NAME.json` for a project) and every folder above it must belong to the user who runs ksproxy or to root, and others must not write them. The group must not write them either, with these exceptions:

- **Your private group:** a file or folder you own may be group-writable when its group is your own private group (your primary group, with no other member or user).
- **Local files only:** users and groups must come from local files, or the group does not count.
- **macOS:** the group `staff` lists root and every user, so a group-writable file there is refused.
- **A sticky folder:** a folder others may write is accepted above the file when root owns it and it has the sticky bit, as `/tmp` has: no other user can rename or replace what is not theirs there. The file itself has no exception.
- **Links:** the path as you gave it and its real path are checked, and the links on the way. The owner of a link must be you or root, and the path it names is checked too.

**When it fails,** `start`, `doctor`, `portforward`, `secrets` and `reconnect` stop before they run a secret command or open anything. The message names each file or folder, why, and the fix, such as `chmod g-w /home/alice/.config/ksproxy`.

- With every project, every project file is checked first, and one bad file refuses the whole start.
- `doctor` says it as a `FAIL` line, opens no target and exits with a code that is not 0.
- A file that is not there is not checked: `ksproxy init` makes it, and the usual "inventory not found" stays.
- `list`, `check` and `mcp` do not check: they open nothing and run no program of the inventory, and an agent that can run them can read the file anyway.

**Files the inventory names** (`extraCaFiles` and known hosts files) are held to the same rule, since a CA that others can change could make every TLS target trust their key.

> [!WARNING]
> Not checked: the key files of ssh (`ssh` refuses a key that others can read), kubeconfig files, sqlite database files and the programs that `command` and local `mcp` targets run. Keep those where only you can write.

**The warning:** when you can change the inventory, `start` and `doctor` say one `WARN` line. A file under `~/.config/ksproxy` always gets it. To get rid of it, make the inventory need sudo.

### Make the inventory need sudo

Inside your home the folders above the file are yours, so the only way is a config folder outside your home that root owns, set with `KSPROXY_CONFIG_DIR`.

1. Make the folder and copy the file. On Linux:

   ```
   sudo install -d -m 755 -o root -g root /etc/ksproxy
   sudo install -m 644 -o root -g root ~/.config/ksproxy/inventory.json /etc/ksproxy/inventory.json
   export KSPROXY_CONFIG_DIR=/etc/ksproxy
   ```

   On macOS:

   ```
   sudo install -d -m 755 -o root -g wheel /usr/local/etc/ksproxy
   sudo install -m 644 -o root -g wheel ~/.config/ksproxy/inventory.json /usr/local/etc/ksproxy/inventory.json
   export KSPROXY_CONFIG_DIR=/usr/local/etc/ksproxy
   ```

2. Put the `export` line in your shell profile, and set the same variable for the entry of your agent client that runs `ksproxy mcp`, which reads the inventory too.
3. Put project files in `projects/` below the same folder, made the same way.
4. To change the inventory, use `sudoedit` on the file (for example `sudoedit /etc/ksproxy/inventory.json`).

> [!WARNING]
> Never use `sudo ksproxy` to change the inventory: with sudo the home folder is root's, so ksproxy would use another config folder and another store. `ksproxy init` cannot write there and says so; write the first file with `sudo`.

- **Modes:** `644` lets every user of the machine read your target names, hosts and rules (never a secret). `640` with a group only you are in keeps others out.

> [!WARNING]
> **What it does not do.** It keeps the inventory only as long as everything that leads to it needs sudo too. An agent that can write your shell profile, or the entry of your client that runs `ksproxy mcp`, can point `KSPROXY_CONFIG_DIR` at a folder it made; one that can put its own `ksproxy` first in your `PATH`, or change an installed ksproxy that your user owns (an npm prefix in your home, `nvm`), removes the check. Any folder the agent makes is yours: the sign is the `WARN` line coming back. An agent that has a shell of yours is still outside what ksproxy protects ([What is not in scope](#what-is-not-in-scope)): it can read what a running `start` holds, and run its own `ksproxy` with another `KSPROXY_CONFIG_DIR` and an inventory it wrote itself.

- **Limits of the check:** it and the read of the file are two steps (a small race on a link another user can change). ACLs are not read: on macOS `chmod +a`, and on Linux a named user shows only as the group bit.

- A known hosts value that holds `%` or is not an absolute path is not checked.
- On macOS `640` with `staff` equals `644` for every local user. On Linux make a group that only you are in (`sudo groupadd ksproxy`, `sudo usermod -aG ksproxy alice`, `sudo chgrp ksproxy /etc/ksproxy /etc/ksproxy/inventory.json`, `sudo chmod 750 /etc/ksproxy`, `sudo chmod 640 /etc/ksproxy/inventory.json`).
- Homebrew's `/usr/local/etc` is refused when your user or `admin` can write it; use a root-owned folder such as `/Library/ksproxy`.

<details>
<summary>The full text of the points above</summary>

- **Local files only.** Users and groups must come from the local files only (`/etc/nsswitch.conf` names only `files`, `compat` or `systemd`), since a group from LDAP or sssd could hold another user and is not in the files. If `/etc/passwd`, `/etc/group` or `/etc/nsswitch.conf` cannot be read, if a gid is listed twice, or if a file has a `+` or `-` line, the group does not count.

**When it fails.** `ksproxy start` (one project, a list, `--all-projects`, `--view`), `doctor`, `portforward`, `secrets` and `reconnect` stop before they run a secret command, ask the keychain, open a tunnel or listen. The message names each file or folder that fails, why (owned by another user, writable by its group, writable by others) and the command that fixes it, for example `chmod g-w /home/alice/.config/ksproxy` (with `sudo` when someone else owns it).

**Files the inventory names.** The extra CA files (`extraCaFiles`) and the known hosts files named by the options of ssh targets, tunnels and port forwards are held to the same rule when `start`, `doctor` and `portforward` use them: a CA that others can change could make every TLS target trust a key of theirs. A file that is not there yet is held to the rule through the nearest folder above it that is there (with no sticky exemption, since anyone can make a new name in `/tmp`). The message names the file or folder and says nothing of a `WARN`. A known hosts value that holds `%` or is not an absolute path (after `~`) is not checked.

**The warning.** When the user who runs ksproxy can change the inventory, `start` and `doctor` say one `WARN` line, once per command: an agent that runs as you could change the rules before your next start. You can change it when you own the file, or a folder above it (you can then rename or replace the file). So a file under `~/.config/ksproxy` always gets the line, since `~/.config` is yours; as root the line is always said. It is not an error. `portforward`, `secrets` and `reconnect` do not say it. To get rid of it, make the inventory need sudo.

- **Modes.** You read the file, so it needs a read bit for you. `644` lets every user of the machine read it, and so see your target names, hosts and rules (never a secret: the inventory names variables, it holds no values). `640` with a group keeps others out. On Linux make a group that only you are in: `sudo groupadd ksproxy`, `sudo usermod -aG ksproxy alice` (it counts after you log in again), `sudo chgrp ksproxy /etc/ksproxy /etc/ksproxy/inventory.json`, `sudo chmod 750 /etc/ksproxy` and `sudo chmod 640 /etc/ksproxy/inventory.json`. On macOS the group `staff` holds every local user, so `640` with `staff` equals `644` for them; `admin` holds only administrators.

- **Parent folders** must pass the rule too. `/etc` on Linux and `/usr/local/etc` on a macOS where Homebrew did not change them pass. On an Intel Mac that uses Homebrew in `/usr/local`, Homebrew often makes `/usr/local/etc` writable by your user and the group `admin`: ksproxy refuses it and names it. Use another folder that root owns, such as `/Library/ksproxy`, rather than changing Homebrew's folders.

</details>

<details>
<summary>More of the points above</summary>

- **Links:** both the path as you gave it and its real path are checked, and so are the links on the way (on macOS `/var` and `/tmp` are links to `/private/...`). The owner of a link must be you or root, and the path it names is checked too, with the folder of each link in a chain.

- **Limits of the check.** The check and the read of the file are two steps, so a link that another user can still change between them is a small race; the rule on links keeps that to users who may write a folder on the path. Access control lists are not read: on macOS an ACL (`chmod +a`) that lets another user write is not seen, and on Linux a named user in an ACL shows only as the group bit, which a file of yours in your private group may have.

- **Your private group:** a file or folder you own may be group-writable when its group is your own private group, as Debian and Ubuntu give each user: your primary group (`id -g`), named like you in `/etc/group`, with no other member there and no other user in `/etc/passwd` with it as primary group.

</details>

<details>
<summary>Further points</summary>

- **Parent folders** must pass the rule too. On an Intel Mac with Homebrew in `/usr/local`, use another folder that root owns, such as `/Library/ksproxy`.

- **What it does.** An agent that runs as you, has no sudo and is not told otherwise can no longer change the files that your `start` reads from that folder. A deny rule for edits of the config folder in your agent client helps while the folder is still yours: `Edit(~/.config/ksproxy/**)` is in the example of [Hardening the agent](#hardening-the-agent). For a folder of root it adds nothing.

</details>

## What is not in scope

**Who:** everyone. These are documented limits, not vulnerabilities. Each says what ksproxy does not protect against.

> [!WARNING]
> **The allowlist binds only the MCP path.** An agent that also has an unrestricted local shell can use the sockets and proxy ports directly, or edit the session files, and the inventory too unless it needs sudo to change ([Inventory permissions](#inventory-permissions)).

> [!WARNING]
> **A process that runs as the same user** and can inspect processes or read the user's files can read the credentials `ksproxy start` holds: the environment `start` was started with stays visible to it (`ps -E`, `/proc/<pid>/environ`), exactly as the user's private keys and cluster configuration are. ksproxy keeps the Node inspector closed on `SIGUSR1` (Node runs with `--disable-sigusr1`, and the process also ignores the signal), which removes only the route through a debugger. The agent must therefore run without a shell of that user, inside a sandbox, or under another user.

> [!WARNING]
> **A project is not a wall between agents of the same user.** It decides what each agent is offered, not what a process of that user can reach: any process of the user can run `ksproxy mcp --project NAME` or `--all-projects` for any project, and can read the state and configuration folders of every project.

**Rules and programs:**

- A rule is only as safe as the program it allows: `find`, `awk`, `vim`, `less` and `sudo` can run other commands.
- The options refused for listed programs, and the list of programs that can act as you, are a best effort. A listed program can do more than its arguments say, and one that can act as you gives the agent your whole account.
- Command output is returned as-is. Replacing local paths and proxy addresses in it is not redaction; removing ports and paths is cosmetic, since an agent with a local shell can find them anyway.
- The remote user's permissions and Kubernetes RBAC remain the boundary. Workloads the identity may create or change, such as a Pod that mounts a Secret or a service-account token, are not inspected.
- `"allow": "any"` on an ssh target sends the command as written.
- Rules do not understand what a request does. They match the words of a request, statement or command, so a search body, a filter or a SQL function not on a fixed list is allowed when a rule matches.
- A `regex(...)` rule that can be very slow is only warned about, at `ksproxy start` and `check`. It still runs, but every match stops after 100 ms and then counts as no match, so a slow rule refuses a call instead of stopping `start`.
- The secret checks of a local target look at arguments and names only. A program that reads files by itself, or a secret under an ordinary name, is not covered.
- Model review judges the words of a command, not what it does. An agent can word a harmful command so that it reads as harmless.
- The rights of the database or service account are the real boundary. The fixed refusals and the read-only settings of the service kinds are a second lock.
- Secrets that a service returns in its own output, such as a password stored in a table, reach the agent as they are. Only the credentials that ksproxy holds are hidden.

**State folder and processes:**

- A program that can write to ksproxy's state folder can impersonate the review service, as it can edit the session files there.
- `logs/rules.jsonl` is only shown, never used to decide a call.
- A session file edited by hand can raise an output limit, but never past 4 MiB per stream.
- A reviewer on `localhost` is whatever program listens on that port. If your model server is not running, another local program can answer in its place and receives the key if `credentials.apiKey` (old: `keyEnv`) is set.
- Connections and proxies can outlive a process killed with SIGKILL until the next `ksproxy start`.

**ssh:**

- `identityFile` and `options` are written by you, never by the agent; only listed ssh settings are accepted. A known hosts file whose path holds `%`, or is not absolute, is not protected.
- The field `init` comes from the inventory only, never from the agent. When it makes the commands run as root, the rules are the only fence.

**Tunnels:**

> [!WARNING]
> **A `tunnel` on a `postgres`, `mysql` or `mongodb` target opens a port on `127.0.0.1`.** Any process of this user, and any other user of this machine, can connect while it accepts; the agent decides how long (one call up to about 600 seconds, calls can overlap). Behind it is the service's own login. Such a process can use up the connections of the jumps (two busy targets can fill all 8): one target holds at most 6 of the 8.

> [!WARNING]
> **The socket of the shared connection of a `tunnel`** can be used by any process of this user, as the socket of an ssh target can: it gives a shell on the first server, a stream to any address that server reaches, and the keys the `jumps` read there. It exists even when no ssh target was opened.

> [!WARNING]
> **Every server on the route of a `tunnel` can read and change the traffic to the service,** a password sent in clear included, unless the target checks the certificate of the service (`"tls": "verify"` for postgres, `tls` for redis, an `https` URL for `http`, `elasticsearch` and `rabbitmq`). `ksproxy start` warns for a target that does not check it. TLS stays your choice.

- **A `sqlite` target with a `tunnel`:** the program on the server can keep running after the time limit, and every server of the route can read and change the statement and the answer.
- **The route can leak in an answer:** the error text of a client can name `127.0.0.1` and the loopback port, and a rule that allows `select inet_client_addr()`, `USER()` or `whatsmyuri` gives the address of the last server. Allow such calls only when the agent may know it.

**kubectl and files:**

- `diff` runs the `diff` program found on `PATH`, and kubectl keeps a discovery cache under your home folder.
- A manifest, or a file or folder named by `--from-file`, can be swapped between the path check and kubectl opening it, by a process with local write access, which is already outside this tool's protection.
- Out of scope for the tool: creating server users, sudoers rules, RBAC, tokens or kubeconfigs; file transfer (except kubectl `create configmap --from-file`, which sends files of a `fileRoots` folder to the cluster: see [kubernetes](docs/kinds/kubernetes.md#the-kubernetes-command-gate)); interactive shells; port forwarding for the agent; and Windows.

> [!WARNING]
> **`fileRoots` gives away the files in its folders.** An agent that may run `create configmap ... --from-file` can send every file inside a `fileRoots` folder to the cluster and read it back with `get configmap`. Name only folders whose every file the agent may read. ksproxy reads no file's content, so a secret under an ordinary name is sent. It refuses `/proc`, `/dev` and `/sys` (also through links), a path that takes more than 4,096 steps to walk, and a path that is not absolute or has a `..` part, a comma or a double quote. The rest is in the details below.

**Secrets and hiding:**

- On `postgres` and `mysql`, the user name from `credentials.user` (old: `userEnv`) is not hidden in the output of a call, so that a name such as `shop` does not hide `shop_orders`.
- Hiding covers each credential ksproxy holds and the encoded forms a kind sends or shows. It does not cover other encodings or output the agent can shape to test a guess, so `start` warns about a secret shorter than 8 characters.
- **Never put a key in `headers` or in a plain `env` of a `command` target:** it is shown as written. Use `credentials.headers` (old: `secretHeaders`) for headers. A read-only header is a help, not the lock; the account behind the credential is the boundary.

> [!WARNING]
> **Hiding has limits.** Not covered, so shown: JSON inside a JSON string; other JSON writers; a secret inside base64 or another binary form; HTML entities; a body that is not UTF-8; the record form of PostgreSQL; a value whose spaces a server squeezes or splits. Four things stay open in the output of a service target: a cut after a newline for a stream with more than 27 KiB of hiding work, the raw-size refusals of Redis and mcp, and a user name the agent knows beside the password. Do not build a password from its user name. A credential that is only spaces is sent as an empty value.

> [!WARNING]
> **A swap of the `user` and `password` sources** sends the password as the user name, on the client's command line and into its error, which reaches the agent unhidden. Only a `user` source whose name has `PASS`, `PASSWORD`, `PWD`, `SECRET` or `TOKEN` between `_` is refused; other swaps go through, also with a connection string. Keep the two variables apart. Only the names of `secret` and `env` sources are read for this, so a `user` from `bash` or `file` is not checked by name. The same `bash` line or `file` path as the password is refused; another line or file that gives the password is not noticed, and it is then sent as the user name, not hidden.

> [!WARNING]
> **With `NODE_USE_ENV_PROXY=1`,** a plain `http` URL is sent to the proxy with the target's credential in its headers, and an answer the proxy makes itself reaches the agent as if the service had sent it. Use `https`.

- A connection string chooses the server that gets the password, and ksproxy cannot tell the server you meant from another one. A swap of the `uri` and `password` sources is refused.

**More limits:**

- A program that can write to the state folder can change which rule text `logs/rules.jsonl` shows.
- A later `init` entry that opens a shell or changes the user gets an ended standard input; ksproxy refuses only the programs it knows for this.
- A service with no login is reached directly through a tunnel port.
- A server's own ssh configuration (`ProxyCommand`, `Match exec`) can start a child process whose standard error reaches the answer.
- Keep the `password` source and the command that fills it where only you can write, since a connection string chooses the server that gets the password.
- With a proxy login, a user name with a password and a secret under 8 characters are not hidden; a `NO_PROXY` entry with a port covers only that name.

<details>
<summary>The proxy variables, word for word</summary>

The proxy variables are chosen as `fetch` chose them (which variable counts): a lower-case `http_proxy`, `https_proxy` or `no_proxy` that is set counts alone, also when it is empty, and an `https` target uses the http proxy when no https proxy is given. A value counts only when Node uses it, and Node uses a proxy value only when it starts with `http://` or `https://` in lower case: a value written with an upper-case scheme (`HTTP://...`), with a space before it, or with another scheme (`socks5://...`) was used by `fetch` and is not used by Node, so such a request goes direct. `NO_PROXY` is read as `fetch` read it: entries are split by commas and by white space, a bare name (such as `corp.example.com`) and an entry `*.name` or `.name` cover the name and its sub-names, and `[::1]` covers that address. An entry with a port, such as `corp.example.com:8443`, covers only that exact name on that port, where `fetch` also covered its sub-names on that port: Node has no form for that, and the entry is not widened to every port, so such a sub-name goes to the proxy. The same holds for `*.corp.example.com:8443` and `.corp.example.com:8443`: `corp.example.com` on that port goes direct, and its sub-names on that port go to the proxy. A port written as `0` or with a leading zero, such as `corp.example.com:08443`, is not understood by Node: such an entry covers no host. Four forms go direct in Node where `fetch` sent them to the proxy, and they are left as the owner wrote them, because Node reads each of them as "go direct", which sends nothing to a third party: a `*` inside a list (such as `a.example,*`, every host), a `*` with spaces around it as the whole value (`" * "`), a range of two IPv4 addresses (`192.0.2.1-192.0.2.9`), and an IPv6 address without brackets (`::1`). When the proxy address holds a login, the base64 form that Node sends and a password of at least 8 characters are hidden in what reaches the agent, and with an empty password (a token as the user name, such as `http://TOKEN@proxy`) a user name of at least 8 characters; a user name with a password and a shorter secret are not, as hiding a short word would break every reply. A password, or a user name used without a password, of 8 characters or more that is also a common word (for example `application`) is hidden wherever it appears in a reply, which only makes the reply harder to read. A header of the header form of auth may not be named `proxy-authorization` or `proxy-connection`, which Node sets for a plain `http` request to a proxy, or `trailer`, which Node refuses.

</details>

<details>
<summary>What `fileRoots` refuses</summary>

ksproxy refuses a folder that holds a file it protects (a kubeconfig, key, CA or client file named in an inventory file, or the `--tls-key` file of a running `ksproxy expose`), and a name that looks like it holds secrets (such as `.env`, `id_rsa` or `tls.key`, the names of [the local page](docs/kinds/local.md#names-that-usually-hold-secrets)): every part of the path below the deepest `fileRoots` folder that holds it and can be used, as written and as it really is after its links, and every regular file directly in a folder that is sent. A path is refused when, walked part by part with each link followed as the system does, any place on the way is `/proc`, `/dev` or `/sys` or lies under one: as written, after a link (such as a link to `/` followed by `proc`), or as the target of a link. So a `fileRoots` folder under one of them, such as under `/dev/shm`, can never be used. A path that takes more than 4,096 steps to walk is refused as one that does not exist. It reads no file's content, so a secret under an ordinary name is sent. The path must be absolute, without a `..` part, a comma or a double quote, so that ksproxy checks the one path that kubectl opens.

</details>

<details>
<summary>Connection strings, and what hiding covers</summary>

The whole connection string counts as a secret, and so do the values of its options that hold another secret (`sslpassword`, the key store and trust store passwords of the `jdbc:` drivers, `password1` to `password3`), which ksproxy does not use but hides at any length; a string of more than 128 characters is the longest secret of its target, so the end of a call that did not end on its own is cut longer: 8 KiB at its end instead of 1 KiB for a string of 129 to 1024 characters, and 8 KiB for each begun 1024 characters of a longer one (64 KiB for a string of the largest size, 8 KiB).

From 8 characters on, hiding also covers a secret in percent encoding (capital and small letters) and in form encoding, the token alone when the variable holds `Token abc`, and the decoded `id:key` of an Elasticsearch API key. Also hidden: a value as the `mysql` client prints it in batch mode (a backslash, a tab, a newline and a NUL as a backslash and a letter); JSON as `JSON.stringify` writes it, with a slash escaped as PHP does, or with the signs less-than, greater-than and ampersand escaped as Go and Rails do; and, for the SQL kinds, a password inside a JSON text or an array of a row. A token or header value with a space inside it is hidden as it was written and without the spaces at its ends. A credential that is only spaces is accepted and sent as an empty value, and then every run of at least that many spaces in an answer is shown as `[hidden]`.

Four things are still open in the output of a service target. A stream that the read limit stopped, from which hiding takes more than 27 KiB (27648 bytes), is cut after a newline counted from an end that moves with the secret's length. Hiding takes the length of a secret less 8 bytes from each copy, so a secret of 16 characters must appear 3457 times or more in one stream. The Redis reader refuses a reply by its raw size at the read limit, secrets included, so whether a reply near that limit is shown at all can tell something of a secret's length. The mcp kind does the same with a message of the server over 16 MiB, counted in raw bytes: the call then fails as too large to read. Last, when a target hides a user name that the agent knows, beside the password: every place that either covers is hidden as one run, so output in which the agent's own text is followed by the password shows, in one call, whether the password starts with the last characters of the user name (or ends with its first ones). With a random password that tells almost nothing; do not build a password from its user name.

</details>

<details>
<summary>How `init` runs</summary>

- The field `init` of an ssh target comes from the inventory only, never from the agent. Its first entry goes on the ssh command line in place of the agent's command and opens a shell on the server; the agent's words reach that shell on standard input, after the other entries, as one line of plain words joined by ` && `. When a connection opens, ksproxy runs one `echo ksproxy-init-ok` through `init` to check it.

</details>

<details>
<summary>The full text of the points above</summary>

- The rules history, `logs/rules.jsonl` in the state folder, is only shown, never used to decide a call. It holds the `allow` and `block` lists of each target as the inventory has them, and no other field. A program that can write to the state folder can change which rule text a log reader shows.

- For ssh, Kubernetes and local targets, `ksproxy mcp` reads the output limit of a target from `session.json`, so a session file edited by hand can raise it, but never past 4 MiB per stream, the largest value the inventory accepts. For a service target `start` uses the limit of its own inventory.

- `identityFile` and `options` of an ssh connection that `start` opens are written by you, the owner, in the inventory, never by the agent. Only the listed ssh settings are accepted, and none lets the inventory name a program to run. One, `WarnWeakCrypto`, switches off ssh's warning about weak cryptography for that connection; it changes what ssh writes, not the connection. ksproxy gives the key path to ssh and never opens the key itself, and keeps the key, and a known hosts file that `UserKnownHostsFile` names, from local targets as it keeps a kubeconfig. A known hosts file whose path holds `%`, or is not absolute, is not protected.

- The field `init` of an ssh target comes from the inventory only, never from the agent. A later `init` entry that opens a shell or changes the user gets an ended standard input, so the agent's command would run with the rights from before it; ksproxy refuses only the programs it knows for this, not every such program. When `init` makes the commands run as root, the rules are the only fence: a rule such as `grep ...` then reads every file of the server. Details in the fold of this section.

**A `tunnel` on a `postgres`, `mysql` or `mongodb` target gives `ksproxy start` a port on `127.0.0.1`.** Any process of this user, and any other user of this machine, can connect to it while it accepts (while a call, the open or the check of that target runs). Such a process can learn the port (a list of listening ports, or the text of a client's error). Behind the port is the service's own login; for a service with no login, such a process reaches the service. A private socket file would keep other users out, but not a process of the same user. A connection made to the port is closed when the calls of that target running at that moment have ended. The agent decides how long the port accepts: one call can run up to about 600 seconds and calls can overlap, so the port can accept for as long as the agent keeps a call of that target running. `redis`, `http`, `elasticsearch` and `rabbitmq` open no port. Such a process can also use up connections with jumps: one target holds at most 6 of the 8 over one shared connection, so 2 stay for the other targets behind that first server, but two busy targets together can fill all 8. With jumps, each connection starts an ssh login on every hop after the first server. See [docs/TUNNELS.md](docs/TUNNELS.md).

- **A `sqlite` target with a `tunnel`** runs `sqlite3` on the last server, with the statement on standard input (see [docs/TUNNELS.md](docs/TUNNELS.md#a-client-on-a-server)). When the time limit stops the call, ksproxy ends the `ssh` on this machine, but the program on the server can keep running (no pty, so no hang-up signal). It cannot change the file, which is read-only, but it can use the server for a while. Every server of the route can read and change the statement, the answer and the command line of the next hop. A `ProxyJump`, `ProxyCommand`, `LocalCommand` or `Match exec` in a server's own ssh client configuration can start a child process whose standard error reaches the answer; ksproxy cannot see or change it.

- **The agent is not told the route of a `tunnel`, but two things can reach it in an answer:** the error text of `psql` or a MySQL client (it can name `127.0.0.1` and the loopback port; `mongodb` hides that address in its output, but a call that sends guesses of it can still find the port from which guess comes back hidden), and the service itself when a rule allows the question (`select inet_client_addr()` in PostgreSQL, `USER()` in MySQL, `whatsmyuri` in MongoDB), which gives the address of the last server on the route. Allow such calls only when the agent may know it.

- Hiding covers the exact value of each credential that ksproxy holds and the encoded forms a kind sends or shows, such as the base64 credential of basic auth or an escaped password. It does not cover other encodings of a value, or output that the agent can shape to test a guess, which is why `ksproxy start` warns about a secret shorter than 8 characters. The exact list is in the details below.

- **Headers and plain values.** A value of `credentials.headers` (old: `secretHeaders`; `http` and remote `mcp`) is a credential and is hidden like one. A value in `headers`, and a plain text in `env` of a `command` target, is not: it is shown as written, so a key must not go there. A plain value that looks like a secret is refused, and a weak match is a warning. The headers go only to the address of the server itself, never to an address of a login, to the browser or to a redirect. The names of the headers, never the values, are written to `session.json` and the log. Names that make a server or a program use another method, path, host, file or program than the rule allowed are refused. A read-only header such as `X-Gitlab-Mcp-Server-Read-Only` is a help, not the lock: the lock is the `allow` list, and the real boundary is the account behind the credential.

**Hiding has limits.** Not covered, so shown: JSON inside a JSON string (escaped twice); other JSON writers (letters outside ASCII written as `\u` escapes, upper-case escapes, a quote as `\u0022`); a secret inside base64 or another binary form of a value (a MongoDB binary field, a PostgreSQL bytea); HTML entities; a body that is not UTF-8; and the record form of PostgreSQL. A token or header value with a space inside it is not hidden when a server or a proxy squeezes or splits the spaces inside it before it shows it back. Four things are still open in the output of a service target: a stream stopped by the read limit from which hiding takes more than 27 KiB (27648 bytes) is cut after a newline counted from an end that moves with the secret's length; the Redis reader refuses a reply by its raw size at the read limit; the mcp kind refuses a message over 16 MiB by its raw size (both can tell something of a secret's length); and when a target hides a user name that the agent knows beside the password, the output can show whether the password starts with the last characters of the user name (or ends with its first ones), so do not build a password from its user name. The whole connection string counts as a secret; for a string of more than 128 characters the cut end of an unfinished call is 8 KiB instead of 1 KiB (8 KiB for each begun 1024 characters of a longer one). A credential that is only spaces is sent as an empty value, and every run of at least that many spaces in an answer is shown as `[hidden]`. The full text is below.

**A swap of the `user` and `password` sources** (old: `userEnv`, `passwordEnv`). If the owner swaps them by mistake, the password goes to the client as the user name: on its command line (`--username`, `--user=`) and into its error, which reaches the agent unhidden. Keep the two variables apart and check which one holds what. ksproxy refuses a `user` source whose name has `PASS`, `PASSWORD`, `PWD`, `SECRET` or `TOKEN` as one of its parts between `_`, but a swap between names that do not show it still goes through, and with a connection string `user` and `password` can still be swapped. Whoever controls a connection string chooses the server that gets the password of the `password` source, so a string that names another host sends the password there: keep that source, and the command that fills it, where only you can write.

**With `NODE_USE_ENV_PROXY=1`,** a plain `http` URL of an `http`, `elasticsearch` or `rabbitmq` target (without a `tunnel`) is sent to the proxy of the environment as `GET http://...`, with the target's credential in its headers, and an answer the proxy makes itself (an error page such as a 502, or a reply from its cache) reaches the agent as if the service had sent it. Plain `http` could always be read by that proxy; use `https`, which goes through the proxy with `CONNECT` and is checked against the real host. When the proxy address holds a login, a user name with a password and a shorter secret are not hidden in what reaches the agent. A `NO_PROXY` entry with a port covers only that exact name on that port, so its sub-names on that port go to the proxy. A proxy value with an upper-case scheme, a space before it or `socks5://` is not used by Node, so such a request goes direct. A header may not be named `proxy-authorization`, `proxy-connection` or `trailer`. The rest is in the details below.

- Connection strings: ksproxy checks every part of a string (the host, port, user and database with the checks of the written fields) and refuses what it cannot read, but cannot tell the server you meant from another one. It refuses one source named for two keys, but cannot tell two sources apart by their values. A swap of the `uri` and `password` sources is refused when the target opens, and the text names the source and shows no value. More is in the details below.

</details>

## Hardening the agent

**Who:** everyone whose agent can run anything besides the MCP tools. The allowlist binds the MCP path only, so what else the agent can run matters.

The reliable setups:

1. **No general shell:** the MCP tools are the only way the agent runs anything.
2. **A sandboxed shell** that cannot read `~/.ksproxy` or `~/.config/ksproxy`, cannot reach local sockets and ports, and cannot see the other processes of your user.
3. **A shell that runs as another user.**

> [!WARNING]
> Deny rules are best effort: `Bash(ssh *)` does not stop `/usr/bin/ssh` or `curl 127.0.0.1:<port>`, and `Read(...)` rules do not stop a shell command from reading a file. For Claude Code they still raise the bar.

Put them in `.claude/settings.json` (one project) or `~/.claude/settings.json` (everywhere):

```json
{ "permissions": { "deny": [
  "Read(~/.ksproxy/**)", "Edit(~/.ksproxy/**)", "Read(~/.config/ksproxy/**)", "Edit(~/.config/ksproxy/**)",
  "Bash(ssh *)", "Bash(kubectl *)", "Bash(ksproxy expose *)"
] } }
```
