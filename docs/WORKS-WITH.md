# Works with

This page lists tools and databases that ksproxy can serve with the kinds it has, and the kind to use for each. Each line is a tool that was tried on a real server. Tools that were only known from the maker's page are not listed: the page of each maker could not be read when they were checked, and a row stays out until it is confirmed there.

- **Tried** means a real server, with ksproxy 0.15.0.
- The fields of each kind are on its page in [kinds](kinds/). [EXAMPLES.md](EXAMPLES.md#examples-for-well-known-tools) has no entries for well-known tools for now.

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
| MongoDB 7 | `mongodb` | tried |
| Percona Server for MongoDB | `mongodb` | tried |
| OpenSearch 2.19 | `elasticsearch` | tried |
| Kafka 4.1 | `kafka` | tried |
| Redpanda | `kafka` | tried |
| Prometheus | `http` | tried |
| Loki | `http` | tried |
| CouchDB | `http` | tried |
| etcd | `http` | tried |
| NATS monitoring | `http` | tried |
| InfluxDB 2 | `http` | tried |
| Meilisearch | `http` | tried |
| Qdrant | `http` | tried |
| Consul | `http` | tried |
| Neo4j | `http` | tried; one rule covers reads and writes there, so use a login that may only read |
| ClickHouse | `http` | tried, with `GET` rules only; not over its MySQL port |

## Known limits

- **Redis Cluster** needs one target for each node.
- **PgBouncer** in statement mode never works.
- **Materialize** and **RisingWave** do not work.
- **A read-only header is a help, not the lock.** A header or a setting of a server that asks it to be read-only asks the server to hold back. The lock is the `allow` list, and the real boundary is the account behind the credential.
- **Some commands print secrets of others** and should not be allowed: `docker inspect`, `helm get values`, `terraform state pull`, `aws secretsmanager` and `gcloud auth print-access-token`.
