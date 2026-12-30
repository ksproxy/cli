# The ssh kind

Run one command at a time on a server, through your own ssh setup. The agent uses the `ssh_exec` tool. The word for `ksproxy check` is `ssh`. Shared fields and rule tokens: [RULES.md](../RULES.md). A server that only other servers reach: [JUMPS.md](../JUMPS.md).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [Your own key and ssh settings](#your-own-key-and-ssh-settings)
- [A saved password](#a-saved-password)
- [How commands arrive](#how-commands-arrive)
- [Commands that run first: init](#commands-that-run-first-init)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One command per call.** ksproxy cuts it into words, matches them against `allow`, and refuses what no rule allows.
- **Your ssh, your keys.** ksproxy starts `ssh` for you and never reads the key. The agent never sees a key, a path or an ssh setting.
- **Rules match words, not meaning.** The rights of the login are the real boundary.

> [!WARNING]
> Use a login without `sudo` rights. A rule such as `sudo ...` runs anything as root.

## Set it up

1. Add the server under `ssh` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "ssh": [
         { "name": "web1", "host": "web1.example.com", "allow": ["uptime", "df -h"] }
       ]
     }
   }
   ```

2. Test a rule. Nothing is opened: `ksproxy check ssh web1 df -h`
3. Check the connection: `ksproxy doctor --ssh web1`
4. Open it: `ksproxy start --ssh web1`. ssh may ask for a password or a passphrase in this terminal.

> [!TIP]
> To give the agent more, add a rule and run `ksproxy check` again. Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `host` | An ssh destination: a name your ssh config resolves, or a login and an address such as `deploy@192.0.2.10`. `^[A-Za-z0-9][A-Za-z0-9._@-]*$`; may not start with `-`. |
| `options` | Optional. 1 to 16 settings for the connection to `host`, each one word `Key=Value`, such as `["Port=2222", "StrictHostKeyChecking=accept-new"]`. Rules below. |
| `credentials` | Optional. The key file and the login password, in the table below. |
| `jumps` | Optional. 1 to 5 ssh commands that follow `host`, in order, for a server that only the first one reaches. Each is `ssh`, then any of `-i -p -l -J` or `-o Key=Value` (listed settings only) with its value as a separate word, then one server. `allow` must be a list, not `"any"`. [JUMPS.md](../JUMPS.md) |
| `init` | Optional. 1 to 10 commands that run on the server before each command of the agent, such as `["sudo su", "cd /var/log"]`. Plain words only. `allow` must be a list, not `"any"`. [init](#commands-that-run-first-init) |
| `block` | Optional. Rules that refuse a command whatever `allow` holds. [Block rules](#block-rules) |

| Key of `credentials` | Takes |
|---|---|
| `identityFile` | Optional. The private key, from any of [the four sources](../SECRETS.md#the-four-sources) ([Files as secrets](../SECRETS.md#files-as-secrets)). With `"from": "file"`, the path is absolute or starts with `~/`, with no `%`, `$` or control character (ssh would change such a path), and the file must exist and be a plain file when `ksproxy start` opens the connection. |
| `password` | Optional. The login password, from one of [the four sources](../SECRETS.md#the-four-sources). A key is better: [A saved password](#a-saved-password). |

Old fields: `identityFile` and `passwordEnv` still work with a warning until 1.0: [The old fields](../SECRETS.md#the-old-fields).

<details>
<summary>Rules for `options`</summary>

Rules for `options`:

- **Keys:** one of the [settings a jump may use](../JUMPS.md#how-a-jump-must-be-written), or `WarnWeakCrypto`, in any letter case. Not `IdentityFile` (use `credentials.identityFile`). Each key once.
- **A word** holds only letters, digits and `_ @ % + = : , . / -`. As a word of a jump it may not start with `=` or contain `==` or `:=` (ssh runs a `ProxyJump` through your shell).
- **A value** may not start with `-`. Neither may the login or the host of a hop of a `ProxyJump` list, after `ssh://` and `user@` (`ProxyJump=deploy@bastion1:2222,bastion2`). The same holds for `-J` in `jumps`.
- **A `ProxyJump` value may not contain `%`:** ssh replaces a `%` token such as `%h` with a text ksproxy never checks. Other values may (`UserKnownHostsFile=/x/%h`).

</details>

An entry of the list `ssh` in `portforwards` goes through an ssh target with `"target": "NAME"`, or through a new server with `host`, `options`, `jumps` and `credentials`, with the same rules ([TUNNELS.md](../PORTFORWARDS.md#in-short)).

## Your own key and ssh settings

Without `credentials.identityFile` and `options`, ssh takes the key and the settings for `host` from your ssh configuration or agent. With them, the server needs no entry in your ssh configuration:

```json
{
  "name": "web1",
  "host": "deploy@192.0.2.10",
  "credentials": { "identityFile": { "from": "file", "key": "~/.ssh/shop_key" } },
  "options": ["Port=2222", "StrictHostKeyChecking=accept-new"],
  "allow": ["uptime", "df -h"]
}
```

- **With `"from": "file"`, ksproxy never reads the key; ssh does.** ksproxy checks that the file exists and is a plain file, and gives its path to ssh with `-i`. A key with a passphrase is asked for in the terminal of `ksproxy start`.
- **Any other source works too,** such as `{ "from": "secret", "key": "SHOP_SSH_KEY" }` after `ksproxy secrets set SHOP_SSH_KEY --from-file ~/.ssh/shop_key`. ssh then gets a private copy that ksproxy writes ([Files as secrets](../SECRETS.md#files-as-secrets)).
- **Only that key is offered** (`IdentitiesOnly=yes`), so ssh does not try every key of your agent. This also ends "Too many authentication failures".
- **Your ssh configuration is still read,** but a setting in `options` wins. A port other than 22 goes in `options` (`Port=2222`); the login is part of `host` or `User=deploy`.
- **A missing file skips the target** with the reason (`identity file not found: "PATH"`): not found, cannot be reached, or not a plain file. `ksproxy doctor` shows FAIL. The other targets still open.
- **Known hosts:** `StrictHostKeyChecking=accept-new` accepts a server seen for the first time and refuses it when its key changes later. Without either setting, ssh asks in the terminal of `ksproxy start`.

> [!WARNING]
> `StrictHostKeyChecking=no` also accepts a changed key, so someone between you and the server could pose as it. Use `accept-new`.

> [!IMPORTANT]
> **No local target may reach the key.** ksproxy keeps the file from `local` targets as it keeps a kubeconfig: a local target whose folder holds it is skipped, and no command of a local target may read it, for a key named in any of your inventory files. A known hosts file named by `UserKnownHostsFile=PATH` in `options` is kept too (a leading `~/` is expanded). A path with `%`, or one that is not absolute, is accepted but **not protected**: ssh replaces a `%` token, so the real file cannot be known, and reads a relative path from the folder that `ksproxy start` runs in.

<details>
<summary>The post-quantum warning, and the order of the words on the ssh command line</summary>

**The post-quantum warning.** OpenSSH 10.1 or later writes three lines of its own, the first `** WARNING: connection is not using a post-quantum key exchange algorithm.`, when the connection does not use such a key exchange (for example, an old server) and you did not set `KexAlgorithms`. They show in `ksproxy start` and `ksproxy doctor`. `"WarnWeakCrypto=no-pq-kex"` in `options` switches them off; `yes`, `no` (every warning of this kind) and `no-pq-kex` (only this one) are taken, and ksproxy does not check the value.

- **It changes only what ssh writes.** The connection and its risk stay the same; only a newer ssh server ends the risk.
- **Put it in `options` only when every machine that runs `start` or `doctor` has OpenSSH 10.1 or later.** An older ssh ends `Bad configuration option`, the target is skipped (`ssh exited with code 255`), and `doctor` shows `SKIPPED`, then FAIL. Otherwise leave it out of the inventory and write it in your ssh configuration after the line `IgnoreUnknown WarnWeakCrypto`, which an older ssh accepts.
- **It holds for the connection to `host` only.** The ssh that ssh starts for a `ProxyJump` gets no setting of `options`, and a jump cannot hold it.

**The order on the ssh command line,** for the ssh that opens the connection only: (1) ksproxy's `ControlPath`, `ControlPersist` and `ExitOnForwardFailure`, (2) your `options`, (3) `-i PATH -o IdentitiesOnly=yes`, (4) ksproxy's `ServerAliveInterval` and `ServerAliveCountMax`. ssh takes the first value for a setting: yours wins over `IdentitiesOnly` and the last two, and you can never change those in (1). With a password, ksproxy also puts `-o BatchMode=no -o NumberOfPasswordPrompts=1` before your `options`, so they cannot change those. Without a key file it adds `-o PreferredAuthentications=keyboard-interactive,password` after them; a `PreferredAuthentications` in `options` wins over it.

</details>

> [!NOTE]
> The agent never sees the path or the settings: they are not in `session.json`, `AGENT.md`, `mcp.json`, `list_targets` or any answer.

## A saved password

> [!IMPORTANT]
> **A key is still the better way.** A password can be typed into a wrong place and guessed; a key cannot. Use a password only for a server where you cannot install a key.

```json
{
  "name": "web1",
  "host": "deploy@web1.example.com",
  "credentials": { "password": { "from": "secret", "key": "WEB1_PASSWORD" } },
  "allow": ["uptime", "df -h"]
}
```

1. At the first `ksproxy start`, the terminal asks `WEB1_PASSWORD for web1 (hidden, Enter to skip):`.
2. When the login worked, it says `remembered WEB1_PASSWORD`. Then nothing is asked.
3. To replace the value: `ksproxy secrets set WEB1_PASSWORD`.

These steps are for a `secret` source. The other sources: [SECRETS.md](../SECRETS.md#the-four-sources).

- **Who gets it:** only the one `ssh` that ksproxy starts for this server, when it asks for the password. The value is never in an argument, a variable of `ssh`, a file, a log line or an error.
- **A server on the way never gets it.** A hop of a `ProxyJump` in `options` or of `jumps` does not. A password that a hop of a `ProxyJump` asks for is asked in your terminal at each `start`, and a reconnect cannot answer it. A `jump` has no `credentials`: its `ssh` runs on the servers, in batch mode.
- **Only a password question gets it.** Every other question (an unknown host key, a one-time code, a passphrase, a question of a jump) is asked hidden in the terminal and never saved.
- **The value:** one line of at most 1023 bytes, no NUL. **OpenSSH 8.4 or later** is needed on your machine.
- **Key and password together.** Without `credentials.identityFile`, ksproxy adds `-o PreferredAuthentications=keyboard-interactive,password`, so ssh tries no key of your agent first and the server does not close the login after too many keys. With one, ssh tries the key first, and when it is enough the typed value is not tried and not remembered.
- **Once per login, and never twice.** `start` gives the value to the `ssh` that logs in, once per login. A value the server refused is not sent again to the same server in the same `start`, so that an account is not locked ([SECRETS.md](../SECRETS.md#a-saved-ssh-password)).

> [!WARNING]
> **The host key is checked before the password is sent.** With `credentials.password`, `StrictHostKeyChecking` in `options` may only be `yes`, `true` or `ask` (any letter case), or be left out. `no`, `false`, `off` and `accept-new` are refused (`options may set StrictHostKeyChecking only to yes, true or ask`), since ssh would give the password to any server that answers at that address. Your own `~/.ssh/config` can still set it, and ksproxy does not read that file: check it yourself.

The cases with no value, a wrong value, a reconnect, `doctor`, `ksproxy portforward`, a shared first server and `KSPROXY_SSH`, with their messages: [SECRETS.md](../SECRETS.md#a-saved-ssh-password).

## How commands arrive

1. **Read.** One string of at most 4096 bytes, split on runs of spaces or tabs. A newline, another control character or a non-ASCII control character anywhere is refused. The remote command is the words joined by single spaces.
2. **Block.** A `block` rule that matches refuses it ([Block rules](#block-rules)).
3. **Match** the words against `allow`, and check the plain words. A command that no rule matches may go to a reviewer.
4. Only a command that passes goes to the server.

<details>
<summary>Plain words, and how a rule names a word</summary>

- **A word that no rule names must be plain:** only `A-Z a-z 0-9 _ @ % + = : , . / -`. A first word that no rule names may not start with `-`. Anything else is refused and named in the error: quotes, `; | & $ \` ( ) { } < > * ? [ ] ! # ~ \`, and non-ASCII. `*` and `...` name nothing, so a command in which no rule names a word is decided exactly as before.
- **A word that a rule names passes as you wrote it.** A word rule names the words it writes out (`\*` names the word `*`). A `regex(...)` rule names a word that the pattern writes out as a whole word (as it is, or with regex characters escaped, such as `\|`), outside a character class, standing alone (a space or an end of the pattern on each side, past group brackets and `|`), when that place of the pattern is what matched the word. A word that `.`, `\S+`, `\W` or a class matched is not named, nor is a word touching such an open part: `regex(echo a\;.*)` names no `a;`, and `regex(-.*)` does not name `-`. See [What a rule opens](../RULES.md#what-a-rule-opens). A named word may hold any character but a control character.

Example: the rule `ps aux | grep *` allows `ps aux | grep java`. The pipe comes from your rule, and the agent's word must still be plain, so `ps aux | grep java;id` is refused.

</details>

> [!WARNING]
> **What you take on with such a rule.** A `*` or `...` after shell syntax that you wrote lets the agent choose that word, a program name too: `echo $( * )` allows `echo $( reboot )`. The shell of the server reads the command, so a pipe, a quote, a `;` or a `$` that you write in a rule does there what the shell makes of it, with the rights of the login. With `init`, a `;`, `||` or `&` in a rule also ends the line of ` && ` that `init` builds, so the part after it runs also when an entry of `init` failed.

<details>
<summary>More cases: quotes, control characters, `"allow": "any"`, `init` and `jumps`</summary>

- **A rule is cut on spaces, also inside quotes,** so `*` and `...` between quotes are wildcards: `grep 'a * b' app.log` allows `grep 'a x b' app.log` and refuses `grep 'a * b' app.log` (the star of the agent is not plain). Write `\*` for a star that stays a star.
- **Two spaces in a row cannot be written in a rule:** `'a  b'` would arrive as `'a b'`.
- **A control character in a word of a rule** means it never allows anything, since such a command is refused (ESC, U+001B, U+0085). A line break, carriage return, vertical tab or form feed cuts the rule into words like a space, so `"echo a\nb"` is the rule `echo a b`. The warning: `allow[N]: this rule never allows anything: it holds a control character, and a command with a control character is refused`.
- **`"allow": "any"`** skips tokenising and matching: the command is sent as written, so pipes and redirects work. It must be non-empty, at most 4096 bytes, free of control characters (a tab is allowed) and not start with `-`. It is refused with `init` and `jumps`. On a Kubernetes target `"any"` still goes through [the hard refusals of the command gate](kubernetes.md#the-kubernetes-command-gate).
- **With `init`,** the first entry goes to the server in place of the agent's command, and the agent's command goes to the shell it opens, on standard input. A word that no rule names and that starts with `=` or contains `==` or `:=` is refused.
- **With `jumps` and without `init`,** each server on the way reads the command, so every word must be plain, named or not. A word that is not plain is refused at the call, also when a rule names it: `a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, for example "init": ["sh"], because each server on the way would read it`. `start` and `check` warn about such rules. Add `"init": ["sh"]`.

</details>

The warnings for a rule that cannot work with jumps are listed in [JUMPS.md](../JUMPS.md#rules-that-need-init).

## Commands that run first: init

Some servers need a step before a command can run: you log in as a plain login, then type `sudo su`, and every command after that runs as root. `init` does the same for the agent's commands. ksproxy puts nothing of its own before the agent's command, and the rules check the same words as without `init`.

```json
{
  "name": "web1",
  "host": "deploy@bastion1.example.com",
  "jumps": ["ssh deploy@192.0.2.20"],
  "init": ["sudo su", "cd /var/log"],
  "allow": ["grep ...", "systemctl status *"]
}
```

For the agent's command `grep -c error app.log`, ksproxy runs one ssh. Its command for the server is the first entry, after the words of the jumps ([JUMPS.md](../JUMPS.md#what-is-sent)): `ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 -- sudo su`. Its standard input is one line, and then it ends: `cd /var/log && grep -c error app.log`. `ksproxy check ssh web1 grep -c error app.log` shows both:

```
ALLOWED by rule: grep ...
sent to web1: ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 -- sudo su
on its standard input: cd /var/log && grep -c error app.log
```

<details>
<summary>How `init` works</summary>

- **The first entry opens the shell; the others set it up.** The first must start a shell that reads commands from standard input, such as `sudo su` or `sudo -i`. The other entries and the agent's command go to that shell as one line joined by ` && `; with one entry the line holds only the agent's command. If an entry fails, the rest does not run, and the exit code and the error are those of that entry.
- **It runs at each command, not once.** Each command is its own ssh session. A folder or variable set by one command is gone at the next.
- **A shell may print lines of its own** (`sudo -i`, `su -` read start files). They come with the output of each command.
- **Plain words only,** even where a rule of the target holds other characters: letters, digits and `_ @ % + = : , . / -`, so no quotes, pipes, `~`, `$`, `;` or `&`. An entry may not start with `-`, and no word may start with `=` or contain `==` or `:=`.
- **No password, no terminal.** A call cannot answer a question. The login needs a sudoers entry that lets it run the first entry without a password. A server whose `sudo` wants a terminal (`Defaults requiretty`) cannot be used: ksproxy gives the shell no terminal.

</details>

> [!IMPORTANT]
> **Only the first entry may open a shell or change the user.** A later entry gets a standard input that has already ended, so a shell it opens or a `su` it runs ends at once, and the next commands run with the rights from before. With `["sudo su", "su - appuser"]` the agent's command runs as root, **not** as `appuser`. Write two steps as one first entry: `sudo su - appuser`.
>
> ksproxy refuses a later entry whose first word, taken after its last `/` (so `/usr/bin/sudo` counts), is one of: `sudo`, `doas`, `su`, `pkexec`, `runuser`, `sg`, `newgrp`, `chroot`, `unshare`, `nsenter`, `setpriv`, `capsh`, `fakeroot`, `sh`, `bash`, `rbash`, `dash`, `zsh`, `ksh`, `mksh`, `fish`, `csh`, `tcsh`, `ash`, `busybox`, `ssh`, `env`, `exec`, `command`, `builtin`, `eval`, `nohup`, `nice`, `time`, `timeout`, `setsid`, `script`. ksproxy cannot know every program that opens a shell or changes the user, so put no other such program in a later entry.

> [!WARNING]
> - **Never put a secret in `init`.** ksproxy keeps it in the session file, `ksproxy check` shows it, and the first entry is on a command line, where other users of a machine may see it. The agent does not get the entries: `AGENT.md` says only that its command runs in a shell that you set up for this server.
> - **When `init` makes commands run as root, the rules are the only fence.** A rule such as `grep ...` then reads every file of the server, `/etc/shadow` too. Keep the rules narrow, and name the files or folders in them.
> - **The reviewer is not told about `init`.** On a target with `review`, the reviewer gets the kind and name of the target, your `review.policy` and the command ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). When `init` makes commands run as root, say so in `review.policy`.

<details>
<summary>The check when the connection opens, and its reasons</summary>

**The check when the connection opens.** When `ksproxy start`, `doctor` or `reconnect` opens a target with `init`, ksproxy sends `echo ksproxy-init-ok` through `init` once (here `cd /var/log && echo ksproxy-init-ok`) and waits up to 30 seconds for that line. If it is not there, the connection is closed and the target is not opened: `SKIPPED` in `start` and `reconnect`, `FAIL` in `doctor`, with the reason:

| Reason | Meaning |
|---|---|
| `init failed with code N: LINE` | An entry failed. LINE is the first non-empty line of its error output (`sudo: a password is required`), cut to 200 characters; without one the reason ends after the code. |
| `init did not run the check command; its first entry must open a shell that reads commands, for example "sudo su"` | The first entry ended with code 0 without running the line, as `cd /var/log` does as a first entry. |
| `init timed out after 30 seconds` | The check did not end: a server of a jump does not answer, or the first entry starts a program that never ends. |
| `init was stopped by signal NAME`, `init could not start: ERROR` | The ssh on your machine was ended by a signal, or could not start. |
| `stopped` | You stopped ksproxy while the check ran. |

</details>

## Block rules

`block` refuses a command whatever `allow` holds, also with `"allow": "any"` and `review`. A blocked command is never sent to a reviewer, and `block` never allows anything. The shared behaviour (refusal text, slow patterns, warnings) is in [RULES.md](../RULES.md#block-rules).

```json
{
  "name": "web1",
  "host": "web1.example.com",
  "allow": ["systemctl status *", "systemctl restart *", "journalctl -u myapp ..."],
  "block": ["regex(systemctl restart sshd?(\\.service)?)", "regex(.*shadow.*)"]
}
```

The agent may restart a service, but not the usual names of the ssh service (`sshd`, `sshd.service`, `ssh` and `ssh.service`; another spelling, such as a unit alias, is not seen). A command with the word `shadow` in it is refused (`journalctl -u myapp -n shadow`, for example). The refusal reads `refused for this target by the rule block[N]: RULE`, with the short text `blocked`.

> [!IMPORTANT]
> A narrow `allow` is the main guard. `block` is a list of words, so it is only as strong as `allow` is narrow.

<details>
<summary>What a block rule sees, and when it is tried</summary>

- **What a block rule sees:** the command cut on runs of spaces and tabs, the program first, matched as in `allow` (`*` is one word that does not start with `-`, `...` the rest, `regex(...)` the words joined by single spaces). With `init`, the words of the agent's whole command, not the entries of `init`; with `jumps`, not the jumps. With `"allow": "any"` the command is sent as written, but the rules see it cut on spaces and tabs, quotes and pipes still in the words.
- **When it is tried:** right after the command is read into words, before the check of plain characters, the rules and the review. A command that is empty, over 4096 bytes or holds a control character (with `"any"` also one that starts with `-`), and a target whose `jumps` or `init` cannot be used, get their own refusal first. Every other command that a block rule matches gets the block text: one that is not plain too (`cat a|b` is blocked by `cat ...`), one with a word that needs `init` on a target with `jumps`, and one that no rule of `allow` matches.
- **A long command:** words joined over 1000 characters are refused by every `regex(...)` block rule, though a command may hold 4096 bytes. A command typed with double spaces can be over 1000 characters and not be blocked, since the words are joined by single spaces.

</details>

> [!WARNING]
> **Under `"allow": "any"` a block list is a help against mistakes, not a guard.** The shell of the server reads the command again: it removes quotes and backslashes, replaces variables and `$(...)`, and splits on `;`. With `"block": ["rm ..."]` these run and are **not** blocked: `\rm -rf x`, `"rm" -rf x`, `'rm' -rf x`, `ls;rm -rf x`, `x=1 rm -rf x` and `$(echo rm) -rf x`. `regex(.*rm.*)` blocks all six (the letters are written in each), but not `r''m -rf x` or `r\m -rf x`, which the shell reads as `rm`. With an `allow` list most of these forms are refused as not plain, unless a rule writes the form out. `x=1 rm -rf x` is plain: it runs under a rule whose first word is `*` (`* ...`), a wide `regex(...)` rule (`regex(.*)`) or a rule that writes the assignment (`x=1 ...`). Use a narrow `allow` list when the block list must hold.

<details>
<summary>Forms a block rule does not see (a table)</summary>

### Forms a block rule does not see

The list gives examples, not every form.

| Form | What happens |
|---|---|
| **A program called another way** | Words are compared as written, from the first. `rm ...` does not block `sudo rm a`, `/bin/rm a`, `sh -c rm`, `xargs rm a`, `env rm a` or `VAR=1 rm a` when `allow` lets them through. Block the program that runs another (`sudo ...`, `sh ...`) or use `regex(.*rm.*)`. |
| **A second command after `;` or `\|`** | It is part of the words, not a new command. With `init`, `rm ...` does not block `echo hi ; rm a`, and `grep ...` does not block `ps aux \| grep java`; `regex(.*rm.*)` does. Under `"any"`, `echo hi; rm a` is one list that starts with `echo`. |
| **Quotes** | `rm 'a b'` has the words `rm`, `'a` and `b'`: write them so, or end the rule in `...`. |
| **Letter case** | `rm ...` does not block `RM a`; `regex(.*rm.*)` does not see `RM`. |
| **`*` and flags** | `rm *` does not block `rm -rf x`. End the rule with `...` to block what follows. |
| **The same file by another path** | `cat a` does not block `cat ./a`. Files are never looked at. |
| **Two spaces** | No word is empty or holds a space: `regex(rm  a)` never matches, `regex(rm a)` matches `rm   a`. |
| **What the words do not hold** | What a program does, the files it reads and what the server's shell makes of a word cannot be blocked. |

To refuse a word wherever it stands, write `regex(.*WORD.*)`, for example `regex(.*shadow.*)`.

</details>

<details>
<summary>Warnings of `ksproxy start` and `ksproxy check`</summary>

### Warnings of `ksproxy start` and `ksproxy check`

A block rule that never blocks, or a rule that allows nothing, gets a warning. The agent's notes hold `- Block rules: RULE; RULE (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)`; `list_targets` gives `block`, and the session file records it, so the proxy decides with the same list. The texts are in [RULES.md](../RULES.md#block-rules). On ssh, a word rule with a control character in a word never blocks (`block[N]: this rule never refuses anything: it holds a control character, and a command with a control character is refused`), and a `regex(...)` rule that starts or ends with a space, writes two spaces in a row, a tab or a line break surely never matches.

</details>

## Examples

A server you reach with your own ssh setup. Without `credentials.password` the entry needs no secret: `ksproxy start` opens the connection with your keys, and may ask for a password or a passphrase in its terminal.

> [!NOTE]
> [`ksproxy reconnect`](../RECONNECT.md) opens a target again with `-o BatchMode=yes` before your `options`, and, with OpenSSH 8.4 or later, an ssh that it starts for a `ProxyJump` cannot ask either. What ssh writes still shows in the terminal of `start`. A server that needs a typed password or passphrase is therefore **not** opened again by a reconnect: it ends `SKIPPED ssh exited with code 255`, and you run `ksproxy start` again. A password that ksproxy should remember needs `credentials.password` with `"from": "secret"` ([A saved password](#a-saved-password)); a reconnect then gives the saved value.

**Read-only:** the health, the services and the nginx logs of one web server.

```json
{
  "name": "web1",
  "host": "web1.example.com",
  "description": "shop web server, read only",
  "allow": [
    "uptime",
    "df -h",
    "free -m",
    "systemctl status *",
    "journalctl -u nginx -n * --no-pager",
    "tail -n * /var/log/nginx/error.log"
  ]
}
```

- **Can do:** see the load, the disks and the memory, the state of any one service, and the last lines of the nginx logs.
- **Allowed:** `ksproxy check ssh web1 journalctl -u nginx -n 200 --no-pager`
- **Allowed:** `ksproxy check ssh web1 df -h`
- **Refused:** `ksproxy check ssh web1 systemctl restart nginx`: no rule allows a restart.
- **Refused:** `ksproxy check ssh web1 systemctl status --all`: `*` matches one word that does not start with `-`, so it never matches a flag.
- **Safety:** use a login without `sudo` rights. The rules match words; the rights of the login are what really stops a change.

**Read and write:** the same reads, and nginx may be checked, reloaded and restarted.

```json
{
  "name": "web1-ops",
  "host": "web1.example.com",
  "description": "shop web server, may reload and restart nginx",
  "allow": [
    "uptime",
    "systemctl status *",
    "journalctl -u nginx -n * --no-pager",
    "sudo nginx -t",
    "sudo systemctl reload nginx",
    "sudo systemctl restart nginx"
  ]
}
```

- **Can do:** test the nginx configuration, then reload or restart nginx. Nothing else on the server can change.
- **Allowed:** `ksproxy check ssh web1-ops sudo systemctl reload nginx`
- **Refused:** `ksproxy check ssh web1-ops sudo systemctl restart postgresql`: the rules name nginx only.
- **Safety:** give the login a sudoers entry for exactly these three commands, without a password, since a call cannot answer a password prompt. Never write a rule such as `sudo ...`: it runs anything as root.

<details>
<summary>Another example: count the rows of a large file (with the script)</summary>

**Another example:** count the rows of a large file on a server, and bring back only the number. Each output stream is cut at 256 KiB (`maxOutputKiB` raises that to 4 MiB at most), so a large file does not fit. The server counts, and only the number comes back.

```json
{
  "name": "data1",
  "host": "data1.example.com",
  "description": "data server, counts the rows of one large file",
  "allow": [
    "regex(head -n [1-9][0-9]? /data/orders.csv)",
    "wc -l /data/orders.csv",
    "grep -c * /data/orders.csv",
    "grep -c -i * /data/orders.csv",
    "regex(/usr/local/bin/csvcount [a-z_]+ (eq|ne|gt|lt) [A-Za-z0-9_.:-]+)"
  ]
}
```

- **Can do:** read up to 99 lines from the top of the file to see its columns, count all its lines, and count the lines that hold a word. For a condition on one column, such as `status` equal to `open`, run the script below.
- **Allowed:** `ksproxy check ssh data1 head -n 5 /data/orders.csv`
- **Allowed:** `ksproxy check ssh data1 grep -c open /data/orders.csv`: one number, the count of the lines that hold `open`.
- **Allowed:** `ksproxy check ssh data1 /usr/local/bin/csvcount status eq open`: the number of rows whose `status` is `open`.
- **Refused:** `ksproxy check ssh data1 head -n 100000 /data/orders.csv`: `head` may show at most 99 lines.
- **Refused:** `ksproxy check ssh data1 grep -c open /etc/passwd`: the rules name one file only.
- **Refused:** `ksproxy check ssh data1 cat /data/orders.csv`: no rule gives the file itself to the agent.
- **Refused:** `ksproxy check ssh data1 "/usr/local/bin/csvcount status eq open;id"`: `;` is shell syntax. A word that no rule names may hold only letters, digits and `_ @ % + = : , . / -`, and no rule here names `open;id`.
- **Safety:** use a login without `sudo` rights that can read that file and nothing sensitive. The rights of the login are what really stops a read. A count still says whether the file holds a text the agent guesses.

How the counts work:

- **`wc -l`** counts every line, the header too. **`grep -c TEXT`** counts the lines that hold the text anywhere, also inside a longer word (`open` also counts `reopened`); a `.` in it matches any character; it cannot see columns. When no line holds the text, grep prints `0` and ends with exit code 1, so the call is shown as failed.
- **For a condition on one column,** put this script on the server as `/usr/local/bin/csvcount` and make it executable. It is called as `csvcount COLUMN OP VALUE`, where `OP` is `eq`, `ne`, `gt` or `lt`. The path of the file is one fixed line at the top, so the agent cannot choose another file:

```sh
#!/bin/sh
# csvcount COLUMN OP VALUE   (OP is eq, ne, gt or lt)
FILE=/data/orders.csv
[ "$#" -eq 3 ] || { echo "usage: csvcount COLUMN OP VALUE"; exit 2; }
exec awk -F, -v col="$1" -v op="$2" -v val="$3" '
  BEGIN { if (op !~ /^(eq|ne|gt|lt)$/) { print "OP must be eq, ne, gt or lt"; bad = 1; exit 2 } }
  { sub(/\r$/, "") }
  NR == 1 {
    for (i = 1; i <= NF; i++) if ($i == col) c = i
    if (!c) { print "no such column"; bad = 1; exit 2 }
    next
  }
  (op == "eq" && $c == val) || (op == "ne" && $c != val) ||
  (op == "gt" && $c + 0 > val + 0) || (op == "lt" && $c + 0 < val + 0) { n++ }
  END { if (!bad) print n + 0 }
' "$FILE"
```

- **It splits on commas only.** A CSV file with commas inside quoted fields needs a real CSV reader with the same three arguments. Header names must match exactly, with no spaces or quotes around them.
- **`gt` and `lt` compare numbers.** A cell or value that is not a number counts as 0, and so does an empty cell. `eq` and `ne` compare as numbers when both sides look like numbers (`25.50` equals `25.5`), and as text otherwise. A blank line is a row whose cells are empty.
- **For many different questions,** a read-only `postgres` target is the better tool: [postgres](postgres.md#examples).

</details>

**Another example:** a server that only a bastion server reaches (`jumps`).

```json
{
  "name": "app1",
  "host": "deploy@bastion1.example.com",
  "jumps": ["ssh deploy@192.0.2.20"],
  "description": "app server behind bastion1, read only",
  "allow": ["uptime", "df -h", "free -m"]
}
```

- **Can do:** the three health commands on `192.0.2.20`, reached through `bastion1`.
- **Allowed:** `ksproxy check ssh app1 uptime`
- **Refused:** `ksproxy check ssh app1 reboot`: no rule allows it.
- **Refused:** `ksproxy check ssh app1 "df -h;id"`: `;` is not a plain character.
- **Safety:** every server on the way reads the command, so every word must be plain, and `"allow": "any"` is refused with `jumps`. A jump has no `credentials`: its key is stored on the first server and must work without a prompt ([JUMPS.md](../JUMPS.md)).

**Another example:** read logs as root with `init`, and nothing else.

```json
{
  "name": "logs1",
  "host": "deploy@logs1.example.com",
  "init": ["sudo su", "cd /var/log"],
  "description": "log server, reads one log file as root",
  "allow": ["grep -c * app.log", "tail -n * app.log"]
}
```

- **Can do:** count the lines of `app.log` that hold a word, and read its last lines.
- **Allowed:** `ksproxy check ssh logs1 grep -c error app.log`
- **Allowed:** `ksproxy check ssh logs1 tail -n 50 app.log`
- **Refused:** `ksproxy check ssh logs1 cat app.log`: no rule gives the whole file.
- **Refused:** `ksproxy check ssh logs1 grep -c error /etc/shadow`: the rules name `app.log` only.
- **Safety:** the commands run as root, so the rules are the only fence. Name the files in them, as here. The login needs a sudoers entry for `sudo su` without a password.

**Another example:** a server with a saved password, and a block rule.

```json
{
  "name": "old1",
  "host": "deploy@old1.example.com",
  "credentials": { "password": { "from": "secret", "key": "OLD1_PASSWORD" } },
  "description": "old server with no key, read only",
  "allow": ["uptime", "df -h"],
  "block": ["regex(.*shadow.*)"]
}
```

- **Can do:** `uptime` and `df -h`. The password is asked once, hidden, and remembered.
- **Allowed:** `ksproxy check ssh old1 uptime`
- **Refused:** `ksproxy check ssh old1 cat /etc/shadow`: refused with the block text, since `block` runs first and names `shadow`.
- **Safety:** a key is the better way. Use a password only where you cannot install a key. `StrictHostKeyChecking` may only be `yes`, `true` or `ask` here.
