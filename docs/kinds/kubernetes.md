# The kubernetes kind

A `kubernetes` target is a cluster that `ksproxy start` reaches through `kubectl proxy`, with a kubeconfig that you name. The agent runs one kubectl call on it with the `kubectl` tool, and the word for `ksproxy check` is `kube`. The fields that every kind shares, the rule tokens and how to test a rule are in [RULES.md](../RULES.md), and the [README](../../README.md#targets-and-rules) has the short version of every kind.

**Contents**

- [The fields](#the-fields)
- [How commands arrive](#how-commands-arrive)
- [The Kubernetes command gate](#the-kubernetes-command-gate)
- [At a reconnect](#at-a-reconnect)
- [Examples](#examples)

## The fields

| Field | Rule |
|---|---|
| `kubernetes[].kubeconfig` | A path; `~/` is expanded. It is your real kubeconfig for that cluster and is read only by `kubectl proxy`. |
| `proxyPort`, `tunnel.localPort` | Integers 1024-65535, unique across the whole file, and not named in any other inventory file (see [PROJECTS.md](../PROJECTS.md#what-two-projects-share)). |
| `tunnel` (optional) | `host` as `ssh[].host` (see [ssh](ssh.md#the-fields)); `remote` is `host:port`; `identityFile` and `options` (optional) as `ssh[].identityFile` and `ssh[].options`, for the ssh connection of the tunnel (see [Your own key and ssh settings](ssh.md#your-own-key-and-ssh-settings)). A missing key file skips the cluster with the reason `ssh tunnel: identity file not found: PATH`. When present, point the kubeconfig's server at `https://127.0.0.1:<localPort>`; the tool does not verify this. |
| `manifestRoots` (optional) | Absolute or `~/` directories. The only places `-f` and `--patch-file` may read a single file from. |
| `fileRoots` (optional) | Absolute or `~/` folders, a key of every kind (see [RULES.md](../RULES.md#the-fields)). On a cluster, the only places `--from-file` of `create configmap` may read a file or a folder from (see [Files for a ConfigMap](#the-kubernetes-command-gate) below). It never opens `-f` or `--patch-file`, and `manifestRoots` never opens `--from-file`. |

## How commands arrive

- **Kubernetes arguments** arrive as an array and run locally without a shell. Each must be a non-empty string of at most 4096 bytes with no control characters. They are matched after the kubectl allowlist below.

## The Kubernetes command gate

The kubectl gate is an allowlist: a verb, flag or spelling that is not on a built-in list is refused. It applies before your per-target `allow` rules, and also when `allow` is `"any"`.

- **Verbs.** The verb must be the first argument; flags go after it. The available verbs: `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events`, `auth` (only `auth can-i` and `auth whoami`), `cluster-info`, `apply`, `create`, `delete`, `patch`, `replace`, `rollout`, `scale`, `autoscale`, `label`, `annotate`, `set`, `expose`, `wait`, `diff`, `cordon`, `uncordon`, `drain`, `taint`.
- **Refused verbs.** Anything else, including plugins and `exec`, `cp`, `port-forward`, `proxy`, `debug`, `config`, `edit`, `run`, `kustomize` and `completion`.
- **Flags.** Only flags on a built-in list are accepted; anything else is refused. That covers identity and target flags (`--kubeconfig`, `--context`, `--server`, `--token`, `--as`, ...), local-file flags (`--from-env-file`, `--template`) and debugging flags (`-v`, `--profile`, `--cache-dir`, `--kuberc`). `--from-file` is accepted only as "Files for a ConfigMap" below says. Underscore spellings (`--from_file`) are treated as their dash form. Write short flags separately (`-o json`, not `-ojson`); a bare `--` is refused.
- **Output formats.** `-o` and `--output` accept only `json`, `yaml`, `wide`, `name`, `jsonpath=...`, `jsonpath-as-json=...` and `custom-columns=...`. The `...-file` variants and Go templates are refused.
- **Manifest files.** The value of `-f`, `--filename` or `--patch-file` (as `flag value` or `flag=value`) must be one regular file whose real path is inside one of the target's `manifestRoots`. `-f` is not checked for `logs`, where it means follow.
  - URLs, `-` (stdin), `..` escapes, symlinks that leave the root, and any path when no `manifestRoots` is configured are refused.
  - Directories are refused, because kubectl would walk them and follow symlinks that leave the root, which the path check cannot see.
  - `-k` and `--kustomize` are not available, because kustomize can fetch remote bases with your git credentials and read outside the root.
  - `apply edit-last-applied` is refused, because it opens an editor.
- **Files for a ConfigMap.** `--from-file` is accepted only in `create configmap NAME --from-file=PATH`, with `configmap` (or its short form `cm`) right after `create`, and only when the target has `fileRoots`. Every other command with `--from-file` is refused, and so is `create -n shop configmap ...`: put the namespace after the name.
  - The value is `PATH` or `KEY=PATH`, written as `--from-file=VALUE` or `--from-file VALUE`. A value with a comma or a double quote is refused, because kubectl reads the value as a list. A value with two or more `=`, or with an `=` at its start or its end, is refused. A command may have several `--from-file`, and each is checked.
  - PATH must be an absolute path without a `..` part (`..data` is a name, not such a part), and it may not pass through `/proc`, `/dev` or `/sys`: ksproxy walks the path part by part, following each link as the system does, and refuses it when any place on the way is one of those folders or lies under one, whether it is written so, reached after a link (a link to `/` followed by `proc/...`), or the target of a link. So a folder of `fileRoots` under one of them, such as under `/dev/shm`, can never be used. A path that cannot be walked, such as a link loop, is not found, and so is a path that takes more than 4,096 steps to walk. It must exist, and its real path, found as the system finds it when kubectl opens it, must be one regular file, or one folder, inside a folder of `fileRoots`. For a folder, kubectl takes only the regular files directly in it. A folder with a symbolic link directly in it is refused; subfolders are not looked into.
  - No name that usually holds secrets may be sent, by the rule of a [local](local.md#names-that-usually-hold-secrets) target. When several folders of `fileRoots` hold the path, the deepest one that can be used counts, whatever their order (a folder that the rule of a local target refuses cannot be used); its own name and the names above it are not tested. Below it, no part of PATH may have such a name, neither as written (a link named `.aws` in the middle, or a link named `.env`) nor in its real path (a file under `.ssh`, or a link `notes` to `real.env`). For a folder, no regular file directly in it may have one either (a folder that holds `id_rsa` or `tls.key` is refused). `.env.example` is fine.
  - A folder of `fileRoots` cannot be used when it is `/`, your home folder or a folder above it, when it overlaps ksproxy's own folders, or when it holds a file that ksproxy protects (a kubeconfig, key, CA or client file named in any inventory file). These are the rules of the folder of a [local](local.md#the-fields) target. When another inventory file cannot be read, the protected files are not known. `ksproxy check` then refuses `--from-file` with `--from-file is refused: the files that ksproxy protects could not be worked out`, and decides every other command as usual. `ksproxy start` and `ksproxy doctor` do not open the cluster at all: its ports cannot be checked either, so it is `SKIPPED` with `cannot read FILE to check its ports` (with a colon and the reason after it when there is one; FILE can also be the projects folder), and `doctor` shows a `FAIL` line for it. For a reconnect after the file is fixed, see [At a reconnect](#at-a-reconnect).
  - `--from-env-file` stays refused. A secret can never be made this way: `create secret generic NAME --from-file=...` is refused as a secret resource.
  - The agent can read back what it sent with `get configmap`, so name only folders whose every file the agent may read (see [SECURITY.md](../../SECURITY.md)).
- **Always refused.** `create token` (it would hand out a credential), `cluster-info dump`, and secret resources: any argument that, split on `,`, has a part matching `^secrets?([./]|$)` (case-insensitive), including after an `=`.
- **Arguments.** Every argument must be a non-empty single-line string of at most 4096 bytes with no control characters.
- **A second lock.** `kubectl proxy` itself also rejects the API paths for pod exec, attach, port-forward, secrets and service account tokens. Kubernetes RBAC on the identity behind your kubeconfig is the boundary.

## At a reconnect

`ksproxy reconnect NAME` (see [RECONNECT.md](../RECONNECT.md)) closes the cluster and opens it again while `start` keeps running:

1. It stops the `kubectl proxy` of the cluster (`SIGTERM`, then `SIGKILL` when it has not ended within 2 seconds), and closes the ssh tunnel of the cluster when it has one.
2. Just before the cluster opens again, its ports are checked again, as `start` checks them when it begins: against every other inventory file and the live sessions of the other projects. A port that is named there now skips the cluster, for example `kube lab SKIPPED port 8001 is also used by project ops; give each project its own port`, and so does an inventory file that cannot be read (`cannot read FILE to check its ports`).
3. It starts a new `kubectl proxy` with the same kubeconfig, at the same `proxyPort` and `tunnel.localPort`. The `kubeconfig` of the session and the record in `session.json` stay the same. A port that a program still listens on gives `port N is already in use`, as at the start.

When the cluster is skipped, it leaves `session.json` and the `kubeconfig` of the session, and `ksproxy reconnect` prints the `SKIPPED` line and exits with code 1. Give the port back (stop the other project, or change its inventory file) and run `ksproxy reconnect` again.

A reconnect does not work out the files that ksproxy protects again. The protected files of a cluster with `fileRoots`, and whether they could all be worked out, stay the ones that `start` found when it began. For example, when another inventory file could not be read as `start` began, the cluster was skipped then by its ports. Once you fix that file, `ksproxy reconnect` opens the cluster, but `--from-file` is still refused with `--from-file is refused: the files that ksproxy protects could not be worked out`. A reconnect is not enough here: stop `start` and start it again. The other commands of the cluster are decided by its rules as usual after the reconnect.

## Examples

A cluster reached with a kubeconfig that you name. `ksproxy start` runs `kubectl proxy` with it; the agent's calls go through that proxy and never see the kubeconfig. Secret resources, `exec` and many other verbs and flags are always refused (see [the Kubernetes command gate](#the-kubernetes-command-gate)).

**Read-only:** look at workloads, logs and events.

```json
{
  "name": "lab",
  "kubeconfig": "~/.kube/lab-viewer.yaml",
  "proxyPort": 8001,
  "description": "lab cluster, read only",
  "allow": ["get ...", "describe ...", "logs ...", "top pods ...", "events ..."]
}
```

- **Can do:** list and describe resources, read logs, and see pod usage and events, in every namespace the identity may read.
- **Allowed:** `ksproxy check kube lab logs deploy/web -n shop --tail 200`
- **Refused:** `ksproxy check kube lab get secret db-password -n shop`: secret resources are never allowed, whatever the rules say.
- **Refused:** `ksproxy check kube lab delete pod web-7d9c -n shop`: no rule allows `delete`.
- **Safety:** Kubernetes RBAC on the identity in the kubeconfig is the real boundary. Give it a read-only role, such as the built-in `view` cluster role, not your admin login.

**Read and write:** the same reads, and one deployment may be restarted and scaled.

```json
{
  "name": "lab-deploy",
  "kubeconfig": "~/.kube/lab-deployer.yaml",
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
  "kubeconfig": "~/.kube/lab-config.yaml",
  "proxyPort": 8003,
  "fileRoots": ["/srv/shop/config"],
  "description": "lab cluster, may make ConfigMaps in shop from /srv/shop/config",
  "allow": ["get configmap ...", "create configmap * -n shop --from-file *"]
}
```

- **Can do:** make a ConfigMap in the namespace `shop` from one file, or from the regular files directly in one folder, inside `/srv/shop/config`, and read ConfigMaps.
- **Allowed:** `ksproxy check kube lab-config create configmap web-config -n shop --from-file /srv/shop/config/app.properties`
- **Refused:** `ksproxy check kube lab-config create configmap web-config -n shop --from-file /etc/hosts`: the file is outside `fileRoots`.
- **Refused:** `ksproxy check kube lab-config create configmap web-config -n shop --from-env-file /srv/shop/config/app.properties`: `--from-env-file` is never available.
- **Refused:** `ksproxy check kube lab-config create secret generic web -n shop --from-file /srv/shop/config/app.properties`: secret resources are never allowed.
- **Safety:** the agent can read every file in `/srv/shop/config` by sending it to the cluster and reading the ConfigMap back. Keep only files there that the agent may read, and give this identity a Role in `shop` that may only create and read ConfigMaps.
