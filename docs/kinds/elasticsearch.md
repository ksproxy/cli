# The elasticsearch kind

An `elasticsearch` target is the REST API of an Elasticsearch cluster. The agent sends one request with the `elasticsearch_request` tool, and the word for `ksproxy check` is `es`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

```json
{
  "elasticsearch": [
    {
      "name": "es-logs",
      "url": "https://es.internal.example.com:9200",
      "userEnv": "ES_USER",
      "passwordEnv": "ES_PASSWORD",
      "description": "logs, read only",
      "allow": ["GET /_cluster/health", "GET /_cat/...", "GET /logs-*/_search", "POST /*/_search +body", "GET /*/_mapping"]
    }
  ]
}
```

Use `userEnv` with `passwordEnv` (basic auth), or `apiKeyEnv` (sent as `Authorization: ApiKey <value>`), or neither. Giving both forms is an error. `url` follows the same rules as `baseUrl` of the `http` kind: `http` or `https`, and with plain `http` to another host, `ksproxy start` and `ksproxy check` warn that the credential and every answer can be read by anyone on the way. For `https` behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca).

- **Flag and label.** `ksproxy start --es a,b`. Label `es`.
- **Tunnel.** `tunnel` is allowed. No port is opened: each request goes through its own ssh stream to the host and port of `url` (80 or 443 when it names none), the `Host` header is the real host, and with `https` the certificate is still checked against the real host. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for a tunnelled request. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Tool.** `elasticsearch_request { target, method, path, query?, body?, timeout_seconds? }`, with the same inputs as `http_request`.
- **Words and rules.** The same as for `http`: the method, one word per segment, `+body`. The query is not matched by rules, as for `http`. Rules:
  - `GET /_cat/...` allows `GET /_cat/indices` and `GET /_cat/shards/orders`, and refuses `POST /_cat/indices`.
  - `POST /*/_search +body` allows a search with a JSON body on any one index, and refuses a search without a body.
  - `GET /logs-*/_search` allows only the literal index name `logs-*`, because a star inside a segment is literal. Write `GET /*/_search` to allow every index.
- **Fixed refusals** (segments are compared decoded and in lower case):
  - any path with a segment `_bulk`, `_delete_by_query`, `_update_by_query`, `_reindex`, `_scripts`, `_snapshot`, `_security`, `_ingest`, `_ilm`, `_slm`, `_license` or `_xpack` (the 7.x routes to security and the license);
  - `_nodes` followed by a segment `shutdown` or `reload_secure_settings`;
  - `_cluster` followed by a segment `settings` or `reroute`, with any method but `GET`;
  - `DELETE` on an index (a path of one segment or less), on `_all`, and on a path with a `_data_stream` segment;
  - any method but `GET`, `HEAD` or `POST` on a path that ends in `_search`, `_count` or `_msearch`, and any method but `GET` or `HEAD` on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere in it (any other method there writes the mapping or the settings, and Elasticsearch 7 still accepts typed and plural paths such as `/logs/_mapping/_doc` and `/logs/_doc/_mappings`);
  - a body that holds, at any depth, a key whose name holds `script` in any letter case (`script`, `script_fields`, `scripted_metric`, `script_score`, `bucket_script`, `minimum_should_match_script` and the like), a key `runtime_mappings` or `runtime` (runtime fields run a script), or a key `remove_index` (an `_aliases` action that deletes an index); and a body nested deeper than 32 levels;
  - the query names `source` and `source_content_type` in any letter case, because Elasticsearch reads `source` as the request body, which would pass the body checks and a rule without `+body`;
  - everything under "Fixed refusals" of the `http` kind (the strict reader).
- **Never reviewed.** A request with a body.
- **Installed on the machine.** Nothing.
- **Limits.** The same as `http`: no header from the agent, no redirect, reply cut at the output limit (256 KiB by default), body at most 64 KiB and 32 levels deep, the common time limit. A secret value is hidden as a JSON body writes it, too.

## Examples

The REST API of Elasticsearch. Rules work as for `http`. Bulk writes, deletes by query, scripts, snapshots, security and a few other areas are always refused (see [the reference](#reference)).

**Read-only:** search the log indices.

```json
{
  "name": "es-logs",
  "url": "https://es.example.com:9200",
  "apiKeyEnv": "ES_LOGS_API_KEY",
  "description": "logs, read only",
  "allow": [
    "GET /_cluster/health",
    "GET /_cat/indices",
    "GET /*/_mapping",
    "POST /*/_search +body",
    "POST /*/_count +body"
  ]
}
```

- **Can do:** see the health of the cluster, list the indices, read a mapping, and search or count in any index pattern, `_all` included.
- **Allowed:** `ksproxy check es es-logs POST /logs-2026.11/_search +body`
- **Refused:** `ksproxy check es es-logs DELETE /logs-2026.11`: deleting an index is never allowed, whatever the rules say.
- **Safety:** `*` is one path segment, which can be `_all`, `*`, a pattern or a comma list, so `POST /*/_search +body` can search every index, `.security` included. The API key decides which indices can be read; give it read rights on the log indices only.

**Read and write:** documents of one index may be updated.

```json
{
  "name": "search-rw",
  "url": "https://es.example.com:9200",
  "userEnv": "ES_SEARCH_USER",
  "passwordEnv": "ES_SEARCH_PASSWORD",
  "description": "products index, may update documents",
  "allow": [
    "GET /_cluster/health",
    "POST /products/_search +body",
    "GET /products/_doc/*",
    "POST /products/_update/* +body"
  ]
}
```

- **Can do:** search `products`, read one document, and update one document by its id.
- **Allowed:** `ksproxy check es search-rw POST /products/_update/sku-1042 +body`
- **Refused:** `ksproxy check es search-rw POST /products/_delete_by_query +body`: `_delete_by_query` is never allowed.
- **Safety:** a rule cannot see what the update body changes. A body key that runs a script is always refused, but give the user write rights on `products` only.

**Behind a server:** the read-only target of this kind, for a cluster that only `bastion1` can reach.

```json
{
  "name": "es-via",
  "url": "https://es.internal.example.com:9200",
  "apiKeyEnv": "ES_LOGS_API_KEY",
  "tunnel": {
    "host": "bastion1"
  },
  "description": "logs through bastion1, read only",
  "allow": [
    "GET /_cluster/health",
    "POST /*/_search +body"
  ]
}
```

No loopback port is opened for `elasticsearch`. The certificate is still checked against `es.internal.example.com`. See [TUNNELS.md](../TUNNELS.md).
