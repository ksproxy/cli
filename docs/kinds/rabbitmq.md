# The rabbitmq kind

Send one request at a time to the management HTTP API of a RabbitMQ broker. The agent uses the `rabbitmq_request` tool. The word for `ksproxy check` is `mq`. Shared service facts: [SERVICES.md](../SERVICES.md); what these kinds do not protect against: [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against). Rule tokens: [RULES.md](../RULES.md#rule-tokens). Request words, the query and the fixed refusals of the path, query and body that every http kind shares: [http.md](http.md).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How a request arrives](#how-a-request-arrives)
- [What is refused whatever the rules say](#what-is-refused-whatever-the-rules-say)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **Management API only.** No AMQP: it cannot publish or consume messages.
- **One request per call,** matched by method, path and `+body`, as for [http](http.md).
- **The default vhost `/` is written `%2F`.** Its word is `/%2F`.
- **Closed by default:** taking messages, purging a queue, publishing, and writing users, permissions, policies and vhosts.

> [!WARNING]
> The permissions of the RabbitMQ user are the real boundary. Use a user with the `monitoring` tag and no configure or write permissions, unless a target must write.

## Set it up

1. Copy the **Read-only** entry of [Examples](#examples) under `rabbitmq` in `~/.config/ksproxy/inventory.json` (inside `"targets"`), and change `url` and the names under `credentials`.
2. Remember the two values, hidden ([SECRETS.md](../SECRETS.md#set-it-up)): `ksproxy secrets set MQ_USER`, then `ksproxy secrets set MQ_PASSWORD`
3. Test a rule. Nothing is opened: `ksproxy check mq mq-prod GET /api/overview`
4. Check the connection: `ksproxy doctor --mq mq-prod`
5. Open it: `ksproxy start --mq mq-prod`

> [!TIP]
> Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `url` | `http` or `https`. With plain `http` to another host, `ksproxy start` and `ksproxy check` warn that the credential and every answer can be read by anyone on the way. Use `https`. A proxy that replaces certificates: [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca). |
| `credentials` | The login: the keys below. |
| `tunnel` | Optional. For a broker that only a server reaches. No port is opened. Plain `http` is allowed but warns that the servers on the route can read and change the traffic; with `https` the certificate is checked against the real host. [TUNNELS.md](../TUNNELS.md#what-each-kind-does) |
| `portforward` | Optional. A port forward of the inventory in place of `tunnel`; `url` must be its `to`. [TUNNELS.md](../PORTFORWARDS.md#in-short) |
| `block` | Optional. Rules that refuse a request whatever `allow` holds. [Block rules](#block-rules) |

| Key of `credentials` | Takes |
|---|---|
| `user` with `password` | Basic auth. `user` is plain text (1 to 256 printable characters) or a source; `password` is a source. |

- **Sources.** A source is `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources).
- **Old fields.** `userEnv` and `passwordEnv` still work, with a warning, until 1.0: [The old fields](../SECRETS.md#the-old-fields).
- **Tunnel login.** The ssh password and key of a `tunnel` go in `tunnel.credentials` ([SECRETS.md](../SECRETS.md#the-keys-of-each-kind)).

The flag is `ksproxy start --mq a,b`, the label `mq`. Nothing is installed on the machine. Other fields: [SERVICES.md](../SERVICES.md).

<details>
<summary>How a tunnelled request travels</summary>

Each request has its own ssh stream to the host and port of `url` (80 or 443 when it names none). The `Host` header is the real host, and with `https` the certificate is checked against it. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for such a request. `tunnel` and `portforward` are not both allowed.

</details>

## How a request arrives

The tool is `rabbitmq_request { target, method, path, query?, body?, timeout_seconds? }`. Rules match the method, one word per path segment and `+body`, never the query. `+query:NAME` may name only a method override name, and a rule takes no `+key:`. A segment that is exactly `%2F` (or `%2f`) is accepted: its word is `/%2F`.

| Rule | Allows | Refuses |
|---|---|---|
| `GET /api/queues/...` | `GET /api/queues`, `GET /api/queues/%2F/orders` | `POST /api/queues` |
| `GET /api/queues/%2F/*` | one queue of the default vhost | another virtual host |
| `POST /api/exchanges/%2F/amq.default/publish +body` | publishing to the default exchange | `POST /api/exchanges/%2F/*/* +body`: `*` does not name `publish` |
| `GET /healthz` | that path outside `/api` | `GET /*` |
| `regex(GET /api /nodes)` | `GET /api/nodes` only | any other path |

- **A request with a body is never reviewed.** The reviewer sees only words.
- **Limits.** As for [http](http.md). A secret value is hidden as a JSON body writes it, too.
- **Other encoded characters.** A `%2F` inside a longer segment, and every other encoded slash, backslash, dot, semicolon, percent sign or control character, are still refused.

## What is refused whatever the rules say

A refusal below is passed only by a rule that **names every word it tests**, written as the request writes it. `*`, `...`, a part of a regex that is not written out and `"allow": "any"` name nothing. A body key is named by `+key:KEY` and a query name by `+query:NAME`, with the exact text (on this kind a rule takes no `+key:`). A `regex(...)` rule names only the method and the segments it writes out that stand alone ([RULES.md](../RULES.md#what-a-rule-opens)), never a key or a query name. A refused request never goes to the reviewer. Segments are compared decoded and in lower case. Texts: [http](http.md).

| Refused | Words a rule must name |
|---|---|
| a path whose first segment is not `api` | that segment. The root path `/` has no segment to name, so no rule passes it |
| any method but `GET` or `HEAD` on `users`, `permissions`, `topic-permissions`, `user-limits`, `vhost-limits`, `parameters`, `global-parameters`, `policies`, `operator-policies`, `vhosts`, `auth` or `reset` (the second segment) | the method, `api` and that segment |
| any method but `GET` on `definitions` | the method, `api` and `definitions` |
| taking messages off a queue (a path under `queues` that ends in `get`) | `api`, `queues` and `get` |
| purging a queue (`DELETE` on a path under `queues` that ends in `contents`) | the method, `api`, `queues` and `contents` |
| publishing a message (a path under `exchanges` that ends in `publish`) | `api`, `exchanges` and `publish` |

Everything under "Refused unless a rule names them" and "Fixed refusals" of [http](http.md#how-a-request-arrives) applies too (a method outside the six, a body on `GET` or `HEAD`, the four method-override query names, and the fixed refusals of the path, query and body), except that a segment that is exactly `%2F` is accepted.

<details>
<summary>The refusal texts</summary>

The refusal ends with `the rule RULE matches this request and does not name it`, RULE the first rule that matched. For a `regex(...)` rule, which may write the word in an alternative that did not match or where it does not stand alone, it ends with `the rule RULE matches this request, but not in a way that names it`. With no matching rule, or `"allow": "any"`, it ends with `no rule of this target matches this request and names it`.

</details>

## Block rules

`block` refuses a request whatever `allow`, a rule that names a word of a fixed refusal (such as `publish`), a `+query:` ending, `"allow": "any"` or `review` say, and it never allows anything. It is tried before the fixed refusals of this kind. The mechanics and the text are in [http](http.md#block-rules).

- **The default vhost.** A word rule reads `%2F` and `%2f` as the word `/%2F`, so `DELETE /api/queues/%2f/...` blocks `DELETE /api/queues/%2F/orders`, and the other way round. A `regex(...)` rule is not read: it must write `%2F` in capitals, as `regex(DELETE /api /queues /%2F /.*)`.

A complete entry with `block`: [the third example](#examples).

> [!IMPORTANT]
> A narrow `allow`, the fixed refusals and the permissions of the RabbitMQ user are the main guard. `block` is a second one. A block rule never sees the query, a body, a vhost written with a percent code, the letter case of a segment or of a percent code, or a longer path under `*` (end the rule with `...`). Each is pinned by a test in `test/http-block.test.js`; the forms are in [http](http.md#what-a-block-rule-does-not-see).

<details>
<summary>What a block rule does not see, and the errors of this kind</summary>

Forms of the [http kind](http.md#what-a-block-rule-does-not-see) apply. On this kind:

- **The query.** `DELETE /api/queues/%2F/orders?if-empty=true` has the same words as without the query, so `DELETE /api/queues/%2F/*` blocks it, and a block rule cannot tell the two apart.
- **A body.** `POST /api/definitions` with a body creates users, queues and permissions. Under `POST /api/definitions +body`, `PUT /api/users/...` does not see it.
- **Another virtual host written with a percent code.** `DELETE /api/queues/shop/...` does not see `/api/queues/sh%6Fp/orders`. Only a whole `%2F` segment is read the same in either letter case.
- **Reader.** A slash at the end, `//`, `..` and every other encoded slash are refused by the reader before any rule.

- A pattern that writes `%2f` (outside a group that turns on the flag `i`) never matches, since every other encoded `/` is refused by the reader. It gets the warning `block[N]: this pattern writes "%2f", which never matches: the reader gives the default virtual host as the word "/%2F", in capitals, and refuses every other encoded "/"`. The reader keeps every other percent code as it is written.
- The errors name the kind: `rabbitmq "NAME": block[N]: a block rule takes no ending: it blocks the request whatever comes with it` and `block[N]: a block rule is a method and a path, for example GET /api/queues, with no ending`.
- A `regex(...)` block rule refuses every request whose words, joined by single spaces with ` +body` at the end when there is a body, are longer than 1000 characters.

</details>

To refuse a word wherever it stands in the method and the path, write `regex(.*WORD.*)`, for example `regex(.*/users.*)`.

## Examples

**Read-only:** read the state of the broker.

```json
{
  "name": "mq-prod",
  "url": "https://mq.example.com:15671",
  "credentials": { "user": { "from": "secret", "key": "MQ_USER" }, "password": { "from": "secret", "key": "MQ_PASSWORD" } },
  "description": "management API, read only",
  "allow": ["GET /api/overview", "GET /api/nodes", "GET /api/queues/%2F/...", "GET /api/exchanges/%2F/..."]
}
```

- **Can do:** see the overview and the nodes, and the queues and exchanges of the default virtual host.
- **Allowed:** `ksproxy check mq mq-prod GET /api/queues/%2F/orders`
- **Allowed:** `ksproxy check mq mq-prod GET /api/overview`
- **Refused:** `ksproxy check mq mq-prod DELETE /api/queues/%2F/orders/contents`: no rule names the purge of a queue.
- **Refused:** `ksproxy check mq mq-prod GET /api/users`: it prints `DENIED: not on the allowlist for this target. Allowed: ...`. Without `review` on the target it goes no further.
- **Safety:** use a RabbitMQ user with the `monitoring` tag and no configure or write permissions.

**Read and write:** one retry queue may be created and bound.

```json
{
  "name": "mq-ops",
  "url": "https://mq.example.com:15671",
  "credentials": { "user": { "from": "secret", "key": "MQ_OPS_USER" }, "password": { "from": "secret", "key": "MQ_OPS_PASSWORD" } },
  "description": "management API, may set up orders-retry",
  "allow": [
    "GET /api/overview",
    "GET /api/queues/%2F/...",
    "PUT /api/queues/%2F/orders-retry +body",
    "POST /api/bindings/%2F/e/orders/q/orders-retry +body"
  ]
}
```

- **Can do:** read the queues, create the queue `orders-retry`, and bind it to the exchange `orders`.
- **Allowed:** `ksproxy check mq mq-ops PUT /api/queues/%2F/orders-retry +body`
- **Refused:** `ksproxy check mq mq-ops POST /api/exchanges/%2F/orders/publish +body`: no rule names `publish`.
- **Refused:** `ksproxy check mq mq-ops PUT /api/queues/%2F/other +body`: the rule names `orders-retry` only.
- **Safety:** a rule cannot see the body, such as the settings of the new queue. Give the user permissions that cover only these names.

**Another example:** a second vhost, `shop`, read-only, with a block rule.

```json
{
  "name": "mq-shop",
  "url": "https://mq.example.com:15671",
  "credentials": { "user": { "from": "secret", "key": "MQ_SHOP_USER" }, "password": { "from": "secret", "key": "MQ_SHOP_PASSWORD" } },
  "description": "queues of the shop vhost, read only",
  "allow": ["GET /api/queues/shop/...", "GET /api/overview"],
  "block": ["GET /api/queues/shop/secret-queue"]
}
```

- **Can do:** read the overview and every queue of the vhost `shop`.
- **Allowed:** `ksproxy check mq mq-shop GET /api/queues/shop/orders`
- **Refused:** `ksproxy check mq mq-shop GET /api/queues/shop/secret-queue`: the block rule refuses it.
- **Refused:** `ksproxy check mq mq-shop GET /api/queues/%2F/orders`: the rules name the vhost `shop`, not the default one.
- **Safety:** give the RabbitMQ user permissions on `shop` only. A block rule does not see `/api/queues/sh%6Fp/...`.

**Behind a server:** the read-only target of this kind, for a broker that only `bastion1` can reach, through one jump.

```json
{
  "name": "mq-via",
  "url": "https://mq.internal.example.com:15671",
  "credentials": { "user": { "from": "secret", "key": "MQ_USER" }, "password": { "from": "secret", "key": "MQ_PASSWORD" } },
  "tunnel": {
    "host": "bastion1",
    "jumps": [
      "ssh -i .ssh/app_key opsuser@192.0.2.10"
    ]
  },
  "description": "management API through bastion1 and one jump, read only",
  "allow": ["GET /api/overview", "GET /api/nodes"]
}
```

No loopback port is opened. With `jumps`, each call makes a full ssh login on every hop. See [TUNNELS.md](../TUNNELS.md).
