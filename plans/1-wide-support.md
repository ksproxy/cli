# 1. Wide support: more logins and headers for `http`, `mcp` and `command`

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `wide-support`, from `origin/main`. No code exists yet.

**Goal:** about 55 well-known tools work with the kinds that exist. They miss only three small things: other forms of login and headers in `http`, headers in `mcp`, plain values in `command`. The owner approved these three and wants care with header values and with addresses that hold a credential. So a check for secrets in the wrong place comes first.

**Ask the owner first:** nothing.

**Models:** Sonnet for tasks 1, 2, 4 and 5, whose rules and names are written out here. Opus for task 3 (a secret header must never go to the address of a login) and for the reviews.

**Order:** 1, 2, 3, 4, 5. Tasks 2 and 3 share the table of refused names.

**Since this plan was written:** connection strings (`uriEnv`) have their own checks for secrets; use one way for both where it fits. `plainHttpWarnings` in `src/checks.js` no longer names the host. The table of `ksproxy start` and `ksproxy --interactive` never show a header or an address.

**Not part of it:** `urlEnv`, new kinds (item 6), GraphQL rules, tokens that must be made first.

## Task 1: one check for "this looks like a secret" (`src/checks.js`)

**Base fact for all tasks:** at a call `perform`, `decide` and `hiddenForms` get the record (written to `session.json`), not the checked target (`src/start.js`, `src/tools.js`). The checked target is in `opened.target`; only `hiddenNow(opened)` sees it. So values are read from `opened.target`, and the record holds names only. The kinds on the `http` engine have no `hiddenNow`: they get one, and their `perform` and `doctor` read the address from `opened.target`.

New: `secretLike(name, value)` gives `'name'`, `'value'`, `'maybe'` or `null`.
- **By name,** split at `-`, `_` and capitals, lower case, with and without a plural `s`: authorization, bearer, token, secret, password, passwd, pass, pwd, passphrase, passcode, pat, cred, credential, jwt, assertion, cookie, sig, signature, dsn, apikey, accesskey, secretkey; `key` or `code` only after api, app, application, access, secret, private, auth, signing, encryption, master, license; `connection string`; `webhook` with `url`.
- **Never by name** when the last part is type, name, user, email, mode, affinity, version, id, url, host, region or file.
- **By value:** `Bearer `, `Basic ` or `Token ` and one word of 12 characters or more; a start with `eyJ`, `ghp_`, `github_pat_`, `glpat-`, `glsa_`, `hvs.`, `npm_`, `xox`, `AKIA`, `-----BEGIN`, or `sk-` and 20 characters or more; an address with a user part or a query name of the list above.
- **Maybe:** 20 characters or more, letters and digits mixed, no space, `/`, `:` or `.`, and no UUID.

Test rows, at least these. Pass without a word: `Notion-Version`, `X-Scope-OrgID`, `X-Gitlab-Mcp-Server-Read-Only`, `AWS_REGION`, `X-Auth-Type`, `AUTH_TYPE`, `X-Auth-Email`, `X-Auth-User`, `Idempotency-Key`, `X-Session-Affinity`, `AWS_ROLE_SESSION_NAME`, `TF_VAR_KEY_NAME`, `X-Monkey`, `X-Locale: sk-SK`, `X-Plan: Basic tier`, `VAULT_ADDR`, `DOCKER_HOST`, an ARN, a UUID, `X-Tenant-Id`, `NATS_URL`. Found: `SSH_PASSPHRASE`, `BORG_PASSPHRASE`, `Cf-Access-Jwt-Assertion`, `JWT`, `PASSCODE`, `OPENAI_API_KEYS`, `DB_PASSWORDS`, `X-ApiKeys`, `X-Access-Code`, `AZURE_STORAGE_CONNECTION_STRING`, values with each start above. `X-Atlassian-Token: no-check` and `X-CSRF-Token: Fetch` give a warning and are allowed.

| Field | `value`, or `name` with 12 characters or more | `name` with a short value, or `maybe` |
| --- | --- | --- |
| new: plain `headers`, plain `env` of `command` | refused: `headers["X-Api-Key"]: looks like a secret; put it in a variable and name it in "secretHeaders"` (for `env`: name it with `fromEnv`) | a warning |
| existing: rules, `description`, words of a command, plain `env` of `mcp` | a warning | nothing |
| existing: addresses (`baseUrl`, `url`), piece by piece: each part of the path, each value of the query | a warning | a warning |

Rules, descriptions and words are cut at spaces, `/`, `=`, `(`, `)` and quotes, and each piece is checked, so that `GET /hooks/ghp_...` and `--url=https://TOKEN@host` are found. **Every text names the field (and the number of the rule), never the value, and no host.**

