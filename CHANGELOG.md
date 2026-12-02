# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **A general refusal text for the local folder guard.** When a local target's folder holds a file that ksproxy keeps from local targets, `start`, `doctor` and `ksproxy check local` now print `folder contains a file that ksproxy keeps from local targets (a kubeconfig, CA or client file named in an inventory)`. The old text named only a kubeconfig, but the guarded files also include `caFile` files, Kafka client files, the TLS key of `--listen` and the extra CA files. The text still names only the kinds of file, never which file matched, and no tool answer gives it to the agent.

## [0.10.0] - 2026-12-02

### Added

- **Extra CA files: trust the CA of a proxy that replaces TLS certificates.** `extraCaFiles` in the inventory, and `--extra-ca-file PATH` on `ksproxy start` and `ksproxy doctor`, name PEM files whose certificates are trusted in addition to the usual CAs by the whole process, with no `NODE_EXTRA_CA_CERTS` and no `caFile` on each target. `http`, `elasticsearch`, `rabbitmq`, `redis` and remote `mcp` servers trust them, and `http`, `elasticsearch`, `rabbitmq` and `redis` do so also through a `tunnel`. A `postgres` or `mysql` target with `"tls": "verify"` and no `caFile` gets a bundle file for its client (`PGSSLROOTCERT`, `--ssl-ca`) that holds Node's default CAs, the CAs of the operating system's store and the extra CAs, so psql 16 is no longer needed for it, and a database whose CA is in the operating system's store keeps working. `start` prints one `[trust]` line for each certificate, with a warning when it has expired or ends within 30 days, and `doctor` prints one `extra CAs` line, which is `FAIL` when a certificate has expired. A file that cannot be read, or a Node before 24.5, stops `start` and `doctor` before any target opens. The files are kept from local targets, a file named with the flag only during the run that names it. `mongodb`, `kafka` and `kubernetes` keep their own settings. See `docs/SERVICES.md`, "Trusting a proxy's CA".

### Changed

- **The reason for an untrusted certificate of a remote `mcp` server names `extraCaFiles`.** It now reads `the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)`.

## [0.9.3] - 2026-12-01

### Fixed

- **A brokered call that never reached `ksproxy start` is written to the audit log.** A call of a service kind or an `mcp` target that was too large to send (over 256 KiB, or not written as JSON, such as one nested very deeply on Node 24), or whose session socket could not be reached (a missing or dead socket), was refused with `the call could not be sent` or `the session did not answer`, but nothing audited it: `start` never saw it, and `ksproxy mcp` left it to `start`. `ksproxy mcp` now audits such a refusal itself, with the short text `call not sent` or `session did not answer`. This also covers a call that `start` accepted but never read: a 65th call while 64 run, which an agent could cause on purpose, a call queued as `start` stops, and a suspended `start`. `start` now acknowledges a call as soon as it has read it, and runs it only when `ksproxy mcp` answers with a short "go", which it sends only while it still waits; `start` says in `session.json` that it does this (`callGo`). So exactly one side audits each call, with no clock involved: `start` once it read the go, `ksproxy mcp` (as not sent) when it sent none, and a call without a go is never run. `start` waits a little longer than `ksproxy mcp` for the go, and at a stop it still runs a call whose go reaches it within 200 ms, which its handler then audits as stopped. Left: a crash of `start` can lose the audit entry of a call in flight, as it always could; a `ksproxy mcp` killed between sending a call and its go leaves a call that is never run and not audited; and at a stop, a go that reaches `start` more than 200 ms after the stop began leaves a call that is neither run nor audited. During an upgrade both sides keep working: an older `start` sends no acknowledgement, and then only the calls that never left `ksproxy mcp` are audited there; an older `ksproxy mcp` asks for none and gets the answer as before.

## [0.9.2] - 2026-12-01

### Changed

- **A page with a prompt that lets an agent propose a target.** `docs/AGENT-SETUP.md` gives a prompt that makes an agent answer with one inventory entry, the `ksproxy check` lines that test it and the `ksproxy doctor` and `ksproxy start` commands, with two worked examples and a table of every kind. The agent proposes; you apply. A test runs the `ksproxy check` lines of the page.
- **The homepage tells about `tunnel` and about TLS.** A short block under "What the agent can reach" says that a service target may sit behind an ssh server (`tunnel`, with `jumps` for more servers), and a line says that TLS to a service is your choice.
- **The README has a section "What you can do with it".** It lists seven tasks, each with a link to the example or page that shows it.
- **The README says what to do instead of a file transfer.** The bullet "no file transfer" now says to let the server filter or count, and to bring back only the result.
- **`docs/EXAMPLES.md` has a new example for `ssh`: "Count the rows of a large file on a server".** It shows an entry with `head` (at most 99 lines), `wc -l`, `grep -c` and a small script `csvcount` for conditions on a column, with sample calls that the tests check. A kind's section may now hold more examples after its two, each marked `Another example`.

