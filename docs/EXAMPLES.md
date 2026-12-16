# Examples: a read-only and a read-and-write target for each kind

The page of each kind gives two inventory entries for it, under "Examples". The first lets the agent look but change nothing. The second also allows a few chosen changes, and nothing more. Some pages add one more, such as a target behind a server. Copy the one you need and change the names.

How to read the examples:

- **One entry per block.** Each JSON block is one entry. Put it in the array of its kind under `targets` in `inventory.json`, for example `"postgres": [ { ... } ]`. The two entries of a kind have different names, so you can keep both.
- **Everything else is refused.** A call runs when a rule, a listed program or the reviewer allows it, and no fixed refusal applies. An entry without `allow` refuses every call.
- **Each example has sample calls.** They are written as `ksproxy check` takes them, with the answer it gives: allowed (exit 0) or refused (exit 1). The word after `check` is the flag of the kind (`kube`, `pg`, `mongo` and so on), or `mcp`. `ksproxy check` opens nothing and contacts nothing; for a `local`, `command` or `kafka` target it first looks for the folder, the program, or the client programs and the client file. The tests of ksproxy run every sample of these pages.
- **Quotes are for your shell.** A SQL statement, a JSON document or a word with `*` is quoted, so that the shell passes it unchanged.
- **The account is the real boundary.** Rules match the words of a call. They do not understand what the call does. Give each target a login, a role or a token that can do only what its rules allow; the rules are a second lock.
- **No secret in the inventory.** A credential is always named, never written: an environment variable (`passwordEnv`, `tokenEnv`, `fromEnv` and the like) that `ksproxy start` reads, which may be a command of your password manager (see [SECRETS.md](SECRETS.md)), and for `postgres`, `mysql` and `redis` also the whole connection string (`uriEnv`) or the user name (`userEnv`), or a file you name, such as a kubeconfig or a Kafka client file.
- **Made-up values.** Hosts end in `example.com`, and names such as `web1`, `shop` and `orders` are examples.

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
| [mongodb](kinds/mongodb.md#examples) | read orders | also update orders and add notes |
| [kafka](kinds/kafka.md#examples) | describe topics and groups | also create one topic and reset one group |
| [mcp](kinds/mcp.md#examples) | read Jira issues | also comment on issues of one project |

## A service behind a server and a service in a cluster

The `portforwards` section of an inventory names a way to a service once. A target then uses it with `"portforward": "NAME"` and writes no `host`, `port` or `tunnel`. This inventory has one way through the server `bastion1`, one through the cluster of the target `k8s-dev`, and one through a cluster that only you use (see [The portforwards section](TUNNELS.md#the-portforwards-section)):

```json
{
  "targets": {
    "kubernetes": [
      {
        "name": "k8s-dev",
        "kubeconfig": "~/.kube/dev-viewer.yaml",
        "proxyPort": 8001,
        "allow": ["get ...", "logs ..."]
      }
    ],
    "postgres": [
      {
        "name": "orders-db",
        "portforward": "orders-route",
        "database": "orders",
        "user": "agent_ro",
        "passwordEnv": "ORDERS_DB_PASSWORD",
        "tls": "verify",
        "caFile": "~/certs/orders-ca.pem",
        "allow": ["select count(\\*) from orders"]
      },
      {
        "name": "billing-db",
        "portforward": "billing-route",
        "database": "billing",
        "user": "agent_ro",
        "passwordEnv": "BILLING_DB_PASSWORD",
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
        "kubeconfig": "~/.kube/reports.yaml",
        "to": "reports.reports.svc:8080",
        "localPort": 18080,
        "description": "the reports page"
      }
    ]
  }
}
```

- **The cluster need not be picked.** `billing-db` goes through `k8s-dev`. When `k8s-dev` is picked, it opens first, as a target. When it is not, it opens for the port forwards only, and the agent gets nothing of it. Its login needs the role in [kubernetes.md](kinds/kubernetes.md#the-role-that-the-forwards-need).
- **Both targets check the certificate.** With `"tls": "verify"` no server on the route can read the traffic, and no `NO_CERTIFICATE` warning is given.
- **A port for yourself.** `reports-ui` has a `localPort`. `ksproxy start --portforward reports-ui` opens only `127.0.0.1:18080`, for your browser, with no gate (see [A port for yourself](TUNNELS.md#a-port-for-yourself-localport)). Its cluster is a new one: it opens for this port only, and no agent gets a proxy, a kubeconfig or a tool of it.
- **Only the port, without a start.** `ksproxy portforward reports-ui` opens the same port with no target and nothing for an agent, until Ctrl-C (see [ksproxy portforward](TUNNELS.md#ksproxy-portforward-your-ports-without-a-start)).

## Examples for well-known tools

These entries use the newer fields: `auth.scheme`, `secretHeaders`, `headers`, and a plain `env` value for `command`. Each one is a whole inventory, so you can copy the part you need into your own. Which tools work with which kind, and which were tried on a real server, is in [WORKS-WITH.md](WORKS-WITH.md). Each header and path below was looked up on the page of its maker. Hosts of an account, such as `example.okta.com`, are made up. The API hosts of a maker are the real ones.

How the new fields work:

- **`auth.scheme`** is the word before the key (`GenieKey`, `SSWS`, `Token token=`). The key is in the variable that `tokenEnv` names, without the word.
- **`secretHeaders`** maps a header name to a variable. The value is hidden everywhere.
- **`headers`** maps a header name to a plain text. It is not hidden, so put no key there. A value that looks like a secret is refused.
- **The account is the real boundary.** A rule sees the method and the path, never the query, the body or the headers. Give each token only the right to read.

### Opsgenie

```json
{
  "targets": {
    "http": [
      {
        "name": "opsgenie",
        "baseUrl": "https://api.opsgenie.com",
        "auth": { "scheme": "GenieKey", "tokenEnv": "OPSGENIE_KEY" },
        "description": "alerts, read only",
        "allow": ["GET /v2/alerts", "GET /v2/alerts/*"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check http opsgenie GET /v2/alerts`
- **Refused:** `ksproxy check http opsgenie DELETE /v2/alerts/1234`
- **Note:** an account in the EU region has its own API host. Use the host that the maker's page names for your region.

### Datadog

```json
{
  "targets": {
    "http": [
      {
        "name": "datadog",
        "baseUrl": "https://api.datadoghq.com",
        "secretHeaders": { "DD-API-KEY": "DD_API_KEY", "DD-APPLICATION-KEY": "DD_APP_KEY" },
        "description": "monitors, read only",
        "allow": ["GET /api/v1/monitor"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check http datadog GET /api/v1/monitor`
- **Refused:** `ksproxy check http datadog POST /api/v1/monitor +body`
- **Note:** a read needs both keys. Other Datadog sites have another host (`api.us5.datadoghq.com` for US5).

### PagerDuty

```json
{
  "targets": {
    "http": [
      {
        "name": "pagerduty",
        "baseUrl": "https://api.pagerduty.com",
        "auth": { "scheme": "Token token=", "tokenEnv": "PAGERDUTY_KEY" },
        "headers": { "Accept": "application/vnd.pagerduty+json;version=2" },
        "description": "incidents, read only",
        "allow": ["GET /incidents", "GET /incidents/*"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check http pagerduty GET /incidents`
- **Refused:** `ksproxy check http pagerduty PUT /incidents/ABC123 +body`
- **Note:** `Accept` is allowed in `headers` and takes the place of the one that ksproxy sends. Use a read-only API key.

### Okta

```json
{
  "targets": {
    "http": [
      {
        "name": "okta",
        "baseUrl": "https://example.okta.com",
        "auth": { "scheme": "SSWS", "tokenEnv": "OKTA_TOKEN" },
        "description": "users, read only",
        "allow": ["GET /api/v1/users", "GET /api/v1/users/*"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check http okta GET /api/v1/users`
- **Refused:** `ksproxy check http okta DELETE /api/v1/users/00u1`
- **Note:** an Okta token has the rights of the admin who made it. Make it with a read-only admin role, and limit it to a network range in Okta.

### Notion

```json
{
  "targets": {
    "http": [
      {
        "name": "notion",
        "baseUrl": "https://api.notion.com",
        "auth": { "bearerEnv": "NOTION_TOKEN" },
        "headers": { "Notion-Version": "2022-06-28" },
        "description": "search and read pages, read only",
        "allow": ["POST /v1/search +body", "GET /v1/pages/*"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check http notion POST /v1/search +body`
- **Refused:** `ksproxy check http notion PATCH /v1/pages/abc +body`
- **Note:** search is a `POST` that only reads. Notion needs the version header; use the version your integration was made for (the maker's page lists them). The integration sees only the pages that you share with it.

### Loki with a tenant

```json
{
  "targets": {
    "http": [
      {
        "name": "loki",
        "baseUrl": "https://loki.example.com",
        "auth": { "basicUserEnv": "LOKI_USER", "basicPasswordEnv": "LOKI_PASSWORD" },
        "headers": { "X-Scope-OrgID": "team1" },
        "description": "logs of the tenant team1, read only",
        "allow": ["GET /loki/api/v1/query_range", "GET /loki/api/v1/query", "GET /loki/api/v1/labels"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check http loki GET /loki/api/v1/query_range`
- **Refused:** `ksproxy check http loki POST /loki/api/v1/push +body`
- **Note:** the tenant is a plain `headers` value, so the agent cannot change it. A Loki that runs with one tenant needs no header.

### GitLab

```json
{
  "targets": {
    "http": [
      {
        "name": "gitlab",
        "baseUrl": "https://gitlab.example.com",
        "secretHeaders": { "PRIVATE-TOKEN": "GITLAB_TOKEN" },
        "description": "projects, issues and merge requests, read only",
        "allow": ["GET /api/v4/projects", "GET /api/v4/projects/*/issues", "GET /api/v4/projects/*/merge_requests"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check http gitlab GET /api/v4/projects/42/issues`
- **Refused:** `ksproxy check http gitlab DELETE /api/v4/projects/42`
- **Note:** use the number of a project, not its path. GitLab writes the path with `%2F`, which ksproxy refuses in every path. Use a token with the scope `read_api`.

### aws

```json
{
  "targets": {
    "command": [
      {
        "name": "aws-ro",
        "program": "aws",
        "env": {
          "AWS_ACCESS_KEY_ID": { "fromEnv": "AWS_RO_ID" },
          "AWS_SECRET_ACCESS_KEY": { "fromEnv": "AWS_RO_SECRET" },
          "AWS_REGION": "eu-west-1",
          "AWS_PAGER": ""
        },
        "description": "AWS, read only",
        "allow": ["ec2 describe-instances", "s3 ls", "sts get-caller-identity"]
      }
    ]
  }
}
```

- **Allowed:** `ksproxy check command aws-ro ec2 describe-instances`
- **Refused:** `ksproxy check command aws-ro ec2 terminate-instances`
- **Note:** `AWS_REGION` is a plain text, and the two keys are named with `fromEnv`. `AWS_PAGER` with an empty text turns the pager off. Names that make a program read another file, such as `AWS_CONFIG_FILE`, are refused. Give the keys an IAM user that can only read. Do not allow `secretsmanager`: it prints secrets.

### Neo4j, through mcp

```json
{
  "targets": {
    "mcp": [
      {
        "name": "neo4j",
        "command": ["uvx", "mcp-neo4j-cypher@0.6.0", "--transport", "stdio"],
        "env": {
          "NEO4J_URI": "bolt://neo4j1.example.com:7687",
          "NEO4J_USERNAME": "agent_ro",
          "NEO4J_PASSWORD": { "fromEnv": "NEO4J_RO_PASSWORD" },
          "NEO4J_READ_ONLY": "true"
        },
        "description": "graph, read only",
        "allow": ["get_neo4j_schema", "read_neo4j_cypher"]
      }
    ]
  }
}
```

- **Can do:** the two read tools. The write tool is not in `allow`, so it is refused.
- **Note:** `NEO4J_READ_ONLY` is a help of the server. The lock is the `allow` list, and the real boundary is a Neo4j user that may only read. `get_neo4j_schema` needs the APOC plugin in Neo4j.

### Snowflake, through mcp

```json
{
  "targets": {
    "mcp": [
      {
        "name": "snowflake",
        "url": "https://account1.snowflakecomputing.com/api/v2/databases/SALES/schemas/PUBLIC/mcp-servers/sales_mcp",
        "login": "token",
        "tokenEnv": "SNOWFLAKE_PAT",
        "description": "Snowflake MCP server sales_mcp",
        "allow": ["sales_analyst"]
      }
    ]
  }
}
```

- **Note:** this is the MCP server that Snowflake runs itself. The token is a programmatic access token, restricted to a role that may only use that server. The tool names are those in the specification of your server; `sales_analyst` is made up.

### ClickHouse, through mcp

```json
{
  "targets": {
    "mcp": [
      {
        "name": "clickhouse",
        "command": ["uvx", "mcp-clickhouse@0.10.0"],
        "env": {
          "CLICKHOUSE_HOST": "ch1.example.com",
          "CLICKHOUSE_USER": "agent_ro",
          "CLICKHOUSE_PASSWORD": { "fromEnv": "CLICKHOUSE_RO_PASSWORD" },
          "CLICKHOUSE_SECURE": "true",
          "CLICKHOUSE_ALLOW_WRITE_ACCESS": "false"
        },
        "description": "ClickHouse, read only",
        "allow": ["list_databases", "list_tables", "run_query"]
      }
    ]
  }
}
```

- **Note:** `run_query` takes any statement. `CLICKHOUSE_ALLOW_WRITE_ACCESS` is a help of the server, not the lock. Give it a ClickHouse user that may only read. The other way to ClickHouse is the `http` kind with `GET` rules.
