# A server behind another server: exact rules and limits

The README has the short version. This page lists every rule and every limit of `jumps`.

Some servers are only reachable from another server, with a key that is stored there. By hand you connect to the first server and type a second ssh command. `jumps` lists those further ssh commands, in order:

```json
{
  "name": "app1",
  "host": "bastion1",
  "jumps": ["ssh -i .ssh/app_key -o LogLevel=ERROR opsuser@192.0.2.10"],
  "allow": ["uptime", "systemctl status *"]
}
```

**Contents**

- [What is sent](#what-is-sent)
- [How a jump must be written](#how-a-jump-must-be-written)
- [Rules that need init](#rules-that-need-init)
- [What ksproxy guarantees](#what-ksproxy-guarantees)
- [What it depends on](#what-it-depends-on)
- [Limits](#limits)

## What is sent

`ksproxy start` opens the connection to `host`. For the call `uptime`, ksproxy sends exactly this over it:

```text
ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o LogLevel=ERROR -o ConnectTimeout=10 opsuser@192.0.2.10 -- uptime
```

ksproxy adds `-T`, `-e none` (no escape character), `-o BatchMode=yes`, `-o ConnectTimeout=10` and the `--`. The rest is your text.

With a second jump `ssh -i .ssh/inner_rsa deploy@10.0.0.5`, each ssh command is nested after the `--` of the one before it:

```text
ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o LogLevel=ERROR -o ConnectTimeout=10 opsuser@192.0.2.10 -- ssh -T -e none -o BatchMode=yes -i .ssh/inner_rsa -o ConnectTimeout=10 deploy@10.0.0.5 -- uptime
```

`ksproxy check ssh app1 uptime` prints the string that would be sent, so you can compare it with what you type by hand.

On a target with the field `init`, the first entry of `init` stands after the `--` of the last jump in place of the agent's command, and the other entries and the agent's command go on standard input, as one line joined by ` && `. The ssh of each jump passes standard input on as it is, so the shell that the first entry opens on the last server reads that line. With the two jumps of the example above and `"init": ["sudo su", "cd /var/log"]`, the call `uptime` sends `... deploy@10.0.0.5 -- sudo su`, and `cd /var/log && uptime` on standard input. See [Commands that run first: init](kinds/ssh.md#commands-that-run-first-init).

## How a jump must be written

| Rule | Detail |
|---|---|
| Count | 1 to 5 jumps on an ssh target. |
| Characters | Plain words only: letters, digits and `_ @ % + = : , . / -`. No quotes and no `~`. |
| First word | `ssh`. |
| Options | `-i`, `-p`, `-l`, `-o` and `-J`, each followed by its value as a separate word. `-p2222` and other flags are refused. Neither the login nor the host of a hop of `-J` or `ProxyJump` may start with `-`: `-J a,-x` and `-o ProxyJump=a@-x` are refused. |
| `-o` settings | `Port`, `User`, `IdentityFile`, `IdentitiesOnly`, `StrictHostKeyChecking`, `UserKnownHostsFile`, `HostKeyAlias`, `ConnectTimeout`, `AddressFamily`, `LogLevel`, `ServerAliveInterval`, `ServerAliveCountMax`, `ProxyJump`, `Compression`, `HostKeyAlgorithms`, `PubkeyAcceptedAlgorithms`, `KexAlgorithms`, `Ciphers`, `MACs`, `PreferredAuthentications`. Written as `-o Key=Value`. |
| Server | One word after the options, such as `opsuser@192.0.2.10`. Nothing may follow it. |
| Rules | The target needs a list of rules. `"allow": "any"` is an error. Without `init`, a word that is not plain is refused at the call, also when a rule names it, and `ksproxy start` and `ksproxy check` warn about each rule that holds or writes such a word, such as `ps aux \| grep *`; see [How commands arrive](kinds/ssh.md#how-commands-arrive). |

Settings that run a program or open a port on that server, such as `ProxyCommand`, `LocalCommand` and `RemoteForward`, are refused. `WarnWeakCrypto`, which `options` of a target accepts (see [the fields](kinds/ssh.md#the-fields)), is not accepted in a jump.

## Rules that need init

Each server on the way reads the command, so on a target with `jumps` and without `init` every word must be plain, named or not. A word that is not plain is refused at the call, also when a rule names it:

```text
a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, for example "init": ["sh"], because each server on the way would read it
```

`ksproxy start` and `ksproxy check` warn about such rules. The fix is `"init": ["sh"]`. With `init` the command goes to one shell on standard input, and such a rule works.

- **A word rule** with a token that is not plain (other than `*` and `...`) gets `allow[N]: this rule never allows anything: ` and the text above.
- **A `regex(...)` rule** gets a warning when a word it writes that is not plain has a place where it stands alone, as the naming reads it. The words it writes are the runs of written characters between spaces, group brackets, `|`, `^`, `$`, quantifiers, classes and escapes of a letter, a digit or a space.
  - A word in a group that may be skipped counts (`\;` in `( \; echo b)?`). A word touching an open part or a quantifier does not (`\;` in `echo a\;.*` or `echo \; ?.*`, where the space may be missing).
  - A bare `.` stays inside a run and writes a dot: `regex(echo a.\;)` writes the word `a.;` and warns, since `echo a.;` is refused with `needs init`.
  - The text: `allow[N]: a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows is refused on a target with jumps without "init"; add "init", for example "init": ["sh"], because each server on the way would read it`. Its plain commands still work.
  - A pattern in which ksproxy names nothing (a lookaround, `\b`, `\B`, a backreference, a group that turns on `m`) gets no such warning, as its words that are not plain are refused on every target.
  - The warning looks only at the pattern, so it may come for a place no command reaches, such as `\;` in `echo ( \;)?`, which needs two spaces in a row.

## What ksproxy guarantees

- Through the ksproxy tools, the only command ksproxy sends to the first server is the fixed jump followed by an allowed command, or, on a target with `init`, by the first entry of `init`, with the other entries and the allowed command on standard input.
- The agent's words come after `--`. They cannot become options of that ssh, and they cannot start another command, because no shell syntax gets through: without `init` every word must be plain, also a word that a rule names, and a word that is not plain is refused at the call with `a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, for example "init": ["sh"], because each server on the way would read it`. With `init`, a word that a rule names may hold shell syntax, as on a target without jumps ([How commands arrive](kinds/ssh.md#how-commands-arrive)): it goes on standard input to the shell of the last server only.
- A command sent to the model reviewer and approved runs with the same fixed jump.
- `"allow": "any"` is refused, in the inventory and again on every call.
- The tools never show the jump text: not in `list_targets`, the agent notes, a refusal or a log entry of a call.

## What it depends on

- **The first server's own setup is trusted.** Its shell start-up files, an alias for `ssh`, its ssh configuration and its `PATH` decide what `ssh` does there.
- **Do not also list the first server as a target**, unless you want the agent to run commands on it.
- **A last server that can connect back to the first one** can run things there.

## Limits

- The key must work without a prompt: no passphrase, and the host key already known on the server before the jump.
- An `-i` path is read on the server before that jump. A path without a leading `/` starts in that login's home folder.
- IPv6 literal addresses are not accepted. Use a name from that server's ssh configuration.
- A word that no rule names and that starts with `=`, or contains `==` or `:=`, is refused in a command for such a target. zsh may rewrite such words.
- Each hop gives up connecting after 10 seconds, unless you set `-o ConnectTimeout=...` yourself.
- A call that times out can leave the inner ssh and its command running on the servers until they end or next write output.
- The health check only sees the first server. An inner server that is down shows as a failed command.
- ssh's own messages and a server banner can name the inner address. `-o LogLevel=ERROR` hides most of them.
- `ksproxy start` does not try the jumps. A wrong key or address shows on the first call. On a target with `init` the check of `init` runs through the jumps when the connection opens, so a wrong jump skips the target there.
- The checks were made for sh, bash and zsh as login shells, and for the OpenSSH client.
