# The ssh kind

An `ssh` target is a server that you reach with your own ssh setup, also one that only other servers reach ([JUMPS.md](../JUMPS.md)). The agent runs one command on it with the `ssh_exec` tool, and the word for `ksproxy check` is `ssh`. The fields that every kind shares, the rule tokens and how to test a rule are in [RULES.md](../RULES.md), and the [README](../../README.md#targets-and-rules) has the short version of every kind.

**Contents**

- [The fields](#the-fields)
- [Your own key and ssh settings](#your-own-key-and-ssh-settings)
- [How commands arrive](#how-commands-arrive)
- [Commands that run first: init](#commands-that-run-first-init)
- [Examples](#examples)

## The fields

| Field | Rule |
|---|---|
| `ssh[].host` | An ssh destination: a name your own ssh config resolves, or a login and an address such as `deploy@192.0.2.10`. `^[A-Za-z0-9][A-Za-z0-9._@-]*$`; it may not start with `-`. |
| `ssh[].identityFile` (optional) | The path of the private key that ssh uses for `host`, absolute or starting with `~/`. It may not hold `%`, `$` or a control character, because ssh would change such a path. The file must exist and be a plain file when `ksproxy start` opens the connection. See [Your own key and ssh settings](#your-own-key-and-ssh-settings). |
| `ssh[].options` (optional) | 1 to 16 ssh settings for the connection to `host`, each one word `Key=Value`, such as `["Port=2222", "StrictHostKeyChecking=accept-new"]`. The key must be one of the [settings a jump may use](../JUMPS.md#how-a-jump-must-be-written), or `WarnWeakCrypto`, in any letter case, but not `IdentityFile` (use `identityFile`), and each key may be named once. A word holds only letters, digits and `_ @ % + = : , . / -`, and, as a word of a jump, may not start with `=` or contain `==` or `:=` (ssh runs a `ProxyJump` through your shell). A value may not start with `-`, nor may the login or the host of a hop of a `ProxyJump` list, after `ssh://` and `user@` (`ProxyJump=deploy@bastion1:2222,bastion2`). A `ProxyJump` value may not contain `%`, as ssh replaces a `%` token, such as `%h`, with a text ksproxy never checks; other values may (`UserKnownHostsFile=/x/%h`). |
| `ssh[].jumps` (optional) | ssh targets only. 1 to 5 ssh commands that follow `host`, in order, for a server that only the first one can reach. Each is `ssh`, then any of `-i -p -l -J` or `-o Key=Value` (listed settings only) with a value as a separate word, then one server. Neither the login nor the host of a hop of `-J` or `ProxyJump` may start with `-`. `allow` must be a list, not `"any"`. See [JUMPS.md](../JUMPS.md). |
| `ssh[].init` (optional) | ssh targets only. 1 to 10 commands that run on the server before each command of the agent, such as `["sudo su", "cd /var/log"]`. The first one opens the shell that runs the others and the agent's command. Each is plain words, as a command of the agent. `allow` must be a list, not `"any"`. See [Commands that run first: init](#commands-that-run-first-init). |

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

These words go only on the command line of the ssh that opens the connection, in this order: ksproxy's own `ControlPath`, `ControlPersist` and `ExitOnForwardFailure`, then your `options`, then `-i PATH -o IdentitiesOnly=yes`, then ksproxy's `ServerAliveInterval` and `ServerAliveCountMax`. ssh takes the first value it gets for a setting, so your value wins over `ServerAliveInterval`, `ServerAliveCountMax` and `IdentitiesOnly`, and you can never change the three before it, which are not in the list. The agent never sees the path or the settings: they are not in `session.json`, `AGENT.md`, `mcp.json`, `list_targets` or any answer.

## How commands arrive

- **ssh commands** arrive as one string and are tokenised strictly: at most 4096 bytes, trimmed, split on runs of spaces or tabs, and the first token may not start with `-`. Every character of every token must be one of `A-Z a-z 0-9 _ @ % + = : , . / -`. Everything else is refused and named in the error: quotes, `; | & $ \` ( ) { } < > * ? [ ] ! # ~ \`, newlines, control characters and non-ASCII. The tokens are matched against the rules, and the remote command is the tokens joined by single spaces, so no shell syntax can be present.
- **`"allow": "any"` on an ssh target** skips tokenising and matching, and the command is sent as written, so pipes and redirects work. It must still be non-empty, at most 4096 bytes, free of control characters (a tab is allowed), and not start with `-`. On a Kubernetes target `"any"` still goes through the hard refusals of [the Kubernetes command gate](kubernetes.md#the-kubernetes-command-gate).
- **On a target with `init`,** the first entry of `init` goes to the server in place of the agent's command, and the agent's command goes to the shell that it opens, on standard input. The rules check the agent's words as on a target without `init`, but a word that starts with `=` or contains `==` or `:=` is refused; see [Commands that run first: init](#commands-that-run-first-init).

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
- **Plain words only, and a list of rules.** Every entry is plain words, as a command of the agent: letters, digits and `_ @ % + = : , . / -`, so no quotes, pipes, `~`, `$`, `;` or `&`; it may not start with `-`, and no word may start with `=` or contain `==` or `:=`. `"allow": "any"` is refused with `init`. On a target with `init`, a word of the agent's command that starts with `=` or contains `==` or `:=` is refused too.
- **Never put a secret in `init`.** ksproxy keeps it in the session file, `ksproxy check` shows it, and the first entry is on a command line, where other users of a machine may see it. The agent does not get the entries: `AGENT.md` says only that its command runs in a shell that you set up for this server.
- **The reviewer is not told about `init`.** On a target with `review`, the reviewer gets the kind and the name of the target, your `review.policy` and the command, and nothing of `init` ([MODEL-REVIEW.md](../MODEL-REVIEW.md)). So when `init` makes the commands run as root, say so in `review.policy`.
- **Safety:** when `init` makes the commands run as root, the rules are the only fence. A rule such as `grep ...` then reads every file of the server, `/etc/shadow` too. Keep the rules narrow, and name the files or folders in them.

`ksproxy check ssh web1 grep -c error app.log` prints, for the example:

```
ALLOWED by rule: grep ...
sent to deploy@bastion1.example.com: ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 -- sudo su
on its standard input: cd /var/log && grep -c error app.log
```

## Examples

A server you reach with your own ssh setup. There is no secret in the entry: `ksproxy start` opens the connection with your keys, and may ask for a password or a passphrase in its terminal. [`ksproxy reconnect`](../RECONNECT.md) opens it again with `-o BatchMode=yes` before your `options`, and, with OpenSSH 8.4 or later, an ssh that it starts for a `ProxyJump` cannot ask either, so it asks no question; what ssh writes still shows in the terminal of `start`. A server that needs a typed password or passphrase is therefore not opened again by a reconnect: the reconnect ends `SKIPPED ssh exited with code 255`; run `ksproxy start` again.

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
- **Refused:** `ksproxy check ssh data1 "/usr/local/bin/csvcount status eq open;id"`: `;` is shell syntax. A word of an ssh command may hold only letters, digits and `_ @ % + = : , . / -`, so there are no quotes, pipes or spaces inside a word.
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
