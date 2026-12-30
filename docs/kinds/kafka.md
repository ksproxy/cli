# The kafka kind

Run one Kafka command-line client at a time against a cluster, with the clients you installed. The agent uses the `kafka_exec` tool. The word for `ksproxy check` is `kafka`. Shared service rules: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common). Rule tokens: [RULES.md](../RULES.md#rule-tokens). Limits of all service kinds: [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How a command arrives](#how-a-command-arrives)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One client command per call.** The first word chooses the client (`topics`, `groups`, ...). The other words go to it as arguments, without a shell.
- **No Kafka protocol.** ksproxy only runs your clients. A rule can name a consuming or producing client (`console-consumer`), only on a target with `"writes": true`.
- **Every flag is written into a rule.** `*` and `...` never match a word that starts with `-`.
- **The credentials stay in your client file.** ksproxy never prints it, and local targets cannot read it. ksproxy reads it only to hide the password values in it.
- **Start flag and label:** `ksproxy start --kafka a,b`, label `kfk`.

> [!WARNING]
> Rules match words, not meaning. The Kafka ACLs of the user in your client file are the real boundary: give it only what you accept (for reads, Describe on topics and groups, and DescribeConfigs on topics).

## Set it up

1. Install the Kafka clients on this machine (they need `java` on the `PATH` of `ksproxy start`).
2. Add the cluster under `kafka` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "kafka": [
         {
           "name": "kafka-prod",
           "bootstrap": "kafka.example.com:9093",
           "credentials": { "clientConfig": { "from": "file", "key": "~/secrets/kafka-client.properties" } },
           "binDir": "/opt/kafka/bin",
           "description": "production cluster, read only",
           "allow": ["topics --list", "topics --describe --topic *", "groups --list", "groups --describe --group *"]
         }
       ]
     }
   }
   ```

3. Test a rule. Nothing is opened: `ksproxy check kafka kafka-prod topics --list`
4. Check the connection: `ksproxy doctor --kafka kafka-prod`
5. Open it: `ksproxy start --kafka kafka-prod`

> [!TIP]
> To give the agent more, add a rule and run `ksproxy check` again. Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `bootstrap` | One or more `host:port`, joined by commas. |
| `credentials` | Optional. `clientConfig`, in the table below. |
| `binDir` | Optional. The folder of the client programs. Without it, the `PATH` of `ksproxy start` is used. |
| `writes` | Optional, `false` unless you write `true`. Needed for every write flag and for every client outside the table below. |
| `block` | Optional. Rules that refuse a command whatever `allow` holds. [Block rules](#block-rules) |

| Key of `credentials` | Takes |
|---|---|
| `clientConfig` | Optional. A file of client settings, from any of [the four sources](../SECRETS.md#the-four-sources). With `"from": "file"`, the path is absolute or starts with `~/` and names an existing regular file, or the target is skipped. |

Old field: `clientConfig` on the entry still works with a warning until 1.0: [The old fields](../SECRETS.md#the-old-fields).

- **Any other source works too,** such as `{ "from": "secret", "key": "SHOP_KAFKA_CLIENT" }` after `ksproxy secrets set SHOP_KAFKA_CLIENT --from-file ~/secrets/kafka-client.properties`. The clients then get a private copy that ksproxy writes ([Files as secrets](../SECRETS.md#files-as-secrets)).
- **Single values are hidden too.** In every client file, from any source, the value of each property whose name holds `password`, `secret` or `token` (such as `sasl.password`), and each quoted one of a JAAS line (`sasl.jaas.config`), is also hidden on its own.

`name`, `description`, `allow` and `review` work as on every service kind. `"allow": "any"` is not supported on a kafka target.

- **Installed on the machine:** the clients you want to use. At open, each client of the table is looked up as the bare name and then with `.sh`, in `binDir` or on the `PATH`, and so is each first word that a word rule names. The target is skipped when none is found, and a note is logged for each missing one.
- **Environment of a client:** an empty private folder and only `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR` (`JAVA_HOME`, `KAFKA_OPTS` and `KAFKA_HEAP_OPTS` are not passed, so `java` must be on the `PATH` of `ksproxy start`). No secret reaches the program: the client settings go in as a file path.
- **Output and time:** a client is stopped past the output limit plus a margin of 32 KiB (more when a secret of the target has more than 128 characters: 8 KiB more, less 1 KiB for each 1024 characters of the longest one), and at the time limit ([SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common)).
- **No tunnel, no portforward:** this kind cannot use either.

## How a command arrives

The tool is `kafka_exec { target, command, timeout_seconds? }`. The command is words as for the [command kind](command.md): a word that no rule names is plain, and a word that a rule names may hold any character but a control character. ksproxy gives every client `--bootstrap-server` with your `bootstrap` and, with a client file, `--command-config` with that file, before the words of the call. A client that does not accept `--command-config` fails with its own error on such a target.

| First word | Client |
|---|---|
| `topics` | `kafka-topics` |
| `groups` | `kafka-consumer-groups` |
| `configs` | `kafka-configs` |
| `acls` | `kafka-acls` |
| `log-dirs` | `kafka-log-dirs` |
| `broker-api-versions` | `kafka-broker-api-versions` |

A rule may name another first word: small letters, digits and `-`, starting with a letter or a digit. `console-consumer --topic * --max-messages *` runs `kafka-console-consumer`. Such a client needs `"writes": true`.

- **Rules:** `topics --list` allows exactly that and refuses `topics --list --verbose`. `topics --describe --topic *` allows `topics --describe --topic orders`. `regex(groups --describe --group (billing|search))` allows those two groups.
- **Every flag is written out.** A flag that no rule writes is refused, unless the target has `review` and the model approves it. A write flag is never reviewed.
- **No lookaround in a regex rule** (`(?=`, `(?!`, `(?<=`, `(?<!`): it is an inventory error.
- **A first word that is not a client name** (`Topics`, `--help`) never allows anything (a warning).

> [!IMPORTANT]
> **A rule that opens something names it.** A rule opens a refused thing only for a word it writes out (in a word rule, or in a `regex(...)` rule that writes it standing alone). A word that `*`, `...` or an open part of a pattern matched stays refused, and a reviewer never lifts it.

**A rule can open** (each only for a word the rule names):

- **A first word outside the table.**
- **An option that carries a server, a file, a configuration or a property** (`--zookeeper`, `--config`, `--producer-props`, and any option whose name holds `file`, `config`, `propert` or `props`). Write the option and its value in the rule. `topics --describe --zookeeper zk1.example.com:2181` allows exactly that; `topics --describe --zookeeper *` allows nothing.
- **A word that points at a file** (it holds a `/` and starts with `/`, `~` or `.`, or has a `..` part, also the value after `=` in a word), or **that starts with `@`** (an argument file).

**A rule can never open:**

- **`--bootstrap-server` and `--command-config`.** ksproxy sets them. Every form is refused (`--bootstrap`, `--command-c`, capitals, `=`, a separate value), whatever the rules name.
- **A write flag without `"writes": true`,** or one that the rule does not write at its place. `regex(topics --delete --topic logs-old|topics --describe .*)` refuses `topics --describe --topic orders --delete`, since `.*` took `--delete`.
- **A client outside the table without `"writes": true`.** ksproxy does not know what it does: even a consumer stores the position of its group on the cluster and may create a topic that does not exist. ksproxy does not know the flags of such a client either, so the write flags below do not apply to it.
- **A client that was not found** when the target opened (or, for a first word that only a regex rule names, at its first call, and kept once found).

> [!WARNING]
> **A value that `*`, `\S+` or another open part matched could send the client, with the client configuration of the target, to a server or a file that the agent chooses, so it is refused: write the value out.** ksproxy cannot judge an option of a client outside the table whose name holds none of `file`, `config`, `propert` or `props` and is not a start of a fixed name. If such an option takes a server or a file, a rule that writes it with `*` after it lets the agent choose that value. The exact cases are in the second fold below.

The write flags (a start of one, two characters or more after the dashes, such as `--del`, counts as that flag) are listed in the first fold below.

> [!NOTE]
> **Never reviewed:** a refusal above, and a command with a write flag that no rule matches.

<details>
<summary>The write flags</summary>

`--create`, `--delete`, `--alter`, `--add`, `--remove`, `--add-config`, `--delete-config`, `--reset-offsets`, `--delete-offsets`, `--execute`, `--partitions`, `--replication-factor`, `--replica-assignment`, `--force`, `--delete-records`, `--to-earliest`, `--to-latest`, `--to-offset`, `--to-datetime`, `--to-current`, `--shift-by`, `--by-duration`. A start of one, two characters or more after the dashes (`--del`, `--partit`), counts as that flag.

</details>

<details>
<summary>The options that carry a server, a file or a property: the exact list and the starts of names</summary>

Any option whose name starts with one of `bootstrap-controller`, `broker-list`, `config`, `config-file`, `zookeeper`, `zk-tls-config-file`, `admin.config`, `consumer.config`, `producer.config`, `consumer-property`, `producer-property`, `command-property`, `property`, `producer-props`, `authorizer-properties`, `formatter-config`, `formatter-property`, `reader-property`, `add-config-file`, `delete-config-file`, `offsets-file`, `offset-json-file`, `from-file`, `files`, `reassignment-json-file`, `topics-to-move-json-file`, `path-to-json-file`, `truststore` or `keystore`, and any other option whose name holds `file`, `config`, `propert` or `props`, except `entity-type`, `entity-name`, `entity-default`, `describe`, `all` and the write flags (`--bootstrap-server` and `--command-config` stay refused).

A Kafka client takes any start of an option name as that option, so a start of a fixed name, even of one letter, after one dash or two, counts as that option: `--zoo` and `-z` are `--zookeeper`, `--broker-l` is `--broker-list`, `--authorizer-prop` is `--authorizer-properties`, and `--offset` is a start of `--offsets-file`. These are not taken as starts, because each is an option of its own: the everyday options `--topic`, `--group`, `--partition`, `--partitions`, `--max-messages`, `--from-beginning`, `--timeout-ms`, `--replication-factor`, `--entity-name`, `--entity-type` and `--formatter`, for every client but one: `kafka-reassign-partitions` (first word `reassign-partitions`) has no `--topic` and takes it as a start of `--topics-to-move-json-file`, so there `reassign-partitions --generate --topic * --broker-list 1,2` refuses `--topic /etc/secret.json`, and `--topic` works only with its value written out (`--formatter-config` and its starts longer than `--formatter`, such as `--formatter-c`, stay fixed); `--broker` of `kafka-configs`, `--offsets` of `kafka-consumer-groups`, and `--consumer`, `--producer` and `--authorizer` of `kafka-acls`, for that one client only (`log-dirs --describe --broker *` refuses `log-dirs --describe --broker 1,2`, since `--broker` is a start of `--broker-list` there); and, for the six clients of the table, a start of a write flag, such as `--del`, which is that write flag. So `console-consumer --topic * --offset earliest` allows `console-consumer --topic orders --offset earliest`, and `console-consumer --topic * --offset *` refuses it.

What this check does not catch: an option of a client outside the table that ksproxy does not know, whose name holds none of `file`, `config`, `propert` and `props` and is not a start of a fixed name; and, for a client whose options ksproxy does not know, an everyday name such as `--topic` or `--group` that the client has no option for and reads as a start of one of its options that takes a file: `run-class kafka.admin.ReassignPartitionsCommand --generate --topic * --broker-list 1,2` runs the tool of `reassign-partitions` through `kafka-run-class`, a client that ksproxy does not know, so there `--topic` is everyday and the tool reads it as `--topics-to-move-json-file`. A value that points at a file, such as `--topic /etc/secret.json` or `--topic ../x`, is still refused there unless the rule writes it, and a plain name such as `move.json` names a file of the empty private folder that the client runs in. If such an option takes a server or a file, a rule that writes it with `*` after it lets the agent choose that value.

For the six clients of the table, a name after `--topic`, `--group`, `--entity-name` or `--principal` may hold a `/`; for any other client such a value is judged as every other word, since the client may read the option as another one that takes a file.

</details>

<details>
<summary>How a rule names an option and its value, and what a regex rule may write</summary>

A regex rule may not use a lookaround (`(?=`, `(?!`, `(?<=` or `(?<!`): a lookaround such as `(?!--force)` can let a flag through or stop it without matching it, so ksproxy could not tell which flags such a rule allows. A flag counts as allowed when it passes one of two tests, with the words of [RULES.md](../RULES.md#what-a-rule-opens): the pattern writes it **whole**, as it is or with its regex characters escaped (a `+` in a flag must be written `\+`), outside a character class and outside a group that the match may skip (`?`, `*`, `{0}`, `{0,n}`, an empty alternative), with a space, a bracket of a group, `|` or an end of the pattern on each side, or `^` before it and `$` after it; or the rule **names** it: in a way of matching the pattern the place that spells it is what matched it, and the flag stands alone, with a space or an end of the pattern on each side, the brackets of a group and `|` looked past, and a space that may be missing counting as nothing. So a group that the match may skip names its flag when the match used it: `regex(topics( --list)?)` allows `topics --list`. A flag that the pattern writes whole is allowed wherever a wildcard of the pattern took it, except a write flag, which the rule must name. A flag that touches an open part of the pattern, such as `--list` in `regex(topics --list.*)`, or that only a wildcard such as `.*` matched, is never allowed.

Such an option is lifted only together with its value: the same way of matching must name the option and the word after it, or, for an option glued to its value with `=`, the whole word; an option that is the last word needs only itself. An option that sets properties, one whose name holds `propert` or `props` or is a start of a fixed name that does (such as `--command-property`, `--producer-props` or `--command-p`), may take several values: every word after it up to the next word that starts with `-` must be named too, also after a value glued with `=`. A rule that leaves one of them open is refused with the need `write every value of "--producer-props" in the rule`, the option written without a glued value. A value that `*`, `\S+` or another open part matched could send the client, with the client configuration of the target, to a server or a file that the agent chooses, so it is refused: write the value out in the rule.

- `topics --describe --zookeeper=zk1:2181 *` allows `topics --describe --zookeeper=zk1:2181 orders`, since the glued word holds the value.
- `regex(topics --describe --command-property (retries=1|retries=2))` allows those two values.
- `producer-perf-test --topic * --producer-props acks=1 linger.ms=5` allows exactly those two values, and `producer-perf-test --topic * --producer-props acks=1 *` refuses `producer-perf-test --topic orders --producer-props acks=1 bootstrap.servers=x:9092`.
- `topics --describe --zookeeper *` or `topics --create --topic * --config *` refuse every value with `"--zookeeper" changes the server or the client configuration, or names a file, a configuration or a property; a rule must write the option and its value`.
- Two alternatives that each write one half do not add up: `regex(topics --describe --zookeeper \S+|topics --describe \S+ zk1:2181)` refuses `topics --describe --zookeeper zk1:2181`.

</details>

<details>
<summary>The warnings of rules that allow nothing, and the refusal text of ksproxy's own options</summary>

`ksproxy start` and `ksproxy check` warn:

- `allow[N]: this rule never allows anything: the first word of a kafka rule is a client name of small letters, digits and "-" that starts with a letter or a digit`
- `allow[N]: this rule never allows anything: write the value of "--zookeeper" in the rule`, or, for an option that takes several values, such as `producer-perf-test --topic * --producer-props=acks=1 *`, `write every value of "--producer-props" in the rule`.
- `allow[N]: this rule never allows anything: the option --bootstrap-server is set by ksproxy for this target and cannot be given`
- `allow[N]: this rule never allows anything: set "writes": true on the target`, for a word rule that writes a write flag, or names a client outside the table, on a target without `"writes": true`.

A regex rule gets the "write the value" warning only where ksproxy can tell that it never allows anything: a pattern of plain words with one space between them, each written out or `\S+`, whose first word is written out, and in which an option that takes one value, not glued to a value, stands right before `\S+`, such as `regex(topics --describe --zookeeper \S+)`. Any other regex rule that leaves the value open, such as `regex(topics --describe --zookeeper=\S+)`, `regex(topics --describe --zookeeper .*)`, `regex(topics --describe --command-property \S+)` or a pattern with a group or an alternative, gets no warning and is refused at the call.

A regex rule that names a first word that is not a client name is refused at the call. The refusal of the two options that ksproxy sets reads `the option --bootstrap-server is set by ksproxy for this target and cannot be given`.

</details>

## Block rules

A `block` rule refuses a command whatever `allow` holds. It is written like an `allow` rule (word rules and `regex(...)` rules).

- **The refusal:** `refused for this target by the rule block[N]: RULE`, short text `blocked`.
- **Never reviewed.** A reviewer cannot approve a blocked command, and `review`, a wide rule such as `regex(.*)`, and a rule that writes a flag or a client out do not change it.
- **It never allows anything.** With `block`, a command is either refused with this text or decided as it would be without the field. A target without `block`, or with `[]`, decides as before.

```json
{
  "name": "kafka-prod",
  "bootstrap": "broker1.example.com:9093",
  "writes": true,
  "allow": ["topics --list", "topics --describe --topic *", "topics --create --topic * --partitions 3", "groups --list"],
  "block": ["topics --create --topic orders ...", "regex(.*audit.*)"]
}
```

The agent may create a topic, but not `orders`: `topics --create --topic orders-retry --partitions 3` is not seen by the first rule, which writes the name `orders` whole. A command with the letters `audit` anywhere is refused (`topics --describe --topic audit-log`, but not `topics --describe --topic Audit-Log`).

> [!IMPORTANT]
> A narrow `allow` is the main guard. `block` is a second one: a list of words, only as strong as `allow` is narrow. What a block rule does not see is in the last fold of this section.

- **What a block rule sees.** The words as `allow` sees them (the command is cut on runs of spaces and tabs): the first word is the client name (`topics`), not the program (`kafka-topics`), and the server and client file that ksproxy adds are not words. `*` is one word that does not start with `-`, and `...` is the rest of the words, flags too (in `allow` a `...` never takes a word that starts with `-`). A `regex(...)` rule is matched on the words joined by single spaces, and a dot also matches a line break.
- **When it is tried.** Right after the command is cut into words, before every other check, so it also blocks a command that is not plain (`topics --list|x` is blocked by `topics ...`), one with an option that ksproxy sets (`topics --bootstrap broker2.example.com:9092 --list`), one with a write flag on a target with writes off, and one that no rule of `allow` matches. Only a command that is empty, longer than 4096 bytes or holds a control character is refused first, with its own text.
- **Slow patterns.** A `regex(...)` block rule that takes over 100 ms counts as matching: the command is refused, and the text says that the rule was too slow. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`. A command of over 1000 characters (words joined) is refused by every `regex(...)` block rule; a word rule is not affected.
- **A rule that never blocks a command that runs.** These get a warning, each with the number of the block rule (`block[N]`, never `allow[N]`):
  - A word rule whose first word is not a client name (small letters, digits and `-`, starting with a letter or a digit): `kafka-topics.sh --list`, `Topics ...`, `--help`. When the word starts with `kafka-`, the warning adds that the first word of a kafka command is the client name without `kafka-`, such as `topics`.
  - A word rule with a control character, or a `regex(...)` rule that surely never matches (a space at the very start or end, two spaces in a row, a tab, a line break).
- **A rule that only sees a command you did not mean.** These rules can block a command, but not the one you most likely meant. The first gets a warning, the others stay silent:
  - A word rule whose first word is `kafka-topics` sees a command that would run the client `kafka-kafka-topics`, and does not see `topics --list`. Write `topics`.
  - The program name inside a pattern (`regex(kafka-topics\.sh .*)`), or an option that ksproxy adds (`topics --bootstrap-server ...`): each sees only a command that is refused anyway, and does not see `topics --list`.
- **A rule that allows nothing.** When a block rule matches every command that an `allow` rule matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] refuses every command it matches`. A `regex(...)` rule is judged only against a rule with the same text.
- **The agent is told.** `- Block rules: RULE; RULE (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)`; `list_targets` gives `block`; the session file records it. A pattern that may match, such as one with a `|` at the top, an optional part or a class, gets no warning, and a `regex(...)` rule is judged against a rule of `allow` only when it is sure ([RULES.md](../RULES.md#block-rules)).
- **One judgement.** `decide` is the only place that judges a command of this kind: a command that a reviewer approves and `ksproxy check` go through it, so no second check is needed.
- **`ksproxy doctor`.** It runs its own fixed check, `kafka-topics --list` with the server and the client file of the target, and does not read `allow` or `block`.

<details>
<summary>The exact warning texts of block rules</summary>

- `block[N]: this rule never refuses a command that runs: its first word "kafka-topics.sh" is not a client name (a client name is small letters, digits and "-", and starts with a letter or a digit)`, and, when the word starts with `kafka-`, it ends with `; the first word of a kafka command is the client name without "kafka-", such as topics`.
- `block[N]: this rule never refuses anything: it holds a control character, and a command with a control character is refused`
- `block[N]: this pattern starts with a space, which never matches: the words of a command never start with a space`, or the same for an end space, two spaces in a row, a tab or a line break. It ends with ` (a command whose words joined are over 1000 characters is refused by every regex rule anyway)`.
- `block[N]: this rule only sees a command that starts with "kafka-topics", which would run the client kafka-kafka-topics: the first word of a kafka command is the client name without "kafka-", such as topics`

</details>

<details>
<summary>What a block rule does not see (each form pinned by a test in <code>test/kafka-block.test.js</code>)</summary>

In each, a rule of `allow` writes the form out, so the command is allowed, and the block rule does not see it:

- **A flag as `--x=v` against `--x v`.** `topics --describe --topic orders` does not block `topics --describe --topic=orders`, and the other way round.
- **The order of flags.** `topics --describe --topic orders` does not block `topics --topic orders --describe`.
- **A shortened flag.** A Kafka client takes a start of an option name for the option, and ksproxy reads it so for a write flag. `topics --delete ...` does not block `topics --del --topic logs-old` (`--bootstrap` for `--bootstrap-server` works the same way, but ksproxy refuses that option in every form).
- **One dash against two.** `topics --delete ...` does not block `topics -delete --topic logs-old`, nor `topics -d --topic logs-old`.
- **Letter case.** The words are compared as written. `topics --delete ...` and `regex(.*delete.*)` do not block `topics --DELETE --topic logs-old`, which ksproxy reads as the write flag `--delete`.
- **A value in a file.** A block rule sees the words, never what a file holds. `regex(.*retention.*)` does not block `configs --alter --entity-type topics --entity-name orders --add-config-file props.txt`, even when `props.txt` sets `retention.ms`.
- **Another client that does the same thing.** `topics --delete ...` does not block `run-class kafka.admin.TopicCommand --delete --topic logs-old`, which a rule of `allow` can name on a target with writes on. Block the client (`run-class ...`) or use `regex(.*--delete.*)`, which sees every word.
- **`*` and flags.** `topics --delete *` does not block `topics --delete --topic logs-old`. To block whatever follows, end the rule with `...`.
- **Another spelling of a name.** `topics --describe --topic orders` does not block `topics --describe --topic Orders`.
- **What the words do not hold cannot be blocked.** The server and the client file that ksproxy gives to every client, what a client does by itself, and the files it reads.

</details>

## Examples

Each entry is checked by `ksproxy check`. `*` never matches a flag, so each flag is written into a rule.

**Read-only:** describe topics and consumer groups.

```json
{
  "name": "kafka-prod",
  "bootstrap": "kafka.example.com:9093",
  "credentials": { "clientConfig": { "from": "file", "key": "~/secrets/kafka-read.properties" } },
  "binDir": "/opt/kafka/bin",
  "description": "production cluster, read only",
  "allow": ["topics --list", "topics --describe --topic *", "groups --list", "groups --describe --group *"]
}
```

- **Can do:** list topics and consumer groups, and describe one of each.
- **Allowed:** `ksproxy check kafka kafka-prod topics --describe --topic orders`
- **Refused:** `ksproxy check kafka kafka-prod topics --delete --topic orders`: `"--delete" is a write flag and writes are off for this target`.
- **Safety:** the Kafka ACLs of that user are the real boundary: allow it only Describe on topics and groups, and DescribeConfigs on topics, which `topics --describe` also reads. A rule that writes an option that can carry a server or a file with `*` after it allows nothing for the clients of the table: write the value out. For a client outside the table that ksproxy does not know, such a rule lets the agent choose the value, also the server the client talks to.

**Read and write:** one topic may be created and one group reset.

```json
{
  "name": "kafka-ops",
  "bootstrap": "kafka.example.com:9093",
  "credentials": { "clientConfig": { "from": "file", "key": "~/secrets/kafka-ops.properties" } },
  "binDir": "/opt/kafka/bin",
  "writes": true,
  "description": "production cluster, may create orders-retry and reset billing",
  "allow": [
    "topics --list",
    "topics --describe --topic *",
    "groups --describe --group *",
    "topics --create --topic orders-retry --partitions 6 --replication-factor 3",
    "groups --reset-offsets --group billing --topic orders --to-latest --execute"
  ]
}
```

- **Can do:** the reads above, create the topic `orders-retry`, and reset the group `billing` to the newest messages of `orders`.
- **Allowed:** `ksproxy check kafka kafka-ops groups --reset-offsets --group billing --topic orders --to-latest --execute`
- **Refused:** `ksproxy check kafka kafka-ops topics --delete --topic orders`: `"--delete" needs a rule that names it: a wildcard or a reviewer cannot allow a write`.
- **Safety:** `"writes": true` only lets a rule allow a write; each write is still written out in a rule. Give the user ACLs for these two changes only.

**Another example:** read the settings and the ACLs of one topic.

```json
{
  "name": "kafka-audit",
  "bootstrap": "kafka.example.com:9093",
  "credentials": { "clientConfig": { "from": "file", "key": "~/secrets/kafka-read.properties" } },
  "binDir": "/opt/kafka/bin",
  "description": "settings and ACLs of orders, read only",
  "allow": ["configs --describe --entity-type topics --entity-name orders", "acls --list --topic orders", "log-dirs --describe --topic-list orders"]
}
```

- **Can do:** show the settings of `orders`, its ACLs, and where its partitions live.
- **Allowed:** `ksproxy check kafka kafka-audit acls --list --topic orders`
- **Refused:** `ksproxy check kafka kafka-audit acls --add --allow-principal User:app --topic orders`: `"--add" is a write flag and writes are off for this target`.
- **Refused:** `ksproxy check kafka kafka-audit configs --describe --entity-type topics --entity-name payments`: `not on the allowlist for this target`, since the rule writes `orders` whole.
- **Safety:** `--entity-name` and `--topic` are everyday options, so a rule may write their value out; an option that carries a file or a server must be written out the same way.

**Another example:** read topics, and keep two topics out of reach.

```json
{
  "name": "kafka-safe",
  "bootstrap": "kafka.example.com:9093",
  "description": "read only, without payments and audit",
  "allow": ["topics --list", "topics --describe --topic *", "groups --list"],
  "block": ["regex(.*(payments|audit).*)"]
}
```

- **Can do:** list topics and groups, and describe any topic whose name holds neither word.
- **Allowed:** `ksproxy check kafka kafka-safe topics --describe --topic orders`
- **Refused:** `ksproxy check kafka kafka-safe topics --describe --topic payments-eu`: `refused for this target by the rule block[0]: regex(.*(payments|audit).*)`.
- **Refused:** `ksproxy check kafka kafka-safe topics --create --topic orders`: `"--create" is a write flag and writes are off for this target`.
- **Safety:** `block` compares words as written, so it misses other spellings. Keep `allow` narrow and use ACLs on the topics themselves.