### Fixed

- **A value nested very deeply is refused on Node 26 as on Node 24.** The arguments of an `mcp` call and the body of an `http` or `rabbitmq` request (an `elasticsearch` body has its own limit of 32 levels) were refused only when `JSON.stringify` failed on them, which Node 24 does from about 6000 levels deep. Node 26 does not fail on a deep value, so there such a value was sent to the MCP server or the service, if the rules allowed the call. Now a depth check comes first: arguments nested more than 64 levels deep are refused with `arguments too deep`, a body with `body too deep`, on every Node version; a value 65 to about 6000 levels deep, which Node 24 let through, is refused now too. A structured answer of an MCP server is shown up to 1000 levels deep, and deeper ones are not shown, the same on both versions. One difference is left: on Node 24 a call nested more than about 6000 levels still stops before `ksproxy start` with `the call could not be sent`. With this, `npm test` passes on Node 26 as on Node 24.

## [0.9.1] - 2026-11-28

### Changed

- **A long call to an `http`, `elasticsearch` or `rabbitmq` target waits up to its own time limit.** This is so since 0.9.0 and was not written down then: before 0.9.0 `fetch` gave up after 300 seconds without the head of the reply, or without a new part of the body, even when the time limit of the call was longer.

### Fixed

- **A `mongodb` target through a `tunnel` waits 30 seconds for the server, not 2.** The connection string that `mongosh` gets names `127.0.0.1`, and for such a string `mongosh` waits only 2 seconds for the server, which a route with jumps can need more than. The rewritten string now gets `serverSelectionTimeoutMS=30000`, the driver's own wait, unless the string names a `serverSelectionTimeoutMS` of its own, which is kept.
- **`ksproxy doctor` checks the socket path that `ksproxy start` will use for a tunnel.** It checked the path of the shared connection to a first server only in its own temporary folder, so a project name that is too long for a tunnelled target was reported as OK and `start` then failed. It is now a `FAIL` on the `sockets` line.
- **`NO_PROXY` is read as it was before 0.9.0, but for the forms named here.** With `NODE_USE_ENV_PROXY=1` and `NO_PROXY=corp.example.com`, an `http`, `elasticsearch` or `rabbitmq` target on `es.corp.example.com` was sent to the proxy, with its credential for a plain `http` target. It now goes direct again, for `http` and `https`, and so do the other spellings that `fetch` read as going direct: entries split by white space, `*.corp.example.com` for `corp.example.com` itself, `*.corp.example.com:8443` and `.corp.example.com:8443` for `corp.example.com` on that port, and `[::1]` for a target on `[::1]`. An entry with a port still covers only that name on that port, not its sub-names on that port as with `fetch`: Node has no form for them, and the entry is not widened to every port. Four forms still go direct where `fetch` sent them to the proxy, and are left as the owner wrote them, because Node reads each of them as "go direct", which sends nothing to a third party: a `*` inside a list (such as `a.example,*`), a `*` with spaces around it as the whole value (`" * "`), a range of two IPv4 addresses (`192.0.2.1-192.0.2.9`), and an IPv6 address without brackets (`::1`).
- **The proxy variables are chosen as before 0.9.0.** With `NODE_USE_ENV_PROXY=1`, Node took `HTTP_PROXY`, `HTTPS_PROXY` or `NO_PROXY` when the lower-case one was set but empty, and an `https` target went direct when only `HTTP_PROXY` was set. So `http_proxy=""` with `HTTP_PROXY` set sent a plain `http` target and its credential to that proxy, `no_proxy=""` with `NO_PROXY=localhost` sent `localhost` direct, and an `https` target did not use the http proxy. A lower-case variable that is set now counts alone, also when it is empty, and an `https` target uses the http proxy when no https proxy is given, as with `fetch`.
- **No connection to a proxy stays open after an `https` call that it refused.** With `NODE_USE_ENV_PROXY=1`, each `https` call whose `CONNECT` the proxy refused and kept the connection open (a 403 or a 407), or never answered, left that connection open. It is now closed when the call ends.
- **A header name of the header form of auth that ksproxy also sends is sent once.** With `headerName` `User-Agent`, `Accept-Language`, `Sec-Fetch-Mode` or `Accept-Encoding`, the service got the credential and a second line of the same name with ksproxy's own value. It now gets one line, with the credential.
- **A plain `http` target sends the login of a proxy of the environment again.** With `NODE_USE_ENV_PROXY=1` and `HTTP_PROXY=http://user:password@proxy`, the request now carries `Proxy-Authorization`, where the proxy refused it with 407 before. The base64 form that Node sends, and the password when it has at least 8 characters, are hidden in the answer that reaches the agent. With an empty password, such as `http://TOKEN@proxy`, the user name is the secret, and it is hidden when it has at least 8 characters. A user name with a password is not hidden, nor a shorter secret: hiding a short word would break every reply, such as `application/json` for a user name `a`.
- **The header form of auth may not use `proxy-authorization`, `proxy-connection` or `trailer`.** Node sets the first two for a plain `http` request to a proxy of the environment, so a target with such a `headerName` did not send its credential. Node refuses a `trailer` header when the request ends, so every call of such a target was `the service could not be reached` and left its connection open until the time limit of the call; a request that Node refuses now always closes its connection. It is now an error of the inventory: `must be letters, digits and "-", and not one of host, content-length, transfer-encoding, connection, cookie, authorization, accept, content-type, proxy-authorization, proxy-connection, trailer`.
- **A target behind a shared connection comes back after a check that failed once.** It is no longer `DOWN` for good after one check of that connection failed, for example a check that took too long. It is `DOWN` while the check fails and `UP` again when a later check passes. ksproxy still never opens the connection again, so after a real drop its targets stay `DOWN` until `ksproxy start` is run again. The texts are now `the shared connection to bastion1 does not answer: run ksproxy start again if it stays down` and `the connection to this target is down`.
- **One target no longer takes every connection with jumps of a shared connection.** It may now hold at most 6 of the 8 connections with jumps over one shared connection (`at most 6 connections with jumps may be open at once for one target`), so connections that a local process makes to its port during a call no longer refuse every other target behind that first server.
- **A `postgres` or `mysql` target through a `tunnel` names a TLS failure as it does without one.** With `"tls": "verify"` or `"require"`, a bad certificate or a server without TLS was `SKIPPED` with `the service did not answer through the tunnel: could not connect`. It now gets the same reason, such as `the server's TLS certificate did not verify`, and the same way-out line just before it, in `ksproxy start` and in `ksproxy doctor`. The MariaDB client with `require` gets the same reason, and the way out `set "tls" to "prefer": through a tunnel "verify" cannot be used, and the MariaDB client cannot require TLS without a check`, since `verify` cannot be used through a tunnel. Through a tunnel any other failed trial, such as a wrong password, still skips the target, and `docs/SERVICES.md` now says so.
- **A shared connection that `ksproxy start` closes stays closed.** Once the stop began, no new connection goes over any shared connection, also one whose turn to close has not come, and a check of the connection that ends after a target was closed no longer marks that target as up again, and nothing opens after the stop began: `open` of any host, known or new, now gives `the shared connections are closed` without running ssh.
- **A `postgres` or `mysql` target gives the right reason for a failed TLS check, with or without a tunnel.** An error that names a certificate is now a TLS failure only with `"tls": "verify"`: with `require` nothing checks the certificate, so an error such as `connection requires a valid client certificate` no longer skips the target with `the server's TLS certificate did not verify`. This also changes `ksproxy start` for a target without a tunnel: such a target now opens, as for any other failure, and the first call shows the error. A check that ran into its time limit or was stopped is never read as a TLS failure. Through a tunnel, a `caFile` that cannot be read now gives `caFile ... is not a file that can be read`, as without one; a way out that is empty is no longer printed as an empty line; and nothing more is printed for a target after Ctrl-C. A name of the target (host, user or database) that holds the word `certificate` and is longer than it is taken out of the error before it is read (a name that is exactly `certificate` stays in, so for a target with such a name a failure whose text shows the name is still read as a certificate failure), so a host such as `certificate-db.internal` with a wrong password is no longer taken for a bad certificate; the other reasons are read from the whole error as before.

