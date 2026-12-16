# The kafka kind

A `kafka` target is a Kafka cluster, reached with the Kafka command-line clients that you installed. The agent runs one client command with the `kafka_exec` tool, and the word for `ksproxy check` is `kafka`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Block rules](#block-rules)
- [Examples](#examples)

## Reference

The Kafka command-line clients that you installed. ksproxy does not speak the Kafka protocol. It consumes or produces messages only when a rule names a client that does, such as `console-consumer` or `console-producer`, and only on a target with `"writes": true`.

```json
{
  "targets": {
    "kafka": [
      {
        "name": "kafka-prod",
        "bootstrap": "kafka.internal.example:9093",
        "clientConfig": "~/secrets/kafka-client.properties",
        "binDir": "/opt/kafka/bin",
        "writes": false,
        "description": "production cluster, read only",
        "allow": ["topics --list", "topics --describe --topic *", "groups --list", "groups --describe --group *"]
      }
    ]
  }
}
```

`bootstrap` is one or more `host:port` joined by commas. `clientConfig` is a file of client settings (optional, absolute or after `~/`); ksproxy never reads or prints it, and local targets are refused access to it. `binDir` is the folder of the client programs (optional; the `PATH` of `ksproxy start` is used when it is left out). `writes` is `false` unless you write `true`.

- **Flag and label.** `ksproxy start --kafka a,b`. Label `kfk`.
- **Tool.** `kafka_exec { target, command, timeout_seconds? }`.
- **Words and rules.** The first word picks the program from a fixed table: `topics` is `kafka-topics`, `groups` is `kafka-consumer-groups`, `configs` is `kafka-configs`, `acls` is `kafka-acls`, `log-dirs` is `kafka-log-dirs`, `broker-api-versions` is `kafka-broker-api-versions`. A rule may name another first word that starts with a lower case letter or a digit and holds only lower case letters, digits and `-`: ksproxy then runs the client `kafka-WORD` for it, so the rule `console-consumer --topic * --max-messages *` runs `kafka-console-consumer`. A word rule whose first word is not like that, such as `Topics`, `\*` or `--help`, never allows anything: `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: the first word of a kafka rule is a client name of small letters, digits and "-" that starts with a letter or a digit`. A regex rule that names such a first word refuses it at the call. At open, each client of the table and of each first word that a word rule names is looked up as the bare name and then with `.sh`, in `binDir` or on the `PATH`; a first word that only a regex rule names is looked up the same way at its first call, and kept once found. ksproxy gives every client, of the table or named by a rule, `--bootstrap-server` with the `bootstrap` of the target and, when the target has `clientConfig`, `--command-config` with that file, before the words of the call. A client that does not accept `--command-config` fails with its own error on a target with `clientConfig`. The command is words as for the `command` kind: a word that no rule names is plain, and a word that a rule names may hold any character but a control character. The words after the first are given to the program as a list of arguments, without a shell. Rules:
  - `topics --list` allows exactly that and refuses `topics --list --verbose`.
  - `topics --describe --topic *` allows `topics --describe --topic orders`.
  - `regex(groups --describe --group (billing|search))` allows those two groups.
  - A `*` or `...` never matches a word that starts with `-`, so each flag is written into the rule. A flag that no rule writes is refused, unless the target has `review` and the model approves it (a write flag is never reviewed).
  - A regex rule may not use a lookaround (`(?=`, `(?!`, `(?<=` or `(?<!`); such a rule is an inventory error: a lookaround such as `(?!--force)` can let a flag through or stop it without matching it, so ksproxy could not tell which flags such a rule allows. A flag counts as allowed when it passes one of the two tests of the command kind, with the words of [RULES.md](../RULES.md#what-a-rule-opens): the pattern writes it **whole**, as it is or with its regex characters escaped (a `+` in a flag must be written `\+`), outside a character class and outside a group that the match may skip (`?`, `*`, `{0}`, `{0,n}`, an empty alternative), with a space, a bracket of a group, `|` or an end of the pattern on each side, or `^` before it and `$` after it; or the rule **names** it: in a way of matching the pattern the place that spells it is what matched it, and the flag stands alone, with a space or an end of the pattern on each side, the brackets of a group and `|` looked past, and a space that may be missing counting as nothing. So a group that the match may skip names its flag when the match used it: `regex(topics( --list)?)` allows `topics --list`. A flag that the pattern writes whole is allowed wherever a wildcard of the pattern took it, except a write flag, which the rule must name. A flag that touches an open part of the pattern, such as `--list` in `regex(topics --list.*)`, or that only a wildcard such as `.*` matched, is never allowed.
- **Refusals that a rule opens.** Each of these is lifted for a word that a rule names, as written in a word rule, or named by a regex rule; a word that `*`, `...` or an unwritten part of a pattern matched is refused, and a reviewer never lifts one:
  - a first word that is not in the table above;
  - an option whose value is a server, a file, a configuration or a property: any option whose name starts with one of the fixed names `bootstrap-controller`, `broker-list`, `config`, `config-file`, `zookeeper`, `zk-tls-config-file`, `admin.config`, `consumer.config`, `producer.config`, `consumer-property`, `producer-property`, `command-property`, `property`, `producer-props`, `authorizer-properties`, `formatter-config`, `formatter-property`, `reader-property`, `add-config-file`, `delete-config-file`, `offsets-file`, `offset-json-file`, `from-file`, `files`, `reassignment-json-file`, `topics-to-move-json-file`, `path-to-json-file`, `truststore` or `keystore`, and any other option whose name holds `file`, `config`, `propert` or `props`, except `entity-type`, `entity-name`, `entity-default`, `describe`, `all` and the write flags (`--bootstrap-server` and `--command-config` stay refused, see below). A Kafka client takes any start of one of its option names as that option, so a start of a fixed name, even of one letter, after one dash or two, counts as that option: `--zoo` and `-z` are `--zookeeper`, `--broker-l` is `--broker-list`, `--authorizer-prop` is `--authorizer-properties`, and `--offset` is a start of `--offsets-file`. These are not taken as starts, because each is an option of its own: the everyday options `--topic`, `--group`, `--partition`, `--partitions`, `--max-messages`, `--from-beginning`, `--timeout-ms`, `--replication-factor`, `--entity-name`, `--entity-type` and `--formatter`, for every client but one: `kafka-reassign-partitions` (first word `reassign-partitions`) has no `--topic` and takes it as a start of `--topics-to-move-json-file`, so there `reassign-partitions --generate --topic * --broker-list 1,2` refuses `--topic /etc/secret.json`, and `--topic` works only with its value written out (`--formatter-config` and its starts longer than `--formatter`, such as `--formatter-c`, stay fixed); `--broker` of `kafka-configs`, `--offsets` of `kafka-consumer-groups`, and `--consumer`, `--producer` and `--authorizer` of `kafka-acls`, for that one client only (`log-dirs --describe --broker *` refuses `log-dirs --describe --broker 1,2`, since `--broker` is a start of `--broker-list` there); and, for the six clients of the table, a start of a write flag, such as `--del`, which is that write flag. So `console-consumer --topic * --offset earliest` allows `console-consumer --topic orders --offset earliest`, and `console-consumer --topic * --offset *` refuses it. What this check does not catch: an option of a client outside the table that ksproxy does not know, whose name holds none of `file`, `config`, `propert` and `props` and is not a start of a fixed name; and, for a client whose options ksproxy does not know, an everyday name such as `--topic` or `--group` that the client has no option for and reads as a start of one of its options that takes a file: `run-class kafka.admin.ReassignPartitionsCommand --generate --topic * --broker-list 1,2` runs the tool of `reassign-partitions` through `kafka-run-class`, a client that ksproxy does not know, so there `--topic` is everyday and the tool reads it as `--topics-to-move-json-file`. A value that points at a file, such as `--topic /etc/secret.json` or `--topic ../x`, is still refused there unless the rule writes it, and a plain name such as `move.json` names a file of the empty private folder that the client runs in. If such an option takes a server or a file, a rule that writes it with `*` after it lets the agent choose that value;
  - a word, or the value after `=` in a word, that points at a file: it holds a `/` and starts with `/`, `~` or `.`, or has a `..` part (for the six clients of the table, a name after `--topic`, `--group`, `--entity-name` or `--principal` may hold a `/`; for any other client such a value is judged as every other word, since the client may read the option as another one that takes a file);
  - a word that starts with `@`, which Kafka tools read as an argument file.

  Such an option is lifted only together with its value: the same way of matching must name the option and the word after it, or, for an option glued to its value with `=`, the whole word; an option that is the last word needs only itself. An option that sets properties, one whose name holds `propert` or `props` or is a start of a fixed name that does (such as `--command-property`, `--producer-props` or `--command-p`), may take several values: every word after it up to the next word that starts with `-` must be named too, also after a value glued with `=`. A rule that leaves one of them open is refused with the need `write every value of "--producer-props" in the rule`, the option written without a glued value. A value that `*`, `\S+` or another open part matched could send the client, with the client configuration of the target, to a server or a file that the agent chooses, so it is refused: write the value out in the rule. `topics --describe --zookeeper zk1.example.com:2181` allows exactly that; `topics --describe --zookeeper=zk1:2181 *` allows `topics --describe --zookeeper=zk1:2181 orders`, since the glued word holds the value; `regex(topics --describe --command-property (retries=1|retries=2))` allows those two values; `producer-perf-test --topic * --producer-props acks=1 linger.ms=5` allows exactly those two values and `producer-perf-test --topic * --producer-props acks=1 *` refuses `producer-perf-test --topic orders --producer-props acks=1 bootstrap.servers=x:9092`; and `topics --describe --zookeeper *` or `topics --create --topic * --config *` refuse every value with `"--zookeeper" changes the server or the client configuration, or names a file, a configuration or a property: a rule must write the option and its value`. Two alternatives that each write one half do not add up: `regex(topics --describe --zookeeper \S+|topics --describe \S+ zk1:2181)` refuses `topics --describe --zookeeper zk1:2181`.

  A word rule that writes such an option and leaves its value open, such as `topics --describe --zookeeper *`, `log-dirs --describe --broker-list *` or `topics --create --topic * --config *`, never allows anything: `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: write the value of "--zookeeper" in the rule`, or, for an option that takes several values, such as `producer-perf-test --topic * --producer-props=acks=1 *`, `write every value of "--producer-props" in the rule`. A regex rule gets the same warning only where ksproxy can tell that it never allows anything: a pattern of plain words with one space between them, each written out or `\S+`, whose first word is written out, and in which an option that takes one value, not glued to a value, stands right before `\S+`, such as `regex(topics --describe --zookeeper \S+)`. Any other regex rule that leaves the value open, such as `regex(topics --describe --zookeeper=\S+)`, `regex(topics --describe --zookeeper .*)`, `regex(topics --describe --command-property \S+)` or a pattern with a group or an alternative, gets no warning and is refused at the call.
- **Refusals that stay.**
  - `--bootstrap-server` and `--command-config`, which ksproxy sets for every client: in every form (with `=`, with a separate value, in capitals, or a start of the name that a client could take as an abbreviation, such as `--bootstrap` or `--command-c`) they are refused with `the option --bootstrap-server is set by ksproxy for this target and cannot be given`, whatever the rules name. A word rule that writes one never allows anything and gets the warning `allow[N]: this rule never allows anything: the option --bootstrap-server is set by ksproxy for this target and cannot be given`;
  - for a client of the table, a write flag, unless `writes` is `true` and the rule that allows the command writes the flag at its place: `regex(topics --delete --topic logs-old|topics --describe .*)` refuses `topics --describe --topic orders --delete`, since `.*` took `--delete`. The write flags are `--create`, `--delete`, `--alter`, `--add`, `--remove`, `--add-config`, `--delete-config`, `--reset-offsets`, `--delete-offsets`, `--execute`, `--partitions`, `--replication-factor`, `--replica-assignment`, `--force`, `--delete-records`, `--to-earliest`, `--to-latest`, `--to-offset`, `--to-datetime`, `--to-current`, `--shift-by`, `--by-duration`. An abbreviation of one of them, two characters or more after the dashes (`--del`, `--partit`), counts as that write flag. A command with a write flag that no rule matches is refused and is not sent to the reviewer. A word rule that writes a write flag on a target without `"writes": true` never allows anything: `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: set "writes": true on the target`. ksproxy does not know the flags of a client outside the table, so this list does not apply to it;
  - any client outside the table, on a target without `"writes": true`: ksproxy does not know what such a client does, and even a consumer stores the position of its group on the cluster and may create a topic that does not exist. So every client that a rule names outside the table, such as `console-consumer`, `console-producer` or `reassign-partitions`, needs `"writes": true` as well as the rule; without it the call is refused, and its word rule gets the warning `allow[N]: this rule never allows anything: set "writes": true on the target`;
  - a first word whose client program was not found when the target opened (or, for a first word that only a regex rule names, at the call).
- **Never reviewed.** The refusals above, and a command with a write flag that no rule matches.
- **Installed on the machine.** The Kafka client programs you want to use. The target is skipped when none of the clients it looks for at open is found or when `clientConfig` is not an existing regular file, and a note is logged for each client that is missing.
- **Limits.** The same as for the `command` kind: an empty private folder, a small environment (no secret reaches the program, because the client configuration is passed as a file path), a stop when one stream grows past the output limit (256 KiB by default) plus a margin of 32 KiB (more when a secret of the target has more than 128 characters: 8 KiB more less 1 KiB for each 1024 characters of the longest one), and a stop at the time limit. The environment is only `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR`: `JAVA_HOME`, `KAFKA_OPTS` and `KAFKA_HEAP_OPTS` are not passed, so `java` must be found on the `PATH` of `ksproxy start`.

## Block rules

`block` is an optional list of rules, written like the rules of `allow` (word rules and `regex(...)` rules). A command that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that writes a flag or a client out, a wide rule such as `regex(.*)`, and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`. It is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every command as before. With `block`, a command is either refused with this text, or decided exactly as it would be without the field: `block` never allows anything. `"allow": "any"` is still not supported on a kafka target.

```json
{
  "name": "kafka-prod",
  "bootstrap": "broker1.example.com:9093",
  "writes": true,
  "allow": ["topics --list", "topics --describe --topic *", "topics --create --topic * --partitions 3", "groups --list"],
  "block": ["topics --create --topic orders ...", "regex(.*audit.*)"]
}
```

In this example the agent may create a topic, but not the topic `orders` (`topics --create --topic orders-retry --partitions 3` is not seen by the first rule, which writes the name `orders` whole), and a command with the letters `audit` anywhere in it is refused (`topics --describe --topic audit-log`, but not `topics --describe --topic Audit-Log`).

A narrow `allow` is the main guard. `block` is a second one: a list of words, so it is only as strong as `allow` is narrow, and the forms below show what it does not see. The list gives examples, not every form.

- **What a block rule sees.** The words of the command as the rules of `allow` see them: the command is cut on runs of spaces and tabs, and the first word is the client name (`topics`, `groups`, `console-consumer`), not the name of the program (`kafka-topics` or `kafka-topics.sh`). The words do not hold what ksproxy gives to every client: `--bootstrap-server`, the `bootstrap` of the target, `--command-config` and the client file. A block rule matches like an `allow` rule, with one difference: `*` is one word that does not start with `-`, and `...` is the rest of the words, flags too (in `allow` a `...` never takes a word that starts with `-`). A `regex(...)` rule is matched on the words joined by single spaces, and a dot also matches a line break.
- **When it is tried.** Right after the command is read into words, before the check of plain characters, of the first word, of the options and paths, of the write flags, of the client program, the rules of `allow` and the review. A command that is empty, longer than 4096 bytes or holds a control character gets its own refusal first. Every other command that a block rule matches gets the block text, also one that is not plain (`topics --list|x` is blocked by `topics ...`), one with an option that ksproxy sets (`topics --bootstrap broker2.example.com:9092 --list`), one with a write flag on a target with writes off, and one that no rule of `allow` matches.
- **Slow patterns and long commands.** A `regex(...)` block rule that takes longer than 100 ms on a command counts as matching: the command is refused, and the text says that the rule was too slow. A command whose words joined are longer than 1000 characters is also refused by every `regex(...)` block rule, whatever the pattern says; a word rule is not affected. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that never blocks a command that runs.** These get a warning, each with the number of the block rule (`block[N]`, never `allow[N]`):
  - A word rule whose first word can never be the first word of a command that runs, because it is not a client name (small letters, digits and `-`, starting with a letter or a digit): `kafka-topics.sh --list`, `Topics ...`, `--help`. The warning reads `block[N]: this rule never blocks a command that runs: its first word "kafka-topics.sh" is not a client name (a client name is small letters, digits and "-", and starts with a letter or a digit)`, and, when the word starts with `kafka-`, it ends with `; the first word of a kafka command is the client name without "kafka-", such as topics`.
  - A word rule with a control character in a word: `block[N]: this rule never blocks anything: it holds a control character, and a command with a control character is refused`.
  - A `regex(...)` rule that surely never matches, where every match must write something that no command holds: a space at the very start, a space at the very end, two spaces in a row, a tab or a line break. The warning says which (for example `block[N]: this pattern starts with a space, which never matches: the words of a command never start with a space`) and ends with ` (a command whose words joined are over 1000 characters is blocked by every regex rule anyway)`, because that is true of every regex block rule. A pattern that may match, for example one with a `|` at the top, an optional part or a class, gets no warning.
- **A rule that only sees a command you did not mean.** These rules can block a command, but not the one the owner most likely meant. The first gets a warning, the others stay silent (the number in `block[N]` is the number of the block rule):
  - A word rule whose first word is `kafka-topics`, a name that is a client name but starts with `kafka-`. It can block: it sees a command that starts with `kafka-topics`, which a rule of `allow` may name, and then the command would run the client `kafka-kafka-topics`. It does not see `topics --list`. The warning says `block[N]: this rule only sees a command that starts with "kafka-topics", which would run the client kafka-kafka-topics: the first word of a kafka command is the client name without "kafka-", such as topics`. Write `topics`.
  - The program name written inside a pattern, such as `regex(kafka-topics\.sh .*)`: the words start with the client name, so it sees only a command whose first word is `kafka-topics.sh`, which is refused anyway. It does not see `topics --list`, and it gets no warning.
  - A rule on an option that ksproxy adds itself, such as `topics --bootstrap-server ...` or `topics --command-config ...`: ksproxy gives these two options to every client and refuses them in every command, so the rule sees only a command that is refused anyway. It does not see `topics --list`, and it gets no warning.
- **A rule that allows nothing.** When a block rule matches every command that a rule of `allow` matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] blocks every command it matches`. A `regex(...)` rule is judged only against a rule with the same text: no warning when it is not sure.
- **The agent is told.** The notes of the target hold one line after the allowed commands: `- Blocked commands: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty, and the session file records it, so the proxy decides with the same list.
- **`ksproxy doctor`.** It runs its own fixed check, `kafka-topics --list` with the server and the client file of the target, and does not read `allow` or `block`.
- **One judgement.** `decide` is the only place that judges a command of this kind: a command that a reviewer approves and `ksproxy check` go through it, so no second check is needed.

These forms are pinned by tests in `test/kafka-block.test.js`. In each, a rule of `allow` writes the form out, so the command is allowed, and the block rule does not see it:

- **A flag as `--x=v` against `--x v`.** `topics --describe --topic orders` does not block `topics --describe --topic=orders`, and `topics --describe --topic=orders` does not block `topics --describe --topic orders`.
- **The order of flags.** `topics --describe --topic orders` does not block `topics --topic orders --describe`.
- **A shortened flag.** A Kafka client takes a start of an option name for the option, and ksproxy reads it so for a write flag. `topics --delete ...` does not block `topics --del --topic logs-old` (`--bootstrap` for `--bootstrap-server` works the same way, but ksproxy refuses that option in every form).
- **One dash against two.** `topics --delete ...` does not block `topics -delete --topic logs-old`, nor `topics -d --topic logs-old`.
- **Letter case.** The words are compared as written. `topics --delete ...` and `regex(.*delete.*)` do not block `topics --DELETE --topic logs-old`, which ksproxy reads as the write flag `--delete`.
- **A value in a file.** A block rule sees the words, never what a file holds. `regex(.*retention.*)` does not block `configs --alter --entity-type topics --entity-name orders --add-config-file props.txt`, even when `props.txt` sets `retention.ms`.
- **Another client that does the same thing.** `topics --delete ...` does not block `run-class kafka.admin.TopicCommand --delete --topic logs-old`, which a rule of `allow` can name on a target with writes on. Block the client (`run-class ...`) or use `regex(.*--delete.*)`, which sees every word.
- **`*` and flags.** A `*` is one word that does not start with `-`: `topics --delete *` does not block `topics --delete --topic logs-old`. To block whatever follows, end the rule with `...`.
- **Another spelling of a name.** The words are compared as written: `topics --describe --topic orders` does not block `topics --describe --topic Orders`.
- **What the words do not hold cannot be blocked.** The server and the client file that ksproxy gives to every client, what a client does by itself, and the files it reads are not in the words.

## Examples

The Kafka command-line clients that you installed. The first word picks the client (`topics`, `groups`, `configs`, `acls`, `log-dirs`, `broker-api-versions`, or another that a rule names), and ksproxy adds the server address and your client file. A `*` never matches a flag, so each flag is written into a rule.

**Read-only:** describe topics and consumer groups.

```json
{
  "name": "kafka-prod",
  "bootstrap": "kafka.example.com:9093",
  "clientConfig": "~/secrets/kafka-read.properties",
  "binDir": "/opt/kafka/bin",
  "description": "production cluster, read only",
  "allow": ["topics --list", "topics --describe --topic *", "groups --list", "groups --describe --group *"]
}
```

- **Can do:** list topics and consumer groups, and describe one of each.
- **Allowed:** `ksproxy check kafka kafka-prod topics --describe --topic orders`
- **Refused:** `ksproxy check kafka kafka-prod topics --delete --topic orders`: `writes` is off, so every write flag is refused.
- **Safety:** the credentials stay in the client file, which ksproxy never reads. A rule that names an option that can carry a server or a file, such as `--consumer-property` or `--consumer.config`, with `*` after it lets the agent choose its value, also the server that the client talks to: write the value out in the rule. The Kafka ACLs of that user are the real boundary: allow it only Describe on topics and groups, and DescribeConfigs on topics, which `topics --describe` also reads.

**Read and write:** one topic may be created and one group reset.

```json
{
  "name": "kafka-ops",
  "bootstrap": "kafka.example.com:9093",
  "clientConfig": "~/secrets/kafka-ops.properties",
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
- **Refused:** `ksproxy check kafka kafka-ops topics --delete --topic orders`: a write flag needs a rule that names it.
- **Safety:** `"writes": true` only lets a rule allow a write; each write is still written out in a rule. Give the user ACLs for these two changes only.
