# The rabbitmq kind

A `rabbitmq` target is the management HTTP API of a RabbitMQ broker. The agent sends one request with the `rabbitmq_request` tool, and the word for `ksproxy check` is `mq`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

This kind speaks only the management HTTP API of RabbitMQ. It does not speak AMQP, so it cannot publish or consume messages.

```json
{
  "rabbitmq": [
    {
      "name": "mq-prod",
      "url": "https://mq.internal.example.com:15671",
      "userEnv": "MQ_USER",
      "passwordEnv": "MQ_PASSWORD",
      "description": "management API, read only",
      "allow": ["GET /api/overview", "GET /api/queues/...", "GET /api/exchanges/...", "GET /api/nodes"]
    }
  ]
}
```

`url` follows the same rules as `baseUrl` of the `http` kind: `http` or `https`, and with plain `http` to another host, `ksproxy start` and `ksproxy check` warn that the credential and every answer can be read by anyone on the way. For `https` behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca).

- **Flag and label.** `ksproxy start --mq a,b`. Label `mq`.
- **Tunnel.** `tunnel` is allowed. No port is opened: each request goes through its own ssh stream to the host and port of `url` (80 or 443 when it names none), the `Host` header is the real host, and with `https` the certificate is still checked against the real host. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for a tunnelled request. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Tool.** `rabbitmq_request { target, method, path, query?, body?, timeout_seconds? }`, with the same inputs as `http_request`.
- **Words and rules.** The same as for `http`, and the query is not matched by rules. The default virtual host is written `%2F` in the API. This kind accepts a path segment that is exactly `%2F` (or `%2f`), and its word is `/%2F`. A `%2F` inside a longer segment and every other encoded slash, backslash, dot, semicolon, percent sign or control character are still refused. Rules:
  - `GET /api/queues/...` allows `GET /api/queues` and `GET /api/queues/%2F/orders`.
  - `GET /api/queues/%2F/*` allows one queue of the default virtual host, and refuses another virtual host.
  - `regex(GET /api /nodes)` allows `GET /api/nodes` only.
- **Fixed refusals** (segments are compared decoded and in lower case):
  - a path whose first segment is not `api`;
  - any method but `GET` or `HEAD` on `users`, `permissions`, `topic-permissions`, `user-limits`, `vhost-limits`, `parameters`, `global-parameters`, `policies`, `operator-policies`, `vhosts`, `auth` and `reset` (the second segment);
  - any method but `GET` on `definitions`;
  - taking messages off a queue (a path under `queues` that ends in `get`);
  - purging a queue (`DELETE` on a path under `queues` that ends in `contents`);
  - publishing a message (a path under `exchanges` that ends in `publish`);
  - everything under "Fixed refusals" of the `http` kind, except that a segment that is exactly `%2F` is accepted.
- **Never reviewed.** A request with a body.
- **Installed on the machine.** Nothing.
- **Limits.** The same as `http`. A secret value is hidden as a JSON body writes it, too.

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
- **Refused:** `ksproxy check mq mq-prod DELETE /api/queues/%2F/orders/contents`: purging a queue is never allowed.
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
- **Refused:** `ksproxy check mq mq-ops POST /api/exchanges/%2F/orders/publish +body`: publishing a message is never allowed.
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
