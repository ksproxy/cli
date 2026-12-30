# The inventory and allowlist rules: exact reference

The fields that every kind shares, every rule token, `block`, and how to test a rule. The README has the short version. The fields of one kind, and the Kubernetes command gate, are on the page of that kind. A read-only and a read-and-write example of each kind: [EXAMPLES.md](EXAMPLES.md).

**Contents**

- [Where the inventory lives](#where-the-inventory-lives)
- [The fields](#the-fields)
- [The state folder and the programs ksproxy runs](#the-state-folder-and-the-programs-ksproxy-runs)
- [Rule tokens](#rule-tokens)
- [Regex rules](#regex-rules)
- [What a rule opens](#what-a-rule-opens)
- [Block rules](#block-rules)
- [How commands arrive](#how-commands-arrive)
- [Testing a rule](#testing-a-rule)

## Where the inventory lives

- **The file.** `inventory.json` lives in `$KSPROXY_CONFIG_DIR`, else `$XDG_CONFIG_HOME/ksproxy`, else `~/.config/ksproxy`.
- **A project.** Its file has the same format and lives in the `projects` folder there, as `projects/NAME.json` ([PROJECTS.md](PROJECTS.md)).
- **A mistake** is an error that names the entry and the field.

> [!IMPORTANT]
> Unknown keys anywhere are errors, so a typo cannot silently drop a restriction.

```json
{
  "targets": {
    "ssh": [
      {
        "name": "web1",
        "host": "web1.example.com",
        "description": "production web box",
        "allow": ["df -h", "systemctl status *", "journalctl -u myapp ..."]
      }
    ],
    "kubernetes": [
      {
        "name": "lab",
        "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/lab-agent.yaml" } },
        "proxyPort": 8001,
        "tunnel": { "host": "bastion.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" },
        "manifestRoots": ["~/projects/lab/manifests"],
        "description": "lab cluster",
        "allow": ["get ...", "describe ...", "logs ...", "rollout status ...", "apply -f *"]
      }
    ],
    "local": [
      {
        "name": "infra",
        "cwd": "~/projects/infra",
        "description": "terraform repo",
        "allow": ["git status", "git log --oneline -n * ...", "terraform plan", "ls -l ..."]
      }
    ]
  }
}
```

A typo in a key, such as `"blok"` for `"block"`, stops `ksproxy check` with exit code 2:

```
ssh "web1": unknown field "blok"
```

A key that is written twice in any object of the file is refused too, with the key and the place of the second:

```
"allow" is written twice, again at line L, column C; keep one
```

At the top level and directly in `targets`, `portforwards` and `kinds`, the text ends in `; put both into one`.

## The fields

| Field | Rule |
|---|---|
| top level | An object with optional `targets`, `kinds` ([kinds of your own](kinds/own.md)), `reviewers`, `extraCaFiles` ([SERVICES.md](SERVICES.md#trusting-a-proxys-ca)), `portforwards` ([TUNNELS.md](PORTFORWARDS.md#in-short)) and `secrets` (a command for an old field only, [SECRETS.md](SECRETS.md#a-secret-from-a-command)). No key may stand twice in any object of the file (above). |
| `targets` | An object with optional `ssh`, `kubernetes`, `local`, the service-kind arrays ([SERVICES.md](SERVICES.md)), `mcp` ([kinds/mcp.md](kinds/mcp.md)) and one array for each kind of `kinds` ([kinds/own.md](kinds/own.md)). |
| `reviewers`, `review` | Optional. Model review of commands no rule matches: [MODEL-REVIEW.md](MODEL-REVIEW.md). |
| `name` | `^[a-z0-9][a-z0-9-]{0,30}$`, used once in one inventory file, whatever the kind. A second target with an earlier name (order of the kinds, then of the file) is refused. So is a port forward with the name of a target, or of another port forward. Two inventory files may use the same name. |
| `credentials` | Optional. Where each secret of the entry comes from, never the value. The keys of each kind: [SECRETS.md](SECRETS.md#the-keys-of-each-kind). |
| `description` | Optional. A string shown in the selection list and to the agent. |
| `maxOutputKiB` | Optional, any kind. The limit of each of the two output streams of a call, in KiB: an integer from 256 to 4096. Default 256. It only raises the limit; the agent cannot ask for more. `list_targets` and `AGENT.md` show it when it is not 256. |
| `fileRoots` | Optional, any kind. A list of absolute or `~/` folders that a command may read data files from; `~/` is expanded, and an empty list is valid. Only kubectl `create configmap` with `--from-file` reads from it ([the command gate](kinds/kubernetes.md#the-kubernetes-command-gate)). On other kinds the key is checked and nothing reads it. It is not `manifestRoots`: `fileRoots` never opens `-f`, and `manifestRoots` never opens `--from-file`. |
| `allow` | An array of rule strings, or `"any"`. Missing means an empty list, which refuses everything; `start` warns for each selected target with an empty list. `"any"` is an error for `local`, `command`, `postgres`, `mysql`, `oracle`, `cassandra`, `sqlite`, `mongodb`, `kafka`, `mcp` and `mssql` targets, and for ssh targets with `jumps` or `init`; on ssh it sends the command as written. |
| `block` | Optional. An array of rules, written like `allow`. A command that one of them matches is refused, whatever `allow` holds. `"any"`, or anything that is not an array, is an error. See [Block rules](#block-rules). |

The fields of one kind are on its page: [ssh](kinds/ssh.md#the-fields), [kubernetes](kinds/kubernetes.md#the-fields), [local](kinds/local.md#the-fields), [mcp](kinds/mcp.md#set-it-up), and the service kinds listed in [SERVICES.md](SERVICES.md).

Example: a target that may return up to 1 MiB of output per stream.

```json
{
  "name": "data1",
  "host": "data1.example.com",
  "maxOutputKiB": 1024,
  "fileRoots": ["~/data"],
  "allow": ["df -h"]
}
```

<details>
<summary>The texts of the name refusals, and when the empty-list warning is printed</summary>

- A second target of the same name: `postgres "web1": name: duplicate name: "ssh" already has a target of this name`.
- A port forward with the name of a target: `portforwards.kubernetes "k8s-dev": name: duplicate name: "kubernetes" already has a target of this name`. A second port forward of the same name, also in the other list, is refused the same way.
- **A cut stream** says about how much was cut in a line right after the exit code. A stream of an ssh, kubectl or local command, which is read to its end, also shows its last 16 KiB within the limit. The service kinds: [SERVICES.md](SERVICES.md#what-every-service-kind-has-in-common).
- **The empty-list warning** of `start` is printed before the target is opened, even if the target is then skipped.

</details>

## The state folder and the programs ksproxy runs

- **State folder.** `~/.ksproxy` (override: `KSPROXY_STATE_DIR`). Directories are created 0700 and files 0600. What is in it: [SESSION-AND-LOG.md](SESSION-AND-LOG.md).
- **Programs.** `ssh` and `kubectl` are found on `PATH`. `KSPROXY_SSH` and `KSPROXY_KUBECTL` override them with absolute paths. `ksproxy start` uses these two to connect, and the agent's `ksproxy mcp` starts them for each call. So set them for both: in the shell of `start`, and in the `env` of the agent's MCP settings. `KSPROXY_PSQL`, `KSPROXY_MYSQL`, `KSPROXY_CQLSH`, `KSPROXY_SQLITE3` and `KSPROXY_MONGOSH` do the same for the database clients. `KSPROXY_SECURITY` and `KSPROXY_SECRET_TOOL` do it for the keychain programs of the store ([SECRETS.md](SECRETS.md#how-the-store-is-unlocked)).

> [!IMPORTANT]
> **Keep the state path short.** Unix socket paths are limited in length. `start` fails with a clear message if one would exceed 100 bytes, or 83 bytes for the socket of an ssh connection or a cluster tunnel, because ssh first creates that socket under a name 17 bytes longer.

Example: another state folder and another `ssh`, for one call.

```
$ KSPROXY_STATE_DIR=/tmp/ksproxy-state KSPROXY_SSH=/usr/bin/ssh ksproxy check ssh web1 df -h
ALLOWED by rule: df -h
```

## Rule tokens

A rule is whitespace-separated tokens, matched against the arguments of the command.

> [!IMPORTANT]
> **Rules match words, not meaning.** A rule never reads what a program does with a word. The rights of the login or the account are the real boundary.

| Token | Matches |
|---|---|
| a literal | an argument equal to it |
| `*` | exactly one argument that does not start with `-` (in a `postgres`, `mysql`, `oracle`, `cassandra` or `mssql` rule: one value, a number such as `-1` or `1.5` or one string in single quotes, never a name; for a local rule, see [kinds/local.md](kinds/local.md#rule-tokens)) |
| `...` | zero or more arguments of any shape; only legal as the last token (in a local, `command` or `kafka` rule: never a word that starts with `-`; for a local rule, see also [kinds/local.md](kinds/local.md#rule-tokens)) |
| `\*` | only the argument `*`, a literal star |
| `regex(...)`, as the whole rule | the whole command matches the pattern |

- **Errors.** An empty rule, or `...` anywhere but last, is an inventory error.
- **JSON.** In the inventory file a backslash is written twice: `"echo \\*"`, `"regex(\\./run\\.sh)"`.
- **Service kinds.** The words are those of a request, a SQL statement, a Redis command and so on ([SERVICES.md](SERVICES.md)).

The rules of `web1` (the first example) and of these two targets, and what `ksproxy check` says to them:

```json
[
  {
    "name": "web2",
    "host": "web2.example.com",
    "allow": ["regex(systemctl status (nginx|redis))", "regex(find /srv/app \\S+)"]
  },
  {
    "name": "web3",
    "host": "web3.example.com",
    "allow": ["echo \\*"]
  }
]
```

```
$ ksproxy check ssh web1 df -h
ALLOWED by rule: df -h
$ ksproxy check ssh web1 df -h /
DENIED: not on the allowlist for this target. Allowed: df -h; systemctl status *; journalctl -u myapp ...
$ ksproxy check ssh web1 systemctl status nginx
ALLOWED by rule: systemctl status *
$ ksproxy check ssh web1 systemctl status --all
DENIED: not on the allowlist for this target. Allowed: df -h; systemctl status *; journalctl -u myapp ...
$ ksproxy check ssh web1 journalctl -u myapp
ALLOWED by rule: journalctl -u myapp ...
$ ksproxy check ssh web3 echo '*'
ALLOWED by rule: echo \*
$ ksproxy check ssh web3 echo x
DENIED: not on the allowlist for this target. Allowed: echo \*
$ ksproxy check ssh web2 systemctl status redis
ALLOWED by rule: regex(systemctl status (nginx|redis))
```

Each line is one token: a literal, `*` (one word, never a flag), `...` (the rest, also nothing), `\*` (a star that stays a star) and `regex(...)`.

<details>
<summary>The inventory errors of a bad rule, and a Kubernetes example</summary>

On a Kubernetes target (`lab` above), `apply -f *` allows one path, which must also sit inside `manifestRoots`:

```
$ ksproxy check kube lab apply -f ~/projects/lab/manifests/app.yaml
ALLOWED by rule: apply -f *
$ ksproxy check kube lab apply -f /etc/passwd
DENIED: -f path is outside the configured manifestRoots
```

The inventory errors, with `"allow": [RULE]` and `ksproxy check ssh web1 df`:

| Rule | Output |
|---|---|
| `... x` | `ssh "web1": allow[0]: "..." must be the last word of the rule: ... x` |
| an empty string | `ssh "web1": allow[0]: rule is empty` |
| `ls regex(a)` | `ssh "web1": allow[0]: regex(...) must be the whole rule` |
| `regex()` | `ssh "web1": allow[0]: the regex pattern is empty` |
| `regex((a)` | `ssh "web1": allow[0]: regex does not compile: Invalid regular expression: /(a/: Unterminated group` |
| `regex((?i:df))`, on Node.js 24 | `ssh "web1": allow[0]: Node.js v24.24.0 can miss a match of a group with the flag i, such as (?i:drop): use Node.js 26 or the ksproxy program file, or write both letters, such as [Dd][Rr][Oo][Pp]` |

</details>

## Regex rules

- **How it matches.** The pattern is tried on the words of the command joined by single spaces, and must match all of it, with or without `^` and `$`. It has no flags. It is not tried on a command longer than 1000 characters. Kubernetes arguments may hold spaces; they are still joined by single spaces.
- **Words or one regex, never both.** `regex(` inside a word rule is an inventory error. So is an empty pattern or one that does not compile.
- **Any letter case.** Write both letters: `[Dd][Rr][Oo][Pp]`. The short form `(?i:drop)` needs Node.js 26 or the [program file](INSTALL.md). Node.js 24 and 25 can match such a group wrongly, so there it is an inventory error, in `allow` and in `block`.
- **Fixed checks first.** The checks of shape and the limits run first, and no rule allows what they refuse. A closed thing is let through only where a rule names it: [What a rule opens](#what-a-rule-opens).
- **Limits.** Every match stops after 100 ms: a slower match counts as no match, and the refusal says which rule took too long. A local target has limits of its own: [kinds/local.md](kinds/local.md#regex-rules).
- **Slow patterns,** such as `(a+)+` or `.*.*`, get a warning from `ksproxy start` and `ksproxy check`. The rule still works.

> [!WARNING]
> **A regex can match an option.** A regex rule matches what its pattern says, unlike `*`, which never matches an option. `\S+` and `.*` also match `-delete`. Write `[^-\s]\S*` for "one word that is not an option".

```json
{ "name": "web5", "host": "web5.example.com", "allow": ["regex(find /srv/app [^-\\s]\\S*)"] }
```

`web2` above has `regex(find /srv/app \S+)`; `web5` has the safer one.

```
$ ksproxy check ssh web2 find /srv/app -delete
ALLOWED by rule: regex(find /srv/app \S+)
$ ksproxy check ssh web5 find /srv/app -delete
DENIED: not on the allowlist for this target. Allowed: regex(find /srv/app [^-\s]\S*)
$ ksproxy check ssh web5 find /srv/app logs
ALLOWED by rule: regex(find /srv/app [^-\s]\S*)
```

> [!IMPORTANT]
> **On `command` and `kafka` targets it is the other way round.** A regex rule allows a word that starts with `-` only when the rule names it or the pattern writes that flag whole, so `\S+` alone never matches `-x` there. A Kafka write flag must be named.

<details>
<summary>Flag examples for command and kafka, and the slow-pattern warning</summary>

- `regex(r --a .*)` allows `r --a --a`, as the pattern writes `--a` whole.
- `regex(r( --a)? .*)` allows `r --a x`, as the group that the match used names `--a`.
- `regex(r \S+)` does not allow `r -x`: only a wildcard took the flag.

**What is slow:** a backreference, a repeat around a group that holds a repeat or `|` such as `(a+)+`, or two repeats in a row that can match the same character such as `.*.*` or `\S*\S*`. The warning is `allow[N]: this pattern can be very slow on some inputs`. For a target with `"allow": ["regex((a+)+b)"]`:

```json
{ "name": "web6", "host": "web6.example.com", "allow": ["regex((a+)+b)"] }
```

```
$ ksproxy check ssh web6 df -h
WARN ssh "web6": allow[0]: this pattern can be very slow on some inputs
DENIED: not on the allowlist for this target. Allowed: regex((a+)+b)
```

</details>

## What a rule opens

Some kinds keep things closed by default: a verb, a command, an option, a resource, a statement, a method, a path segment or a body key. A word that you write in a rule opens such a thing. A wildcard does not. The page of each kind lists what it keeps closed.

> [!IMPORTANT]
> **A wildcard opens nothing.** An argument that `*` or `...` took is not named. Neither is a part of a regex such as `\S+` or `.*`, a word inside a lookaround, or a word that only a wildcard of the matching way could take. Such an argument is judged as without the rule, so a command in which no word is named is never allowed where it was refused before. `"allow": "any"` names no word either, and a command refused because no rule names a closed thing is never sent to the reviewer of `review`.

- **A word you write opens it.** A word rule names its literal words (`\*` names the argument `*`). A `regex(...)` rule names a word when the place of the pattern that spells it is what matched it, outside a character class and standing alone: a space or an end of the pattern on each side.
- **A named word passes the closed lists of its kind.** A check of several words, such as a kubectl verb and the word after it (`create token`), needs one way of matching that names every one. A rule that leaves a closed thing unnamed does not allow the command; a later rule may.
- **Second locks open to match, and no further.** Where ksproxy also locks the program it runs, the lock is lifted only for what the rules name, and stays for everything else: the reject list of `kubectl proxy`, `-safe` of `sqlite3` and `--local-infile` of `mysql` (in full: first fold).
- **A rule that names nothing still matches,** and a command that the checks of the kind do not refuse is allowed. A rule too long or too open to name its words names nothing, and the refusal says so (numbers: last fold).

> [!IMPORTANT]
> **A few things stay closed whatever the rules say.** The checks of shape of each kind's reader, and a short list on some kinds, each with its reason on the page of the kind: for example the verb `config` and the flags `--kubeconfig`, `--context` and `--server` of kubectl, `--bootstrap-server` and `--command-config` of Kafka, `SYNC` and `PSYNC` of Redis, `DELETE /` of Elasticsearch, and the method `CONNECT` of the http kinds.
>
> **Your own fields still decide.** A field of the target, such as `readOnly`, `writes`, `joins`, `manifestRoots`, `fileRoots`, `paths`, `protect` or `programs`, decides what it covers, whatever the rules name. So do the limits of size, time and output, and the checks of shape, such as no control character.

Example: three Kubernetes targets, and `get secrets`.

```json
[
  { "name": "dev1", "credentials": { "kubeconfig": { "from": "file", "key": "~/dev1.yaml" } }, "proxyPort": 8003, "allow": ["get ..."] },
  { "name": "dev2", "credentials": { "kubeconfig": { "from": "file", "key": "~/dev2.yaml" } }, "proxyPort": 8004, "allow": ["get ...", "get secrets ..."] },
  { "name": "dev3", "credentials": { "kubeconfig": { "from": "file", "key": "~/dev3.yaml" } }, "proxyPort": 8005, "allow": ["regex(get (pods|secrets) -n \\S+)"] }
]
```

```
$ ksproxy check kube dev1 get secrets
DENIED: a secret resource is refused here: no rule of this target names it
$ ksproxy check kube dev2 get secrets -n shop
ALLOWED by rule: get secrets ...
$ ksproxy check kube dev3 get secrets -n shop
ALLOWED by rule: regex(get (pods|secrets) -n \S+)
$ ksproxy check kube dev3 get secrets
DENIED: a secret resource is refused here: no rule of this target names it
$ ksproxy check kube dev1 exec web -- ls
DENIED: the "exec" command is refused here: no rule of this target names it
```

`dev1` refuses `secrets`, which `get ...` only takes as a wildcard. `dev2` writes it. In `dev3` the pattern spells `secrets`, but `shop` is only taken by `\S+`.

A rule that a field stops gets a warning from `ksproxy start` and `ksproxy check`: `allow[N]: this rule never allows anything: NEEDS`, where NEEDS names the field to set, such as `set "readOnly": false on the target`. Try a new rule with `ksproxy check`.

<details>
<summary>How a regex names a word: the exact rules and examples</summary>

A rule **names** a word when the naming test proves it, by running the pattern. On `command` and `kafka` targets a flag also passes when it is **written whole** in the pattern, an older test of the text alone, described on the pages of those kinds. A Kafka write flag must be named.

- **Spelling a word.** A word is spelled as it is or with its regex characters escaped (`logs\.old` spells `logs.old`; a `+`, `$`, `|` or a word of dots only such as `..` must be escaped), outside a character class. Examples: `regex(get (pods|secrets) -n \S+)` names `get`, `secrets` and `-n` in `get secrets -n shop`, but not `shop`; in `regex(ls .*)` the second `ls` of `ls ls` is not named; `regex(report .*|report --list)` names `--list` in `report --list`, since its second alternative spells it; `regex(get secrets( -n \S+)?)` names `secrets` in `get secrets`.
- **Standing alone.** The brackets of a group and `|` are looked past, whatever way the match takes through them. Write a plain space between the words: a space that may be missing, such as ` ?`, ` *` or ` {0,1}`, counts as nothing, so what comes after it must be an edge itself: `regex(FLUSHDB ?.*)` does not name `FLUSHDB`, while `regex(FLUSHDB +.*)` and `regex(CONFIG GET requirepass ?)` do; `\s`, `\x20`, `[ ]` and an escaped space are no edge either. A word that touches an open part is not named: `regex(.*FLUSHDB.*)`, `regex(EVAL\S* .*)` and `regex(cat (\.env)\S*)` do not name `FLUSHDB`, `EVAL` or `.env`. A word followed by `?`, `*`, `+` or `{` is not named: `regex(echo \;? \S+)` does not name `;` in `echo ; x`, and `regex(echo (\;)? \S+)` does. When ksproxy cannot tell, as in a group that may repeat with an empty alternative, the word is not named.
- **Ways.** Each top-level alternative of a pattern is a way of its own. Two alternatives that each spell one of the words do not add up: `regex(\S+ /logs-old|DELETE \S+)` names `/logs-old` in `DELETE /logs-old`, or `DELETE`, but not both at once. Write the words in one alternative, `regex(DELETE /logs-old|\S+ \S+)`, or as two rules. A wildcard in another alternative does not stop a word: `regex(get secrets|get [^ ]+)` names `secrets` in `get secrets`. A wildcard in the same alternative that could take the word does: `regex(report [^a]+( --force)?)` does not name `--force`.
- **Checks of several words.** The method and the index of an Elasticsearch `DELETE`, a kubectl verb and the word after it (`create token`), `CONFIG` and `SET` on Redis, a SQL verb and the word of its object (`create extension`), a Kafka option and its value. The refusal of the first rule that matched is never sent to the reviewer.
- **The locks, in full.** The reject list of `kubectl proxy` drops the path of `exec`, secrets and the other paths only when a rule of that cluster names the verb or the resource ([kinds/kubernetes.md](kinds/kubernetes.md#the-kubernetes-command-gate)). `sqlite3` runs without `-safe` only for a call whose rule passed one of the lists of [kinds/sqlite.md](kinds/sqlite.md). The `mysql` client runs with `--local-infile=1` only for a call whose rule passed `LOAD DATA` with the word `local` ([kinds/mysql.md](kinds/mysql.md)).
- **Patterns that name nothing:** one with a lookaround, `\b`, `\B`, a backreference (`\1`, `\k<name>`) or a group whose flags turn on `m`, such as `(?m:`, and any pattern on a command with a newline in an argument.
- **Other warnings of a rule that never allows.** A word rule that can never allow anything for another reason gets the same line with that reason, such as `write the value of "--zookeeper" in the rule` (Kafka), `ksproxy could not read the answer to SYNC` (Redis) or the refusal text of the kubectl gate. A regex rule gets it only where ksproxy can tell from the pattern; another regex rule that never allows anything loads without a warning, and its commands are refused at the call.

</details>

<details>
<summary>The size and time limits of the naming, with every number</summary>

- **The count.** All the naming of one decision, every rule together, has a count of 60,000, worked out from the patterns and the command alone, before any run, and never timed. A run of the naming counts the characters of its pattern and command, and the work it may do: ksproxy bounds from the text of the pattern and of the command how many ways a backtracking run can try, and counts each way as a read of the pattern and the command again. The bound is built to be high rather than low: every part of a pattern is counted as costly unless ksproxy can prove it cheap, such as `\S+` before a space, which can end in only one place, or `(pods|secrets)`, whose alternatives begin differently; repeats that share a word multiply, whatever groups wrap them, and a pattern part it does not read counts as too much, as does a pattern with groups nested more than 199 levels deep (the naming adds one level of its own, and its limit is 200) or one too large to bound in a few hundred thousand steps: such a rule names no word, so the checks of the kind decide as if it named nothing. Alternatives nested inside alternatives that begin alike count as too open quickly: `regex(r (?:x|(?:x|(?:x|y))))` nested about 7 deep names nothing. Each call of the naming, which makes many runs, counts 1000 more. In one alternative 38 short words spelled out fit, such as `w0` to `w37`, or `r -w1` to `r ... -w34`.
- **When it does not fit.** A rule whose naming does not fit names nothing, at once and without any run, and a refusal says the rule is too long or too open to name its words; later rules of the list still name with what is left of the count. Since the count decides, an idle and a busy machine decide the same.
- **The time net.** A time limit stays behind the bound as a last net: 100 ms for each match of a rule, and 1000 ms for the naming of one decision. When the naming meets it, the rule being named and every later rule of the decision name nothing, and a refusal says the naming took too long. The bound is built to stop a pattern that would meet that limit before any run; this is not proved for every pattern. In the tests, a whole decision at the largest commands its rules fit took from about 30 to 130 ms on a busy machine, matching and the checks of the kind included, well under the 1000 ms of the guard.
- **What it means for a long rule.** How many words fit depends on the shape of the rule, the length of each part, what else the rule writes, and which alternative matches: a later alternative fits a little less than the first. The figures are round, and hold for every alternative in the tests: `regex(r (?:-f0|-f1|...))` names its flags with about 800 alternatives; `regex(ping -c 1 (?:web0\.example\.com|web1\.example\.com|...))` names its words with about 120 host names; groups nested 199 deep still name, and 200 deep name nothing; alternatives inside alternatives that begin alike, such as `regex(r (?:x|(?:x|(?:x|y))))`, name nothing from about 7 levels. So a rule of 1,000 such alternatives or host names names nothing. When such a rule matched and the command is refused, the reason keeps the reason of the kind and says that the rule was too long or too open, but the short text that the log shows is `regex rule too long`, not the short text of the kind, such as `character ";" not allowed`.
- **Cut a long list into several rules.** Each rule is named only when it matches, so ten rules of 100 host names each name the host of the one rule that matches.
- **Write the naming rule first.** A rule fits less when an earlier rule of the list matched the same command and used part of the count, so put the rule that writes the words before a wide rule such as `regex(r .*)`, and keep it short.
- **A Kafka write flag must be named.** A write flag of a `kafka` target, such as `--delete`, must be named by the rule, so a regex rule too long or too open to name its words refuses it: `regex(topics --delete --topic (?:web0\.example\.com|...))` allows `--delete` with about 120 host names, and not with many more. A flag of a `command` target, and a Kafka flag that is not a write flag, still pass when the pattern writes them whole.

</details>

## Block rules

`block` is the other half of `allow`: your own list of what must never run on a target, also when `allow` is wide or is `"any"`.

> [!WARNING]
> **`block` is only as strong as `allow` is narrow.** The main guard is a narrow `allow`, and `block` takes away from it. A block rule is a list of words. It does not look inside a word, a script, a shell line, a request body or a document. With a wide `allow`, the same thing can often be reached in a form the block rule does not see: on Kubernetes, for example, `get secret` or `get secret/db` instead of `get secrets`. The page of each kind lists the forms that its block rules do not see, and [SECURITY.md](../SECURITY.md#block-rules) sums them up.

```json
{
  "name": "shop",
  "credentials": { "kubeconfig": { "from": "file", "key": "~/shop.yaml" } },
  "proxyPort": 8002,
  "allow": ["get ...", "logs ...", "rollout restart deployment *"],
  "block": ["get secrets ...", "regex(.*kube-system.*)"]
}
```

The agent may run any `get` and any `logs`, but no command that starts with `get secrets`, and no command with `kube-system` in its words.

```
$ ksproxy check kube shop get pods -n shop
ALLOWED by rule: get ...
$ ksproxy check kube shop get secrets -n shop
DENIED: refused for this target by the rule block[0]: get secrets ...
$ ksproxy check kube shop logs deploy/web -n kube-system
DENIED: refused for this target by the rule block[1]: regex(.*kube-system.*)
```

To block a word wherever it stands among the words, write `regex(.*WORD.*)`, as above. That still does not see a word written another way.

- **Block wins.** A command that a block rule matches is refused, whatever `allow` holds: a rule that matches it, a rule that names a closed word, `"allow": "any"`, and a target with `review`. The refusal is `refused for this target by the rule block[N]: RULE`, with the short reason `blocked`. N counts from 0.
- **Never sent to a reviewer.** A blocked command is never sent to the reviewer of `review`, so a reviewer can never approve it.
- **The same words as `allow`.** A block rule sees the words that an `allow` rule of that kind sees, and matches them the same way. It names nothing; it only refuses. On an `mcp` target a rule is a tool name or a tool with arguments ([kinds/mcp.md](kinds/mcp.md#block-rules)).
- **A pattern sees the form of its kind.** A `regex(...)` block rule sees the command as the reader of its kind gives it, such as SQL in lower case and the Redis command name in capitals (every kind: first fold).
- **`*` stops at flags.** On most kinds `*` is one word that does not start with `-`, so `delete namespace *` does not block `delete namespace --all`. End the rule with `...` to block what follows. Other kinds differ: see the fold.
- **`...` on kafka and command** is the rest of the words, flags too, so `topics --delete ...` blocks `topics --delete --topic logs-old`. In `allow` there, `...` never takes a word that starts with `-`.
- **It only takes away.** Without `block`, or with `[]`, every decision is as before. A command is either refused with the block text, or decided as without the list.

> [!NOTE]
> A `regex(...)` block rule that is slow, too long to try, or cannot be tried counts as **matching**, so the command is refused. This only blocks more.
>
> On ssh, a command typed with double spaces can be over 1000 characters and still not be blocked, since a pattern sees the words joined by single spaces.

<details>
<summary>What a block rule sees, kind by kind, and the other details</summary>

- **`*` on other kinds.** On postgres, mysql, oracle, cassandra, mssql and sqlite `*` is one value, such as `42`, `-1` or a quoted string. On an `mcp` target the value `"*"` is any value. On the http kinds no word starts with `-`.
- **When it runs.** The command is read into its words first, with the checks of shape and their texts. Then the block list. Then everything else. So a blocked command gets the block text, not another one.
- **No ending.** On the kinds whose `allow` rules take an ending (`+body`, `+query:NAME`, `+key:NAME`), a block rule with an ending is an error: it blocks the request whatever comes with it.
- **The agent is told.** `list_targets` gives the `block` list of a target when it is not empty, and the session file records it, so the proxy decides with the same list. The notes for the agent hold `- Block rules: RULE; RULE (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)`.
- **Warnings.** `ksproxy start` and `ksproxy check` warn for a slow block pattern, for a block rule that never blocks or blocks less than it seems, and for an `allow` rule that a block rule makes useless. The texts are in the last fold.

A `regex(...)` block rule sees the command as the reader of its kind gives it:

- SQL in lower case outside quotes: [postgres](kinds/postgres.md#block-rules), [mysql](kinds/mysql.md#block-rules), [sqlite](kinds/sqlite.md#block-rules), [oracle](kinds/oracle.md#block-rules), [cassandra](kinds/cassandra.md#block-rules), [mssql](kinds/mssql.md#block-rules).
- The Redis command name and subcommand in capitals: [redis](kinds/redis.md#block-rules).
- The method in capitals and one word per path segment with its `/`: [http](kinds/http.md#block-rules), [elasticsearch](kinds/elasticsearch.md#block-rules), [rabbitmq](kinds/rabbitmq.md#block-rules).
- For ssh and command, the words joined by single spaces, whatever spaces and tabs the command had between them: [ssh](kinds/ssh.md#block-rules), [command](kinds/command.md#block-rules).

</details>

<details>
<summary>What counts as matching: the three cases and their texts</summary>

The three cases of the note above:

- **A slow pattern.** A pattern that takes longer than 100 ms on a command: `refused for this target: the rule block[N] "RULE" timed out after 100 milliseconds on this command, so it counts as matching`. For `allow` a slow rule counts as not matching, so both sides refuse.
- **A long command.** A command whose words, joined by single spaces, are longer than 1000 characters, because a pattern is not tried on a longer one: `refused for this target: the command is longer than 1000 characters, so the rule block[N] "RULE" counts as matching`. On the http kinds the words end with ` +body` when there is a body. On an `mcp` target it is an argument longer than 1000 characters that the rule names with a pattern. A word rule is tried on a command of any length. On ssh a command may hold 4096 bytes, so words joined over 1000 characters are refused by every `regex(...)` block rule; a command typed with double spaces can be over 1000 characters and not be blocked, since the words are joined by single spaces.
- **A rule that cannot be tried.** `refused for this target: the rule block[N] "RULE" cannot be tried, so it counts as matching`. You see it only when `ksproxy start` and the agent's `ksproxy mcp` run on different Node.js versions, and the older one refuses a rule with `(?i:...)` ([Regex rules](#regex-rules)). Use the same Node.js for both.

In a `regex(...)` block rule a dot also matches a line break, so `regex(.*WORD.*)` sees WORD in a word that holds one. In an `allow` rule it does not.

</details>

<details>
<summary>The warnings of a block list, word for word</summary>

- **A slow block pattern:** `block[N]: this pattern can be very slow on some inputs`.
- **A block rule that surely never blocks, or blocks less than it seems,** on the kinds whose page lists such a warning, for example a pattern in small letters on redis, or with capitals on the SQL kinds.
- **An `allow` rule that a block rule makes useless:** `allow[N]: this rule never allows anything: block[M] refuses every command it matches` (`every call` on mcp). It comes only when ksproxy is sure: for two rules with the same text, but a `regex(...)` rule with a negative look-around (`(?!` or `(?<!`), where the dot of the block rule can make it match less; or a word rule that matches every command the `allow` rule matches. When it is not sure, there is no warning.
- **Word kinds ssh, command and kafka.** A word rule with a control character in a word never blocks, because such a command is refused before the block list: `block[N]: this rule never refuses anything: it holds a control character, and a command with a control character is refused`.
- **A `regex(...)` rule that surely never matches** gets a warning, where every match must write something that no command holds. After `block[N]: `:
  - `this pattern starts with a space, which never matches: the words of a command never start with a space`
  - `... ends with a space, which never matches: the words of a command never end with a space`
  - `... writes two spaces in a row, which never match: the words of a command are joined by single spaces`
  - `... writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces`
  - `... writes a line break, which never matches: the words of a command hold no line break`

  Each ends with ` (a command whose words joined are over 1000 characters is refused by every regex rule anyway)`. A pattern that may match, for example one with a `|` at the top, an optional part or a class, gets no warning.

Example: a target whose `allow` holds `regex((a+)+b)`, whose block list holds the same slow pattern and `df -h`, and `ksproxy check ssh web7 df -h`:

```json
{
  "name": "web7",
  "host": "web7.example.com",
  "allow": ["df -h", "regex((a+)+b)"],
  "block": ["regex((a+)+b)", "df -h"]
}
```

```
$ ksproxy check ssh web7 df -h
WARN ssh "web7": block[0]: this pattern can be very slow on some inputs
WARN ssh "web7": allow[1]: this pattern can be very slow on some inputs
WARN ssh "web7": allow[0]: this rule never allows anything: block[1] refuses every command it matches
WARN ssh "web7": allow[1]: this rule never allows anything: block[0] refuses every command it matches
DENIED: refused for this target by the rule block[1]: df -h
```

</details>

## How commands arrive

How ssh commands, Kubernetes arguments and local commands arrive is on the page of each kind: [ssh](kinds/ssh.md#how-commands-arrive), [kubernetes](kinds/kubernetes.md#how-commands-arrive), [local](kinds/local.md#how-commands-arrive).

- **A refusal names the target and lists its rules,** so the agent can adapt.

## Testing a rule

`ksproxy check` says whether a call would be allowed, without opening anything.

```
$ ksproxy check ssh web1 systemctl status nginx
ALLOWED by rule: systemctl status *
$ ksproxy check ssh web1 uptime
DENIED: not on the allowlist for this target. Allowed: df -h; systemctl status *; journalctl -u myapp ...
$ ksproxy check kube lab get secrets
DENIED: a secret resource is refused here: no rule of this target names it
$ ksproxy check local infra git status
ALLOWED by rule: git status
```

| Exit code | Meaning |
|---|---|
| 0 | allowed |
| 1 | refused |
| 2 | a usage or inventory problem |

- **A reviewed target.** For a command that no rule matches, `check` prints `NOT ON THE ALLOWLIST: a running session asks reviewer "<name>"` and exits 1. It never calls a model.
- **The kind word.** `ssh`, `kube`, `local` and so on. For the service kinds, the words of the call and the flag of each kind are on the page of the kind ([SERVICES.md](SERVICES.md)); for `mcp`, see [kinds/mcp.md](kinds/mcp.md#ksproxy-check-and-ksproxy-doctor).

<details>
<summary>What `check` cannot show</summary>

- **`command` and `kafka` targets need their programs.** `check` first looks up the program, or the Kafka client programs and the file of `credentials.clientConfig`, as it checks the folder of a `local` target, and refuses when they are missing. Their rules cannot be tried on a machine that does not have them.
- **A body is sent as `{}`** for `http`, `elasticsearch` and `rabbitmq`. A refusal that depends on the body, such as a key that holds `script` in an Elasticsearch body, cannot be shown with `check`.

</details>