## [0.9.0] - 2026-11-28

### Added

- **A service behind a server: `tunnel`.** A `postgres`, `mysql`, `redis`, `mongodb`, `http`, `elasticsearch` or `rabbitmq` target may have `"tunnel": { "host": "bastion1", "jumps": [...] }`, with `jumps` as for an ssh target. `ksproxy start` reaches the service through that server (and the jumps), with no ssh forwarding that you start by hand. You write the target as if this machine could reach the service. No local port is written anywhere: `postgres`, `mysql` and `mongodb` get a loopback port that the system chooses and that accepts only while a call, the open or a check of that target runs, and `redis`, `http`, `elasticsearch` and `rabbitmq` need no port: the ssh stream is the socket of each request. Their `Host` header is the real host, an `https` target still checks the certificate against the real host, a plain `http` target is allowed and gets the warning, and a proxy of the environment is never used for a tunnelled request. One shared connection is opened per first server in a `start`, and `start` asks for a password once per server. Each target is tried once when it opens, and a failed route is `SKIPPED` with a reason. `start` warns for a target that does not check the certificate of the service, since every server on the route can then read the traffic; TLS stays optional. When the shared connection drops, the target stays down until `ksproxy start` is run again, and a call to it is refused with `the connection to this target is down until ksproxy start is run again`. `ksproxy doctor` opens the first servers too and names one that fails. A `mysql` target with `"tls": "verify"` or a `caFile`, and a `mongodb` target with TLS options, are refused with a tunnel. `kafka`, `command` and `mcp` cannot use a tunnel: `this kind cannot use a tunnel`. The `tunnel` of a `kubernetes` target is unchanged. No new command and no new flag. See `docs/TUNNELS.md` and the limits in `SECURITY.md`.

