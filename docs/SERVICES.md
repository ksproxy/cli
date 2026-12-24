# Service targets: databases, queues and HTTP APIs

What the thirteen kinds that talk to a service share. Each has its own page with its fields and examples:

| Kind | Page | Flag of `ksproxy check` |
|---|---|---|
| HTTP API | [http](kinds/http.md) | `http` |
| A program (`gh`, `terraform`) | [command](kinds/command.md) | `command` |
| Elasticsearch | [elasticsearch](kinds/elasticsearch.md) | `es` |
| RabbitMQ | [rabbitmq](kinds/rabbitmq.md) | `mq` |
| Redis | [redis](kinds/redis.md) | `redis` |
| PostgreSQL | [postgres](kinds/postgres.md) | `pg` |
| MySQL and MariaDB | [mysql](kinds/mysql.md) | `mysql` |
| Oracle | [oracle](kinds/oracle.md) | `oracle` |
| SQLite | [sqlite](kinds/sqlite.md) | `sqlite` |
| MongoDB | [mongodb](kinds/mongodb.md) | `mongo` |
| Kafka | [kafka](kinds/kafka.md) | `kafka` |
| Cassandra and ScyllaDB | [cassandra](kinds/cassandra.md) | `cassandra` |
| SQL Server and Azure SQL | [mssql](kinds/mssql.md) | `mssql` |

The README has the short version.

**Contents**