What must hold when this task is done:
1. A part of the path of an address (`baseUrl` of `http`, `elasticsearch` and `rabbitmq`, `url` of `mcp`) that looks like a secret gets a warning, and that piece is `[hidden]` in the log, in `session.json` and in answers.
2. Of the `url` of an `mcp` target, the log and `session.json` hold origin and path only. The query is sent from memory, and its values (8 characters or more) are hidden in answers.
3. A rule or a `description` that holds a secret gets a warning, since the agent reads both.
4. `command` hides the same forms of a secret as a local `mcp` server (inside JSON, without its line end).
5. `https://TOKEN@host` and `?api_key=` in the words of an `mcp` command and in `args` of `command` get a warning.
6. A plain `env` value of an `mcp` server is checked too, with a warning.
7. `headerName`: the group "another method, path or host" of the table in task 2 is refused with a text that says why; the other names of that table get a warning. This is the only entry that loads in 0.17.0 and no longer loads; the change log says so.
8. Hidden too, from 8 characters on: the token alone when the variable holds `Token abc`, the decoded `id:key` of an Elasticsearch key, a secret in percent encoding (capital and small letters) and in form encoding.

## Task 2: `http`

```json
{ "name": "opsgenie", "baseUrl": "https://api.opsgenie.com",
  "auth": { "scheme": "GenieKey", "tokenEnv": "OPSGENIE_KEY" }, "allow": ["GET /v2/alerts"] }
{ "name": "datadog", "baseUrl": "https://api.datadoghq.com",
  "secretHeaders": { "DD-API-KEY": "DD_API_KEY", "DD-APPLICATION-KEY": "DD_APP_KEY" },
  "headers": { "X-Scope-OrgID": "team1" }, "allow": ["GET /api/v1/monitor"] }
```

- `auth.scheme` with `auth.tokenEnv`: letters and `-`, at most 32, then, when the service wants it, one space and `name=` (`Token token=`). No digits. `""` sends the key alone. `Bearer` and `Basic` are refused with the field to use.
- `secretHeaders`: header to variable, 1 to 8, also beside `auth`. Each value printable ASCII.
- `headers`: header to plain text, 1 to 16, each 1 to 256 printable ASCII, no space at its ends. `Accept` is allowed here and takes the place of ksproxy's own.
- `Authorization` goes only through `auth`. One name in two places, in any letter case, is refused (`fetch` would join the two values).
- A variable that already starts with the scheme and a space skips the target: `OPSGENIE_KEY already starts with "GenieKey"; the variable holds the key alone`.
- Hidden: each secret as it is, trimmed, inside JSON, percent-encoded, and the whole text of its header; base64 only for basic login, as today. Plain values are not hidden (`true` or `team1` would black out half an answer).
- The log file and `session.json` hold the names of the headers only.
- undici's own error repeats a bad header value: check at the load and never print that error.

**Names refused** in `secretHeaders` and `headers`, here and in task 3:

| Group | Names |
| --- | --- |
| the connection | host, connection, keep-alive, te, trailer, transfer-encoding, upgrade, expect, content-length, proxy-* |
| the body and the answer | accept (but see above), accept-encoding, content-type, content-encoding, range |
| logins | authorization, cookie, cookie2, set-cookie |
| another method, path or host than the rule allowed | x-http-method-override, x-http-method, x-method-override, x-original-method, x-original-url, x-original-uri, x-rewrite-url, x-http-host-override, x-original-host, x-host |
| who asks | origin, referer, forwarded, via, x-real-ip, x-forwarded-*, sec-* |
| `mcp` only | mcp-*, last-event-id |

## Task 3: `mcp`, a remote server

`headers` and `secretHeaders` as in task 2, only together with `url`.
- They go **only to the address of the server itself,** also with the first request that looks for its login. Never to the addresses of a login (metadata, issuer, token, registration, revocation) or the browser.
- ksproxy's own headers win. A read-only header such as `X-Gitlab-Mcp-Server-Read-Only: true` is a help, not the lock: the lock is the `allow` list, and the documents say so.
- `secretHeaders` goes with login `none`, `token`, `basic` and `oauth`. With `secretHeaders` a `401` or `403` at the open counts as refused, also with login `none`, where `refusalOf` does not refuse by itself.
- For `oauth` the list of hidden values begins with these headers, so that no line in the terminal shows them.

## Task 4: `command`, plain values

```json
"env": { "AWS_ACCESS_KEY_ID": { "fromEnv": "AWS_RO_ID" }, "AWS_REGION": "eu-west-1" }
```

