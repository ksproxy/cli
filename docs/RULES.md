# The inventory and allowlist rules: exact reference

The README has the short version. This page lists the inventory fields that every kind shares, every rule token and how to test a rule. The fields of one kind, and the Kubernetes command gate, are on the page of that kind. For a read-only and a read-and-write example of each kind, see [EXAMPLES.md](EXAMPLES.md).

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

- `inventory.json` lives in `$KSPROXY_CONFIG_DIR`, else `$XDG_CONFIG_HOME/ksproxy`, else `~/.config/ksproxy`.
- The file of a project has the same format and lives in the `projects` folder there, as `projects/NAME.json` (see [PROJECTS.md](PROJECTS.md)).
- Any validation failure is an error that names the entry and the field.
- Unknown keys anywhere are errors, so a typo cannot silently drop a restriction.

```json
{
  "targets": {
    "ssh": [
      {
        "name": "web1",
        "host": "web1.example.com",
        "description": "production web box",
        "allow": ["systemctl status *", "journalctl -u myapp ...", "df -h"]
      }
    ],
    "kubernetes": [
      {
        "name": "lab",
        "kubeconfig": "~/.kube/lab-agent.yaml",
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

## The fields

| Field | Rule |
|---|---|
| top level | An object with optional `targets`, `reviewers`, `extraCaFiles` (see [SERVICES.md](SERVICES.md#trusting-a-proxys-ca)), `portforwards` (see [TUNNELS.md](TUNNELS.md#the-portforwards-section)), and `secrets` (see [SECRETS.md](SECRETS.md)). No key may stand twice, here or directly in `targets` or `portforwards`. |
| `targets` | An object with optional `ssh`, `kubernetes`, `local` and service-kind arrays (see [SERVICES.md](SERVICES.md)) and `mcp` (see [kinds/mcp.md](kinds/mcp.md)). |
| `reviewers`, `review` (optional) | Model review of commands no rule matches. See [MODEL-REVIEW.md](MODEL-REVIEW.md). |
| `name` | `^[a-z0-9][a-z0-9-]{0,30}$`, used once in one inventory file, whatever the kind. A second target with the name of one that comes first (in the order of the kinds, then of the file) is refused: `postgres "web1": name: duplicate name: "ssh" already has a target of this name`. A port forward with the name of a target is refused at the port forward: `portforwards.kubernetes "k8s-dev": name: duplicate name: "kubernetes" already has a target of this name`, and so is a second port forward of the same name, also in the other list. Two inventory files may use the same name. |
| `description` (optional) | A string shown in the selection list and to the agent. |
| `maxOutputKiB` (optional) | Any kind of target. The output limit of each of the two streams of a call, in KiB: an integer from 256 to 4096. Without it the limit is 256 KiB. It only raises the limit for this target; `list_targets` and `AGENT.md` show it when it is not 256. The agent cannot ask for more. A cut stream says about how much was cut in a line right after the exit code, and a stream of an ssh, kubectl or local command, which is read to its end, also shows its last 16 KiB within the limit; see [SERVICES.md](SERVICES.md#what-every-service-kind-has-in-common) for the service kinds. |
| `fileRoots` (optional) | Any kind of target. A list of absolute or `~/` folders that a command of this target may read data files from; `~/` is expanded, and an empty list is valid. Today only kubectl `create configmap` with `--from-file` reads from it (see [the Kubernetes command gate](kinds/kubernetes.md#the-kubernetes-command-gate)). On every other kind the key is accepted and checked, and nothing reads from it yet. It is not `manifestRoots`: `fileRoots` never opens `-f`, and `manifestRoots` never opens `--from-file`. |
| `allow` | An array of rule strings, or the string `"any"`. Missing means an empty list, which refuses everything. `start` warns for each selected target with an empty list; the warning is printed before the target is opened, even if the target is then skipped. `"any"` is an error for `local`, `command`, `postgres`, `mysql`, `sqlite`, `mongodb`, `kafka` and `mcp` targets (and ssh targets with `jumps` or `init`); on ssh the command is sent as written. |
| `block` (optional) | An array of rules, written like the rules of `allow`. A command that one of them matches is refused, whatever `allow` holds. Missing or empty, it blocks nothing. `"any"`, or anything that is not an array, is an error. See [Block rules](#block-rules). |

The fields of one kind are on its page: [ssh](kinds/ssh.md#the-fields), [kubernetes](kinds/kubernetes.md#the-fields), [local](kinds/local.md#the-fields), [mcp](kinds/mcp.md#adding-a-server), and the service kinds listed in [SERVICES.md](SERVICES.md).

## The state folder and the programs ksproxy runs

- **State folder.** State is kept in `~/.ksproxy` (override: `KSPROXY_STATE_DIR`). Directories are created 0700 and files 0600. What is in it: [SESSION-AND-LOG.md](SESSION-AND-LOG.md).
- **Keep that path short.** Unix socket paths are limited in length. `start` fails with a clear message if one would exceed 100 bytes, or 83 bytes for the socket of an ssh connection or a cluster tunnel, because ssh first creates that socket under a name 17 bytes longer.
- **Programs.** `ssh` and `kubectl` are found on `PATH`; `KSPROXY_SSH` and `KSPROXY_KUBECTL` override them with absolute paths. `KSPROXY_PSQL`, `KSPROXY_MYSQL`, `KSPROXY_SQLITE3` and `KSPROXY_MONGOSH` do the same for the database clients. `KSPROXY_SECURITY` and `KSPROXY_SECRET_TOOL` do the same for `security` and `secret-tool`, the keychain programs of the store (see [SECRETS.md](SECRETS.md#how-the-store-is-unlocked)).

## Rule tokens

A rule is whitespace-separated tokens, matched against the command's arguments.

| Token | Matches |
|---|---|
| a literal | an argument equal to it |
| `*` | exactly one argument that does not start with `-` (in a `postgres` or `mysql` rule: one value, a number such as `-1` or `1.5` or one string in single quotes, never a name; for a local rule, see [kinds/local.md](kinds/local.md#rule-tokens)) |
| `...` | zero or more arguments of any shape; only legal as the last token (in a local, `command` or `kafka` rule: never a word that starts with `-`; for a local rule, see also [kinds/local.md](kinds/local.md#rule-tokens)) |
| `\*` | only the argument `*`, a literal star |
| `regex(...)`, as the whole rule | the whole command matches the pattern |

- An empty rule, or `...` anywhere but last, is an inventory error.
- For the service kinds the words are those of a request, a SQL statement, a Redis command and so on; see [SERVICES.md](SERVICES.md).
- In the inventory file a backslash is written twice, because JSON uses it too: `"get pods -l \\*"`, `"regex(\\./run\\.sh)"`.

| Rule | Allows | Does not allow |
|---|---|---|
| `df -h` | exactly `df -h` | `df`, `df -h /` |
| `systemctl status *` | `systemctl status nginx` | `systemctl status`, `systemctl status --all` |
| `journalctl -u myapp ...` | `journalctl -u myapp --since today -n 50` | `journalctl -u other` |
| `get ...` (Kubernetes) | `get pods -A` and any other `get` | |
| `apply -f *` (Kubernetes) | `apply -f <one path>`; the path must also sit inside `manifestRoots` | |
| `get pods -l \*` (Kubernetes) | `get pods -l *` and nothing else in that place | |
| `regex(systemctl status (nginx\|redis))` | `systemctl status nginx`, `systemctl status redis` | `systemctl status nginx --all` |

## Regex rules

- **How it matches.** A regex rule is tried on the command's words joined by single spaces and must match all of it, with or without `^` and `$`. It has no flags and is not tried on a command longer than 1000 characters. Kubernetes arguments can hold spaces; they are still joined by single spaces.
- **Words or one regex, never both.** `regex(` inside a word rule is an inventory error, and so is an empty pattern or one that does not compile.
- **The fixed checks run first.** The checks of shape and the limits run first, and no rule allows what they refuse. A thing that a kind keeps closed is let through only where a rule names it: see [What a rule opens](#what-a-rule-opens).
- **A regex can match an option.** A regex rule matches exactly what its pattern says, unlike `*`, which never matches an option. So `\S+` and `.*` also match an option such as `-delete`: `regex(find /srv/app \S+)` allows `find /srv/app -delete`. Write `[^-\s]\S*` for "one word that is not an option".
- **On `command` and `kafka` targets it is the other way round.** A regex rule allows a word that starts with `-` only when the rule names it or the pattern writes that flag whole (see [What a rule opens](#what-a-rule-opens)), so `\S+` alone never matches `-x` there. `regex(r --a .*)` allows `r --a --a`, as the pattern writes `--a` whole, and `regex(r( --a)? .*)` allows `r --a x`, as the group that the match used names `--a`. A Kafka write flag must be named.
- **On a local target** a regex rule has limits of its own: see [kinds/local.md](kinds/local.md#regex-rules).
- **Slow patterns.** A pattern with a backreference, a repeat around a group that holds a repeat or `|`, such as `(a+)+`, or two repeats in a row that can match the same character, such as `.*.*` or `\S*\S*`, gets a warning from `ksproxy start` and `ksproxy check`: `allow[N]: this pattern can be very slow on some inputs`. The rule still works.
- **A time limit on every match.** Every match of a regex rule stops after 100 ms: a match that takes longer counts as no match, and the refusal says which rule took too long.

## What a rule opens

Some kinds keep things closed by default: a verb, a command, an option, a resource, a statement, a method, a path segment or a body key that ksproxy refuses on its own. A word that you write in a rule opens such a thing: what you write in the file decides. A wildcard does not. The page of each kind lists what it keeps closed, which words each check tests, and the few things that stay closed whatever the rules say.

Two tests are at work here, and this page keeps a fixed word for each. A rule **names** a word when the naming test below proves it, by running the pattern. On `command` and `kafka` targets a flag also passes when it is **written whole** in the pattern, an older test of the text alone, described on the pages of those kinds: a flag passes there when the rule names it or writes it whole, but a Kafka write flag must be named.

- **A word you write opens it.** A thing is let through the closed list when a rule names it. A word rule names its literal words (the word `\*` names the argument `*`). A `regex(...)` rule names a word when there is a way of matching the pattern in which the place that spells the word is what matched it. The word is spelled as it is or with its regex characters escaped (`logs\.old` spells `logs.old`; a `+`, `$`, `|` or a word of dots only such as `..` must be escaped), outside a character class. `regex(get (pods|secrets) -n \S+)` names `get`, `secrets` and `-n` in `get secrets -n shop`, but not `shop`; in `regex(ls .*)` the second `ls` of `ls ls` is not named; `regex(report .*|report --list)` names `--list` in `report --list`, since its second alternative spells it; `regex(get secrets( -n \S+)?)` names `secrets` in `get secrets`.
- **A named word stands alone.** The place must stand alone in the pattern, with a space or an end of the pattern on each side; the brackets of a group and `|` are looked past, whatever way the match takes through them. Write a plain space between the words: a space that may be missing, such as ` ?`, ` *` or ` {0,1}`, counts as nothing, so what comes after it must be an edge itself: `regex(FLUSHDB ?.*)` does not name `FLUSHDB`, while `regex(FLUSHDB +.*)` and `regex(CONFIG GET requirepass ?)` do; `\s`, `\x20`, `[ ]` and an escaped space are no edge either. A word that touches an open part is not named: `regex(.*FLUSHDB.*)`, `regex(EVAL\S* .*)` and `regex(cat (\.env)\S*)` do not name `FLUSHDB`, `EVAL` or `.env`. A word followed by `?`, `*`, `+` or `{` is not named: `regex(echo \;? \S+)` does not name `;` in `echo ; x`, and `regex(echo (\;)? \S+)` does. When ksproxy cannot tell, as in a group that may repeat with an empty alternative, the word is not named.
- **Each alternative is a way.** When a check looks at several words at once, such as a verb and the word after it, every one of them must be named by the same way of matching the pattern, and each top-level alternative of a pattern is a way of its own. Two alternatives that each spell one of the words do not add up: `regex(\S+ /logs-old|DELETE \S+)` names `/logs-old` in `DELETE /logs-old`, or `DELETE`, but not both at once. Write the words in one alternative, `regex(DELETE /logs-old|\S+ \S+)`, or as two rules. A wildcard in another alternative does not stop a word: `regex(get secrets|get [^ ]+)` names `secrets` in `get secrets`. A wildcard in the same alternative that could take the word does: `regex(report [^a]+( --force)?)` does not name `--force`.
- **A named word passes the closed lists of its kind.** A check that tests one word is passed when the rule names that word. A check that tests several words is passed only when one way of matching names every one of them: the method and the index of an Elasticsearch `DELETE`, a kubectl verb and the word after it (`create token`), `CONFIG` and `SET` on Redis, a SQL verb and the word of its object (`create extension`), a Kafka option and its value. The rules are tried in order: a rule that matches but leaves a closed thing unnamed does not allow the command, and a later rule may name it. When none does, the refusal of the first such rule is given, and it is never sent to the reviewer.
- **Second locks open to match, and no further.** Where ksproxy also sets a lock on the program it runs, the lock is lifted only for what the rules name, and stays for everything else: the reject list of `kubectl proxy` drops the path of `exec`, secrets and the other paths only when a rule of that cluster names the verb or the resource (see [kinds/kubernetes.md](kinds/kubernetes.md#the-kubernetes-command-gate)); `sqlite3` runs without `-safe` only for a call whose rule passed one of the lists of [kinds/sqlite.md](kinds/sqlite.md); the `mysql` client runs with `--local-infile=1` only for a call whose rule passed `LOAD DATA` with the word `local` ([kinds/mysql.md](kinds/mysql.md)).
- **A few things stay closed whatever the rules say.** The checks of shape of each kind's reader, and a short list on some kinds, each with its reason on the page of the kind: for example the verb `config` and the flags `--kubeconfig`, `--context` and `--server` of kubectl, `--bootstrap-server` and `--command-config` of Kafka, `SYNC` and `PSYNC` of Redis, `DELETE /` of Elasticsearch, and the method `CONNECT` of the http kinds.
- **Some patterns name nothing.** A pattern that holds a lookaround, `\b`, `\B`, a backreference (`\1`, `\k<name>`) or a group whose flags turn on `m`, such as `(?m:`, names nothing, and neither does a command with a newline in an argument.
- **The naming has a size and a time limit.** All the naming of one decision, every rule together, has a count of 60,000, worked out from the patterns and the command alone, before any run, and never timed. A run of the naming counts the characters of its pattern and command, and the work it may do: ksproxy bounds from the text of the pattern and of the command how many ways a backtracking run can try, and counts each way as a read of the pattern and the command again. The bound is built to be high rather than low: every part of a pattern is counted as costly unless ksproxy can prove it cheap, such as `\S+` before a space, which can end in only one place, or `(pods|secrets)`, whose alternatives begin differently; repeats that share a word multiply, whatever groups wrap them, and a pattern part it does not read counts as too much, as does a pattern with groups nested more than 199 levels deep (the naming adds one level of its own, and its limit is 200) or one too large to bound in a few hundred thousand steps: such a rule names no word, so the checks of the kind decide as if it named nothing. Alternatives nested inside alternatives that begin alike count as too open quickly: `regex(r (?:x|(?:x|(?:x|y))))` nested about 7 deep names nothing. Each call of the naming, which makes many runs, counts 1000 more. In one alternative 38 short words spelled out fit, such as `w0` to `w37`, or `r -w1` to `r ... -w34`. A rule whose naming does not fit names nothing, at once and without any run, and a refusal says the rule is too long or too open to name its words; later rules of the list still name with what is left of the count. Since the count decides, an idle and a busy machine decide the same. A time limit stays behind the bound as a last net: 100 ms for each match of a rule, and 1000 ms for the naming of one decision; when the naming meets it, the rule being named and every later rule of the decision name nothing, and a refusal says the naming took too long. The bound is built to stop a pattern that would meet that limit before any run; this is not proved for every pattern. In the tests made for this release, a whole decision at the largest commands its rules fit took from about 30 to 130 ms on a busy machine, matching and the checks of the kind included, well under the 1000 ms of the guard.
- **What the limits mean for a long rule.** How many words fit depends on the shape of the rule, on the length of each part, on what else the rule writes, and on which alternative matches: a later alternative fits a little less than the first. The figures below are round, and hold for every alternative in the tests of this release: `regex(r (?:-f0|-f1|...))` names its flags with about 800 alternatives; `regex(ping -c 1 (?:web0\.example\.com|web1\.example\.com|...))` names its words with about 120 host names; groups nested 199 deep still name, and 200 deep name nothing; alternatives inside alternatives that begin alike, such as `regex(r (?:x|(?:x|(?:x|y))))`, name nothing from about 7 levels. So a rule of 1,000 such alternatives or host names names nothing. When such a rule matched and the command is refused, the reason keeps the reason of the kind and says that the rule was too long or too open, but the short text that the log shows is `regex rule too long`, not the short text of the kind, such as `character ";" not allowed`. A long list fits when you cut it into several rules: each rule is named only when it matches, so ten rules of 100 host names each name the host of the one rule that matches.
- **Write the naming rule first.** A rule fits less when an earlier rule of the list matched the same command and used part of the count, so put the rule that writes the words before a wide rule such as `regex(r .*)`, and keep it short.
- **Narrower than before for a Kafka write flag.** A write flag of a `kafka` target, such as `--delete`, must now be named by the rule; before this release a regex rule that wrote it whole was enough. So a regex rule too long or too open to name its words now refuses a write flag that it allowed before: `regex(topics --delete --topic (?:web0\.example\.com|...))` allows `--delete` with about 120 host names, and not with many more. A flag of a `command` target, and a Kafka flag that is not a write flag, still pass when the pattern writes them whole, as before.
- **Naming nothing is not a refusal.** A rule that names nothing still matches: the decision goes on as with nothing named, and a command that the checks of the kind do not refuse is allowed, as before.
- **A wildcard opens nothing.** An argument that `*` or `...` took is not named, and neither is a part of a regex such as `\S+` or `.*`, a word inside a lookaround, or a word that only a wildcard of the way that matched could take. Such an argument is judged as before, so a command in which no word is named is never allowed where it was refused before.
- **`"allow": "any"` opens nothing.** It names no word, so the closed list stays as it is.
- **Your own fields still decide.** A field of the target, such as `readOnly`, `writes`, `joins`, `manifestRoots`, `fileRoots`, `paths`, `protect` or `programs`, decides what it covers, whatever the rules name. So do the limits of size, time and output, and the checks of shape that the matching needs, such as no control character.
- **A rule that a field stops gets a warning.** `ksproxy start` and `ksproxy check` print `allow[N]: this rule never allows anything: NEEDS`, where NEEDS says which field to set, such as `set "readOnly": false on the target`. A word rule that can never allow anything for another reason gets the same line with that reason, such as `write the value of "--zookeeper" in the rule` (Kafka), `ksproxy cannot read the answer to SYNC` (Redis) or the refusal text of the kubectl gate. A regex rule gets it only where ksproxy can tell from the pattern; another regex rule that never allows anything loads without a warning, and its commands are refused at the call, so try a new rule with `ksproxy check`.
- **The reviewer opens nothing.** A command refused because no rule names a closed thing is not sent to the reviewer of `review`.

## Block rules

`block` is the other half of `allow`: your own list of what must never run on a target, also when `allow` is wide or is `"any"`.

```json
{ "name": "shop", "kubeconfig": "~/shop.yaml",
  "allow": ["get ...", "logs ...", "rollout restart deployment *"],
  "block": ["get secrets ...", "regex(.*kube-system.*)"] }
```

Here the agent may run any `get` and any `logs`, but no command that starts with the words `get secrets`, and no command with `kube-system` in its words.

- **Block wins.** A command that a block rule matches is refused. That holds whatever `allow` holds: a rule that matches it, a rule that names a closed word, `"allow": "any"`, and a target with `review`. The refusal names the rule: `blocked for this target by the rule block[N]: RULE`, with the short reason `blocked`. N counts from 0, in the order of your list.
- **Never sent to a reviewer.** A blocked command is never sent to the reviewer of `review`, so a reviewer can never approve it.
- **The same words as `allow`.** A block rule sees exactly the words that an `allow` rule of that kind sees, and matches them the same way: `...` is the rest, and `regex(...)` is tried on the words joined by single spaces. A block rule names nothing: it only refuses. On an `mcp` target a rule is a tool name or a tool with arguments, as in `allow`; see [kinds/mcp.md](kinds/mcp.md#block-rules).
- **A pattern sees the form of its kind.** A `regex(...)` block rule sees the command as the reader of its kind gives it: SQL in lower case outside quotes ([postgres](kinds/postgres.md#block-rules), [mysql](kinds/mysql.md#block-rules), [sqlite](kinds/sqlite.md#block-rules)), the Redis command name and subcommand in capitals ([redis](kinds/redis.md#block-rules)), the method in capitals and one word per path segment with its `/` on the http kinds ([http](kinds/http.md#block-rules), [elasticsearch](kinds/elasticsearch.md#block-rules), [rabbitmq](kinds/rabbitmq.md#block-rules)), and for ssh and command the words joined by single spaces, whatever spaces and tabs the command had between them ([ssh](kinds/ssh.md#block-rules), [command](kinds/command.md#block-rules)).
- **`*` and flags.** On most kinds `*` is one word that does not start with `-`, as in `allow`, so `delete namespace *` does not block `delete namespace --all`; to block whatever follows, end the rule with `...`. On postgres, mysql and sqlite `*` is one value, such as `42`, `-1` or a quoted string, and on an `mcp` target the value `"*"` is any value; on the http kinds no word starts with `-`.
- **`...` on kafka and command.** In `allow` there, `...` never takes a word that starts with `-`. In a block rule `...` is the rest of the words, flags too, so `topics --delete ...` blocks `topics --delete --topic logs-old`.
- **What counts as matching.** Besides a real match, a `regex(...)` block rule counts as matching, so the command is refused, in three cases, each with its own text. Each only blocks more:
  - **A slow pattern.** A pattern that takes longer than 100 ms on a command: `blocked for this target: the rule block[N] RULE took longer than 100 ms on this command, so it counts as matching`. For `allow` a slow rule counts as not matching, so both sides refuse.
  - **A long command.** A command whose words, joined by single spaces, are longer than 1000 characters, because a pattern is not tried on a longer one: `blocked for this target: the command is longer than 1000 characters, so the rule block[N] RULE counts as matching`. On the http kinds the words end with ` +body` when there is a body. On an `mcp` target it is an argument longer than 1000 characters that the rule names with a pattern. A word rule is tried on a command of any length.
  - **A rule that cannot be tried.** `blocked for this target: the rule block[N] RULE cannot be tried, so it counts as matching`. A rule that loaded never gives this.

  In a `regex(...)` block rule a dot also matches a line break, so `regex(.*WORD.*)` sees WORD in a word that holds one. In an `allow` rule it does not.
- **When it runs.** The command is first read into its words, with the checks of shape of today and their texts. Then the block list. Then everything else, as without the list. So a blocked command gets the block text, not another one.
- **No ending.** On the kinds whose `allow` rules take an ending (`+body`, `+query:NAME`, `+key:NAME`), a block rule with an ending is an error: it blocks the request whatever comes with it.
- **It only takes away.** Without `block`, or with `[]`, every decision is exactly as before. With it, a command is either refused with the block text, or decided exactly as it would be without the list.
- **Warnings.** `ksproxy start` and `ksproxy check` warn:
  - for a slow block pattern: `block[N]: this pattern can be very slow on some inputs`;
  - for a block rule that surely never blocks, or blocks less than it seems, on the kinds whose page lists such a warning, for example a pattern in small letters on redis, or with capitals on the SQL kinds;
  - for an `allow` rule that a block rule makes useless: `allow[N]: this rule never allows anything: block[M] blocks every command it matches` (`every call` on mcp). That warning comes only when ksproxy is sure: for two rules with the same text, but a `regex(...)` rule with a negative look-around (`(?!` or `(?<!`), where the dot of the block rule can make it match less; or a word rule that matches every command the `allow` rule matches. When it is not sure, there is no warning.
- **The agent is told.** `list_targets` gives the `block` list of a target when it is not empty, and the notes for the agent list the blocked commands under the allowed ones.

- **Warnings of the word kinds ssh, command and kafka.**
  - A word rule with a control character in a word never blocks, because such a command is refused before the block list: `block[N]: this rule never blocks anything: it holds a control character, and a command with a control character is refused`.
  - A `regex(...)` rule that surely never matches gets a warning, where every match must write something that no command holds. After `block[N]: `:
    - `this pattern starts with a space, which never matches: the words of a command never start with a space`
    - `... ends with a space, which never matches: the words of a command never end with a space`
    - `... writes two spaces in a row, which never match: the words of a command are joined by single spaces`
    - `... writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces`
    - `... writes a line break, which never matches: the words of a command hold no line break`
    - Each ends with ` (a command whose words joined are over 1000 characters is blocked by every regex rule anyway)`. A pattern that may match, for example one with a `|` at the top, an optional part or a class, gets no warning.
- **What the agent and the proxy get.** The agent's notes hold `- Blocked commands: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`; `list_targets` gives `block`, and the session file records it, so the proxy decides with the same list.
- **A long command on ssh.** Words joined over 1000 characters are refused by every `regex(...)` block rule although a command may hold 4096 bytes; a command typed with double spaces can be over 1000 characters and not be blocked, since the words are joined by single spaces.

### What `block` is not

A block rule is a list of words, so it is only as strong as `allow` is narrow: the main guard is a narrow `allow`, and `block` takes away from it. A block rule does not look inside a word, a script, a shell line, a request body or a document. With a wide `allow`, the same thing can often be reached in a form the block rule does not see: on Kubernetes, for example, `get secret` or `get secret/db` instead of `get secrets`. The page of each kind lists the forms that a block rule does not see there, and [SECURITY.md](../SECURITY.md#block-rules) sums them up. To block a word wherever it stands among the words, write `regex(.*WORD.*)`, as `regex(.*kube-system.*)` above; that still does not see a word written another way.

## How commands arrive

How ssh commands, Kubernetes arguments and local commands arrive is on the page of each kind: [ssh](kinds/ssh.md#how-commands-arrive), [kubernetes](kinds/kubernetes.md#how-commands-arrive), [local](kinds/local.md#how-commands-arrive).

- **A refusal names the target and lists its rules,** so the agent can adapt.

## Testing a rule

`ksproxy check` says whether a call would be allowed, without opening anything:

```
ksproxy check ssh web1 systemctl status nginx     # ALLOWED by rule: systemctl status *   (exit 0)
ksproxy check ssh web1 rm -rf /                   # DENIED: ...                             (exit 1)
ksproxy check kube lab get secrets                # DENIED: ... no rule of this target names it
ksproxy check local infra git status              # ALLOWED by rule: git status
```

- **Exit codes.** 0 is allowed, 1 is refused, 2 is a usage or inventory problem.
- **On a reviewed target,** for a command that no rule matches, `check` prints `NOT ON THE ALLOWLIST: a running session asks reviewer "<name>"` and exits 1. It never calls a model.
- **`command` and `kafka` targets need their programs.** For these targets `ksproxy check` first looks up the program, or the Kafka client programs and the `clientConfig` file, as it checks the folder of a `local` target, and refuses when they are missing. So their rules cannot be tried on a machine that does not have them.
- **A body is sent as `{}`.** For `http`, `elasticsearch` and `rabbitmq`, `check` sends `+body` as an empty JSON object `{}`. So a refusal that depends on the body, such as a key that holds `script` in an Elasticsearch body, cannot be shown with `check`.
- For the service kinds, the words of the call and the flag of each kind are on the page of the kind, listed in [SERVICES.md](SERVICES.md); for an `mcp` target, see [kinds/mcp.md](kinds/mcp.md#ksproxy-check-and-ksproxy-doctor).
