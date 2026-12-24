# Examples: a read-only and a read-and-write target for each kind

The page of each kind gives two inventory entries for it, under "Examples". The first lets the agent look but change nothing. The second also allows a few chosen changes, and nothing more. Some pages add one more, such as a target behind a server. Copy the one you need and change the names.

How to read the examples:

- **One entry per block.** Put it in the array of its kind under `targets` in `inventory.json`, for example `"postgres": [ { ... } ]`. The two entries of a kind have different names, so you can keep both.
- **Everything else is refused.** A call runs when a rule, a listed program or the reviewer allows it, and no fixed refusal applies. An entry without `allow` refuses every call.
- **Sample calls** are written as `ksproxy check` takes them, with the answer it gives: allowed (exit 0) or refused (exit 1). The word after `check` is the flag of the kind (`kube`, `pg`, `mongo` and so on). For a kind without a flag it is the name: `sqlite`, `oracle`, `cassandra`, `mcp`, `mssql` or a kind of your own. `ksproxy check` opens nothing and contacts nothing; for a `local`, `command` or `kafka` target it first looks for the folder, the program, or the client programs and the client file. The tests of ksproxy run every sample of these pages.
- **Quotes are for your shell.** A SQL statement, a JSON document or a word with `*` is quoted, so that the shell passes it unchanged.
- **No secret in the inventory.** A secret is always named, never written: `credentials` (or `env`) says where it comes from, such as `{ "from": "secret", "key": "SHOP_DB_PASSWORD" }`. Only a `user` may be a plain name. A kubeconfig or a Kafka client file takes any source too ([Files as secrets](SECRETS.md#files-as-secrets)). See [SECRETS.md](SECRETS.md).
- **Made-up values.** Hosts end in `example.com`, and names such as `web1`, `shop` and `orders` are examples.

> [!IMPORTANT]
> **The account is the real boundary.** Rules match the words of a call. They do not understand what the call does. Give each target a login, a role or a token that can do only what its rules allow; the rules are a second lock.

| Kind | Read-only | Read and write |
|---|---|---|
| [ssh](kinds/ssh.md#examples) | status and logs of a web server | also reload or restart nginx |
| [kubernetes](kinds/kubernetes.md#examples) | look at a cluster | also restart and scale one deployment |
| [local](kinds/local.md#examples) | look at a repository | also change files in one folder |
| [http](kinds/http.md#examples) | read Grafana dashboards | also add annotations |
| [command](kinds/command.md#examples) | read issues with the GitHub CLI | also set two labels |
| [elasticsearch](kinds/elasticsearch.md#examples) | search log indices | also update documents of one index |
| [rabbitmq](kinds/rabbitmq.md#examples) | read queues and nodes | also set up one retry queue |
| [redis](kinds/redis.md#examples) | read keys | also clear cached pages and switch one flag |
| [postgres](kinds/postgres.md#examples) | read orders | also set the status of one order |
| [mysql](kinds/mysql.md#examples) | read customers | also assign and close tickets |
| [sqlite](kinds/sqlite.md#examples) | read orders from a file | also mark notes done |
| [oracle](kinds/oracle.md#examples) | read orders | also assign tickets |
| [mongodb](kinds/mongodb.md#examples) | read orders | also update orders and add notes |
| [kafka](kinds/kafka.md#examples) | describe topics and groups | also create one topic and reset one group |
| [cassandra](kinds/cassandra.md#examples) | read the clicks of a day | also mark one seen |
| [mcp](kinds/mcp.md#examples) | read Jira issues | also comment on issues of one project |
| [mssql](kinds/mssql.md#examples) | read customers | also assign tickets |

## A service behind a server and a service in a cluster

The `portforwards` section of an inventory names a way to a service once. A target then uses it with `"portforward": "NAME"` and writes no `host`, `port` or `tunnel`. This inventory has one way through the server `bastion1`, one through the cluster of the target `k8s-dev`, and one through a cluster that only you use (see [The portforwards section](PORTFORWARDS.md#in-short)):

```json
{
  "targets": {
    "kubernetes": [
      {
        "name": "k8s-dev",
        "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/dev-viewer.yaml" } },
        "proxyPort": 8001,
        "allow": ["get ...", "logs ..."]
      }
    ],
    "postgres": [
      {
        "name": "orders-db",
        "portforward": "orders-route",
        "database": "orders",
        "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "ORDERS_DB_PASSWORD" } },
        "tls": "verify",
        "caFile": "~/certs/orders-ca.pem",
        "allow": ["select count(\\*) from orders"]
      },
      {
        "name": "billing-db",
        "portforward": "billing-route",
        "database": "billing",
        "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "BILLING_DB_PASSWORD" } },
        "tls": "verify",
        "caFile": "~/certs/billing-ca.pem",
        "allow": ["select count(\\*) from invoices"]
      }
    ]
  },
  "portforwards": {
    "ssh": [
      {
        "name": "orders-route",
        "host": "bastion1",
        "to": "192.0.2.20:5432",
        "description": "orders database, seen from bastion1"
      }
    ],
    "kubernetes": [
      {
        "name": "billing-route",
        "target": "k8s-dev",
        "to": "billing-db.billing.svc:5432",
        "description": "billing database inside the cluster"
      },
      {
        "name": "reports-ui",
        "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/reports.yaml" } },
        "to": "reports.reports.svc:8080",
        "localPort": 18080,
        "description": "the reports page"
      }
    ]
  }
}
```

- **The cluster need not be picked.** `billing-db` goes through `k8s-dev`. When `k8s-dev` is picked, it opens first, as a target. When it is not, it opens for the port forwards only, and the agent gets nothing of it. Its login needs the role in [kubernetes.md](kinds/kubernetes.md#the-role-that-the-forwards-need).
- **Both targets check the certificate.** With `"tls": "verify"` no server on the route can read the traffic.
- **A port for yourself.** `reports-ui` has a `localPort`. `ksproxy start --portforward reports-ui` opens only `127.0.0.1:18080`, for your browser, with no gate (see [A port for yourself](PORTFORWARDS.md#a-port-for-yourself-localport)). Its cluster is a new one: it opens for this port only, and no agent gets a proxy, a kubeconfig or a tool of it.
- **Only the port, without a start.** `ksproxy portforward reports-ui` opens the same port with no target and nothing for an agent, until Ctrl-C (see [ksproxy portforward](PORTFORWARDS.md#ksproxy-portforward-your-ports-without-a-start)).