- A text of at most 4,096 bytes without control characters, kept apart from the secrets (`plainEnv`): in today's list a text means the name of a variable. Read from `opened.target`; names only in `session.json` and in the log; not hidden.
- Names follow the pattern of `mcp` (`VARIABLE`), so that `TF_VAR_region` works. The refused names are compared in capitals, so `https_proxy` counts as `HTTPS_PROXY`.
- **Refused names,** since they make a program run other code, another file or another program: as today `LC_* SSH_* NODE_* NPM_* XDG_* KSPROXY_* LD_* DYLD_*` and the names of `SESSION_ENV` (`KUBECONFIG` among them); BASH_ENV, ENV, SHELLOPTS, BASHOPTS, BASH_FUNC_*, PS4, IFS, CDPATH, ZDOTDIR; PYTHON*, PERL5LIB, PERL5OPT, PERLLIB, RUBYLIB, RUBYOPT, GEM_*, BUNDLE_*, JAVA_TOOL_OPTIONS, _JAVA_OPTIONS, JDK_JAVA_OPTIONS, JAVA_HOME, MAVEN_OPTS, CLASSPATH, PHPRC, PHP_INI_SCAN_DIR, LUA_*, DOTNET_STARTUP_HOOKS; GCONV_PATH, GLIBC_TUNABLES, OPENSSL_CONF, OPENSSL_MODULES, OPENSSL_ENGINES, ODBCSYSINI; EDITOR, VISUAL, PAGER, BROWSER, LESSOPEN, LESSCLOSE, *_EDITOR, *_PAGER, *_ASKPASS, GIT_*, KUBECTL_EXTERNAL_DIFF, HELM_PLUGINS, CLOUDSDK_PYTHON, TF_CLI_ARGS*, PSQLRC; *_CONFIG_FILE, *_CREDENTIALS_FILE, DOCKER_CONFIG. Think of others of the same class and list those you added.
- An **empty** text is allowed for `PAGER` and `*_PAGER` (`AWS_PAGER=""` is the common way to switch it off).
- **A warning only:** *_PROXY, *_ENDPOINT*, *_HOST, SSL_CERT_FILE, SSL_CERT_DIR, *_CA_BUNDLE, and names that turn the check of a certificate off. An existing `fromEnv` entry with a refused name: a warning, it still loads.

## Task 5: documents (Sonnet)

- `docs/WORKS-WITH.md`, new: a table of tools and databases, one line each: the kind to use, and whether it was tried on a real server or is known from the maker's page only. Tried on real servers with 0.15.0: PostgreSQL 17, CockroachDB, TimescaleDB, Citus, ParadeDB, pgvector, YugabyteDB, Pgpool-II; MySQL 8.4, MariaDB 11.4, Percona 8.0; Valkey, KeyDB; MongoDB 7 and Percona for MongoDB; OpenSearch 2.19; Kafka 4.1, Redpanda; over `http` Prometheus, Loki, CouchDB, etcd, NATS monitoring, InfluxDB 2, Meilisearch, Qdrant, Consul, Neo4j (one rule covers reads and writes there: use a login that may only read), ClickHouse (with `GET` rules only, not over its MySQL port). Known limits: Redis Cluster needs one target for each node; PgBouncer in statement mode never works; Materialize and RisingWave do not work.
- `docs/EXAMPLES.md`: about twelve entries (Opsgenie, Datadog, PagerDuty, Okta, Notion, Loki with a tenant, GitLab, Grafana, `aws`, and through `mcp` Neo4j, Snowflake, ClickHouse). Look each header and path up on the maker's page; an entry that you cannot confirm is left out and named in your last message. Leave out commands that print secrets of others: `docker inspect`, `helm get values`, `terraform state pull`, `aws secretsmanager`, `gcloud auth print-access-token`.
- The pages of the three kinds, `docs/SECRETS.md`, `docs/SERVICES.md`, `SECURITY.md`, `README.md` where a field list stands.

## Tests first, besides the rows above

- One marker value for each secret, in every source, goes through `start`, a call, an error, a refused call, `doctor`, `check`, `secrets`, `reconnect` and `list_targets`. It stands in none of: the terminal, the log, `session.json`, `AGENT.md`, the answer, an error, a request to another address, an address that the browser opens.
- The server sends the secret back as it is, trimmed, in JSON, percent-encoded in both letter cases, as form text, and cut in two over two pieces of an answer.
- Every refused name in three letter cases; two names that differ only in case; a value with a line end, a `NUL`, `é`, 257 characters; a scheme with a digit; a variable that already holds the scheme.
- A redirect to another host: no header of ours is sent there. A login of an `mcp` server on another host: neither `headers` nor `secretHeaders` is sent there.
- Every entry in the tests and documents of today loads as before, but for number 7 of task 1.

## Done when

- The suite passes as a normal user with 100% coverage, but for the tests that fail on `origin/main` in the container too.
- `scripts/e2e.sh` passes once on the final commit, with one `http` target that uses `auth.scheme`, `secretHeaders` and `headers`, one remote `mcp` target with `secretHeaders`, and the leak check for each value.
- One Opus review of the whole branch, also as a server that sends secrets back and as an agent that looks for them, leaves no Critical or Important finding open.
- `README.md`, the site and `CHANGELOG.md` name the new fields.
