# The rabbitmq kind

A `rabbitmq` target is the management HTTP API of a RabbitMQ broker. The agent sends one request with the `rabbitmq_request` tool, and the word for `ksproxy check` is `mq`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Block rules](#block-rules)
- [Examples](#examples)

## Reference

This kind speaks only the management HTTP API of RabbitMQ. It does not speak AMQP, so it cannot publish or consume messages.

```json
{
  "targets": {
    "rabbitmq": [
      {
        "name": "mq-prod",
        "url": "https://mq.internal.example.com:15671",
        "userEnv": "MQ_USER",
        "passwordEnv": "MQ_PASSWORD",
        "description": "management API, read only",
        "allow": ["GET /api/overview", "GET /api/queues/...", "GET /api/exchanges/...", "GET /api/nodes"],
        "block": ["DELETE /...", "regex(.*/users.*)"]
      }
    ]
  }
}
```

`block` is optional: a list of rules that refuse a request, whatever `allow` holds (see [Block rules](#block-rules)).

`url` follows the same rules as `baseUrl` of the `http` kind: `http` or `https`, and with plain `http` to another host, `ksproxy start` and `ksproxy check` warn that the credential and every answer can be read by anyone on the way. For `https` behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca).

- **Flag and label.** `ksproxy start --mq a,b`. Label `mq`.
- **Tunnel.** `tunnel` is allowed. No port is opened: each request goes through its own ssh stream to the host and port of `url` (80 or 443 when it names none), the `Host` header is the real host, and with `https` the certificate is still checked against the real host. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for a tunnelled request. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` names a port forward of the inventory in place of `tunnel`, and the target keeps its own address, which must be the `to` of the port forward. Not both. See [TUNNELS.md](../TUNNELS.md#the-portforwards-section).
- **Tool.** `rabbitmq_request { target, method, path, query?, body?, timeout_seconds? }`, with the same inputs as `http_request`.
- **Words and rules.** The same as for `http`, and the query is not matched by rules. As for `http`, `+query:NAME` may name only a method override name, and no body key is refused, so a rule takes no `+key:`. The default virtual host is written `%2F` in the API. This kind accepts a path segment that is exactly `%2F` (or `%2f`), and its word is `/%2F`. A `%2F` inside a longer segment and every other encoded slash, backslash, dot, semicolon, percent sign or control character are still refused. Rules:
  - `GET /api/queues/...` allows `GET /api/queues` and `GET /api/queues/%2F/orders`.
  - `GET /api/queues/%2F/*` allows one queue of the default virtual host, and refuses another virtual host.
  - `regex(GET /api /nodes)` allows `GET /api/nodes` only.
  - `POST /api/exchanges/%2F/amq.default/publish +body` allows publishing to the default exchange; `POST /api/exchanges/%2F/*/* +body` refuses it, because `*` does not name `publish`.
  - `GET /healthz` allows that path outside `/api`; `GET /*` refuses it.
- **Named words open a fixed refusal.** A fixed refusal below is passed only by a rule that names every word it tests: the method when it tests the method, each path segment it tests as a literal segment of the rule, written as the request writes it, a body key by `+key:KEY` with the exact key, and a query name by `+query:NAME` with the exact name. A `regex(...)` rule names the method and the segments it writes out that stand alone, as [RULES.md](../RULES.md#what-a-rule-opens) says, and never a key or a query name. `*`, `...`, a part of a regex that is not written out, and `"allow": "any"` name nothing, so they pass no fixed refusal. The refusal ends with `the rule RULE matches this request and does not name it`, RULE the first rule that matched the request, or, for a `regex(...)` rule, which may write the word in an alternative that did not match or where it does not stand alone, `the rule RULE matches this request, but not in a way that names it`, or with `no rule of this target matches this request and names it` when no rule matched or the target allows `"any"`, and it never goes to the reviewer.
- **Fixed refusals** (segments are compared decoded and in lower case; the words each one tests are in brackets):
  - a path whose first segment is not `api` [that segment]; the root path `/` has no segment to name, so no rule passes it;
  - any method but `GET` or `HEAD` on `users`, `permissions`, `topic-permissions`, `user-limits`, `vhost-limits`, `parameters`, `global-parameters`, `policies`, `operator-policies`, `vhosts`, `auth` and `reset` (the second segment) [the method, `api` and that segment];
  - any method but `GET` on `definitions` [the method, `api` and `definitions`];
  - taking messages off a queue (a path under `queues` that ends in `get`) [`api`, `queues` and `get`];
  - purging a queue (`DELETE` on a path under `queues` that ends in `contents`) [the method, `api`, `queues` and `contents`];
  - publishing a message (a path under `exchanges` that ends in `publish`) [`api`, `exchanges` and `publish`];
  - everything under "Refused unless a rule names them" and "Fixed refusals" of the `http` kind, except that a segment that is exactly `%2F` is accepted.
- **Never reviewed.** A request with a body.
- **Installed on the machine.** Nothing.
- **Limits.** The same as `http`. A secret value is hidden as a JSON body writes it, too.

## Block rules

`block` is an optional list of rules, written like the rules of `allow` but without an ending. A request that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that names a word of a fixed refusal (such as `publish`), a `+query:` ending, `"allow": "any"` and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`; it is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every request as before; with `block`, a request is either refused with this text, or decided exactly as it would be without the field.

```json
{
  "name": "mq-ops",
  "url": "https://mq.example.com:15671",
  "userEnv": "MQ_OPS_USER",
  "passwordEnv": "MQ_OPS_PASSWORD",
  "allow": ["GET /api/...", "PUT /api/queues/%2F/* +body", "DELETE /api/queues/%2F/*"],
  "block": ["DELETE /api/queues/%2F/orders", "regex(.*/users.*)"]
}
```

A block rule works on this kind as on the `http` kind, see [Block rules of the http kind](http.md#block-rules): the same words, the same matching, a word rule that blocks a request with a body and without one, a `regex(...)` rule tried with `+body` and without it, and the same warnings and limits. Here a block rule is tried right after the reader and before the fixed refusals of the kind. The default virtual host is always the word `/%2F`, in capitals, whether the request writes `%2F` or `%2f`. A word rule is read the same way, so `DELETE /api/queues/%2f/...` blocks `DELETE /api/queues/%2F/orders`, and the other way round. A `regex(...)` rule is not read: it must write `%2F` in capitals, as `regex(DELETE /api /queues /%2F /.*)`. A pattern that writes `%2f` (outside a group that turns on the flag `i`) never matches, since every other encoded `/` is refused by the reader, and gets the warning `block[N]: this pattern writes "%2f", which never matches: the reader gives the default virtual host as the word "/%2F", in capitals, and refuses every other encoded "/"`. The reader keeps every other percent code as it is written. The errors name the kind: `rabbitmq "NAME": block[N]: a block rule takes no ending: it blocks the request whatever comes with it` and `block[N]: a block rule is a method and a path, for example GET /api/queues, with no ending`. A `regex(...)` block rule refuses every request whose words, joined by single spaces with ` +body` at the end when there is a body, are longer than 1000 characters.

### What a block rule does not see

A block list is a list of words, so it is only as strong as `allow` is narrow. On this kind a narrow `allow`, the fixed refusals and the permissions of the RabbitMQ user are the main guard, and `block` is a second one. Here are examples, not every form; each is pinned by a test in `test/http-block.test.js` as it really decides:

- **The query.** Never in the words: `DELETE /api/queues/%2F/orders?if-empty=true` has the same words as without the query, so `DELETE /api/queues/%2F/*` blocks it, and a block rule cannot tell the two apart.
- **A body.** `POST /api/definitions` with a body creates users, queues and permissions; under `POST /api/definitions +body`, `PUT /api/users/...` does not see it.
- **Another virtual host written with a percent code.** `DELETE /api/queues/shop/...` does not see `/api/queues/sh%6Fp/orders`. Only a whole `%2F` segment is read the same in either letter case.
- **The forms of the `http` kind.** The method override in the query, the letter case of a segment and of a percent code, `*` against a longer path (end the rule with `...`), and the spaces of a pattern are as in [the http kind](http.md#what-a-block-rule-does-not-see). A slash at the end, `//`, `..` and every other encoded slash are refused by the reader before any rule.

To refuse a word wherever it stands in the method and the path, write `regex(.*WORD.*)`, for example `regex(.*/users.*)`.

## Examples

The management HTTP API of RabbitMQ. It cannot publish or take messages, and it cannot purge a queue. The default virtual host `/` is written `%2F` in a path.

**Read-only:** read the state of the broker.

```json
{
  "name": "mq-prod",
  "url": "https://mq.example.com:15671",
  "userEnv": "MQ_USER",
  "passwordEnv": "MQ_PASSWORD",
  "description": "management API, read only",
  "allow": ["GET /api/overview", "GET /api/nodes", "GET /api/queues/%2F/...", "GET /api/exchanges/%2F/..."]
}
```

- **Can do:** see the overview and the nodes, and the queues and exchanges of the default virtual host.
- **Allowed:** `ksproxy check mq mq-prod GET /api/queues/%2F/orders`
- **Refused:** `ksproxy check mq mq-prod DELETE /api/queues/%2F/orders/contents`: no rule names the purge of a queue.
- **Safety:** use a RabbitMQ user with the `monitoring` tag and no configure or write permissions.

**Read and write:** one retry queue may be created and bound.

```json
{
  "name": "mq-ops",
  "url": "https://mq.example.com:15671",
  "userEnv": "MQ_OPS_USER",
  "passwordEnv": "MQ_OPS_PASSWORD",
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
- **Safety:** a rule cannot see the body, such as the settings of the new queue. Give the user permissions that cover only these names.

**Behind a server:** the read-only target of this kind, for a broker that only `bastion1` can reach, through one jump.

```json
{
  "name": "mq-via",
  "url": "https://mq.internal.example.com:15671",
  "userEnv": "MQ_USER",
  "passwordEnv": "MQ_PASSWORD",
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

No loopback port is opened for `rabbitmq`. With `jumps`, each call makes a full ssh login on every hop. See [TUNNELS.md](../TUNNELS.md).
