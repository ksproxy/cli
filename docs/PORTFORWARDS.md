# Port forwards

Ports on your machine that reach a service, which may be inside a cluster, for you and not for an agent. A target can also use one. Related: [TUNNELS.md](TUNNELS.md), [kinds/ssh.md](kinds/ssh.md), [kinds/kubernetes.md](kinds/kubernetes.md).

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [Targets that use a port forward](#targets-that-use-a-port-forward)
- [A port for yourself: localPort](#a-port-for-yourself-localport)
- [ksproxy portforward: your ports without a start](#ksproxy-portforward-your-ports-without-a-start)
- [Through ssh](#through-ssh)
- [Through a cluster](#through-a-cluster)
- [What is shown](#what-is-shown)
- [Examples](#examples)

## In short

- **Written once.** A `tunnel` is written on each target. A port forward is written once, in the section `portforwards`, and named by one or more targets, or opened as a port for you.
- **Two uses.** A target takes its service from it (`"portforward": "NAME"`), or it opens a port on your machine (`localPort`). It is also the way to reach a service inside a Kubernetes cluster, which a `tunnel` cannot do.
- **No agent.** A port forward has no rules. The agent never uses it, and no tool, no AGENT.md and no `list_targets` names it.
- **Two lists.** `ssh` and `kubernetes`, in a top-level object beside `targets`, never inside it.

> [!WARNING]
> A port forward with a `localPort` is open to every program on this machine, also to an agent with a shell. It has no rule and no log of what is sent. See [A port for yourself](#a-port-for-yourself-localport).

## Set it up

1. Write the section beside `targets` in `~/.config/ksproxy/inventory.json`. Here a database target reaches a service through a cluster:

   ```json
   {
     "targets": {
       "ssh": [
         { "name": "web1", "host": "deploy@192.0.2.40", "allow": ["uptime"] }
       ],
       "kubernetes": [
         { "name": "k8s-dev", "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/dev.yaml" } }, "proxyPort": 8001, "allow": ["get ..."] }
       ],
       "postgres": [
         {
           "name": "billing-db",
           "portforward": "billing",
           "database": "billing",
           "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "BILLING_DB_PASSWORD" } },
           "allow": ["select ..."]
         }
       ]
     },
     "portforwards": {
       "kubernetes": [
         { "name": "billing", "target": "k8s-dev", "to": "billing-db.billing.svc:5432", "localPort": 15432 },
         { "name": "reports", "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/reports.yaml" } }, "to": "reports.reports.svc:8080", "localPort": 18080,
           "tunnel": { "host": "bastion2.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" } }
       ],
       "ssh": [
         { "name": "cache-route", "target": "web1", "to": "192.0.2.30:6379" },
         { "name": "orders", "host": "bastion1.example.com", "credentials": { "identityFile": { "from": "file", "key": "~/.ssh/bastion1" } }, "to": "192.0.2.20:5432", "localPort": 15433 }
       ]
     }
   }
   ```

   The target `billing-db` has no `host`, no `port` and no `tunnel`. Its field `portforward` names the port forward `billing` instead.

2. Check the file: `ksproxy check ssh web1 uptime` reads it and warns about a port forward that does nothing.
3. Open the ports for you: `ksproxy portforward --all`. `ksproxy start --portforward billing` opens only that port, with no picker and no target. Targets open only with kind flags, such as `ksproxy start --pg billing-db --portforward billing`.

<details>
<summary>Texts of the section</summary>

`portforwards` inside `targets` is refused: `inventory: "portforwards" is in "targets", but the port forwards are a section of their own, beside "targets": move it to the top level`. A key written twice directly in `portforwards` is refused, as one written twice in `targets` is.

</details>

## The fields

### The two ways

Each port forward goes one of two ways, and exactly one.

| Way | Written as | Fields |
|---|---|---|
| **Through a target** | `"target": "NAME"` | An ssh target for the list `ssh`, a kubernetes target for the list `kubernetes`. |
| **Through a new server or cluster** | the connection fields of a target of that kind | List `ssh`: `host`, and optional `options`, `jumps`, `credentials` (`identityFile`, `password`). List `kubernetes`: `credentials.kubeconfig`, and an optional `tunnel` (which may have `tunnel.credentials`). |

Each field has the same rules and the same refusal texts as on a target.

> [!IMPORTANT]
> Both ways, or neither, are refused.

<details>
<summary>The refusal text</summary>

Both ways: `portforwards.ssh "orders": give one way, not both: either "target", the name of an ssh target of this file, or a new server: "host", with optional "identityFile", "options" and "jumps"`. Neither way gives `needed:` and the same words.

</details>

### The fields of a port forward

| Field | Detail |
|---|---|
| `name` | Required. Port forwards and targets share one set of names: no two may have the same name. Nor can two port forwards (also one of each list) share a name. |
| `to` | Required. The address of the service. Through ssh: `host:port`, or `[IPv6]:port` when the route has no jumps, as seen from the last server. Through a cluster: `SERVICE.NAMESPACE.svc:PORT` or `POD.SERVICE.NAMESPACE.svc:PORT`, each with `.cluster.local` after `svc` if you like. Each name part is small letters, digits and inner `-`, at most 63 characters. |
| `localPort` | Optional. A port from 1024 to 65535 that no other port of the file or of your other inventory files uses. [A port for yourself](#a-port-for-yourself-localport) |
| `description` | Optional. The screens, `ksproxy list`, the log and `session.json` show it beside the name. |
| `target` | The first way: the name of a target of the file of the kind of the list. |
| `host`, `options`, `jumps`, `credentials` | The second way, in the list `ssh`: a new server, written as an ssh target writes it. A key is better than a password: [A saved password](kinds/ssh.md#a-saved-password). |
| `credentials`, `tunnel` | The second way, in the list `kubernetes`: a new cluster, written as a kubernetes target writes it. |

| Key of `credentials` | Takes |
|---|---|
| `identityFile` | List `ssh`. The private key, from one of [the four sources](SECRETS.md#the-four-sources). |
| `password` | List `ssh`. The login password, from one of [the four sources](SECRETS.md#the-four-sources). |
| `kubeconfig` | List `kubernetes`. The kubeconfig, from one of [the four sources](SECRETS.md#the-four-sources). |

Old fields: `identityFile`, `passwordEnv`, `kubeconfig`, `tunnel.identityFile` and `tunnel.passwordEnv` still work with a warning until 1.0: [The old fields](SECRETS.md#the-old-fields).

- **A key file or kubeconfig can be any source,** such as `{ "from": "secret", "key": "LAB_KUBECONFIG" }` after `ksproxy secrets set LAB_KUBECONFIG --from-file ~/.kube/lab.yaml` ([Files as secrets](SECRETS.md#files-as-secrets)).

> [!IMPORTANT]
> A port forward has no rules, since the agent cannot use it. `allow`, `block`, `review`, `init`, `manifestRoots`, `fileRoots`, `maxOutputKiB` and `proxyPort` are refused, never ignored.

<details>
<summary>Texts of the fields</summary>

- A name used twice: `portforwards.kubernetes "k8s-dev": name: duplicate name: "kubernetes" already has a target of this name`.
- A wrong `to` through a cluster: `to: through a cluster it must be SERVICE.NAMESPACE.svc:PORT or POD.SERVICE.NAMESPACE.svc:PORT`.
- A `target` that is not there, or of the other kind: `target: there is no ssh target "web2" in this file`, `target: "k8s-dev" is not an ssh target: its kind is kubernetes`.
- A rule field: `portforwards.kubernetes "reports": allow: a port forward has no rules, since the agent cannot use it`. For `proxyPort`: `a port forward needs none, since no agent uses it`.

</details>

## Targets that use a port forward

A target names a port forward with its field `portforward`.

| Kind | What `portforward` does |
|---|---|
| `postgres`, `mysql`, `redis` | The target takes its host and port from `to`. `host` or `port` beside `portforward` is refused. |
| `postgres`, `mysql`, `redis` with `credentials.uri` | The connection string names the server, and it must be the one of `to`, in any letter case. A string without a port has the usual port of the kind. |
| `http`, `elasticsearch`, `rabbitmq`, `mongodb` | The target keeps its own address (the URL, or the host of the connection string). It must be the same as `to`, in any letter case. |
| every other kind (`ssh`, `kubernetes`, `local`, `command`, `sqlite`, `kafka`, `mcp`) | Refused. |

- **One or many.** Several targets may use one port forward. `portforward` and `tunnel` on one target are refused.

A target that reaches `redis` through the ssh route of `web1`:

```json
{
  "targets": {
    "ssh": [{ "name": "web1", "host": "deploy@192.0.2.40", "allow": ["uptime"] }],
    "redis": [{ "name": "cache", "portforward": "cache-route", "allow": ["GET ..."] }]
  },
  "portforwards": {
    "ssh": [{ "name": "cache-route", "target": "web1", "to": "192.0.2.30:6379" }]
  }
}
```

<details>
<summary>Texts of the uses</summary>

- `host` and `port` beside `portforward`: `host and port come from portforward NAME; leave them out`.
- A connection string for another server: `SKIPPED its address is not the one of portforward NAME`. This is checked when the target opens, also at a reconnect. No text shows the server of the string.
- An address of `http`, `elasticsearch`, `rabbitmq` or `mongodb` that differs from `to`: `its address is not the one of portforward NAME`. A `mongodb` address is in a secret, so this is checked when the connection is made.
- Another kind: `this kind cannot use a portforward`.
- A name that is not in the section: `portforward: there is no entry "NAME" in the portforwards section of this file`.
- With `tunnel`: `portforward and tunnel cannot be used together`.
- The warning of `check`: `portforwards.ssh "NAME": no target uses it and it has no localPort, so it does nothing`.

</details>

## A port for yourself: localPort

A port forward with a `localPort` is a port for you, the owner. While `ksproxy start` runs, it listens on `127.0.0.1` at `localPort`. A program of yours, such as a browser or a database client, uses it to reach the service.

> [!WARNING]
> This is no protection. It has no rule, no review and no log of what is sent. The port is open to every program on this machine. An agent with a shell can find it and use it, with no rule in the way and no log of what is sent.
>
> - A target that uses the same port forward gets `WARN while NAME has a localPort, these rules bind no agent with a shell`: its rules are bypassed through the port.
> - Do not give a `localPort` to a service that has no login of its own, such as Redis without a password or a database with `trust`, while an agent runs on this machine.
> - A web page in your browser can also send requests to `127.0.0.1:PORT`. A service whose login is a browser cookie, or that does not check the `Host` header, should not get a `localPort` either.

### Set up a port for you

1. Add the `localPort`:

   ```json
   { "name": "billing-ui", "host": "bastion1", "to": "billing.example.com:8080", "localPort": 18080 }
   ```

2. Open only this port: `ksproxy start --portforward billing-ui` (no picker, no target). Or run [`ksproxy portforward`](#ksproxy-portforward-your-ports-without-a-start).
3. Use `127.0.0.1:18080` in your program, not `localhost`.

### How it works

- **Where it listens.** On `127.0.0.1` only, and the port must be 1024 or higher. Where the machine has IPv6, it also holds the same port on `::1` and closes every connection there at once, so no other program gets what you send.
- **Choose it.** `ksproxy start --portforward a,b` opens only those ports, with no picker and no target. With kind flags, such as `ksproxy start --kube k8s-dev --portforward billing-ui`, both open. `--all`, the picker (a group `portforward` of its own: "Which ports for yourself?") and the picks of `start` for several projects choose it too.
- **Refused before anything opens.** A name that is not in the section, and a port forward without `localPort`. `ksproxy doctor` opens no port for you, so it refuses the flag.
- **No gate.** There is no rule and no review, and no word of what is sent is logged.
- **No target.** No tool, no AGENT.md and no `list_targets` names it. A target that uses the same port forward does not use this port: it has its own gated port, or none.
- **Rows in `start`.** `fwd` in the column `KIND`; the last column of the `UP` row is the address you connect to.

<details>
<summary>More about a port for you</summary>

- **Other projects.** The `localPort` of each port forward, and the `tunnel.localPort` of each new cluster, count as used ports for every other project. This holds from its file and, while it runs, from its `session.json` (`forwardPorts`).
- **Limits.** At most 16 connections at once, and at most 2 when the route has ssh jumps. A further connection is closed at once. An open connection that is silent is never cut. One whose client ended its side keeps its place until the service closes too.
- **The table.** A row never shows `to` or the route. The summary counts the ports apart: `1 target: 1 up; 1 port: 1 up`.
- **`::1`.** A browser may try `localhost` as `::1` first. That is why you use `127.0.0.1:PORT`.
- **A project with only ports for you** can start. With `--all-projects` too, such a project is opened, not left out.
- **Reconnect.** `ksproxy reconnect NAME` closes the port, opens its route again and then the port.
- **The audit log.** One `forward_connection` entry for each connection: the time, the kind `fwd`, the name, `ms`, `bytesIn` and `bytesOut`, and never the content.
- **`session.json`.** It lists the ports as `forwards` (`name`, `description`, `state`), so that `ksproxy reconnect` can find them, and their ports as `forwardPorts`, so that another project does not take one meanwhile. The state there changes each time the line on the screen does.

</details>

```text
KIND  STATUS   NAME        DESCRIPTION         ALLOWED
pg    UP       billing-db  Billing, read only  1 rule
fwd   UP       billing-ui  The billing page    127.0.0.1:18080
```

<details>
<summary>Messages of a port for you</summary>

- At every start: `WARN port PORT is open to every program on this machine, also to an agent with a shell. No rule and no log of what is sent.`
- A target that uses the same port forward: `WARN while NAME has a localPort, these rules bind no agent with a shell`.
- A name that is not in the section: `unknown portforward target "NAME"; known portforward targets: ...`. A port forward without `localPort`: `portforward "NAME" has no localPort, so it opens with the target that uses it`.
- Another project has the port: `SKIPPED port PORT is also used by project NAME; give each project its own port`.
- A port that cannot open: `SKIPPED port PORT could not be opened: EADDRINUSE` when another program has it, or `SKIPPED` and the reason of the route when the route fails. The same `EADDRINUSE` text is said when `::1` is taken.
- How the check works: before it listens, ksproxy binds `127.0.0.1` at that port for a moment. When that bind fails, the port is taken, and the program that holds it, such as another `start`, gets no connection. When the bind works, ksproxy tries a connection there. When something answers, as a program that listens on `0.0.0.0` does on macOS, the port is taken too.
- A connection that fails with a reason: `fwd NAME WARN a connection failed: REASON`, for example `the service has no ready pod` through a cluster, or `the stream through ssh failed`. The same reason of the same port is not said again within 60 seconds.
- Health: `DOWN its route does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`, and `UP its route answers again`. Through a kubernetes target of the start it is the down text of that cluster. Through a cluster that is open for the port forwards only: `DOWN its cluster does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`.
- Reconnect: `fwd NAME UP on 127.0.0.1:PORT`. Asked while its cluster reconnects, it ends with `SKIPPED its cluster k8s-dev is not open`.
- Nothing opened: `nothing could be opened`.

</details>

## ksproxy portforward: your ports without a start

`ksproxy portforward` opens your ports for you and nothing else. It opens no target and gives an agent nothing.

1. Pick the ports:

   ```text
   ksproxy portforward billing orders          these two ports
   ksproxy portforward --all                   every port with a localPort
   ksproxy portforward                         the picker asks
   ksproxy portforward --project ops --all     every port of the project ops
   ksproxy portforward --all-projects --all    every port of every project
   ```

2. Leave it running. It says `Leave this running. Ctrl-C closes every port.`
3. Press Ctrl-C when you are done.

> [!WARNING]
> A warning of a moved service comes when any kubernetes target on the same kubeconfig file lets an agent do more than read, as any `start` of the project may pick it.

> [!WARNING]
> What is said above about a port for you holds here too: every port it opens is open to every program on this machine.

> [!IMPORTANT]
> Its input must be a terminal, also with names or `--all`. This only keeps a program from running it by mistake. It is no protection: a program can make a terminal.

- **Which ports.** Names open those port forwards. `--all` opens every one with a `localPort`. With neither, the picker asks `Which ports for yourself?`. A name that is not in the section, or one without `localPort`, stops the command before anything opens, with the texts of `start --portforward`.
- **Projects.** `--project NAME`, a list such as `--project shop,ops`, or `--all-projects`. Names belong to one project: with several projects they are refused, so give `--all` or pick in the picker of each project. `--all` and names together are refused.
- **No other option.** The kind flags and the other options of `start` are refused, never ignored.
- **Nothing for an agent.** It writes no `session.json` and no AGENT.md, and opens no socket of `start`. No tool and no `list_targets` names its ports.
- **The end.** Ctrl-C, `SIGTERM` and `SIGHUP` close every port, and it ends with exit code 0. When no port could open, it ends with 1. An error that nothing caught closes every port too, and ends with 1.
- **Beside a start.** It runs beside a `start` of the same project, and two of it can run at once. A port that is open already is `SKIPPED`. While it holds the tunnel of a cluster, a `start` that picks that cluster as a kubernetes target cannot open its tunnel, and that target is `SKIPPED`: end `ksproxy portforward` before such a `start`.

<details>
<summary>More about ksproxy portforward</summary>

- **What it shows.** The rows of the ports in `start`: the kind `fwd`, the state, the name, the description and the address you connect to. Its rows never show `to`, the host or the route. [What is shown](#what-is-shown)
- **Left out.** With `--all-projects`, a project without a port for you is left out. With one project or a list, such a project ends the command.
- **Each run has its own** temporary state folder. A running `start` does not change: the check of a port that it holds makes no connection to it. What a killed run left is cleaned up by the next `ksproxy portforward`, `start` or `doctor`.
- **The routes** open as in `start`. Each cluster opens for the port forwards only, also one that is a kubernetes target, with its version check and its ssh tunnel. 
- **When a route drops.** It comes back by itself where `start` does that, and the row says `UP its route answers again`. Otherwise the port stays `DOWN`. There is no `ksproxy reconnect` for it.
- **The access log.** `portforward_open` when a port opens and `portforward_close` when it closes, with the name of the port and the pid of the run. There is no entry for each connection. Each entry is one append of one line, so two runs, or a run and a `start`, write to one log safely.

</details>

```text
$ ksproxy portforward --kube k8s-dev
--kube is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards
```

<details>
<summary>Messages of ksproxy portforward</summary>

- No terminal: `ksproxy portforward needs a terminal: run it in one`.
- Names with several projects: `the names of port forwards belong to one project; use them with a single --project`.
- `--all` with names: `give --all or the names of port forwards, not both`.
- A project left out with `--all-projects`: `[ops] nothing to open: left out`. With one project or a list: `nothing to open: no port forward has a localPort`.
- No port could open: `nothing could be opened`.
- Another option: `--kube is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards`.
- A port open already, for example in the running `start`: `SKIPPED port PORT could not be opened: EADDRINUSE`. A port of another project: `SKIPPED port PORT is also used by project NAME; give each project its own port`.
- A tunnel port in use: `SKIPPED the forwards of NAME: port PORT of its tunnel is already in use`, so the ports of that cluster do not open in a second run at the same time.
- A route that stays down: `DOWN its route does not answer: if it stays down, end with Ctrl-C and run ksproxy portforward again`.
- In `ksproxy log`: `fwd NAME OPEN ksproxy portforward, pid N` and `CLOSED`.

</details>

## Through ssh

A target that uses a port forward of the list `ssh` opens as a target with a `tunnel` to the same server does. It has the same shared connection for each first server, the same trial, the same limits and the same `NO_CERTIFICATE` warning when it does not check the certificate of the service: `the servers on the route can read and change the traffic`. Everything about tunnels holds: [who can read the traffic](TUNNELS.md#who-can-read-the-traffic), [limits](TUNNELS.md#limits), [keys limited on the servers](TUNNELS.md#keys-limited-on-the-servers).

- **Through an ssh target** (`"target": "web1"`). The route is the connection of that target: its `host`, `options`, `credentials` and `jumps` travel over the shared connection to that `host`, the one every tunnel to it uses. The ssh target need not be picked, its rules do not matter, and nothing the agent may do changes.
- **Through a new server** (`"host"`). The route is that server, with the fields given.
- **Jumps:** [JUMPS.md](JUMPS.md).

> [!IMPORTANT]
> Port forwards, tunnels and their targets behind one first server share one connection. They must give the same `identityFile`, the same `options` and the same password source, or none. A port forward through an ssh target takes them from that target, so two ssh targets on one server with other ones cannot both carry a port forward.

A port forward through a new server, with a key:

```json
{
  "portforwards": {
    "ssh": [
      { "name": "orders", "host": "bastion1.example.com", "credentials": { "identityFile": { "from": "file", "key": "~/.ssh/bastion1" } }, "to": "192.0.2.20:5432", "localPort": 15433 }
    ]
  }
}
```

### A saved password

A new server of the list `ssh` may have `credentials.password`, and the `tunnel` of a new cluster `tunnel.credentials.password`. Rules, texts and reconnect are as on a target ([SECRETS.md](SECRETS.md#a-saved-ssh-password)).

- **`ksproxy start`** asks for the value of a `secret` source and remembers it, as for a target.
- **`ksproxy portforward`** never asks for it. It reads the source.
- **A key first.** With a key file it tries the key alone first.

<details>
<summary>Texts through ssh</summary>

- The warning: `the servers on the route can read and change the traffic: this target does not check the certificate of the service`.
- The shared connection stops answering: the target is `DOWN` with `the route of portforward NAME does not answer: if it stays down, run ksproxy reconnect TARGET or ksproxy start again`, where `TARGET` is the target of the line.
- Other settings on one server: `portforwards.ssh "orders": every port forward and every tunnel through one first server must give the same credentials.identityFile, options and credentials.password, or none (they share one connection)`.
- Through an ssh target with other settings: `portforwards.ssh "cache-2": target: the ssh target "web2" gives other credentials.identityFile, options or credentials.password than another port forward or tunnel through its first server; they share one connection, so give them the same ones`.
- When one side wrote an old field, both texts name `identityFile`, `options` and `passwordEnv`. An old `passwordEnv: "P"` and a secret `P` for one server are refused too, and the text goes on: `. The old field with "P" and the secret "P" are not the same: the old field reads the variable first`.
- Any other question of ssh (a host key) is asked in its terminal.
- A missing value of a `secret` source in `ksproxy portforward`: `credentials.password: secrets NAME is not set; run ksproxy secrets set NAME` (`tunnel.credentials.password` for a cluster). A refused key ends `ssh exited with code 255; the key alone was tried: ` and that text.
- A tunnel port of a cluster that another program holds: `port PORT of its tunnel is already in use`, also when `ksproxy portforward` holds it. It is not taken for a wrong password.

</details>

## Through a cluster

For each cluster that a selected target or port goes through, `ksproxy start` runs a second `kubectl proxy`. It is not the proxy of the agent, which is unchanged.

> [!IMPORTANT]
> The agent never reaches the second proxy, and `port-forward` stays refused for the agent. The second proxy lets through only what the route needs.

The cluster is one of these:

- **A picked kubernetes target** (`"target": "k8s-dev"`, with `--kube k8s-dev` or in the picker). It opens first, as a target, and the second proxy opens once it is open.
- **A kubernetes target that is not picked.** It opens for the port forwards only, as a new cluster does: no row, no proxy of the agent and nothing for the agent.
- **A new cluster** (with `credentials.kubeconfig`). It opens for the port forwards only: its ssh `tunnel`, when it has one, and the second proxy. There is no proxy of the agent, no `proxyPort`, no kubeconfig for the agent, no tool, no line in AGENT.md, no entry in `list_targets` and no record in `session.json`.

Two port forwards with the same `kubeconfig` (the same file, or the same other source) share one cluster, and their `tunnel` must be the same. The same `tunnel.localPort` in both is no duplicate. A new cluster with the `kubeconfig` of a kubernetes target is refused: write `"target"`.

A service through a picked cluster, and a pod through a new one:

```json
{
  "targets": {
    "kubernetes": [{ "name": "k8s-dev", "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/dev.yaml" } }, "proxyPort": 8001, "allow": ["get ..."] }]
  },
  "portforwards": {
    "kubernetes": [
      { "name": "billing", "target": "k8s-dev", "to": "billing-db.billing.svc:5432", "localPort": 15432 },
      { "name": "one-pod", "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/reports.yaml" } }, "to": "reports-0.reports.reports.svc:8080", "localPort": 18081 }
    ]
  }
}
```

### How the second proxy works

- **Only what the route needs.** For a service: a GET of the service, the list of the pods of its namespace, and the port-forward of a pod of that namespace. For a pod (`POD.SERVICE.NAMESPACE.svc`): a GET of that pod and its port-forward, and no pod list. `POST`, `PUT`, `PATCH` and `DELETE` are refused. The exact paths: [kinds/kubernetes.md](kinds/kubernetes.md#the-second-proxy-for-port-forwards).
- **The login must be allowed.** The role it needs: [kinds/kubernetes.md](kinds/kubernetes.md#the-role-that-the-forwards-need).
- **Streams outlive the login.** An open stream keeps working after the token of the login ends. A new stream then fails.
- **One ask for each namespace at start.** When the first namespace fails, nothing goes through the cluster. When another fails, only its port forwards are `SKIPPED`.

<details>
<summary>More about the second proxy</summary>

- **Health.** A cluster that is open for the port forwards only checks its version first, as a kubernetes target does: its second proxy lets `GET /version` through too. Health, close, reconnect and the clean-up after a killed run are those of a kubernetes target, its ssh tunnel included.
- **A socket, not a port.** It listens on a socket file in the private socket folder of the session. Its log is `fwd-NAME.log` in the session folder, where `NAME` is the cluster.
- **`KUBERC` is off** for the second proxy.
- **One stream per connection.** Each connection opens one stream (a WebSocket with the protocol `v4.channel.k8s.io`) to a port of a pod. The service is asked anew each time. The first ready pod, by name, is taken, and a named target port is looked up in the pod.
- **Each namespace** of the selected port forwards is asked with one GET. A reconnect asks again.
- **Streams.** The stream stays open until either side closes it. Ending the write does not close it.
- **A leftover.** A second proxy left by a killed `start` is stopped at the next start, `doctor` or `portforward`, from the list of the programs that ksproxy started (`started/` in the state folder), else from its pid file `fwd-NAME.pid`, as the proxy of the agent is, and its ssh tunnel is closed. The pid file is written right after the proxy starts, and Ctrl-C while it starts ends that start at once.
- **Names of files.** A new cluster takes the name of its first port forward: `kfw-NAME`, `fwd-NAME.pid`, `tun-NAME` and `fwd-NAME.log`.

</details>

> [!NOTE]
> A target through a cluster that does not check the certificate of its service gets the usual `NO_CERTIFICATE` warning (`the servers on the route can read and change the traffic`), since the traffic passes the API server and the kubelet. Through a kubernetes target it can get a second warning about the rules of that target: [SECURITY.md](../SECURITY.md#what-a-portforward-through-a-cluster-changes). A new cluster has no rules, so it gets none.

### At start, while running, in doctor

- **Order.** A picked kubernetes target opens before the service targets.
- **While running.** Every health round asks the second proxy of a cluster once, with one GET of the first route through that cluster, not one for each port forward. See [RECONNECT.md](RECONNECT.md#a-target-through-a-cluster).
- **In doctor.** `ksproxy doctor` of such a target opens only the ssh tunnel of the cluster, when it has one, and the second proxy. Without a kind flag or a name, it also tests each new server and each new cluster. See [DOCTOR.md](DOCTOR.md#a-target-through-a-cluster).

<details>
<summary>The rows at start</summary>

| Line | When |
|---|---|
| `SKIPPED its cluster k8s-dev is not open` | The kubernetes target was picked, and was skipped or could not open. |
| `SKIPPED the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log` | The second proxy did not start. For a cluster open for the port forwards only, and in `ksproxy doctor`, the last lines of the log are shown instead: [DOCTOR.md](DOCTOR.md#a-target-through-a-cluster). |
| `SKIPPED the forwards of k8s-dev: REASON` | The first GET of the second proxy failed, or the GET of the namespace of the target. `REASON` is any fixed text below except `the service or the pod was not found`. |
| `SKIPPED the route failed: REASON` | The trial through the stream failed, for example when the login may not do `pods/portforward`. |
| `fwd NAME WARN a connection failed: REASON` | Later, a connection of a port for you failed. Once a minute at most for each reason. |

The trial is the same fixed read-only check of the kind as for an ssh route. `REASON` is always one of these fixed texts, and never the text of the cluster:

- `the kubectl proxy of the forwards does not answer`
- `the cluster did not answer in time`
- `the login of the cluster was refused or failed`
- `the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`
- `the service or the pod was not found`
- `the service is of the type ExternalName, which has no pod`
- `the service has no selector, so no pod`
- `the service has no such port`
- `the service has no ready pod`
- `the pod is not running`
- `the pod has no port of the name the service gives`
- `the pod refused the connection on that port`
- `the port of the pod could not be reached`
- `the cluster refused the stream`
- `the cluster broke the stream protocol` (also when a stream is cut in the middle of a message)
- `the cluster gave an answer that could not be read`

</details>

<details>
<summary>Other texts through a cluster</summary>

- A second proxy that cannot do its job at start: `the forwards of k8s-dev: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`. In a stream: `the route failed: the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md`.
- Two port forwards with the same kubeconfig and another tunnel: `tunnel: must be the one of portforwards.kubernetes "reports", which has the same kubeconfig: they share one cluster`.
- A new cluster with the kubeconfig of a target: `kubeconfig: it is the one of the kubernetes target "k8s-dev": write "target": "k8s-dev"`.
- A cluster that does not answer: `DOWN its cluster does not answer: if it stays down, run ksproxy reconnect NAME or ksproxy start again`, where `NAME` is the target or port of the line. Its reconnect opens the cluster again.
- The proxy of a picked target is gone, or the login has ended: `its cluster k8s-dev is down: run ksproxy reconnect k8s-dev`.
- A `tunnel.localPort` that another project names: `SKIPPED the forwards of NAME: port PORT is also used by project NAME; give each project its own port`.
- Doctor: `fwd orders OK connected`, `fwd reports OK server v1.31.2`, or `FAIL` and the reason without a host or a path. The last line counts them apart: `2 of 2 targets OK; 2 of 2 port forwards OK`. A port forward through a target is tested with that target.

</details>

## What is shown

- **Names.** The screens of `start`, the log, `session.json`, `ksproxy doctor`, `ksproxy check` and `ksproxy list` show the name and the description of a port forward.
- **Never the route.** Their own rows and log entries never show its `host`, its kubeconfig or its route.
- **Never the content.** The audit log has one `forward_connection` entry for each connection (time, name, `ms`, `bytesIn`, `bytesOut`), never what was sent. A failure shows a fixed reason, never the text of the cluster.
- **`to`.** It shows only with a target that uses it: in the `OPENING` entry of that target in the log, and in `session.json`.

- **Hidden text.** A text that its route gives, such as what ssh said when a connection failed, is hidden where ksproxy writes it (its rows and its log entries). A word that is not a plain word, such as a host with a dot, an address or a path, becomes `<hidden>`.

<details>
<summary>More about what is shown</summary>

- The `OPENING` entry ends with `, through portforward NAME`. For postgres, mysql and redis the `to` is the target's address.
- The word after `to`, `host`, `hostname`, `server`, `for`, `at`, `by`, `via`, `from` and a few more is hidden too, and any word that is not a plain word.

</details>

> [!WARNING]
> What ssh itself writes to the terminal of `start`, `doctor` or `portforward`, such as `ssh: Could not resolve hostname web9: ...`, is shown as ssh wrote it and can name the host.

> [!IMPORTANT]
> **What the agent sees: nothing new.** The table of `start` shows no host, port, user, database, URL or `to`. `list_targets` shows only the kind, name, description, state, rules and limits of a target, with a port forward as without one. Only `session.json` and the `target_opening` entry of the log file hold those fields. The route itself is never shown: not the ssh host, the jumps, the identity file or the options, and, through a cluster, nothing of the place beyond what the target holds.

## Examples

**A database through a cluster, for an agent and for you:**

```json
{
  "targets": {
    "kubernetes": [{ "name": "k8s-dev", "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/dev.yaml" } }, "proxyPort": 8001, "allow": ["get ..."] }],
    "postgres": [
      { "name": "billing-db", "portforward": "billing", "database": "billing",
        "credentials": { "user": "agent_ro", "password": { "from": "secret", "key": "BILLING_DB_PASSWORD" } }, "allow": ["select ..."] }
    ]
  },
  "portforwards": {
    "kubernetes": [
      { "name": "billing", "target": "k8s-dev", "to": "billing-db.billing.svc:5432", "localPort": 15432 }
    ]
  }
}
```

Open the port for you alone: `ksproxy portforward billing`. Then `psql -h 127.0.0.1 -p 15432` works while it runs.

**A web page behind a bastion, for you only:**

```json
{
  "portforwards": {
    "ssh": [
      { "name": "billing-ui", "host": "bastion1", "to": "billing.example.com:8080", "localPort": 18080, "description": "The billing page" }
    ]
  }
}
```

Open it: `ksproxy start --portforward billing-ui`. Browse `http://127.0.0.1:18080`.

**A new cluster behind an ssh tunnel:**

```json
{
  "portforwards": {
    "kubernetes": [
      { "name": "reports", "credentials": { "kubeconfig": { "from": "file", "key": "~/.kube/reports.yaml" } }, "to": "reports.reports.svc:8080", "localPort": 18080,
        "tunnel": { "host": "bastion2.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" } }
    ]
  }
}
```

**A route with no port for you:** see `cache-route` in [Targets that use a port forward](#targets-that-use-a-port-forward).