### Changed

- **Every `http`, `elasticsearch` and `rabbitmq` call is sent with Node's `http` and `https` request, not with `fetch`.** The service sees the same request as before, and `fetch` could not send the real `Host` header that a `tunnel` needs. Three differences can be seen, with a tunnel or without one. Each call has its own connection, and it is closed after the reply, so no idle connection is kept for reuse. With `NODE_USE_ENV_PROXY=1`, the proxy of a plain `http` target now gets a request that starts with `GET http://...` where it got `CONNECT` before: the proxy gets the target's credential as a request header (inside the `CONNECT` it could read it too, as the traffic is plain), and an answer that the proxy makes itself, such as an error page with status 502 or a reply from its cache, now reaches the agent as if the service had sent it, where before a refusal of the proxy gave `the service could not be reached`. An `https` target still goes through the proxy with `CONNECT` and does not change. Spaces at the end of the content type of a reply are dropped.
- **An ssh target's jump gets `-e none`.** Every ssh command that ksproxy builds for a jump now carries `-e none` (no escape character), the same words as the jumps of a service tunnel.
- **TLS is optional everywhere.** `postgres` and `mysql` targets without `tls` are `prefer` again, as before 0.8.0 (TLS when the server offers it, with no check of the certificate; with a MariaDB client before 11.4, which does not try TLS without an option, plain text), or `verify` when a `caFile` is named. **A target that relied on the 0.8.0 default must now write `"tls": "verify"`** to keep TLS with the certificate checked. `http`, `elasticsearch`, `rabbitmq`, remote `mcp` targets and reviewers accept a plain `http` URL to any host, and `ksproxy start`, `ksproxy doctor` and `ksproxy check` warn about it for the targets (not for a reviewer): any credential, every request and every answer can be read by anyone on the way. Only another scheme is refused, with `must use http or https`.

### Fixed

- **A credential written with a space at its start or end is hidden in the form that is sent.** The token, header value or API key of an `http`, `elasticsearch`, `rabbitmq` or remote `mcp` target is sent without the spaces at the ends of its header, and a service that shows the request headers back (an echo endpoint, an error page) showed it in that form, which was not hidden: the agent saw the whole credential but the spaces. That form is hidden now, as well as the value as written. Such a credential still works as before. A user name and password of basic auth send their spaces inside the base64, but a service that decodes the header and trims them showed them without the spaces: those forms are hidden now too, and the request does not change. When the form without the spaces is shorter than 8 characters, `ksproxy start` warns as for any short secret. It was also in 0.8.0 and earlier.
- **An error of a remote MCP server no longer shows a short word of a token that holds a space.** For a token such as `ab12 SECRETWORDLONG`, an error text that quoted the token showed `ab12 [hidden]`: the long word was hidden first, and the token was then no longer found whole. The whole token is hidden now, at the start, in a call and after a renewed session, and a long word of it that stands alone is still hidden. It was also in 0.8.0 and earlier.

## [0.8.0] - 2026-11-27

### Changed

