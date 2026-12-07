# The inventory and allowlist rules: exact reference

The README has the short version. This page lists the inventory fields that every kind shares, every rule token and how to test a rule. The fields of one kind, and the Kubernetes command gate, are on the page of that kind. For a read-only and a read-and-write example of each kind, see [EXAMPLES.md](EXAMPLES.md).

**Contents**

- [Where the inventory lives](#where-the-inventory-lives)
- [The fields](#the-fields)
- [The state folder and the programs ksproxy runs](#the-state-folder-and-the-programs-ksproxy-runs)
- [Rule tokens](#rule-tokens)
- [Regex rules](#regex-rules)
- [How commands arrive](#how-commands-arrive)
- [Testing a rule](#testing-a-rule)

## Where the inventory lives

- `inventory.json` lives in `$KSPROXY_CONFIG_DIR`, else `$XDG_CONFIG_HOME/ksproxy`, else `~/.config/ksproxy`.
- The file of a project has the same format and lives in the `projects` folder there, as `projects/NAME.json` (see [PROJECTS.md](PROJECTS.md)).
- Any validation failure is an error that names the entry and the field.
- Unknown keys anywhere are errors, so a typo cannot silently drop a restriction.

```json
{
  "ssh": [
    {
      "name": "web1",
      "host": "web1.example.com",
      "description": "production web box",
      "allow": ["systemctl status *", "journalctl -u myapp ...", "df -h"]
    }
  ],
  "kubernetes": [
    {
      "name": "lab",
      "kubeconfig": "~/.kube/lab-agent.yaml",
      "proxyPort": 8001,
      "tunnel": { "host": "bastion.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" },
      "manifestRoots": ["~/projects/lab/manifests"],
      "description": "lab cluster",
      "allow": ["get ...", "describe ...", "logs ...", "rollout status ...", "apply -f *"]
    }
  ],
  "local": [
    {
      "name": "infra",
      "cwd": "~/projects/infra",
      "description": "terraform repo",
      "allow": ["git status", "git log --oneline -n * ...", "terraform plan", "ls -l ..."]
    }
  ]
}
```

## The fields

| Field | Rule |
|---|---|
| top level | An object with optional `ssh`, `kubernetes`, `local` and service-kind arrays (see [SERVICES.md](SERVICES.md)), `mcp` (see [kinds/mcp.md](kinds/mcp.md)), `reviewers`, `extraCaFiles` (see [SERVICES.md](SERVICES.md#trusting-a-proxys-ca)), and `secrets` (see [SECRETS.md](SECRETS.md)). |
| `reviewers`, `review` (optional) | Model review of commands no rule matches. See [MODEL-REVIEW.md](MODEL-REVIEW.md). |
| `name` | `^[a-z0-9][a-z0-9-]{0,30}$`, used once in one inventory file, whatever the kind. A second target with the name of one that comes first (in the order of the kinds, then of the file) is refused: `postgres "web1": name: duplicate name: "ssh" already has a target of this name`. Two inventory files may use the same name. |
| `description` (optional) | A string shown in the selection list and to the agent. |
| `maxOutputKiB` (optional) | Any kind of target. The output limit of each of the two streams of a call, in KiB: an integer from 256 to 4096. Without it the limit is 256 KiB. It only raises the limit for this target; `list_targets` and `AGENT.md` show it when it is not 256. The agent cannot ask for more. A cut stream says about how much was cut in a line right after the exit code, and a stream of an ssh, kubectl or local command, which is read to its end, also shows its last 16 KiB within the limit; see [SERVICES.md](SERVICES.md#what-every-service-kind-has-in-common) for the service kinds. |
| `fileRoots` (optional) | Any kind of target. A list of absolute or `~/` folders that a command of this target may read data files from; `~/` is expanded, and an empty list is valid. Today only kubectl `create configmap` with `--from-file` reads from it (see [the Kubernetes command gate](kinds/kubernetes.md#the-kubernetes-command-gate)). On every other kind the key is accepted and checked, and nothing reads from it yet. It is not `manifestRoots`: `fileRoots` never opens `-f`, and `manifestRoots` never opens `--from-file`. |
| `allow` | An array of rule strings, or the string `"any"`. Missing means an empty list, which refuses everything. `start` warns for each selected target with an empty list; the warning is printed before the target is opened, even if the target is then skipped. `"any"` is an error for `local`, `command`, `postgres`, `mysql`, `mongodb`, `kafka` and `mcp` targets (and ssh targets with `jumps` or `init`); on ssh the command is sent as written. |

The fields of one kind are on its page: [ssh](kinds/ssh.md#the-fields), [kubernetes](kinds/kubernetes.md#the-fields), [local](kinds/local.md#the-fields), [mcp](kinds/mcp.md#adding-a-server), and the service kinds listed in [SERVICES.md](SERVICES.md).

## The state folder and the programs ksproxy runs

- **State folder.** State is kept in `~/.ksproxy` (override: `KSPROXY_STATE_DIR`). Directories are created 0700 and files 0600. What is in it: [SESSION-AND-LOG.md](SESSION-AND-LOG.md).
- **Keep that path short.** Unix socket paths are limited in length. `start` fails with a clear message if one would exceed 100 bytes, or 83 bytes for the socket of an ssh connection or a cluster tunnel, because ssh first creates that socket under a name 17 bytes longer.
- **Programs.** `ssh` and `kubectl` are found on `PATH`; `KSPROXY_SSH` and `KSPROXY_KUBECTL` override them with absolute paths. `KSPROXY_PSQL`, `KSPROXY_MYSQL`, `KSPROXY_SQLITE3` and `KSPROXY_MONGOSH` do the same for the database clients. `KSPROXY_SECURITY` and `KSPROXY_SECRET_TOOL` do the same for `security` and `secret-tool`, the keychain programs of the store (see [SECRETS.md](SECRETS.md#how-the-store-is-unlocked)).

## Rule tokens

A rule is whitespace-separated tokens, matched against the command's arguments.

| Token | Matches |
|---|---|
| a literal | an argument equal to it |
| `*` | exactly one argument that does not start with `-` (in a `postgres` or `mysql` rule: one value, a number such as `-1` or `1.5` or one string in single quotes, never a name; for a local rule, see [kinds/local.md](kinds/local.md#rule-tokens)) |
| `...` | zero or more arguments of any shape; only legal as the last token (in a local, `command` or `kafka` rule: never a word that starts with `-`; for a local rule, see also [kinds/local.md](kinds/local.md#rule-tokens)) |
| `\*` | only the argument `*`, a literal star |
| `regex(...)`, as the whole rule | the whole command matches the pattern |

- An empty rule, or `...` anywhere but last, is an inventory error.
- For the service kinds the words are those of a request, a SQL statement, a Redis command and so on; see [SERVICES.md](SERVICES.md).
- In the inventory file a backslash is written twice, because JSON uses it too: `"get pods -l \\*"`, `"regex(\\./run\\.sh)"`.

| Rule | Allows | Does not allow |
|---|---|---|
| `df -h` | exactly `df -h` | `df`, `df -h /` |
| `systemctl status *` | `systemctl status nginx` | `systemctl status`, `systemctl status --all` |
| `journalctl -u myapp ...` | `journalctl -u myapp --since today -n 50` | `journalctl -u other` |
| `get ...` (Kubernetes) | `get pods -A` and any other `get` | |
| `apply -f *` (Kubernetes) | `apply -f <one path>`; the path must also sit inside `manifestRoots` | |
| `get pods -l \*` (Kubernetes) | `get pods -l *` and nothing else in that place | |
| `regex(systemctl status (nginx\|redis))` | `systemctl status nginx`, `systemctl status redis` | `systemctl status nginx --all` |

## Regex rules

- **How it matches.** A regex rule is tried on the command's words joined by single spaces and must match all of it, with or without `^` and `$`. It has no flags and is not tried on a command longer than 1000 characters. Kubernetes arguments can hold spaces; they are still joined by single spaces.
- **Words or one regex, never both.** `regex(` inside a word rule is an inventory error, and so is an empty pattern or one that does not compile.
- **The fixed checks run first.** The strict tokenizer and the fixed refusals run first, so a regex rule cannot allow what they refuse.
- **A regex can match an option.** A regex rule matches exactly what its pattern says, unlike `*`, which never matches an option. So `\S+` and `.*` also match an option such as `-delete`: `regex(find /srv/app \S+)` allows `find /srv/app -delete`. Write `[^-\s]\S*` for "one word that is not an option".
- **On `command` and `kafka` targets it is the other way round.** A regex rule allows a word that starts with `-` only when the pattern holds that exact word, so `\S+` never matches `-x` there.
- **On a local target** a regex rule has limits of its own: see [kinds/local.md](kinds/local.md#regex-rules).
- **Slow patterns.** A pattern with a backreference, a repeat around a group that holds a repeat or `|`, such as `(a+)+`, or two repeats in a row that can match the same character, such as `.*.*` or `\S*\S*`, gets a warning from `ksproxy start` and `ksproxy check`: `allow[N]: this pattern can be very slow on some inputs`. The rule still works.
- **A time limit on every match.** Every match of a regex rule stops after 100 ms: a match that takes longer counts as no match, and the refusal says which rule took too long.

## How commands arrive

How ssh commands, Kubernetes arguments and local commands arrive is on the page of each kind: [ssh](kinds/ssh.md#how-commands-arrive), [kubernetes](kinds/kubernetes.md#how-commands-arrive), [local](kinds/local.md#how-commands-arrive).

- **A refusal names the target and lists its rules,** so the agent can adapt.

## Testing a rule

`ksproxy check` says whether a call would be allowed, without opening anything:

```
ksproxy check ssh web1 systemctl status nginx     # ALLOWED by rule: systemctl status *   (exit 0)
ksproxy check ssh web1 rm -rf /                   # REFUSED: ...                            (exit 1)
ksproxy check kube lab get secrets                # REFUSED: secret resources are never allowed
ksproxy check local infra git status              # ALLOWED by rule: git status
```

- **Exit codes.** 0 is allowed, 1 is refused, 2 is a usage or inventory problem.
- **On a reviewed target,** for a command that no rule matches, `check` prints `NOT ON THE ALLOWLIST: a running session asks reviewer "<name>"` and exits 1. It never calls a model.
- **`command` and `kafka` targets need their programs.** For these targets `ksproxy check` first looks up the program, or the Kafka client programs and the `clientConfig` file, as it checks the folder of a `local` target, and refuses when they are missing. So their rules cannot be tried on a machine that does not have them.
- **A body is sent as `{}`.** For `http`, `elasticsearch` and `rabbitmq`, `check` sends `+body` as an empty JSON object `{}`. So a refusal that depends on the body, such as a key that holds `script` in an Elasticsearch body, cannot be shown with `check`.
- For the service kinds, the words of the call and the flag of each kind are on the page of the kind, listed in [SERVICES.md](SERVICES.md); for an `mcp` target, see [kinds/mcp.md](kinds/mcp.md#ksproxy-check-and-ksproxy-doctor).
