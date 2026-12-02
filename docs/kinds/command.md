# The command kind

A `command` target is one client program that you name, which `ksproxy start` runs with the secrets it holds. The agent gives the words after the program with the `command_exec` tool, and the word for `ksproxy check` is `command`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

Any one client program that you name. ksproxy does not know what the program does; the rules only say which words may follow its fixed arguments.

```json
{
  "command": [
    {
      "name": "disk-report",
      "program": "/usr/local/bin/report",
      "args": ["--format", "text"],
      "env": { "REPORT_TOKEN": { "fromEnv": "REPORT_TOKEN" } },
      "description": "disk usage report",
      "allow": ["usage *", "summary", "regex(usage (daily|weekly))"]
    }
  ]
}
```

- `program` is an absolute path, a path that starts with `~/`, or a plain name of letters, digits and `_ . + -` that `ksproxy start` looks up once, when the target opens, on the absolute entries of its `PATH`. The target is skipped when the program is not found, is not an executable file, or lies inside ksproxy's own state or configuration folders.
- `args` is up to 50 fixed arguments, each at most 1024 bytes and without control characters. A leading `~/` is expanded; the rest is passed as written. Put no secret here: an argument is visible in the process list of the machine.
- `env` maps the name of a variable for the program to `{ "fromEnv": NAME }`, a variable of `ksproxy start` that is read as a secret. It holds at most 50 entries. The program's own name for it may differ from the source name. Both names follow the rule for secret variables in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), so the program cannot be given a variable named `PATH`, `HOME` or `NODE_OPTIONS`, and names that start with `LD_` or `DYLD_` are refused too.
- **Flag and label.** `ksproxy start --command a,b`. Label `cmd`.
- **Tool.** `command_exec { target, command, timeout_seconds? }`.
- **Words and rules.** The command is plain words: at most 4096 bytes, split on spaces and tabs, each character one of `A-Z a-z 0-9 _ @ % + = : , . / -`, the first word not starting with `-`. The words are matched against the rules; the program is started with the fixed arguments first and the agent's words after them, without a shell. Rules:
  - `usage *` allows `usage disk` and refuses `usage` and `usage disk extra`.
  - `summary` allows exactly `summary`.
  - `regex(usage (daily|weekly))` allows `usage daily` and `usage weekly`. A word that starts with `-` is allowed by a regex rule only when the pattern holds that exact word, outside a group that a quantifier allows zero times (`?`, `*`, `{0}`, `{0,n}`), so `regex(usage \S+)` and `regex(usage( -x)?( \S+)*)` never allow `usage -x`. Write an optional flag as two alternatives: `regex(stats|stats --json)`.
  - A regex rule may not use a lookaround (`(?=`, `(?!`, `(?<=` or `(?<!`); such a rule is an inventory error. A flag written inside a lookaround, such as `(?!--force)`, would count as held by the pattern, so ksproxy could not tell which flags the rule allows.
- **Fixed refusals.**
  - shell syntax and every character outside the list above;
  - a first word that starts with `-`;
  - a word that starts with `-` and equals one of the fixed `args`, because an option repeated after the fixed ones can change what they meant;
- **Never reviewed.** Nothing beyond the refusals above. A `*` or `...` never matches a word that starts with `-`, so a flag runs only when you wrote it into a rule. A call that no rule matches, a flag included, is refused unless the target has `review` and the model approves it. Turn `review` off on a target where no flag may ever run.
- **Installed on the machine.** The program you name.
- **Limits.** The program runs in an empty private folder that is removed afterwards, with only `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR` plus the variables you gave in `env`. When one stream grows past the output limit (256 KiB by default) plus a margin of 32 KiB (more when a secret of the target has more than 128 characters: 8 KiB more less 1 KiB for each 1024 characters of the longest one), the program's process group is killed, and the reply shows each stream up to the output limit and says it was cut. At the time limit it is killed too. A program that cannot be started gives exit code `null` and `could not start the program` on standard error.

## Examples

One program that you name, such as the command-line client of a service. The agent gives the words after the program, and the rules say which words may follow it. The token reaches the program only through `env`.

**Read-only:** read issues and pull requests of one repository with the GitHub CLI.

```json
{
  "name": "gh-shop",
  "program": "gh",
  "env": { "GH_TOKEN": { "fromEnv": "SHOP_GH_READ_TOKEN" } },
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
- **Allowed:** `ksproxy check command gh-shop issue view 42 -R example/shop`
- **Refused:** `ksproxy check command gh-shop issue view 42 -R example/billing`: the rules name `example/shop` only.
- **Refused:** `ksproxy check command gh-shop issue list --state all -R example/shop`: a flag is allowed only where a rule writes it.
- **Safety:** ksproxy does not know what the program does. It runs as you, with your `HOME`, so it can also read its own saved settings there. Use a fine-grained token that can only read `example/shop`.

**Read and write:** the same reads of issues, and two labels may be added or removed.

```json
{
  "name": "gh-triage",
  "program": "gh",
  "env": { "GH_TOKEN": { "fromEnv": "SHOP_GH_TRIAGE_TOKEN" } },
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
- **Safety:** in a regex rule of a `command` target, a flag is allowed only when the pattern writes it out whole, so `--add-label` and `--remove-label` are spelled in full. Give the token write access to the issues of `example/shop` only.
