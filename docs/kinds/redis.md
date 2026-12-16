# The redis kind

A `redis` target is a Redis server, reached over TCP or TLS. The agent sends one command with the `redis_command` tool, and the word for `ksproxy check` is `redis`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Block rules](#block-rules)
- [Examples](#examples)

## Reference

ksproxy speaks the Redis protocol itself, over TCP or TLS, so nothing has to be installed.

```json
{
  "targets": {
    "redis": [
      {
        "name": "cache",
        "host": "cache.internal.example",
        "port": 6379,
        "tls": false,
        "db": 0,
        "userEnv": "REDIS_USER",
        "passwordEnv": "REDIS_PASSWORD",
        "description": "cache, read only",
        "allow": ["GET *", "TTL *", "HGETALL *", "KEYS user:*", "INFO ..."],
        "block": ["regex(GET secret:.*)", "regex(.*secret.*)"]
      }
    ]
  }
}
```

`block` is optional: a list of rules that refuse a command, whatever `allow` holds (see [Block rules](#block-rules)). `port` defaults to 6379, `tls` to `false` and `db` to 0. `userEnv` and `passwordEnv` are both optional, but a user needs a password. With `tls` the certificate is checked against the host name, and there is no way to turn that off. TLS is off unless you write `"tls": true`; without it, the password, every command and every answer travel in plain text, so turn TLS on wherever the server offers it. Behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca). When the password is set, `ksproxy start` sends `AUTH` first, and `SELECT` when `db` is not 0.

- **Flag and label.** `ksproxy start --redis a,b`. Label `rds`.
- **Tunnel.** `tunnel` is allowed. No port is opened: the connection goes through the ssh stream, and with `tls` the certificate is still checked against the real host. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Port forward.** `portforward` takes the place of `host`, `port` and `tunnel`: the host and port come from the `to` of the port forward. See [TUNNELS.md](../TUNNELS.md#the-portforwards-section).
- **Tool.** `redis_command { target, command, timeout_seconds? }`.
- **Words and rules.** The command is plain words separated by spaces and tabs. The command name, and the subcommand of a command that has subcommands (`CONFIG`, `CLIENT`, `ACL`, `CLUSTER`, `OBJECT`, `XINFO` and the like), have their letters `a` to `z` turned into capitals, in the call and in every word rule, before matching. No other letter is changed, so a word with a letter such as `ſ` (U+017F) or the ligature `ﬂ` (U+FB02) never equals a command name or a subcommand. Every other word must match exactly. A star inside a word is literal. Rules:
  - `GET *` allows `get user:42` and `GET user:42`, and refuses `GET a b` and `SET a b`.
  - `KEYS user:*` allows only the command `KEYS user:*`, with the star as written. Write `KEYS *` to allow any one pattern. Take care: the pattern `*` reads the whole keyspace and blocks the server while it does.
  - `regex(HGET user:[0-9]+ name)` allows `HGET user:7 name`. A regex rule sees the command name in capitals.
- **What a rule names.** A word is named when a rule writes it: a literal word of a word rule (the command name and the subcommand without regard to the case of `a` to `z`), or, for a `regex(...)` rule, a word that the pattern writes standing alone, in capitals for the command name and the subcommand. Standing alone means a plain space or an end of the pattern on each side, looking past the brackets of a group and `|`, so a word that touches an open part of the pattern is not named: `regex(.*FLUSHDB.*)`, `regex(FLUSHDB\S*)` and `regex(CONFIG GET requirepass.*)` name neither `FLUSHDB` nor `requirepass`. A word in an optional group counts when the match used the group: `regex((?:FLUSHDB )?.*)` names `FLUSHDB` in `FLUSHDB x`. Each top-level alternative of the pattern is named on its own, and words that one check tests together, such as `CONFIG` and `SET`, must be named by the same alternative: `regex(\S+ SET \S+ \S+|CONFIG \S+ .*)` does not open `CONFIG SET a b`, while `regex(CONFIG SET \S+ \S+|\S+ \S+ .*)` does. A word that `*` or `...` matched, or that a regex matched without writing it, is not named, and under `"allow": "any"` nothing is named. See [RULES.md](../RULES.md#what-a-rule-opens).
- **Closed unless a rule names them** (checked before any rule, and again with the rule that allowed the call when it is carried out). A rule that matches but leaves one of these unnamed is passed over, and the next rule is tried; with no rule left, the refusal ends `no rule of this target names it` and is never sent to the reviewer. A reviewer's approval names nothing.
  - scripts and code: `EVAL`, `EVALSHA`, `EVAL_RO`, `EVALSHA_RO`, `FCALL`, `FCALL_RO`, `FUNCTION`, `SCRIPT`, `MODULE`, `DEBUG`, `TFCALL`, `TFCALLASYNC`, `TFUNCTION`, `PFDEBUG`, `PFSELFTEST`: open when the rule names the command name;
  - whole-server commands: `SHUTDOWN`, `FLUSHALL`, `FLUSHDB`, `SWAPDB`, `REPLICAOF`, `SLAVEOF`, `FAILOVER`, `MIGRATE`, `RESTORE`, `RESTORE-ASKING`, `SAVE`, `BGSAVE`, `BGREWRITEAOF`, `REPLCONF`: the same. So `FLUSHDB` and `flushdb` allow `FLUSHDB`, while `*`, `...`, `regex(.*)` and `"any"` do not;
  - commands that block or never return: `MONITOR`, `SUBSCRIBE`, `PSUBSCRIBE`, `SSUBSCRIBE`, `WAIT`, `WAITAOF`, `BLPOP`, `BRPOP`, `BLMOVE`, `BRPOPLPUSH`, `BZPOPMIN`, `BZPOPMAX`, `BLMPOP`, `BZMPOP`: the same. A call reads the first reply and then closes its connection, so `SUBSCRIBE` and `MONITOR` show only their first reply, and a blocking command that gets no data ends at the call's time limit, which closes the connection;
  - `XREAD` or `XREADGROUP` with `BLOCK`: open when the rule names the command name and every word `BLOCK` of the call, so `XREAD BLOCK ...` opens it and `XREAD ...` does not;
  - connection commands: `AUTH`, `HELLO`, `RESET`, `QUIT`, `SELECT`, `MULTI`, `EXEC`, `WATCH`, `DISCARD`: open when the rule names the command name. Each call has its own connection, so they change only the connection of that one call, and the next call starts again with the `AUTH` and `SELECT` of the target. Take care: a rule that names `AUTH` lets the agent try a user name and password and see whether the server takes them;
  - `CLUSTER` except `INFO`, `NODES`, `SLOTS`, `SHARDS` and `MYID`; `CONFIG` except `GET`; `ACL` except `WHOAMI`; `CLIENT` except `INFO`, `ID` and `GETNAME`: another subcommand opens when the rule names the command name and the subcommand, so `CONFIG SET ...` allows `CONFIG SET maxmemory 1` and `CONFIG ...` does not;
  - `CONFIG GET` with an argument that holds `*`, `?`, `[` or `\`, or that holds `pass`, `auth` or `masteruser` in any letter case: such an argument opens when the rule names `CONFIG`, `GET` and that argument, as written, so `CONFIG GET requirepass` allows it and `CONFIG GET *` does not. A pattern such as `CONFIG GET *` returns every setting, and names such as `masterauth`, `masteruser` and `tls-key-file-pass` hold credentials that ksproxy does not know and so cannot hide. What you take on when a rule names one: ksproxy hides only the values of the target's own secrets, so the reply to `CONFIG GET requirepass` is hidden only where it equals the password of the target. A target that logs in as another Redis user (`userEnv`), or whose password differs, shows the password of the default user in clear once a rule names `CONFIG GET requirepass`. This check is not the real guard: give the target's Redis user no `config` right (for example `-config` or `-@admin` in its ACL) when it does not need one;
  - a word with a character outside letters, digits and `_ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |`: open in a word that the rule names, so `SET k "a"` allows the quotes as written; a control character never. A value with a space can never be sent, and a word rule cannot write a space character other than the space either, because it is cut on each of them (U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000, U+FEFF): a word that holds one is named only by a `regex(...)` rule that writes it.
- **Refused whatever the rules say.** A command that is empty, longer than 4096 bytes or 64 words, a first word that is not a command name, and a control character in any word. And the commands after which the server sends no reply that a call can read, since a call reads exactly one reply to its command: `SYNC` and `PSYNC` (the server sends a raw copy of its data, which a call cannot read: in place of a reply to `SYNC`, and after the first reply to `PSYNC`, where it can come in the same answer as that reply and then makes the whole call fail), `CLIENT REPLY OFF` and `CLIENT REPLY SKIP`, and `REPLCONF` with `ACK` or `GETACK` (no reply at all). A word rule that names one of these loads, but `ksproxy start` and `ksproxy check` warn: `allow[N]: this rule never allows anything: ksproxy cannot read the answer to SYNC`. A `regex(...)` rule whose pattern starts with one of these written out gets the same warning, for example `regex(SYNC)`, `regex(PSYNC .*)` or `regex(CLIENT REPLY OFF)`: ksproxy reads the plain start of a pattern without `|`, letters, digits, `_`, `-` and spaces up to the first other character, and takes a word there only when a space or the end of the pattern follows it. When it cannot be sure, as for `regex(SYNC|GET .*)` or `regex(REPLCONF listening-port [0-9]+ ACK .*)`, there is no warning, and the rule still never allows these commands.
- **Commands that need care in a rule.** `SORT`, `GEORADIUS` and `GEORADIUSBYMEMBER` write a new key when they are given `STORE`, or `STOREDIST` for the geo commands, so a rule such as `SORT ...` allows a write. `KEYS *` reads the whole keyspace. Name these commands with care, with the exact words you mean. A rule that names `EVAL`, `EVALSHA`, `FCALL`, `FUNCTION` or `SCRIPT` lets a script run any command that the Redis user may run, on any key and in another database, so it goes around every other rule of the target. `CONFIG SET` takes more than one pair of name and value in the same call, so a rule such as `CONFIG SET maxmemory *` allows only that one setting, while `CONFIG SET ...` allows every setting.
- **Never reviewed.** Nothing beyond the refusals above: a closed command that no rule names is refused, not reviewed.
- **Installed on the machine.** Nothing.
- **Limits.** One timer covers the connection and the reply, and it is the call's time limit. A reply larger than the read limit is not shown at all: the call fails with `the reply is larger than the output limit and was cut off`. The read limit is the output limit, 256 KiB by default, plus a margin of 32 KiB, and more when a secret of the target has more than 128 characters (8 KiB less 1 KiB for each 1024 characters of the longest one). That size is counted in the raw reply, secrets included, so whether a reply near the limit is shown can tell something of the length of a secret in it. A smaller reply is shown cut at the output limit. A reply nested deeper than 32 levels or with an unknown type is an error. The reply is shown as the usual Redis client shows it: strings in double quotes with special characters escaped, `(integer) N`, `(nil)` and numbered lists. A refused `AUTH` or `SELECT` gives a fixed text and never repeats the server's answer. The user name and the password, as written and as shown escaped, are replaced by `[hidden]`.

### A connection string from a variable

`uriEnv` names a variable that holds the whole connection string, so that the inventory holds no address and no login. The variable can come from a command (see [SECRETS.md](../SECRETS.md#a-secret-from-a-command)).

```json
{ "name": "shop-cache", "uriEnv": "SHOP_CACHE_URI", "tls": true, "allow": ["GET *", "TTL *"] }
```

- **The entry.** `uriEnv` and `host` or `port` are refused together (`give uriEnv or host, not both`): the string names the server. `db` may be left out. `userEnv` next to `uriEnv` needs `passwordEnv`, since the password in a string belongs to the user in the string. One variable in two of `uriEnv`, `userEnv` and `passwordEnv` is refused. A `userEnv` named like a password is not refused on `redis`, as before: the kind hides the user name as a secret. What the entry names wins over the string for `db`, `userEnv` and `passwordEnv`, but the string's own parts are checked all the same.
- **The forms that are read.** `redis://` and `rediss://`, as Upstash, Heroku and ioredis write them: `redis://default:PASSWORD@cache.example.test:6379/0`. The user may be left out (`redis://:PASSWORD@host`: the password is sent alone), and so may the password when there is no user. The path is the `db`, 1 to 5 digits; with no path, and no `db` in the entry, it is 0. IPv6 addresses are taken without their brackets. No `jdbc:` and no `+driver` are read. A user and a password are decoded from `%40`-style escapes. The refusals and their texts are those of [postgres](postgres.md#a-connection-string-and-a-user-name-from-variables): several servers, a raw `@`, `/`, `?`, `#` or `%`, a string over 8 KiB, and the forms left for later (`host:6380,password=...,ssl=True` of .NET and Azure, JSON).
- **The login.** A user without a password is refused (`SHOP_CACHE_URI names a user without a password; add "passwordEnv" to the target`). No user and no password gives a server without a login, as today, and `start` notes `SHOP_CACHE_URI holds no login`, since a string that was cut at a raw `#` looks the same.
- **Options after the `?`** that would change the server, the login or the database are refused, as for `postgres`. Every other option is not used, and `start` gives a note such as `SHOP_CACHE_URI: not used: 2 options`.
- **TLS.** `tls` of the entry is the only switch. `rediss://`, or a TLS option of the string, asks for `"tls": true`: when the entry does not name `tls`, the target is skipped with `SHOP_CACHE_URI asks for TLS; set "tls": true on the target, or name "tls" yourself to accept less`. An entry that names `tls` wins, also `"tls": false`, which then ignores the `rediss` of the string (the note says so). With `"tls": true` the certificate is checked against the host of the string. The `redis` kind has no `caFile`: a server with a certificate that it signed itself (some managed providers, such as Heroku's Redis) needs the CA in `extraCaFiles` (see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca)), and works only when the certificate names the host.
- **What is hidden.** The whole string, the password and the user name, raw and escaped, are hidden in every answer, as the values of `userEnv` and `passwordEnv` are, and so are the values of the options that hold another secret, such as `sslpassword`, as on [postgres](postgres.md#a-connection-string-and-a-user-name-from-variables). A user name that is a common default (`default`) is not counted in the warning of `start` on short secrets. The host, port and database of a string are never written to `session.json`, the audit log, the `OPENING` line, `AGENT.md` or `list_targets`.
- **At a reconnect** the command runs again, so a new string can name another server: `ksproxy reconnect` then says `now connects to another server (SHOP_CACHE_URI changed)`. Through a `tunnel` the route goes to the host of the string, and `rediss://` works: the certificate is checked against the real host. With a `portforward`, the server of the string must be the `to` of the port forward.

**Mind that** whoever controls the string chooses the server that gets the password of `passwordEnv`. See [SECURITY.md](../../SECURITY.md).

## Block rules

`block` is an optional list of rules, written like the rules of `allow` (word rules and `regex(...)` rules). A command that one of them matches is refused, whatever `allow` holds: a rule that matches it, a rule that names its command word (`FLUSHDB`, `EVAL ...`), `"allow": "any"` and `review` do not change that. The refusal is `blocked for this target by the rule block[N]: RULE`, with the short text `blocked`. It is never sent to a reviewer, and a reviewer cannot approve it. A target without `block`, or with `[]`, decides every command as before. With `block`, a command is either refused with this text, or decided exactly as it would be without the field: `block` never allows anything.

```json
{
  "name": "cache",
  "host": "cache.example.com",
  "allow": ["GET *", "MGET ...", "DEL *", "INFO ..."],
  "block": ["regex(DEL session:.*)", "regex(.*secret.*)"]
}
```

- **What a block rule sees.** The very words that an `allow` rule sees: the command name and the subcommand in capitals, every other word as written (`GET user:42`, `CONFIG GET maxmemory`). They are matched the same way: `*` is one word that does not start with `-`, `...` is the rest, a star inside a word is literal, and a `regex(...)` rule is matched on the words joined by single spaces. A block rule is tried after the reader has read the command (an empty command, a command over 4096 bytes or 64 words, a control character), and before everything else. So a command that the reader refuses gets the text of the reader, and every other command that a block rule matches gets the block text, also when it holds a character that no rule names, or is a closed command such as `FLUSHDB` or `SYNC`: nothing else is read. A call is checked again when it is carried out, with the words read again from the very input, so a decision that holds a stale approval can never run a blocked command.
- **Letter case.** A word rule in small letters blocks as it would allow: `get *` blocks `GET k` and `get k`, because the command name and the subcommand of the rule are put in capitals as those of the command are (`config get ...` blocks `CONFIG GET maxmemory`). Every other word is compared as written: `GET secret` does not block `GET Secret`, and `FLUSHALL ASYNC` does not block `FLUSHALL async`. A `regex(...)` rule sees the command in capitals, so a pattern that must begin with a small letter never matches, as in `allow`. `ksproxy start` and `ksproxy check` give two warnings for this:
  - `block[N]: this pattern writes the command name or the subcommand in small letters, but a regex rule sees them in capitals, so it never matches`. It is given when the pattern is dead for sure: every top-level alternative, after an optional `^` and looking into a leading group (`(`, `(?:`, a named group) and each of its alternatives, starts with a literal letter a to z that is not made optional (no `?`, `*` or `{0` after it or after the group). Examples: `regex(eval.*)`, `regex(flushdb|flushall)`, `regex(^flushdb$)`, `regex(get\s+secret.*)`, `regex((get|mget) .*)`, `regex(get )`, `regex(get[a-z]* .*)`. It is also given when the plain start of the pattern writes the subcommand of a command that has subcommands in small letters (`regex(CONFIG get .*)`). One alternative that can start otherwise (a capital, a class, a dot, a look-around group, a `(?i:` group, an optional letter) means no such warning.
  - `block[N]: this pattern writes "flushdb", a command name, in small letters: a regex rule sees the command name in capitals (FLUSHDB), so this matches flushdb only as another word, such as a key`. It is given for a pattern that is not dead for sure, such as `regex(.*flushdb.*)` (a key named `flushdb` still matches), when it writes in small letters a whole word (a run of letters, digits, `_` and `-`) that is a command name that the warning knows: the commands of the lists of this kind (the closed commands above, the commands with subcommands, `SYNC`, `PSYNC`, `XREAD`, `XREADGROUP`) and a short fixed list of everyday commands (`GET`, `SET`, `DEL`, `MGET`, `MSET`, `KEYS`, `SCAN`, `TYPE`, `INFO`, `EXPIRE`, `TTL`, `INCR`, `DECR`, `HGET`, `HSET`, `HGETALL`, `HDEL`, `LPUSH`, `RPUSH`, `LPOP`, `RPOP`, `LRANGE`, `SADD`, `SREM`, `SMEMBERS`, `ZADD`, `ZRANGE`, `ZREM`, `PUBLISH`, `SUBSCRIBE`, `FLUSHDB`, `FLUSHALL`, `EVAL`, `UNLINK`, `RENAME`, `EXISTS`, `APPEND`, `GETDEL`, `PING`, `ECHO`, `SORT`, `TIME`, `DBSIZE`). The warning knows these names, not every command, and the list is used for the warning only, never for a decision. A word that stands only inside a character class (`regex(GET [flushdb]+)`), the name of a group (`(?<del>...)`) and a reference to it (`\k<del>`) are not looked at, and nothing is warned when the pattern holds a flags group that turns on `i` (`(?i:`, `(?si:`, `(?mi:`, `(?im-s:`; `(?-i:` alone does not turn it on), because the command name then matches in any case; an escaped bracket, as in `\(?i:`, is a plain character and turns on nothing. A pattern that also writes the same name in capitals, such as `regex((DEL|del) .*)`, gets no warning for it. A name written with an escape (`\x64el`) or cut by a group (`d(e)l`) is not seen. Those lists hold some everyday key words, which get this warning too: `config`, `auth`, `select`, `save`, `wait`, `reset`, `watch`, `command`, `memory`, `object`, `module`, `function`, `script`, `debug`, `client`, `cluster`. The everyday words `get`, `set`, `del`, `keys`, `type`, `info`, `time`, `ping`, `echo`, `sort` and the others of the fixed list warn too. A command that is in neither list (`strlen`, `persist`) gets no warning, so `regex(.*strlen.*)` is not warned about although it matches no `STRLEN` command. A key pattern such as `regex(DEL session:.*)` or `regex(GET user:[0-9]+)` is not warned about.

  To block a word at the command name, write it in capitals (`regex(.*FLUSHDB.*)`), or list both letters (`regex([Gg][Ee][Tt] .*)`), or use `regex((?i:get) .*)`.
- **No ending.** Redis rules have no endings, so there is nothing to refuse.
- **Slow patterns and long commands.** A `regex(...)` block rule that takes longer than 100 ms on a command counts as matching: the command is refused, and the text says that the rule was too slow. A command whose words joined by single spaces are longer than 1000 characters is refused by every `regex(...)` block rule, because the pattern is not tried on it: the text says that the command is longer than 1000 characters (this kind reads up to 4096 bytes, so it can happen; a word rule does not have this limit). The length is the number of UTF-16 units of the words joined, so a character outside the basic set, such as an emoji, counts as two: `GET` and 499 emoji is 1002 and is refused, 498 emoji is exactly 1000 and is not. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that allows nothing.** When a block word rule matches every command that an `allow` word rule matches (the command name and the subcommand compared in capitals), `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] blocks every command it matches`. A `regex(...)` rule is judged only against a rule with the same text: no warning when it is not sure.
- **The agent is told.** The notes of the target hold one line after the allowed commands: `- Blocked commands: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty.

A block list is a list of words, so it is only as strong as `allow` is narrow. A narrow `allow` and the ACL of the Redis user on the server are the main guard; `block` is a second one. With a wide `allow`, the same thing can often be reached in a form that a block rule does not see. The list below gives examples, not every form, and each one is pinned by a test in `test/redis-block.test.js` as it really decides:

- **A command inside a script or after `MULTI`.** `EVAL`, `EVALSHA`, `EVAL_RO`, `EVALSHA_RO`, `FCALL`, `FCALL_RO`, `FUNCTION`, `SCRIPT`, `TFCALL` and `TFCALLASYNC` have the words of the call only, so `DEL ...`, `DEL secret` and `regex(.*DEL .*)` do not see what a script runs. `MULTI` is a command of its own, and one call is one command. A rule that names `EVAL` goes around every other rule of the target (see above): block the command name itself: `EVAL ...`, `EVALSHA ...`, `EVAL_RO ...`, `EVALSHA_RO ...`, `FCALL ...`, `FCALL_RO ...`, `FUNCTION ...`, `SCRIPT ...`, `TFCALL ...`, `TFCALLASYNC ...`.
- **Another command that reaches the same key.** `GET secret` does not see `GETRANGE secret 0 -1`, `MGET secret other`, `SORT secret STORE copy` or `COPY secret copy`. Block each command, or use `regex(.*secret.*)`.
- **A key written another way.** Keys are compared as written: `GET secret` does not see `GET Secret`, `GET secre*` or `GET secret x`. A pattern may list both letters: `regex(.*[Ss][Ee][Cc][Rr][Ee][Tt].*)`.
- **The subcommand of a command outside the list of the kind.** The kind puts the subcommand in capitals only for `ACL`, `CLIENT`, `CLUSTER`, `COMMAND`, `CONFIG`, `FUNCTION`, `LATENCY`, `MEMORY`, `MODULE`, `OBJECT`, `PUBSUB`, `SCRIPT`, `SLOWLOG`, `XGROUP` and `XINFO`. For another command, such as `DEBUG`, the second word is as written: `DEBUG SLEEP ...` does not see `DEBUG sleep 0`.
- **Option words in small letters.** Only the command name and the subcommand are put in capitals, so `FLUSHALL ASYNC` does not block `FLUSHALL async`, and `SORT * STORE ...` does not block `SORT k store dst`.
- **A regex rule and letter case.** `regex(get .*)` never matches (see "Letter case"). A pattern sees every word after the command as written, in both directions: `regex(.*secret.*)` does not see `GET SECRET`, and `regex(.*SECRET.*)` does not see `GET secret`.
- **`*` and a flag-like word.** A `*` is one word that does not start with `-`, as in `allow`: `SET k *` does not block `SET k -1`, while `SET k ...` and `regex(SET k .*)` do. To block whatever follows, end the rule with `...`.
- **A star in a word.** A star inside a word is literal: `KEYS user:*` blocks the pattern `user:*` only, not `KEYS user:1*`, and `DEL session:*` does not block `DEL session:1`. Write `regex(DEL session:.*)` for that. A block word rule that holds a star inside a longer word gets the warning `block[N]: the star in "session:*" is a plain character here, so this rule matches only the word session:*; write a regex(...) rule for every word that starts with session:` (when the star is not the last character, the end of the text is `write a regex(...) rule for a pattern`). The warning quotes the word as it is matched, so the command name and the subcommand are in capitals (`ge* k` gives `GE*`). An `allow` rule with such a star gets no warning, and none was added: `KEYS user:*` is a normal rule there.
- **A single dot.** A dot of a pattern counts one UTF-16 unit, so `regex(GET .)` does not match a word with a character outside the first plane (an emoji), which `regex(GET ..)` and `GET *` match. Such a word is refused by the reader of characters when no rule names it, which comes after the block list.
- **No empty word, no word with a space.** A command is cut on spaces and tabs and empty pieces are dropped, so an empty word cannot happen, and a value with a space is two words: `GET a b` blocks the command with those two words, and `regex(GET a b)` matches the same.
- **What the words do not hold cannot be blocked.** The database (`db`), the user, the values of a script and what the server does with a command are not in the words.

To refuse a word wherever it stands in the words, write `regex(.*WORD.*)`, for example `regex(.*secret.*)`: it sees the command name (in capitals) and every word as written, and it counts a command longer than 1000 characters as matching.

## Examples

ksproxy speaks the Redis protocol itself. A command is plain words, so a value with a space cannot be sent, and a quote only in a word that a rule names. Scripts, whole-server commands and blocking commands are refused unless a rule names them.

**Read-only:** read keys of a session cache.

```json
{
  "name": "cache",
  "host": "cache.example.com",
  "port": 6380,
  "tls": true,
  "userEnv": "REDIS_USER",
  "passwordEnv": "REDIS_PASSWORD",
  "description": "session cache, read only",
  "allow": ["GET *", "TTL *", "HGETALL *", "SCAN * MATCH session:* COUNT 100", "INFO ..."]
}
```

- **Can do:** read one key, its time to live or one hash, read the `session:` keys page by page, and read the server info.
- **Allowed:** `ksproxy check redis cache 'SCAN 0 MATCH session:* COUNT 100'`
- **Refused:** `ksproxy check redis cache DEL session:7f3a`: no rule allows `DEL`.
- **Safety:** a star inside a word is literal, so `session:*` allows exactly that pattern. Give the Redis user an ACL that allows only these commands, plus `PING` if you use `ksproxy doctor`, which sends it.

**Read and write:** cached pages may be deleted and one feature flag switched.

```json
{
  "name": "cache-ops",
  "host": "cache.example.com",
  "port": 6380,
  "tls": true,
  "userEnv": "REDIS_OPS_USER",
  "passwordEnv": "REDIS_OPS_PASSWORD",
  "description": "cache, may clear pages and switch new-checkout",
  "allow": [
    "GET *",
    "TTL *",
    "regex(DEL cache:page:[a-z0-9-]+)",
    "SET feature:new-checkout on",
    "SET feature:new-checkout off"
  ]
}
```

- **Can do:** read keys, delete one cached page at a time, and turn `feature:new-checkout` on or off.
- **Allowed:** `ksproxy check redis cache-ops DEL cache:page:home`
- **Refused:** `ksproxy check redis cache-ops DEL session:7f3a`: the pattern allows `cache:page:` keys only.
- **Refused:** `ksproxy check redis cache-ops FLUSHDB`: no rule of this target names `FLUSHDB`.
- **Safety:** give the Redis user an ACL limited to these commands and these keys (plus `PING` for `ksproxy doctor`), so that the server enforces the same limits.

**Behind a server:** the read-only target of this kind, for a cache that only `bastion1` can reach.

```json
{
  "name": "cache-via",
  "host": "10.0.0.5",
  "port": 6379,
  "passwordEnv": "REDIS_PASSWORD",
  "tunnel": {
    "host": "bastion1"
  },
  "description": "cache through bastion1, read only",
  "allow": [
    "GET *",
    "TTL *"
  ]
}
```

No loopback port is opened for `redis`: the connection goes through the ssh stream. With `"tls": true` the certificate is still checked against `10.0.0.5`. See [TUNNELS.md](../TUNNELS.md).
