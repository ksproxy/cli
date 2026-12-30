# The elasticsearch kind

Send one request at a time to the REST API of an Elasticsearch (or OpenSearch) cluster. The agent uses the `elasticsearch_request` tool. The word for `ksproxy check` is `es`. Shared service facts: [SERVICES.md](../SERVICES.md). Rule tokens: [RULES.md](../RULES.md#rule-tokens). Request words, the query and the fixed refusals of the path and body that every http kind shares: [http.md](http.md). The short version of every kind: [README](../../README.md#targets-and-rules). Limits of every service kind: [what these kinds do not protect against](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How a request arrives](#how-a-request-arrives)
- [What is refused whatever the rules say](#what-is-refused-whatever-the-rules-say)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One request per call,** matched by method, path and `+body`, as for [http](http.md). The agent never sees the credential.
- **Dangerous areas are closed:** bulk writes, deletes by query, scripts, snapshots, security and more are refused unless a rule names them.

> [!WARNING]
> `*` is one path segment: it can be `_all`, `*`, a pattern or a comma list. `POST /*/_search +body` can search every index, `.security` included. The rights of the API key are the real boundary.

## Set it up

1. Copy the **Read-only** entry of [Examples](#examples) under `elasticsearch` in `~/.config/ksproxy/inventory.json` (inside `"targets"`), and change `url` and the names under `credentials`.
2. Remember the key, hidden ([SECRETS.md](../SECRETS.md#set-it-up)): `ksproxy secrets set ES_LOGS_API_KEY`
3. Test a rule. Nothing is opened: `ksproxy check es es-logs GET /_cluster/health`
4. Check the connection: `ksproxy doctor --es es-logs`
5. Open it: `ksproxy start --es es-logs`

> [!TIP]
> The query cannot be tried in `ksproxy check`. Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `url` | `http` or `https`. Plain `http` to another host: `ksproxy start` and `ksproxy check` warn that the credential and every answer can be read by anyone on the way. Use `https`. A proxy that replaces certificates: [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca). |
| `credentials` | Optional. The login: the keys below. |
| `tunnel` | Optional. For a cluster that only a server reaches. No port is opened; with `https` the certificate is still checked against the real host, and a proxy of the environment is never used for such a request. [TUNNELS.md](../TUNNELS.md#what-each-kind-does) |
| `portforward` | Optional. A port forward of the inventory in place of `tunnel`; `url` must be its `to`. [TUNNELS.md](../PORTFORWARDS.md#in-short) |
| `block` | Optional. Rules that refuse a request whatever `allow` holds. [Block rules](#block-rules) |

| Key of `credentials` | Takes |
|---|---|
| `user` with `password` | Basic auth. `user` is plain text (1 to 256 printable characters) or a source; `password` is a source. |
| `apiKey` | A source. Sent as `Authorization: ApiKey <value>`. Use one form, or neither; both is an error. |

- **Sources.** A source is `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources).
- **Old fields.** `userEnv`, `passwordEnv` and `apiKeyEnv` still work, with a warning, until 1.0: [The old fields](../SECRETS.md#the-old-fields).
- **Tunnel login.** The ssh password and key of a `tunnel` go in `tunnel.credentials` ([SECRETS.md](../SECRETS.md#the-keys-of-each-kind)).

The flag is `ksproxy start --es a,b`, the label `es`. Nothing is installed on the machine. Other fields: [SERVICES.md](../SERVICES.md).

<details>
<summary>How a tunnelled request travels</summary>

Each request has its own ssh stream to the host and port of `url` (80 or 443 when it names none). The `Host` header is the real host, and with `https` the certificate is checked against it. Plain `http` is allowed and gets the warning that the servers on the route can read and change the traffic. A proxy of the environment is never used for such a request. `tunnel` and `portforward` are not both allowed.

</details>

## How a request arrives

The tool is `elasticsearch_request { target, method, path, query?, body?, timeout_seconds? }`, with the same inputs as `http_request`. Rules match the method, one word per path segment and `+body`, never the query.

| Rule | Allows | Refuses |
|---|---|---|
| `GET /_cat/...` | `GET /_cat/indices`, `GET /_cat/shards/orders` | `POST /_cat/indices` |
| `POST /*/_search +body` | a search with a JSON body on any one index | a search without a body |
| `POST /_bulk +body` | a bulk request | `POST /* +body` and `* /... +body` |
| `DELETE /logs-old` | deleting `logs-old` | `DELETE /*` and `* /logs-old` |
| `GET /logs-*/_search` | only the literal index name `logs-*` | `GET /logs-2026/_search` (write `GET /*/_search` to allow every index) |

- **A request with a body is never reviewed.** The reviewer sees only words.
- **Limits.** As for [http](http.md): body at most 64 KiB and 32 levels, reply cut at 256 KiB by default. A star inside a segment (`logs-*`) is literal.

<details>
<summary>Endings that open a fixed refusal: <code>+key:</code> and <code>+query:</code></summary>

- `POST /orders/_search +body +key:script_score +key:script` allows a `function_score` search with `script_score`. A real `script_score` holds its script under a key `script`, which is refused on its own, so the rule names both keys. With `+key:script_score` alone, or without the endings, it is refused.
- `+key:NAME` may name a key that holds `script` in any letter case, or `remove_index`, `runtime`, `runtime_mappings`, `search_pipeline` or `wrapper`. `+query:NAME` may name `source`, `source_content_type` or a method override name of the [http kind](http.md). An ending that names anything else is an inventory error that says what may be named.
- `GET /orders/_search +query:source +query:source_content_type` lets a whole request body through the query: Elasticsearch reads `source` as the body, and that body is not checked for `script`, `runtime`, `remove_index`, `search_pipeline` or `wrapper` keys.

</details>

> [!WARNING]
> Name `source` only when the user may send any search: Elasticsearch reads `source` as the body, and that body is not checked for `script`, `runtime`, `remove_index`, `search_pipeline` or `wrapper` keys.

## What is refused whatever the rules say

A refusal below is passed only by a rule that **names every word it tests**: the method, each tested segment written as the request writes it, a body key by `+key:KEY`, a query name by `+query:NAME`. A `regex(...)` rule names the method and the segments it writes out that stand alone, and never a key or a query name. `*`, `...`, a part of a regex that is not written out, and `"allow": "any"` name nothing, so they pass no fixed refusal. A refused request never goes to the reviewer. Segments are compared decoded and in lower case, so `/_b%75lk` is refused as `_bulk` is. Texts: [http](http.md).

| Refused | Words a rule must name |
|---|---|
| a path with a segment `_bulk`, `_delete_by_query`, `_update_by_query`, `_reindex`, `_scripts`, `_snapshot`, `_security`, `_ingest`, `_ilm`, `_slm`, `_license`, `_xpack`, `_data_frame` or `_rank_eval` | that segment |
| for OpenSearch, a path with `_opendistro` or a segment of the plugins listed below | that segment |
| `_nodes` + `shutdown` or `reload_secure_settings`; `_search` + `pipeline`; `_search` or `_msearch` + `template`; `_plugins` + `geospatial`, with any method | both segments |
| `_cluster` + `settings`, `reroute`, `decommission` or `routing`; `_query` + `settings`, with any method but `GET` | the method and both segments |
| `DELETE` on an index (a path of one segment), on `_all`, or on a path with a `_data_stream` segment | the method and the segment |
| `DELETE /`: it has no segment to name | no rule passes it |
| any method but `GET`, `HEAD` or `POST` on a path that ends in `_search`, `_count` or `_msearch` | the method and the last segment |
| any method but `GET` or `HEAD` on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere | the method and that segment |
| a body with, at any depth, a key whose name holds `script` (any letter case), or `runtime_mappings`, `runtime`, `remove_index`, `search_pipeline` or `wrapper` | each key, by its exact name |
| a body nested deeper than 32 levels | no rule passes it |
| the query names `source` and `source_content_type` (any letter case) | the exact query name |

> [!IMPORTANT]
> The refusals of [http](http.md) apply too: the fixed refusals, and everything under "Refused unless a rule names them" (a method outside the six, a body on `GET` or `HEAD`, and the method-override query names).

> [!NOTE]
> The OpenSearch list below covers these plugins, not every API that changes the cluster.

<details>
<summary>Why these, and the OpenSearch plugin segments</summary>

- **`_xpack`** is the 7.x route to security and the license. **`_data_frame`** is the older prefix of `_transform`, which Elasticsearch 7 still answers as `_data_frame/transforms`. **`_rank_eval`** runs search templates held as Mustache text that the scan of the body cannot read.
- **OpenSearch plugin segments,** refused wherever they stand: `_opendistro` (its older prefix, refused whole as `_xpack` is), `_ism` and `_sm` (index state and snapshot management, the twins of `_ilm` and `_slm`), `_ml` (models, connectors to outside services, agents), `_sql`, `_ppl`, `_async_query`, `_datasources` and `_directquery` (the query plugin, which can delete, run Spark jobs, and query and write to outside data sources), `_alerting`, `_notifications`, `_replication`, `_rollup`, `_transform`, `_security_analytics`, `_anomaly_detection`, `_flow_framework`, `_knn` (model training and warm-up), `_reports`, `_performanceanalyzer`, `_ltr`, `_search_relevance`, `_remotestore` (its restore is the twin of a snapshot restore) and `_wlm` (workload management).
- So `/_plugins/_ism/...`, `/_opendistro/_ism/...`, the Elasticsearch paths `/_ml/...`, `/_sql`, `/_rollup/...` and `/_transform/...`, the `_ltr` paths of the learning to rank plugin, and a document whose id is such a word, as in `GET /logs/_doc/_ml`, are alike. A rule that names the segment, such as `GET /logs/_doc/_ml`, passes it, and `GET /logs/_doc/*` does not. An index name cannot start with `_`, so no index is one of them.
- **Templates and pipelines.** A search template holds the search as Mustache text, so a script, a runtime field or a search pipeline in it is not seen by the scan of the body. `_render/template` only renders and passes. The `_search` of a search application runs only the template its owner stored, with the params of the body, which are scanned. A search pipeline can run a script or a model, as an ingest pipeline can. An IP2Geo data source (`_plugins/geospatial`) downloads from an outside address.
- **Keys.** `runtime` fields run a script. `remove_index` is an `_aliases` action that deletes an index. `search_pipeline` is an OpenSearch pipeline written in the search itself, whose processors can call a model. A `wrapper` query holds a whole query as base64 text, a script query too, which the scan cannot read.
- **Mappings.** Any other method on a `_mapping`, `_mappings` or `_settings` path writes the mapping or the settings. Elasticsearch 7 still accepts typed and plural paths such as `/logs/_mapping/_doc` and `/logs/_doc/_mappings`.
- **`source`.** Elasticsearch reads the query name `source` as the request body, which would pass the body checks and a rule without `+body`.
- **The refusal texts** end with `the rule RULE matches this request and does not name it`, RULE the first rule that matched. For a `regex(...)` rule, which may write the word in an alternative that did not match or where it does not stand alone, they end with `the rule RULE matches this request, but not in a way that names it`. With no matching rule, or `"allow": "any"`, they end with `no rule of this target matches this request and names it`.

</details>

## Block rules

`block` refuses a request whatever `allow`, a rule that names a word of a fixed refusal (such as `POST /_bulk +body`), a `+key:` or `+query:` ending, `"allow": "any"` or `review` say, and it never allows anything. It is tried before the fixed refusals of this kind, so `POST /_bulk` under `"allow": "any"` and the block rule `regex(.*)` gets the block text, not `_bulk refused`. The mechanics and the text are in [http](http.md#block-rules).

A complete entry with `block`: [the third example](#examples).

> [!IMPORTANT]
> A narrow `allow`, the fixed refusals and the rights of the credential are the main guard. `block` is a second one. A block rule never sees the query, a body, or another path to the same index (an alias, a pattern, `_all`, a percent code: `DELETE /logs-old` does not see `DELETE /%6Cogs-old`, and `POST /_bulk` does not see `POST /_b%75lk`).

<details>
<summary>What a block rule does not see, and the errors of this kind</summary>

Forms of the [http kind](http.md#what-a-block-rule-does-not-see) apply. Each is pinned by a test in `test/http-block.test.js` as it really decides.

- **The query.** A query `source` carries a whole search body. Under `GET /logs/_search +query:source +query:source_content_type`, neither `regex(.*match_all.*)` nor `POST /logs/_search` sees it.
- **An action inside a body.** Under `POST /_bulk +body`, a `_bulk` body that deletes a document of `logs-old` is not seen by `DELETE /logs-old` or `regex(.*logs-old.*)`. The index of a `_msearch` is in its body: `POST /secret/_search` and `regex(.*secret.*)` do not see `POST /_msearch` with `{"index": "secret"}`. A script in an `_update` body, under a rule that names `+key:script`, is not seen by `regex(.*script.*)`.
- **Another path to the same index.** `POST /logs-old/...` does not see a pattern (`/logs-o*/_search`), `/_all/_search`, `/LOGS-OLD/_search`, `/logs-alias/_search` (an alias), `/logs-old,orders/_search` (a comma list) or `/%6Cogs-old/_search` (a percent code). `POST /secret/_search` does not see `POST /_search`, which searches every index.
- **Decoded words.** The fixed refusals compare a segment decoded and in lower case, a block rule compares it as written. `POST /_bulk` does not see `POST /_b%75lk`, which the fixed refusal still refuses (`_bulk refused`) unless a rule names that segment as written. `DELETE /logs-old` does not see `DELETE /%6Cogs-old`, which is refused as `index delete refused` unless a rule names it.
- **Refused by the reader before any rule:** a slash at the end, `//`, `..` and an encoded `/`.
- **The errors name the kind:** `elasticsearch "NAME": block[N]: a block rule takes no ending: it refuses the request whatever comes with it` and `block[N]: a block rule is a method and a path, for example GET /_cat/indices, with no ending`.

</details>

To refuse a word wherever it stands in the method and the path, write `regex(.*WORD.*)`, for example `regex(.*_security.*)`.

## Examples

**Read-only:** search the log indices.

```json
{
  "name": "es-logs",
  "url": "https://es.example.com:9200",
  "credentials": { "apiKey": { "from": "secret", "key": "ES_LOGS_API_KEY" } },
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
- **Allowed:** `ksproxy check es es-logs GET /_cat/indices`
- **Refused:** `ksproxy check es es-logs DELETE /logs-2026.11`: deleting an index needs a rule that names `DELETE` and the index.
- **Refused:** `ksproxy check es es-logs POST /logs-2026.11/_bulk +body`: no rule names `_bulk`.
- **Safety:** `*` can be `_all`, so give the API key read rights on the log indices only.

**Read and write:** documents of one index may be updated.

```json
{
  "name": "search-rw",
  "url": "https://es.example.com:9200",
  "credentials": { "user": { "from": "secret", "key": "ES_SEARCH_USER" }, "password": { "from": "secret", "key": "ES_SEARCH_PASSWORD" } },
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
- **Refused:** `ksproxy check es search-rw POST /orders/_search +body`: no rule names the index `orders`.
- **Safety:** a rule cannot see what the update body changes. A body key that runs a script is refused unless a rule names it with `+key:`. Give the user write rights on `products` only.

**Another example:** two indices, with a block rule as a second lock.

```json
{
  "name": "es-shop",
  "url": "https://es.example.com:9200",
  "credentials": { "apiKey": { "from": "secret", "key": "ES_SHOP_API_KEY" } },
  "description": "orders and products, read only, no audit index",
  "allow": ["POST /orders/_search +body", "POST /products/_search +body", "POST /*/_search +body", "GET /_cat/indices"],
  "block": ["regex(.*audit.*)"]
}
```

- **Can do:** search `orders`, `products` and any other index, and list the indices.
- **Allowed:** `ksproxy check es es-shop POST /orders/_search +body`
- **Refused:** `ksproxy check es es-shop POST /audit-2026/_search +body`: the block rule `regex(.*audit.*)` refuses it, though `POST /*/_search +body` allows it.
- **Refused:** `ksproxy check es es-shop GET /orders/_search`: no rule allows `GET` there.
- **Safety:** `block` sees words, not an alias or a pattern such as `/_all/_search`. The first lock is the API key: give it no right on the audit index.

**Behind a server:** the read-only target of this kind, for a cluster that only `bastion1` can reach.

```json
{
  "name": "es-via",
  "url": "https://es.internal.example.com:9200",
  "credentials": { "apiKey": { "from": "secret", "key": "ES_LOGS_API_KEY" } },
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

No loopback port is opened. The certificate is still checked against `es.internal.example.com`. See [TUNNELS.md](../TUNNELS.md).
