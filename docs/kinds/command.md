# The command kind

Run one client program that you name, with the secrets it needs. The agent uses the `command_exec` tool. The word for `ksproxy check` is `command`, and the flag is `--command`. Shared fields and rule tokens: [RULES.md](../RULES.md). What every service kind has in common, and what these kinds do not protect against: [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How commands arrive](#how-commands-arrive)
- [Block rules](#block-rules)
- [Ping](#ping)
- [Examples](#examples)

## In short

- **Tool.** `command_exec { target, command, timeout_seconds? }`. Label in the `ksproxy start` table: `cmd`.
- **One program, your words.** ksproxy starts the program with its fixed `args`, then the agent's words, as a list: no shell reads them.
- **The rules say which words may follow.** ksproxy does not know what the program does.
- **The secret stays in `env`.** The token reaches the program only through `env`, never through the agent. Each variable names its source: [SECRETS.md](../SECRETS.md#the-four-sources).
- **A flag runs only when you wrote it** (or `review` approves it). `*` and `...` never match a word that starts with `-`.

> [!WARNING]
> The program runs as you, with your `HOME`, so it can read its own saved settings. Give its token the fewest rights it can work with.

## Set it up

1. Add the target under `command` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "command": [
         {
           "name": "disk-report",
           "program": "/usr/local/bin/report",
           "args": ["--format", "text"],
           "env": { "REPORT_TOKEN": { "from": "secret", "key": "REPORT_TOKEN" } },
           "description": "disk usage report",
           "allow": ["usage *", "summary", "regex(usage (daily|weekly))"]
         }
       ]
     }
   }
   ```

2. Test a rule. Nothing is run: `ksproxy check command disk-report usage disk`
3. Check the target: `ksproxy doctor --command disk-report`
4. Open it: `ksproxy start --command disk-report`

The three rules mean:

- `usage *` allows `usage disk`, and refuses `usage` and `usage disk extra`.
- `summary` allows exactly `summary`.
- `regex(usage (daily|weekly))` allows `usage daily` and `usage weekly`.

Output of step 2 once the program is installed (else `DENIED: program "/usr/local/bin/report" is not an executable file`):

```text
ALLOWED by rule: usage *
```

> [!TIP]
> To give the agent more, add a rule and run `ksproxy check` again. Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `program` | An absolute path, a path that starts with `~/`, or a plain name (letters, digits, `_ . + -`). A plain name is looked up once, when the target opens, on the absolute entries of `PATH`. |
| `args` | Optional. Up to 50 fixed arguments, each at most 1024 bytes, no control character. A leading `~/` is expanded. **Put no secret here:** an argument shows in the process list. |
| `env` | Optional. Up to 50 variables for the program. Each is a source object (`{ "from": ..., "key": ... }`, read as a secret) or a plain text. |
| `block` | Optional. Rules that refuse a command whatever `allow` holds. [Block rules](#block-rules) |
| `allow` | A list of rules. `"allow": "any"` is not supported on this kind. |
| `ping` | Optional. The words of one command that says whether the target works. [Ping](#ping) |
| `pingEvery` | Optional, only with `ping`. Seconds between two pings: a whole number from 5 to 3600, default 30. |

- **Plain `env` values are not hidden.** A value that looks like a secret is refused: `env["NAME"]: looks like a secret; remember it with ksproxy secrets set NAME and write { "from": "secret", "key": NAME }`. Names that make a program run other code are refused (`BASH_ENV`, `PYTHON*`, `GIT_*`, `*_EDITOR`, `*_CONFIG_FILE` and more). Other names, also ones that end in `_PROXY`, `_HOST` or `_ENDPOINT` or point at a certificate, are passed on as written.
- **A target is skipped** when the program is not found, is not an executable file, or lies inside ksproxy's own state or configuration folders.
- **Key names** of `secret` and `env` follow the rule in [SECRETS.md](../SECRETS.md#the-four-sources). The program cannot get `PATH`, `HOME` or `NODE_OPTIONS`, and names that start with `LD_` or `DYLD_` are refused.
- **The program's name for a variable** may differ from the key of the source.
- **Old field:** `{ "fromEnv": NAME }` still works with a warning until 1.0: [The old fields](../SECRETS.md#the-old-fields).

<details>
<summary>Plain values in <code>env</code></summary>

- **Plain values in `env`.** A text is a plain value, such as `"AWS_REGION": "eu-west-1"` or `"TF_VAR_region": "x"`: at most 4,096 bytes, no control character. It is read from the checked target, and `session.json` and the log hold the name only. It is not hidden, so a key does not go there: a value that looks like a secret is refused (give a source object). Names follow the pattern of `mcp`. Names that make a program run other code, another file or another program are refused, in any letter case: `BASH_ENV`, `PYTHON*`, `GIT_*`, `JAVA_HOME`, `*_EDITOR`, `*_CONFIG_FILE`, `DOCKER_CONFIG`, `TF_CLI_ARGS*` and more (the list is in the change log). An empty text is allowed for `PAGER` and `*_PAGER` (`"AWS_PAGER": ""` switches the pager off).

</details>

## How commands arrive

1. **Read.** At most 4096 bytes, split on spaces and tabs. A control character, an empty command and a command over 4096 bytes are always refused.
2. **Block.** A `block` rule that matches refuses it ([Block rules](#block-rules)).
3. **Match** the words against `allow`. The program starts with the fixed arguments first, then the agent's words.
4. **Words must be plain** (`A-Z a-z 0-9 _ @ % + = : , . / -`), and the first word may not start with `-`, unless a rule writes that word out.

A call that no rule matches is refused, unless the target has `review` and the model approves it.

> [!IMPORTANT]
> **ksproxy's own state folder** (`~/.ksproxy`, or `KSPROXY_STATE_DIR`) **is refused.** A word that is a path into it, or to a folder that holds it (`/`, `/home`, your home folder), is refused unless a rule of this target writes that word: `"WORD" is a path into ksproxy's own files, or to a folder that holds them, which is refused: no rule of this target writes it`. So on a target whose `program` is `df`, the rule `*` does not allow the word `/`, while the rule `/` does.

> [!IMPORTANT]
> **A word with a part in `/proc`, `/dev/fd` (also `/dev/stdin`) or `/sys` is refused** unless a rule writes it: `"WORD" has a part in /proc, /dev/fd or /sys, which is refused: no rule of this target writes it`. On a target whose `program` is `cat`, the rule `*` does not allow the word `/proc/meminfo`; the rule `/proc/meminfo` does. On macOS a path that starts with `/.vol`, `/.nofollow` or `/.resolve` is refused as well, since it can lead to any file. A `..` is read after the links before it, and a `file:` URL is read as its path. A word that holds too many paths to check is refused: `too many paths in one word to check`. Ordinary lists, JSON and column lists are not affected.

> [!IMPORTANT]
> **A flag runs only when you wrote it into a rule.** `*` and `...` never match a word that starts with `-`. A word that starts with `-` and repeats one of the fixed `args` is refused too, unless a rule names it. Turn `review` off on a target where no flag may ever run. A control character, an empty command, a word that is not plain, a first word with `-` and a word that repeats a fixed argument are never reviewed.

**Limits.** The program runs in an empty private folder that is removed afterwards. It gets only `PATH`, `HOME`, `LANG`, `LC_ALL`, `TMPDIR` and your `env`. When a stream passes 256 KiB (default) plus a margin of 32 KiB, the program's process group is killed, and the reply shows each stream up to the limit and says it was cut. At the time limit it is killed too.

Try these with `ksproxy check` on the target of [Set it up](#set-it-up):

```text
ksproxy check command disk-report usage disk       ALLOWED by rule: usage *
ksproxy check command disk-report usage daily      ALLOWED by rule: usage *
ksproxy check command disk-report usage            DENIED: not on the allowlist for this target. Allowed: usage *; summary; regex(usage (daily|weekly))
```

<details>
<summary>Words that need a rule to name them, and regex rules</summary>

- **Words and rules.** The command is at most 4096 bytes, split on spaces and tabs, with no control character. A word that no rule names is plain: each character one of `A-Z a-z 0-9 _ @ % + = : , . / -`, and the first word does not start with `-`. A word that a rule names may hold any other character and may be a first word that starts with `-`: a word rule names a word where it writes it as a literal word, a regex rule where its pattern writes it and needs it at that place (see [RULES.md](../RULES.md#what-a-rule-opens)); a word that `*`, `...` or an unwritten part of a pattern matched is not named. The words are matched against the rules; the program is started with the fixed arguments first and the agent's words after them, as a list of arguments, without a shell, so no word is read as shell syntax. Rules:
  - `usage *` allows `usage disk` and refuses `usage` and `usage disk extra`.
  - `summary` allows exactly `summary`.
  - `regex(usage (daily|weekly))` allows `usage daily` and `usage weekly`. A word that starts with `-` is allowed by a regex rule when it passes one of two tests, with the words of [RULES.md](../RULES.md#what-a-rule-opens). The first is the test that ksproxy always made, **written whole**: the pattern spells that exact word, as it is or with its regex characters escaped (`regex(run --tag=v1\.2)` allows `run --tag=v1.2`; a `+` in a flag must be written `\+`), outside a character class and outside a group that the match may skip (`?`, `*`, `{0}`, `{0,n}`, an empty alternative), with a space, a bracket of a group, `|` or an end of the pattern on each side, or `^` before it and `$` after it. Such a flag is allowed wherever a wildcard of the pattern took it: `regex(usage -x \S+|usage \S+ -y)` allows `usage -x -y`, `regex(usage -x .*)` allows `usage -x -x`, and `regex(usage -x ?.*)` allows `usage -x`. The second is that the rule **names** it: in a way of matching the pattern, the place that spells it is what matched it, and the flag stands alone, with a space or an end of the pattern on each side, the brackets of a group and `|` looked past, and a space that may be missing counting as nothing. So a group that the match may skip names its flag when the match used it: `regex(stats( --json)?)` allows `stats` and `stats --json`. A flag that touches an open part of the pattern passes neither test: `regex(usage -x\S*)` and `regex(usage -x.*)` never allow `usage -x`, and neither does `regex(usage \S+)`, where only a wildcard matched it. A pattern with `\b`, `\B`, a backreference or a group whose flags turn on `m` names no word, so it allows only the flags that it writes whole.
  - A regex rule may not use a lookaround (`(?=`, `(?!`, `(?<=` or `(?<!`); such a rule is an inventory error. A lookaround such as `(?!--force)` can let a flag through or stop it without matching it, so ksproxy could not tell which flags such a rule allows.

- **Refused unless a rule names the word.**
  - a word with a character outside the list above, such as `$` or `"`: the rule `run a"b` allows `run a"b`, and `run *` refuses it;
  - a first word that starts with `-`: the rule `--version` allows `--version`, and `...` refuses it;
  - a word that starts with `-` and equals one of the fixed `args`, because an option repeated after the fixed ones can change what they meant: with `args` `["--format", "text"]`, the rule `report --format json` allows `report --format json`, and `report ...` refuses it. A regex rule must name the word at the place where it stands: `regex(report --format json|report \S+ \S+)` refuses `report --format --format`, and two alternatives that each name one of two such words do not add up.
- **Always refused.** A control character, a command over 4096 bytes and an empty command.
- **Never reviewed.** The refusals above. A `*` or `...` never matches a word that starts with `-`, so a flag runs only when you wrote it into a rule. A call that no rule matches, a flag included, is refused unless the target has `review` and the model approves it. Turn `review` off on a target where no flag may ever run.

</details>

<details>
<summary>Limits of the program in full</summary>

- **Limits.** The program runs in an empty private folder that is removed afterwards, with only `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR` plus the variables you gave in `env`. When one stream grows past the output limit (256 KiB by default) plus a margin of 32 KiB (more when a secret of the target has more than 128 characters: 8 KiB more less 1 KiB for each 1024 characters of the longest one), the program's process group is killed, and the reply shows each stream up to the output limit and says it was cut. At the time limit it is killed too. A program that cannot be started gives exit code `null` and `could not start the program` on standard error.

</details>

## Block rules

A `block` rule refuses a command whatever `allow` holds. `block` never allows anything.

```json
{
  "name": "disk-report",
  "program": "/usr/local/bin/report",
  "args": ["--format", "text"],
  "allow": ["usage *", "summary", "regex(usage (daily|weekly))"],
  "block": ["usage secrets", "regex(.*audit.*)"]
}
```

The agent may run `usage disk`, but not `usage secrets`. A command with the letters `audit` anywhere in it is refused (`usage audit-log`, `summary audit`; not `usage Audit-Log`).

- **The text.** `refused for this target by the rule block[N]: RULE`, short text `blocked`.
- **Never reviewed.** A reviewer cannot approve a blocked command. A rule of `allow`, a rule that writes a word out, `regex(.*)` and `review` change nothing.
- **Only your words.** The program and the fixed `args` are not among the words a block rule sees: a rule that names `audit` does not see `"args": ["--audit", "text"]`.
- **`*` and `...`.** In `block`, `*` is one word that does not start with `-`, and `...` is the rest, flags too.
- **Slow patterns.** A `regex(...)` block rule that takes more than 100 ms counts as matching. Every `regex(...)` block rule also blocks a command whose words joined are over 1000 characters.
- **The agent is told** with one line in the notes of the target. `list_targets` gives `block`.

> [!IMPORTANT]
> A narrow `allow` is the main guard. `block` is a list of words, so it is only as strong as `allow` is narrow. A block rule does not see letter case, flag order, `--x=v` against `--x v`, short against long flags, a file's contents, or another command that does the same: see the list below.

<details>
<summary>What a block rule sees, and when it is tried</summary>

`block` is an optional list of rules, written like the rules of `allow` (word rules and `regex(...)` rules). A command that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that writes a word out (a first word with `-`, a word that repeats a fixed argument, a word that is not plain), a wide rule such as `regex(.*)`, and `review` do not change that. The refusal is `refused for this target by the rule block[N]: RULE`, with the short text `blocked`. It is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every command as before. With `block`, a command is either refused with this text, or decided exactly as it would be without the field: `block` never allows anything. `"allow": "any"` is still not supported on a command target.

- **What a block rule sees.** Only the words that the agent gives, as the rules of `allow` see them: the command is cut on runs of spaces and tabs. The program (`/usr/local/bin/report`) and the fixed `args` come before the words and are not among them, so `report ...` and `--format ...` match only a command whose first word is `report` or `--format`, never the program or its fixed arguments, and `regex(.*format.*)` does not see `--format text`. A block rule matches like an `allow` rule, with one difference: `*` is one word that does not start with `-`, and `...` is the rest of the words, flags too (in `allow` a `...` never takes a word that starts with `-`). A `regex(...)` rule is matched on the words joined by single spaces, and a dot also matches a line break. A word that starts with `-` is seen when it is a word of the command: `--version` blocks the command `--version`, which an `allow` rule `--version` can allow.
- **When it is tried.** Right after the command is read into words, before the check of plain characters, of the first word, of a word that repeats a fixed argument, the rules of `allow` and the review. A command that is empty, longer than 4096 bytes or holds a control character gets its own refusal first. Every other command that a block rule matches gets the block text, also one that is not plain (`usage a|b` is blocked by `usage ...`), one with a word that repeats a fixed argument, and one that no rule of `allow` matches.
- **Slow patterns and long commands.** A `regex(...)` block rule that takes longer than 100 ms on a command counts as matching: the command is refused, and the text says that the rule was too slow. A command whose words joined are longer than 1000 characters is also refused by every `regex(...)` block rule, whatever the pattern says; a word rule is not affected. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that never blocks.** These get a warning, each with the number of the block rule (`block[N]`, never `allow[N]`):
  - A word rule with a control character in a word: `block[N]: this rule never refuses anything: it holds a control character, and a command with a control character is refused`.
  - A `regex(...)` rule that surely never matches, where every match must write something that no command holds: a space at the very start, a space at the very end, two spaces in a row, a tab or a line break. The warning says which (for example `block[N]: this pattern starts with a space, which never matches: the words of a command never start with a space`) and ends with ` (a command whose words joined are over 1000 characters is refused by every regex rule anyway)`, because that is true of every regex block rule. A pattern that may match, for example one with a `|` at the top, an optional part or a class, gets no warning.
- **A rule that only sees a command you did not mean.** These rules can block a command, but not the one the owner most likely meant:
  - A word rule that starts with the name of the program, or with its whole `program` value, unless a word rule of `allow` starts with the same word. The words do not hold the program, so the rule sees only a command whose first word is that name, such as `report x` with `allow: ["regex(.*)"]` and `block: ["report ..."]`, and not `usage disk`. The warning reads `block[N]: the first word of this rule is "report", the name of the program: the words of a command come after the program and its fixed arguments, so this rule only sees a command whose first word is "report"`. A program that takes its own name as a word (a rule of `allow` starts with it) gets no warning.
  - The program name written inside a pattern, such as `regex(report .*)`: it sees only a command whose first word is `report`, not the program. It does not see `usage disk`, and it gets no warning.
- **A rule that allows nothing.** When a block rule matches every command that a rule of `allow` matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] refuses every command it matches`. A `regex(...)` rule is judged only against a rule with the same text: no warning when it is not sure.
- **The agent is told.** The notes of the target hold one line after the allowed commands: `- Block rules: RULE; RULE (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty, and the session file records it, so the proxy decides with the same list.
- **One judgement.** `decide` is the only place that judges a command of this kind: a command that a reviewer approves and `ksproxy check` go through it, so no second check is needed.

</details>

<details>
<summary>The forms a block rule does not see</summary>

These forms are pinned by tests in `test/command-block.test.js`. In each, a rule of `allow` writes the form out (or `*` takes the word), so the command is allowed, and the block rule does not see it:

- **A flag as `--x=v` against `--x v`.** `usage --period daily` does not block `usage --period=daily`, and `usage --period=daily` does not block `usage --period daily`.
- **The order of flags.** `usage --period daily` does not block `usage --all --period daily`, and `usage --all ...` does not block `usage --period daily --all`.
- **A short form of a flag, one dash against two.** `usage --period daily` does not block `usage -p daily` or `usage -period daily`. ksproxy does not know what a program calls its flags.
- **Letter case.** The words are compared as written: `usage --period daily` and `regex(.*period.*)` do not block `usage --PERIOD daily`.
- **A value in a file.** A block rule sees the words, never what a file holds. `regex(.*secret.*)` does not block `usage @list.txt`, even when the file names a secret.
- **Another command of the program that does the same thing.** `usage ...` does not block `summary`.
- **`*` and flags.** A `*` is one word that does not start with `-`: `usage *` does not block `usage --all x`. To block whatever follows, end the rule with `...`.
- **Another spelling of a name.** The words are compared as written: `usage disk` does not block `usage Disk`.
- **What the words do not hold cannot be blocked.** The program, its fixed arguments, what it does by itself, and the files it reads are not in the words.

</details>

## Ping

With `ping`, `ksproxy start` runs one command of your own to see that the target works. It can tell whether the CLI is still logged in.

```json
{
  "name": "shop",
  "program": "/usr/local/bin/shopctl",
  "args": ["--region", "eu"],
  "env": { "SHOP_TOKEN": { "from": "secret", "key": "SHOP_TOKEN" } },
  "ping": "status --quick",
  "pingEvery": 60
}
```

Add the `allow` rules of the calls the agent may make, as on any target.

> [!IMPORTANT]
> **No secret in `ping`.** The web page shows the words of `ping` as written. A secret belongs in `env`, not in `ping`.

- **The words.** Write `ping` as the agent writes a command. It takes at most 4096 bytes, split on spaces and tabs, with no control character. It may be any command of the program. Here the program gets `--region eu status --quick`.
- **When the target opens** the ping runs once. Exit code 0 opens the target. Anything else skips it.
- **The reason** is the first line that the program printed on standard error, else on standard output. An empty line is passed over.
- **While `start` runs** the ping runs again every `pingEvery` seconds. A ping that fails logs `DOWN` with that line. The next one that passes logs `UP` with `the ping passed`. `start` shows these two texts with `-v`; the log file has them without it.
- **It is your command.** It is not matched against `allow` or `block`, and it is never reviewed. It is not a call in the audit log. Calls of the agent are decided as without `ping`, also while the target is `DOWN`.
- **It runs as a call runs.** The fixed `args` come first. It has the private folder, the environment and the secrets of a call. It has the output limit and a time limit of 30 seconds. A ping that prints more than the output limit fails.
- **One at a time.** One ping of a target runs at a time.
- **The line is shown** with every secret replaced by `[hidden]`. Colour codes and control characters are taken out. It is cut at 300 characters.
- **A ping that was cut off** can end in a part of a secret. So after a time limit or the output limit, a last line without a line end is left out.
- **`ksproxy doctor --command shop`** runs the ping once: `OK` with `the ping passed`, or `FAIL` with the line. There the time limit is 29 seconds.
- **`ksproxy reconnect shop`** ends a ping that still runs. It opens the target again, which runs the ping again.

## Examples

One program that you name, such as the command-line client of a service. The agent gives the words after the program, and the rules say which words may follow it. The token reaches the program only through `env`.

**Read-only:** read issues and pull requests of one repository with the GitHub CLI.

```json
{
  "name": "gh-shop",
  "program": "gh",
  "env": { "GH_TOKEN": { "from": "secret", "key": "SHOP_GH_READ_TOKEN" } },
  "description": "issues and pull requests of example/shop, read only",
  "allow": [
    "issue list -R example/shop",
    "issue view * -R example/shop",
    "pr list -R example/shop",
    "pr view * -R example/shop",
    "pr checks * -R example/shop"
  ]
}
```

- **Can do:** list and read the issues and pull requests of `example/shop`, and see the checks of a pull request.
- **Allowed:** `ksproxy check command gh-shop issue view 42 -R example/shop` prints `ALLOWED by rule: issue view * -R example/shop`.
- **Refused:** `ksproxy check command gh-shop issue view 42 -R example/billing`: the rules name `example/shop` only.
- **Refused:** `ksproxy check command gh-shop issue list --state all -R example/shop`: a flag is allowed only where a rule writes it.
- **Safety:** ksproxy does not know what the program does. It runs as you, with your `HOME`, so it can also read its own saved settings there. Use a fine-grained token that can only read `example/shop`.

**Read and write:** the same reads of issues, and two labels may be added or removed.

```json
{
  "name": "gh-triage",
  "program": "gh",
  "env": { "GH_TOKEN": { "from": "secret", "key": "SHOP_GH_TRIAGE_TOKEN" } },
  "description": "issues of example/shop, may set two labels",
  "allow": [
    "issue list -R example/shop",
    "issue view * -R example/shop",
    "regex(issue edit [0-9]+ (--add-label|--remove-label) (bug|needs-info) -R example/shop)"
  ]
}
```

- **Can do:** read issues, and add or remove the label `bug` or `needs-info` on one issue at a time.
- **Allowed:** `ksproxy check command gh-triage issue edit 42 --add-label bug -R example/shop`
- **Refused:** `ksproxy check command gh-triage issue edit 42 --add-label wontfix -R example/shop`: the pattern names two labels only.
- **Safety:** in a regex rule of a `command` target, a flag is allowed only when the pattern writes it out whole or names it at that place, so `--add-label` and `--remove-label` are spelled in full. Give the token write access to the issues of `example/shop` only.

**Another example:** a report program with a fixed argument, a plain value and a block rule.

```json
{
  "name": "cloud-report",
  "program": "report",
  "args": ["--format", "text"],
  "env": {
    "REPORT_TOKEN": { "from": "secret", "key": "REPORT_READ_TOKEN" },
    "REPORT_REGION": "eu-west-1"
  },
  "description": "usage reports, never the audit log",
  "allow": ["usage *", "summary", "regex(usage (daily|weekly))"],
  "block": ["regex(.*audit.*)"]
}
```

- **Can do:** run `usage` for one name, `usage daily`, `usage weekly` and `summary`. The program always gets `--format text` first, and `REPORT_REGION` is set for it.
- **Allowed:** `ksproxy check command cloud-report usage weekly` prints `ALLOWED by rule: usage *`.
- **Refused:** `ksproxy check command cloud-report usage audit-log`: the block rule `regex(.*audit.*)` sees `audit`.
- **Refused:** `ksproxy check command cloud-report usage --format json`: a word that repeats a fixed argument is refused unless a rule names it.
- **Safety:** `REPORT_REGION` is a plain value and is not hidden. A key never goes there: use a source object, as for `REPORT_TOKEN`.
