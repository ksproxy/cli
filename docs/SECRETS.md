# Where a secret comes from

A target needs a secret when its entry names a variable, such as `tokenEnv`, `passwordEnv`, `uriEnv`, `userEnv`, `fromEnv`, a value of `secretHeaders` or `keyEnv`, or when a reviewer has a `keyEnv`. This page says where `ksproxy start`, `ksproxy doctor` and a reconnect of a target look for the value of that variable, and how you can let a command of your password manager give it.

**Contents**

- [The order of the sources](#the-order-of-the-sources)
- [A secret from a command](#a-secret-from-a-command)
- [Which field takes a variable](#which-field-takes-a-variable)
- [Asked once and remembered](#asked-once-and-remembered)
- [With several projects](#with-several-projects)
- [In ksproxy doctor](#in-ksproxy-doctor)
- [A saved ssh password](#a-saved-ssh-password)
- [The store](#the-store)
- [How the store is unlocked](#how-the-store-is-unlocked)
- [The command ksproxy secrets](#the-command-ksproxy-secrets)
- [At a reconnect](#at-a-reconnect)
- [Logins](#logins)

## The order of the sources

A secret keeps the name it has: the name of its variable. For each name that a target you chose needs (or the reviewer of that target), ksproxy takes the first of these sources that gives a value:

1. The variable itself, when it is set and not empty. This is what ksproxy has always done, and it does not change.
2. The command that your inventory names for that variable (the next section).
3. A value that ksproxy remembered in its private store.
4. One hidden question in the terminal, only when `start` runs in a terminal.

When no source gives a value, the target is skipped with the text `NAME is not set`, as before.

- Only the names of the targets that are being opened are looked up. Nothing is asked for a target you did not choose.
- A name has one value for the whole user, as with the environment. What a command gave is kept for one project in one `start`: with several projects, each project's inventory names its own commands.
- A value from a command is kept in memory only. It is never written to a file, never remembered, and hidden in every output as any secret is.
- `ksproxy doctor` uses the variable, the command and the store. It never asks for a secret; in a terminal it may ask for the passphrase of the store.
- `ksproxy check`, `status`, `log`, `init` and `mcp` read no secret.

## A secret from a command

The inventory has a top-level key `secrets`, beside `targets` and `reviewers` and not in `targets`. Each key is the name of a variable, and each value is an object with exactly one key, `command`:

```json
{
  "secrets": {
    "CLOUDFLARE_API_TOKEN": { "command": ["op", "read", "op://shop/cloudflare/credential"] },
    "JIRA_TOKEN": { "command": ["pass", "show", "shop/jira"] }
  }
}
```

The rules:

- The name follows the rule of `tokenEnv`: capitals, digits and `_`, at most 64 characters, not starting with `KSPROXY_`, and not a variable the session needs, such as `PATH`.
- `command` is a list of 1 to 32 words, each a non-empty text without a NUL character: the program, then its arguments.
- There is no shell. The words are passed as they are, so a space, a quote or a `$` in a word has no special meaning. Write each argument as its own word.
- The program is a name that is found on `PATH` (a word with no `/`) or an absolute path. A relative path such as `./op` or `bin/op` is refused.
- A name that no target and no reviewer uses is an error in the inventory, since it is most likely a typing mistake.
- A reviewer's key may have a command too.

How it runs:

- `start` runs the command only when the variable is not set. The standard output of the command is the secret. One line end at its very end is taken off and everything else is kept. The result must be 1 byte to 64 KiB of valid UTF-8 without a NUL character.
- The standard input and the standard error of the command are your terminal, so a password manager can ask you a question there.
- The command gets the environment that `start` was started with, without the credential variables that its inventory names and that every other valid inventory file names. A file that cannot be read or is not a valid inventory is skipped, and names none. The same holds for `ksproxy doctor`, and for a keychain program (`security` or `secret-tool`) that `start`, `doctor` or `ksproxy secrets` runs for the store. For `ksproxy secrets set NAME` that program does not get `NAME` either, even when no inventory names it.
- The command gets 120 seconds. After that it is stopped.
- At a reconnect the command runs without the terminal (see [At a reconnect](#at-a-reconnect)). Then what it writes to its standard error counts toward the limit of 64 KiB, as its output does.
- A command that is stopped, because it took too long or by Ctrl-C, is killed, but a program that it started itself may go on running. A command should end its own children.
- A command for a name runs once for each project in one `start`, also when several targets use the name.

When a command does not give a value, the target is skipped and ksproxy does not go on to the store or to a question: you named a command, so its failure must be seen. The text says what happened and never shows the output of the command:

| Text | Meaning |
|---|---|
| `NAME: the command failed (exit code N)` | the command ended with a code other than 0 |
| `NAME: the command took too long` | it did not end in 120 seconds |
| `NAME: the command printed nothing` | its standard output was empty |
| `NAME: the command failed (signal SIGNAL)` or `NAME: the command failed (it could not start)` | a signal ended it, or the program was not found or could not run |
| `NAME: the command printed more than 64 KiB, a NUL character or text that is not UTF-8` | the output cannot be a secret |
| `NAME: the command failed (its output did not end)` | the command ended, but a program that it started still held its standard output, so what was read may be only a part |

When it is the key of a reviewer, the target still opens and the terminal warns `review is off: ` followed by the same text.

When a command is stopped (by the two-minute limit or by Ctrl-C) while it asks for something itself, it may leave the terminal without echo. Typing `stty sane` and Enter puts it right.

The inventory is your own file. A command in it runs as you, at `start` and `doctor`, like the `command` of a local `mcp` target. The agent can never make one run: it cannot change the inventory, and it cannot name a command in a call.

## Which field takes a variable

Every field below holds the name of a variable, never a value. The variable then gets its value from the sources above: the variable itself, a command, the store or a question. Nothing else in an entry can be filled from a secret.

| Kind | Fields | The variable holds |
|---|---|---|
| `ssh` | `passwordEnv` (optional) | the login password of the server: see [A saved ssh password](#a-saved-ssh-password) |
| `kubernetes` | `tunnel.passwordEnv` (optional) | the login password of the server of its ssh tunnel; its kubeconfig is a file, not a variable |
| `local`, `sqlite`, `kafka` | none | (`kafka` names a file, not a variable) |
| `http` | `auth.bearerEnv`, or `auth.basicUserEnv` with `auth.basicPasswordEnv`, or `auth.headerEnv`, or `auth.tokenEnv` with `auth.scheme`; also each value of `secretHeaders` | a token, a user name and a password, the value of a header, or a key without its scheme word. `headers` holds plain text, not a secret |
| `command` | `env.NAME.fromEnv` | the value of one variable of the program. A plain text in `env` is not a secret: put no key there |
| `elasticsearch` | `userEnv` with `passwordEnv`, or `apiKeyEnv` | a user name and a password, or an API key |
| `rabbitmq` | `userEnv` with `passwordEnv` | a user name and a password |
| `redis` | `uriEnv`, `userEnv`, `passwordEnv` | the whole connection string, a user name, a password |
| `postgres` | `uriEnv`, `userEnv`, `passwordEnv` | the whole connection string, a user name, a password |
| `mysql` | `uriEnv`, `userEnv`, `passwordEnv` | the whole connection string, a user name, a password |
| `mongodb` | `uriEnv` | the whole connection string |
| `mcp` | `env.NAME.fromEnv` for a local server; `tokenEnv` and `userEnv` with `login`, and each value of `secretHeaders`, for a remote one | the value of one variable of the server, a token, a user name, the value of a header |
| a reviewer | `keyEnv` | the key of the model |

How the three fields of a database fit together (`postgres`, `mysql`; `redis` next to `uriEnv` is the same, with a user that is optional):

- **A whole string:** `uriEnv` alone, with `passwordEnv` when the string holds no password or you want another one. The string gives the server, the port, the user and the database, so `host` and `port` are refused next to it.
- **User and password apart:** `host`, `database`, `userEnv` and `passwordEnv`. `user` and `userEnv` are not written together.
- **A string without a login**, such as a `jdbc:` one: `uriEnv`, `userEnv` and `passwordEnv`. A `user` or `userEnv` next to `uriEnv` needs `passwordEnv`, because the password in a string belongs to the user in the string.
- **One variable for two fields is refused.** The password would then be shown as the user name. On `redis` this holds next to `uriEnv`; a `redis` entry with `host` keeps the rules of before, and hides the user name as a secret.
- **A `userEnv` named like a password is refused** on `postgres` and `mysql`: a name with `PASS`, `PASSWORD`, `PWD`, `SECRET` or `TOKEN` as one of its parts between `_`, such as `SHOP_DB_PASSWORD`, gives `userEnv: SHOP_DB_PASSWORD is named like a password; a password belongs in passwordEnv, and userEnv names the variable of the user name`. So a password swapped into `userEnv` never goes to the client as the user name. `redis` takes any name in `userEnv`, as before.

```json
{
  "secrets": {
    "SHOP_DB_URI": { "command": ["op", "read", "op://shop/db/uri"] },
    "CRM_DB_USER": { "command": ["pass", "show", "crm/user"] },
    "CRM_DB_PASSWORD": { "command": ["pass", "show", "crm/password"] }
  }
}
```

The first variable fills `"uriEnv": "SHOP_DB_URI"` of a target, the other two fill `userEnv` and `passwordEnv` of another. The pages of [postgres](kinds/postgres.md#a-connection-string-and-a-user-name-from-variables), [mysql](kinds/mysql.md) and [redis](kinds/redis.md) say which forms of a string they read.

The value of `uriEnv` is a secret as a whole, and so are the parts of it: the password, and the user name on `redis`. They are hidden in every output as any secret is. The user name of `userEnv`, or of a string, is not hidden on `postgres` and `mysql`, so that a user `shop` does not turn `shop_orders` into `[hidden]_orders` in a result. `ksproxy doctor` still hides it on your screen. The host, port, user and database of a string are never written to `session.json`, the audit log or the lines of `start`.

## Asked once and remembered

When the variable is not set, the inventory names no command for it, and the store does not hold it, `start` asks for the value in the terminal, once:

```text
CLOUDFLARE_API_TOKEN for cloudflare (hidden, Enter to skip): 
```

- What you type is not shown. Pasting works, and Backspace takes off the last character.
- Enter with nothing typed skips the target with `NAME is not set`, as before. The next `start` asks again.
- Ctrl-C ends `start`, as it always did. After Ctrl-C, or any other stop of `start`, nothing more is asked, no command and no keychain program is started, nothing is remembered, no store is made, and no further target is opened: a target whose open had already begun is not kept. A command that is running when the stop comes is stopped. A keychain program that was already running is left to end (it has a ten-second limit), and nothing is done with its answer. With several projects this holds for every project, also when one project ends on its own, such as after an error: the others are stopped as soon as it begins to end, before it closes its targets. With `--all-projects`, a project that opened no target is left out, and the others go on.
- A value longer than 64 KiB counts as an empty answer in `start`. `ksproxy secrets set` refuses it with a text of its own.
- A name is asked once per `start` (with several projects, at most once in each project), also when several targets use it, and also when the answer was empty.
- For the key of a reviewer, the question names the reviewer: `GROQ_API_KEY for the reviewer groq (hidden, Enter to skip): `.
- With several projects in one `start`, one question is asked at a time, and each question starts with the name of its project, such as `[shop] `.
- Nothing is asked when `start` does not run in a terminal, and `ksproxy doctor` never asks for a secret. The target is then skipped with `NAME is not set`.

A typed value is remembered in the store only after its target opened (`UP`, or `WARN` in place of `UP`). A typed value is tried before it is remembered in the three cases below only. There a refused value skips the target. It is not remembered, and it is asked again at the next `start`, unless another target that uses the same name opened with it in the same `start`. The cases:

- a remote `mcp` target (one with a `url`): it logs in to its server when it opens;
- a target with a `tunnel` or a `portforward` (see [TUNNELS.md](TUNNELS.md#the-portforwards-section)) of the kinds `postgres`, `mysql`, `redis`, `mongodb`, `elasticsearch` and `rabbitmq`: before it opens, `start` checks the service through the tunnel with the value, as `ksproxy doctor` does;
- a local `mcp` server that gets the value when it starts and does not list its tools: it ends, answers with an error or a wrong answer, or does not answer in time.

A reviewer's key is remembered at once, because nothing checks it at start. The terminal then says, without the value:

```text
remembered CLOUDFLARE_API_TOKEN
```

When the value cannot be written, the target still opens with the typed value, and the terminal says why it was not remembered, for example `CLOUDFLARE_API_TOKEN was not remembered: the store is locked`. The reasons are the texts of the locked store (see [How the store is unlocked](#how-the-store-is-unlocked)). The first value ever remembered makes the store; where no keychain answers, ksproxy then asks for a new passphrase twice.

What this does not catch: in every other case a wrong value is remembered at the first `start`, and it shows only when a call is refused. That is: every `http` target, also with a `tunnel` or a `portforward` (its check sends no credential); every `command` target; a local `mcp` server that lists its tools with the value; and a `postgres`, `mysql`, `redis`, `mongodb`, `elasticsearch` or `rabbitmq` target without a `tunnel` or a `portforward`. Some of them only look at the form: `http`, `elasticsearch` and `rabbitmq` refuse a value with a character that a header cannot hold, and `mongodb` one that is not a connection string. `postgres` and `mysql` with `tls` set to `verify` or `require` send the password when they open, but only a TLS failure stops the open, so a refused password is still remembered. A reviewer's key is not checked at start either, and a token can be replaced on the server later. To replace a remembered value, run `ksproxy secrets set NAME`.

A value that comes from the variable, from a command or from the store is never written to the store.

## With several projects

A `start` of several projects, such as `ksproxy start --project shop,jira --all`, opens the projects at the same time. They share one terminal and one store:

- One question is asked at a time, for the whole `start`. The next question is written only after the answer to the one before it. A credential command and the passphrase of the store wait their turn in the same way.
- Each question starts with the name of its project, such as `[shop] CLOUDFLARE_API_TOKEN for cloudflare (hidden, Enter to skip): `. The lines that say what was remembered start with it too: `[shop] remembered CLOUDFLARE_API_TOKEN`.
- The store serves every project, so a name has one remembered value for the whole user. A value remembered for `shop` is used by `jira` when its targets need the same name.
- The passphrase of the store is asked at most once for the whole `start`, not once per project.
- Each project's inventory names its own commands. A command for a name runs once for each project that needs it. A command, and a keychain program of the store, never gets the credential variables of any project of the `start`, its own or another's, nor those of the other valid inventory files.

## In ksproxy doctor

`ksproxy doctor` looks up a secret in the same order as `start`, but it stops before the question:

1. the variable;
2. the command that the inventory names for it;
3. the value remembered in the store.

- It runs a command once for each project that it checks, also when several targets of that project use the name.
- It never asks for a secret. A name that no source gives is a `FAIL` with the text of `start`, `NAME is not set`, also when `doctor` runs in a terminal.
- A failed command is a `FAIL` with its text, such as `NAME: the command failed (exit code N)`.
- It asks for the passphrase of the store only in a terminal, and only when a target needs the store. Without a terminal, such a target is a `FAIL` with `the store is locked: no terminal to ask for the passphrase`. The other texts of a store that cannot be unlocked are those of [How the store is unlocked](#how-the-store-is-unlocked).
- It never makes the store, and it never remembers anything.
- Every value that it finds is hidden in its lines, as the value of a variable is.

## A saved ssh password

`passwordEnv` on an `ssh` target, in the `tunnel` of a service target or of a `kubernetes` target, and on a new server or a new cluster under `portforwards` names a variable that holds the login password of an ssh server. It takes the sources above like any other secret: the variable, a command of `secrets`, the store, one hidden question. A key is still the better way ([ssh.md](kinds/ssh.md#a-saved-password) has the rules).

- **The value goes to one place.** `start` gives it to the `ssh` that logs in to that server, when that `ssh` asks for the password, once per login. It is not an argument, a variable of `ssh`, a file or a line of a log.
- **When it is remembered.** As for every typed secret, after the target opened. A first server of a `tunnel` or of a port forward is the exception: it is shared by the targets behind it, so a typed value is remembered as soon as its login works, before the targets behind it have opened. A value that a key made unnecessary (`identityFile` and the key was enough) is not remembered.
- **A refused value** is sent to one server once in one `start` (the same variable, `host`, `User` and `Port`), however many logins use it. The way out is a line of its own: `ksproxy secrets set NAME` for a typed or stored value; for a value from a variable or a command, change that and start again.
- **`ksproxy doctor`** never asks for it. **`ksproxy portforward`** reads the variable, the command or the store, never asks, and remembers nothing.
- **A key and no value, and nobody to ask.** With an `identityFile` and no source, where nothing can ask (`start` without a terminal, `doctor`, `ksproxy portforward`), the key alone is tried in batch mode, with no helper and no password (`doctor` and `ksproxy portforward` never ask, even in a terminal, so a key with a passphrase and no agent, or an unknown host key, fails there); a refused key ends `ssh exited with code 255; the key alone was tried: NAME is not set`. Where the terminal can ask, the question stays and Enter skips the target. Without an `identityFile` the target is skipped with `NAME is not set`.
- **At a reconnect** the value is looked up again and given once; see [At a reconnect](#at-a-reconnect). With an `identityFile` and no value found, the key alone is tried.
- **What is not saved.** A one-time code, a passphrase of a key and every other question of ssh (a host key, a jump) are asked in the terminal of `start`, hidden, and never remembered.

**The cases of a saved ssh password.** The ssh page ([kinds/ssh.md](kinds/ssh.md#a-saved-password)) has the setup and the host-key rule. These are the cases.

**The value goes to one place, and its limits**

- A value is one line of at most 1023 bytes, no NUL. Another value is refused before `ssh` starts: `WEB1_PASSWORD cannot be an ssh password: it has a line end or is longer than 1023 bytes`.
- OpenSSH 8.4 or later is needed on the machine that runs ksproxy. An older `ssh` ignores the way ksproxy answers it, and the target is skipped with `passwordEnv needs OpenSSH 8.4 or later on this machine`. A version that cannot be read counts as new enough.
- A passphrase is not saved by ksproxy: `ssh-agent` and the keychain of your system do that. A server that wants a one-time code is asked at each `start`.
- A `jump` has no `passwordEnv`: its `ssh` runs on the servers, in batch mode.
- Targets behind one first server (a `tunnel`, a port forward) share one connection, so they must give the same `passwordEnv`, `identityFile` and `options` ([TUNNELS.md](TUNNELS.md)).
- `KSPROXY_SSH` (a program of your own in place of `ssh`) must `exec` the real `ssh`. The helper knows the `ssh` that asks by its process number. A wrapper script that runs `ssh` as a child has another number, so the password is not given: it is asked in the terminal each time, and a reconnect fails.

**Key and password**

- Without `identityFile`, ksproxy adds `-o PreferredAuthentications=keyboard-interactive,password`, so ssh tries no key of your agent first and the server does not close the login after too many keys.
- With an `identityFile`, ssh tries the key first. When the key is enough, the typed value is never tried and not remembered: `WEB1_PASSWORD was not needed: ssh logged in without it`.

**No value, and nobody to ask** (`start` without a terminal, `doctor`, `ksproxy portforward`; `doctor` and `portforward` never ask, even in a terminal, and `portforward` saves nothing):

| Entry | Result |
|---|---|
| `identityFile`, key accepted | `UP`, no line about the value. ssh was tried with the key alone (`-o BatchMode=yes`, no helper, no password). |
| `identityFile`, key refused | `SKIPPED`: `ssh exited with code 255; the key alone was tried: WEB1_PASSWORD is not set`. It names the variable, never a value. |
| `identityFile`, a terminal can ask | The question stays. Enter skips the target: `WEB1_PASSWORD is not set`. |
| No `identityFile` | `SKIPPED`: `WEB1_PASSWORD is not set`. |

The same holds for the `tunnel` of a service or `kubernetes` target and for an entry of `portforwards`. No empty password is ever sent. A key with a passphrase and no agent, or an unknown host key, fails in batch mode in `doctor` and `portforward`. In `doctor` a missing value fails only when the key is refused.

**A wrong value**

- A second password question ends the login: `the server refused WEB1_PASSWORD`. A login that gave the value and then failed ends `ssh exited with code 255 after it got WEB1_PASSWORD; if the server refused it, replace it`, and the next line says how: `ksproxy secrets set WEB1_PASSWORD`, or, for a value from a variable or a command, change that and start again.
- The same value is not sent again to the same server (same variable, `host`, `User` and `Port`) in the same `start`, also when an `ssh` target and the `tunnel` of a service or `kubernetes` target share it, so an account is not locked. The other targets that use it are skipped: `not tried: an earlier login of NAME failed after it got WEB1_PASSWORD`. A value that has logged in to that server in this `start` is never marked as wrong.

**At a reconnect** ([RECONNECT.md](RECONNECT.md)) the value is looked up again and given once. Any other question (a host key, a code, a jump) ends the login: `ssh asked a question that a reconnect cannot answer`. With an `identityFile` and no value found, the key alone is tried; without one, it ends with the text of the missing secret.

## The store

ksproxy keeps the values it remembers in a private encrypted store. There is one store for every project.

- **Place.** The store is the folder `vault` in the root state folder: by default the `.ksproxy` folder of your home folder, or the folder that `KSPROXY_STATE_DIR` names. The folder is private to you (mode 0700), and each file in it is private too (mode 0600). The clean-up of `ksproxy doctor` never touches it.
- **One file for each remembered thing.** A new value replaces the old file whole. The file `vault/key.json` says how the store is unlocked (the next section).
- **File names.** The name of a file is a hash made with a key that comes from the store's key. So the name of a variable cannot be read from the folder, and it cannot be found by trying common names.
- **Inside a file.** The value is encrypted with AES-256-GCM, with a new random nonce on every write. The name, the value and the day are encrypted. In the clear are the format number, the kind of file, the nonce, the tag and the length of the encrypted part, so the length of a value can be guessed from the size of its file. A file that was changed, copied over another one, made with another key, or larger than 1 MiB is reported as damaged and never used.
- **The store is made only when something is written.** Nothing reads the store, runs a keychain program or asks for a passphrase while the folder has no `vault/key.json`. A `start` whose secrets all come from variables and commands never touches the store.

What the encryption protects against: a copy of the disk, a backup, and a file read by another user or by a target that was given too wide a folder. With a passphrase, it also protects against a program that runs as you while `start` is not running.

What it does not protect against: with the keychain, a program that runs as you can ask the keychain for the key. So the agent must still not have a shell of your user (see [SECURITY.md](../SECURITY.md)).

## How the store is unlocked

The store has a key of 32 random bytes, made when the store is made. The key is kept in one of two ways, chosen when the store is made and written in `vault/key.json`:

- **The keychain.** On macOS, ksproxy uses the program `security`, and keeps the key as a password of the service `ksproxy`. On Linux, it uses the program `secret-tool` when a session bus is there (the variable `DBUS_SESSION_BUS_ADDRESS` is set). The key reaches these programs on their standard input, never as an argument of the program. Each call has a time limit of 10 seconds. You type nothing.
- **A passphrase.** Where no keychain answers, such as WSL, a server reached over ssh, or a Linux without `secret-tool`, the key is locked with a key that `scrypt` makes from a passphrase of yours. When the store is made, ksproxy asks for the new passphrase twice, hidden. After that, `start` asks for it once per start, hidden, and only when a target needs the store. After three wrong tries, the store stays locked for that start, until a reconnect asks again (see [At a reconnect](#at-a-reconnect)). While the passphrase is asked, nothing that you type between two tries is shown; a second try that you type before its prompt appears counts as the answer to that prompt; and a Ctrl-C typed between two tries acts when the next prompt reads it.

The environment variables `KSPROXY_SECURITY` and `KSPROXY_SECRET_TOOL` may name other programs in place of `security` and `secret-tool`, as for the other programs (see [RULES.md](RULES.md)).

When two `start` runs make the store at the same time, in two terminals, the store of the one that finished first stays, and the other one then asks for the passphrase of that store.

A forgotten passphrase cannot be recovered. Remove the folder `vault` yourself, and remember the values again. The same holds when the keychain lost the key.

When `vault/key.json` was removed while files of remembered values remain, `ksproxy secrets` first says `nothing is remembered`. (A damaged `vault/key.json` gives `the store is locked: vault/key.json cannot be read` until you remove it; then the same holds.) The next `set` makes a new store with a new key, and the old files do not open with it: from then on every list prints `a damaged entry: vault/FILE` for each of them and ends with exit code 1, and `forget` cannot remove them, since their names come from the old key. Delete such a file by hand, in the folder `vault`. The list names any file of the store that cannot be read as `a damaged entry`, also one that only its permissions keep from being read, while `start` says `the store cannot be read` for such a file.

A keychain item of the service `ksproxy` can be left behind: after the folder `vault` was removed, or after a stop of `start` while the store was being made. It opens nothing, and you may delete it in your keychain.

When the store cannot be unlocked, only the targets that need a value from it are skipped. Variables and commands still work, and the other targets open. The texts:

| Text | Meaning |
|---|---|
| `the store is locked` | three wrong passphrases, the question of the passphrase was cancelled, or the terminal failed while it asked |
| `the store is locked: no terminal to ask for the passphrase` | `start` does not run in a terminal, so it cannot ask |
| `the store is locked: the keychain cannot be reached here` | the store was made with a keychain that does not answer here, such as on a Mac reached over ssh |
| `the store is locked: the keychain does not hold its key` | the keychain answers, on macOS and on Linux, but it has no key for the store, or a key that does not open it |
| `the store is locked: vault/key.json cannot be read` | the file is missing a part, is not JSON, has an unknown version, or numbers out of range |
| `the store cannot be made: vault/key.json cannot be written` | the first value was to be remembered, but the folder `vault` or its file `key.json` could not be written, for example on a full disk |
| `the store cannot be written` | a value could not be remembered or forgotten, because a file of the folder `vault` could not be written or removed |
| `the store cannot be read` | the folder `vault`, or the file of a remembered value, could not be read because of the file system, for example its permissions |

## The command ksproxy secrets

`ksproxy secrets` is for your own terminal. It shows and changes what the store remembers. ksproxy gives nothing of it to an agent. It takes no `--project`, since the store serves every project.

- **`ksproxy secrets`** lists what the store remembers, one line each, with the day it was written, in the local time of the machine. A browser login of an `mcp` target comes first, as `login PROJECT/TARGET, URL, remembered 2026-12-04` (`PROJECT` is `default` for no project; the address is the server's address without its query), then the secrets, sorted, as `secret CLOUDFLARE_API_TOKEN, ab***z, remembered 2026-12-04`. It never prints a whole value, and never a part of a token of a login. The hint is described below. With a login stored with no usable address, the line has no address. With nothing remembered (no secret and no login), it prints `nothing is remembered`. A file of the store that cannot be read is shown on stderr after the list as `a damaged entry: vault/FILE`, and the exit code is 1. When there is no store, the command makes none and asks the keychain nothing.
- **`ksproxy secrets set NAME [VALUE]`** remembers one value in place of an older one. When there is no store, `set` makes it, and asks for a new passphrase twice if no keychain answers. On success it prints `remembered NAME, HINT` on stderr, such as `remembered CLOUDFLARE_API_TOKEN, ab***z`. A VALUE of `--help` or `-h` stores nothing and prints the usage, as a wrong call does; a value that really is one of these words is typed at the question of `ksproxy secrets set NAME`. Any other value that starts with `-` is stored as it is.
  - **Without `VALUE`** it asks for the value on the terminal, hidden, as `start` does (`NAME (hidden, Enter to skip): `). When the store is there, `set` opens it before it asks, so a locked store never costs you a typed value. An empty typed answer prints `nothing changed` and changes nothing. A typed value longer than 64 KiB prints `the value is longer than 64 KiB; nothing changed` on stderr, changes nothing, makes no store, and ends with exit code 1. Ctrl-C ends the command with exit code 1 and changes nothing.
  - **With `VALUE`** it remembers that value and asks nothing. Then the value is a word of the command line: it stays in your shell history, and other programs on this machine can see it in the list of running programs while the command runs. Leave `VALUE` out to type it hidden.
  - **What a given `VALUE` may be.** Put a value with spaces or signs of the shell in single quotes (type a value that has a single quote in it); a value with an unquoted space is two words, which is the usage error. The value is stored exactly as given: no trimming. The word after `NAME` is the value, also `-x` or `--project`, except `--help` and `-h` (see above). An empty `VALUE` (a shell gives it for `"$TOKEN"` when that variable is not set; without the quotes there is no word, and ksproxy asks for the value) prints `the value is empty; nothing changed` on stderr, ends with exit code 1 and changes nothing. A `VALUE` of more than 64 KiB (65,536 bytes) is refused as the typed one is.
  - **The value is not printed back**, except its hint (described below), and it is in no error text. Keep the order: NAME first. If you swap the two words and your value has only capitals, digits and `_`, ksproxy takes it for the name and shows it, also in the list, followed by the hint of the other word. In that case run `ksproxy secrets forget` with the word it took for the name, then `set` again in the right order.
  - **The terminal.** Without a terminal `set` prints `ksproxy secrets set needs a terminal`, ends with exit code 1 and changes nothing, also when a `VALUE` is given: the command is for you. This stops a script or an agent that runs the command without a terminal, but it is no protection: a program that runs as you can make a terminal of its own, and with a store in the keychain nothing asks you. So the agent must not have a shell of your user (see [SECURITY.md](../SECURITY.md)).
  - **`NAME`** may be any well-formed variable name, so you can give a value before an inventory names it: capitals, digits and `_`, not starting with `KSPROXY_`, and not a variable the session needs, such as `PATH`. A word that breaks the rule prints the rule, with the word `NAME` in place of the word you typed, then the usage, with exit code 2. Only a word of capitals that names a variable the session needs, such as `PATH` or one that starts with `LC_`, `SSH_`, `NODE_`, `NPM_` or `XDG_`, is printed back, in `NAME: WORD is a variable the session needs; ...`.
- **`ksproxy secrets forget NAME`** takes the same kind of name as `set`; any other word is refused as above, before the store is touched. It removes one remembered value and prints `forgot NAME`. When nothing is remembered under that name, it prints `NAME is not remembered` on stderr and ends with exit code 1. It never makes the store. A name with one `/`, such as `shop/cloudflare`, is the name of a browser login, as the list shows it: `PROJECT/TARGET`, with `default` for no project (see [Logins](#logins)). `forget` takes the lock of the login (the lock file next to its item), so a `start` that is renewing this login at that moment is waited for, for up to 30 seconds; then it reads the login again, so that the server is told about the token that is current. If the lock cannot be taken in time (or a lock file is stuck), `forget` goes on without it, and it removes the lock of a running process only when that lock is older than 2 minutes, as a renewal does. It then tells the login server that the login is over: one request to the revocation address that was stored with the login, with the long token (the refresh token), or the short token (the access token) when there is none, `token_type_hint` (`refresh_token` or `access_token`) and the client id, and nothing else; the request has a limit of 30 seconds, follows no redirect, and an address in plain http is used as it is. Then the login is removed, whatever the server answered. When the server could not be told, `the server was not told that the login is over: REASON` is printed on stderr first (REASON is `it offers no revocation address`, `an address of the login is not an http or https address`, `a server of the login could not be reached`, `a server of the login answered with a redirect, which is not followed`, `a server of the login gave an answer that cannot be used` for any answer that is not 2xx, or `the remembered login cannot be read` for a damaged login or one whose tokens cannot be used), and then `forgot PROJECT/TARGET` follows with exit code 0. When the removal itself fails after the server was told, the text of the store is printed on stderr with exit code 1 and the login is kept: run `forget` again, which removes it. The list of clients that logins registered is left alone. A name with `/` whose parts do not follow the project and target rules is refused with `NAME: must be the name of a login, PROJECT/TARGET, as ksproxy secrets lists it`, the usage and exit code 2 (a word without `/` is refused as above). The usage line is the same: `forget NAME` takes the name of a login as well.

**The hint.** The list and the text of `set` show a hint of each secret: its first two characters, `***` and its last character, such as `ab***z`.

- A value of fewer than 12 characters shows only `***`, since three characters would be too large a part of it. Characters are counted as code points. `***` never tells the length.
- A character that is not a visible one (a space, a line end, a control or bidi sign, a combining mark, or a sign that is drawn as nothing, such as the Hangul fillers) shows as `?`.
- The hint is there so that you can see which value is remembered. It is made from the value when it is shown. It is not stored: no file holds a part of a value in the clear.
- Three characters of a value are then on your screen. Mind that before you share a screenshot or the output of the command.
- A browser login has no hint, and no part of its token is shown. `start` and its log show no hint when they remember a typed value, and no MCP tool gives a hint to an agent.
- The list shows the hint only when its output is a terminal, so `ksproxy secrets | grep NAME` shows the name and the day without it. The text of `set`, which needs a terminal anyway and goes to stderr, always has it. A program that runs the list without a terminal, as the shell of an agent usually does, gets no hint either. That is no protection: an agent with a shell of your user can make a terminal of its own, and with a store in the keychain nothing asks you.

The command does not test a value that `set` stores. The value is used at the next `ksproxy start`, or at the next `ksproxy reconnect` of a target that needs it, so a token that was changed on the server is replaced with `secrets set` and then tried by `ksproxy reconnect TARGET` or the next `start`.

The command may ask for the passphrase, as `start` does. A store that cannot be opened ends it with exit code 1 and one of the texts of the table above, on stderr. Any other form of the command, or `--project`, prints `usage: ksproxy secrets [set NAME [VALUE] | forget NAME]; the store serves every project, so it takes no --project`, then the usage, with exit code 2.

## At a reconnect

[`ksproxy reconnect TARGET`](RECONNECT.md) closes one target of the running `start` and opens it again. That open looks the secrets of the target up again, in this order:

1. The value that the variable had when `start` began. `start` keeps these values for the targets it selected, and only those. A variable cannot change while `start` runs: a new value in a variable needs a stop of `start` and a new start.
2. The command that your inventory names for the variable. It runs again, with the same limits and texts as at `start`, but without the terminal: its input is not the terminal (it is `/dev/null`), and what it writes to its standard error is not shown. So a password manager that needs to ask you something there fails, with a text such as `NAME: the command failed (exit code N)`; stop `start` and start it again to answer it.
3. The value remembered in the store, read again. So `ksproxy secrets set NAME`, then `ksproxy reconnect TARGET`, gives a target a new value without a restart.
4. No question. A reconnect never asks for a secret: a name that no source gives is `NAME is not set`, and the target is skipped. The one exception to the skip is a saved ssh password next to an `identityFile`: with no value found, the reconnect tries the key alone, as `start` does where it cannot ask (see [A saved ssh password](#a-saved-ssh-password)).

**A string that names another server.** The command of a `uriEnv` runs again at a reconnect, so a new string can name another server, also through a tunnel. When the server is not the one of the last open that was left open, `ksproxy reconnect` and the log say `now connects to another server (SHOP_DB_URI changed)` after the kind and the name of the target. The line names the variable, never a server.

The key of a reviewer is not looked up at a reconnect: `start` uses the key it found when it began, see [After a reconnect](MODEL-REVIEW.md#after-a-reconnect).

The target is closed first, then its secrets are looked up. So while `start` waits for an answer below, the target is closed: a call of the agent to it is refused, and a second reconnect of it is refused too.

**The passphrase of the store.** When the store needs its passphrase and the running `start` has not unlocked it yet, `start` asks for it in its own terminal, as at its begin (`passphrase of the ksproxy store (hidden): `, up to three tries). Before it writes the question, `start` tells `ksproxy reconnect`, which prints `waiting for the passphrase of the store in the terminal of start`. Here:

- Ctrl-C at the question cancels only the question: `start` keeps running, and the reconnect ends `SKIPPED the store is locked`.
- A Ctrl-C typed after the right passphrase was given does not undo it.
- After three wrong tries, or a cancelled question, the reconnect ends `SKIPPED the store is locked`, and the next reconnect asks again.
- A stop of `start` ends the question at once.
- When `start` has no terminal to ask on, nothing is asked, and the reconnect ends `SKIPPED the store is locked in the running start: stop start and start it again`.
- Two reconnects that need the locked store at the same moment share one question, and both commands say that they wait.
- A store that the keychain unlocks, or that `start` has unlocked already, asks nothing.

**A browser login.** A remembered login of an `mcp` target is read again from the store. When it has ended, or there is none, the running `start` logs in again through the browser, and `ksproxy reconnect` shows the address and opens the browser; see [A new browser login](RECONNECT.md#a-new-browser-login). The new login is written to the store once the target is up. When the store does not exist yet, it is made then: the keychain asks nothing; else `start` asks for a new passphrase twice in its terminal, and the command prints `waiting for the passphrase of the store in the terminal of start` first. Ctrl-C there, or a `start` without a terminal, leaves the target up and the login not remembered.

**A failure of the store that stays.** Only `the store is locked` (three wrong tries, or a cancelled question) is forgotten at the next reconnect. Any other failure to open the store, once the running `start` has met it, at its begin or at a reconnect, stays until `start` is stopped and started again, also after the store was mended: `the store is locked: vault/key.json cannot be read`, `the store is locked: the keychain cannot be reached here`, `the store is locked: the keychain does not hold its key`, `the store cannot be made: vault/key.json cannot be written`, and, without a terminal, `the store is locked in the running start: stop start and start it again`. So after one of these, `ksproxy secrets set NAME`, then `ksproxy reconnect TARGET`, does not help: stop `start` and start it again.

## Logins

An `mcp` target with `"login": "oauth"` logs in through your browser (see [kinds/mcp.md](kinds/mcp.md#the-oauth-login-in-a-browser)). ksproxy keeps that login in the store, like a remembered value.

- **What is kept.** One file for each target, under the name `PROJECT/TARGET` (`default/TARGET` for the default project). It holds the short token and the long token, when the short one ends, the server's `url`, the authorization server, the client id, the scopes that were asked, and the revocation address of the authorization server, when it has one, where `ksproxy secrets forget` tells it that the login is over. It is encrypted like every file of the store.
- **When it is written.** A login made in the browser is written once its target is `UP`; a store that is not there yet is made then, as for a typed value. A renewal writes the new tokens over the old ones. A lock file next to the login makes two processes take turns to renew it. In a rare race both may renew; the server then refuses one, and that login ends. When a write fails, `start` says `the login was not remembered: REASON` or `the renewed login was not remembered: REASON; the next start logs in again`, on the terminal only.
- **When it is used.** By every later `start` and by `ksproxy doctor`, for the same project, target, `url` and authorization server. A login whose file cannot be read is not used, and the next login replaces it. A store that cannot be unlocked skips the target with one of the texts of [How the store is unlocked](#how-the-store-is-unlocked). `doctor` never makes a new login.
- **The scopes.** When the target names `scopes`, a remembered login is used only when it was asked for every one of them. So after you add names to `scopes`, the next `start` in a terminal logs in again. A login with more scopes than the target names is still used: to log in again with fewer permissions, run `ksproxy secrets forget PROJECT/TARGET` first.
- **`vault/clients.json`.** The client id that each authorization server gave ksproxy, for each answer address, so that a login does not register ksproxy again. It is written at the registration, before the login is done, also when the login then fails or is stopped. It is plain JSON, not encrypted, private to you (mode 0600), and holds no secret: a client secret that a server gives is never kept. Without a `callbackPort`, every browser login registers again, since the answer address has another port each time. The newest 100 entries are kept.
