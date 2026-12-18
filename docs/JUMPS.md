# A server behind another server: exact rules and limits

Reach a server that only another server reaches. This page lists every rule and every limit of `jumps`. The short version is in the README.

Some servers are only reachable from another server, with a key stored there. By hand you connect to the first server and type a second ssh command. `jumps` lists those further ssh commands, in order.

**Contents**

- [What is sent](#what-is-sent)
- [How a jump must be written](#how-a-jump-must-be-written)
- [Rules that need init](#rules-that-need-init)
- [What ksproxy guarantees](#what-ksproxy-guarantees)
- [What it depends on](#what-it-depends-on)
- [Limits](#limits)

## What is sent

1. Add the jump to an ssh target:

   ```json
   {
     "name": "app1",
     "host": "bastion1",
     "jumps": ["ssh -i .ssh/app_key -o LogLevel=ERROR opsuser@192.0.2.10"],
     "allow": ["uptime", "systemctl status *"]
   }
   ```

2. Test it. Nothing is opened: `ksproxy check ssh app1 uptime` prints the string that would be sent, so you can compare it with what you type by hand.

```text
ALLOWED by rule: uptime
sent to app1: ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o LogLevel=ERROR -o ConnectTimeout=10 opsuser@192.0.2.10 -- uptime
```

ksproxy adds `-T`, `-e none` (no escape character), `-o BatchMode=yes`, `-o ConnectTimeout=10` and the `--`. The rest is your text. `ksproxy start` opens the connection to `host`, and the call goes over it.

<details>
<summary>Two jumps, and a target with <code>init</code>: the strings sent</summary>

**Two jumps.** Each ssh command is nested after the `--` of the one before it. With a second jump `ssh -i .ssh/inner_rsa deploy@10.0.0.5`, the call `uptime` sends:

```text
ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o LogLevel=ERROR -o ConnectTimeout=10 opsuser@192.0.2.10 -- ssh -T -e none -o BatchMode=yes -i .ssh/inner_rsa -o ConnectTimeout=10 deploy@10.0.0.5 -- uptime
```

**With `init`.** The first entry of `init` stands after the `--` of the last jump, in place of the agent's command. The other entries and the agent's command go on standard input, as one line joined by ` && `. The ssh of each jump passes standard input on as it is, so the shell that the first entry opens on the last server reads that line.

```json
{
  "name": "app2",
  "host": "bastion1",
  "jumps": [
    "ssh -i .ssh/app_key -o LogLevel=ERROR opsuser@192.0.2.10",
    "ssh -i .ssh/inner_rsa deploy@10.0.0.5"
  ],
  "init": ["sudo su", "cd /var/log"],
  "allow": ["uptime"]
}
```

`ksproxy check ssh app2 uptime` prints the end of the string as `... deploy@10.0.0.5 -- sudo su`, then:

```text
on its standard input: cd /var/log && uptime
```

More about `init`: [Commands that run first: init](kinds/ssh.md#commands-that-run-first-init).

</details>

## How a jump must be written

| Rule | Detail |
|---|---|
| Count | 1 to 5 jumps on an ssh target. |
| Characters | Plain words only: letters, digits and `_ @ % + = : , . / -`. No quotes and no `~`. |
| First word | `ssh`. |
| Options | `-i`, `-p`, `-l`, `-o` and `-J`, each followed by its value as a separate word. `-p2222` and other flags are refused. |
| `-J` hops | Neither the login nor the host of a hop of `-J` or `ProxyJump` may start with `-`: `-J a,-x` and `-o ProxyJump=a@-x` are refused. |
| `-o` settings | Only the ones in the list below, written as `-o Key=Value`. |
| Server | One word after the options, such as `opsuser@192.0.2.10`. Nothing may follow it. |
| Rules | The target needs a list of rules. `"allow": "any"` is an error. |

<details>
<summary>The <code>-o</code> settings that a jump may use</summary>

`Port`, `User`, `IdentityFile`, `IdentitiesOnly`, `StrictHostKeyChecking`, `UserKnownHostsFile`, `HostKeyAlias`, `ConnectTimeout`, `AddressFamily`, `LogLevel`, `ServerAliveInterval`, `ServerAliveCountMax`, `ProxyJump`, `Compression`, `HostKeyAlgorithms`, `PubkeyAcceptedAlgorithms`, `KexAlgorithms`, `Ciphers`, `MACs`, `PreferredAuthentications`. Written as `-o Key=Value`.

</details>

> [!IMPORTANT]
> Settings that run a program or open a port on that server, such as `ProxyCommand`, `LocalCommand` and `RemoteForward`, are refused. `WarnWeakCrypto`, which `options` of a target accepts (see [the fields](kinds/ssh.md#the-fields)), is not accepted in a jump.

## Rules that need init

Each server on the way reads the command. So on a target with `jumps` and without `init`, **every word must be plain, named by a rule or not.**

- **At the call:** a word that is not plain is refused, also when a rule names it.
- **At start and check:** `ksproxy start` and `ksproxy check` warn about each rule that holds or writes such a word, such as `ps aux | grep *`.
- **Why:** see [How commands arrive](kinds/ssh.md#how-commands-arrive) for plain and named words.
- **The fix:** add `"init": ["sh"]`. The command then goes to one shell on standard input, and such a rule works.

<details>
<summary>The refusal and the warning, word for word</summary>

The refusal, word for word:

```text
a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, for example "init": ["sh"], because each server on the way would read it
```

A word rule with a token that is not plain (other than `*` and `...`) gets `allow[N]: this rule never allows anything: ` and the text above. Real output of `ksproxy check ssh app1 uptime` when `app1` also has the rule `ps aux | grep *` as `allow[2]`:

```text
WARNING: ssh "app1": allow[2]: this rule never allows anything: a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, for example "init": ["sh"], because each server on the way would read it
```

</details>

<details>
<summary>The warning for a <code>regex(...)</code> rule</summary>

- **A `regex(...)` rule** gets a warning when a word it writes that is not plain has a place where it stands alone, as the naming reads it. The words it writes are the runs of written characters between spaces, group brackets, `|`, `^`, `$`, quantifiers, classes and escapes of a letter, a digit or a space.
  - A word in a group that may be skipped counts (`\;` in `( \; echo b)?`). A word touching an open part or a quantifier does not (`\;` in `echo a\;.*` or `echo \; ?.*`, where the space may be missing).
  - A bare `.` stays inside a run and writes a dot: `regex(echo a.\;)` writes the word `a.;` and warns, since `echo a.;` is refused with `needs init`.
  - The text: `allow[N]: a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows is refused on a target with jumps without "init"; add "init", for example "init": ["sh"], because each server on the way would read it`. Its plain commands still work.
  - A pattern in which ksproxy names nothing (a lookaround, `\b`, `\B`, a backreference, a group that turns on `m`) gets no such warning, as its words that are not plain are refused on every target.
  - The warning looks only at the pattern, so it may come for a place no command reaches, such as `\;` in `echo ( \;)?`, which needs two spaces in a row.

</details>

## What ksproxy guarantees

> [!IMPORTANT]
> Through the ksproxy tools, the only command ksproxy sends to the first server is the fixed jump followed by an allowed command. On a target with `init`, it is the first entry of `init`, with the other entries and the allowed command on standard input.

- **The agent's words come after `--`.** They cannot become options of that ssh, and they cannot start another command, because no shell syntax gets through. Without `init`, every word must be plain, also a word that a rule names. With `init`, a word that a rule names may hold shell syntax, as on a target without jumps ([How commands arrive](kinds/ssh.md#how-commands-arrive)): it goes on standard input to the shell of the last server only.
- **A command that the reviewer approves** runs with the same fixed jump.
- **`"allow": "any"` is refused,** in the inventory and again on every call.
- **The jump text is never shown.** Not in `list_targets`, the agent notes, a refusal or a log entry of a call.

## What it depends on

- **The first server's own setup is trusted.** Its shell start-up files, an alias for `ssh`, its ssh configuration and its `PATH` decide what `ssh` does there.
- **Do not also list the first server as a target,** unless you want the agent to run commands on it.
- **A last server that can connect back to the first one** can run things there.

## Limits

- **No prompt.** The key must work without a prompt: no passphrase, and the host key already known on the server before the jump.
- **Where `-i` is read.** An `-i` path is read on the server before that jump. A path without a leading `/` starts in that login's home folder.
- **10 seconds.** Each hop gives up connecting after 10 seconds, unless you set `-o ConnectTimeout=...` yourself.
- **A timeout** can leave the inner ssh and its command running on the servers until they end or next write output.
- **The inner address can show.** ssh's own messages and a server banner can name it; `-o LogLevel=ERROR` hides most.
- **Tested for** sh, bash and zsh as login shells, and the OpenSSH client only.
- **No try at start.** `ksproxy start` does not try the jumps. A wrong key or address shows on the first call. On a target with `init`, the check of `init` runs through the jumps when the connection opens, so a wrong jump skips the target there.

<details>
<summary>More limits</summary>

- The health check only sees the first server. An inner server that is down shows as a failed command.
- IPv6 literal addresses are not accepted. Use a name from that server's ssh configuration.
- A word that no rule names and that starts with `=`, or contains `==` or `:=`, is refused in a command for such a target. zsh may rewrite such words.

</details>
