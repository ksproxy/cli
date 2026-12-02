# The redis kind

A `redis` target is a Redis server, reached over TCP or TLS. The agent sends one command with the `redis_command` tool, and the word for `ksproxy check` is `redis`. What every service kind has in common is in [SERVICES.md](../SERVICES.md#what-every-service-kind-has-in-common), and the rule tokens are in [RULES.md](../RULES.md#rule-tokens). The [README](../../README.md#targets-and-rules) has the short version of every kind. What these kinds do not protect against is in [SERVICES.md](../SERVICES.md#what-these-kinds-do-not-protect-against).

**Contents**

- [Reference](#reference)
- [Examples](#examples)

## Reference

ksproxy speaks the Redis protocol itself, over TCP or TLS, so nothing has to be installed.

```json
{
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
      "allow": ["GET *", "TTL *", "HGETALL *", "KEYS user:*", "INFO ..."]
    }
  ]
}
```

`port` defaults to 6379, `tls` to `false` and `db` to 0. `userEnv` and `passwordEnv` are both optional, but a user needs a password. With `tls` the certificate is checked against the host name, and there is no way to turn that off. TLS is off unless you write `"tls": true`; without it, the password, every command and every answer travel in plain text, so turn TLS on wherever the server offers it. Behind a proxy that replaces certificates, see [Trusting a proxy's CA](../SERVICES.md#trusting-a-proxys-ca). When the password is set, `ksproxy start` sends `AUTH` first, and `SELECT` when `db` is not 0.

- **Flag and label.** `ksproxy start --redis a,b`. Label `rds`.
- **Tunnel.** `tunnel` is allowed. No port is opened: the connection goes through the ssh stream, and with `tls` the certificate is still checked against the real host. See [TUNNELS.md](../TUNNELS.md#what-each-kind-does).
- **Tool.** `redis_command { target, command, timeout_seconds? }`.
- **Words and rules.** The command is plain words separated by spaces and tabs. The command name, and the subcommand of a command that has subcommands (`CONFIG`, `CLIENT`, `ACL`, `CLUSTER`, `OBJECT`, `XINFO` and the like), are turned into capital letters, in the call and in every word rule, before matching. Every other word must match exactly. A star inside a word is literal. Rules:
  - `GET *` allows `get user:42` and `GET user:42`, and refuses `GET a b` and `SET a b`.
  - `KEYS user:*` allows only the command `KEYS user:*`, with the star as written. Write `KEYS *` to allow any one pattern. Take care: the pattern `*` reads the whole keyspace and blocks the server while it does.
  - `regex(HGET user:[0-9]+ name)` allows `HGET user:7 name`. A regex rule sees the command name in capitals.
- **Fixed refusals** (before any rule, and again when the call is carried out):
  - scripts and code: `EVAL`, `EVALSHA`, `EVAL_RO`, `EVALSHA_RO`, `FCALL`, `FCALL_RO`, `FUNCTION`, `SCRIPT`, `MODULE`, `DEBUG`, `TFCALL`, `TFCALLASYNC`, `TFUNCTION`, `PFDEBUG`, `PFSELFTEST`;
  - whole-server commands: `SHUTDOWN`, `FLUSHALL`, `FLUSHDB`, `SWAPDB`, `REPLICAOF`, `SLAVEOF`, `FAILOVER`, `MIGRATE`, `RESTORE`, `RESTORE-ASKING`, `SAVE`, `BGSAVE`, `BGREWRITEAOF`, `REPLCONF`;
  - commands that block or never return: `MONITOR`, `SUBSCRIBE`, `PSUBSCRIBE`, `SSUBSCRIBE`, `SYNC`, `PSYNC`, `WAIT`, `WAITAOF`, `BLPOP`, `BRPOP`, `BLMOVE`, `BRPOPLPUSH`, `BZPOPMIN`, `BZPOPMAX`, `BLMPOP`, `BZMPOP`, and `XREAD` or `XREADGROUP` with `BLOCK`;
  - connection commands: `AUTH`, `HELLO`, `RESET`, `QUIT`, `SELECT`, `MULTI`, `EXEC`, `WATCH`, `DISCARD`;
  - `CLUSTER` except `INFO`, `NODES`, `SLOTS`, `SHARDS` and `MYID`; `CONFIG` except `GET`; `ACL` except `WHOAMI`; `CLIENT` except `INFO`, `ID` and `GETNAME`;
  - `CONFIG GET` with an argument that holds `*`, `?`, `[` or `\`, or that holds `pass`, `auth` or `masteruser` in any letter case. A pattern such as `CONFIG GET *` returns every setting, and names such as `masterauth`, `masteruser` and `tls-key-file-pass` hold credentials that ksproxy does not know and so cannot hide. `CONFIG GET maxmemory` is still allowed when a rule names it. This check is not the real guard: give the target's Redis user no `config` right (for example `-config` or `-@admin` in its ACL) when it does not need one;
  - a command that is empty, longer than 4096 bytes or 64 words, a first word that is not a command name, and a word with a character outside letters, digits and `_ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |`. So a value with a space, a quote or a backslash cannot be sent.
- **Commands that need care in a rule.** `SORT`, `GEORADIUS` and `GEORADIUSBYMEMBER` write a new key when they are given `STORE`, or `STOREDIST` for the geo commands, so a rule such as `SORT ...` allows a write. `KEYS *` reads the whole keyspace. Name these commands with care, with the exact words you mean.
- **Never reviewed.** Nothing beyond the refusals above.
- **Installed on the machine.** Nothing.
- **Limits.** One timer covers the connection and the reply, and it is the call's time limit. A reply larger than the read limit is not shown at all: the call fails with `the reply is larger than the output limit and was cut off`. The read limit is the output limit, 256 KiB by default, plus a margin of 32 KiB, and more when a secret of the target has more than 128 characters (8 KiB less 1 KiB for each 1024 characters of the longest one). That size is counted in the raw reply, secrets included, so whether a reply near the limit is shown can tell something of the length of a secret in it. A smaller reply is shown cut at the output limit. A reply nested deeper than 32 levels or with an unknown type is an error. The reply is shown as the usual Redis client shows it: strings in double quotes with special characters escaped, `(integer) N`, `(nil)` and numbered lists. A refused `AUTH` or `SELECT` gives a fixed text and never repeats the server's answer. The user name and the password, as written and as shown escaped, are replaced by `[hidden]`.

## Examples

ksproxy speaks the Redis protocol itself. A command is plain words, so a value with a space or a quote cannot be sent. Scripts, whole-server commands and blocking commands are always refused.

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
- **Refused:** `ksproxy check redis cache-ops FLUSHDB`: never allowed on a redis target.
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
