# The mongodb kind

A `mongodb` target is a MongoDB database, reached with `mongosh`. The agent sends one command document with the `mongodb_command` tool, and the word for `ksproxy check` is `mongo`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

```json
{
  "mongodb": [
    {
      "name": "orders-db",
      "uriEnv": "ORDERS_MONGO_URI",
      "database": "shop",
      "writes": false,
      "joins": false,
      "description": "orders, read only",
      "allow": ["find orders", "count *", "aggregate orders", "listCollections"]
    }
  ]
}
```

`uriEnv` names the variable that holds the connection string; it must start with `mongodb://` or `mongodb+srv://`. `database` is 1 to 63 characters without `/ \ . " $ * < > : | ?`, spaces or control characters. `writes` is `false` unless you write `true`. `joins` is `false` unless you write `true`; it lets a command use `$lookup`, `$graphLookup` and `$unionWith`, which read collections other than the one a rule names, and lets `create` make a view with `viewOn` or `pipeline`, which a later `find` on the view's name reads through.

- **Flag and label.** `ksproxy start --mongo a,b`. Label `mgo`.
- **Tunnel.** `tunnel` is allowed. The host of the connection string is replaced as text by a loopback port of `start`, and `directConnection=true` is set. `serverSelectionTimeoutMS=30000`, a wait of 30 seconds for the server, is added unless the string names a `serverSelectionTimeoutMS` of its own: otherwise `mongosh` would wait only 2 seconds for an address on this machine. It is refused when the target opens if the string has `mongodb+srv`, no host, several hosts, a socket or percent-encoded host, any TLS option, `loadBalanced`, a proxy option, or an `@` or a `/` in the wrong place that is not percent-encoded. Every such target gets the WARN about the certificate. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Tool.** `mongodb_command { target, command, timeout_seconds? }`. `command` is one JSON object in the command format of MongoDB, with the command name as its first key: `{"find": "orders", "filter": {"status": "open"}, "limit": 10}`. Types such as `ObjectId` and dates are written in Extended JSON (`{"$oid": "..."}`).
- **How the call is run.** `mongosh` can run JavaScript with access to the machine, so the agent's document is never given to it as code. `ksproxy start` always runs `mongosh --nodb --quiet --norc --eval` with one fixed script, and passes the connection string, the database and the document in the program's environment as data. `HOME` of `mongosh` is the call's empty private folder, which is removed when the call ends: the log that `mongosh` writes under `~/.mongodb/mongosh/` (it holds the commands it ran, with their filters and values) and the settings it reads from there stay in that folder and go away with it. Telemetry of `mongosh` is not switched off by ksproxy. `mongosh` collects anonymous usage data unless it is switched off, and because `HOME` is a new empty folder for each call, a setting kept in your own home folder does not reach it; check your installation's global configuration file (`mongosh.conf`).
- **Words and rules.** The words are the command name and, when its value is a string, the collection: `{"find": "orders", ...}` is `find orders`, and `{"listCollections": 1}` is `listCollections`. For `explain` the words are `explain` and the words of the command inside it (`explain find orders`). A rule sees only these words, not the filter, the pipeline or any other field. Rules:
  - `find orders` allows any `find` on `orders`, with any filter, and refuses `find customers`.
  - `count *` allows `count` on any one collection.
  - `regex(find (orders|customers))` allows `find` on those two collections.
- **Fixed refusals** (none is reviewed):
  - the reader: input that is not one JSON object, a document larger than 64 KiB or nested deeper than 20 levels, a key `__proto__`, a key with a NUL character, an empty document, a command name that is not a letter followed by up to 63 letters, digits and `_`, a collection name with spaces or control characters, and an unknown argument besides `command`;
  - the keys `$where`, `$function`, `$accumulator`, `$out`, `$merge`, `$code` and `$scope` at any depth;
  - the stages `$currentOp`, `$listSessions`, `$listLocalSessions` and `$changeStream` at any depth of the document, also inside a `$lookup` or `$unionWith` pipeline, and an `aggregate` whose pipeline is not a list of one-key objects;
  - unless the target has `"joins": true`: the stages `$lookup`, `$graphLookup` and `$unionWith` at any depth. Under the rule `aggregate orders`, a pipeline with `{"$unionWith": {"coll": "users"}}` would otherwise read `users`;
  - unless the target has `"joins": true`: `create` with `viewOn` or `pipeline`. Under the rules `create *` and `find *`, `{"create": "v", "viewOn": "users"}` followed by `{"find": "v"}` would otherwise read `users`;
  - a top-level key that starts with `$` (such as `$db` or `$readPreference`), and the top-level keys `lsid`, `txnNumber`, `autocommit` and `startTransaction`: the client sets the database, the session and the transaction itself;
  - these commands, compared without regard to letter case, and every command that starts with `replSet`: `eval`, `mapReduce`, `shutdown`, `fsync`, `createUser`, `updateUser`, `dropUser`, `dropAllUsersFromDatabase`, `grantRolesToUser`, `revokeRolesFromUser`, `createRole`, `updateRole`, `dropRole`, `dropAllRolesFromDatabase`, `grantPrivilegesToRole`, `revokePrivilegesFromRole`, `setParameter`, `getParameter`, `setFeatureCompatibilityVersion`, `dropDatabase`, `killOp`, `killSessions`, `killAllSessions`, `killCursors`, `getMore`, `logRotate`, `compact`, `repairDatabase`, `copydb`, `clone`, `applyOps`, `getLog`, `getCmdLineOpts`, `connPoolSync`, `authenticate`, `logout`, `saslStart`, `saslContinue`;
  - any command outside the read list (`find`, `aggregate`, `count`, `distinct`, `listCollections`, `listIndexes`, `listDatabases`, `collStats`, `dbStats`, `serverStatus`, `ping`, `hello`, `isMaster`, `buildInfo`, `connectionStatus`, `hostInfo`, `whatsmyuri`, `explain`) on a target without `"writes": true`. `dataSize` is not on the read list, because it takes a full name such as `admin.system.users` and so reaches other databases;
  - on a target with `"writes": true`, any command that is neither on the read list nor one of the commands that change data: `insert`, `update`, `delete`, `findAndModify`, `createIndexes`, `dropIndexes`, `create` and `drop`. So `usersInfo`, `currentOp`, `profile`, `renameCollection` and the other administration commands are refused there too. A command that changes data still runs only when a rule allows it.
