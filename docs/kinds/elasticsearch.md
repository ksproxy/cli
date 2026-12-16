# The elasticsearch kind

An `elasticsearch` target is the REST API of an Elasticsearch cluster. The agent sends one request with the `elasticsearch_request` tool, and the word for `ksproxy check` is `es`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Block rules](#block-rules)
- [Examples](#examples)

## Reference

```json
{
  "targets": {
    "elasticsearch": [
      {
        "name": "es-logs",
        "url": "https://es.internal.example.com:9200",
        "userEnv": "ES_USER",
        "passwordEnv": "ES_PASSWORD",
        "description": "logs, read only",
        "allow": ["GET /_cluster/health", "GET /_cat/...", "GET /logs-*/_search", "POST /*/_search +body", "GET /*/_mapping"],
        "block": ["DELETE /...", "regex(.*_security.*)"]
      }
    ]
  }
}
```

`block` is optional: a list of rules that refuse a request, whatever `allow` holds (see [Block rules](#block-rules)).

Use `userEnv` with `passwordEnv` (basic auth), or `apiKeyEnv` (sent as `Authorization: ApiKey <value>`), or neither. Giving both forms is an error. `url` follows the same rules as `baseUrl` of the `http` kind: `http` or `https`, and with plain `http` to another host, `ksproxy start` and `ksproxy check` warn that the credential and every answer can be read by anyone on the way. For `https` behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca).

- **Flag and label.** `ksproxy start --es a,b`. Label `es`.
- **Tunnel.** `tunnel` is allowed. No port is opened: each request goes through its own ssh stream to the host and port of `url` (80 or 443 when it names none), the `Host` header is the real host, and with `https` the certificate is still checked against the real host. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for a tunnelled request. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` names a port forward of the inventory in place of `tunnel`, and the target keeps its own address, which must be the `to` of the port forward. Not both. See [TUNNELS.md](../TUNNELS.md#the-portforwards-section).
- **Tool.** `elasticsearch_request { target, method, path, query?, body?, timeout_seconds? }`, with the same inputs as `http_request`.
- **Words and rules.** The same as for `http`: the method, one word per segment, `+body`. The query is not matched by rules, as for `http`. Rules:
  - `GET /_cat/...` allows `GET /_cat/indices` and `GET /_cat/shards/orders`, and refuses `POST /_cat/indices`.
  - `POST /*/_search +body` allows a search with a JSON body on any one index, and refuses a search without a body.
  - `GET /logs-*/_search` allows only the literal index name `logs-*`, because a star inside a segment is literal. Write `GET /*/_search` to allow every index.
  - `POST /_bulk +body` allows a bulk request; `POST /* +body` and `* /... +body` refuse it.
  - `DELETE /logs-old` allows deleting the index `logs-old`; `DELETE /*` and `* /logs-old` refuse it.
  - `POST /orders/_search +body +key:script_score +key:script` allows a `function_score` search with `script_score`. A real `script_score` holds its script under a key `script`, which is refused on its own, so the rule names both keys; with `+key:script_score` alone, or without the endings, it is refused.
  - `+key:NAME` may name a key that holds `script` in any letter case, or `remove_index`, `runtime`, `runtime_mappings`, `search_pipeline` or `wrapper`; `+query:NAME` may name `source`, `source_content_type` or a method override name of the `http` kind. An ending that names anything else is an inventory error that says what may be named.
  - `GET /orders/_search +query:source +query:source_content_type` lets a whole request body through the query: Elasticsearch reads `source` as the body, and that body is not checked for `script`, `runtime`, `remove_index`, `search_pipeline` or `wrapper` keys. Name `source` only when the user may send any search.
- **Named words open a fixed refusal.** A fixed refusal below is passed only by a rule that names every word it tests: the method when it tests the method, each path segment it tests as a literal segment of the rule, written as the request writes it, a body key by `+key:KEY` with the exact key, and a query name by `+query:NAME` with the exact name. A `regex(...)` rule names the method and the segments it writes out that stand alone, as [RULES.md](../RULES.md#what-a-rule-opens) says, and never a key or a query name. `*`, `...`, a part of a regex that is not written out, and `"allow": "any"` name nothing, so they pass no fixed refusal. The refusal ends with `the rule RULE matches this request and does not name it`, RULE the first rule that matched the request, or, for a `regex(...)` rule, which may write the word in an alternative that did not match or where it does not stand alone, `the rule RULE matches this request, but not in a way that names it`, or with `no rule of this target matches this request and names it` when no rule matched or the target allows `"any"`, and it never goes to the reviewer.
- **Fixed refusals** (segments are compared decoded and in lower case; the words each one tests are in brackets):
  - any path with a segment `_bulk`, `_delete_by_query`, `_update_by_query`, `_reindex`, `_scripts`, `_snapshot`, `_security`, `_ingest`, `_ilm`, `_slm`, `_license`, `_xpack` (the 7.x routes to security and the license), `_data_frame` (the older prefix of `_transform`, which Elasticsearch 7 still answers as `_data_frame/transforms`) or `_rank_eval` (the ranking evaluation, which runs search templates held as Mustache text that the scan of the body cannot read) [that segment];
  - for OpenSearch, any path with a segment `_opendistro` (its older prefix, which it still answers, refused whole as `_xpack` is), or a segment of a plugin that changes the cluster, runs code, sends data out or starts jobs: `_ism` and `_sm` (index state and snapshot management, the twins of `_ilm` and `_slm`), `_ml` (ML Commons: models, connectors to outside services, agents), `_sql`, `_ppl`, `_async_query`, `_datasources` and `_directquery` (the query plugin, which can delete, run Spark jobs, and query and write to outside data sources), `_alerting`, `_notifications`, `_replication`, `_rollup`, `_transform`, `_security_analytics`, `_anomaly_detection`, `_flow_framework`, `_knn` (model training and warm-up), `_reports`, `_performanceanalyzer`, `_ltr`, `_search_relevance`, `_remotestore` (its restore is the twin of a snapshot restore) or `_wlm` (workload management). This list covers these OpenSearch plugins, not every API that changes the cluster. These segments are refused wherever they stand, so `/_plugins/_ism/...`, `/_opendistro/_ism/...`, the Elasticsearch paths `/_ml/...`, `/_sql`, `/_rollup/...` and `/_transform/...`, the `_ltr` paths of the learning to rank plugin of Elasticsearch, and a document whose id is such a word, as in `GET /logs/_doc/_ml`, alike: a rule that names the segment, such as `GET /logs/_doc/_ml`, passes it, and `GET /logs/_doc/*` does not. An index name cannot start with `_`, so no index is one of them [that segment];
  - `_nodes` followed by a segment `shutdown` or `reload_secure_settings`, `_search` followed by `pipeline` (a search pipeline can run a script or a model, as an ingest pipeline can), `_search` or `_msearch` followed by `template` (a search template holds the search as Mustache text, so a script, a runtime field or a search pipeline in it is not seen by the scan of the body; `_render/template` only renders and passes, and the `_search` of a search application runs only the template that its owner stored, with the params of the body, which are scanned), and `_plugins` followed by `geospatial` (an IP2Geo data source downloads from an outside address), with any method [both segments];
  - `_cluster` followed by a segment `settings`, `reroute`, `decommission` or `routing` (the OpenSearch zone decommission and weighted routing), and `_query` followed by `settings` (the settings of the OpenSearch query plugin), with any method but `GET` [the method and both segments];
  - `DELETE` on an index (a path of one segment) [the method and the segment], `DELETE /`, which has no segment to name, so no rule passes it, on `_all` [the method and `_all`], and on a path with a `_data_stream` segment [the method and that segment];
  - any method but `GET`, `HEAD` or `POST` on a path that ends in `_search`, `_count` or `_msearch` [the method and the last segment], and any method but `GET` or `HEAD` on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere in it (any other method there writes the mapping or the settings, and Elasticsearch 7 still accepts typed and plural paths such as `/logs/_mapping/_doc` and `/logs/_doc/_mappings`) [the method and that segment];
  - a body that holds, at any depth, a key whose name holds `script` in any letter case (`script`, `script_fields`, `scripted_metric`, `script_score`, `bucket_script`, `minimum_should_match_script` and the like), a key `runtime_mappings` or `runtime` (runtime fields run a script), a key `remove_index` (an `_aliases` action that deletes an index), a key `search_pipeline` (an OpenSearch search pipeline written in the search itself, whose processors can call a model, as a stored one can), or a key `wrapper` (a wrapper query holds a whole query as base64 text, a script query too, which the scan cannot read) [each such key, by its exact name]; and a body nested deeper than 32 levels, which no rule passes, as it is a limit of the scan;
  - the query names `source` and `source_content_type` in any letter case, because Elasticsearch reads `source` as the request body, which would pass the body checks and a rule without `+body` [the exact query name];
  - everything under "Refused unless a rule names them" and "Fixed refusals" of the `http` kind.
- **Never reviewed.** A request with a body.
- **Installed on the machine.** Nothing.
- **Limits.** The same as `http`: no header from the agent, no redirect, reply cut at the output limit (256 KiB by default), body at most 64 KiB and 32 levels deep, the common time limit. A secret value is hidden as a JSON body writes it, too.

## Block rules

`block` is an optional list of rules, written like the rules of `allow` but without an ending. A request that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that names a word of a fixed refusal (such as `POST /_bulk +body`), a `+key:` or `+query:` ending, `"allow": "any"` and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`; it is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every request as before; with `block`, a request is either refused with this text, or decided exactly as it would be without the field.

```json
{
  "name": "es-logs",
  "url": "https://es.example.com:9200",
  "apiKeyEnv": "ES_LOGS_API_KEY",
  "allow": ["GET /_cat/...", "POST /*/_search +body", "DELETE /logs-old"],
  "block": ["POST /orders/_search", "regex(.*_security.*)"]
}
```

A block rule works on this kind as on the `http` kind, see [Block rules of the http kind](http.md#block-rules): the same words (the method in capitals, one word per segment with its `/`, `+body`), the same matching, a word rule that blocks a request with a body and without one, a `regex(...)` rule tried with `+body` and without it, and the same warnings and limits. Here a block rule is tried right after the reader and before the fixed refusals of the kind, so `POST /_bulk` under `"allow": "any"` and the block rule `regex(.*)` gets the block text, not `_bulk refused`. The errors name the kind: `elasticsearch "NAME": block[N]: a block rule takes no ending: it blocks the request whatever comes with it` and `block[N]: a block rule is a method and a path, for example GET /_cat/indices, with no ending`. A `regex(...)` block rule refuses every request whose words, joined by single spaces with ` +body` at the end when there is a body, are longer than 1000 characters.

### What a block rule does not see

A block list is a list of words, so it is only as strong as `allow` is narrow. On this kind a narrow `allow`, the fixed refusals and the rights of the credential are the main guard, and `block` is a second one. Here are examples, not every form; each is pinned by a test in `test/http-block.test.js` as it really decides:

- **The query.** Never in the words. A query `source` carries a whole search body: under `GET /logs/_search +query:source +query:source_content_type`, neither `regex(.*match_all.*)` nor `POST /logs/_search` sees it.
- **An action inside a body.** Under `POST /_bulk +body`, a `_bulk` body that deletes a document of `logs-old` is not seen by `DELETE /logs-old` or `regex(.*logs-old.*)`. The index of a `_msearch` is in its body: `POST /secret/_search` and `regex(.*secret.*)` do not see `POST /_msearch` with `{"index": "secret"}`. A script in an `_update` body, under a rule that names `+key:script`, is not seen by `regex(.*script.*)`.
- **Another path to the same index.** `POST /logs-old/...` does not see `/logs-o*/_search` (a pattern), `/logs-alias/_search` (an alias), `/_all/_search`, `/logs-old,orders/_search` (a comma list), `/%6Cogs-old/_search` (a percent code) or `/LOGS-OLD/_search`. `POST /secret/_search` does not see `POST /_search`, which searches every index.
- **Decoded words.** The fixed refusals compare a segment decoded and in lower case, a block rule compares it as written: `POST /_bulk` does not see `POST /_b%75lk`, which the fixed refusal still refuses (`_bulk refused`) unless a rule names that segment as written; `DELETE /logs-old` does not see `DELETE /%6Cogs-old`, which is refused as `index delete refused` unless a rule names it.
- **The forms of the `http` kind.** The letter case of a segment and of a percent code, the body, `*` against a longer path (end the rule with `...`), and the spaces of a pattern are as in [the http kind](http.md#what-a-block-rule-does-not-see). A slash at the end, `//`, `..` and an encoded `/` are refused by the reader before any rule.

To refuse a word wherever it stands in the method and the path, write `regex(.*WORD.*)`, for example `regex(.*_security.*)`.

## Examples

The REST API of Elasticsearch. Rules work as for `http`. Bulk writes, deletes by query, scripts, snapshots, security and a few other areas are refused unless a rule names them (see [the reference](#reference)).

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
- **Refused:** `ksproxy check es es-logs DELETE /logs-2026.11`: deleting an index needs a rule that names `DELETE` and the index.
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
- **Refused:** `ksproxy check es search-rw POST /products/_delete_by_query +body`: no rule names `_delete_by_query`.
- **Safety:** a rule cannot see what the update body changes. A body key that runs a script is refused unless a rule names it with `+key:`, but give the user write rights on `products` only.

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
