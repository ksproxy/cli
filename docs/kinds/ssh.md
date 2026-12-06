# The ssh kind

An `ssh` target is a server that you reach with your own ssh setup, also one that only other servers reach ([JUMPS.md](../JUMPS.md)). The agent runs one command on it with the `ssh_exec` tool, and the word for `ksproxy check` is `ssh`. The fields that every kind shares, the rule tokens and how to test a rule are in [RULES.md](../RULES.md), and the [README](../../README.md#targets-and-rules) has the short version of every kind.

**Contents**

- [The fields](#the-fields)
- [Your own key and ssh settings](#your-own-key-and-ssh-settings)
- [How commands arrive](#how-commands-arrive)
- [Examples](#examples)

## The fields

| Field | Rule |
|---|---|
| `ssh[].host` | An ssh destination: a name your own ssh config resolves, or a login and an address such as `deploy@192.0.2.10`. `^[A-Za-z0-9][A-Za-z0-9._@-]*$`; it may not start with `-`. |
| `ssh[].identityFile` (optional) | The path of the private key that ssh uses for `host`, absolute or starting with `~/`. It may not hold `%`, `$` or a control character, because ssh would change such a path. The file must exist and be a plain file when `ksproxy start` opens the connection. See [Your own key and ssh settings](#your-own-key-and-ssh-settings). |
| `ssh[].options` (optional) | 1 to 16 ssh settings for the connection to `host`, each one word `Key=Value`, such as `["Port=2222", "StrictHostKeyChecking=accept-new"]`. The key must be one of the [settings a jump may use](../JUMPS.md#how-a-jump-must-be-written), in any letter case, but not `IdentityFile` (use `identityFile`), and each key may be named once. A word holds only letters, digits and `_ @ % + = : , . / -`, and, as a word of a jump, may not start with `=` or contain `==` or `:=` (ssh runs a `ProxyJump` through your shell). A value may not start with `-`, nor may the login or the host of a hop of a `ProxyJump` list, after `ssh://` and `user@` (`ProxyJump=deploy@bastion1:2222,bastion2`). A `ProxyJump` value may not contain `%`, as ssh replaces a `%` token, such as `%h`, with a text ksproxy never checks; other values may (`UserKnownHostsFile=/x/%h`). |
| `ssh[].jumps` (optional) | ssh targets only. 1 to 5 ssh commands that follow `host`, in order, for a server that only the first one can reach. Each is `ssh`, then any of `-i -p -l -J` or `-o Key=Value` (listed settings only) with a value as a separate word, then one server. Neither the login nor the host of a hop of `-J` or `ProxyJump` may start with `-`. `allow` must be a list, not `"any"`. See [JUMPS.md](../JUMPS.md). |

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
- **A missing file skips the target.** When the file is not found, or cannot be reached (for example under a folder you may not read), or is not a plain file (a folder, for example), `ksproxy start` skips that target with the reason, such as `identity file not found: PATH`, and `ksproxy doctor` shows it as FAIL. The other targets still open.
- **Known hosts.** `StrictHostKeyChecking=accept-new` makes ssh accept a server it sees for the first time without asking, and still refuse it when its key changes later. `StrictHostKeyChecking=no` also accepts a changed key, so someone between you and the server could pose as it; `accept-new` is the safer choice. Without either, ssh asks in the terminal of `ksproxy start`, as before.

These words go only on the command line of the ssh that opens the connection, in this order: ksproxy's own `ControlPath`, `ControlPersist` and `ExitOnForwardFailure`, then your `options`, then `-i PATH -o IdentitiesOnly=yes`, then ksproxy's `ServerAliveInterval` and `ServerAliveCountMax`. ssh takes the first value it gets for a setting, so your value wins over `ServerAliveInterval`, `ServerAliveCountMax` and `IdentitiesOnly`, and you can never change the three before it, which are not in the list. The agent never sees the path or the settings: they are not in `session.json`, `AGENT.md`, `mcp.json`, `list_targets` or any answer.

## How commands arrive

- **ssh commands** arrive as one string and are tokenised strictly: at most 4096 bytes, trimmed, split on runs of spaces or tabs, and the first token may not start with `-`. Every character of every token must be one of `A-Z a-z 0-9 _ @ % + = : , . / -`. Everything else is refused and named in the error: quotes, `; | & $ \` ( ) { } < > * ? [ ] ! # ~ \`, newlines, control characters and non-ASCII. The tokens are matched against the rules, and the remote command is the tokens joined by single spaces, so no shell syntax can be present.
- **`"allow": "any"` on an ssh target** skips tokenising and matching, and the command is sent as written, so pipes and redirects work. It must still be non-empty, at most 4096 bytes, free of control characters (a tab is allowed), and not start with `-`. On a Kubernetes target `"any"` still goes through the hard refusals of [the Kubernetes command gate](kubernetes.md#the-kubernetes-command-gate).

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