- **A cut answer helps the agent narrow its next call.** The note at the end of a cut answer is gone. A cut stream now gets a line right after the exit code, so a client that shortens long answers from the end still shows it: `[stdout cut: showing 256 KiB of 9.4 MiB]` when the stream was read to its end (ssh, kubectl, local, up to the exit or the time limit), which then also shows its last 16 KiB after `[... 9.1 MiB cut here ...]`. On the other targets (client programs, HTTP bodies, Redis replies and MCP answers) it is `[stdout cut at 256 KiB: the rest was left out]`, the first 256 KiB and no end part, or `[stdout cut: the stream did not end on its own, so its end was left out]` for a shorter stream of a call that did not end on its own. A short hint of the kind follows, such as `narrow it: tail -n 200, head -n 200, grep -m 50 PATTERN, or wc -l first`, and `AGENT.md` has a section "When output is cut" with the hints of the session. The sizes are close, not exact, and a brokered stream's sizes count its output once hidden and scrubbed. The end part shows no piece of a path that its start or the end of the stream cut. A stream of ssh, kubectl or local that did not end on its own (the time limit, a stop) now also drops a last piece that starts a folder that the scrub hides. Short answers that ended on their own do not change. No new command or flag.
- **`postgres` and `mysql` targets check the server's certificate by default.** A new field `tls` is `verify` (TLS required, the certificate checked against a CA and the host name), `require` (TLS required, no check) or `prefer` (the old behaviour: TLS when the server offers it, no check). It is `verify` unless the host is `localhost` or `127.x.x.x`, where it is `prefer`. A new field `caFile` names the CA file a `verify` target trusts instead of the CAs of this system; local targets cannot reach it. For `verify` and `require`, opening a target runs one `select 1` to check TLS, and a TLS failure skips the target (`SKIPPED` at start, `FAIL` in doctor) with a fixed reason and a line that names `caFile` and `tls` as the way out. psql needs version 16 or later to use the CAs of this system; the MariaDB client cannot do `require` and such a target is skipped. See "TLS" under postgres and mysql in `docs/SERVICES.md`.
- **This breaks existing remote targets:** an existing remote target whose server has no TLS, or a certificate the system does not trust, now fails until its inventory says `"tls": "prefer"` or names `caFile`.
- **Remote MCP failures now give a reason.** When a remote MCP server cannot be reached, `start`, `doctor` and the answer of a call say why from a fixed list (a certificate that is not trusted, expired or for another host name, a refused or timed-out connection, a host name not found, a connection closed by the other side). Nothing of the error's own text is shown.
- **"refused 1 wrong token".** The listener's status and terminal lines now write `1 wrong token` for one and `N wrong tokens` for more.
- **The homepage is shorter.** It says what ksproxy is for, what an agent can reach, how rules look, the quick start and the main limits, in about a third of the words, and links to the page of each subject for the rest.

### Fixed

- **A secret with an escape character is hidden in the form a client shows it.** A secret with a backslash, a tab, a newline or a quote, held in a row, a document or a JSON body that a call can read, was shown in the escaped form that the `mysql` client, MongoDB's extended JSON or a JSON body gives it, and nothing hid that form. A password inside a JSON text or an array of a SQL row, and a JSON body with an escaped slash or escaped signs less-than, greater-than and ampersand (PHP, Go, Rails), were shown as well. These forms are hidden now, for `mysql`, `postgres`, `mongodb`, `http`, `elasticsearch`, `rabbitmq` and the `mcp` kind.
- **A stopped stream no longer tells the length of a secret.** A brokered call stopped at the output limit showed 256 KiB less the length of each secret it hid, less 8, so the agent could work out that length. It now shows its first 256 KiB, counted before paths are removed (so a little less when paths were removed), and a path that the limit cut is left out whole. It was also in 0.7.0 and 0.7.1.
- **The end of a service target's output no longer tells anything of a secret.** Two leaks are closed, both in 0.7.0 and 0.7.1. The last characters of a stream were dropped when they were the start of a secret, so an agent that ended its output with a guess, such as `pass=s3`, learned from the answer whether a secret starts with it. And a stream was shown as cut at the read limit exactly when its raw bytes, secrets included, reached that limit, so an agent that changed the padding around a secret found the secret's length. Now every secret is hidden in the whole stream before anything is counted: a stream that ended on its own drops nothing, and one that did not (the time limit, a broken body, a program stopped at the limit) loses its last 1 KiB at least, by count, back to the end of a line. The read limit grows by what is left out over 1 KiB, so a target with a long secret still shows the first 256 KiB of a long output. Every count is made before paths are removed, and nothing reads the end of the stream, so a timed-out call no longer drops a guessed start of one of your folders either.  Every place that a secret covers is now hidden, also where two secrets overlap: before, a secret that is a piece of the word `[hidden]` was replaced again inside it, and a user name whose start is the end of the password left the start of that password in clear. Two more leaks of the same sort are closed with it: an `mcp` target dropped the start of a secret from the end of a server's error message or link, which told the agent whether a guess that the server repeated starts a secret; and an `http` target shortened the content type of a reply to 200 characters before secrets were hidden, so a server that put the credential there showed the start of it. What changes for users: the cut lines are `[stdout cut at 256 KiB: the rest was left out]` and `[stdout cut: the stream did not end on its own, so its end was left out]`, these kinds show no end part, and a call that did not end on its own loses the end of its output, so a short output of a call that timed out is not shown. Make such a call end on its own. ssh, Kubernetes and local targets do not change.

## [0.7.1] - 2026-11-25

### Changed

