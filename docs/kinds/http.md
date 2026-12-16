# The http kind

An `http` target is a custom HTTP API, with a credential that `ksproxy start` holds. The agent sends one request with the `http_request` tool, and the word for `ksproxy check` is `http`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Block rules](#block-rules)
- [Examples](#examples)

## Reference

A custom HTTP API: you give the base URL and the credential, and the rules say which requests may be sent.

```json
{
  "targets": {
    "http": [
      {
        "name": "grafana",
        "baseUrl": "https://grafana.example.com",
        "auth": { "bearerEnv": "GRAFANA_TOKEN" },
        "description": "dashboards, read only",
        "allow": ["GET /api/search", "GET /api/dashboards/uid/*", "POST /api/ds/query +body"],
        "block": ["DELETE /...", "regex(.*admin.*)"]
      }
    ]
  }
}
```

`auth` is one of four forms, or left out when the API needs no credential:

| Form | Sends |
|---|---|
| `{ "bearerEnv": NAME }` | `Authorization: Bearer <value>` |
| `{ "basicUserEnv": NAME, "basicPasswordEnv": NAME }` | `Authorization: Basic` with the user and the password |
| `{ "scheme": WORD, "tokenEnv": NAME }` | `Authorization: WORD <value>`, for a service that wants its own word (`GenieKey`, `SSWS`, `Token token=`). `scheme` is letters and `-`, at most 32, then optionally one space and `name=`; no digits. `""` sends the key alone. `Bearer` and `Basic` are refused, with the field to use. A variable that already starts with the word skips the target. |
| `{ "headerName": "X-Api-Key", "headerEnv": NAME }` | that one header with the value. `headerName` is letters, digits and `-`, and may not be `host`, `content-length`, `transfer-encoding`, `connection`, `cookie`, `authorization`, `accept`, `content-type`, `proxy-authorization`, `proxy-connection` or `trailer`, nor a name that makes a server use another method, path or host (`X-HTTP-Method-Override`, `X-Original-URL`, `X-Host` and the like). A name that a server or a proxy reads for another purpose (`Keep-Alive`, `Origin`, `Referer`, `X-Forwarded-For`, `Sec-*`) gives a warning. |

`secretHeaders` and `headers` are optional and may stand beside any `auth`:

```json
{ "name": "datadog", "baseUrl": "https://api.datadoghq.com",
  "secretHeaders": { "DD-API-KEY": "DD_API_KEY", "DD-APPLICATION-KEY": "DD_APP_KEY" },
  "headers": { "X-Team": "team1" }, "allow": ["GET /api/v1/monitor"] }
```

- **`secretHeaders`** maps 1 to 8 header names to variables. A value is printable ASCII, and it is hidden everywhere, as it is, trimmed and inside JSON, and percent-encoded when it has 8 characters or more.
- **`headers`** maps 1 to 16 header names to a plain text of 1 to 256 printable ASCII characters, with no space at its ends. It is not hidden. A value that looks like a secret is refused (`put it in a variable and name it in "secretHeaders"`); a weak match, such as a long random value, only gets a warning and is not hidden, so give every real secret through `secretHeaders`. `Accept` is allowed here and takes the place of ksproxy's own.
- **Refused names**, in any letter case, in both: the connection and body headers (`Host`, `Content-Length`, `Content-Type`, `Accept-Encoding`, `Range`, `Proxy-*` and the like), `Authorization` (use `auth`), `Cookie`, a header that makes a server use another method, path or host than the rule allowed (`X-HTTP-Method-Override`, `X-Original-URL`, `X-Host` and the like), `Origin`, `Referer`, `Forwarded`, `Via`, `X-Real-IP`, `X-Forwarded-*` and `Sec-*`. A name given twice, or also named by `auth.headerName`, is refused too.
- `session.json` and the log hold the names of the headers, never the values.

`block` is optional: a list of rules that refuse a request, whatever `allow` holds (see [Block rules](#block-rules)).

`baseUrl` may use `https` or `http`, for any host, and may not hold a user name, a password, a query or a fragment. TLS is your choice and is never required. With plain `http` to a host other than `localhost`, `127.0.0.1` or `[::1]`, `ksproxy start` and `ksproxy check` warn that any credential, every request and every answer travel without TLS, so that anyone on the way to the server can read them, and the warning asks you to use `https` when the server has it. A scheme other than `http` and `https` is an inventory error. For `https` behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca).

- **Flag and label.** `ksproxy start --http a,b`. Label `http`.
- **Tunnel.** `tunnel` is allowed. No port is opened: each request goes through its own ssh stream to the host and port of `baseUrl` (80 or 443 when it names none), the `Host` header is the real host, and with `https` the certificate is still checked against the real host. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for a tunnelled request. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` names a port forward of the inventory in place of `tunnel`, and the target keeps its own address, which must be the `to` of the port forward. Not both. See [TUNNELS.md](../TUNNELS.md#the-portforwards-section).
- **Tool.** `http_request { target, method, path, query?, body?, timeout_seconds? }`. `method` is 1 to 20 letters, in any letter case; it is sent in upper case. `GET`, `HEAD`, `POST`, `PUT`, `DELETE` and `PATCH` need no rule that names them; any other method, such as `OPTIONS`, needs one, and `CONNECT` is never sent. `path` starts with `/` and has no query. `query` is an object of strings, numbers and booleans. `body` is a JSON object or array.
- **Words and rules.** The words are the method, one word per path segment with its leading slash, and `+body` when a body is sent: `POST /api/ds/query` with a body is `POST`, `/api`, `/ds`, `/query`, `+body`. A word rule is written as a request line: `METHOD /path`, then its endings in any order: `+body` once, and any number of `+key:NAME` and `+query:NAME`. The method is `*` or 1 to 20 upper case letters; `*` stands for the six methods above only. In the path, `*` is one segment, `...` is the rest and only as the last segment, `\*` is a segment that is exactly `*`, and a star inside a longer segment is literal. A rule that ends in `+body` allows a body and needs one. A rule without `+body` refuses a request with a body. `+key:NAME` and `+query:NAME` take no part in the match: they name a key of the body and a query name that would be refused otherwise. NAME has no space and at most 256 characters; `+key:NAME` needs `+body` in the same rule. On an `http` target `+query:NAME` may name only `_method`, `x-http-method-override`, `x-method-override` or `x-http-method`, in any letter case, and no body key is refused, so a rule takes no `+key:`; an ending that names nothing that is refused is an inventory error that says what may be named. A wrong ending, `+key:` without `+body`, and the method `CONNECT` are inventory errors too. When a check refuses a request (a method, a body on `GET` or `HEAD`, a query name, or a fixed refusal of the kind) and no rule allows it, but a rule would allow it with the body the other way (the rule has no `+body` and the request has a body, or the other way round), the refusal says so and names the rule. Else the refusal names the first rule that matched the request and did not name what is refused. When no rule matched, but a rule matches with the body the other way, the reason is what that rule leaves refused: for `["* /x +query:_method"]`, a `GET /x` with a body and `_method` is refused for its body on `GET`. Either way the request does not go to the reviewer. A request that no check refuses and no rule matches is not on the allowlist, as before, and may go to the reviewer. Rules:
  - `GET /api/dashboards/uid/*` allows `GET /api/dashboards/uid/abc` and refuses `GET /api/dashboards/uid/abc/versions` and `DELETE /api/dashboards/uid/abc`.
  - `POST /api/ds/query +body` allows that POST with a JSON body and refuses it without one.
  - `regex(GET /api /v[12] /users)` allows `GET /api/v1/users` and `GET /api/v2/users`. The pattern sees the words, so each segment keeps its slash and is separated by a space.
  - `OPTIONS /api` allows `OPTIONS /api`; `* /api` refuses it, because `*` does not name the method.
  - `GET /api/search +body` allows a GET with a body; `* /api/search +body` refuses it.
  - `POST /api/x +query:_method` allows `POST /api/x` with the query name `_method`, written exactly so.
- **The query.** Rules match the method and the path, and `+body`. Rules never match the query, so a rule that allows a path allows it with any query. The query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method` are refused in any letter case, because many web frameworks read them as the method of the request, unless the rule that matches names the exact name with `+query:NAME`. The reviewer sees the query as one word per name, for example `?q=a+b`, after the words of the path, and its instructions say that these words are the query of the request; the audit log keeps the query too. A query word longer than 200 characters keeps the call from the reviewer. This holds for `http`, `elasticsearch` and `rabbitmq`.
- **Refused unless a rule names them.** A rule names a word when it writes it: a literal method or path segment of a word rule, `+body`, `+key:NAME` and `+query:NAME`. A `regex(...)` rule names the method and the path segments it writes out that stand alone, as [RULES.md](../RULES.md#what-a-rule-opens) says, and `+body` where it writes `\+body` standing alone, which a body on `GET` or `HEAD` needs: `regex(GET /x \+body)` allows `GET /x` with a body, and `regex(GET /x .*)` refuses it. It never names a key or a query name. `*`, `...`, a part of a regex that is not written out, and `"allow": "any"` name nothing. The refusal ends with `the rule RULE matches this request and does not name it`, RULE the first rule that matched the request, or, for a `regex(...)` rule, which may write the word in an alternative that did not match or where it does not stand alone, `the rule RULE matches this request, but not in a way that names it`, or with `no rule of this target matches this request and names it` when no rule matched or the target allows `"any"`, and it never goes to the reviewer:
  - a method outside the six above, unless the rule names the method;
  - a body on `GET` or `HEAD`, unless the rule names the method and ends in `+body`;
  - the query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method`, in any letter case, unless the rule names the exact name with `+query:`.
- **Fixed refusals** (the strict reader, before any rule; no rule passes them):
  - a method that is not 1 to 20 letters, and `CONNECT`;
  - a path that does not start with `/`, is longer than 2048 bytes, holds a space, a control character, `?`, `#`, a backslash, `@` or `;`, has an empty segment (`//` or a slash at the end), or has a segment made only of dots (`.`, `..`, `...`). A servlet container such as Tomcat reads `..;` as `..`, so `;` is refused in every path;
  - a `%` that is not followed by two hex digits, an encoded `/`, `\`, `.`, `;`, `%` or control character (`%2F` and `%3B` included), and an encoding that is not valid UTF-8, such as the overlong `%C0%AE`;
  - a character in a path outside letters, digits and `- . _ ~ ! $ & ' ( ) * + , = : %`;
  - a query with more than 50 names, an empty name, a name longer than 256 characters, a name or value with a control character, a value longer than 2048 characters or a value that is not a string, a finite number or a boolean;
  - a body that is not an object or array, is nested more than 64 levels deep, or is larger than 64 KiB;
  - an unknown field in the request;
  - a path that would leave the base URL.
- **Never reviewed.** A request with a body, because the reviewer sees only the words.
- **Installed on the machine.** Nothing.
- **Secrets in a header.** A bearer token, header value or API key must be printable ASCII, a basic-auth user name may not hold `:`, and neither basic value may hold a control character. Otherwise the target is `SKIPPED` with `<VAR> holds a character that is not allowed`. A secret value is also hidden as a JSON body writes it (a quote, a backslash and the control characters escaped, a slash escaped as PHP does, and the signs less-than, greater-than and ampersand escaped as Go and Rails do).
- **Limits.** The agent sets no header and no host: the host, port and scheme come from `baseUrl`. A redirect is not followed and is an error. The reply is `HTTP <status>`, the content type, an empty line and the body as text, cut at the output limit (256 KiB by default). The exit code is 0 for a status 200 to 299 and 1 otherwise. The agent sees only this. In the log, such a call shows the status of the answer, such as `404`, in place of `ok` or `exit 1`, also for a redirect; a call that got no answer, or a 2xx answer that was cut off, keeps `exit 1` (and a call that ran out of time `TIMEOUT`). This holds for `elasticsearch` and `rabbitmq` too. The common time limit applies. The secret values, and for basic auth the user and password in base64 as the header sends them, are replaced by `[hidden]` in the reply. When the reply did not end on its own, because the time limit came or the stream broke, its end is left out as said under "Reply" in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), so a secret that the end cut shows no piece.

## Block rules

`block` is an optional list of rules, written like the rules of `allow` (word rules and `regex(...)` rules) but without an ending. A request that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that names its method, its `+body` or a query name, `"allow": "any"` and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`. It is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every request as before. With `block`, a request is either refused with this text, or decided exactly as it would be without the field: `block` never allows anything.

```json
{
  "name": "shop",
  "baseUrl": "https://web1.example.com",
  "auth": { "bearerEnv": "SHOP_TOKEN" },
  "allow": ["GET /api/...", "POST /api/orders +body", "DELETE /api/orders/*"],
  "block": ["DELETE /api/orders/archive", "regex(.*admin.*)"]
}
```

- **What a block rule sees.** The very words that an `allow` rule sees: the method in capital letters (the reader turns `delete` into `DELETE`, so the letter case of the method never matters), one word per path segment with its leading `/`, and `+body` when the request has a body. A word rule is matched as in `allow`: `*` as the method is any method, also one outside the six that `allow` must name, such as `OPTIONS`; `*` in the path is one segment, and `...` the rest of the path. A block word rule has no `+body`, so it blocks the request with a body and without one. A `regex(...)` rule is tried on the words joined by single spaces, once with `+body` and, when the request has a body, once without it, and a match of either blocks: `regex(POST /api /orders)` blocks `POST /api/orders` with a body and without one. The block list is tried right after the reader and before everything else. So a request that the reader refuses (see "Fixed refusals" above) gets the text of the reader, and every other request that a block rule matches gets the block text, also when it would be refused for its method, for a body on `GET` or for a query name. When several rules match, the refusal names the first of the list.
- **No ending.** A block word rule with a word after the path that starts with `+` (`+body`, `+key:NAME`, `+query:NAME`, in any letter case, after any white space) is an inventory error: `http "NAME": block[N]: a block rule takes no ending: it blocks the request whatever comes with it`. Every other form that `allow` refuses is an error too, so that no block rule silently matches nothing: `block[N]: a block rule is a method and a path, for example GET /api/search, with no ending`, for a method in small letters, a path without its leading `/`, an empty segment, `...` that is not last or a word after the path; and `CONNECT`, with the error of `allow`.
- **`+body` in a `regex(...)` rule.** `+body` is a word of a request with a body, and a regex rule is tried on the words with it, so `regex(POST /api /orders \+body)` blocks that request with a body and not without one. This is what the pattern says, and gets no error and no warning. `+key:` and `+query:` are never words of a request: a pattern that holds `\+key:`, `[+]key:`, `\+query:` or `[+]query:`, in any letter case, matches only a path segment that holds that text (`+` and `:` may stand in a segment), and gets the warning `block[N]: this pattern looks for +key: or +query:, which are part of a rule and never of the words of a request; it matches only a path segment that holds it` at `ksproxy start` and `ksproxy check`. Other spellings of a plus sign are not seen.
- **A block rule that never matches.** `ksproxy start` and `ksproxy check` warn, when it is sure:
  - `block[N]: this rule never blocks anything: every request with this path is refused before any rule: REASON`, for a word rule whose path the reader refuses, such as `GET /a;b`, `GET /x/../y`, `GET /a%2Fb` or `GET /a?b` (the query is never part of the path), REASON the text of the reader;
  - for a `regex(...)` rule, the warnings below. A pattern sees the method in capital letters, then each path segment with its leading `/`, joined by single spaces, and `+body` last when there is a body. "Written" means a plain character of the pattern, outside a class `[...]` and outside a lookaround, that is not made optional by `?`, `*` or `{0}`, in a part of the pattern that every match goes through: not inside `|`, and not inside a group that is optional. Such a pattern can never match anything:
    - `block[N]: this pattern never matches: the words of a request are the method in capital letters, then each path segment with its leading "/"`, when every alternative of the pattern (after an optional `^`, and looking into a plain group at the start) starts with letters, one of them a small letter, as `regex(delete.*)`, `regex(Delete.*)`, `regex(get|post)` or `regex((?:delete|put) .*)`; or with capitals (or nothing), a space, and a letter, a digit, `_` or `-`, as `regex(DELETE api.*)`. A group of flags is not looked into: `regex((?i:delete) .*)` matches `DELETE` and gets no warning;
    - `block[N]: this pattern writes "PIECE": a path is matched one segment at a time, each with its "/", with a space between them; write "SUGGESTION"`, when the pattern writes a `/` right after a character that a segment may hold (a letter, a digit, or one of `- . _ ~ ! $ & ' ( ) * + , = : %`, written as itself or escaped): a segment holds no `/`. `regex(DELETE /api/users/.*)` gets `this pattern writes "api/users": ... write "/api /users"`, and `regex(.*/api/admin.*)` the same for `api/admin`;
    - `block[N]: this pattern writes two spaces in a row, which never match: the words of a request are joined by single spaces`, as `regex(DELETE  /x)`;
    - after the method, every word of a request starts with `/` or is `+body`, so a space followed by a letter, a digit, `_` or `-` never matches. A plain `+` after a space repeats the space, the likely mistake when a word rule is copied into a pattern: `regex(POST /api /orders +body)` gets `block[N]: this pattern writes " +body" with a plain "+", which repeats the space: write " \+body"`. Any other such place, as `regex(DELETE /api users)` or `regex(.* delete .*)`, gets `block[N]: this pattern writes " users" with no "/" after the space, which never matches: after the method, every word of a request starts with "/" or is +body`; the piece is quoted as the pattern writes it, so `regex(GET /x +users)` gets `" +users"`. When the start is already warned about (`regex(DELETE x.*)`), only the start warning is given. A space before `/`, `\+`, `.`, a group, a class, `\S` or an optional letter gets no warning;
    - `block[N]: this pattern writes "%2f", which never matches: the reader refuses an encoded "/" in a path` (or `"%2F"`), when the pattern writes `%2f` or `%2F` outside a group that turns on the flag `i`.

    These warnings say only what is sure, so many patterns that never match get none: a pattern with `|` at the top (only the start is judged there), a class (`regex(GET /a[/]b)` matches nothing and gets no warning), an escape such as `\x2f` or `\s`, a lookaround, a character that no path holds (`@`). The patterns `regex(DELETE /api /users /.*)`, `regex(.*/admin.*)` and `regex(.* /_bulk)` do match and get no warning.
- **Slow patterns and long requests.** A `regex(...)` block rule that takes longer than 100 ms on a request counts as matching: the request is refused, and the text says that the rule was too slow. A request whose words, joined by single spaces, are longer than 1000 characters is refused by every `regex(...)` block rule: `blocked for this target: the command is longer than 1000 characters, so the rule block[N] RULE counts as matching`. What is counted: the method, a space, then each path segment with its `/`, separated by single spaces, and ` +body` at the end when the request has a body. So `GET` with a path of one segment of 995 characters (the path `/` and 995 characters) is 1000 and passes, and one of 996 characters is 1001 and is refused; each more segment adds one space, and a body adds six characters. A path may be 2048 bytes long, so this happens on this kind. A path holds only ASCII characters: the reader refuses any other character, such as an emoji, which must be written as percent codes (`%F0%9F%98%80`, 12 characters), so each character counts one. A word rule has no such limit. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that allows nothing.** When a block rule matches every request that an `allow` rule matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] blocks every command it matches`: `allow` `POST /api/orders +body` and `block` `POST /api/...` warn. The endings of the `allow` rule take no part in this test, and a `regex(...)` rule is judged only against a rule with the same text: no warning when it is not sure. The warnings of the block rules come first, in their order, then those of `allow`.
- **The agent is told.** The notes of the target hold one line after the allowed requests: `- Blocked requests: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty.
- **No second judgement.** `perform` reads the input again with the same reader and sends the method, the path, the query and the body that `decide` saw, and a redirect is not followed, so no request is judged with other words. The body on `GET` and the query names are judged inside `decide`, after the block list. `ksproxy check http NAME METHOD PATH [+body]` goes through `decide` too.

### What a block rule does not see

A block list is a list of words, so it is only as strong as `allow` is narrow. On this kind a narrow `allow` is the main guard, with the rights of the credential, and `block` is a second one. With a wide `allow`, the same thing can often be reached in a form that a block rule does not see. Here are examples, not every form; each is pinned by a test in `test/http-block.test.js` as it really decides:

- **The query.** It is never in the words, so no rule sees it, `regex(.*secret.*)` included: `GET /api/x` with the query `q=secret` is not blocked. A method override in the query, `POST /api/x` with `_method=DELETE`, is a `POST` to the rules: under the rule `POST /api/x +query:_method`, the block rule `DELETE /api/x` does not see it (without such a rule the request is refused anyway).
- **The body.** It is never in the words: under `POST /api/graphql +body`, `regex(.*delete.*)` does not see a body that deletes.
- **The letter case of a path segment.** Segments are compared as written: `GET /api/secret` and `regex(.*secret.*)` do not see `/api/SECRET` or `/api/Secret`, which a server may take as the same path. A pattern may list both: `regex(.*[Ss]ecret.*)`.
- **A percent code.** A letter written as a percent code is another word: `GET /api/logs` does not see `/api/%6Cogs`. The letter case of a percent code too: `GET /api/caf%C3%A9` does not see `/api/caf%c3%a9`.
- **Forms that never reach the server.** A slash at the end, `//`, `.` and `..` segments, an encoded `/`, `\`, `.`, `;` or `%`, and `;` are refused by the reader before any rule, with the text of the reader, so they are no way around a block rule.
- **A dot or a format suffix.** A segment is compared whole: `DELETE /api/x` does not see `DELETE /api/x.`, and `GET /api/orders/1` does not see `GET /api/orders/1.json`, which many servers read as the same thing.
- **`*` and a longer path.** `*` is one segment, whatever it starts with (no word of a request starts with `-`): `PATCH /api/*` blocks `PATCH /api/-x`. It does not block a longer path: `DELETE /api/*` does not see `DELETE /api/x/y`. To block whatever follows, end the rule with `...`.
- **The spaces of a pattern.** A pattern sees each segment with its `/`, separated by a space: `regex(.*api/x.*)` never matches; write `regex(.*/api /x.*)`.
- **`/*` in a pattern.** In a pattern, `*` repeats the character before it, so `regex(DELETE /api/*)` means `/api` followed by any number of slashes: it blocks `DELETE /api` and nothing under it, and gets no warning, since it does match. To block `/api` and everything under it, write the word rule `DELETE /api/...` or `regex(DELETE /api|DELETE /api /.*)`. (`regex(DELETE /api( /.*)?)` does the same but gets the slow-pattern warning.)
- **Words that cannot happen.** The reader refuses an empty segment, a space and every control character, and a path holds only ASCII characters (others are percent-encoded), so an empty word, a word with a space or a line break, and a character outside the first plane cannot happen on this kind.
- **What the words do not hold cannot be blocked.** The host and port of `baseUrl`, the credential, the headers, the query and the body.

To refuse a word wherever it stands in the method and the path, write `regex(.*WORD.*)`, for example `regex(.*admin.*)`: it sees the method and the path segments, never the query or the body.

## Examples

Any HTTP API. `ksproxy start` holds the credential and sends each request. A rule is a method and a path; in `ksproxy check`, the word `+body` stands for a JSON body.

**Read-only:** read dashboards from Grafana.

```json
{
  "name": "grafana",
  "baseUrl": "https://grafana.example.com",
  "auth": { "bearerEnv": "GRAFANA_TOKEN" },
  "description": "dashboards, read only",
  "allow": ["GET /api/search", "GET /api/dashboards/uid/*", "GET /api/annotations"]
}
```

- **Can do:** search dashboards, read one dashboard by its uid, and list annotations.
- **Allowed:** `ksproxy check http grafana GET /api/dashboards/uid/shop-overview`
- **Refused:** `ksproxy check http grafana DELETE /api/dashboards/uid/shop-overview`: no rule allows `DELETE`.
- **Safety:** a rule sees the method and the path, never the query. Use a service account token with the Viewer role, so that the token cannot change anything either.

**Read and write:** the same reads, and annotations may be added, for example to mark a deploy.

```json
{
  "name": "grafana-notes",
  "baseUrl": "https://grafana.example.com",
  "auth": { "bearerEnv": "GRAFANA_NOTES_TOKEN" },
  "description": "dashboards, may add annotations",
  "allow": ["GET /api/search", "GET /api/dashboards/uid/*", "GET /api/annotations", "POST /api/annotations +body"]
}
```

- **Can do:** the reads above, and create an annotation from a JSON body.
- **Allowed:** `ksproxy check http grafana-notes POST /api/annotations +body`
- **Refused:** `ksproxy check http grafana-notes DELETE /api/annotations/17`: no rule allows `DELETE`.
- **Safety:** `+body` allows any JSON body, because a rule cannot see what the body says. Give the token only the right to write annotations.

**Behind a server:** the read-only target of this kind, for a Grafana that only `bastion1` can reach.

```json
{
  "name": "grafana-via",
  "baseUrl": "https://grafana.internal.example.com",
  "auth": { "bearerEnv": "GRAFANA_TOKEN" },
  "tunnel": {
    "host": "bastion1"
  },
  "description": "dashboards through bastion1, read only",
  "allow": ["GET /api/search", "GET /api/dashboards/uid/*"]
}
```

No loopback port is opened for `http`: each request goes through the ssh stream. The certificate of an `https` URL is still checked against `grafana.internal.example.com`, and a plain `http` URL is allowed but gets a warning. See [TUNNELS.md](../TUNNELS.md).