- [What every service kind has in common](#what-every-service-kind-has-in-common)
- [What these kinds do not protect against](#what-these-kinds-do-not-protect-against)

## What every service kind has in common

A service target lets the agent send one request, one query or one command to a service that needs a password or a token.

- **The agent never holds the credential.** The `credentials` of a target say where each value comes from ([SECRETS.md](SECRETS.md)). `ksproxy start` reads it once, keeps it in its own memory, removes the variables that hold credentials from the environment of everything else it runs, and uses it to carry out the call.
- **Two kinds differ.** `sqlite` has no credential: it reads a database file. `kafka` keeps its credentials in a client configuration file (`credentials.clientConfig`), which the Kafka client reads on every call. With `"from": "file"`, the client reads your file. ksproxy reads it only to hide the password values in it. From another source, see [Files as secrets](SECRETS.md#files-as-secrets).
- **`ksproxy mcp` only forwards.** The program on the agent's side checks the shape of the call and forwards it to `ksproxy start` over a private socket. The exact steps: "Brokered kinds" in [KINDS.md](KINDS.md).

**Every call is default-deny.** A call runs only when all of these hold:

1. The kind's strict reader accepts the call. It refuses what it cannot judge.
2. No rule of the target's `block` list matches the words of the call. A blocked call is refused whatever `allow` and the reviewer say ([Block rules](RULES.md#block-rules)).
3. No refusal of the kind that holds whatever the rules say applies: a few on each kind, and the fields of the target, such as `readOnly` or `writes`, which still decide what they cover. The page of each kind lists them.
4. One rule of the target's `allow` list matches the words of the call and names every thing in it that the kind keeps closed ([What a rule opens](RULES.md#what-a-rule-opens)). Or the model reviewer approves a call in which nothing is closed. That needs `review` on the target, and only some calls may be reviewed. A reviewer never opens a closed thing.

Then the call runs, with the limits below, and one entry is written to the audit log.

> [!IMPORTANT]
> Give each target an account that can do only what you accept. Rules match words; the rights of the account are the real boundary. [What these kinds do not protect against](#what-these-kinds-do-not-protect-against)

### Set it up

1. Remember the secret, hidden ([the other sources](SECRETS.md#the-four-sources)): `ksproxy secrets set SHOP_DB_PASSWORD`
2. Add the target under its kind in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "postgres": [
         {
           "name": "shop-db",
           "host": "db1.example.com",
           "database": "shop",
           "credentials": { "user": "app", "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } },
           "maxOutputKiB": 1024,
           "allow": ["select ..."],
           "block": ["regex(.*pg_sleep.*)"]
         }
       ]
     }
   }
   ```

3. Try a call. Nothing is opened, and the first word is the flag of the kind:

   ```
   $ ksproxy check pg shop-db select 1
   ALLOWED by rule: select ...
   $ ksproxy check pg shop-db drop table orders
   DENIED: "drop" can change data or the schema, and this target is read-only
   ```

4. For `http`, `elasticsearch` and `rabbitmq` the call is `METHOD PATH [+body]`, and the query cannot be tried:

   ```
   $ ksproxy check es es-logs GET /_cat/indices
   ALLOWED by rule: GET /_cat/indices
   ```

5. Open it: `ksproxy start --pg shop-db`. The usage line of `ksproxy check` in `--help` lists the flag of every kind.

### The fields every kind takes

- **`name`, `description`, `allow`, `block`, `review`** work as for the other kinds. Each kind is an array in `targets`, named after the kind: `"postgres": [ ... ]`. Unknown keys are errors.
- **`maxOutputKiB`** and **`fileRoots`** are keys of every kind. A service kind accepts and checks `fileRoots`, and nothing reads from it yet ([RULES.md](RULES.md#the-fields)).
- **A secret's name** (`key` of a `secret` or `env` source, and the value of an old field) is capital letters, digits and `_`, not starting with `KSPROXY_` and not a variable the session needs (`PATH`, `HOME`, `SSH_*` and similar).
- **A missing secret.** The target is `SKIPPED` with the reason, such as `credentials.password: env SHOP_DB_PASSWORD is not set`, and the other targets still open. For an old field the reason is `<VAR> is not set`.
- **A connection string or a user name from a source.** `postgres`, `mysql` and `redis` take a connection string (`credentials.uri`), as `mongodb` does, and `postgres`, `mysql`, `oracle`, `cassandra` and `mssql` a user name (`credentials.user`). A string that cannot be read, or that asks for more TLS than the target gives, skips the target with a text that names the source and never a part of the string. See [SECRETS.md](SECRETS.md#the-keys-of-each-kind).
- **Headers and plain values.** A secret value is hidden like any credential. `credentials.headers` maps header names to sources (1 to 8), `headers` to plain text (1 to 16). A plain value is not hidden, and one that looks like a secret is refused. Names that make a server or a program do something else than the rule allowed are refused. See the page of each kind.

<details>
<summary>Connection strings and headers: the forms and the checks</summary>

- **A connection string or a user name from a source.** `postgres`, `mysql` and `redis` take the whole connection string from one (`credentials.uri`, as `mongodb` does). `postgres`, `mysql`, `oracle`, `cassandra` and `mssql` take the user name from one too (`credentials.user`, as `redis` does), so that the inventory holds no login. The pages of [postgres](kinds/postgres.md#a-connection-string-and-a-user-name-from-variables), [mysql](kinds/mysql.md#a-connection-string-and-a-user-name-from-variables) and [redis](kinds/redis.md#a-connection-string-from-a-variable).
- **Headers and plain values.** `http` takes `credentials.headers` (1 to 8), `headers` (1 to 16) and `credentials.scheme` with `credentials.token`. A remote `mcp` target takes `headers` and `credentials.headers`, and a `command` target takes plain texts in `env`. A secret value is hidden like any credential. A plain value is not hidden, and one that looks like a secret is refused: name it in `credentials.headers`, or with a source in `env`. `session.json` and the log hold the names only.

- **A connection string** is read by ksproxy itself, and each part is checked as the written field is checked. A string that cannot be read, or that asks for more TLS than the target gives, skips the target with a text that names the source and never a part of the string. The whole string counts as one secret: when it has more than 128 characters, the end of a call that did not end on its own is cut longer (see [A call that did not end on its own](#the-reply)).
- **Header names** that make a server or a program do something else than the rule allowed are refused. The page of each kind lists them.

</details>

### Allow rules

- **Tokens.** `*` is one word (for `postgres`, `mysql`, `oracle`, `cassandra`, `sqlite` and `mssql`, one value), `...` the rest and only last, `regex(...)` a pattern on the words joined by single spaces. A rule is words or one `regex(...)`, never both. A `*` never matches a word that starts with `-`. A regex rule is not tried on a command longer than 1000 characters. `\*` is a literal star, written `\\*` in the inventory file. The full table: [RULES.md](RULES.md#rule-tokens).
- **`"allow": "any"`** is an error for `command`, `postgres`, `mysql`, `oracle`, `cassandra`, `sqlite`, `mongodb`, `kafka`, `mcp` and `mssql` targets (and ssh targets with `jumps` or `init`). It is accepted for `http`, `elasticsearch`, `rabbitmq` and `redis`: every call that passes the strict reader and the fixed refusals is then allowed. Use a list.

### Limits

- **Time.** `timeout_seconds` is an integer from 1 to 600, default 60. The call ends at that limit.
- **Output.** Standard output and standard error are each cut at 262144 bytes (256 KiB), and the reply says so. `maxOutputKiB` of a target, an integer from 256 to 4096, raises it for that target, up to 4 MiB per stream. `ksproxy start` takes the limit from its own inventory, so a session file edited by hand cannot raise it. The limits of a kind on the size of a result (100 documents for MongoDB, 1,000 rows for MySQL) do not change.

<details>
<summary>What the reviewer never gets</summary>

A call that no rule matches can go to the model reviewer when the target has `review`. The page of each kind says which calls are never sent to it. For every kind, a call is also never sent when it has more than 64 words, a word longer than 200 characters, or a word with a space, a control character or a double quote. In SQL a comma, a bracket and a dot are words of their own, and a quoted string or name is one word, so a statement with a quoted text that holds a space is refused instead of reviewed.

</details>

> [!NOTE]
> A call is never sent to the reviewer when it has more than 64 words, a word longer than 200 characters, or a word with a space, a control character or a double quote. A statement with a quoted text that holds a space is refused instead of reviewed.

### The reply

The reply starts with `exit code: N` (or a note that the call timed out), then the standard output and the standard error. Every secret value of the target is replaced by `[hidden]`. The Kafka client configuration file is not a secret value that ksproxy holds, so nothing of it is hidden.

- **No size tells a secret's length,** except how much of the end of a call that did not end on its own is left out.
- **A short secret.** A secret shorter than 8 characters is hidden like any other. Hiding so short a value also hides ordinary text that matches it, which can give it away.
- **A cut output.** A line right after the first one says so, before the output: `[stdout cut at 256 KiB: the rest was left out]`. The reply shows the first 256 KiB once secrets are hidden, and nothing of its end.
- **A call that did not end on its own** loses the end of each stream, so a short output of a call that timed out is not shown at all. Make such a call end on its own, with a limit on what it reads or a shorter wait of its own.
- **A hint of the kind** follows, such as `narrow it: fewer columns, a WHERE and a LIMIT, or count(*) first` for the SQL kinds. It only suggests: the rules still decide.

<details>
<summary>The cuts, word for word</summary>

- **What did not end on its own:** the time limit, a body that broke off, a program stopped at the limit, a reply that was not read further.
- **Cut at the limit:** `[stdout cut at 256 KiB: the rest was left out]` (the output limit of the target). This is what a large result gives, whether the client program was stopped at the limit or the output was only a little longer than it.
- **A call that did not end on its own** loses its last 1 KiB, or 8 KiB for each 1024 characters of the longest secret when that secret has more than 128 characters, back to the end of a line. When what is left is shorter than the limit and 4 KiB, the line is `[stdout cut: the stream did not end on its own, so its end was left out]`.
- **No end part and no "showing X of Y"** for these kinds, except `[stdout cut: showing 128 KiB of 200 KiB]` when a reply that escapes into many bytes must be made smaller. No line and no size tells the length of a secret, except how much of the end is left out: that tells only whether the longest secret of the target has more than 128 characters, and then its length in steps of 1024 characters. A start of a secret at the end of an output that ended on its own is shown as it is.
- **Paths.** The 256 KiB are counted before ksproxy removes its own paths from the output, so a reply with removed paths in it can show a little less than 256 KiB. A path that crosses the limit is left out whole. Nothing is dropped from the end of an output because of what it holds.

</details>

### The log, health and tools

- **The log.** The `kind` column of the log and of `ksproxy status` shows the label of the kind. The audit entry keeps the call as text. For `http`, `elasticsearch`, `rabbitmq` and `mongodb` it keeps the method, the path and the query (encoded, at most 1024 characters), or the command name and the collection.
- **Health.** `ksproxy start` asks each target's call service every 30 seconds and logs `DOWN` and `UP`. A target that is `down` for `ksproxy mcp` means that the session did not answer. This does not test the service itself: a database, queue or API that cannot be reached is found only when a call fails. The kinds below ask more.
- **Which tools the agent sees.** `tools/list` shows the tool of a service kind only when the inventory holds a target of that kind. A tool that is not listed still answers when called.

<details>
<summary>Health: the kinds that ask more</summary>

- **`sqlite`:** its health check runs `select 1` with `sqlite3` every 30 seconds, on this machine, or with a `tunnel` on the last server, which is one ssh run every 30 seconds over the shared connection (with jumps, a login on every hop after the first server).
- **`command` with a `ping`:** `start` runs your ping when the target opens and then every `pingEvery` seconds (default 30), and logs `DOWN` with the first line the program printed ([Ping](kinds/command.md#ping)).
- **`postgres`, `mysql`, `oracle`, `cassandra` and `mssql`:** the target connects once when it opens, to ask the server its version, which is the TLS check of `verify` and `require` too (see "The question when the target opens" under [postgres](kinds/postgres.md)).
- **A target with a `tunnel`** also connects once when it opens, to try its route, and its health check asks its shared connection too ([TUNNELS.md](TUNNELS.md)).

</details>

### Behind a server

A `postgres`, `mysql`, `oracle`, `cassandra`, `mssql`, `redis`, `mongodb`, `http`, `elasticsearch` or `rabbitmq` target may have a `tunnel`. `ksproxy start` then reaches the service through that server, and through the `jumps` after it. Write the target as if this machine could reach the service.

```json
{
  "name": "shop-db",
  "host": "db1.internal.example.com",
  "database": "shop",
  "credentials": { "user": "app", "password": { "from": "secret", "key": "SHOP_DB_PASSWORD" } },
  "tunnel": { "host": "bastion1" },
  "allow": ["select ..."]
}
```

- **A drop.** While the check of its shared connection fails, such a target is `DOWN` and its calls are refused. It comes back when a later check passes.
- **ksproxy never opens that connection again by itself.** After a real drop run [`ksproxy reconnect`](RECONNECT.md) for one target behind that server, or run `ksproxy start` again.
- **Kinds that cannot.** `command`, `kafka` and `mcp`: `this kind cannot use a tunnel`. A `sqlite` target may have a tunnel, but it is then read-only only. Details, limits and the exact commands: [TUNNELS.md](TUNNELS.md).

**A portforward** is a named entry in the top-level section `portforwards`. `postgres`, `mysql`, `oracle`, `cassandra`, `mssql` and `redis` write `"portforward": "NAME"` in place of `host`, `port` and `tunnel`; `http`, `elasticsearch`, `rabbitmq` and `mongodb` write it beside their own address, which must be the `to` of the entry. Kinds that cannot use one: `this kind cannot use a portforward`. [TUNNELS.md](PORTFORWARDS.md#in-short)

<details>
<summary>The tunnel limit, `sqlite` and the portforward in full</summary>

- **Limit.** One target may hold at most 6 of the 8 connections with jumps over one shared connection.
- **`sqlite`.** A `sqlite` target may have a `tunnel` too, but `sqlite3` then runs on the last server, and the target is read-only only ([sqlite](kinds/sqlite.md)).
A `postgres`, `mysql`, `oracle`, `cassandra`, `mssql` or `redis` target may write `"portforward": "NAME"` in place of `host`, `port` and `tunnel`. An `http`, `elasticsearch`, `rabbitmq` or `mongodb` target may write it beside its own address, which must be the `to` of the entry. So must the server of a connection string (`credentials.uri`).

- **The entry** is in the top-level section `portforwards`. It reaches the service through ssh, as a `tunnel` does, or through a Kubernetes cluster: through a target of the file, or through a new server or cluster. Several targets may use one entry.
- **Kinds that cannot.** `ssh`, `kubernetes`, `local`, `command`, `sqlite`, `kafka` and `mcp`: `this kind cannot use a portforward`. See [The portforwards section](PORTFORWARDS.md#in-short).

</details>

### Trusting a proxy's CA

Some networks have a proxy that replaces the TLS certificate of every server with one signed by its own root CA. Name that CA once, and the TLS connections that ksproxy makes check it as well, with no `caFile` on each target and no `NODE_EXTRA_CA_CERTS`.

1. Get the CA as a PEM file of the proxy's root certificate. On macOS, export it from the System keychain: `security find-certificate -a -c "Proxy Root CA" -p /Library/Keychains/System.keychain > ~/certs/proxy-root.pem`. On Linux it is often already a file under `/usr/local/share/ca-certificates/`.
2. Name it in `inventory.json`:

   ```json
   {
     "extraCaFiles": ["~/certs/proxy-root.pem"],
     "targets": {
       "http": [
         { "name": "grafana", "baseUrl": "https://grafana.example.com", "credentials": { "token": { "from": "secret", "key": "GRAFANA_TOKEN" } }, "allow": ["GET /api/search"] }
       ]
     }
   }
   ```

3. Or name it for one run: `ksproxy start --extra-ca-file ~/certs/proxy-root.pem`. `ksproxy doctor` takes the flag too.
4. Read the line `start` prints before the targets open: `[trust] extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)`.

- **Kinds that trust it with no other change:** `http`, `elasticsearch`, `rabbitmq`, `redis` and remote `mcp` servers (`http`, `elasticsearch`, `rabbitmq` and `redis` also through a `tunnel`), and the model reviewers. `cassandra` and `oracle` with `verify` and no `caFile` trust them too, as ksproxy makes their TLS connection itself. `postgres`, `mysql` and, on Linux, `mssql` get a CA file (the last fold of this section).
- **Six public CAs** are not held by ksproxy: Buypass Class 2 Root CA, Buypass Class 3 Root CA, QuoVadis Root CA 1 G3, QuoVadis Root CA 3 G3, DigiCert Trusted Root G4 and Certigna Root CA. For a server under one of them, add the CA with `extraCaFiles`.
- **Kinds that do not:** `mongodb`, `kafka`, `kubernetes`, `command` and local `mcp` servers. The first fold below says what to do instead.

- **Own `caFile`, `require`, `prefer`.** A target with its own `caFile` still trusts only that CA. `require` and `prefer` still check no certificate.

> [!IMPORTANT]
> **Only you can replace the file.** The extra CA files are kept from local targets, as a `caFile` is, so an agent cannot replace the proxy's CA with one of its own and read the traffic of every target. A file named with `--extra-ca-file` is kept only during the run that names it: another project's session, or a later run without the flag, does not keep it. For a setup that lasts, name the file in `extraCaFiles`: every session reads the inventory files of this machine and keeps those files too. The agent never sees the paths or the certificates. See [SECURITY.md](../SECURITY.md#what-the-broker-changes).

> [!IMPORTANT]
> **Some servers are refused whatever CA you name,** and no setting turns the check off (`NODE_TLS_REJECT_UNAUTHORIZED=0` changes nothing, nor do `--tls-min-v1.0` or `--tls-cipher-list` in `NODE_OPTIONS`). Fix the certificate or the server. The list is in the fold below.

> [!WARNING]
> `start` prints `, expired` after a certificate that has expired, and `, expires within 30 days` after one that ends soon. These lines do not stop `start`, but a server under an expired root is refused, so every target that checks its certificate through the proxy fails until you replace the file. `doctor` prints the same text on one line named `extra CAs`, which is `FAIL` when a certificate has expired ([DOCTOR.md](DOCTOR.md#output)).

<details>
<summary>Certificates and servers that are refused</summary>

- **The name only in the common name (CN),** or a certificate of version 1.
- **A part of a label as wildcard,** such as `w*.example.com` for `web1.example.com`.
- **Unusual keys and signatures:** an RSA key under 2048 bits, RSA-PSS with a salt longer than the hash, a CA with a secp256k1 key.
- **A CA certificate shown as the server's own,** under another CA.
- **Only old ciphers or key exchanges:** TLS 1.2 with CBC ciphers only, RSA key exchange or DHE; only P-521, X448 or ffdhe; an RSA-PSS or Ed448 key; SHA-224. The handshake fails, with no code.
- **Rare:** a critical `policyConstraints`, `inhibitAnyPolicy` or `nsCertType`; a middle certificate with a serial number over 20 bytes; a certificate that is no strict DER.
- **`cassandra` and `oracle` with `tls`** follow the same list, as ksproxy makes their TLS connection. A `caFile` with `BEGIN TRUSTED CERTIFICATE` is refused too.
- **`require` of those two** checks no certificate, but the handshake still fails for some keys: RSA under 2048 bits that signs with RSA-PSS (every TLS 1.3 server), RSA under 1024 or over 8192 bits, RSA-PSS, Ed448, secp256k1.

</details>

<details>
<summary>The key, the flag and what it does</summary>

- **The key.** `extraCaFiles` is a top-level key of `inventory.json`, beside `targets` and not in it. It is a list of at least one path, each absolute or starting with `~/`, and no file may be named twice.
- **The flag.** `--extra-ca-file PATH` (or `--extra-ca-file=PATH`), once for each file. Its files are added to those of the inventory for that run, and a file named in both is used once. A flag without a value is a usage error, and so is a relative path: `--extra-ca-file: must be an absolute path or start with "~/"`. `log` and `check` refuse it, as they refuse any flag they do not know. `init`, `status` and `mcp` ignore it.
- **What it does.** The CAs are added to the usual CAs, so nothing that was trusted before stops being trusted: the public CAs that ksproxy holds, those of `NODE_EXTRA_CA_CERTS`, and the system's CAs when `NODE_USE_SYSTEM_CA=1` or `NODE_OPTIONS=--use-system-ca` is set. They are added once for the whole process. When one `start` runs several projects (`--project shop,ops`), the files of every project's inventory and of the flag are trusted by all the projects of that run. Without any file, nothing changes.
- **Not these.** `mongodb`, `kafka` and `kubernetes` do not use the extra CAs: they keep taking a CA through the connection string (`tlsCAFile`), the `clientConfig` file and the kubeconfig. `command` targets and local `mcp` servers are programs of their own: give such a program the CA through its own setting, for example a variable in the `env` of a local `mcp` server.

- **Checked first.** Each file must be a regular file of at most 4 MiB, readable, and hold at least one PEM certificate, and every certificate in it is trusted. A file that is not a regular file (a folder, a named pipe or a device such as `/dev/zero`), is larger (at most 4 MiB and one byte of it is read, whatever size it says it has), cannot be read, holds no certificate or holds one that cannot be read stops `start` and `doctor` before any target opens, with `extra CA file <path as written>: is not a regular file`, `: is larger than 4 MiB`, `: cannot be read`, `: holds no certificate` or `: holds a certificate that cannot be read`. A named pipe is refused at once, so `start` never waits for a program to write it.
- **Through a proxy of the environment.** For targets without a `tunnel`, when `NODE_USE_ENV_PROXY=1` and `HTTPS_PROXY` are set, ksproxy connects through that proxy, and the certificate of the target is still checked against the CAs above. These kinds trust the system's CAs only with `NODE_USE_SYSTEM_CA=1` or `NODE_OPTIONS=--use-system-ca`.

</details>

<details>
<summary>`postgres`, `mysql` and `mssql` with the extra CAs, and what the bundle holds</summary>

**`postgres`, `mysql` and, on Linux, `mssql`.** The clients are separate programs, so they get a CA file. Only a target with `"tls": "verify"` and no `caFile` changes, and only when at least one extra CA file is set.

- **`mssql`** on Linux gets the bundle as `SSL_CERT_FILE` for `verify` without `caFile`. On macOS `sqlcmd` trusts the CAs of the keychain only, so the extra CAs do not reach it ([mssql](kinds/mssql.md)).
- **The bundle.** `start` writes it into its private session folder, mode 0600, and removes it when it stops. `doctor` writes it into its temporary folder and removes it at the end.
- **psql** then gets `PGSSLROOTCERT` set to the bundle in place of `system`, so psql 16 is not needed for such a target. The MySQL and MariaDB clients get `--ssl-ca` set to the bundle. The opening line of such a target says `TLS verify with the extra CAs`.
- **A target with its own `caFile`** still trusts only that CA. `require` and `prefer` still check no certificate. Every target gets exactly what it got before when no extra CA file is set.

**What the bundle holds.** Each certificate once, in this order: those of `NODE_EXTRA_CA_CERTS`, the system's under `NODE_USE_SYSTEM_CA=1` or `NODE_OPTIONS=--use-system-ca`, then the CAs that ksproxy reads from the operating system's store (on macOS the keychain), then the extra CAs. The public CAs that ksproxy holds are not in it: a client needs them in the system's store. So a database whose CA is in the operating system's store keeps working. psql's own `system` setting and the defaults of the MySQL clients read the CA file of their TLS library instead, so a CA that is only in that file, for example the CA file of a Homebrew OpenSSL on macOS, is not in the bundle. If the system's CAs cannot be read, `start` and `doctor` stop with an error before any target opens.

</details>

## What these kinds do not protect against

> [!WARNING]
> **The rights of the account the target uses are the real boundary.** Give each target a database user, an API token or a broker user that can do only what you accept. Read-only sessions and the fixed refusals are a second lock, not the first. Try each target once by hand, starting with an account that can only read, and check the log and the reply before you give the account more rights.

- **The rules do not understand what a request does.** They match words: a method and a path, a Redis command, a SQL statement, a MongoDB command name. A search body, a Redis argument, a SQL function that is not on the fixed list or a MongoDB filter is allowed when a rule matches and no fixed refusal applies. A hole (`*`) accepts any one word.
- **Output is not searched for secrets that the service returns.** ksproxy hides the credentials it holds, but a table that holds a password, a document with a token or a configuration that a client prints reaches the agent as it is.
- **A connection string is as trusted as the place it comes from.** Whoever controls the string of `credentials.uri` chooses the server that gets the password of `credentials.password`. Keep its source, such as a variable, a file or a command, where only you write ([SECURITY.md](../SECURITY.md)).
- **TLS is your choice for every kind and is never required.** With plain `http`, with a `postgres` or `mysql` target on `prefer` (the default), with a `cassandra`, `oracle` or `mssql` target that names no `tls` and no `caFile`, or with `redis` and `tls` false (the default), the credential and every answer can be read, and the connection changed, by anyone on the way. Turn TLS on wherever the server offers it.
- **A tunnel adds servers that can read the traffic.** With `tunnel`, every server on the route can read and change the traffic unless the target checks the certificate of the service. A process on this machine can reach the loopback port of `postgres`, `mysql` and `mongodb` while a call runs, and that of `oracle`, `cassandra` and `mssql` through a `tunnel`, or of `oracle` and `cassandra` with `require` or `verify` (`redis`, `http`, `elasticsearch` and `rabbitmq` open no port). See [TUNNELS.md](TUNNELS.md#who-can-read-the-traffic) and [SECURITY.md](../SECURITY.md#what-is-not-in-scope).
- **A rule is only as safe as the program it allows.** This holds for `command` and `kafka`: a flag you write into a rule that reads a file or starts another program is your choice.
- **A pattern can be slow.** A `regex(...)` rule with a repeat inside a repeat gets a warning and still runs. Every match stops after 400 ms and then counts as no match, so a slow rule refuses the call instead of holding up `ksproxy start`.

<details>
<summary>The unit tests and the end-to-end tests</summary>

**The unit tests use stand-ins; the end-to-end tests use real servers, but not yours.** `cargo test --workspace` uses stand-ins that listen on the loopback address and replace the client programs. The end-to-end tests ("End-to-end tests" in [DEVELOPMENT.md](DEVELOPMENT.md)) run `http`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql` (MariaDB), `mongodb`, `kafka`, `cassandra`, `oracle` and `mssql` against real servers in Docker, `sqlite` with the real `sqlite3` client on files of the test machine and on a file of a server at the end of a route, and `command` with a stand-in program in place of `gh`. Your server's version, settings and pooler can still differ: try each target once by hand, starting with an account that can only read, and check the log and the reply before you give the account more rights.

</details>