- **A short README.** The README is a short guide in bullets (807 lines down to 162). The detail moved to pages under `docs/`: rules and the inventory, `doctor`, the session folder and the log, projects, network access, MCP servers and development. "Hardening the agent" moved to SECURITY.md.
- **Examples for every kind.** `docs/EXAMPLES.md` gives a read-only and a read-and-write target for each kind, with allowed and refused calls, all checked by a test.
- **Contents lists.** The README, SECURITY.md and each page under `docs/` open with a list of their sections, kept in step by a test.
- **The homepage** now covers every kind of target, MCP servers, projects, network access and `ksproxy doctor`.

## [0.7.0] - 2026-11-25

### Added

- The `mcp` kind: `ksproxy start` starts a local MCP server (`uvx`, `npx`, `pipx`, `bunx`, `docker run -i` or any program) or connects to a remote one (https, with no login, a bearer token or basic auth), holds its credential, and the allowed tools appear in the agent's tool list as `TARGET__TOOL`. Rules are tool names or objects with argument values, `"allow": "any"` is refused, `arguments` pins values, `timeoutSeconds` sets the time limit of a call, and `env` takes plain values or `{ "fromEnv": NAME }`. Package runners must name an exact version, and `npm`, `pnpm`, `yarn`, `bun`, `uv`, `deno`, `dnx`, `pixi`, `mise`, `corepack`, `python -m pipx` and `python -m uv` are refused as a server's program. It adds no command and no flag: choose `mcp` targets with the picker or `--all`, check them with `ksproxy check mcp NAME TOOL [JSON]`, and see them in `ksproxy doctor`. `ksproxy mcp` tells the agent when the tools appear or go (`notifications/tools/list_changed`, for an inventory with an `mcp` target), and `list_targets` shows the exported tools of an `mcp` target. See "MCP servers" in the README and "What the MCP server changes" in SECURITY.md.

## [0.6.0] - 2026-11-25

### Added

- Local targets: a new `programs` list, with a new `paths` list (folders, files and patterns with `*`, `**` and `.`), lets the agent run the programs you name, with any arguments, inside those paths. The program word must be exactly one of the names, never a path. Every path a command names is checked, a best-effort list of options that run code or reach outside the paths is always refused (such as `find -exec`, `tar -P`, `tar -C`, `tar --to-command`, `cpio --insecure`, `sort --compress-program`, `split --filter`, `install --strip-program`, an archive name with `:`, `unzip -:` and sed scripts with `e`, `w` or `r`), and the rules in `allow` are tried first. `review` may be used with it, and every path of a reviewed command must also be inside `paths`. `ksproxy start` names the programs and paths of such a target, and `ksproxy start` and `ksproxy check` warn about a listed program that can act as you, such as an interpreter, `ps`, `gh` or an archive program such as `tar`, whose unpacked links can point anywhere. `paths` may also be given with listed rules only, to limit their wildcard arguments. See "Listed programs inside chosen paths" in the README.
- `ksproxy doctor` takes the arguments of `ksproxy start` and reports, in one run, every pre-check of `start` and every target, each with one fixed read-only check of its kind. It changes nothing on a target and writes neither the session nor the log. Exit code 0 when everything is OK, 1 otherwise, 2 for a usage error.

## [0.5.0] - 2026-11-24

### Added

- Network access: `ksproxy start --listen HOST:PORT` (given once or several times) serves the projects of that start over HTTP on loopback or private addresses of this machine, at `/mcp` and `/p/NAME/mcp`, behind one global token. `--tls-cert FILE --tls-key FILE` turn on TLS, and `--new-token` makes a new token at start. The listener refuses a request with an `Origin` header, a wrong `Host`, a wrong token (10 in a minute block the address for a minute) and a body over 256 KiB. Its limits are 64 connections, 16 of them from one address, 16 calls running at once (`503`), 10 seconds for a request to arrive and 60 seconds idle.
- `ksproxy token` shows when the token was made, expires and was last used, and `ksproxy token revoke` revokes it at once. Typing `new-token` in the `start` terminal makes a new one.
- Several projects in one start: `ksproxy start --project shop,ops --all` runs them in one terminal, with `[NAME] ` before each line. `default` names the default inventory in the list.
- `ksproxy log --from ADDRESS` shows the calls that came over the network from one address. Their entries carry `from` and `client`.
- `ksproxy status` shows the listen addresses, the token and the clients of a live listener.

### Changed

- `default` is a reserved project name: it means the default inventory wherever `--project` is accepted, no command uses `projects/default.json` as a project, but ksproxy still reads it so that the files it protects stay protected and its ports stay taken, and `ksproxy init --project default` writes `inventory.json`. While a project named `default` still exists (`projects/default.json` or `p/default`), `--project default` is refused with `--project default now means inventory.json, but an old project named default is still here (PATH); rename it, for example to default-old, and update its agent configs`.
- Migration: if you had a project named `default`, rename its file (`projects/default.json` to `projects/default-old.json`) and its state folder (`p/default` to `p/default-old`), and update the agent configs that use `mcp --project default`.

