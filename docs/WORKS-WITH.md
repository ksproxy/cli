# Works with

Tools and databases that ksproxy serves with the kinds it has, and the kind to use for each. Each line is a tool that was tried on a real server.

- **Tried** means a real server, in one of three ways: the trial with ksproxy 0.15.0, a try while a later kind was built, or the end-to-end tests (`scripts/e2e.sh`), which run real servers in containers before each release.
- **Only in the end-to-end tests:** Redis 7 (`redis:7-alpine`), Elasticsearch 8.19 (`elasticsearch:8.19.25`), RabbitMQ 3.10 (`rabbitmq:3.10.5-management`), SQLite 3 (the `sqlite3` program of the test image) and Cassandra 5.0 (`cassandra:5.0`). Oracle Database Free 23.26, SQL Server 2022 and ScyllaDB 2026.4 were tried while their kinds were built. The other rows were tried in the 0.15.0 trial, and PostgreSQL 17, MariaDB 11.4 and MongoDB 7 are in the end-to-end tests too.
- ScyllaDB 2026.4 was tried by hand with the `cassandra` kind; `DESCRIBE` does not run there ([kinds/cassandra.md](kinds/cassandra.md#what-you-take-on)).
- The fields of each kind are on its page in [kinds](kinds/).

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
| Oracle Database Free 23.26, with Instant Client 23.26 | `oracle` | tried |
| MySQL 8.4 | `mysql` | tried |
| MariaDB 11.4 | `mysql` | tried |
| Percona Server 8.0 | `mysql` | tried |
| Cassandra 5.0 | `cassandra` | tried |
| ScyllaDB 2026.4 | `cassandra` | tried |
| SQL Server 2022 | `mssql` | tried |
| Redis 7 | `redis` | tried |
| Valkey | `redis` | tried |
| KeyDB | `redis` | tried |
| MongoDB 7 | `mongodb` | tried |
| Percona Server for MongoDB | `mongodb` | tried |
| Elasticsearch 8.19 | `elasticsearch` | tried |
| OpenSearch 2.19 | `elasticsearch` | tried |
| Kafka 4.1 | `kafka` | tried |
| Redpanda | `kafka` | tried |
| RabbitMQ 3.10 | `rabbitmq` | tried |
| SQLite 3 | `sqlite` | tried |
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

> [!WARNING]
> **A read-only header is a help, not the lock.** A header or a setting of a server that asks it to be read-only asks the server to hold back. The lock is the `allow` list, and the real boundary is the account behind the credential.

> [!WARNING]
> **Some commands print secrets of others** and should not be allowed: `docker inspect`, `helm get values`, `terraform state pull`, `aws secretsmanager` and `gcloud auth print-access-token`.
