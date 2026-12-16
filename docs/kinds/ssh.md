# The ssh kind

An `ssh` target is a server that you reach with your own ssh setup, also one that only other servers reach ([JUMPS.md](../JUMPS.md)). The agent runs one command on it with the `ssh_exec` tool, and the word for `ksproxy check` is `ssh`. The fields that every kind shares, the rule tokens and how to test a rule are in [RULES.md](../RULES.md), and the [README](../../README.md#targets-and-rules) has the short version of every kind.

**Contents**

- [The fields](#the-fields)
- [Your own key and ssh settings](#your-own-key-and-ssh-settings)
- [A saved password](#a-saved-password)
- [How commands arrive](#how-commands-arrive)
- [Commands that run first: init](#commands-that-run-first-init)
- [Block rules](#block-rules)
- [Examples](#examples)

## The fields

| Field | Rule |
|---|---|
| `ssh[].host` | An ssh destination: a name your own ssh config resolves, or a login and an address such as `deploy@192.0.2.10`. `^[A-Za-z0-9][A-Za-z0-9._@-]*$`; it may not start with `-`. |
| `ssh[].identityFile` (optional) | The path of the private key that ssh uses for `host`, absolute or starting with `~/`. It may not hold `%`, `$` or a control character, because ssh would change such a path. The file must exist and be a plain file when `ksproxy start` opens the connection. See [Your own key and ssh settings](#your-own-key-and-ssh-settings). |
| `ssh[].options` (optional) | 1 to 16 ssh settings for the connection to `host`, each one word `Key=Value`, such as `["Port=2222", "StrictHostKeyChecking=accept-new"]`. The key must be one of the [settings a jump may use](../JUMPS.md#how-a-jump-must-be-written), or `WarnWeakCrypto`, in any letter case, but not `IdentityFile` (use `identityFile`), and each key may be named once. A word holds only letters, digits and `_ @ % + = : , . / -`, and, as a word of a jump, may not start with `=` or contain `==` or `:=` (ssh runs a `ProxyJump` through your shell). A value may not start with `-`, nor may the login or the host of a hop of a `ProxyJump` list, after `ssh://` and `user@` (`ProxyJump=deploy@bastion1:2222,bastion2`). A `ProxyJump` value may not contain `%`, as ssh replaces a `%` token, such as `%h`, with a text ksproxy never checks; other values may (`UserKnownHostsFile=/x/%h`). |
| `ssh[].passwordEnv` (optional) | The name of the variable that holds the login password of the server, with the rule of the `passwordEnv` of a `postgres` target (capitals, digits and `_`, not starting with `KSPROXY_`). A key is the better way; see [A saved password](#a-saved-password). With it, `StrictHostKeyChecking` in `options` may only be `yes`, `true` or `ask`, in any letter case, or be left out. |
| `ssh[].jumps` (optional) | ssh targets only. 1 to 5 ssh commands that follow `host`, in order, for a server that only the first one can reach. Each is `ssh`, then any of `-i -p -l -J` or `-o Key=Value` (listed settings only) with a value as a separate word, then one server. Neither the login nor the host of a hop of `-J` or `ProxyJump` may start with `-`. `allow` must be a list, not `"any"`. See [JUMPS.md](../JUMPS.md). |
| `ssh[].init` (optional) | ssh targets only. 1 to 10 commands that run on the server before each command of the agent, such as `["sudo su", "cd /var/log"]`. The first one opens the shell that runs the others and the agent's command. Each is plain words only: letters, digits and `_ @ % + = : , . / -`, with no other character, even where a rule of the target holds one. `allow` must be a list, not `"any"`. See [Commands that run first: init](#commands-that-run-first-init). |
| `block` (optional) | A list of rules that refuse a command whatever `allow` holds, also with `"allow": "any"`. See [Block rules](#block-rules). |

An entry of the list `ssh` of the section `portforwards` goes through an ssh target with `"target": "NAME"`, or through a new server with `host`, `identityFile`, `options`, `jumps` and `passwordEnv`, which have the same rules and texts as here (see [The portforwards section](../TUNNELS.md#the-portforwards-section)).

## Your own key and ssh settings

Without `identityFile` and `options`, ssh takes the key and the settings for `host` from your ssh configuration or from your ssh agent, as before. With them, a server needs no entry in your ssh configuration:

```json
{
  "name": "web1",
  "host": "deploy@192.0.2.10",
  "identityFile": "~/.ssh/shop_key",
  "options": ["Port=2222", "StrictHostKeyChecking=accept-new"],
  "allow": ["uptime", "df -h"]
}
```

- **ksproxy never reads the key; ssh does.** ksproxy only checks that the file exists and is a plain file, and gives its path to ssh with `-i`. A key with a passphrase is still asked for in the terminal of `ksproxy start`.
- **No local target may reach the key.** ksproxy keeps the file from `local` targets as it keeps a kubeconfig: a local target whose folder holds it is skipped, and no command of a local target may read it. This holds for a key named in any of your inventory files. A known hosts file that `UserKnownHostsFile=PATH` in `options` names is kept from local targets too, since ssh trusts it for the key of the server; a leading `~/` is expanded. Such a path with `%` is accepted but not protected, because ssh replaces a `%` token and the real file cannot be known, and neither is a path that is not absolute, which ssh reads from the folder that `ksproxy start` runs in.
- **Only that key is offered.** ksproxy adds `IdentitiesOnly=yes`, so ssh does not try every key of your ssh agent. This also ends the error "Too many authentication failures", which a server gives when ssh offers too many keys.
- **Your ssh configuration is still read.** Its settings for `host` still apply, but a setting in `options` comes first and wins.
- **A port other than 22 goes in `options`:** `Port=2222`. The login can be part of `host`, as above, or a setting: `User=deploy`.
- **`WarnWeakCrypto=no-pq-kex` switches off a warning of ssh.** OpenSSH 10.1 or later writes three lines when the connection does not use a post-quantum key exchange, for example because the ssh server is old, and you did not set `KexAlgorithms` yourself. The first is `** WARNING: connection is not using a post-quantum key exchange algorithm.` The lines are ssh's own and show in the terminal of `ksproxy start` and of `ksproxy doctor`, which open the connection in the same way. The setting switches them off in both. It changes only what ssh writes: the connection and its risk stay the same, and only a newer ssh server ends the risk. ksproxy does not check the value; OpenSSH 10.1 takes `yes`, `no` and `no-pq-kex` (`no-pq-kex` switches off only this warning, `no` every warning of this kind).
- **`WarnWeakCrypto` needs OpenSSH 10.1 or later on your machine.** An older ssh does not know the setting: it ends with `Bad configuration option`, and the target is skipped (`ssh exited with code 255`); `ksproxy doctor` shows the same reason as `SKIPPED` and then as FAIL. So put it in `options` only when every machine that runs `ksproxy start` or `ksproxy doctor` with this inventory has OpenSSH 10.1 or later; otherwise leave it out of the inventory and write it in your ssh configuration after a line `IgnoreUnknown WarnWeakCrypto`, which an older ssh accepts. It holds for the connection to `host` only: an ssh that ssh itself starts for a `ProxyJump` gets no setting of `options`, and a jump cannot hold it.
- **A missing file skips the target.** When the file is not found, or cannot be reached (for example under a folder you may not read), or is not a plain file (a folder, for example), `ksproxy start` skips that target with the reason, such as `identity file not found: PATH`, and `ksproxy doctor` shows it as FAIL. The other targets still open.
- **Known hosts.** `StrictHostKeyChecking=accept-new` makes ssh accept a server it sees for the first time without asking, and still refuse it when its key changes later. `StrictHostKeyChecking=no` also accepts a changed key, so someone between you and the server could pose as it; `accept-new` is the safer choice. Without either, ssh asks in the terminal of `ksproxy start`, as before.

With `passwordEnv`, ksproxy also puts `-o BatchMode=no -o NumberOfPasswordPrompts=1` before your `options`, so `options` cannot change them. Without an `identityFile` it adds `-o PreferredAuthentications=keyboard-interactive,password` after them; a `PreferredAuthentications` in `options` wins over that one.

These words go only on the command line of the ssh that opens the connection, in this order: ksproxy's own `ControlPath`, `ControlPersist` and `ExitOnForwardFailure`, then your `options`, then `-i PATH -o IdentitiesOnly=yes`, then ksproxy's `ServerAliveInterval` and `ServerAliveCountMax`. ssh takes the first value it gets for a setting, so your value wins over `ServerAliveInterval`, `ServerAliveCountMax` and `IdentitiesOnly`, and you can never change the three before it, which are not in the list. The agent never sees the path or the settings: they are not in `session.json`, `AGENT.md`, `mcp.json`, `list_targets` or any answer.

## A saved password

**A key is still the better way.** A password can be typed into a wrong place and guessed; a key cannot. Use `passwordEnv` only for a server where you cannot install a key.

```json
{
  "name": "web1",
  "host": "deploy@web1.example.com",
  "passwordEnv": "WEB1_PASSWORD",
  "allow": ["uptime", "df -h"]
}
```

- **Where the value comes from.** The same way as every secret ([SECRETS.md](../SECRETS.md)): the variable, a command of `secrets`, the store, or one hidden question. At the first `ksproxy start` the terminal asks `WEB1_PASSWORD for web1 (hidden, Enter to skip):` and, once the login worked, says `remembered WEB1_PASSWORD`. Then nothing is asked. `ksproxy secrets set WEB1_PASSWORD` replaces the value.
- **Who gets it.** ksproxy gives the value to the one `ssh` that it starts for this server, when that `ssh` asks for the password. The value is never in an argument, a variable of `ssh`, a file, a log line or an error. A server on the way, a hop of a `ProxyJump` in `options` or of `jumps`, never gets it. A `jump` has no `passwordEnv`: its `ssh` runs on the servers, in batch mode. A password that a hop of a `ProxyJump` asks for is asked in your terminal, at each `start`, and a reconnect cannot answer it.
- **Only a password question gets it.** Every other question of `ssh` (an unknown host key, a one-time code, a passphrase, a question of a jump) is asked in the terminal of `ksproxy start`, hidden, and never saved. A one-time code cannot be saved, so a server that wants one is asked at each `start`. A passphrase of a key is not saved either: `ssh-agent` and the keychain of your system do that already.
- **The host key.** ssh checks the host key of the server before it sends the password. With `passwordEnv`, `StrictHostKeyChecking` in `options` may only be `yes`, `true` or `ask`, or be left out. `no`, `false`, `off` and `accept-new` are refused (`options may set StrictHostKeyChecking only to yes, true or ask`), since ssh would then give the password to any server that answers at that address. Your own `~/.ssh/config` can still set it; ksproxy does not read that file, so check it yourself.
- **The key and the password.** Without `identityFile`, ksproxy adds `-o PreferredAuthentications=keyboard-interactive,password`, so ssh tries no key of your agent first and a server does not close the login after too many keys. With an `identityFile`, ssh tries the key first. When the key is enough, the typed value is never tried: it is not remembered, and the terminal says `WEB1_PASSWORD was not needed: ssh logged in without it`.
- **A key and no value, and nobody to ask.** With an `identityFile`, when no source gives the value and `start` cannot ask (`start` without a terminal, `ksproxy doctor`, `ksproxy portforward`), the target is not skipped: ssh is tried with the key alone, with `-o BatchMode=yes`, no helper and no password. When it logs in, the target is `UP` with no line about the value. When the key is refused, the target is `SKIPPED` with `ssh exited with code 255; the key alone was tried: WEB1_PASSWORD is not set`, which names the variable, never a value. Where the terminal can ask, the question stays (Enter skips the target: `WEB1_PASSWORD is not set`). Without an `identityFile`, a missing value is `WEB1_PASSWORD is not set` and the target is `SKIPPED`. The same holds for the `tunnel` of a service or `kubernetes` target and for an entry of `portforwards`. No empty password is ever sent. `doctor` and `ksproxy portforward` never ask, even in a terminal, so there a key with a passphrase and no agent, or an unknown host key, fails in batch mode.
- **A wrong value is sent once.** One login gives the value once; a second password question ends it with `the server refused WEB1_PASSWORD`. A login that gave the value and then failed ends `ssh exited with code 255 after it got WEB1_PASSWORD; if the server refused it, replace it`, and the next line says how: `ksproxy secrets set WEB1_PASSWORD`, or, for a value from a variable or a command, to change that and start again. The same value is not sent again to the same server in the same `start`, so an account is not locked: the other targets that use it are skipped with `not tried: an earlier login of NAME failed after it got WEB1_PASSWORD`. The same server means the same variable, `host`, `User` and `Port`. A value that has logged in to that server in this `start` is never marked as wrong. The same holds when an `ssh` target, the `tunnel` of a service target and the `tunnel` of a `kubernetes` target use one server.
- **The value.** One line of at most 1023 bytes, with no line end and no NUL. Another value is refused before `ssh` starts: `WEB1_PASSWORD cannot be an ssh password: it has a line end or is longer than 1023 bytes`.
- **OpenSSH 8.4 or later** on the machine that runs ksproxy. An older `ssh` ignores the way ksproxy answers it, so the target is skipped with `passwordEnv needs OpenSSH 8.4 or later on this machine`. A version that cannot be read counts as new enough.
- **Targets behind one first server** (a `tunnel`, a port forward) share one connection, so they must give the same `passwordEnv`, as they must give the same `identityFile` and `options` ([TUNNELS.md](../TUNNELS.md)).
- **A program of your own in place of `ssh`** (`KSPROXY_SSH`) must `exec` the real `ssh`. The helper knows the `ssh` that asks by its process number; a wrapper script that runs `ssh` as a child has another number, so the password is not given: it is asked in the terminal each time, and a reconnect fails.
- **At a reconnect** the value is looked up again and given once. Any other question (a host key, a code, a jump) ends the login, since a reconnect cannot ask: `ssh asked a question that a reconnect cannot answer`. With an `identityFile` and no value found, the reconnect tries the key alone, as before; without an `identityFile` it ends with the text of the missing secret. See [RECONNECT.md](../RECONNECT.md).
- **`ksproxy doctor`** uses the value from the variable, the command or the store, and never asks for it. A missing value is `WEB1_PASSWORD is not set`; with an `identityFile`, doctor tries the key alone first, and the check fails with `ssh exited with code 255; the key alone was tried: WEB1_PASSWORD is not set` only when the key is refused.
- **`ksproxy portforward`** takes the value from the variable, a command of `secrets` or the store, and never asks for it; it saves nothing. With an `identityFile` and no value, it tries the key alone, as `start` does without a terminal.

## How commands arrive

- **ssh commands** arrive as one string, at most 4096 bytes, split on runs of spaces or tabs into words. A newline, another control character or a non-ASCII control character anywhere is refused. The words are matched against the rules, and the remote command is the words joined by single spaces.
- **A word that no rule names is plain.** Every character of it must be one of `A-Z a-z 0-9 _ @ % + = : , . / -`, and a first word that no rule names may not start with `-`. Everything else is refused and named in the error: quotes, `; | & $ \` ( ) { } < > * ? [ ] ! # ~ \`, and non-ASCII. A word that `*` or `...` matched is never named, so a command in which no word is named is refused or allowed exactly as before.
- **A word that a rule names passes as you wrote it.** A word rule names the words that it writes out (`\*` names the word `*`); a `regex(...)` rule names a word that the pattern writes out as a whole word (as it is, or with its regex characters escaped, such as `\|`), outside a character class, standing alone (a space or an end of the pattern on each side, past the brackets of a group and `|`), when the place of the pattern that writes it is what matched that word. A word that `.`, `\S+`, `\W` or a class matched is not named, and neither is a word that touches such an open part: `regex(echo a\;.*)` names no `a;`, and `regex(-.*)` does not name the word `-`. The full rule is in [What a rule opens](../RULES.md#what-a-rule-opens). So the rule `ps aux | grep *` allows `ps aux | grep java`: the pipe comes from your rule, and the word of the agent must still be plain, so `ps aux | grep java;id` is refused. A named word may hold any character but a control character.
- **A rule is cut on spaces, also inside quotes.** So `*` and `...` between quotes are still wildcards: the rule `grep 'a * b' app.log` allows `grep 'a x b' app.log`, and refuses `grep 'a * b' app.log`, as the star of the agent is not plain. Write `\*` for a star that stays a star.
- **What you take on with such a rule.** A `*` or `...` after shell syntax that you wrote lets the agent choose that word, a program name too: the rule `echo $( * )` allows `echo $( reboot )`. The shell of the server reads the command, so a pipe, a quote, a `;` or a `$` that you write in a rule does there what the shell makes of it, with the rights of the login. The words are joined by single spaces, so a quoted text with two spaces in a row, such as `'a  b'`, cannot be written in a rule: it would arrive as `'a b'`. On a target with `init`, a `;`, `||` or `&` in a rule ends the line of ` && ` that `init` builds, so the part after it runs also when an entry of `init` failed.
- **`"allow": "any"` on an ssh target** skips tokenising and matching, and the command is sent as written, so pipes and redirects work. It must still be non-empty, at most 4096 bytes, free of control characters (a tab is allowed), and not start with `-`. On a Kubernetes target `"any"` still goes through the hard refusals of [the Kubernetes command gate](kubernetes.md#the-kubernetes-command-gate).
- **On a target with `init`,** the first entry of `init` goes to the server in place of the agent's command, and the agent's command goes to the shell that it opens, on standard input. The rules check the agent's words as on a target without `init`, but a word that no rule names and that starts with `=` or contains `==` or `:=` is refused; see [Commands that run first: init](#commands-that-run-first-init).
- **On a target with `jumps` and without `init`,** each server on the way reads the command, so every word must be plain, named or not. A word that is not plain is refused at the call, also when a rule names it: `a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, for example "init": ["sh"], because each server on the way would read it`. `ksproxy start` and `ksproxy check` warn about such rules. A word rule with a token that is not plain (other than `*` and `...`) gets `allow[N]: this rule never allows anything: ` and that text. A `regex(...)` rule gets a warning when one of the words it writes that is not plain has a place in the pattern where it stands alone, as the naming reads it (the rule of [What a rule opens](../RULES.md#what-a-rule-opens)); the words it writes are the runs of written characters between spaces, group brackets, `|`, `^`, `$`, quantifiers, classes and escapes of a letter, a digit or a space. A word in a group that may be skipped counts, such as `\;` in `( \; echo b)?`; a word that touches an open part or a quantifier does not, such as `\;` in `echo a\;.*` or in `echo \; ?.*`, where the space may be missing. A bare `.` stays inside a run and writes a dot, so it does not cut the words: `regex(echo a.\;)` writes the word `a.;`, and on such a target it warns, because the command `echo a.;` is refused with `needs init`. The warning reads `allow[N]: a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows is refused on a target with jumps without "init"; add "init", for example "init": ["sh"], because each server on the way would read it`; its plain commands still work. A pattern in which ksproxy names nothing (one with a lookaround, `\b`, `\B`, a backreference or a group that turns on `m`) gets no such warning, as its words that are not plain are refused on every target. The warning looks only at the pattern, so it may also come for a place that no command can reach, such as `\;` in `echo ( \;)?`, which needs two spaces in a row. With `init` the command goes to one shell on standard input, and such a rule works.
- **A word rule with a control character in a word never allows anything,** as a command with a control character is refused, for example one with ESC (U+001B) or U+0085. A line break, a carriage return, a vertical tab or a form feed in a rule cuts it into words, as a space does, so `"echo a\nb"` is the rule `echo a b` and works. Such a rule loads with the warning `allow[N]: this rule never allows anything: it holds a control character, and a command with a control character is refused`.

## Commands that run first: init

Some servers need a step before a command can run: you log in as a plain login, then type `sudo su`, and every command after that runs as root. The field `init` does the same for the commands of the agent: a list of commands that ksproxy runs on the server before each command of the agent. ksproxy puts nothing of its own before the agent's command, and the rules check the same words as without `init`.

```json
{
  "name": "web1",
  "host": "deploy@bastion1.example.com",
  "jumps": ["ssh deploy@192.0.2.20"],
  "init": ["sudo su", "cd /var/log"],
  "allow": ["grep ...", "systemctl status *"]
}
```

For the command `grep -c error app.log` of the agent, ksproxy runs one ssh. Its command for the server is the first entry, after the words of the jumps as for any command of a target with jumps ([JUMPS.md](../JUMPS.md#what-is-sent)):

```
ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 -- sudo su
```

Its standard input is one line, and then standard input ends:

```
cd /var/log && grep -c error app.log
```

- **The first entry opens the shell; the other entries set it up.** The first entry goes on the ssh command line in place of the agent's command. It must start a shell that reads its commands from standard input, such as `sudo su` or `sudo -i`. The other entries and the agent's command go to that shell as one line, joined by ` && `. With one entry, the line holds only the agent's command. When an entry fails, the rest does not run: the agent's command does not run, and the exit code and the error are those of the entry that failed.
- **Only the first entry may open a shell or change the user.** A later entry gets a standard input that has already ended. A shell that it opens, or a `su` that it runs, ends at once, and the next commands run in the shell from before, with the rights from before that entry. So with `["sudo su", "su - appuser"]` the agent's command would run as root, not as `appuser`. ksproxy refuses a later entry whose first word, taken after its last `/` (so `/usr/bin/sudo` counts), is one of these: `sudo`, `doas`, `su`, `pkexec`, `runuser`, `sg`, `newgrp`, `chroot`, `unshare`, `nsenter`, `setpriv`, `capsh`, `fakeroot`, `sh`, `bash`, `rbash`, `dash`, `zsh`, `ksh`, `mksh`, `fish`, `csh`, `tcsh`, `ash`, `busybox`, `ssh`, `env`, `exec`, `command`, `builtin`, `eval`, `nohup`, `nice`, `time`, `timeout`, `setsid`, `script`. ksproxy cannot know every program that opens a shell or changes the user, so put no other such program in a later entry. Put two steps in one first entry instead: `sudo su - appuser`.
- **It runs at each command, not once.** Each command of the agent is its own ssh session on the server, and `init` runs again in each one. Nothing stays between two commands: a folder or a variable that one command sets is gone at the next one.
- **No password and no terminal.** A call cannot answer a question. The login needs a sudoers entry that lets it run the first entry without a password. A server whose `sudo` wants a terminal (`Defaults requiretty`) cannot be used: ksproxy gives the shell no terminal.
- **The check when the connection opens.** When `ksproxy start`, `ksproxy doctor` or `ksproxy reconnect` opens the connection of a target with `init`, ksproxy sends `echo ksproxy-init-ok` through `init` once, in the same way as a command of the agent (here the line `cd /var/log && echo ksproxy-init-ok`), and waits up to 30 seconds for a line `ksproxy-init-ok` in its output. When that line is not there, ksproxy closes the connection again and the target is not opened: `ksproxy start` and a reconnect show it as `SKIPPED` with the reason, and `ksproxy doctor` as `FAIL`. The reasons:
  - `init failed with code N: LINE`: an entry failed. LINE is the first line of its error output that is not empty, such as `sudo: a password is required`, cut to 200 characters; without one the reason ends after the code.
  - `init did not run the check command; its first entry must open a shell that reads commands, for example "sudo su"`: the first entry ended with code 0 without running the line, as `cd /var/log` does when it is the first entry.
  - `init did not finish in 30 seconds`: the ssh of the check did not end in 30 seconds, for example because a server of a jump does not answer, or because the first entry starts a program that never ends.
  - `init was ended by signal NAME` and `init could not start: ERROR`: the ssh on your machine was ended by a signal, or could not be started.
  - `stopped`: you stopped ksproxy while the check ran.
- **A shell may print lines of its own.** A shell that reads start files, as `sudo -i` and `su -` do, may print lines such as a welcome text. They come with the output of each command.
- **Plain words only, and a list of rules.** Every entry is plain words, even where a rule of the target holds other characters: letters, digits and `_ @ % + = : , . / -`, so no quotes, pipes, `~`, `$`, `;` or `&`; it may not start with `-`, and no word may start with `=` or contain `==` or `:=`. `"allow": "any"` is refused with `init`. On a target with `init`, a word of the agent's command that no rule names and that starts with `=` or contains `==` or `:=` is refused too.
- **Never put a secret in `init`.** ksproxy keeps it in the session file, `ksproxy check` shows it, and the first entry is on a command line, where other users of a machine may see it. The agent does not get the entries: `AGENT.md` says only that its command runs in a shell that you set up for this server.
- **The reviewer is not told about `init`.** On a target with `review`, the reviewer gets the kind and the name of the target, your `review.policy` and the command, and nothing of `init` ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). So when `init` makes the commands run as root, say so in `review.policy`.
- **Safety:** when `init` makes the commands run as root, the rules are the only fence. A rule such as `grep ...` then reads every file of the server, `/etc/shadow` too. Keep the rules narrow, and name the files or folders in them.

`ksproxy check ssh web1 grep -c error app.log` prints, for the example:

```
ALLOWED by rule: grep ...
sent to web1: ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 -- sudo su
on its standard input: cd /var/log && grep -c error app.log
```

## Block rules

`block` is an optional list of rules, written like the rules of `allow` (word rules and `regex(...)` rules). A command that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that writes a word out, a `regex(...)` rule, `"allow": "any"` and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`. It is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every command as before. With `block`, a command is either refused with this text, or decided exactly as it would be without the field: `block` never allows anything.

```json
{
  "name": "web1",
  "host": "web1.example.com",
  "allow": ["systemctl status *", "systemctl restart *", "journalctl -u myapp ..."],
  "block": ["regex(systemctl restart sshd?(\\.service)?)", "regex(.*shadow.*)"]
}
```

In this example the agent may restart a service, but not the usual names of the ssh service (`sshd`, `sshd.service`, `ssh` and `ssh.service`; another spelling, such as a unit alias, is not seen), and a command with the word `shadow` in it is refused (`journalctl -u myapp -n shadow`, for example).

A narrow `allow` is the main guard. `block` is a second one: a list of words, so it is only as strong as `allow` is narrow, and the forms below show what it does not see. The list gives examples, not every form.

- **What a block rule sees.** The words of the command as the rules of `allow` see them: the command is cut on runs of spaces and tabs, the program first (`rm a`, `ls -l /var`), and matched the same way as in `allow`: `*` is one word that does not start with `-`, `...` is the rest, and a `regex(...)` rule is matched on the words joined by single spaces. On a target with `init` these are the words of the agent's whole command, as they are for `allow`, and the entries of `init` are not in them; on a target with `jumps` the jumps are not in them either. With `"allow": "any"` the command is sent as written, but the block rules see it cut on spaces and tabs, with its quotes and pipes still in the words.
- **When it is tried.** Right after the command is read into words, before the check of plain characters, the rules and the review. A command that is empty, longer than 4096 bytes or holds a control character gets its own refusal first (with `"any"` also a command that starts with `-`), and so does a target whose `jumps` or `init` cannot be used. Every other command that a block rule matches gets the block text, also one that is not plain (`cat a|b` is blocked by `cat ...`), one with a word that needs `init` on a target with `jumps`, and one that no rule of `allow` matches.
- **Under `"allow": "any"` a block list is a help against mistakes, not a guard.** The rules look at the command as the agent wrote it, and then the shell of the server reads it again: it removes quotes and backslashes, replaces variables and `$(...)`, and splits on `;`. With `"allow": "any"` and `"block": ["rm ..."]`, these commands are not blocked and run: `\rm -rf x`, `"rm" -rf x`, `'rm' -rf x`, `ls;rm -rf x`, `x=1 rm -rf x` and `$(echo rm) -rf x`. A rule `regex(.*rm.*)` sees the word only as it is written, so it blocks all six (the letters `rm` are written in each), but it does not block `r''m -rf x` or `r\m -rf x`, which the shell reads as `rm`. On a target with an `allow` list most of these forms are refused anyway as not plain (a quote, a backslash, `;`, `$` or `(` is not a plain character), unless a rule of `allow` writes the form out. `x=1 rm -rf x` is plain: it is refused as a command that no rule matches, unless a rule of `allow` lets it through, and a rule whose first word is `*` (`* ...`), a wide `regex(...)` rule (`regex(.*)`) or a rule that writes the assignment (`x=1 ...`) does, so it runs with `"block": ["rm ..."]`. Use a narrow `allow` list, not `"any"`, when the block list must hold.
- **Slow patterns and long commands.** A `regex(...)` block rule that takes longer than 100 ms on a command counts as matching: the command is refused, and the text says that the rule was too slow. A command whose words joined are longer than 1000 characters is also refused by every `regex(...)` block rule, whatever the pattern says (a command may be up to 4096 bytes, so this can happen here); a word rule is not affected. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that never blocks.** A word rule with a control character in a word never matches, because such a command is refused before the block list. It loads with the warning `block[N]: this rule never blocks anything: it holds a control character, and a command with a control character is refused`. A `regex(...)` rule that surely never matches gets a warning too, where every match must write something that no command holds: a space at the very start (`block[N]: this pattern starts with a space, which never matches: the words of a command never start with a space`), a space at the very end (`... ends with a space, which never matches: the words of a command never end with a space`), two spaces in a row (`... writes two spaces in a row, which never match: the words of a command are joined by single spaces`), a tab (`... writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces`) or a line break (`... writes a line break, which never matches: the words of a command hold no line break`). Each of the five ends with ` (a command whose words joined are over 1000 characters is blocked by every regex rule anyway)`, because that is true of every regex block rule. The words are joined by single spaces, so a command typed with a double space can be longer than 1000 characters and not be blocked. A pattern that may match, for example one with a `|` at the top, an optional part or a class, gets no warning.
- **A rule that allows nothing.** When a block rule matches every command that a rule of `allow` matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] blocks every command it matches`. A `regex(...)` rule is judged only against a rule with the same text: no warning when it is not sure.
- **The agent is told.** The notes of the target hold one line after the allowed commands: `- Blocked commands: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty, and the session file records it, so the proxy decides with the same list.
- **One judgement.** `decide` is the only place that judges a command of this kind: a command that a reviewer approves and `ksproxy check` go through it, so no second check is needed.

These forms are pinned by tests in `test/ssh-block.test.js`:

- **A program called another way.** The words are compared as written, from the first one. `rm ...` does not block `sudo rm a`, `/bin/rm a`, `sh -c rm`, `xargs rm a`, `env rm a` or `VAR=1 rm a` when `allow` lets them through (`sudo ...`, `/bin/rm *`, `sh ...`, `xargs ...`, `env ...`, a rule whose first word is `*`, or a wide `regex(...)` rule). Block the program that runs another (`sudo ...`, `sh ...`) or use `regex(.*rm.*)`, which sees all words.
- **A second command after `;` or `|`.** It is part of the words, not a new command. On a target with `init`, where a rule may write such a word out (`echo hi ; rm *`), `rm ...` and `regex(rm .*)` do not block `echo hi ; rm a`, and `grep ...` does not block `ps aux | grep java`; `regex(.*rm.*)` does. Under `"allow": "any"` the whole command is sent to the shell of the server, so `echo hi; rm a` is one word list that starts with `echo`: `rm ...` does not see it.
- **Quotes.** The command is cut on spaces and tabs, quotes or not. `rm 'a b'` has the words `rm`, `'a` and `b'`: a block rule must write them so (`rm 'a b'`), or end in `...`.
- **Letter case.** The words are compared as written, so `rm ...` does not block `RM a` and `regex(.*rm.*)` does not see `RM`.
- **`*` and flags.** A `*` is one word that does not start with `-`, as in `allow`: `rm *` does not block `rm -rf x`. To block whatever follows, end the rule with `...`.
- **The same file by another path.** `cat a` does not block `cat ./a`: the words are compared as written, and files are never looked at.
- **An empty word, a space inside a word.** The command is split on spaces and tabs, so no word is empty and none holds a space: `regex(rm  a)` (two spaces) never matches, while `regex(rm a)` matches `rm   a`.
- **What the words do not hold cannot be blocked.** What a program does by itself, the files it reads, and what the shell of the server makes of a word are not in the words.

To refuse a word wherever it stands in the command, write `regex(.*WORD.*)`, for example `regex(.*shadow.*)`: it sees the program and all arguments.

## Examples

A server you reach with your own ssh setup. Without `passwordEnv` there is no secret in the entry: `ksproxy start` opens the connection with your keys, and may ask for a password or a passphrase in its terminal. [`ksproxy reconnect`](../RECONNECT.md) opens it again with `-o BatchMode=yes` before your `options`, and, with OpenSSH 8.4 or later, an ssh that it starts for a `ProxyJump` cannot ask either, so it asks no question; what ssh writes still shows in the terminal of `start`. A server that needs a typed password or passphrase is therefore not opened again by a reconnect: the reconnect ends `SKIPPED ssh exited with code 255`; run `ksproxy start` again. A server with a password that you want ksproxy to remember has `passwordEnv` ([A saved password](#a-saved-password)); a reconnect then gives the saved value.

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

**Another example:** count the rows of a large file on a server, and bring back only the number.

The agent never gets the whole file. Each output stream is cut at 256 KiB, and `maxOutputKiB` can raise that to 4 MiB at most, so a large file does not fit. So the server does the counting, and only the number comes back.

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

- **Can do:** read up to 99 lines from the top of the file to see its columns, count all its lines, and count the lines that hold a word. For a condition on one column, such as `status` equal to `open`, it can run the small script below.
- **Allowed:** `ksproxy check ssh data1 head -n 5 /data/orders.csv`
- **Allowed:** `ksproxy check ssh data1 grep -c open /data/orders.csv`: it prints one number, the count of the lines that hold `open`.
- **Allowed:** `ksproxy check ssh data1 /usr/local/bin/csvcount status eq open`: the number of rows whose `status` is `open`.
- **Refused:** `ksproxy check ssh data1 head -n 100000 /data/orders.csv`: `head` may show at most 99 lines.
- **Refused:** `ksproxy check ssh data1 grep -c open /etc/passwd`: the rules name one file only.
- **Refused:** `ksproxy check ssh data1 cat /data/orders.csv`: no rule gives the file itself to the agent.
- **Refused:** `ksproxy check ssh data1 "/usr/local/bin/csvcount status eq open;id"`: `;` is shell syntax. A word of an ssh command that no rule names may hold only letters, digits and `_ @ % + = : , . / -`, so there are no quotes, pipes or spaces inside it, and no rule here names `open;id`.
- **Safety:** use a login without `sudo` rights that can read that file and nothing sensitive. The rules match words; the rights of the login are what really stops a read. A count still says whether the file holds a text the agent guesses.

How the counts work:

- **`wc -l`** counts every line, the header line too. **`grep -c TEXT`** counts the lines that hold that text anywhere, also inside a longer word (`open` also counts `reopened`), and a `.` in it matches any character. It cannot see columns. When no line holds the text, grep prints `0` and ends with exit code 1, so the call is shown as failed.
- **For a condition on one column,** the owner puts this script on the server, as `/usr/local/bin/csvcount`, and makes it executable. It is called as `csvcount COLUMN OP VALUE`, and `OP` is `eq`, `ne`, `gt` or `lt`. The path of the file is one fixed line at the top of the script, so the agent cannot choose another file:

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

- **It splits on commas only.** A CSV file that has commas inside quoted fields needs a real CSV reader, with the same three arguments. The header names must match exactly, with no spaces or quotes around them.
- **`gt` and `lt` compare numbers.** A cell or a value that is not a number counts as 0, and so does an empty cell. `eq` and `ne` compare as numbers when both sides look like numbers (`25.50` equals `25.5`), and as text otherwise. A blank line is a row whose cells are empty.
- **For many different questions,** a read-only `postgres` target is the better tool: see [postgres](postgres.md#examples).
