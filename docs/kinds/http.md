# The http kind

Send one request to a custom HTTP API, with a credential that `ksproxy start` holds. The agent uses the `http_request` tool. The word for `ksproxy check` is `http`. What every service kind shares: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common). Rule tokens: [RULES.md](../RULES.md#rule-tokens). What these kinds do not protect against: [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against). The same engine runs [elasticsearch](elasticsearch.md) and [rabbitmq](rabbitmq.md).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How a request arrives](#how-a-request-arrives)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One request per call.** A rule is a method and a path, such as `GET /api/search`. A request that no rule allows is not on the allowlist, and may go to the reviewer when the target has `review`.
- **The agent never holds the credential.** It sets no host, port, scheme or header either: they come from `baseUrl`.
- **Rules never see the query or what a body says.** The rights of the token are the real boundary.

> [!WARNING]
> Give the target a token that can do only what you accept (for Grafana, a service account with the Viewer role). A rule cannot see what a body says.

## Set it up

1. Remember the token, hidden, in your own terminal: `ksproxy secrets set GRAFANA_TOKEN`. Or skip this: `start` asks once. Other sources: [SECRETS.md](../SECRETS.md#the-four-sources).
2. Add the API under `http` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "http": [
         {
           "name": "grafana",
           "baseUrl": "https://grafana.example.com",
           "credentials": { "token": { "from": "secret", "key": "GRAFANA_TOKEN" } },
           "allow": ["GET /api/search", "GET /api/dashboards/uid/*"]
         }
       ]
     }
   }
   ```

3. Test a rule. Nothing is opened. The query cannot be tried here:

   ```
   $ ksproxy check http grafana GET /api/dashboards/uid/abc
   ALLOWED by rule: GET /api/dashboards/uid/*
   $ ksproxy check http grafana DELETE /api/dashboards/uid/abc
   DENIED: not on the allowlist for this target. Allowed: GET /api/search; GET /api/dashboards/uid/*
   ```

4. Check the connection: `ksproxy doctor --http grafana`
5. Open it: `ksproxy start --http grafana`

> [!TIP]
> To give the agent more, add a rule and run `ksproxy check` again. Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `baseUrl` | `https` or `http`, for any host. No user name, password, query or fragment. Any other scheme is an inventory error. |
| `credentials` | Optional. The keys below. Leave it out when the API needs no credential. |
| `headers` | Optional. 1 to 16 header names, each to a plain text. Not hidden. |
| `allow` | Rules: `METHOD /path`, then optional endings. A list, or `"any"`. |
| `block` | Optional. Rules that refuse a request whatever `allow` holds. [Block rules](#block-rules) |
| `tunnel` | Optional. Reach the API through a server. [TUNNELS.md](../TUNNELS.md#what-each-kind-does) |
| `portforward` | Optional. The name of a port forward, in place of `tunnel`. The target keeps its own address, which must be the `to` of the port forward. Not both. [TUNNELS.md](../PORTFORWARDS.md#in-short) |

Flag and label: `ksproxy start --http a,b`, label `http`. Nothing is installed on the machine.

**The keys of `credentials`.** Each value but a plain `user` says where it comes from: [SECRETS.md](../SECRETS.md#the-four-sources).

| Key | Sends |
|---|---|
| `token` | `Authorization: Bearer <value>` |
| `scheme` with `token` | `Authorization: WORD <value>`, for a service with its own word (`GenieKey`, `SSWS`, `Token token=`). `scheme` is a plain text, `Bearer` when left out. |
| `user` with `password` | `Authorization: Basic` with the two. `user` may be a plain text. |
| `headers` | 1 to 8 header names, each to a source, such as `X-Api-Key`. Hidden everywhere. May stand beside any of the above. |

Give `token`, or `user` with `password`, not both.

Old fields: `auth` (`bearerEnv`, `basicUserEnv` with `basicPasswordEnv`, `scheme` with `tokenEnv`, `headerName` with `headerEnv`) and `secretHeaders` still work with a warning until 1.0: [The old fields](../SECRETS.md#the-old-fields).

<details>
<summary>Rules for `scheme`, and for the old `auth.headerName`</summary>

- **`scheme`** is letters and `-`, at most 32, then optionally one space and `name=`; no digits. `""` sends the token alone. `Basic` is refused: `credentials.scheme: Basic is sent by credentials.user and credentials.password`. `bearer` in another letter case is refused: leave `scheme` out. A value that already starts with the word skips the target.
- **`auth.headerName`** (old) is letters, digits and `-`, and may not be `host`, `content-length`, `transfer-encoding`, `connection`, `cookie`, `authorization`, `accept`, `content-type`, `proxy-authorization`, `proxy-connection` or `trailer`, nor a name that makes a server use another method, path or host (`X-HTTP-Method-Override`, `X-Original-URL`, `X-Host` and the like). A name that a server or a proxy reads for another purpose (`Keep-Alive`, `Origin`, `Referer`, `X-Forwarded-For`, `Sec-*`) gives a warning. In `credentials.headers` the refused names are those of the fold below.

</details>

**Extra headers.** `credentials.headers` and the plain `headers` may stand beside a token or a user and password:

```json
{
  "name": "datadog",
  "baseUrl": "https://api.datadoghq.com",
  "credentials": {
    "headers": {
      "DD-API-KEY": { "from": "secret", "key": "DD_API_KEY" },
      "DD-APPLICATION-KEY": { "from": "secret", "key": "DD_APP_KEY" }
    }
  },
  "headers": { "X-Team": "team1" },
  "allow": ["GET /api/v1/monitor"]
}
```

- **Never in the files.** `session.json` and the log hold the names of the headers, never the values.

> [!WARNING]
> `baseUrl` with plain `http` to a host other than `localhost`, `127.0.0.1` or `[::1]` sends the credential, every request and every answer without TLS. TLS is your choice and is never required: use `https` when the server has it. Behind a proxy that replaces certificates: [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca).

<details>
<summary>Header values, refused header names, and the characters a secret may hold</summary>

- **`credentials.headers` values** are printable ASCII. They are hidden everywhere: as they are, trimmed, inside JSON, and percent-encoded when they have 8 characters or more.
- **`headers` values** are 1 to 256 printable ASCII characters, with no space at the ends. `Accept` is allowed and takes the place of ksproxy's own.
- **Refused names.** A header name that makes a server use another method, path or host than the rule allowed (`X-HTTP-Method-Override`, `X-Original-URL`, `X-Host` and the like), `Authorization` (use `credentials.token`, or `user` with `password`), `Cookie` and the connection and body headers are refused. The full list is in the fold below.
- **A plain `headers` value that looks like a secret is refused:** `put it in a variable and name it in "secretHeaders"`. Give it under `credentials.headers`. A weak match, such as a long random value, is sent as written and is not hidden. Give every real secret through `credentials.headers`.
- **Refused names,** in any letter case, in `headers` and `credentials.headers`: the connection and body headers (`Host`, `Content-Length`, `Content-Type`, `Accept-Encoding`, `Range`, `Proxy-*` and the like), `Authorization` (use `credentials.token`, or `user` with `password`), `Cookie`, a header that makes a server use another method, path or host than the rule allowed (`X-HTTP-Method-Override`, `X-Original-URL`, `X-Host` and the like), `Origin`, `Referer`, `Forwarded`, `Via`, `X-Real-IP`, `X-Forwarded-*` and `Sec-*`. A name given twice, in one object or in both, is refused too.
- **Secrets in a header.** A bearer token, header value or API key must be printable ASCII, a basic-auth user name may not hold `:`, and neither basic value may hold a control character. Otherwise the target is `SKIPPED` with `<SOURCE> holds a character that cannot be used in a header`, such as `env SHOP_TOKEN holds a character that cannot be used in a header`. It never holds the value; an old field names its variable. A secret value is also hidden as a JSON body writes it (a quote, a backslash and the control characters escaped, a slash escaped as PHP does, and the signs less-than, greater-than and ampersand escaped as Go and Rails do).

</details>

**Behind a server.** With `tunnel`, no port is opened: each request goes through its own ssh stream to the host and port of `baseUrl` (80 or 443 when it names none). The `Host` header is the real host, and with `https` the certificate is still checked against the real host. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for a tunnelled request.

## How a request arrives

The tool is `http_request { target, method, path, query?, body?, timeout_seconds? }`.

- **`method`** is 1 to 20 letters, in any letter case, and is sent in upper case. `GET`, `HEAD`, `POST`, `PUT`, `DELETE` and `PATCH` need no rule that names them. Any other method, such as `OPTIONS`, needs one. `CONNECT` is never sent.
- **`path`** starts with `/` and has no query.
- **`query`** is an object of strings, numbers and booleans.
- **`body`** is a JSON object or array.
- **The words** are the method, one word per path segment with its leading slash, and `+body` when a body is sent. `POST /api/ds/query` with a body is `POST`, `/api`, `/ds`, `/query`, `+body`.

**Writing a rule.** `METHOD /path`, then its endings in any order: `+body` once, and any number of `+key:NAME` and `+query:NAME`.

| Part | Means |
|---|---|
| Method | `*` (the six methods above only) or 1 to 20 upper case letters. |
| Path `*` | One segment. |
| Path `...` | The rest, and only as the last segment. |
| Path `\*` | A segment that is exactly `*`. A star inside a longer segment is literal. |
| `+body` | Allows a body and needs one. A rule without `+body` refuses a request with a body. |
| `+query:NAME` | Names a query name that would be refused otherwise. Only `_method`, `x-http-method-override`, `x-method-override` and `x-http-method`, in any letter case. |
| `+key:NAME` | Never on this kind: no field of the body is refused, so a rule takes no `+key:`. |

- `GET /api/dashboards/uid/*` allows `GET /api/dashboards/uid/abc`. It refuses `GET /api/dashboards/uid/abc/versions` and `DELETE /api/dashboards/uid/abc`.
- `POST /api/ds/query +body` allows that POST with a JSON body and refuses it without one.
- `regex(GET /api /v[12] /users)` allows `GET /api/v1/users` and `GET /api/v2/users`. The pattern sees the words, so each segment keeps its slash and is separated by a space.

> [!IMPORTANT]
> **Rules never match the query.** A rule that allows a path allows it with any query. The query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method` are refused in any letter case, because many web frameworks read them as the method, unless the matching rule names the exact name with `+query:NAME`.

**Refused unless a rule names them.** A rule names a word when it writes it: a literal method or path segment, `+body`, `+key:NAME` or `+query:NAME`. `*`, `...`, a part of a regex that is not written out, and `"allow": "any"` name nothing. These are refused, and never go to the reviewer. A servlet container such as Tomcat reads `..;` as `..`, so `;` is refused in every path:

- **A method outside the six,** unless the rule names the method.
- **A body on `GET` or `HEAD`,** unless the rule names the method and ends in `+body`.
- **The four query names above,** unless the rule names the exact name with `+query:`.

**Fixed refusals.** The strict reader refuses a bad method, path, percent code, query or body before any rule, and no rule passes them. The full list is in the fold below.

**Never reviewed.** A request with a body, because the reviewer sees only the words.

**The reply** is `HTTP <status>`, the content type, an empty line and the body as text, cut at the output limit (256 KiB by default). The exit code is 0 for a status 200 to 299 and 1 otherwise.

- **No redirect is followed.** A redirect is an error.
- **Secrets are replaced by `[hidden]`,** and for basic auth the user and password in base64 as the header sends them. A reply that did not end on its own loses its end, so a secret that the end cut shows no piece ([Reply](../SERVICES.md#the-reply)).

<details>
<summary>Fixed refusals, and more about rules and the log</summary>

**Fixed refusals** (the strict reader, before any rule; no rule passes them):

- **Method:** not 1 to 20 letters, or `CONNECT`.
- **Path:** does not start with `/`, is longer than 2048 bytes, holds a space, a control character, `?`, `#`, a backslash, `@` or `;`, has an empty segment (`//` or a slash at the end), or has a segment made only of dots (`.`, `..`, `...`). A servlet container such as Tomcat reads `..;` as `..`, so `;` is refused in every path. A character outside letters, digits and `- . _ ~ ! $ & ' ( ) * + , = : %` is refused too.
- **Percent codes:** a `%` without two hex digits, an encoded `/`, `\`, `.`, `;`, `%` or control character (`%2F` and `%3B` included), and an encoding that is not valid UTF-8, such as the overlong `%C0%AE`.
- **Query:** more than 50 names, an empty name, a name longer than 256 characters, a control character, a value longer than 2048 characters, or a value that is not a string, a finite number or a boolean.
- **Body:** not an object or array, nested more than 64 levels, or larger than 64 KiB.
- **Other:** an unknown field in the request, and a path that would leave the base URL.

- **When a check refuses and a rule would allow the other body form.** When a check refuses a request (a method, a body on `GET` or `HEAD`, a query name, or a fixed refusal of the kind) and no rule allows it, but a rule would allow it with the body the other way (the rule has no `+body` and the request has a body, or the other way round), the refusal says so and names the rule. Else the refusal names the first rule that matched the request and did not name what is refused. When no rule matched, but a rule matches with the body the other way, the reason is what that rule leaves refused: for `["* /x +query:_method"]`, a `GET /x` with a body and `_method` is refused for its body on `GET`. Either way the request does not go to the reviewer. A request that no check refuses and no rule matches is not on the allowlist, as before, and may go to the reviewer.
- **What `+key:` and `+query:` do.** They take no part in the match: they name a key of the body and a query name that would be refused otherwise. NAME has no space and at most 256 characters; `+key:NAME` needs `+body` in the same rule. On an `http` target `+query:NAME` may name only the four names above, and an ending that names nothing that is refused is an inventory error that says what may be named. A wrong ending, `+key:` without `+body`, and the method `CONNECT` are inventory errors too.
- **A `regex(...)` rule and the names.** It names the method and the path segments it writes out that stand alone, as [RULES.md](../RULES.md#what-a-rule-opens) says, and `+body` where it writes `\+body` standing alone, which a body on `GET` or `HEAD` needs: `regex(GET /x \+body)` allows `GET /x` with a body, and `regex(GET /x .*)` refuses it. It never names a key or a query name.
- **How the refusal ends.** `the rule RULE matches this request and does not name it`, RULE the first rule that matched the request. For a `regex(...)` rule, which may write the word in an alternative that did not match or where it does not stand alone: `the rule RULE matches this request, but not in a way that names it`. When no rule matched or the target allows `"any"`: `no rule of this target matches this request and names it`.
- **The query for the reviewer and the log.** The reviewer sees the query as one word per name, for example `?q=a+b`, after the words of the path, and its instructions say that these words are the query of the request. The audit log keeps the query too. A query word longer than 200 characters keeps the call from the reviewer. This holds for `http`, `elasticsearch` and `rabbitmq`.
- **The status in the log.** Such a call shows the status of the answer, such as `404`, in place of `ok` or `exit 1`, also for a redirect. A call that got no answer, or a 2xx answer that was cut off, keeps `exit 1`, and a call that ran out of time `TIMEOUT`. This holds for `elasticsearch` and `rabbitmq` too.
- **Time and limits.** The common time limit applies. The agent sees only the reply.
- **More rules.** `OPTIONS /api` allows `OPTIONS /api`. `* /api` refuses it, because `*` does not name the method. `GET /api/search +body` allows a GET with a body. `* /api/search +body` refuses it. `POST /api/x +query:_method` allows `POST /api/x` with the query name `_method`, written exactly so.

</details>

## Block rules

`block` is a list of rules, written like those of `allow` (word rules and `regex(...)` rules) but without an ending. A request that one of them matches is refused whatever `allow` holds. The refusal is `refused for this target by the rule block[N]: RULE`, with the short text `blocked`.

- **Never reviewed.** A reviewer cannot approve a blocked request, and a rule that names its method, its `+body` or a query name, `"allow": "any"` and `review` change nothing.
- **It never allows anything.** With `block`, a request is either refused with this text, or decided exactly as it would be without the field. A target without `block`, or with `[]`, is unchanged.
- **No ending.** A block word rule with a word after the path that starts with `+` (`+body`, `+key:NAME`, `+query:NAME`, in any letter case, after any white space) is an inventory error: `http "NAME": block[N]: a block rule takes no ending: it refuses the request whatever comes with it`.
- **The agent is told.** The notes of the target hold one line after the allowed requests: `- Block rules: RULE; RULE (a request that matches one is refused whatever is allowed, and is never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty.

```json
{
  "name": "shop",
  "baseUrl": "https://web1.example.com",
  "credentials": { "token": { "from": "secret", "key": "SHOP_TOKEN" } },
  "allow": ["GET /api/...", "POST /api/orders +body", "DELETE /api/orders/*"],
  "block": ["DELETE /api/orders/archive", "regex(.*admin.*)"]
}
```

**What a block rule sees.** The very words an `allow` rule sees: the method in capital letters (the reader turns `delete` into `DELETE`, so the letter case of the method never matters), one word per path segment with its leading `/`, and `+body` when the request has a body.

- **Word rule:** `*` as the method is any method, also one that `allow` must name, such as `OPTIONS`. `*` in the path is one segment, `...` the rest. It has no `+body`, so it blocks a request with a body and without one.
- **`regex(...)` rule:** tried on the words joined by single spaces, once with `+body` and, when the request has a body, once without. A match of either blocks: `regex(POST /api /orders)` blocks `POST /api/orders` with a body and without one.
- **Order:** the block list is tried right after the reader, and the refusal names the first rule that matches. No request is judged with other words than these: see the fold.

<details>
<summary>Order, block rules that never match, slow patterns and long requests</summary>

- **Order.** A request the reader refuses gets the text of the reader. Every other request that a block rule matches gets the block text, also when it would be refused for its method, for a body on `GET` or for a query name. When several rules match, the refusal names the first.
- **No second judgement.** `perform` reads the input again with the same reader and sends the method, the path, the query and the body that `decide` saw, and a redirect is not followed, so no request is judged with other words. The body on `GET` and the query names are judged inside `decide`, after the block list. `ksproxy check http NAME METHOD PATH [+body]` goes through `decide` too.
- **Every error of `allow` that a block rule shares.** No block rule silently matches nothing. `block[N]: a block rule is a method and a path, for example GET /api/search, with no ending` for a method in small letters, a path without its leading `/`, an empty segment, `...` that is not last or a word after the path. `CONNECT` gets the error of `allow`.
- **`+body` in a `regex(...)` rule.** `+body` is a word of a request with a body, and a regex rule is tried on the words with it, so `regex(POST /api /orders \+body)` blocks that request with a body and not without one. This gets no error and no warning. `+key:` and `+query:` are never words of a request: a pattern that holds `\+key:`, `[+]key:`, `\+query:` or `[+]query:`, in any letter case, matches only a path segment that holds that text, and gets the warning `block[N]: this pattern looks for +key: or +query:, which are part of a rule and never of the words of a request; it matches only a path segment that holds it` at `ksproxy start` and `ksproxy check`. Other spellings of a plus sign are not seen.
- **Word rule that never blocks.** `ksproxy start` and `ksproxy check` warn `block[N]: this rule never refuses anything: every request with this path is refused before any rule: REASON`, for a word rule whose path the reader refuses, such as `GET /a;b`, `GET /x/../y`, `GET /a%2Fb` or `GET /a?b` (the query is never part of the path), REASON the text of the reader.
- **A `regex(...)` rule that never matches.** A pattern sees the method in capital letters, then each path segment with its leading `/`, joined by single spaces, and `+body` last when there is a body. "Written" means a plain character of the pattern, outside a class `[...]` and outside a lookaround, that is not made optional by `?`, `*` or `{0}`, in a part that every match goes through: not inside `|`, and not inside a group that is optional. The warnings, when it is sure:
  - `block[N]: this pattern never matches: the words of a request are the method in capital letters, then each path segment with its leading "/"`, when every alternative of the pattern (after an optional `^`, and looking into a plain group at the start) starts with letters, one of them a small letter, as `regex(delete.*)`, `regex(Delete.*)`, `regex(get|post)` or `regex((?:delete|put) .*)`; or with capitals (or nothing), a space, and a letter, a digit, `_` or `-`, as `regex(DELETE api.*)`. A group of flags is not looked into: `regex((?i:delete) .*)` matches `DELETE` and gets no warning.
  - `block[N]: this pattern writes "PIECE": a path is matched one segment at a time, each with its "/", with a space between them; write "SUGGESTION"`, when the pattern writes a `/` right after a character that a segment may hold (a letter, a digit, or one of `- . _ ~ ! $ & ' ( ) * + , = : %`, written as itself or escaped): a segment holds no `/`. `regex(DELETE /api/users/.*)` gets `this pattern writes "api/users": ... write "/api /users"`, and `regex(.*/api/admin.*)` the same for `api/admin`.
  - `block[N]: this pattern writes two spaces in a row, which never match: the words of a request are joined by single spaces`, as `regex(DELETE  /x)`.
  - After the method, every word of a request starts with `/` or is `+body`, so a space followed by a letter, a digit, `_` or `-` never matches. A plain `+` after a space repeats the space, the likely mistake when a word rule is copied into a pattern: `regex(POST /api /orders +body)` gets `block[N]: this pattern writes " +body" with a plain "+", which repeats the space: write " \+body"`. Any other such place, as `regex(DELETE /api users)` or `regex(.* delete .*)`, gets `block[N]: this pattern writes " users" with no "/" after the space, which never matches: after the method, every word of a request starts with "/" or is +body`; the piece is quoted as the pattern writes it, so `regex(GET /x +users)` gets `" +users"`. When the start is already warned about (`regex(DELETE x.*)`), only the start warning is given. A space before `/`, `\+`, `.`, a group, a class, `\S` or an optional letter gets no warning.
  - `block[N]: this pattern writes "%2f", which never matches: the reader refuses an encoded "/" in a path` (or `"%2F"`), when the pattern writes `%2f` or `%2F` outside a group that turns on the flag `i`.
  - These warnings say only what is sure, so many patterns that never match get none: a pattern with `|` at the top (only the start is judged there), a class (`regex(GET /a[/]b)` matches nothing and gets no warning), an escape such as `\x2f` or `\s`, a lookaround, a character that no path holds (`@`). The patterns `regex(DELETE /api /users /.*)`, `regex(.*/admin.*)` and `regex(.* /_bulk)` do match and get no warning.
- **Slow patterns.** A `regex(...)` block rule that takes longer than 100 ms on a request counts as matching: the request is refused, and the text says that the rule was too slow. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **Long requests.** A request whose words, joined by single spaces, are longer than 1000 characters is refused by every `regex(...)` block rule: `refused for this target: the command is longer than 1000 characters, so the rule block[N] "RULE" counts as matching`. What is counted: the method, a space, then each path segment with its `/`, separated by single spaces, and ` +body` at the end when the request has a body. So `GET` with a path of one segment of 995 characters (the path `/` and 995 characters) is 1000 and passes, and one of 996 characters is 1001 and is refused; each more segment adds one space, and a body adds six characters. A path may be 2048 bytes long, so this happens on this kind. A path holds only ASCII characters: the reader refuses any other character, such as an emoji, which must be written as percent codes (`%F0%9F%98%80`, 12 characters), so each character counts one. A word rule has no such limit.
- **A rule that allows nothing.** When a block rule matches every request that an `allow` rule matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] refuses every command it matches`: `allow` `POST /api/orders +body` and `block` `POST /api/...` warn. The endings of the `allow` rule take no part in this test, and a `regex(...)` rule is judged only against a rule with the same text: no warning when it is not sure. The warnings of the block rules come first, in their order, then those of `allow`.

