# The mongodb kind

Run one MongoDB command at a time through `mongosh`, with the `mongodb_command` tool (`ksproxy check` word: `mongo`). See also [what every service kind shares](../SERVICES.md#what-every-service-kind-has-in-common), [rule tokens](../RULES.md#rule-tokens), [the README](../../README.md#targets-and-rules) and [what these kinds do not protect against](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How commands arrive](#how-commands-arrive)
- [Words, rules and endings](#words-rules-and-endings)
- [What stays closed unless a rule names it](#what-stays-closed-unless-a-rule-names-it)
- [Writes and joins](#writes-and-joins)
- [Reads and limits](#reads-and-limits)
- [Behind a server: tunnel and port forward](#behind-a-server-tunnel-and-port-forward)
- [FerretDB](#ferretdb)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One command document per call.** Its words (command name and collection) are matched against `allow`.
- **Read-only unless you say so.** Without `"writes": true`, only the read list runs, whatever a rule names.
- **`mongosh` gets data, never code.** The document goes as data to one fixed script.

> [!WARNING]
> A rule never sees the filter or the change: `update orders` also allows an update of every document of `orders`. Use a database user with only the rights the agent needs.

## Set it up

1. Add the target under `mongodb` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "mongodb": [
         {
           "name": "orders-db",
           "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
           "database": "shop",
           "description": "orders, read only",
           "allow": ["find orders", "count *", "aggregate orders", "listCollections"]
         }
       ]
     }
   }
   ```

2. Remember the connection string, typed hidden, such as `mongodb://db1.example.com:27017` ([SECRETS.md](../SECRETS.md#set-it-up)):

   ```
   ksproxy secrets set ORDERS_MONGO_URI
   ```

3. Test a rule. Nothing is opened: `ksproxy check mongo orders-db '{"find": "orders", "limit": 10}'`
4. Check the connection (it runs `ping`): `ksproxy doctor --mongo orders-db`
5. Open it: `ksproxy start --mongo orders-db`

> [!TIP]
> To give the agent more, add a rule and run `ksproxy check` again. See [Examples](#examples).

- **Flag, label, program.** `--mongo a,b`, label `mgo`. `mongosh` is found on the `PATH` of `ksproxy start`; `KSPROXY_MONGOSH` may name another program.

## The fields

| Field | Takes |
|---|---|
| `credentials` | One key, `uri` (below). |
| `database` | 1 to 63 characters, without `/ \ . " $ * < > : \| ?`, spaces or control characters. |
| `writes` | `false` unless you write `true`. [Writes and joins](#writes-and-joins) |
| `joins` | `false` unless you write `true`. [Writes and joins](#writes-and-joins) |
| `block` | Optional. Rules that refuse a command whatever `allow` holds. [Block rules](#block-rules) |
| `tunnel`, `portforward` | Optional, not both. [Behind a server](#behind-a-server-tunnel-and-port-forward) |

| Key of `credentials` | Takes |
|---|---|
| `uri` | A source: the connection string. It must start with `mongodb://` or `mongodb+srv://`. |

- **Sources.** A source is `{ "from": "secret", "key": "NAME" }`, or `env`, `file` or `bash`: [the four sources](../SECRETS.md#the-four-sources).
- **Old fields.** `uriEnv` still works, with a warning, until 1.0: [The old fields](../SECRETS.md#the-old-fields).
- **Tunnel login.** The ssh password and key of a `tunnel` go in `tunnel.credentials` ([SECRETS.md](../SECRETS.md#the-keys-of-each-kind)).

## How commands arrive

The tool is `mongodb_command { target, command, timeout_seconds? }`. `command` is one JSON object in MongoDB's command format, command name first. Types such as `ObjectId` and dates are in Extended JSON (`{"$oid": "..."}`).

```json
{"find": "orders", "filter": {"status": "open"}, "limit": 10}
```

1. **Read.** The reader refuses anything but one plain JSON object ([fixed refusals](#writes-and-joins)).
2. **Block.** A matching [block rule](#block-rules) refuses it.
3. **Match.** The words go against `allow`. An unmatched command may go to a reviewer.
4. **Run.** It is judged again, bounded and run ([Reads and limits](#reads-and-limits)).

> [!IMPORTANT]
> `mongosh` can run JavaScript with access to the machine, so the agent's document is **never** given to it as code. `ksproxy start` always runs `mongosh --nodb --quiet --norc --eval` with one fixed script, and passes the connection string, the database and the document as data.

- **Private home.** `HOME` of `mongosh` is the call's empty private folder, removed when the call ends.
- **Hidden.** Secrets show as `[hidden]`. The audit entry keeps only the command name and the collection.
- **Check.** `ksproxy check mongo NAME DOCUMENT` takes the document as one JSON argument.

> [!NOTE]
> ksproxy does not switch off the telemetry of `mongosh`, and your home folder's settings do not reach it. Check your installation's `mongosh.conf`.

<details>
<summary>What is hidden, word for word, and the secrets in a string</summary>

- The connection string, its password (the user information ends at the last `@` before the first `?` or `#`, so a password may hold a raw `/`), the value of every option whose name ends in `password`, such as `tlsCertificateKeyFilePassword`, and the value of every `authMechanismProperties` entry whose name ends in `TOKEN` or `PASSWORD`, such as `AWS_SESSION_TOKEN`, each as written and decoded, are replaced by `[hidden]`.
- The connection string and its passwords are also hidden as extended JSON writes them inside a string.
- **How the call is run.** `mongosh` can run JavaScript with access to the machine, so the agent's document is never given to it as code. `ksproxy start` always runs `mongosh --nodb --quiet --norc --eval` with one fixed script, and passes the connection string, the database and the document in the program's environment as data. `HOME` of `mongosh` is the call's empty private folder, which is removed when the call ends: the log that `mongosh` writes under `~/.mongodb/mongosh/` (it holds the commands it ran, with their filters and values) and the settings it reads from there stay in that folder and go away with it. Telemetry of `mongosh` is not switched off by ksproxy. `mongosh` collects anonymous usage data unless it is switched off, and because `HOME` is a new empty folder for each call, a setting kept in your own home folder does not reach it; check your installation's global configuration file (`mongosh.conf`).

</details>


## Words, rules and endings

A rule sees only the words of a command: the command name and, when its value is a string, the collection. It never sees the filter, the pipeline or any other field. The value of the command name may not be an object with a key that starts with `$`, except a number (`{"$numberLong": "5"}`).

| Document | Words | A rule that allows it |
|---|---|---|
| `{"find": "orders", ...}` | `find orders` | `find orders` (not `find customers`) |
| `{"count": "orders"}` | `count orders` | `count *` (any one collection) |
| `{"listCollections": 1}` | `listCollections` | `listCollections` |
| `{"explain": {"find": "orders"}}` | `explain find orders` | `regex(explain find (orders\|customers))` |

A word rule may end with `+key:NAME`, such as `aggregate orders +key:$out`. It opens one [closed key or stage](#what-stays-closed-unless-a-rule-names-it), named exactly, for the commands that rule allows. It takes no part in the match. `+key:$out` does not open `$merge`. A `regex(...)` rule has no endings.

> [!IMPORTANT]
> A word that starts with `+key:` is always an ending. The rule `aggregate +key:$out` allows `aggregate` without a collection, with `$out`.

<details>
<summary>Inventory errors for an ending</summary>

These are errors of the inventory: any other NAME (`+key:$Out`, `+key:where`, `+key:$o`), and `$lookup`, `$graphLookup` or `$unionWith`, which the field `joins` opens; a word such as `+KEY:$out` that is not written `+key:`; an ending before the words; an empty NAME; the same NAME twice in one rule. A word that starts with `+key:` is always an ending: before, the rule `aggregate +key:$out` allowed an `aggregate` on a collection named `+key:$out`; now it allows `aggregate` without a collection, with `$out`. A `regex(...)` rule has no endings, so it cannot open a key or a stage.

</details>


## What stays closed unless a rule names it

A rule **names** a word when it writes it out. A word that `*`, `...` or an open part of a pattern matched is not named.

| Closed thing | Opened by |
|---|---|
| The keys `$where`, `$function`, `$accumulator`, `$out`, `$merge`, `$code`, `$scope` and the stages `$currentOp`, `$listSessions`, `$listLocalSessions`, `$changeStream`, at any depth | An ending `+key:NAME` of the rule |
| With `"writes": true`: `eval`, `mapReduce`, `getMore`, `applyOps`, `dropDatabase`, the user and role commands, `replSet...` and more (list in the fold) | A rule that names the command word: `getMore ...` |
| With `"writes": true`: any other command that is neither a read nor a data change, such as `renameCollection`, `bulkWrite` | A rule that names the command word: `renameCollection *`. `* *` does not. |

```json
{"allow": ["find orders +key:$where", "renameCollection *"]}
```

> [!WARNING]
> ksproxy does not know what such a command does: `applyOps` and `bulkWrite` write to any collection, `renameCollection` with `dropTarget` replaces another one, `mapReduce` runs JavaScript on the server. **Name such a command only when the database user may run it.**

> [!IMPORTANT]
> `$out` and `$merge` also need `"writes": true`. They write into any collection the stage names, also in another database, whatever collection the rule names.

> [!IMPORTANT]
> **Never reviewed.** A command that changes data, a command with `$lookup`, `$graphLookup` or `$unionWith` on a target with `joins`, and a command refused because no rule names a closed thing never go to a reviewer. A command that a reviewer approves runs only when nothing in it is closed.

<details>
<summary>The closed commands, the keys inside pipelines, and what a command does</summary>

**Closed unless a rule names them** (none is reviewed). A rule names a word when it writes it out: a word of a word rule that is not `*` or `...`, or a word that a `regex(...)` rule needs as written. A word that `*`, `...` or an open part of a pattern matched is not named. Each of these is refused unless the rule that matches the command names it:

- The keys `$where`, `$function`, `$accumulator`, `$out`, `$merge`, `$code` and `$scope`, and the stages `$currentOp`, `$listSessions`, `$listLocalSessions` and `$changeStream`, at any depth of the document, also inside a `$lookup` or `$unionWith` pipeline: each one must be named by an ending `+key:NAME` of the rule. `find orders +key:$where` allows a `find` on `orders` with `$where`; `aggregate orders` and `aggregate orders +key:$merge` refuse an `aggregate` with `$out`. `$out` and `$merge` also need `"writes": true`: they let the agent write into any collection that the stage names, also a collection of another database, whatever collection the rule names.
- On a target with `"writes": true`, these commands, compared without regard to letter case, and every command that starts with `replSet`: `eval`, `mapReduce`, `shutdown`, `fsync`, `createUser`, `updateUser`, `dropUser`, `dropAllUsersFromDatabase`, `grantRolesToUser`, `revokeRolesFromUser`, `createRole`, `updateRole`, `dropRole`, `dropAllRolesFromDatabase`, `grantPrivilegesToRole`, `revokePrivilegesFromRole`, `setParameter`, `getParameter`, `setFeatureCompatibilityVersion`, `dropDatabase`, `killOp`, `killSessions`, `killAllSessions`, `killCursors`, `getMore`, `logRotate`, `compact`, `repairDatabase`, `copydb`, `clone`, `applyOps`, `getLog`, `getCmdLineOpts`, `connPoolSync`, `authenticate`, `logout`, `saslStart`, `saslContinue`: the rule must name the command word, as `getMore ...` or `explain getMore` do.
- On a target with `"writes": true`, every command that is neither on the read list nor one of the commands that change data (`insert`, `update`, `delete`, `findAndModify`, `createIndexes`, `dropIndexes`, `create` and `drop`), such as `usersInfo`, `currentOp`, `profile`, `dataSize`, `renameCollection`, `bulkWrite` and `deleteIndexes` (which the server takes as another name of `dropIndexes`): the rule must name the command word, as `renameCollection *` or `deleteIndexes *` do; `* *` does not.
- ksproxy does not know what such a command does. `applyOps` and `bulkWrite` carry writes of their own, to any collection that they name; `dropDatabase` changes data too. `renameCollection` with `dropTarget` replaces the collection it renames to, so the rules for that name then read the data of another collection. `cloneCollectionAsCapped` copies a collection into a new one. `mapReduce` runs JavaScript on the server, and no `+key:` ending is needed for that. Each runs only on a target with `"writes": true` and under a rule that names it. Name such a command only when the database user may run it.
- **Never reviewed.** A command that changes data, and, on a target with `joins`, a command that uses `$lookup`, `$graphLookup` or `$unionWith`, because those read other collections than the rules see. A rule may still allow them. A command that is refused because no rule names a closed thing is never reviewed either, and a reviewer never opens one: a command that a reviewer approves runs only when nothing in it is closed.

</details>


## Writes and joins

| Field | Off (default) | On |
|---|---|---|
| `writes` | Only the read list runs, whatever the rules name. No `$out` or `$merge`. | Commands that change data run when a rule names them (`insert orders`). |
| `joins` | `$lookup`, `$graphLookup`, `$unionWith` and `create` of a view (`viewOn`, `pipeline`) are refused. | A command may use them. |

The read list: `find`, `aggregate`, `count`, `distinct`, `listCollections`, `listIndexes`, `listDatabases`, `collStats`, `dbStats`, `serverStatus`, `ping`, `hello`, `isMaster`, `buildInfo`, `connectionStatus`, `hostInfo`, `whatsmyuri`, `explain`.

```json
{"writes": true, "joins": false, "allow": ["find orders", "insert order_notes"]}
```

> [!WARNING]
> With `joins` on, `aggregate orders` also reads every collection a `$lookup`, `$unionWith` or `$graphLookup` names, and a later `find` reads through a `viewOn` view. Set `joins` only when the database user may read what they reach.

> [!NOTE]
> A rule that names a non-read command on a target without `"writes": true` never allows anything, and `start` and `check` warn.

<details>
<summary>The fixed refusals (none is reviewed), and the warnings for rules that do nothing</summary>

- **Writes.** On a target without `"writes": true`, only the commands of the read list run, whatever the rules name, and no key `$out` or `$merge`. A rule that names another command there, such as `insert orders` or `getMore`, never allows anything: `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: set "writes": true on the target`. An ending `+key:$out` or `+key:$merge` there never opens anything, while the rule still allows its command: they warn `allow[N]: the ending +key:$out never opens anything: set "writes": true on the target`.

- The reader: input that is not one JSON object, a document larger than 64 KiB or nested deeper than 20 levels, a key `__proto__`, a key with a NUL character, an empty document, a command name that is not a letter followed by up to 63 letters, digits and `_`, a collection name with spaces or control characters, a command whose value is an object with the key `_bsontype` or a key that starts with `$` (the numbers `$numberLong`, `$numberInt`, `$numberDouble` and `$numberDecimal` are accepted), and an unknown argument besides `command`.
- An `aggregate` whose pipeline is not a list of one-key objects, and an `explain` that does not hold one command document or holds another `explain`.
- A top-level key that starts with `$` (such as `$db` or `$readPreference`), and the top-level keys `lsid`, `txnNumber`, `autocommit` and `startTransaction`: the client sets the database, the session and the transaction itself.
- Unless the target has `"writes": true`: every command outside the read list, also when a rule names it, and a command that changes data written in other letters (`Insert`), which with `"writes": true` runs only when a rule names it.
- Unless the target has `"joins": true`: the stages `$lookup`, `$graphLookup` and `$unionWith` at any depth. Under the rule `aggregate orders`, a pipeline with `{"$unionWith": {"coll": "users"}}` would otherwise read `users`. No ending opens them.
- Unless the target has `"joins": true`: `create` with `viewOn` or `pipeline`, and the key `viewOn` at any depth of a command that is neither on the read list nor one of the commands that change data, such as `{"collMod": "v", "viewOn": "users", "pipeline": []}` or a `create` inside `applyOps`. Under the rules `create *` and `find *`, `{"create": "v", "viewOn": "users"}` followed by `{"find": "v"}` would otherwise read `users`. In a command of the read list, such as `find`, and in the data of `insert`, `update` and the other commands that change data, `viewOn` is an ordinary field.

When a document has several of these, a refusal of the reader or of the shape is given first.

Other facts of `writes` and `joins`: `writes` is `false` unless you write `true`. `joins` is `false` unless you write `true`; it lets a command use `$lookup`, `$graphLookup` and `$unionWith`, which read collections other than the one a rule names, and lets `create` make a view with `viewOn` or `pipeline`, which a later `find` on the view's name reads through. `dataSize` is not on the read list, because it takes a full name such as `admin.system.users` and so reaches other databases.

</details>


## Reads and limits

| Command | Bound |
|---|---|
| `find`, `aggregate`, a named `getMore` | One batch of at most 100 documents (a smaller `limit` or `batchSize` is kept). |
| `find`, `aggregate`, `count`, `distinct`, `listCollections`, `collStats`, `dbStats`, and the command inside `explain` | A `maxTimeMS` of the call's time limit minus one second (a smaller one is kept). |
| Any other command | Sent as it is, with no `maxTimeMS`. |

- **Open cursor.** The fixed script closes it, or leaves it to end on the server. Standard error says more results exist.
- **Read preference.** Reads of data follow the connection string's read preference. Every other command goes to the primary. The agent cannot change this.

> [!WARNING]
> At the call's time limit `mongosh` is stopped, but the server may go on with a command that has no `maxTimeMS`, such as a named `renameCollection`.

<details>
<summary>Read preference and the cursor, in full</summary>

- A read of data (`find`, `aggregate` without `$out` or `$merge`, `count`, `distinct`, `listCollections`, `listIndexes`, `collStats` and `dbStats`, also inside `explain`) goes by the read preference of the connection string, such as `readPreference=secondaryPreferred&readPreferenceTags=dc:east&maxStalenessSeconds=120`, with its tags and its maximum staleness.
- Every other command goes to the primary, named as the read preference `primary`: the writes, and the questions about one server (`ping`, `hello`, `serverStatus`, `buildInfo` and the like), as the doctor check does.
- ksproxy decides this from the command; the agent cannot set or change it, as a top-level `$readPreference` is refused, and the document is not changed for it.
- A secondary may lag: a read there may not yet show what was just written.
- When a read leaves a cursor open, ksproxy closes it by the same read preference; when another server of the set answers, or none, the line on stderr says that the cursor ends on the server by itself, and the reply is still shown. A named `getMore` goes to the primary, so it does not find a cursor of a secondary.
- Through a tunnel the connection goes to one server (`directConnection=true`), so the read preference cannot choose another one; through `mongos` it is passed on.
- `find` returns one batch of at most 100 documents (a smaller `limit` is kept), `aggregate` returns its first batch of at most 100, and a named `getMore` gets a `batchSize` of at most 100 (a smaller one is kept). `find`, `aggregate`, `count`, `distinct`, `listCollections`, `collStats` and `dbStats` get a `maxTimeMS` of the call's time limit minus one second (a smaller `maxTimeMS` that the agent wrote is kept). The command inside `explain` is bounded the same way, since `explain` with `executionStats` runs it. Any other command, such as a named `renameCollection`, is sent as it is: it gets no `maxTimeMS`, so at the call's time limit `mongosh` is stopped but the server may go on with the command until it ends; its output is cut at the output limit like every call. The fixed script closes a cursor that the reply leaves open, or, when the close fails or another server of the set answers it, leaves it to end on the server by itself, and notes on standard error that more results exist.

</details>


## Behind a server: tunnel and port forward

Add `tunnel` when this machine cannot reach the server. Write the connection string as if it could, for example with the host `10.0.0.5`.

```json
{
  "name": "orders-db-via",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
  "database": "shop",
  "tunnel": { "host": "bastion1", "jumps": ["ssh -i .ssh/app_key opsuser@192.0.2.10"] },
  "allow": ["find orders"]
}
```

- **One plain host.** The string must name one host, with no TLS option, `mongodb+srv` or proxy option (full list in the fold).
- **Port forward.** `"portforward": "NAME"` in place of `tunnel`, not both. The target keeps its address, which must be the `to` of the entry. [TUNNELS.md](../PORTFORWARDS.md#in-short)

> [!WARNING]
> Every tunnelled target gets the WARN about the certificate: a server on the route can read and change the traffic unless the connection checks it. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).

<details>
<summary>The tunnel rules, word for word</summary>

- `tunnel` is allowed. The host of the connection string is replaced as text by a loopback port of `start`, and `directConnection=true` is set. `serverSelectionTimeoutMS=30000`, a wait of 30 seconds for the server, is added unless the string names a `serverSelectionTimeoutMS` of its own: otherwise `mongosh` would wait only 2 seconds for an address on this machine. It is refused when the target opens if the string has `mongodb+srv`, no host, several hosts, a socket or percent-encoded host, any TLS option, `loadBalanced`, a proxy option, or an `@` or a `/` in the wrong place that is not percent-encoded. Every such target gets the WARN about the certificate. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- `portforward` names a port forward of the inventory in place of `tunnel`, and the target keeps its own address, which must be the `to` of the port forward. Not both. See [TUNNELS.md](../PORTFORWARDS.md#in-short).

</details>


## FerretDB

> [!WARNING]
> FerretDB takes a read-only user and writes all the same, as it does not enforce the roles of its users. On such a server the rules of ksproxy are the only guard.

`start` and `doctor` ask the server of each read-only target `buildInfo` once, within 5 seconds. If it is FerretDB, the target gets this WARN, which the agent never sees:

```
this server is FerretDB, which does not enforce the roles of its users: it does not hold read-only, and the rules of ksproxy are the only guard of this target
```

- **A slow server holds `start` up** to 5 seconds per read-only target.

<details>
<summary>How the question is asked, and what names FerretDB</summary>

When `ksproxy start` or `ksproxy doctor` opens a target without `"writes": true`, it asks the server `buildInfo` once, with the same client and fixed script as a call, through the tunnel when there is one, within 5 seconds, so each read-only target whose server does not answer holds `start` up to 5 seconds before it opens, one after another, and again at each reconnect. A stop asked meanwhile leaves the target closed. When the answer names FerretDB (a top-level key that starts with `ferretdb` in any letter case, such as `ferretdb` of FerretDB 2 or `ferretdbVersion` and `ferretdbFeatures` of FerretDB 1), the target gets the WARN line `this server is FerretDB, which does not enforce the roles of its users: it does not hold read-only, and the rules of ksproxy are the only guard of this target`. The agent never sees it. When the question fails or runs out of time, the target opens as before, without the line. A target with `"writes": true` is not asked.

</details>


## Block rules

`block` is an optional list of rules, written like the rules of `allow`. A command that one matches is refused with `blocked for this target by the rule block[N]: RULE` (short text `blocked`).

```json
{
  "name": "orders-db",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
  "database": "shop",
  "writes": true,
  "allow": ["find *", "insert orders", "update *"],
  "block": ["update customers", "regex(.*secrets.*)"]
}
```

> [!IMPORTANT]
> Nothing lifts a block: not `allow`, `"writes": true`, `"joins": true` or `review`. A blocked command is never sent to a reviewer, and a reviewer cannot approve it. `block` never allows anything: a command is blocked, or decided exactly as without it.

- **Same words.** A block rule sees the words that `allow` sees, and takes no `+key:` ending.
- **Anywhere.** `regex(.*secrets.*)` refuses `secrets` in the command name or collection, never in the document.

> [!IMPORTANT]
> A block list is a list of words, so it is only as strong as `allow` is narrow. With a wide `allow`, the same thing can often be reached in a form that a block rule does not see.

> [!NOTE]
> A `regex(...)` block rule that takes longer than 100 ms counts as matching, so the command is refused.

<details>
<summary>Block rules in full: endings, slow patterns, `performMongo`</summary>

`block` is an optional list of rules, written like the rules of `allow` (word rules and `regex(...)` rules). A command that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that names its command word, `"writes": true`, `"joins": true` and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`. It is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every command as before. With `block`, a command is either refused with this text, or decided exactly as it would be without the field: `block` never allows anything.

To refuse a word wherever it stands in the words, write `regex(.*WORD.*)`, for example `regex(.*secrets.*)`: it sees the command name and the collection (and `explain`), never the document.

- **What a block rule sees.** The very words that an `allow` rule sees (`find orders`, `explain find orders`, `listCollections`), matched the same way: `*` is one word, `...` is the rest, and a `regex(...)` rule is matched on the words joined by single spaces. A block rule is tried after the reader has read the command and judged its shape, and before everything else. So a command that the reader refuses (a collection with a space, an empty document, a top-level key that starts with `$`) gets the text of the reader, and every other command that a block rule matches gets the block text, also when it holds a closed key such as `$where` or is a closed command such as `eval`: nothing else is read. The fields `writes` and `joins`, the lists of commands and the endings are not touched.
- **No ending.** A block rule takes no ending: `find orders +key:$where` as a block rule is an inventory error, `mongodb "NAME": block[N]: a block rule takes no ending: it blocks the command whatever comes with it`, also with another letter case (`+KEY:`). The rule is split on white space as the matcher splits it, so a tab or several spaces before the ending are caught. An ending is part of a rule, not of the words of a command. A `regex(...)` rule has no endings on this kind, it is all words, and a collection may be named `a+key:x`, so a pattern that looks for `+key:` can match and is not an error. It gets the warning `block[N]: this pattern looks for +key, which is part of a rule and never of the words of a command; the part that looks for +key: matches only a collection whose name holds it` at `ksproxy start` and `ksproxy check`. ksproxy tests only that the text of the rule holds `\+key:` or `[+]key:`, in any letter case; every other spelling of a plus sign (`\x2bkey:`, `[+]` followed by something else) is not seen and gets no warning.
- **Slow patterns and long commands.** A `regex(...)` block rule that takes longer than 100 ms on a command counts as matching: the command is refused, and the text says that the rule was too slow. A command whose words joined are longer than 1000 characters is also refused by every `regex(...)` block rule (the words joined are at most 583 UTF-16 units: `explain`, a command name of 64 characters, a collection of 255 characters that take two units each, and two spaces, so this does not happen on this kind). `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that allows nothing.** When a block rule matches every command that an `allow` rule matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] blocks every command it matches`. The ending of an `allow` rule takes no part in this test, and a `regex(...)` rule is judged only against a rule with the same text (`allow` `regex(find.*)` and `block` `regex(find.*)` warn): no warning when it is not sure.
- **The agent is told.** The notes of the target hold one line after the allowed commands: `- Blocked commands: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty.
- **`performMongo`.** `performMongo` reads and judges the input again, with the same functions on the same input as `decide` (`readCommand` and `judgeCommand`), so the words are the same, also for `explain`, a `getMore` and a view. Only the block list is not checked again there: a blocked command never reaches `performMongo`, and since the words are the same, a second check could not decide differently.

</details>

### Forms a block rule does not see

Tests pin these in `test/mongodb-block.test.js`. A block rule misses:

- **A command inside another.** A delete inside `applyOps` or `bulkWrite`: block those by name.
- **A stage or a join.** `$out`, `$merge`, a `$lookup` that reads `secrets`: block `aggregate orders`, leave `joins` off.
- **A collection not in the words.** `{"find": 5}`, the target of a `renameCollection`, the cursor of a `getMore`: block `getMore` by name.
- **`explain` and letter case.** Also write `explain find orders` and `regex([Ff]ind .*)`.
- **The buckets of a time-series collection.** `system.buckets.readings` holds the data of `readings`: block `regex(.*readings.*)`.

<details>
<summary>The same forms, word for word, and three small cases</summary>

- **A command inside another.** `applyOps` and `bulkWrite` carry writes of their own, to any collection. Their words are only the command name, so `delete orders`, `delete ...` and `regex(.*delete.*)` do not see a delete inside them. Block the command name itself: `applyOps`, `bulkWrite`.
- **A stage inside a pipeline.** The words of `aggregate orders` stop at the collection. A block rule does not see `$out`, `$merge` or any other stage: `regex(.*\$out.*)` matches nothing. A stage that is closed (`$out`, `$merge` and the others) stays closed unless a rule of `allow` opens it with an ending; to refuse every pipeline on a collection, block `aggregate orders`.
- **A collection reached by `$lookup`, `$unionWith` or `$graphLookup`.** The words hold the collection of the command, not the one named inside a stage: under the rule `aggregate orders`, a block rule `aggregate secrets` or `regex(.*secrets.*)` does not stop a `$lookup` that reads `secrets`. The same holds for a view: `{"create": "v", "viewOn": "secrets"}` has the words `create v`, and a later `find v` has the words `find v`. Leave `joins` off, which refuses both.
- **A collection named inside the document, not in the words.** The words hold the collection only when the value of the command name is a string; with any other value that the reader takes (a number, a list, an object without a key that starts with `$`) the words are the command name alone, so `{"find": 5}` is `find`, and `find orders` does not see it. `{"insert": "orders", "documents": [{"to": "secrets"}]}` is `insert orders`. `{"renameCollection": "shop.orders", "to": "shop.secrets"}` is `renameCollection shop.orders`: the target of the rename is not in the words. A `getMore` has the words `getMore` only, so `getMore orders` and `find orders` do not see which collection its cursor reads: block `getMore`.
- **`explain`.** The words of `explain` start with `explain`, so `find orders` does not block `{"explain": {"find": "orders"}}`: write `explain find orders`, `explain ...` or `regex(.*find orders)`.
- **The buckets of a time-series collection.** `{"find": "system.buckets.readings"}` has the words `find system.buckets.readings`, so `find readings` does not block it: write `regex(.*readings.*)`.
- **Letter case of a command name.** Rules compare the words as written, so `find orders` does not block `{"Find": "orders"}`. The server takes the command name as written too, and most commands only in their own letters, but a rule that names the other form (`Find ...`) allows it, and a block rule must name it as well. A pattern may list both letters: `regex([Ff]ind .*)`.
- **A key is not a word.** The keys `$where`, `$out`, `$merge` and the others are never in the words, so `regex(.*\$where.*)` does not see a `find` with a `$where`: whether such a key runs is decided by the endings of `allow`, as before.
- **No empty word, no word with a space.** The reader refuses a collection name that is empty or holds a space, a tab, a line break or any other control character, so an empty word, a word with a space at its start or end, and one word that holds a space (`find secrets` as one word) cannot happen on this kind, and a dot of a pattern never has a line break to meet.
- **A single dot.** A dot of a pattern counts one UTF-16 unit, so `regex(find .)` does not match a collection named with one character outside the first plane (an emoji), which `find *` and `regex(find ..)` match.
- **`*` and a flag-like word.** A `*` is one word that does not start with `-`, as in `allow`: `count *` does not block a `count` on a collection named `-x`, while `count ...` and `regex(count .*)` do. To block whatever follows, end the rule with `...`. Commands of this kind have no flags: the only word that starts with `-` is a collection name.
- **What the words do not hold cannot be blocked.** The database (the field `database`), the key and the values of the document, and the other databases that a stage names, are not in the words. A block rule for them is a `regex(...)` rule that cannot see them either.

</details>

## Examples

**Read-only:** read orders.

```json
{
  "name": "orders-db",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
  "database": "shop",
  "description": "orders, read only",
  "allow": ["find orders", "count orders", "aggregate orders", "listCollections"]
}
```

- **Can do:** find, count and aggregate in `orders`, and list the collections. A `find` returns at most 100 documents.
- **Allowed:** `ksproxy check mongo orders-db '{"find": "orders", "filter": {"status": "open"}, "limit": 10}'`
- **Refused:** `ksproxy check mongo orders-db '{"find": "customers"}'`: no rule names `customers`.
- **Safety:** without `writes`, only the read list runs; without `joins`, `$lookup` is refused. Use a database user with read rights only.

**Read and write:** orders may be updated and notes added.

```json
{
  "name": "orders-rw",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_RW_URI" } },
  "database": "shop",
  "writes": true,
  "description": "orders, may update orders and add notes",
  "allow": ["find orders", "count orders", "update orders", "insert order_notes"]
}
```

- **Can do:** read `orders`, update documents of `orders`, and insert documents into `order_notes`.
- **Allowed:** `ksproxy check mongo orders-rw '{"insert": "order_notes", "documents": [{"order": 42, "note": "refund sent"}]}'`
- **Refused:** `ksproxy check mongo orders-rw '{"delete": "orders", "deletes": [{"q": {"status": "test"}, "limit": 0}]}'`: no rule allows `delete`.
- **Safety:** `update orders` also allows an update of every document of `orders`. Give the user write rights on these two collections only.

**Another example:** read orders behind `bastion1` and one jump.

```json
{
  "name": "orders-db-via",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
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

- **Can do:** the same reads, through `bastion1`. The string `ORDERS_MONGO_URI` names one host (such as `10.0.0.5`) and no TLS option.
- **Allowed:** `ksproxy check mongo orders-db-via '{"count": "orders"}'`
- **Refused:** `ksproxy check mongo orders-db-via '{"delete": "orders", "deletes": [{"q": {}, "limit": 0}]}'`: `delete` is not a read command and the target does not allow writes.
- **Safety:** a server on the route can read the traffic. See [TUNNELS.md](../TUNNELS.md).

**Another example:** a report that joins orders with customers.

```json
{
  "name": "orders-report",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
  "database": "shop",
  "joins": true,
  "description": "orders joined with customers, read only",
  "allow": ["aggregate orders", "find customers"]
}
```

- **Can do:** run a pipeline on `orders` with `$lookup`, and read `customers`.
- **Allowed:** `ksproxy check mongo orders-report '{"aggregate": "orders", "pipeline": [{"$lookup": {"from": "customers", "localField": "customer", "foreignField": "_id", "as": "c"}}], "cursor": {}}'`
- **Refused:** `ksproxy check mongo orders-report '{"aggregate": "orders", "pipeline": [{"$out": "copy"}], "cursor": {}}'`: no rule names `$out`.
- **Safety:** a `$lookup` reads any collection it names. Give the user read rights on the report's collections only.

**Another example:** one closed key opened for one command.

```json
{
  "name": "orders-where",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
  "database": "shop",
  "description": "orders, a find may use $where",
  "allow": ["find orders +key:$where", "count orders"]
}
```

- **Can do:** `find` on `orders` with `$where`, and `count` on `orders`.
- **Allowed:** `ksproxy check mongo orders-where '{"find": "orders", "filter": {"$where": "this.total > 100"}}'`
- **Refused:** `ksproxy check mongo orders-where '{"count": "orders", "query": {"$where": "1"}}'`: the ending belongs to the `find` rule, not to `count orders`.
- **Safety:** `$where` runs JavaScript on the server. Put the ending only on the rule that needs it.

**Another example:** a wide target with a block list.

```json
{
  "name": "orders-guarded",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_RW_URI" } },
  "database": "shop",
  "writes": true,
  "description": "any collection, but not customers or secrets",
  "allow": ["find *", "update *"],
  "block": ["update customers", "regex(.*secrets.*)"]
}
```

- **Can do:** `find` and `update` on any collection, except `update customers` and anything with `secrets`.
- **Allowed:** `ksproxy check mongo orders-guarded '{"update": "orders", "updates": [{"q": {"_id": 1}, "u": {"$set": {"status": "shipped"}}}]}'`
- **Refused:** `ksproxy check mongo orders-guarded '{"find": "secrets"}'`: `blocked for this target by the rule block[1]: regex(.*secrets.*)`.
- **Safety:** a block list sees only words ([forms it misses](#forms-a-block-rule-does-not-see)). Keep `allow` narrow.

**Another example:** find on two collections, with `explain`.

```json
{
  "name": "orders-explain",
  "credentials": { "uri": { "from": "secret", "key": "ORDERS_MONGO_URI" } },
  "database": "shop",
  "description": "find on two collections, with explain",
  "allow": ["regex(find (orders|customers))", "regex(explain find (orders|customers))"]
}
```

- **Can do:** `find` on `orders` and `customers`, also inside `explain`.
- **Allowed:** `ksproxy check mongo orders-explain '{"explain": {"find": "orders", "filter": {}}, "verbosity": "queryPlanner"}'`
- **Refused:** `ksproxy check mongo orders-explain '{"find": "payments"}'`: no rule names `payments`.
- **Safety:** the words of `explain` start with `explain`, so `find orders` alone does not allow `explain find orders`.
