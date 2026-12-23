# The local kind

Run listed commands in a folder on this machine, as you. The agent uses the `local_exec` tool. The word for `ksproxy check` is `local`. Shared fields, rule tokens and how to test a rule: [RULES.md](../RULES.md).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How commands arrive](#how-commands-arrive)
- [Rule tokens](#rule-tokens)
- [Regex rules](#regex-rules)
- [Listed programs inside chosen paths](#listed-programs-inside-chosen-paths)
  - [The inventory rules](#the-inventory-rules)
  - [Which checks apply](#which-checks-apply)
  - [When a path is inside `paths`](#when-a-path-is-inside-paths)
  - [Which arguments are paths](#which-arguments-are-paths)
  - [Options that are refused](#options-that-are-refused)
  - [Programs that can act as you](#programs-that-can-act-as-you)
  - [Review](#review)
  - [What the owner and the agent are told](#what-the-owner-and-the-agent-are-told)
  - [Limits of this mode](#limits-of-this-mode)
- [Protected paths and secret-looking names](#protected-paths-and-secret-looking-names)
  - [The `protect` field](#the-protect-field)
  - [Names that usually hold secrets](#names-that-usually-hold-secrets)
  - [The warning at start](#the-warning-at-start)
  - [To open one file](#to-open-one-file)
  - [What the agent sees](#what-the-agent-sees)
- [The honest limits](#the-honest-limits)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **No shell, plain words only.** Every rule starts with a program you name. `*` and `...` never match a flag.
- **Paths stay in the folder.** Secret-looking names and `protect` entries are refused.
- **A word you write out skips the checks.** A literal word of a word rule skips every one of them (`cat /etc/hosts` allows exactly that). A word that a `regex(...)` rule writes out skips only the secret-looking names (`regex(cat \.env)` allows `cat .env`).
- **Listed programs.** `programs` and `paths` let the agent run those programs with any flags, while every path stays inside `paths`.

> [!WARNING]
> **This is the riskiest kind: the command runs as you, on the machine that holds your keys.** Keep the list short.

> [!IMPORTANT]
> **What it cannot stop:** what a program opens by itself, a recursive command that reads the whole folder, and code that a program runs from the folder (`git` hooks, `make`, `npm` scripts). Output is not scrubbed. Details: [The honest limits](#the-honest-limits).

## Set it up

1. Add the folder under `local` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "local": [
         {
           "name": "infra",
           "cwd": "~/projects/infra",
           "allow": ["git status", "ls -l ...", "cat *"],
           "protect": ["secrets"]
         }
       ]
     }
   }
   ```

2. Test a rule. Nothing is run: `ksproxy check local infra cat notes.txt`
3. Check the target: `ksproxy doctor --local infra`
4. Open it: `ksproxy start --local infra`

```text
ksproxy check local infra cat notes.txt            ALLOWED by rule: cat *
ksproxy check local infra cat secrets/token        DENIED: the argument secrets/token is, lies inside or contains a path this target protects
ksproxy check local infra cat -n notes.txt         DENIED: not on the allowlist for this target. Allowed: git status; ls -l ...; cat *
```

> [!TIP]
> To open one file that a check refuses, write the command into a rule as it is: `cat .env.production`. [To open one file](#to-open-one-file)

## The fields

| Field | Takes |
|---|---|
| `cwd` | Required. The folder the commands run in, absolute or `~/`. It is never shown to the agent. |
| `allow` | The commands. Every rule starts with the program name (never `*` or `...`). `"allow": "any"` is refused. |
| `protect` | Optional. Up to 50 files and folders inside `cwd` that no wildcard argument, or argument sent to the model reviewer, may name, enter or contain. Local targets only. [The `protect` field](#the-protect-field) |
| `paths` | Optional, local targets only. Up to 50 files, folders and patterns inside `cwd` that every path of a call must lie inside. |
| `programs` | Optional, local targets only. Up to 50 bare program names that may run with any arguments inside `paths`. Needs `paths`. |
| `block` | Optional. Rules that refuse a command whatever `allow` holds. A rule may start with `*`. [Block rules](#block-rules) |

## How commands arrive

A call is one string. The first step that fails refuses it.

1. **Plain words.** At most 4096 bytes, split on spaces and tabs, no control character. Words use only `A-Z a-z 0-9 _ @ % + = : , . / -`, and the first word may not start with `-`, unless a rule writes that word out. The plain-character checks of the ssh tokeniser apply to every word that no rule names. A command that no rule allows and that is not plain never reaches the programs list or the reviewer.
2. **Wildcards.** `*` and `...` match plain names and relative paths only, never a flag. Write every flag into the rule: `ls -l ...`, `git log --oneline -n * ...`. Anything else is refused with `not a plain argument`.
3. **Paths.** No `..`. At most 512 bytes. The real path must lie inside the real `cwd`. A path that goes through a symbolic link into `/proc`, `/dev` or `/sys` is refused (`system link`), because such a link can resolve differently in ksproxy and in the command it starts. It may not be a protected file of ksproxy, a `protect` entry or a secret-looking name.
4. **The program** is the first word. You choose it in every rule, so it is exempt from the path checks.
5. **The allowlist.** The first rule that matches, and whose wildcard arguments pass steps 1 to 3, allows the call. A call that no rule allows is refused, unless its program is in `programs` or, with `review`, the reviewer approves it.

The program is started directly, with an argument list and no shell. A named word reaches it exactly as written: no shell reads its quotes, `~`, `$`, pipes or redirects.

> [!IMPORTANT]
> **`cwd` must be a project folder.** It may not be the filesystem root, your home folder or a parent of it. It may not overlap ksproxy's state or configuration folders, nor hold a kubeconfig, key, CA or client file that ksproxy keeps from local targets. The folder is checked again on every call, against the protected locations recorded by `start`. Its real path may be at most 400 bytes, and may not go through a link into `/proc`, `/dev` or `/sys`. Such a target is `SKIPPED` with the reason. `ksproxy check local NAME` shows it.

> [!IMPORTANT]
> If another inventory file cannot be read, is not valid JSON or is over 4 MiB, the files it names are not known, so **every local target is `SKIPPED`** (`cannot read FILE to protect the files it names`). `ksproxy reconnect` does not fix this: stop `start` and start it again.

- **A clean environment.** The program gets only `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR`. No `KSPROXY_*` variable reaches it.
- **A clean `PATH`.** Relative and empty entries, and entries inside a folder of a local target, are dropped. A file named `git` in the folder is never the `git` that runs.
- **Names in output.** The folder and the state folder show as `<folder>` and `<ksproxy>`. Output is cut at 256 KiB (or `maxOutputKiB`).
- **Health.** If the folder disappears, the health check logs `DOWN` with `folder is gone`, then `UP` with `folder is back`.

<details>
<summary>Every step in full, and the folders that cannot be a local target</summary>

1. **Plain words only, but the words you write.** The command is at most 4096 bytes, split on spaces and tabs, and may not hold a control character anywhere (a tab only between words). Every word must be made of the characters `A-Z a-z 0-9 _ @ % + = : , . / -`, and the first word may not start with `-`, unless a rule names that word: a word rule writes it as a literal token at that place, or a `regex(...)` rule writes it out (see [Regex rules](#regex-rules)). A word that `*`, `...` or an unwritten part of a regex matched is never named. So a rule `grep -E error|warn *` allows `grep -E error|warn app.log`, while `grep ...` refuses it for the `|`, as before. The program is started directly with an argument list (`spawn` without a shell, in `src/exec.js`), so a named word reaches the program exactly as written: no shell reads its quotes, `~`, `$`, pipes or redirects. A command that no rule allows and that is not plain never reaches the programs list or the reviewer: it is refused for its first character that is not plain (or a first word with `-`), as before, or, when a rule names those words, with the reason of that rule.
2. **A wildcard matches plain names and paths only, never a flag.** Both `*` and `...` match arguments that are a plain name or relative path: letters, digits and `_ . / -`, not starting with `-` (`a.txt`, `sub/b.txt`, `main..dev`, `20`, `.`). Everything else is refused with `not a plain argument`: every flag (`-l`, `--oneline`, `--since=2.days`, `-C`, `--upload-pack=sh`), an absolute path, `@`, `%`, `+`, `:`, `,` or `=` inside a positional, `--`, `-`, a `file:` URL. A flag is how a program is told to do something else (`git -C sub` changes the folder that later arguments resolve against; `--upload-pack=sh` names a program to run), so every flag the agent may use must be written literally into the rule: `ls -l ...`, `git log --oneline -n * ...`. A literal token is your own choice and is not checked (a rule such as `curl -d@/etc/hosts *` allows exactly what it says). For a word that a regex rule writes out, see [Regex rules](#regex-rules).
3. **Every plain value is checked.** The plain argument may not contain a `..` segment. Empty and `.` segments are dropped first (`a/./b` and `a//b` mean `a/b`; a trailing slash disappears, so `link/` is judged as `link`, not as a missing path under it; `.` and `./` name the folder itself). A plain argument longer than 512 bytes is refused (`argument too long`) before anything is joined. The result is joined to the real path of `cwd` (a folder is at most 400 bytes, see below), so the path the checks examine is never longer than the path the program opens; a joined path above 1000 bytes is refused with the same message as a backstop. The joined path is resolved so that links are followed in the order the system follows them (an existing path by its real path; a missing one by its nearest existing parent). A path that cannot be resolved is refused as `unresolvable link` (a dangling link, a loop or too many links), and one that cannot be examined is refused as `cannot be examined` (a name too long for the system, a folder you may not search). Only "does not exist" and "a file is in the way" let the check look at the nearest existing parent instead. A path that goes through a symbolic link into `/proc`, `/dev` or `/sys` is refused (`system link`), because such a link can resolve differently in ksproxy and in the command it starts. Neither the path nor its real path may be, contain or lie inside a protected location (`ksproxy files`): the ksproxy state folder, its configuration folder (each as recorded by `ksproxy start`, as written and by real path, letter case ignored on macOS and Windows) or any file that ksproxy keeps from local targets: a kubeconfig, a `caFile`, a Kafka client file, an `identityFile` (the key of an ssh target, of a `tunnel` or of a port forward), a known hosts file that a `UserKnownHostsFile` of `options` names, or an `extraCaFiles` entry named in any of your inventory files (the default `inventory.json` and every project file), during a run of `start`, the files of `--extra-ca-file`, and, while `ksproxy expose` runs, the file of its `--tls-key`. The real path must also be inside the real path of `cwd`; there is no switch that allows paths outside it. To let the agent read one file outside the folder, write it literally into a rule (`cat /etc/hosts`), which allows exactly that command. On macOS a real path is compared without a leading `/System/Volumes/Data` component, so both spellings of one file are the same file. When several rules match loosely, the refusal the agent sees is the most informative one, not `not a plain argument` when another reason exists. Two more checks come last, after the folder check:
   - **Protected path.** For each `protect` entry, taken as `<real cwd>/<entry>` and by its real path: the argument (as resolved, or by real path) may not be that path, lie inside it or contain it. Refusal: `the argument <value> is, lies inside or contains a path this target protects` (short `protected path`).
   - **Secret-looking name.** No part of the argument as written, and no part of its real path relative to the real `cwd`, may be a name that usually holds secrets. Refusal: `the argument <value> names a file or folder that usually holds secrets` (short `secret file`).
4. **The program names itself.** The first token is the program. Every allow rule of a local target must start with a literal program name (never `*` or `...`), so the program is always chosen by you and is exempt from the path checks: `venv/bin/python`, a link to a system interpreter, keeps working.
5. **The allowlist.** The tokens must match one of the target's rules, as described under [Rule tokens](#rule-tokens) and in [RULES.md](../RULES.md#rule-tokens), in order. The first rule that matches and whose wildcard arguments pass the checks above allows the call; for a regex rule the words that it writes out must pass their own checks too (see [Regex rules](#regex-rules)). If a rule matches but its arguments are refused, the next rule is tried, and when none allows it the most useful refusal is reported (a specific reason rather than `not a plain argument`). `"any"` is refused here too, in case a session file was edited. A call that no rule allows and whose program is in the target's `programs` list is checked as described in "Listed programs inside chosen paths".

Folders that cannot be a local target: when `start` opens the target (and in `ksproxy check local`, and again on every call, against the protected locations recorded by `start`) the real path of `cwd` must not be the filesystem root, your home directory or a parent of it (`folder is too broad: pick a project folder, not <cwd>`), nor equal, contain or lie inside ksproxy's state folder or configuration folder (`folder overlaps ksproxy's own files`), nor contain a file that ksproxy keeps from local targets: a kubeconfig, a `caFile`, a Kafka client file, an `identityFile` (the key of an ssh target, of a `tunnel` or of a port forward), a known hosts file that a `UserKnownHostsFile` of `options` names, or an `extraCaFiles` entry named in any of your inventory files (the default and every project file), during a run of `start` or `doctor`, the files of `--extra-ca-file`, and, while `ksproxy expose` runs, the file of its `--tls-key`. The refusal is `folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory)`. The folder must also be resolvable and not go through a link into `/proc`, `/dev` or `/sys` (`folder cannot be resolved`), and its real path may be at most 400 bytes (`folder path is too long`). Such a target is `SKIPPED`, with those messages, or with `folder not found` or `not a directory`. The other inventory files are read as JSON without being checked; when one of them cannot be read or is not valid JSON, the files it names are not known, so every local target is `SKIPPED` with `cannot read <file> to protect the files it names`, before any of the checks above. When that file is not a regular file (a folder, a pipe or a device) or is larger than 4 MiB, the text ends in `: is not a regular file` or `: is larger than 4 MiB`, and the file is never waited for. The agent is not told which of them applies, only that the folder is not acceptable and that you can run `ksproxy check local <name>`, or `ksproxy check --project NAME local <name>` for a target of a project; that command, like `start`, shows you the detailed message. `ksproxy check local` applies the same checks and the same protected files of the inventory files as a live session; it cannot know the files named only on the command line of `start`. A reconnect does not change that skip: the protected files are worked out once, when `start` begins, so after you fix the inventory file that could not be read, `ksproxy reconnect` still skips the target with the same text. Stop `start` and start it again.

The program runs with `cwd` as its working folder and with only the minimal environment (`PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR`). Its `PATH` is built from the `PATH` that `ksproxy start` had, keeping only the absolute entries that are not inside the folder of any local target of the session: relative and empty entries (which would resolve against the folder), and entries that lie in a local target's folder or that a link leads into one, are dropped; if nothing is left it is `/usr/bin:/bin`. So a file named `git` in the folder is never the `git` that runs, but a rule that names a program with a slash (`./run.sh`, `venv/bin/python`) runs exactly that file. No `KSPROXY_*` variable and nothing else from your environment reaches the program. The folder and the state folder are replaced in the output by `<folder>` and `<ksproxy>`, as configured, as resolved and as the system spells it, and on macOS and Windows whatever the letter case; a path is replaced only where no letter, digit, `_`, `.` or `-` follows it (a folder `/work/app` is not replaced inside `/work/apple` or `/work/app.log`); a path is replaced whole even where the output limit (256 KiB, or the `maxOutputKiB` of the target) cuts the text. `list_targets` never shows `cwd`. If the folder disappears the health check logs `DOWN` with `folder is gone`, and `UP` with `folder is back` when it returns.

The program does not outlive what started it. It is killed when `ksproxy mcp` gets `SIGTERM`, `SIGINT` or `SIGHUP`, or when the agent is gone and an answer cannot be written. It is also killed, within about a second, when `ksproxy start` ends or another session takes its place: the agent then gets `REFUSED (local NAME): the session stopped during the call`, and the log has that entry. `ssh` and `kubectl` calls end in the same way.

</details>

## Rule tokens

A local rule uses the tokens of [RULES.md](../RULES.md#rule-tokens), with these limits:

| Token | Matches in a local rule |
|---|---|
| `*` | one plain name or relative path |
| `...` | never a word that starts with `-`, and only plain names and relative paths: write every flag into the rule |

## Regex rules

- **Start with the program,** written literally (`\.` for a dot). When the rule matches, the first word must be that program.
- **A word the pattern writes out is named.** It stands alone, with a plain space or an end of the pattern on each side. It may be a flag, may hold any character but a control character, and may be a secret-looking name: `regex(git log --oneline)` allows `git log --oneline`, and `regex(cat \.env)` allows `cat .env`. [RULES.md](../RULES.md#rule-tokens) has the details.
- **A written word is still checked as a path,** with each value it carries (cut at `=`, `:`, `@`, `,`, `+` and `%`), but not for secret-looking names. So `regex(cat /etc/hosts)` and `regex(cat --file=/etc/hosts)` are refused, while the word rule `cat /etc/hosts` allows its command.
- **A word that starts with `~` is refused** (`home folder`): a program may read it as your home folder. Write the path out in full, or use a word rule.
- **Every other word** is checked like a word that `*` matched. `regex(cat \S+)` refuses `cat .env` (`secret file`) and `cat -n` (`not a plain argument`).

> [!WARNING]
> Write out only what you would run yourself. ksproxy cannot know the forms that a program reads on its own, such as a git path setting that starts with `%(prefix)/`.

<details>
<summary>What counts as written, the values, and the flags that are always refused</summary>

- **On a local target** a regex rule must start with the program name, written literally (`\.` for a dot). When it matches, the first word must be that program.
- **A word that the pattern writes out is named.** A word counts as written only when it stands alone: a plain space or an end of the pattern on each side, looking past the brackets of a group and `|`, and some way of matching the pattern puts the argument at that place. `regex(cat \.env)`, `regex(cat (\.env|notes))` and `regex(git log (--oneline)?)` name the word (a group that may be skipped counts when that way uses it). A word that touches an open part of the pattern on either side, also through the brackets of a group, is not written: `regex(cat \S*\.env)` and `regex(cat (\S*)\.env)` (before), `regex(cat \.env.*)` and `regex(cat (\.env)?\S*)` (after) do not name `.env`. [RULES.md](../RULES.md#rule-tokens) has the details for every kind. Such a word may be a flag, may hold any character but a control character, and may be a name that usually holds secrets: `regex(git log --oneline)` allows `git log --oneline`, and `regex(cat \.env)` allows `cat .env`. It may hold characters that are not plain (`;`, `{`, `"`, `|`, `$`): no shell reads them on a local target, since the program is started with its words as they are, and the `programs` mode still refuses them. ksproxy checks a written word and its values as paths, and cannot know the forms that a program reads on its own: a path setting of git that starts with `%(prefix)/`, or a `~` after a `;` or inside quotes that a program expands itself, is not seen as such, so write out only what you would run yourself.

- **A written word and its values are still checked as paths.** The word itself and each value it can carry are checked as a word of step 3 is, but for the secret-looking names. The values are: every part of the word cut at `=`, `:`, `@`, `,`, `+` and `%` (as for a listed program), the text after each of those characters (`--file=a=b` opens `a=b`), and for a short flag (one `-`) every tail from its third character on, since `-oout` can mean `-o out`. An empty part is not a path and is skipped (`-d=`, `--format=`). The word and each value may not start with `~`, since the check would read `~/x` as a folder named `~` inside `cwd` while a program may read it as your home folder (git does, for a path setting given with `-c`): such a word is refused with `the argument VALUE starts with "~", which a program may read as your home folder: write the path out in full, or use a word rule` (short `home folder`). Each value must stay at most 512 bytes, hold no `..` part, lead through no link outside the folder, into `/proc`, `/dev` or `/sys` or that cannot be resolved, and may not be ksproxy's files or be, lie inside or contain a `protect` entry. With `paths`, each value that is a path (the word itself too, but not for a flag) must lie inside them. So `regex(cat /etc/hosts)`, `regex(cat --file=/etc/hosts)`, `regex(cat -f/etc/hosts)`, `regex(cat --x=a:/etc/hosts)` and, with `keep.txt` in `protect`, `regex(cat a=keep\.txt)` and `regex(cat --x=a,keep\.txt)` are refused, while the word rule `cat /etc/hosts` allows its command.
- **Some written flags are always refused by a regex rule.** A value that is `.` is the folder itself, so `regex(cut -d\. -f1 a\.txt)` is refused on a target with a `protect` entry (the folder contains it) or with `paths` that do not cover the whole folder. A value glued to a short flag is checked with every tail, so one that holds a `/` always has a tail that starts with `/`, outside the folder: a sed script `-es/a/b/` and a search pattern `-e/api/` are refused, and so is `-fdocs/a.md` (its tail `/a.md`). Give the value as its own word (`-e s/a/b/`), or write the command in a word rule, whose literals skip every check (`cut -d. -f1 *`, `sed -es/a/b/ *`).

</details>

## Listed programs inside chosen paths

`"programs": ["cat", "grep", "ls"], "paths": ["docs"]` lets the agent run those programs **with any flags, as you,** while every path a command names stays inside `paths`. You name programs, not command patterns.

```json
{
  "name": "docs",
  "cwd": "~/projects/shop",
  "programs": ["cat", "grep", "sed", "ls", "head", "wc"],
  "allow": ["git status", "git diff ..."],
  "paths": ["docs", "README.md", "assets/*.png"],
  "protect": ["docs/private"]
}
```

- **Rules of `allow` come first.** `git status` is allowed by its own rule even when `git` is not in `programs`. With `paths`, a wildcard argument of that rule must also lie inside `paths`.
- **Words that are not paths are free,** and a command with no path (`grep -r word`) reads the whole folder.
- **Never reviewed when refused.** A call whose program is in `programs`, and that a check refuses, never goes to the reviewer.

> [!WARNING]
> **A program that can act as you** (a shell, an interpreter, a network client, an archive program) gives away your whole account. `start` and `check` warn when you list one. A program can do more than its arguments say, and the agent can write a file and have a program read it as instructions.

### The inventory rules

- **`programs`:** 1 to 50 bare names (letters, digits and `_ . + -`, not starting with `-`, no `/`), none twice. It needs `paths`.
- **`paths`:** 1 to 50 entries, each 1 to 512 bytes, relative to `cwd`: no leading `/` or `~`, no `..`, no control character, cleaned like a `protect` entry. `*` is any characters inside one name (names that start with a dot too), `**` any number of folders (as a whole part only), `.` the whole folder. `paths` is allowed without `programs`: it then limits the wildcard arguments of the rules.
- **`allow`:** `"allow": "any"` is still an error, and so is every rule that starts with `*` or `...` (`* ...` included).
- **`review`** is allowed with `programs`.
- **Clean-up of an entry.** Empty and `.` parts are dropped (`./a//b` is `a/b`). No repeats after that.

<details>
<summary>The errors, word for word</summary>

The errors read, with `local "docs"` before each:

| Error | When |
|---|---|
| `programs: must be a list of 1 to 50 program names, for example ["cat", "grep"]` | `programs` is not a list, is empty or has more than 50 entries |
| `programs[N]: must be a bare program name: letters, digits and _ . + -, not starting with "-", and no "/"` | an entry is not such a name, for example `./run.sh` or `/usr/bin/cat` |
| `programs[N]: NAME is listed twice` | a repeat |
| `programs: needs "paths", the files and folders its commands may name` | `programs` without `paths` |
| `allow[N]: a local rule must start with the program name` | a rule that starts with `*` or `...` |

Without `programs`, `paths` limits the wildcard arguments of the listed rules (below). A target with listed rules and no `paths` or `programs` works exactly as before.

</details>

### Which checks apply

A call that no rule allows, and whose first word is exactly one of `programs`, goes through these steps. The first failure refuses it.

1. The plain words check.
2. **The program** is the first word, written exactly as listed (`CAT` is not `cat`), found on the clean `PATH`. A program given as a path is never taken from `programs`.
3. **No refused option** of the program (see [Options that are refused](#options-that-are-refused)).
4. **Every argument that is a path** passes the path checks, is a plain relative path, and lies inside `paths`.

A call that no rule allows and whose program is not in `programs` is refused, and the reason names the programs.

<details>
<summary>The full text of these steps, and the refusal that names the programs</summary>

The rules of `allow` are tried first, in order, as in steps 1 to 5 above. A call that a rule allows is checked exactly as before, and when `paths` is given, every wildcard argument of that rule that is a path must also be inside `paths`. So `git status` is allowed by its own rule even when `git` is not in `programs`.

A call that no rule allows, and whose first word is exactly one of `programs`, goes through these steps. The first failure refuses the call with a short reason in the log:

1. The plain words check of step 1.
2. **The program** is the first word, written exactly as listed (`CAT` is not `cat`). It is found on the clean `PATH` described above, so a file in the folder never replaces it. A program given as a path (`./run.sh`, `/usr/bin/cat`) is never taken from `programs`, because a name in the list holds no `/`.
3. **No option of the program may be on the refused list** below.
4. **Every argument that is a path** passes the checks of step 3 (no `..`, the length limits, resolving, no system link, not ksproxy's files, inside the real `cwd`, not `protect`ed, not a secret-looking name), is a plain relative path (letters, digits and `_ . / -`, not starting with `/` or `-`), and then is inside `paths`.

A call whose program is in `programs` and that these steps refuse is never sent to the reviewer. A call that no rule allows and whose program is not in `programs` is refused as before, and the reason also names the programs: `not on the allowlist for this target. Allowed: git status; git diff ...; the program wc is not one of its programs: cat, grep, sed, ls, head`.

No program is refused for being listed: you chose it. When a listed program can act as you, ksproxy warns (see "What the owner and the agent are told").

</details>

### When a path is inside `paths`

A path is inside when it, or a folder above it up to `cwd`, matches an entry: `docs` covers everything under `docs`, `docs/*` everything under each entry of `docs` (`docs/.cache` too), `**/*.md` the Markdown files at any depth and what is under them. The match is made on the real path, after links are followed, without regard to letter case on macOS and Windows.

### Which arguments are paths

- **Which words:** each positional argument, the value after `=` of a long flag (`--output=out/x`), and every tail of a short flag from its third character (`-oout` gives `out`, `ut` and `t`).
- **After `--`** every word is checked whole and also as a flag would be.
- **A word is a path** when it contains `/`, or when it, or a part after `=`, `:`, `@`, `,`, `+` or `%`, starts with `.` or names an existing entry of `cwd`.
- **Every other word is free:** a search word, a number, a name that does not exist yet.

> [!TIP]
> Give a path as its own word: `-o out/x` is checked as one path, while `-oout/x` is checked with every tail.

<details>
<summary>The case of <code>sort -T -- -onotes</code> and the paths that look like words</summary>

- Each positional argument, the value after `=` of a long flag (`--output=out/x`), and every tail of a short flag from its third character on (`-oout` gives `out`, `ut` and `t`). After `--` every word is checked whole and also as a flag would be, because `--` can be the value of the flag before it: `sort -T -- -onotes` takes `--` as its folder for temporary files and writes `notes`.
- Such a word is a path when it contains `/`, or when the whole word or any part of it after `=`, `:`, `@`, `,`, `+` or `%` starts with `.` or names an existing entry of `cwd`. So `prod+creds` is a path when an entry of that name exists, although neither `prod` nor `creds` does, and it is then refused as not a plain path.
- Every other word (a search word, a number, a name that does not exist yet) is free.

So give a path as its own word: `-o out/x` is checked as one path, while `-oout/x` is checked with every tail, and a tail that is outside `paths` refuses the call.

</details>

### Options that are refused

A listed program may not use an option that runs other code or reaches outside the paths. The list is a best effort. A rule of `allow` that writes the option out is tried first, and allows it.

| Program | Refused |
|---|---|
| `find` | `-exec`, `-execdir`, `-ok`, `-okdir` |
| `tar` | `-I`, `-F`, `-P`, `-C`, `-T`, and more; every argument that holds `:` |
| `cpio`, `pax` | `--insecure` and `--rsh-command` (cpio); every argument that holds `:` |
| `zip` | `-TT`, `--unzip-command` |
| `unzip` | `-:` |
| `sort`, `split`, `install`, `sdiff`, `diff3` | the option that names a program to run |
| `sed` | a script that runs a command or reads or writes a file; a script from `-f` |

<details>
<summary>The full list, the shortened forms, and the refusal texts</summary>

These options are refused for a listed program. A rule of `allow` that writes the option out is tried first, so it allows the command, and the refusal ends with `no rule of this target names it`. This list is a best effort, like the list of programs that can act as you: a program can have other options that run code or reach outside the paths, and ksproxy does not know every program. A long option is refused under any shortened form (`--to-com=x`), because GNU programs accept any start of a long option, with its value after `=` or as the next word. An exact option of the same program that only shares a start with a refused one is not refused: `tar --checkpoint=1`, `tar --file=docs/a.tar`, `sort --check` and `install --strip` work. A refused short letter is refused anywhere in a group of short flags (`-xPf`), also in a value glued to the group (`-fdocs/T.tar`), and for `tar` also in its first argument without a dash (`tar xPf`). `gtar`, `gnutar`, `bsdtar`, `gfind`, `gsed`, `gsort`, `gsplit`, `ginstall` and the like follow the rules of their program.

| Program | Refused |
|---|---|
| `find` | `-exec`, `-execdir`, `-ok`, `-okdir` |
| `tar` | `-I`, `-F`, `-P`, `-C`, `-T`, `--to-command`, `--use-compress-program`, `--checkpoint-action`, `--info-script`, `--new-volume-script`, `--rsh-command`, `--rmt-command`, `--absolute-names`, `--absolute-paths`, `--directory`, `--cd`, `--files-from`, `--insecure`, and every argument that holds `:` |
| `cpio` | `--insecure`, `--rsh-command`, and every argument that holds `:` |
| `pax` | every argument that holds `:` |
| `zip` | `-TT`, `--unzip-command` |
| `unzip` | `-:` |
| `sort` | `--compress-program` |
| `split` | `--filter` |
| `install` | `--strip-program` |
| `sdiff`, `diff3` | `--diff-program` |
| `sed` | a script whose command is `e`, `w`, `W`, `r` or `R`, or an `s` command with the flag `e` or `w`; a script read from a file with `-f` or `--file` |

`tar`, `cpio` and `pax` read an archive name with `:` as a remote archive (`HOST:FILE`) that they reach through another program. ksproxy cannot tell the archive name apart from the other words, so every argument with `:` is refused for these programs. `-P`, `--absolute-names`, `--absolute-paths` and `--insecure` let tar write outside `cwd`, and `--insecure` lets cpio do the same; `sort --compress-program`, `split --filter`, `install --strip-program` and `--diff-program` name a program that the program runs; `-C`, `--directory` and `--cd` change the folder that later names resolve against; `-T` and `--files-from` read names from a file. sed scripts are read both as GNU sed and as BSD sed read their arguments. Write a sed script with another separator than `/` (`s,a,b,`), since a word with `/` is a path.

The refusals read `the option OPTION of PROGRAM can run other code or reach outside the paths: no rule of this target names it` (short `option refused`), `the argument VALUE holds ":", which PROGRAM can read as a remote archive (HOST:FILE): no rule of this target names it` (`remote archive`), `the sed script SCRIPT runs a command, or writes or reads a file of its own: no rule of this target names it` and `a sed script read from a file cannot be checked, so -f and --file are refused: no rule of this target names it` (`sed script refused`), `the argument VALUE is not a plain relative path: a path is made of letters, digits and _ . / - and does not start with / or -` (`not a plain path`), and `the argument VALUE is outside the paths this target allows: PATHS` (`outside paths`).

</details>

### Programs that can act as you

These programs can run other code, reach the network, read other processes or your data, or use your saved logins. Listing one is allowed, but `ksproxy start` and `ksproxy check` print a warning that names each one. The list is a best effort: a program that is not on it can still act as you.

- **Shells and interpreters:** `sh`, `bash`, `zsh`, `python`, `perl`, `node`, `awk` and more.
- **Programs that run other programs, and privileges:** `env`, `xargs`, `timeout`, `sudo`, `su`.
- **Network clients and data tools:** `curl`, `ssh`, `rsync`, `psql`, `docker`, `kubectl`, `git`, `gh`, `aws`.
- **Build tools, package managers, editors, debuggers, document tools** (`pandoc`, `latex`), **and process and login tools** (`ps`, `kill`, `gpg`, `security`, `pbpaste`).
- **Archive programs:** `tar`, `unzip`, `zip`, `cpio`, `pax`, `ditto`. Leave them out of `programs` if that matters.

<details>
<summary>The full table, and how a name is compared</summary>

These programs can run other code, reach the network, read other processes or your data, or use your saved logins. Listing one is allowed, but `ksproxy start` and `ksproxy check` print a warning that names each one you listed. A name is compared by its base name in lower case, also without a version at its end (`python3.12`, `node20`, `gawk-5.1`) and without a leading `g`, `gnu` or `bsd` (`gnumake`, `gm4`), except that `gzip` and `gunzip` keep their `g`. Each of these names is also compared by its part before the first `-`, so `docker-buildx` counts as `docker` and `aws-sso` as `aws`.

| Kind | Programs |
|---|---|
| Shells | `sh`, `bash`, `rbash`, `zsh`, `dash`, `ksh`, `mksh`, `fish`, `csh`, `tcsh`, `pwsh`, `busybox`, `toybox` |
| Interpreters | `python`, `perl`, `php`, `lua` and every name that starts with one of them, `node`, `nodejs`, `deno`, `bun`, `ruby`, `irb`, `erb`, `tclsh`, `wish`, `expect`, `osascript`, `awk`, `gawk`, `mawk`, `nawk`, `R`, `Rscript`, `julia`, `java`, `jshell`, `groovy`, `scala`, `kotlin`, `swift`, `dotnet`, `ghci`, `runghc`, `erl`, `elixir`, `iex`, `guile`, `racket`, `sbcl`, `m4`, `dc`, `sqlite3`, `duckdb` |
| Programs that run other programs | `env`, `xargs`, `exec`, `command`, `nohup`, `nice`, `timeout`, `time`, `watch`, `stdbuf`, `setsid`, `script`, `parallel`, `flock`, `taskset`, `ionice`, `chrt`, `caffeinate`, `arch`, `sandbox-exec`, `open`, `xdg-open`, `xcrun`, `tmux`, `screen`, `entr`, `ssh-agent`, `crontab`, `at`, `batch`, `launchctl`, `systemctl`, `systemd-run`, `taskpolicy`, `lockf`, `prlimit`, `shortcuts`, `automator` |
| Privileges | `sudo`, `doas`, `su`, `pkexec`, `chroot`, `unshare`, `nsenter`, `runuser`, `setpriv`, `capsh`, `sg`, `newgrp`, `fakeroot` |
| Network clients | `curl`, `wget`, `nc`, `ncat`, `netcat`, `socat`, `ssh`, `scp`, `sftp`, `rsync`, `ftp`, `lftp`, `telnet`, `openssl`, `http`, `xh`, `aria2c`, `rclone`, `dig`, `nslookup`, `host`, `mail`, `mailx`, `sendmail`, `mutt`, `psql`, `mysql`, `mongosh`, `redis-cli`, `pg_dump`, `pg_dumpall`, `mysqldump` |
| Editors and pagers | `vi`, `vim`, `nvim`, `view`, `ex`, `ed`, `nano`, `pico`, `emacs`, `mg`, `micro`, `code`, `less`, `more`, `most`, `man` |
| Debuggers | `lldb`, `gdb`, `strace`, `ltrace`, `dtrace`, `dtruss`, `valgrind`, `perf` |
| Build tools and compilers | `make`, `cmake`, `ninja`, `bazel`, `meson`, `scons`, `gradle`, `mvn`, `ant`, `rake`, `cargo`, `go`, `cc`, `gcc`, `g++`, `c++`, `clang`, `clang++`, `javac`, `xcodebuild` |
| Package managers | `npm`, `npx`, `yarn`, `pnpm`, `corepack`, `pip` and every name that starts with it, `uv`, `uvx`, `poetry`, `conda`, `mamba`, `gem`, `bundle`, `bundler`, `composer`, `rustup`, `brew`, `port`, `apt`, `apt-get`, `dpkg`, `yum`, `dnf`, `rpm`, `apk`, `pacman`, `nix`, `nix-env`, `nix-shell`, `snap`, `flatpak`, `asdf`, `mise` |
| Document tools, which run filters or commands, or read any file | `pandoc`, `latexmk`, `tex`, `latex`, `pdftex`, `pdflatex`, `xetex`, `xelatex`, `luatex`, `lualatex`, `groff`, `troff`, `nroff` |
| Archive programs: an unpacked member can have an absolute name, or be a link that points anywhere, which a program that follows links then reads | `tar`, `unzip`, `zip`, `cpio`, `pax`, `ditto` |
| Other processes, your data and saved logins | `ps`, `pgrep`, `pkill`, `kill`, `killall`, `lsof`, `top`, `htop`, `security`, `defaults`, `pbpaste`, `pbcopy`, `log`, `dscl`, `gpg`, `ssh-add`, `op`, `vault`, `pass`, `gh`, `glab`, `aws`, `gcloud`, `gsutil`, `az`, `doctl`, `heroku`, `flyctl`, `vercel`, `terraform`, `pulumi`, `ansible`, `helm`, `kubectl`, `docker`, `podman`, `nerdctl`, `minikube`, `git`, `svn`, `hg`, `ksproxy`, `ssh-keygen`, `oc`, `k9s`, `stern`, `kubectx`, `kubens`, `argocd`, `flux`, `istioctl`, `docker-compose`, `aws-vault`, `sops`, `bw`, `tofu`, `terragrunt`, `ansible-playbook`, `mdfind`, `screencapture` |

The list is a best effort. A program that is not on it can still act as you in ways ksproxy does not know.

</details>

### Review

`review` may be used with `programs`. A call that no rule allows and whose program is not in `programs` goes to the reviewer. On a target with `paths`, the fixed checks also refuse every path of the reviewed command that is outside `paths`, and the model cannot approve such a path. A path is found by the test of [Which arguments are paths](#which-arguments-are-paths) for plain arguments, and for the tail of a simple flag that names an existing entry. A call of a listed program that a check refuses is never reviewed.

### What the owner and the agent are told

- **At start,** `ksproxy start` shows a `WARN` row that names the programs and the paths in full.
- **For a program that can act as you,** a second `WARN` row comes before the `UP` row. `ksproxy check` prints it as `WARNING: local "docs": ...`.
- **The agent** is told the programs, that they take any flags, the `paths`, and the refused options. `ksproxy check local NAME COMMAND` explains a refusal, and prints `ALLOWED by rule: programs: cat` for a call that a listed program allows.

<details>
<summary>The rows of <code>ksproxy start</code></summary>

When the target opens, `ksproxy start` shows a `WARN` row after its `UP` row that names the programs and the paths in full. The `UP` row counts the rules and the programs:

```text
KIND  STATUS   NAME  ALLOWED
loc   UP       docs  2 rules, 3 programs
loc   WARN     docs  programs cat, grep, sed may run with any arguments inside docs, README.md, assets/*.png
```

When a listed program can act as you, `ksproxy start` also shows a `WARN` row before the `UP` row, and `ksproxy check` prints it as `WARNING: local "docs": ...`:

```text
KIND  STATUS   NAME  ALLOWED
loc   WARN     docs  programs that can act as you: python3, ps; the agent can use them with your whole account
loc   UP       docs  2 rules, 5 programs
loc   WARN     docs  programs cat, grep, sed, python3, ps may run with any arguments inside docs, README.md, assets/*.png
```

`AGENT.md` and the tool notes tell the agent the listed programs, that they take any flags, that every path must be inside the `paths` shown, to give a path as its own word (a value glued to a short flag is checked whole), the options that are refused unless a command above writes them out, and that the other checks apply as before. `ksproxy check local NAME COMMAND` explains a refusal as it does for every local target, and prints `ALLOWED by rule: programs: cat` for a call that a listed program allows. The log shows the same rule.

</details>

### Limits of this mode

- **`HOME` is yours.** A listed program that reads saved logins can use them.
- **Free words** can still create or read a file in `cwd`: `touch notes` creates `cwd/notes`. A flag value that starts with `-` as its own word (`sort -o -notes`) is taken as a flag and is not checked.
- **Archive members are not checked.** An unpacked archive can hold names that land elsewhere inside `cwd`, `cpio` and `pax` can unpack a member with an absolute name anywhere you can write, and links that point anywhere, so a program that follows links (`grep -R`, `cp -RL`, `zip -r`) can read any file of yours through them.
- **A recursive command** reads everything below a path inside `paths`, and a command with no path argument works on the whole folder (`grep -r word`).
- **Output is not scrubbed** beyond the folder replacement.
- **There is no sandbox.** ksproxy does not follow what a program opens by itself. Paths outside `cwd`, any program (`* ...`), and `"allow": "any"` are not supported.

<details>
<summary>The full text of these limits</summary>

- A listed program runs with your environment's `HOME`, like every local command. A program that reads saved logins (the table above) can use them.
- Words that are not paths by the test above are free. A program can still create or read a file named by such a word in `cwd`: `touch notes` creates `cwd/notes` when `notes` does not exist yet. A flag value given as its own word that starts with `-` (`sort -o -notes`) is taken as a flag and is not checked.
- Archive members are not checked. An archive unpacked inside `paths` can hold names that land elsewhere inside `cwd`, and `cpio` and `pax` can also unpack a member with an absolute name where it says, anywhere you can write. An unpacked archive can also hold links that point anywhere, so a program that follows links (`grep -R`, `cp -RL`, `zip -r`) can then read any file of yours through them. This is why `tar`, `unzip`, `zip`, `cpio`, `pax` and `ditto` are in the table above. Leave them out of `programs` if that matters.
- A recursive command reads everything below a path inside `paths`, and a command with no path argument works on the whole folder (`grep -r word`).
- Output is not scrubbed beyond the folder replacement described above.
- There is no sandbox. ksproxy does not follow what a program opens by itself. Paths outside `cwd`, any program (`* ...`), and `"allow": "any"` are not supported.

</details>

## Protected paths and secret-looking names

Two checks run at the end of path checking: **protected path** and **secret-looking name**. They run on every wildcard argument, every plain argument of a reviewed command, and every path of a listed program. **No model answer can override them.**

- **A literal skips both.** A path written into a word rule is exempt from both.
- **A written word of a regex rule** is exempt from the secret-looking names only. It and each of its values still meet the `protect` check.
- **A reviewed command:** a value glued to a flag (`-oout`) is checked when its tail (`out`) names an existing entry or a `protect` entry.

### The `protect` field

```json
{
  "name": "infra-vault",
  "cwd": "~/projects/infra",
  "allow": ["cat *", "grep -r * *", "ls ..."],
  "protect": ["secrets", "deploy/key.txt"]
}
```

- **What it does.** With `"protect": ["secrets"]`, `cat secrets/token`, `ls secrets` and `grep -r x .` are refused. `grep -r x src` works.
- **Plain paths.** `*` and `**` are not special. The path does not have to exist: an entry for a file that appears later protects it from then on.
- **Letter case is ignored** on every system, because a Linux folder can sit on a case-insensitive mount. `cat SECRETS/token` is refused everywhere.
- **Local targets only.** On an ssh or Kubernetes target `protect` is an error (unknown key).
- **Each entry:** 1 to 512 bytes, no control character, relative to `cwd`, no leading `/` or `~`, no `..` part, and it may not name the folder itself. A list holds 1 to 50 paths, no repeats.

### Names that usually hold secrets

Each part of a path is judged by its name, without regard to letter case.

- **Exact:** `.env`, `.envrc`, `.npmrc`, `.netrc`, `.pgpass`, `credentials`, `kubeconfig`, `id_rsa`, `id_ed25519` and more.
- **Folders:** `.ssh`, `.aws`, `.gnupg`, `.kube`, `.azure`.
- **Starts with `.env.`:** unless the name ends with `.example`, `.sample`, `.template` or `.dist`.
- **Ends with:** `.env`, `.pem`, `.key`, `.p12`, `.pfx`, `.jks`, `.tfstate`, `.tfvars` and more.

`id_rsa.pub`, `credentials.md` and `mykubeconfig.txt` are not secret-looking. The list is fixed and has no switch.

<details>
<summary>The full list of names</summary>

| Kind | Names |
|---|---|
| Exact | `.env`, `.envrc`, `.npmrc`, `.pypirc`, `.netrc`, `.pgpass`, `.my.cnf`, `.git-credentials`, `.htpasswd`, `.dev.vars`, `.vault-token`, `.s3cfg`, `.terraformrc`, `credentials`, `credentials.json`, `kubeconfig`, `secrets.toml`, `id_rsa`, `id_dsa`, `id_ecdsa`, `id_ed25519`, `id_ecdsa_sk`, `id_ed25519_sk` |
| Folders (exact) | `.ssh`, `.aws`, `.gnupg`, `.kube`, `.azure` |
| Starts with `.env.` | Secret-looking, unless the name ends with `.example`, `.sample`, `.template` or `.dist` |
| Ends with | `.env` (as in `prod.env`), `.pem`, `.key`, `.p12`, `.pfx`, `.jks`, `.keystore`, `.ppk`, `.kdbx`, `.kubeconfig`, `.tfstate`, `.tfstate.backup`, `.tfvars`, `.tfvars.json` |

`.env.example` and its siblings are not secret-looking, also with a part in between (`.env.local.example`). Public key files such as `id_rsa.pub` are not either. Names such as `credentials.md` and `mykubeconfig.txt` are not. The list is fixed and has no switch.

</details>

### The warning at start

The name check does not look below a folder that you pass. So `ksproxy start` lists the names at the top of each local folder and shows one `WARN` row for each target. It names up to three secret-looking names that are not in `protect`, then `and N more`. A folder that cannot be listed gives no line.

```text
KIND  STATUS   NAME   ALLOWED
loc   WARN     infra  holds .env, server.pem: list them in "protect" to also refuse commands given the whole folder
```

### To open one file

Write the path into a rule as it is: `cat .env.production` allows exactly that command. This is your own written choice. The same holds for a path in `protect`.

### What the agent sees

`AGENT.md` has one fixed line for every local target. The refusal names the agent's own argument and the kind of refusal. The `protect` list is not shown in refusals or in `list_targets`. The log shows `[protected path]` or `[secret file]`.

<details>
<summary>The fixed line, and the refusal texts</summary>

`AGENT.md` has one fixed line for every local target: files that usually hold secrets are refused unless an allowed command names the file exactly, and paths the user protected unless an allowed command that is not a `regex(...)` rule names the path exactly. The refusal names the agent's own argument and the kind of refusal. The `protect` list is not shown in refusals or in `list_targets`. `ksproxy check local <name> <command>` prints the same refusals. The log shows `[protected path]` or `[secret file]`.

The refusals read `the argument <value> is, lies inside or contains a path this target protects` (short `protected path`) and `the argument <value> names a file or folder that usually holds secrets` (short `secret file`).

</details>

## The honest limits

> [!WARNING]
> The check sees arguments, not what a program opens by itself. Allow only programs and flags you would run on that folder yourself.

- **A program opens files by itself.** It can read other files through its own configuration, includes, environment variables (including `HOME`) or a file whose content names another file.
- **A flag you write into a rule is your choice,** including one that runs a command or changes directory. A literal in a rule is exempt, so `curl -d@/etc/hosts *` allows exactly what it says.
- **A recursive program reads everything in the folder.** `grep -r` and `ls -R` walk all of it; only the argument is checked. One that follows links (`grep -R`, `ls -L`, `find -L`) also leaves the folder through links inside it.
- **Some programs execute code they find in the folder or your home configuration.** `git` runs helpers and hooks, `terraform plan` runs data sources, `make` and `npm` run scripts. Allowing such a program lets whatever is in the folder run as you.
- **Write plus run lets the agent run its own code.** For example `tee ...` plus `./run.sh`, or a `git` rule plus a writable `.git/hooks`.
- **A secret-looking name below a folder you pass is not seen.** `grep -r x apps` reads `apps/api/.env`. Only a `protect` entry gets the "contains" check. List such files in `protect`.
- **A program that reads files without being told the name is not stopped.** `git diff`, `git log -p` and `git grep` print a tracked secret.
- **A secret under an ordinary name is not known.** A `notes.txt` with a password is refused only when you list it in `protect`.
- **A word that looks like a secret name is refused even when it is not a path.** `grep id_rsa src` is refused as `secret file`. Write the command into a rule if you need it.
- **The built-in list is a guess** at common names, not a guarantee.
- **Output is not scrubbed.** A secret that a program prints reaches the agent.
- **Hard links cannot be detected,** also for `protect` entries.
- **A file can change between the check and the program opening it** if something else with local write access is racing it.
- **A program that detaches from its process group (`setsid`) survives the timeout kill.**
- **An agent that can edit the session files can remove `protect` there,** as it can widen `allow`.
- **Protected locations are those recorded by `ksproxy start`,** not whatever the agent host's environment says: ksproxy's own state and configuration folders and every kubeconfig and other protected file of the inventory, such as an `identityFile`. If you later move one of these, start a new session.
- **ssh and Kubernetes targets are not covered.** A server has no folder here; only the rules decide.

<details>
<summary>Limits of the system: letter case, hard links, races, <code>setsid</code></summary>

- **Letter case on macOS.** The folder check treats names that differ only in letter case as the same, as on the default case-insensitive volume; on a case-sensitive volume this can make it refuse a path that is really elsewhere, or treat two different names as one.
- **Hard links inside the folder cannot be detected,** also for `protect` entries. A hard link to a file elsewhere looks like any other file in the folder.
- **A file can change between the check and the program opening it** if something else with local write access is racing it; such a process is already outside this tool's protection.
- **A program that detaches from its process group (`setsid`) survives the timeout kill.** The timeout stops the program and its children in the same group, not one that left it.

`"any"` is refused for local targets on purpose; list the commands, or list programs with `programs` and `paths`.

</details>

## Block rules

A `block` rule refuses a command whatever `allow` holds. `block` never allows anything.

```json
{
  "name": "shop-clean",
  "cwd": "~/projects/shop",
  "allow": ["git status", "git log ...", "cat *", "rm *"],
  "block": ["rm ...", "regex(.*secrets.*)"]
}
```

- **The text.** `blocked for this target by the rule block[N]: RULE`, short text `blocked`.
- **Never reviewed.** A reviewer cannot approve a blocked command. A rule that matches, a rule that writes a flag out, a `regex(...)` rule, `programs` and `review` change nothing.
- **Tried early.** Right after the command is split into words, before the plain-words check. A command that is empty, over 4096 bytes or holds a control character gets its own refusal first. A target whose folder is not acceptable refuses every command with its own text.
- **The first word may be a wildcard.** `*` blocks every command of one word, `* ...` every command whose program does not start with `-`, `...` every command.
- **Slow patterns.** A `regex(...)` block rule that takes over 100 ms counts as matching. Every `regex(...)` block rule also blocks a command whose words joined are over 1000 characters (an emoji counts as two).
- **Forms it does not see:** the same file by another path (`cat a` and `./a`), a program by its full path, `env rm a`, `xargs`, another letter case, and a flag under `*` (`rm *` does not block `rm -rf x`). See the fold below.
- **A rule that allows nothing** gets a warning. In the example, `rm *` is dead, because `rm ...` blocks every command it matches:

```text
WARNING: local "shop-clean": allow[3]: this rule never allows anything: block[0] blocks every command it matches
```

- **The agent is told** with one line in the notes of the target. `list_targets` gives `block`.

> [!IMPORTANT]
> The folder limits, `protect` and a narrow `allow` are the main guard. `block` is a second one: a list of words, so it is only as strong as `allow` is narrow.

To refuse a word wherever it stands in the command, write `regex(.*WORD.*)`, for example `regex(.*secrets.*)`.

<details>
<summary>What a block rule sees, in full</summary>

`block` is an optional list of rules, written like the rules of `allow` (word rules and `regex(...)` rules). A command that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that writes its flags out, a `regex(...)` rule, the `programs` list and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`. It is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every command as before. With `block`, a command is either refused with this text, or decided exactly as it would be without the field: `block` never allows anything.

- **What a block rule sees.** The very words that the command is split into, the program first (`cat a`, `ls -l sub`), matched the same way as in `allow`: `*` is one word, `...` is the rest, and a `regex(...)` rule is matched on the words joined by single spaces. A block rule is tried right after the command is split into words, and before the check of plain words, the rules, the `programs` list and the review. So a command that is empty, longer than 4096 bytes or holds a control character gets its own refusal, and every other command that a block rule matches gets the block text, also one that is not plain (`cat a|b` is blocked by `cat ...`) and one that names a path outside the folder. The folder check comes first: a target whose folder is not acceptable refuses every command with its own text. The `programs` list is judged on the same words, so a command of a listed program is blocked the same way.
- **The first word may be a wildcard.** A rule of `allow` must start with the program name; a block rule may start with `*`, `...` or a `regex(...)` pattern that names no program: `*` matches exactly one word, so `*` blocks every command of one word (`cat`, not `cat a`); `* ...` blocks every command whose program word does not start with `-`; `...` blocks every command. A block rule opens nothing, so the reason for the rule of `allow` does not apply.
- **Slow patterns and long commands.** A `regex(...)` block rule that takes longer than 100 ms on a command counts as matching: the command is refused, and the text says that the rule was too slow. A command whose words joined are longer than 1000 characters is also refused by every `regex(...)` block rule, whatever the pattern says (the limit is 1000 characters, where a character outside the basic set, such as an emoji, counts as two; a command may be up to 4096 bytes, so this can happen on this kind); a word rule is not affected. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that allows nothing.** When a block rule matches every command that a rule of `allow` matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] blocks every command it matches`. A `regex(...)` rule is judged only against a rule with the same text: no warning when it is not sure.
- **The agent is told.** The notes of the target hold one line after the allowed commands: `- Blocked commands: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty, and the session file records it, so the proxy decides with the same list.
- **One judgement.** `decide` is the only place that judges a command of this kind: a command that a reviewer approves, a command of the `programs` list and `ksproxy check` all go through it, so no second check is needed.


</details>

<details>
<summary>The forms a block rule does not see</summary>

These forms are pinned by tests in `test/local-block.test.js`. The list gives examples, not every form.

- **The same file by another path.** The words are compared as written, and the files are never looked at. `cat a` does not block `cat ./a`, and does not block `cat alias` when `alias` is a link to `a` (links that stay inside the folder are followed by the check of paths, not by a block rule). `cat x/../a` is refused by the check of paths anyway (a path with `..`), with its own text, unless a rule matches its words (`cat ...`). Write the rule with the path as the agent may write it, or use `cat ...` or a `regex(...)` rule.
- **A program by its full path.** `cat a` does not block `/bin/cat a`, and `/bin/cat ...` does not block `cat a`. A rule that runs a file of the folder names it with its path: `run.sh` does not block `./run.sh`.
- **A program that runs another.** The words are the program and its arguments. Under `env ...` or `xargs ...`, the command `env rm a` has the words `env rm a`, so `rm ...` and `regex(rm.*)` do not see it. Block the program (`env ...`, `xargs ...`) or use `regex(.*rm.*)`.
- **Letter case.** The words are compared as written, so `cat *` does not block `CAT a`, and `regex(.*cat.*)` does not see `CAT`.
- **`*` and flags.** A `*` is one word that does not start with `-`, as in `allow`: `rm *` does not block `rm -rf x`. To block whatever follows, end the rule with `...`. A flag written `--max-count=3` is another word than `--max-count 3`, and `-n` is another than `--max-count`: a rule must write the form that the agent uses.
- **An empty word, a space inside a word.** The command is split on spaces and tabs, so no word is empty and none holds a space: `regex(cat  a)` (two spaces) never matches, while `regex(cat a)` matches `cat  a`, which has the words `cat` and `a`. A regex rule never sees a line break (a control character is refused before it).
- **A single dot.** A dot of a pattern counts one UTF-16 unit, so `regex(cat a.)` does not match a word that ends in one character outside the first plane (an emoji).
- **What the words do not hold cannot be blocked.** What a program opens by itself, the files below a folder that it is given, a file named inside another file, and the folder `cwd` are not in the words.

To refuse a word wherever it stands in the command, write `regex(.*WORD.*)`, for example `regex(.*secrets.*)`: it sees the program and all arguments.

</details>

## Examples

A folder on your own machine. The commands run as you, so this is the riskiest kind. `"allow": "any"` is refused, and a wildcard never matches a flag.

**Read-only:** look at a repository.

```json
{
  "name": "shop-repo",
  "cwd": "~/projects/shop",
  "description": "shop source, read only",
  "allow": [
    "git status",
    "git log --oneline -n * ...",
    "git diff ...",
    "ls -l ...",
    "cat *",
    "grep -rn * src"
  ],
  "protect": ["config/secrets"]
}
```

- **Can do:** see the git state, the history and the changes, list folders, read one file at a time, and search `src`.
- **Allowed:** `ksproxy check local shop-repo git log --oneline -n 20` prints `ALLOWED by rule: git log --oneline -n * ...`.
- **Refused:** `ksproxy check local shop-repo cat config/secrets/stripe.json` prints `DENIED: the argument config/secrets/stripe.json is, lies inside or contains a path this target protects`.
- **Refused:** `ksproxy check local shop-repo cat certs/server.key` prints `DENIED: the argument certs/server.key names a file or folder that usually holds secrets`.
- **Refused:** `ksproxy check local shop-repo cat ../etc/passwd` prints `DENIED: the argument ../etc/passwd contains ".."`.
- **Safety:** every path must stay inside the folder, but a program can still read what its own configuration names. `git` reads its configuration and hooks from the folder: allow it only on a repository you trust. `git diff` prints a tracked secret, also one inside `protect`, and `grep -rn word src` reads every file below `src` (a `src/.env` too). Keep secrets untracked and out of `src`.

**Read and write:** a few listed programs may change files in one folder.

```json
{
  "name": "shop-docs",
  "cwd": "~/projects/shop",
  "description": "may change files in docs; new names can land in the folder root",
  "allow": ["git status", "git diff ..."],
  "programs": ["ls", "cat", "grep", "mkdir", "cp", "mv"],
  "paths": ["docs"],
  "protect": ["docs/private"]
}
```

- **Can do:** run `ls`, `cat`, `grep`, `mkdir`, `cp` and `mv` with any flags; every path the command names must be inside `docs`. A new name without a `/` (`cp docs/a.md notes`) lands in the folder root, and a command with no path (`grep -r password`) reads the whole folder, `protect` entries and secret-looking files included. Also `git status` and `git diff`.
- **Allowed:** `ksproxy check local shop-docs mv docs/old-setup.md docs/setup.md` prints `ALLOWED by rule: programs: mv`.
- **Refused:** `ksproxy check local shop-docs cp src/config.js docs/config.js` prints `DENIED: the argument src/config.js is outside the paths this target allows: docs`.
- **Refused:** `ksproxy check local shop-docs cat docs/private/x.md`: the path is inside a `protect` entry.
- **Refused:** `ksproxy check local shop-docs sh docs/a.md`: `sh` is not one of the programs.
- **Safety:** a listed program takes any flags and arguments. List only programs you would let the agent use freely on that folder: no shell, interpreter, archive program or program that starts other programs. `ksproxy start` and `ksproxy check` warn when you list one. Leave `grep` out if the folder holds secrets.

**Another example:** read the docs and the README only, with listed programs.

```json
{
  "name": "shop-notes",
  "cwd": "~/projects/shop",
  "description": "read docs and README only",
  "allow": ["git status"],
  "programs": ["cat", "grep", "ls", "wc"],
  "paths": ["docs", "README.md"],
  "protect": ["docs/private"]
}
```

- **Can do:** run `cat`, `grep`, `ls` and `wc` with any flags on `docs` and `README.md`, and `git status`.
- **Allowed:** `ksproxy check local shop-notes grep -rn deploy docs` prints `ALLOWED by rule: programs: grep`.
- **Allowed:** `ksproxy check local shop-notes cat docs/setup.md` prints `ALLOWED by rule: programs: cat`.
- **Refused:** `ksproxy check local shop-notes cat src/index.js` prints `DENIED: the argument src/index.js is outside the paths this target allows: docs, README.md`.
- **Refused:** `ksproxy check local shop-notes cat docs/.env`: the name usually holds a secret.
- **Safety:** `grep -r` with a folder reads every file below it, `docs/.hidden` included, and a `docs/notes.txt` that holds a password is known only if you list it in `protect`.