</details>

### What a block rule does not see

> [!WARNING]
> A block list is a list of words, so it is only as strong as `allow` is narrow. A narrow `allow` is the main guard, with the rights of the credential, and `block` is a second one. With a wide `allow`, the same thing can often be reached in a form that a block rule does not see.

These are examples, not every form. Each is pinned by a test in `test/http-block.test.js`, as it really decides:

- **The query.** It is never in the words, so no rule sees it, `regex(.*secret.*)` included: `GET /api/x` with the query `q=secret` is not blocked. A method override in the query, `POST /api/x` with `_method=DELETE`, is a `POST` to the rules: under the rule `POST /api/x +query:_method`, the block rule `DELETE /api/x` does not see it (without such a rule the request is refused anyway).
- **The body.** It is never in the words: under `POST /api/graphql +body`, `regex(.*delete.*)` does not see a body that deletes.
- **The letter case of a path segment.** Segments are compared as written: `GET /api/secret` and `regex(.*secret.*)` do not see `/api/SECRET` or `/api/Secret`, which a server may take as the same path. A pattern may list both: `regex(.*[Ss]ecret.*)`.
- **`*` and a longer path.** `*` is one segment, whatever it starts with (no word of a request starts with `-`): `PATCH /api/*` blocks `PATCH /api/-x`. It does not block a longer path: `DELETE /api/*` does not see `DELETE /api/x/y`. To block whatever follows, end the rule with `...`.
- **A percent code.** A letter written as a percent code is another word: `GET /api/logs` does not see `/api/%6Cogs`. The letter case of a percent code too: `GET /api/caf%C3%A9` does not see `/api/caf%c3%a9`.
- **A dot or a format suffix.** A segment is compared whole: `DELETE /api/x` does not see `DELETE /api/x.`, and `GET /api/orders/1` does not see `GET /api/orders/1.json`, which many servers read as the same thing.
- **`/*` in a pattern.** `*` repeats the character before it, so `regex(DELETE /api/*)` blocks `DELETE /api` and nothing under it, and gets no warning, since it does match. Write the word rule `DELETE /api/...` instead.
- **What the words do not hold cannot be blocked.** The host and port of `baseUrl`, the credential, the headers, the query and the body.

