# The kubernetes kind

A `kubernetes` target is a cluster that `ksproxy start` reaches through `kubectl proxy`, with a kubeconfig that you name. The agent runs one kubectl call on it with the `kubectl` tool, and the word for `ksproxy check` is `kube`. The fields that every kind shares, the rule tokens and how to test a rule are in [RULES.md](../RULES.md), and the [README](../../README.md#targets-and-rules) has the short version of every kind.

**Contents**

- [The fields](#the-fields)
- [How commands arrive](#how-commands-arrive)
- [The Kubernetes command gate](#the-kubernetes-command-gate)
- [Examples](#examples)

## The fields

| Field | Rule |
|---|---|
| `kubernetes[].kubeconfig` | A path; `~/` is expanded. It is your real kubeconfig for that cluster and is read only by `kubectl proxy`. |
| `proxyPort`, `tunnel.localPort` | Integers 1024-65535, unique across the whole file, and not named in any other inventory file (see [PROJECTS.md](../PROJECTS.md#what-two-projects-share)). |
| `tunnel` (optional) | `host` as `ssh[].host` (see [ssh](ssh.md#the-fields)); `remote` is `host:port`. When present, point the kubeconfig's server at `https://127.0.0.1:<localPort>`; the tool does not verify this. |
| `manifestRoots` (optional) | Absolute or `~/` directories. The only places `-f` and `--patch-file` may read a single file from. |

## How commands arrive

- **Kubernetes arguments** arrive as an array and run locally without a shell. Each must be a non-empty string of at most 4096 bytes with no control characters. They are matched after the kubectl allowlist below.

## The Kubernetes command gate

The kubectl gate is an allowlist: a verb, flag or spelling that is not on a built-in list is refused. It applies before your per-target `allow` rules, and also when `allow` is `"any"`.

- **Verbs.** The verb must be the first argument; flags go after it. The available verbs: `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events`, `auth` (only `auth can-i` and `auth whoami`), `cluster-info`, `apply`, `create`, `delete`, `patch`, `replace`, `rollout`, `scale`, `autoscale`, `label`, `annotate`, `set`, `expose`, `wait`, `diff`, `cordon`, `uncordon`, `drain`, `taint`.
- **Refused verbs.** Anything else, including plugins and `exec`, `cp`, `port-forward`, `proxy`, `debug`, `config`, `edit`, `run`, `kustomize` and `completion`.
- **Flags.** Only flags on a built-in list are accepted; anything else is refused. That covers identity and target flags (`--kubeconfig`, `--context`, `--server`, `--token`, `--as`, ...), local-file flags (`--from-file`, `--from-env-file`, `--template`) and debugging flags (`-v`, `--profile`, `--cache-dir`, `--kuberc`). Underscore spellings (`--from_file`) are treated as their dash form. Write short flags separately (`-o json`, not `-ojson`); a bare `--` is refused.
- **Output formats.** `-o` and `--output` accept only `json`, `yaml`, `wide`, `name`, `jsonpath=...`, `jsonpath-as-json=...` and `custom-columns=...`. The `...-file` variants and Go templates are refused.
- **Manifest files.** The value of `-f`, `--filename` or `--patch-file` (as `flag value` or `flag=value`) must be one regular file whose real path is inside one of the target's `manifestRoots`. `-f` is not checked for `logs`, where it means follow.
  - URLs, `-` (stdin), `..` escapes, symlinks that leave the root, and any path when no `manifestRoots` is configured are refused.
  - Directories are refused, because kubectl would walk them and follow symlinks that leave the root, which the path check cannot see.
  - `-k` and `--kustomize` are not available, because kustomize can fetch remote bases with your git credentials and read outside the root.
  - `apply edit-last-applied` is refused, because it opens an editor.
- **Always refused.** `create token` (it would hand out a credential), `cluster-info dump`, and secret resources: any argument that, split on `,`, has a part matching `^secrets?([./]|$)` (case-insensitive), including after an `=`.
- **Arguments.** Every argument must be a non-empty single-line string of at most 4096 bytes with no control characters.
- **A second lock.** `kubectl proxy` itself also rejects the API paths for pod exec, attach, port-forward, secrets and service account tokens. Kubernetes RBAC on the identity behind your kubeconfig is the boundary.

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