## [0.4.0] - 2026-11-22

### Added

- Projects: `--project NAME` on every command gives a set of targets of its own (`projects/NAME.json` in the config folder) and a state folder of its own (`p/NAME/` in the state folder), so sessions of different projects, and the default session, run at the same time. `ksproxy status` without `--project` lists every live session. The guards that keep ksproxy's own files out of reach cover the folders of every project, and a local target never reaches a kubeconfig or Kafka client file that any inventory file names. A Kubernetes port that another inventory file or another live session names is refused at `start`, and `ksproxy init` writes a sample with ports that no other file uses.

### Changed

- The socket path of an ssh connection (`s/ssh-NAME`) and of a cluster tunnel (`s/tun-NAME`) may be at most 83 bytes, not 100, because ssh first creates the socket under a name 17 bytes longer and then renames it. A target whose path is 84 to 100 bytes is now refused by `start` with `socket path too long` before anything opens; such a target never worked, because ssh could not create its socket.

## [0.3.0] - 2026-11-22

### Added

- Nine kinds of target for services, run through a new broker: `http`, `command`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql`, `mongodb` and `kafka`. Each has a flag for `ksproxy start`, an MCP tool (`http_request`, `command_exec`, `elasticsearch_request`, `rabbitmq_request`, `redis_command`, `postgres_query`, `mysql_query`, `mongodb_command`, `kafka_exec`), a strict reader and fixed refusals that no rule can lift. The reference is `docs/SERVICES.md`.
- The broker: `ksproxy start` reads the credentials of service targets from environment variables, keeps them in its own memory, decides and carries out each call, and writes the audit entry. `ksproxy mcp` forwards the call over a private socket in the socket folder, and every failure on that path is a refusal. The tool of a service kind is listed only when the inventory holds a target of that kind.
- `regex(...)` rules: a rule written as `regex(...)`, as the whole rule, is tried on the words of a command joined by single spaces. A pattern that can be very slow gets a warning at `ksproxy start` and `ksproxy check`. Every match stops after 100 ms and counts as no match, and a regex rule is not tried on a command longer than 1000 characters. A regex rule of a `command` or `kafka` target may not use a lookaround.
- `\*` in a rule matches a literal star. In the inventory file it is written `\\*`. The SQL kinds warn when a bare `*` follows `select` or `(`.
- In a word rule of the `postgres` and `mysql` kinds, `*` matches one value: a number (`42`, `-1`, `1.5`) or one string in single quotes, never a name or a keyword, so `where id = *` does not allow `where id = id`. A `*` right after `from`, `join`, `into`, `update`, `table` or `describe` gets a warning, as it can never match. Every other kind keeps `*` as one word.
- `ksproxy` keeps the Node inspector closed on `SIGUSR1`.
- `ksproxy start` warns when a secret of a service target, or a part of one that is hidden on its own (such as the password inside a connection string), is shorter than 8 characters, naming the variable or the file, because hiding so short a value in the output can give it away. A variable that holds only a user name gets no warning.
- `maxOutputKiB`, an optional field of a target of any kind, raises the output limit of each stream for that target from 256 KiB to at most 4096 KiB; `list_targets` and `AGENT.md` show a raised limit, and the answer line of a service call may now be up to 16 MiB.

### Changed

- Internal: each kind of target now lives in its own folder under `src/kinds/` behind one interface. There is no change in behaviour for ssh, kubernetes and local, except the inspector and the regex limits listed under Added.
- A session file edited by hand to hold a target of an unknown kind is now reported with the state `error` by `ksproxy status` and `list_targets`, instead of failing.
- Rules on every kind, ssh, kubernetes and local included: a rule that starts with `regex(` is now read as a regex rule, and the text `regex(` anywhere else in a rule is an inventory error, as is a regex rule that is empty or does not compile. Such a rule used to be an ordinary word rule.
- The rule word `\*` now matches only the argument `*`. On a Kubernetes target it used to match only the two-character argument `\*`. On ssh and local targets the tokenizer refuses both characters, so nothing changes there.

## [0.2.0] - 2026-11-21

### Added

- Optional model review. When no rule matches a command on a target that has `review`, ksproxy asks an OpenAI-compatible model whether the command fits your policy. Off by default.
- Inventory: a `reviewers` block (`baseUrl`, `model`, `keyEnv`, `timeoutSeconds`, `maxCalls`) and a per-target `review` (`reviewer`, `policy`, `accept`, and `programs` for local targets).
- `accept` says which certainty levels count as approval: `sure` (the default) and `likely`. Anything that is not a clean approval is a refusal.
- Checks the model cannot override: fixed refusals and allow rules run first, clusters are reviewed for read verbs only, and local targets only for listed `programs` with simple flags and arguments that stay in the folder.
- A refusal says why a command was not sent to the reviewer, and `ksproxy check` does too.
- The API key is read from the variable named by `keyEnv`, kept in memory only, and removed from the environment of every program the session starts.
- `REVIEW` lines and the model's reason in the log, `review: true` in `list_targets`, and a line in `AGENT.md` for a reviewed target.
- `docs/MODEL-REVIEW.md` with every check, message and limit.
- `jumps` on an ssh target: ssh commands that follow `host`, for a server that only the first one can reach. The agent's allowed command runs on the last one, through the tools only the fixed jump and an allowed command are sent to the first server, and the tools never show the jump text. `"allow": "any"` is refused with `jumps`.
- `protect` on a local target: files and folders inside the folder that no wildcard or reviewed argument may name, enter or contain. `ksproxy start` warns about secret-looking names it finds at the top of the folder.

### Changed

- On a local target a wildcard no longer matches a name that usually holds secrets (`.env`, key files, `terraform.tfstate` and similar). Write the path into a rule to allow it.
- The audit log moved to `logs/` in the state folder (`logs/audit.log`). It is rotated during a session too, not only at start, and an old file is named `audit-YYYYMMDD-HHMMSS.log`. The five newest old files are kept. `ksproxy log` reads on into them. Files from 0.1.0 (`audit.log` and `audit.log.1` in the session folder) are moved on the next start.
- Shorter package description.
- Shorter "Local targets" section in the README. The exact rules moved to `docs/LOCAL-TARGETS.md`.

## [0.1.0] - 2026-11-20

First release.

### Added

- `ksproxy start`: pick targets from a menu (or with `--ssh`, `--kube`, `--local`, `--all`), open them, and stay in the foreground. Ctrl-C closes every ssh connection and tunnel and stops every proxy.
- Three kinds of target in `inventory.json`, with strict validation and an error for every unknown key:
  - `ssh`: a connection you open (OpenSSH ControlMaster) that the agent can only reuse;
  - `kubernetes`: a `kubectl proxy`, optionally through an ssh tunnel;
  - `local`: a folder on your own machine.
- A built-in MCP server (`ksproxy mcp`) with the tools `list_targets`, `ssh_exec`, `kubectl` and `local_exec`, so an agent reaches the targets without holding a credential.
- A default-deny allowlist per target, with literal, `*` and `...` tokens. Shell syntax is refused outright for ssh and local commands, and commands are started without a shell.
- A fixed list of kubectl verbs and flags, checks on output formats and manifest paths (`manifestRoots`), and refusal of secret resources, `exec`, `port-forward` and `create token`, whatever the rules say.
- Local targets are confined to their folder: a wildcard matches only plain names and paths (never a flag), links are followed before the check, `..` is refused, ksproxy's own files and the inventory's kubeconfigs are off limits, the root and the home directory cannot be targets, and the command gets a minimal environment.
- One log line per call and per session event in the terminal, with a short reason for every refusal; a JSON-lines `audit.log`; and `ksproxy log [-n N] [--denied] [--json]`.
- A health check every 30 seconds that logs `DOWN` and `UP`, and clean-up of connections and proxies left by a killed session on the next `start`.
- `ksproxy init`, `ksproxy status` and `ksproxy check <ssh|kube|local> <name> <command...>` to create an inventory, inspect the session, and test a rule without opening anything.
- No npm dependencies. Requires Node.js 24 or later, on macOS or Linux.

[0.10.0]: https://github.com/ksproxy/cli/releases/tag/v0.10.0
[0.9.3]: https://github.com/ksproxy/cli/releases/tag/v0.9.3
[0.9.2]: https://github.com/ksproxy/cli/releases/tag/v0.9.2
[0.9.1]: https://github.com/ksproxy/cli/releases/tag/v0.9.1
[0.9.0]: https://github.com/ksproxy/cli/releases/tag/v0.9.0
[0.8.0]: https://github.com/ksproxy/cli/releases/tag/v0.8.0
[0.7.1]: https://github.com/ksproxy/cli/releases/tag/v0.7.1
[0.7.0]: https://github.com/ksproxy/cli/releases/tag/v0.7.0
[0.6.0]: https://github.com/ksproxy/cli/releases/tag/v0.6.0
[0.5.0]: https://github.com/ksproxy/cli/releases/tag/v0.5.0
[0.4.0]: https://github.com/ksproxy/cli/releases/tag/v0.4.0
[0.3.0]: https://github.com/ksproxy/cli/releases/tag/v0.3.0
[0.2.0]: https://github.com/ksproxy/cli/releases/tag/v0.2.0
[0.1.0]: https://github.com/ksproxy/cli/releases/tag/v0.1.0