To refuse a word wherever it stands in the method and the path, write `regex(.*WORD.*)`, for example `regex(.*admin.*)`: it sees the method and the path segments, never the query or the body.

<details>
<summary>More forms a block rule does not see, spaces and stars in a pattern</summary>

- **The spaces of a pattern.** A pattern sees each segment with its `/`, separated by a space: `regex(.*api/x.*)` never matches; write `regex(.*/api /x.*)`.
- **`/*` in a pattern.** In a pattern, `*` repeats the character before it, so `regex(DELETE /api/*)` means `/api` followed by any number of slashes: it blocks `DELETE /api` and nothing under it, and gets no warning, since it does match. To block `/api` and everything under it, write the word rule `DELETE /api/...` or `regex(DELETE /api|DELETE /api /.*)`. (`regex(DELETE /api( /.*)?)` does the same but gets the slow-pattern warning.)
- **Forms that never reach the server.** A slash at the end, `//`, `.` and `..` segments, an encoded `/`, `\`, `.`, `;` or `%`, and `;` are refused by the reader before any rule, with the text of the reader, so they are no way around a block rule.
- **Words that cannot happen.** The reader refuses an empty segment, a space and every control character, and a path holds only ASCII characters (others are percent-encoded), so an empty word, a word with a space or a line break, and a character outside the first plane cannot happen on this kind.

</details>

## Examples

Any HTTP API. In `ksproxy check`, the word `+body` stands for a JSON body.

**Read-only:** read dashboards from Grafana.

```json
{
  "name": "grafana",
  "baseUrl": "https://grafana.example.com",
  "credentials": { "token": { "from": "secret", "key": "GRAFANA_TOKEN" } },
  "description": "dashboards, read only",
  "allow": ["GET /api/search", "GET /api/dashboards/uid/*", "GET /api/annotations"]
}
```

- **Can do:** search dashboards, read one dashboard by its uid, and list annotations.
- **Allowed:** `ksproxy check http grafana GET /api/dashboards/uid/shop-overview`
- **Allowed:** `ksproxy check http grafana GET /api/annotations`
- **Refused:** `ksproxy check http grafana DELETE /api/dashboards/uid/shop-overview`: no rule allows `DELETE`.
- **Refused:** `ksproxy check http grafana GET /api/dashboards/uid/shop-overview/versions`: `*` is one segment.
- **Safety:** a rule sees the method and the path, never the query. Use a service account token with the Viewer role, so that the token cannot change anything either.

**Read and write:** the same reads, and annotations may be added, for example to mark a deploy.

```json
{
  "name": "grafana-notes",
  "baseUrl": "https://grafana.example.com",
  "credentials": { "token": { "from": "secret", "key": "GRAFANA_NOTES_TOKEN" } },
  "description": "dashboards, may add annotations",
  "allow": ["GET /api/search", "GET /api/dashboards/uid/*", "GET /api/annotations", "POST /api/annotations +body"]
}
```

- **Can do:** the reads above, and create an annotation from a JSON body.
- **Allowed:** `ksproxy check http grafana-notes POST /api/annotations +body`
- **Refused:** `ksproxy check http grafana-notes DELETE /api/annotations/17`: no rule allows `DELETE`.
- **Refused:** `ksproxy check http grafana-notes POST /api/annotations`: the rule needs `+body`.
- **Safety:** `+body` allows any JSON body, because a rule cannot see what the body says. Give the token only the right to write annotations.

**Another example:** a Grafana that only `bastion1` can reach, read-only, with a block rule for the admin paths.

```json
{
  "name": "grafana-via",
  "baseUrl": "https://grafana.internal.example.com",
  "credentials": { "token": { "from": "secret", "key": "GRAFANA_TOKEN" } },
  "tunnel": { "host": "bastion1" },
  "description": "dashboards through bastion1, read only",
  "allow": ["GET /api/..."],
  "block": ["regex(.*admin.*)"]
}
```

- **Can do:** read any path of the API under `/api`, except a path with `admin` written in lower case (`/api/Admin/...` is not seen). No loopback port is opened: each request goes through the ssh stream.
- **Allowed:** `ksproxy check http grafana-via GET /api/search`
- **Refused:** `ksproxy check http grafana-via GET /api/admin/users`: the block rule matches first. It prints `DENIED: refused for this target by the rule block[0]: regex(.*admin.*)`.
- **Refused:** `ksproxy check http grafana-via POST /api/search +body`: no rule allows `POST`.
- **Safety:** the certificate of the `https` URL is still checked against `grafana.internal.example.com`, and a plain `http` URL is allowed. See [TUNNELS.md](../TUNNELS.md).

**Another example:** a service that wants its own scheme word and a key in a header, with a body that may be sent.

```json
{
  "name": "alerts",
  "baseUrl": "https://alerts.example.com",
  "credentials": { "scheme": "GenieKey", "token": { "from": "secret", "key": "ALERTS_KEY" } },
  "headers": { "X-Team": "team1" },
  "allow": ["GET /v2/alerts", "GET /v2/alerts/*", "POST /v2/alerts/*/acknowledge +body"]
}
```

- **Can do:** list alerts, read one, and acknowledge one with a JSON body. The agent sends `Authorization: GenieKey <value>` without ever holding the value.
- **Allowed:** `ksproxy check http alerts POST /v2/alerts/a1/acknowledge +body`
- **Refused:** `ksproxy check http alerts DELETE /v2/alerts/a1`: no rule allows `DELETE`.
- **Safety:** an alert can be acknowledged by anyone who has the key, so give the key only that right.
