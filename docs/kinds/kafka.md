# The kafka kind

A `kafka` target is a Kafka cluster, reached with the Kafka command-line clients that you installed. The agent runs one client command with the `kafka_exec` tool, and the word for `ksproxy check` is `kafka`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

The Kafka command-line clients that you installed. ksproxy does not speak the Kafka protocol, and it does not produce or consume messages.

```json
{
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
```

`bootstrap` is one or more `host:port` joined by commas. `clientConfig` is a file of client settings (optional, absolute or after `~/`); ksproxy never reads or prints it, and local targets are refused access to it. `binDir` is the folder of the client programs (optional; the `PATH` of `ksproxy start` is used when it is left out). `writes` is `false` unless you write `true`.

- **Flag and label.** `ksproxy start --kafka a,b`. Label `kfk`.
- **Tool.** `kafka_exec { target, command, timeout_seconds? }`.
- **Words and rules.** The first word picks the program from a fixed table: `topics` is `kafka-topics`, `groups` is `kafka-consumer-groups`, `configs` is `kafka-configs`, `acls` is `kafka-acls`, `log-dirs` is `kafka-log-dirs`, `broker-api-versions` is `kafka-broker-api-versions`. At open, each client is looked up as the bare name and then with `.sh`, in `binDir` or on the `PATH`. ksproxy adds `--bootstrap-server` and, when set, `--command-config` itself. The command is plain words as for the `command` kind, and the words after the first are given to the program. Rules:
  - `topics --list` allows exactly that and refuses `topics --list --bootstrap-server x`.
  - `topics --describe --topic *` allows `topics --describe --topic orders`.
  - `regex(groups --describe --group (billing|search))` allows those two groups.
  - A `*` or `...` never matches a word that starts with `-`, so each flag is written into the rule. A flag that no rule writes is refused, unless the target has `review` and the model approves it (a write flag is never reviewed).
  - A regex rule may not use a lookaround (`(?=`, `(?!`, `(?<=` or `(?<!`); such a rule is an inventory error. A flag counts as allowed when the pattern holds it, and a flag written inside a lookaround would count too, so ksproxy could not tell which flags the rule allows. A flag inside a group that a quantifier allows zero times (`?`, `*`, `{0}`, `{0,n}`) does not count.
- **Fixed refusals** (none can be lifted by a rule or a reviewer):
  - a first word that is not in the table above;
  - an option that changes the server or the client settings: any option whose name starts with `bootstrap-server`, `bootstrap-controller`, `command-config`, `config-file`, `zookeeper`, `zk-tls-config-file`, `admin.config`, `consumer.config`, `producer.config`, `consumer-property`, `producer-property`, `command-property`, `add-config-file`, `delete-config-file`, `offsets-file`, `from-file`, `reassignment-json-file`, `path-to-json-file`, `truststore` or `keystore`, and any other option whose name holds `file`, `config` or `propert`, except `entity-type`, `entity-name`, `entity-default`, `describe`, `all` and the write flags;
  - a word, or the value after `=` in a word, that points at a file: it holds a `/` and starts with `/`, `~` or `.`, or has a `..` part (a name after `--topic`, `--group`, `--entity-name` or `--principal` may hold a `/`);
  - a word that starts with `@`, which Kafka tools read as an argument file;
  - a write flag, unless `writes` is `true` and a rule matches the command: `--create`, `--delete`, `--alter`, `--add`, `--remove`, `--add-config`, `--delete-config`, `--reset-offsets`, `--delete-offsets`, `--execute`, `--partitions`, `--replication-factor`, `--replica-assignment`, `--force`, `--delete-records`, `--to-earliest`, `--to-latest`, `--to-offset`, `--to-datetime`, `--to-current`, `--shift-by`, `--by-duration`. An abbreviation of one of them, two characters or more after the dashes (`--del`, `--partit`), counts as that write flag. A command with a write flag that no rule matches is refused and is not sent to the reviewer;
  - a first word whose client program was not found when the target opened.
- **Never reviewed.** The refusals above, and a command with a write flag that no rule matches.
- **Installed on the machine.** The Kafka client programs you want to use. The target is skipped when none is found or when `clientConfig` is not an existing regular file, and a note is logged for each client that is missing.
- **Limits.** The same as for the `command` kind: an empty private folder, a small environment (no secret reaches the program, because the client configuration is passed as a file path), a stop when one stream grows past the output limit (256 KiB by default) plus a margin of 32 KiB (more when a secret of the target has more than 128 characters: 8 KiB more less 1 KiB for each 1024 characters of the longest one), and a stop at the time limit. The environment is only `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR`: `JAVA_HOME`, `KAFKA_OPTS` and `KAFKA_HEAP_OPTS` are not passed, so `java` must be found on the `PATH` of `ksproxy start`.

## Examples

The Kafka command-line clients that you installed. The first word picks the client (`topics`, `groups`, `configs`, `acls`, `log-dirs`, `broker-api-versions`), and ksproxy adds the server address and your client file. A `*` never matches a flag, so each flag is written into a rule.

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
- **Safety:** the credentials stay in the client file, which ksproxy never reads. The Kafka ACLs of that user are the real boundary: allow it only Describe on topics and groups, and DescribeConfigs on topics, which `topics --describe` also reads.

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