- **Never reviewed.** A command that changes data, and, on a target with `joins`, a command that uses `$lookup`, `$graphLookup` or `$unionWith`, because those read other collections than the rules see. A rule may still allow them.
- **Installed on the machine.** `mongosh`, found on the `PATH` of `ksproxy start`. `KSPROXY_MONGOSH` may name another program.
- **Limits.** Before the call is sent, the document is read and judged again and then bounded. `find` returns one batch of at most 100 documents (a smaller `limit` is kept), and `aggregate` returns its first batch of at most 100. `find`, `aggregate`, `count`, `distinct`, `listCollections`, `collStats` and `dbStats` get a `maxTimeMS` of the call's time limit minus one second (a smaller `maxTimeMS` that the agent wrote is kept). The command inside `explain` is bounded the same way, since `explain` with `executionStats` runs it. The fixed script closes a cursor that the reply leaves open and notes on standard error that more results exist. The connection string, its password (the user information ends at the last `@` before the first `?` or `#`, so a password may hold a raw `/`), the value of every option whose name ends in `password`, such as `tlsCertificateKeyFilePassword`, and the value of every `authMechanismProperties` entry whose name ends in `TOKEN` or `PASSWORD`, such as `AWS_SESSION_TOKEN`, each as written and decoded, are replaced by `[hidden]`. The audit entry keeps only the command name and the collection. `ksproxy check mongo NAME DOCUMENT` takes the document as one JSON argument. The connection string and its passwords are also hidden as extended JSON writes them inside a string.

## Examples

One command document per call, run by `mongosh` with a fixed script. A rule sees only the command name and the collection, such as `find orders`, never the filter.

**Read-only:** read orders.

```json
{
  "name": "orders-db",
  "uriEnv": "ORDERS_MONGO_URI",
  "database": "shop",
  "description": "orders, read only",
  "allow": ["find orders", "count orders", "aggregate orders", "listCollections"]
}
```

- **Can do:** find, count and aggregate in `orders` with any filter, and list the collections. A `find` returns at most 100 documents.
- **Allowed:** `ksproxy check mongo orders-db '{"find": "orders", "filter": {"status": "open"}, "limit": 10}'`
- **Refused:** `ksproxy check mongo orders-db '{"find": "customers"}'`: no rule names `customers`.
- **Safety:** `writes` is off unless you write `true`, so only read commands run, and `$lookup` and the other joins are refused unless you set `joins`. Use a database user with read rights only.

**Read and write:** orders may be updated and notes added.

```json
{
  "name": "orders-rw",
  "uriEnv": "ORDERS_MONGO_RW_URI",
  "database": "shop",
  "writes": true,
  "description": "orders, may update orders and add notes",
  "allow": ["find orders", "count orders", "update orders", "insert order_notes"]
}
```

- **Can do:** read `orders`, update documents of `orders`, and insert documents into `order_notes`.
- **Allowed:** `ksproxy check mongo orders-rw '{"insert": "order_notes", "documents": [{"order": 42, "note": "refund sent"}]}'`
- **Refused:** `ksproxy check mongo orders-rw '{"delete": "orders", "deletes": [{"q": {"status": "test"}, "limit": 0}]}'`: no rule allows `delete`.
- **Safety:** a rule does not see the filter or the change, so `update orders` also allows an update of every document of `orders`. Give the user write rights on these two collections only.

**Behind a server:** the read-only target of this kind, through `bastion1` and one jump.

```json
{
  "name": "orders-db-via",
  "uriEnv": "ORDERS_MONGO_URI",
  "database": "shop",
  "tunnel": {
    "host": "bastion1",
    "jumps": [
      "ssh -i .ssh/app_key opsuser@192.0.2.10"
    ]
  },
  "description": "orders through bastion1 and one jump, read only",
  "allow": [
    "find orders",
    "count orders"
  ]
}
```

The connection string in `ORDERS_MONGO_URI` is written as if this machine could reach the server, for example with the host `10.0.0.5`. It must name one host and no TLS option. See [TUNNELS.md](../TUNNELS.md).
