# Works with

This page lists tools and databases that ksproxy can serve with the kinds it has, and the kind to use for each. Each line says if it was tried on a real server or is known from the maker's page only. A line from the maker's page means that the header, the path or the port was read there. It was not run.

- **Tried** means a real server, with ksproxy 0.15.0.
- **Maker's page only** means it was not tried. Try it with a login that can only read, and look at `ksproxy check` and `ksproxy doctor` first.
- **Examples** for many of these are in [EXAMPLES.md](EXAMPLES.md#examples-for-well-known-tools). The fields of each kind are on its page in [kinds](kinds/).

## The table

| Tool | Kind to use | Status |
|---|---|---|
| PostgreSQL 17 | `postgres` | tried |
| CockroachDB | `postgres` | tried |
| TimescaleDB | `postgres` | tried |
| Citus | `postgres` | tried |
| ParadeDB | `postgres` | tried |
| pgvector | `postgres` | tried |
| YugabyteDB | `postgres` | tried |
| Pgpool-II | `postgres` | tried |
| MySQL 8.4 | `mysql` | tried |
| MariaDB 11.4 | `mysql` | tried |
| Percona Server 8.0 | `mysql` | tried |
| Valkey | `redis` | tried |
| KeyDB | `redis` | tried |
| Redis | `redis` | maker's page only |
| MongoDB 7 | `mongodb` | tried |
| Percona Server for MongoDB | `mongodb` | tried |
| OpenSearch 2.19 | `elasticsearch` | tried |
| Elasticsearch | `elasticsearch` | maker's page only |
| Kafka 4.1 | `kafka` | tried |
| Redpanda | `kafka` | tried |
| RabbitMQ | `rabbitmq` | maker's page only |
| SQLite | `sqlite` | maker's page only |
| Prometheus | `http` | tried |
| Loki | `http` | tried; a tenant in `headers` is newer than 0.15.0 and was not tried |
| CouchDB | `http` | tried |
| etcd | `http` | tried |
| NATS monitoring | `http` | tried |
| InfluxDB 2 | `http` | tried |
| Meilisearch | `http` | tried |
| Qdrant | `http` | tried |
| Consul | `http` | tried |
| Neo4j | `http` | tried; one rule covers reads and writes there, so use a login that may only read |
| ClickHouse | `http` | tried, with `GET` rules only; not over its MySQL port |
| ClickHouse | `mcp` (`mcp-clickhouse`) | maker's page only |
| Neo4j | `mcp` (`mcp-neo4j-cypher`) | maker's page only |
| Snowflake | `mcp` (the server that Snowflake runs) | maker's page only |
| Opsgenie | `http`, `auth.scheme` `GenieKey` | maker's page only |
| Datadog | `http`, `secretHeaders` | maker's page only |
| PagerDuty | `http`, `auth.scheme` `Token token=` | maker's page only |
| Okta | `http`, `auth.scheme` `SSWS` | maker's page only |
| Notion | `http`, `headers` for `Notion-Version` | maker's page only |
| GitLab | `http`, `secretHeaders` `PRIVATE-TOKEN` | maker's page only |
| Grafana | `http` | maker's page only |
| Grafana Mimir, Grafana Tempo | `http`, tenant in `headers` | maker's page only |
| HashiCorp Vault | `http`, `secretHeaders` `X-Vault-Token` | maker's page only |
| HashiCorp Nomad | `http`, `secretHeaders` `X-Nomad-Token` | maker's page only |
| Typesense | `http`, `secretHeaders` `X-TYPESENSE-API-KEY` | maker's page only |
| GitHub (REST) | `http` with a bearer token, or `command` with `gh` | maker's page only |
| Cloudflare | `http` with a bearer token | maker's page only |
| Sentry | `http` with a bearer token | maker's page only |
| Slack (Web API) | `http` with a bearer token | maker's page only |
| Stripe | `http` with a bearer token | maker's page only |
| SonarQube | `http` with a bearer token | maker's page only |
| Argo CD | `http` with a bearer token | maker's page only |
| Jenkins | `http` with basic login (user and API token) | maker's page only |
| Jira, Confluence | `mcp` | maker's page only |
| AWS | `command` with `aws`, plain `AWS_REGION` in `env` | maker's page only |
| Google Cloud, Azure | `command` with `gcloud` or `az` | maker's page only |

## Known limits

- **Redis Cluster** needs one target for each node.
- **PgBouncer** in statement mode never works.
- **Materialize** and **RisingWave** do not work.
- **A read-only header is a help, not the lock.** A header such as `X-Gitlab-Mcp-Server-Read-Only: true`, or a setting such as `NEO4J_READ_ONLY`, asks the server to hold back. The lock is the `allow` list, and the real boundary is the account behind the credential.
- **Some commands print secrets of others** and should not be allowed: `docker inspect`, `helm get values`, `terraform state pull`, `aws secretsmanager` and `gcloud auth print-access-token`.
