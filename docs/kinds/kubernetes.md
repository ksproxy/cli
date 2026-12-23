# The kubernetes kind

Run one kubectl call at a time on a cluster, through `kubectl proxy` and a kubeconfig that you name. The agent uses the `kubectl` tool. The word for `ksproxy check` is `kube`, and the flag is `--kube`. Shared fields, rule tokens and how to test a rule: [RULES.md](../RULES.md).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [How commands arrive](#how-commands-arrive)
- [The Kubernetes command gate](#the-kubernetes-command-gate)
- [What you take on](#what-you-take-on)
- [The second proxy for port-forwards](#the-second-proxy-for-port-forwards)
- [The role that the forwards need](#the-role-that-the-forwards-need)
- [At a reconnect](#at-a-reconnect)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **Your kubeconfig, never the agent's.** `ksproxy start` runs `kubectl proxy` with it. The agent's calls go through that proxy and never see the kubeconfig.
- **An allowlist gate.** A verb, flag or spelling that is not on a built-in list is refused, unless the rule that matches the command writes that word.
- **A second lock.** The proxy itself rejects the API paths for pod exec, attach, port-forward, secrets and service account tokens, until a rule opens them.
- **No shell.** The arguments arrive as an array and run without a shell.

> [!WARNING]
> **Kubernetes RBAC on the identity behind your kubeconfig is the real boundary.** Give it a read-only role, such as the built-in `view` cluster role, not your admin login.

## Set it up

1. Add the cluster under `kubernetes` in `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "targets": {
       "kubernetes": [
         {
           "name": "shop-lab",
           "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/shop-lab.yaml" } },
           "proxyPort": 8001,
           "allow": ["get ...", "describe ...", "logs ..."]
         }
       ]
     }
   }
   ```

2. Test a rule. Nothing is opened: `ksproxy check kube shop-lab get pods -n shop`
3. Check the cluster: `ksproxy doctor --kube shop-lab`
4. Open it: `ksproxy start --kube shop-lab`

```text
ksproxy check kube shop-lab get pods -n shop            ALLOWED by rule: get ...
ksproxy check kube shop-lab get secret db -n shop       DENIED: a secret resource is not allowed here: no rule of this target names it
ksproxy check kube shop-lab exec web-1 -- ls            DENIED: the "exec" command is not allowed here: no rule of this target names it
ksproxy check kube shop-lab get pods --context other    DENIED: the flag --context is set by ksproxy for this target and cannot be given
```

> [!TIP]
> To give the agent more, add a rule and run `ksproxy check` again. Ready entries to copy: [Examples](#examples).

## The fields

| Field | Takes |
|---|---|
| `credentials` | Required: `kubeconfig`, in the table below. |
| `proxyPort`, `tunnel.localPort` | Integers 1024-65535, unique across the whole file, and not named in any other inventory file ([PROJECTS.md](../PROJECTS.md#what-two-projects-share)). |
| `tunnel` | Optional. An ssh tunnel to the API server. Details: the fold below. |
| `manifestRoots` | Optional. Absolute or `~/` directories. The only places `-f` and `--patch-file` may read a single file from. |
| `fileRoots` | Optional. Absolute or `~/` folders (a key of every kind, [RULES.md](../RULES.md#the-fields)). The only places `--from-file` of `create configmap` may read from. |
| `block` | Optional. Rules that refuse a command whatever `allow` holds. [Block rules](#block-rules) |
| `allow` | A list of rules, or `"any"` (the gate still applies). |

| Key of `credentials` | Takes |
|---|---|
| `kubeconfig` | Your real kubeconfig for that cluster, from any of [the four sources](../SECRETS.md#the-four-sources). With `"from": "file"`, the path is absolute or starts with `~/`, and only `kubectl proxy` reads the file. |

Old fields: `kubeconfig`, `tunnel.identityFile` and `tunnel.passwordEnv` still work with a warning until 1.0: [The old fields](../SECRETS.md#the-old-fields).

- **A kubeconfig from another source** than a file, such as `{ "from": "secret", "key": "LAB_KUBECONFIG" }` after `ksproxy secrets set LAB_KUBECONFIG --from-file ~/.kube/lab.yaml`, goes to a private copy. ksproxy checks it before use (no relative path, and a complete current context), and a failed check skips the cluster: [Files as secrets](../SECRETS.md#files-as-secrets).
- **`manifestRoots` never opens `--from-file`, and `fileRoots` never opens `-f` or `--patch-file`.**
- **A rule that cannot work** gets a warning at `ksproxy start` and `ksproxy check`: `apply -f *` without `manifestRoots` gets `allow[N]: this rule never allows anything: set "manifestRoots" on the target`, and `create configmap * --from-file *` without `fileRoots` gets the same with `"fileRoots"`.
- **With a `tunnel`,** point the kubeconfig's server at `https://127.0.0.1:<localPort>`. The tool does not verify this.

> [!WARNING]
> **A kubeconfig from a source with the old `auth-provider` login (OIDC):** the refreshed tokens are written into the private copy, and they are lost when the target closes.

<details>
<summary>The <code>tunnel</code> field in full</summary>

- **`host`** as `ssh[].host` ([ssh](ssh.md#the-fields)). **`remote`** is `host:port`.
- **`options`** (optional) as `ssh[].options`, for the ssh connection of the tunnel ([Your own key and ssh settings](ssh.md#your-own-key-and-ssh-settings)).
- **`credentials`** (optional) takes `identityFile` and `password`, as on an [ssh target](ssh.md#the-fields). `password` is the login password of the tunnel's server, with the same rules and the same reconnect ([A saved password](ssh.md#a-saved-password); a key is the better way).
- **With a password,** `ksproxy start` looks at `tunnel.localPort` before it runs ssh, and a port that another program holds is said as `port PORT of its tunnel is already in use`, not taken for a wrong password.
- **A missing key file** skips the cluster with the reason `ssh tunnel: identity file not found: PATH`.
- **When a tunnel is present,** point the kubeconfig's server at `https://127.0.0.1:<localPort>`; the tool does not verify this.

</details>

## How commands arrive

- **An array.** The arguments run locally without a shell. Each must be a non-empty single-line string of at most 4096 bytes, with no control character.
- **In this order:** the [block rules](#block-rules), then the [gate](#the-kubernetes-command-gate), then your `allow` rules.

## The Kubernetes command gate

The gate is an allowlist: a verb, flag or spelling that is not on a built-in list is refused, unless the rule that matches the command writes that word. It applies with your per-target `allow` rules, and also when `allow` is `"any"`.

> [!IMPORTANT]
> **The folder checks cannot be lifted by any rule:** `-f`, `--filename` and `--patch-file` stay inside `manifestRoots`, `--from-file` inside `fileRoots`. A path outside them is refused whatever the rule writes. A short word that may hold `-f` with its path (`-f/etc/hosts`, `-Rf`) is refused: write `-f` apart from its path.

> [!IMPORTANT]
> **Never opened, by any rule:** the verb `config`, and the flags `--kubeconfig`, `--context`, `--cluster`, `--user`, `--server`, `-s` and `--proxy-url`, in every form (`--server=URL`, `-s` inside `-As`). They pick another cluster, server or login, or read the session file of ksproxy. `--server http://127.0.0.1:8002` would reach another target with the rules of this one.

> [!IMPORTANT]
> **ksproxy's own state folder is off limits** (`~/.ksproxy`, or `KSPROXY_STATE_DIR`). An argument that is a path into it (also a relative one, from the folder that `kubectl` runs in, or a part after `=`, `@`, `:` or `,`) is refused unless a rule of this cluster writes that word: `"ARGUMENT" is a path into ksproxy's own files, which are off limits: no rule of this cluster writes it`. The words after `--` of `exec`, `run` and `debug` are not tested. A manifest file (`-f`, `--filename`, `--patch-file`) is never one of ksproxy's own files, whatever the rules and `manifestRoots` say: `-f: ksproxy's own files are off limits`.

> [!IMPORTANT]
> **An argument with a part in `/proc`, `/dev/fd` (also `/dev/stdin`) or `/sys` is refused** unless a rule of this cluster writes it: `"ARGUMENT" has a part in /proc, /dev/fd or /sys, which is refused: no rule of this cluster writes it`. On macOS a path that starts with `/.vol`, `/.nofollow` or `/.resolve` is refused as well, since it can lead to any file. A `..` is read after the links before it, and a `file:` URL is read as its path. The words after `--` of `exec`, `run` and `debug` are not tested. A word that holds too many paths to check is refused: `too many paths in one word to check`. Ordinary lists, JSON and column lists are not affected.

**Verbs.** The verb must be the first argument; flags go after it.

- **Built-in:** `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events`, `auth` (only `auth can-i` and `auth whoami`), `cluster-info`, `apply`, `create`, `delete`, `patch`, `replace`, `rollout`, `scale`, `autoscale`, `label`, `annotate`, `set`, `expose`, `wait`, `diff`, `cordon`, `uncordon`, `drain`, `taint`.
- **Any other verb** (`exec`, `cp`, `port-forward`, `proxy`, `debug`, `edit`, `run`, `kustomize`, `completion`) is refused unless the rule writes the verb: `exec ...` allows `exec web1 -- ls -la /app`. For such a verb, its flags (but `-n` and `--namespace`) and any path of this machine or address must be written in the rule too.

**A word that a rule writes.** The word stands in the rule as a whole word, as you typed it. `exec ...` writes `exec`. `get pods --as *` writes `get`, `pods` and `--as`, not the value. A regex rule writes a word that its pattern holds written out. A word that `*` or `...` matched is never written, and `"allow": "any"` writes nothing.

**What the gate checks**

| Thing | Rule |
|---|---|
| Flags | Only built-in flags. Identity flags (`--token`, `--as`), flags that read or write a file here (`--from-env-file`, `-k`, `--cache-dir`) and debugging flags (`-v`, `--profile`) need a rule that writes them. Write short flags apart (`-o json`, not `-ojson`). |
| Output `-o` | `json`, `yaml`, `wide`, `name`, `jsonpath=...`, `jsonpath-as-json=...`, `custom-columns=...`. Go templates and `...-file` variants are refused, unless the rule writes the value. |
| Manifest `-f`, `--filename`, `--patch-file` | One regular file inside `manifestRoots`. URLs, `-` (stdin), `..`, links that leave the root, directories, and any path without `manifestRoots` are refused. `-f` is not checked for `logs`. |
| `-k`, `--kustomize` | Refused unless a rule writes them. |
| `apply edit-last-applied` | Refused unless a rule writes it, because it opens an editor. |
| `--from-file` | Only in `create configmap NAME --from-file=PATH` (or `cm`), and only with `fileRoots`. PATH is an absolute path without `..`, never through `/proc`, `/dev` or `/sys`, one regular file or one folder inside a folder of `fileRoots`. A value with a comma or a double quote is refused, because kubectl reads the value as a list. A folder with a symbolic link directly in it is refused. A folder of `fileRoots` may not be `/`, your home folder or above it, overlap ksproxy's own folders, or hold a file that ksproxy protects. |
| Secrets, tokens | `create token`, `cluster-info dump` and any secret resource (a `,` part that is `secret` or `secrets` in any letter case, also `secrets.v1`, `secret/db`, `pods,secrets`, `x=secret`) are refused unless a rule writes them: `get secrets ...` allows `get secrets -n shop`, `get ...` does not. |
| `--` | Accepted once, after a word that is not a flag, when the rule writes it or a verb outside the list. Write `-i` before the pod: `exec -i web1 -- sh`. A `--` right after a flag is refused under every rule. |
| `cp` | A word after `cp` that holds no `:` is a path on this machine. It is accepted only when the rule writes it. |

> [!IMPORTANT]
> **`--from-file` sends a file to the cluster, and the agent can read it back** with `get configmap`. Name only folders whose every file the agent may read. No secret-looking name is sent, by the rule of a [local](local.md#names-that-usually-hold-secrets) target. `--from-env-file` reads from anywhere but ksproxy's own state folder (above), without these checks, and is refused unless a rule writes it.

<details>
<summary>A word that a rule writes, and what no rule can open, in full</summary>

**A word that a rule writes.** A rule writes a word when the word stands in the rule as a whole word, as you typed it: `exec ...` writes `exec`, and `get pods --as *` writes `get`, `pods` and `--as` (not the value, which `*` matched). A regex rule writes a word that its pattern holds written out (`regex(exec \S+ -- ls .*)` writes `exec`, `--` and `ls`); a part that `\S+` or `.*` matched is not written. A word that `*` or `...` matched is never written, and `"allow": "any"` writes nothing. So a wildcard, a part of a pattern that is not written out, and `"any"` are held to every list below, as before. Each rule is tried in turn: a rule that matches but leaves a refused word unwritten does not allow the command, and a later rule may.

- **Opened by a word that the rule writes:** a verb outside the list below; `token` of `create token`, `dump` of `cluster-info dump`, the word after `auth` and `edit-last-applied` (each together with its verb: the rule must write both); a word that the secret test below matches; a flag outside the list; a short flag written together with its value (`-ojson`); the value of `-o` or `--output` (or the whole word `-o=VALUE`); and the limit of `--from-file` to `create configmap` (when the rule writes `--from-file`).
- **Never opened, by any rule:** the verb `config` and the flags `--kubeconfig`, `--context`, `--cluster`, `--user`, `--server`, `-s` and `--proxy-url` in every form (`--server=URL`, `--server URL`, and `-s` inside a combined short word such as `-As`). They do not act on the cluster of this target: they pick another cluster, server or login, and the session file of ksproxy holds the proxy of every cluster of the session (`--server http://127.0.0.1:8002` would reach another target with the rules of this one), or they read and change that file. The texts are `the "config" command is not available through this proxy: it works on the session file of ksproxy, not on the cluster` and `the flag --context is set by ksproxy for this target and cannot be given`; for `--server`, `-s` and `--proxy-url`, which ksproxy does not set, `the flag --server chooses where the call goes, which ksproxy decides for this target, and cannot be given`.
- **Never opened, because they are fields:** the path checks of `-f`, `--filename` and `--patch-file` (`manifestRoots`) and of `--from-file` (`fileRoots`, with all its checks below). A combined short word that may hold `-f` with its path (`-f/etc/hosts`, `-Rf`) is refused, written or not: write `-f` apart from its path.
- **A rule that can never allow anything.** A word rule that writes one of these things (`get pods --context x`, `config view`, `get pods --server *`), a combined word with `-f` (`apply -Rf *`), a `--` right after a flag (`get pods -l -- ...`) or a flag before the verb (`-n x get`) gets the warning `allow[N]: this rule never allows anything: REASON` at `ksproxy start` and `ksproxy check`, with the refusal text as REASON.
- **Refusal texts.** A thing that a rule could open is refused with a text that ends with `no rule of this target names it`, for example `the "exec" command is not allowed here: no rule of this target names it`.

</details>

<details>
<summary>Verbs, <code>cp</code>, <code>--</code>, flags, formats and files in full</summary>

- **Verbs.** The verb must be the first argument; flags go after it. The available verbs: `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events`, `auth` (only `auth can-i` and `auth whoami`), `cluster-info`, `apply`, `create`, `delete`, `patch`, `replace`, `rollout`, `scale`, `autoscale`, `label`, `annotate`, `set`, `expose`, `wait`, `diff`, `cordon`, `uncordon`, `drain`, `taint`.
- **Other verbs.** Anything else, including `exec`, `cp`, `port-forward`, `proxy`, `debug`, `edit`, `run`, `kustomize` and `completion`, is refused unless the rule writes the verb (`exec ...` allows `exec web1 -- ls -la /app`). `config` is refused always. The flag list below was written for the verbs of the list, and a letter can mean something else for another verb (`proxy -w DIR` serves a folder, `proxy -p` picks a port). So for a verb outside the list, a flag before `--` passes only when the rule writes it; only `-n` and `--namespace` pass without that. A word before `--` that is not a flag and starts with `/`, `.` or `~`, or holds `://`, is a path of this machine or an address, and must be written in the rule too: `a path on this machine or an address must be written in the rule for "proxy"`. For `kustomize` every word that is not a flag must be written in the rule, whatever its form, also the value of a flag such as `-n`, and a flag with its value after `=` as the whole word (`--namespace=shop`). `kustomize` with no folder runs only under a rule that writes the command whole, with no `*`, `...` or open part (`kustomize`, `regex(kustomize)`, `regex(kustomize -o=json)`, `regex(kustomize \-o json)`); a group that may be missing is an open part, so `regex(kustomize -o json( -n x)?)` does not allow `kustomize -o json`; under any other rule it is refused with `give kustomize a folder, written in the rule ("." may be written); without one it builds the working folder of ksproxy`, because it would build the working folder of the `ksproxy mcp` process. A flag that the gate does not know to take no value is read as taking the next word, so write the folder first (`kustomize deploy --enable-helm`). The reasons: kustomize reads a folder named by any word (`dir`, `x/y`), and runs `git` for an address of any form (`github.com/x/y`, or `git@github.com:x/y`, which uses the ssh keys of this machine). These rules for paths also hold after `--`, but not for the words after `--` of `exec`, `run` and `debug`, which are a command for the container. A relative word such as `dir/sub` is a path inside the folder that kubectl runs in: the working folder of the `ksproxy mcp` process, which your agent client starts.
- **`cp`.** A word after `cp` that is not a flag and holds no `:` is a path on this machine, and kubectl reads or writes that file. It is accepted only when the rule writes it: `cp * /tmp/b` allows `cp web1:/tmp/a /tmp/b`, and `cp * *` does not (`a path on this machine must be written in the rule for "cp"`). After `--` every word counts, and so does the value of a flag such as `-c`.
- **`--`.** It ends the flags for kubectl: no word after it is a flag. It is accepted only once, when the rule writes it or the rule writes a verb outside the list (`exec ...` brings its `--`), and only after a word that is not a flag: kubectl takes `--` as the value of a flag that waits for one, so `get pods -l -- --kubeconfig x` would read `--kubeconfig` as a flag, and it is refused under every rule. So write a flag such as `-i` before the pod: `exec -i web1 -- sh`. After `--` the secret test still holds (`edit -- secret db` is refused as `edit secret db` is), but not for the words after `--` of `exec`, `run` and `debug`, which are a command for the container.
- **Flags.** Only flags on a built-in list are accepted; anything else is refused unless the rule writes the flag. That covers identity flags (`--token`, `--as`, ...), flags that read or write a file here (`--from-env-file`, `-k`, `--cache-dir`) and debugging flags (`-v`, `--profile`, `--kuberc`). `--kubeconfig`, `--context`, `--cluster`, `--user`, `--server`, `-s` and `--proxy-url` are refused always. `--from-file` is accepted only as "Files for a ConfigMap" below says. Underscore spellings (`--from_file`) are treated as their dash form. Write short flags separately (`-o json`, not `-ojson`), unless the rule writes the combined word.
- **Output formats.** `-o` and `--output` accept only `json`, `yaml`, `wide`, `name`, `jsonpath=...`, `jsonpath-as-json=...` and `custom-columns=...`. The `...-file` variants and Go templates are refused, unless the rule writes the value (`get pods -o go-template=...` is not enough when `*` stands for the value).
- **Manifest files.** The value of `-f`, `--filename` or `--patch-file` (as `flag value` or `flag=value`) must be one regular file whose real path is inside one of the target's `manifestRoots`. `-f` is not checked for `logs`, where it means follow.
  - URLs, `-` (stdin), `..` escapes, symlinks that leave the root, and any path when no `manifestRoots` is configured are refused.
  - Directories are refused, because kubectl would walk them and follow symlinks that leave the root, which the path check cannot see.
  - `-k` and `--kustomize` are refused unless a rule writes them, because kustomize can fetch remote bases with your git credentials and read outside the root.
  - `apply edit-last-applied` is refused unless a rule writes it, because it opens an editor.
  - A path outside `manifestRoots`, or any path when there are none, is refused whatever the rule writes.
- **Files for a ConfigMap.** `--from-file` is accepted only in `create configmap NAME --from-file=PATH`, with `configmap` (or its short form `cm`) right after `create`, and only when the target has `fileRoots`. Every other command with `--from-file` is refused, and so is `create -n shop configmap ...` (put the namespace after the name), unless the rule writes `--from-file`. The checks of the value below hold in every case.
  - The value is `PATH` or `KEY=PATH`, written as `--from-file=VALUE` or `--from-file VALUE`. A value with a comma or a double quote is refused, because kubectl reads the value as a list. A value with two or more `=`, or with an `=` at its start or its end, is refused. A command may have several `--from-file`, and each is checked.
  - PATH must be an absolute path without a `..` part (`..data` is a name, not such a part), and it may not pass through `/proc`, `/dev` or `/sys`: ksproxy walks the path part by part, following each link as the system does, and refuses it when any place on the way is one of those folders or lies under one, whether it is written so, reached after a link (a link to `/` followed by `proc/...`), or the target of a link. So a folder of `fileRoots` under one of them, such as under `/dev/shm`, can never be used. A path that cannot be walked, such as a link loop, is not found, and so is a path that takes more than 4,096 steps to walk. It must exist, and its real path, found as the system finds it when kubectl opens it, must be one regular file, or one folder, inside a folder of `fileRoots`. For a folder, kubectl takes only the regular files directly in it. A folder with a symbolic link directly in it is refused; subfolders are not looked into.
  - No name that usually holds secrets may be sent, by the rule of a [local](local.md#names-that-usually-hold-secrets) target. When several folders of `fileRoots` hold the path, the deepest one that can be used counts, whatever their order (a folder that the rule of a local target refuses cannot be used); its own name and the names above it are not tested. Below it, no part of PATH may have such a name, neither as written (a link named `.aws` in the middle, or a link named `.env`) nor in its real path (a file under `.ssh`, or a link `notes` to `real.env`). For a folder, no regular file directly in it may have one either (a folder that holds `id_rsa` or `tls.key` is refused). `.env.example` is fine.
  - A folder of `fileRoots` cannot be used when it is `/`, your home folder or a folder above it, when it overlaps ksproxy's own folders, or when it holds a file that ksproxy protects (a kubeconfig, key, CA or client file named in any inventory file). These are the rules of the folder of a [local](local.md#the-fields) target. When another inventory file cannot be read, the protected files are not known. `ksproxy check` then refuses `--from-file` with `--from-file is refused: the files that ksproxy protects could not be worked out`, and decides every other command as usual. `ksproxy start` and `ksproxy doctor` do not open the cluster at all: its ports cannot be checked either, so it is `SKIPPED` with `cannot read FILE to check its ports` (with a colon and the reason after it when there is one; FILE can also be the projects folder), and `doctor` shows a `FAIL` line for it. For a reconnect after the file is fixed, see [At a reconnect](#at-a-reconnect).
  - `--from-env-file` is refused unless a rule writes it; it then reads its file from anywhere but ksproxy's own state folder (above), without these checks. `create secret generic NAME --from-file=...` is refused as a secret resource unless the rule writes `secret` and `--from-file`.
  - The agent can read back what it sent with `get configmap`, so name only folders whose every file the agent may read (see [SECURITY.md](../../SECURITY.md)).
- **Refused unless a rule writes them.** `create token` (it would hand out a credential), `cluster-info dump`, and secret resources: any argument that, split on `,`, has a part matching `^secrets?([./]|$)` (case-insensitive), including after an `=`. The rule must write that very word where the agent sends it: `get secrets ...` allows `get secrets -n shop`, and `get ...` does not.
- **Arguments.** Every argument must be a non-empty single-line string of at most 4096 bytes with no control characters.

</details>

### The second lock

`kubectl proxy` itself also rejects the API paths for pod exec, attach, port-forward, secrets and service account tokens (`--reject-paths`). Each cluster gets its own list, worked out from its `allow` (without the rules that a [block rule](#block-rules) makes dead) when its proxy starts and at a reconnect. A path stays rejected unless a rule opens it:

| Path | Dropped when a rule names |
|---|---|
| pod exec | the verb `exec` or `cp` |
| pod attach | the verb `attach`, `run` or `debug` |
| pod port-forward | the verb `port-forward` |
| secrets | a resource word `secret` or `secrets`, where kubectl reads a resource, after a verb that reads a resource type (or `*`) |
| service account tokens | the verb `create` with `token` as its resource word |

- **The lock opens to match what a rule names, and no further.** `get secrets ...` opens the secrets path. `get configmap secret` and `get -l x=secrets` open nothing.
- **A rule that names a guarded word but does not open its path** still allows the command at the gate, but the proxy refuses the call. The agent sees kubectl fail with `Forbidden` (HTTP 403).
- **`"allow": "any"` drops nothing.** With all five dropped, the list is `^$`, which rejects no path.

> [!WARNING]
> **A path that the lock no longer rejects is open to every program on this machine,** not only to the agent: the proxy listens on `127.0.0.1` and asks for no login.

<details>
<summary>How a rule opens a path, word rules and regex rules</summary>

  The lock opens to match what a rule names, and no further. A word rule opens a verb path only when its first word is the verb. It opens the secrets path only when its first word is a verb that reads a resource type, or `*`, and a resource word stands where kubectl reads a resource: a word with a part, split on `,`, that is `secret` or `secrets` (any letter case), alone or before `.` or `/`, at the first word after the verb that is not a flag or the value of a flag, or any word of the form TYPE/NAME (`get secrets ...`, `get -A secrets`, `get pods,secrets`, `get pods secret/db`). A word with `=` does not open it (`get x=secrets`), although the gate reads the part after `=` for its secret test. It opens the token path only when its verb is `create` and that first word is `token` (`create token *`, `create -n kube-system token *`). `*` as the verb opens it too (`* secrets ...`). The verbs `explain`, `version`, `api-resources`, `api-versions`, `auth`, `cluster-info`, `completion`, `options`, `plugin`, `kustomize`, `proxy` and `config` work on no resource and open nothing, and neither does a first word that is not made of small letters and `-` (`Get secrets`). The verbs `exec`, `attach`, `port-forward`, `cp`, `run`, `debug`, `logs` and `top` name a pod, a container, a node or a path, never a resource type, so the secrets path does not open after them either: `exec secrets -- ls`, `exec * -- cat secrets/db.yaml`, `logs secrets`, `attach secrets`, `port-forward secrets 8080`, `cp secrets web1:/x` and `run secret --image=x` open their verb path, and not secrets. Every other verb reads a resource type, as `get`, `describe`, `edit`, `delete`, `patch`, `create`, `apply`, `label` and `annotate` do, also a verb that ksproxy does not know. A selector, the value of a flag and the name of an object open nothing: `get -l x=secrets`, `get --field-selector=secret`, `get configmap secret` and `create configmap token` keep every path. A flag of the list that takes no value (such as `-A`) is passed over; any other flag, also one outside the list such as `--insecure-skip-tls-verify`, is read as taking the next word as its value.

  A regex rule opens a path only when its pattern starts with the words, and only for a word that the gate can name. ksproxy reads each part of the pattern between top-level `|` from its start, without a `^` at its start and a `$` at its end, piece by piece:

  - A piece is plain text (letters, digits, `-`, `_`, `/`, `,`, `=`, `:`, `@`, and `\` before a sign, which is that sign: `\.`, `\-`, `\*`), or one group of such words that fills the piece: `(exec|attach)`, `(?:exec|attach)`, a group with flags such as `(?i:exec)`, or a named group such as `(?<verb>exec)`. A group with a count after it (`(exec)+`, `(exec){1}`) is not plain text.
  - One plain space stands between two pieces. A space with a count that keeps at least one space (` +`, ` {1}`) ends the reading after the piece before it. A space that may be missing (` ?`, ` *`, ` {0,1}`) or a `\s` ends it before that piece too, because the gate does not count that word as standing alone: `regex(exec\sx exec)` opens nothing.
  - A group that may be missing (`?`, `*` or a count from 0 after it) is passed over, as the gate looks past it: `regex(get secrets( -n \S+)?)` reads `get secrets`, `regex(exec( -i)? web1 -- ls)` reads `exec web1 -- ls`, and `regex(port-forward( web1)? 8080)` reads `port-forward 8080`. At the very start, such a group with a space after it ends the reading, because every match then starts with the group or with that space: `regex((-i)? exec)` opens nothing, and `regex((x )?exec web1)` opens exec.
  - A word is kept only when the gate can name it in that part and in the whole pattern (the test `namedInPattern` of the shared rules, [RULES.md](../RULES.md)). So a pattern with a lookaround, `\b`, `\B`, a backreference or a group with the flag `m`, in any part, opens nothing, and neither does a word that touches an open part (`secrets.*`). `namedInPattern` has a count of 100,000 for one word: each part of the pattern that it reads counts its length, and each place where it tries the word counts the length of the word. When the count runs out before it has found a place of the word, it is not known whether the gate can name the word, and the lock does not read it: a path is never opened on a guess. This can happen in a very long pattern, mostly when a part with a `\` holds the first letter of the word many times; the rule then gets the "too long" warning below.
  - `\*` is the word `*` as written, not the wildcard: `regex(\* secrets)` opens nothing.
  - When the groups give more than 256 ways to read the start, ksproxy stops before the group that would pass that number and keeps the ways so far.

  The words read so are read as the words of a word rule, as the paragraph above says (`regex(get x=secrets)` opens nothing either). So `regex(exec \S+ -- ls .*)`, `regex(^exec \S+ -- ls)`, `regex((exec|attach) \S+ .*)`, `regex(get (pods|secrets) -n \S+)` and `regex(exec +web1)` open their paths, and `regex(get \S+ exec)`, `regex(logs (exec|web))`, `regex(\S+ secrets)` and `regex(get secrets ?.*)` open none (the gate refuses `get secrets` under the last one too).

</details>

<details>
<summary>The gate is asked too, and a known limit</summary>

  **The gate is asked too.** A rule that a reading opens a path for keeps it shut when ksproxy can show that the gate refuses every command of that path under the rule. ksproxy writes sample commands of the rule and asks the gate with that rule alone:

  - A word rule gives one sample: its words, with `x` for `*` and without `...`. A regex rule gives, for each part between top-level `|`, every way through its groups (up to 16 samples): each count at its least (`?` and a count up to one more, such as `{1,2}`, both ways), one character for each class, `.`, `\S` or `\w` (a letter where it can), `\xHH` and `\uHHHH` as the character they write, and a space with a count as one space or none, since a command has one space between two words. The samples are split on spaces into words.
  - A word of a sample is open when the rule does not write it: a `*` of a word rule, or a word of a regex rule with a character that a class of more than one character, `.`, `\S`, `\s`, `\w` or such an escape stands for, or with a part whose count allows two or more more times. `...` of a word rule, and such a count that a sample leaves out, are ends, where more words may stand.
  - A sample with no open word and no end is the only command of its way through the pattern. When the gate refuses it, for any reason but a missing `manifestRoots` or `fileRoots`, that way proves the path shut. A sample with an open word or an end proves it only with a refusal that no rule can lift (the one of the "never allows anything" warning) and that falls on the words the rule writes: the gate must refuse so also with each of a few other words (`x`, `web1`, `-A`, `-w`, `-n`, `-i`, `-o`, `json`, `8080`, `web1:/a`, `/tmp/a`, `a=b`, `--`) in the place of each open word, and put at each end. For a regex rule, a sample or such a word that the pattern does not match proves nothing. A refusal whose naming ran out of its count or its time (the gate says too long, too open or too slow) proves nothing either.
  - The path stays shut when every way of every reading that opens it is proven so. So `exec * -i -- sh`, `get secrets --kubeconfig /x`, `get secrets --kubeconfig /x ...`, `create token sa --user x`, `port-forward -sx web1 8080`, `attach -fx web1`, `regex(get secrets --context \S+)` and `regex(port-forward +secret)` open nothing. `cp * /tmp/b` opens exec, as the gate allows `cp web1:/a /tmp/b`; `regex(get secrets -[sw])` and `regex(get secrets -[As]+)` open secrets, as it allows `get secrets -w` and `get secrets -A`; `get secrets -o ...` opens secrets, as it allows `get secrets -o json`.
  - A pattern that this cannot write (an escape such as `\t`, a count of more than 1000, `{,n}`, more than 16 samples) is judged by its reading alone, and so is a pattern that matches no command (`regex(exec web1 ^x)` opens exec).

  So a rule with an open part opens the path of its verb even when every command it matches is refused for another reason: an unnamed secret word with an open part elsewhere (`regex(attach .* ?pods,secrets)`), a flag that must be named but does not stand alone (`regex(run -(?:s|w) exec( .*)?)`), or `-o` as the last word after a wildcard (`debug * -o`). You wrote the verb, so the lock follows it; the gate still refuses those commands.

  A known limit: the naming of the gate has one count for each decision, which all the rules of the target share in their order, and the lock reads each rule alone. A rule whose command the gate refuses as too long or too open, because an earlier rule used the count, may still open the path of its verb. With this version, `[regex(\S+ .*(?:a x a x ... 20000 times)?), regex(exec web1)]` allows `exec web1` and opens exec, so lock and gate agree there; no case is known where they part, but the lock does not check it.

</details>

<details>
<summary>The three warnings about a path, word for word</summary>

  **Three warnings.** At `ksproxy start` and `ksproxy check`, a rule gets a warning about a path when no rule of the same target opens that path, the rule's own reading does not reach it (a rule that a reading opens but the gate refuses for every command of the path, as above, gets none: nothing of it passes), and one of these holds:

  - **"names":** the rule writes a guarded thing that the gate can name: a verb of the table, a word that the secret test matches or that holds a part `secret` or `secrets` between `/` (a path of `--raw`), or both `create` and `token`; the words after `--` of `exec`, `run` and `debug` do not count. A word rule names the words it writes, but `*` and `...`. A regex rule names a piece of its pattern between spaces, brackets, `|`, `^` and `$` (without the `?:`, flags or name at the start of a group, and without the `\` before a sign) when the gate can name it (`namedInPattern`). The text says that the rule names the word but not where it opens the path, and what to write if the path is meant; it makes no claim that a call fails, since the rule may work as it is (`get pods -n secrets`, `create sa token`, `run exec --image=x`). The texts: `allow[0]: this rule names "exec", but not as its verb, so the proxy keeps exec closed; if "exec" is meant as the command, write it first, alone between plain spaces` (for `logs exec` or `regex(logs web1( exec)?)`; the path is named, so `logs cp` gives `keeps exec closed` and `get pods run` gives `keeps attach closed`); `allow[0]: this rule names "secret", but not as a resource that a verb reads, so the proxy keeps secrets closed; if a command of this rule should read secrets, write the verb and the resource first, alone between plain spaces (for example get secrets)` (for `get configmap secret`, or `exec secrets -- ls`, where `secrets` is a pod; a path of `--raw` gets it too, as in `get --raw /api/v1/namespaces/shop/secrets`, since the lock never reads a `--raw` path: to let such a call through, add a rule that opens secrets, such as `get secrets`, to the same target, which opens the path for every rule of it); and `allow[0]: this rule names "create" and "token", but not as create token, so the proxy keeps tokens closed; if a command of this rule should make a token, write create token first, alone between plain spaces`.
  - **"too long":** only for a regex rule, when it is not known whether the gate can name a word (see above), and the rule would get the "names" warning with that word. The text: `allow[0]: this rule is too long for ksproxy to read for the proxy lock, so the proxy keeps exec closed; if a command of this rule needs exec, write that command in a shorter rule of its own` (the path is `exec`, `attach`, `port-forward`, `secrets` or `tokens`). The "names" warning is given only for a word that the gate can name for sure, and "holds" only for a word that it can name for sure in no part of the pattern: when it is not known, neither is given, since neither would be known to be true.
  - **"holds":** only for a regex rule, and only when the gate cannot name the word anywhere in the whole pattern, so no command gets it named. A pattern in which the gate names nothing at all (a lookaround, `\b`, `\B`, a backreference or a group with the flag `m`) gets none, since writing the word apart would not help there. It looks only where the word would count: a verb of the table in the first piece of a part, `secret` or `secrets` (any letter case) in a piece where kubectl reads a resource after a verb that may read a resource type (not after `exec`, `logs` and the other verbs above, and not after `--` of a container command), and `create` in the first piece with `token` as the first word where kubectl reads a resource (for whichever of the two the gate cannot name). A space written `\x20`, `\u0020`, `[ ]` or `\ ` is read as a space that the gate does not count, as `\s` is. The words of a piece are its runs of letters, digits and `-`, read after its classes, the brackets of its groups, its wildcards and counts, and its escapes of a letter (`\s`, `\S`, `\w`) are taken out; `\xHH` and `\uHHHH` are the character they write, and `\` before a sign is that sign. A run counts only with one of these on each side: a part that was taken out, a space, or the start or end of the piece; where kubectl reads a resource also a `,` before it and a `,`, `.` or `/` after it. So `regex(get secrets.*)`, `regex(get\ssecrets)`, `regex(get\x20secrets)`, `regex(get[ ]secrets)`, `regex(get pods\x2csecrets)`, `regex(get .*,secrets)`, `regex(.*exec web1)` and `regex(get secrets ?.*)` get it, for example `allow[0]: this rule holds "secrets", but not as plain text that stands apart, so no command names it and the proxy keeps secrets closed; if it is meant, write it as plain text, with a plain space or an end of the pattern on each side, or a plain "," between resources`. `regex(logs exec.*)` (exec is not the verb), `regex(exec \S+ -- cat secrets/db\.yaml)` (a container command), `regex(get pods -l app=exec.*)`, `regex(get [^secrets]+)` (letters of a class), `regex(get secrets_x.*)` and `regex(get pods/secrets.*)` (not a secret resource) do not. A word in a group with a count (`regex((?:create token sa)*)`) is not looked at. When another part of the pattern names the word, there is no "holds" warning for it: `regex(get secrets( -n x)?|get secrets.*)` gets none, and it opens secrets through its first part.

  A rule gets at most one warning for each path: "names" first, then "too long", then "holds". With `get secrets` in the same target, `get configmap secret` gets none.

  Write a plain space between the words of a pattern: a word counts as written only when it stands alone, with a plain space or an end of the pattern on each side (looking past the brackets of a group and `|`). A rule that names a guarded word but does not open its path still allows what it matches at the gate, but the proxy refuses the call: the agent sees kubectl fail with `Forbidden`, the answer of the proxy (HTTP 403).

  `"allow": "any"` drops nothing. With all five dropped, the list is `^$`, which rejects no path. Kubernetes RBAC on the identity behind your kubeconfig is the boundary.

</details>

## What you take on

> [!WARNING]
> **A rule that writes one of these words opens it for the agent.** Before you write it, know what it gives. Kubernetes RBAC on the identity behind your kubeconfig still decides what any of it may do.

- **A command in a pod** (`exec`, `cp`, `attach`, `run`, `debug`) runs with what the pod holds: it can read the secrets mounted in the pod and its service account token, and act as that account.
- **A flag with `*` for its value** lets the agent choose the value. `get --raw *` lets it ask for any path of the API that the proxy passes on (the second lock still rejects its paths unless a rule opens them), and `--as *` lets it act as any user your identity may impersonate.
- **A flag that reads or writes a file here** reaches any place on this machine: `--from-env-file` and `-k` read, and `--cache-dir *` writes. Only an argument that is a path into ksproxy's state folder still needs a rule that writes it. Only `-f`, `--filename`, `--patch-file` and `--from-file` are held to their folders.
- **A verb outside the list acts on this machine too.** `proxy` and `port-forward` open a port here. `proxy` with a written `--www` serves a folder of this machine with no login. `edit` starts an editor. In such a rule, write the flags and the paths out instead of leaving them to `*`.
- **`kustomize`** reads the files of its folder, and those files may name any other folder or address, for which kustomize runs `git` with the ssh keys of this machine. ksproxy does not read them. Allow `kustomize` only for a folder that the agent cannot write to. Its `-o` names a file to write.
- **A path that the second lock no longer rejects** is open to every program on this machine, not only to the agent.
- **`-i` and `-t`** do nothing useful: ksproxy gives kubectl no terminal and no input.

## The second proxy for port-forwards

A service target, or a port for yourself, can reach a service inside this cluster through an entry of the list `kubernetes` of the section `portforwards` with `"target": "k8s-dev"` ([The portforwards section](../PORTFORWARDS.md#in-short)). An entry may instead name a cluster with its own `credentials.kubeconfig` and `tunnel`: such a cluster is opened for the port forwards only, and no agent gets a proxy, a kubeconfig or a tool of it. For that, `ksproxy start` runs a second `kubectl proxy` for the cluster, only for a cluster that a selected target or port goes through.

- **It is not the proxy of the agent.** The agent's own `kubectl proxy`, its `proxyPort` and its rules are unchanged. The agent never reaches it, and `port-forward` stays refused for the agent.
- **It listens on a socket file, not on a port,** in the private socket folder of the session. Its log is `fwd-k8s-dev.log` in the session folder and its pid file is `fwd-k8s-dev.pid`. A proxy left by a `start` that was killed is stopped at the next start.
- **It lets through only what a route needs,** with `--accept-paths`. For a service entry: a GET of that service, the list of the pods of its namespace, and the port-forward of any pod in that namespace. For a pod entry: that pod, and its port-forward. `POST`, `PUT`, `PATCH` and `DELETE` are refused.
- **It runs with `KUBERC` off,** with the same kubeconfig, and through the `tunnel` of the cluster when it has one.
- **Each connection opens one stream** to a port of a pod. The service is asked anew each time, the first ready pod by name is taken, and a named target port is looked up in the pod.

> [!WARNING]
> **A moved service.** A target through a cluster that does not check the certificate of its service gets a `WARN` line when a picked kubernetes target on that kubeconfig lets an agent do more than read, or has a reviewer. Any `regex(...)` rule, or `"allow": "any"`, counts as more than read. ksproxy compares the files by their path, so a file of another name for the same API server is not found: give such a cluster only read rules. An agent that may change a service can point it at a pod of its own, and that pod then gets what the client sends, the password too. Check the certificate of the service (`"tls": "verify"`, an `https` URL), or give the cluster only read rules. An agent with a shell can send any call, so then only the certificate check protects the password.

<details>
<summary>The lines at start, the full warning, and health</summary>

**The lines at start.** A cluster that is picked opens before the service targets. One that is not picked opens for the port forwards only: it has no row, no proxy of the agent and nothing for the agent. See [The order at start](../PORTFORWARDS.md#through-a-cluster) for each line, such as `SKIPPED its cluster k8s-dev is not open` when the picked cluster failed, and `SKIPPED the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log`.

**The warning about a moved service.** A target through a cluster that does not check the certificate of its service gets a `WARN` line when a picked kubernetes target on the kubeconfig file of that cluster lets an agent do more than read, or has a reviewer. That is the cluster of the route itself when it is picked, or another target on the same file, which reaches the same cluster under another name. A port for yourself through such a cluster gets it too, after its `UP` line, as ksproxy cannot know whether your client checks the certificate. A cluster that only the port forwards use, with no such picked target on its file, gives no warning. ksproxy compares the files by their path: a file of another name for the same API server is not found, so give such a cluster only read rules, or check the certificate.

```text
the rules of k8s-dev let an agent move the service of portforward billing-route to a pod of its own, which then gets the password
```

The rules let an agent do more than read when one rule has a verb that is not one of `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events`, `cluster-info`, or when any rule is a `regex(...)` rule, or the rules are `"allow": "any"`. An agent that may change a service can point it at a pod of its own, and that pod then gets what the client sends, the password too. There are two ways out. Check the certificate of the service (`"tls": "verify"` for postgres, an `https` URL, and so on), or give the cluster only read rules. The usual `NO_CERTIFICATE` warning is given as well, since the traffic passes the API server and the kubelet. `ksproxy check` of the target gives the warning too, as a `WARNING:` line. Read rules help only while the agent has no shell: an agent with a shell can send any call, a change of the service too, through the kubectl proxy of the cluster target, so then only the certificate check protects the password.

**Health.** Every health round asks the second proxy of a cluster with one GET, of the first route through that cluster, not one for each entry. When it is gone, or the login has ended, the targets through it are `DOWN` with `its cluster k8s-dev is down: run ksproxy reconnect k8s-dev`. Through a cluster that is open for the port forwards only, they are `DOWN` with `its cluster does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`, where `NAME` is the target or port of the line.

</details>

## The role that the forwards need

The login of the kubeconfig must be allowed, in the namespaces of the entries, at least these:

| Resource | Verbs |
|---|---|
| `services` | `get` |
| `pods` | `get`, `list` |
| `pods/portforward` | `get`, `create` |

A Role with exactly these rules, for the namespace `billing`:

```yaml
apiVersion: rbac.authorization.k8s.io/v1
kind: Role
metadata:
  name: ksproxy-forward
  namespace: billing
rules:
  - apiGroups: [""]
    resources: ["services"]
    verbs: ["get"]
  - apiGroups: [""]
    resources: ["pods"]
    verbs: ["get", "list"]
  - apiGroups: [""]
    resources: ["pods/portforward"]
    verbs: ["get", "create"]
```

Bind it to the identity of the kubeconfig with a RoleBinding. The same login also serves the proxy of the agent, so its other rights stay what you gave it.

<details>
<summary>What happens without a rule, word for word</summary>

Bind it to the identity of the kubeconfig with a RoleBinding. Without the rule for `services` or `pods` in its namespace, the GET of that namespace fails at start, and the target is `SKIPPED` with `the forwards of k8s-dev: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`. Without the rule for `pods/portforward`, the stream fails, and the target is `SKIPPED` with `the route failed: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`. The same login also serves the proxy of the agent, so its other rights stay what you gave it.

</details>

## At a reconnect

`ksproxy reconnect NAME` ([RECONNECT.md](../RECONNECT.md)) closes the cluster and opens it again while `start` keeps running:

1. It stops the `kubectl proxy` of the cluster (`SIGTERM`, then `SIGKILL` after 2 seconds), and closes the ssh tunnel when it has one.
2. Just before the cluster opens again, its ports are checked again, against every other inventory file and the live sessions of other projects. A port that is named there now skips the cluster, and so does an inventory file that cannot be read.
3. It starts a new `kubectl proxy` with the same kubeconfig, at the same `proxyPort` and `tunnel.localPort`. The `kubeconfig` of the session and the record in `session.json` stay the same. A port that a program still listens on gives `port N is already in use`.

- **A tunnel with a password:** the reconnect looks the value up again and gives it once to the ssh of the tunnel. Any other question of that ssh ends the login.
- **Targets through the cluster by a port forward:** the reconnect ends the second proxy first, reconnects the cluster, and opens the second proxy again. Each target comes back `UP` at its next health check ([RECONNECT.md](../RECONNECT.md#a-target-through-a-cluster)).
- **A skipped cluster** leaves `session.json` and the `kubeconfig` of the session. `ksproxy reconnect` prints the `SKIPPED` line and exits with code 1. Give the port back (stop the other project, or change its inventory file) and run it again.

> [!IMPORTANT]
> **A reconnect does not work out the files that ksproxy protects again.** They stay the ones that `start` found when it began. If another inventory file could not be read then, `--from-file` is still refused after you fix it. Stop `start` and start it again.

<details>
<summary>The messages, word for word</summary>

2. Just before the cluster opens again, its ports are checked again, as `start` checks them when it begins: against every other inventory file and the live sessions of the other projects. A port that is named there now skips the cluster, for example `kube lab SKIPPED port 8001 is also used by project ops; give each project its own port`, and so does an inventory file that cannot be read (`cannot read FILE to check its ports`).

With a password in the tunnel, the reconnect looks the value up again and gives it once to the ssh of the tunnel. Any other question of that ssh ends the login. With a key file and no value found, the key alone is tried. `start` and `doctor` do the same when they cannot ask for the value (no terminal, `doctor`). With a `secret` source, a refused key then ends `ssh tunnel: ssh exited with code 255; the key alone was tried: tunnel.credentials.password: secrets NAME is not set; run ksproxy secrets set NAME`.

A reconnect does not work out the files that ksproxy protects again. The protected files of a cluster with `fileRoots`, and whether they could all be worked out, stay the ones that `start` found when it began. For example, when another inventory file could not be read as `start` began, the cluster was skipped then by its ports. Once you fix that file, `ksproxy reconnect` opens the cluster, but `--from-file` is still refused with `--from-file is refused: the files that ksproxy protects could not be worked out`. A reconnect is not enough here: stop `start` and start it again. The other commands of the cluster are decided by its rules as usual after the reconnect.

</details>

## Block rules

A `block` rule refuses a command whatever `allow` holds. `block` never allows anything. A target without `block`, or with `[]`, decides every command as before. With `block`, a command is either refused with the block text, or decided exactly as it would be without the field.

```json
{
  "name": "shop-guard",
  "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/shop-guard.yaml" } },
  "proxyPort": 8004,
  "allow": ["get ...", "describe ...", "logs ..."],
  "block": ["get secrets ...", "regex(.*kube-system.*)"]
}
```

- **The text.** `blocked for this target by the rule block[N]: RULE`, short text `blocked`.
- **Never reviewed.** A blocked command is never sent to a reviewer, and a reviewer cannot approve it. A rule that matches it, a rule that writes a closed word such as `secrets` or `exec`, `"allow": "any"` and `review` change nothing.
- **What a block rule sees.** Every argument, in the order the agent wrote them, `--` and the container command of `exec`, `run` and `debug` included. `*` is one word that does not start with `-`, `...` is the rest, and a `regex(...)` rule is tried on the arguments joined by single spaces.
- **`delete ...` blocks every delete,** with or without flags, also under `"allow": "any"`. To block a verb on one resource, write the arguments as the agent has to write them (`delete pod *`), or use `regex(.*kube-system.*)`.
- **Tried early.** After the check that the arguments are plain strings, and before the gate and the rules of `allow`. A command that a block rule matches gets the block text, also when the gate would refuse it for good (`config view`).
- **Slow patterns.** A `regex(...)` block rule that takes over 100 ms counts as matching. Every `regex(...)` block rule also blocks a command whose arguments joined are over 1000 characters.
- **The agent is told** with one line in the notes of the cluster. `list_targets` gives `block`.

> [!IMPORTANT]
> **A block rule opens no path and closes no path of the proxy.** The proxy never sees a block list. Only one case differs: an `allow` rule that a block rule makes dead is not read for the lock, so it opens no path. A block rule that covers only some commands of an `allow` rule leaves that rule alive, so its path stays open: with `"allow": ["exec ..."], "block": ["exec web1 ..."]` the proxy accepts exec on every pod, and every program on this machine can use it. **To keep a path shut, do not write the rule in `allow`.**

> [!IMPORTANT]
> A block list is a list of words, so it is only as strong as `allow` is narrow. With a wide `allow`, the same thing can often be reached in a form that a block rule does not see. To refuse a word wherever it stands, write `regex(.*WORD.*)`.

<details>
<summary>The warnings for a block rule, word for word</summary>

- **What a block rule sees.** The arguments of the call, every one of them, in the order the agent wrote them: the verb, the resource, the flags and their values, and, for `exec`, `run` and `debug`, the `--` and the command for the container. `*` is one word that does not start with `-`, `...` is the rest, and a `regex(...)` rule is tried on the arguments joined by single spaces. So `exec web1 -- rm ...` and `regex(.*rm -rf.*)` see the command inside the container, as long as it is written as separate arguments or as one word that holds the text. A block rule is tried after ksproxy has checked that the arguments are a list of plain, non-empty, single-line strings (that refusal keeps its own text), and before the verb, flag, file and secret checks of the gate and before the rules of `allow`. So a command that a block rule matches gets the block text, also when the gate would refuse it for good (`config view`, `--kubeconfig`, a verb that is not first).
- **Slow patterns and long commands.** A `regex(...)` block rule that takes longer than 100 ms on a command counts as matching: the command is refused, and the text says that the rule was too slow. Every `regex(...)` block rule also blocks a command whose arguments joined are longer than 1000 characters, because a pattern is not tried on a longer one. A word rule is tried on a command of any length. `ksproxy start` and `ksproxy check` warn `block[N]: this pattern can be very slow on some inputs`.
- **A rule that allows nothing.** When a block rule matches every command that an `allow` rule matches, `ksproxy start` and `ksproxy check` warn `allow[N]: this rule never allows anything: block[M] blocks every command it matches`. A `regex(...)` rule is judged only against a block rule with the same text. There is no warning when it is not sure.
- **A rule that can only match a call that the gate refuses.** `ksproxy start` and `ksproxy check` warn `block[N]: ...` for a word rule whose first word, or a `regex(...)` rule that always starts with a first word (a pattern with no top-level `|`, read as plain characters from its start), is one of these mistakes:
  - **`kubectl` first.** `kubectl delete ...` is not a rule on `delete`: the words of a call start with the verb, and `kubectl` is not among them. Write `delete ...`.
  - **A capital letter in the first word.** `DELETE ...` or `Delete *`: the verbs are in small letters, and a call with `DELETE` is refused with `verb "DELETE" unavailable`. Write `delete ...`.
  - **A dash first.** `-n shop get ...`: the verb must come first, and a call that starts with a flag is always refused (`verb must come first`). Write `get ... -n shop`.
  - **A control character or a line break in a pattern** (`regex(get\npods)`): an argument that holds one is refused first, so the rule matches nothing.

  The warnings say "can match only", because a rule of `allow` that writes `kubectl` or `DELETE` as its first word lets such a call through the gate (kubectl then looks for a plugin of that name), and the block rule would block it. A rule that may block a call that runs gets no warning, also when it looks like a mistake (`regex(kubectl|delete .*)`, `regex(.*kubectl.*)`, `regex([Gg]et .*)`).
- **The agent is told.** The notes of the cluster hold one line after the allowed commands: `- Blocked commands: RULE; RULE (refused whatever is allowed, and never sent to a reviewer)`. `list_targets` gives `block` when the list is not empty. The session file keeps the list, so the call is judged by it in the running session.

</details>

<details>
<summary>The second lock and a block list, in full</summary>

**The second lock.** The only way a call runs is the `kubectl` tool, and it goes through the block list. The proxy that `kubectl` talks to is a second lock only for the five paths of [A second lock](#the-kubernetes-command-gate) (exec, attach, port-forward, secrets, tokens), and it never sees a block list. So:

- A block rule opens no path and closes no path of the proxy, but one case: an `allow` rule that a block rule makes dead (the warning above) is not read for the lock, so it opens no path. `"allow": ["get secrets ..."], "block": ["get secrets ..."]` keeps the secrets path rejected, as without the allow rule.
- A block rule that covers only some of the commands of an `allow` rule leaves that rule alive, so its path stays open: with `"allow": ["exec ..."], "block": ["exec web1 ..."]` the proxy accepts exec on every pod, and `exec web1` is refused only by ksproxy. The path is open to every program on this machine (the proxy listens on `127.0.0.1` and asks for no login), and those programs do not pass the block list. To keep a path shut, do not write the rule in `allow`.
- Every other call (every verb but those five paths) reaches the proxy as it would without the block list. `block` limits what the agent can send through the `kubectl` tool, not what a program on this machine can send to the proxy.

</details>

<details>
<summary>The forms a block rule does not see</summary>

A block list is a list of words, so it is only as strong as `allow` is narrow. With a wide `allow`, the same thing can often be reached in a form that a block rule does not see. These are examples, not a full list, and each one is pinned by a test in `test/kube-block.test.js`:

- **Another spelling of a resource.** `get secrets ...` does not see `get secret db`, `get secret/db`, `get pods,secrets`, `get secrets.v1`, `get Secrets` or `describe secrets`. Rules of `allow` that write `secret` open these. To refuse the word wherever it stands, write `regex(.*secret.*)`: it sees all of them but `get Secrets`, because a pattern is case sensitive (`regex(.*[Ss][Ee][Cc][Rr][Ee][Tt].*)` sees any letter case).
- **A short name of a resource.** `delete namespace ...` does not see `delete ns kube-system`, and `delete pod *` does not see `delete po web1`. Write each name that kubectl takes (`delete ns ...` as well), or a pattern such as `regex(delete (po|pod|pods) .*)`.
- **A flag in the form -n=NAME.** `get pods -n kube-system` does not see `get pods -n=kube-system`, which `get ...` lets through. `-nkube-system` is refused by the gate (`combined short flags`), not by the block list.
- **A flag between the verb and the resource.** `get secrets ...` does not see `get -n shop secrets` or `get -o json secrets`, and `get pods -n shop` does not see `get -n shop pods`: the arguments are matched in the order written, so each order needs its own rule. Under a narrow `allow` the other order may not pass the allow check anyway, but under `get ...` or `"allow": "any"` it does.
- **A flag in its long or short form.** `get pods -n kube-system` does not see `get pods --namespace=kube-system` or `get pods --namespace kube-system`. `regex(.*kube-system.*)` sees all of them.
- **A path of `--raw`.** `get --raw /api/v1/namespaces/shop/secrets` and `get --raw=/api/v1/secrets` are not seen by `get secrets ...`; `regex(.*secrets.*)` sees both.
- **What the arguments do not hold.** When the agent gives no `-n`, the namespace is not in the arguments. The kubeconfig that the agent gets has no namespace, so such a call goes to the namespace `default`, not to the namespace of the context in your own kubeconfig: `regex(.*default.*)` does not block `get pods`. Nor is anything inside a file that `-f` reads, or a script that `exec` runs: a block rule sees `sh -c` and one word of script, as a word.
- **A command in one word.** The arguments `exec web1 -- sh -c "ls; rm -rf /"` hold the script as one word, so `exec web1 -- rm ...` does not see the `rm` inside it; `regex(.*rm -rf.*)` does, as it is tried on the words joined by spaces.
- **`*` and a flag.** `*` is one word that does not start with `-`, as in `allow`: `delete namespace *` does not block `delete namespace --all`. End the rule with `...` to block whatever follows.
- **No empty word, a space inside a word.** An empty argument is refused before the block list. A word with a space at its start or end (`" pods"`), or one word that holds a space (`"get pods"`), is not seen by `get pods ...`, and the gate or the allow list judges it as before; `regex(get pods.*)` sees the one that holds a space.
- **Letter case and one dot.** A pattern sees letters as written, so `regex(.*kube-system.*)` does not see `KUBE-SYSTEM`. A dot of a pattern counts one UTF-16 unit, so `regex(get .)` does not match one character outside the first plane (an emoji), which `regex(get ..)` does.
- **A verb that is not first.** `-n shop get pods` is refused by the gate (`verb must come first`) as before; a block rule `get ...` does not see it, and a pattern such as `regex(.*get.*)` does, so such a call gets the block text instead of the gate text. Either way it does not run.

To refuse a word wherever it stands, write `regex(.*WORD.*)`, for example `regex(.*kube-system.*)`.

</details>

## Examples

A cluster reached with a kubeconfig that you name. `ksproxy start` runs `kubectl proxy` with it; the agent's calls go through that proxy and never see the kubeconfig. Secret resources, `exec` and many other verbs and flags are refused unless a rule writes them (see [the Kubernetes command gate](#the-kubernetes-command-gate)).

**Read-only:** look at workloads, logs and events.

```json
{
  "name": "lab",
  "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/lab-viewer.yaml" } },
  "proxyPort": 8001,
  "description": "lab cluster, read only",
  "allow": ["get ...", "describe ...", "logs ...", "top pods ...", "events ..."]
}
```

- **Can do:** list and describe resources, read logs, and see pod usage and events, in every namespace the identity may read.
- **Allowed:** `ksproxy check kube lab logs deploy/web -n shop --tail 200` prints `ALLOWED by rule: logs ...`.
- **Refused:** `ksproxy check kube lab get secret db-password -n shop` prints `DENIED: a secret resource is not allowed here: no rule of this target names it`.
- **Refused:** `ksproxy check kube lab delete pod web-7d9c -n shop`: no rule allows `delete`.
- **Safety:** Kubernetes RBAC on the identity in the kubeconfig is the real boundary. Give it a read-only role, such as the built-in `view` cluster role, not your admin login.

**Read and write:** the same reads, and one deployment may be restarted and scaled.

```json
{
  "name": "lab-deploy",
  "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/lab-deployer.yaml" } },
  "proxyPort": 8002,
  "description": "lab cluster, may restart and scale shop/web",
  "allow": [
    "get ...",
    "describe ...",
    "logs ...",
    "rollout status deployment/web -n shop",
    "rollout restart deployment/web -n shop",
    "regex(scale deployment/web --replicas=[1-5] -n shop)"
  ]
}
```

- **Can do:** restart the deployment `web` in the namespace `shop`, follow the rollout, and scale it to 1 to 5 replicas.
- **Allowed:** `ksproxy check kube lab-deploy scale deployment/web --replicas=3 -n shop`
- **Refused:** `ksproxy check kube lab-deploy scale deployment/web --replicas=20 -n shop`: the pattern allows 1 to 5 replicas only.
- **Refused:** `ksproxy check kube lab-deploy rollout restart deployment/api -n shop`: the rules name `web` only.
- **Word order:** a rule is matched word by word, so the agent must send `-n shop` at the end, as the rule writes it.
- **Safety:** give this identity a Role in `shop` that may change only the deployment `web` (`resourceNames: ["web"]`). A `proxyPort` must differ from every other port in your inventory files.

**Another example:** make a ConfigMap from the files of one folder.

```json
{
  "name": "lab-config",
  "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/lab-config.yaml" } },
  "proxyPort": 8003,
  "fileRoots": ["/srv/shop/config"],
  "description": "lab cluster, may make ConfigMaps in shop from /srv/shop/config",
  "allow": ["get configmap ...", "create configmap * -n shop --from-file *"]
}
```

- **Can do:** make a ConfigMap in the namespace `shop` from one file, or from the regular files directly in one folder, inside `/srv/shop/config`, and read ConfigMaps.
- **Allowed:** `ksproxy check kube lab-config create configmap web-config -n shop --from-file /srv/shop/config/app.properties`
- **Refused:** `ksproxy check kube lab-config create configmap web-config -n shop --from-file /etc/hosts`: the file is outside `fileRoots`.
- **Refused:** `ksproxy check kube lab-config create configmap web-config -n shop --from-env-file /srv/shop/config/app.properties`: no rule writes `--from-env-file`.
- **Refused:** `ksproxy check kube lab-config create secret generic web -n shop --from-file /srv/shop/config/app.properties`: no rule writes `secret`.
- **Safety:** the agent can read every file in `/srv/shop/config` by sending it to the cluster and reading the ConfigMap back. Keep only files there that the agent may read, and give this identity a Role in `shop` that may only create and read ConfigMaps.

**Another example:** a wide read rule with two block rules.

```json
{
  "name": "lab-guard",
  "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/lab-guard.yaml" } },
  "proxyPort": 8004,
  "description": "lab cluster, read only, never secrets or kube-system",
  "allow": ["get ...", "describe ...", "logs ..."],
  "block": ["get secrets ...", "regex(.*kube-system.*)"]
}
```

- **Can do:** read what `get`, `describe` and `logs` show, in any namespace but `kube-system`.
- **Allowed:** `ksproxy check kube lab-guard get pods -n shop` prints `ALLOWED by rule: get ...`.
- **Refused:** `ksproxy check kube lab-guard get pods -n kube-system` prints `DENIED: blocked for this target by the rule block[1]: regex(.*kube-system.*)`.
- **Refused:** `ksproxy check kube lab-guard get secrets -n shop` prints `DENIED: blocked for this target by the rule block[0]: get secrets ...`.
- **Safety:** a block rule sees words, not meaning. `get secrets ...` does not see `get secret db` or `get --raw /api/v1/secrets`. Here the gate still refuses both (`ksproxy check kube lab-guard get secret db`), because no rule of `allow` writes `secret` or `--raw`. If a rule of `allow` writes them, use `regex(.*secret.*)`.

**Another example:** let the agent list one folder inside one pod, and nothing else in it.

```json
{
  "name": "lab-exec",
  "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/lab-exec.yaml" } },
  "proxyPort": 8005,
  "description": "lab cluster, may list /app in the pods of shop",
  "allow": ["get pods -n shop", "logs * -n shop", "exec * -n shop -- ls -la /app"]
}
```

- **Can do:** list the pods of `shop`, read their logs, and run `ls -la /app` in one pod.
- **Allowed:** `ksproxy check kube lab-exec exec web-1 -n shop -- ls -la /app` prints `ALLOWED by rule: exec * -n shop -- ls -la /app`.
- **Refused:** `ksproxy check kube lab-exec exec web-1 -n shop -- sh`: the rule writes the container command whole.
- **Refused:** `ksproxy check kube lab-exec get pods -n kube-system`: the rule names `shop` only.
- **Safety:** the command runs with what the pod holds, its mounted secrets and its service account token included ([What you take on](#what-you-take-on)). Give the identity a Role that may only `get` pods and create `pods/exec` in `shop`, and `get` `pods/log`.
