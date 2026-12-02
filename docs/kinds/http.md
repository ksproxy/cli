# The http kind

An `http` target is a custom HTTP API, with a credential that `ksproxy start` holds. The agent sends one request with the `http_request` tool, and the word for `ksproxy check` is `http`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

A custom HTTP API: you give the base URL and the credential, and the rules say which requests may be sent.

```json
{
  "http": [
    {
      "name": "grafana",
      "baseUrl": "https://grafana.example.com",
      "auth": { "bearerEnv": "GRAFANA_TOKEN" },
      "description": "dashboards, read only",
      "allow": ["GET /api/search", "GET /api/dashboards/uid/*", "POST /api/ds/query +body"]
    }
  ]
}
```

`auth` is one of three forms, or left out when the API needs no credential:

| Form | Sends |
|---|---|
| `{ "bearerEnv": NAME }` | `Authorization: Bearer <value>` |
| `{ "basicUserEnv": NAME, "basicPasswordEnv": NAME }` | `Authorization: Basic` with the user and the password |
| `{ "headerName": "X-Api-Key", "headerEnv": NAME }` | that one header with the value. `headerName` is letters, digits and `-`, and may not be `host`, `content-length`, `transfer-encoding`, `connection`, `cookie`, `authorization`, `accept`, `content-type`, `proxy-authorization`, `proxy-connection` or `trailer`. |

`baseUrl` may use `https` or `http`, for any host, and may not hold a user name, a password, a query or a fragment. TLS is your choice and is never required. With plain `http` to a host other than `localhost`, `127.0.0.1` or `[::1]`, `ksproxy start` and `ksproxy check` warn that any credential, every request and every answer travel without TLS, so that anyone on the way to the host can read them and the warning asks you to use `https` when the server has it. A scheme other than `http` and `https` is an inventory error. For `https` behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca).

- **Flag and label.** `ksproxy start --http a,b`. Label `http`.
- **Tunnel.** `tunnel` is allowed. No port is opened: each request goes through its own ssh stream to the host and port of `baseUrl` (80 or 443 when it names none), the `Host` header is the real host, and with `https` the certificate is still checked against the real host. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for a tunnelled request. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Tool.** `http_request { target, method, path, query?, body?, timeout_seconds? }`. `method` is `GET`, `HEAD`, `POST`, `PUT`, `DELETE` or `PATCH`. `path` starts with `/` and has no query. `query` is an object of strings, numbers and booleans. `body` is a JSON object or array.
- **Words and rules.** The words are the method, one word per path segment with its leading slash, and `+body` when a body is sent: `POST /api/ds/query` with a body is `POST`, `/api`, `/ds`, `/query`, `+body`. A word rule is written as a request line: `METHOD /path` or `METHOD /path +body`. In the path, `*` is one segment, `...` is the rest and only as the last segment, `\*` is a segment that is exactly `*`, and a star inside a longer segment is literal. A rule that ends in `+body` allows a body and needs one. A rule without `+body` refuses a request with a body. Rules:
  - `GET /api/dashboards/uid/*` allows `GET /api/dashboards/uid/abc` and refuses `GET /api/dashboards/uid/abc/versions` and `DELETE /api/dashboards/uid/abc`.
  - `POST /api/ds/query +body` allows that POST with a JSON body and refuses it without one.
  - `regex(GET /api /v[12] /users)` allows `GET /api/v1/users` and `GET /api/v2/users`. The pattern sees the words, so each segment keeps its slash and is separated by a space.
- **The query.** Rules match the method and the path, and `+body`. Rules never match the query, so a rule that allows a path allows it with any query. The query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method` are always refused, in any letter case, because many web frameworks read them as the method of the request. The reviewer sees the query as one word per name, for example `?q=a+b`, after the words of the path, and its instructions say that these words are the query of the request; the audit log keeps the query too. A query word longer than 200 characters keeps the call from the reviewer. This holds for `http`, `elasticsearch` and `rabbitmq`.
- **Fixed refusals** (the strict reader, before any rule):
  - a method outside the six above;
  - a path that does not start with `/`, is longer than 2048 bytes, holds a space, a control character, `?`, `#`, a backslash, `@` or `;`, has an empty segment (`//` or a slash at the end), or has a segment made only of dots (`.`, `..`, `...`). A servlet container such as Tomcat reads `..;` as `..`, so `;` is refused in every path;
  - a `%` that is not followed by two hex digits, an encoded `/`, `\`, `.`, `;`, `%` or control character (`%2F` and `%3B` included), and an encoding that is not valid UTF-8, such as the overlong `%C0%AE`;
  - a character in a path outside letters, digits and `- . _ ~ ! $ & ' ( ) * + , = : %`;
  - a query with more than 50 names, an empty name, a name longer than 256 characters, a name or value with a control character, a value longer than 2048 characters or a value that is not a string, a finite number or a boolean, and the query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method` in any letter case;
  - a body that is not an object or array, is nested more than 64 levels deep, is larger than 64 KiB, or goes with `GET` or `HEAD`;
  - an unknown field in the request;
  - a path that would leave the base URL.
- **Never reviewed.** A request with a body, because the reviewer sees only the words.
- **Installed on the machine.** Nothing.
- **Secrets in a header.** A bearer token, header value or API key must be printable ASCII, a basic-auth user name may not hold `:`, and neither basic value may hold a control character. Otherwise the target is `SKIPPED` with `<VAR> holds a character that is not allowed`. A secret value is also hidden as a JSON body writes it (a quote, a backslash and the control characters escaped, a slash escaped as PHP does, and the signs less-than, greater-than and ampersand escaped as Go and Rails do).
- **Limits.** The agent sets no header and no host: the host, port and scheme come from `baseUrl`. A redirect is not followed and is an error. The reply is `HTTP <status>`, the content type, an empty line and the body as text, cut at the output limit (256 KiB by default). The exit code is 0 for a status 200 to 299 and 1 otherwise. The common time limit applies. The secret values, and for basic auth the user and password in base64 as the header sends them, are replaced by `[hidden]` in the reply. When the reply did not end on its own, because the time limit came or the stream broke, its end is left out as said under "Reply" in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), so a secret that the end cut shows no piece.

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
