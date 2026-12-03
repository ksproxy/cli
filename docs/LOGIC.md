# ksproxy logic in diagrams

This document draws the complete logic of ksproxy as Mermaid diagrams, as the code is today. Part 1 follows the flows that cross modules: one tool call, `ksproxy start` up to READY, shutdown, a stale session, the health check, the MCP message loop and the life of a session. Part 2 has one section per source file, with diagrams that cover every exported function and every decision inside it.

How to read the diagrams:

- Flowcharts run top to bottom in the order the code checks things. A diamond is a check; the first check that fails decides the outcome.
- `REFUSE:` starts a refusal, followed by the short reason the code returns (the `short` field, which the log prints in brackets). `ALLOW` and `OK` start successful outcomes. `ERROR:` is a thrown error, `FAIL:` a target that could not be opened.
- Labels cannot contain double quotes, so a double quote inside a reason is drawn as a single quote: `REFUSE: contains '..'` stands for the short reason `contains ".."`. Words in capitals (NAME, PORT, FLAG, CWD) are placeholders for the actual value. Angle brackets, braces, pipes and the number sign are described in words.
- When the code refers to a function in another module, the label names it; its own diagram is in that module's section.

`test/logic-docs.test.js` keeps this document complete: it fails when a file under `src/` or `bin/` has no section here, when an exported name or any other top-level function is missing from its file's section, when a short refusal text (a plain `short: '...'` string in the code) or an event name (a plain `event: '...'` string) does not appear in it, when a section names a file that no longer exists, or when a diagram breaks the syntax rules these diagrams follow.

**Contents**

- [1. One tool call, from the agent to a target and back](#1-one-tool-call-from-the-agent-to-a-target-and-back)
- [2. ksproxy start, from launch to READY](#2-ksproxy-start-from-launch-to-ready)
- [3. Shutdown and clean-up](#3-shutdown-and-clean-up)
- [4. A stale session left by a killed run](#4-a-stale-session-left-by-a-killed-run)
- [5. Health check loop, DOWN and UP](#5-health-check-loop-down-and-up)
- [6. The MCP message loop](#6-the-mcp-message-loop)
- [7. Life of a session](#7-life-of-a-session)
- [8. A brokered call](#8-a-brokered-call)
- [bin/ksproxy.js](#binksproxyjs)
- [src/agent-md.js](#srcagent-mdjs)
- [src/allowlist.js](#srcallowlistjs)
- [src/audit.js](#srcauditjs)
- [src/broker.js](#srcbrokerjs)
- [src/checks.js](#srcchecksjs)
- [src/cli.js](#srcclijs)
- [src/doctor-folder.js](#srcdoctor-folderjs)
- [src/doctor.js](#srcdoctorjs)
- [src/exec.js](#srcexecjs)
- [src/inventory.js](#srcinventoryjs)
- [src/kinds/index.js](#srckindsindexjs)
- [src/kinds/ssh/index.js](#srckindssshindexjs)
- [src/kinds/kubernetes/index.js](#srckindskubernetesindexjs)
- [src/kinds/local/index.js](#srckindslocalindexjs)
- [src/kinds/shared.js](#srckindssharedjs)
- [src/kinds/kubernetes/cluster.js](#srckindskubernetesclusterjs)
- [src/kinds/local/folder.js](#srckindslocalfolderjs)
- [src/kinds/local/scope.js](#srckindslocalscopejs)
- [src/kinds/engines/http.js](#srckindsengineshttpjs)
- [src/kinds/http/index.js](#srckindshttpindexjs)
- [src/kinds/http/reach.js](#srckindshttpreachjs)
- [src/listen-status.js](#srclisten-statusjs)
- [src/listen.js](#srclistenjs)
- [src/mcp.js](#srcmcpjs)
- [src/paths.js](#srcpathsjs)
- [src/projects.js](#srcprojectsjs)
- [src/review.js](#srcreviewjs)
- [src/select.js](#srcselectjs)
- [src/session.js](#srcsessionjs)
- [src/session-tools.js](#srcsession-toolsjs)
- [src/kinds/ssh/master.js](#srckindssshmasterjs)
- [src/kinds/engines/tunnel.js](#srckindsenginestunneljs)
- [src/start.js](#srcstartjs)
- [src/start-many.js](#srcstart-manyjs)
- [src/text.js](#srctextjs)
- [src/token.js](#srctokenjs)
- [src/tools.js](#srctoolsjs)
- [src/trust.js](#srctrustjs)
- [src/kinds/engines/command.js](#srckindsenginescommandjs)
- [src/kinds/command/index.js](#srckindscommandindexjs)
- [src/kinds/engines/doctor.js](#srckindsenginesdoctorjs)
- [src/kinds/engines/http-service.js](#srckindsengineshttp-servicejs)
- [src/kinds/elasticsearch/index.js](#srckindselasticsearchindexjs)
- [src/kinds/rabbitmq/index.js](#srckindsrabbitmqindexjs)
- [src/kinds/engines/resp.js](#srckindsenginesrespjs)
- [src/kinds/redis/words.js](#srckindsrediswordsjs)
- [src/kinds/redis/index.js](#srckindsredisindexjs)
- [src/kinds/kafka/index.js](#srckindskafkaindexjs)
- [src/kinds/mongodb/document.js](#srckindsmongodbdocumentjs)
- [src/kinds/mongodb/script.js](#srckindsmongodbscriptjs)
- [src/kinds/mongodb/index.js](#srckindsmongodbindexjs)
- [src/kinds/engines/sql.js](#srckindsenginessqljs)
- [src/kinds/engines/sql-service.js](#srckindsenginessql-servicejs)
- [src/kinds/postgres/index.js](#srckindspostgresindexjs)
- [src/kinds/mysql/index.js](#srckindsmysqlindexjs)
- [src/kinds/sqlite/index.js](#srckindssqliteindexjs)
- [src/kinds/engines/mcp-client.js](#srckindsenginesmcp-clientjs)
- [src/kinds/mcp/index.js](#srckindsmcpindexjs)
- [src/kinds/mcp/rules.js](#srckindsmcprulesjs)
- [src/kinds/mcp/pin.js](#srckindsmcppinjs)
- [src/kinds/mcp/export.js](#srckindsmcpexportjs)
- [src/kinds/mcp/answer.js](#srckindsmcpanswerjs)

# PART 1: Flows across modules

## 1. One tool call, from the agent to a target and back

### 1.1 The call arrives and is routed

This diagram shows how the line is read and which branch of the tool the call takes.

```mermaid
sequenceDiagram
    participant Agent
    participant Server
    participant Tools
    participant Session
    participant Log
    participant Target
    Agent->>Server: one JSON-RPC line, method tools/call with name and arguments
    Server->>Server: parse the line and check the message shape
    Server->>Tools: callTool with the tool name and arguments
    Tools->>Tools: a name that is not list_targets or the tool of a kind is looked for among the tools of the live session, see 6.4. Not there: unknown tool, isError. There: it becomes a call of mcp_call with its target and tool, the arguments whole and the target's timeoutSeconds
    Tools->>Session: liveSession of the session folder
    Session-->>Tools: the session, or null when none is live
    alt no live session
        Tools-->>Server: noSessionText, which names the start command of the project, isError except for list_targets
    else list_targets
        Tools->>Log: append an entry with event list
        Tools->>Target: targetState of each target, by ssh check, folder stat or port probe
        Tools-->>Server: startedAt and the targets as JSON, with the fields that listFields of their kind adds, isError false
    else the tool of a kind
        Tools->>Tools: check the argument types and timeout, find the open target by kind and name
        Note over Tools: continues in 1.2 for ssh_exec, kubectl or local_exec, in 8.1 for the tool of a brokered kind and for a tool of the session
    end
    Note over Server: the first two branches continue in 1.4, the answer to the agent
```

### 1.2 The decision and the review

This diagram shows the rule check, the optional review, and the refusal.

```mermaid
sequenceDiagram
    participant Tools
    participant Gate
    participant Start
    participant Log
    participant Server
    Note over Tools: comes from 1.1, a call for ssh_exec, kubectl or local_exec
    Tools->>Gate: the decide function of the kind, decideSsh, decideKube or decideLocal
    Gate-->>Tools: allowed with a rule, or refused with a reason and a short reason
    opt refused only because no rule matched, the target is reviewed, and reviewRoute finds no mechanical problem with the words
        Tools->>Start: askReview over the private review socket
        Start->>Start: target check, cache, a call already in flight, call budget per reviewer, then the reviewer model
        Start-->>Tools: approved with certainty and reason, or refused with a short reason
        Tools->>Tools: an approval becomes an allowed call with rule review, anything else stays refused
    end
    alt refused, or invalid arguments, or unknown target
        Tools->>Log: append a call entry with decision refused, reason and short
        Tools-->>Server: REFUSED text naming the target and the reason, isError true
        Note over Server: continues in 1.4, the answer to the agent
    else allowed
        Note over Tools: continues in 1.3, the run
    end
```

### 1.3 The run and its log entry

This diagram shows an allowed call going to the target and its result coming back.

```mermaid
sequenceDiagram
    participant Tools
    participant Runner
    participant Target
    participant Log
    participant Server
    Note over Tools: comes from 1.2, an allowed call
    Tools->>Log: auditStart, just before the run: a call_start entry with a new callId, decision allowed, rule and the review when there is one
    alt ssh_exec
        Tools->>Runner: run ssh with the session ssh_config, the target name and the checked command, after the fixed jump prefix when the target has jumps
        Runner->>Target: ssh reuses the ControlMaster socket the user opened
    else kubectl
        Tools->>Runner: run kubectl with the session kubeconfig, the target context and the args
        Runner->>Target: the request goes to kubectl proxy on 127.0.0.1 and the proxy port
    else local_exec
        Tools->>Runner: run the program directly in the target folder with a cleaned PATH
        Runner->>Target: the program runs without a shell
    end
    Target-->>Runner: exit code, stdout and stderr
    Runner-->>Tools: result with output caps, every byte counted, the last 53248 bytes of each stream, timeout and cut-off flags and duration
    Tools->>Log: append a call entry with the same callId, decision allowed, rule, the reviewer certainty and reason when the review approved it, exit code, timed out, spawn error, duration and sizes
    Tools->>Tools: fitCounted on both streams: scrubOutput, drop the end of a stream that reached the read limit, cut to the visible limit of the target, 262144 bytes unless maxOutputKiB raised it, then streamsText: a cut stream gets a line after the first line with the bytes shown and written, its first part, a marker and its last 16 KiB, then the hint of the kind. A throw there gives the first line and the output could not be shown
    Tools-->>Server: text, isError on timeout, spawn error or non-zero exit
    Note over Server: continues in 1.4, the answer to the agent
```

### 1.4 The answer to the agent

This diagram shows the last step, common to every branch of 1.1, 1.2 and 1.3.

```mermaid
sequenceDiagram
    participant Agent
    participant Server
    participant Log
    participant Start
    Note over Server: comes from 1.1, 1.2 and 1.3, the text and isError are ready
    Server-->>Agent: JSON-RPC result with one text content item and isError
    Log-->>Start: the follower reads the new line and prints it live
```

## 2. ksproxy start, from launch to READY

OPENING, UP, SKIPPED, WARN, REVIEW, READY, CLOSING, CLOSED, DOWN and UP in these diagrams are the lifecycle events `target_opening`, `target_up`, `target_skipped`, `target_warn`, `target_review`, `session_start`, `session_closing`, `session_end`, `target_down` and `target_recovered`, recorded in logs/audit.log and printed on stderr (READY on stdout).

### 2a. Inventory, existing session, selection

#### 2a.1 Start, inventory, existing session

This diagram shows the first steps of start, up to the check for a live session and the extra CA files.

```mermaid
flowchart TD
    A1["main: takeProject and withProject, then parseStartArgs of the arguments left, then start with the options and the project environment.<br/>A list of projects, or --listen, runs startMany instead, which runs this start once per project, see src/start-many.js"] --> A2["register handlers for SIGINT, SIGTERM, SIGHUP,<br/>uncaughtException, unhandledRejection and stream errors"]
    A2 --> A3["projectOf of env, a value that breaks the rule rejects here, see The project of a run in src/start.js, then loadInventory of inventoryPath with initCommand as the hint"]
    A3 --> A4{"thrown?"}
    A4 -->|"InventoryError"| A5["print its message, exit 1, nothing to clean"]
    A4 -->|"any other error"| A6["rethrown: start rejects, runCli prints it, exit 1"]
    A4 -->|"no"| A3a["credentialVariables: the keyEnv of each reviewer that has one, then the env names of secrets for every inventory entry of each kind that has secrets, selected or not.<br/>Read each value once and hold it in memory, the reviewer keys among them"]
    A3a --> A3b["from here on the run uses a copy of the environment without those variables, withoutVariables:<br/>ssh, the cluster proxies, the health checks and perform never receive them"]
    A3b --> A7["liveSession of the session folder, diagram 4"]
    A7 --> A8{"a live session exists?"}
    A8 -->|"yes"| A9["print: a session is already running (pid N), stop it with Ctrl-C in its terminal, exit 1"]
    A8 -->|"no"| T1{"host.extraCasApplied: startMany trusted the extra CA files of all its projects once already?"}
    T1 -->|"yes"| T2["trusted: host.extraCaResult, nothing is read or set here,<br/>undefined when a caller sets only the flag, which writeBundle takes as no bundle"]
    T1 -->|"no"| T3["trustCas of the extraCaFiles of the inventory, then host.extraCaFiles, those of --extra-ca-file, none when not given,<br/>each line cleaned by sanitizeForTerminal and printed as [trust] LINE, with host.tlsModule, the real node:tls when not given, and the clock"]
    T3 --> T4{"an error?"}
    T4 -->|"yes"| T5["print it, such as extra CA file PATH: cannot be read, exit 1, nothing to clean, nothing opened"]
    T4 -->|"no: trusted, null without any file, else the default CAs of before, the system's CAs and the certificates"| Z1["continues in: 2a.2, clearing the stale state"]
    T2 --> Z1
```

Without any extra CA file, neither in the inventory nor on the command line, `trustCas` touches nothing and prints nothing, so a start runs as before. A file named in both places is read once, under the text the inventory gives. The lines say what is trusted until when, such as `[trust] extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)`, with `, expired` or `, expires within 30 days` at the end when it applies: see `trustLines` in `src/trust.js`. Each line goes through `sanitizeForTerminal` of `src/audit.js` first, since the name of a certificate comes from its file: a control character or a bidi mark in it, such as U+009B or U+202E, is shown as its code, `\u009b` or `\u202e`. Any other error than a `TrustError`, such as one of the `tls` module, is not caught: start rejects, as for an error that is not an `InventoryError` above.

#### 2a.2 Clearing the stale state

This diagram shows how a run that owns the state removes what an earlier run left.

```mermaid
flowchart TD
    Y1["comes from: 2a.1, no live session exists"] --> A10["this run now owns the state: clearSession removes a stale session.json"]
    A10 --> A10a["reapDoctorFolders of env and the pid of the process: what a killed ksproxy doctor left in the root state folder,<br/>each line it gives printed as the lines below, nothing when there is nothing to clean, see src/doctor-folder.js"]
    A10a --> A11["walk the kinds in reverse list order, calling reapStale where a kind has it and printing the lines it gives, diagram 4"]
    A11 --> A12["local: no reapStale"]
    A12 --> A13["kubernetes: reapStaleProxies, then the line closed N proxy process(es) left by an earlier run when N is over 0"]
    A13 --> A14["ssh: closeStaleSockets of the socket folder, skipping review-sock and call-sock, no line"]
    A14 --> A15["emptyDirectory of the socket folder"]
    A15 --> Z2["continues in: 2a.3, selection and preparation"]
```

#### 2a.3 Selection and preparation

This diagram shows the choice of targets, the folders, the old logs and the socket paths, up to the opening.

```mermaid
flowchart TD
    Y2["comes from: 2a.2, the state is clear"] --> A16["chooseTargets: flags, or the picker, see start.js"]
    A16 --> A17{"error?"}
    A17 -->|"yes"| A18["print the error, exit 1"]
    A17 -->|"no"| A16p["otherInventories, read once, then everySecretFile of the inventory and of them, then host.secretFiles when startMany gives it,<br/>then the path of each of host.extraCaFiles, the files of --extra-ca-file, and usedPorts: the ports of every other inventory file and live session, see src/projects.js"]
    A16p --> A19{"no target selected in any kind?"}
    A19 -->|"yes"| A20["print nothing selected, exit 1"]
    A19 -->|"no"| A21["ensureStateDir, then ensureDir of the socket, session and logs folders, each mode 0700:<br/>for a project the root and root/p are made private too, see start.js"]
    A21 --> A22["adoptOldLogs: for audit.log.1, then audit.log, in the session folder (files only):<br/>audit.log is renamed to logs/audit.log when that does not exist, any other one is moved to logs/audit-YYYYMMDD-HHMMSS.log named after its modification time,<br/>failures ignored, then only the newest 5 rotated files stay"]
    A22 --> A22a["emptyDirectory of the session folder, keeping nothing"]
    A22a --> A23["rotateAudit: logs/audit.log over 5 MiB is renamed to audit-YYYYMMDD-HHMMSS.log and the newest 5 rotated files stay, a failure is ignored"]
    A23 --> A23b["extraCaBundle: writeBundle of the session folder and trusted.result, see src/trust.js:<br/>the bundle of the extra CAs for psql and mysql, mode 0600, before any target opens,<br/>or null and nothing written when trusted.result is null or undefined: no extra CA file"]
    A23b --> A24["prepare of each kind in list order that has it: the ssh socket of each ssh target, then the tunnel socket of each selected cluster with a tunnel,<br/>then reviewSocketPath once when any selected target has a review,<br/>then callSocketPath once when any selected target is of a brokered kind,<br/>then routesOf the selection and sharedMasters of env, and checkRouteSockets: the tnl socket of the first server of each route"]
    A24 --> A25{"a socket path over its limit: 83 bytes for an ssh, tunnel or tnl socket, 100 for the others, or two first servers on one socket?"}
    A25 -->|"yes"| A26["print the first error: socket path too long (N bytes, limit 83 or 100): PATH, set KSPROXY_STATE_DIR to a shorter directory, and for a project: or use a shorter project name, or for two first servers on one socket: the shared connections to both would use the same socket, exit 1, nothing opened"]
    A25 -->|"no"| A27["open the targets kind by kind, diagram 2b"]
    A16 -->|"it throws"| A16x["ERROR: not caught by the run, cleanup, start rejects, runCli prints ksproxy: MESSAGE, exit 1, no CLOSING or CLOSED"]
    A21 -->|"a folder cannot be created"| A16x
    A23b -->|"the bundle cannot be written"| A16x
```

The exact texts behind the two labels that had to drop a semicolon: `a session is already running (pid N); stop it with Ctrl-C in its terminal` and `socket path too long (N bytes, limit 100): PATH; set KSPROXY_STATE_DIR to a shorter directory`, with `limit 83` for an ssh or tunnel socket, which for a project ends with ` or use a shorter project name`. The picker (`chooseTargets`), the folder step (`ensureDir`) and `writeBundle` run before the `try` block that guards the opening, so an error thrown there leaves through `start` and `runCli` and prints no CLOSING or CLOSED line; the cleanup still runs, and removes the bundle when it was written.

The bundle of the extra CAs, `extra-ca-bundle.pem`, holds the default CAs of the process as they were before the extra CAs were set, then the system's CAs, then the extra ones, each once (see `bundleText` in `src/trust.js`); only a `postgres` or `mysql` target with `"tls": "verify"` and no `caFile` of its own uses it (see `src/kinds/engines/sql-service.js`). Under `startMany` `trusted.result` is `host.extraCaResult`, so each project's start writes the same bundle into its own session folder. It is written after `emptyDirectory` of the session folder, which removes one that a killed run left, and it lives in the state folder, which no local target can reach.

### 2b. Opening the targets, kind by kind

The kinds are walked in list order (ssh, kubernetes, local, then the brokered kinds), and inside a kind its selected targets in inventory order, one at a time. The log label is the kind's label (`ssh`, `kube`, `loc`, `http` and so on). The secret files are `secretFilesOf` of the whole inventory, every entry and not only the selected ones, then those that every other inventory file names (`everySecretFile` in `src/projects.js`): today the kubeconfig of every cluster entry, the client file of every Kafka entry and the extra CA files of every inventory file. The files of `--extra-ca-file` come last (`host.extraCaFiles`). When another inventory file cannot be read, `secretFilesProblem` is set and every local target is refused by its `open` with it.

```mermaid
flowchart TD
    B0["next kind, in list order"] --> B1["next selected target of that kind, in inventory order"]
    B1 --> B2{"stop requested?"}
    B2 -->|"yes"| B30["leave this kind, the next kinds stop at once too"]
    B2 -->|"no"| B3{"allow is a list and empty, and no programs list? never for allow any"}
    B3 -->|"yes"| B4["WARN: allowlist is empty, every command will be refused"]
    B3 -->|"no"| B16["allowWarnings of the allow list"]
    B4 --> B16
    B16 --> B17{"a rule at index N has a warning? ruleWarnings of the kind when it has one, else ruleWarning"}
    B17 -->|"yes"| B18["WARN: allow[N]: the warning, one line per such rule: this pattern can be very slow on some inputs,<br/>or for a SQL kind also: a star matches one value here, write backslash star for the SQL star,<br/>and a star after from, join, into, update, table or describe can never match"]
    B17 -->|"no"| B5["OPENING with openingMessage of the kind, of the target and the context of open"]
    B18 --> B5
    B5 --> B5p{"portProblem of the kind, the target and the used ports, only a kind that has ports, today kubernetes?"}
    B5p -->|"another file cannot be read, or a port of the target is named in another file or live session"| B5q["SKIPPED: cannot read FILE to check its ports, or port N is also used by WHERE, give each project its own port, open is not called"]
    B5q --> B1
    B5p -->|"none"| B5a["open it: see 2b, continued: opening one target"]
    B5a -->|"done, next target"| B1
    B5a -->|"leave this kind"| B30
    B1 -->|"no target left"| B0
    B30 --> B0
    B0 -->|"no kind left"| C0["diagram 2c"]
```

The pattern warning is advice: the rule still works. WHERE is `project NAME`, or `the default inventory`, and the real text has a semicolon before `give each project its own port`.

Before the first target that has a route (a service target with `tunnel`, or a target of a kind with `tunnelRuns`, today `sqlite`, whose client runs on the last server), every first server of this start is opened once, one at a time, with a stop check before each; a stop there leaves the loop, and cleanup closes what opened. The OPENING line of such a target adds the route, and one WARN follows when its kind does not check the certificate of the service. No such WARN is printed for a target of a kind with `tunnelRuns`: it reaches no service and has no certificate, and the servers on its route are trusted as the jumps of an ssh target are. See "The service tunnels" in the section of `src/start.js`.

### 2b, continued: opening one target

```mermaid
flowchart TD
    B5a["after the OPENING line"] --> B5s["readSecrets: nothing for a kind without secrets, else each env name of secrets from the values held at start,<br/>then each file it names, read with one trailing newline dropped"]
    B5s --> B5t{"a variable unset or empty, a file that cannot be read, or one that is empty?"}
    B5t -->|"yes, open is not called"| B11
    B5t -->|"no: open gets env, the session folder, the secret files and their problem, extraCaBundle, what prepare gave, the secrets,<br/>signal, which fires when a stop is asked, and say, a line about the target on stderr, see openTarget in src/start.js"| B5k{"kind?"}
    B5k -->|"ssh"| B6["the host, then 1 jump or then N jumps when the target has jumps,<br/>open: openMaster on the prepared socket ssh-NAME, to the host only, the jumps are not tried"]
    B5k -->|"kubernetes"| K6["port PORT, open: openCluster"]
    B5k -->|"local"| L6["the folder, open: secretFilesProblem first, then the folder checks of the local kind, awaited like every open"]
    B5k -->|"a kind with secrets"| S6["open of the kind, with its secrets in the context"]
    B6 --> B7{"through openGuarded: opened by a kind that has close, but a stop arrived meanwhile?"}
    K6 --> B7
    L6 --> B7
    S6 --> B7
    B7 -->|"yes"| B8["closeOne: closeMaster bounded to 15 s, or closeCluster bounded to 20 s and SIGKILL of the proxy on timeout,<br/>then leave this kind"]
    B7 -->|"no"| B9{"ok?"}
    B9 -->|"no"| B11["SKIPPED with the error: VAR is not set, PATH cannot be read or PATH is empty from readSecrets,<br/>or the error of open: the ssh error, the cluster error, the folder problem, cannot read FILE to protect the files it names"]
    B9 -->|"yes"| B10["added to the opened list: with its socket, its handle, or nothing more, and its secrets kept in memory by kind and name"]
    B10 --> B12{"a warn from open? only a cluster whose state is not up"}
    B12 -->|"no"| B13["UP"]
    B12 -->|"yes"| B14["WARN: token rejected by the cluster, or cluster did not answer, see kube-NAME.log, or proxy is not answering"]
    B13 --> B15["each note from open as a WARN: only a local folder that holds secret-looking names not in protect.<br/>Then a WARN for each name in short from readSecrets: VAR or PATH holds a secret shorter than 8 characters,<br/>then one for each name in shortForms: VAR holds a secret with a part shorter than 8 characters"]
    B14 --> B15
    B15 --> B1["done: the next selected target, back in 2b"]
    B11 --> B1
    B8 --> B30["leave this kind, back in 2b"]
```

For a target with a route, between `readSecrets` and `open`: the first server's result (a failure is SKIPPED with `ssh exited with code N`), `tunnelTo` of the kind, the loopback listener for a kind with `tunnelListener`, then the trial through its `doctor` hook; a failure is SKIPPED as one of the route or of the service, and `open` is not called. `open` then gets the tunnel as `ctx.tunnel`, and the opened entry keeps it; a failed or late `open` closes it. A kind with `tunnelRuns` (today `sqlite`) has no `tunnelTo` and no listener: `runTunnel` gives it a tunnel that holds only a `run` function, which runs the kind's words on the last server through the runner of the route. Its failed trial is SKIPPED with the trial's own detail, such as `sqlite3 was not found on the server`, never as a service that did not answer; a failed route is still `the route failed: ...`. See openTarget and openTunnel in the section of `src/start.js`.

### 2c. The checks before writing

```mermaid
flowchart TD
    L30["every kind walked"] --> C1{"stop requested?"}
    C1 -->|"yes"| C2["CLOSING, cleanup, CLOSED, return the exit code, diagram 3"]
    C1 -->|"no"| C3{"nothing opened?"}
    C3 -->|"yes"| C4["print nothing could be opened, exit 1"]
    C3 -->|"no"| C5["write the session folder, diagram 2d"]
```

### 2d. Writing the session folder, the summary, READY

#### 2d.1 The review service

This diagram shows which reviewed targets are kept and whether the review service starts.

```mermaid
flowchart TD
    V1["each opened target with a review, in opening order"] --> V2{"the reviewer has a keyEnv, and that variable is empty or unset?"}
    V2 -->|"yes"| V3["WARN: review is off: VAR is not set, the target is not kept"]
    V2 -->|"no"| V4["keep the target, reviewer, key and review settings in memory"]
    V3 --> V5{"any target kept?"}
    V4 --> V5
    V5 -->|"yes"| V6["open the review service on the review socket"]
    V5 -->|"no"| Z1["continues in: 2d.2, the session record"]
    V6 --> V6a{"a stop arrived while the service was starting?"}
    V6a -->|"yes"| V6b["CLOSING, cleanup, CLOSED, return the exit code, diagram 3"]
    V6a -->|"no"| V7{"started?"}
    V7 -->|"no"| V8["WARN: review is off: could not start the review service, for each kept target, then no target is kept: no REVIEW line, no review flag in the session"]
    V7 -->|"yes"| V9["REVIEW line per kept target: reviewer NAME, accepts LEVELS"]
    V8 --> Z1
    V9 --> Z1
```

#### 2d.2 The session record of each target

This diagram shows the record written for each opened target, by kind.

```mermaid
flowchart TD
    Y1["comes from: 2d.1, the review service is settled"] --> W1["one session target per opened target, in opening order: record of its kind,<br/>with env, the selected targets of that kind, the secret files and whether it is kept for review"]
    W1 --> W3{"kind?"}
    W3 -->|"ssh"| W4["kind, name, description, allow, host, jumps when the inventory has it, socket, state up, review true when kept"]
    W3 -->|"local"| W5["kind, name, description, allow, cwd,<br/>path = cleanPath of PATH over every selected local folder, the skipped ones included,<br/>protected = sessionProtected: the secret files, state and config folders and their real paths,<br/>state up, review true when kept, protect when the inventory has it,<br/>paths, and listedPrograms for its programs list, when the inventory has them, programs when kept"]
    W3 -->|"kubernetes"| W6["kind, name, description, allow, proxyPort, manifestRoots,<br/>tunnel, state from opening, review true when kept"]
    W3 -->|"a brokered kind"| W6b["what its record gives: kind, name, description, allow, state, review true when kept, never a secret"]
    W4 --> WL{"withOutputLimit: the inventory entry has maxOutputKiB?"}
    W5 --> WL
    W6 --> WL
    W6b --> WL
    WL -->|"yes"| WM["the record with maxOutputKiB added, the same for every kind, no line printed for it"]
    WL -->|"no"| WN["the record as the kind gave it, unchanged"]
    WM --> Z2["continues in: 2d.2b, the call service"]
    WN --> Z2
```

#### 2d.2b The call service

This diagram shows how the call service starts when a brokered target is open, see diagram 8 for a call.

```mermaid
flowchart TD
    Y3["comes from: 2d.2, every session target is built"] --> Q1["calls: for each opened target of a brokered kind, by kind and name,<br/>its session target as recorded in memory, its secrets, and its opened entry with the extras of open, which no file holds"]
    Q1 --> Q2{"any?"}
    Q2 -->|"no"| Z3["continues in: 2d.3, the session file, READY and the loops"]
    Q2 -->|"yes"| Q3["startCallServer on callSocketPath, the handler is answerCall with calls, the session targets, the env without credentials,<br/>the review service of this process and the terminal for a failed audit write"]
    Q3 --> Q4{"a stop arrived while the service was starting?"}
    Q4 -->|"yes"| Q5["CLOSING, cleanup, CLOSED, return the exit code, diagram 3"]
    Q4 -->|"no"| Q6{"started?"}
    Q6 -->|"yes"| Z3
    Q6 -->|"no"| Q7["WARN: calls are off: could not start the call service, for each brokered target.<br/>The session still starts and those targets are down for the agent"]
    Q7 --> Z3
```

#### 2d.3 The session file, READY and the loops

This diagram shows how the session is written, READY is printed and the health loop starts.

```mermaid
flowchart TD
    Y2["comes from: 2d.2b, the call service is settled"] --> W7["session: version 1, project NAME for a project only, pid, startedAt, callGo true, targets"]
    W7 --> W8{"processStartTime of own pid known?"}
    W8 -->|"yes"| W9["add processStartedAt"]
    W8 -->|"no"| W10["follow the audit log from its current size"]
    W9 --> W10
    W10 --> W11["record session_start in logs/audit.log, with project NAME for a project only, not printed yet"]
    W11 --> W12["sessionFiles of each kind in list order that has it, given its opened targets, also none:<br/>ssh_config, then kubeconfig, then AGENT.md and mcp.json, each atomically"]
    W12 --> W13["writeSession: session.json last, so its presence means ready"]
    W13 --> W14["print on stdout: session folder, MCP config,<br/>the claude mcp add line, which ends with mcp, or mcp --project NAME for a project, leave this running"]
    W14 --> W15["READY line on stdout"]
    W15 --> W16["start the audit follower: new call and list lines print live"]
    W16 --> W17["startHealth, diagram 5"]
    W17 --> WR["host.ready, when startMany gave it: called once, the session is ready"]
    WR --> W18["wait until a stop is requested, diagram 3"]
```

## 3. Shutdown and clean-up

### 3a. What triggers a stop

#### 3a.1 Signals and requestStop

This diagram shows each signal that asks for a stop and how requestStop remembers the first reason.

```mermaid
flowchart TD
    T1["SIGINT"] --> R1["requestStop with Ctrl-C"]
    T2["SIGTERM"] --> R2["requestStop with terminated"]
    T3["SIGHUP"] --> R3["requestStop with terminal closed"]
    T4["error event on stdout or stderr, or a write that throws"] --> R4["mark that stream dead, requestStop with output closed"]
    R1 --> RS{"a close reason already set?"}
    R2 --> RS
    R3 --> RS
    R4 --> RS
    RS -->|"no"| RS1["remember this reason"]
    RS -->|"yes"| RS2{"already stopping?"}
    RS1 --> RS2
    RS2 -->|"yes"| RS3["nothing more"]
    RS2 -->|"no"| RS4["stopping, fire every signal that stopSignals gave to an open, wake the run"]
    RS4 --> Z1["continues in: 3a.2, what the run does next"]
```

#### 3a.2 What the run does when it is woken

This diagram shows how the stop is handled, depending on where the run is.

```mermaid
flowchart TD
    Y1["comes from: 3a.1, stopping, the run is woken"] --> WH{"where is the run?"}
    WH -->|"waiting after READY"| CL1["CLOSING with the reason"]
    WH -->|"opening targets"| WO["the signal of the open in progress fires, an open that waits on it can end,<br/>it finishes and is closed at once if it opened, the loops stop, see diagrams 2b and 2c"]
    WH -->|"before the opening loops"| WB["the run goes on, and the opening loops stop at once"]
    WH -->|"in the picker"| WP["SIGTERM or SIGHUP cancels the raw-key picker, the numbered prompt does not listen to signals: nothing selected, exit 1, cleanup without CLOSING or CLOSED.<br/>A SIGINT signal or an output error only marks the stop: the picker stays open, then the opening loops are skipped and CLOSING follows.<br/>Ctrl-C typed in the raw picker is a key and cancels it"]
    WH -->|"starting the review or the call service"| WR["the start is awaited, then CLOSING, cleanup closes the service, CLOSED"]
    WR --> CL1
    WO --> CL1
    WB --> CL1
    CL1 --> CL2["cleanup, diagram 3b, then CLOSED"]
```

#### 3a.3 Fatal errors and errors while opening

This diagram shows the stops that come from an error and not from a signal.

```mermaid
flowchart TD
    F1["uncaughtException or unhandledRejection"] --> F2{"first fatal error?"}
    F2 -->|"no"| F3["ignored"]
    F2 -->|"yes"| F4["exit code 1, reason error: MESSAGE unless CLOSING is already shown,<br/>requestStop, CLOSING, cleanup, CLOSED, wait for an open in progress"]
    F4 --> F5["start returns 1"]
    E1["an error thrown after the socket path check: while opening, reviewing or writing"] --> E2["exit code 1, reason error: MESSAGE unless CLOSING is already shown"]
    E2 --> Z2["continues in: 3a.2, CLOSING with the reason, then cleanup"]
```

### 3b. Clean-up, in order

```mermaid
flowchart TD
    K1["cleanup, runs once whoever calls it"] --> K2["requestStop without a reason, stop the health timer"]
    K2 --> K3{"a health check running?"}
    K3 -->|"yes"| K4["wait for it, at most 6 s"]
    K3 -->|"no"| KC["call service, when its start was begun: wait for its start, then close it, at most 2 s:<br/>a call in flight is cut off and its agent gets the session did not answer, the socket file is removed"]
    K4 --> KC
    KC --> K5{"follower started?"}
    K5 -->|"yes"| K6["follower stop: one last read of the audit log with no size limit, then the renamed files still held are read once more and closed"]
    K5 -->|"no"| K6a["review service: wait for its start, then close it, at most 2 s, whenever its start was begun"]
    K6 --> K6a
    K6a --> K7["in parallel, closeOne for each opened target whose kind has close or that has a tunnel, each bounded by its kind's limit:<br/>closeMaster for each ssh target, at most 15 s each,<br/>closeCluster for each cluster, at most 20 s then SIGKILL of its proxy,<br/>nothing for local targets, the local kind has no close, then the tunnel of the target, at most 5 s"]
    K7 --> K7a["closeAll of the shared connections of the service tunnels, one at a time, each after its open ended"]
    K7a --> K8{"this run owns the state?"}
    K8 -->|"no"| K10["CLOSED: N calls, ok, failed and denied counts, once and only after CLOSING"]
    K8 -->|"yes"| K9["clearSession removes session.json"]
    K9 -->|"OK, or it throws: the error is ignored"| K9a["removeBundle removes the bundle of the extra CAs, see src/trust.js, and never throws"]
    K9a --> K9b["emptyDirectory of the socket folder"]
    K9b --> K10
    K10 --> K11["remove every signal and stream handler, return the exit code"]
```

An exit before READY that is not caused by a stop (an inventory error, an existing session, nothing selected, a socket path too long, nothing opened) also runs cleanup, but prints no CLOSING or CLOSED line. A run that owns the state removes the bundle of the extra CAs in every case: a `clearSession` that throws does not stop it, and `removeBundle` never throws, and a bundle that a killed run left goes with the `emptyDirectory` of the session folder at the next start.

## 4. A stale session left by a killed run

### 4.1 Is the old session still live

This diagram shows the checks that decide whether session.json belongs to a live run.

```mermaid
flowchart TD
    S1["start: liveSession of the session folder"] --> S2["readSession: parse session.json"]
    S2 --> S3{"a JSON object?"}
    S3 -->|"no"| S20["no live session"]
    S3 -->|"yes"| S4{"isLive: pid a positive integer?"}
    S4 -->|"no"| S20
    S4 -->|"yes"| S5{"signal 0 to the pid works, or fails with EPERM?"}
    S5 -->|"no"| S20
    S5 -->|"yes"| S6{"processStartedAt recorded?"}
    S6 -->|"no"| S21["live: refuse to start, exit 1"]
    S6 -->|"yes"| S7{"ps start time unknown, or within 5 s of the recorded one?"}
    S7 -->|"yes"| S21
    S7 -->|"no"| S20
    S20 --> Z1["continues in: 4.2, clearing the stale session and its proxies"]
```

### 4.2 Clearing the stale session and its proxies

This diagram shows the stale session file removed and the proxy processes of the earlier run stopped.

```mermaid
flowchart TD
    Y1["comes from: 4.1, no live session"] --> S8["clearSession removes session.json"]
    S8 --> S8a["reapStale of each kind in reverse list order: local has none, kubernetes first, then ssh"]
    S8a --> S9["kubernetes: reapStaleProxies: each file ending in .pid in the socket folder, written as kube-NAME.pid"]
    S9 --> S10{"evidence: readable JSON, positive integer pid, finite startedAt,<br/>signal 0 works, ps start time known and within 5 s,<br/>ps command line contains the word proxy between spaces, or is exactly the recorded program name?"}
    S10 -->|"any of it missing"| S13["leave the process alone"]
    S10 -->|"all of it"| S11["SIGTERM, then poll every 50 ms for up to 2 s"]
    S11 --> S12{"still there?"}
    S12 -->|"yes"| S14["SIGKILL"]
    S12 -->|"no"| S15["counted as signalled"]
    S14 --> S15
    S13 --> S16["remove the pid file, whatever happened"]
    S15 --> S16
    S16 --> S16a{"any proxy signalled?"}
    S16a -->|"yes"| S16b["print closed N proxy process(es) left by an earlier run"]
    S16a -->|"no"| Z2["continues in: 4.3, the stale ssh sockets"]
    S16b --> Z2
```

### 4.3 Closing the stale ssh sockets

This diagram shows the last part of the clean-up, for the ssh kind.

```mermaid
flowchart TD
    Y2["comes from: 4.2, the stale proxies are handled"] --> S17["ssh: closeStaleSockets: for each entry not ending in .pid and not named review-sock or call-sock,<br/>the tunnel sockets of clusters included, closeMaster with ssh -O exit, then remove the socket file"]
    S17 --> S18["emptyDirectory of the socket folder"]
```

## 5. Health check loop, DOWN and UP

### 5a. The loop

```mermaid
flowchart TD
    H1["startHealth after READY"] --> H2{"KSPROXY_HEALTH_MS parses as an integer?"}
    H2 -->|"yes"| H3["interval is that value, at least 200 ms"]
    H2 -->|"no"| H4["interval 30000 ms"]
    H3 --> H5["each opened target starts as up when its session state is up"]
    H4 --> H5
    H5 --> H6["timer tick, the timer does not keep the process alive"]
    H6 --> H7{"previous check still running, or stopping?"}
    H7 -->|"yes"| H6
    H7 -->|"no"| H8["checkOnce: next target, in opening order"]
    H8 --> H9{"stopping?"}
    H9 -->|"yes"| H20["check ends"]
    H9 -->|"no"| H10["stateNow: for a target with a tunnel its shared connection first, then probe of the kind with the target's secrets and its opened entry<br/>when the kind has probe, else targetState, diagram 5b and closeTarget and the health of a tunnel in src/start.js"]
    H10 --> H11{"threw?"}
    H11 -->|"yes"| H8
    H11 -->|"no"| H12{"stopping?"}
    H12 -->|"yes"| H20
    H12 -->|"no"| H13{"up now equals up before?"}
    H13 -->|"yes"| H8
    H13 -->|"no"| H14{"up now?"}
    H14 -->|"yes"| H15["UP with backMessage of the kind: folder is back for a local target, else connection is back"]
    H14 -->|"no"| H16["DOWN with downMessage of the kind, given the opened entry too, diagram 5b, or tunnelGoneText while the check of the shared connection fails"]
    H15 --> H8
    H16 --> H8
    H20 --> H6
```

### 5b. Target state and the DOWN message

```mermaid
flowchart TD
    G1["targetState of a session target: the state function of its kind, or error when no kind has its key"] --> G2{"kind?"}
    G2 -->|"ssh"| G3{"checkMaster: ssh -O check exits 0?"}
    G3 -->|"yes"| G10["up"]
    G3 -->|"no"| G11["down"]
    G2 -->|"local"| G4{"the folder is a directory?"}
    G4 -->|"yes"| G10
    G4 -->|"no, or stat fails"| G11
    G2 -->|"kubernetes"| G5{"portListening on the proxy port?"}
    G5 -->|"no"| G11
    G5 -->|"yes"| G6["the state recorded at opening: up, auth or fail, not probed again"]
    G2 -->|"a brokered kind"| G7{"brokeredState: the call socket path is usable and the call socket accepts a connection?"}
    G7 -->|"yes"| G8["the state recorded at opening"]
    G7 -->|"no"| G11
    D1["downMessage of the kind, given the session target, the state and the opened entry, with the extras of open"] --> D2{"kind?"}
    D2 -->|"ssh"| D3["connection lost"]
    D2 -->|"local"| D5["folder is gone"]
    D2 -->|"kubernetes"| D6{"state?"}
    D6 -->|"auth"| D7["token rejected by the cluster, used only by the WARN when the cluster is opened"]
    D6 -->|"fail"| D8["cluster did not answer, see kube-NAME.log, used only by the WARN when the cluster is opened"]
    D6 -->|"anything else"| D9["proxy is not answering, the only message the health loop gives for a cluster"]
```

A cluster that opened with auth or fail starts as down, so the health loop raises no DOWN for it, and it raises UP never.

## 6. The MCP message loop

### 6.1 Reading a line and checking its shape

This diagram shows how serve reads a line and decides whether it is a request, a response, a notification or an error.

```mermaid
flowchart TD
    M1["serve: read stdin line by line"] --> M2{"blank line?"}
    M2 -->|"yes"| M1
    M2 -->|"no"| M3{"valid JSON?"}
    M3 -->|"no"| M4["error -32700 Parse error, id null"]
    M3 -->|"yes"| M5{"an object with no method and a result or error field?"}
    M5 -->|"yes"| M6["a response to us: no answer"]
    M5 -->|"no"| M7{"an object with jsonrpc 2.0 and a string method?"}
    M7 -->|"no"| M8["error -32600 Invalid Request, with its id when valid, else null"]
    M7 -->|"yes"| M9{"has an id that is not a string or a finite number?"}
    M9 -->|"yes"| M10["error -32600 Invalid Request, id null"]
    M9 -->|"no"| M11{"no id at all?"}
    M11 -->|"yes"| M12["a notification: no answer"]
    M11 -->|"no"| Z1["continues in: 6.2, the method"]
    M4 --> Z2["continues in: 6.3, write the answer"]
    M8 --> Z2
    M10 --> Z2
    M6 --> M1
    M12 --> M1
```

### 6.2 The method

This diagram shows what each method of a valid request with an id answers.

```mermaid
flowchart TD
    Y1["comes from: 6.1, a valid request with an id"] --> M13{"method?"}
    M13 -->|"initialize"| M14["protocol version, tools capability, with listChanged on stdio for an inventory with an mcp target, see 6.4,<br/>SERVER_INFO, instructionsFor of the env"]
    M13 -->|"ping"| M15["empty result"]
    M13 -->|"tools/list"| M16["toolDefinitions of the inventory: list_targets and the tools of the kinds that are not brokered,<br/>then the tool of each brokered kind with a target in the inventory, every one when it cannot be read, never mcp_call,<br/>then the tools of the live session from mcp-tools.json, see 6.4"]
    M13 -->|"tools/call"| M17{"params has a string name and arguments absent or a plain object?"}
    M17 -->|"no"| M18["error -32602 Invalid params"]
    M17 -->|"yes"| M19["callTool, diagram 1: result with one text item and isError"]
    M13 -->|"anything else"| M20["error -32601 Method not found: METHOD"]
    M13 -->|"a handler throws"| M22["error -32603 Internal error: MESSAGE"]
    M14 --> Z3["continues in: 6.3, write the answer"]
    M15 --> Z3
    M16 --> Z3
    M18 --> Z3
    M19 --> Z3
    M20 --> Z3
    M22 --> Z3
```

### 6.3 Writing the answer

This diagram shows the one step every answer goes through before the next line is read.

```mermaid
flowchart TD
    Y2["comes from: 6.1 and 6.2, an answer is ready"] --> M21["write one JSON line to stdout"]
    M21 --> Z4["continues in: 6.1, read the next line"]
```

### 6.4 The tools of MCP servers, and telling the client that they changed

While a session with an `mcp` target runs, its allowed tools are in the agent's tool list as `TARGET__TOOL`, read from `mcp-tools.json` in the session folder, and a call to one is a call of `mcp_call`. This diagram shows how `ksproxy mcp` tells its client that the list changed. `tools.listChanged` is declared only when the inventory holds an `mcp` target, or cannot be read: a user without an `mcp` target gets the `initialize` answer of before, byte for byte, no poll runs, and no notification is ever sent. The network listener never declares it and pushes nothing; its clients see the tools on their next `tools/list`.

```mermaid
sequenceDiagram
    participant Agent
    participant Serve
    participant Watch
    participant Files
    Agent->>Serve: initialize
    Serve->>Watch: declare, does the inventory hold an mcp target, or can it not be read
    Serve-->>Agent: capabilities tools with listChanged true when it does, else tools empty as before
    Agent->>Serve: notifications/initialized
    Serve->>Watch: start, a timer every 2 s that never keeps the process alive, only when declared, only once
    Agent->>Serve: tools/list
    Serve-->>Agent: the fixed tools, then the tools of the live session in the order of mcp-tools.json
    Serve->>Watch: gave, that list is the last one the client has
    loop every LIST_POLL_MS while the input is open
        Watch->>Files: toolsStamp, the stat of session.json and mcp-tools.json and signal 0 to the pid
        alt the stamp is the one of the last tick
            Watch->>Watch: nothing read, nothing computed
        else it changed
            Watch->>Files: the pid read again, the stamp taken again, the list computed as tools/list does
            Watch-->>Agent: notifications/tools/list_changed, only when a list was given and this one differs from it
        end
    end
    Note over Serve: the input ends, stop clears the timer, and nothing the poll does can throw
```

## 7. Life of a session

```mermaid
stateDiagram-v2
    [*] --> NoSession
    NoSession --> NoSession : start stops on an inventory error
    Ready --> Ready : a second start is refused while this one is live
    NoSession --> Preparing : start owns the state, stale files cleared
    Preparing --> NoSession : nothing selected, picker cancelled, socket path too long or error, exit 1
    Preparing --> Opening : targets chosen, folders ready, old logs moved to logs, audit log rotated
    Opening --> Opening : review service started on the review socket, or review is off
    Opening --> Opening : call service started on the call socket when a brokered target is open, or calls are off
    Opening --> NoSession : nothing could be opened, exit 1
    Opening --> Closing : stop requested or error while opening
    Opening --> Ready : session.json written, READY printed
    Ready --> Ready : tool calls and list_targets, DOWN and UP from the health check
    Ready --> Closing : SIGINT, SIGTERM, SIGHUP, output closed or an error
    Ready --> Ready : the follower renames audit.log over 5 MiB and starts a new one
    Closing --> Closed : call service closed, follower stopped, review service, masters and proxies closed, session.json and sockets removed
    Closed --> [*]
    Ready --> Stale : start killed with SIGKILL or the machine stops
    Stale --> Stale : the MCP tools see no live session
    Stale --> Preparing : next start clears session.json, reaps proxies, closes sockets
```

## 8. A brokered call

A brokered kind is decided and carried out inside `ksproxy start`, which holds its credential in memory. `ksproxy mcp` checks the shape of the call and forwards it over the private call socket `call-sock`. The fixed texts of every failure are `CALL_FAILED` in `src/broker.js`.

### 8.1 The mcp side

This diagram shows what `ksproxy mcp` does with the call of a brokered kind.

```mermaid
sequenceDiagram
    participant Agent
    participant Mcp
    participant Start
    Note over Mcp: comes from 1.1, the tool of a brokered kind or mcp_call for a tool of the session, arguments checked and the target found in session.json
    Mcp->>Mcp: a refusal of the arguments or an unknown target is answered and audited by mcp, as for every kind
    Mcp->>Mcp: callSocketOrNull, a socket path that cannot be used answers the session did not answer, audited by mcp
    Note over Mcp: a call that start has read is audited by start only, a call it never had by mcp, see the alt below
    Mcp->>Start: askCall over call-sock, one JSON line with kind, name, input and timeoutSeconds, origin with from and client only when the call came over the network, and ackWaitMs, how long it waits, when session.json says callGo, at most 256 KiB
    Note over Start: continues in 8.2, the handler inside start
    Start-->>Mcp: ACK_LINE first when the request has ackWaitMs, and the call runs only on the GO_LINE that askCall sends back while it still waits, then one JSON line with text and isError, at most 4 times the visible limit of the target, 1 MiB by default, then the connection ends
    Note over Mcp: askCall reads at most MAX_ANSWER_BYTES, 16 MiB, the line of the largest limit, counting the bytes of each chunk once
    alt askCall marked it notSent: too large to send, the socket could not be reached, or, with callGo, no GO was sent, so start never runs the call
        Mcp->>Mcp: audit the refusal with its short text, call not sent or session did not answer
        Mcp-->>Agent: REFUSED with the word and the name and that text of CALL_FAILED, isError true
    else an error after the connection opened, closed without an answer, too large, unreadable, or the time limit plus 75 s passed
        Mcp-->>Agent: REFUSED with the word and the name and one fixed text of CALL_FAILED, isError true, audited by start when it read the call
    else an answer
        Mcp-->>Agent: the text and isError as start gave them, see 1.4
    end
```

### 8.2 The handler inside start

This diagram shows how start finds the target in its own memory and decides the call.

```mermaid
flowchart TD
    Y1["comes from: 8.1, a request on call-sock"] --> C1["startCallServer: at most 64 connections at once, one JSON line of at most 256 KiB within 5 s of connecting, else the connection is dropped"]
    C1 --> C2{"validCall: an object with a string kind and name, an input, and timeoutSeconds an integer from 1 to 600?"}
    C2 -->|"no"| R1["REFUSED: the call could not be read, not audited"]
    C2 -->|"yes"| C3["answerCall: kindByKey of the kind"]
    C3 --> C4{"a brokered kind?"}
    C4 -->|"no"| R2["REFUSED: this target is not open in the session, not audited"]
    C4 -->|"yes"| C4b{"auditedDetailOf of the call, inside a try: it threw?"}
    C4b -->|"yes"| R5
    C4b -->|"no"| C5{"in calls, the targets this run opened, by kind and name? session.json is never read"}
    C5 -->|"no"| R3["REFUSE: target not open"]
    C5 -->|"yes"| C6{"detailProblem: the call has the type the tool takes?"}
    C6 -->|"no"| R4["REFUSE: invalid arguments"]
    C6 -->|"yes"| C7["decide of the kind with the target as recorded in memory"]
    C7 -->|"throws"| R5["REFUSE: call failed, the audit entry has null for the call when auditedDetailOf threw"]
    C7 --> C8["reviewStep with the review service of this process: the same route, cache, budget and checks on the words"]
    C8 -->|"refused by the rules or the reviewer"| R6["REFUSE: the short reason of the decision or of the reviewer"]
    C8 -->|"allowed"| C9{"the session stopped meanwhile, the signal of the server is aborted?"}
    C9 -->|"yes"| R7["REFUSE: session stopped, reason the session stopped before the call ran, perform is not called"]
    C9 -->|"no"| Z1["continues in: 8.3, perform and the answer"]
    R3 --> AU["each REFUSE is audited by start with decision refused, reason and short, and no callId: the call never ran, so it has no call_start"]
    R4 --> AU
    R5 --> AU
    R6 --> AU
    R7 --> AU
```

### 8.3 perform and the answer

This diagram shows the run of an allowed brokered call, its limits and its answer.

```mermaid
flowchart TD
    Y2["comes from: 8.2, an allowed decision"] --> P0["hiddenTexts: the secret values of the target and the forms from hiddenForms of the kind,<br/>then the read limit, readLimit of visibleLimit of the target in memory and the hidden texts.<br/>A throw of either is call failed, with no callId, and nothing has run"]
    P0 --> PS["auditStart: a new callId on the entry of the call, then the call_start entry with decision allowed, rule and review.<br/>Every entry that ends the call from here on, allowed or REFUSE, carries that callId"]
    PS --> P1["performWithin: perform of the kind with env, the target's secrets, timeoutMs, maxBytes the read limit,<br/>a signal, the input, and opened: the opened entry with the extras of open"]
    P1 --> P2{"what settles first?"}
    P2 -->|"perform"| P3{"it threw?"}
    P3 -->|"yes"| R1["REFUSE: call failed, audited, nothing of the error is kept"]
    P2 -->|"the time limit"| P4["abort the signal, wait at most 1 s more"]
    P4 -->|"perform settles"| P3
    P4 -->|"still busy"| P5["timed out, no output"]
    P2 -->|"the session stops"| P6["abort the signal, REFUSE: session stopped, audited, the agent already got the session did not answer"]
    P3 -->|"no"| P7{"validResult: exitCode an integer or null, stdout and stderr strings?"}
    P7 -->|"no"| R1
    P7 -->|"yes"| P9["audit: the callId, decision allowed, rule, review, exitCode, timedOut, spawnError null, durationMs, stdoutBytes and stderrBytes before the cut"]
    P5 --> P9
    P9 --> P8["fitStreams with fitOf, not counted, ended unless timed out, cutOff or truncated, stderr ended when ownStderr: fitBrokered on each stream: hide every secret value and form,<br/>a stream that did not end on its own or reached the read limit loses its last cutRoom bytes, every count before scrubOutput, at most the visible limit shown. See fitBrokered in the src/tools.js section"]
    P8 -->|"the hiding or the scrub throws"| PF["outputFailed: exit code N or timed out, then the output could not be shown, isError true, the call is audited already"]
    P8 --> P10["streamsText: a stream that shows its first visible bytes has the line NAME cut at the visible limit: the rest was left out,<br/>a shorter one that lost its end the line NAME cut: the stream did not end on its own, so its end was left out, no end part, then the hint of the kind when one was cut"]
    P10 --> P11["isError when timed out or the exit code is not 0"]
    P11 --> P12["answerWithin: while the JSON line passes answerLimit, 4 times the visible limit, keep half as much of each stream,<br/>so the agent is told the call ran, then answerLine writes one line and the connection ends"]
```

# PART 2: Module by module

## bin/ksproxy.js

The executable that npm puts on PATH: it hands the arguments to `runCli` and exports nothing. Its first line runs Node with `--disable-sigusr1` (through `env -S`), so Node never opens its inspector on `SIGUSR1`, not even in the first milliseconds of the process, before any code of ksproxy runs; a process of the same user could otherwise read the credentials that `ksproxy start` holds, or call past the rules. The MCP config that `start` prints runs node with the same flag, as the agent does not read the first line. Before it loads any other module the bin also adds an empty listener for `SIGUSR1`, a second guard for a run without the flag (`node bin/ksproxy.js`), where a signal after that point no longer opens the inspector. With the flag, a signal that comes before the listener ends the process, which is the default action of the signal. This covers every command, `start` and `mcp` included. The environment of the process stays readable by the same user; see "What is not in scope" in SECURITY.md.

```mermaid
flowchart TD
    BA["the first line: env -S node with disable-sigusr1, the signal never opens the inspector"] --> B0["bin/ksproxy.js with arguments"]
    B0 --> B1["process.on SIGUSR1 with an empty listener, before any import: a second guard, and the signal no longer ends the process"]
    B1 --> B2["import src/cli.js, then runCli with process.argv from its third element"]
    B2 --> B3["main runs the command: runCli sets process.exitCode to its code, or on a thrown error prints ksproxy: MESSAGE on stderr and sets exit code 1"]
```

## src/agent-md.js

Builds the text of AGENT.md (`agentMdText`, with its section on cut output, `cutSection`) and the MCP config block (`mcpConfig`) that `start` writes into the session folder. The notes of each kind of target, its line in the Tools list and its hint for a cut call (`cutHint`) are given by the kind itself, drawn in the kind sections; this file names no kind and walks the list. It reads the list when it is called.

### mcpConfig

This diagram shows the MCP config block, for the default and for a project.

```mermaid
flowchart TD
    C1["mcpConfig of nodePath, binPath and project, null by default"] --> C4{"project is null?"}
    C4 -->|"yes"| C2["mcpServers, entry ksproxy: command nodePath, args NODE_FLAGS, binPath and mcp, as before projects"]
    C4 -->|"no"| C5["mcpServers, entry ksproxy: command nodePath, args NODE_FLAGS, binPath, mcp, --project and NAME:<br/>the MCP server of the agent then reads the session of that project only"]
    C2 --> C3["NODE_FLAGS is the disable-sigusr1 flag of the shebang: the agent runs node itself, so the shebang is not read.<br/>start prints the claude mcp add line from these args, so it has the same flag and the same project"]
    C5 --> C3
```

### agentMdText

This diagram shows how the text of AGENT.md is put together.

```mermaid
flowchart TD
    A1["agentMdText of the session"] --> T1{"the session has a project field?"}
    T1 -->|"no"| T2["the title line: ksproxy session, as before projects"]
    T1 -->|"yes"| T3["the title line: ksproxy session: project NAME"]
    T2 --> A2["for each session target, in order: agentSection of the kind with that key"]
    T3 --> A2
    A2 --> L1{"outputLine: outputKiB of the target is DEFAULT_OUTPUT_KIB, 256?"}
    L1 -->|"yes"| L2["nothing more"]
    L1 -->|"no"| L3["one more line under the section: Output is cut at N KiB per stream for this target."]
    L2 --> A3{"for each kind in list order: not brokered, or brokered with a target in the session?"}
    L3 --> A3
    A3 -->|"yes"| A4["its toolBullet in the Tools list, after the fixed list_targets line"]
    A3 -->|"no"| A5["no line: the agent is not told of a tool it cannot use"]
    A4 --> J1
    A5 --> J1
    J1["join: title, tools list, open targets, cutSection, off limits, the intro and the off limits text are fixed sentences"]
```

### cutSection

This diagram shows the section When output is cut, which every AGENT.md has.

```mermaid
flowchart TD
    K1["cutSection of the session"] --> K2["fixed lines: each stream is cut at DEFAULT_OUTPUT_KIB, 256 KiB, or the limit its target names,<br/>and the answer says so right after the exit code. On ssh, kubernetes and local the line says how much it shows,<br/>and the answer also shows the last END_PART_KIB, 16 KiB, the sizes are close"]
    K2 --> K7["on every other target: the start of the stream up to the limit, no end part, the line cut at 256 KiB: the rest was left out,<br/>and a call that did not end on its own loses its last 1 KiB at least, back to the end of a line, the line says its end was left out,<br/>so make such a call end on its own"]
    K7 --> K8["narrow the call, the hints only suggest and the rules decide"]
    K8 --> K3{"for each kind in list order: it has a cutHint and the session has a target of it?"}
    K3 -->|"no"| K4["nothing for that kind"]
    K3 -->|"yes"| K5["its tool name is added under its hint text, so kinds with the same hint share one line"]
    K4 --> K6["one line under the fixed ones for each hint text, in the order the texts first came: the tool names, then the hint"]
    K5 --> K6
```

## src/allowlist.js

Splits ssh and local commands into tokens, matches tokens against allow rules and decides; a refusal while tokenising is thrown as an `AllowError` that carries the short reason.

### tokenizeSshCommand

```mermaid
flowchart TD
    T1["tokenizeSshCommand of command"] --> T2{"a string?"}
    T2 -->|"no"| R1["REFUSE: invalid command"]
    T2 -->|"yes"| T3{"over 4096 bytes?"}
    T3 -->|"yes"| R2["REFUSE: command too long"]
    T3 -->|"no"| T4["split on runs of spaces and tabs, drop empty pieces"]
    T4 --> T5{"no tokens?"}
    T5 -->|"yes"| R3["REFUSE: empty command"]
    T5 -->|"no"| T6["each token in order"]
    T6 --> T7{"only letters, digits, underscore, at, percent, plus,<br/>equals, colon, comma, dot, slash and dash?"}
    T7 -->|"no"| R4["REFUSE: character C not allowed,<br/>C is written by describeChar: the first bad character in quotes, or U+XXXX for a control or non-ASCII one"]
    T7 -->|"yes"| T8{"first token starts with a dash?"}
    T8 -->|"yes"| R5["REFUSE: starts with '-'"]
    T8 -->|"no"| T9["OK: the tokens"]
```

### checkRawSshCommand, for allow any on ssh

```mermaid
flowchart TD
    W1["checkRawSshCommand of command"] --> W2{"a string?"}
    W2 -->|"no"| R1["REFUSE: invalid command"]
    W2 -->|"yes"| W3{"over 4096 bytes?"}
    W3 -->|"yes"| R2["REFUSE: command too long"]
    W3 -->|"no"| W4{"empty after trimming?"}
    W4 -->|"yes"| R3["REFUSE: empty command"]
    W4 -->|"no"| W5{"contains NUL?"}
    W5 -->|"yes"| R4["REFUSE: control character"]
    W5 -->|"no"| W6{"a control character other than tab:<br/>U+0001 to U+0008, U+000A to U+001F, U+007F to U+009F?"}
    W6 -->|"yes"| R4
    W6 -->|"no"| W7{"starts with a dash after leading whitespace?"}
    W7 -->|"yes"| R5["REFUSE: starts with '-'"]
    W7 -->|"no"| W8["OK: the command exactly as written"]
```

### Short reasons in the log

`tokenizeSshCommand` and `checkRawSshCommand` refuse by throwing an `AllowError` that carries a long reason for the agent and a short one for the log line.

| Short text | Given when |
|---|---|
| `invalid command` | the command is not a string |
| `command too long` | the command is longer than the byte limit |
| `empty command` | the command has no words |
| `starts with "-"` | the first word starts with `-` |
| `control character` | a raw command (allow any) holds a NUL byte or another control character |
| `character <c> not allowed` | a word holds a character outside the plain set; the text names the character |
| `regex rule too slow` | `decide`: no rule matched, and a regex rule ran out of its 100 ms while matching this command |

### The two sorts of rule

A rule is either a word rule or, as a whole, a regex rule: `regex(PATTERN)`. `isRegexRule` is true for a string that, trimmed, starts with `regex(` and ends with `)`; `regexSource` is what lies between them. In a word rule, `*` is one argument that does not start with `-`, `...` is the rest, and the word `\*` (drawn as backslash star) matches only the argument `*`. A regex rule is tried on the arguments joined by single spaces and must match all of it.

```mermaid
flowchart TD
    I1["isRegexRule of rule"] --> I2{"a string?"}
    I2 -->|"no"| I3["false"]
    I2 -->|"yes"| I4{"trimmed, starts with regex and an open bracket and ends with a close bracket?"}
    I4 -->|"yes"| I5["true"]
    I4 -->|"no"| I3
    S1["regexSource of rule"] --> S2["the trimmed rule without regex( at the start and the last close bracket"]
    C1["compileRegexRule of rule"] --> C2["compile the source on its own, with no flags"]
    C2 --> C3{"throws?"}
    C3 -->|"yes"| C4["the error goes to the caller"]
    C3 -->|"no"| C5["compile ^(?: then the source then )$, with no flags"]
    C5 --> C6["the pattern, or the error of that compile"]
```

Compiling the source on its own first means a pattern such as `a)|(b` cannot close the wrapping group and match only part of the command.

### validateRule

```mermaid
flowchart TD
    V1["validateRule of rule, used by the inventory"] --> V2{"a string?"}
    V2 -->|"no"| VE0["ERROR: rule must be a string"]
    V2 -->|"yes"| V3{"trimmed, starts with regex and an open bracket?"}
    V3 -->|"yes"| V4{"ends with a close bracket?"}
    V4 -->|"no"| VE1["ERROR: regex(...) must be the whole rule"]
    V3 -->|"no"| V5{"holds regex and an open bracket anywhere?"}
    V5 -->|"yes"| VE1
    V5 -->|"no"| W1["a word rule: see validateRule, word rules"]
    V4 -->|"yes"| V6{"regexSource is only whitespace?"}
    V6 -->|"yes"| VE2["ERROR: regex pattern is empty"]
    V6 -->|"no"| V7["compileRegexRule"]
    V7 --> V8{"throws?"}
    V8 -->|"yes"| VE3["ERROR: regex does not compile: the engine message"]
    V8 -->|"no"| V9["OK: a regex rule"]
```

### validateRule, word rules

```mermaid
flowchart TD
    W1["a word rule"] --> W2["ruleTokens: trim, split on whitespace, drop empty pieces"]
    W2 --> W3{"no tokens?"}
    W3 -->|"yes"| WE1["ERROR: rule is empty"]
    W3 -->|"no"| W4{"three dots present but not last?"}
    W4 -->|"yes"| WE2["ERROR: three dots only allowed as the last token"]
    W4 -->|"no"| W5["OK: a word rule"]
```

### matchRuleDetail and matchRule

`matchWords` is the part after the split, where a star is one word. The SQL kinds split their rules their own way and match them with their own `matchSqlWords`, where a star is one value.

```mermaid
flowchart TD
    M1["matchRuleDetail of args and rule"] --> M0{"isRegexRule?"}
    M0 -->|"yes"| MR["matchRegexRule: see its diagram"]
    M0 -->|"no"| M2["matchWords of args and ruleTokens of the rule"]
    M2 --> M3{"last token is three dots?"}
    M3 -->|"yes"| M4["open rule: fixed tokens are all but the last"]
    M3 -->|"no"| M5["closed rule: fixed tokens are all tokens"]
    M4 --> M6{"fewer args than fixed tokens?"}
    M5 --> M7{"arg count differs from the fixed count?"}
    M6 -->|"yes"| N1["no match: null"]
    M7 -->|"yes"| N1
    M6 -->|"no"| M8["each fixed token in order: see matchRuleDetail, one word"]
    M7 -->|"no"| M8
    X1["matchRule"] --> X2["true when matchRuleDetail is not null"]
```

### matchRuleDetail, one word

```mermaid
flowchart TD
    M8["next position among the fixed tokens"] --> M9{"fixed token is a star?"}
    M9 -->|"yes"| M10{"arg starts with a dash?"}
    M10 -->|"yes"| N1["no match: null"]
    M10 -->|"no"| M11["record the arg in star"]
    M9 -->|"no"| L1{"fixed token is backslash star?"}
    L1 -->|"yes"| L2{"arg is a star?"}
    L2 -->|"no"| N1
    L2 -->|"yes"| M13{"more fixed tokens?"}
    L1 -->|"no"| M12{"arg equals the token?"}
    M12 -->|"no"| N1
    M12 -->|"yes"| M13
    M11 --> M13
    M13 -->|"yes"| M8
    M13 -->|"no"| M14["OK: star list, and rest is the remaining args when open, else empty"]
```

### matchRegexRule

```mermaid
flowchart TD
    G1["matchRegexRule of args and rule"] --> G2["joined: the args joined by single spaces"]
    G2 --> G3{"joined longer than 1000 characters?"}
    G3 -->|"yes"| N1["no match: null"]
    G3 -->|"no"| G4["compileRegexRule"]
    G4 --> G5{"throws, as for a rule an edited session brought in?"}
    G5 -->|"yes"| N1
    G5 -->|"no"| G6["testWithin: the pattern on joined, from start to end"]
    G6 -->|"no match"| N1
    G6 -->|"a match"| G7["OK: star and rest empty, regex true"]
    T1["testWithin of pattern, text and rule"] --> T2["put the pattern and the text in matchContext, made once, empty otherwise"]
    T2 --> T3["run matchScript, re.test of text, made once, with a time limit of 100 ms, MATCH_TIME_MS"]
    T3 --> T4{"it threw, the time ran out?"}
    T4 -->|"yes"| T5["false: no match, fail closed. The rule is added to slowRules when decide is matching"]
    T4 -->|"no"| T6["what re.test gave"]
    T5 --> T7["matchContext emptied again"]
    T6 --> T7
```

A slow pattern can take seconds or hours on a text of 1000 characters. The time limit makes that impossible: the match is stopped after 100 ms, the rule does not match, and the process that decides goes on.

### ruleWarning and allowWarnings

Advice only: a warning never refuses a rule, and the scanner never throws, whatever the text.

```mermaid
flowchart TD
    U1["ruleWarning of rule"] --> U2{"isRegexRule?"}
    U2 -->|"no"| U3["null"]
    U2 -->|"yes"| U4{"slowPattern of regexSource?"}
    U4 -->|"no"| U6{"compiles: the source compiles as a pattern?"}
    U6 -->|"no"| U3
    U6 -->|"yes"| U7{"adjacentRepeats of the source?"}
    U7 -->|"no"| U3
    U7 -->|"yes"| U5
    U4 -->|"yes"| U5["this pattern can be very slow on some inputs"]
    A1["allowWarnings of allow"] --> A2{"allow a list?"}
    A2 -->|"no, any"| A3["no warnings"]
    A2 -->|"yes"| A4["for each rule at index N with a ruleWarning: allow[N]: the warning"]
    R1["repeatAt of source and position"] --> R2{"star, plus or question mark there?"}
    R2 -->|"yes"| R3["1"]
    R2 -->|"no"| R4{"an open brace, digits, an optional comma and digits, a close brace?"}
    R4 -->|"yes"| R5["its length"]
    R4 -->|"no"| R6["0, no repeat"]
```

`start` and `check` print these lines: see `src/start.js` and `src/cli.js`.

### adjacentRepeats

Two atoms in a row, each repeated without an upper bound, that can match the same character, such as `.*.*`, `\S*\S*` or `.*\S*`, make the matcher try every way of sharing the text between them. The check is simple on purpose: the time limit of `testWithin` is the real guard.

```mermaid
flowchart TD
    J1["adjacentRepeats of source"] --> J2["patternItems of source"]
    J2 --> J3{"two items in a row, both with an unbounded repeat, star, plus or a brace with a lower bound only?"}
    J3 -->|"no"| J4["false"]
    J3 -->|"yes"| J5{"overlap of the two atoms?"}
    J5 -->|"yes"| J6["true"]
    J5 -->|"no"| J3
    K1["patternItems of source"] --> K2{"at this place: a group opening with its marker, a close bracket, a bar, a caret, a dollar, or a repeat after a group?"}
    K2 -->|"yes"| K3["null: it ends a run of items, skip it"]
    K2 -->|"no"| K4["an atom: one character, a backslash and the next character, or a class to its close square bracket"]
    K4 --> K5["the repeat after it, if any, and whether it is unbounded"]
    O1["overlap of two atoms"] --> O2["each atom compiled alone, from start to end"]
    O2 --> O3["true when some ASCII character, or e with an accent, or a no-break space, matches both"]
```

### slowPattern, escapes and classes

The scanner keeps a stack of groups, the outermost being the whole pattern. A group is risky when it holds a repeat or an alternative, directly or in a group inside it.

```mermaid
flowchart TD
    P1["slowPattern of source: stack holds one group, not risky"] --> P2{"past the end?"}
    P2 -->|"yes"| P3["false"]
    P2 -->|"no"| P4{"character is a backslash?"}
    P4 -->|"yes"| P5{"followed by a digit 1 to 9, or by k and an angle bracket?"}
    P5 -->|"yes"| P6["true: a backreference"]
    P5 -->|"no"| P7["skip the backslash and the next character"]
    P7 --> P2
    P4 -->|"no"| P8{"an open square bracket?"}
    P8 -->|"yes"| P9["skip to the first close square bracket that is not escaped, and past it"]
    P9 --> P2
    P8 -->|"no"| P10["see slowPattern, groups and repeats"]
```

### slowPattern, groups and repeats

```mermaid
flowchart TD
    P10["the character"] --> Q1{"an open round bracket?"}
    Q1 -->|"yes"| Q2["push a group that is not risky, skip a question mark right after it"]
    Q1 -->|"no"| Q3{"a close round bracket, and a group is open?"}
    Q3 -->|"yes"| Q4["pop the group, repeatAt right after it"]
    Q4 --> Q5{"a repeat follows and the group was risky?"}
    Q5 -->|"yes"| Q6["true: a repeated group that holds a repeat or an alternative"]
    Q5 -->|"no"| Q7["the parent is risky when the group was, or a repeat follows; skip the repeat"]
    Q3 -->|"no"| Q8{"repeatAt here, or a bar?"}
    Q8 -->|"yes"| Q9["the current group is risky; skip the repeat"]
    Q8 -->|"no"| Q10["next character"]
    Q2 --> P2["back to slowPattern, escapes and classes"]
    Q7 --> P2
    Q9 --> P2
    Q10 --> P2
```

### decide and describeAllow

```mermaid
flowchart TD
    D1["decide of args, allow and match, matchRule unless the kind passes its own, the http engine passes matchRequestRule"] --> D2{"allow is any?"}
    D2 -->|"no"| D0["slowRules starts empty, and is null again after the rules are tried, even when match throws"]
    D0 --> D3
    D2 -->|"yes"| A1["ALLOW: rule any"]
    D3{"first rule, in list order, where match is true?"}
    D3 -->|"found"| A2["ALLOW: that rule"]
    D3 -->|"none"| D5{"a regex rule ran out of time while matching, noted in slowRules?"}
    D5 -->|"yes"| R3["REFUSE: regex rule too slow, marked as no rule matched. The reason lists the rules, then: The rule,<br/>the first slow one clipped to 64 characters, took longer than 100 ms on this command, so it was treated as not matching"]
    D5 -->|"no"| D4{"allow is empty?"}
    D4 -->|"yes"| R1["REFUSE: allowlist is empty, marked as no rule matched"]
    D4 -->|"no"| R2["REFUSE: not on allowlist, marked as no rule matched, the reason lists the rules by describeAllow"]
    E1["describeAllow of allow"] --> E2{"allow?"}
    E2 -->|"any"| E3["any command"]
    E2 -->|"empty list"| E4["nothing, empty allowlist"]
    E2 -->|"rules"| E5["the rules joined by a semicolon and a space"]
```

## src/audit.js

Appends, rotates and reads the JSON-lines audit log, and turns each entry into one log line with `formatLogLine` (also exported as `formatAuditLine`). `MAX_LOG_BYTES` is the 5 MiB rotation size and `ROTATED_KEEP` is the number of rotated files kept, 5. A rotated file is named `audit-YYYYMMDD-HHMMSS.log` in UTC, with `-2`, `-3` added when the name is taken. `rotatedLogs` lists those names newest first, `moveToRotated` renames a file to a new rotated name, `pruneRotated` deletes all but the newest 5, `rotateAudit` renames a log over the limit and prunes, and `adoptOldLogs` moves the files of version 0.1.0 out of the session folder. Only a name that matches `audit-` and 8 digits, a dash, 6 digits and `.log` (with an optional `-N`) is ever deleted. Only `ksproxy start` rotates; `ksproxy mcp` only appends. `clip` lives in `src/text.js` and is imported from there.

### Writing, rotating and reading the log

#### appendAudit

This diagram shows how one entry is clipped and appended.

```mermaid
flowchart TD
    W1["appendAudit of file and entry"] --> W2["clipEntry: target 64, command 2000, first 50 args at 500 each,<br/>reason 500, short 120, message 120 characters, using clip"]
    W2 --> W3["ts is now unless the entry has its own, append one JSON line, file mode 0600"]
```

#### rotateAudit

This diagram shows when a log is renamed and how the follower is told.

```mermaid
flowchart TD
    R1["rotateAudit of file, maxBytes default MAX_LOG_BYTES, now, afterRename"] --> R2{"stat works?"}
    R2 -->|"no"| R3["nothing happens, null"]
    R2 -->|"yes"| R4{"size at most maxBytes?"}
    R4 -->|"yes"| R3
    R4 -->|"no"| R5["moveToRotated: rename to audit-YYYYMMDD-HHMMSS.log in the same folder,<br/>the UTC time written by stamp, -2, -3 and so on while the name exists"]
    R5 --> R5a{"rename works?"}
    R5a -->|"no"| R3
    R5a -->|"yes"| R5b["afterRename, the follower reads the rest of the renamed file here, if it throws the prune is skipped and the result is null"]
    R5b --> R6["pruneRotated, then OK: the new path"]
```

#### pruneRotated and adoptOldLogs

This diagram shows how old rotated files are deleted and how the files of an older version are moved.

```mermaid
flowchart TD
    G1["pruneRotated of dir"] --> G2["rotatedLogs: only names matching audit-DIGITS-DIGITS.log, newest first,<br/>sorted by time, then by the number after the dash, a plain name counting as 1"]
    G2 --> G3["delete every file after the newest ROTATED_KEEP, errors ignored,<br/>nothing else in the folder is touched, a missing folder is an empty list"]
    O1["adoptOldLogs of sessionDir and the new log path"] --> O2["audit.log.1 first, then audit.log, each only when it is a regular file"]
    O2 --> O3{"which?"}
    O3 -->|"audit.log and there is no new log yet"| O4["moved to the new log path"]
    O3 -->|"any other"| O5["moved to a rotated name stamped with its modification time"]
    O4 --> O6["pruneRotated, errors ignored throughout"]
    O5 --> O6
```

#### readAuditEntries

This diagram shows how a log file is read back into entries.

```mermaid
flowchart TD
    E1["readAuditEntries of file"] --> E2{"readable?"}
    E2 -->|"no"| E3["empty list"]
    E2 -->|"yes"| E4["each line"]
    E4 --> E5{"blank, not JSON, or not a plain object?"}
    E5 -->|"yes"| E6["skipped"]
    E5 -->|"no"| E7["kept with its raw line"]
```

### Audit entry types and formatLogLine

A `call_start` entry is written just before an allowed call runs (see `auditStart` in the `src/tools.js` section). It has the fields of the call before the run and no outcome, so `formatLogLine` shows it as a call with the status `STARTED` and no duration. `STARTED` has no colour. `ksproxy log` shows it only when the call has no end in the log (`logLines` in the `src/cli.js` section), and `start` never prints it.

#### formatLogLine, a call or a list entry

This diagram shows how the event decides the kind, the target, the status and the detail.

```mermaid
flowchart TD
    F1["formatLogLine of entry, width, color, verbose"] --> F2["event is entry.event, or call when missing"]
    F2 --> F3{"event?"}
    F3 -->|"call or call_start"| C1{"callKind: among the kinds other than the one named by DEFAULT_CALL_KIND, the first in list order whose tool name the entry carries or that namesKind finds by the entry kind field matching its label or key?"}
    C1 -->|"yes"| C2["callKind is that kind, kind column is its label"]
    C1 -->|"no"| C5["callKind is the kind named by DEFAULT_CALL_KIND, ssh, kind column is its label"]
    C2 --> C6["target, status from callStatus for a call, STARTED for a call_start,<br/>duration from formatDuration for a call that was not refused, none for a call_start, detail from callDetail"]
    C5 --> C6
    F3 -->|"list"| L1["kind two dashes, target agent, status LIST, detail list_targets"]
    F3 -->|"a lifecycle event"| Z1["continues in: formatLogLine, a lifecycle entry"]
    F3 -->|"anything else"| N1["OK: null, nothing is shown"]
    C6 --> Z2["continues in: formatLogLine, the line layout and color"]
    L1 --> Z2
```

#### formatLogLine, a lifecycle entry

This diagram shows how a lifecycle event gets its status, kind, target and detail.

```mermaid
flowchart TD
    Y0["comes from: formatLogLine, a lifecycle event"] --> Y1["status: target_opening OPENING, target_up UP, target_skipped SKIPPED,<br/>target_warn WARN, target_review REVIEW, target_down DOWN, target_recovered UP,<br/>session_start READY, session_closing CLOSING, session_end CLOSED,<br/>doctor_ok OK, doctor_fail FAIL: the lines of ksproxy doctor, never written to a log"]
    Y1 --> Y2{"event starts with session_?"}
    Y2 -->|"yes"| Y3["kind two dashes, target session"]
    Y2 -->|"no"| Y4["lifecycleKind: the label of the first kind in list order that namesKind finds by the entry kind field alone, a tool field plays no part, else two dashes,<br/>target from the entry"]
    Y3 --> Y5["detail is the message, sanitized"]
    Y4 --> Y5
    Y5 --> Z2["continues in: formatLogLine, the line layout and color"]
```

#### formatLogLine, the line layout and color

This diagram shows how the columns are padded, the line is clipped and the status is colored.

```mermaid
flowchart TD
    X0["comes from: formatLogLine, a call, call_start, list or lifecycle entry"] --> J0{"the entry has a from that is a string?"}
    J0 -->|"yes"| J0a["detail is from, a space, the address sanitized and clipped to 64 characters, then two spaces and the detail when it is not empty"]
    J0 -->|"no"| J1
    J0a --> J1["clock of ts, then pad fills each column with spaces: kind to 4, target sanitized and clipped to 10 and padded to 10,<br/>status to 8, duration to 6, then the detail, one space apart"]
    J1 --> J2{"width an integer of at least 2?"}
    J2 -->|"yes"| J3["trim the end, clip to width"]
    J2 -->|"no"| J4["trim the end, clip to 240"]
    J3 --> J5{"color?"}
    J4 --> J5
    J5 -->|"no"| O1["OK: the plain line"]
    J5 -->|"yes"| J6{"statusColor of the status gives a color, and the status stands intact at column 25?"}
    J6 -->|"no"| O1
    J6 -->|"yes"| O2["OK: status wrapped in an ANSI color: green ok OK UP READY REVIEW,<br/>yellow exit N TIMEOUT ERROR WARN SKIPPED, red DENIED DOWN FAIL"]
```

### callStatus and callDetail

#### callStatus

This diagram shows how the status column of a call line is chosen.

```mermaid
flowchart TD
    S1["callStatus"] --> S2{"decision refused?"}
    S2 -->|"yes"| S3["DENIED"]
    S2 -->|"no"| S4{"spawnError set and not null?"}
    S4 -->|"yes"| S5["ERROR"]
    S4 -->|"no"| S6{"timedOut?"}
    S6 -->|"yes"| S7["TIMEOUT"]
    S6 -->|"no"| S8{"exitCode is 0?"}
    S8 -->|"yes"| S9["ok"]
    S8 -->|"no"| S10["exit and the code sanitized, a question mark when missing, clipped to 12"]
```

#### callDetail

This diagram shows how the detail text of a call line is built.

```mermaid
flowchart TD
    D1["callDetail"] --> D2["raw is the field named by detailKey of callKind, args for kubectl, else command"]
    D2 --> D3{"raw?"}
    D3 -->|"array"| D4["joined with spaces"]
    D3 -->|"string"| D5["as is"]
    D3 -->|"missing"| D6["empty"]
    D3 -->|"an object, and the tool of the kind has detailText"| D16["detailText of it: for http METHOD PATH, then +body when a body was sent, or (invalid)"]
    D16 --> D8
    D3 -->|"anything else"| D7["(invalid)"]
    D4 --> D8["sanitizeForTerminal"]
    D5 --> D8
    D6 --> D8
    D7 --> D8
    D8 --> D9{"refused?"}
    D9 -->|"yes"| D10{"short, else reason clipped to 60, present?"}
    D10 -->|"no"| D11["the text"]
    D10 -->|"yes"| D12["reason sanitized, clipped to 120, in square brackets,<br/>after the text and two spaces, or alone when the text is empty"]
    D9 -->|"no"| D13["parts: when verbose the rule,<br/>then model and its reason when the entry has a review object, sanitized and clipped to 120,<br/>then when verbose out NB and err NB"]
    D13 --> D14{"any part?"}
    D14 -->|"no"| D11
    D14 -->|"yes"| D15["text, two spaces, then the parts in parentheses"]
```

### Small helpers

```mermaid
flowchart TD
    K1["clock of ts"] --> K2{"a valid date?"}
    K2 -->|"no"| K3["--:--:--"]
    K2 -->|"yes"| K4["local HH:MM:SS"]
    T1["sanitizeForTerminal of text"] --> T2["control, bidirectional, zero-width, line and paragraph separator characters<br/>and the byte order mark become a backslash, u and four hex digits"]
    U1["formatDuration of ms"] --> U2{"a finite number of at least 0?"}
    U2 -->|"no"| U3["empty"]
    U2 -->|"yes"| U4{"under 60000?"}
    U4 -->|"yes"| U5["seconds with one decimal and s, like 0.4s"]
    U4 -->|"no"| U6["minutes, m, two-digit seconds, s, like 1m05s"]
    G1["logOptionsFor of stream and env"] --> G2{"stream is a TTY?"}
    G2 -->|"no"| G3["width 240, no color"]
    G2 -->|"yes"| G4["width: columns when a positive integer, else 120.<br/>color: NO_COLOR unset and TERM not dumb"]
```

### formatSaidLine

This diagram shows the line a kind says about one of its targets through `ctx.say` of its `open`, in `start` and in `ksproxy doctor`. It is never an audit entry.

```mermaid
flowchart TD
    S1["formatSaidLine of ts, kind label, target name and text"] --> S2["clock of ts, the label padded to 4, the name cleaned by sanitizeForTerminal, clipped and padded to 10"]
    S2 --> S3["the status column of 8 and the duration column of 6, both empty, so the text stands where a detail stands"]
    S3 --> S4["the text, any value made a text, cleaned by sanitizeForTerminal: a newline or an escape character becomes a backslash, u and four hex digits, so it stays one line"]
    S4 --> S5["joined by spaces, the spaces at the end dropped"]
    S5 --> S6["never clipped to the width of the terminal and never coloured"]
```

## src/broker.js

The call socket of the brokered kinds: `startCallServer` listens inside `ksproxy start` and hands each request to its handler, `askCall` is the client `ksproxy mcp` uses, and `callSocketOpen` says whether the socket accepts a connection. `MAX_CALL_BYTES` (256 KiB) caps a request line, `MAX_ANSWER_BYTES` (16 MiB, 4 times the largest output limit of one stream, 4 MiB) an answer line, and `MAX_CONNECTIONS` (64) the connections open at once, so that a local process cannot open connections without end. `ACK_LINE` is the line the server writes as soon as it has read a call that asks for it with `ackWaitMs`, and `GO_LINE` the line the client answers with while it still waits: the server runs such a call only on `GO_LINE`, so exactly one side audits it, the session once it read GO, the client when it sent none. `GO_MARGIN_MS` (5 s) is how much longer than the client the server waits for it, `MAX_ACK_WAIT_MS` (700 s) the longest wait a client may ask for, and `STOP_GO_WAIT_MS` (200 ms) how long a stop waits for a GO already sent, before one more turn of the loop. The server closes a connection itself once its answer is sent, so a client that keeps its side open cannot hold a place. Every failure ends in one of the fixed texts of `CALL_FAILED`, made into an answer by `callRefusal`. The file imports only `src/text.js` and no kind.

| Key of CALL_FAILED | Text |
| --- | --- |
| noAnswer | `the session did not answer` |
| timedOut | `the session did not answer in time` |
| unsendable | `the call could not be sent` |
| replyTooLarge | `the answer is too large` |
| badReply | `the answer could not be read` |
| badRequest | `the call could not be read` |
| failed | `the call failed inside the session` |
| notOpen | `this target is not open in the session` |

### callRefusal and callSocketOpen

```mermaid
flowchart TD
    R1["callRefusal of why, word, name"] --> R2{"a word given?"}
    R2 -->|"yes"| R3["OK: text REFUSED, then the word and the name clipped to 64 in brackets, a colon and why, isError true"]
    R2 -->|"no"| R4["OK: text REFUSED, a colon and why, isError true"]
    O1["callSocketOpen of socket"] --> O2{"connect succeeds?"}
    O2 -->|"yes"| O3["close the connection at once, true"]
    O2 -->|"no, an error"| O4["false"]
```

### startCallServer, listening and closing

This diagram shows how the server starts listening, and what close does.

```mermaid
flowchart TD
    S1["startCallServer of socket, handle, requestTimeoutMs, 5000 ms by default, and goMarginMs, GO_MARGIN_MS by default"] --> S2["remove a stale socket file, listen on the socket"]
    S2 --> S3{"listen fails?"}
    S3 -->|"yes"| S4["FAIL: the start promise rejects with that error"]
    S3 -->|"no"| S5{"chmod 0600 of the socket fails?"}
    S5 -->|"yes"| S6["FAIL: stop listening, then the start promise rejects with the chmod error"]
    S5 -->|"no"| S7["OK: close, continues in: startCallServer, one request"]
    S2 --> S8["maxConnections of the server is MAX_CONNECTIONS, 64: Node closes a connection over that number at once"]
    C1["close"] --> C2["abort the signal every handler got, stop listening at once: no new connection"]
    C2 --> C4{"a call acknowledged and waiting for its GO?"}
    C4 -->|"yes"| C5["wait until none waits, or STOP_GO_WAIT_MS, 200 ms, and one more turn: a GO read runs its call with the aborted signal"]
    C4 -->|"no"| C6["drop every connection without waiting for a handler"]
    C5 --> C6
    C6 --> C3["once every connection is closed, remove the socket file"]
```

### startCallServer, one request

This diagram shows how one request is read, handed over and answered.

```mermaid
flowchart TD
    Y1["comes from: startCallServer, listening and closing, a client connects"] --> Q1{"the line up to the first newline, or the buffer without one, over 256 KiB?"}
    Q1 -->|"yes"| Q2["drop the connection, no answer"]
    Q1 -->|"no"| Q3{"a newline yet?"}
    Q3 -->|"no, and requestTimeoutMs since the connection opened, however many bytes came"| Q2
    Q3 -->|"yes"| Q4["settle: ignore later bytes, clear the deadline timer, connection errors ignored. A close clears it too"]
    Q4 --> Q18{"ackWaitOf: a call by validCall with a positive number ackWaitMs, at most MAX_ACK_WAIT_MS, which the handler never sees?"}
    Q18 -->|"yes"| Q16{"no stop begun, then write ACK_LINE, then the next line within the wait and goMarginMs, and one more turn: exactly GO_LINE?"}
    Q16 -->|"no: a stop begun, no GO, another line, the caller left, or a stop with no GO within STOP_GO_WAIT_MS and one more turn. A caller that sent no GO audits it as not sent"| Q17["drop the connection, the call is never run"]
    Q16 -->|"yes"| Q5
    Q18 -->|"no, an older ksproxy mcp, or a line that is not a call"| Q5{"JSON, and validCall: an object, not an array, with a string kind and name, an input, timeoutSeconds an integer from 1 to 600? An origin field is neither required nor checked here"}
    Q5 -->|"no"| Q6["REFUSED: the call could not be read"]
    Q5 -->|"yes"| Q7["handle with kind, name, input and timeoutSeconds, and origin as it came when the request has the field, whatever it holds, nothing else of the request, and the signal of the server"]
    Q7 -->|"throws or rejects"| Q8["null"]
    Q7 --> Q9["answerLine of the answer"]
    Q8 --> Q9
    Q6 --> Q9
    Q9 --> Q10{"validAnswer: an object with a string text and a boolean isError?"}
    Q10 -->|"no"| Q11["REFUSED: the call failed inside the session"]
    Q10 -->|"yes"| Q12{"answerBytes: the line with only text and isError, and the newline, over MAX_ANSWER_BYTES, 16 MiB?"}
    Q12 -->|"yes"| Q13["REFUSED: the answer is too large, only for a handler other than answerCall, which keeps its answers within answerLimit"]
    Q12 -->|"no"| Q14["that line"]
    Q11 --> Q15["sendAndClose: write the one line and end the connection, a client that left is not an error"]
    Q13 --> Q15
    Q14 --> Q15
```

### sendAndClose

This diagram shows why a client that has had its answer never keeps a place among the 64. A client that has sent its line and waits for a long call keeps its place, as that is real work.

```mermaid
flowchart TD
    W1["sendAndClose of the connection, the line, requestTimeoutMs"] --> W2["start a timer of requestTimeoutMs, cleared when the connection closes"]
    W2 --> W3["write the line and end the server side"]
    W3 --> W4{"first of: the line is sent, the timer fires"}
    W4 -->|"the line is sent"| W5["destroy the connection at once, without waiting for the client to close its side"]
    W4 -->|"the timer fires, a client that does not read"| W6["destroy the connection"]
    W5 --> W7["the place among the 64 is free again"]
    W6 --> W7
```

### askCall

```mermaid
flowchart TD
    A1["askCall of socket, request, timeoutMs, word, and acks, true when session.json says callGo: then the request carries ackWaitMs, its time limit"] --> A2{"the request can be written as one JSON line of at most 256 KiB?"}
    A2 -->|"no"| A3["the call could not be sent, without connecting, marked notSent with the short call not sent"]
    A2 -->|"yes"| A4["connect, send the line once connected. With acks, a whole ACK_LINE first, read within timeoutMs by this process clock, is answered with GO_LINE and sets owned. Read later, by a caller that was frozen, it gets no GO and the session did not answer in time. A reply without it, from an older session, sets owned too"]
    A4 --> A5{"first of: an error, more than MAX_ANSWER_BYTES, 16 MiB, plus the length of ACK_LINE with acks, timeoutMs, the connection closes"}
    A5 -->|"an error"| A6["the session did not answer"]
    A5 -->|"timeoutMs"| A8["the session did not answer in time: the caller finishes and closes, so it never sends GO after its limit"]
    A5 -->|"too large"| A7["the answer is too large"]
    A5 -->|"closes"| A9{"anything left once a leading ACK_LINE is taken off?"}
    A9 -->|"no"| A6
    A9 -->|"yes"| A10{"readAnswer: JSON with a string text and a boolean isError?"}
    A10 -->|"yes"| A11["OK: that text and isError"]
    A10 -->|"no"| A12["the answer could not be read"]
    A6 --> A14{"failed: not connected yet, or acks and not owned?"}
    A8 --> A14
    A14 -->|"yes"| A15["marked notSent with the short session did not answer: the session never runs a call without GO, so the caller audits it"]
    A14 -->|"no"| A13
    A3 --> A13["each failure: callRefusal of the text with the word and the request name, isError true, the connection destroyed. notSentRefusal adds notSent, the reason and the short text"]
    A15 --> A13
    A7 --> A13
    A12 --> A13
```

With `acks` (a session whose `session.json` says `callGo`), the request carries `ackWaitMs`, the caller's time limit. The session writes `ACK_LINE` as soon as it has read a call (only a valid call, and none once a stop has begun) and waits for the next line; the caller answers `GO_LINE` only while it still waits, by its own clock, and the session runs the call only on that line. So exactly one side decides and audits, with no clock compared between them: the session once it read GO, the caller (as `notSent`) when it sent none, as at its time limit it finishes and closes before it could send one. The session waits `GO_MARGIN_MS` longer than the caller and then one more turn of the loop, so a GO the caller sent is never missed by a session that was stopped for a while; at a stop it waits up to `STOP_GO_WAIT_MS`, and then one more turn of the loop, for a GO already sent, runs that call with the stopped signal, and its handler audits it. Left: a crash of `start` during a call leaves only the `call_start` entry of that call, since the handler writes the end entry once the call ends, and `ksproxy log` shows it as `STARTED`; a `ksproxy mcp` killed between sending its call and its GO leaves a call that is never run and not audited; and at a stop, a GO that reaches `start` more than `STOP_GO_WAIT_MS` after the stop began leaves a call that is neither run nor audited. A request without `ackWaitMs` (an older `ksproxy mcp`) gets the answer line alone, as before. That covers a call over `MAX_CONNECTIONS` that the server drops unread, a call still queued when `start` stops, and a `start` that is suspended. A session without `callGo` (an older `start`) sends no acknowledgement; then only a failure before the connection opened is marked, so that no call is audited twice. `askCall` adds the size in bytes of each chunk as it comes. The connection decodes UTF-8 into whole characters, so the sum is the size of the text, and no chunk is counted twice: an answer of 16 MiB costs one pass over its bytes, not one pass per chunk. At most `MAX_ANSWER_BYTES`, the acknowledgement and one chunk are held.

## src/checks.js

The checks that every kind of target shares when `src/inventory.js` validates an inventory. `InventoryError` is thrown with a message that names the entry and field (`src/inventory.js` re-exports it). `HOST_RE` is the pattern a host must match (`src/kinds/ssh/master.js` imports it) and `NAME_RE` the pattern of a target or reviewer name. The small helpers are `isObject`, `checkKeys` (unknown keys), `checkPort` (range and use across the file), `checkHost`, `absolutePath` (a leading tilde is expanded, the result must be absolute) and `checkInteger` (a default when absent, else a range). `entryLabel` builds the entry name used in messages. `checkCommon` checks the name and description of an entry, `checkAllow` the allow list and `checkReview` the review block of one target. `checkSecretVariable` checks the name of any environment variable that holds a secret: a reviewer's `keyEnv` and every field of a kind that names one. `checkServiceUrl` checks the URL of a service that ksproxy sends requests to, with `parseUrl`, and `plainHttpWarnings` gives the warning for plain http to another host. TLS is the owner's choice and is never required.

### checkSecretVariable

This diagram shows the one check for a variable that holds a secret, whatever field names it.

```mermaid
flowchart TD
    S1["checkSecretVariable of a value, at the entry and field, holds what it holds, the secret by default"] --> S2{"a string of 1 to 64 characters, a capital or underscore first,<br/>then capitals, digits and underscore, not starting with the ksproxy prefix?"}
    S2 -->|"no"| E1["ERROR: AT: must be the name of an environment variable that does not start with the ksproxy prefix"]
    S2 -->|"yes"| S3{"one of PATH, HOME, USER, LOGNAME, SHELL, PWD, OLDPWD, TERM, TMPDIR, LANG, LANGUAGE, TZ, DISPLAY, KUBECONFIG,<br/>or starting with LC_, SSH_, NODE_, NPM_ or XDG_?"}
    S3 -->|"yes"| E2["ERROR: AT: NAME is a variable the session needs, name a variable that must hold only HOLDS"]
    S3 -->|"no"| S4["OK: the name, which start reads once and removes from the environment of everything it runs"]
```

### checkServiceUrl

This diagram shows the one check for the URL of a service ksproxy sends requests to: a reviewer's `baseUrl`, the `baseUrl` of an http target and the `url` of an elasticsearch or rabbitmq target. `parseUrl` gives the URL, or null when the text is not one. TLS is never required: http and https are both accepted for any host.

```mermaid
flowchart TD
    U1["checkServiceUrl of a value, at the entry and field"] --> U2{"a string that parseUrl reads as a URL?"}
    U2 -->|"no"| E1["ERROR: AT: must be a URL"]
    U2 -->|"yes"| U3{"the scheme is http or https?"}
    U3 -->|"no"| E2["ERROR: AT: must use http or https"]
    U3 -->|"yes"| U4{"a user name, a password, a query or a fragment?"}
    U4 -->|"yes"| E3["ERROR: AT: must not contain a user name, a password, a query or a fragment"]
    U4 -->|"no"| U5["OK: the URL object, the caller adds the trailing slash"]
```

### plainHttpWarnings

This diagram shows the warning of `ksproxy start` and `ksproxy check` for a URL that a kind has already checked. It takes the value and the name of the field of the inventory.

```mermaid
flowchart TD
    P1["plainHttpWarnings of a value and a field"] --> P2{"the scheme is http, and the host is not localhost, 127.0.0.1 or the IPv6 loopback?"}
    P2 -->|"no, https or a host of this machine"| P3["a list with no warning"]
    P2 -->|"yes"| P4["a list with one warning: FIELD: plain http: any credential, every request and every answer travel without TLS,<br/>and anyone on the way to HOST can read them; use https when the server has it"]
```

### checkCommon and checkAllow

```mermaid
flowchart TD
    C1["checkCommon of an entry"] --> C2["where, from entryLabel: KIND and the name when valid, else KIND and the index"]
    C2 --> C3{"isObject: a plain object, not null and not an array?"}
    C3 -->|"no"| E1["ERROR: must be an object"]
    C3 -->|"yes"| C4{"name matches lowercase letters, digits and dashes,<br/>starting with a letter or digit, at most 31 long?"}
    C4 -->|"no"| E2["ERROR: name must match"]
    C4 -->|"yes"| C5{"name already used in this kind?"}
    C5 -->|"yes"| E3["ERROR: duplicate name"]
    C5 -->|"no"| C6{"description present and not a string?"}
    C6 -->|"yes"| E4["ERROR: description must be a string"]
    C6 -->|"no"| C7["OK: where"]
    A1["checkAllow, any allowed or not"] --> A2{"allow?"}
    A2 -->|"missing"| A3["OK: empty list"]
    A2 -->|"any"| A4{"any allowed for this kind?"}
    A4 -->|"yes"| A5["OK: any"]
    A4 -->|"no, local"| E7["ERROR: any is not supported for local targets"]
    A2 -->|"not an array"| E8["ERROR: allow must be any or an array of rule strings"]
    A2 -->|"array"| A6["next rule, index I, in list order"]
    A6 --> A6a{"passes validateRule?"}
    A6a -->|"no"| E9["ERROR: allow index and the rule error"]
    A6a -->|"yes"| A7{"local, and the first word is a star or three dots?"}
    A7 -->|"yes"| E10["ERROR: allow index, a local rule must start with the program name"]
    A7 -->|"no"| A6b{"more rules?"}
    A6b -->|"yes"| A6
    A6b -->|"no"| A8["OK: a copy of the rules"]
```

### checkKeys, checkPort, checkHost, absolutePath and checkInteger

```mermaid
flowchart TD
    K1["checkKeys of an object"] --> K2{"every key in the allowed list?"}
    K2 -->|"no"| KE1["ERROR: unknown key"]
    K2 -->|"yes"| K3["OK"]
    P1["checkPort of a value"] --> P2{"an integer from 1024 to 65535?"}
    P2 -->|"no"| PE1["ERROR: must be an integer between 1024 and 65535"]
    P2 -->|"yes"| P3{"already in seenPorts?"}
    P3 -->|"yes"| PE2["ERROR: port is already used elsewhere in the inventory"]
    P3 -->|"no"| P4["OK: the port is added to seenPorts"]
    H1["checkHost of a value"] --> H2{"a string that matches HOST_RE?"}
    H2 -->|"no"| HE1["ERROR: must match HOST_RE, no leading dash"]
    H2 -->|"yes"| H3["OK"]
    B1["absolutePath of a value"] --> B2{"a non-empty string?"}
    B2 -->|"no"| BE1["ERROR: must be a non-empty path"]
    B2 -->|"yes"| B3{"absolute after expanding a leading tilde?"}
    B3 -->|"no"| BE2["ERROR: must be an absolute path or start with tilde slash"]
    B3 -->|"yes"| B4["OK: the expanded path"]
    I1["checkInteger of a value, a fallback, a range"] --> I2{"absent?"}
    I2 -->|"yes"| I3["OK: the fallback"]
    I2 -->|"no"| I4{"an integer inside the range?"}
    I4 -->|"no"| IE1["ERROR: must be an integer from MIN to MAX"]
    I4 -->|"yes"| I5["OK: the value"]
```

### checkReview

```mermaid
flowchart TD
    V1["checkReview of an entry, the reviewers, allow and the options with programs"] --> V2{"review absent?"}
    V2 -->|"yes"| V3["OK: nothing added"]
    V2 -->|"no"| V4{"an object with only reviewer, policy, accept, programs?"}
    V4 -->|"no"| E7["ERROR: must be an object, or unknown key"]
    V4 -->|"yes"| V5{"allow is any?"}
    V5 -->|"yes"| E8["ERROR: review has no effect with allow any"]
    V5 -->|"no"| V6{"the options say programs are needed?"}
    V6 -->|"yes, local"| V7{"programs a list of 1 to 50 strings, each 1 to 200 characters of letters, digits, underscore, dot, slash and dash with a dash never first, none equal to three dots, no repeats?"}
    V7 -->|"no"| E9["ERROR: programs must be a list of 1 to 50 program names"]
    V7 -->|"yes"| V9{"reviewer names an entry of reviewers?"}
    V6 -->|"no, ssh or kubernetes"| V8{"programs present?"}
    V8 -->|"yes"| E10["ERROR: programs is only for local targets"]
    V8 -->|"no"| V9
    V9 -->|"no"| E11["ERROR: reviewer must name an entry of reviewers"]
    V9 -->|"yes"| V10{"policy a string that is not blank and has at most 1000 characters?"}
    V10 -->|"no"| E12["ERROR: policy must be 1 to 1000 characters"]
    V10 -->|"yes"| V11{"accept absent, or a non-empty list of sure and likely without repeats?"}
    V11 -->|"no"| E13["ERROR: accept must be a list of sure and likely"]
    V11 -->|"yes"| V12["OK: reviewer, trimmed policy, accept default sure, programs for local"]
```

### outputKiB and the output limit

`DEFAULT_OUTPUT_KIB` is 256 and `MAX_OUTPUT_KIB` 4096. `END_PART_KIB`, 16, is the end of a cut stream of ssh, kubernetes or local that an answer also shows; a brokered stream has none (see "The cut line, the end part and the hint" in the `src/tools.js` section); AGENT.md names it. `validateInventory` checks the field `maxOutputKiB` of every entry with `checkInteger` and these two numbers (drawn in the `src/inventory.js` section). `outputKiB` reads the limit of a target wherever it is used: in `execTool` and `answerCall`, in `list_targets` and in AGENT.md. It is the one place that turns the field into a number, so a session file edited by hand can give no more than 4096.

```mermaid
flowchart TD
    O1["outputKiB of a target"] --> O2{"maxOutputKiB an integer from DEFAULT_OUTPUT_KIB, 256, to MAX_OUTPUT_KIB, 4096?"}
    O2 -->|"yes"| O3["OK: that number"]
    O2 -->|"no: absent, out of range, not an integer, any other type"| O4["OK: 256, the default"]
```

## src/cli.js

Parses the command line and runs one command (`main`), and turns its result into the process exit code (`runCli`). `token` runs `ksproxy token` and `ksproxy token revoke`, with the texts of `REVOKE_TEXTS` and `NEW_TOKEN_HINT`. `start` with one project and no `--listen` runs `start` of `src/start.js` exactly as before; a list of projects, or `--listen`, runs `startMany` of `src/start-many.js`. `doctor` takes the arguments of `start`, read by the same `takeProject` and `parseStartArgs` (`START_LIKE` names the two commands), so the two can never disagree on what a line of arguments selects; it runs `doctor` of `src/doctor.js`. `--extra-ca-file FILE`, which may be given many times, names extra CA files for one run of `start` or `doctor`, on top of the `extraCaFiles` of the inventory: `extraCaFile` reads each value as `checkExtraCaFiles` of `src/inventory.js` reads an entry, into `{ written, path }`, and `start` gets the list as `host.extraCaFiles`, `startMany` and `doctor` as `extraCaFiles` of their plan. No other command takes it: `log` refuses it as an unknown option, `check` as a kind it does not know.

### main and runCli

```mermaid
flowchart TD
    M1["main of argv, env, host, makeContext gives it the writers for stdout and stderr"] --> M2{"no command, --help or -h?"}
    M2 -->|"yes"| M3["OK: print usage, 0"]
    M2 -->|"no"| M4{"--version?"}
    M4 -->|"yes"| M5["OK: print the package version, 0"]
    M4 -->|"no"| MT{"token? It takes no --project, so it comes before takeProject"}
    MT -->|"yes"| MU["token with the words after it and withProject of the environment and null, see token"]
    MT -->|"no"| P1["takeProject of the arguments and the environment, for check only before the kind, for start and doctor with a list"]
    P1 --> P2{"error?"}
    P2 -->|"yes"| U1["usageError: message and usage on stderr, 2"]
    P2 -->|"no"| P3["withProject of the environment and the project: a copy without any inherited project, then the flag value when given"]
    P3 --> M6{"command?"}
    M6 -->|"init"| M7["init with the project environment"]
    M6 -->|"start or doctor"| M8["continues in: main, start"]
    M6 -->|"status"| M11["status with the project environment"]
    M6 -->|"log"| M12["parseLogArgs of the arguments left"]
    M12 --> M13{"error?"}
    M13 -->|"yes"| U1
    M13 -->|"no"| M14["showLog with the project environment"]
    M6 -->|"check"| M15["check with the project environment"]
    M6 -->|"mcp"| M16["serve on stdin and stdout with the project environment until the input ends, then 0"]
    M6 -->|"anything else"| U2["usage error: unknown command: NAME, 2"]
```

### main, start

```mermaid
flowchart TD
    M8["parseStartArgs of the arguments left, the number of projects, and the command: start or doctor"] --> M9{"error?"}
    M9 -->|"yes"| U1["usageError: message and usage on stderr, 2"]
    M9 -->|"no"| MD{"doctor?"}
    MD -->|"yes"| MX["doctor with the projects, the options, the listen values, newToken, tls, the target names and extraCaFiles,<br/>withProject of the environment and null, and host with the process, its result is the exit code, see src/doctor.js"]
    MD -->|"no, start"| MS{"one project and no --listen value?"}
    MS -->|"yes"| M10["start with the options and the project environment, exactly as before,<br/>and host with extraCaFiles, the files of --extra-ca-file, its result is the exit code"]
    MS -->|"no"| MM["startMany with the projects, the options, the listen values, newToken, tls and extraCaFiles,<br/>withProject of the environment and null, and host with the process, its result is the exit code, see src/start-many.js"]
```

```mermaid
flowchart TD
    R1["runCli of argv, proc"] --> R2["main with proc.env and the process"]
    R2 --> R3{"settled how?"}
    R3 -->|"resolved"| R4["process.exitCode is the result"]
    R3 -->|"rejected"| R5["print ksproxy: MESSAGE on stderr, exitCode 1"]
```

Help, the version and the empty command line are answered before any path is built. After that no path is read before the project environment exists, so an inherited project variable of the caller never chooses a project: only the flag does. Every command gets the project environment, never the caller's own; `token` gets the environment without any project, since the token is the same for every project.

### takeProject

```mermaid
flowchart TD
    T1["takeProject of args, beforeKind, list and env: main gives its environment, so every command refuses an old default"] --> T2["next argument"]
    T2 --> T3{"beforeKind and the argument does not start with a dash?"}
    T3 -->|"yes"| T4["the kind is reached: later words are the checked command"]
    T3 -->|"no"| T5{"the kind reached, or the argument is neither --project nor starts with --project=?"}
    T4 --> T5
    T5 -->|"yes"| T6["keep the word in rest"]
    T5 -->|"no"| T7{"the flag already given?"}
    T7 -->|"yes"| E1["ERROR: --project given twice"]
    T7 -->|"no"| T8["the value: after the equals sign, or the next argument which is consumed"]
    T8 --> T9{"no value or an empty one?"}
    T9 -->|"yes"| E2["ERROR: --project needs a project name"]
    T9 -->|"no"| TL{"the value split on commas gives more than one name, and list is false: neither start nor doctor?"}
    TL -->|"yes"| E4["ERROR: a list of projects works only with start, the text of every command but start and doctor"]
    TL -->|"no"| T10{"every name matches PROJECT_RE?"}
    T10 -->|"no"| E3["ERROR: the PROJECT_RULE text, also for an empty name"]
    T10 -->|"yes"| TW{"a name twice?"}
    TW -->|"yes"| E5["ERROR: --project names NAME twice"]
    TW -->|"no"| TD{"env given, and a name is default, and oldDefaultProject finds projects/default.json in the config folder or p/default in the root state folder, the first that exists?"}
    TD -->|"yes"| E6["ERROR: --project default now means inventory.json, but an old project named default is still here (PATH); rename it, for example to default-old, and update its agent configs"]
    TD -->|"no"| T11["given: the projects are the names in order, default, PROJECT_DEFAULT, as null:<br/>the default inventory, projects/default.json is not used as a project"]
    T6 --> T12{"more arguments?"}
    T11 --> T12
    T12 -->|"yes"| T2
    T12 -->|"no"| T13["OK: project, the first of the projects, null when none was given, and rest.<br/>With list also projects, every name in order"]
```

### startUsage

This diagram shows how the start line and the check lines of the usage text are built from the list of kinds each time the usage is printed. The rest of the usage text is fixed: it shows `[--project NAME]` after init, status, log and mcp, says that status shows every live session and each target's state, has the lines `token` and `token revoke` after mcp, and has the option line `--project NAME` with the text `use the project NAME (projects/NAME.json), or default (inventory.json)` after `--version`. After the start lines and their text come two more start lines, `START_MANY_USAGE` and `START_LISTEN_USAGE`: `start ... --project a,b` with the text `run several projects in one start`, and `start ... --listen HOST:PORT [--new-token] [--tls-cert FILE --tls-key FILE]` with the text `serve its projects over HTTP on the local network` on the next line. Then comes `DOCTOR_USAGE`, one line: `doctor ... [NAME...]` with the text `check each target start ... would open, then close it`. The last item of the start lines is `EXTRA_CA_USAGE`, `[--extra-ca-file FILE]...`: today the line of `--project` is full, so it has a line of its own, and `start ... --listen` and `doctor ...` take it as part of `start ...`.

```mermaid
flowchart TD
    U1["startUsage"] --> U2["each kind that has a flag, flaggedKinds, in list order gives its flag, then a,b at an even index or x,y at an odd one,<br/>a kind without a flag shows nothing on these lines"]
    U2 --> U3["the first line: two spaces, start, the flags of the kinds that are not brokered, then --all and -v or --verbose"]
    U3 --> U4{"next item: the flag of each brokered kind in list order, then [--project NAME], then [--extra-ca-file FILE]..."}
    U4 -->|"none left"| U7{"a line in progress?"}
    U4 -->|"an item"| U5{"a line in progress, and eight spaces, it, a space and this item over 78 characters?"}
    U5 -->|"yes"| U6["that line, after eight spaces, is done, a new line starts"]
    U5 -->|"no"| U8["the item joins the line in progress"]
    U6 --> U8
    U8 --> U4
    U7 -->|"yes"| U9["it is the last line, after eight spaces"]
    U7 -->|"no"| U10["OK: the lines joined, today the first line, two lines with the flags of the brokered kinds and --project,<br/>and the line of --extra-ca-file"]
    U9 --> U10
    K1["checkKinds"] --> K2["cliName of each kind in list order: its flag, or the key of a kind without one, joined by a bar, between angle brackets"]
    K3["checkUsage"] --> K4["two spaces, check and [--project NAME], then on new lines after eight spaces: checkKinds, then name and command"]
    K5["the usage error of check"] --> K6["usage: ksproxy check, [--project NAME], checkKinds, name and command, on one line"]
```

### parseStartArgs

`parseStartArgs` takes the arguments left, the number of projects and the command, `start` unless `doctor` asks. The options it gives are the object `start` takes, as before; the listen values, `newToken` and `tls` come apart from them, so a start with one project and no `--listen` gets exactly the options it got before; so do the `extraCaFiles` of `--extra-ca-file`. `VALUE_FLAG` matches the four options that take one value, and `VALUE_NEEDS` says what each needs.

#### parseStartArgs, one argument

```mermaid
flowchart TD
    P1["next argument"] --> P2{"--all?"}
    P2 -->|"yes"| P3["all"]
    P2 -->|"no"| P4{"-v or --verbose?"}
    P4 -->|"yes"| P5["verbose"]
    P4 -->|"no"| PN{"--new-token?"}
    PN -->|"yes"| PT["newToken"]
    PN -->|"no"| V1{"--listen, --tls-cert, --tls-key or --extra-ca-file, VALUE_FLAG, alone or with an equals sign and value?"}
    V1 -->|"yes"| V2["continues in: parseStartArgs, a value"]
    V1 -->|"no"| P6{"the flag of a kind that has one, flaggedKinds, alone or with an equals sign and value? A kind without a flag gives no option"}
    P6 -->|"no"| PW{"the command is doctor, and the word does not start with a dash?"}
    PW -->|"yes"| PX["a target name: append it to the names"]
    PW -->|"no"| E1["ERROR: unknown option for COMMAND: ARG, the command being start or doctor"]
    P6 -->|"yes"| P7{"a value after an equals sign, even an empty one, else a next argument, which is consumed?"}
    P7 -->|"yes"| P9["split the value on commas, trim, drop empty names"]
    P7 -->|"no"| E2["ERROR: FLAG needs a comma-separated list of names"]
    P9 --> P10["append to that kind's list, which now counts as given even when empty"]
```

#### parseStartArgs, a value

```mermaid
flowchart TD
    V1["--listen, --tls-cert, --tls-key or --extra-ca-file, VALUE_FLAG"] --> V2["the value: after the equals sign, else the next argument, which is consumed"]
    V2 --> V3{"no value, or an empty one?"}
    V3 -->|"yes"| E3["ERROR: FLAG needs what VALUE_NEEDS names: --listen needs HOST:PORT,<br/>--tls-cert or --tls-key needs a file, --extra-ca-file needs a path"]
    V3 -->|"no"| V4{"which flag?"}
    V4 -->|"--listen"| V5["append it to the listen values: --listen may be given many times"]
    V4 -->|"--extra-ca-file"| X1["extraCaFile of the value: absolutePath of src/checks.js with where --extra-ca-file, ~/ expanded"]
    X1 --> X2{"neither absolute nor after ~/?"}
    X2 -->|"yes"| E5["ERROR: --extra-ca-file: must be an absolute path or start with ~/"]
    X2 -->|"no"| X3["append written, the value as given, and path, the absolute path normalised by path.resolve,<br/>to extraCaFiles: it may be given many times, and a file named twice is read once later, by readExtraCas"]
    V4 -->|"--tls-cert or --tls-key"| V6{"that TLS file given already?"}
    V6 -->|"yes"| E4["ERROR: --tls-cert given twice, or --tls-key given twice"]
    V6 -->|"no"| V7["keep the file name"]
```

The exact text of the refused path ends in `start with "~/"`, as for `caFile` and the inventory's `extraCaFiles`. A path that is absolute or after `~/` is not read here: `start`, `startMany` and `doctor` read it with the files of the inventory, before anything opens.

#### parseStartArgs, the end

```mermaid
flowchart TD
    Y1["after each argument that gave no error: all, verbose, newToken, a listen value, a TLS file, an extra CA file or a kind list"] --> P11{"more arguments?"}
    P11 -->|"yes"| Y2["the next one, see parseStartArgs, one argument"]
    P11 -->|"no"| C1{"no listen value, but --new-token, --tls-cert or --tls-key?"}
    C1 -->|"yes"| E5["ERROR: --new-token, --tls-cert and --tls-key work only with --listen"]
    C1 -->|"no"| C2{"only one of --tls-cert and --tls-key?"}
    C2 -->|"yes"| E6["ERROR: --tls-cert and --tls-key go together"]
    C2 -->|"no"| C3{"more than one project, and the flag of a kind given, the first of flaggedKinds in list order? A kind without a flag is never named here"}
    C3 -->|"yes"| E7["ERROR: --FLAG names targets of one project, use it with a single --project"]
    C3 -->|"no"| C4{"more than one project, and a target name given, only doctor takes them?"}
    C4 -->|"yes"| E8["ERROR: NAMES_OF_ONE, target names belong to one project, use them with a single --project"]
    C4 -->|"no"| P12["OK: options, one list per kind flag that was given and null for the others, all, verbose.<br/>Apart from them: the listen values, newToken, tls, null or the cert and key file names, names, empty for start,<br/>and extraCaFiles, the entries of --extra-ca-file in order, empty when not given"]
```

The exact texts behind the last two errors: `--ssh names targets of one project; use it with a single --project`, with the flag that was given, and `target names belong to one project; use them with a single --project`. Every error here is a usage error: the message, then the usage on stderr, exit 2. For `start` a plain word is refused as before (`unknown option for start: WORD`); for `doctor` it is a target name, and an unknown option reads `unknown option for doctor: ARG`. A kind without a flag puts nothing into the options and nothing into the pattern of the kind flags, so `--undefined` and `--KEY` of such a kind are unknown options; its targets are chosen with the picker or `--all`, and in `doctor` by their names.

### parseLogArgs and showLog

#### parseLogArgs

This diagram shows how the arguments of the log command are read.

```mermaid
flowchart TD
    A1["parseLogArgs: next argument"] --> A2{"which?"}
    A2 -->|"--denied"| A3["denied"]
    A2 -->|"--json"| A4["json"]
    A2 -->|"--from"| A8{"a next argument?"}
    A8 -->|"no"| E3["ERROR: --from needs an address"]
    A8 -->|"yes"| A9["from is that argument, as it is"]
    A2 -->|"-n"| A5{"next argument is digits only, from 1 to 5000?"}
    A5 -->|"no"| E1["ERROR: -n needs a number from 1 to 5000"]
    A5 -->|"yes"| A6["count"]
    A2 -->|"anything else"| E2["ERROR: unknown option for log: ARG"]
    A3 --> A7["defaults: count 50, not denied, not json, no from"]
    A4 --> A7
    A6 --> A7
    A9 --> A7
```

#### showLog

This diagram shows how the files of the log are read, newest first, and printed.

```mermaid
flowchart TD
    L1["showLog"] --> L2{"logs/audit.log exists, or any rotated file?"}
    L2 -->|"no"| L3["OK: print no log yet, 0"]
    L2 -->|"yes"| L4["ended: an empty set of callIds, kept across the files: they are read newest first,<br/>so the end of a call is read before its call_start in an older file"]
    L4 --> L5["logLines of logs/audit.log with ended, next diagram"]
    L5 --> L15{"fewer lines than count, and a rotated file left?"}
    L15 -->|"yes"| L16["logLines of the next rotated file, newest first, with the same ended, put before the lines so far"]
    L16 --> L15
    L15 -->|"no"| L14["OK: print the last count lines, oldest first, 0"]
```

#### logLines

This diagram shows how the lines of one log file are read and filtered. A call that ended shows one line, its `call` entry; a call that has no end in the entries read shows its `call_start` as `STARTED`.

```mermaid
flowchart TD
    G1["logLines of a file, the options, the format and ended"] --> G2["readAuditEntries of the file"]
    G2 --> G3["add to ended the callId of every call entry, event missing or call, whose callId is a string"]
    G3 --> G4{"--denied?"}
    G4 -->|"yes"| G5["isCall keeps only calls, event missing or call, that were refused, so never a call_start"]
    G4 -->|"no"| G6{"--from ADDRESS?"}
    G5 --> G6
    G6 -->|"yes"| G7["keep only the rows whose entry.from is exactly ADDRESS, a call_start row too"]
    G6 -->|"no"| G8{"--json?"}
    G7 --> G8
    G8 -->|"no"| G9["drop every call_start whose callId is in ended: its call has an end, which is shown"]
    G8 -->|"yes"| G10["each row: the raw line, sanitized, every call_start included"]
    G9 --> G11["each row: formatLogLine, always verbose, so a call_start left is a STARTED line"]
    G10 --> G12{"null, or it threw?"}
    G11 --> G12
    G12 -->|"yes"| G13["row skipped"]
    G12 -->|"no"| G14["kept"]
```

### token

```mermaid
flowchart TD
    K1["token of the words after token and the environment without any project"] --> K2{"no word, or the one word revoke?"}
    K2 -->|"no: any other word, more words, or --project"| K3["usage error, 2: usage: ksproxy token [revoke], the token serves every project, so it takes no --project"]
    K2 -->|"revoke"| K4["revokeToken, in src/token.js"]
    K2 -->|"no word"| K5["tokenState, in src/token.js"]
    K4 --> K6{"unreadable?"}
    K5 --> K6
    K6 -->|"yes"| K7["print on stderr: cannot read FILE: no request is let in while it cannot be read, start with --new-token to replace it, 1"]
    K6 -->|"no"| K8{"which?"}
    K8 -->|"revoked"| K9["OK: print the token is revoked and NEW_TOKEN_HINT, 0"]
    K8 -->|"already"| K10["OK: print the token was already revoked and NEW_TOKEN_HINT, 0, the first date stays"]
    K8 -->|"none, from revokeToken"| K11["OK: print there is no token, 0, nothing is made"]
    K8 -->|"none, from tokenState"| K12["OK: print no token yet: start with --listen to make one, 0, nothing is made"]
    K8 -->|"ok, revoked or expired"| K13["OK: print the lines of tokenLines, 0, never the token"]
```

In the real texts a semicolon stands where the diagram has a comma before a new part: `usage: ksproxy token [revoke]; the token serves every project, so it takes no --project`, `cannot read FILE: no request is let in while it cannot be read; start with --new-token to replace it`, and `the token is revoked; ` followed by `NEW_TOKEN_HINT`, which reads `make a new one with new-token in the start terminal, or start with --new-token`. Any process of the user can revoke the token, from any terminal; only `start` can make a new one.

### status

```mermaid
flowchart TD
    S1["status of the project environment"] --> S2["liveSessions, in src/projects.js"]
    S2 --> S3{"a project in the environment?"}
    S3 -->|"yes"| S4["keep that project only"]
    S3 -->|"no"| S5["keep every live session"]
    S4 --> S8["next session: sessionLines, see below"]
    S5 --> S8
    S8 --> S9{"null, its file is malformed?"}
    S9 -->|"yes"| S10["left out, as a session that is not live, the next sessions are still listed"]
    S9 -->|"no"| S11["kept"]
    S10 --> S12{"more sessions?"}
    S11 --> S12
    S12 -->|"yes"| S8
    S12 -->|"no"| S6{"none kept?"}
    S6 -->|"yes"| S7["print on stdout: no session, a dash, run: and startCommand, which names the project when there is one, 1"]
    S6 -->|"no"| S13["print the lines of each kept session, in order"]
    S13 --> S14["then print listenerLines, in src/listen-status.js: nothing when no live listener is recorded"]
    S14 --> S15{"every target of every kept session up?"}
    S15 -->|"yes"| S16["OK: 0"]
    S15 -->|"no"| S17["1"]
```

### sessionLines

```mermaid
flowchart TD
    L1["sessionLines of a live session"] --> L2["the header, see below"]
    L2 --> L3["next target: targetState with the environment of that session"]
    L3 --> L4{"it throws, as for a target that is not an object?"}
    L4 -->|"yes"| L9["null: the file is malformed"]
    L4 -->|"no"| L5{"the state is a text?"}
    L5 -->|"no, as for a recorded state that is a number"| L9
    L5 -->|"yes"| L6["the line: state, the label of its kind, two dashes when no kind has its key, and name,<br/>not all up when the state is not up"]
    L6 --> L7{"more targets?"}
    L7 -->|"yes"| L3
    L7 -->|"no"| L8["lastCallSummary with the environment of that session, added when it has calls,<br/>OK: the lines and whether all are up"]
```

The header is `session pid N, started T` for the default and `project NAME: session pid N, started T` for a project. `liveSessions` is drawn in the `src/projects.js` section. A session file that cannot be read, or that has no list of targets, is not live there, so it is left out in the same way.

### init

```mermaid
flowchart TD
    I1["init of the project environment"] --> I2{"the inventory file of the project, or inventory.json, exists?"}
    I2 -->|"yes"| I3["OK: print already exists, 0, never overwritten"]
    I2 -->|"no"| I7["taken: the ports of usedPorts of the project environment, in src/projects.js:<br/>every port that another inventory file or another live session names, a file that cannot be read adds none"]
    I7 --> I4["ensureDir of the folder of the file, mode 0700: the config folder, or projects"]
    I4 --> I5["writeFileAtomic of sampleInventory of taken as JSON: the cluster sample gets the first free proxy port from 8001 upward and the first free tunnel port from 16443 upward"]
    I5 --> I6["OK: print wrote FILE and the hint to run startCommand, which names the project when there is one, 0"]
```

With no other inventory file and no other live session, which is the case of a user without projects, the sample keeps the ports 8001 and 16443.

### lastCallSummary and sessionEntries

```mermaid
flowchart TD
    Z1["sessionEntries"] --> Z2["the entries of logs/audit.log"]
    Z2 --> Z3{"some entry is a session_start?"}
    Z3 -->|"yes"| Z4["the entries so far"]
    Z3 -->|"no"| Z5{"a rotated file left, newest first?"}
    Z5 -->|"no"| Z4
    Z5 -->|"yes"| Z6["put the entries of that file before the entries so far"]
    Z6 --> Z3
    Z4 --> Z7["lastCallSummary: start just after the last session_start, or at the first entry when there is none"]
    Z7 --> Z8["keep the calls: event missing or call"]
    Z8 --> Z9{"no calls?"}
    Z9 -->|"yes"| Z10["null: no summary line"]
    Z9 -->|"no"| Z11["the line: last call, the time of the last call, a middle dot, N calls this session"]
```

### check

```mermaid
flowchart TD
    C1["check KIND NAME WORDS, after takeProject took the flag before the kind"] --> C2{"kindByCliName finds KIND: the flag of a kind, or the key of a kind without a flag, NAME given and at least one word?"}
    C2 -->|"no"| C3["usage error, 2: the message reads usage: ksproxy check [--project NAME], checkKinds with cliName of every kind, then name and command words"]
    C2 -->|"yes"| CP{"NAME starts with --project? A target name never starts with a dash"}
    CP -->|"yes"| CQ["usage error, 2: --project must come before the kind: ksproxy check --project NAME, kind, name and command"]
    CP -->|"no"| C4["loadInventory of the inventory file of the project, with initCommand as the hint"]
    C4 --> C5{"thrown?"}
    C5 -->|"InventoryError"| C6["print it, 2"]
    C5 -->|"any other error"| C7["rethrown"]
    C5 -->|"no"| C8{"a target of that kind with that name?"}
    C8 -->|"no"| C9["print unknown KIND target NAME and known: the names joined by comma and space, or none when the kind has no targets, 2"]
    C8 -->|"yes"| W1["ruleWarnings of the kind for the target when the kind has it, else allowWarnings of its allow list"]
    W1 --> W2{"a rule at index N has a warning?"}
    W2 -->|"yes"| W3["print on stderr, one line per such rule: WARNING: KEY 'NAME': allow[N]: the warning, as in start"]
    W2 -->|"no"| C10["see check, the verdict"]
    W3 --> C10
```

KEY is the kind's key, for example `ssh`, `kubernetes`, `local` or `http`, and the name is in double quotes, as in inventory errors. The warnings come before any verdict line. The exact text of the placement error is `--project must come before the kind: ksproxy check --project NAME <kind> <name> <command...>`; it covers both `--project shop` and `--project=shop` written after the kind.

### check, the verdict

```mermaid
flowchart TD
    C10{"the kind has forCheck, today local, command, kafka and sqlite?"} -->|"no"| C15["the inventory target as it is"]
    C10 -->|"yes"| C13["forCheck of the target, env, everySecretFile of the inventory and of otherInventories, the files and the problem as start has them, and route: tunnelRoute of the target, or null,<br/>for local: the problem first, then localFolderProblem, then the target with protected, review and programs. The command, kafka and sqlite kinds give their own, drawn in their sections"]
    C13 --> C14{"a refusal?"}
    C14 -->|"yes"| R1["REFUSE: print REFUSED and the refusal: cannot read FILE to protect the files it names, or the folder problem, 1"]
    C14 -->|"no"| C15b["the target forCheck gave"]
    C15 --> C11["decide of the kind: the words as args when its tool takes an array, today kube,<br/>else the words joined by spaces, and when the kind has checkInput, today http, elasticsearch, rabbitmq and mongodb, what checkInput makes of the words"]
    C15b --> C11
    C11 --> C16{"allowed?"}
    C16 -->|"yes"| A1["ALLOW: print ALLOWED by rule: RULE, then the lines of the kind's checkExtra when it has one,<br/>for ssh with a prefix: sent to HOST: the prefix and the command, the exact remote string, 0"]
    C16 -->|"no"| C17["reviewRoute of the kind's key, the decision and whether the inventory target has a review,<br/>review not undefined here, where a call passes review true"]
    C17 --> C18{"an argument list to send?"}
    C18 -->|"yes"| R3["REFUSE: print NOT ON THE ALLOWLIST: a running session asks reviewer NAME, 1, no model is called"]
    C18 -->|"no"| R2["REFUSE: print one line, REFUSED: REASON, and when reviewRoute gave a note a full stop and a space and the note, which reads It was not sent to the reviewer: WHY ending in a full stop, 1"]
```

## src/doctor-folder.js

The temporary state folders of `ksproxy doctor` and the clean-up after a doctor that was killed. `doctor` makes one folder per project in the root state folder (`makeDoctorFolder`): its name is `d-` (`PREFIX`) and six random characters from `fs.mkdtempSync`, so its socket paths are at most 9 bytes longer than those of the default session of `start`, and shorter than those of a project with a name of 6 characters or more. Each folder holds an owner record, `owner.json` (`OWNER`), written by `writeOwner` as `session.json` is: the pid of the process and its start time from `processStartTime`, or null when `ps` cannot tell. A doctor removes its folder when its project is done, but a doctor killed with SIGKILL cannot: its folder stays, and in it a cluster proxy that holds the port of its target with the credential, and the ssh master of a target or of a tunnel. `reapDoctorFolders` stops them and removes the folder; `doctor` calls it after its session pre-checks, `start` before it reaps its own leftovers (diagram 2a.2), so either one cleans up.

A folder is a doctor folder only when it is a folder, not a link or a file, its name starts with `d-` and it holds an owner record; it is stale only when `isLive` of `src/session.js` says that the record names no live process. The entries of the root state folder are read with their types, which, as `lstat`, do not follow a link, so a `d-` link is never followed. A folder without a record is left alone while it is recent: a live doctor may be making it. A doctor killed after it made its folder and before it wrote its record leaves a folder that holds nothing, or only the temporary file of the record; once it has not changed for 5 minutes (`ABANDONED_MS`) it is no live doctor's, and `removeAbandoned` removes it. The clean-up first takes each stale folder over (`takeOver`), writing its own owner record in it, all before its first await: another `start` of the same process, as the sessions of several projects run at once, or another process, then finds a live owner and leaves the folder, so each leftover is stopped once.

### makeDoctorFolder and writeOwner

```mermaid
flowchart TD
    M1["makeDoctorFolder of env and pid"] --> M2["ensureDir of the root state folder, mode 0700"]
    M2 --> M3["mkdtempSync of root/d-: the folder d- and six random characters, mode 0700"]
    M3 --> M4["writeOwner of the folder and pid"]
    M4 --> M5["the folder"]
    W1["writeOwner of folder and pid"] --> W2["processStartTime of pid: its start time in ms, or null"]
    W2 --> W3["writeFileAtomic of folder/owner.json: pid and processStartedAt, mode 0600"]
```

### takeOver and removeFolder

```mermaid
flowchart TD
    T1["takeOver of folder, pid and now"] --> T2{"folder/owner.json can be read?"}
    T2 -->|"no: missing, or not a file"| T0["removeAbandoned of the folder and now"]
    T0 --> T3["false: left alone"]
    T2 -->|"yes"| T4{"JSON?"}
    T4 -->|"no"| T5["no owner: not live"]
    T4 -->|"yes"| T6{"isLive of the record: the pid runs, and its start time is unknown or within 5 s?"}
    T6 -->|"yes"| T3
    T6 -->|"no"| T7["writeOwner of the folder and pid"]
    T5 --> T7
    T7 --> T8{"it throws?"}
    T8 -->|"yes"| T3
    T8 -->|"no"| T9["true: taken over"]
    R1["removeFolder of folder"] --> R2["rmSync of every entry but owner.json, recursive and forced"]
    R2 --> R3["rmSync of the folder"]
    R3 --> R4{"anything threw?"}
    R4 -->|"yes"| R5["the folder stays with its owner record: the next run takes it over again"]
    R4 -->|"no"| R6["gone"]
```

### removeAbandoned and recordTemp

```mermaid
flowchart TD
    B1["removeAbandoned of folder and now"] --> B2{"now minus the mtime of lstat of the folder under ABANDONED_MS, 5 minutes?"}
    B2 -->|"yes"| B3["left: a live doctor may be making it"]
    B2 -->|"no"| B4{"recordTemp of every entry: nothing in it, or only temporary files of the record?"}
    B4 -->|"no"| B5["left: something else is in it"]
    B4 -->|"yes"| B6["rmSync of the folder, recursive and forced"]
    B6 --> B7{"anything threw, here or above?"}
    B7 -->|"yes"| B8["left for the next run"]
    B7 -->|"no"| B9["gone"]
    C1["recordTemp of a name"] --> C2["true when it starts with owner.json and a dot and ends with .tmp, the name writeFileAtomic writes first"]
```

### reapDoctorFolders

```mermaid
flowchart TD
    A1["reapDoctorFolders of env, without credentials, and pid"] --> A2{"the root state folder can be read?"}
    A2 -->|"no"| A3["no lines, nothing is made"]
    A2 -->|"yes"| A4["now, then each entry that is a folder, not a link or a file, by its type,<br/>and whose name starts with d-: takeOver of it for pid and now, all before the first await"]
    A4 --> A5{"next folder taken over?"}
    A5 -->|"none left"| A9["the lines"]
    A5 -->|"yes"| A6["moved: a copy of env with STATE_FOLDER set to the folder"]
    A6 --> A7["reapStale of each kind that has it, in reverse list order as start runs it on its own:<br/>socketDir of moved, folder/s, and moved, each line kept, see diagram 4"]
    A7 --> A8["removeFolder of the folder"]
    A8 --> A5
```

The lines are those of the kinds: today only the kubernetes kind gives one, `closed N proxy process(es) left by an earlier run`. `start` prints each on stderr, as the lines of its own clean-up; `doctor` prints each as an OK line named `leftovers`.

## src/doctor.js

Runs `ksproxy doctor`: `doctor` runs the pre-checks of `start` in `start`'s order and reports every one, then checks each target that `start` would open with the same arguments, one after another: it opens the target with the code of `start` (`openTarget` of `src/start.js`), runs the `doctor` hook of its kind when the kind has one (`runCheck`), and closes it again (`closeTarget`). A target with a route goes the same way as in `start`: the first servers of the project once, before its first target with a route, with shared connections that live for that project's run only, then per target the trial of the tunnel, the kind's `open` and the check; the FAIL text names the layer that failed: `the first server HOST failed: ssh exited with code N`, `the route failed: REASON`, or `the service did not answer through the tunnel: DETAIL`. `doctor` skips a project whose session runs, so it never shares a connection with a session; two projects that name the same first server have their own sockets. The pre-checks are those of `src/start-many.js`, one function each (`loadProject`, `runningSession`, `parseAddresses`, `readTls`, `listenerProblem`, `tokenProblem`), and the selection is that of `chooseTargets`, so `doctor` and `start` never disagree on a line of arguments. The extra CA files are trusted with `trustCas` of `src/start.js`, as `start` trusts them. It never runs the picker, never makes or changes a token, and writes no session file, agent file, call socket or audit entry.

Where the files go: a kind puts its sockets and proxy pid files in the socket folder and the kubernetes kind its log in the session folder, both built on `stateDir`. For each project, `doctor` makes a temporary folder `d-XXXXXX` with an owner record inside the root state folder (`makeDoctorFolder` of `src/doctor-folder.js`) and gives the kinds an env whose `STATE_FOLDER` (see `src/paths.js`) is that folder: the sockets go to `d-XXXXXX/s`, the kube logs to `d-XXXXXX/session`. `rootStateDir` and `configDir` stay the real ones, so the folder checks of the local and command kinds are those of `start`, and every local target refuses a path inside the root state folder, the temporary one included. The folder is removed when the project is done, after a stop too; a doctor killed with SIGKILL leaves it, and the next `doctor` or `start` cleans it up (`reapDoctorFolders`). Inside the root state folder its socket paths are about as long as those of `start`; the system's temporary folder is long on macOS and would push an ssh socket over its 83 bytes.

Every line is in the format of the log (`formatLogLine`, events `doctor_ok` as OK and `doctor_fail` as FAIL, never written to a log), with no clipping to the width of the terminal (`NO_CLIP`): the reasons of `start` can be long. The `open` of a kind gets the `ctx.signal` and `ctx.say` of `start`: the signal fires when a stop is asked, and a line the kind says is a `formatSaidLine` line among the lines of its project, never clipped, with every value that is hidden in the other lines hidden. With several projects each line of a project starts with `[NAME] ` (a `LineStream` of `src/start-many.js`, `nameOf`); the `extra CAs` line and the `leftovers` lines, which go to stdout for the whole run, the lines of `--listen` and the last line have no prefix. The kind column is two dashes for a check that is not a target, and the target column names the check:

| Column | OK text | FAIL text |
| --- | --- | --- |
| `inventory` | `loaded FILE` | the InventoryError of `start` |
| `session` | `no session is running` | `runningText`: `a session of project NAME is running (pid N): start would stop here; see ksproxy status` |
| `extra CAs`, only with extra CA files | the lines of `trustLines` joined by `; `, such as `extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)`, a certificate that ends within 30 days included | the `TrustError` of `start`, such as `extra CA file ~/certs/proxy-root.pem: cannot be read`, and then no target is checked; or, when a certificate has expired, the same lines as OK, its own ending in `, expired`, and the targets are still checked |
| `leftovers`, only after a killed doctor | each line of `reapDoctorFolders`, such as `closed 1 proxy process(es) left by an earlier run` | none |
| `listen`, one per value | the value | the parse error of `start`, or `cannot listen on HOST:PORT: MESSAGE` |
| `tls`, with the two files | `the certificate and the key work together` | the text of `start` |
| `listener` | `no other listener is running` | `another ksproxy start is listening (pid N)` |
| `token` | `start would make a new token`, or `the token can be used` | the texts of `start` |
| `targets` | none | the error of `chooseTargets`, `unknown target "NAME"; known targets: ...`, or `nothing selected` |
| `sockets` | none | `socket path too long ...`: a path of `start`, or one in the temporary folder, the socket of a first server of the service tunnels included; or `the shared connections to X and Y would use the same socket; write one of them in another form` |
| `doctor` | none | `stopped: REASON` |

```mermaid
flowchart TD
    D1["doctor of plan, env without a project, host: checkMs is CHECK_MS, 30 s, unless host.limits names it,<br/>now is host.now, else the clock, the time of the token check and of the extra CA lines"] --> D2["add the handlers: SIGINT, SIGTERM, SIGHUP, uncaughtException, unhandledRejection, an error of stdout"]
    D2 --> D3["1: loadProject of each project in order, one inventory line each"]
    D3 --> D4["2: runningSession of each project in order, one session line each"]
    D4 --> D7["credentials: the variables of every loaded inventory, credentialVariables"]
    D7 --> DT["the extra CAs, see below: one line when any extra CA file is named"]
    DT --> D7a["reapDoctorFolders of env without them and the pid of the process, see src/doctor-folder.js:<br/>an OK leftovers line for each line it gives"]
    D7a --> D5{"a --listen value?"}
    D5 -->|"yes"| D6["the listen checks, 3 to 7, see below"]
    D5 -->|"no"| D8
    D6 --> D8{"next project, in order?"}
    D8 -->|"a stop was asked"| D11
    D8 -->|"its inventory loaded, no session of it runs, and the extra CAs gave no error: an expired CA is no error"| D9["check the project, see below"]
    D8 -->|"else"| D8
    D9 --> D8
    D8 -->|"none left"| D11{"a stop was asked?"}
    D11 -->|"yes"| D12["FAIL doctor: stopped: REASON"]
    D11 -->|"no"| D13["the last line: N of M targets OK, M the targets selected in the projects reached"]
    D12 --> D13
    D13 --> D14{"any FAIL line?"}
    D14 -->|"no"| D15["0"]
    D14 -->|"yes"| D16["1"]
    D15 --> D17["finally: every handler removed"]
    D16 --> D17
    D3 -->|"another error than an InventoryError throws"| D17
```

A usage error never reaches `doctor`: `main` gives 2 for it, after the usage.

### The extra CAs

This diagram shows how `doctor` trusts the extra CA files, once for the whole run and before anything opens, as a start of several projects does: the CA is trusted by the process, so every project's targets are checked with all of them.

```mermaid
flowchart TD
    C1["the extraCaFiles of every inventory that loaded, in the order of the projects, then plan.extraCaFiles, those of --extra-ca-file"] --> C2["trustCas of them, see src/start.js, with host.tlsModule, the real node:tls when not given,<br/>say keeping each line, and now: one time, host.now, else the clock"]
    C2 --> C3{"what it gives?"}
    C3 -->|"result null: no extra CA file anywhere"| C4["no line, and the tls module is not touched"]
    C3 -->|"a result: before, the system's CAs and the certificates"| C8{"hasExpired of a certificate at that same time, see src/trust.js?"}
    C8 -->|"no, an end within 30 days included"| C5["OK extra CAs: the lines, joined by a semicolon and a space"]
    C8 -->|"yes"| C9["FAIL extra CAs: the same lines, the expired one ending in , expired,<br/>the FAIL makes doctor give 1"]
    C3 -->|"an error, the text of a TrustError, with no result: undefined, which is not null, so it has a line"| C6["FAIL extra CAs: the text, and no project is checked:<br/>the last line is 0 of 0 targets OK, exit 1"]
    C2 -->|"throws an error that is not a TrustError, such as one of the tls module"| C10["doctor rejects with it before the leftovers, listen and target lines, and finally removes every handler"]
    C5 --> C7["each project checked with the result: the paths of plan.extraCaFiles join its secret files, as start adds them,<br/>and the bundle of the result is written in its temporary folder, see Checking a project"]
    C9 --> C7
```

The extra CA files of the inventories are among the secret files already (`everySecretFile`). The listen checks still run after a FAIL line: they open no target. An expired CA is a FAIL because Node refuses an expired root, so a target behind the proxy fails too; the CAs were set all the same, so the targets are checked and show it. `start` does not stop for it: it prints the `[trust]` line that ends in `, expired` and goes on.

### The listen checks

This diagram shows pre-checks 3 to 7 of `start`, with `--listen` only. Each gives one line, OK or FAIL, and the next one runs whatever the result.

```mermaid
flowchart TD
    L1["next --listen value"] --> L2{"parseAddresses of that value alone gives an error?"}
    L2 -->|"yes"| L3["FAIL listen: the error of start"]
    L2 -->|"no"| L4["bindOnce: a server listens on the address and closes again, nothing is served"]
    L4 --> L5{"it could listen?"}
    L5 -->|"no"| L6["FAIL listen: cannot listen on HOST:PORT: MESSAGE"]
    L5 -->|"yes"| L7["OK listen: the value"]
    L3 --> L8{"more values?"}
    L6 --> L8
    L7 --> L8
    L8 -->|"yes"| L1
    L8 -->|"no"| L9{"--tls-cert and --tls-key given?"}
    L9 -->|"yes"| L10["readTls: OK tls, or FAIL tls with the text of start"]
    L9 -->|"no"| L11["listenerProblem: OK listener, or FAIL listener: another ksproxy start is listening, pid N"]
    L10 --> L11
    L11 --> L12["tokenProblem with plan, so --new-token as start reads it, and terminal: stdout isTTY is true"]
    L12 --> L13{"a problem?"}
    L13 -->|"yes"| L14["FAIL token: cannot read FILE, start with --new-token to replace it, or a new token is shown only on a terminal"]
    L13 -->|"no"| L15{"--new-token, or tokenState is not ok?"}
    L15 -->|"yes"| L16["OK token: start would make a new token, none is made"]
    L15 -->|"no"| L17["OK token: the token can be used"]
```

### Checking a project

This diagram shows one project whose inventory loaded and whose session does not run, as `start` would prepare it.

```mermaid
flowchart TD
    P1["held: the credential variables of this inventory with their values from env, the strings among them are hidden in every line"] --> P2["selectionOf of the inventory, the options and the target names"]
    P2 --> P3{"an error?"}
    P3 -->|"yes"| P4["FAIL targets: the error, nothing of this project opens"]
    P3 -->|"no"| P5{"nothing selected?"}
    P5 -->|"yes"| P6["FAIL targets: nothing selected"]
    P5 -->|"no"| P7["M grows by the selected targets.<br/>otherInventories, everySecretFile and usedPorts, as start does, the TLS key file when given, as startMany adds it,<br/>and the paths of plan.extraCaFiles, the files of --extra-ca-file, as start adds them"]
    P7 --> P8["bare: the env of the project without the variables of every loaded inventory"]
    P8 --> P7a["routes: routesOf the selection, before anything is made"]
    P7a --> P9{"prepareTargets of the selection with bare, the paths start would use, throws?"}
    P9 -->|"yes"| P10["FAIL sockets: its message, and go on"]
    P9 -->|"no"| P9a{"checkRouteSockets of the routes of the selection with sharedMasters of bare, which opens nothing, throws?"}
    P10 --> P9a
    P9a -->|"yes"| P10a["FAIL sockets: its message, the path in the state folder of start, and go on"]
    P9a -->|"no"| P11["makeDoctorFolder of env and the pid of the process: the folder d-XXXXXX in the root state folder, with its owner record"]
    P10a --> P11
    P11 --> P11a["openEnv: bare with STATE_FOLDER set to that folder, sharedMasters of openEnv for this project's run"]
    P11a --> P12["ensureDir of the s and session folders of openEnv, then extraCaBundle: writeBundle of that session folder and the result of trustCas,<br/>the bundle of the extra CAs, mode 0600, or null and nothing written without any extra CA file"]
    P12 --> P13{"prepareTargets of the selection with openEnv, then checkRouteSockets, throws?"}
    P13 -->|"yes"| P14["FAIL sockets: its message, no target of this project opens"]
    P13 -->|"no"| P15{"next selected target, kinds in list order?"}
    P15 -->|"a stop was asked, or none left"| P16["closeAll of the shared connections, then remove the temporary folder, the bundle with it, in every case"]
    P15 -->|"yes"| P17["before the first target with a route, openFirstServers as start does, a stop there leaves the loop.<br/>Check the target, see below, with the context of start: openEnv, its session folder, the secret files, their problem,<br/>extraCaBundle, what prepare gave, and the tunnel parts route, masters and stepMs for a target with a route"]
    P17 --> P15
    P14 --> P16
```

The bundle is that of `start` (see `writeBundle` in `src/trust.js`), with the same default CAs, system's CAs and extra CAs, so a `postgres` or `mysql` target that uses it is checked as `start` would open it. It lives in the session folder of the temporary folder, `d-XXXXXX/session`, never in that of `start`, and the `finally` that removes the temporary folder removes it, after a stop too.

### Checking a target

```mermaid
flowchart TD
    T1["hide: the held values of the project"] --> T2["openTarget of the kind and the target, see src/start.js, with the context of start and signal, a signal of stopSignals"]
    T2 --> TS["say of the context, which the kind may keep: formatSaidLine of the text with every value of hide replaced by hidden in brackets,<br/>on the stream of the project with its other lines, never clipped"]
    T2 --> T3["lifecycle: only target_warn and target_skipped are shown, SHOWN, every value of hide replaced by hidden in brackets"]
    T2 --> T4["onSecrets: hide grows by the target's secrets and formsOf them, before the trial of a tunnel. open: the kind's open, awaited"]
    T4 --> T5{"opened, a stop was asked meanwhile, and the kind has close?"}
    T5 -->|"yes"| T6["closeTarget at once, the result is late"]
    T5 -->|"no"| T7["the result of open"]
    T2 --> T8{"what openTarget gives?"}
    T8 -->|"skipped"| T9["FAIL with the text of the SKIPPED line, hidden, and for a first server that failed: the first server HOST failed: TEXT"]
    T8 -->|"late"| T10["nothing more"]
    T8 -->|"opened"| T11{"a stop was asked?"}
    T11 -->|"yes"| T13
    T11 -->|"no"| T12["runCheck of the kind and the opened entry, with openEnv and its secrets, while holdTunnel holds the gate of its listener"]
    T12 --> T14{"null: a stop came first?"}
    T14 -->|"no"| T15["OK or FAIL with the detail, hidden, then clipped to DETAIL_MAX, 200 characters, OK counts toward N"]
    T14 -->|"yes"| T13["closeTarget: the kind's close when it has one, bounded by limits under closeLimit, else closeMs, then the tunnel"]
    T15 --> T13
```

### runCheck, selectionOf, formsOf and bindOnce

```mermaid
flowchart TD
    R1["runCheck of kind, opened, the context, ms, stopped"] --> R2{"the kind has a doctor hook?"}
    R2 -->|"no"| R3["OK: opened"]
    R2 -->|"yes"| R4["doctor of opened and env, secrets, timeoutMs ms, signal of an AbortController"]
    R4 --> R5{"what comes first?"}
    R5 -->|"a stop"| R6["null"]
    R5 -->|"ms passed"| R7["FAIL: the check did not finish within N seconds"]
    R5 -->|"a throw, or not a boolean ok and a text detail"| R8["FAIL: the check failed"]
    R5 -->|"ok and detail"| R9["ok and detail as given"]
    R6 --> R10["finally: the timer cleared, the signal fired"]
    R7 --> R10
    R8 --> R10
    R9 --> R10
    S1["selectionOf of inventory, options, names: named, namesByKind of the options, the names of the kind flags by kind key"] --> S2{"next name: no kind holds a target of it?"}
    S2 -->|"yes"| S3["ERROR: unknown target NAME, known targets: every name once, or none"]
    S2 -->|"no"| S4["the name joins named under the key of each kind that holds it, a kind without a flag too"]
    S4 --> S2
    S2 -->|"no name left"| S5["chooseTargets with the options and named, and with all when neither --all nor any name was given, never the picker"]
    F1["formsOf of kind, target, secrets"] --> F2["hiddenForms of the kind, none without it or when it throws"]
    B1["bindOnce of address and text"] --> B2["listen, then close: null, or cannot listen on TEXT: MESSAGE.<br/>A connection that arrives meanwhile is destroyed at once, so the close never waits for it"]
```

The exact texts behind labels that had to drop characters: `unknown target "NAME"; known targets: web1, infra` (or `none`), and `cannot listen on HOST:PORT: MESSAGE`.

### Stopping

```mermaid
flowchart TD
    Q1["SIGINT, SIGTERM, SIGHUP: the reason Ctrl-C, terminated or terminal closed, SIGNALS"] --> Q5["requestStop of the reason"]
    Q2["uncaughtException or unhandledRejection, FATAL: error: MESSAGE, or the value itself when it is no Error"] --> Q5
    Q3["an error of stdout: no more is written, the reason output closed"] --> Q5
    Q4["a write that throws: no more is written, the reason output closed"] --> Q5
    Q5 --> Q7{"a stop asked already?"}
    Q7 -->|"yes"| Q8["nothing: the first reason is kept"]
    Q7 -->|"no"| Q9["stopping, the reason kept, every signal that stopSignals gave to an open fires, the promise stopped settles"]
    Q9 --> Q10["the check that runs ends at once with null, its signal fires, an open that runs is awaited, an open that waits on its signal can end,<br/>a target that opened is closed, no other target or project is begun, the temporary folder is removed"]
    Q10 --> Q11["FAIL doctor: stopped: REASON when stdout still works, the last line, exit 1"]
```

## src/exec.js

Runs one program without a shell, with a timeout, a process-group kill, a grace period and output caps (`run`), and builds the small environment it gets (`minimalEnv`). Three options are used only by the command engine: `signal`, an AbortSignal that kills the group at once, `stopAtLimit`, which kills the group as soon as a stream passes `maxBytes`, and `input`, for a client that reads its statement on standard input: a string written whole to a pipe that is then ended. Without `input` standard input is /dev/null, and with `inherit` it is the terminal and `input` is not used. The write never holds up the call: the time limit, the output limit and the signal kill the group as before, and the write error that follows (`EPIPE`) is ignored, as it is when the child exits without reading all of its input; the result is then the exit code and output of the child. One is used only by `execTool`: `tailBytes`, the last bytes of each stream that `run` keeps in a ring (`lastBytes`), whatever `maxBytes` kept, as `stdoutTail` and `stderrTail`; it is 0 by default, and the two fields are then null. `cutOff` is true when the grace period after the exit ended with a stream still open, a child of the program still writing: the streams were destroyed there and did not end on their own, so `execTool` and the brokered command kinds (through `runClient`) drop a path that this cut. Without them `run` behaves as before.

### run

#### run, starting the child

This diagram shows how the child is spawned, its output is collected and its input is written.

```mermaid
flowchart TD
    X1["run of file, args, timeoutMs default 60000, maxBytes default 262144 per stream, env, inherit, cwd, graceMs default 500,<br/>signal, stopAtLimit default false, tailBytes default 0, input"] --> P0{"input is a string and not inherit?"}
    P0 -->|"yes: stdin is a pipe"| X2["spawn: its own process group and piped output,<br/>or the terminal when inherit"]
    P0 -->|"no: stdin is /dev/null, or the terminal when inherit"| X2
    X2 --> X3{"spawn threw?"}
    X3 -->|"yes"| X4["spawnError is the message"]
    X4 --> Z1["continues in: run, finishing"]
    X3 -->|"no"| X5{"inherit?"}
    X5 -->|"no"| X6["collect stdout and stderr with caps, count open streams, and a ring of tailBytes for each stream when tailBytes is over 0"]
    X7["start the timeout timer"]
    X6 --> S1{"a signal given?"}
    X5 -->|"yes"| S1
    S1 -->|"no"| X7
    S1 -->|"yes"| S2{"already aborted?"}
    S2 -->|"yes"| S3["SIGKILL to the group at once"]
    S2 -->|"no"| S4["on abort: SIGKILL to the group, the listener is removed at finish"]
    S3 --> X7
    S4 --> X7
    X7 --> P1{"stdin is a pipe?"}
    P1 -->|"yes"| P2["write input whole and end the pipe, an error of the pipe is ignored:<br/>EPIPE when the child exits without reading all of it, or is killed first"]
    P1 -->|"no"| Z2["continues in: run, waiting for an event"]
    P2 --> Z2
```

#### run, waiting for an event

This diagram shows the timeout, the error event and the exit event.

```mermaid
flowchart TD
    Y0["comes from: run, starting the child, the timer is running"] --> X8{"what happens first?"}
    X8 -->|"timeout"| X9["timedOut, SIGTERM to the group, or to the child if that fails or when inherit"]
    X9 --> X10["after 2 s, SIGKILL the same way"]
    X10 --> X8
    X8 -->|"error event"| X11["spawnError is the message"]
    X11 --> Z3["continues in: run, finishing"]
    X8 -->|"exit event"| X12["record exit code and signal"]
    X12 --> X13{"inherit?"}
    X13 -->|"yes"| X14["wait for the close event, then finish"]
    X13 -->|"no"| X15["start the grace timer"]
    X15 --> X16{"both streams closed before the grace period ends?"}
    X16 -->|"yes"| X17["take the collected output, and the bytes of each ring as stdoutTail and stderrTail, null without rings"]
    X16 -->|"no"| X18["cutOff, destroy both streams, take the collected output and the rings the same way"]
    X17 --> Z3
    X18 --> Z3
    X14 --> Z3
```

#### run, finishing

This diagram shows the single finish step that every path ends in.

```mermaid
flowchart TD
    Y1["comes from: run, starting the child and run, waiting for an event"] --> F1["finish"]
    F1 --> F2{"already finished?"}
    F2 -->|"yes"| F3["nothing more"]
    F2 -->|"no"| F8{"an abort listener was added?"}
    F8 -->|"yes"| F9["remove it from the signal"]
    F8 -->|"no"| F4{"not inherit and the child has a pid?"}
    F9 --> F4
    F4 -->|"yes"| F5["SIGKILL the whole process group, errors ignored"]
    F4 -->|"no"| F6["clear the timers, set durationMs"]
    F5 --> F6
    F6 --> F7["OK: resolve the result, run never rejects"]
```

### Output caps and minimalEnv

```mermaid
flowchart TD
    C1["a chunk arrives on stdout or stderr"] --> C2["add its length to the stream's byte count, and write it to the ring of the stream when there are rings"]
    C2 --> C3{"room left under maxBytes for this stream?"}
    C3 -->|"yes"| C4["keep the part that fits"]
    C3 -->|"no"| C5{"chunk longer than the room?"}
    C4 --> C5
    C5 -->|"yes"| C6["truncated"]
    C6 --> C8{"stopAtLimit?"}
    C8 -->|"yes"| C9["SIGKILL to the group: the child is stopped at the limit"]
    C8 -->|"no"| C7
    C9 --> C7
    C5 -->|"no"| C7["done"]
    E1["minimalEnv of env, extra, own"] --> E2["copy PATH, HOME, LANG, LC_ALL and TMPDIR when set"]
    E2 --> E3{"own?"}
    E3 -->|"yes"| E4["also copy every KSPROXY_ variable"]
    E3 -->|"no"| E5["extra values override"]
    E4 --> E5
```

`lastBytes` of a size is the ring: one buffer of that size, made when `run` starts. Its memory is that size per stream, whatever the program writes.

```mermaid
flowchart TD
    R1["lastBytes of size: a buffer of size bytes, the place at, 0, and the total written, 0"] --> R2["write of a chunk: its last size bytes at most"]
    R2 --> R3["copied from at up to the end of the buffer, and what is left from the start of the buffer"]
    R3 --> R4["at moves on by its length, back to the start past the end, and the total grows by it"]
    R1 --> R5{"bytes: fewer than size written in all?"}
    R5 -->|"yes"| R6["OK: the buffer up to the total, as written"]
    R5 -->|"no"| R7["OK: the buffer from at to its end, then from its start up to at: the last size bytes in order"]
```

## src/inventory.js

Reads and validates an inventory file, inventory.json or projects/NAME.json for a project (`loadInventory`, `validateInventory`) and throws an `InventoryError` that names the entry and field; `sampleInventory` builds, from the `sample` of each kind in list order, what `ksproxy init` writes; a kind whose sample is empty (`sqlite`) gets no list there. Each kind validates its own entries; those checks are drawn in the section of the kind. The `reviewers` block and each target's `review` are checked as drawn in "Reviewers and the review of a target". The `extraCaFiles` list, the CA files of a proxy that every TLS connection trusts as well, is checked by `checkExtraCaFiles`; `src/trust.js` reads the files.

### sampleInventory

```mermaid
flowchart TD
    S1["sampleInventory of taken, an empty set when not given"] --> S2["next kind, in list order"]
    S2 --> S0{"its sample is empty?"}
    S0 -->|"yes, today sqlite"| S7["the kind is left out: no list under its key, so ksproxy init writes nothing for it"]
    S0 -->|"no"| S3{"the kind has freeSample?"}
    S3 -->|"no"| S4["its sample, as it is"]
    S3 -->|"yes, today kubernetes"| S5["freeSample of taken: its sample with each port moved past the ports in taken"]
    S4 --> S6["OK: one list under the key of each kind that has a sample"]
    S5 --> S6
```

### loadInventory and the top level

```mermaid
flowchart TD
    L1["loadInventory of file and initHint, ksproxy init when not given"] --> L2{"readLimitedFile of the file without pipes, see src/trust.js, as UTF-8 text: works?"}
    L2 -->|"ENOENT"| E1["ERROR: inventory not found: FILE, run: the initHint, for a project ksproxy init --project NAME"]
    L2 -->|"another error"| E2["ERROR: cannot read inventory FILE: its message"]
    L2 -->|"a FileProblem: a folder, any pipe or a device, at once, or over 4 MiB"| E8["ERROR: cannot read inventory FILE: is not a regular file, or: is larger than 4 MiB"]
    L2 -->|"yes"| L3{"valid JSON?"}
    L3 -->|"no"| L4{"the text holds a backslash before a star, the backslash not itself after a backslash?"}
    L4 -->|"no"| E3["ERROR: inventory FILE is not valid JSON: the parser message"]
    L4 -->|"yes"| E7["ERROR: the same, ending in: in the inventory file a backslash is written twice: two backslashes and a star"]
    L3 -->|"yes"| V1["validateInventory"]
    V1 --> V2{"an object?"}
    V2 -->|"no"| E4["ERROR: top level must be an object"]
    V2 -->|"yes"| V3{"only the key of each kind in the list (all fourteen), reviewers and extraCaFiles?"}
    V3 -->|"no"| E5["ERROR: unknown key"]
    V3 -->|"yes"| V4{"the key of each kind in the list absent or an array?"}
    V4 -->|"no"| E6["ERROR: KIND must be an array"]
    V4 -->|"yes"| V7["reviewers first, then checkExtraCaFiles, see the diagrams below"]
    V7 --> V5["for each kind in list order and each of its entries: checkCommon, then maxOutputKiB, the same for every kind"]
    V5 --> V8{"maxOutputKiB absent, or checkInteger: an integer from DEFAULT_OUTPUT_KIB, 256, to MAX_OUTPUT_KIB, 4096?"}
    V8 -->|"no"| E8["ERROR: KIND NAME: maxOutputKiB: must be an integer from 256 to 4096"]
    V8 -->|"yes"| V10["takeTunnel, see the tunnel diagram below"]
    V10 --> V9["the validate of that kind on the entry without maxOutputKiB and tunnel, each review checked against the reviewers,<br/>ports checked across the whole file, then maxOutputKiB added to the target when it was given, then the route kept"]
    V9 --> V6["OK: one list per kind in list order, the reviewers and extraCaFiles, the routes kept beside this inventory"]
```

### checkExtraCaFiles

```mermaid
flowchart TD
    C1["checkExtraCaFiles of the extraCaFiles value, after the reviewers"] --> C2{"absent?"}
    C2 -->|"yes"| C3["OK: an empty list, nothing else changes"]
    C2 -->|"no"| C4{"a list?"}
    C4 -->|"no"| E1["ERROR: inventory: extraCaFiles: must be a list of paths"]
    C4 -->|"yes"| C5{"empty?"}
    C5 -->|"yes"| E2["ERROR: inventory: extraCaFiles: must name at least one file"]
    C5 -->|"no"| C6["next entry N, in order"]
    C6 --> C7["absolutePath at inventory: extraCaFiles of N, in the src/checks.js section, then path.resolve"]
    C7 -->|"not a text, or empty"| E3["ERROR: inventory: extraCaFiles of N: must be a non-empty path"]
    C7 -->|"neither absolute nor after ~/"| E4["ERROR: inventory: extraCaFiles of N: must be an absolute path or start with ~/"]
    C7 -->|"OK"| C8{"an earlier entry M gave the same path?"}
    C8 -->|"yes"| E5["ERROR: inventory: extraCaFiles of N: names the same file as extraCaFiles of M"]
    C8 -->|"no"| C9["written: the text as written, for the messages, path: the absolute path"]
    C9 --> C10{"more entries?"}
    C10 -->|"yes"| C6
    C10 -->|"no"| C11["OK: the list of written and path, kept on the inventory as extraCaFiles"]
```

The real texts write the position in square brackets, `extraCaFiles[1]`, and the second refusal ends in `start with "~/"`. The files are not read here: `readExtraCas` in `src/trust.js` reads them, and `everySecretFile` in `src/projects.js` keeps local targets away from them.

### The tunnel of an entry: takeTunnel and tunnelProblem

```mermaid
flowchart TD
    T1["takeTunnel of the kind, the entry without maxOutputKiB, and where"] --> T2{"the kind is brokered?"}
    T2 -->|"no: ssh and local refuse tunnel as an unknown key, kubernetes checks its own"| T3["the entry goes to the kind as it is, no route"]
    T2 -->|"yes"| T4["tunnel taken off the entry"]
    T4 --> T5{"tunnel given?"}
    T5 -->|"no"| T6["the entry without it, no route"]
    T5 -->|"yes"| T7{"the kind has tunnelTo, a service behind the route, or tunnelRuns true, a client on its last server?"}
    T7 -->|"no"| E1["ERROR: KIND NAME: this kind cannot use a tunnel"]
    T7 -->|"yes"| T8["checkTunnel of tunnel at where, drawn in the src/kinds/engines/tunnel.js section"]
    T8 -->|"refused"| E2["ERROR: KIND NAME: tunnel, the reason of checkTunnel"]
    T8 -->|"OK"| T9["the entry without it, and the route: host and jumps"]
    T9 --> T10["the validate of the kind, then maxOutputKiB, as above"]
    T10 --> T11{"the kind has tunnelProblem?"}
    T11 -->|"no"| T13
    T11 -->|"yes"| T12{"tunnelProblem of the target, pure, no secret, gives a text?"}
    T12 -->|"yes"| E3["ERROR: KIND NAME: tunnel: that text"]
    T12 -->|"no"| T13["the route, frozen, kept under KIND:NAME in a map outside the inventory and its targets,<br/>so no copy or text of either holds it"]
```

Two kinds give `tunnelProblem` today: `mysql`, which refuses `"tls": "verify"` through a tunnel, and `sqlite`, a client on the last server, which refuses `"readOnly": false` there.

### tunnelRoute

```mermaid
flowchart TD
    R1["tunnelRoute of inventory, kind key and name"] --> R2{"an inventory that validateInventory gave, the same object?"}
    R2 -->|"no, a copy included"| E1["THROWS: tunnelRoute: not an inventory that validateInventory gave, so a lost route never looks like none"]
    R2 -->|"yes"| R3{"a route kept under KIND:NAME?"}
    R3 -->|"yes"| R4["OK: the frozen host and jumps"]
    R3 -->|"no"| R5["OK: null, the target has no tunnel"]
```

### Reviewers and the review of a target

```mermaid
flowchart TD
    R1["checkReviewers of reviewers"] --> R2{"absent?"}
    R2 -->|"yes"| R3["OK: no reviewers"]
    R2 -->|"no"| R4{"an object, each name matching the target name pattern?"}
    R4 -->|"no"| E1["ERROR: reviewers or the name is wrong"]
    R4 -->|"yes"| R5{"each entry an object with only baseUrl, model, keyEnv, timeoutSeconds, maxCalls?"}
    R5 -->|"no"| E2["ERROR: must be an object, or unknown key"]
    R5 -->|"yes"| R6{"checkServiceUrl of baseUrl at REVIEWER: baseUrl, in the src/checks.js section: http or https for any host, with no warning for plain http,<br/>no user name, password, query or fragment?"}
    R6 -->|"no"| E3["ERROR: baseUrl must be a URL of that kind"]
    R6 -->|"yes"| R7{"model 1 to 200 printable characters without spaces?"}
    R7 -->|"no"| E4["ERROR: model must match"]
    R7 -->|"yes"| R8{"keyEnv absent?"}
    R8 -->|"no"| R8b["checkSecretVariable of keyEnv at REVIEWER: keyEnv, holding the key, in the src/checks.js section"]
    R8b -->|"refused"| E5["ERROR: keyEnv must be the name of an environment variable, or is a variable the session needs"]
    R8b -->|"OK"| R9
    R8 -->|"yes"| R9{"checkInteger: timeoutSeconds absent or 1 to 60, maxCalls absent or 1 to 100000?"}
    R9 -->|"no"| E6["ERROR: must be an integer in range"]
    R9 -->|"yes"| R10["OK: baseUrl with a trailing slash, keyEnv or null, timeoutSeconds default 10, maxCalls default 200"]
```

The review block of one target is checked by `checkReview`, drawn in the `src/checks.js` section.

## src/kinds/index.js

The ordered list of kinds and the lookups the core uses. The order is `ssh`, `kubernetes`, `local`, `http`, `command`, `elasticsearch`, `rabbitmq`, `redis`, `postgres`, `mysql`, `sqlite`, `mongodb`, `kafka`, `mcp`: the order of opening, of the session file, of the agent notes and of the tools. The core reads `KINDS` when a function is called, so a test may add a kind to it. `kindByKey`, `kindByFlag` and `kindByTool` return the kind for a name, or `undefined`. A kind may have no `flag`: `flaggedKinds` gives the kinds that have one, for every place of the command line that loops over the kind flags, and `cliName` gives the name `ksproxy check` takes, the flag or else the key, with `kindByCliName` to find the kind for it. `secretFilesOf` of a validated inventory collects the files that hold credentials, over every kind that has `secretFiles` and over all of its inventory entries, not only the selected ones, so that no kind reads another kind's entries. `everySecretFile` in `src/projects.js` adds to them the files of every other inventory file.

```mermaid
flowchart TD
    K1["KINDS: ssh, kubernetes, local, http, command, elasticsearch, rabbitmq, redis, postgres, mysql, sqlite, mongodb, kafka, mcp, in this order"] --> K2["kindByKey of key: the first kind with that key, else undefined"]
    K1 --> K3["kindByFlag of flag: the first kind that has a flag and whose flag it is, else undefined: a kind without a flag is never found, not even for undefined"]
    K1 --> K7["flaggedKinds: the kinds that have a flag, in list order, a new array at each call"]
    K1 --> K8["cliName of a kind: its flag, or its key for a kind without a flag"]
    K8 --> K9["kindByCliName of name: the first kind whose cliName it is, else undefined, for ksproxy check"]
    K1 --> K5["kindByTool of name: the first kind whose tool has that name, else undefined"]
    K1 --> K6["secretFilesOf of inventory: for each kind in list order, secretFiles of its inventory entries, or nothing when it has none,<br/>today the kubeconfig of every cluster entry"]
```

## src/kinds/ssh/index.js

The ssh kind as a plain object: key `ssh`, flag `ssh`, log label `ssh`, word `ssh` in `REFUSED (ssh NAME)`, noun `ssh server`, count noun `server(s)`, and the tool `ssh_exec` with its argument names `server` and `command` and its definition for `tools/list`. The mechanics are in `src/kinds/ssh/master.js`.

The kind also holds `sample` (the entry written by `ksproxy init`), `hint` (the text beside the name in the menu: the host, then a dash and the description when there is one), `validate` (the checks of one ssh entry, below), and for a call `decide` (the function `decideSsh`), `wordsNotForReview`, `command`, `state` and `checkExtra`, and for a session `reapStale`, `prepare`, `openingMessage`, `open`, `close` with `closeLimit`, `record`, `sessionFiles`, `downMessage` and `backMessage`, each drawn below.

```mermaid
flowchart TD
    S1["the ssh kind object"] --> S2["names: key, flag, label, word, noun, countNoun"]
    S1 --> S3["tool: name ssh_exec, nameKey server, detailKey command, detailIsArray false, definition"]
```


### ssh entries and checkJumps

The shared checks (`checkCommon`, `checkKeys`, `checkHost`, `checkAllow`, `checkReview`) are drawn in the `src/checks.js` section. `validate` of this kind runs after `checkCommon`; `checkJumps` is private to this file.

#### ssh entries, keys, host and allow

This diagram shows the checks of an ssh entry that come before the jumps.

```mermaid
flowchart TD
    S0["checkCommon, see src/checks.js, run by validateInventory"] --> S1{"ssh: only the keys name, host, jumps, description, allow, review?"}
    S1 -->|"no"| E5["ERROR: unknown key"]
    S1 -->|"yes"| S2{"host a string of letters, digits, dot, underscore, at and dash,<br/>starting with a letter or digit?"}
    S2 -->|"no"| E6["ERROR: host must match, no leading dash"]
    S2 -->|"yes"| A1["checkAllow, any allowed"]
    A1 --> Z1["continues in: checkJumps and the review"]
```

#### checkJumps and the review

This diagram shows the checks of the jumps and the review that end the validation of an ssh entry.

```mermaid
flowchart TD
    Y0["comes from: ssh entries, keys, host and allow"] --> J1{"ssh entry with a jumps key?"}
    J1 -->|"no"| J9["OK: no jumps in the validated target"]
    J1 -->|"yes"| J2{"a list of 1 to 5 entries?"}
    J2 -->|"no"| E11["ERROR: jumps must be a list of 1 to 5 ssh commands"]
    J2 -->|"yes"| J3{"allow is any?"}
    J3 -->|"yes"| E12["ERROR: a target with jumps needs a list of rules, not any"]
    J3 -->|"no"| J4["next entry, index J"]
    J4 --> J4a{"a string that is not blank?"}
    J4a -->|"no"| E14["ERROR: jumps[J] must be an ssh command, for example 'ssh -i .ssh/key user@server'"]
    J4a -->|"yes"| J4b{"contains a tilde?"}
    J4b -->|"yes"| E15["ERROR: jumps[J] a tilde is not allowed, a path without a leading slash starts in the home folder of that login"]
    J4b -->|"no"| J4c["tokenizeSshCommand, then parseJump"]
    J4c --> J5{"passes?"}
    J5 -->|"no"| E13["ERROR: jumps index and the error text"]
    J5 -->|"yes"| J4d{"more entries?"}
    J4d -->|"yes"| J4
    J4d -->|"no"| J6["OK: jumps, each entry as its words joined by single spaces"]
    J6 --> J7["checkReview with kind ssh, see the reviewers diagram"]
    J9 --> J7
    J7 --> J8["OK: ssh target with jumps and review when present"]
```

The checks run in this order for an ssh entry: `checkCommon`, `checkKeys`, `checkHost`, `checkAllow`, `checkJumps`, then `checkReview`, so a jumps error is reported before a review error. The jumps messages read `WHERE: jumps[J]: must be an ssh command, for example "ssh -i .ssh/key user@server"` and `WHERE: jumps[J]: "~" is not allowed; a path without a leading "/" starts in the home folder of that login`, where WHERE names the entry.

### decideSsh

`decide` of this kind. `execTool` and `ksproxy check` call it with the target, the command as one string, and env, which it uses only for the command in the refusal of jumps that are not usable: `startCommand` of env, `ksproxy start` or `ksproxy start --project NAME`.

```mermaid
flowchart TD
    D1["decideSsh of target, command and env"] --> J0["jumpPrefix of the jumps, once"]
    J0 --> J2{"the prefix is null?"}
    J2 -->|"yes"| R3["REFUSE: jumps not usable, the reason asks the user to restart startCommand of env, no unmatched mark, no argv"]
    J2 -->|"no"| J1{"the target has a jumps key?"}
    J1 -->|"no"| D2{"allow is any?"}
    J1 -->|"yes"| J3{"allow is any?"}
    J3 -->|"yes"| R4["REFUSE: allowlist is 'any', no unmatched mark, no argv"]
    J3 -->|"no"| D2
    D2 -->|"yes"| D3["checkRawSshCommand"]
    D3 --> D4{"AllowError?"}
    D4 -->|"yes"| R1["REFUSE: its short reason"]
    D4 -->|"no"| A1["ALLOW: rule any, the command as written"]
    D2 -->|"no"| D5["tokenizeSshCommand"]
    D5 --> D6{"AllowError?"}
    D6 -->|"yes"| R1
    D6 -->|"no"| J4{"the target has jumps, and a token starts with an equals sign or contains two equals signs or a colon and an equals sign?"}
    J4 -->|"yes"| R5["REFUSE: unsafe '=' word, no unmatched mark, no argv"]
    J4 -->|"no"| D7["decide of tokens and allow"]
    D7 --> D8{"allowed?"}
    D8 -->|"no"| R2["REFUSE: allowlist is empty, or not on allowlist, marked as no rule matched, with the tokens and the prefix when it is not empty"]
    D8 -->|"yes"| A2["ALLOW: the rule, the tokens joined by single spaces, and the prefix when it is not empty"]
    D5 -->|"an error that is not an AllowError"| R6["rethrown: callTool answers internal error: MESSAGE, isError"]
```

The `try` covers `checkRawSshCommand`, `tokenizeSshCommand` and `decide`: only an `AllowError` becomes a refusal, any other error is rethrown. The short reasons of the three refusals made here are `jumps not usable`, `allowlist is "any"` and `unsafe "=" word`, the last with the reason `a word may not start with "=" or contain "==" or ":=" on a target with jumps`. `decideSsh` works out `jumpPrefix` once and puts it on the decision as `prefix` only when it is not empty (an allowed decision, and a refusal that no rule matched); a decision after a reviewer approval keeps it, and `command` and `checkExtra` only read `decision.prefix`.

### wordsNotForReview

`reviewWordsProblem` in `src/tools.js` calls it after its own three checks, so these rules come after the word count, the word length and the loose characters. The words reach a login shell on the server; the tokenizer already keeps out quotes, a tilde, globs and braces, so only an assignment and the words that zsh may rewrite remain.

```mermaid
flowchart TD
    WP8["wordsNotForReview of argv"] --> WP9{"a word starts with an equals sign?"}
    WP9 -->|"yes"| WP10["problem: a word starts with '=', which the server's shell may expand"]
    WP9 -->|"no"| WP11{"a word contains two equals signs, or a colon and an equals sign?"}
    WP11 -->|"yes"| WP13["problem: a word contains '==' or ':=', which the server's shell may rewrite"]
    WP11 -->|"no"| WP14{"the first word contains an equals sign?"}
    WP14 -->|"yes"| WP15["problem: the first word sets an environment variable on the server"]
    WP14 -->|"no"| WP12["OK: null, the words may be shown"]
```

The problem texts for the two equals rules read `a word starts with "=", which the server's shell may expand` and `a word contains "==" or ":=", which the server's shell may rewrite`.

### command, state and checkExtra

```mermaid
flowchart TD
    C1["command of target, decision, dir and env"] --> C2["the decision's command, after the decision's prefix and a space when it has one"]
    C2 --> C3["OK: program sshBin, args execArgs of the session ssh_config, the target name and that command,<br/>options env minimalEnv of env"]
    S1["state of target and env"] --> S2{"checkMaster on the recorded socket and host?"}
    S2 -->|"yes"| S3["up"]
    S2 -->|"no"| S4["down"]
    E1["checkExtra of target and decision, for an allowed ksproxy check"] --> E2{"the decision has a prefix?"}
    E2 -->|"no"| E3["OK: no line"]
    E2 -->|"yes"| E4["OK: one line, sent to HOST: the prefix and the command, the exact remote string"]
```

### The session: reapStale, prepare, open, close, record and the files

What `start` calls for this kind, drawn in diagrams 2a to 5 of Part 1. An opened ssh target is kept as `{ kind, target, socket, pid }`: `pid` is the pid of its shared connection that `openMaster` gave, or null, and `close` gives it to `closeMaster`.

```mermaid
flowchart TD
    R1["reapStale of the socket folder and env, after the cluster proxies are stopped"] --> R2["closeStaleSockets of src/kinds/ssh/master.js: every leftover socket closed, the tunnel sockets of clusters included"]
    R2 --> R3["OK: no line to print"]
    P1["prepare of the selected ssh targets and env"] --> P2["socketPath ssh-NAME for each, in inventory order"]
    P2 --> P3{"a path over 83 bytes, the limit of an ssh master socket?"}
    P3 -->|"yes"| P4["thrown: start prints the error, exit 1"]
    P3 -->|"no"| P5["OK: the socket path by target name"]
    M1["openingMessage of a target"] --> M2{"the target has jumps?"}
    M2 -->|"no"| M3["the host"]
    M2 -->|"yes"| M4["the host, then 1 jump, or then N jumps"]
    O1["open of a target, with its prepared socket"] --> O2["openMaster on that socket, to the host only, the jumps are not tried"]
    O2 --> O3{"ok?"}
    O3 -->|"yes"| O4["OK: extras with the socket and the pid that openMaster gave, or null"]
    O3 -->|"no"| O5["not ok, with the ssh error"]
    C1["close of an opened target, closeLimit sshCloseMs, closeMs 15000, no onCloseTimeout"] --> C2["closeMaster of the socket, the host and the pid"]
    D1["record of an opened target"] --> D2["kind, name, description, allow, host, jumps when the inventory has it, socket, state up, review true when reviewed"]
    F1["sessionFiles of the opened ssh targets"] --> F2["ssh_config: sshConfigText of their names and sockets, also when there are none"]
    H1["downMessage"] --> H2["connection lost"]
    H3["backMessage"] --> H4["connection is back"]
```

### doctor

What `ksproxy doctor` asks of an opened ssh target, `{ kind, target, socket, pid }`, after `open` and before `close`. Nothing is run on the server.

```mermaid
flowchart TD
    D1["doctor of the opened target and the context env"] --> D2{"checkMaster on the recorded socket and host?<br/>it asks the control connection, it runs no command"}
    D2 -->|"yes"| D3["OK: ok true, detail connected"]
    D2 -->|"no"| D4["ok false, detail the connection is gone,<br/>also when the ssh program is missing"]
```

### Agent notes of an ssh server

`toolBullet` is the line in the Tools list of AGENT.md. `agentSection` of a session target is the ssh section of AGENT.md; the shared reviewed line comes from `src/kinds/shared.js`.

```mermaid
flowchart TD
    S0["toolBullet: ssh_exec with server, command and timeout_seconds, run one command on an ssh server"]
    S1["agentSection of the session target: heading with name and description when present,<br/>tool ssh_exec, allowed commands by describeAllow"] --> S2{"allow is any?"}
    S2 -->|"no"| S3["add the plain-words rule and the meaning of star and three dots"]
    S2 -->|"yes"| H1{"the target has jumps?"}
    S3 --> H1
    H1 -->|"yes"| H2["add the fixed line: reached through a further ssh step the user set up, the command runs on the final server"]
    H1 -->|"no"| S4{"review is true?"}
    H2 --> S4
    S4 -->|"yes"| S5["add REVIEWED: a command not on the list is reviewed before it runs and may be refused"]
    S4 -->|"no"| S6["section done"]
    S5 --> S6
```

## src/kinds/kubernetes/index.js

The Kubernetes kind as a plain object: key `kubernetes`, flag `kube`, log label `kube`, word `kube`, noun `cluster`, count noun `cluster(s)`, and the tool `kubectl` with the argument names `cluster` and `args` (an array) and its definition. The mechanics are in `src/kinds/kubernetes/cluster.js`.

The kind also holds `sample`, `hint` (the kubeconfig path, then a dash and the description) and `validate` (the checks of one cluster entry, below). It takes `seenPorts` from the context, so a port is unique across the whole inventory. For a call it holds `decide` (the function `decideKube`), `notForReview`, `command`, `state` and `scrubText`, and `secretFiles` gives the kubeconfig of every cluster entry, which `secretFilesOf` hands to `ksproxy check` and to `start` for local targets. For a session it holds `reapStale`, `prepare`, `openingMessage`, `open`, `close` with `closeLimit` and `onCloseTimeout`, `record`, `sessionFiles`, `downMessage` and `backMessage`.

```mermaid
flowchart TD
    S1["the kubernetes kind object"] --> S2["names: key, flag, label, word, noun, countNoun"]
    S1 --> S3["tool: name kubectl, nameKey cluster, detailKey args, detailIsArray true, definition"]
```

### The ports: ports, freeSample and nextFree

`sample` is the list `SAMPLE`, one cluster with the proxy port 8001 and the tunnel port 16443. `ports` lets the core keep two inventory files from sharing a port (`usedPorts` and `portProblem` in `src/projects.js`), and `freeSample` lets `ksproxy init` write a sample that shares none. `nextFree` is private to this file.

```mermaid
flowchart TD
    P1["ports of entries: validated targets, entries of another file read as JSON, or targets of a session file"] --> P2["for each entry: its proxyPort, then the localPort of its tunnel, undefined when it has none"]
    P2 --> P3["OK: that list, the core keeps the integers, a session target has no tunnel port"]
    F1["freeSample of taken"] --> F2["used: a copy of taken, so taken is not changed"]
    F2 --> F3["for the entry of SAMPLE: proxyPort is nextFree of 8001, then the tunnel localPort is nextFree of 16443"]
    F3 --> F4["OK: a copy of the sample with those two ports"]
    N1["nextFree of port and used"] --> N2{"used holds the port?"}
    N2 -->|"yes"| N3["the next port up"]
    N3 --> N2
    N2 -->|"no"| N4["add it to used, so the tunnel port never takes the proxy port, OK: that port"]
```


### Kubernetes entries

#### Kubernetes entries, keys, kubeconfig and port

This diagram shows the checks of the keys, the kubeconfig path and the proxy port.

```mermaid
flowchart TD
    K0["checkCommon, run by validateInventory"] --> K1{"only the keys name, kubeconfig, proxyPort,<br/>tunnel, manifestRoots, description, allow, review?"}
    K1 -->|"no"| E0["ERROR: unknown key"]
    K1 -->|"yes"| K2{"absolutePath of kubeconfig: a non-empty string, absolute after expanding a leading tilde?"}
    K2 -->|"no"| E1["ERROR: kubeconfig must be a non-empty path, or absolute or start with tilde slash"]
    K2 -->|"yes"| K3{"checkPort of proxyPort: an integer from 1024 to 65535?"}
    K3 -->|"no"| E2["ERROR: proxyPort must be an integer between 1024 and 65535"]
    K3 -->|"yes"| K4{"port already used in the file?"}
    K4 -->|"yes"| E3["ERROR: port is already used elsewhere in the inventory"]
    K4 -->|"no"| K5{"tunnel present?"}
    K5 -->|"yes"| Z1["continues in: Kubernetes entries, the tunnel"]
    K5 -->|"no"| Z2["continues in: Kubernetes entries, manifestRoots, allow and review"]
```

#### Kubernetes entries, the tunnel

This diagram shows the checks of the tunnel object.

```mermaid
flowchart TD
    Y0["comes from: Kubernetes entries, keys, kubeconfig and port, a tunnel is present"] --> T1{"an object with only host, localPort and remote?"}
    T1 -->|"no"| E4["ERROR: tunnel must be an object, or unknown key"]
    T1 -->|"yes"| T2{"host valid as for ssh?"}
    T2 -->|"no"| E5["ERROR: tunnel.host must match"]
    T2 -->|"yes"| T3{"localPort valid and unused, as for proxyPort?"}
    T3 -->|"no"| E6["ERROR: tunnel.localPort, as for proxyPort"]
    T3 -->|"yes"| T4{"remote is host colon port, port from 1 to 65535?"}
    T4 -->|"no"| E7["ERROR: tunnel.remote must be host:port"]
    T4 -->|"yes"| Z3["continues in: Kubernetes entries, manifestRoots, allow and review"]
```

#### Kubernetes entries, manifestRoots, allow and review

This diagram shows the last checks of a cluster entry and the target it produces.

```mermaid
flowchart TD
    Y1["comes from: Kubernetes entries, keys, kubeconfig and port, or the tunnel"] --> K6{"manifestRoots present?"}
    K6 -->|"yes"| M1{"an array of paths, each absolute after expanding a leading tilde?"}
    M1 -->|"no"| E8["ERROR: manifestRoots must be an array, or a path error"]
    M1 -->|"yes"| K7["checkAllow, any allowed"]
    K6 -->|"no"| K7
    K7 --> K10["checkReview"]
    K10 --> K8["OK: kubernetes target with tunnel or null and manifestRoots or empty"]
```

### decideKube and notForReview

```mermaid
flowchart TD
    K1["decideKube of target and args"] --> K2["hardRefusalDetail with manifestRoots, or an empty list"]
    K2 --> K3{"a hard refusal?"}
    K3 -->|"yes"| R1["REFUSE: its short reason"]
    K3 -->|"no"| K4["decide of args and allow"]
    K4 --> K5{"allowed?"}
    K5 -->|"yes"| A1["ALLOW: the rule, or any"]
    K5 -->|"no"| R2["REFUSE: allowlist is empty, or not on allowlist, marked as no rule matched, with the args"]
    N1["notForReview of argv, called by reviewRoute after reviewWordsProblem"] --> N2{"the first argument is in READ_VERBS?"}
    N2 -->|"yes"| N3["OK: null, it may be reviewed"]
    N2 -->|"no"| N4["reason: only read verbs are reviewed, and VERB is not one"]
```

### command, state and scrubText

```mermaid
flowchart TD
    C1["command of target, decision, dir, env and the input"] --> C2["OK: program kubectlBin, args kubectlArgs of the session kubeconfig, the target name,<br/>and the decision's argv after a review, else the input args,<br/>options env minimalEnv plus KUBECONFIG the session kubeconfig, KUBERC off, KUBECTL_KUBERC false"]
    S1["state of target"] --> S2{"portListening on the proxy port?"}
    S2 -->|"no"| S3["down"]
    S2 -->|"yes"| S4["the recorded state, not probed again"]
    X1["scrubText of text and the cluster targets of the session"] --> X2["each cluster with an integer proxyPort, in session order"]
    X2 --> X3["127.0.0.1 or localhost, a colon and the port,<br/>not followed by a digit, becomes proxy in angle brackets"]
```

### doctor

What `ksproxy doctor` asks of an opened cluster, `{ kind, target, handle }`: the one fixed read, `GET /version`, through the proxy that `open` started. The port is the `proxyPort` of the target; the context gives the time limit and the stop signal.

```mermaid
flowchart TD
    D1["doctor of the opened cluster and the context timeout and signal"] --> D2["versionCheck of the proxy port, see src/kinds/kubernetes/cluster.js"]
    D2 --> D3["OK: its ok and detail, never a throw"]
```

### The session: reapStale, prepare, open, close, record and the files

What `start` calls for this kind, drawn in diagrams 2a to 5 of Part 1. An opened cluster is kept as `{ kind, target, handle }`, the handle being what `openCluster` returned. `downMessage` is private to this file and is also the `downMessage` of the kind.

```mermaid
flowchart TD
    R1["reapStale of the socket folder, first of all kinds"] --> R2["reapStaleProxies of src/kinds/kubernetes/cluster.js"]
    R2 --> R3{"any proxy signalled?"}
    R3 -->|"yes"| R4["one line: closed N proxy process(es) left by an earlier run"]
    R3 -->|"no"| R5["no line"]
    P1["prepare of the selected clusters and env"] --> P2["socketPath tun-NAME for each cluster with a tunnel, only to check its length, openCluster builds it again"]
    P2 --> P3{"a path over 83 bytes, the limit of an ssh master socket?"}
    P3 -->|"yes"| P4["thrown: start prints the error, exit 1"]
    P3 -->|"no"| P5["OK: nothing prepared"]
    M1["openingMessage of a target"] --> M2["port PORT"]
    O1["open of a target, the session folder and env"] --> O2["openCluster, see src/kinds/kubernetes/cluster.js"]
    O2 --> O3{"ok?"}
    O3 -->|"no"| O4["not ok, with the error"]
    O3 -->|"yes"| O5{"state from probeVersion up?"}
    O5 -->|"yes"| O6["OK: extras with the handle"]
    O5 -->|"no"| O7["OK: extras with the handle, and warn: downMessage of the target and that state"]
    C1["close of an opened cluster, closeLimit kubeCloseMs, closeMs 20000"] --> C2["closeCluster of the handle"]
    C3["onCloseTimeout of an opened cluster, when its limit passes"] --> C4["SIGKILL to the proxy child"]
    D1["record of an opened cluster"] --> D2["kind, name, description, allow, proxyPort, manifestRoots, tunnel and state from the handle, review true when reviewed"]
    F1["sessionFiles of the opened clusters"] --> F2["kubeconfig: kubeconfigText of their names and proxy ports, also when there are none"]
    H1["downMessage of a target and a state"] --> H2{"state?"}
    H2 -->|"auth"| H3["token rejected by the cluster, used only by the WARN when the cluster is opened"]
    H2 -->|"fail"| H4["cluster did not answer, see kube-NAME.log, used only by the WARN when the cluster is opened"]
    H2 -->|"anything else"| H5["proxy is not answering, the only message the health loop gives for a cluster"]
    B1["backMessage"] --> B2["connection is back"]
```

A cluster that opened with auth or fail starts as down, so the health loop raises no DOWN for it, and it raises UP never.

### Agent notes of a cluster

`toolBullet` is the line in the Tools list of AGENT.md. `agentSection` of a session target is the Kubernetes section of AGENT.md.

```mermaid
flowchart TD
    K0["toolBullet: kubectl with cluster, args and timeout_seconds, run kubectl against a cluster"]
    K1["agentSection of the session target: heading, tool kubectl, allowed commands,<br/>args array, separate short flags, verb and flag lists, output formats"] --> K2{"manifestRoots not empty?"}
    K2 -->|"yes"| K3["file flags take one regular file inside the listed roots"]
    K2 -->|"no"| K4["file flags are refused"]
    K3 --> K5{"state is not up?"}
    K4 --> K5
    K5 -->|"yes"| K6["add the connection state: calls may fail"]
    K5 -->|"no"| K8{"review is true?"}
    K6 --> K8
    K8 -->|"yes"| K9["add REVIEWED, the same reviewed line"]
    K8 -->|"no"| K7["section done"]
    K9 --> K7
```

## src/kinds/local/index.js

The local kind as a plain object: key `local`, flag `local`, log label `loc`, word `local`, noun `local target`, count noun `folder(s)`, and the tool `local_exec` with the argument names `target` and `command` and its definition. The mechanics are in `src/kinds/local/folder.js`.

The kind also holds `sample`, `hint` (the folder, then a dash and the description), `validate` (the checks of one local entry, below) and `ruleWarnings`; `entryParts`, `checkProtect`, `checkPaths`, `checkPrograms` and `checkRegexRules` are private to this file. For a call it holds `decide` (the function `decideLocal`, with `usableRule`, `ruleProblem`, `unlisted`, `regexProgram` and `regexProblem`), `reviewServerCheck`, `command`, `state`, `scrubDirs` and `forCheck`, and for a session `openingMessage`, `open` (with `named`), `record`, `downMessage` and `backMessage`, each drawn below. What the `programs` and `paths` lists add to a call is in `src/kinds/local/scope.js`, and the `paths` check itself in `src/kinds/local/folder.js`.

```mermaid
flowchart TD
    S1["the local kind object"] --> S2["names: key, flag, label, word, noun, countNoun"]
    S1 --> S3["tool: name local_exec, nameKey target, detailKey command, detailIsArray false, definition"]
```


### Local entries

```mermaid
flowchart TD
    L0["checkCommon, run by validateInventory"] --> L1{"only the keys name, cwd, description, allow, review, protect, paths, programs?"}
    L1 -->|"no"| E0["ERROR: unknown key"]
    L1 -->|"yes"| L2{"cwd a non-empty string, absolute after expanding a leading tilde?"}
    L2 -->|"no"| E1["ERROR: cwd must be a non-empty path, or absolute or start with tilde slash"]
    L2 -->|"yes"| L3["cwd normalised with path.resolve"]
    L3 --> L4["checkAllow, any not allowed, every word rule must start with the program,<br/>so the rule star and three dots is an error too"]
    L4 --> L8["checkRegexRules: see its diagram"]
    L8 --> L6["checkReview, programs required"]
    L6 --> L7["protect: checkProtect, see its diagram"]
    L7 --> L10["paths: checkPaths, see its diagram"]
    L10 --> L11["programs: checkPrograms, see its diagram"]
    L11 --> L5["OK: local target"]
```

### checkRegexRules and regexProgram

A regex rule of a local target names its program literally at its start: after an optional `^`, letters, digits, `_`, `/`, `-` and `\.` (an escaped dot), then a space, the end, or a `$` that ends the pattern.

```mermaid
flowchart TD
    K1["checkRegexRules of allow and WHERE"] --> K2["next rule, index N"]
    K2 --> K3{"isRegexRule and regexProgram is null?"}
    K3 -->|"yes"| KE1["ERROR: WHERE: allow[N]: a regex rule of a local target must start with the program name"]
    K3 -->|"no"| K4{"more rules?"}
    K4 -->|"yes"| K2
    K4 -->|"no"| K5["OK"]
    G1["regexProgram of rule"] --> G2["regexSource, drop one leading caret"]
    G2 --> G3{"starts with program characters, then a space, the end, or a dollar at the end?"}
    G3 -->|"no"| G4["null"]
    G3 -->|"yes"| G5["the program, each escaped dot read as a dot"]
    U1["usableRule of rule"] --> U2{"a string?"}
    U2 -->|"no"| U3["false"]
    U2 -->|"yes"| U4{"isRegexRule?"}
    U4 -->|"yes"| U5["true when regexProgram is not null"]
    U4 -->|"no"| U6["true when the first word is not a star or three dots"]
```

### entryParts, checkProtect and checkPaths

`entryParts` holds the checks that a `protect` entry and a `paths` entry share.

```mermaid
flowchart TD
    EP1["entryParts of an entry and AT, its name in the errors"] --> EP2{"a non-empty string of at most 512 bytes with no control character?"}
    EP2 -->|"no"| PE2["ERROR: AT must be a path of 1 to 512 bytes without control characters"]
    EP2 -->|"yes"| EP3{"starts with a slash or a tilde?"}
    EP3 -->|"yes"| PE3["ERROR: AT must be relative to the folder, not an absolute path or one that starts with a tilde"]
    EP3 -->|"no"| EP4["split on slash, drop empty parts and single-dot parts"]
    EP4 --> EP5{"a part is two dots?"}
    EP5 -->|"yes"| PE4["ERROR: AT may not contain '..'"]
    EP5 -->|"no"| EP6["the parts"]
```

```mermaid
flowchart TD
    PR1["checkProtect of a local entry"] --> PR2{"protect absent?"}
    PR2 -->|"yes"| PR3["OK: nothing added"]
    PR2 -->|"no"| PR4{"a list of 1 to 50 entries?"}
    PR4 -->|"no"| PE1["ERROR: protect must be a list of 1 to 50 paths inside the folder"]
    PR4 -->|"yes"| PR5["next entry, index J"]
    PR5 --> PR6["entryParts of the entry, AT is protect[J]"]
    PR6 --> PR10{"no part left?"}
    PR10 -->|"yes"| PE5["ERROR: protect[J] names the folder itself, list a file or folder inside it"]
    PR10 -->|"no"| PR11{"the parts joined by a slash already in the list?"}
    PR11 -->|"yes"| PE6["ERROR: protect[J] PATH is listed twice"]
    PR11 -->|"no"| PR12{"more entries?"}
    PR12 -->|"yes"| PR5
    PR12 -->|"no"| PR13["OK: protect, the cleaned paths in order"]
```

The real messages put a colon after the entry name (`WHERE: protect[J]: ...`), write the tilde as `"~"` and the two dots as `".."`, and the folder message reads `names the folder itself; list a file or folder inside it`. Two spellings of one path, such as `a/b` and `./a//b`, count as listed twice.

`paths` is the list of files, folders and patterns that the commands of the target may name (decisions in `src/kinds/local/scope.js`). Unlike a protect entry, it may name the whole folder: `.` and `./` clean to `.`.

```mermaid
flowchart TD
    PA1["checkPaths of a local entry"] --> PA2{"paths absent?"}
    PA2 -->|"yes"| PA3["OK: nothing added"]
    PA2 -->|"no"| PA4{"a list of 1 to 50 entries?"}
    PA4 -->|"no"| PAE1["ERROR: paths must be a list of 1 to 50 paths or patterns inside the folder"]
    PA4 -->|"yes"| PA5["next entry, index J"]
    PA5 --> PA6["entryParts of the entry, AT is paths[J]"]
    PA6 --> PA7{"a part holds two stars but is not exactly two stars?"}
    PA7 -->|"yes"| PAE2["ERROR: paths[J] two stars must be a whole part, as in docs/**/*.md"]
    PA7 -->|"no"| PA8["clean: the parts joined by a slash, or a single dot when no part is left"]
    PA8 --> PA9{"clean already in the list?"}
    PA9 -->|"yes"| PAE3["ERROR: paths[J] CLEAN is listed twice"]
    PA9 -->|"no"| PA10{"more entries?"}
    PA10 -->|"yes"| PA5
    PA10 -->|"no"| PA11["OK: paths, the cleaned entries in order"]
```

The real message for two stars reads `paths[J]: "**" must be a whole part, as in docs/**/*.md`.

### checkPrograms

`programs` is the list of programs that may run with any arguments inside `paths` (decisions in `src/kinds/local/scope.js`). It runs after `checkPaths`, so a bad `paths` list gives the error of `checkPaths` first. `review` may be used with it. `BARE_PROGRAM` is the pattern of a name.

```mermaid
flowchart TD
    PG1["checkPrograms of a local entry"] --> PG2{"programs absent?"}
    PG2 -->|"yes"| PG3["OK: nothing added"]
    PG2 -->|"no"| PG4{"a list of 1 to MAX_PROGRAMS, 50, entries?"}
    PG4 -->|"no"| PGE1["ERROR: programs must be a list of 1 to 50 program names, for example cat and grep"]
    PG4 -->|"yes"| PG5["next entry, index J"]
    PG5 --> PG6{"a string that BARE_PROGRAM matches: letters, digits and _ . + -, not starting with a dash, no slash?"}
    PG6 -->|"no"| PGE2["ERROR: programs[J] must be a bare program name"]
    PG6 -->|"yes"| PG7{"the same name earlier in the list?"}
    PG7 -->|"yes"| PGE3["ERROR: programs[J] NAME is listed twice"]
    PG7 -->|"no"| PG8{"more entries?"}
    PG8 -->|"yes"| PG5
    PG8 -->|"no"| PG9{"paths absent?"}
    PG9 -->|"yes"| PGE4["ERROR: programs needs paths, the files and folders its commands may name"]
    PG9 -->|"no"| PG10["OK: programs, a copy of the list"]
```

The real messages put a colon after the field (`WHERE: programs: ...`, `WHERE: programs[J]: ...`) and read `must be a list of 1 to 50 program names, for example ["cat", "grep"]`, `must be a bare program name: letters, digits and _ . + -, not starting with "-", and no "/"` and `needs "paths", the files and folders its commands may name`. A rule that starts with `*` or `...`, the rule `* ...` included, is refused by `checkAllow`, and `"allow": "any"` stays refused.

### ruleWarnings

What `ksproxy start` prints as a `WARN` line before the `OPENING` line of the target, and `ksproxy check` as `WARNING: local "NAME": ...` before its answer.

```mermaid
flowchart TD
    W1["ruleWarnings of the inventory target"] --> W2["allowWarnings of allow: a regex rule that can be very slow"]
    W2 --> W3["actingPrograms of the programs list, an empty list without one"]
    W3 --> W4{"any program that can act as you?"}
    W4 -->|"no"| W5["the warnings of allow, as before"]
    W4 -->|"yes"| W6["the warnings of allow, then: programs that can act as you: NAMES as the list writes them,<br/>the agent can use them with your whole account"]
```

The real line has a semicolon before `the agent`.

### decideLocal

`decide` of this kind. The folder check and the strict tokenizer run before any rule, so no rule of either sort can bring back what they refuse. The reason of the folder refusal is `this target's folder is not acceptable; ask the user to run "ksproxy check local NAME"`, with `ksproxy check --project PROJECT` in place of `ksproxy check` for a target of a project (`checkCommand` of `src/paths.js`).

```mermaid
flowchart TD
    L1["decideLocal of target, command, env, platform"] --> L2{"allow a list?"}
    L2 -->|"no"| R1["REFUSE: allowlist is empty"]
    L2 -->|"yes"| L3["localFolderProblem with the recorded protected list, an empty list when it is not a list"]
    L3 --> L4{"a problem?"}
    L4 -->|"yes"| R2["REFUSE: folder not allowed, the reason asks the user to run checkCommand of env, local and the name"]
    L4 -->|"no"| L5["usableRule keeps the rules it accepts, see its diagram"]
    L5 --> L6["localScope, once for this decision"]
    L6 --> L6b["pathsOf: the paths list or null, programsOf: the bare names of listedPrograms when paths is not empty"]
    L6b --> L7["tokenizeSshCommand"]
    L7 --> L8{"AllowError?"}
    L8 -->|"yes"| R3["REFUSE: its short reason"]
    L8 -->|"no"| L9["see decideLocal, the rules"]
    L7 -->|"an error that is not an AllowError"| R8["rethrown: callTool answers internal error: MESSAGE, isError"]
```

### decideLocal, the rules

The rules of `allow` come first, in order, then the programs list, only for a first token that is exactly one of its names. `remember` keeps the first problem, and the first that is not `not a plain argument`.

```mermaid
flowchart TD
    L9["next usable rule, in order"] --> L10["ruleProblem of the tokens and the rule"]
    L10 --> L11{"matchRuleDetail matches?"}
    L11 -->|"no: undefined"| L14{"more rules?"}
    L11 -->|"yes"| L19{"a regex match?"}
    L19 -->|"yes"| L20["regexProblem: see its diagram"]
    L19 -->|"no"| L21["wildcardProblem of the star and rest args"]
    L20 --> L22{"a problem?"}
    L21 --> L22
    L22 -->|"no"| L23["listedPathsProblem of the words checked above and paths"]
    L23 --> L12{"no problem?"}
    L22 -->|"yes"| L13["remember it"]
    L12 -->|"yes"| A1["ALLOW: that rule, argv is the tokens"]
    L12 -->|"no"| L13
    L13 --> L14
    L14 -->|"yes"| L9
    L14 -->|"no"| L24{"the first token is one of the programs of programsOf?"}
    L24 -->|"yes"| L25["programsProblem of the tokens and paths, see src/kinds/local/scope.js"]
    L25 --> L26{"a problem?"}
    L26 -->|"no"| A2["ALLOW: rule programs: PROGRAM, argv is the tokens"]
    L26 -->|"yes"| L27["remember it"]
    L27 --> L15{"a problem remembered?"}
    L24 -->|"no"| L15
    L15 -->|"yes"| R4["REFUSE: the remembered problem that is not 'not a plain argument',<br/>else the first one"]
    L15 -->|"no"| L28["see decideLocal, no rule matched"]
```

A rule that matched always leaves a problem when it does not allow, so a matched rule can never reach the `decide` below. For a listed program there is always a problem or an allow, so a listed program that a check refuses has no `argv` and no `unmatched` and never reaches the reviewer. A program word given as a path is never one of the programs, since a name holds no slash.

### decideLocal, no rule matched

```mermaid
flowchart TD
    L21["no rule matched"] --> L16{"no usable rule but the allowlist is not empty?"}
    L16 -->|"yes"| R5["REFUSE: not on allowlist"]
    L16 -->|"no"| L17["decide of tokens and usable rules, then unlisted, see its diagram"]
    L17 --> L18{"the target is reviewed, and reviewProblem finds nothing?"}
    L18 -->|"yes"| R6["REFUSE: allowlist is empty when there are no rules, else not on allowlist,<br/>marked as no rule matched, with the tokens"]
    L18 -->|"no"| R7["REFUSE: the same reason, without the tokens so it is never reviewed,<br/>and on a reviewed target the reviewProblem reason as notReviewed"]
```

`reviewProblem` also checks every path of the command against `paths` when the target has them (`src/kinds/local/folder.js`). `unlisted` keeps the refusal of `decide` on a target without programs, and names the programs on one with them:

```mermaid
flowchart TD
    N1["unlisted of the refusal, the first token, the programs and the usable rules"] --> N2{"no programs, or the short reason is neither allowlist is empty nor not on allowlist?"}
    N2 -->|"yes"| N3["the refusal as it is, a regex rule too slow included"]
    N2 -->|"no"| N4["the refusal with short not on allowlist and the reason:<br/>not on the allowlist for this target. Allowed: describeAllow of the rules,<br/>the program PROGRAM is not one of its programs: the programs"]
    N4 --> N5["unmatched stays true, so a reviewed target may still send it to the reviewer"]
```

The real reason has a semicolon before `the program`.

### regexProblem

On a local target a regex rule allows no more than wildcards would: the first word must be the program the rule names, and every other word is checked as a word matched by a wildcard, so it must be a plain argument (never a flag), inside the folder, not a protected path, not ksproxy's files and not a secret-looking name.

```mermaid
flowchart TD
    X1["regexProblem of tokens, rule, target, env, scope"] --> X2["regexProgram of the rule"]
    X2 --> X3{"first token equals it?"}
    X3 -->|"no"| XR1["problem: not the rule program,<br/>reason: the command must start with PROGRAM, the program this rule names"]
    X3 -->|"yes"| X4["wildcardProblem with star = every token after the first, rest empty"]
    X4 --> X5["its problem, or null"]
```

The `try` covers `tokenizeSshCommand`, the rule loop, `decide` and `reviewProblem`: only an `AllowError` becomes a refusal, any other error is rethrown.

### command, state, scrubDirs, reviewServerCheck and forCheck

```mermaid
flowchart TD
    C1["command of target, decision, env and session"] --> C2["folders: the cwd of every local target of the session"]
    C2 --> C3["OK: program the first token, args the rest,<br/>options cwd the target folder and env minimalEnv without KSPROXY_ variables,<br/>PATH is cleanPath of the recorded path over those folders"]
    S1["state of target"] --> S2{"stat of the folder works and it is a directory?"}
    S2 -->|"yes"| S3["up"]
    S2 -->|"no"| S4["down"]
    D1["scrubDirs of the local targets of the session"] --> D2["OK: each folder as written and resolved, labelled folder in angle brackets"]
    V1["reviewServerCheck of the review entry and the subject, in startReviewServer"] --> V2{"the first word is in the entry's review programs?"}
    V2 -->|"yes"| V3["true, the review service goes on"]
    V2 -->|"no"| V4["false, the reply is review not available"]
    F1["forCheck of the inventory target, env, the secret files of every inventory file and secretFilesProblem"] --> F0{"secretFilesProblem is set?"}
    F0 -->|"yes"| F3
    F0 -->|"no"| F2{"localFolderProblem of the folder with the secret files?"}
    F2 -->|"a problem"| F3["the refusal: ksproxy check prints REFUSED and the problem, 1"]
    F2 -->|"none"| F4["the target for decide, without its programs key: protected is the secret files,<br/>listedPrograms the programs list when it has one,<br/>review true and the review programs as programs when the target has a review"]
```

### The session: open, folderProblem, looseSecrets and record

What `start` calls for this kind, drawn in diagrams 2a to 5 of Part 1. This kind has no `reapStale`, `prepare`, `close` or `sessionFiles`: nothing is held open, so a stop cannot leave anything behind. Its `open` is awaited like the `open` of every kind and may be asynchronous. An opened local target is kept as `{ kind, target }`. `folderProblem`, `looseSecrets`, `named` and `MAX_NAMED` are private to this file.

```mermaid
flowchart TD
    M1["openingMessage of a target"] --> M2["the folder"]
    O1["open of a target, env, the secret files of every inventory file and secretFilesProblem"] --> O0{"secretFilesProblem is set: another inventory file could not be read?"}
    O0 -->|"yes"| O9["not ok: cannot read FILE to protect the files it names, the folder is not looked at"]
    O0 -->|"no"| F1["folderProblem of the folder"]
    F1 --> F2{"stat of the folder works?"}
    F2 -->|"no"| F3["not ok: folder not found: CWD"]
    F2 -->|"yes"| F4{"a directory?"}
    F4 -->|"no"| F5["not ok: not a directory: CWD"]
    F4 -->|"yes"| F6["localFolderProblem with the secret files of every inventory file as protected"]
    F6 --> F7{"a problem?"}
    F7 -->|"yes"| F8["not ok, with that problem"]
    F7 -->|"no"| A1{"a programs list?"}
    A1 -->|"yes"| A2["note: programs NAMES may run with any arguments inside PATHS, both lists in full"]
    A1 -->|"no"| L1["looseSecrets of the target"]
    A2 --> L1
    L1 --> L2{"readdir of the folder works, and some top-level name looksSecret and is not in protect, compared in lower case?"}
    L2 -->|"yes"| L4["note: holds the named names: list them in 'protect' to also refuse commands given the whole folder, names sorted"]
    L2 -->|"no"| L3{"any note?"}
    L4 --> L3
    L3 -->|"yes"| L5["OK: with the notes, in that order"]
    L3 -->|"no"| L6["OK: no notes"]
    N1["named of a list"] --> N2["at most MAX_NAMED, 3, of the names joined by commas, then and N more when there are over 3"]
```

Each note is written as a WARN after the UP line of the target. The real note writes protect in double quotes.

```mermaid
flowchart TD
    D1["record of an opened target, env, the selected local targets and the secret files"] --> D2["kind, name, description, allow, cwd,<br/>path = cleanPath of PATH over every selected local folder, the skipped ones included,<br/>protected = sessionProtected of the secret files, state up"]
    D2 --> D3["review true when reviewed, protect when the inventory has it,<br/>paths when the inventory has it, listedPrograms the programs list when it has one,<br/>programs the review programs when reviewed"]
    H1["downMessage"] --> H2["folder is gone"]
    H3["backMessage"] --> H4["folder is back"]
```

### doctor

What `ksproxy doctor` asks of an opened local target, `{ kind, target }`. The folder checks of `open` run again, with the same `folderProblem`; the list of secret files of other inventory files is not part of the context, so it is empty here.

```mermaid
flowchart TD
    D1["doctor of the opened target and the context env"] --> D2{"folderProblem of the folder, env and no secret files?"}
    D2 -->|"none"| D3["OK: ok true, detail folder checks passed"]
    D2 -->|"a problem"| D4["ok false, detail that problem,<br/>control characters made spaces, at most 300 characters"]
```

### Agent notes of a local folder

`toolBullet` is the line in the Tools list of AGENT.md. `agentSection` of a session target is the local section of AGENT.md. Its reviewed line is its own text, because it names the programs. `pathsNotes` gives the lines of a target with `paths`, and `refusedOptionsText` the options always refused for a listed program.

```mermaid
flowchart TD
    L0["toolBullet: local_exec with target, command and timeout_seconds, run one command on this machine in a target folder"]
    L1["agentSection of the session target: heading, tool local_exec, allowed commands, the fixed line that secret-looking files and protected paths are refused unless an allowed command names the file exactly,<br/>plain words, wildcard, folder, program and PATH rules"] --> L2{"state is not up?"}
    L2 -->|"yes"| L3["add: the folder is not available"]
    L2 -->|"no"| L7{"paths a list?"}
    L3 --> L7
    L7 -->|"yes"| L8["add the lines of pathsNotes"]
    L7 -->|"no"| L5{"review is true?"}
    L8 --> L5
    L5 -->|"yes"| L6["add the reviewed line, naming the programs that can be reviewed and the simple flag rule,<br/>and when paths is a list, that every path of a reviewed command must lie inside the paths shown"]
    L5 -->|"no"| L4["section done"]
    L6 --> L4
```

```mermaid
flowchart TD
    P1["pathsNotes of the session target"] --> P2["one line: every wildcard argument that is a path must also lie inside one of the paths, shown"]
    P2 --> P3{"programsOf of the target and pathsOf gives programs?"}
    P3 -->|"no"| P4["that line only"]
    P3 -->|"yes"| P5["the programs, named exactly, never as a path, with any flags and arguments besides the commands above,<br/>and a refused command of them is never sent to a reviewer"]
    P5 --> P6["which words are paths, the plain relative path, the paths shown,<br/>what a folder, a star, two stars and a dot cover, a star also on a name that starts with a dot"]
    P6 --> P7["give a path as its own word: the value after the equals sign of a long flag is a path,<br/>a value glued to a short flag is checked whole with every tail, every word after two dashes as it is"]
    P7 --> P8["the options always refused: refusedOptionsText, and the refused sed scripts"]
    O1["refusedOptionsText"] --> O2["for each program of REFUSED_OPTIONS with words: its exact words, its short letters with a dash, its long options"]
    O2 --> O3["joined by semicolons, then: the programs with colon, tar, cpio and pax,<br/>refuse every argument that holds a colon, a remote archive"]
```

## src/kinds/shared.js

What the kind objects share and that is not a text helper: `REVIEWED`, the line the ssh and Kubernetes agent notes end with for a target that has review on, `jsonForms`, the forms of values as JSON writes them, `jsonBodyForms`, the same for a service whose JSON writer is not known, and `tooDeep` with `MAX_JSON_DEPTH` (64), the depth check of a value from the agent or a server. It imports nothing, so a kind can import it without a loop; `src/agent-md.js` imports the list of kinds, so the kinds could not take it from there.

`tooDeep` comes first in the three checks that refused a deep value only when `JSON.stringify` failed on it: `readCall` of the `mcp` kind and `readBody` of the http engine with `MAX_JSON_DEPTH`, and `structuredText` of the `mcp` answer with its own `MAX_ANSWER_DEPTH` (1000). Node 24 fails from about 6000 levels; Node 26 does not fail at all, so without `tooDeep` such a value would pass on Node 26. One difference is left: on Node 24 the broker (`askCall`) still cannot write a call nested more than about 6000 levels, and answers `the call could not be sent` before `start` sees it, a refusal that mcp audits (see `askCall`); on Node 26 `start` refuses it with `arguments too deep`. `tooDeep` keeps one list of children for each open level and never a plain value, so it costs about as much as reading the value once: a 16 MiB answer takes some 60 ms and no extra memory.

```mermaid
flowchart TD
    R1["REVIEWED: a command that is not on this list is reviewed before it runs and may be refused"] --> R2["imported by the ssh and the kubernetes kind for their agentSection"]
    J1["jsonForms of the values"] --> J2["each value as JSON writes it inside a string: a quote, a backslash and the control characters escaped, without the outer quotes"]
    J2 --> J3["OK: the forms that are not one of the values as they are, so a value that needs no escape gives none"]
    J3 --> J4["imported by the mongodb, mysql and postgres kinds. The core hides these forms with the values"]
    K1["jsonBodyForms of the values"] --> K2["for each value, the form as JSON.stringify writes it, that form with each slash written as a backslash and a slash (PHP), and that form with the signs less-than, greater-than and ampersand written as backslash u 003c, 003e and 0026 (Go, Rails)"]
    K2 --> K3["OK: each form once, without those that are one of the values as they are"]
    K3 --> K4["imported by the http engine and the mcp kind"]
    D1["tooDeep of a value and a limit"] --> D9{"an object or an array, not null?"}
    D9 -->|"no"| D4["OK: not too deep"]
    D9 -->|"yes"| D10{"limit under 1?"}
    D10 -->|"yes"| D7["TOO DEEP, also for a cycle, which nests without end"]
    D10 -->|"no"| D2["the stack: the list of its children, by childrenOf, and the index reached, 0"]
    D2 --> D3{"the stack empty?"}
    D3 -->|"yes"| D4
    D3 -->|"no"| D5{"the top list read to its end?"}
    D5 -->|"yes"| D11["that level off the stack"] --> D3
    D5 -->|"no"| D6{"the next child, by isContainer, an object or an array?"}
    D6 -->|"no, a plain value, never kept"| D3
    D6 -->|"yes"| D12{"the stack already limit levels high?"}
    D12 -->|"yes"| D7
    D12 -->|"no"| D8["its children onto the stack, unless it has none"] --> D3
    M1["MAX_JSON_DEPTH, 64 levels"] --> M2["the limit of the mcp arguments in readCall, the http body in readBody and the exported input schema in definitionOf"]
```

## src/kinds/kubernetes/cluster.js

The Kubernetes side: the gate (`hardRefusalDetail`, `hardRefusal`), the proxy process (`openCluster`, `closeCluster`, `probeVersion`, `portListening`, `reapStaleProxies`, which uses `commandLine` and `pidGone` of `src/session.js`, where they moved from here) and the builders (`kubeconfigText`, `proxyArgs` with `REJECT_PATHS`, `kubectlArgs`). `READ_VERBS` is the subset of verbs (`get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events`, `cluster-info`) that `src/tools.js` may send to the reviewer when no rule matches; any other verb is refused without asking.

### hardRefusalDetail, in order

```mermaid
flowchart TD
    H1["hardRefusalDetail of args and manifestRoots"] --> H2{"args a non-empty list of non-empty strings,<br/>each at most 4096 bytes, no control characters?"}
    H2 -->|"no"| R1["REFUSE: invalid arguments"]
    H2 -->|"yes"| H3{"first arg starts with a dash?"}
    H3 -->|"yes"| R2["REFUSE: verb must come first"]
    H3 -->|"no"| H4{"verb on the list: get, describe, logs, top, explain, api-resources,<br/>api-versions, version, events, auth, cluster-info, apply, create, delete,<br/>patch, replace, rollout, scale, autoscale, label, annotate, set, expose,<br/>wait, diff, cordon, uncordon, drain, taint?"}
    H4 -->|"no"| R3["REFUSE: verb 'VERB' unavailable, VERB clipped to 20"]
    H4 -->|"yes"| H5{"verb create and some arg is token?"}
    H5 -->|"yes"| R4["REFUSE: create token"]
    H5 -->|"no"| H6{"verb cluster-info and some arg is dump?"}
    H6 -->|"yes"| R5["REFUSE: cluster-info dump"]
    H6 -->|"no"| H7{"verb auth and the second arg is neither can-i nor whoami?"}
    H7 -->|"yes"| R6["REFUSE: auth: only can-i, whoami"]
    H7 -->|"no"| H8{"verb apply and some arg is edit-last-applied?"}
    H8 -->|"yes"| R7["REFUSE: opens an editor"]
    H8 -->|"no"| H9["secret scan: every arg, and for an arg with an equals sign also the part after the first one,<br/>split on commas, each part trimmed"]
    H9 --> H10{"a part is secret or secrets, alone or followed by a dot or slash, any letter case?"}
    H10 -->|"yes"| R8["REFUSE: secret resource"]
    H10 -->|"no"| H11["flag loop, next diagram"]
    H11 --> H12{"a flag refused?"}
    H12 -->|"yes"| R9["REFUSE: the flag loop's short reason"]
    H12 -->|"no"| A1["ALLOW: null, no hard refusal"]
```

### The flag loop

```mermaid
flowchart TD
    F1["next arg after the verb"] --> F2{"starts with a dash?"}
    F2 -->|"no"| F20{"more args?"}
    F2 -->|"yes"| F3{"exactly two dashes?"}
    F3 -->|"yes"| R1["REFUSE: bare '--'"]
    F3 -->|"no"| F4{"one dash, longer than 2, third character not an equals sign?"}
    F4 -->|"yes"| R2["REFUSE: combined short flags"]
    F4 -->|"no"| F5["flagName: the part before the first equals sign,<br/>underscores become dashes in a long flag"]
    F5 --> F6{"name on the flag list: scope and selection, output, manifests, logs,<br/>writes, node maintenance, explain, api-resources, auth, version, top?"}
    F6 -->|"no"| R3["REFUSE: flag NAME unavailable, NAME clipped to 30"]
    F6 -->|"yes"| F7{"name is -o or --output?"}
    F7 -->|"yes"| F8["flagValue: after the equals sign, else the next arg, which is then skipped"]
    F8 --> F9{"value is json, yaml, wide or name, or jsonpath=, jsonpath-as-json=<br/>or custom-columns= followed by at least one character?"}
    F9 -->|"no"| R4["REFUSE: output format"]
    F9 -->|"yes"| F20
    F7 -->|"no"| F10{"name is -f, --filename or --patch-file,<br/>and not -f with the verb logs?"}
    F10 -->|"no"| F20
    F10 -->|"yes"| F11["value as for -o"]
    F11 --> F12["manifestRefusal, next diagram"]
    F12 --> F13{"refused?"}
    F13 -->|"yes"| R5["REFUSE: the manifest short reason"]
    F13 -->|"no"| F20
    F20 -->|"yes"| F1
    F20 -->|"no"| A1["ALLOW: no flag refused"]
```

### The manifest-file rule

```mermaid
flowchart TD
    G1["manifestRefusal of FLAG, value, manifestRoots"] --> G2{"a value?"}
    G2 -->|"no"| R1["REFUSE: FLAG needs a path"]
    G2 -->|"yes"| G3{"starts with http:// or https://, any case, or is a single dash?"}
    G3 -->|"yes"| R2["REFUSE: FLAG: not a local file"]
    G3 -->|"no"| G4{"manifestRoots a non-empty list?"}
    G4 -->|"no"| R3["REFUSE: no manifestRoots"]
    G4 -->|"yes"| G5["realpathOrNull: real path of the value, resolved against the working folder, null when it does not resolve"]
    G5 --> G6{"resolves?"}
    G6 -->|"no"| R4["REFUSE: FLAG: file not found"]
    G6 -->|"yes"| G7["real paths of the roots that resolve"]
    G7 --> G8{"the real path equals a root or lies inside one,<br/>or a root is the filesystem root?"}
    G8 -->|"no"| R5["REFUSE: FLAG: outside manifestRoots"]
    G8 -->|"yes"| G9{"a regular file?"}
    G9 -->|"no, or stat fails"| R6["REFUSE: FLAG: not a single file"]
    G9 -->|"yes"| A1["ALLOW: null"]
```

### openCluster

```mermaid
flowchart TD
    O1["openCluster of target, sessionDir"] --> O2{"kubeconfig file exists?"}
    O2 -->|"no"| X1["FAIL: kubeconfig not found: PATH"]
    O2 -->|"yes"| O3{"portListening on the proxy port already?"}
    O3 -->|"yes"| X2["FAIL: port PORT is already in use"]
    O3 -->|"no"| O4{"tunnel configured?"}
    O4 -->|"yes"| O5["openMaster on socket tun-NAME with a local forward<br/>127.0.0.1 LOCALPORT to REMOTE"]
    O5 --> O6{"ok?"}
    O6 -->|"no"| X3["FAIL: ssh tunnel: the ssh error"]
    O6 -->|"yes"| O6a["the tunnel is the host, the socket and the pid that openMaster gave, or null"]
    O6a --> O7["spawn kubectl proxy with proxyArgs,<br/>output appended to kube-NAME.log in the session folder"]
    O4 -->|"no"| O7
    O7 --> O8{"the child has a pid?"}
    O8 -->|"yes"| O9["write kube-NAME.pid in the socket folder: pid, processStartTime and program, the base name of kubectlBin"]
    O8 -->|"no"| O10["poll portListening every 250 ms for up to 10 s,<br/>stop early when the child exits or errors"]
    O9 --> O10
    O10 --> O11{"listening?"}
    O11 -->|"no"| O12["closeCluster"]
    O12 --> X4["FAIL: kubectl proxy did not start, see kube-NAME.log"]
    O11 -->|"yes"| O13["probeVersion"]
    O13 --> OK1["OK: ok, state up, auth or fail, child, tunnel, pid file"]
    O7 -->|"an error thrown from here on"| O14["closeCluster"]
    O14 --> X5["FAIL: the error message"]
```

### closeCluster, probeVersion, portListening

```mermaid
flowchart TD
    C1["closeCluster of handle, graceMs 2000"] --> C2{"child still running?"}
    C2 -->|"yes"| C3["SIGTERM, then waitForExit: wait for the exit event at most graceMs"]
    C3 --> C4{"still running?"}
    C4 -->|"yes"| C5["SIGKILL"]
    C4 -->|"no"| C6{"tunnel?"}
    C5 --> C6
    C2 -->|"no"| C6
    C6 -->|"yes"| C7["closeMaster of the tunnel: its socket, host and pid"]
    C6 -->|"no"| C8{"pid file?"}
    C7 --> C8
    C8 -->|"yes"| C9["remove it"]
    C8 -->|"no"| C10["OK: done, each step guarded, never throws"]
    C9 --> C10
    P1["probeVersion of port, timeout 4 s"] --> P2["GET /version on 127.0.0.1 and the port"]
    P2 --> P3{"answer?"}
    P3 -->|"status 200"| P4["up"]
    P3 -->|"status 401 or 403"| P5["auth"]
    P3 -->|"other status, timeout or error"| P6["fail"]
    Q1["portListening of port, timeout 500 ms"] --> Q2{"TCP connect to 127.0.0.1 works in time?"}
    Q2 -->|"yes"| Q3["true"]
    Q2 -->|"no, error or timeout"| Q4["false"]
```

### versionCheck and versionAnswer

The doctor check of the kubernetes kind. `versionCheck` of the proxy port, the time limit (30 seconds when not given) and the stop signal sends `GET /version` to 127.0.0.1 and the port, and nothing else. It never rejects. `versionAnswer` turns the reply into the result. A detail never holds the body, only the version text, cleaned and cut to 64 characters.

```mermaid
flowchart TD
    V1["versionCheck of port, timeoutMs and signal"] --> V2["GET /version, stopped when the time or the signal ends it"]
    V2 --> V3{"the connection fails, or the time or the signal ends it?"}
    V3 -->|"time or signal"| V4["ok false, no answer in time, or the check was stopped"]
    V3 -->|"refused or reset"| V5["ok false, the proxy is not answering"]
    V2 --> V6{"the body grows over 65536 bytes?"}
    V6 -->|"yes"| V7["the request is destroyed, ok false, the cluster gave an answer that is too long"]
    V6 -->|"no"| V8["versionAnswer of the status and the body text"]
    V8 --> A1{"status?"}
    A1 -->|"401 or 403"| A2["ok false, the cluster rejected the credential and the status"]
    A1 -->|"another than 200"| A3["ok false, the cluster answered HTTP and the status"]
    A1 -->|"200"| A4{"the body is JSON with a gitVersion that is a non-empty text?"}
    A4 -->|"no"| A5["ok false, the cluster gave an answer that is not a version"]
    A4 -->|"yes"| A6["OK: detail server and the gitVersion, control characters made spaces, at most 64 characters"]
```

### reapStaleProxies

`commandLine` and `pidGone` are drawn in the `src/session.js` section.

```mermaid
flowchart TD
    R1["reapStaleProxies of socketDir"] --> R2{"folder readable?"}
    R2 -->|"no"| R3["OK: 0"]
    R2 -->|"yes"| R4["next file ending in .pid"]
    R4 --> R5{"JSON with a positive integer pid and a finite startedAt?"}
    R5 -->|"no"| R14["remove the pid file"]
    R5 -->|"yes"| R6{"signal 0 to the pid works?"}
    R6 -->|"no"| R14
    R6 -->|"yes"| R7{"processStartTime known and within 5 s of startedAt?"}
    R7 -->|"no"| R14
    R7 -->|"yes"| R8["commandLine of src/session.js: ps -ww -o command= -p PID, 2 s timeout,<br/>the whole output trimmed when ps exits 0, else null"]
    R8 --> R9{"isProxyCommand: known, and contains the word proxy with a space on each side,<br/>or is exactly the program name of the record, a text, for a kubectl that hides its arguments?"}
    R9 -->|"no"| R14
    R9 -->|"yes"| R10{"SIGTERM works?"}
    R10 -->|"no"| R14
    R10 -->|"yes"| R11["count it, then every 50 ms for up to 2 s check whether the pid is gone"]
    R11 --> R12{"pidGone of src/session.js: signal 0 fails with ESRCH?"}
    R12 -->|"no"| R13["SIGKILL, errors ignored"]
    R12 -->|"yes"| R14
    R13 --> R14
    R14 --> R15{"more pid files?"}
    R15 -->|"yes"| R4
    R15 -->|"no"| R16["OK: the number signalled"]
```

### Builders and hardRefusal

```mermaid
flowchart TD
    B1["kubeconfigText of targets"] --> B2["one cluster per target with server http://127.0.0.1:PORT,<br/>one user none without credentials, one context per target"]
    B3["proxyArgs of kubeconfig and port"] --> B4["--kubeconfig FILE proxy --address=127.0.0.1 --port=PORT<br/>--reject-paths=REJECT_PATHS"]
    B5["REJECT_PATHS"] --> B6["API paths for pod exec, attach and portforward,<br/>secrets and service account tokens"]
    B7["kubectlArgs of file, name, args"] --> B8["--kubeconfig FILE --context NAME, then the args"]
    B9["hardRefusal of args and manifestRoots"] --> B10["the reason of hardRefusalDetail, or null"]
```

### Short reasons in the log

The diagrams draw a double quote as a single quote. This is the exact short text where the difference matters.

| Short reason | When it is given |
| --- | --- |
| `bare "--"` | an argument after the verb is exactly two dashes |

## src/kinds/local/folder.js

Path checks for local targets: the wildcard and value checks (`wildcardProblem`, `plainValues`, `valueProblem`), path resolution (`realish`, `isInside`; `dropDataVolume` and `isCaseInsensitive` are imported from `src/paths.js`), the link check (`crossesPseudoFs`), the folder check (`localFolderProblem`) and what a session records and uses (`sessionProtected`, `protectedPaths`, `guardedPaths`, `localScope`, `cleanPath`) and the name check (`looksSecret`). The `paths` list of a target is checked here too (`isPath`, `covers`, `pathsOf`, `pathsProblem`, with the private `exists`, `partMatches` and `SEPARATORS`), so that `reviewProblem` can check it without an import loop; `src/kinds/local/scope.js` imports them.

ksproxy's own files are the root state folder, every project included (`rootStateDir`, never the `stateDir` of the session), and the config folder, every project file included, each as written and by its real path. `ownDirs` gives them to `localFolderProblem` and `sessionProtected`; `protectedPaths` gives them to `valueProblem`. A local target of one project therefore cannot reach the state of another project, of the default session or of its own project.

### wildcardProblem and plainValues

```mermaid
flowchart TD
    W1["wildcardProblem of detail, target, env, scope"] --> W2["next arg matched by a star, then each arg matched by three dots"]
    W2 --> W3["plainValues: the arg as a one-element list when plain, else null"]
    W3 --> W4{"plain: first a letter, digit, underscore or dot,<br/>then only letters, digits, underscore, dot, slash or dash?"}
    W4 -->|"no"| R1["REFUSE: not a plain argument"]
    W4 -->|"yes"| W5{"value already checked in this decision?"}
    W5 -->|"no"| W6["valueProblem, remembered in scope.checked"]
    W5 -->|"yes"| W7{"a problem?"}
    W6 --> W7
    W7 -->|"yes"| R2["REFUSE: that problem"]
    W7 -->|"no"| W8{"more args?"}
    W8 -->|"yes"| W2
    W8 -->|"no"| A1["ALLOW: null"]
```

### reviewProblem

The fixed checks an unlisted command on a reviewed local target must pass before `src/tools.js` sends it to the reviewer. The model cannot override any of them. When the target has `paths`, every value that is a path must also lie inside them, as for a listed program.

```mermaid
flowchart TD
    P1["reviewProblem of tokens, target, env, scope"] --> P0{"isFolder: the target folder is a directory?"}
    P0 -->|"no"| R0["REFUSE: folder missing"]
    P0 -->|"yes"| P2{"first token in target.programs?"}
    P2 -->|"no"| R1["REFUSE: program not reviewable"]
    P2 -->|"yes"| P3["next argument after the program"]
    P3 --> P4{"simple flag: one or two dashes, then a letter or digit, then only letters, digits and dashes?"}
    P4 -->|"yes"| P4b["gluedValues: every tail of the flag starting at index 2 of the whole flag, so -oout gives out, ut and t, and --output gives output, utput and so on down to t. A tail is kept when it names an existing entry in the folder, or lies inside or contains a protect entry, else it is skipped, possibly none. The flag itself is never checked. The folder is cwdReal, or the target folder as written when cwdReal is unknown"]
    P4 -->|"no"| P5{"plainValues gives a value?"}
    P5 -->|"no"| R2["REFUSE: not a plain argument"]
    P5 -->|"yes"| P5b["values: the argument itself"]
    P4b --> P6["valueProblem of each value, remembered in scope.checked"]
    P5b --> P6
    P6 --> P7{"a problem?"}
    P7 -->|"yes"| R3["REFUSE: that problem"]
    P7 -->|"no"| P9{"pathsOf the target is a list and isPath of the value?"}
    P9 -->|"yes"| P10["pathsProblem of the value, REFUSE: outside paths when it gives one"]
    P9 -->|"no"| P8{"more arguments?"}
    P10 --> P8
    P8 -->|"yes"| P3
    P8 -->|"no"| A1["may be reviewed: null"]
```

So a free word such as a search word is not checked against `paths`, and a tail of a flag that names an existing entry is.

### isPath

Which words are paths, for a listed program, a wildcard of a listed rule on a target with `paths`, and a reviewed command.

```mermaid
flowchart TD
    I1["isPath of word and folder"] --> I2{"holds a slash?"}
    I2 -->|"yes"| I3["true"]
    I2 -->|"no"| I4["the whole word, then its parts, split on SEPARATORS: = : @ , + and %, without repeats"]
    I4 --> I5{"one of them starts with a dot, or is not empty and exists: lstat of the folder joined with it works?"}
    I5 -->|"yes"| I3
    I5 -->|"no"| I6["false: a free word, not checked"]
```

The whole word is tested too, so `prod+creds` is a path when an entry of that name exists, although neither `prod` nor `creds` does. Such a path is then refused as not plain.

### covers and partMatches

A path is inside an entry when the entry matches the path or one of the folders above it, up to the folder of the target. A star matches any characters, names that start with a dot included.

```mermaid
flowchart TD
    C1["covers of entry, the parts of a path, insensitive"] --> C2["fold: both sides in lower case when insensitive"]
    C2 --> C3["reach: the counts of parts matched so far, at first only 0"]
    C3 --> C4["next segment of the entry, empty and single-dot segments dropped"]
    C4 --> C5{"two stars?"}
    C5 -->|"yes"| C6["from each count in reach, every count up to the number of parts"]
    C5 -->|"no"| C7["from each count J in reach with a part left, J plus 1 when partMatches of the segment and part J"]
    C6 --> C8{"more segments?"}
    C7 --> C8
    C8 -->|"yes"| C4
    C8 -->|"no"| C9["true when reach is not empty: the entry matched the path or a folder above it"]
```

```mermaid
flowchart TD
    M1["partMatches of pattern and name"] --> M2{"name read to its end?"}
    M2 -->|"no"| M3{"the pattern character is a star?"}
    M3 -->|"yes"| M4["remember the star and the name position, step the pattern"]
    M3 -->|"no"| M5{"the pattern character equals the name character?"}
    M5 -->|"yes"| M6["step both"]
    M5 -->|"no"| M7{"a star remembered?"}
    M7 -->|"yes"| M8["back to after the star, which takes one more name character"]
    M7 -->|"no"| M9["false"]
    M4 --> M2
    M6 --> M2
    M8 --> M2
    M2 -->|"yes"| M10["true when only stars are left in the pattern"]
```

Each step either moves the name position or moves back with the remembered star one character further, so a pattern with many stars cannot take very long.

### pathsOf and pathsProblem

```mermaid
flowchart TD
    A1["pathsOf of a session target"] --> A2{"paths a list?"}
    A2 -->|"no"| A3["null"]
    A2 -->|"yes"| A4["its strings"]
    P1["pathsProblem of a value that passed valueProblem, paths, scope"] --> P2["realish of the real folder joined with the value"]
    P2 --> P3{"known, and some entry covers its parts relative to the real folder,<br/>insensitive on macOS and Windows?"}
    P3 -->|"yes"| P4["OK: null"]
    P3 -->|"no"| R1["REFUSE: outside paths, the reason lists the paths"]
```

The reason is `the argument VALUE is outside the paths this target allows: PATHS`, with the entries joined by a comma and a space. An empty list of paths, which only a session file edited by hand can hold, covers nothing.

### valueProblem

#### valueProblem, the size and the joined path

This diagram shows the length check, the dots check and how the value is joined to the folder.

```mermaid
flowchart TD
    V1["valueProblem of value, target, env, scope"] --> V2{"over 512 bytes?"}
    V2 -->|"yes"| R1["REFUSE: argument too long, made by tooLong"]
    V2 -->|"no"| V3{"a slash-separated segment is two dots?"}
    V3 -->|"yes"| R2["REFUSE: contains '..'"]
    V3 -->|"no"| V4["simplify: drop empty and single-dot segments, keep a leading slash"]
    V4 --> V5{"absolute?"}
    V5 -->|"yes"| V6["joined is the simplified value"]
    V5 -->|"no"| V7{"empty?"}
    V7 -->|"yes"| V8["joined is the folder: scope.cwdReal, or the target folder as written when cwdReal is null"]
    V7 -->|"no"| V9["joined is that folder, a separator and the simplified value"]
    V6 --> V10{"joined over 1000 bytes?"}
    V8 --> V10
    V9 --> V10
    V10 -->|"yes"| R1
    V10 -->|"no"| Z1["continues in: valueProblem, examining the path and the protected places"]
```

#### valueProblem, examining the path and the protected places

This diagram shows how the joined path is examined and then checked against the places that must stay out of reach.

```mermaid
flowchart TD
    Y0["comes from: valueProblem, the size and the joined path"] --> V11["examine joined, as realish does"]
    V11 --> V11a{"examine failed with ELOOP?"}
    V11a -->|"yes"| R3["REFUSE: unresolvable link"]
    V11a -->|"no"| V11b{"crossesPseudoFs of joined?"}
    V11b -->|"yes"| R7["REFUSE: system link"]
    V11b -->|"no"| V12{"examined?"}
    V12 -->|"no, ENOENT"| R3
    V12 -->|"no, any other code"| R4["REFUSE: cannot be examined"]
    V12 -->|"yes"| V13["resolved is path.resolve of joined, real is the examined path"]
    V13 --> V14{"for a protected location in scope.protectedList:<br/>resolved inside it, real inside it, or it inside real?"}
    V14 -->|"yes"| R5["REFUSE: ksproxy files"]
    V14 -->|"no"| V15{"cwdReal unknown, or real not inside cwdReal?"}
    V15 -->|"yes"| R6["REFUSE: outside the folder"]
    V15 -->|"no"| V16{"is, inside or contains a protect entry in scope.guarded, compared in lower case on every system?"}
    V16 -->|"yes"| R8["REFUSE: protected path"]
    V16 -->|"no"| V17{"looksSecret is true for a segment of the simplified value as written, or for a segment of the real path relative to the real folder?"}
    V17 -->|"yes"| R9["REFUSE: secret file"]
    V17 -->|"no"| A1["ALLOW: null"]
```

### realish

```mermaid
flowchart TD
    E1["realish of p: examine p"] --> E2["current is p, rest is empty"]
    E2 --> E3{"lstat of current"}
    E3 -->|"fails with a code other than ENOENT or ENOTDIR"| N1["null: cannot be examined"]
    E3 -->|"exists"| E4{"realpath of current works?"}
    E4 -->|"no"| N1
    E4 -->|"yes"| E5["OK: real path of current with rest appended, then dropDataVolume"]
    E3 -->|"ENOENT or ENOTDIR"| E6{"current is the filesystem root?"}
    E6 -->|"yes"| E7["OK: current with rest appended, then dropDataVolume"]
    E6 -->|"no"| E8["put the last name of current in front of rest, current is its parent"]
    E8 --> E3
```

### crossesPseudoFs

A link through `/proc/self/cwd` resolves differently in ksproxy and in the command it starts, so a link that leads into `/proc`, `/dev` or `/sys` is never accepted. The path is walked one name at a time and every link is read, not followed by the system.

```mermaid
flowchart TD
    X1["crossesPseudoFs of p, fsImpl"] --> X2["pending is the names of the absolute p, current is the root, hops is 0"]
    X2 --> X3{"names left in pending?"}
    X3 -->|"no"| X4["OK: false"]
    X3 -->|"yes"| X5["next is current joined with the first pending name, lstat of next"]
    X5 --> X6{"lstat fails?"}
    X6 -->|"yes"| X4
    X6 -->|"no"| X7{"a symbolic link?"}
    X7 -->|"no"| X8["current is next"]
    X8 --> X3
    X7 -->|"yes"| X9["hops grows by one"]
    X9 --> X10{"more than 40 hops?"}
    X10 -->|"yes"| X11["OK: true"]
    X10 -->|"no"| X12{"readlink of next fails?"}
    X12 -->|"yes"| X11
    X12 -->|"no"| X13["target is the link text resolved against current"]
    X13 --> X14{"target is /proc, /dev or /sys, or inside one?"}
    X14 -->|"yes"| X11
    X14 -->|"no"| X15["pending is the names of target followed by the rest of pending, current is the root"]
    X15 --> X3
```

### localFolderProblem, FOLDER_HOLDS_PROTECTED and isInside

`FOLDER_HOLDS_PROTECTED` is the refusal text of the last check. It names the kinds of file ksproxy keeps from local targets, never which file matched.

```mermaid
flowchart TD
    F1["localFolderProblem of cwd, env, protectedList, platform"] --> F2{"realish of cwd known, and crossesPseudoFs of cwd false?"}
    F2 -->|"no"| R1["REFUSE: folder cannot be resolved"]
    F2 -->|"yes"| F3{"real path over 400 bytes?"}
    F3 -->|"yes"| R2["REFUSE: folder path is too long"]
    F3 -->|"no"| F4{"real path is the filesystem root,<br/>or the real home folder is inside it?"}
    F4 -->|"yes"| R3["REFUSE: folder is too broad: pick a project folder, not CWD"]
    F4 -->|"no"| F5{"ownDirs, the root state folder, every project included, and the config folder:<br/>one of them, as written or real, inside the real path, or the real path inside one?"}
    F5 -->|"yes"| R4["REFUSE: folder overlaps ksproxy's own files"]
    F5 -->|"no"| F6{"a non-empty string in protectedList, as written or real, inside the real path?"}
    F6 -->|"yes"| R5["REFUSE: folder contains a file that ksproxy keeps from local targets (a kubeconfig, CA or client file named in an inventory)"]
    F6 -->|"no"| A1["ALLOW: null"]
    I1["isInside of child and parent"] --> I2{"case insensitive?"}
    I2 -->|"yes"| I3["compare both in lower case"]
    I2 -->|"no"| I4["compare as written"]
    I3 --> I5["true when equal, or child starts with parent followed by a separator, where a parent that already ends with a separator, like the root, gets none added"]
    I4 --> I5
```

### cleanPath, sessionProtected, protectedPaths, guardedPaths, looksSecret, localScope

#### cleanPath

This diagram shows how the PATH of a local target is cleaned.

```mermaid
flowchart TD
    P1["cleanPath of PATH and folders"] --> P2{"every folder resolves with realish?"}
    P2 -->|"no"| P3["OK: /usr/bin:/bin"]
    P2 -->|"yes"| P4["next PATH entry"]
    P4 --> P5{"absolute?"}
    P5 -->|"no"| P8["dropped"]
    P5 -->|"yes"| P6{"resolves, and its real path is not inside any folder?"}
    P6 -->|"no"| P8
    P6 -->|"yes"| P7["kept as written"]
    P7 --> P9{"more entries?"}
    P8 --> P9
    P9 -->|"yes"| P4
    P9 -->|"no"| P10{"anything kept?"}
    P10 -->|"yes"| P11["OK: kept entries joined"]
    P10 -->|"no"| P3
```

#### sessionProtected, protectedPaths, guardedPaths and localScope

This diagram shows the four helpers that build the lists of protected places and the scope of a check.

```mermaid
flowchart TD
    S1["sessionProtected of files"] --> S2["unique list: the files, the root state folder, every project included,<br/>the config folder, and their real paths"]
    Q1["protectedPaths of target"] --> Q2["the root state folder, every project included, the config folder, then target.protected entries"]
    Q2 --> Q3{"a non-empty string?"}
    Q3 -->|"no"| Q4["skipped"]
    Q3 -->|"yes"| Q5["kept, plus its real path when it resolves"]
    G1["guardedPaths of target and folder"] --> G2["each protect entry that is a non-empty string, joined to the folder, plus its real path when it resolves"]
    L1["localScope of target"] --> L2["platform, cwdReal from realish, protectedList from protectedPaths,<br/>guarded from guardedPaths joined to cwdReal, or to the target folder as written when cwdReal is null, an empty map of checked values"]
```

#### looksSecret

This diagram shows how one part of a path is judged to look like a secret file.

```mermaid
flowchart TD
    N1["looksSecret of a path part"] --> NA["the part in lower case"]
    NA --> NB{"one of the names: .env .envrc .npmrc .pypirc .netrc .pgpass .my.cnf .git-credentials .htpasswd .dev.vars .vault-token .s3cfg .terraformrc credentials credentials.json kubeconfig secrets.toml id_rsa id_dsa id_ecdsa id_ed25519 id_ecdsa_sk id_ed25519_sk .ssh .aws .gnupg .kube .azure?"}
    NB -->|"yes"| N3["true"]
    NB -->|"no"| NC{"starts with .env. ?"}
    NC -->|"yes"| ND{"ends with .example, .sample, .template or .dist?"}
    ND -->|"yes"| N4["false"]
    ND -->|"no"| N3
    NC -->|"no"| NE{"ends with .env .pem .key .p12 .pfx .jks .keystore .ppk .kdbx .kubeconfig .tfstate .tfstate.backup .tfvars or .tfvars.json?"}
    NE -->|"yes"| N3
    NE -->|"no"| N4
```

### Short reasons in the log

The diagrams draw a double quote as a single quote. This is the exact short text where the difference matters.

| Short reason | When it is given |
| --- | --- |
| `contains ".."` | an argument has a segment of two dots, so it could leave the folder |
| `outside paths` | a path that lies outside the `paths` of the target: of a listed program, matched by a wildcard of a listed rule, or of a reviewed command |

## src/kinds/local/scope.js

What the `programs` list of a local target adds to a call: the programs the owner lets run with any arguments inside `paths`. It holds which options are always refused, which arguments are paths, and which listed programs can act as the owner, for the warning. The path checks stay in `src/kinds/local/folder.js` and are reused as they are (`plainValues`, `valueProblem`, `isPath`, `pathsProblem`). `decideLocal` of `src/kinds/local/index.js` calls `programsOf`, `listedPathsProblem` for a listed rule and `programsProblem` for a listed program; `validate` uses `BARE_PROGRAM`, and `ruleWarnings` uses `actingPrograms`. `ACTING`, `OWN_G`, `actingName`, `longOption`, `optionRefused`, `sedProblem`, `pathProblem` and `SED_ADDRESS` are private to this file.

No program is refused for being listed: the owner chose it. A program word given as a path (`./run.sh`, `/usr/bin/cat`) is never one of the names, since `BARE_PROGRAM`, letters, digits and `_ . + -` not starting with `-`, has no slash. The program is found on the clean `PATH` of the session, so a file in the folder never replaces it.

### programNames, actingPrograms and programsOf

```mermaid
flowchart TD
    N1["programNames of program"] --> N2["base: the name after the last slash, in lower case"]
    N2 --> N3["stem: the base cut at the first dot, then digits, dashes and underscores at the end dropped"]
    N3 --> N5{"the stem one of OWN_G: gzip or gunzip, whose g belongs to the name?"}
    N5 -->|"yes"| N6["names: the base and the stem, no repeats"]
    N5 -->|"no"| N4["names: the base and the stem, each also without a leading g, gnu or bsd when something is left, no repeats"]
    A1["actingPrograms of a programs list"] --> A2["for each program, as the list writes it, each of its programNames"]
    A2 --> A3{"actingName of the name, or of its part before the first dash:<br/>in ACTING, the names of ACTING_PROGRAMS, or starts with a word of ACTING_PREFIXES?"}
    A3 -->|"yes for one name"| A4["kept"]
    A3 -->|"no"| A5["left out"]
    L1["programsOf of a session target and paths"] --> L2{"paths null or empty, or listedPrograms not a list?"}
    L2 -->|"yes"| L3["no programs"]
    L2 -->|"no"| L4["the strings of listedPrograms that BARE_PROGRAM matches"]
```

So `PYTHON3.12`, `node20`, `gawk-5.1`, `gnumake`, `gm4` and `bsdgit` all match, and so do `docker-buildx`, `ansible-galaxy` and `aws-sso` by the part before their first dash. `gzip` and `gunzip` are not taken for `zip` and `unzip`. `ACTING_PROGRAMS` by group, and `ACTING_PREFIXES`:

| Group | Programs |
|---|---|
| shells | sh, bash, rbash, zsh, dash, ksh, mksh, fish, csh, tcsh, pwsh, busybox, toybox |
| interpreters | node, nodejs, deno, bun, ruby, irb, erb, tclsh, wish, expect, osascript, awk, gawk, mawk, nawk, r, rscript, julia, java, jshell, groovy, scala, kotlin, swift, dotnet, ghci, runghc, erl, elixir, iex, guile, racket, sbcl, m4, dc, sqlite3, duckdb, and every name that starts with python, perl, php or lua |
| runners | env, xargs, exec, command, nohup, nice, timeout, time, watch, stdbuf, setsid, script, parallel, flock, taskset, ionice, chrt, caffeinate, arch, sandbox-exec, open, xdg-open, xcrun, tmux, screen, entr, ssh-agent, crontab, at, batch, launchctl, systemctl, systemd-run, taskpolicy, lockf, prlimit, shortcuts, automator |
| privileges | sudo, doas, su, pkexec, chroot, unshare, nsenter, runuser, setpriv, capsh, sg, newgrp, fakeroot |
| network | curl, wget, nc, ncat, netcat, socat, ssh, scp, sftp, rsync, ftp, lftp, telnet, openssl, http, xh, aria2c, rclone, dig, nslookup, host, mail, mailx, sendmail, mutt, psql, mysql, mongosh, redis-cli, pg_dump, pg_dumpall, mysqldump |
| editors | vi, vim, nvim, view, ex, ed, nano, pico, emacs, mg, micro, code, less, more, most, man |
| debuggers | lldb, gdb, strace, ltrace, dtrace, dtruss, valgrind, perf |
| builders | make, cmake, ninja, bazel, meson, scons, gradle, mvn, ant, rake, cargo, go, cc, gcc, g++, c++, clang, clang++, javac, xcodebuild |
| packages | npm, npx, yarn, pnpm, corepack, uv, uvx, poetry, conda, mamba, gem, bundle, bundler, composer, rustup, brew, port, apt, apt-get, dpkg, yum, dnf, rpm, apk, pacman, nix, nix-env, nix-shell, snap, flatpak, asdf, mise, and every name that starts with pip |
| documents | pandoc, latexmk, tex, latex, pdftex, pdflatex, xetex, xelatex, luatex, lualatex, groff, troff, nroff: they run filters or commands, or read any file |
| archives | tar, unzip, zip, cpio, pax, ditto: an unpacked member can have an absolute name, or be a link that points anywhere, which a program that follows links (zip -r, cp -RL, grep -R) then reads |
| accounts | ps, pgrep, pkill, kill, killall, lsof, top, htop, security, defaults, pbpaste, pbcopy, log, dscl, gpg, ssh-add, op, vault, pass, gh, glab, aws, gcloud, gsutil, az, doctl, heroku, flyctl, vercel, terraform, pulumi, ansible, helm, kubectl, docker, podman, nerdctl, minikube, git, svn, hg, ksproxy, ssh-keygen, oc, k9s, stern, kubectx, kubens, argocd, flux, istioctl, docker-compose, aws-vault, sops, bw, tofu, terragrunt, ansible-playbook, mdfind, screencapture |

### optionProblem, optionRefused and longOption

```mermaid
flowchart TD
    O1["optionProblem of program and args"] --> O2{"programNames holds sed?"}
    O2 -->|"yes"| O3["sedProblem of args, see its diagram"]
    O2 -->|"no"| O4{"programNames holds a key of REFUSED_OPTIONS:<br/>find, tar, cpio, pax, zip, unzip, sort, split, install, sdiff or diff3?"}
    O4 -->|"no"| O5["OK: null"]
    O4 -->|"yes"| O6["optionRefused with the rules of that program, for each arg and its index"]
    O6 --> O7{"an arg refused?"}
    O7 -->|"yes"| R1["REFUSE: option refused, naming the first such arg"]
    O7 -->|"no"| O8{"the rules have colon, and an arg holds a colon?"}
    O8 -->|"yes"| R2["REFUSE: remote archive, naming the first such arg"]
    O8 -->|"no"| O5
    F1["optionRefused of rules, arg, index"] --> F2{"arg an exact word of the rules, or longOption of arg and the rules?"}
    F2 -->|"yes"| F3["true"]
    F2 -->|"no"| F4{"a group of short flags: one dash and not two,<br/>or with oldStyle, tar, its first arg without a dash?"}
    F4 -->|"no"| F5["false"]
    F4 -->|"yes"| F6{"the group holds the letters of a short entry of the rules?"}
    F6 -->|"yes"| F3
    F6 -->|"no"| F5
    G1["longOption of arg and rules"] --> G2{"starts with two dashes, at least 3 characters long,<br/>and the part before the first equals sign is not a kept option?"}
    G2 -->|"no"| G3["false"]
    G2 -->|"yes"| G4["true when a long option starts with that part"]
```

GNU programs accept any start of a long option, so `--to-com=x` is `--to-command=x`. A kept option is an exact option of the same program that only shares a start with a refused one: `tar --checkpoint=1`, `tar --file=docs/a.tar` and `install --strip` run, `--checkpoint-a=x`, `--files-f=x` and `--strip-p=x` are refused. An option that only shares a shorter start, such as `sort --check` with `--compress-program`, is not a start of the refused one and runs without being kept. A letter of a group is refused wherever it stands, also in a value glued to the group (`-fdocs/T.tar`), so a path is given as its own word. `REFUSED_OPTIONS`:

| Program | Exact words | Letters in a group of short flags | Long options, also shortened | Kept | Colon |
|---|---|---|---|---|---|
| find | -exec, -execdir, -ok, -okdir | | | | no |
| tar | | I, F, P, C, T, also in the first argument without a dash (tar xPf) | --to-command, --use-compress-program, --checkpoint-action, --info-script, --new-volume-script, --rsh-command, --rmt-command, --absolute-names, --absolute-paths, --directory, --cd, --files-from, --insecure | --checkpoint, --file | yes |
| cpio | | | --insecure, --rsh-command | | yes |
| pax | | | | | yes |
| zip | | TT | --unzip-command | | no |
| unzip | | : | | | no |
| sort | | | --compress-program | | no |
| split | | | --filter | | no |
| install | | | --strip-program | --strip | no |
| sdiff | | | --diff-program | | no |
| diff3 | | | --diff-program | | no |

`sort --compress-program`, `split --filter`, `install --strip-program` and the `--diff-program` of `sdiff` and `diff3` name a program that the program runs. `cpio --insecure` unpacks members with absolute names and through links. The list is a best effort.

Colon means that every argument that holds `:` is refused, because the program can read an archive name with `:` as a remote archive (`HOST:FILE`) and the archive name cannot be told apart from the other words. `gtar`, `gnutar`, `bsdtar`, `gfind`, `bsdcpio`, `gsort`, `gsplit`, `ginstall` and the like have the rules of their program, by `programNames`.

### sedScripts

sed reads its first operand as the script unless a script comes from `-e` or `--expression`. GNU sed and BSD sed read the arguments differently (BSD stops at the first operand, and its `-i` and `-I` take the next argument), so the arguments are read once each way and every script found is checked.

```mermaid
flowchart TD
    S1["sedScripts of args: read as GNU sed, then as BSD sed"] --> S3["next arg"]
    S3 --> S4{"options ended, or the arg does not start with a dash, or is a single dash?"}
    S4 -->|"yes"| S5["an operand, and for BSD the options end here"]
    S4 -->|"no"| S6{"two dashes alone?"}
    S6 -->|"yes"| S7["the options end"]
    S6 -->|"no"| S8{"two dashes and a NAME, with or without a value after an equals sign?"}
    S8 -->|"yes"| S9{"NAME a start of file?"}
    S9 -->|"yes"| N1["null: a script from a file"]
    S9 -->|"no"| S10{"NAME a start of expression?"}
    S10 -->|"yes"| S11["a script: the value, else the next arg"]
    S10 -->|"no"| S12{"NAME a start of line-length, without a value?"}
    S12 -->|"yes"| S13["skip the next arg"]
    S8 -->|"no"| S14["a group of short flags: see sedScripts, a group"]
    S5 --> S15{"more args?"}
    S7 --> S15
    S11 --> S15
    S13 --> S15
    S12 -->|"no"| S15
    S14 --> S15
    S15 -->|"yes"| S3
    S15 -->|"no"| S16["no script from an option: the first operand is a script, possibly none"]
    S16 --> S17["OK: the scripts of both readings"]
```

#### sedScripts, a group

```mermaid
flowchart TD
    C1["next letter of the group after the dash"] --> C2{"f?"}
    C2 -->|"yes"| N1["null: a script from a file"]
    C2 -->|"no"| C3{"e?"}
    C3 -->|"yes"| C4["a script: the rest of the group, else the next arg, and the group ends"]
    C3 -->|"no"| C5{"a letter that takes a value: l for GNU, i or I for BSD?"}
    C5 -->|"yes"| C6["the value is the rest of the group, else the next arg is skipped, and the group ends"]
    C5 -->|"no"| C7{"i, for GNU: only a suffix glued to it?"}
    C7 -->|"yes"| C8["the group ends"]
    C7 -->|"no"| C9{"more letters?"}
    C9 -->|"yes"| C1
    C9 -->|"no"| C8
```

### sedScriptRefused and sedProblem

A word holds no space, backslash, semicolon or exclamation mark, so one script is one command after its address.

```mermaid
flowchart TD
    T1["sedScriptRefused of script"] --> T2{"a string?"}
    T2 -->|"no"| T3["false"]
    T2 -->|"yes"| T4["skip SED_ADDRESS: digits, commas, plus signs, and a regex between slashes with I or M after it"]
    T4 --> T5{"the command is s?"}
    T5 -->|"yes"| T6["the flags: what follows the third use of the separator, the character after s"]
    T6 --> T7["true when the flags hold e or w"]
    T5 -->|"no"| T8["true when the command is e, w, W, r or R"]
    P1["sedProblem of args"] --> P2{"sedScripts is null?"}
    P2 -->|"yes"| R1["REFUSE: sed script refused, a script read from a file cannot be checked"]
    P2 -->|"no"| P3{"sedScriptRefused of one of the scripts?"}
    P3 -->|"yes"| R2["REFUSE: sed script refused, naming the first such script"]
    P3 -->|"no"| P4["OK: null"]
```

### argumentValues and listedPathsProblem

```mermaid
flowchart TD
    V1["argumentValues of arg"] --> V2{"starts with a dash?"}
    V2 -->|"no"| V3["the arg itself"]
    V2 -->|"yes"| V4{"two dashes?"}
    V4 -->|"yes"| V5{"an equals sign?"}
    V5 -->|"yes"| V6["the value after the first equals sign"]
    V5 -->|"no"| V7["none"]
    V4 -->|"no"| V8["every tail from the third character: -oout gives out, ut and t, -o gives none"]
    L1["listedPathsProblem of the wildcard args, paths, scope"] --> L2{"paths null?"}
    L2 -->|"yes"| L3["OK: null"]
    L2 -->|"no"| L4["next arg that isPath"]
    L4 --> L5["pathsProblem of it"]
    L5 --> L6{"a problem?"}
    L6 -->|"yes"| R2["REFUSE: that problem"]
    L6 -->|"no"| L7{"more args?"}
    L7 -->|"yes"| L4
    L7 -->|"no"| L3
```

The wildcard args of a listed rule already passed `wildcardProblem`, so they are plain and inside the folder.

### programsProblem and pathProblem

```mermaid
flowchart TD
    Y1["programsProblem of tokens, paths, target, env, scope, for a program word of the list"] --> Y4["optionProblem of the program and the args"]
    Y4 --> Y5{"a problem?"}
    Y5 -->|"yes"| R1["REFUSE: that problem"]
    Y5 -->|"no"| Y6["next arg"]
    Y6 --> Y7{"options not ended, and the arg is two dashes?"}
    Y7 -->|"yes"| Y8["the options end, the two dashes are not checked"]
    Y7 -->|"no"| Y9["values: argumentValues of the arg, or after the options ended the arg itself and its argumentValues"]
    Y9 --> Y10["pathProblem of each value that isPath"]
    Y10 --> Y11{"a problem?"}
    Y11 -->|"yes"| R1
    Y11 -->|"no"| Y12{"more args?"}
    Y8 --> Y12
    Y12 -->|"yes"| Y6
    Y12 -->|"no"| Y13["ALLOW: null"]
```

A word after the two dashes is checked whole and also as a flag would be, without repeats: the two dashes may be the value of the flag before them, as in `sort -T -- -onotes`, where sort reads `-onotes` as `-o notes`.

```mermaid
flowchart TD
    X1["pathProblem of value, paths, target, env, scope"] --> X2{"plainValues: letters, digits and _ . / -, not starting with a slash or a dash?"}
    X2 -->|"no"| R1["REFUSE: not a plain path"]
    X2 -->|"yes"| X3["valueProblem of the checks of today, remembered in scope.checked"]
    X3 --> X4{"a problem?"}
    X4 -->|"yes"| R2["REFUSE: that problem"]
    X4 -->|"no"| X5["pathsProblem"]
```

### The reasons

The exact text of each reason given to the agent, with PROGRAM, OPTION, SCRIPT, VALUE and PATHS standing for the words it names:

| Short reason | Reason given to the agent |
| --- | --- |
| `option refused` | the option OPTION of PROGRAM can run other code or reach outside the paths, so it is always refused |
| `remote archive` | the argument VALUE holds ":", which PROGRAM can read as a remote archive (HOST:FILE), so it is always refused |
| `sed script refused` | a sed script read from a file cannot be checked, so -f and --file are always refused, or: the sed script SCRIPT runs a command, or writes or reads a file of its own, so it is always refused |
| `not a plain path` | the argument VALUE is not a plain relative path: a path is made of letters, digits and _ . / - and does not start with / or - |
| `outside paths` | the argument VALUE is outside the paths this target allows: PATHS, joined by a comma and a space (from `pathsProblem` of `src/kinds/local/folder.js`) |

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `option refused` | a listed find, tar, cpio, zip, unzip, sort, split, install, sdiff or diff3 with an option of `REFUSED_OPTIONS` |
| `remote archive` | a listed tar, cpio or pax with an argument that holds `:` |
| `sed script refused` | a listed sed with a script from a file, or one that runs a command or writes or reads a file of its own |
| `not a plain path` | for a listed program, a path that is absolute, or holds a character other than letters, digits and `_ . / -` |
| `outside paths` | a path, of a listed program or matched by a wildcard of a listed rule, that lies outside `paths` |

## src/kinds/engines/http.js

The http engine, shared by the custom `http` kind, `elasticsearch` and `rabbitmq`. It imports only `node:http`, `node:https`, `node:net`, `node:stream`, `node:zlib`, `src/allowlist.js`, `src/checks.js`, `src/text.js`, `jsonBodyForms`, `tooDeep` and `MAX_JSON_DEPTH` of `src/kinds/shared.js` and `streamConnector` of `src/kinds/engines/resp.js`, for a target behind a service tunnel. `readRequest` is the strict reader: every field of a request is hostile, and every refusal is an `AllowError` with a short text, thrown by `refuse`. The limits are `MAX_PATH_BYTES` 2048, `MAX_QUERY_NAMES` 50, a query name of at most 256 and a value of at most 2048 characters, and `MAX_BODY_BYTES` 65536. `METHODS` is GET, HEAD, POST, PUT, DELETE and PATCH, and `BODY_WORD` is the word `+body`. `PAGING_HINT`, `the API's own paging and filters (size, from, filter_path)`, is the `cutHint` of the kinds on this engine (see "The cut line, the end part and the hint" in the `src/tools.js` section). `isPlainObject` is an object that is not null and not an array; `describeChar` names a character as U+XXXX when it is not printable ASCII, else in double quotes.

### readRequest, the fields and the method

```mermaid
flowchart TD
    Q1["readRequest of input and the options, vhostSegment off by default"] --> Q2{"isPlainObject?"}
    Q2 -->|"no"| R1["REFUSE: invalid request, the request must be an object"]
    Q2 -->|"yes"| Q3{"a field other than method, path, query and body?"}
    Q3 -->|"yes"| R2["REFUSE: unknown field, naming it clipped to 40: headers, target or anything else"]
    Q3 -->|"no"| M1["readMethod"]
    M1 --> M2{"a string?"}
    M2 -->|"no"| R3["REFUSE: invalid method"]
    M2 -->|"yes"| M3{"upper-cased, one of METHODS?"}
    M3 -->|"no"| R4["REFUSE: method not allowed, naming it clipped to 20"]
    M3 -->|"yes"| Q4["readPath with vhostSegment, the next two diagrams, then readQuery, then readBody with the method"]
    Q4 --> Q5["OK: the upper-cased method, the segments, the query as name and value strings, the body as JSON text or undefined"]
```

### readPath, the shape

This diagram shows the checks on the path as a whole, in the order a caller meets them.

```mermaid
flowchart TD
    P1["readPath of path"] --> P2{"a string?"}
    P2 -->|"no"| R1["REFUSE: invalid path"]
    P2 -->|"yes"| P3{"over MAX_PATH_BYTES, 2048 bytes?"}
    P3 -->|"yes"| R2["REFUSE: path too long"]
    P3 -->|"no"| P4{"any whitespace, or a control character U+0000 to U+001F or U+007F to U+009F?"}
    P4 -->|"yes"| R3["REFUSE: space or control character"]
    P4 -->|"no"| P5{"starts with a slash? An absolute URL, a scheme or a backslash first does not"}
    P5 -->|"no"| R4["REFUSE: path not absolute, give the path only, the host comes from the target"]
    P5 -->|"yes"| P6{"a question mark or a number sign anywhere?"}
    P6 -->|"yes"| R5["REFUSE: query in path, give the query in query"]
    P6 -->|"no"| P7{"a backslash anywhere?"}
    P7 -->|"yes"| R6["REFUSE: backslash in path"]
    P7 -->|"no"| P8{"an at sign anywhere?"}
    P8 -->|"yes"| R7["REFUSE: at sign in path"]
    P8 -->|"no"| P11{"a semicolon anywhere? A servlet container cuts a segment at it, so two dots and a semicolon would act as two dots"}
    P11 -->|"yes"| R8["REFUSE: semicolon in path"]
    P11 -->|"no"| P9{"exactly one slash?"}
    P9 -->|"yes"| P10["OK: no segments, the base itself"]
    P9 -->|"no"| Z1["continues in: readPath, the segments"]
```

### readPath, the segments

This diagram shows the checks on the segments and on each character. `VHOST_SEGMENT` is a whole segment `%2F` or `%2f`, the default virtual host of RabbitMQ; only a kind that passes `vhostSegment` gets it past the encoding check, and every other check still applies to it. A semicolon is refused as written and as `%3B`: the engine sends `%3B` unchanged, but a proxy in front of the service may decode it before a servlet container reads the path.

```mermaid
flowchart TD
    Y1["comes from: readPath, the shape"] --> S1["the segments: the path after its first slash, split on slashes"]
    S1 --> S2{"an empty segment: two slashes in a row, or a slash at the end?"}
    S2 -->|"yes"| R1["REFUSE: empty segment"]
    S2 -->|"no"| S3{"a segment made only of dots: one, two or more?"}
    S3 -->|"yes"| R2["REFUSE: dot segment"]
    S3 -->|"no"| S4{"a percent sign not followed by two hex digits?"}
    S4 -->|"yes"| R3["REFUSE: bad percent-encoding"]
    S4 -->|"no"| V1{"vhostSegment on?"}
    V1 -->|"yes"| V2["the segments to check: every segment but one that is exactly %2F or %2f, VHOST_SEGMENT,<br/>so a%2Fb, %2F%2F and %2Fetc are still checked"]
    V1 -->|"no"| V3["the segments to check: every segment"]
    V2 --> S5{"ENCODED_FORBIDDEN in a segment to check: a percent-encoding, in any letter case, of a control character,<br/>of DEL, of a percent sign, a dot, a slash, a semicolon or a backslash?"}
    V3 --> S5
    S5 -->|"yes"| R4["REFUSE: encoded separator"]
    S5 -->|"no"| U1{"isUtf8 of every segment: decodeURIComponent does not throw? An overlong form such as %C0%AE fails"}
    U1 -->|"no"| R6["REFUSE: invalid UTF-8 encoding"]
    U1 -->|"yes"| S6{"a character other than a slash, a letter, a digit, or one of - . _ ~ ! $ and ' ( ) * + , = : and percent?"}
    S6 -->|"yes"| R5["REFUSE: character X not allowed, X from describeChar"]
    S6 -->|"no"| S7["OK: the segments as written, percent-encodings kept"]
```

### readQuery and queryValue

```mermaid
flowchart TD
    Q1["readQuery of query"] --> Q2{"absent?"}
    Q2 -->|"yes"| Q3["OK: no query"]
    Q2 -->|"no"| Q4{"isPlainObject?"}
    Q4 -->|"no"| R1["REFUSE: invalid query, must be an object of names and values"]
    Q4 -->|"yes"| Q5{"more than MAX_QUERY_NAMES, 50 names?"}
    Q5 -->|"yes"| R2["REFUSE: query too large"]
    Q5 -->|"no"| Q6{"each name 1 to 256 characters without a control character?"}
    Q6 -->|"no"| R1
    Q6 -->|"yes"| Q8{"the name in lower case one of METHOD_OVERRIDES: _method, x-http-method-override, x-method-override, x-http-method?"}
    Q8 -->|"yes"| R3["REFUSE: method override refused, the name clipped to 40, a server may read it as another method"]
    Q8 -->|"no"| V1["queryValue of each value"]
    V1 --> V2{"a finite number or true or false?"}
    V2 -->|"yes"| V3["its text"]
    V2 -->|"no"| V4{"a string of at most 2048 characters without a control character?"}
    V4 -->|"no, not a string, or too long, or a control character"| R1
    V4 -->|"yes"| V3
    V3 --> Q7["OK: name and value strings in the order given, encoded later by URLSearchParams, never matched by a rule, seen by a reviewer"]
```

### readBody

```mermaid
flowchart TD
    B1["readBody of body and method"] --> B2{"absent?"}
    B2 -->|"yes"| B3["OK: no body"]
    B2 -->|"no"| B4{"an object or an array, not null?"}
    B4 -->|"no"| R4["REFUSE: invalid body, must be a JSON object or array"]
    B4 -->|"yes"| B9{"nested more than MAX_JSON_DEPTH, 64 levels, by tooDeep, a cycle too?"}
    B9 -->|"yes"| R7["REFUSE: body too deep, nested more than 64 levels"]
    B9 -->|"no"| B5{"JSON.stringify works, a BigInt does not?"}
    B5 -->|"no"| R4
    B5 -->|"yes"| B6{"over MAX_BODY_BYTES, 64 KiB?"}
    B6 -->|"yes"| R5["REFUSE: body too large"]
    B6 -->|"no"| B7{"the method GET or HEAD?"}
    B7 -->|"yes"| R6["REFUSE: body not allowed"]
    B7 -->|"no"| B8["OK: the JSON text that is sent"]
```

### requestWords, reviewWords and segmentWord

This diagram shows how a request becomes words. The rules see `requestWords`; the reviewer sees `reviewWords`, so a cached approval of a path never covers the same path with another query. A segment `%2F` reaches `segmentWord` only from a kind that opted in, because the reader refuses it for the others.

```mermaid
flowchart TD
    W1["requestWords of method, segments, body"] --> W2["the method, then segmentWord of each segment, then BODY_WORD when a body is sent"]
    E1["reviewWords of the request"] --> E2["requestWords, then for each query name a question mark and URLSearchParams of that name and value, for example ?q=a+b"]
    E2 --> E3["OK: the words a reviewer sees as argv. Nothing is cut: a word over the reviewer's limit of 200 characters keeps the call from the reviewer"]
    G1["segmentWord of a segment"] --> G2{"VHOST_SEGMENT: exactly %2F or %2f?"}
    G2 -->|"yes"| G3["VHOST_WORD, the word /%2F with a capital F, whichever case was written, so one rule covers both"]
    G2 -->|"no"| G4["a slash and the segment as written: GET /_cat/indices gives GET, /_cat, /indices"]
```

### splitRule and matchRequestRule

This diagram shows how a rule becomes words and how it is tried.

```mermaid
flowchart TD
    S1["splitRule of a rule and the options, vhostSegment off by default"] --> S2{"two words, or three with BODY_WORD last?"}
    S2 -->|"no"| S0["null: not an http rule"]
    S2 -->|"yes"| S3{"the method one of METHODS or a star, the path starting with a slash, no empty segment?"}
    S3 -->|"no"| S0
    S3 -->|"yes"| V1{"a segment exactly %2F or %2f, and vhostSegment off?"}
    V1 -->|"yes"| S0
    V1 -->|"no"| S6{"three dots only as the last segment, or not at all?"}
    S6 -->|"no"| S0
    S6 -->|"yes"| S4["ruleWord of each segment: a star stays a star, three dots stay three dots,<br/>backslash star becomes the literal word slash star, anything else segmentWord, logs-star and %2F included"]
    S4 --> S5["OK: the words and whether the rule ends in BODY_WORD"]
    M1["matchRequestRule of words, rule and the options"] --> M2{"isRegexRule?"}
    M2 -->|"yes"| M3["matchRule: the pattern must match the words joined by single spaces, BODY_WORD included, at most 1000 characters"]
    M2 -->|"no"| M4{"splitRule with the options gives null?"}
    M4 -->|"yes"| M5["no match"]
    M4 -->|"no"| M6{"the rule ends in BODY_WORD exactly when the words do?"}
    M6 -->|"no"| M5
    M6 -->|"yes"| M7["matchRule of the words without BODY_WORD and the rule words: a star is one segment, the word /%2F included, three dots the rest"]
```

### validateBaseUrl and buildUrl

```mermaid
flowchart TD
    V1["validateBaseUrl of value and where"] --> V2["checkServiceUrl, in the src/checks.js section"]
    V2 --> V3["OK: its href, with a trailing slash added when it has none"]
    B1["buildUrl of baseUrl, segments, query"] --> B2["the text: the base's origin, the base's path, the segments joined by slashes"]
    B2 --> B3{"a query?"}
    B3 -->|"yes"| B4["the search part from URLSearchParams of the name and value strings"]
    B3 -->|"no"| B5{"the built URL has the base's origin, its path starts with the base's path, and it has no fragment?"}
    B4 --> B5
    B5 -->|"no"| R1["REFUSE: path leaves base, the path would leave the base URL of the target"]
    B5 -->|"yes"| B6["OK: its href"]
```

The reader already refuses everything that could move the URL, so this check is a second guard; a direct call with a segment such as two dots or one with a number sign reaches it. A segment `%2F` or `%2f` is kept as written: `URL` neither decodes it into a slash nor encodes its percent sign again, so the built path still starts with the base's path and the request line carries `%2F` as the agent wrote it.

### authVariables, authSecrets, headerNameProblem, authProblem and authHeader

```mermaid
flowchart TD
    U1["authSecrets of auth"] --> U2["env: authVariables of auth, files: none, and users: the basicUserEnv of basic auth, a user name is not a secret"]
    A1["authVariables of auth"] --> A2{"which form?"}
    A2 -->|"null, no auth"| A3["none"]
    A2 -->|"bearerEnv"| A4["that variable"]
    A2 -->|"basicUserEnv and basicPasswordEnv"| A5["both, user first"]
    A2 -->|"headerName and headerEnv"| A6["headerEnv"]
    H1["headerNameProblem of name"] --> H2{"1 to 64 letters, digits and dashes, and not host, content-length,<br/>transfer-encoding, connection, cookie, authorization, accept, content-type, proxy-authorization, proxy-connection or trailer in any case?<br/>Node sets proxy-authorization and proxy-connection for a plain http request to a proxy, and refuses trailer when the request ends. A name that is not a string is a problem too"}
    H2 -->|"yes"| H3["null"]
    H2 -->|"no"| H4["must be letters, digits and dash, and not one of those"]
    P1["authProblem of auth and the secrets"] --> P2{"which form?"}
    P2 -->|"null"| P3["null"]
    P2 -->|"basic"| P4{"the user holds a control character or a colon?"}
    P4 -->|"yes"| P5["USER_VAR holds a character that is not allowed"]
    P4 -->|"no"| P6{"the password holds a control character?"}
    P6 -->|"yes"| P7["PASSWORD_VAR holds a character that is not allowed"]
    P6 -->|"no"| P3
    P2 -->|"bearer or header"| P8{"the value at least one character, and only printable ASCII, U+0020 to U+007E? An empty value fails"}
    P8 -->|"yes"| P3
    P8 -->|"no"| P9["VAR holds a character that is not allowed: a newline cannot split a header, and an empty value is refused the same way"]
    G1["authHeader of auth and the secrets"] --> G2["null: no header. bearer: authorization Bearer TOKEN.<br/>basic: authorization Basic and base64 of user, colon, password. header: the lower-cased name and the value"]
```

### hideSecrets, sentValue, trimmedForms and encodedForms

`hideSecrets` hides every place of the text that a value covers. It finds every occurrence of every value in the text as it came (`indexOf`, going on one character after each place, so occurrences that overlap are found too), and each run of covered characters becomes one `[hidden]`; two occurrences that only touch give two. Three older ways each had a leak. Replacing the values one after the other, the longest first, looked at earlier `[hidden]` words again: a value that is a piece of that word (such as `[`) was replaced inside them, and a cut piece of a secret could grow past what `cutRoom` leaves out. It also left the start of a shorter value in clear when a longer one overlapped its end. Taking the value that starts first left the rest of a longer value in clear when a shorter one overlapped its start: an agent that wrote a user name less its last characters before a password that the target printed could see the rest of that password. Covering every place leaves nothing of either value. No regular expression is built from the values: the engine refused one built from a very long hidden text, and the call then answered with no output.

```mermaid
flowchart TD
    S1["hideSecrets of text and values"] --> S2["spans: for each different value that is not empty, the start and the end of every occurrence in the text,<br/>found by indexOf from one character after the one before, so overlapping ones are found"]
    S2 --> S3{"any span?"}
    S3 -->|"no"| S4["OK: the text as it is"]
    S3 -->|"yes"| S5["the spans in the order of their starts, and the first one as the run"]
    S5 --> S6{"the next span starts before the end of the run?"}
    S6 -->|"yes"| S7["the run ends at the later of the two ends"]
    S6 -->|"no, it only touches it or comes later"| S8["out: the text before the run and the word hidden in square brackets, then this span is the run"]
    S7 --> S6
    S8 --> S6
    S6 -->|"no span left"| S9["OK: out, the text before the last run, the word hidden in square brackets, and the text after it,<br/>so a service that echoes the request headers gives no credential to the agent"]
```

```mermaid
flowchart TD
    E1["encodedForms of auth and the secrets"] --> E2{"which auth?"}
    E2 -->|"basic"| E3["the base64 of user, colon, password: the Authorization header without Basic and a space.<br/>Spaces at the ends of the password are inside it"]
    E3 --> E9["then sentValue of the user name and of the password, each where it is not empty and not the same as the value:<br/>a server that decodes the header and trims them shows them so"]
    E2 -->|"bearer or header, an API key as a header"| E6["sentValue of the one value: what the wire carries"]
    E6 --> E7{"empty, or the same as the value?"}
    E7 -->|"yes"| E4["no own form: the core hides the value as given anyway"]
    E7 -->|"no"| E8["that form: a server that shows the header back shows it"]
    E2 -->|"no auth"| E4
    E9 --> E5["OK: the own forms, then jsonBodyForms of every secret value and of the own form: each as a JSON body shows it"]
    E4 --> E5
    E8 --> E5
    V1["sentValue of a header value"] --> V2["OK: the value without spaces, tabs or line ends at its two ends, as fetch sent it.<br/>requestHeaders sends every value so, and encodedForms hides a secret so"]
    T1["trimmedForms of a value"] --> T2{"sentValue of it empty, or the same as the value?"}
    T2 -->|"yes"| T3["OK: no form"]
    T2 -->|"no"| T4["OK: that one form. encodedForms uses it, and hiddenForms of the mcp kind for a local server"]
```

`sentValue` is the one place that says how a header value goes on the wire, so the form that is hidden is the form that is sent. Basic auth sends the spaces at the ends of the user name and the password inside the base64, but a server that decodes the header and trims them shows them without them, so those forms are hidden too; the bytes sent do not change. A token with a space at its end is sent without it, and a server that shows the request headers back shows it without it: the value as given is then not found. A space at the start of a bearer token or an API key stays inside its header (after `Bearer` or `ApiKey`), so the form without it is a piece of what is sent, and hiding that piece hides the credential. When that form is shorter than 8 characters, start warns as for any short form (`shortFormSources` in the `src/start.js` section).

### send, the request

This diagram shows how the one request is sent. The engine sent it with `fetch` before; `fetch` ignores a `Host` header, so a request over a tunnel would carry the wrong host, and it now goes through `node:http` or `node:https`. The request headers are those `fetch` sent, in the same order, with one more: `connection: close`. Every request has its own connection, closed when the reply was read, so no socket stays after a call or after the session. The reply is read as `fetch` read it, except that trailing spaces of a content type are dropped. `connect` is for a tunnel: it gives the socket the request is written to.

```mermaid
flowchart TD
    N1["send of baseUrl, headers, method, segments, query, body, timeoutMs, maxBytes, signal and an optional connect"] --> N2["buildUrl, a refusal is thrown"]
    N2 --> N10{"connect given?"}
    N10 -->|"yes"| N11["forms: none, a tunnelled request never uses a proxy of the environment"]
    N10 -->|"no"| N12["forms: proxyLoginForms of the proxyEnv of the global agent, which node:http and node:https share"]
    N11 --> N3["stop: the time limit, and the signal of the call when one is given"]
    N12 --> N3
    N3 --> N9{"stop has fired already?"}
    N9 -->|"yes"| T2["OK: timed out, exit code null, no output, and no connection is made: no ssh child of a tunnel starts"]
    N9 -->|"no"| N4["requestHeaders of the URL, the method, the headers and the body, the next diagram. No header comes from the agent"]
    N4 --> N5["exchange of the URL with the method, those headers, the body, stop and connect, the next diagram"]
    N5 --> N6{"it rejected?"}
    N6 -->|"yes, and stop fired"| T1["OK: timed out, exit code null, no output"]
    N6 -->|"yes, any other error"| F1["OK: exit code 1, stderr the service could not be reached, nothing of the error"]
    F1 --> F2{"reachReason of the error gives a reason?"}
    F2 -->|"yes"| F3["the reason also kept on the result as a property that is not enumerable, for httpVerdict only: no copy of the result and no answer of a call carries it"]
    F2 -->|"no"| F4["no reason: httpVerdict says could not connect alone"]
    N6 -->|"no"| Z1["the reply and release, continues in: send, the reply"]
```

### reachReason and REASONS

`reachReason` gives the fixed reason of a request that got no response, chosen by the code of its error only: `send` keeps it for the doctor check of elasticsearch and rabbitmq (see `httpVerdict`), and the MCP client gives it with `unreachable` (`fetchOnce`).

```mermaid
flowchart TD
    R1["reachReason of an error"] --> R2{"the code of its cause, else its own code, is in the fixed list?"}
    R2 -->|"yes"| R3["OK: the fixed reason of that code"]
    R2 -->|"no"| R4["OK: undefined, so no reason. The message of the error is never read"]
```

The fixed list of `reachReason`, `REASONS`, gives one text for each group of codes:

```mermaid
flowchart TD
    Q1["REASONS, by the code of the error"] --> Q2["UNABLE_TO_VERIFY_LEAF_SIGNATURE, SELF_SIGNED_CERT_IN_CHAIN, DEPTH_ZERO_SELF_SIGNED_CERT,<br/>UNABLE_TO_GET_ISSUER_CERT, UNABLE_TO_GET_ISSUER_CERT_LOCALLY, CERT_UNTRUSTED:<br/>the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)"]
    Q1 --> Q3["CERT_HAS_EXPIRED, CERT_NOT_YET_VALID: the server's certificate has expired or is not valid yet"]
    Q1 --> Q4["ERR_TLS_CERT_ALTNAME_INVALID, HOSTNAME_MISMATCH: the server's certificate is for another host name"]
    Q1 --> Q5["ECONNREFUSED: the connection was refused"]
    Q1 --> Q6["ENOTFOUND, EAI_AGAIN: the host name was not found"]
    Q1 --> Q7["ETIMEDOUT, UND_ERR_CONNECT_TIMEOUT: the connection timed out"]
    Q1 --> Q8["ECONNRESET, UND_ERR_SOCKET: the connection was closed by the other side"]
```

### requestHeaders and exchange

`FETCH_HEADERS` are the headers `fetch` added on its own: `accept-language` `*`, `sec-fetch-mode` `cors` and `user-agent` `node`. `ACCEPT_ENCODING` is what it asked for: `gzip, deflate`, and `br, gzip, deflate` over https. `BAD_PORTS` is the list of ports that `fetch` refused, kept so that a target on one of them fails as before: 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697 and 10080. The default port of a scheme (80 or 443) is never written in a URL, so it is never in the list. The header order is: host, `connection: close`, the given headers, `FETCH_HEADERS`, `accept-encoding`, `content-length`. A name of `FETCH_HEADERS`, or `accept-encoding`, that the given headers hold already (the header form of auth with `headerName` `User-Agent`, for example) is left out, so each name is sent once, with the credential, as `fetch` sent one value. The headers go to Node as an object, not as a flat list: only then does Node add `proxy-authorization` (and `proxy-connection`) to a plain `http` request that goes to a proxy with a login. Without a proxy the bytes are the same as with the list. One difference of an object is kept as it is: a header name made only of digits, such as `123` (but not one that starts with `0` and has more digits), comes first, before `host`, because an object puts such keys before all others. The header form of auth allows such a name; the bytes are still a valid request.

```mermaid
flowchart TD
    H1["requestHeaders of url, method, headers, body"] --> H2["host: the host of the URL, brackets of an IPv6 address and a port that is not the default kept"]
    H2 --> H3["connection close, then the given headers, accept application/json and any (ACCEPT), content-type application/json only with a body,<br/>each value as sentValue gives it, without spaces, tabs or line ends at its two ends, as fetch sent it"]
    H3 --> H4["FETCH_HEADERS, then accept-encoding from ACCEPT_ENCODING for the scheme"]
    H4 --> H9{"the given headers hold that name already?"}
    H9 -->|"yes"| H10["left out: the name is sent once, with the given value"]
    H9 -->|"no"| H11["added"]
    H10 --> H5{"a body?"}
    H11 --> H5
    H5 -->|"yes"| H6["content-length: its size in bytes"]
    H5 -->|"no, and a POST, PUT or PATCH"| H7["content-length 0"]
    H5 -->|"no, and a GET, HEAD or DELETE"| H8["no length"]
    H6 --> H12["OK: one object of names and values in this order, so that Node adds proxy-authorization for a proxy.<br/>A name made only of digits comes first, before host, as an object puts such keys first: still a valid request"]
    H7 --> H12
    H8 --> H12
```

```mermaid
flowchart TD
    E1["exchange of url, method, headers, body, signal, connect"] --> E2{"the port in BAD_PORTS?"}
    E2 -->|"yes"| X1["REJECT: no request is sent"]
    E2 -->|"no"| E3{"connect given?"}
    E3 -->|"yes"| E4["the socket comes from connect, for https a TLS socket that connect made. No agent: nothing else is destroyed"]
    E3 -->|"no"| E5["requestAgent of node:http or node:https, the diagram after this one"]
    E4 --> E6["make the request, the headers in this order, ALPN http/1.1 only, the stop signal"]
    E5 --> E6
    E6 --> E9{"making it threw, such as for a header value that cannot be sent?"}
    E9 -->|"yes"| X2
    E9 -->|"no"| E12["add the listener of stop, removed when the request closes"]
    E12 --> E10["end the request, the body written at once"]
    E10 --> E11{"ending it threw, such as for a trailer header without chunks?"}
    E11 -->|"yes"| X3
    E11 -->|"no"| E7{"what comes back first?"}
    E7 -->|"stop fires first, even when connect gave no socket and Node still waits for one"| X4["REJECT, destroy the sockets of the agent and the request: a socket that comes later is destroyed too"]
    E7 -->|"an error: no connection, no answer, a TLS failure, a refused CONNECT"| X2["REJECT and destroy the sockets of the agent"]
    E7 -->|"a 100 Continue that was not asked for, or a 101 switch of protocol"| X3["REJECT, destroy the sockets of the agent, and the request, the socket or the reply, as fetch failed.<br/>A socket of connect goes with the request"]
    E7 -->|"a status below 100, such as 000 or 099: no usable answer, as fetch failed"| X3
    E7 -->|"a 102, a 103 or another 1xx"| E7
    E7 -->|"a final reply, 600 to 999 too, as fetch gave them"| E8["OK: the reply, its body not read yet, and release, which destroys the reply and the sockets of the agent.<br/>A later error or stop no longer destroys the agent: send releases it when it is done with the body"]
```

```mermaid
flowchart TD
    R1["requestAgent of transport"] --> R2["a new agent of node:http or node:https for this one request, without keep-alive,<br/>with proxyEnvOf the proxyEnv of the global agent: a proxy only with NODE_USE_ENV_PROXY, the variables and NO_PROXY read as fetch read them"]
    R2 --> R3["its createConnection keeps every socket it makes, the one to a proxy too"]
    R3 --> R4["OK: the agent and destroy, which destroys every socket it made.<br/>The destroy of Node's agent misses the socket to a proxy that refused a CONNECT or never answered, as Node never lists it"]
```

### send, the reply

This diagram shows how the reply becomes the result; no reply header but the content type is ever shown. `contentTypeOf` does not shorten the content type: the core hides the secrets after `send`, and a clip before that would show the start of a credential that a server put in the header. A result whose body was read, and that did not time out, says `ownStderr: true`: its stderr is empty or `the reply was cut off`, a text the engine wrote whole, which the core shows whole (see `fitStreams` in the `src/tools.js` section).

```mermaid
flowchart TD
    Y1["comes from: send, the request"] --> C1{"a HEAD, or a status 204, 205 or 304?"}
    C1 -->|"yes"| C2["no codings"]
    C1 -->|"no"| C3["the codings: headerOf content-encoding in lower case, split on commas, none when absent or empty"]
    C3 --> C4{"more than MAX_CODINGS, 5?"}
    C4 -->|"yes"| F2["release. OK: exit code 1, stderr the service could not be reached, as fetch failed"]
    C4 -->|"no"| H1
    C2 --> H1["the head: HTTP STATUS, a new line, content-type: contentTypeOf the reply, an empty line"]
    H1 --> H3{"a status from 300 to 399?"}
    H3 -->|"yes"| H4["release, the body is not read and no second request is made"]
    H4 --> H5["OK: exit code 1, the head, stderr the service answered with a redirect, which is not followed. The location is never shown"]
    S1["every stdout with text in this diagram, never stderr: shown of it"] --> S2{"any form of a proxy login?"}
    S2 -->|"no"| S3["the text as it is"]
    S2 -->|"yes"| S4["hideSecrets of the text and the forms: each covered run becomes the word hidden in square brackets,<br/>so a proxy that shows the request head gives no login to the agent"]
    H3 -->|"no"| L0["decodersOf the codings, the next diagram, joined after the reply by pipeline"]
    L0 --> L1["readLimited of the decoded body: chunks while the total of decoded bytes stays within maxBytes, the chunk that passes it is cut to fit, truncated is set and the stream is left and destroyed. A body of exactly maxBytes is not truncated"]
    L1 --> L4["release: destroy the reply and every socket of the agent, so no connection stays"]
    L4 --> L2{"the stream broke, the connection or a decoder?"}
    L2 -->|"yes, and stop fired"| T1["OK: timed out, exit code null, the head and the part read"]
    L2 -->|"yes, another error"| F1["OK: exit code 1, the head and the part read, stderr the reply was cut off, ownStderr, cutOff: the body did not end on its own"]
    L2 -->|"no"| L3{"a status from 200 to 299?"}
    L3 -->|"yes"| O1["OK: exit code 0, the head and the body as UTF-8 text, empty stderr, ownStderr, truncated when it was cut"]
    L3 -->|"no"| O2["OK: exit code 1, the same: a 404 is a failed call, not a refusal"]
```

### widenNoProxy, noProxyForms, proxyEnvOf and proxyLoginForms

With `NODE_USE_ENV_PROXY=1` the agent of one request chooses the proxy variables and matches `NO_PROXY` by Node's rules. `fetch`, which sent the requests before, read them otherwise, and `proxyEnvOf` gives the agent a copy of the environment that Node reads as `fetch` read the original. Node takes `http_proxy`, `https_proxy` and `no_proxy` when they are not empty, and else the upper-case one; `fetch` took the lower-case one whenever it was set, also to an empty text, and for an `https` target the http proxy when no https proxy was given (unset or empty). So in the copy the upper-case variable of each pair is left out when the lower-case one is set, and when no https variable then gives a proxy, the http proxy that counts, if any, is the https proxy too. Which variable counts is as `fetch` chose it, but not every value: Node uses a proxy value only when it starts with `http://` or `https://` in lower case, so a value written with an upper-case scheme (`HTTP://...`), with a space before it, or with another scheme (`socks5://...`) was used by `fetch` and is not used by Node, and such a request goes direct. Its `NO_PROXY` and `no_proxy` are widened (`widenNoProxy`), so a host that `fetch` sent direct still goes direct. Node 24 splits the value on commas only and compares each entry, in lower case and without spaces at its ends, with the host (an IPv6 host without its brackets) and with the host, a colon and the port (the default port too): `*` is every host, `.name` is the name and its sub-names, `*.name` only its sub-names, a bare name only that name, and a range of two IPv4 addresses with `-` the addresses between them. `fetch` split on commas and white space, dropped one `*.` or `.` at the start, read what was left as the name and its sub-names, `[::1]` as that address, and `name:port` as the name and its sub-names on that port; `*` counted only as the whole value. Node has no form for the sub-names on one port, so `name:port` stays as written: it covers only that name on that port, and is never widened to every port. `*.name:port` and `.name:port` cover nothing in Node, so they also give `name:port`: the name on that port goes direct, its sub-names on that port still go to the proxy. `*.name` also gives `name`. These shorter forms come only for a plain name (`isPlainName`): not empty, without `*` or `:`, and not starting with `.`; so `*.*`, `*.*.corp.example` and `*..corp.example` stay as written, as `fetch` read them as no host. A bracketed IPv6 entry with a port, such as `[::1]:8080`, also stays as written when the form without brackets (`::1:8080`) is an IPv6 address of its own, which Node would send direct on every port. Four forms still go direct in Node where `fetch` sent them to the proxy. They are not rewritten into a form that goes to the proxy, because Node reads each of them as "go direct", which sends nothing to a third party, and dropping an entry the owner wrote would be a guess: a `*` inside a list (such as `a.example,*`), a `*` with spaces around it as the whole value (`" * "`, which Node reads as every host and `fetch` did not), a range of two IPv4 addresses (`192.0.2.1-192.0.2.9`), and an IPv6 address without brackets (`::1`). A value without an entry, such as `" "`, stays as written: Node reads it as it read the original. A proxy that echoes the request head would show its own login: `proxyLoginForms` gives the forms that `send` hides in stdout, for every proxy variable. The base64 form is always hidden. The password is hidden from `SHORT_PASSWORD`, 8 characters, on; with an empty password the user name is the secret (a token as the user) and is hidden from 8 characters on. With a password the user name is never hidden alone: a short word such as `a` would be hidden in every reply and break `application/json` into pieces.

```mermaid
flowchart TD
    W1["widenNoProxy of a value"] --> W2["split on commas and white space, as fetch split it, the empty entries dropped"]
    W2 --> W3{"any entry?"}
    W3 -->|"no"| W4["OK: the value as written, so Node reads it as it read the original and does not take the other variable"]
    W3 -->|"yes"| W5["OK: noProxyForms of each entry, joined by commas"]
    P1["proxyEnvOf of proxyEnv"] --> P2{"undefined?"}
    P2 -->|"yes"| P3["OK: undefined, no proxy"]
    P2 -->|"no"| P5["a copy"]
    P5 --> P6["for each pair http_proxy and HTTP_PROXY, https_proxy and HTTPS_PROXY, no_proxy and NO_PROXY:<br/>the upper-case one left out when the lower-case one is set, also to an empty text, as fetch chose"]
    P6 --> P7{"https_proxy and HTTPS_PROXY both unset or empty?"}
    P7 -->|"yes"| P8["https_proxy: the http_proxy or HTTP_PROXY that is left, if any, as fetch used the http proxy for https"]
    P7 -->|"no"| P4
    P8 --> P4["OK: the copy, NO_PROXY and no_proxy, where set, as widenNoProxy gives them"]
```

```mermaid
flowchart TD
    F1["noProxyForms of an entry"] --> F2{"a star alone?"}
    F2 -->|"yes"| F3["OK: the entry as written"]
    F2 -->|"no"| S1{"starts with a star and a dot, or a dot?"}
    S1 -->|"yes"| S2{"the rest is a name, a colon and a port?"}
    S2 -->|"yes"| S3{"isPlainName of that name: not empty, no star or colon, not starting with a dot?"}
    S3 -->|"yes"| S4["OK: the entry and name colon port, as Node reads the entry as no host. Its sub-names on that port: no form"]
    S3 -->|"no"| F3
    S2 -->|"no"| S5{"a star and a dot, and the rest a plain name?"}
    S5 -->|"yes"| F9["OK: the entry and the name without them: the name itself"]
    S5 -->|"no: a dot and a name, which Node reads as fetch did, or no plain name, such as a star and a dot and a star"| F3
    S1 -->|"no"| F4{"an IPv6 address in brackets, with or without a colon and a port?"}
    F4 -->|"yes"| F5{"no port, or the form without brackets is not an IPv6 address of its own?"}
    F5 -->|"yes"| F6["OK: the entry and the form without brackets, which Node compares"]
    F5 -->|"no, such as ::1:8080, which Node would send direct on every port"| F3
    F4 -->|"no"| F7{"an IP address, a name with a colon and a port, or starts with a bracket?"}
    F7 -->|"yes"| F3
    F7 -->|"no, a bare name"| F10["OK: the entry, and a dot and the entry: its sub-names"]
```

```mermaid
flowchart TD
    L1["proxyLoginForms of proxyEnv"] --> L2{"undefined?"}
    L2 -->|"yes"| L3["OK: no form"]
    L2 -->|"no"| L4["for each of HTTP_PROXY, http_proxy, HTTPS_PROXY, https_proxy"]
    L4 --> L5{"set, a URL, and with a user name or a password?"}
    L5 -->|"no"| L6["no form of it"]
    L5 -->|"yes"| L7["the user name and the password, each percent-decoded as Node decodes them, as written when that fails"]
    L7 --> L8["the base64 of user, colon, password that Node sends, always"]
    L8 --> L13{"the password empty?"}
    L13 -->|"yes"| L14["the secret is the user name, a token as the user"]
    L13 -->|"no"| L15["the secret is the password. The user name alone never: a short word would be hidden in every reply"]
    L14 --> L10{"the secret has at least SHORT_PASSWORD, 8, characters?"}
    L15 --> L10
    L10 -->|"yes"| L11["and the secret"]
    L10 -->|"no"| L12["not the secret"]
    L6 --> L9["OK: the forms of every variable"]
    L11 --> L9
    L12 --> L9
```

### headerOf, contentTypeOf, decodersOf and inflater

The body is decoded as `fetch` decoded it, with the same lenient settings (a body cut in the middle of its compressed form gives what was decoded, as with curl), and the read limit counts decoded bytes, as before. A body that a server compressed very much is stopped at the limit: leaving the stream destroys every decoder, so nothing more is decoded.

```mermaid
flowchart TD
    G1["headerOf of the reply and a name"] --> G2["every value of that name in the raw headers, in any letter case, joined by a comma and a space, or null when there is none"]
    T1["contentTypeOf of the reply"] --> T2{"headerOf content-type is null?"}
    T2 -->|"yes"| T3["(none)"]
    T2 -->|"no"| T4["the value without control characters, not shortened. An empty value stays empty"]
    D1["decodersOf the codings"] --> D2["each coding without spaces at its ends, the last one first: it was applied last"]
    D2 --> D3{"each one of gzip, x-gzip, deflate, br, zstd?"}
    D3 -->|"no, one is not known"| D4["no decoder at all: the body as it came, as fetch gave it"]
    D3 -->|"yes"| D5["one new decoder each: gzip and x-gzip gunzip, deflate the inflater, br brotli, zstd zstd, flushing as fetch did"]
    I1["inflater"] --> I2{"the first chunk says a zlib stream, its low four bits are 8?"}
    I2 -->|"yes"| I3["inflate"]
    I2 -->|"no"| I4["raw inflate"]
    I3 --> I5["each chunk written to it, what it gives passed on, its error the error of the inflater"]
    I4 --> I5
    I5 --> I6["at the end it is ended and waited for, an empty body gives nothing. Destroying the inflater destroys it"]
```

### urlAddress, tunnelConnect and connectOf

What the three http kinds give a service tunnel. The address is built from the URL of the target, which holds no secret; the stream engine checks it again before any ssh starts (`streamArgs` in the `src/kinds/engines/tunnel.js` section), so a name it cannot take, or an IPv6 address with jumps, skips the target there.

```mermaid
flowchart TD
    U1["urlAddress of baseUrl"] --> U2["the host of the URL as the URL parser wrote it, an IPv6 address in brackets"]
    U2 --> U3{"the URL names a port?"}
    U3 -->|"yes"| U4["OK: host colon that port"]
    U3 -->|"no"| U5["OK: host colon 443 for https, 80 for http"]
    C1["tunnelConnect of the tunnel of an opened entry"] --> C2["open: streamConnector of the tunnel, in the src/kinds/engines/resp.js section"]
    C2 --> C3["the connect of send: Node calls it inside request with the options of the request, made from the URL"]
    C3 --> C4["host: the host name of the URL, no port: the tunnel knows its address. Server name: that host, none when it is an IP address. ALPN: that of the request, http/1.1"]
    C4 --> C5{"https?"}
    C5 -->|"no"| C6["OK: tunnel.connect, one new stream, is the socket. A throw goes up through request, and send says the service could not be reached"]
    C5 -->|"yes"| C7["OK: a TLS socket over that stream with Node's default authorities and the certificate checked against the host, as a direct request.<br/>A throw of tls.connect destroys the stream first"]
    C6 --> C8["the reply read or given up, the socket is destroyed or ended, and with it the stream and its ssh child"]
    C7 --> C8
    O1["connectOf of an opened entry, or undefined"] --> O2{"it has a tunnel?"}
    O2 -->|"no"| O3["OK: nothing, send connects as it always did"]
    O2 -->|"yes"| O4["OK: connect, tunnelConnect of that tunnel"]
```

### Short reasons in the log

| Short reason | Where |
| --- | --- |
| `invalid request` | the request is not a plain object |
| `unknown field` | a field other than method, path, query and body |
| `invalid method` | the method is not a string |
| `method not allowed` | the method, upper-cased, is not one of `METHODS` |
| `invalid path` | the path is not a string |
| `path too long` | the path is over 2048 bytes |
| `space or control character` | the path holds whitespace or a control character |
| `path not absolute` | the path does not start with a slash |
| `query in path` | the path holds a question mark or a number sign |
| `backslash in path` | the path holds a backslash |
| `at sign in path` | the path holds an at sign |
| `semicolon in path` | the path holds a semicolon, which a servlet container reads as the start of a path parameter |
| `empty segment` | two slashes in a row, or a slash at the end |
| `dot segment` | a segment made only of dots |
| `bad percent-encoding` | a percent sign without two hex digits |
| `encoded separator` | a percent-encoded slash, backslash, dot, semicolon, percent sign or control character; with `vhostSegment`, a segment that is exactly `%2F` or `%2f` is the one exception |
| `invalid UTF-8 encoding` | the percent-encodings of a segment do not decode to valid UTF-8, an overlong form included; `%2F` decodes, so the `vhostSegment` exception is not changed |
| `character X not allowed` | any other character outside the allowed set, X as `describeChar` names it |
| `invalid query` | the query, a name or a value has the wrong type, size or a control character |
| `method override refused` | a query name `_method`, `x-http-method-override`, `x-method-override` or `x-http-method`, in any letter case |
| `query too large` | more than 50 query names |
| `invalid body` | the body is not an object or an array, or cannot be written as JSON |
| `body too deep` | the body is nested more than 64 levels deep, checked by `tooDeep` before `JSON.stringify` |
| `body too large` | the body is over 64 KiB as JSON |
| `body not allowed` | a body with GET or HEAD |
| `path leaves base` | `buildUrl`: the URL would leave the base |

## src/kinds/http/index.js

The custom `http` kind: a target the user writes in the inventory with a `baseUrl`, an optional `auth`, an allow list, a description and a review. It is brokered: `ksproxy start` holds the credential and `perform` sends the request through the engine. Its names are `http` for the key, the flag, the label and the word; its tool is `http_request` with `detailShape` object.

### http entries: validate and checkAuth

```mermaid
flowchart TD
    V1["validate of an entry"] --> V2["checkKeys: name, baseUrl, auth, description, allow, review"]
    V2 --> V3["validateBaseUrl at ENTRY: baseUrl, in the engine section"]
    V3 --> A1["checkAuth"]
    A1 --> A2{"auth absent?"}
    A2 -->|"yes"| A3["null: no auth header"]
    A2 -->|"no"| A4{"isObject, and sameKeys: exactly the keys of one form,<br/>bearerEnv, or basicUserEnv and basicPasswordEnv, or headerName and headerEnv?"}
    A4 -->|"no"| E1["ERROR: auth: must be one of the three forms"]
    A4 -->|"yes"| A5{"the header form, and headerNameProblem gives a problem?"}
    A5 -->|"yes"| E2["ERROR: auth.headerName: must be letters, digits and dash, and not one of the headers ksproxy sets"]
    A5 -->|"no"| A6["checkSecretVariable of each variable at auth.FIELD, holding the token, the user name, the password or the header value"]
    A6 --> A7["the form's keys in a fixed order"]
    A3 --> L1["checkAllow, then checkRules, then checkReview without programs"]
    A7 --> L1
    L1 --> L2["OK: kind http, name, baseUrl with a trailing slash, auth or null, description or empty, allow, review"]
```

### checkRules

```mermaid
flowchart TD
    C1["checkRules of allow and where"] --> C2{"allow a list?"}
    C2 -->|"no, any"| C3["OK: nothing to check"]
    C2 -->|"yes"| C4{"a word rule at index N for which splitRule gives null?"}
    C4 -->|"yes"| E1["ERROR: allow index N: an http rule is a method and a path, for example GET /api/search, and may end in +body to allow a JSON body"]
    C4 -->|"no, every word rule splits, regex rules were compiled by checkAllow"| C3
```

### decide

```mermaid
flowchart TD
    D1["decide of the target and the request"] --> D2["readRequest, in the engine section"]
    D2 -->|"throws"| R1["REFUSE: the reader's reason and short text"]
    D2 --> D3["requestWords"]
    D3 --> D4["decide of allowlist with the words, the target's allow and matchRequestRule"]
    D4 --> D8["argv: reviewWords, the words with the query words after them"]
    D8 --> D5{"allowed, or no body sent?"}
    D5 -->|"yes"| D6["OK: the decision with argv, for the reviewer when no rule matched"]
    D5 -->|"no, refused with a body"| D7["OK: the refusal with argv and notReviewed: a request with a body is not sent to the reviewer, who cannot see the body"]
```

### The session: secrets, openingMessage, open, record and hint

```mermaid
flowchart TD
    S1["secrets of a target"] --> S2["authSecrets of its auth, in the engine section"]
    O1["openingMessage"] --> O2["the base URL, a comma, then authText: no auth, bearer token from VAR,<br/>basic auth from VAR and VAR, or header NAME from VAR"]
    P1["open of the target with its secrets"] --> P2{"authProblem gives a problem?"}
    P2 -->|"yes"| P3["FAIL: VAR holds a character that is not allowed, the target is skipped"]
    P2 -->|"no"| P4["OK: nothing to hold open"]
    R1["record"] --> R2["kind, name, description, allow, baseUrl, auth with the variable names only, state up, review true when reviewed"]
    H1["hint"] --> H2{"a description?"}
    H2 -->|"yes"| H3["the host of the base URL, a dash and the description"]
    H2 -->|"no"| H4["the host of the base URL"]
    M1["downMessage and backMessage"] --> M2["the call service is not answering, the call service is back"]
    W1["ruleWarnings of a target, for start and check"] --> W2["allowWarnings of its allow list, then plainHttpWarnings of baseUrl at the field baseUrl, in the src/checks.js section"]
```

### doctor, tunnelTo and tunnelChecksCertificate

What `ksproxy doctor` asks of an opened http target, `{ kind, target }`, with its tunnel when it has one; it is also the trial at `start`, which runs before `open` on an entry that is only `{ kind, target }` and the tunnel. The credential is never used. No HTTP request is sent without a tunnel; through one, plain http sends `OPTIONS *` (see `src/kinds/http/reach.js`).

```mermaid
flowchart TD
    D1["doctor of the opened target and the context timeout and signal"] --> D2["hostAnswers of the URL of baseUrl, with the tunnel of the entry when it has one, see src/kinds/http/reach.js"]
    D2 --> D3["OK: its ok and detail, never a throw"]
    T1["tunnelTo of a target"] --> T2["urlAddress of baseUrl, in the engine section: host and port, 80 or 443 when none is written"]
    C1["tunnelChecksCertificate of a target"] --> C2{"baseUrl is https?"}
    C2 -->|"yes"| C3["true: the certificate is always checked, against the real host, with no option to turn that off"]
    C2 -->|"no"| C4["false: start and doctor print the WARN line of the route. Plain http is never refused"]
```

### perform

```mermaid
flowchart TD
    P1["perform of the recorded target, the decision, the secrets, timeoutMs, maxBytes, the signal, the input and the opened entry"] --> P2["readRequest of the input again, the same request that was decided"]
    P2 --> P3["send with the base URL, authHeader of the auth and the secrets, the request, the limits, the signal and connectOf of the opened entry: through its tunnel when it has one"]
    P3 --> P4["OK: the result of send as it is, nothing hidden here"]
    H1["hiddenForms of the target and the secrets"] --> H2["encodedForms of the auth: the base64 credential of basic auth, which the core hides with the values, and jsonBodyForms of the secret values and of that credential: each as a JSON body shows it"]
```

### The tool, checkInput and the notes

```mermaid
flowchart TD
    T1["tool http_request: nameKey target, detailKey request, detailShape object, the schema: target, method and path required, no other argument, method one of METHODS, query values string or number or boolean, body an object or an array, timeout_seconds an integer from 1 to 600, default 60"] --> T2["auditedDetail of the call: method clipped to 16 or null, path clipped to 512 or null,<br/>query from auditedQuery only when a query was given, body true when one was given. Never the body or a header"]
    T1 --> T3{"detailText of a recorded request: method and path strings?"}
    T3 -->|"yes"| T4["METHOD PATH, then a question mark and the query when it is a string that is not empty, then +body when a body was sent"]
    T3 -->|"no"| T5["(invalid)"]
    C1["checkInput of the words of ksproxy check"] --> C2{"more than a method and a path?"}
    C2 -->|"no"| C3["method and path"]
    C2 -->|"yes"| C4["the rest as body: an empty object when it is +body, else the words as text, which the reader refuses"]
    N1["agentSection"] --> N2["the heading with the description, the tool with the target name, the allowed requests by describeAllow"]
    N2 --> N3{"allow is a list?"}
    N3 -->|"yes"| N4["how a rule matches, and that the query is not checked against the rules"]
    N3 -->|"no"| N5["no rule note"]
    N4 --> N6["no headers, no redirects, QUERY_NOTE, what the reply holds, then REVIEWED when reviewed. The base URL is not shown"]
    N5 --> N6
    B1["toolBullet"] --> B2["http_request with target, method, path, query, body and timeout_seconds, send one HTTP request to an http target"]
```

### auditedQuery and QUERY_NOTE

```mermaid
flowchart TD
    A1["auditedQuery of the query of a call, not yet read"] --> A2{"a plain object?"}
    A2 -->|"no"| A3["OK: (invalid)"]
    A2 -->|"yes"| A4["each name with its value as text when it is a string, a number or a boolean, else (invalid)"]
    A4 --> A5["URLSearchParams of the pairs, the encoded query as it would be sent, clipped to 1024 characters"]
    A5 --> A6["OK: the text the audit entry keeps under query"]
    Q1["QUERY_NOTE"] --> Q2["the agent note, shared with httpServiceKind: the four method override names are refused in any letter case, and a reviewer and the log see the query"]
```

## src/kinds/http/reach.js

The doctor check of the http kind: does the host answer on its port. `hostAnswers` of the URL of the target, the context (time limit, 30 seconds when not given, a stop signal, and the tunnel of the opened entry when it has one) and, for a test only, extra TLS options. `throughTunnel` is the check through a tunnel. `codeOf` makes an error code safe to show. `STATUS_LINE` is `HTTP/`, what an answer starts with. `ASK` is the one request of the check through a tunnel on plain http: `OPTIONS *`, which HTTP names for asking a server about itself, with the host, `connection: close`, and no path of the service and no credential.

### hostAnswers and codeOf

```mermaid
flowchart TD
    H1["hostAnswers of url, timeoutMs, signal, tunnel and tlsOptions"] --> H2["port: the one in the URL, else 443 for https and 80 for http, host without the brackets of an IPv6 address"]
    H2 --> H11{"the signal has fired already?"}
    H11 -->|"yes"| H12["ok false, no answer on port N in time, or the check was stopped, no socket is made"]
    H11 -->|"no"| H13{"a tunnel?"}
    H13 -->|"yes"| H14["throughTunnel, the next diagram"]
    H13 -->|"no"| H3{"https?"}
    H3 -->|"no"| H4["a TCP connection to the host and the port"]
    H3 -->|"yes"| H5["a TLS connection, the host as the server name unless it is an address, the certificate checked against that host"]
    H4 --> H6{"the connection is made?"}
    H5 --> H7{"the handshake completes?"}
    H6 -->|"yes"| H8["OK: ok true, detail host answers, the socket is closed, no byte is sent"]
    H7 -->|"yes"| H8
    H6 -->|"error"| H9["ok false, the host did not answer on port N and the code"]
    H7 -->|"error after the TCP connection"| H10["ok false, the TLS handshake with port N failed and the code"]
    H7 -->|"error before it"| H9
    H2 --> H15{"later: the time ends, or the signal fires? The first result of all wins, the others are ignored"}
    H15 -->|"yes"| H12b["ok false, no answer on port N in time, or the check was stopped, the socket or the stream is destroyed"]
    C1["codeOf of an error"] --> C2{"its code is a text of capital letters, digits and _, 1 to 64 long?"}
    C2 -->|"yes"| C3["that code"]
    C2 -->|"no"| C4["the word error"]
```

### throughTunnel

The first result wins and the socket is destroyed then, which destroys the stream and its ssh child. Each failure is `WHAT from port N through the tunnel (WHY)`. The stream alone says nothing: it is open as soon as its ssh runs, and a route that fails is told by the core from the ssh child's own reason.

```mermaid
flowchart TD
    T1["throughTunnel of the tunnel, the URL, host, port, https or not, tlsOptions and finish. It gives the socket, or null when it threw"] --> T2["streamConnector of the tunnel, with the host, the server name unless it is an address, and tlsOptions"]
    T2 -->|"connect or tls.connect throws"| F1["ok false, no connection, the code of the error, no socket"]
    T2 --> T3{"https?"}
    T3 -->|"yes"| T4{"the TLS handshake over the stream completes, the certificate checked against the real host?"}
    T4 -->|"yes"| OK["OK: ok true, detail host answers"]
    T3 -->|"no"| T5["write ASK: OPTIONS star, the host of the URL with its port when it is not the default, connection close"]
    T5 --> T6{"the first 5 bytes of the reply"}
    T6 -->|"HTTP/"| OK
    T6 -->|"anything else"| F2["ok false, no HTTP answer, not HTTP"]
    T6 -->|"fewer yet"| T6
    T4 -->|"an error"| F3["ok false, no TLS answer, or no HTTP answer, and the code"]
    T6 -->|"an error"| F3
    T4 -->|"the socket ends or closes first"| F4["ok false, no TLS answer, or no HTTP answer, closed"]
    T6 -->|"the stream ends or closes first"| F4
```

## src/listen-status.js

What `ksproxy status` shows of the network listener. `readListener` reads `listen.json` in `listenDir` and gives its record, or null. `listenerLines` gives the lines to print. The helpers: `isCount`, `isText`, `isTimeOrNull` and `isTexts` check a field, `isClient` checks one client record, `clean` is `sanitizeForTerminal`, `stamp` writes a time in local time, `dayOf` gives the day of a time in UTC, `tokenLine` gives the token line and `clientLine` the line of one client. The file can be written by any process of the user, so its shape is checked and every text taken from it is cleaned before it is printed. The listener never changes the exit code of `status`.

### readListener

```mermaid
flowchart TD
    R1["readListener of env: read listen.json in listenDir"] --> R2{"read and JSON?"}
    R2 -->|"no, missing, unreadable or not JSON"| R3["null"]
    R2 -->|"yes"| R4{"an object, version 1, addresses a list of texts that is not empty, tls true or false, clients a list?"}
    R4 -->|"no"| R3
    R4 -->|"yes"| R5{"every client isClient: an object, from and client texts, firstSeen and lastCall null or a time,<br/>calls open and wrong whole numbers of 0 or more, projects a list of texts?"}
    R5 -->|"no"| R3
    R5 -->|"yes"| R6{"isLive of the pid and processStartedAt, in src/session.js:<br/>a pid that is gone, or a start time more than 5 seconds from that process's own, is not live"}
    R6 -->|"no"| R3
    R6 -->|"yes"| R7["OK: the record"]
```

### listenerLines

```mermaid
flowchart TD
    L1["listenerLines of env and now"] --> L2{"readListener gives null?"}
    L2 -->|"yes"| L3["OK: no lines"]
    L2 -->|"no"| L4["line: listening on the addresses, cleaned and joined with a comma and a space, then http or https in brackets by tls"]
    L4 --> L5["line of tokenLine, see below"]
    L5 --> L6["one clientLine for each client, in file order"]
    L6 --> L7["then for each client whose wrong is more than 0: two spaces, refused N wrong token for 1 or wrong tokens for more, then from, the cleaned address"]
    L7 --> L8["OK: the lines"]
```

### tokenLine and clientLine

```mermaid
flowchart TD
    T1["tokenLine: tokenState of env and now"] --> T2{"state?"}
    T2 -->|"ok"| T3["token from the day created, expires the day expires, both in UTC"]
    T2 -->|"none"| T4["no token"]
    T2 -->|"unreadable"| T5["token file cannot be read"]
    T2 -->|"revoked or expired"| T6["token and that state"]
    C1["clientLine: two spaces and the cleaned address"] --> C2["the cleaned client name"]
    C2 --> C3{"open more than 0?"}
    C3 -->|"yes"| C4["connected"]
    C3 -->|"no"| C5["not connected"]
    C4 --> C6{"lastCall null?"}
    C5 --> C6
    C6 -->|"yes"| C7["last call never"]
    C6 -->|"no"| C8["last call and stamp: YYYY-MM-DD HH:MM:SS in local time"]
    C7 --> C9["N calls"]
    C8 --> C9
    C9 --> C10{"projects not empty?"}
    C10 -->|"yes"| C11["projects, each cleaned, joined with a comma and a space"]
    C10 -->|"no"| C12["left out"]
    C11 --> C13["OK: the parts joined with two spaces"]
    C12 --> C13
```

## src/listen.js

The network listener of `ksproxy start`: MCP over HTTP on loopback or private addresses of this machine, behind the global token of `src/token.js`. `parseListen` checks one `--listen` value, `startListener` starts the servers and gives `close`, `clients` and `bound`, `listenPath` is `listen.json` in `listenDir`, `allowedHosts` gives the Host header values of one address, `clientName` reads the client name of an `initialize`, and `clientBook` keeps the client records, the wrong tokens, the block and the events. `LISTEN_LIMITS` holds the limits below.

The helpers: `blockList` builds a `net.BlockList` of address ranges, for the lists `LOOPBACK` (127.0.0.0/8 and ::1), `PRIVATE` and `LINK_LOCAL6` (fe80::/10); `typeOf` gives ipv4 or ipv6 for a family; `normalAddress` writes an IPv6 address in one form, so `::1` and `0:0:0:0:0:0:0:1` are the same; `hostText` puts an IPv6 address in brackets; `withoutZone` drops the `%ZONE` of an address; `ownAddress` looks the address up in the interfaces; `hostKey` reads a Host header; `livePid` reads `listen.json`; `listenText` gives its text; `createListen` makes it with an exclusive create, `claimListen` claims it before anything listens, `refuseLive` refuses a file that names a live listener with the text of `listeningText`, `moveAside` moves a file in the way aside, and `cannotWrite` gives the error of a claim that fails; `writeListen` writes it later, `removeListen` removes a file, and `releaseListen` removes it at the close while it names this process; `reportRefused` runs one tick of the refused events; `servedProject` reads the path; `bearerOf` reads the Authorization header; `mediaType` reads the Content-Type header; `refuse` and `answer` write an answer; `readBody` reads the body; `serve` handles one request; `makeServer` makes one server; `listenOn` starts it; `callsEnded` waits at the close for the messages being handled; `shutDown` stops every server.

| `LISTEN_LIMITS` | Default | What it limits |
|---|---|---|
| `maxConnections` | 64 | open connections, of every address together |
| `maxPerAddress` | 16 | open connections of one address |
| `maxCalls` | 16 | messages being handled at once, from the moment one is handed to `handleMessage` until that settles |
| `requestMs` | 10000 | the time to send the headers and the body of a request, and the TLS handshake |
| `idleMs` | 60000 | the time a connection waits for its next request |
| `maxBody` | 262144 | the bytes of a body |
| `wrongMax`, `wrongWindowMs` | 10, 60000 | wrong tokens of one address in that time that start a block; `wrongWindowMs` is also the time between two reports of the refused events |
| `blockMs` | 60000 | the time of a block |
| `listenWriteMs` | 2000 | the time between two writes of `listen.json` |
| `maxClients` | 1000 | client records kept in memory; `droppedAt` chooses the one to drop |
| `closeWaitMs` | 5000 | the time `close` waits for the messages being handled to settle, once their signal is aborted |

`REFUSED_PER_TICK` (10) is the most addresses that one report names, and also the most first wrong tokens reported at once between two reports; `CLIENT_MAX` (64) is the longest client name. `BUSY_TEXT` and `BUSY_HEADERS` are the text and the `Retry-After` header of the answer 503.

The checks of a request, in order, and their answers. Every refusal is plain text and closes the connection, so a body that was not read is never read for a request; every 401 has `WWW-Authenticate: Bearer`. A request with `Expect: 100-continue` gets `100 Continue` only once every check before the body has passed, just before its body is read.

| Check | Answer |
|---|---|
| the path, and a project this start runs | 404 `not served here` |
| the method | 405 `only POST is served here`, with `Allow: POST` |
| an `Origin` header | 403 `a request with an Origin header is refused` |
| the `Host` header | 421 `the Host header does not name this listener` |
| a blocked address | 429 `too many wrong tokens from this address; try again later`, with `Retry-After` |
| no token, or a header that is not `Bearer TOKEN` | 401 `the request has no token` |
| a wrong token | 401 `the token is wrong`, and it counts toward the block |
| a revoked or expired token | 401 `the token was revoked` or `the token expired` |
| no token file, or one that cannot be read | 401 `the token file cannot be read` |
| `maxCalls` messages being handled | 503 `too many calls at once; try again soon`, with `Retry-After: 1`, before the body is read |
| the content type | 415 `the body must be application/json` |
| the size of the body | 413 `the body is over 262144 bytes`, with the limit in use |
| a body that is not JSON | 400 with the JSON-RPC error -32700 `Parse error`, id null |
| `maxCalls` messages being handled once the body is read, as calls started while it came | 503, the same answer |
| not one valid JSON-RPC message | 400 with the error of `handleMessage`, id null |
| a notification, or a response from the client | 202 with no body |
| a request | 200 `application/json`, the answer of `handleMessage` |

The messages of `parseListen`, each an `Error`:

- `--listen: write HOST:PORT, such as 192.168.1.20:7443, or [fd00::5]:7443 for IPv6`
- `--listen: PORT must be a number from 1 to 65535`
- `--listen: HOST must be an IP address, IPv6 in brackets; a name is not accepted`
- `--listen: only a link-local IPv6 address takes an interface after %, such as [fe80::1%en0]:7443`
- `--listen: a link-local IPv6 address needs its interface after %, such as [fe80::1%en0]:7443`
- `--listen: HOST is not a loopback or private address of this machine`, with HOST as it was written

### parseListen

```mermaid
flowchart TD
    P1["parseListen of a text and interfaces, os.networkInterfaces when not given"] --> P2{"LISTEN_RE: HOST:PORT, HOST without a colon or bracket, or [ADDRESS]:PORT?"}
    P2 -->|"no, or not a text"| E1["ERROR: write HOST:PORT"]
    P2 -->|"yes"| P3{"PORT 1 to 65535, without a leading zero?"}
    P3 -->|"no"| E2["ERROR: PORT must be a number from 1 to 65535"]
    P3 -->|"yes"| P4["ZONE_RE: a zone after % is split from the address"]
    P4 --> P5{"net.isIPv4 of a plain host, or net.isIPv6 of an address in brackets?"}
    P5 -->|"no, such as a name"| E3["ERROR: HOST must be an IP address"]
    P5 -->|"yes"| P6["normalAddress"]
    P6 --> P7{"a zone, on an address that is not link-local?"}
    P7 -->|"yes"| E4["ERROR: only a link-local IPv6 address takes an interface"]
    P7 -->|"no"| P8{"a link-local IPv6 address without a zone?"}
    P8 -->|"yes"| E5["ERROR: a link-local IPv6 address needs its interface"]
    P8 -->|"no"| P9{"in PRIVATE: 127/8, 10/8, 172.16/12, 192.168/16, 169.254/16, ::1, fc00::/7 or fe80::/10?"}
    P9 -->|"no, such as 0.0.0.0, :: or a public address"| E6["ERROR: HOST is not a loopback or private address of this machine"]
    P9 -->|"yes"| P10{"ownAddress: an interface of that family has the address,<br/>and with a zone, the interface of that name?"}
    P10 -->|"no"| E6
    P10 -->|"yes"| P11["OK: host, the address with %ZONE when given, port and family 4 or 6"]
```

`os.networkInterfaces` names each interface and lists its addresses, so a zone is checked: `[fe80::1%en0]:7443` passes only when the interface `en0` has `fe80::1`. A link-local IPv6 address cannot be listened on without its interface, so it needs one.

### allowedHosts and hostKey

```mermaid
flowchart TD
    A1["allowedHosts of an address and the port it listens on"] --> A2["normalAddress of the host withoutZone"]
    A2 --> A3["HOST:PORT, hostText: IPv6 in brackets"]
    A3 --> A4{"in LOOPBACK: 127/8 or ::1?"}
    A4 -->|"yes"| A5["and localhost:PORT"]
    A4 -->|"no"| A6["only HOST:PORT"]
    K1["hostKey of a Host header and the port of the scheme: 443 with TLS, else 80"] --> K2["HOST_RE on the value in lower case:<br/>a host without a colon or bracket, or [ADDRESS], then :PORT or nothing"]
    K2 --> K3{"matches?"}
    K3 -->|"no"| K4["null: never allowed"]
    K3 -->|"yes"| K5{"in brackets?"}
    K5 -->|"no"| K6["HOST:PORT, the port of the scheme when none is given"]
    K5 -->|"yes"| K7{"net.isIPv6 of the address withoutZone?"}
    K7 -->|"no"| K4
    K7 -->|"yes"| K8["[ADDRESS]:PORT, the address as normalAddress writes it"]
```

A request is let through only when `hostKey` of its Host header is one of the `allowedHosts` of every address the listener listens on, with the port it really got. A request with no Host header reads as the name `undefined`, which is never allowed.

### startListener, the start

```mermaid
flowchart TD
    S1["startListener of addresses, tls, projects, env, onEvent, now, limits"] --> S2["limit: LISTEN_LIMITS with the limits given over them,<br/>and an AbortController, whose signal every message gets and close aborts"]
    S2 --> S3["processStartTime of this pid, before anything else"]
    S3 --> S4["clientBook, then claimListen of listenPath, listen.json in listenDir, the root state folder,<br/>with listenText of the record: the addresses still empty, and before anything listens"]
    S4 --> S5{"claimed?"}
    S5 -->|"no"| E1["ERROR: the error of claimListen, and nothing listens"]
    S5 -->|"yes"| S6["makeServer for each address, with the connection listener, then listenOn each address in turn"]
    S6 --> S8{"every server made, and each one listens?"}
    S8 -->|"no: TLS material that cannot make a server, or an error such as EADDRINUSE"| S9["shutDown of every server made, releaseListen, then ERROR: that error"]
    S8 -->|"yes"| S10["bound: HOST:PORT with the port it got,<br/>and its allowedHosts into the hosts of the Host check"]
    S10 --> S11["write: listen.json with the addresses, through writeListen, best effort"]
    S11 --> S13["the report timer: reportRefused every wrongWindowMs, on a timer that does not keep the process running"]
    S13 --> S12["OK: close, clients from the book, and bound"]
```

Every failure after the claim, a server that cannot be made included, releases `listen.json` before the error is thrown, so a start that fails leaves no claim behind.

### claimListen, createListen and livePid

```mermaid
flowchart TD
    C1["claimListen of the file and the text"] --> C2["createListen: ensureDir of its folder, then an exclusive create, wx, mode 0600"]
    C2 --> C3{"made?"}
    C3 -->|"yes"| C4["OK: this process holds listen.json"]
    C3 -->|"no, EEXIST: a file is there, or a file in the place of the folder"| C6{"refuseLive: livePid of the file, a live pid?"}
    C3 -->|"no, any other error"| E2["ERROR: cannot write FILE: MESSAGE, the text of cannotWrite"]
    C6 -->|"yes"| E1["ERROR: another ksproxy start is listening (pid N), the text of listeningText"]
    C6 -->|"no"| C7["moveAside of the file, in the next diagram, then createListen once more"]
    C7 --> C8{"made?"}
    C8 -->|"yes"| C4
    C8 -->|"no, EEXIST: another start made its claim first"| C9{"refuseLive: livePid of the file, a live pid?"}
    C9 -->|"yes"| E1
    C9 -->|"no"| E2
    C8 -->|"no, any other error"| E2
    L1["livePid of the file"] --> L2{"reads and parses as an object?"}
    L2 -->|"no"| L3["null: the file is replaced"]
    L2 -->|"yes"| L4{"isLive of its pid and processStartedAt, in the src/session.js section?"}
    L4 -->|"no: a dead pid, or a pid that is now another program"| L3
    L4 -->|"yes"| L5["that pid"]
```

```mermaid
flowchart TD
    M1["moveAside of the file"] --> M2["old: the name of the file, then the pid of this process, 12 random hex characters and .old"]
    M2 --> M3{"rename of the file to old?"}
    M3 -->|"done"| M4{"livePid of old: what was moved names a live listener?"}
    M3 -->|"fails with ENOENT: another start moved it first"| M5["OK: nothing is left to move, the claim is made again"]
    M3 -->|"fails with another error, such as ENOTDIR for a file in the place of the folder"| E1["ERROR: cannot write FILE: MESSAGE"]
    M4 -->|"yes: another start made its claim between the check and the rename"| M6["rename old back to the file, then ERROR: another ksproxy start is listening (pid N)"]
    M4 -->|"no"| M7["removeListen of old: removed, an error ignored,<br/>so a folder that was in the place of the file stays under that name"]
    M7 --> M5
```

Only one process can make the file with an exclusive create, so of two starts at the same moment one listens and the other is refused. A file of a dead listener is moved aside by the start that finds it, under a name of that start alone, and removed. Of two starts that find the same dead file at the same moment, only one can rename it: the other finds nothing to rename and goes on to its own create, only one create works, and the start whose create fails finds a live claim and is refused. A start that judged the file dead just before the other start claimed the place, and renames after that claim, has moved a live claim: it sees this, puts the claim back and is refused. Only three starts or more at the same moment could still both listen; that case is left as it is.

### makeServer, listenOn and the connections

```mermaid
flowchart TD
    M1["makeServer of tls, limit, the request handler and the continue handler"] --> M2{"tls given?"}
    M2 -->|"yes"| M3["https.createServer with cert and key, handshakeTimeout requestMs"]
    M2 -->|"no"| M4["http.createServer"]
    M3 --> M5["requestTimeout and headersTimeout requestMs, checked every requestMs or every second,<br/>keepAliveTimeout idleMs, and a request without Host reaches serve"]
    M4 --> M5
    M5 --> M6["server.maxConnections: maxConnections, Node closes a connection over it at once"]
    M6 --> M7["checkContinue: a request with Expect 100-continue goes to serve with continued,<br/>and Node does not send 100 Continue itself"]
    H1["each request"] --> H2["serve, continued only for checkContinue"]
    H2 -->|"throws: a cut body, or an onEvent that throws"| H3["destroy its socket"]
    C1["a connection to any of the servers"] --> C2{"no remoteAddress: the peer has already reset it?"}
    C2 -->|"yes"| C3["destroy it, before it is counted"]
    C2 -->|"no"| C6{"maxConnections open of every server together,<br/>or maxPerAddress open of its address, openOf in the book?"}
    C6 -->|"yes"| C3
    C6 -->|"no"| C4["keep the socket, opened of its address in the book"]
    C4 --> C5["when it closes: closed of its address"]
    N1["listenOn of a server and an address"] --> N2["listen on host and port, with an error listener that stays"]
    N2 --> N3{"an error before it listens?"}
    N3 -->|"yes"| N4["reject"]
    N3 -->|"no"| N5["resolve: a later error, such as a failed accept, is ignored and it keeps listening"]
```

What a client sees at a limit: a connection over `maxConnections`, or over `maxPerAddress` of its address, is accepted by the system and closed at once, before a byte is read, so the client gets a reset and no answer. A request whose headers or body are not complete within `requestMs` gets `408 Request Timeout` from Node, and its connection is closed. A connection that waits `idleMs` after an answer is closed. A request while `maxCalls` messages are being handled gets 503 with `Retry-After: 1`. A running call has no time limit here: its own `timeout_seconds` bounds it. When its client goes away, nothing cancels the call: it goes on in its session and keeps its place among the `maxCalls` until it ends, so `maxCalls` bounds how many such calls run at once. The close of the listener ends such calls: see listen.json and close.

### serve: the path, the method, the Origin and the Host

```mermaid
flowchart TD
    R1["serve of one request: from, the address of its socket"] --> R2["servedProject of the path, the query left out"]
    R2 --> R3{"PATH_RE: /mcp or /p/NAME/mcp, and this start runs that project?"}
    R3 -->|"no"| X1["404 not served here"]
    R3 -->|"yes"| R4{"the method POST?"}
    R4 -->|"no"| X2["405 only POST is served here, with Allow POST"]
    R4 -->|"yes"| R5{"an Origin header, of any value?"}
    R5 -->|"yes"| X3["403 a request with an Origin header is refused"]
    R5 -->|"no"| R6{"hostKey of the Host header is one of the hosts?"}
    R6 -->|"no"| X4["421 the Host header does not name this listener"]
    R6 -->|"yes"| R7["the block and the token, in the next diagram"]
    S1["servedProject"] --> S2{"no NAME, or the NAME default, PROJECT_DEFAULT?"}
    S2 -->|"yes"| S3["the default: the key null of projects, shown as default"]
    S2 -->|"no"| S4["the project NAME"]
```

### serve: the block and the token

```mermaid
flowchart TD
    B1["at: now, once for the request"] --> B2{"blockedMs of the address in the book, more than 0?"}
    B2 -->|"yes"| X1["429 too many wrong tokens, with Retry-After the seconds left: the token is not read"]
    B2 -->|"no"| B3["bearerOf the Authorization header: the text after Bearer and spaces, in any letter case, else empty"]
    B3 --> B4["checkToken of the root env, the text and at, in the src/token.js section: the file is read now"]
    B4 --> B5{"the verdict?"}
    B5 -->|"missing"| X2["401 the request has no token"]
    B5 -->|"wrong"| B6["wrong of the address in the book: it counts toward the block"]
    B6 --> X3["401 the token is wrong"]
    B5 -->|"revoked"| X4["401 the token was revoked"]
    B5 -->|"expired"| X5["401 the token expired"]
    B5 -->|"unreadable"| X6["401 the token file cannot be read"]
    B5 -->|"ok"| B7["noteUse of the root env, the address and at, in the src/token.js section"]
    B7 --> B9{"maxCalls messages being handled now, the running count?"}
    B9 -->|"yes"| X7["503 too many calls at once, try again soon, with Retry-After 1: the body is not read"]
    B9 -->|"no"| B8["the body, in the next diagram"]
```

### serve: the body and the message

```mermaid
flowchart TD
    D1["mediaType of Content-Type: before any semicolon, trimmed, in lower case"] --> D2{"application/json?"}
    D2 -->|"no"| X1["415 the body must be application/json"]
    D2 -->|"yes"| D3{"a Content-Length over maxBody?"}
    D3 -->|"yes"| X2["413 the body is over MAX bytes, before it is read"]
    D3 -->|"no"| D11{"continued: the request asked for 100 Continue?"}
    D11 -->|"yes"| D12["writeContinue: 100 Continue, now that every check before the body passed"]
    D11 -->|"no"| D4
    D12 --> D4{"readBody: over maxBody while it is read?"}
    D4 -->|"yes"| X2
    D4 -->|"no"| D5{"JSON.parse of the body works?"}
    D5 -->|"no"| X3["400 PARSE_ERROR: the error -32700 Parse error, id null"]
    D5 -->|"yes"| D13{"maxCalls running now? Other calls may have started while the body came"}
    D13 -->|"yes"| X4["503 too many calls at once, try again soon, with Retry-After 1"]
    D13 -->|"no"| D6{"an object with the method initialize?"}
    D6 -->|"yes"| D7["named: clientName of params.clientInfo, before the message is handled"]
    D6 -->|"no"| D8["called of the address and the project: the client name"]
    D7 --> D8
    D8 --> D9["running plus one, then handleMessage of the message, the env of the project, origin from and client, and the signal of the listener,<br/>in the src/mcp.js section, then running less one once it settles, whether or not the client is still there, and idle of the close at 0"]
    D9 --> D10{"the answer?"}
    D10 -->|"null: a notification, or a response from the client"| A1["202, no body"]
    D10 -->|"an error with id null: not one valid message"| A2["400 with that error"]
    D10 -->|"anything else"| A3["200 application/json, the answer"]
```

The running count is checked twice: before the body, so a busy listener reads no body, and as the message is handed on, so no more than `maxCalls` messages are ever handled at once. A message that gets 503 is not counted as a call of its address.

### readBody, refuse and answer

```mermaid
flowchart TD
    Y1["readBody of the request and maxBody"] --> Y2{"the next event?"}
    Y2 -->|"a chunk"| Y3{"the size so far over maxBody?"}
    Y3 -->|"yes"| Y4["null: the data listener is removed and the request paused, nothing more is read"]
    Y3 -->|"no"| Y5["keep the chunk"]
    Y5 --> Y2
    Y2 -->|"the end"| Y6["the body: the chunks joined"]
    Y2 -->|"an error: the client cut it, or requestMs passed"| Y7["reject"]
    F1["refuse of the answer, a status, a text and headers"] --> F2["the headers, text/plain, the length and Connection close: the connection closes after it"]
    W1["answer of the answer, a status and a value"] --> W2{"null?"}
    W2 -->|"yes"| W3["202, Content-Length 0"]
    W2 -->|"no"| W4["application/json, the length and the JSON text"]
```

### clientBook: the records, the connections and the record to drop

```mermaid
flowchart TD
    O1["opened of an address"] --> O2["one more open connection of it, then changed"]
    O3["closed of an address"] --> O4["one less, none kept at 0, then changed"]
    O5["openOf of an address"] --> O6["its open connections now, 0 when none"]
    R1["recordOf an address and a time"] --> R2{"a record of it?"}
    R2 -->|"yes"| R3["that record"]
    R2 -->|"no"| R4{"maxClients records already?"}
    R4 -->|"yes"| R5["droppedAt the time: that record is dropped"]
    R4 -->|"no"| R6["a new record: client unknown, firstSeen the time, no call,<br/>no wrong token, and nothing waiting to report"]
    R5 --> R6
    P1["droppedAt of a time"] --> P2{"a record with no open connection, and no block at that time?"}
    P2 -->|"yes"| P3["the one of them seen first"]
    P2 -->|"no"| P4{"a record with no open connection?"}
    P4 -->|"yes"| P5["the one of them seen first: a block is dropped only when every record is blocked or connected"]
    P4 -->|"no"| P6["the record seen first: every record is connected,<br/>which cannot happen with 64 connections and 1000 records"]
    K1["blockedMs of an address and at"] --> K2["0 without a record, else the time left of its block, at least 0"]
```

So new addresses, even very many of them, never drop the block of an address that is idle: only the records of addresses that are neither blocked nor connected make room first.

### clientBook: the wrong tokens, the block and the refused events

```mermaid
flowchart TD
    W1["wrong of an address and at"] --> W2["recordOf, wrong plus one, and the wrong times kept: those of the last wrongWindowMs, and at"]
    W2 --> W3{"wrongMax of them?"}
    W3 -->|"yes"| W4["blocked until at plus blockMs, and the times start again"]
    W3 -->|"no"| W5{"nothing waits to report for the address, and fewer than REFUSED_PER_TICK, 10, were reported at once since the last tick?"}
    W4 --> W5
    W5 -->|"yes"| W6["onEvent at once: type refused, from, count 1, one more reported at once, and the address now waits with 0"]
    W5 -->|"no"| W7["one more waiting for the report timer, 1 when nothing waited"]
    W6 --> W8["changed"]
    W7 --> W8
    T1["report: one tick of the report timer, which starts a new window: none reported at once yet"] --> T2["the next record, in the order first seen"]
    T2 --> T3{"what waits for it?"}
    T3 -->|"nothing"| T2
    T3 -->|"0: nothing new since the last tick"| T4["nothing waits any more: its next wrong token is reported at once"]
    T3 -->|"N, more than 0"| T5["due: type refused, from, count N, and it waits again with 0"]
    T4 --> T2
    T5 --> T2
    T2 -->|"no record left"| T6{"more than REFUSED_PER_TICK, 10, due?"}
    T6 -->|"no"| T8["onEvent of each due event, in order"]
    T6 -->|"yes"| T7["the first 10 kept, then one more event: from N other addresses,<br/>or 1 other address, and count the sum of the others"]
    T7 --> T8
```

So a single wrong token is shown at once, a burst shows its first wrong token at once and the others at the next tick, and an address that keeps sending wrong tokens gets one event a tick. However many addresses send wrong tokens, a window between two ticks shows at most 10 events at once and 11 at its tick: 500 new addresses give 10 events at once, then at the next tick 10 more by name and one event for the 480 others. The start terminal prints each event the same way: `[listen] refused 3 wrong tokens from 192.168.1.50`, or `[listen] refused 40 wrong tokens from 5 other addresses`.

### clientBook: the names, the calls and the list; clientName

```mermaid
flowchart TD
    N1["named of an address, a client name and at"] --> N2["recordOf, its client is the name, then changed"]
    C1["called of an address, a project name and at"] --> C2["recordOf, calls plus one, lastCall at, the project added once"]
    C2 --> C3{"its first call in this run?"}
    C3 -->|"yes"| C4["onEvent: type connected, from, client and project"]
    C3 -->|"no"| C5["changed"]
    C4 --> C5
    C5 --> C6["its client name, for the origin of the call"]
    L1["list"] --> L2["a copy of each record: from, client, firstSeen, lastCall, calls, projects,<br/>open, the connections open now, and wrong"]
    M1["clientName of clientInfo"] --> M2{"an object?"}
    M2 -->|"no"| M5["unknown"]
    M2 -->|"yes"| M3["name and version, those that are texts, joined by a space"]
    M3 --> M4["only printable ASCII kept, clipped to CLIENT_MAX, 64, then trimmed"]
    M4 --> M6{"empty?"}
    M6 -->|"yes"| M5
    M6 -->|"no"| M7["that text"]
```

A client record, in memory and in `listen.json`: `{ from, client, firstSeen, lastCall, calls, projects, open, wrong }`. An address gets a record at its first wrong token or its first message; open connections alone make none. The connected event comes once per address in a run, after its first message that passed the token and parsed, so an `initialize` gives it the client name.

### listen.json and close

```mermaid
flowchart TD
    G1["changed, after every change of the book"] --> G2{"closed, or a write already waiting?"}
    G2 -->|"yes"| G3["nothing"]
    G2 -->|"no"| G4["a write in listenWriteMs, on a timer that does not keep the process running"]
    G4 --> W1["write: the waiting timer is forgotten, so the next change sets a new one, then writeListen of version 1, pid, processStartedAt when processStartTime gave it,<br/>addresses, the bound list, tls, and clients from the book"]
    W1 --> W2["ensureDir of the listen folder, then writeFileAtomic of listenText: mode 0600"]
    W2 --> W3{"written?"}
    W3 -->|"no, such as a file in the place of the folder"| W4["nothing: the listener runs on, the next change tries again"]
    W3 -->|"yes"| W5["OK"]
    T1["reportRefused, every wrongWindowMs"] --> T2{"report of the book throws, such as an onEvent of a terminal that is gone?"}
    T2 -->|"yes"| T3["ignored: the events of this tick are lost, the listener runs on"]
    T2 -->|"no"| T4["OK"]
```

```mermaid
flowchart TD
    Z1["close, from any caller"] --> Z2{"a close was started already?"}
    Z2 -->|"yes"| Z3["the same close: every caller waits for it to end"]
    Z2 -->|"no"| Z4["closeOnce: closed, the waiting write is cancelled, and the report timer is stopped"]
    Z4 --> Z10["abort of the AbortController: run kills the program of every call at once, in the src/exec.js section"]
    Z10 --> Z11{"callsEnded: a message still being handled?"}
    Z11 -->|"no"| Z5["shutDown: every server closes and every connection is destroyed,<br/>a call still running included: its answer is never sent"]
    Z11 -->|"yes"| Z12{"what comes first?"}
    Z12 -->|"idle: the running count comes to 0, a killed call was audited"| Z5
    Z12 -->|"closeWaitMs passed, such as for a brokered call: it ends when its session stops, after this close"| Z5
    Z5 --> Z6["releaseListen of listen.json"]
    Z6 --> Z7{"it reads as JSON and names the pid of this process?"}
    Z7 -->|"yes"| Z8["removeListen: removed, an error ignored"]
    Z7 -->|"no: no file, not JSON, or the file of another start"| Z9["left as it is"]
```

So Ctrl-C ends the programs that calls through the listener run, such as a `local_exec` or an `ssh_exec`, before the start goes on: none keeps running after the start has stopped, whatever its time limit. The answer of a call that was killed may still reach its client just before the connections are cut. A brokered call gets no signal: it runs in its session, which ends it when it stops, so a close with a brokered call running waits `closeWaitMs`.

`listen.json`: `{ version: 1, pid, processStartedAt, addresses, tls, clients }`, `processStartedAt` only when `ps` gave the start time of this process. The claim holds the same record with no addresses and no clients; `ksproxy status` shows the listener once a write gives it its addresses. Only the claim must work; the writes after it are best effort. The listener never writes the token, the Authorization header or a body to it, to an event or to an error text.

### liveListener

`liveListener` of env is the check of `startMany` in `src/start-many.js` before anything opens: the same `livePid` that `startListener` uses.

```mermaid
flowchart TD
    Q1["liveListener of env"] --> Q2["livePid of listenPath of env: the pid of a live listener of this state folder, or null"]
```

## src/mcp.js

The stdio MCP server: `serve` reads JSON-RPC lines and writes answers, `handleMessage` answers one message, `inventoryForTools` reads the inventory for the tool listing, `listedTools` gives the list of `tools/list` (the fixed tools, then the tools of the live session when `mayHaveMcp` says the inventory may have them: it holds an `mcp` target or cannot be read), `instructionsFor` gives the instructions of `initialize`, and `SERVER_INFO` gives the name ksproxy and the package version. On stdio only, `serve` declares `tools.listChanged` when `watchesTools` says so and keeps a `listWatch`, which checks every `LIST_POLL_MS` (2000 ms) whether the tool list changed and then writes `notifications/tools/list_changed` (diagram 6.4); `answerOnStdio` connects the two. `handleMessage` takes an origin, `{ from, client }`, and a signal, the AbortSignal of the listener, for a message that came through the network listener of `src/listen.js`, and passes both on to `callTool`: the origin goes into the audit entries of the call, and an abort of the signal, at the close of the listener, kills the program the call runs. `serve` gives neither, so nothing changes for `ksproxy mcp`. The env of `ksproxy mcp --project NAME` carries the project, so `inventoryForTools`, `instructionsFor` and `callTool` all use that project's files and texts.

### serve

```mermaid
flowchart TD
    S1["serve of input, output, env, and pollMs, LIST_POLL_MS unless a test lowers it"] --> S0["listWatch of env, writing to output"]
    S0 --> S2{"next line, or the input ended?"}
    S2 -->|"ended"| S9["OK: stop of the watch clears its timer, then resolve. A failed input stops it too"]
    S2 -->|"a line"| S3{"blank?"}
    S3 -->|"yes"| S2
    S3 -->|"no"| S4{"JSON.parse works?"}
    S4 -->|"no"| S5["error -32700 Parse error, id null"]
    S4 -->|"yes"| S6["answerOnStdio, below"]
    S6 --> S7{"answer is null?"}
    S7 -->|"yes"| S2
    S7 -->|"no"| S8["write the answer as one JSON line"]
    S5 --> S8
    S8 --> S2
```

### handleMessage

`success` builds a JSON-RPC result from an id and a result, `failure` builds an error from an id, a code and a message, and `validId` accepts an id only when it is a string or a finite number.

```mermaid
flowchart TD
    H1["handleMessage of message, env, origin and signal, neither from serve, and listChanged, only from serve"] --> H2{"an object with no method and a result or error field?"}
    H2 -->|"yes"| N1["OK: null"]
    H2 -->|"no"| H3{"an object, jsonrpc 2.0, method a string?"}
    H3 -->|"no"| E1["error -32600 Invalid Request, id when a string or finite number, else null"]
    H3 -->|"yes"| H4{"has an id that is not a string or finite number?"}
    H4 -->|"yes"| E2["error -32600 Invalid Request, id null"]
    H4 -->|"no"| H5{"no id?"}
    H5 -->|"yes"| N1
    H5 -->|"no"| H6{"method?"}
    H6 -->|"initialize"| I1{"asked protocolVersion is 2024-11-05, 2025-03-26 or 2025-06-18?"}
    I1 -->|"yes"| I2["that version"]
    I1 -->|"no"| I3["2025-06-18"]
    I2 --> I4["OK: capabilities tools, with listChanged true when the option says so, else empty as before,<br/>serverInfo SERVER_INFO, instructions from instructionsFor of env, see below"]
    I3 --> I4
    H6 -->|"ping"| P1["OK: empty result"]
    H6 -->|"tools/list"| L1["OK: tools from listedTools of env, see below"]
    H6 -->|"tools/call"| C1{"params an object with a string name,<br/>arguments absent or a plain object?"}
    C1 -->|"no"| E3["error -32602 Invalid params"]
    C1 -->|"yes"| C2["callTool of name and arguments, or an empty object, with the origin and the signal"]
    C2 --> C3["OK: content with one text item, isError"]
    H6 -->|"anything else"| E4["error -32601 Method not found: METHOD"]
    H6 -->|"a handler throws"| E5["error -32603 Internal error: MESSAGE"]
```

### answerOnStdio, watchesTools and listedTools

This diagram shows what `serve` adds to `handleMessage` on stdio, and the list that `tools/list` gives everywhere.

```mermaid
flowchart TD
    A1["answerOnStdio of a parsed message, env, the watch and pollMs"] --> A2{"method initialize?"}
    A2 -->|"yes"| A3["listChanged is declare of the watch"]
    A2 -->|"no"| A4["listChanged false"]
    A3 --> A5["handleMessage with listChanged"]
    A4 --> A5
    A5 --> A6{"method notifications/initialized, and no answer, so a notification?"}
    A6 -->|"yes"| A7["start of the watch with pollMs"]
    A6 -->|"no"| A8{"method tools/list, and the answer has a result?"}
    A8 -->|"yes"| A9["gave of the watch: the tools of the answer are the last list the client has"]
    A7 --> A10["the answer"]
    A8 -->|"no"| A10
    A9 --> A10
    W1["watchesTools of env"] --> W2{"mayHaveMcp: inventoryForTools is null, or holds an mcp target?"}
    W2 -->|"yes"| W3["true"]
    W2 -->|"no, or it throws"| W4["false: initialize answers as before, and no poll runs"]
    T1["listedTools of env"] --> T5{"mayHaveMcp of inventoryForTools?"}
    T5 -->|"yes"| T2["toolDefinitions of the inventory, with directTools of env, in the src/tools.js section"]
    T5 -->|"no"| T3["toolDefinitions of the inventory alone: the session is never read, so no ps runs"]
```

### listWatch

This diagram shows the poll of diagram 6.4. A tick reads no file and computes nothing while the stamp stays the same.

```mermaid
flowchart TD
    L1["listWatch of env and write: not declared, no timer, given null, stamp null, pid null"] --> L2["declare: declared is watchesTools of env, returned"]
    L1 --> L3{"start of everyMs: declared, and no timer yet?"}
    L3 -->|"yes"| L4["setInterval of tick, unref, so it never keeps the process alive"]
    L3 -->|"no"| L5["nothing"]
    L1 --> L6["gave of tools: given is their JSON"]
    L1 --> L7["stop: clearInterval, no timer"]
    K1["tick"] --> K2["toolsStamp of sessionDir of env and the pid, in the src/session-tools.js section"]
    K2 --> K3{"the same as stamp?"}
    K3 -->|"yes"| K4["false: nothing read, nothing computed"]
    K3 -->|"no"| K5["pid from readSession, else null, then stamp is toolsStamp again with that pid"]
    K5 --> K6["the JSON of listedTools of env"]
    K6 --> K7{"given is null, or the same?"}
    K7 -->|"yes"| K8["false: nothing written"]
    K7 -->|"no"| K9["given is that JSON, write one line notifications/tools/list_changed, true"]
    K1 -->|"anything throws"| K10["false: the poll goes on, nothing escapes"]
```

### instructionsFor

This diagram shows the instructions that `initialize` gives, for the default and for a project.

```mermaid
flowchart TD
    N1["instructionsFor of env"] --> N2["startCommand of env, in the src/paths.js section"]
    N2 --> N3{"projectOf env is null?"}
    N3 -->|"yes"| N4["the command: ksproxy start"]
    N3 -->|"no"| N5["the command: ksproxy start --project NAME"]
    N4 --> N6["three fixed sentences: the targets, call list_targets first, the allowlist and the log,<br/>then: If there is no active session, ask the user to run, and the command in double quotes"]
    N5 --> N6
    N2 -->|"the env holds a project value that breaks the rule"| N7["ERROR: PROJECT_RULE, handleMessage answers -32603 Internal error"]
```

### inventoryForTools

This diagram shows how the server reads the inventory for `tools/list`. The inventory holds no credential, and nothing else is read; no outcome stops the server.

```mermaid
flowchart TD
    V1["inventoryForTools of env"] --> V2{"a file at inventoryPath: inventory.json, or projects/NAME.json for a project?"}
    V2 -->|"no"| V3["an inventory with no target: the brokered tools are left out"]
    V2 -->|"yes"| V4{"loadInventory reads and validates it?"}
    V4 -->|"yes"| V5["that inventory: a brokered tool is listed when it holds a target of the kind"]
    V4 -->|"throws, unreadable or not valid"| V6["null: every tool is listed"]
    V3 --> V7["toolDefinitions through listedTools, and watchesTools, in the src/tools.js section and above"]
    V5 --> V7
    V6 --> V7
```

## src/paths.js

Where ksproxy keeps things and how it writes them: `expandHome`, `configDir`, `projectsDir`, `inventoryPath`, `rootStateDir`, `listenDir`, `stateDir` (which `STATE_FOLDER` can move, see below), `sessionDir`, `logDir`, `auditLogPath`, `socketDir`, `socketPath`, `reviewSocketPath` (the socket `REVIEW_SOCKET_NAME` in the socket folder), `callSocketPath` (the socket `CALL_SOCKET_NAME`, `call-sock`, of the brokered kinds), `sshBin`, `kubectlBin`, `mongoshBin`, `ensureDir` and `writeFileAtomic`, and two path helpers that `src/tools.js` uses for the output of every kind and the local mechanics use for their checks: `isCaseInsensitive` and `dropDataVolume`.

Projects: `PROJECT_KEY` is `KSPROXY_PROJECT`, the key of the `env` object that names the project of a command. `projectOf` reads it, `withProject` sets it, `PROJECT_RE` is the name rule and `PROJECT_RULE` the error text, `--project: a project name is 1 to 24 characters: lower-case letters, digits, "-" and "_", starting with a letter or a digit`. `PROJECT_DEFAULT` is `default`, the name that means the default inventory wherever `--project` is taken: `takeProject` in `src/cli.js` turns it into no project, and so do `projectOf` and `withProject` here, so no path is ever built on `projects/default.json` or `p/default`. `otherInventories` in `src/projects.js` still reads `projects/default.json`, only for the secret files and the ports it names. `listenDir` is the folder of the network listener and of its token, `listen` in the root state folder: there is one token for every project. `initCommand`, `startCommand` and `checkCommand` are the commands a message tells the user to run. `stateDir` and `inventoryPath` follow the project, so every path built on `stateDir` (the session, log and socket folders, the sockets, the working folders of the command engine) follows it too. `rootStateDir` and `configDir` never do: the guards that keep ksproxy's own files out of reach use them, in `src/kinds/local/folder.js`, `src/kinds/command/index.js` and the scrub of `src/tools.js`, so that no project reaches the files of another one or of the default session.

### Locations and programs

#### Folders

This diagram shows where the config, state, listen, session, log and socket folders are. The session, log and socket folders are built on `stateDir`, so they are those of the project when there is one. The listen folder is built on `rootStateDir`, so it is the same for every project.

```mermaid
flowchart TD
    C1["configDir"] --> C2{"KSPROXY_CONFIG_DIR set and not empty?"}
    C2 -->|"yes"| C3["that folder"]
    C2 -->|"no"| C4{"XDG_CONFIG_HOME set and not empty?"}
    C4 -->|"yes"| C5["XDG_CONFIG_HOME/ksproxy"]
    C4 -->|"no"| C6["home/.config/ksproxy"]
    J1["projectsDir"] --> J2["configDir/projects"]
    S1["rootStateDir, the same for every project"] --> S2{"KSPROXY_STATE_DIR set and not empty?"}
    S2 -->|"yes"| S3["that folder"]
    S2 -->|"no"| S4["home/.ksproxy"]
    N1["listenDir, the same for every project"] --> N2["rootStateDir/listen, never under p/NAME"]
    D1["sessionDir"] --> D2["stateDir/session"]
    L1["logDir"] --> L2["stateDir/logs"]
    L3["auditLogPath"] --> L4["logDir/audit.log"]
    K1["socketDir"] --> K2["stateDir/s"]
```

#### projectOf

This diagram shows how the project of a command is read. A value that breaks the rule is never taken as no project; the name `default` always is.

```mermaid
flowchart TD
    P1["projectOf of env"] --> P2{"PROJECT_KEY in env, not undefined?"}
    P2 -->|"no"| P3["OK: null, no project"]
    P2 -->|"yes"| P7{"the name default, PROJECT_DEFAULT?"}
    P7 -->|"yes"| P3
    P7 -->|"no"| P4{"a string that PROJECT_RE matches: a lower-case letter or a digit,<br/>then at most 23 lower-case letters, digits, dashes or underscores?"}
    P4 -->|"no"| P5["THROW: PROJECT_RULE"]
    P4 -->|"yes"| P6["OK: the name"]
```

#### withProject

This diagram shows how the env of one project, or of none, is built. Only the CLI calls it, with the value of the flag.

```mermaid
flowchart TD
    W1["withProject of env and name"] --> W2["a copy of env, env itself is not changed"]
    W2 --> W3["PROJECT_KEY removed from the copy, so an inherited value never chooses a project"]
    W3 --> W4{"name is null, or the name default, PROJECT_DEFAULT?"}
    W4 -->|"yes"| W5["OK: the copy, no project"]
    W4 -->|"no"| W6["OK: the copy with PROJECT_KEY set to name"]
```

#### stateDir and inventoryPath, with and without a project

`STATE_FOLDER` is a symbol, `Symbol('state folder')`, used as a key of env: the state folder a run is given in place of its own. Only `ksproxy doctor` sets it, on its own copy of env, to a temporary folder inside the root state folder (see `src/doctor.js`), and `reapDoctorFolders` on the copy it gives the kinds for a folder that a killed doctor left (see `src/doctor-folder.js`). A symbol is not an environment variable: no user can set it, a copy of env made with a spread keeps it, and neither `Object.keys`, `JSON.stringify` nor the environment of a child process holds it. Every folder built on `stateDir` follows it (the session, log and socket folders, the sockets, the working folders of the command engine); `rootStateDir`, `listenDir` and `configDir` never do, so the guards of the local and command kinds keep the real folders.

```mermaid
flowchart TD
    T1["stateDir of env"] --> T0{"env holds a folder under the key STATE_FOLDER?"}
    T0 -->|"yes"| T6["OK: that folder, the project plays no part"]
    T0 -->|"no"| T2["projectOf of env, a throw goes on to the caller"]
    T2 --> T3{"a project?"}
    T3 -->|"no"| T4["OK: rootStateDir"]
    T3 -->|"yes"| T5["OK: rootStateDir/p/NAME"]
    I1["inventoryPath of env"] --> I2["projectOf of env, a throw goes on to the caller"]
    I2 --> I3{"a project?"}
    I3 -->|"no"| I4["OK: configDir/inventory.json"]
    I3 -->|"yes"| I5["OK: projectsDir/NAME.json"]
```

#### initCommand, startCommand and checkCommand

```mermaid
flowchart TD
    N1["initCommand of env"] --> N2{"projectOf of env gives a project? A throw goes on to the caller"}
    N2 -->|"no"| N3["ksproxy init"]
    N2 -->|"yes"| N4["ksproxy init --project NAME"]
    M1["startCommand of env"] --> M2{"projectOf of env gives a project? A throw goes on to the caller"}
    M2 -->|"no"| M3["ksproxy start"]
    M2 -->|"yes"| M4["ksproxy start --project NAME"]
    C1["checkCommand of env"] --> C2{"projectOf of env gives a project? A throw goes on to the caller"}
    C2 -->|"no"| C3["ksproxy check"]
    C2 -->|"yes"| C4["ksproxy check --project NAME"]
```

Every text that tells the user, or the agent, to run a ksproxy command builds it with one of these: the hint of `init`, the no-session texts of `status`, `ksproxy mcp` and its tools, the message of a missing inventory, the refusal of an ssh target whose jumps are not usable and the refusal of a local target whose folder is not acceptable. For the default they give the texts of before projects.

#### Sockets and programs

This diagram shows the socket paths and the programs ksproxy starts: ssh and kubectl, the shell of the mongodb kind, and the database clients of the postgres, mysql and sqlite kinds. A sqlite file on a server is read by the `sqlite3` of that server, always by that name, so `sqlite3Bin` names only the client of this machine.

```mermaid
flowchart TD
    P1["socketPath of kind and name"] --> P2["socketDir/KIND-NAME"]
    P2 --> P8{"KIND is ssh, tun or tnl, an ssh master socket?"}
    P8 -->|"yes"| P9["the limit is 83: SOCKET_LIMIT 100 less SSH_TEMPORARY_BYTES 17"]
    P8 -->|"no"| P10["the limit is SOCKET_LIMIT, 100"]
    P9 --> P3{"over the limit?"}
    P10 --> P3
    P3 -->|"yes"| P6{"projectOf of env gives a project?"}
    P6 -->|"no"| P4["ERROR: socket path too long (N bytes, limit LIMIT): PATH, set KSPROXY_STATE_DIR to a shorter directory"]
    P6 -->|"yes"| P7["ERROR: the same text, then: or use a shorter project name"]
    P3 -->|"no"| P5["OK: the path"]
    R1["reviewSocketPath"] --> R2["socketPath of review and sock, the name REVIEW_SOCKET_NAME"]
    Q1["callSocketPath"] --> Q2["socketPath of call and sock, the name CALL_SOCKET_NAME"]
    B1["sshBin"] --> B2["KSPROXY_SSH when set and not empty, else ssh"]
    B3["kubectlBin"] --> B4["KSPROXY_KUBECTL when set and not empty, else kubectl"]
    B5["mongoshBin"] --> B6["KSPROXY_MONGOSH when set and not empty, else mongosh"]
    B7["psqlBin"] --> B8["KSPROXY_PSQL when set and not empty, else psql"]
    B9["mysqlBin of env and client"] --> B10["KSPROXY_MYSQL when set and not empty, else the client: mysql when not given, or mariadb"]
    B11["sqlite3Bin"] --> B12["KSPROXY_SQLITE3 when set and not empty, else sqlite3"]
```

The exact text of the error is `socket path too long (N bytes, limit 100): PATH; set KSPROXY_STATE_DIR to a shorter directory`; with a project, ` or use a shorter project name` follows it. The project name is part of every socket path, which is why it is short. `SSH_MASTERS` holds the three kinds of socket that ssh binds itself, `ssh` (an ssh target), `tun` (the tunnel of a kubernetes target) and `tnl` (a shared connection of the service tunnels, see `src/kinds/engines/tunnel.js`): OpenSSH first binds a master at the control path plus a dot and 16 random characters (`SSH_TEMPORARY_BYTES`, 17 bytes) and then renames it, so the path of such a socket is at most 83 bytes and its error reads `limit 83`. The review and call sockets are bound by Node at their own path, so they keep 100.

#### Path helpers

This diagram shows the three helpers that work on a path or a platform.

```mermaid
flowchart TD
    H1["expandHome of p"] --> H2{"p is a tilde alone, or starts with tilde slash?"}
    H2 -->|"tilde alone"| H3["home"]
    H2 -->|"tilde slash"| H4["home joined with the rest"]
    H2 -->|"no"| H5["p unchanged"]
    C7["isCaseInsensitive of platform"] --> C8["true on darwin and win32"]
    D1["dropDataVolume of p, platform"] --> D2{"darwin and p starts with /System/Volumes/Data?"}
    D2 -->|"no"| D3["p unchanged"]
    D2 -->|"yes"| D4{"what follows?"}
    D4 -->|"nothing"| D5["/"]
    D4 -->|"a slash and more"| D6["what follows"]
    D4 -->|"anything else"| D3
```

### ensureDir and writeFileAtomic

```mermaid
flowchart TD
    E1["ensureDir of dir"] --> E2["mkdir recursive, mode 0700, then chmod 0700"]
    W1["writeFileAtomic of file, text and keep, a check that gives true when not given"] --> W2["temp name: file, pid, 12 random hex characters, .tmp"]
    W2 --> W3["create the temp file exclusively with mode 0600, chmod 0600"]
    W3 --> W8{"keep, asked just before the rename, gives true?"}
    W8 -->|"no"| W9["remove the temp file: false, the file is left as it was"]
    W8 -->|"yes"| W4["rename the temp file onto file"]
    W4 --> W5{"any step failed, keep included?"}
    W5 -->|"yes"| W6["remove the temp file, rethrow"]
    W5 -->|"no"| W7["OK: true"]
```

A reader sees the old text or the new one, never a part of it. `revokeToken` in `src/token.js` is the only caller that gives `keep`: it reads `token.json` again just before the rename.

## src/projects.js

What one command needs to know of the other inventory files and the other live sessions. `liveSessions` gives every live session, for `ksproxy status` and for the ports; a folder `p/default` is never a project, since the name `default` is the default. `otherInventories` reads every inventory file but the one of this command as JSON, without checking it. `projects/default.json` is one of them: no command uses it as a project, but the secret files and the ports it names are still kept from every command. `usedPorts` collects the ports those files and the other live sessions name, and `portProblem` says why a target may not open because of them. `otherSecretFiles` collects the files that hold credentials in those files and their extra CA files, which `extraCaFilesOf` gives, and `everySecretFile` adds them to the files of this command's inventory and its extra CA files for the local targets, in `start`, `doctor` and `ksproxy check`. An extra CA file is kept from local targets because a local target that could replace it with a CA of its own could read the traffic of every TLS target. `start` calls `usedPorts` once before any target opens and `portProblem` for each selected target; `ksproxy init` calls `usedPorts` for the ports of its sample. `whereOf` names where a port comes from in a message: `the default inventory` for the default, its file or its session, `projects/default.json` for that file, and `project NAME` for a project. `NO_FOLDER` holds the two errors of a projects folder that mean it holds no project file, `ENOENT` and `ENOTDIR`. `entriesOf` gives the entries of one kind in a file read as JSON. Each file is read with `readLimitedFile` of `src/trust.js`, without pipes, since its path always ends in `inventory.json` or `NAME.json`, so any pipe or a device is refused at once and a file is read up to 4 MiB; `reason` is what it said of the file that could not be read, `is not a regular file` or `is larger than 4 MiB`, else null, and `reasonOf` puts it after the refusals, as in `cannot read FILE to check its ports: is not a regular file`.

### liveSessions

```mermaid
flowchart TD
    L1["liveSessions of the environment"] --> L2["readdir with the type of each entry of p in the root state folder"]
    L2 --> L3{"the folder can be read?"}
    L3 -->|"no"| L4["no project names"]
    L3 -->|"yes"| L5["keep the entries that are folders themselves, a link to a folder is not one and is never followed,<br/>whose names match PROJECT_RE and are not default, PROJECT_DEFAULT, sorted"]
    L4 --> L6["the default first, then each name in order"]
    L5 --> L6
    L6 --> L7["next: withProject and that project, liveSession of its session folder"]
    L7 --> L8{"live, and its targets are a list?"}
    L8 -->|"yes"| L9["add the project, the session and its environment"]
    L8 -->|"no"| L10["skip it"]
    L9 --> L11{"more?"}
    L10 --> L11
    L11 -->|"yes"| L7
    L11 -->|"no"| L12["OK: the list"]
```

### otherInventories

```mermaid
flowchart TD
    O1["otherInventories of env"] --> O2["readdir of projectsDir"]
    O2 --> O3{"it works?"}
    O3 -->|"no, ENOENT or ENOTDIR"| O4["no project names"]
    O3 -->|"no, any other error"| O5["OK: no others, unreadable is the projects folder, reason null"]
    O3 -->|"yes"| O6["the names that end in .json, without it, that match PROJECT_RE, sorted,<br/>default among them: projects/default.json is read for its files and ports"]
    O4 --> O7["the default first, then each name in order"]
    O6 --> O7
    O7 --> O8{"the project of this command, or the default for none? Never default, which projectOf gives as none"}
    O8 -->|"yes"| O9["skip it"]
    O8 -->|"no"| O10["readLimitedFile without pipes, see src/trust.js, of inventory.json for the default,<br/>else projectsDir/NAME.json, then JSON.parse of its UTF-8 text"]
    O10 --> O11{"thrown?"}
    O11 -->|"ENOENT, also a link to a file that is gone"| O9
    O11 -->|"a FileProblem: a folder, any pipe or a device, at once, or over 4 MiB"| O16["OK: the others so far, unreadable is that file, reason is its message,<br/>is not a regular file or is larger than 4 MiB, the later files are not read"]
    O11 -->|"any other error, or not JSON"| O12["OK: the others so far, unreadable is that file, reason null, the later files are not read"]
    O11 -->|"no"| O13["add whereOf of the project and the value read, not checked:<br/>the default inventory, projects/default.json for default, else project NAME"]
    O9 --> O14{"more?"}
    O13 --> O14
    O14 -->|"yes"| O8
    O14 -->|"no"| O15["OK: the others, unreadable null, reason null"]
```

### usedPorts and entriesOf

```mermaid
flowchart TD
    U1["usedPorts of env and the other inventories, otherInventories of env when not given"] --> U2["the sessions of liveSessions whose project is not the project of this command"]
    U2 --> U3["next kind in list order"]
    U3 --> U4{"the kind has ports?"}
    U4 -->|"no"| U9
    U4 -->|"yes"| U5["the sources: each other file with entriesOf of it and the key of the kind,<br/>then each of those sessions with its targets that are objects of that kind"]
    U5 --> U6["ports of the kind for the entries of each source, in that order"]
    U6 --> U7{"an integer that used does not hold yet?"}
    U7 -->|"yes"| U8["used maps it to whereOf of the source"]
    U7 -->|"no"| U6
    U8 --> U6
    U6 -->|"no port left"| U9{"more kinds?"}
    U9 -->|"yes"| U3
    U9 -->|"no"| U10["OK: used, and unreadable and reason of the inventories"]
    E1["entriesOf of a value read and a key"] --> E2{"the value is an object and its key holds a list?"}
    E2 -->|"yes"| E3["the objects in that list"]
    E2 -->|"no"| E4["none"]
```

So the first place that names a port is the one a message names: the default file, the project files in name order, then the live sessions. A file that cannot be read gives no ports, and `portProblem` then refuses every target of a kind that has ports.

### otherSecretFiles and everySecretFile

```mermaid
flowchart TD
    S1["otherSecretFiles of the other inventories"] --> S2["for each kind in list order that has secretFiles, and each other file in order"]
    S2 --> S3["secretFiles of the kind for entriesOf of that file and the key of the kind"]
    S3 --> S9["then extraCaFilesOf of each other file in order, see the next diagram"]
    S9 --> S4{"each value a text?"}
    S4 -->|"no, such as a missing field"| S5["dropped"]
    S4 -->|"yes"| S6["expandHome of it"]
    S6 --> S7{"an absolute path?"}
    S7 -->|"no, such as a relative or empty path"| S5
    S7 -->|"yes"| S8["kept, normalised by path.resolve"]
    A1["everySecretFile of the inventory of this command and the other inventories"] --> A2["files: secretFilesOf of the inventory, as before projects,<br/>then the path of each of its extraCaFiles, then otherSecretFiles"]
    A2 --> A3{"unreadable is set?"}
    A3 -->|"yes"| A4["problem: cannot read FILE to protect the files it names,<br/>then reasonOf of the inventories: a colon and the reason, or nothing when it is null"]
    A3 -->|"no"| A5["problem: null"]
    A4 --> A6["start gives files and problem to open and record, ksproxy check to forCheck:<br/>the local kind refuses every folder while problem is set"]
    A5 --> A6
```

```mermaid
flowchart TD
    X1["extraCaFilesOf of a value read as JSON, not checked"] --> X2{"an object whose extraCaFiles is a list?"}
    X2 -->|"yes"| X3["every item of that list, whatever it is: otherSecretFiles keeps only the texts that are paths"]
    X2 -->|"no: not an object, no such key, or not a list"| X4["none"]
```

The files of the other inventory files are kept in `session.json` too, in the `protected` list of each local target, so a call checks them as `start` did.

### portProblem

```mermaid
flowchart TD
    P1["portProblem of kind, target and the used ports"] --> P2{"the kind has ports?"}
    P2 -->|"no, every kind but kubernetes today"| P3["OK: null"]
    P2 -->|"yes"| P4{"unreadable is set?"}
    P4 -->|"yes"| P5["cannot read FILE to check its ports,<br/>then reasonOf of the used ports: a colon and the reason, or nothing when it is null"]
    P4 -->|"no"| P6{"a port of the target, from ports of the kind, is in used?"}
    P6 -->|"no"| P3
    P6 -->|"yes"| P7["port N is also used by WHERE, give each project its own port, for the first such port"]
    P5 --> P8["start records SKIPPED with it after the OPENING line, and open is not called"]
    P7 --> P8
```

The real text is `port N is also used by project NAME; give each project its own port`, with `the default inventory` in place of `project NAME` for the default, and `projects/default.json` for that file. The port is the only thing that ties a cluster to its proxy, so two files that name it would let a call of one project reach the cluster of another.

## src/review.js

The model review: `buildRequest` makes the chat request from `SYSTEM_TEXT`, the policy and the command, `askModel` posts it, `parseAnswer` reads the answer and `judge` turns it into a verdict. `startReviewServer` answers review requests on a private Unix socket inside `ksproxy start`, and `askReview` is the client `ksproxy mcp` uses. The server also gives `ask`, the same answer inside `start` for a brokered call: `answerSubject` holds the checks, the cache, the budget and the verdict for both, `settled` turns an unexpected error into review not available for both, and `ask` reads its reply back with `readReply`, exactly as `askReview` reads one from the socket.

### startReviewServer

#### startReviewServer, listening and closing

This diagram shows how the server starts listening, and what close does.

```mermaid
flowchart TD
    S1["startReviewServer of socket, targets"] --> S2["remove a stale socket file, listen on the socket"]
    S2 --> S2a{"listen fails?"}
    S2a -->|"yes"| S2b["FAIL: the start promise rejects with that error"]
    S2a -->|"no"| S2c{"chmod 0600 of the socket fails?"}
    S2c -->|"yes"| S2d["FAIL: stop listening, then the start promise rejects with the chmod error"]
    S2c -->|"no"| Z1["continues in: startReviewServer, reading and checking a request"]
    C1["close"] --> C2["stop waiting model calls, drop every connection, stop listening"]
    K1["ask of a subject, inside start"] --> K2["answerSubject of the subject, through settled: an unexpected error is review not available"]
    K2 --> K3["the reply as JSON, read back by readReply: the same shapes, whitespace and clipping as askReview"]
    K2 --> Z1b["the checks, the cache, the budget and the reply: the two diagrams below, without the socket"]
```

#### startReviewServer, reading and checking a request

This diagram shows how a request is read from a client and checked before any answer is looked up.

```mermaid
flowchart TD
    Y0["comes from: startReviewServer, listening and closing"] --> S3["a client connects"]
    S3 --> S4{"a newline arrives before the buffer passes 16 KiB and before requestTimeoutMs of silence, default 5000 ms?"}
    S4 -->|"no"| S5["drop the connection, no reply"]
    S4 -->|"yes"| S4a["use only the text before the first newline, ignore later bytes, switch the silence timeout off while the answer is worked out, errors on the connection are ignored"]
    S4a --> S6{"answer parses the JSON, then answerSubject, validSubject: an object with a kind that kindByKey finds, a string name, 1 to 256 string arguments?"}
    S6 -->|"no"| U1["reply: review not available"]
    S6 -->|"yes"| S7{"target in targets, and the kind's reviewServerCheck, when it has one, not false?<br/>today only local: the program in review programs"}
    S7 -->|"no"| U1
    S7 -->|"yes"| Z2["continues in: startReviewServer, the cache, the budget and the reply"]
    U1 --> Z3["continues in: startReviewServer, the cache, the budget and the reply, the reply step"]
```

#### startReviewServer, the cache, the budget and the reply

This diagram shows the cache, the call in flight, the call budget, the model call and the one-line reply.

```mermaid
flowchart TD
    Y1["comes from: startReviewServer, reading and checking a request, a valid request"] --> S8{"same command answered before?"}
    Y2["comes from: startReviewServer, reading and checking a request, review not available"] --> S14a
    S8 -->|"yes"| S9["reply: the cached verdict"]
    S8 -->|"no"| S8b{"the same command already in flight?"}
    S8b -->|"yes"| S9b["reply: the answer of that call, no second call"]
    S8b -->|"no"| S10{"the reviewer, counted by its name and shared by every target that uses it, under its maxCalls?"}
    S10 -->|"no"| S11["reply: review limit reached"]
    S10 -->|"yes"| S12["count the call, then askModel, then judge"]
    S12 --> S13["cache every answered call, approval or refusal by the model, keep the newest 500, a failed call is counted but not cached"]
    S13 --> S14["reply: an approval keeps certainty and reason, a refusal keeps only allowed false and the short reason, an unexpected error is review not available through settled"]
    S9 --> S14a
    S9b --> S14a
    S11 --> S14a
    S14 --> S14a["every reply is one JSON line, then the connection is ended"]
```

### askReview

```mermaid
flowchart TD
    A1["askReview of socket, subject, timeoutMs, 70000 ms by default"] --> A1b{"the subject can be written as JSON?"}
    A1b -->|"yes"| A2["connect and send the subject as one JSON line"]
    A2 --> A3{"first of: the reply ends, an error, more than 64 KiB, timeoutMs"}
    A1b -->|"no"| A5
    A3 -->|"timeoutMs"| A4["refused: review timed out"]
    A3 -->|"error or too large"| A5["refused: review not available"]
    A3 -->|"reply ends"| A6{"allowed true with certainty sure or likely and a string reason?"}
    A6 -->|"yes"| A7["OK: allowed, certainty, reason with whitespace collapsed and clipped to 120"]
    A6 -->|"no"| A8{"allowed false with a string short?"}
    A8 -->|"yes"| A9["refused with that short reason, whitespace collapsed and clipped to 120"]
    A8 -->|"no"| A5
```

### buildRequest

```mermaid
flowchart TD
    B1["buildRequest of reviewer, review, subject"] --> B2["model from the reviewer"]
    B2 --> B3["messages: one system message with SYSTEM_TEXT, whose rules also say that for an HTTP request a word that starts with a question mark is one name and value of the query"]
    B3 --> B4["one user message: JSON of the policy, the target kind and name, and the argument list"]
    B4 --> B5["OK: only model and messages, nothing else is sent"]
```

### callModel

```mermaid
flowchart TD
    CM1["callModel of reviewer, key, review, subject"] --> CM2["POST chat/completions under baseUrl with buildRequest, content-type json, redirects are an error,<br/>an authorization Bearer header only when the key is not empty"]
    CM2 --> CM3{"the fetch throws?"}
    CM3 -->|"yes"| CM4{"the error is named TimeoutError?"}
    CM4 -->|"yes"| CM5["problem: reviewer timed out"]
    CM4 -->|"no"| CM6["problem: reviewer unreachable"]
    CM3 -->|"no"| CM7{"status not 2xx?"}
    CM7 -->|"yes"| CM8["problem: reviewer answered HTTP STATUS"]
    CM7 -->|"no"| CM9["readLimited: read the body chunk by chunk, no body counts as empty, a throw while reading is handled as a throw of the fetch"]
    CM9 --> CM10{"more than 65536 bytes?"}
    CM10 -->|"yes"| CM11["problem: reviewer answer too large"]
    CM10 -->|"no"| CM12{"the text is JSON?"}
    CM12 -->|"no"| CM13["problem: reviewer answer unreadable"]
    CM12 -->|"yes"| CM14["parseAnswer of choices 0 message content"]
    CM14 --> CM15{"an answer?"}
    CM15 -->|"no"| CM16["problem: reviewer answer unusable"]
    CM15 -->|"yes"| CM17["OK: the answer"]
```

### askModel, parseAnswer and judge

```mermaid
flowchart TD
    A1["askModel of reviewer, key, review, subject"] --> A2{"stop signal already fired?"}
    A2 -->|"yes"| F1["problem: review stopped"]
    A2 -->|"no"| A3["callModel, diagram above, raced against the timer and the stop signal"]
    A3 --> A4{"first of: answer, timeoutSeconds, stop"}
    A4 -->|"in every case"| AC["whichever of answer, timeout and stop wins: clear the timer, remove the stop listener, abort the HTTP request"]
    A4 -->|"timeout"| F2["problem: reviewer timed out"]
    A4 -->|"stop"| F1
    A4 -->|"answer"| A5{"the answer of callModel ok?"}
    A5 -->|"no"| F3["problem: reviewer answered HTTP STATUS, reviewer answer too large, reviewer answer unreadable, reviewer unreachable, or reviewer timed out, see callModel"]
    A5 -->|"yes"| P1["parseAnswer of choices 0 message content: not a string gives null, else the text from the first opening brace to the last closing brace is parsed as JSON, no braces or a parse error gives null"]
    P1 --> P2{"verdict is allow or refuse, and certainty is sure, likely or unsure?"}
    P2 -->|"no"| F4["problem: reviewer answer unusable"]
    P2 -->|"yes"| P3["OK: verdict, certainty, and the reason: a string is trimmed, runs of whitespace become one space, clipped to 120 characters, a reason that is not a string is empty"]
    P3 --> J1["judge with accept"]
    F1 --> J1
    F2 --> J1
    F3 --> J1
    F4 --> J1
    J1 --> J2{"the call did not fail, the verdict is allow, and the certainty is sure or likely and listed in accept?"}
    J2 -->|"yes"| J3["OK: allowed, certainty, reason"]
    J2 -->|"no"| J4["refused. short is review failed: PROBLEM when the call failed. Otherwise model only CERTAINTY when the verdict was allow but the certainty is not accepted, or model refused when the verdict was refuse, with a colon, a space and the reason added when the reason is not empty"]
```

`tidy` is the helper that trims, collapses whitespace and clips to 120 characters, used by `parseAnswer` on the server side and by `readReply` in `askReview` on the client side.

## src/select.js

The target picker: `checkbox` chooses a raw-key list or a numbered prompt, `reduceKey` is the key state machine, and `parseNumberSelection` reads a numbered answer.

### reduceKey

```mermaid
stateDiagram-v2
    [*] --> Choosing
    Choosing --> Choosing : up moves the cursor up and wraps, stays 0 with no items
    Choosing --> Choosing : down moves the cursor down and wraps, stays 0 with no items
    Choosing --> Choosing : space toggles the item under the cursor, selection kept sorted
    Choosing --> Choosing : a selects every item, or none when all are selected
    Choosing --> Choosing : any other key changes nothing
    Choosing --> Done : enter
    Choosing --> Cancelled : cancel
    Done --> [*] : the selected indexes
    Cancelled --> [*] : null
```

### checkbox and the raw-key list

```mermaid
flowchart TD
    C1["checkbox of title, items, input, output, signals"] --> C2{"input is a TTY with setRawMode?"}
    C2 -->|"no"| C3["lineCheckbox: numbered prompt, next diagram"]
    C2 -->|"yes"| R1["rawCheckbox: raw mode on, hide the cursor, draw title, items and help,<br/>each row is describe of the item, the label and two spaces and the hint when there is one, cut to the terminal width"]
    R1 --> R2{"what arrives?"}
    R2 -->|"data"| R3["parseKeys: escape then left bracket or O then A is up, B is down,<br/>other escape sequences ignored, a lone escape cancels.<br/>Ctrl-C, q or Q cancel, k up, j down, space, a or A,<br/>carriage return or newline enter, anything else ignored"]
    R3 --> R4["reduceKey for each key, stopping at done or cancelled"]
    R4 --> R5["redraw in place"]
    R5 --> R6{"done or cancelled?"}
    R6 -->|"no"| R2
    R6 -->|"yes"| R7["remove listeners, raw mode off, pause input, show the cursor"]
    R2 -->|"end of input, SIGTERM or SIGHUP"| R8["cancelled"]
    R8 --> R7
    R1 -->|"setRawMode throws"| R9["input error, a key handler throws, or setting raw mode throws: clean up the same way, then reject"]
    R2 -->|"input error, or a key handler throws"| R9
    R7 --> R10{"cancelled?"}
    R10 -->|"yes"| R11["OK: null"]
    R10 -->|"no"| R12["OK: the selected indexes"]
```

### The numbered prompt and parseNumberSelection

```mermaid
flowchart TD
    L1["print the title and the items numbered from 1"] --> L2["prompt: numbers like 1,3 or all, empty for none"]
    L2 --> L3{"input ended?"}
    L3 -->|"yes"| L4["OK: null"]
    L3 -->|"no"| L5["parseNumberSelection"]
    L5 --> L6{"valid?"}
    L6 -->|"yes"| L7["OK: the indexes"]
    L6 -->|"no"| L8["print the message, prompt a second time"]
    L8 --> L9{"input ended?"}
    L9 -->|"yes"| L4
    L9 -->|"no"| L10{"valid?"}
    L10 -->|"yes"| L7
    L10 -->|"no"| L11["ERROR: the invalid choice error is thrown"]
    N1["parseNumberSelection of text and count"] --> N2{"empty after trimming?"}
    N2 -->|"yes"| N3["OK: no indexes"]
    N2 -->|"no"| N4{"all, in any letter case?"}
    N4 -->|"yes"| N5["OK: every index"]
    N4 -->|"no"| N6["split on spaces and commas"]
    N6 --> N7{"every piece digits only, from 1 to count?"}
    N7 -->|"no"| N8["ERROR: invalid choice, enter numbers from 1 to count, or all"]
    N7 -->|"yes"| N9["OK: unique zero-based indexes, sorted"]
```

## src/session.js

Reads, writes and clears session.json (`SESSION_FILE`) and decides whether the session in it is still running: `writeSession`, `readSession`, `liveSession`, `clearSession`, `isLive`, `pidAlive`, `processStartTime`, `parseLstart` and `psEnv`. `pidAlive` alone starts no program: the poll of `ksproxy mcp` uses it through `toolsStamp`. It also holds two helpers about a process that `reapStaleProxies` of `src/kinds/kubernetes/cluster.js` and `stopMaster` of `src/kinds/ssh/master.js` share: `commandLine` and `pidGone`, which moved here from `src/kinds/kubernetes/cluster.js`.

### commandLine and pidGone

```mermaid
flowchart TD
    C1["commandLine of pid"] --> C2["ps -ww -o command= -p PID with psEnv, 2 s timeout:<br/>-ww so that BSD ps on macOS does not cut the line at about 79 columns without a terminal"]
    C2 --> C3{"ps exits 0?"}
    C3 -->|"yes"| C4["the output, trimmed"]
    C3 -->|"no, no such process or ps failed"| C5["null"]
    G1["pidGone of pid and kill"] --> G2["kill of the pid and signal 0"]
    G2 --> G3{"it throws?"}
    G3 -->|"no"| G4["false: the process is there"]
    G3 -->|"yes"| G5{"the code is ESRCH?"}
    G5 -->|"yes"| G6["true: the process is gone"]
    G5 -->|"no, EPERM or another"| G4
```

### isLive, pidAlive and processStartTime

```mermaid
flowchart TD
    I1["isLive of session"] --> I2{"pidAlive of its pid?"}
    I2 -->|"no"| F1["false"]
    A1["pidAlive of pid"] --> A2{"a positive integer, and signal 0 to it works or fails with EPERM, the process of another user?"}
    A2 -->|"yes"| A3["true, though the pid may have been reused"]
    A2 -->|"no"| A4["false"]
    I2 -->|"yes"| I4{"processStartedAt a finite number?"}
    I4 -->|"no"| T1["true"]
    I4 -->|"yes"| I5["processStartTime of the pid"]
    I5 --> I6{"unknown, or within 5000 ms of processStartedAt?"}
    I6 -->|"yes"| T1
    I6 -->|"no, the pid was reused"| F1
    P1["processStartTime of pid"] --> P2["ps -o lstart= -p PID with psEnv, 2 s timeout"]
    P2 --> P3{"ps exits 0?"}
    P3 -->|"no"| P4["null"]
    P3 -->|"yes"| P5["parseLstart"]
    P5 --> P6{"Date.parse of the trimmed text is a number?"}
    P6 -->|"yes"| P7["milliseconds"]
    P6 -->|"no"| P4
    E1["psEnv"] --> E2["PATH from the environment, or /bin:/usr/bin, and LC_ALL C"]
```

### Reading and writing session.json

```mermaid
flowchart TD
    R1["readSession of dir"] --> R2{"session.json, SESSION_FILE, reads and parses?"}
    R2 -->|"no"| R3["null"]
    R2 -->|"yes"| R4{"a non-null object?"}
    R4 -->|"no"| R3
    R4 -->|"yes"| R5["the parsed session"]
    L1["liveSession of dir"] --> L2["readSession"]
    L2 --> L3{"isLive?"}
    L3 -->|"yes"| L4["the session"]
    L3 -->|"no"| L5["null"]
    W1["writeSession of dir and session"] --> W2["ensureDir, then writeFileAtomic of session.json"]
    C1["clearSession of dir"] --> C2["remove session.json, no error when missing"]
```

## src/session-tools.js

The tools that the MCP servers of a live session give the agent directly, as `TARGET__TOOL`. `ksproxy start` writes them to `mcp-tools.json` in the session folder (`toolsFileText` in the `src/kinds/mcp/export.js` section); `readSessionTools` reads them for `ksproxy mcp` and the network listener, and `toolsStamp` is what the poll of `ksproxy mcp` compares. The file is used only when it is whole and has the shape `start` writes, and its pid and start time are those of the live session.json: a file that a killed run left, or one of another run, is never used. `MAX_TOOLS_FILE_BYTES` is 4 MiB, four times the 1 MiB budget of definitions: a definition is at least 80 bytes and the fields around it at most 120, so a file that `start` wrote never comes near it. Nothing here writes a file.

### readSessionTools and readSmall

```mermaid
flowchart TD
    R1["readSessionTools of the session folder and the live session"] --> R2["readSmall of mcp-tools.json and MAX_TOOLS_FILE_BYTES"]
    R2 --> R3{"a text?"}
    R3 -->|"no"| N1["no tools"]
    R3 -->|"yes"| R4{"JSON.parse works?"}
    R4 -->|"no"| N1
    R4 -->|"yes"| R5{"an object, version 1, the pid of the session, its processStartedAt or null for none, tools a list?"}
    R5 -->|"no: a stale file, or another run's"| N1
    R5 -->|"yes"| R6{"validEntry of every entry?"}
    R6 -->|"no, even one"| N1
    R6 -->|"yes"| R7["OK: each entry as target, tool, timeoutSeconds and a definition of name, description and inputSchema only,<br/>in the order of the file: no other field reaches the agent"]
    S1["readSmall of a file and max"] --> S2{"opened read only and without waiting, so a named pipe never blocks?"}
    S2 -->|"no, missing or not allowed"| S5["null"]
    S2 -->|"yes"| S3{"fstat of it says a regular file of at most max bytes?"}
    S3 -->|"yes"| S4["its text, read from the file opened, so a file replaced meanwhile is never read past max"]
    S3 -->|"no"| S5
    S3 --> S6["the file closed in every case. A read that fails once it is open throws: sessionTools gives no tools"]
```

### validEntry and toolsStamp

```mermaid
flowchart TD
    V1["validEntry of an entry"] --> V2{"an object, with a definition that is an object?"}
    V2 -->|"no"| V9["false"]
    V2 -->|"yes"| V3{"target matches NAME_RE, tool is letters, digits, _ and - only?"}
    V3 -->|"no"| V9
    V3 -->|"yes"| V4{"timeoutSeconds an integer from 1 to 600?"}
    V4 -->|"no"| V9
    V4 -->|"yes"| V5{"the definition named TARGET__TOOL, at most MAX_NAME, 50, characters?"}
    V5 -->|"no"| V9
    V5 -->|"yes"| V6{"a text description, and an inputSchema that is an object of type object?"}
    V6 -->|"no"| V9
    V6 -->|"yes"| V7["true"]
    T1["toolsStamp of the session folder and a pid"] --> T2["stat of session.json, SESSION_FILE, and of mcp-tools.json: inode, size and mtime, or null when missing"]
    T2 --> T3["pidAlive of the pid, in the src/session.js section"]
    T3 --> T4["the JSON of the three: it changes when a file is written, appears or goes, or when the process starts or ends.<br/>No file is read and no program starts"]
    T2 -->|"stat fails for another reason"| T5["ERROR: thrown, and the tick of listWatch catches it"]
```

## src/kinds/ssh/master.js

Opens, checks and closes OpenSSH ControlMaster connections (`openMaster`, `checkMaster`, `closeMaster`, with `stopMaster` and `masterPid`) and builds ssh arguments and the session ssh_config (`masterArgs`, `controlArgs`, `execArgs`, `sshConfigText`). It also checks the jumps of a target (`parseJump`, `HOST_RE`, `MAX_JUMPS`, the accepted `-o` keys `JUMP_SETTINGS`, the word rule `zshEqualsWord`) and builds the words of one jump (`jumpWords`, which the service tunnels use too) and the text that goes before the agent's command (`jumpPrefix`).

The shared connection runs with `-f`, so it is not a child of ksproxy, and its socket file is the only way to reach it. On a very busy machine the exit request can run out of time before it gets through: the time limit then ends only the small ssh that sent it. So `openMaster` keeps the pid that `ssh -O check` writes (`Master running (pid=N)`, read with `MASTER_PID_RE`), every caller keeps it with its connection, and `closeMaster` stops that process by its pid (`stopMaster`) before it removes the socket file. A pid is signalled only when the command line of its process held the socket path just before, so a pid that another process got since is not signalled; the only gap is the short time between the check and the signal, which can be longer on a very busy machine. `closeStaleSockets` knows no pid, and closes as before.

### openMaster and checkMaster

```mermaid
flowchart TD
    O1["openMaster of socket, host, extra"] --> O2["closeMaster first, without a pid, which clears an old socket"]
    O2 --> O3["run ssh with masterArgs, the terminal inherited for passwords, 120 s timeout"]
    O3 --> O4{"spawn error?"}
    O4 -->|"yes"| X1["FAIL: the spawn error"]
    O4 -->|"no"| O5{"exit code 0?"}
    O5 -->|"no"| X2["FAIL: ssh exited with code N"]
    O5 -->|"yes"| O6["its own last check: run ssh with controlArgs check, 5 s timeout"]
    O6 --> O7{"exit code 0?"}
    O7 -->|"no"| X3["FAIL: the connection did not stay open"]
    O7 -->|"yes"| OK1["OK: ok, and pid: masterPid of the stderr of that check"]
    K1["checkMaster of socket and host, for the health checks and doctor"] --> K2["run ssh with controlArgs check, 5 s timeout"]
    K2 --> K3{"exit code 0?"}
    K3 -->|"yes"| K4["true"]
    K3 -->|"no"| K5["false"]
    P1["masterPid of a text"] --> P2{"MASTER_PID_RE finds Master running and the pid in brackets?"}
    P2 -->|"no"| P5["null"]
    P2 -->|"yes"| P3{"the number is a safe integer over 0?"}
    P3 -->|"yes"| P4["that pid"]
    P3 -->|"no"| P5
```

### closeMaster and closeStaleSockets

```mermaid
flowchart TD
    C1["closeMaster of socket, host and pid, null when not given,<br/>env, and exitMs 5000, waitMs 1000, termMs 2000"] --> C2["run ssh with controlArgs exit, within exitMs, errors ignored"]
    C2 --> C3["stopMaster of the pid and the socket, with waitMs and termMs"]
    C3 --> C4["remove the socket file, errors ignored"]
    C4 --> C5["OK: done, never throws"]
    S1["closeStaleSockets of dir and env, the reapStale of the ssh kind"] --> S2{"readable?"}
    S2 -->|"no"| S4["nothing"]
    S2 -->|"yes"| S3["one after another, for each entry not ending in .pid and not named review-sock or call-sock:<br/>closeMaster with host stale and no pid"]
```

`closeStaleSockets` moved here from `src/start.js`, which no longer exports it.

### stopMaster, waitGone and holdsSocket

```mermaid
flowchart TD
    T1["stopMaster of pid, socket, and waitMs 1000, termMs 2000, kill process.kill"] --> T2{"pid a positive integer?"}
    T2 -->|"no"| T9["OK: nothing is signalled"]
    T2 -->|"yes"| T3["waitGone of the pid within waitMs"]
    T3 --> T4{"gone?"}
    T4 -->|"yes"| T9
    T4 -->|"no"| T5{"holdsSocket of commandLine of the pid and the socket?"}
    T5 -->|"no, a reused pid or no command line"| T9
    T5 -->|"yes"| T6{"SIGTERM sent?"}
    T6 -->|"no, kill threw"| T9
    T6 -->|"yes"| T7["waitGone within termMs, then the same two checks"]
    T7 -->|"still there and still holds the path"| T8["SIGKILL, a throw ignored"]
    T7 -->|"gone, or no longer holds the path"| T9
    T8 --> T9
    W1["waitGone of pid, ms and kill"] --> W2["pidGone of src/session.js, every 50 ms, until it is true or ms passed"]
    W2 --> W3["pidGone once more: true when the process is gone"]
    H1["holdsSocket of a command line and the socket"] --> H2{"a command line, null is none?"}
    H2 -->|"no"| H5["false"]
    H2 -->|"yes"| H3{"the socket path, escaped, after the start, a space or an equals sign,<br/>and before the end or a space?"}
    H3 -->|"yes"| H4["true"]
    H3 -->|"no, a longer path that starts or ends with it"| H5
```

### Argument and config builders

```mermaid
flowchart TD
    M1["masterArgs of socket, host, extra"] --> M2["-M -N -f, ControlPath=SOCKET, ControlPersist=no,<br/>ExitOnForwardFailure=yes, ServerAliveInterval=30, ServerAliveCountMax=3,<br/>the extra args, the token --, the host"]
    C1["controlArgs of socket, op, host"] --> C2["-S SOCKET -O OP HOST"]
    E1["execArgs of config file, name, command"] --> E2["-F CONFIG -T NAME, the token --, the command"]
    S1["sshConfigText of targets"] --> S2["per target: Host NAME, HostName ksproxy.invalid, ControlPath SOCKET,<br/>ControlMaster no, BatchMode yes, IdentityAgent none, IdentitiesOnly yes,<br/>IdentityFile /dev/null, no pubkey, password or keyboard-interactive auth,<br/>ProxyCommand /usr/bin/false, UserKnownHostsFile /dev/null"]
```

### parseJump, jumpWords and jumpPrefix

HOST_RE is the pattern a host or a jump server must match: a letter or digit first, then letters, digits, dot, underscore, at and dash. MAX_JUMPS is 5, JUMP_OPTIONS are -i -p -l -o -J.

#### parseJump, the first word and the options

This diagram shows the checks on the word ssh and on each option of one jump.

```mermaid
flowchart TD
    P1["parseJump of the words of one jump"] --> P2{"first word is exactly ssh?"}
    P2 -->|"no"| E1["ERROR: must start with ssh"]
    P2 -->|"yes"| P3{"zshEqualsWord of a word: it starts with an equals sign, or contains two equals signs, or a colon and an equals sign?"}
    P3 -->|"yes"| E2["ERROR: a word may not start with an equals sign or contain two equals signs or a colon and an equals sign"]
    P3 -->|"no"| P4{"next word starts with a dash?"}
    P4 -->|"yes"| P5{"one of -i -p -l -o -J?"}
    P5 -->|"no"| E3["ERROR: the option is named, the supported options are listed, other settings go in -o Key=Value"]
    P5 -->|"yes"| P6{"a value word follows?"}
    P6 -->|"no"| E4["ERROR: the option needs a value"]
    P6 -->|"yes"| P7{"the value starts with a dash?"}
    P7 -->|"yes"| E5["ERROR: the value may not start with a dash"]
    P7 -->|"no"| P7b{"the flag is -o?"}
    P7b -->|"no"| P8["keep the flag and its value, move past both"]
    P7b -->|"yes"| P7c{"checkSetting: the value is Key=Value with a non-empty value?"}
    P7c -->|"no"| E9["ERROR: the value of -o must have the form Key=Value"]
    P7c -->|"yes"| P7d{"the key, in any letter case, is one of: Port User IdentityFile IdentitiesOnly StrictHostKeyChecking UserKnownHostsFile HostKeyAlias ConnectTimeout AddressFamily LogLevel ServerAliveInterval ServerAliveCountMax ProxyJump Compression HostKeyAlgorithms PubkeyAcceptedAlgorithms KexAlgorithms Ciphers MACs PreferredAuthentications?"}
    P7d -->|"no"| E10["ERROR: the setting is not supported in a jump, the supported settings are listed"]
    P7d -->|"yes"| P8
    P8 --> P4
    P4 -->|"no"| Z1["continues in: parseJump, the server"]
```

#### parseJump, the server

This diagram shows the checks on the server word that ends a jump.

```mermaid
flowchart TD
    Y0["comes from: parseJump, the first word and the options, no more options"] --> P9{"a server word is left?"}
    P9 -->|"no"| E6["ERROR: needs a server after the options"]
    P9 -->|"yes"| P10{"the server matches HOST_RE?"}
    P10 -->|"no"| E7["ERROR: server must match, no leading dash"]
    P10 -->|"yes"| P11{"a word follows the server?"}
    P11 -->|"yes"| E8["ERROR: nothing may follow the server"]
    P11 -->|"no"| P12["OK: the options and the server"]
```

#### jumpWords and jumpPrefix

This diagram shows the words of one jump and how the fixed prefix of a target with jumps is built from them.

```mermaid
flowchart TD
    W1["jumpWords of one jump text"] --> W2["tokenizeSshCommand, then parseJump, either may throw"]
    W2 --> W3["OK: the words ssh -T -e none -o BatchMode=yes, the options of the owner, -o ConnectTimeout=10 after them so that a value of the owner wins, and the server apart"]
    Q1["jumpPrefix of jumps"] --> Q2{"undefined?"}
    Q2 -->|"yes"| Q3["OK: empty text"]
    Q2 -->|"no"| Q4{"a list of 1 to 5 entries?"}
    Q4 -->|"no"| Q5["null"]
    Q4 -->|"yes"| Q6["each entry: jumpWords"]
    Q6 --> Q7{"any entry fails?"}
    Q7 -->|"yes"| Q5
    Q7 -->|"no"| Q8["OK: per entry its words, its server, the token --, all joined by single spaces"]
```

`-e none` (no escape character) came with the service tunnels, which send a stream of bytes through a jump. For a command it changes nothing; the rest of the prefix is the text it always was.

## src/kinds/engines/tunnel.js

The engine of the service tunnels: a service target reached through ssh servers. Each connection to the service is one ssh child that asks for a plain byte stream (`-W`) over a shared connection (an OpenSSH ControlMaster) to the first server, through the jumps of the route when it has some. It checks a route (`checkTunnel`), builds the exact arguments of one stream (`isolationArgs`, `streamArgs`, with the fixed name `TUNNEL_DESTINATION`), runs one stream (`openStream`, with its stderr kept up to `STDERR_CAP`, 4096 bytes), gives a loopback port to the kinds whose client is a program (`openListener`, at most `MAX_LISTENER_CONNECTIONS`, 16, at once), and keeps the shared connections of one run (`sharedMasters`, at most `MAX_JUMP_CONNECTIONS`, 8, connections with jumps at once over each, and at most `MAX_TARGET_JUMP_CONNECTIONS`, 6, of them for one target). The same route can instead run a client on its last server, for a kind with `tunnelRuns`: `runArgs` builds the arguments of one such run, with only the words of the kind on the command line, and the `runner` of `sharedMasters` runs it with `runClient` of `src/kinds/engines/command.js`, the agent's text on standard input, and counts it toward the same two limits. `ranOver` keeps the text of an ssh that failed on the route away from the kind: the result then has `RUN_FAILED` as its stderr. The inventory, the open order, the health check and the kinds use it; this file decides nothing about targets.

### checkTunnel

This diagram shows the checks on the `tunnel` field of a service target. Every refusal is an InventoryError that starts with the place of the target.

```mermaid
flowchart TD
    T1["checkTunnel of value and where"] --> T2{"an object?"}
    T2 -->|"no"| E1["ERROR: tunnel: must be an object with host and optional jumps"]
    T2 -->|"yes"| T3{"only the keys host and jumps?"}
    T3 -->|"no"| E2["ERROR: tunnel: unknown key"]
    T3 -->|"yes"| T4{"host passes checkHost?"}
    T4 -->|"no"| E3["ERROR: tunnel.host: must match HOST_RE"]
    T4 -->|"yes"| T5{"jumps missing, or a list of 0 to MAX_JUMPS?"}
    T5 -->|"no"| E4["ERROR: tunnel.jumps: must be a list of 0 to 5 ssh commands"]
    T5 -->|"yes"| T6{"each jump: a string that is not blank?"}
    T6 -->|"no"| E5["ERROR: tunnel.jumps N: must be an ssh command"]
    T6 -->|"yes"| T7{"contains a tilde?"}
    T7 -->|"yes"| E6["ERROR: tunnel.jumps N: the tilde is not allowed"]
    T7 -->|"no"| T8{"tokenizeSshCommand and parseJump pass?"}
    T8 -->|"no"| E7["ERROR: tunnel.jumps N: their message"]
    T8 -->|"yes"| T9["OK: host, and jumps as a list, each with its words joined by single spaces, empty when none"]
```

### streamArgs, isolationArgs and checkTo

This diagram shows the arguments of one stream ssh. The nested command is read by the shell of each server on the way, so every word in it must be plain: the jump words passed the tokenizer, which keeps only letters, digits and `_ @ % + = : , . / -`, and the address passed checkTo, which allows no bracket with jumps. The first server is never named: the shared connection answers for the name ksproxy-tunnel.

```mermaid
flowchart TD
    S1["streamArgs of socket, jumps and to"] --> S2{"jumps a list of 0 to 5?"}
    S2 -->|"no"| E1["ERROR: jumps must be a list of 0 to 5 ssh commands"]
    S2 -->|"yes"| C1{"checkTo: to is a string, either a bracketed address that net.isIPv6 accepts and then a colon and a port, or HOST colon PORT with a colon that is not first, HOST of at most 253 bytes, each label of 1 to 63 letters, digits, underscore and dash, starting and ending with a letter or digit, so a name or an IPv4 address?"}
    C1 -->|"no"| E2["ERROR: the service address must be host:port or IPv6 in brackets with a port, the value never in the text"]
    C1 -->|"yes"| C2{"port of 1 to 5 digits, no leading zero, at most 65535?"}
    C2 -->|"no"| E2
    C2 -->|"yes"| C3{"IPv6 and jumps?"}
    C3 -->|"yes"| E3["ERROR: an IPv6 service address cannot be used with jumps"]
    C3 -->|"no"| S3["isolationArgs of socket: -F /dev/null, ControlPath=SOCKET, ControlMaster=no,<br/>HostName=ksproxy.invalid, ProxyCommand=/usr/bin/false, BatchMode=yes,<br/>UserKnownHostsFile=/dev/null, IdentityAgent=none, IdentitiesOnly=yes, IdentityFile=/dev/null, no pubkey, password or keyboard-interactive auth"]
    S3 --> S4{"no jumps?"}
    S4 -->|"yes"| S5["OK: the isolation options, -W TO, the token --, ksproxy-tunnel"]
    S4 -->|"no"| S6["each jump: jumpWords, which may throw"]
    S6 --> S7["every jump but the last: its words, its server, the token --<br/>the last: its words, -W TO, its server, nothing after it"]
    S7 --> S8["OK: the isolation options, -T -e none, the token --, ksproxy-tunnel, and those words joined by single spaces as one argument"]
```

### runArgs, quieted and proxied

This diagram shows the arguments of one ssh that runs a client on the last server of a route. Every word comes from the kind or the inventory, never from the agent, whose text goes on standard input only. Each shell on the way reads the command, so every word must be plain; the texts of the errors never hold a word. `quieted` gives every ssh of a run, its own and each nested one, `-o LogLevel=ERROR` right after `BatchMode=yes`: what ssh notes below ERROR, such as a host key added to a known hosts file (a jump may set `StrictHostKeyChecking=no`) or the banner of a server, can name a server of the route and would reach the agent with the stderr of the client, even when the run works. ssh keeps the first value given for an option, so a `LogLevel` in the owner's jump, which comes after it, does not count. Errors still print, and ssh still ends with code 255, so the trial keeps its reason. `quieted` throws for words without `BatchMode=yes`, so the option never lands in another place. A jump that uses `-J` or `ProxyJump` is refused (`proxied`): ssh then starts one more ssh of its own, which gets no `LogLevel`, so what that one notes could name its server. The text never repeats the jump, and the refusal comes before any process starts, so a trial makes the target SKIPPED with it. Service streams and ssh targets still take `-J` and `ProxyJump`.

```mermaid
flowchart TD
    R1["runArgs of socket, jumps and words"] --> R2{"jumps a list of 0 to 5?"}
    R2 -->|"no"| E1["ERROR: jumps must be a list of 0 to 5 ssh commands"]
    R2 -->|"yes"| R3{"words a list of at least one?"}
    R3 -->|"no"| E2["ERROR: NO_WORDS, a command on a server needs at least one word,<br/>since without one ssh would start a login shell that reads the agent's text"]
    R3 -->|"yes"| R4{"each word a string of letters, digits and _ . / : @ % + = , - only, a leading dash allowed for the fixed flags of a kind?"}
    R4 -->|"no"| E3["ERROR: NOT_PLAIN, every word of a command on a server must be plain: letters, digits and _ . / : @ % + = , -"]
    R4 -->|"yes"| R5{"zshEqualsWord: a word that starts with =, or holds == or :=, which zsh rewrites?"}
    R5 -->|"yes"| E4["ERROR: ZSH_WORD, a word of a command on a server may not start with = or contain == or :="]
    R5 -->|"no"| R6["the head: quieted of isolationArgs of socket, -T -e none, the token --, ksproxy-tunnel"]
    R6 --> R7{"no jumps?"}
    R7 -->|"yes"| R8["OK: the head, then each word as an argument of its own"]
    R7 -->|"no"| P1{"proxied: a word of a jump that starts with -J, or ProxyJump in any letter case after -o, in the same word or the next, with or without =?"}
    P1 -->|"yes"| E5["ERROR: NO_PROXY_JUMP, a jump of a run cannot use -J or ProxyJump, list each server in jumps instead, the jump never in the text"]
    P1 -->|"no"| R9["each jump: jumpWords, which may throw, then quieted of its words, its server and the token --"]
    R9 --> R10["OK: the head, then those words and the words of the command after the last token --, joined by single spaces as one argument"]
    Q1["quieted of the words of one ssh"] --> Q3{"BatchMode=yes among them?"}
    Q3 -->|"no"| E6["ERROR: NO_BATCH_MODE, an ssh of a run has no BatchMode=yes to put LogLevel=ERROR after"]
    Q3 -->|"yes"| Q2["the same words with -o LogLevel=ERROR right after BatchMode=yes, before any option of the owner"]
```

### ranOver and RUN_FAILED

```mermaid
flowchart TD
    F1["ranOver of what runClient gave"] --> F2{"exit code 255, or stopped by its time limit or its signal?"}
    F2 -->|"neither"| F3["OK: the result as it is, and reason null"]
    F2 -->|"yes"| F8{"stopped by its time limit or its signal?"}
    F8 -->|"yes"| F9["reason null: ksproxy ended it, with code 255 or killed without a code,<br/>but ssh may have printed a server of the route before"]
    F8 -->|"no, code 255"| F4["ssh failed on the route, or the program on the server ended with code 255"]
    F4 --> F5["reason: the stderr trimmed, or ssh exited with code 255 when it is empty"]
    F9 --> F6["OK: the result with RUN_FAILED as its stderr, in both cases, and the reason"]
    F5 --> F6
    F6 --> F7["RUN_FAILED: the route to the server failed, or the program there ended with code 255.<br/>The text of an ssh on the route can name a server of it, so only the trial of start and doctor sees the reason"]
```

### openStream

This diagram shows one ssh child as a Duplex stream. The child runs in a process group of its own with the minimal environment, so the terminal's signals do not reach it and killGroup ends it with what it started.

```mermaid
flowchart TD
    O1["openStream of args and env"] --> O2["spawn sshBin with minimalEnv, pipes, a process group of its own"]
    O2 --> O3["emit connect when the child runs"]
    O2 --> W1{"a write: the child is gone, or its stdin takes the bytes?"}
    W1 -->|"yes"| W2["done, the bytes after a child that is gone are dropped"]
    W1 -->|"no"| W3["wait for drain, or for an error of stdin, or for the end of the child"]
    O2 --> F1["the end of the writing side: end the stdin of the child"]
    O2 --> R1["its stdout: read when the reader asks, pushed to the stream, paused while the reader is full, its end ends the reading side"]
    O2 --> R2["its stderr: always read, the first STDERR_CAP bytes kept"]
    O2 --> X1["the child closes"]
    X1 --> X2{"killed by the stream, or exit code 0?"}
    X2 -->|"no"| X3["stream.reason: the spawn error, else the kept stderr trimmed, else ssh exited with code N or ssh ended with signal S"]
    X2 -->|"yes"| X4["stream.reason stays null"]
    X3 --> X5["fulfil stream.exited with the reason"]
    X4 --> X5
    X5 --> X6{"the stream was being destroyed?"}
    X6 -->|"yes"| X7["finish that destroy now, so close comes after the child is gone"]
    X6 -->|"no"| X8{"a reason?"}
    X8 -->|"yes"| X9["destroy the stream with the reason as its error"]
    X8 -->|"no"| X10["wait for the user to end the stream"]
```

#### Destroying the stream and killGroup

```mermaid
flowchart TD
    D1["the stream is destroyed"] --> D2{"the child is gone already?"}
    D2 -->|"yes"| D3["done at once"]
    D2 -->|"no"| D4{"the output of the child ended already?"}
    D4 -->|"yes"| D5["it is ending by itself: close its input, then kill after EXIT_GRACE_MS, 1 s, if it is still there"]
    D4 -->|"no"| D6["its user went away: kill now"]
    D5 --> D7["a kill marks the child as killed by the stream, so it is no failure"]
    D6 --> D7
    D7 --> D8["finish when the child closes"]
    K1["killGroup of child"] --> K2["SIGKILL to the process group of the child"]
    K2 --> K3{"failed?"}
    K3 -->|"yes"| K4["nothing more: the child never started, or it is gone already"]
```

### openListener and join

This diagram shows the loopback port of a kind whose client is a program. The port stays bound while the target is open, so it is never free for another process while a client may still send a password to it. It is not written to any file.

```mermaid
flowchart TD
    L1["openListener of connect"] --> L2["a net server with allowHalfOpen on 127.0.0.1, port 0, the system chooses the port"]
    L2 --> L3["OK: host 127.0.0.1, the port, hold and close"]
    L2 -->|"the port cannot be bound"| L4["FAIL: the promise is rejected with that error"]
    A1["a connection is accepted"] --> A2{"the gate is held, close was not asked, and fewer than 16 connections are open?"}
    A2 -->|"no"| A3["close it at once"]
    A2 -->|"yes"| A4{"connect gives a stream without throwing?"}
    A4 -->|"no"| A3
    A4 -->|"yes"| J1["join the socket and the stream"]
    J1 --> J2["each side piped to the other, the end of each passed on, half close"]
    J1 --> J3["an error of the socket or of the stream destroys both, which kills the child"]
    J1 --> J4["the close of the socket destroys the stream, the close of the stream ends the socket and then destroys it"]
    J1 --> J5["the pair counts until both are closed"]
```

#### hold and close

```mermaid
flowchart TD
    H1["hold"] --> H2{"close was asked?"}
    H2 -->|"yes"| H3["a release that does nothing, the gate stays shut"]
    H2 -->|"no"| H4["one more hold, the gate is open while any hold is taken"]
    H4 --> H5["the release: only its first call counts, one hold less"]
    H5 --> H6["a connection belongs to the holds that were taken when it was accepted"]
    H6 --> H7["destroy the socket and stream of every connection whose last such hold this was"]
    H7 --> H8["each of them counts as ending, not as open, toward the limit of 16"]
    H8 --> H9{"no hold left and close is waiting?"}
    H9 -->|"yes"| H10["wake close"]
    C1["close, the same promise on every call"] --> C2{"a hold is taken?"}
    C2 -->|"yes"| C3["wait until the last hold is released"]
    C2 -->|"no"| C4["close the port"]
    C3 --> C4
    C4 --> C5["destroy every open socket and stream"]
    C5 --> C6["OK when the port is closed and every pair, open or ending, is closed, every child gone"]
```

### sharedMasters

This diagram shows the shared connections of one start, or of one project's run of doctor: one per first server. The errors that connect throws never name the route. The socket folder must exist, as for every ssh master; `closeStaleSockets` of the next start closes a socket that a killed run left.

```mermaid
flowchart TD
    M0["sharedMasters of env"] --> M1["socketFor of host"]
    M1 --> M2["masterSocket: socketPath of tnl and the first 8 hex characters of the sha256 of the host, which throws when the path is too long for ssh"]
    M2 --> M3{"another host has that socket?"}
    M3 -->|"yes"| E1["ERROR: the shared connections to both hosts would use the same socket"]
    M3 -->|"no"| M4["the entry of that host, made once"]
    O1["open of host"] --> O0{"closeAll was called?"}
    O0 -->|"yes"| O5["FAIL: ok false and the shared connections are closed, ssh does not run, for any host"]
    O0 -->|"no"| O2{"socketFor throws?"}
    O2 -->|"yes"| O3["FAIL: ok false and its message"]
    O2 -->|"no"| O4["openMaster once, the same promise on every later call, ok is kept,<br/>the pid it gave, or null, is kept for closeAll and left out of the result: ok, or ok false and the error"]
    N1["connector of host, jumps and to"] --> N2["the entry of the host, which throws for a path too long or a socket of another host, then streamArgs now, which may throw"]
    N2 --> N3["connect"]
    N3 --> N4{"the connection is open, and closeAll was not called, for any host?"}
    N4 -->|"no"| E2["ERROR: the shared connection is not open"]
    N4 -->|"yes"| N7{"jumps, and 6 streams with jumps of this connector are open?"}
    N7 -->|"yes"| E4["ERROR: at most 6 connections with jumps may be open at once for one target"]
    N7 -->|"no"| N5{"jumps, and 8 streams with jumps and runs are open over it?"}
    N5 -->|"yes"| E3["ERROR: at most 8 connections with jumps may be open at once over one shared connection"]
    N5 -->|"no"| N6["OK: openStream, counted for the connector and for the connection until it closes when it has jumps"]
```

#### runner

This diagram shows the runs of one target whose client runs on the last server of its route. A run counts toward the same limits as a stream with jumps, also without jumps: each run is one session on the first server, and the 8 keep under the 10 sessions that sshd allows by default on one connection. Every refusal is thrown before any process starts and never names the route.

```mermaid
flowchart TD
    U1["runner of host and jumps"] --> U2["the entry of the host, which throws for a path too long or a socket of another host"]
    U2 --> U3["run of words, and input, timeoutMs, maxBytes and signal"]
    U3 --> U4["runArgs of the socket, the jumps and the words, which may throw"]
    U4 --> U5{"the connection is open, and closeAll was not called, for any host?"}
    U5 -->|"no"| E1["ERROR: the shared connection is not open"]
    U5 -->|"yes"| U6{"6 runs of this runner are going?"}
    U6 -->|"yes"| E2["ERROR: at most 6 runs may be open at once for one target"]
    U6 -->|"no"| U7{"8 runs and streams with jumps are open over the connection?"}
    U7 -->|"yes"| E3["ERROR: at most 8 runs and connections with jumps may be open at once over one shared connection"]
    U7 -->|"no"| U8["counted for the runner and for the connection"]
    U8 --> U9["runClient: sshBin, the arguments, the env, the env of a stream ssh for the child,<br/>the input on standard input, timeoutMs, maxBytes and signal"]
    U9 --> U10["finally, also when runClient throws: one less for the runner and for the connection"]
    U9 --> U11["OK: ranOver of its result, the result and the reason"]
```

#### check, answers and closeAll

```mermaid
flowchart TD
    K1["check of host"] --> K2{"closeAll not asked, the host known, and its open gave ok?"}
    K2 -->|"no"| K3["false, and no ssh runs"]
    K2 -->|"yes"| K4["checkMaster"]
    K4 --> K5{"it passed, and closeAll was still not asked?"}
    K5 -->|"yes"| K6["true: master.ok is true again, so connect works. Nothing is opened"]
    K5 -->|"no"| K7["false: master.ok is false, so connect throws until a later check passes"]
    W1["answers of host"] --> W2{"closeAll not asked, the host known, and its open gave ok?"}
    W2 -->|"no"| W3["false, and no ssh runs"]
    W2 -->|"yes"| W4["what checkMaster gives. master.ok is left as it is, so one failed or slow check never stops the targets after it"]
    A1["closeAll"] --> A0["at once: remember that it was called, which stops every open, check and connect for every host, and mark every connection closed and not open, so that no connect works on any of them<br/>from now on, also one whose close has not come yet, and no check makes one open again"]
    A0 --> A2["one after another, each host whose open was tried"]
    A2 --> A3["wait for its open to end"]
    A3 --> A4["mark it not open again, then closeMaster with the pid its open gave, or null"]
```

## src/start.js

Runs `ksproxy start`: `start` sets up the session around the run drawn in Part 1 (diagrams 2a to 2d, 3, 5 and 8), with the helpers `bounded`, `emptyDirectory`, `fileSize`, `startFollower`, `ensureStateDir` for the state folder of the default or of a project, and `credentialVariables`, `withoutVariables` and `readSecrets` for the credentials. The call service of the brokered kinds (`startCallServer` of `src/broker.js`, with `answerCall` of `src/tools.js` as its handler) is drawn in 2d.2b, its closing in 3b. `logKind` gives the log label of a kind from its key (`kindByKey` of the key, then its label); every log line of a lifecycle event uses it. `chooseTargets`, `namesByKind`, `credentialVariables` and `withoutVariables` are exported for `startMany` in `src/start-many.js`, which runs the picker before any session opens and builds the env of its listener without any credential; `stopSignals` is exported for `src/doctor.js`. `trustCas` is exported for both: it trusts the extra CA files of a run through `applyExtraCas` of `src/trust.js` and turns a `TrustError` into a text (diagram 2a.1 and "trustCas" below), so `start`, `startMany` and `doctor` trust in one way, and each of them at most once. `withOutputLimit` adds the `maxOutputKiB` of the inventory entry to the record of each opened target that has one (diagram 2d.2): the session file carries it for `ksproxy mcp`, and the call service uses the record in memory. A raised limit prints no line in the terminal: no setting of a target has a WARN line of its own, and settings such as read-write are named only in the opening line that a kind writes.

The run walks `KINDS` and names no kind: what is particular to a kind sits in its object (the "The session" diagrams of `src/kinds/ssh/index.js`, `src/kinds/kubernetes/index.js` and `src/kinds/local/index.js`). The core keeps the skeleton: the stop checks, the empty-allow warning, the order of the lines, the guard that closes a target opened during a stop, the review service, the files, the follower and the health loop. `closeOne` closes one opened target through `closeTarget`: its kind's `close`, bounded by `limits[closeLimit]` and with the kind's `onCloseTimeout` past it; the time limits keep their names `sshCloseMs` and `kubeCloseMs`. `closeStaleSockets` lives in `src/kinds/ssh/master.js` and is no longer exported from here. Before it reaps its own leftovers, the run calls `reapDoctorFolders` of `src/doctor-folder.js` and prints its lines (diagram 2a.2): it prints nothing when no killed doctor left a folder.

Three steps of the run are functions of their own, so that `ksproxy doctor` (`src/doctor.js`) opens and closes a target with the very code of `start`: `prepareTargets` checks the socket paths of a selection (diagram 2a.3), `openTarget` opens one selected target and prints its lines (diagrams 2b and 2b, continued), and `closeTarget` closes one. `start` calls them where the same code stood before, with its own `lifecycle`, its `openGuarded` and an `onOpened` that adds the target to the opened list and keeps its secrets, so its lines, its audit entries and their order are as before.

```mermaid
flowchart TD
    N1["for each kind of KINDS, in list order"] --> N2["the selection: one list under the kind's key"]
    N2 --> N3["prepare when the kind has it, else nothing prepared"]
    N3 --> N4["open each selected target: openingMessage, open, then UP or WARN, then the notes"]
    N4 --> N5["record of each opened target, in opening order"]
    N5 --> N6["sessionFiles when the kind has it"]
    N7["reapStale when the kind has it, in reverse list order"] --> N1
    N6 --> N8["health: state, downMessage and backMessage of the kind"]
    N8 --> N9["cleanup: closeOne for every opened target whose kind has close or that has a tunnel, all at once, then the shared connections"]
```

### start: the frame around the run

```mermaid
flowchart TD
    S1["start of options, env, host"] --> S2["defaults: the checkbox picker on stdin and stderr, targetState, startFollower, startReviewServer, startCallServer,<br/>limits: health wait 6 s, ssh close 15 s, kube close 20 s, log size MAX_LOG_BYTES, follower tick 500 ms.<br/>verbose is true only when the option is exactly true"]
    S2 --> S3["register the signal, fatal and stream error handlers, diagram 3"]
    S3 --> S4["the run, diagrams 2a to 2d, followed by cleanup"]
    S4 --> S5{"what settles first?"}
    S5 -->|"the run"| S6["its exit code, or its error"]
    S5 -->|"a fatal error flow"| S7["1"]
    S6 --> S8["finally: cleanup, a no-op when done, then remove every handler"]
    S7 --> S8
    W1["write to stdout or stderr"] --> W2{"stream still alive?"}
    W2 -->|"no"| W3["dropped"]
    W2 -->|"yes"| W4{"the write throws?"}
    W4 -->|"yes"| W5["stream marked dead, requestStop with output closed"]
    W4 -->|"no"| W6["written"]
    R1["record and show a lifecycle entry"] --> R2["add ts"]
    R2 --> R3{"this run owns the state and the audit file is set?"}
    R3 -->|"yes"| R4["appendAudit, errors ignored"]
    R3 -->|"no"| R5["formatLogLine with logOptionsFor of the stream and verbose"]
    R4 --> R5
    R5 --> R6{"a line?"}
    R6 -->|"yes"| R7["write it: lifecycle lines on stderr, the READY line on stdout"]
    R6 -->|"no"| W3
```

### The hooks of startMany: stop, secretFiles, the extra CAs and ready

This diagram shows the hooks of `host` that `startMany` gives each `start` it runs. Without them, as for a start with one project and no `--listen`, the run is exactly as before; `main` gives such a start `host.extraCaFiles` alone.

```mermaid
flowchart TD
    H1["start of options, env, host"] --> H2{"host.stop given, a promise of a close reason?"}
    H2 -->|"yes"| H3["when it settles: requestStop with that reason, such as another project stopped,<br/>as a signal does with its own, the first reason is kept"]
    H2 -->|"no"| H4["only the signals, a fatal error or a closed output stop the run, as before"]
    H3 --> HC{"host.extraCasApplied is true?"}
    H4 --> HC
    HC -->|"yes, from startMany"| HD["trust nothing: host.extraCaResult is what startMany trusted for every project, diagram 2a.1,<br/>and the bundle of this project is written from it, diagram 2a.3"]
    HC -->|"no"| HE["trustCas of the extra CA files of the inventory and of host.extraCaFiles, diagram 2a.1"]
    HD --> H5["the secret files of the local targets: everySecretFile of the inventory and the other inventory files"]
    HE --> H5
    H5 --> H6{"host.secretFiles given?"}
    H6 -->|"yes"| H7["those files too, today the TLS key file of the listener, so no local target reaches it"]
    H6 -->|"no"| H8["no more"]
    H7 --> HF["then the path of each of host.extraCaFiles, none when not given"]
    H8 --> HF
    HF --> H9["the run, diagrams 2a to 2d"]
    H9 --> H10{"host.ready given, once the session file, the summary and READY are written and the follower and health loop run?"}
    H10 -->|"yes"| H11["host.ready, once: startMany starts its listener when every session it runs has called it"]
    H10 -->|"no"| H12["wait for a stop, as before"]
    H11 --> H12
```

`ksproxy check` cannot know the TLS key file of a running listener: it protects only the files that the inventory files name. It takes no `--extra-ca-file` either, so it protects the extra CA files of the inventory files only.

### trustCas

```mermaid
flowchart TD
    T1["trustCas of entries, the extra CA files of the inventories and of --extra-ca-file in order, and tlsModule, say, now"] --> T2["applyExtraCas of src/trust.js with the entries, tlsModule, say and now"]
    T2 -->|"gives null without any entry, or before, the system's CAs and the certificates"| T3["OK: result, what it gave"]
    T2 -->|"throws a TrustError"| T4["error: its text, such as extra CA file PATH: cannot be read"]
    T2 -->|"throws any other error"| T5["rethrown: the caller rejects with it"]
    C1["the callers"] --> C2["start, diagram 2a.1: say prints [trust] LINE on stderr, LINE cleaned by sanitizeForTerminal,<br/>now is the clock, an error is printed, exit 1"]
    C1 --> C3["startMany: the same lines, cleaned the same way, once for all its projects, without a prefix,<br/>an error is refused, see src/start-many.js"]
    C1 --> C4["doctor: say keeps the lines for one line extra CAs, OK or FAIL, see src/doctor.js"]
```

Each caller calls it at most once per run, before any target opens, and a `start` that `startMany` runs does not call it at all: `trustExtraCas` refuses a second call of the same `setDefaultCACertificates`, and the tests prove that none of the three makes one.

### The project of a run

This diagram shows what the project changes in a run. Every path of the run comes from the env through `src/paths.js`, so for a project NAME the session, socket, logs and run folders are those under root/p/NAME, and the inventory is projects/NAME.json.

```mermaid
flowchart TD
    P1["the run, after the handlers are added"] --> P2["projectOf of env, its first step"]
    P2 -->|"a value that breaks the project rule"| P3["ERROR: PROJECT_RULE, the run rejects before any file is read or written,<br/>cleanup has nothing to remove, every handler is removed, start rejects"]
    P2 -->|"null for the default, else NAME"| P4["loadInventory of inventoryPath, with initCommand of env for the message of a missing file"]
    P4 --> E1["ensureStateDir, once a target is selected"]
    E1 --> E2{"a project?"}
    E2 -->|"no"| E3["ensureDir of the root, the state folder of the default"]
    E2 -->|"yes"| E4["ensureDir of the root, of root/p, then of root/p/NAME:<br/>each folder on the way gets mode 0700, also one that someone else made, as ensureDir sets the mode of its last folder only"]
    E3 --> J1{"a project, when the session is written?"}
    E4 --> J1
    J1 -->|"no"| J2["session.json and the session_start entry carry no project field,<br/>mcpConfig with project null: mcp.json and the claude mcp add line end with mcp, as before projects"]
    J1 -->|"yes"| J3["session.json and the session_start entry carry project NAME after version and event,<br/>mcpConfig with NAME: mcp.json and the claude mcp add line end with mcp --project NAME"]
    J2 --> J4["the claude mcp add line is the command and args of that config, joined by spaces.<br/>AGENT.md from agentMdText of the session: its title names the project when the session has one"]
    J3 --> J4
```

### Several sessions at once

This diagram shows which folders a start creates, cleans and removes, so that the default and any number of projects run side by side from one root state folder.

```mermaid
flowchart TD
    K1["one root state folder, shared by the default and every project"] --> K2{"whose start?"}
    K2 -->|"the default"| K3["its own folders: root/session, root/s, root/logs and root/run"]
    K2 -->|"project NAME"| K4["its own folders: session, s, logs and run under root/p/NAME"]
    K3 --> K5{"its own session is live?"}
    K4 --> K5
    K5 -->|"yes"| K6["refused: a session is already running (pid N), nothing is touched, exit 1"]
    K5 -->|"no"| K7["cleans its own folders only: session.json, then in reverse list order its run folder,<br/>the proxies by the pid files in its s and the stale sockets in its s, then it empties its s"]
    K7 --> K8["creates with mode 0700: the state folder, see ensureStateDir, then s, session and logs.<br/>Moves old logs into its logs, empties its session folder, rotates its audit.log"]
    K8 --> K9["its own sockets, ssh masters, cluster proxies, review and call services, log and working folders in run"]
    K9 --> K10["at stop it removes its session.json and empties its s, nothing else"]
    K10 --> K11["never touched by it: the folders of another project, for a project the root's own session, s, run and logs,<br/>for the default anything under root/p"]
    K12["a cluster whose proxyPort or tunnel.localPort another inventory file or another live session names"] --> K13["SKIPPED before it opens, with port N is also used by WHERE, in every start that sees it, so two projects never share a proxy, the other targets open"]
```

### The credentials: credentialVariables, withoutVariables and readSecrets

This diagram shows how the credentials are read once and kept out of every environment the run hands on.

```mermaid
flowchart TD
    V1["credentialVariables of the inventory"] --> V2["the keyEnv of each reviewer that has one"]
    V2 --> V3["for each kind in list order that has secrets: the env names of secrets of every inventory entry, selected or not"]
    V3 --> V4["held: each name with its value, read once from the environment of start"]
    V4 --> W1["withoutVariables of env and the names"]
    W1 --> W2{"no names?"}
    W2 -->|"yes"| W3["the environment as it is"]
    W2 -->|"no"| W4["a copy without those variables, the run uses it from here on"]
    S1["readSecrets of kind, target, held, after the OPENING line"] --> S2{"the kind has secrets?"}
    S2 -->|"no"| S3["OK: no secrets"]
    S2 -->|"yes"| S4{"each env name: its held value is set and not empty?"}
    S4 -->|"no"| S5["ERROR: VAR is not set"]
    S4 -->|"yes"| S6{"each file: it can be read?"}
    S6 -->|"no"| S7["ERROR: PATH cannot be read, the error itself is not shown"]
    S6 -->|"yes"| S8{"empty once one trailing newline is dropped?"}
    S8 -->|"yes"| S9["ERROR: PATH is empty"]
    S8 -->|"no"| S10["OK: each name and each path with its value, and short: each of them whose value has fewer than 8 characters,<br/>isShort, a name in users of secrets left out, as it holds only a user name. Then shortFormSources"]
    S10 --> S11["kept by kind and name when the target opens, given to open, probe and perform of that target only.<br/>held is cleared once every target is opened"]
```

```mermaid
flowchart TD
    F1["shortFormSources of kind, target, secrets and the sources to skip: users and the short ones"] --> F2{"the kind has hiddenForms?"}
    F2 -->|"no"| F3["none"]
    F2 -->|"yes"| F4["the forms of hiddenForms of the target and the secrets that are not empty and have fewer than 8 characters"]
    F4 --> F5{"any?"}
    F5 -->|"no"| F3
    F5 -->|"yes"| F6["each source not skipped: hiddenForms again with its value replaced by STAND_IN, 8 control characters"]
    F6 --> F7{"a short form is gone from that answer?"}
    F7 -->|"yes"| F8["that source is in shortForms: the form came from it"]
    F7 -->|"no"| F9["not named"]
    F4 -->|"hiddenForms throws, here or in F6"| F3
```

The reviewer keys are taken from `held` as well, so the keys reach only the review service and the secrets only their own target.

The lifecycle events `start` records, each with the status the log prints:

| Event | Printed as | Written when |
| --- | --- | --- |
| `target_opening` | OPENING | a target is about to be opened |
| `target_up` | UP | the target opened, or the folder passed its checks |
| `target_skipped` | SKIPPED | a secret of the target is missing (`VAR is not set`, `PATH cannot be read`, `PATH is empty`), or the target could not be opened, with the error |
| `target_warn` | WARN | an empty allowlist, a cluster that did not answer, secret-looking names, review turned off, calls turned off (`calls are off: could not start the call service`), or a secret shorter than 8 characters (`VAR holds a secret shorter than 8 characters: hiding it in output can give it away`, or the path of the file in place of VAR), or a form of a secret shorter than 8 characters (`VAR holds a secret with a part shorter than 8 characters: hiding it in output can give it away`, for a source whose own value is long enough); the value and its length are never shown |
| `target_review` | REVIEW | a target is reviewed, with the reviewer and the levels it accepts |
| `session_start` | READY | session.json is written, the line goes to stdout |
| `session_closing` | CLOSING | a stop was requested, with the reason |
| `session_end` | CLOSED | clean-up is done, with the call counts |
| `target_down` | DOWN | the health check finds a target that was up now down |
| `target_recovered` | UP | the health check finds a target that was down up again |

### Counting calls from the follower

```mermaid
flowchart TD
    E1["the follower delivers an entry"] --> E2{"event list?"}
    E2 -->|"yes"| E3["print on stdout"]
    E2 -->|"no"| E4{"event set and not call?"}
    E4 -->|"yes"| E5["ignored: lifecycle lines are printed when recorded,<br/>and a call_start is neither printed nor counted, the line of the call follows when it ends"]
    E4 -->|"no"| E6{"decision refused?"}
    E6 -->|"yes"| E7["denied plus 1"]
    E6 -->|"no"| E8{"spawnError set, timedOut, or exitCode not 0?"}
    E8 -->|"yes"| E9["failed plus 1"]
    E8 -->|"no"| E10["ok plus 1"]
    E7 --> E3
    E9 --> E3
    E10 --> E3
    A1["announceClosing"] --> A2{"CLOSING already shown?"}
    A2 -->|"no"| A3["record and show session_closing with the close reason"]
    A2 -->|"yes"| A4["nothing"]
    B1["announceClosed"] --> B2{"CLOSING shown and CLOSED not yet?"}
    B2 -->|"yes"| B3["record and show session_end: N calls, ok, failed, denied"]
    B2 -->|"no"| A4
```

### chooseTargets

```mermaid
flowchart TD
    C1["chooseTargets of inventory, options"] --> C2{"--all?"}
    C2 -->|"yes"| C3["OK: every target of every kind, under each kind's key"]
    C2 -->|"no"| C4{"namesByKind of the options gives names for some kind: a kind flag, or named from startMany or doctor?"}
    C4 -->|"yes"| C5["pickByName for each kind in list order, with its cliName as the label: its flag, or the key of a kind without one"]
    C5 --> C6{"a name not in the inventory for that kind?"}
    C6 -->|"yes"| C7["ERROR: unknown LABEL target NAME, with the known LABEL targets or none, the first such kind wins"]
    C6 -->|"no"| C8["OK: the named targets, in inventory order"]
    C4 -->|"no"| C9{"stdin is a terminal?"}
    C9 -->|"no"| C10["ERROR: no targets selected: use FLAGS or --all when not running in a terminal, FLAGS the flag of each kind of flaggedKinds<br/>in list order that is not brokered or has a target in the inventory, joined by commas, a kind without a flag named by none"]
    C9 -->|"yes"| C11["kinds that have at least one target, in list order,<br/>each item: the key as key and label, the hint N and the kind's countNoun"]
    C11 --> C12{"how many such kinds?"}
    C12 -->|"none"| C20
    C12 -->|"more than one"| C13["picker: Which kinds of proxy?"]
    C13 --> C14{"cancelled?"}
    C14 -->|"yes"| C15["NOTHING: OK, an empty selection of every kind"]
    C14 -->|"no"| C16["next chosen kind"]
    C12 -->|"one, chosen without asking"| C16
    C16 --> C17["picker: Which KEY targets? Each item is the name with the hint of the kind:<br/>the host, kubeconfig or folder, then a dash and the description when there is one"]
    C17 --> C18{"cancelled?"}
    C18 -->|"yes"| C15
    C18 -->|"no"| C19{"more kinds?"}
    C19 -->|"yes"| C16
    C19 -->|"no"| C20["OK: the picked targets of each kind"]
```

### namesByKind, stopSignals and sayAbout

`namesByKind` reads the target names of the options by kind key, so that no step after the command line needs a flag: `startMany` hands the picks of each project to its `start`, and `doctor` its target names, as `named`, which reaches a kind without a flag too. `stopSignals` gives each `open` its `ctx.signal`, one signal per target so that no signal gathers the listeners of many targets; `requestStop` fires them. `sayAbout` gives each `open` its `ctx.say`.

```mermaid
flowchart TD
    N1["namesByKind of the options"] --> N2{"named given, by kind key?"}
    N2 -->|"yes"| N3["for each kind in list order: named under its key"]
    N2 -->|"no"| N4{"the kind has a flag?"}
    N4 -->|"yes"| N5["the list under its flag, as parseStartArgs gives it"]
    N4 -->|"no"| N6["nothing: a kind without a flag is named only through named"]
    N3 --> N7["each value, or null when none, by kind key"]
    N5 --> N7
    N6 --> N7
    G1["stopSignals"] --> G2["signal: a new AbortController for one target, kept, its signal given.<br/>Already aborted when fire was called before"]
    G1 --> G3["fire: remembers that it fired and aborts every controller kept"]
    G3 --> G4["start calls it in requestStop, doctor in its own requestStop, each at the first stop only"]
    A1["sayAbout of kind and target, given to open as say"] --> A2["say of a text: formatSaidLine of now, the label of the kind, the name of the target and the text"]
    A2 --> A3["written to stderr with a newline through write, so a dead stream drops it, never recorded in the audit log, never clipped"]
    A3 --> A4["the kind may keep say and call it later, after open, for this target"]
```

### openTarget

This diagram shows how one selected target is opened, for `start` and for `ksproxy doctor`, up to the `open` of its kind. The caller gives `held`, the used `ports`, the `context` of `open` without the secrets, `lifecycle` that prints one entry, `open`, `onOpened`, optionally `onSecrets`, and `tunnel` for a target with a route: `{ route, masters, stepMs }`.

```mermaid
flowchart TD
    O1["openTarget of kind, target and the caller's parts"] --> O2{"allow is a list and empty?"}
    O2 -->|"yes"| O3["lifecycle: target_warn EMPTY_ALLOW"]
    O2 -->|"no"| O4["lifecycle: a target_warn for each warning of ruleWarnings of the kind, else of allowWarnings"]
    O3 --> O4
    O4 --> O5["lifecycle: target_opening with openingMessage of the target and the context, and for a route a comma and routeText of it"]
    O5 --> O5a{"a route, a kind without tunnelRuns, and tunnelChecksCertificate of the kind does not give true for the target?"}
    O5a -->|"yes"| O5b["lifecycle: target_warn NO_CERTIFICATE_WHY, one line"]
    O5a -->|"no"| O6
    O5b --> O6{"portProblem gives a text?"}
    O6 -->|"yes"| O7["lifecycle: target_skipped with it, gives skipped and the text"]
    O6 -->|"no"| O8{"readSecrets gives an error?"}
    O8 -->|"yes"| O9["lifecycle: target_skipped with it, gives skipped and the text"]
    O8 -->|"no"| O8a["onSecrets of the secrets: doctor hides them from here on"]
    O8a --> O8b{"a route?"}
    O8b -->|"no"| O10["open, next diagram"]
    O8b -->|"yes"| O8c["openTunnel of the kind, the target, the secrets, the route parts, the env, the signal and the extraCaBundle of the context"]
    O8c -->|"late"| O8d["gives late"]
    O8c -->|"skipped"| O8f{"a wayOut with it?"}
    O8f -->|"yes"| O8g["say of the context with the way out: the ctx.say of open, a line of its own"]
    O8f -->|"no"| O8e["lifecycle: target_skipped with its text, gives skipped, and firstServer when a first server failed"]
    O8g --> O8e
    O8c -->|"the tunnel"| O10
```

```mermaid
flowchart TD
    O10["open of the caller with the call: kind.open of the target and the context with the secrets,<br/>and the tunnel as ctx.tunnel when there is one, and the secrets, always awaited"] --> O10a["the listener's gate of the tunnel is held while it runs, released after"]
    O10a --> O11{"the result?"}
    O10a -->|"it throws"| O10b["the tunnel closed, then the error thrown again"]
    O11 -->|"late: the caller closed a target opened during a stop"| O12["the tunnel closed, gives late"]
    O11 -->|"not ok"| O13["the tunnel closed, lifecycle: target_skipped with its error, gives skipped and the error"]
    O11 -->|"ok"| O14["the opened entry: kind key, target and the extras of open,<br/>with the tunnel by withTunnel, to onOpened with the secrets"]
    O14 --> O15{"a warn from open?"}
    O15 -->|"no"| O16["lifecycle: target_up, without a message"]
    O15 -->|"yes"| O17["lifecycle: target_warn with it"]
    O16 --> O18["lifecycle: a target_warn for each note, for each name in short with SHORT_SECRET_WHY, for each name in shortForms with SHORT_FORM_WHY"]
    O17 --> O18
    O18 --> O19["gives the opened entry and its secrets"]
```

In `start`, `open` is `openGuarded` with `closeOne` for a kind that has `close`, `onOpened` adds the entry to the opened list and keeps the secrets by kind and name, and `lifecycle` records the entry in the audit log and prints it; a late result leaves the kind. Every entry carries the kind's label and the target's name. The context that the caller gives holds `signal` and `say` for the target (see namesByKind, stopSignals and sayAbout), and `extraCaBundle`, the path of the bundle of the extra CAs or null, which only the `postgres` and `mysql` kinds read; every other kind's `openingMessage` takes the target alone and leaves the context. The opened entry, with the extras of `open`, goes on to `close`, `record`, `sessionFiles`, `probe`, `downMessage` and `perform`; the core never writes it to a file. Its `tunnel` is not enumerable, so no spread and no JSON of the entry carries it, and it is set after the extras, so no `open` can replace it.

### prepareTargets, openGuarded, closeOne and closeTarget

```mermaid
flowchart TD
    P1["prepareTargets of selection and env"] --> P2["prepare of each kind in list order that has it, with the selected targets of that kind and env, else an empty map"]
    P2 --> P3{"a selected target has a review?"}
    P3 -->|"yes"| P4["reviewSocketPath of env"]
    P3 -->|"no"| P5{"a target of a brokered kind selected?"}
    P4 --> P5
    P5 -->|"yes"| P6["callSocketPath of env"]
    P5 -->|"no"| P7["OK: the prepared data by kind key and target name"]
    P6 --> P7
    P2 -->|"a path over its limit throws, in prepare or in either socket path"| P8["THROW: the error, start prints its message and gives 1"]
    G1["openGuarded of open and, when the kind has close, a close function"] --> G2["remember the attempt as pending"]
    G2 --> G3["open, always awaited"]
    G3 --> G4{"a close function, ok, but stopping by now?"}
    G4 -->|"yes"| G5["closeOne of the opened target built from the extras, result: not ok, late"]
    G4 -->|"no"| G6["the open result"]
    G5 --> G7["pending cleared"]
    G6 --> G7
    C1["closeOne of a kind and an opened target: closeTarget with the env and the limits of the run, see The service tunnels"]
```

### The service tunnels: the routes and the first servers

A service target with a route (`tunnel` in the inventory, kept beside the target by `src/inventory.js`), or a target whose kind has `tunnelRuns` and whose client runs on the last server of its route, is opened through a shared connection to its first server (`sharedMasters` of `src/kinds/engines/tunnel.js`). `start` makes one `sharedMasters` of its env without credentials once the selection is known. `doctor` makes one per project with the env of its temporary folder, which opens the first servers, and one more with the env without credentials (the state folder of `start`), only to check the socket paths that `start` will use: that one opens nothing. `routesOf` gives the route of each selected target that has one, by `KIND:NAME`, in the order `start` opens the targets (`tunnelRoute` of the inventory that `loadInventory` gave, never a copy). `checkRouteSockets` checks the socket of every first server after `prepareTargets` and before anything opens: a path over its limit, or two hosts on one socket, is printed and `start` gives 1 (`doctor`: FAIL sockets). `routeText` is what the OPENING line adds, and `tunnelGoneText` the core's own DOWN text.

```mermaid
flowchart TD
    R1["routesOf of the inventory and the selection"] --> R2["for each kind in list order, each selected target: tunnelRoute, kept when not null"]
    K1["checkRouteSockets of the routes and masters"] --> K2["socketFor of each first server: throws the error of socketPath, or of two hosts on one socket"]
    F1["the loop of start or doctor reaches a target"] --> F2{"it has a route, and the first servers were not opened yet?"}
    F2 -->|"yes"| F3["openFirstServers of all the routes, masters and stopped"]
    F2 -->|"no"| F6["openTarget, with the tunnel parts route, masters and stepMs for a target with a route"]
    F3 --> F4["for each distinct first server, in the order of the routes: a stop asked? then return, else masters.open, awaited, one at a time"]
    F4 --> F5{"a stop was asked?"}
    F5 -->|"yes"| F7["leave the loop: cleanup closes every shared connection after its open ended"]
    F5 -->|"no"| F6
    T1["routeText of a route"] --> T2{"jumps?"}
    T2 -->|"none"| T3["through HOST"]
    T2 -->|"one"| T4["through HOST, then 1 jump"]
    T2 -->|"more"| T5["through HOST, then N jumps"]
    G1["tunnelGoneText of HOST"] --> G2["the shared connection to HOST does not answer: run ksproxy start again if it stays down"]
```

A first server that fails keeps its result in `masters`, `{ ok: false, error }` with `ssh exited with code N` as for an ssh target, and `openTunnel` skips each target behind it with that text. `NO_CERTIFICATE_WHY`, the one WARN of a tunnelled target whose kind has no `tunnelChecksCertificate` or whose hook does not give true, reads `the servers on the route can read and change the traffic: this target does not check the certificate of the service`; TLS is never required. A kind with `tunnelRuns` never gets it: its client runs on the last server, so there is no service and no certificate, and the servers on its route are trusted as the jumps of an ssh target are.

### openTunnel, addressOf and withTunnel

This diagram shows the tunnel of one target, before its kind's `open`: a service behind the route (`streamTunnel`), or a client on the last server of the route for a kind with `tunnelRuns` (`runTunnel`). `TUNNEL_STEP_MS` is 10 seconds; `host.limits.tunnelStepMs` replaces it in tests, and `listen` replaces `openListener` in one test.

```mermaid
flowchart TD
    U1["openTunnel of kind, target, secrets, route, masters, env, signal, stepMs, listen, extraCaBundle, null when not given"] --> U2{"masters.open of the first server: ok?"}
    U2 -->|"no"| U3["skipped: its error, firstServer: the host"]
    U2 -->|"yes"| U4["the control: host, down and closed false, check through masters.check of the host"]
    U4 --> U5{"tunnelRuns of the kind is true?"}
    U5 -->|"yes"| U6["runTunnel of masters.runner of the route, and watch, below"]
    U5 -->|"no"| U7["streamTunnel of the kind, the target, the secrets, the route, masters, listen, the control and watch, below"]
    U7 -->|"skipped"| U8["skipped: its text, nothing kept"]
    U6 --> U9["the hold of the control: the hold of the tunnel. Its close: closed and down set first, then the end of the tunnel"]
    U7 -->|"the tunnel"| U9
    U9 --> U10["the tunnel, frozen, its control kept with keepTunnel"]
    U10 --> U11["watch.seen set: the errors and the reasons that the trial sees while it runs"]
    U11 --> U15["trialOf, gate held: the kind, the entry of kind and target withTunnel, env, secrets and extraCaBundle,<br/>stepMs for the first server and each jump and one step more, the signal. After it, see below"]
```

#### streamTunnel

```mermaid
flowchart TD
    S1["streamTunnel of kind, target, secrets, route, masters, listen, control and watch"] --> S2{"addressOf: tunnelTo of the kind with the target and the secrets"}
    S2 -->|"a text"| S3{"masters.connector of the route and the address throws?"}
    S2 -->|"an object with an error text: the kind refuses"| S4["skipped: that text"]
    S2 -->|"it throws, or another shape"| S5["skipped: ADDRESS_FAILED, the address of the service could not be found, never the message"]
    S3 -->|"yes"| S6["skipped: its message, which never holds the address"]
    S3 -->|"no"| S7["connect: one stream of the connector, each with an error listener, kept while open,<br/>a throw of the connector, and the reason of each stream once its ssh is gone, seen by the trial while it runs"]
    S7 --> S8{"tunnelListener of the kind?"}
    S8 -->|"no"| S9["the tunnel: connect. A hold that does nothing.<br/>end: every stream still open destroyed, and waited for until its ssh is gone"]
    S8 -->|"yes"| S10{"listen of connect fails?"}
    S10 -->|"yes"| S11["skipped: the loopback port could not be opened: MESSAGE"]
    S10 -->|"no"| S12["the tunnel: host 127.0.0.1, port, hold. hold: the listener's hold, nothing while the control is down.<br/>end: the listener closed, which waits for its holds, then every stream as without a listener"]
```

#### runTunnel

```mermaid
flowchart TD
    R1["runTunnel of raw, the runner of the route, and watch"] --> R2["the tunnel: run. A hold that does nothing, and end"]
    R2 --> R3["run of words and options: input, timeoutMs, maxBytes, signal"]
    R3 --> R4["a stop of its own, and a signal that both it and the signal of the options fire"]
    R4 --> R5{"raw of the words, the options and that signal throws?"}
    R5 -->|"yes"| R6["the message seen by the trial while it runs, then THROWS it to the kind"]
    R5 -->|"no"| R7["the run kept while it goes, with the promise of its reason: null when raw rejects"]
    R7 --> R8["that promise seen by the trial while it runs"]
    R8 --> R9["OK: the result alone, never the reason, or the rejection of raw"]
    E1["end"] --> E2["the stop of every run still going fires"]
    E2 --> E3["waits until each one has ended"]
```

#### openTunnel, after the trial

```mermaid
flowchart TD
    U15["the trial ended, its gate released"] --> U16{"the signal fired?"}
    U16 -->|"yes"| U17["close, gives late"]
    U16 -->|"no, passed"| U18["gives the tunnel"]
    U16 -->|"no, failed"| U19a["routeFailure"]
    U19a --> U19d{"no reason, the signal has not fired, and answers of the masters<br/>for the first server, run once, is false?"}
    U19d -->|"yes"| U19e["the reason: the shared connection to HOST does not answer"]
    U19d -->|"no"| U19f["close"]
    U19e --> U19f
    U19f --> U19b{"the signal fired meanwhile?"}
    U19b -->|"yes"| U19c["gives late, nothing is said"]
    U19b -->|"no"| U19{"a reason?"}
    U19 -->|"yes"| U20["skipped: the route failed: oneLine of it, no way out"]
    U19 -->|"no"| U21{"the trial gave a wayOut?"}
    U21 -->|"yes"| U22["skipped: oneLine of the detail as it is, and the wayOut"]
    U21 -->|"no"| U24{"tunnelRuns of the kind is true?"}
    U24 -->|"yes"| U25["skipped: oneLine of the detail as it is, as an open on this machine says it: no service is reached through the route"]
    U24 -->|"no"| U23["skipped: the service did not answer through the tunnel: oneLine of the detail"]
```

The trial runs before `open`, so its entry has none of the extras of `open`: `extraCaBundle` in its context lets the `postgres` kind check TLS with the bundle of the extra CAs as `open` does; the `sqlite` kind, whose client reaches no service, does not use it. `withTunnel` sets `tunnel` on an entry as a property that is not enumerable. `close` of the control marks the tunnel closed and down, then ends it: for a service, it closes the listener (which waits for its holds), then destroys every stream still open and waits until each one's ssh is gone; for a client on a server, it stops every run still going and waits until each one has ended.

### trialOf, within, routeFailure and oneLine

```mermaid
flowchart TD
    T1["trialOf of kind, entry, the context, ms, stop"] --> T2{"the kind has a doctor hook?"}
    T2 -->|"no"| T3["passed: no check"]
    T2 -->|"yes"| T4["doctor of the entry and env, secrets, extraCaBundle, timeoutMs ms, a signal that fires at a stop and at the end"]
    T4 --> T5{"what comes first, within ms?"}
    T5 -->|"a stop, or the stop fired before"| T6["failed: stopped"]
    T5 -->|"ms passed"| T7["failed: the check did not finish within N seconds"]
    T5 -->|"a throw, or not a boolean ok and a text detail"| T8["failed: the check failed"]
    T5 -->|"ok and detail"| T9{"hasWayOut: wayOut is a text, and it and the detail are not empty once trimmed?"}
    T9 -->|"yes"| T9a["ok and detail as given, and the wayOut"]
    T9 -->|"no"| T9b["ok and detail as given, no wayOut"]
    T6 --> T10["finally: the signal fired"]
    T7 --> T10
    T8 --> T10
    T9a --> T10
    T9b --> T10
    W1["within of a promise, ms, fallback"] --> W2["the value of the promise, or the fallback once ms passed, the timer cleared"]
    F1["routeFailure of what the trial saw"] --> F2{"a connection or a run could not be made?"}
    F2 -->|"yes"| F3["the first error, such as the shared connection is not open"]
    F2 -->|"no"| F4["the reason of each stream and each run of the trial, each within TRIAL_EXIT_MS, 3 s, else null"]
    F4 --> F5["the first reason that is not null: its ssh ended with an error, else null"]
    L1["oneLine of a text"] --> L2["trimmed, each line break with the space around it as a semicolon and a space, clipped to REASON_MAX, 300"]
```

### closeTarget and the health of a tunnel

```mermaid
flowchart TD
    C1["closeTarget of kind, opened entry, env, limits"] --> C2{"the kind has close?"}
    C2 -->|"yes"| C3["bounded: close of the kind, at most limits under its closeLimit, else its closeMs"]
    C3 --> C4{"the limit passed?"}
    C4 -->|"yes"| C5["onCloseTimeout of the kind when it has one: SIGKILL of the cluster proxy"]
    C4 -->|"no"| C6
    C5 --> C6{"tunnelControl of the entry?"}
    C2 -->|"no"| C6
    C6 -->|"yes"| C7["bounded: close of the tunnel, at most limits.tunnelCloseMs, else TUNNEL_CLOSE_MS, 5 s"]
    C6 -->|"no"| C8["done"]
    C7 --> C8
    H1["stateNow of a health item"] --> H2{"the item has a tunnel?"}
    H2 -->|"yes"| H3["masters.check of its first server, on this round, then tunnelChecked of the control and its answer"]
    H3 --> H3a{"tunnelChecked: the control was closed, or the check failed?"}
    H3a -->|"yes"| H4["down: TUNNEL_GONE, the gate closed, the kind not asked"]
    H3a -->|"no"| H9["no longer down: the gate opens again, and the kind is asked. UP comes back only when its state is up too"]
    H9 --> H5
    H2 -->|"no"| H5{"the kind has probe?"}
    H5 -->|"no"| H6["targetState"]
    H5 -->|"yes"| H7["probe of the kind while holdTunnel holds the gate, released after"]
    H4 --> H8["downText: tunnelGoneText of the first server for TUNNEL_GONE, else downMessage of the kind"]
```

`cleanup` runs `closeOne` at once for every opened entry whose kind has `close` or that has a tunnel, then `closeAll` of the shared connections, one at a time after each open ended, then empties the socket folder. While the check of a shared connection fails, no connection of a stream kind can be made over it. A target is UP again only when a later check of the shared connection passes and the kind's own state is up: while the kind's state is down, the target stays DOWN and no new line is written. `tunnelChecked` sets `down` of the control from the check and gives it; once the control was closed (a stop, a late close) it stays down whatever a later check says. Nothing opens a shared connection again, so one that really dropped fails every later check, and its targets stay down until `start` is run again.

### bounded, emptyDirectory, closeStaleSockets, fileSize

```mermaid
flowchart TD
    B1["bounded of promise, ms, onTimeout"] --> B2{"settles before ms?"}
    B2 -->|"yes, either way"| B3["OK: resolve"]
    B2 -->|"no"| B4["call onTimeout, errors ignored"]
    B4 --> B3
    E1["emptyDirectory of dir and keep, start passes none for the session folder"] --> E2{"readable?"}
    E2 -->|"no"| E3["nothing"]
    E2 -->|"yes"| E4["remove each entry not in keep, recursively, errors ignored"]
    S1["closeStaleSockets: lives in src/kinds/ssh/master.js, drawn there"]
    Z1["fileSize of file"] --> Z2{"stat works?"}
    Z2 -->|"yes"| Z3["its size"]
    Z2 -->|"no"| Z4["0"]
```

### startFollower

`newSource` makes the read state of one file: its offset, the partial last line and a UTF-8 decoder that keeps a character split across two reads. The follower starts one at the first offset, and again at 0 after a truncation, a different inode or a rotation.

#### startFollower, setting up

This diagram shows where the follower starts reading and what stop does.

```mermaid
flowchart TD
    F1["startFollower of auditFile, onEntry, fromOffset, every followMs, 500 by default, and maxBytes, no limit by default"] --> F2{"the file exists?"}
    F2 -->|"yes"| F3["remember its inode, start at fromOffset"]
    F2 -->|"no"| F4["start at 0"]
    F3 --> P0["poll, on each tick with the limit maxBytes, errors swallowed.<br/>stop: clear the timer, poll once more with no limit, then read a last time and close every renamed file still held, whatever its age"]
    F4 --> P0
    P0 --> P0a["each poll first reads the rest of every renamed file still held open, and closes the ones past their 2 s"]
    P0a --> Z1["continues in: startFollower, one poll"]
```

#### startFollower, one poll

This diagram shows how one poll reads the new bytes of the file and hands over each entry.

```mermaid
flowchart TD
    Y0["comes from: startFollower, setting up, a tick"] --> P2{"stat works and it is a regular file?"}
    P2 -->|"no"| P2a["forget the offset, the partial line and the inode"]
    P2a --> P3["wait for the next tick"]
    P2 -->|"yes"| P4{"smaller than the offset, or a different inode?"}
    P4 -->|"yes"| P5["start over at 0, drop the partial line"]
    P4 -->|"no"| P6{"size equals the offset, and not over the limit?"}
    P5 --> P6
    P6 -->|"yes"| P3
    P6 -->|"no"| P7["open the file, read the new bytes, decode UTF-8 across reads"]
    P7 --> P8["split into lines, keep the last partial line"]
    P8 --> P9{"a line that is not blank and parses as JSON?"}
    P9 -->|"yes"| P10["onEntry, errors ignored"]
    P9 -->|"no"| P11["skipped"]
    P10 --> R0{"size over the limit?"}
    P11 --> R0
    R0 -->|"no"| P3
    R0 -->|"yes"| Z2["continues in: startFollower, rotation"]
```

#### startFollower, rotation

This diagram shows what the follower does when the file grew over the limit.

```mermaid
flowchart TD
    Y1["comes from: startFollower, one poll, the size is over the limit"] --> R1["rotateAudit: rename, then in afterRename read the rest of the open file from the old offset, so no entry is skipped"]
    R1 --> R1a{"rotateAudit renamed it and the callback ran?"}
    R1a -->|"no: not over the limit any more, or the rename failed"| R1b["nothing handed over, the opened file is closed, the next tick tries again"]
    R1b --> Z3["continues in: startFollower, one poll, wait for the next tick"]
    R1a -->|"yes"| R2["keep that file open as a renamed file for 2 s, so a late write is still read, even if pruning deleted it. If the final read threw, the file is closed instead and the new file still starts at 0"]
    R2 --> R3["start the new file from offset 0 with no inode, the next tick reads it, a reused inode number cannot matter"]
    R3 --> Z3
```

## src/start-many.js

Runs several projects in one `ksproxy start`, and the network listener that serves them (`ksproxy start --project shop,ops --all --listen HOST:PORT`). `startMany` checks everything before anything opens (`checkProjects`, `checkListen`, `chooseAll`), runs the `start` of `src/start.js` once per project in this process, each with a stand-in process from `wrapProcess` whose two `LineStream`s put `[NAME] ` before every line, starts the listener once every session is ready, and stops them together. `nameOf` gives the name of a project, `default` for null. Each pre-check is a function of its own, so that `ksproxy doctor` runs every one of them and reports each, where `startMany` stops at the first failure: `loadProject` (1), `runningSession` (2), `parseAddresses` (3), `readTls` (4), `listenerProblem` (5) and `tokenProblem` (6 and 7); `checkProjects` and `checkListen` call them in order and give the same results and texts as before. `servedEnvs` builds the env of each project for the listener, and `projectUrl` the URL the terminal prints. `RELAYED` lists the events of the real process that go to every session; `ANOTHER_STOPPED` and `NO_LISTENER` are the close reasons `startMany` gives; `LISTEN` is the prefix of its own lines; `DAY_MS` is the default time between two expiry warnings. With one project the prefix is empty, so its lines are as they were; `cli.js` runs a start with one project and no `--listen` without `startMany` at all. A CA is trusted by the whole process, so `startMany` trusts the extra CA files of every project and of `--extra-ca-file` once, right after `checkProjects` (`trustCas` of `src/start.js`), and every project's targets trust all of them: the one thing two projects of one `start` share. Each `start` then gets `host.extraCasApplied` and sets nothing itself.

### The pre-checks, in order

This diagram shows the checks that run before any session opens. The first failure is printed on stderr and `startMany` gives 1: no session folder, socket, listener or token is touched.

```mermaid
flowchart TD
    A1["startMany of plan, env without a project, host with the real process: now is host.now, else the clock,<br/>limits.warnMs is DAY_MS unless host.limits names it, pick is host.checkbox, else the checkbox picker"] --> A2["checkProjects, 1: loadProject of each project in order, loadInventory with its own initCommand"]
    A2 --> A3{"thrown?"}
    A3 -->|"an InventoryError: loadProject gives its message as the error"| X1["print its message, 1"]
    A3 -->|"another error, such as a project name that breaks the rule"| X2["rethrown: startMany rejects, runCli prints ksproxy: MESSAGE, 1"]
    A3 -->|"no"| A4{"checkProjects, 2: runningSession, liveSession of the session folder of a listed project, in order?"}
    A4 -->|"yes"| X3["print PREFIX a session is already running, pid N, the text of start, 1"]
    A4 -->|"no"| T1["trustCas of the extraCaFiles of every project in order, then plan.extraCaFiles, those of --extra-ca-file,<br/>each line cleaned by sanitizeForTerminal and printed once on stderr as [trust] LINE, without a prefix, with host.tlsModule and now"]
    T1 --> T2{"an error, the text of a TrustError?"}
    T2 -->|"yes"| X6["print it, such as extra CA file PATH: cannot be read, 1"]
    T2 -->|"no"| A5{"a --listen value?"}
    A5 -->|"no"| A6["no addresses and no TLS"]
    A5 -->|"yes"| A7["checkListen, 3 to 7, next diagram, with terminal: the real stdout isTTY is true"]
    A7 --> A8{"an error?"}
    A8 -->|"yes"| X4["print it, 1"]
    A8 -->|"no"| A9["the parsed addresses, and the TLS files in memory"]
    A6 --> A10["chooseAll, 8, see the selection"]
    A9 --> A10
    A10 --> A11{"an error?"}
    A11 -->|"yes"| X5["print it, 1"]
    A11 -->|"no"| A12["continues in: startMany, running the sessions"]
```

PREFIX is `[NAME] ` with several projects, `[default] ` for the default, and nothing with one project. The exact text of a live session: `[ops] a session is already running (pid N); stop it with Ctrl-C in its terminal`.

```mermaid
flowchart TD
    L1["checkListen of plan, env, now, terminal"] --> L2{"3, parseAddresses: each --listen value, parseListen with the interfaces of this machine, throws?"}
    L2 -->|"yes"| X1["ERROR: its message, such as --listen: HOST is not a loopback or private address of this machine"]
    L2 -->|"no"| L3{"4, readTls of the two file names: TLS files given?"}
    L3 -->|"no"| L6["tls null"]
    L3 -->|"yes"| L4{"the cert file, then the key file: readLimitedFile with pipes, see src/trust.js,<br/>so a process substitution such as a pass command works: can it be read?"}
    L4 -->|"no, a FileProblem: a folder, a named pipe or a device, at once, or over 4 MiB"| X6["ERROR: --tls-cert: cannot read FILE: is not a regular file, or: is larger than 4 MiB, --tls-key the same"]
    L4 -->|"no, another error"| X2["ERROR: --tls-cert: cannot read FILE, or --tls-key: cannot read FILE"]
    L4 -->|"yes"| L5["tls: both files as buffers, read once here and kept in memory"]
    L5 --> L10{"createSecureContext of the cert and the key throws?"}
    L10 -->|"yes: not PEM, or a key of another certificate"| X5["ERROR: --tls-cert and --tls-key cannot be used together: MESSAGE"]
    L10 -->|"no"| L7{"5, listenerProblem: liveListener of env, a live pid in listen.json?"}
    L6 --> L7
    L7 -->|"yes"| X3["ERROR: another ksproxy start is listening, pid N"]
    L7 -->|"no"| L11["tokenProblem: tokenState of env at now"]
    L11 --> L8{"6: no --new-token, and the state is unreadable?"}
    L8 -->|"yes"| X4["ERROR: cannot read FILE: start with --new-token to replace it"]
    L8 -->|"no"| L12{"7: a new token would be made, --new-token or a state that is not ok,<br/>and terminal is false: stdout is a file or a pipe?"}
    L12 -->|"yes"| X6["ERROR: a new token is shown only on a terminal: run this start once with its output on a terminal"]
    L12 -->|"no"| L9["OK: the addresses and tls"]
```

The exact text of check 5: `another ksproxy start is listening (pid N)`. Check 5 refuses before anything opens, also with `--new-token`, so the token of the running listener is never replaced from here. Check 4 makes the TLS context the servers will use, so a pair that cannot work together stops the start before any session opens. Check 7 keeps a new token out of a file: with `start ... --listen ... | tee start.log`, the token would be written into `start.log`, so such a start is refused before anything opens, whether the token is missing, revoked or expired, or `--new-token` asks for one.

### The selection: chooseAll

```mermaid
flowchart TD
    C1["chooseAll of projects, inventories, options, the real process, pick, label"] --> C2{"--all, or namesByKind of the options gives names for some kind, a kind flag given?"}
    C2 -->|"yes"| C3["OK: every start gets the options as given, kind flags are resolved by name in start as before"]
    C2 -->|"no"| C4{"several projects, and stdin is not a terminal?"}
    C4 -->|"yes"| X1["ERROR: several projects need --all when not running in a terminal"]
    C4 -->|"no"| C5["next project, in the order given"]
    C5 --> C6["chooseTargets of src/start.js with its inventory and the real process,<br/>through pick with the title after PREFIX, such as [shop] Which kinds of proxy?"]
    C6 --> C7{"an error? Only one project gets here without a terminal"}
    C7 -->|"yes"| X2["ERROR: its text, no targets selected: use FLAGS or --all when not running in a terminal"]
    C7 -->|"no"| C8["the names picked, by kind key, become named in the options of that project, which reaches a kind without a flag too"]
    C8 --> C9{"no name in any kind: cancelled or nothing chosen?"}
    C9 -->|"yes"| X3["ERROR: PREFIX nothing selected"]
    C9 -->|"no"| C10{"more projects?"}
    C10 -->|"yes"| C5
    C10 -->|"no"| C11["OK: one options object per project, start never runs a picker of its own"]
    P1["pick: host.checkbox, else checkbox of src/select.js on the real stdin and stderr, the real process for its signals"]
```

Kind flags with several projects never get here: `parseStartArgs` in `src/cli.js` refuses them.

### startMany: running the sessions

```mermaid
flowchart TD
    R1["servedEnvs, the secret files: the TLS key file as an absolute path, or none, and http or https"] --> R2["wrapProcess of the real process for each project, with its PREFIX"]
    R2 --> R3["add to the real process: a handler for each event of RELAYED, and one for the error of stdout and of stderr"]
    R3 --> R4["start each project at once: its options, withProject of env and the project,<br/>host with the wrapper as process, stop, secretFiles, ready, extraCasApplied true,<br/>extraCaFiles of the plan, for its secret files, and extraCaResult, what trustCas gave, see src/start.js"]
    R4 --> R5{"what comes first?"}
    R5 -->|"every session called ready"| R6{"stopping, or no --listen value?"}
    R5 -->|"a session ended"| R7["stopAll with ANOTHER_STOPPED: stopping is set"]
    R7 --> R6
    R6 -->|"no"| R8["openListener, see the listener"]
    R6 -->|"yes"| R10["wait until every session has ended"]
    R8 --> R9{"it gives a listener?"}
    R9 -->|"no"| R11["failed, stopAll with NO_LISTENER: the listener could not start"]
    R9 -->|"yes"| R10
    R11 --> R10
    R10 --> R12["closeListener once more, nothing when it is closed"]
    R12 --> R13["finally: close the typed lines, clear the warning timer, remove every handler it added to the real process"]
    R13 --> R14["0 when not failed and every session gave 0, else 1"]
```

### Ending, stopping and relaying

```mermaid
flowchart TD
    E1["the start of one session settles"] --> E2{"rejected?"}
    E2 -->|"yes"| E3["write ksproxy: MESSAGE on its stderr, with its PREFIX, its code is 1"]
    E2 -->|"no"| E4["its exit code"]
    E3 --> E5["flush both of its streams"]
    E4 --> E5
    E5 --> E6{"stopping already?"}
    E6 -->|"no: it ended on its own"| E7["failed: the exit code will be 1"]
    E6 -->|"yes"| E8["stopAll with ANOTHER_STOPPED, then wake the main flow"]
    E7 --> E8
    S1["stopAll of a reason"] --> S2{"stopping already?"}
    S2 -->|"yes"| S3["nothing"]
    S2 -->|"no"| S4["stopping, closeListener first, then settle the host.stop of every session with the reason"]
    G1["an event of RELAYED on the real process: SIGINT, SIGTERM, SIGHUP, uncaughtException, unhandledRejection"] --> G2["relay: stopping, closeListener first"]
    G2 --> G3["emit the same event with its arguments on every wrapper: each start stops as it does alone,<br/>Ctrl-C, terminated, terminal closed, or error: MESSAGE and exit 1"]
    O1["an error of the real stdout or stderr"] --> O2["fail of that stream of every wrapper: each start stops with output closed"]
    C1["closeListener"] --> C2["await listenerStart: null when none was started or it could not start"]
    C2 --> C3{"a listener?"}
    C3 -->|"yes"| C4["close it: every connection is cut and listen.json removed, a second close does nothing"]
    C3 -->|"no"| S3
    D1["ready of one session"] --> D2{"every session ready now?"}
    D2 -->|"yes"| D3["wake the main flow"]
    D2 -->|"no"| S3
```

A session that ends while the others run, such as one whose output failed or that could not open any target, ends on its own: the listener closes, then every other session stops with the close reason `another project stopped`, and the exit code is 1, as the design asks, even when that session gave 0 (for example after its output closed). A session that ends because startMany stopped it, after Ctrl-C or another signal, does not count as ending on its own.

### The listener: openListener

```mermaid
flowchart TD
    L1["openListener"] --> L2["startListener with the addresses, tls, servedEnvs, the root env, onEvent and now"]
    L2 --> L3{"it threw?"}
    L3 -->|"yes"| X1["fail: LISTEN cannot listen: MESSAGE on the real stderr, null"]
    L3 -->|"no"| L4["print LISTEN listening on the bound addresses, joined by a comma and a space, then http or https"]
    L4 --> L5["tokenState of the root env, read only now that this listener runs"]
    L5 --> L6{"--new-token, or the state is not ok: none, revoked, expired or unreadable?"}
    L6 -->|"yes"| L13{"stdout is a terminal? Else the token changed since check 7"}
    L13 -->|"no"| X3["fail: close this listener, LISTEN a new token is shown only on a terminal on the real stderr, null"]
    L13 -->|"yes"| L7["showNewToken, see the token lines"]
    L6 -->|"no"| L8["print LISTEN token from DAY, expires DAY, then for each project LISTEN NAME: its projectUrl"]
    L7 --> L9["warn once now, then every warnMs, a day unless host.limits names it, a timer that does not keep the process alive"]
    L8 --> L9
    L9 --> L10{"the real stdin is a terminal?"}
    L10 -->|"yes"| L11["read its lines with readline, terminal false, so Ctrl-C stays a signal, see the token lines"]
    L10 -->|"no"| L12["OK: the listener"]
    L11 --> L12
    L4 -->|"a later step threw, such as newToken"| X2["fail: close this listener again, then LISTEN cannot listen: MESSAGE on the real stderr, null"]
```

```mermaid
flowchart TD
    V1["onEvent of the listener"] --> V2{"connected?"}
    V2 -->|"yes"| V3["print LISTEN ADDRESS CLIENT connected"]
    V2 -->|"no, refused"| V4["print LISTEN refused N wrong token (for 1) or wrong tokens (for more) from ADDRESS"]
    F1["fail of a text"] --> F2{"a listener was started?"}
    F2 -->|"yes"| F3["close it: its calls are ended and listen.json is released"]
    F2 -->|"no"| F4["complain: LISTEN and the text on the real stderr"]
    F3 --> F4
    F4 --> F5["null: startMany stops every session with NO_LISTENER, exit 1"]
```

LISTEN is `[listen] `. Every line of the listener, the token and the warning goes to the real stdout with no project prefix, one line each. Its errors go to the real stderr through `complain`: `[listen] cannot listen: MESSAGE`, `[listen] cannot make a new token: MESSAGE` and `[listen] a new token is shown only on a terminal`; so does an error that stops the start before any session opens. The listener closes first at every stop: `stopAll` and `relay` close it before any session is told to stop. A new token is made only once `startListener` has resolved, so a start whose listener is refused never replaces the token of the one that runs.

### The token lines, the typed lines and the warning

```mermaid
flowchart TD
    T1["a typed line"] --> T2["trimmed"]
    T2 --> T3{"empty?"}
    T3 -->|"yes"| T4["ignored"]
    T3 -->|"no"| T5{"new-token?"}
    T5 -->|"no"| T6["print LISTEN type new-token to replace the token"]
    T5 -->|"yes"| T8{"stdout is a terminal?"}
    T8 -->|"no"| T9["LISTEN a new token is shown only on a terminal, on the real stderr: nothing changes"]
    T8 -->|"yes"| N1["showNewToken with the bound addresses"]
    N1 --> N2["newToken of the root env at now: the old token stops at once, only its digest is kept"]
    N2 -->|"it threw, before anything is printed"| T7["from a typed line: LISTEN cannot make a new token: MESSAGE on the real stderr, the old token stays.<br/>From openListener: the throw goes on to its catch, see the listener"]
    N2 --> N3["print LISTEN a new token was made, it is shown only now"]
    N3 --> N4["for each project, without any prefix so it can be copied: claude mcp add --transport http ksproxy-NAME URL<br/>--header Authorization: Bearer TOKEN, the URL from projectUrl, ksproxy-default for the default"]
    W1["warn"] --> W2["tokenState of the root env at now"]
    W2 --> W3{"a record, and expiryWarning of it gives a text: not revoked, at most 30 days left?"}
    W3 -->|"yes"| W4["print LISTEN the token expires on DAY, type new-token to replace it"]
    W3 -->|"no"| W5["nothing"]
```

The exact texts with a semicolon: `[listen] a new token was made; it is shown only now` and `[listen] the token expires on DAY; type new-token to replace it`. The client line is `claude mcp add --transport http ksproxy-shop http://192.168.1.20:7443/p/shop/mcp --header "Authorization: Bearer ksp_…"`. The token is printed only in these lines, once, when it is made, and only when the real stdout is a terminal (`terminal`, its `isTTY` is true): a stdout that is a file or a pipe never gets a token.

### LineStream, wrapProcess and projectUrl

```mermaid
flowchart TD
    S1["LineStream write of a text"] --> S2["the piece that waits, then the text, split at each newline: the last piece waits"]
    S2 --> S3{"any whole line?"}
    S3 -->|"yes"| S4["one write to the real stream: each line with the prefix in front and its newline"]
    S3 -->|"no"| S5["true"]
    S4 --> S5
    F1["flush, when the session is over"] --> F2{"a piece waits?"}
    F2 -->|"yes"| F3["write it with the prefix and a newline"]
    F2 -->|"no"| F4["nothing"]
    Q1["isTTY and columns"] --> Q2{"the real columns are an integer?"}
    Q2 -->|"yes"| Q3["isTTY of the real stream, its columns less the width of the prefix"]
    Q2 -->|"no"| Q4["isTTY of the real stream, its columns as they are"]
    E1["fail of an error"] --> E2{"an error listener on this stream, the one start adds?"}
    E2 -->|"yes"| E3["emit error to it"]
    E2 -->|"no"| F4
    P1["wrapProcess of the real process and a prefix"] --> P2["an EventEmitter for the events startMany emits, stdout and stderr as LineStreams, the real stdin, pid and execPath"]
    U1["projectUrl of the scheme, the bound list and a project"] --> U2{"a bound HOST:PORT without a percent sign, that is, not link-local?"}
    U2 -->|"yes"| U3["the first such one"]
    U2 -->|"no, every one is link-local"| U4["the first, its percent sign written %25"]
    U3 --> U5["SCHEME://HOST:PORT then /mcp for the default, /p/NAME/mcp for a project"]
    U4 --> U5
```

```mermaid
flowchart TD
    V1["servedEnvs of the projects, their inventories and the env of start"] --> V2["credentialVariables of every inventory, then withoutVariables of env and all of them"]
    V2 --> V3["a Map: for each project, null for the default, withProject of that env and the project"]
    N1["nameOf of a project"] --> N2["its name, or default for null"]
```

Only a link-local IPv6 address has a zone after `%`, as `parseListen` requires, so the terminal prints a URL on another address when there is one. The listener serves each project with the env from `servedEnvs`: no credential variable of any listed project reaches it, and each session holds its own.

## src/text.js

The small text helpers that sit below everything else and import nothing: `clip` of text and max, and `sizeText` of a number of bytes, the short form of a size in the cut lines of an answer (`src/tools.js`). `clip` was in `src/audit.js`; `src/audit.js` imports the list of kinds and the kinds import the cluster mechanics, which need `clip`, so keeping it in `src/audit.js` made a loop of imports. Now `src/audit.js`, `src/review.js`, `src/tools.js`, `src/broker.js`, `src/kinds/kubernetes/cluster.js`, `src/kinds/engines/http.js` and the kinds `http`, `command`, `kafka` and `mongodb` (the last also in its `document.js`) import it from here.

```mermaid
flowchart TD
    C1["clip of text and max"] --> C2{"length at most max?"}
    C2 -->|"yes"| C3["unchanged"]
    C2 -->|"no"| C4["first max minus 1 characters and an ellipsis"]
    T1["src/text.js, imports nothing"] --> T2["src/audit.js: imports clip"]
    T1 --> T3["src/kinds/kubernetes/cluster.js: imports clip"]
    T1 --> T4["src/review.js and src/tools.js: import clip"]
    T1 --> T5["src/broker.js and src/kinds/engines/http.js: import clip"]
    T1 --> T6["the kinds http, command, kafka and mongodb, and src/kinds/mongodb/document.js: import clip"]
    T1 --> T7["src/tools.js: imports sizeText too"]
```

```mermaid
flowchart TD
    S1["sizeText of bytes"] --> S2{"below 1024?"}
    S2 -->|"yes"| S3["OK: the bytes and B, for example 900 B"]
    S2 -->|"no"| S4["the number in KiB, rounded: one decimal below 10, a decimal of 0 left out, none from 10 up"]
    S4 --> S5{"it rounds to 1024 or more, and the unit is not GiB yet?"}
    S5 -->|"yes"| S6["the number in the next unit, MiB, then GiB, rounded the same way"]
    S6 --> S5
    S5 -->|"no"| S7["OK: the rounded number and the unit, for example 1.5 KiB, 256 KiB, 1 MiB for 1023.9 KiB, 9.4 MiB, 5120 GiB"]
```

## src/token.js

The global token of the network listener: one token for every project. `newToken` makes one, `tokenState` reads its state, `checkToken` checks the token a request gives, `sameDigest` compares two digests, `noteUse` writes when and from where it was last used, `revokeToken` revokes it, `tokenLines` gives the lines of `ksproxy token` and `expiryWarning` the warning of the last days. `tokenPath` is its file, `token.json` in `listenDir`, the folder `listen` in the root state folder. `TOKEN_PREFIX` is `ksp_`, `TOKEN_DAYS` is 365, `WARN_DAYS` is 30, `USE_WRITE_MS` is 60000 and `TOKEN_FILE_BYTES` is 512, the size of `token.json` at all times. The helpers: `digestOf` gives the SHA-256 of a text, `dayOf` the day of a time, `textOf` the text of a record padded with spaces to a size, `isTime` and `isAddress` check a field, `parseRecord` reads a record from a text, `readRecord` reads the file and `writeRecord` writes it. `TOKEN_BYTES` is 32, `REVOKE_TRIES` is 3, `DAY_MS` one day in milliseconds, `DIGEST_RE` the form of a digest, `ADDRESS_RE` the form of an address and `UNKNOWN_ADDRESS` the address written in place of one that does not have that form.

The file holds only the digest of the token, never the token. No function here writes the token to a file, a log or a message: `newToken` gives it back once, to the caller. `ksproxy token` uses `tokenState`, `tokenLines` and `revokeToken`; the other functions are for the network listener.

### newToken, writeRecord and the record

```mermaid
flowchart TD
    N1["newToken of env and now, the time now when not given"] --> N2["the token: TOKEN_PREFIX ksp_, then 32 random bytes in base64url, 43 characters"]
    N2 --> N3["the record: version 1, sha256 the hex of digestOf of the token,<br/>created now, expires TOKEN_DAYS 365 days later, revoked, lastUsed and lastAddress null"]
    N3 --> W1["writeRecord: ensureDir of listenDir, mode 0700"]
    W1 --> W2["writeFileAtomic of tokenPath with textOf of the record, mode 0600, keep passed on:<br/>a new file at token.json, JSON with two spaces and a new line, then spaces to TOKEN_FILE_BYTES, 512"]
    W2 --> N4["the token before stops working at once: its digest is no longer in the file"]
    N4 --> N5["OK: the token, given back once and written nowhere"]
    P1["tokenPath of env"] --> P2["listenDir/token.json: the root state folder, the same file for every project"]
```

Every write of `token.json` gives exactly 512 bytes, and a note of use writes exactly the length it read, so the size of the file never changes once it is made. A reader in another process takes the size first and then reads: had the file grown in between, it would read a cut text, fail to parse it, and `ksproxy token revoke` would fail. The largest record there can be needs about 425 bytes: times of 27 characters, such as `+275760-09-13T00:00:00.000Z`, and an address of 64 characters that JSON writes as 128, when each is a quote or a backslash. A test makes that record and checks that it fits.

### readRecord, parseRecord and tokenState

```mermaid
flowchart TD
    R1["readRecord of env: read tokenPath"] --> R2{"read?"}
    R2 -->|"no, ENOENT"| R3["none"]
    R2 -->|"no, any other error, such as a folder in its place"| R4["unreadable"]
    R2 -->|"yes"| R5["parseRecord: JSON.parse"]
    R5 --> R6{"JSON, an object, version 1, and sha256 a text of 64 lower-case hex characters?"}
    R6 -->|"no"| R4
    R6 -->|"yes"| R7{"created and expires times, isTime: exactly as toISOString writes them,<br/>and revoked null or a time?"}
    R7 -->|"no"| R4
    R7 -->|"yes"| R8{"lastUsed and lastAddress both null, or lastUsed a time and lastAddress an address,<br/>isAddress: 1 to 64 printable ASCII characters without a space?"}
    R8 -->|"no"| R4
    R8 -->|"yes"| R9["the record, with only the seven known keys"]
    S1["tokenState of env and now"] --> S2["readRecord"]
    S2 --> S3{"none or unreadable?"}
    S3 -->|"yes"| S4["OK: that state, record null"]
    S3 -->|"no"| S5{"revoked set?"}
    S5 -->|"yes"| S6["OK: revoked, even once expired, with the record"]
    S5 -->|"no"| S7{"now at or after expires?"}
    S7 -->|"yes"| S8["OK: expired, with the record"]
    S7 -->|"no"| S9["OK: ok, with the record"]
```

### checkToken and sameDigest

```mermaid
flowchart TD
    C1["checkToken of env, the text after Bearer, and now"] --> C2{"a text that is not empty?"}
    C2 -->|"no"| C3["missing"]
    C2 -->|"yes"| C4["tokenState of env and now: the file is read on every call"]
    C4 --> C5{"a record, not none and not unreadable?"}
    C5 -->|"no"| C6["unreadable: no file, or one that cannot be read or is not a record, lets nothing in"]
    C5 -->|"yes"| C7["sameDigest of digestOf of the text and the digest of the record"]
    C7 --> C8{"the same?"}
    C8 -->|"no"| C9["wrong, whatever the state of the file"]
    C8 -->|"yes"| C10["the state: ok, revoked or expired, and only ok lets the request in"]
    D1["sameDigest of a and b"] --> D2{"the same length?"}
    D2 -->|"no"| D3["false, and timingSafeEqual is not called: it would throw"]
    D2 -->|"yes"| D4["crypto.timingSafeEqual of a and b: the time does not depend on where they differ"]
```

So a revoke or a new token from any process counts at the next request. A wrong token gives `wrong` even when the file is revoked or expired, so only the holder of the token learns that it was revoked or that it expired.

### noteUse

```mermaid
flowchart TD
    U1["noteUse of env, the client address and now"] --> U2["open tokenPath to read and write, read it through that open file"]
    U2 --> U3{"opened and read?"}
    U3 -->|"no, no file or a folder in its place"| U9["false, it never throws"]
    U3 -->|"yes"| U4{"parseRecord gives a record?"}
    U4 -->|"no"| U9
    U4 -->|"yes"| U5{"lastUsed set and less than USE_WRITE_MS, one minute, from now, before or after?"}
    U5 -->|"yes"| U9
    U5 -->|"no"| U6["lastUsed now, lastAddress the address when isAddress, else UNKNOWN_ADDRESS, unknown"]
    U6 --> U11{"textOf of the record, padded with spaces to the old length, is exactly that long?"}
    U11 -->|"no: it would make the file longer"| U9
    U11 -->|"yes"| U7["write it from the start of the open file, in place: the size does not change"]
    U7 --> U8["true"]
    U8 --> U10["the open file is closed in every case"]
    U9 --> U10
```

It writes in place and never through a new file, unlike `writeRecord`. A revoke or a new token from another process puts a new file at `token.json`. A note of use that read the file before that, and writes after it, writes into the old file, which is no longer `token.json`, so it can never undo the revoke or bring back the old token. A note of use that comes later reads the new file and keeps its `revoked`.

### revokeToken

```mermaid
flowchart TD
    V1["revokeToken of env and now: try 1"] --> V2["readRecord"]
    V2 --> V3{"none or unreadable?"}
    V3 -->|"yes"| V4["that result: nothing is written or made"]
    V3 -->|"no"| V5{"revoked set?"}
    V5 -->|"yes"| V6["already: the first date stays"]
    V5 -->|"no"| V7["writeRecord of the record with revoked now: the temporary file is written"]
    V7 --> V9{"try 1 or 2, less than REVOKE_TRIES?"}
    V9 -->|"no, try 3"| V12["rename without the check: the record read on this try is revoked"]
    V9 -->|"yes"| V10{"keep: readRecord again just before the rename, the same sha256 as the first read?"}
    V10 -->|"yes"| V11["rename: a new file at token.json"]
    V10 -->|"no: a new token, or no file or record any more"| V13["the temporary file is removed, start over: the next try"]
    V13 --> V2
    V11 --> V8["revoked: the listener refuses the token at its next request, which reads the file"]
    V12 --> V8
```

The check stops a revoke from putting back an old record over a new token that the start terminal made at the same moment: the revoke starts over and revokes the new one. A tiny window remains between the last read and the rename, on every try. A new token made in it is replaced by the revoked record, so that token is refused as wrong: it fails closed, and no token that should be refused is let in.

### tokenLines and expiryWarning

```mermaid
flowchart TD
    L1["tokenLines of a record and now"] --> L2["created DAY, where dayOf gives the first 10 characters of a time: YYYY-MM-DD in UTC"]
    L2 --> L3{"now at or after expires?"}
    L3 -->|"yes"| L4["expired DAY"]
    L3 -->|"no"| L5["expires DAY"]
    L4 --> L6["revoked DAY, or revoked no"]
    L5 --> L6
    L6 --> L7["last used DAY from ADDRESS, or last used never: never the token or its digest"]
    E1["expiryWarning of a record and now"] --> E2{"revoked, or no time left?"}
    E2 -->|"yes"| E3["null"]
    E2 -->|"no"| E4{"more than WARN_DAYS, 30 days, left?"}
    E4 -->|"yes"| E3
    E4 -->|"no"| E5["the token expires on DAY, type new-token to replace it"]
```

The real warning has a semicolon after the day: `the token expires on DAY; type new-token to replace it`. With exactly 30 days left it is given; at the moment the token expires it is not.

## src/tools.js

The MCP tools: `toolDefinitions` (`list_targets` first, then the tool of each kind in list order that is listed, built when called, then the tools of the live session that `directTools` gives), `callTool` and its exec path, `callDirect` (a tool of the session routed to `mcp_call`, `ROUTED_TOOL`) with `sessionTools`, `listFieldsOf` (what the kind of a target adds in `list_targets`), `detailOf` (the call among the arguments), `reviewRoute` and `reviewWordsProblem` for what may go to the reviewer, `targetState`, `scrubOutput` with `scrubFolders` and `dropCutFolder`, and `noSessionText`, the answer while no session is live. The exec path shares five helpers with `answerCall`, the handler of a brokered call inside `ksproxy start`: `detailProblem` (the type of the call), `auditedDetailOf` (the call as the audit entry records it), `reviewStep` (the review route, the reviewer and the refusal texts), `auditStart` (the `call_start` entry and the `callId` of an allowed call, just before it runs) and `allowedFields` (the fields of an allowed call in its `call_start` and its end entry). `answerCall` uses `performWithin` and `validResult` for the run; both paths shape each stream with the visible limit of the target from `visibleLimit` and the read limit from `readLimit` (the visible limit, the fixed `OUTPUT_MARGIN`, and more for a long hidden text), and write the answer with `streamsText`: `fitOf` gives the fit of a call (with `dropCutFolder`, which uses `dropCutStart`, for a stream of ssh, kubernetes or local that did not end on its own), `fitStreams` finds a stdout that its reader stopped, `fittedStream` fits a stream of ssh, kubernetes or local with `fitCounted` (with `dropLast` and `capBytes`) and one of a brokered call with `fitBrokered` (with `hideSecrets`, `cutRoom`, `firstBytes` and `capBytes`), `fitEnd` and `lastLines` make the end part of ssh, kubernetes and local from the last `END_RING` bytes that `run` keeps, `shownStream`, `showingOf` and `sizeOf` write each stream and its cut line, and `formatResult` puts the first line, the cut lines, the hint of the kind and the streams together (`outputFailed` when the hiding or the scrub throws); `answerLimit` gives the longest answer line of a brokered call; `callSocketOrNull` and `brokeredState` serve the mcp side of a brokered kind.

The decisions, the commands, the state checks and the output rewrites of each kind live in the kind objects (`src/kinds/ssh/index.js`, `src/kinds/kubernetes/index.js`, `src/kinds/local/index.js`). This file finds the kind with `kindByTool` or `kindByKey` and calls it. It imports nothing under `src/kinds/` except the list.

`reviewRoute` of kind, decision and whether review is on gives null when review does not apply (review off, allowed, or refused for a reason other than no rule matching), a note `It was not sent to the reviewer: WHY.` when a mechanical check stops it (the local `notReviewed` reason from `reviewProblem`, `reviewWordsProblem`, or the kind's `notForReview`, today a cluster verb outside `READ_VERBS`), else the argument list to send. `ksproxy check` uses the same function. `reviewWordsProblem` refuses more than 64 words, a word over 200 characters, and any whitespace, control character or double quote, then asks the kind's `wordsNotForReview` when it has one (today only ssh: the three equals rules).

### toolDefinitions

This diagram shows which tools `tools/list` gives. Listing a tool grants nothing: `callTool` answers the tool of every kind in the list. A tool whose `listed` is `false`, today `mcp_call`, is never listed: the agent sees the tools of an MCP server under their own names instead, and `mcp_call` still answers when called.

```mermaid
flowchart TD
    D1["toolDefinitions of an inventory, an empty one by default, and direct, none by default"] --> D2["list_targets first"]
    D2 --> D0{"for each kind in list order: its tool has listed false?"}
    D0 -->|"yes"| D7b["never listed, today mcp_call, whatever the inventory"]
    D0 -->|"no"| D3{"not brokered?"}
    D3 -->|"yes"| D4["its tool is listed: today ssh_exec, kubectl and local_exec, always"]
    D3 -->|"no"| D5{"the inventory is null, it could not be read?"}
    D5 -->|"yes"| D4b["its tool is listed"]
    D5 -->|"no"| D6{"the inventory holds a target of that kind?"}
    D6 -->|"yes"| D4b
    D6 -->|"no"| D7["left out, today http_request without an http target"]
    D1 --> D8["then each tool of direct, from directTools, in its order: none by default, so the list of before"]
```

### callTool

```mermaid
flowchart TD
    C1["callTool of name, args, env, origin: undefined, or from and client of a network client,<br/>and signal: undefined, or the AbortSignal of the network listener"] --> C2{"name is list_targets, or kindByTool finds the kind of that tool?"}
    C2 -->|"no"| C3["callDirect, below: a tool of the live session, else unknown tool: NAME, isError"]
    C2 -->|"yes"| C4["liveSession of the session folder"]
    C4 --> C5{"none, or targets not a list?"}
    C5 -->|"yes"| C6["noSessionText of env, see below, isError unless the tool is list_targets"]
    C5 -->|"no"| C7{"list_targets?"}
    C7 -->|"yes"| C8["listTargets: audit an entry with event list, and from and client when there is an origin,<br/>a failed write is reported on stderr"]
    C8 --> C9["OK: JSON with startedAt and each target's kind, name, description, state from targetState, allow, review true<br/>for a reviewed target, outputLimit N KiB per stream when outputKiB of the target is not 256,<br/>and listFieldsOf: what listFields of its kind adds, when the kind has it, today tools of an mcp target. isError false"]
    C7 -->|"no"| C10{"isPlainObject: args an object, not null and not an array?"}
    C10 -->|"no"| C11["invalid arguments: expected an object, isError"]
    C10 -->|"yes"| C12["execTool with the origin and the signal, next diagrams"]
    C1 -->|"anything throws"| C13["internal error: MESSAGE, isError"]
```

The session folder, the sockets and the log of a call all come from the env, so the MCP server of a project reads and reaches the session of that project only, and never another project's or the default's.

### directTools, sessionTools and callDirect

This diagram shows how a tool of the live session is listed and called. Its name is `TARGET__TOOL`; a target name holds no `_`, so a name without `__` is never one. Its call is a call of `mcp_call`, whose rules, audit and answer apply as they are.

```mermaid
flowchart TD
    G1["callDirect of name, args, env"] --> G2{"name a text with __ in it?"}
    G2 -->|"no"| G3["unknown tool: NAME, isError, and the session is not read"]
    G2 -->|"yes"| G4["sessionTools of env"]
    G4 --> G5{"a tool of its list has that name?"}
    G5 -->|"no: stale, not exported, of another project, or no session"| G6["unknown tool: NAME, isError, as for any unknown tool"]
    G5 -->|"yes"| G7{"isPlainObject of args?"}
    G7 -->|"no"| G8["invalid arguments: expected an object, isError"]
    G7 -->|"yes"| G9["execTool of ROUTED_TOOL, mcp_call, with the session read: target and tool of the entry,<br/>arguments the args whole, timeout_seconds the timeoutSeconds of the target"]
    G9 --> G10["the refusals, the audit entry and the answer are those of mcp_call, diagram 8.1"]
    S1["sessionTools of env"] --> S2["sessionDirOf env, then liveSession of it"]
    S2 --> S3{"live, with a list of targets?"}
    S3 -->|"no"| S4["no tools"]
    S3 -->|"yes"| S5["readSessionTools of the folder and the session, in the src/session-tools.js section"]
    S5 --> S6["less each tool named as a fixed tool, list_targets or the tool of any kind, listed or not,<br/>and each name that comes more than once: no copy of it"]
    S6 --> S7["the session, the folder and the tools, in the order of the file"]
    S1 -->|"anything throws"| S4
    T1["directTools of env"] --> T2["the tools of sessionTools, for toolDefinitions"]
```

### noSessionText

This diagram shows the answer of every tool while the session is not live.

```mermaid
flowchart TD
    O1["noSessionText of env"] --> O2["startCommand of env, in the src/paths.js section"]
    O2 --> O3{"projectOf env is null?"}
    O3 -->|"yes"| O4["No active session. Ask the user to run ksproxy start in their terminal.<br/>The command is in backticks, the text the default always had"]
    O3 -->|"no"| O5["No active session. Ask the user to run ksproxy start --project NAME in their terminal.<br/>The command is in backticks"]
```

### reviewRoute and reviewWordsProblem

```mermaid
flowchart TD
    RR1["reviewRoute of kind, decision, reviewOn"] --> RR2{"review is off, or the decision is allowed, or it is not marked as no rule matched?"}
    RR2 -->|"yes"| RR3["OK: null, review does not apply"]
    RR2 -->|"no"| RR4{"the decision has a notReviewed text, from reviewProblem?"}
    RR4 -->|"yes"| RR5["OK: the note It was not sent to the reviewer: that text."]
    RR4 -->|"no"| RR6{"the decision has an argument list?"}
    RR6 -->|"no"| RR3
    RR6 -->|"yes"| RR7["reviewWordsProblem of kind and the argument list"]
    RR7 --> RR8{"a problem?"}
    RR8 -->|"yes"| RR9["OK: the note with that problem"]
    RR8 -->|"no"| RR10{"kindByKey of the kind has notForReview?"}
    RR10 -->|"no"| RR12["OK: a copy of the argument list, to send to the reviewer"]
    RR10 -->|"yes"| RR13{"notForReview of the argument list gives a reason, today only kubernetes for a verb outside READ_VERBS?"}
    RR13 -->|"yes"| RR11["OK: the note with that reason"]
    RR13 -->|"no"| RR12
    WP1["reviewWordsProblem of kind and argv"] --> WP2{"more than 64 words?"}
    WP2 -->|"yes"| WP3["problem: the command has more than 64 words"]
    WP2 -->|"no"| WP4{"a word longer than 200 characters?"}
    WP4 -->|"yes"| WP5["problem: a word is longer than 200 characters"]
    WP4 -->|"no"| WP6{"a word has whitespace, a double quote, or a control character U+0000 to U+001F or U+007F to U+009F?"}
    WP6 -->|"yes"| WP7["problem: a word contains a space, a control character or a double quote"]
    WP6 -->|"no"| WP8{"kindByKey of the kind has wordsNotForReview?"}
    WP8 -->|"no"| WP12["OK: null, the words may be shown"]
    WP8 -->|"yes"| WP9["OK: what wordsNotForReview of argv gives, a problem or null, today only ssh"]
```

The limits are `MAX_REVIEW_WORDS` 64 and `MAX_REVIEW_WORD` 200, and `LOOSE_CHAR` is the pattern for whitespace, a double quote and the control characters. Seen from outside, the order is: the word count, the word length, the loose characters, then for ssh the three equals rules (drawn in the `src/kinds/ssh/index.js` section), and in `reviewRoute` after all of these, for kubernetes, the read-verb rule (drawn in the `src/kinds/kubernetes/index.js` section). No kind has both hooks today.

### execTool: arguments, target and decision

#### execTool, checking the arguments and the target

This diagram shows the argument checks and the lookup of the open target.

```mermaid
flowchart TD
    X1["execTool of tool and args"] --> X1b["detailOf: the argument detailKey, or for a tool with detailShape object, http_request,<br/>an object of every argument but the target name and timeout_seconds"]
    X1b --> X2["audit entry: event call, tool, the kind's label, target clipped to 64 or unprintable, under detailKey auditedDetailOf:<br/>command or args when well typed, what the tool's auditedDetail keeps of an object call, else null,<br/>and from and client when there is an origin, so every refusal and the allowed entry carry them"]
    X2 --> X2a{"auditedDetailOf threw?"}
    X2a -->|"yes"| R6["REFUSE: invalid arguments, the call could not be written to the log, audited with null for the call, nothing of the error kept"]
    X2a -->|"no"| X3{"name a string?"}
    X3 -->|"no"| R1["REFUSE: invalid arguments"]
    X3 -->|"yes"| X4{"detailProblem: a string for a tool that takes command, ssh_exec or local_exec?"}
    X4 -->|"no"| R1
    X4 -->|"yes"| X5{"detailProblem: a non-empty array of strings for a tool that takes args, kubectl,<br/>a plain object for an object call, the request must be an object?"}
    X5 -->|"no"| R1
    X5 -->|"yes"| X6{"validTimeout: timeout_seconds absent, or an integer from 1 to 600?"}
    X6 -->|"no"| R1
    X6 -->|"yes"| X7["timeout is timeout_seconds or 60"]
    X7 --> X8{"an open target of this kind with this name?"}
    X8 -->|"no"| R2["REFUSE: unknown target, the text lists the open targets of that kind from listOpen, or none"]
    X8 -->|"yes"| X9{"a brokered kind?"}
    X9 -->|"no"| Z1["continues in: execTool, the decision and the review"]
    X9 -->|"yes"| X9a{"callSocketOrNull: the call socket path can be used?"}
    X9a -->|"no"| R5["REFUSE: session did not answer, the text is REFUSED with the word and the name: the session did not answer"]
    X9a -->|"yes"| X9c["the answer of askCall with kind, name, the call, the timeout and, when there is an origin, origin with from and client, waiting the timeout plus 75 s.<br/>The signal is not passed: the session ends the call when it stops"]
    X9c --> X9d{"marked notSent: too large to send, or the socket could not be reached, so start never saw the call?"}
    X9d -->|"yes"| R7["REFUSE: call not sent, or session did not answer, the text of askCall"]
    X9d -->|"no"| X9e["OK: that answer, not audited here: start audits what it decides, diagram 8.1"]
    R1 & R2 & R5 & R6 & R7 --> Z2["continues in: execTool, the audit of a refusal"]
```

#### execTool, the decision and the review

This diagram shows the rule decision, the optional review and the outcome.

```mermaid
flowchart TD
    Y0["comes from: execTool, checking the arguments and the target, the target is open"] --> X10["decide of the kind from kindByTool, with the target, the command or args, and env:<br/>decideSsh, decideKube or decideLocal, in the kind sections"]
    X10 --> X13{"reviewStep: allowed?"}
    X13 -->|"no"| X15{"reviewRoute gives an argument list?"}
    X15 -->|"no"| R3["REFUSE: the decision's short reason, the text is REFUSED, the word and the name, and the reason,<br/>plus the reviewRoute note when there is one"]
    X15 -->|"yes"| X16["ask the reviewer with kind, name and the argument list: execTool gives askReview over the review socket,<br/>answerCall the ask of the review service in start. A throw counts as review not available"]
    X16 --> X17{"approved?"}
    X17 -->|"no"| R4["REFUSE: short is the reviewer's short reason, or review not available when it gave none or the call threw.<br/>The text is REFUSED, the word and the name, the original refusal reason, then The reviewer did not approve it.<br/>The audit entry keeps the original refusal reason. The model reason is never shown"]
    X17 -->|"yes"| X18["ALLOW: rule review, argv is the argument list as tokenised, command is those words joined by single spaces, and the prefix of the refused decision is kept when it has one"]
    X13 -->|"yes"| X14["OK: the decision and the reviewer's answer or null, execTool runs it next, answerCall in diagram 8.3"]
    X18 --> X14
    R3 --> Z3["continues in: execTool, the audit of a refusal"]
    R4 --> Z3
```

#### execTool, the audit of a refusal

This diagram shows what every refusal of execTool does before the answer is returned.

```mermaid
flowchart TD
    Y1["comes from: execTool, checking the arguments and the target, invalid arguments, unknown target,<br/>a call socket path that cannot be used, or an answer of askCall marked notSent, for every kind, brokered or not"] --> A1["every refusal: audit with decision refused, reason and short, and no callId, as nothing ran, answer isError.<br/>A failed audit write prints ksproxy: could not write audit log: MESSAGE on stderr and the answer is unchanged"]
    Y2["comes from: execTool, the decision and the review, refused by the rules or by the reviewer"] --> A1
```

### execTool: running, auditing, scrubbing

```mermaid
flowchart TD
    Y0["visibleLimit of the target as session.json has it: outputKiB times 1024, 262144 by default, at most 4 MiB"] --> Y1["command of the kind, with the target, the decision and dir, env, session and the input,<br/>gives program, args and options, drawn in the kind sections"]
    Y1 --> YS["auditStart: a new callId on the entry of the call, then the call_start entry, see auditStart and allowedFields"]
    YS --> Y5["run program and args with the timeout in ms, at most the read limit,<br/>readLimit of the visible limit and no hidden texts, the visible limit plus 32768, bytes kept per stream, the last END_RING bytes of each stream, 53248, the kind's options,<br/>and the signal when given: its abort kills the process group at once, the result is audited as any other"]
    Y5 --> Y6["audit: the entry of the call, with from and client when there is an origin and the callId, allowedFields: decision allowed, rule, review certainty and reason when reviewed,<br/>then exitCode, timedOut, spawnError, durationMs, stdoutBytes, stderrBytes. A failed audit write prints ksproxy: could not write audit log: MESSAGE on stderr and the answer is unchanged"]
    Y6 --> Y7["fitStreams with fitOf: no secret values, counted, ended unless timed out, cut off by the grace or the signal aborted:<br/>fitCounted on stdout and stderr, scrubOutput, drop the end of a stream that reached the read limit, cut to the visible limit"]
    Y7 -->|"the hiding or the scrub throws, after the audit"| YF["outputFailed: the first line of formatResult with no output and no cut line, then the output could not be shown, isError true"]
    Y7 --> Y8["streamsText within the visible limit: could not start, or timed out after N s, or exit code N, then a cut line for each cut stream<br/>and the hint of the kind, then a stdout and a stderr section when not empty. See The cut line, the end part and the hint"]
    Y8 --> Y9{"timed out, spawn error, or exit code not 0?"}
    Y9 -->|"yes"| O1["OK: the text, isError true"]
    Y9 -->|"no"| O2["OK: the text, isError false"]
```

### auditStart and allowedFields

An allowed call is audited twice: a `call_start` entry just before it runs, and the entry that ends it. Both carry the same `callId`, so `ksproxy log` can tell a call that ended from one that was cut off when `ksproxy mcp` or `ksproxy start` was killed during it. `execTool` calls `auditStart` right before `run`, after the decision, the review and every refusal check; `answerCall` calls it right before `performWithin`, after `hiddenTexts` and the read limit, so that nothing that can fail before the run comes after it. A call refused before that point has no `call_start` and no `callId`.

```mermaid
flowchart TD
    S1["auditStart of env, the entry of the call, the decision, the reviewer's answer or null, stderr"] --> S2["callId: crypto.randomBytes of 8 bytes as 16 lower-case hex characters, new for each call"]
    S2 --> S3["the callId goes on the entry of the call itself, so every entry written from it later carries it:<br/>the allowed end entry, and a refusal after the start, such as call failed or the session stopped during the call"]
    S3 --> S4["audit of the entry with event call_start and allowedFields: tool, kind, target, the call, from and client when there, callId, decision, rule, review"]
    S4 --> S5{"the write failed?"}
    S5 -->|"yes"| S6["ksproxy: could not write audit log: MESSAGE on stderr, as for any entry, and the call still runs"]
    S5 -->|"no"| S7["OK: the call runs next"]
    A1["allowedFields of the decision and the reviewer's answer"] --> A2["decision allowed, rule of the decision"]
    A2 --> A3{"a reviewer approved it?"}
    A3 -->|"yes"| A4["OK: with review, its certainty and reason"]
    A3 -->|"no, null"| A5["OK: without review"]
```

### targetState

```mermaid
flowchart TD
    T1["targetState of target and env"] --> T2["kindByKey of the target's kind"]
    T2 -->|"a kind that is not brokered"| T3["OK: what the kind's state gives, up, down or the recorded state, drawn in the kind sections"]
    T2 -->|"no kind"| U1["OK: error, whatever else the target holds"]
    T2 -->|"a brokered kind"| B1["brokeredState"]
    B1 --> B2{"callSocketOrNull: callSocketPath throws?"}
    B2 -->|"yes"| B3["OK: down"]
    B2 -->|"no"| B4{"callSocketOpen: the call socket accepts a connection?"}
    B4 -->|"no"| B3
    B4 -->|"yes"| B5["OK: the recorded state, nothing is probed on this side"]
```

A target whose kind is in no kind's key can only come from a session file edited by hand. It is in the state `error`: nothing is probed, `list_targets` lists it with that state, and `ksproxy status` prints it with the label two dashes and counts it as not up.

### answerCall

The flow of `answerCall` is drawn in Part 1, 8.2 (finding the target in memory, the type of the call, `decide`, `reviewStep`) and 8.3 (the run and the answer). Its audit entry has the fields of `execTool`: event call, tool, the kind's label, the target clipped to 64, the call from `auditedDetailOf`, `from` and `client` when `checkedOriginFields` accepts the origin of the request, the `callId` once `auditStart` wrote the `call_start` entry just before `performWithin`, then the decision fields. `checkedOriginFields` gives both fields only when the origin is a plain object and each of `from` and `client` is a string of 1 to 64 printable ASCII characters (0x20 to 0x7E); otherwise it gives none, and the call runs as a local one. It never refuses a call. `originFields` is the other side: for the origin that `callTool` was given, it gives `from` and `client`, or none when the origin is undefined. The audit write goes through the terminal of `start` when it fails. Before the cut, `hideSecrets` of the http engine replaces every secret value of the target, and every form of one that the kind's `hiddenForms` gives, in both streams by `[hidden]`, for every brokered kind, so that a program that prints its own environment gives nothing away. No kind hides the output it reads in `perform`: hiding there would shorten a stream that reached the read limit, and the core could no longer tell that it was cut. (The mcp kind hides the secrets in the texts of the server that it writes itself, such as an error message or a link, before it clips them; see `src/kinds/mcp/answer.js`.) The texts to hide are used for nothing else; the byte counts of the audit entry are those of the output that `perform` gave. The audit entry is written before the streams are fitted, in `execTool` too, so a call that ran is audited even when the hiding or the scrub throws; the agent then gets the first line of the answer and `the output could not be shown`, without any output. This diagram shows the helpers of the run and the check of the origin.

```mermaid
flowchart TD
    G1["originFields of an origin: callTool was given none"] -->|"undefined"| G2["no fields"]
    G1 -->|"given"| G3["from and client of the origin, as they are"]
    H1["checkedOriginFields of request.origin, from the call socket"] --> H2{"a plain object: not null, not an array?"}
    H2 -->|"no"| H4["no fields, the call runs, nothing is refused"]
    H2 -->|"yes"| H3{"from and client each a string of 1 to 64 characters from 0x20 to 0x7E?"}
    H3 -->|"no"| H4
    H3 -->|"yes"| H5["from and client, copied into every entry answerCall writes for the call"]
    T1["hiddenTexts of the kind and the opened target"] --> T2{"the kind has hiddenForms?"}
    T2 -->|"yes"| T3["the secret values, then hiddenForms of the target and the secrets"]
    T2 -->|"no"| T4["the secret values"]
    P1["performWithin of kind, opened target, decision, env, timeoutMs, maxBytes, signal"] --> P2["a signal of its own, given to perform with env, the target's secrets, timeoutMs and maxBytes,<br/>the read limit of the target, the same for every call on it, the input, and opened: the opened entry with the extras of open"]
    P2 --> P3["perform of the kind, a throw becomes a rejection"]
    P2 --> P4["the signal of the call server fires: abort, and the wait ends with stopped"]
    P2 --> P5["timeoutMs passes: abort, then at most GRACE_MS, 1000 ms, before the wait ends with LATE: exit code null, no output, timed out"]
    P3 --> P6["the first of the three settles the call, then both timers are cleared and the listener removed"]
    P4 --> P6
    P5 --> P6
    S1["fitStreams of a result and the fit"] --> S2{"fittedStream of stdout and of stderr both return?"}
    S2 -->|"yes"| S3["both fitted streams"]
    S2 -->|"no, a throw"| S4["null: the caller answers with outputFailed, OUTPUT_FAILED, the output could not be shown"]
    V1["validResult of a result"] --> V2{"an object, exitCode an integer or null, stdout and stderr strings?"}
    V2 -->|"yes"| V3["true"]
    V2 -->|"no"| V4["false"]
```

#### The output limit: hide first, cut second

A stream is read with a limit larger than the bytes the agent sees, so that a path is replaced whole before anything is cut. The visible limit is `visibleLimit` of the target: `outputKiB` times 1024, so 262144 bytes unless the inventory entry has `maxOutputKiB`, and at most 4194304 (4 MiB). `execTool` reads it from the target in session.json, `answerCall` from the target that `ksproxy start` opened and keeps in memory. The read limit is `readLimit` of the visible limit and the hidden texts: the visible limit, `OUTPUT_MARGIN`, and what `cutRoom` of the hidden texts is over 1 KiB. That is the visible limit plus `OUTPUT_MARGIN`, 288 KiB by default, for ssh, kubernetes and local (`execTool` gives no hidden texts) and for a target whose longest hidden text has at most 128 characters; it is larger for a target with a longer one (see `cutRoom` below). It is the same for every call on a target; `run` and the engines stop a stream there, in raw bytes. `fitOf` gives the fit of a call, and `fittedStream` fits each stream in one of two ways: `fitCounted` for ssh, kubernetes and local, which hide no secret, and `fitBrokered` for every brokered kind, which hides the secrets of its target.

The margin comes from a path that the read limit cut. A path is at most 4096 bytes (the longest path Linux accepts; macOS accepts 1024), so the piece is shorter than 4096 bytes as read. Hiding replaces one byte or more by `[hidden]`, 8 bytes, and the scrub replaces a path of 2 bytes or more by a label of at most 9 bytes (`<ksproxy>`; a proxy address of 11 bytes or more becomes `<proxy>`), so each byte of the piece is at most 8 bytes after both. So `OUTPUT_MARGIN` is 8 times 4096, 32768 bytes, whatever the visible limit.

```mermaid
flowchart TD
    V1["visibleLimit of a target: outputKiB of it times 1024, 262144 by default, at most 4194304"] --> M2["readLimit of the visible limit and the hidden texts: the visible limit plus OUTPUT_MARGIN,<br/>plus cutRoom of the hidden texts less 1024, given to run or perform as maxBytes"]
    M1["OUTPUT_MARGIN: GROWTH, 8, times LONGEST_PATH, 4096, so 32768"] --> M2
    M2 --> M3["no hidden texts, as in execTool, or none over 128 characters: cutRoom is 1024, so 294912 by default"]
    O1["fitOf of the hidden texts, the session, the environment, the visible limit, ended and counted"] --> O2["OK: the hidden texts, the scrub of scrubOutput with the session,<br/>the visible limit, ended, counted, and cutFolder: dropCutFolder with the session, used only by fitCounted and fitEnd"]
    O2 --> O3{"counted: ssh, kubernetes or local?"}
    O3 -->|"yes"| O4["each stream is fitted by fitCounted"]
    O3 -->|"no"| O5["each stream is fitted by fitBrokered"]
```

#### fitCounted: a stream of ssh, kubernetes or local

`fitCounted` works in this order: drop a cut folder, scrub, drop the margin, cut.

0. For a stream that did not end on its own (the time limit, a stop, a stream that `run` closed at the end of its grace period), `dropCutFolder` (`cutFolder` of the fit) drops a last piece that is the start of a folder that `scrubOutput` replaces, which the scrub cannot know. Such a piece goes whether it was cut or not: a stream of that sort that ends in `/` loses it. A stream that ended is left as it is.
1. `scrubOutput` on the whole text that was read: every path that is in it whole is replaced by its label, also one that crosses the visible limit.
2. When the stream reached the read limit, its last `OUTPUT_MARGIN` bytes are dropped (`dropLast`). Only there can the text end in a piece of a path or of a proxy address that the read limit cut, which the scrub could not know, and the proxy address has no list of texts for step 0.
3. `capBytes` to the visible limit.

```mermaid
flowchart TD
    F1["fitCounted of a text and the fit"] --> F2["reached: the text has at least the read limit in bytes"]
    F2 --> F3{"ended?"}
    F3 -->|"yes"| F4["the text as it is"]
    F3 -->|"no"| F5["cutFolder of the text"]
    F4 --> F6["the scrub: scrubOutput with the session, on the whole text"]
    F5 --> F6
    F6 --> F7{"reached?"}
    F7 -->|"yes"| F8["dropLast: the scrubbed text without its last OUTPUT_MARGIN bytes, or empty when it is shorter"]
    F7 -->|"no"| F9["the scrubbed text"]
    F8 --> C1["capBytes of the text and the visible limit: the text when it has at most that many bytes as UTF-8,<br/>else its first bytes up to the visible limit, cut"]
    F9 --> C1
    C1 --> F10["OK: the text, cut when reached or when capBytes cut"]
```

#### fitBrokered: a stream of a brokered call

A brokered stream can hold the secrets of its target, so no rule that decides what to show may read where a secret lies or how long it is. Every rule below reads the stream only after every hidden text in it is replaced by `[hidden]`, and every count is made in that text before the scrub, so no count tells how much the scrub took out either. No rule looks at what the text ends with: a brokered stream never drops a guessed start of a folder (`cutFolder` is not used here). How many bytes are left out (`cutRoom`) is the one count that depends on the secrets: it tells what is said of `cutRoom` below. Older rules did read where a secret or a folder lies, and each let an agent learn about it from what it was shown:

- **A guess at the end.** A last piece of a stream that was a proper start of a hidden text was dropped, whatever ended the stream. So an agent that ended its output with a guess learned from the answer whether a secret starts with it, one character at a time.
- **The read limit.** A stream was shown as cut at the read limit exactly when its raw bytes, secrets included, reached that limit. An agent that changed the padding around a secret until the line changed found the secret's length.
- **Counts after the scrub.** The visible limit was looked for after the scrub. Some hundreds of copies of a path of the session, which the scrub makes shorter, brought a stream that the read limit stopped under the visible limit, and what was shown then moved with the length of one secret in it. And a stream that did not end on its own dropped a last piece that starts a folder of the scrub, so the state folder could be found one character at a time from timed-out calls.

`fitBrokered` gives `{ text, cut, reason, cleaned }` by these rules:

1. Every hidden text (the secret values and the kind's `hiddenForms`) is replaced by `[hidden]` in the whole stream first (`hideSecrets`). Every count after it is in bytes of that text, before the scrub, so it tells neither the length of a secret nor how much the scrub takes out.
2. **A stream that ended on its own** (ended, and its raw bytes below the read limit) drops nothing at its end. A start of a hidden text at its end is what the program wrote, not a piece that a cut left, and is shown as it is anywhere else; dropping it would be the guess of the first leak. Of at most the visible limit once hidden, it is scrubbed and shown whole, cut at the visible limit with `capBytes` only if the scrub made it longer; `cleaned` is then the size of the scrubbed text. Of more, its `firstBytes` are shown. When something was cut, the line is `cut at 256 KiB: the rest was left out` (`LEFT_OUT`, with `sizeText` of the visible limit).
3. **A stream that did not end on its own** (the time limit, `cutOff`, `truncated`, or raw bytes at the read limit) can end in a piece of a hidden text, which hiding could not know, or of a path. Its last `cutRoom` bytes are left out by count, never by what they are. What is kept is then:
   - the visible limit and `LONGEST_PATH`, 4096 bytes, or more: its `firstBytes` are shown, with the same line as in rule 2. No newline is looked for. When the read limit stopped the stream, its end moves with the length of the secrets in it, so any rule that counts from its end would tell that length; the place of this cut is past the bytes shown.
   - less: it is cut after its last newline before the bytes left out (nothing is shown when there is none), then scrubbed and cut at the visible limit, so that it ends with a whole line, and a hidden text or a path of one line is not shown in part even if the count were wrong. The line is `cut: the stream did not end on its own, so its end was left out` (`END_LEFT_OUT`). An empty stream has no line, unless a reader stopped it (`stopped`).

`cutRoom` of the hidden texts is 1 KiB while the longest one has at most `SHORT_SECRET`, 128, characters (1 KiB divided by `GROWTH`), else `GROWTH`, 8, KiB for each 1024 characters of the longest one, begun ones counted: 8 KiB for 129 to 1024 characters, 16 KiB for 1025 to 2048. So it is always 8 bytes or more for each character of the longest one. A hidden text that the end of the stream cut has fewer characters than the whole one, and hiding the shorter texts inside the piece makes each of its characters at most 8 bytes, so the piece lies in those bytes. The count is made after hiding, not in the raw stream: counting raw bytes would itself tell the length of a secret that lies after the newline, as the line would be shown exactly when the secret and the padding reach the count. The size tells of the longest hidden text only whether it has more than 128 characters, and then its length in steps of 1024 characters.

`firstBytes` of the hidden bytes, the scrub and the visible limit is what the agent gets of a stream of more than the visible limit: the first visible bytes, scrubbed, and the first visible and `LONGEST_PATH` bytes, scrubbed, in which a path of the scrub that crosses the visible limit is whole. What the two have in common from their start is shown, cut at the visible limit. So a path that crosses the visible limit is left out whole without looking for a start of a folder there, which would tell whether a guess starts a folder, and a character that the cut split is left out too. Where the cut falls is counted before the scrub, so the answer shows the visible limit less what the scrub took out of it: an answer with scrubbed paths in it shows a little less than 256 KiB.

`readLimit` of the visible limit and the hidden texts is the visible limit, `OUTPUT_MARGIN` and what `cutRoom` is over 1 KiB: 288 KiB by default, and more for a target whose longest hidden text has more than 128 characters. `execTool` gives it no hidden texts, `answerCall` the hidden texts of the target, and `fitStreams` and `fitBrokered` use it to tell whether a stream reached it. A stream that it stopped has at least the visible limit plus 31744 bytes (`OUTPUT_MARGIN` less 1 KiB) plus `cutRoom` as read, so once hidden and without its last `cutRoom` bytes it keeps the visible limit plus 31744 bytes less what hiding took. That is the visible limit and `LONGEST_PATH` or more while hiding takes at most 31744 less 4096, 27648 bytes (27 KiB), out of it: such a stream then shows its `firstBytes` as a shorter stream that ended does. So with one hidden text in a stream, the answer is the same for every length of that text up to about 27 KiB, and the same whether or not the read limit stopped it. Only hiding counts here, not the scrub. With a fixed read limit, a target with a hidden text of about 4000 characters or more would leave out the whole margin, and the answer would change exactly when the raw bytes reached the read limit, which would tell the length of any secret in the stream.

The cost: a brokered call that did not end on its own loses its last 1 KiB at least, back to the end of a line, so a short output of a call that timed out is not shown at all. Such a call should end on its own. A brokered stream never has an end part.

```mermaid
flowchart TD
    B1["fitBrokered of a text, the fit and stopped"] --> B2["bytes: hideSecrets, each hidden text replaced by hidden in brackets, in the whole text.<br/>Every count below is in these bytes, before the scrub"]
    B2 --> B3{"ended, and the raw text below the read limit?"}
    B3 -->|"yes"| B13{"bytes more than the visible limit?"}
    B13 -->|"yes"| B9["OK: firstBytes of bytes, the scrub and the visible limit, cut, the reason cut at the visible limit in sizeText: LEFT_OUT"]
    B13 -->|"no"| B4["whole: the scrub of bytes, then capBytes of it and the visible limit"]
    B4 --> B5["OK: the text, cut when capBytes cut, the reason cut at the visible limit: LEFT_OUT,<br/>and cleaned: the bytes of whole"]
    B3 -->|"no"| B6["keep: the length of bytes less cutRoom of the hidden texts, 0 at least"]
    B6 --> B8{"keep at least the visible limit plus LONGEST_PATH, 4096?"}
    B8 -->|"yes"| B9
    B8 -->|"no"| B10["line: just after the last newline before byte keep, 0 when keep is 0 or there is none"]
    B10 --> B11["the first line bytes, then the scrub and capBytes to the visible limit"]
    B11 --> B12["OK: that text, cut when stopped or bytes is not empty, the reason cut: END_LEFT_OUT"]
    T1["firstBytes of bytes, the scrub and the visible limit"] --> T2["short: the scrub of the first visible bytes,<br/>long: the scrub of the first visible plus LONGEST_PATH bytes"]
    T2 --> T3["OK: what short and long have in common from their start, then capBytes to the visible limit.<br/>A path that crosses the visible limit and a split character are left out"]
    R1["cutRoom of the hidden texts"] --> R2["longest: the most characters of one hidden text, 0 when there is none"]
    R2 --> R3{"longest at most SHORT_SECRET, 128?"}
    R3 -->|"yes"| R4["OK: 1024"]
    R3 -->|"no"| R5["OK: GROWTH times 1024, times longest divided by 1024 and rounded up"]
    L1["readLimit of the visible limit and the hidden texts"] --> L2["OK: the visible limit plus OUTPUT_MARGIN plus cutRoom of the hidden texts, less 1024"]
```

Four things are still open. A stream that the read limit stopped, and from which hiding takes more than 27 KiB (27648 bytes), keeps less than the visible limit and `LONGEST_PATH` once its last `cutRoom` bytes are left out: what is kept is the visible limit plus 31744 bytes less what hiding took. The newline rule then counts from an end that moves with the secret's length, and can tell that length. Hiding takes the length of a secret less 8 bytes for each copy, so a secret of 16 characters must be in the part that was read 3457 times or more (3457 times 8 bytes is over 27648). The Redis reader refuses a reply by its raw size at the read limit (`truncated`, nothing shown), so whether a reply is shown at all depends on the raw bytes of the secrets in it. The mcp engine does the same with a message of the server over `MAX_MESSAGE_BYTES`, 16 MiB, counted in raw bytes as it is read (`lineReader` over stdio, the body or the events over HTTP): the call then fails with `the answer of the MCP server was too large to read`. And the `mysql` client in batch mode (`--batch`) writes a backslash, a tab, a newline and a NUL character of a value as a backslash and a letter, and the `mongodb` script writes the reply with `EJSON.stringify`, which writes a quote, a backslash and a control character of a string as JSON escapes. Neither kind gives such an escaped form to hide (`mysql` has no `hiddenForms`; `hiddenForms` of `mongodb` gives the passwords of the connection string as written and decoded), so a password with such a character, in a row or a document that the call can read, is shown in its escaped form, not hidden.

The core hides every hidden text of a brokered call here, on the text as it was read, so the test of the read limit still sees the length that `perform` read. The http, elasticsearch, rabbitmq, redis and mongodb kinds give their extra forms through `hiddenForms`. The mcp kind also hides the hidden texts in the texts of the server that it writes itself, before it clips them (an error message, a type, a link, in `answer.js`), so that a clip never cuts a secret in two; the text of the answer itself it leaves to the core.

#### dropCutStart: a folder cut at the end of a stream

`dropCutStart` of a text, the values and a fold drops a last piece of the text that is a proper start, of one character or more, of one of the values: what is left of a value that the end of the text cut. Only the last characters, one fewer than the longest value, are compared, and the first start found from the left is the longest piece. It reads the text to decide, so it is used only for the folders of the scrub (`dropCutFolder`), and only for ssh, kubernetes and local, never for a hidden text, where it would tell whether a guess at the end of a stream starts a secret. A hidden text needs it no more: after hiding, a whole secret cannot be split by a cut, and a cut one lies in the last `cutRoom` bytes that `fitBrokered` leaves out.

```mermaid
flowchart TD
    D1["dropCutStart of a text, the values and fold"] --> D2["end: the length of the text, less the replacement characters at its very end, left by a character cut in two"]
    D2 --> D3["at: from end less the longest value plus 1, or 0, up to end"]
    D3 --> D4{"the piece from at to end, as fold gives it, is shorter than a value as fold gives it, and starts it?"}
    D4 -->|"yes"| D5["OK: the text up to at, the replacement characters dropped with the piece"]
    D4 -->|"no, at the next at"| D3
    D3 -->|"no at left"| D6["OK: the text as it was"]
```

#### The cut line, the end part and the hint

A stream that is cut gets one line right after the first line of the answer, before the first section, so that a client that cuts a long answer from its end still shows it. Short answers do not change. The line depends on the kind:

- **A brokered stream** has the line that `fitBrokered` gave it: `[stdout cut at 256 KiB: the rest was left out]`, the visible limit of the target in the short form of `sizeText`, or `[stdout cut: the stream did not end on its own, so its end was left out]`. It has no end part. When the budget, after a halving in `answerCall`, cuts it further, the line ends in `; showing 128 KiB`. A whole brokered stream within the visible limit that the budget cuts says `[stdout cut: showing 128 KiB of 200 KiB]`, its size once cleaned, with no end part.
- **A stream of ssh, kubernetes or local**, which `run` reads to its end and counts whole: its end is where the program ended, or where the time limit or a stop ended it. The line is `[stdout cut: showing 256 KiB of 9.4 MiB]`: the bytes shown and the size of the stream. The stream shows its first part, the line `[... 9.1 MiB cut here ...]` (the size less the bytes shown) and its end part of at most `END_BYTES`, 16384, all within the budget of the stream: the visible limit, or less after a halving. `MARKER_ROOM`, 64 bytes, is kept for the line between them.
- **No size in a cut line changes with the length of a secret.** (For `ssh`, `kubernetes` and `local`, whose sizes are rounded raw bytes, repeated calls across a rounding edge can find a scrubbed path's length; accepted, as removing paths is cosmetic.) The size in the line of a cut brokered stream is the visible limit, the same for every call on the target (it is counted before the scrub, so a stream with scrubbed paths in it shows a little less); the size of a whole one is that of its text once hidden and scrubbed (`cleaned`), and both sizes are given in bytes when they would look the same in the short form. For ssh, kubernetes and local the size is what `run` counted, before the scrub: those sizes are `rough`, always in the short form, and `under 1 KiB` below 1 KiB (`sizeOf`). A size in the short form can still move by one step at the edge of a unit, so the sizes are close, not exact.

When a stream was cut, the line `narrow it: HINT` follows, with the `cutHint` of the kind when it has one. It only suggests; the rules of the target decide. `AGENT.md` lists the hints of the kinds of the session (`cutSection` of `src/agent-md.js`).

| Kind | `cutHint` |
| --- | --- |
| `ssh`, `local` | `tail -n 200, head -n 200, grep -m 50 PATTERN, or wc -l first` |
| `kubernetes` | `logs --tail=200 or --since=10m, -l to select, -o name` |
| `postgres`, `mysql` | `fewer columns, a WHERE and a LIMIT, or count(*) first` |
| `mongodb` | `a filter, a projection and a limit; page with _id greater than the last one` |
| `command`, `kafka` | `a narrower command or option` |
| `http`, `elasticsearch`, `rabbitmq` | `PAGING_HINT` of the http engine: `the API's own paging and filters (size, from, filter_path)` |
| `redis` | `SCAN with COUNT, or a narrower key pattern` |
| `mcp` | `the tool's own filter or paging arguments` |

`fitStreams` takes the read limit from `readLimit` of the fit's visible limit and hidden texts. A brokered result may say `ownStderr: true`: its stderr is a text that the kind wrote itself, whole, to say why the call stopped (`the reply was cut off` of the http engine, the note of the Redis exchange on a reply over the limit, the note of the mcp kind on a server that did not answer in time). No secret can be cut in such a text, so stderr is then fitted as a stream that ended on its own, and the note is shown whole beside a stdout that lost its end. This diagram shows how each stream is fitted for its line.

```mermaid
flowchart TD
    G1["fitStreams of a result and the fit, counted for execTool, not for answerCall"] --> G0["limit: readLimit of the visible limit and the hidden texts of the fit"]
    G0 --> G2{"not counted, the result says truncated, and neither stream has limit in bytes?"}
    G2 -->|"yes"| G3["stopped: its reader stopped before the read limit, the texts of an MCP answer cut there,<br/>or a Redis reply over the limit, which shows nothing"]
    G2 -->|"no"| G4["not stopped"]
    G3 --> G5["fittedStream of stdout with stopped, then of stderr, never stopped"]
    G4 --> G5
    G5 --> G14{"stderr, and the result says ownStderr true?"}
    G14 -->|"yes"| G15["stderr is fitted with ended true, as a stream that ended on its own"]
    G14 -->|"no"| G6
    G15 --> G6{"counted?"}
    G6 -->|"no"| G7["fitBrokered of the text, the fit and stopped"]
    G7 --> G8{"cut?"}
    G8 -->|"yes"| G9["OK: the fitted stream with its reason and no end part"]
    G8 -->|"no"| G10["OK: the text, not cut, total: cleaned, not rough, and an end part that is always empty"]
    G6 -->|"yes"| G11["fitCounted of the text and the fit, total: the stdoutBytes or stderrBytes that run counted, rough"]
    G11 --> G12["end: fitEnd of stdoutTail or stderrTail of run, made when it is asked for, once by shownStream"]
    G12 --> G13["OK: both fitted streams"]
    G9 --> G13
    G10 --> G13
```

This diagram shows how a fitted stream is written within its budget, and the lines before the sections.

```mermaid
flowchart TD
    H1["streamsText of the first line, the fitted streams, the budget and the kind"] --> H2["shownStream of stdout, then of stderr"]
    H2 --> H3{"shownStream: the stream was cut, or it is longer than the budget?"}
    H3 -->|"no"| H4["the text as it is, and no line"]
    H3 -->|"yes"| H5{"the stream has a reason, from fitBrokered?"}
    H5 -->|"yes"| H6["its first bytes up to the budget, and the line: NAME, then the reason,<br/>then showing and their size when the budget cut them"]
    H5 -->|"no"| H7{"end gives an end part?"}
    H7 -->|"no"| H8["its first bytes up to the budget, and the line: NAME cut: showing, then showingOf of their bytes, total and rough"]
    H7 -->|"yes"| H9["its first bytes up to the budget less the end part and MARKER_ROOM, a newline unless they end in one,<br/>the marker line with sizeOf total less the bytes of both parts, then the end part"]
    H9 --> H10["the line: NAME cut: showing, then showingOf of the bytes of both parts, total and rough"]
    H4 --> H11{"streamsText: any line, and the kind has a cutHint?"}
    H6 --> H11
    H8 --> H11
    H10 --> H11
    H11 -->|"yes"| H12["the lines of stdout and stderr, then narrow it: and the hint"]
    H11 -->|"no"| H13["the lines of stdout and stderr, when there are any"]
    H12 --> H14["formatResult: the first line, these lines, then the stdout and stderr sections that are not empty"]
    H13 --> H14
    S1["showingOf of shown, total and rough"] --> S2{"sizeOf gives the same text for both, and the sizes are not rough?"}
    S2 -->|"yes"| S3["both in bytes: N B of M B"]
    S2 -->|"no"| S4["sizeOf of shown, of, sizeOf of total. sizeOf: under 1 KiB for a rough size below 1024, else sizeText"]
```

Only ssh, kubernetes and local have an end part. `run` keeps only the last `END_RING` bytes of each of their streams in its ring: `END_BYTES`, `OUTPUT_MARGIN` and `END_SLACK`, 4096, 53248 in all. These kinds hide no secret. `fitEnd` scrubs the kept bytes as one text (after step 0 when the stream did not end on its own), so that a path that the end of the stream cut is dropped whole. Their start can cut a path, whose rest the scrub cannot know; such a piece is shorter than `LONGEST_PATH`, so once scrubbed it lies in the first `OUTPUT_MARGIN` bytes. The end part is the last `END_BYTES` of the scrubbed bytes, and there is one only when they, trailing white space included, are longer than `OUTPUT_MARGIN` and `END_BYTES`, so that it never reaches into that margin; the check counts the trailing white space because the agent chooses how much of it its output ends with, and could otherwise move the threshold. `lastLines` counts its cut from the end of the whole text, trailing white space included, a newline in that white space starts no line, and it gives the end part without that white space: a stream that ends in a newline still has an end part, and one whose last `END_BYTES` are all white space has none.

A brokered stream has no end part because its end is where a secret can be cut, and because whether there is one, and what it shows, would depend on where a hidden text lies or on how much hiding took out. Before, an end part of a window of raw bytes told a secret's length in one call, and one left out exactly when a hidden text crossed its start told it in about a dozen. For ssh, kubernetes and local, whether there is an end part can depend on how much the scrub took out of the kept bytes, which can tell the length of a path; removing paths is cosmetic (SECURITY.md).

```mermaid
flowchart TD
    E1["fitEnd of tail, the last bytes that run kept for ssh, kubernetes or local, the scrub, ended and cutFolder"] --> E2["the tail as text: cutFolder when not ended, then the scrub"]
    E2 --> E3{"longer in bytes, trailing white space included, than OUTPUT_MARGIN and END_BYTES?"}
    E3 -->|"no"| E4["OK: no end part"]
    E3 -->|"yes"| E5["OK: lastLines of it and END_BYTES"]
    L1["lastLines of a text longer than bytes"] --> L2["cut: bytes before the end of the whole text,<br/>end: where its trailing white space starts"]
    L2 --> L5{"a newline at or after the cut less 1, and before end?"}
    L5 -->|"yes"| L6["from: the byte after it, a line start"]
    L5 -->|"no"| L7["from: the cut, moved past the bytes in the middle of a character"]
    L6 --> L8["OK: the text from there to end, empty when from is past end"]
    L7 --> L8
```

#### The answer within answerLimit

The call server writes an answer as one JSON line, and escaping can make one byte of output 6 bytes (a control character) or 2 (a quote or a backslash). `answerLimit` of the visible limit is the longest line a call may give: 4 times the visible limit, that is `MAX_ANSWER_BYTES`, 16 MiB, times the share the visible limit is of the largest, 4 MiB. So a call on a default target keeps 1 MiB, as before, and a call at the largest setting 16 MiB, which `askCall` reads. Two streams of plain text at the visible limit, 8 MiB at the largest, fit without halving, and so do one of plain text and one of quotes, 12 MiB. Two streams of control characters at the visible limit can still pass the line limit. The call has run and is audited as allowed by then, so the agent must be told so.

```mermaid
flowchart TD
    W1["answerCall, after the audit"] --> W0["most: answerLimit of the visible limit, 4 times it, 1 MiB by default, 16 MiB at the largest"]
    W0 --> W2["limit: the visible limit"]
    W2 --> W3["answerWithin of limit: streamsText of the fitted streams with limit as the budget of each stream:<br/>a stream that this cut leaves short gets a cut line too, isError when timed out or the exit code is not 0"]
    W3 --> W4{"answerBytes of it over most?"}
    W4 -->|"yes"| W5["limit halved, rounded down"]
    W5 --> W3
    W4 -->|"no"| W6["OK: the answer, with the exit code of the call"]
    W3 -->|"the hiding or the scrub throws"| W7["outputFailed: the first line of the call and the output could not be shown, isError true"]
```

At a quarter of the visible limit two streams of control characters fit, 12 times a quarter, 3 times the visible limit, plus a few bytes of text around them, so the loop ends after at most two halvings at every setting. A secret wholly past the visible limit is never shown, and the visible text of a stream is never longer than the visible limit.

#### The memory of one call

Nothing is held without a bound. For ssh, kubernetes and local, `run` also keeps the last `END_RING` bytes of each stream, 53248, in a ring of that size, made when the call starts. At the largest setting, 4 MiB, one brokered call holds in `ksproxy start` at most the two streams as read, 4227072 bytes each (the visible limit plus the margin; `readLimit` adds 8 KiB for each 1024 characters of the longest hidden text, less 1 KiB, when that text has more than 128 characters), a few copies of them while `fitBrokered` hides and scrubs (hiding and the scrub can make each byte at most 8 bytes, so at most 33816576 bytes per stream in the worst case), and the JSON line that `answerBytes` measures, at most 6 times the two visible streams, 48 MiB, before a halving. That is of the order of 130 MiB in the worst case and about 30 MiB for plain text. `ksproxy mcp` holds the answer line, at most `MAX_ANSWER_BYTES`, 16 MiB, its parsed text and the MCP reply built from it, of the order of 50 MiB. For ssh, kubernetes and local, `ksproxy mcp` itself holds what `ksproxy start` holds for a brokered call: the two streams as read, the copies made by the scrub, and the reply line of at most 6 times the two visible streams. At the default the same figures are 16 times smaller.

### The tunnel of an opened entry: keepTunnel, tunnelControl and holdTunnel

`start` and `doctor` keep the core's own state of each tunnel here, by the entry's tunnel object, never on the entry: no kind, record or file can reach it. A kind reads only `opened.tunnel`: `{ connect }` for a kind that takes the stream, `{ host, port, hold }` for a kind with `tunnelListener`. `answerCall` refuses a call on a target while the check of its shared connection fails with `TUNNEL_DOWN`, and holds the gate of the listener while `perform` runs.

```mermaid
flowchart TD
    K1["keepTunnel of a tunnel and its control: host, down, hold, check, close"] --> K2["kept in a WeakMap by the tunnel object"]
    C1["tunnelControl of an opened entry"] --> C2{"no entry, or no tunnel on it?"}
    C2 -->|"yes"| C3["undefined"]
    C2 -->|"no"| C4["the control kept for that tunnel, or undefined when none was kept"]
    H1["holdTunnel of an opened entry"] --> H2{"tunnelControl gives one?"}
    H2 -->|"no"| H3["a release that does nothing"]
    H2 -->|"yes"| H4["hold of the control: the listener's hold, or a release that does nothing for a stream or while down"]
    A1["answerCall, after the review and the stop check"] --> A2{"the target's tunnel is down?"}
    A2 -->|"yes"| A3["REFUSED with TUNNEL_DOWN: the connection to this target is down,<br/>short target down, audited, perform is not called"]
    A2 -->|"no"| A4["holdTunnel of the opened entry, then hiddenTexts, the read limit, auditStart and performWithin,<br/>the gate released after, also when they throw"]
```

### Short reasons in the log

| Short reason | Where |
| --- | --- |
| `target not open` | `answerCall`: the brokered target is not in the list of targets `start` opened, with the text `this target is not open in the session` |
| `target down` | `answerCall`: the last check of the shared connection of the target's tunnel failed, with the text `the connection to this target is down`; `perform` is not called |
| `call failed` | `answerCall`: `auditedDetailOf`, `decide`, `hiddenForms`, the read limit or `perform` threw, or `perform` gave a result of the wrong shape, with the text `the call failed inside the session` |
| `session stopped` | `answerCall`: the session stopped while `perform` ran, the reason is `the session stopped during the call`; or it stopped while the reviewer was asked, the reason is `the session stopped before the call ran` and `perform` is not called |
| `invalid arguments` | `execTool` and `answerCall`: the call does not have the type the tool takes; or `execTool`: `auditedDetailOf` threw, with the text `invalid arguments: the call could not be written to the log` |
| `session did not answer` | `execTool`: the call socket path of a brokered kind cannot be used, with the reason `the session did not answer` |

### scrubOutput

```mermaid
flowchart TD
    S1["scrubOutput of text, session: scrubFolders gives the folders"] --> S2["hide rootStateDir, the root state folder, every project included, as ksproxy in angle brackets"]
    S2 --> S3["for each kind in list order that has scrubDirs: hide each folder it gives for its own session targets with its label,<br/>today the local kind, each folder as written and resolved, as folder in angle brackets"]
    S3 --> S4["each hidden path also by its real path from realOrNull, null when it does not resolve, and each of those<br/>without a leading /System/Volumes/Data on darwin, skipping one-character forms"]
    S4 --> S5{"anything to hide?"}
    S5 -->|"yes"| S6["escapeRegExp makes each path match literally, then longest first, replace each where no letter, digit<br/>or underscore follows (a dot or dash may follow), ignoring case on darwin and win32"]
    S5 -->|"no"| S7["for each kind in list order that has scrubText: rewrite the text with its own session targets,<br/>today the kubernetes kind"]
    S6 --> S7
    S7 --> S9["OK: the scrubbed text"]
```

The folders are all collected before any is replaced (`scrubFolders`, longest first), so the longest folder wins whichever kind gave it, and the text rewrites run only after every folder is replaced.

`dropCutFolder` of a text, the session and the environment drops a last piece that is a proper start of one of those folders, compared as `scrubOutput` compares: what is left of a path that the end of a stream cut, which the scrub cannot know. It is `dropCutStart` with the folders as the values, and on darwin and win32 the fold of `caseFolded`, which compares as the regular expression of `scrubOutput` does with its `i` flag and without `u`: each code unit as its upper case when that is one code unit, unless that makes a character from 128 up into one below 128 (a sharp s, a dotless i and a Kelvin sign stay as they are). Any last piece that starts such a folder goes, whether it was cut or not: a stream that did not end on its own and ends in `/` loses that `/`. The fit of a call uses it only for a stream of ssh, kubernetes or local that did not end on its own (`fitCounted`, `fitEnd`). A brokered stream never uses it: it would tell whether a guess at the end of a stream starts a folder (see `firstBytes`). The text rewrites of a kind (`scrubText`, the proxy address of the kubernetes kind) have no list of texts, so a proxy address that such an end cut is not dropped.

```mermaid
flowchart TD
    P1["dropCutFolder of text, session, env, insensitive and platform"] --> P2["the folders of scrubFolders, each spelling"]
    P2 --> P3{"insensitive: darwin or win32 by default?"}
    P3 -->|"yes"| P4["fold: caseFolded, each code unit as its upper case when that is one code unit,<br/>unless that makes a character from 128 up into one below 128"]
    P3 -->|"no"| P5["fold: the piece as it is"]
    P4 --> P6["OK: dropCutStart of the text with the folders and that fold"]
    P5 --> P6
```

The state folder hidden is the root, not the `stateDir` of the session, so a path of any project's state folder, or of the default session's, shows as `<ksproxy>/p/NAME/...` or `<ksproxy>/...`, by its configured and by its real path.

## src/trust.js

The extra CA files of the inventory (`extraCaFiles`, checked by `checkExtraCaFiles` in `src/inventory.js`): the root CA of a proxy that signs TLS with its own certificates, trusted by every TLS connection of the process on top of the usual CAs. This module is the one place that changes what the process trusts. It imports no kind, and it takes the file read and the `tls` module as arguments, so that a test can give its own and leave the real list of CAs alone. `readExtraCas` reads and parses the files, `trustExtraCas` adds the certificates to the default CAs of the process once, `trustLines` gives the lines that tell the owner what is trusted until when, and `bundleText` gives the text of a CA file for a client program such as psql or mysql: the default CAs of before, the system's CAs and the extra CAs, each once. `applyExtraCas` puts the first three together and reads the system's CAs with `systemCas`: it is what `start`, `startMany` and `doctor` call, through `trustCas` of `src/start.js`, with the extra CA files of the inventories and of `--extra-ca-file`. `writeBundle` writes the text of `bundleText` into a session folder as `BUNDLE_FILE`, `extra-ca-bundle.pem`, and `removeBundle` removes it again. `hasExpired` is the one test of an expired certificate, for `trustLines` and the `extra CAs` line of `doctor`. Every refusal is a `TrustError`, which names the file as written, says that the Node is too old or that the CAs were set already, or says that the system's CAs could not be read. An error of the `tls` module that is not a refusal, from `getCACertificates` of the default list or from `setDefaultCACertificates`, is not one: it passes through as it is. `readLimitedFile` is the one reader of ksproxy's own files that are not its state: the extra CA files, the inventory (`loadInventory` of `src/inventory.js`), the inventories of other projects (`otherInventories` of `src/projects.js`) and the `--tls-cert` and `--tls-key` files of `--listen` (`readTls` of `src/start-many.js`). It reads only a regular file, at most `MAX_FILE_BYTES` (4 MiB) and one byte of it whatever size it says it has, refuses a file that gives that byte, and opens it without waiting so that a named pipe never blocks. With `pipes`, which only `readTls` gives, since only a TLS file can have a path that a process substitution gives, it also reads a pipe whose path is `/dev/fd/N` or `/proc/self/fd/N` (`SUBSTITUTION_RE`), what a process substitution such as `<(pass show ...)` gives on Linux and macOS: that pipe has a program that writes it, so it is opened with waiting and read with the same limit. Any other pipe, a named pipe made with `mkfifo`, is refused at once. It takes `fsModule` so that a test can give a file that grows. `FileProblem` is the error that gives its reason, `is not a regular file` or `is larger than 4 MiB`, and is exported so that each caller can put it after the file's name. The helpers: `readCaText` reads an extra CA file as UTF-8 with `readLimitedFile` without pipes, and `MAX_CA_FILE_BYTES` is `MAX_FILE_BYTES`; `nameOf` gives the name of a certificate, `systemCas` reads the CAs of the operating system's store, `BLOCK_RE` finds the certificate blocks of a PEM text of every sort that ends in `CERTIFICATE`, none of which runs past another begin line, `PLAIN_BEGIN` is the begin line of the one sort that is read, `-----BEGIN CERTIFICATE-----`, `SOON_MS` is 30 days in milliseconds, and `done` is the `WeakSet` of the `setDefaultCACertificates` functions already called. `tls.setDefaultCACertificates` came in Node 24.5.0 (Node's documentation: "Added in: v24.5.0, v22.19.0").

### readExtraCas and nameOf

```mermaid
flowchart TD
    R1["readExtraCas of entries, each written and path, and read, readCaText when not given"] --> R2["next entry, in order"]
    R2 --> R3{"its path already read?"}
    R3 -->|"yes, the same file named twice"| R12
    R3 -->|"no"| R4["read of the path"]
    R4 -->|"throws a FileProblem, see readCaText"| E4["THROWS TrustError: extra CA file WRITTEN: and its reason,<br/>is not a regular file or is larger than 4 MiB"]
    R4 -->|"throws anything else, such as a missing file"| E1["THROWS TrustError: extra CA file WRITTEN: cannot be read"]
    R4 -->|"OK"| R5["the blocks, BLOCK_RE: each BEGIN line of a sort that ends in CERTIFICATE, such as TRUSTED CERTIFICATE,<br/>up to the next END line of such a sort, else, with no END line first, up to the next BEGIN line of any sort or the end of the text"]
    R5 --> R6{"at least one block?"}
    R6 -->|"no, such as an empty file, or one that holds only a key or a request"| E2["THROWS TrustError: extra CA file WRITTEN: holds no certificate"]
    R6 -->|"yes"| R10{"next block starts with PLAIN_BEGIN, a plain CERTIFICATE?"}
    R10 -->|"no, such as TRUSTED CERTIFICATE or X509 CERTIFICATE: refused, never skipped"| E3
    R10 -->|"yes"| R7["new crypto.X509Certificate of the block"]
    R7 -->|"throws, such as a block cut short, one with no END line, or not base64"| E3["THROWS TrustError: extra CA file WRITTEN: holds a certificate that cannot be read"]
    R7 -->|"OK"| R8["add pem: the clean PEM text of toString, whatever the line ends of the file,<br/>name: nameOf of the certificate, notAfter: validToDate, a Date, written"]
    R8 --> R9{"more blocks?"}
    R9 -->|"yes"| R10
    R9 -->|"no"| R12{"more entries?"}
    R12 -->|"yes"| R2
    R12 -->|"no"| R13["OK: the certificates in order, every certificate of every file"]
```

```mermaid
flowchart TD
    N1["nameOf of a certificate"] --> N5{"its subject as crypto gives it is empty?"}
    N5 -->|"yes"| N6["certificate and the first 16 hex digits of fingerprint256 without its colons, such as certificate 0123456789ABCDEF"]
    N5 -->|"no"| N2{"one ATTRIBUTE=value a line, control characters escaped: a line starts with CN=?"}
    N2 -->|"yes"| N3["the rest of the first such line"]
    N2 -->|"no"| N4["the whole subject, its lines joined by a comma and a space"]
```

```mermaid
flowchart TD
    L1["readLimitedFile of a file, pipes false unless given, and fsModule, node:fs unless a test gives its own"] --> L2{"pipes, and the path is /dev/fd/N or /proc/self/fd/N,<br/>what a process substitution gives, SUBSTITUTION_RE?"}
    L2 -->|"yes"| L3{"stat of the path, the link followed: a pipe?"}
    L3 -->|"yes"| L4["pipe: open it read only, with waiting,<br/>such a pipe has a program that writes it"]
    L2 -->|"no"| L5["open it read only and without waiting, O_NONBLOCK,<br/>so a named pipe that no program writes never blocks"]
    L3 -->|"no"| L5
    L3 -->|"stat throws, such as a missing file"| E1["THROWS that error: the caller says cannot be read"]
    L4 & L5 -->|"throws"| E1
    L4 & L5 -->|"OK"| L6{"fstat of the file opened: a regular file,<br/>or a pipe when the path was one of a substitution?"}
    L6 -->|"no, such as a folder, a socket, a named pipe or a device such as /dev/zero"| E2["FileProblem: is not a regular file"]
    L6 -->|"yes"| L7["read into a buffer of MAX_FILE_BYTES and one byte,<br/>whatever size the file says it has"]
    L7 --> L8{"the read gave no more bytes?"}
    L8 -->|"yes"| L9["a copy of the bytes read"]
    L8 -->|"no"| L10{"more than MAX_FILE_BYTES, 4 MiB, read so far?"}
    L10 -->|"no"| L7
    L10 -->|"yes"| E3["FileProblem: is larger than 4 MiB, nothing more read"]
    L6 -->|"fstat throws"| E4["that error: the caller says cannot be read"]
    L7 -->|"throws"| E4
    E2 & E3 & E4 & L9 --> L11["the file is closed in every case once it is open"]
    L11 --> L12["THROWS the FileProblem or the error, else OK: the bytes"]
```

```mermaid
flowchart TD
    C1["readCaText of a file, and fsModule, node:fs unless a test gives its own"] --> C2["readLimitedFile of the file without pipes:<br/>an extra CA file is never a pipe, not even one of a substitution"]
    C2 -->|"throws a FileProblem or another error"| E1["THROWS it: readExtraCas says its reason or cannot be read"]
    C2 -->|"OK"| C3["the bytes as UTF-8 text"]
```

The first file that fails stops it all: nothing is trusted from a list that holds a bad file. Since a block never runs past another begin line, a certificate that lost its END line is a block of its own that fails to parse, and the file is refused; read up to the END line of the next certificate, crypto would give the first one alone and drop the next without a word.

### trustExtraCas

```mermaid
flowchart TD
    T1["trustExtraCas of certificates and tlsModule, the real node:tls when not given"] --> T2{"no certificate?"}
    T2 -->|"yes"| T3["OK: null, nothing is called and nothing changes"]
    T2 -->|"no"| T5{"setDefaultCACertificates of tlsModule is a function?"}
    T5 -->|"no, a Node before 24.5.0"| E2["THROWS TrustError: extra CA files need Node 24.5 or later"]
    T5 -->|"yes"| T4{"done holds that function: it was called already, from this object or any other that holds it?"}
    T4 -->|"yes"| E1["THROWS TrustError: extra CAs were already set, a mistake of the caller"]
    T4 -->|"no"| T6["before: getCACertificates of default, which holds Node's own CAs, those of NODE_EXTRA_CA_CERTS,<br/>and the system's when Node runs with --use-system-ca"]
    T6 --> T7["setDefaultCACertificates of before, then the pem of each certificate, so those CAs keep working"]
    T6 -->|"throws"| E3["THROWS that error as it is, not a TrustError: nothing set, done unchanged"]
    T7 -->|"throws"| E3
    T7 --> T8["done adds that function"]
    T8 --> T9["OK: before, the default CAs as they were, for bundleText"]
```

A refused call sets nothing, so it does not count as the one call; nor does a call whose `getCACertificates` or `setDefaultCACertificates` throws, and that error reaches the caller as it is: `trustCas` of `src/start.js` throws it again, so `start`, `startMany` and `doctor` reject. The guard is the function, not the object that holds it: the default import of `node:tls`, a namespace import and any copy of either hold the same real function, so together they set the real list once per process, while a test that gives its own function has a list of its own. Every TLS connection that names no CA of its own then trusts the extra certificates as well. After the call Node gives the list back in its own order and its own PEM text, which is why the CAs of before are kept from before the call.

### trustLines

```mermaid
flowchart TD
    L1["trustLines of certificates and now"] --> L2["for each certificate, in order: extra CA: NAME, until YYYY-MM-DD (from WRITTEN),<br/>the date that of notAfter in UTC"]
    L2 --> L3{"hasExpired of the certificate and now?"}
    L3 -->|"yes"| L4["the line ends in: , expired"]
    L3 -->|"no"| L5{"notAfter at most SOON_MS, 30 days, after now?"}
    L5 -->|"yes"| L6["the line ends in: , expires within 30 days"]
    L5 -->|"no"| L7["the line as it is"]
    H1["hasExpired of a certificate, its notAfter, and now"] --> H2{"notAfter before now?"}
    H2 -->|"yes"| H3["true: expired, so trustLines ends the line in , expired and doctor fails its extra CAs line"]
    H2 -->|"no, the same instant included"| H4["false"]
```

The warnings matter because Node refuses a root that has expired, so every target behind the proxy would fail.

### bundleText

```mermaid
flowchart TD
    B1["bundleText of result: before, system and certificates, as applyExtraCas gave them"] --> B2["the PEM texts of before, then those of system, then the pem of each certificate, in that order"]
    B2 --> B3{"a text ends with a newline?"}
    B3 -->|"no, such as the CAs built into Node"| B4["a newline added"]
    B3 -->|"yes"| B5["as it is"]
    B4 --> B6{"the same text, both ending with a newline, came earlier in the order?"}
    B5 --> B6
    B6 -->|"yes, such as a system CA that before holds under --use-system-ca, an extra CA the system holds, or one twice in a list"| B7["left out: each text stays at its first place only"]
    B6 -->|"no"| B8["kept"]
    B7 --> B9["OK: the texts kept, joined, the text of a CA file for psql or mysql"]
    B8 --> B9
```

`bundleText` reads and writes nothing. Two texts are the same only when they are equal once each ends with a newline; macOS often lists the same root in the system's list and, under `--use-system-ca`, in the default list, and it is in the bundle once. With an empty system list the text is what it was before the system's CAs were added: the default CAs of before, then the extra ones.

### applyExtraCas and systemCas

```mermaid
flowchart TD
    A1["applyExtraCas of entries, each written and path, and read, tlsModule, the real node:tls when not given, say and now"] --> A2{"no entry?"}
    A2 -->|"yes"| A3["OK: null, nothing read, said or set, and the system's CAs are not read"]
    A2 -->|"no"| A4["readExtraCas of the entries with read, readCaText when not given"]
    A4 -->|"throws a TrustError: a file that is not a regular file, is larger than 4 MiB, cannot be read, holds no certificate, or holds one that cannot be read"| E1["THROWS it: nothing said and nothing set"]
    A4 -->|"OK: the certificates, a file named twice read once, under the text first written"| A5["say each line of trustLines of the certificates and now, in order"]
    A5 --> A6["trustExtraCas of the certificates and tlsModule"]
    A6 -->|"throws a TrustError: a Node before 24.5.0, or a second call"| E2["THROWS it: the lines are said already, nothing set"]
    A6 -->|"throws another error, of getCACertificates or setDefaultCACertificates"| E4["THROWS it as it is: the lines are said already"]
    A6 -->|"OK: before"| S1["systemCas of tlsModule: getCACertificates of system, once, after the default list was set,<br/>the CAs of the operating system's store, such as the macOS keychain or /etc/ssl/certs, read only"]
    S1 -->|"throws"| E3["THROWS TrustError: the system's CAs could not be read for the bundle of psql and mysql: REASON,<br/>REASON the message of the error, which is its cause. The default list stays set"]
    S1 -->|"OK: system"| A7["OK: before, the default CAs as they were, system, and the certificates, for the bundle of psql and mysql"]
```

The caller chooses what a line looks like: `start` and `startMany` print `[trust] LINE` on stderr, and `doctor` joins the lines into its one `extra CAs` line. Since the files are read before anything is said, a bad file stops the run with its error alone. Without the extra CAs psql reads `system` and the MySQL clients the CA file of their TLS library. The bundle holds the CAs that Node reads from the operating system's store, so a database CA that the store holds keeps working; a CA that is only in the CA file of the client's own TLS library, such as that of a Homebrew OpenSSL on macOS, is not in the bundle (see docs/SERVICES.md). A store that cannot be read stops `start` and is the FAIL line of `doctor`, never a bundle without them; the default list of the process was set already, but the run ends before any target opens.

### writeBundle, removeBundle and BUNDLE_FILE

```mermaid
flowchart TD
    W1["writeBundle of a folder and result, what applyExtraCas gave"] --> W2{"result == null: null or undefined, no extra CA file?"}
    W2 -->|"yes"| W3["OK: null, nothing is written"]
    W2 -->|"no"| W4["the file: the folder and BUNDLE_FILE, extra-ca-bundle.pem"]
    W4 --> W5["writeFileAtomic of the file and bundleText of result: before, system and the certificates, see src/paths.js:<br/>mode 0600, through a temporary file and a rename, so no reader sees a part"]
    W5 -->|"OK"| W6["OK: the path of the file"]
    W5 -->|"throws"| W7["THROWS it: the caller rejects, as for a folder that cannot be made"]
    R1["removeBundle of a folder"] --> R2["rm of the folder and BUNDLE_FILE, nothing when it is not there"]
    R2 -->|"OK"| R3["done"]
    R2 -->|"throws, such as a folder in its place"| R4["nothing more: never thrown"]
```

`start` writes the bundle into its session folder after it emptied it and before any target opens, and removes it in its cleanup, since `clearSession` removes `session.json` alone; `doctor` writes it into the session folder of its temporary folder, which it removes whole at the end. A bundle that `removeBundle` could not remove is gone at the next `start`, which empties its session folder first.

## src/kinds/engines/command.js

The command engine runs one client program on behalf of a brokered kind: the custom `command` kind today, `postgres`, `mysql`, `mongodb` and `kafka` later. It never starts a shell: the program gets an argument array. `WORK_FOLDER` is `run`, the folder under the state folder that holds one working folder per call. A stream whose program it stopped at the read limit did not end on its own, so its cut line is the one of `fitBrokered` (see "fitBrokered: a stream of a brokered call" in the `src/tools.js` section). `run` of `src/exec.js` does the spawning, with its `signal`, `stopAtLimit` and `input` options: a kind whose client reads the statement on standard input gives it as `input`, never as a word of the command line.

### workRoot

```mermaid
flowchart TD
    W1["workRoot of env"] --> W2["the folder run under stateDir of env"]
    W2 --> W3["ensureDir: created with mode 0700, or set to 0700"]
    W3 -->|"throws, a file is in the way"| E2["THROW: the error of mkdir"]
    W3 --> W4{"lstat: a real folder, not a link?"}
    W4 -->|"no"| E1["THROW: the working folder root is not a folder"]
    W4 -->|"yes"| W5["OK: the folder"]
```

### runClient

A throw of `runClient` reaches `answerCall` of `src/tools.js`, which refuses the call as `call failed`.

```mermaid
flowchart TD
    R1["runClient of program, fixedArgs, words, env, childEnv, folderPaths, homeInWorkFolder, timeoutMs, maxBytes, signal, input"] --> R2["mkdtemp: a new folder cmd-XXXXXX in workRoot, a throw ends the call"]
    R2 --> R3["chmod 0700"]
    R3 --> R3b["folderPaths: each NAME and FILE gives the entry NAME, the path of FILE inside the new folder, the file is not created"]
    R3b --> R3c{"homeInWorkFolder?"}
    R3c -->|"yes"| R3d["the entry HOME is the new folder, over any other HOME"]
    R3c -->|"no"| R4
    R3d --> R4["run of the program with fixedArgs then words, each one argument, no shell"]
    R4 --> R5["options: env is minimalEnv of env, childEnv, the folderPaths entries and HOME when asked, with own false, so only PATH, HOME, LANG, LC_ALL, TMPDIR and those entries reach the child. cwd the new folder, the limits, the signal, stopAtLimit true, and input: the text on standard input, /dev/null without it"]
    R5 --> R6{"spawnError?"}
    R6 -->|"yes"| R7["exit code null, no stdout, stderr: could not start the program: the message, not timed out, not truncated"]
    R6 -->|"no"| R8["exit code, stdout, stderr, truncated and cutOff as run gave them"]
    R8 --> R9{"run timed out, or the signal was aborted?"}
    R9 -->|"yes"| R10["timedOut true"]
    R9 -->|"no"| R11["timedOut false"]
    R3 -->|"throws"| F1
    R7 --> F1["finally, in every case: rmSync of the folder, recursive and forced"]
    R10 --> F1
    R11 --> F1
    F1 --> F2["OK: exitCode, stdout, stderr, timedOut, truncated, cutOff"]
```

The signal fires at the call's time limit and when the session stops: `run` kills the process group at once and the folder is removed when `run` returns. A folder that a killed `start` left behind is removed by `reapStale` of the command kind at the next start.

## src/kinds/command/index.js

The custom `command` kind: one client program the user names in the inventory, with fixed arguments, secrets in the child's environment and an allow list. It is brokered: `perform` runs the program through `runClient`. Its names are `command` for the key, the flag and the word, `cmd` for the label; its tool is `command_exec` with `command` as a string. The `mcp` kind checks and finds the program of a local MCP server the same way: it imports `checkProgram`, `resolveProgram` and `LOADER_PREFIXES` (`LD_` and `DYLD_`, the names of variables that change how programs are loaded, refused in `env`).

### command entries: validate, checkProgram and checkArgs

```mermaid
flowchart TD
    V1["validate of an entry"] --> V2["checkKeys: name, program, args, env, description, allow, review"]
    V2 --> P1["checkProgram"]
    P1 --> P2{"a string of at most 1024 bytes without control characters?"}
    P2 -->|"no"| E1["ERROR: program: must be an absolute path, a path that starts with ~/,<br/>or a program name of letters, digits and _ . + - that is looked up on PATH"]
    P2 -->|"yes"| P3{"a plain name: a letter, digit, _ or + first, then letters, digits and _ . + -?"}
    P3 -->|"yes"| P4["kept as written, looked up when the target opens"]
    P3 -->|"no"| P5["withHome: a leading ~/ becomes the home folder"]
    P5 --> P6{"absolute?"}
    P6 -->|"no"| E1
    P6 -->|"yes"| P7["path.resolve of it"]
    P4 --> A1["checkArgs"]
    P7 --> A1
    A1 --> A2{"absent?"}
    A2 -->|"yes"| A3["no fixed arguments"]
    A2 -->|"no"| A4{"a list of at most 50 strings, each at most 1024 bytes and without control characters?"}
    A4 -->|"no"| E2["ERROR: args: must be a list of at most 50 strings, each at most 1024 bytes and without control characters"]
    A4 -->|"yes"| A5["each through withHome, else as written"]
    A3 --> V3["continues in: checkEnv"]
    A5 --> V3
```

### checkEnv and checkCommandAllow

```mermaid
flowchart TD
    Y1["comes from: checkArgs"] --> N1{"env absent?"}
    N1 -->|"yes"| N2["no variables"]
    N1 -->|"no"| N3{"an object of at most 50 entries?"}
    N3 -->|"no"| E1["ERROR: env: must be an object of at most 50 variables, each fromEnv NAME"]
    N3 -->|"yes"| N4["for each entry, at is env and the name clipped to 64 as JSON in square brackets"]
    N4 --> N5["checkSecretVariable of the child name: capitals, digits and _, not KSPROXY_, not PATH, HOME, LANG,<br/>NODE_OPTIONS or another variable the session needs"]
    N5 --> N6{"starts with LD_ or DYLD_?"}
    N6 -->|"yes"| E2["ERROR: NAME changes how programs are loaded, name another variable"]
    N6 -->|"no"| N7{"the value an object with exactly the key fromEnv?"}
    N7 -->|"no"| E3["ERROR: must be fromEnv NAME"]
    N7 -->|"yes"| N8["checkSecretVariable of the source name at .fromEnv, kept as the source of the child name"]
    N2 --> L1["checkCommandAllow"]
    N8 --> L1
    L1 --> L2{"allow is any?"}
    L2 -->|"yes"| E4["ERROR: allow: any is not supported for command targets, list the commands"]
    L2 -->|"no"| L3["checkAllow without any: absent is empty, rules are checked and regex rules compiled"]
    L3 --> LA["each regex rule: see checkCommandAllow, lookarounds"]
    LA --> L4["checkReview without programs"]
    L4 --> L5["OK: kind command, name, program, args, env as child to source names, description or empty, allow, review"]
```

### checkCommandAllow, lookarounds

`writtenInPattern` would count a flag that the owner wrote inside a lookaround, such as `(?!--force)`, as written by the rule, and so allow it elsewhere. A regex rule with a lookaround is therefore an inventory error on a command target. The kafka kind uses `matchCommandRule` too, and refuses the same rules in `checkKafkaAllow` with this `hasLookaround`.

```mermaid
flowchart TD
    K1["a regex rule at index N of allow"] --> K2["hasLookaround of regexSource"]
    K2 --> K3{"next character a backslash?"}
    K3 -->|"yes"| K4["skip it and the character after it"]
    K3 -->|"no"| K5{"an open square bracket?"}
    K5 -->|"yes"| K6["skip to the close square bracket that is not escaped, or to the end, and past it"]
    K5 -->|"no"| K7{"here starts one of LOOKAROUNDS: open bracket and question mark, then equals, bang, or angle bracket and equals or bang?"}
    K7 -->|"yes"| E5["ERROR: allow N: a regex rule of a command target may not use a lookaround, because ksproxy could not tell which options the rule allows"]
    K7 -->|"no"| K8["next character"]
    K4 --> K9{"past the end?"}
    K6 --> K9
    K8 --> K9
    K9 -->|"no"| K3
    K9 -->|"yes"| K10["OK: no lookaround, the rule is kept"]
```

### resolveProgram, isExecutableFile and ownFolders

`resolveProgram` runs when the target opens (`open`) and in `ksproxy check` (`forCheck`), with the environment of that command.

```mermaid
flowchart TD
    R1["resolveProgram of program and env"] --> R2{"absolute?"}
    R2 -->|"no, a name"| R3["the absolute entries of PATH, none when PATH is unset, relative entries skipped"]
    R3 --> R4{"an entry where the name is an executable file?"}
    R4 -->|"no"| E1["FAIL: program NAME was not found on PATH"]
    R4 -->|"yes"| R6["the first one"]
    R2 -->|"yes"| R5{"isExecutableFile?"}
    R5 -->|"no"| E2["FAIL: program PATH is not an executable file"]
    R5 -->|"yes"| R6
    R6 --> R7["the path and its real path by realish"]
    R7 --> R8{"either inside ownFolders by isInside: the root state folder, every project included,<br/>and the config folder, as written and resolved?"}
    R8 -->|"yes"| E3["FAIL: program PATH is inside ksproxy's own folders"]
    R8 -->|"no"| R9["OK: the absolute path that will run"]
    X1["isExecutableFile of a path"] --> X2{"stat says a file, and access says executable?"}
    X2 -->|"yes"| X3["true"]
    X2 -->|"no, or stat or access throws"| X4["false"]
```

### decide: decideCommand

```mermaid
flowchart TD
    D1["decideCommand of the target and the command"] --> D2["tokenizeSshCommand: plain words only"]
    D2 -->|"throws"| R1["REFUSE: the tokenizer's reason and short text, for example character X not allowed, starts with -, empty command"]
    D2 --> D3{"a word that starts with - and equals one of the target's fixed arguments?"}
    D3 -->|"yes"| R2["REFUSE: WORD repeats an option the user fixed for this target, short: repeats a fixed option, never reviewed"]
    D3 -->|"no"| D4["decide of allowlist with the words, the target's allow and matchCommandRule"]
    D4 --> D5["OK: the decision with the words as argv: allowed with its rule, or not on allowlist, unmatched, for the reviewer"]
```

### matchCommandRule and writtenInPattern

A regex rule cannot allow a word that starts with `-` unless the pattern writes that word whole, so that a flag is always the user's own text, as for word rules.

```mermaid
flowchart TD
    M1["matchCommandRule of the words and one rule"] --> M2["matchRuleDetail: a star never matches a word that starts with -"]
    M2 --> M3{"no match?"}
    M3 -->|"yes"| M4["false"]
    M3 -->|"no"| M5{"a regex rule?"}
    M5 -->|"no"| M6{"every word that ... took is not starting with -?"}
    M6 -->|"yes"| M7["true"]
    M6 -->|"no"| M4
    M5 -->|"yes"| M8{"each word that starts with - is writtenInPattern of the pattern?"}
    M8 -->|"yes"| M7
    M8 -->|"no"| M4
    W1["writtenInPattern of word and pattern"] --> W0["skippableGroups of the pattern"]
    W0 --> W2{"an occurrence of the word in the pattern text?"}
    W2 -->|"no more"| W3["false"]
    W2 -->|"yes"| WS{"inside a group of skippableGroups?"}
    WS -->|"yes, the match may skip it"| W2
    WS -->|"no"| W4{"before it: the start, a space, an open bracket, the group opener ?:, a bar or a caret?"}
    W4 -->|"no"| W2
    W4 -->|"yes"| W5{"after it: the end, a space, a close bracket, a bar or a dollar?"}
    W5 -->|"no"| W2
    W5 -->|"yes"| W6["true"]
```

A flag inside a group that a quantifier allows zero times, such as `(?: --force){0}` or `( --json)?`, may be skipped by the match while another part of the pattern takes the agent's word, so it does not count as written. An optional flag is written as two alternatives instead: `regex(stats|stats --json)`.

```mermaid
flowchart TD
    G1["skippableGroups of the pattern: a stack of open brackets, each character in turn"] --> G2{"what is it?"}
    G2 -->|"a backslash"| G3["skip it and the character after it"]
    G2 -->|"an open square bracket"| G4["skip the class to its closing square bracket that is not escaped"]
    G2 -->|"an open bracket"| G5["push its place"]
    G2 -->|"a close bracket, which closes a group as the rule compiled"| G6{"ZERO_TIMES right after it: a question mark, a star, or a brace whose least count is 0?"}
    G6 -->|"yes"| G7["the span from the last open bracket to here is skippable"]
    G6 -->|"no"| G8["pop the open bracket only"]
    G3 --> G9["the spans when the pattern ends"]
    G4 --> G9
    G5 --> G9
    G7 --> G9
    G8 --> G9
```

### The session: secrets, reapStale, openingMessage, open, record, forCheck and hint

```mermaid
flowchart TD
    S1["secrets of a target"] --> S2["env: each source name of env once, files: none"]
    K1["reapStale of env"] --> K2["rmSync of the folder run under stateDir, the state folder of this session, recursive and forced, no line"]
    O1["openingMessage"] --> O2["the program, N fixed arguments, then envText"]
    O2 --> O3{"envText: any variables?"}
    O3 -->|"no"| O4["no secrets"]
    O3 -->|"yes"| O5["secrets, then each child name, with from SOURCE when the names differ"]
    P1["open of the target with the env of start"] --> P2["resolveProgram"]
    P2 --> P3{"an error?"}
    P3 -->|"yes"| P4["FAIL: the error, the target is skipped"]
    P3 -->|"no"| P5["OK: the absolute program as an extra"]
    R1["record"] --> R2["kind, name, description, allow, the resolved program, args, env with names only, state up, review true when reviewed"]
    C1["forCheck"] --> C2{"resolveProgram gives an error?"}
    C2 -->|"yes"| C3["refusal: the error"]
    C2 -->|"no"| C4["the target with the resolved program"]
    H1["hint"] --> H2{"a description?"}
    H2 -->|"yes"| H3["the program, a dash and the description"]
    H2 -->|"no"| H4["the program"]
    M1["downMessage and backMessage"] --> M2["the call service is not answering, the call service is back"]
```

### doctor

What `ksproxy doctor` asks of an opened command target, `{ kind, target, program }`. The program is looked up again as `open` does; nothing is run, and the environment secrets are not read.

```mermaid
flowchart TD
    D1["doctor of the opened target and the context env"] --> D2{"resolveProgram of the program and env gives an error?"}
    D2 -->|"no"| D3["OK: ok true, detail program found"]
    D2 -->|"yes"| D4["ok false, detail that error,<br/>control characters made spaces, at most 300 characters"]
```

### perform, the tool and the notes

```mermaid
flowchart TD
    P1["perform of the recorded target, the decision, env, secrets, timeoutMs, maxBytes, signal"] --> P2["childEnv: each child name with the value of its source from the secrets"]
    P2 --> P3["runClient with the recorded program, the fixed args, the decision's words, env, childEnv, the limits and the signal"]
    P3 --> P4["OK: its result. answerCall hides every secret value in it before the cut"]
    T1["tool command_exec: nameKey target, detailKey command, a string"] --> T2["toolBullet: command_exec with target, command and timeout_seconds, run one allowlisted command of a command target"]
    N1["agentSection"] --> N2["the heading with the target name, then a dash and the description only when there is one, the tool with the target name, the program and fixed arguments are not shown"]
    N2 --> N3["the allowed commands by describeAllow, plain words only and no shell, wildcards never match a word that starts with -, a flag only where a rule writes it or the reviewer approves a call that no rule matches,<br/>a repeated fixed option is refused, an empty folder and a small environment, the output limit,<br/>ksproxy does not know the program"]
    N3 --> N4{"reviewed?"}
    N4 -->|"yes"| N5["REVIEWED"]
    N4 -->|"no"| N6["nothing more"]
```

### Short reasons in the log

| Short reason | Where |
| --- | --- |
| `repeats a fixed option` | `decideCommand`: a word that starts with `-` equals one of the target's fixed arguments |

## src/kinds/engines/doctor.js

How the answer of a doctor check is made. A kind runs its one fixed, read-only request through its own engine (`send`, `runClient` or `exchange`) and gives the result to one function here, which makes `{ ok, detail }`. A detail is short and plain, and never holds a secret value: the texts it can hold are fixed by this file, or are the one name a good answer carries, which `shown` cleans and hides. `DOCTOR_MAX_BYTES` (16384) is the most a check reads of the answer. It imports `hideSecrets` of the http engine and `clip`.

### shown, hiddenOf, answer, reasonOf and stopped

```mermaid
flowchart TD
    S1["shown of a text and the hidden texts"] --> S2["hideSecrets: every place that a hidden text covers becomes hidden in brackets"]
    S2 --> S3["each control character and each run of white space becomes one space, the ends are trimmed"]
    S3 --> S4["OK: the text cut at 160 characters"]
    H1["hiddenOf of secrets and forms"] --> H2["OK: every secret value, then the forms the kind hides with them"]
    A1["answer of hidden"] --> A2["OK: a function of a flag and a text that gives ok and shown of the text"]
    R1["reasonOf of a text"] --> R2{"the text tells of a refused login?"}
    R2 -->|"yes"| R3["OK: authentication failed"]
    R2 -->|"no"| R4{"the word refused?"}
    R4 -->|"yes"| R5["OK: connection refused"]
    R4 -->|"no"| R6{"the text tells of a connection that could not be made?"}
    R6 -->|"yes"| R7["OK: could not connect"]
    R6 -->|"no"| R8["OK: null, no short reason"]
    T1["stopped of the signal"] --> T2{"the signal aborted, so Ctrl-C?"}
    T2 -->|"yes"| T3["OK: stopped"]
    T2 -->|"no"| T4["OK: timed out"]
```

### httpVerdict

```mermaid
flowchart TD
    V1["httpVerdict of the result of send, the request, describe, hidden and the signal"] --> V2{"timedOut?"}
    V2 -->|"yes"| V3["FAIL: stopped or timed out"]
    V2 -->|"no"| V4{"exit code not 0?"}
    V4 -->|"yes"| V5{"a status line in the output?"}
    V5 -->|"no, the service was not reached"| V12{"the result has a reason, a text that is not empty, from reachReason?"}
    V12 -->|"yes"| V13["FAIL: could not connect: the reason, such as the server's certificate is not trusted"]
    V12 -->|"no"| V6["FAIL: could not connect"]
    V5 -->|"yes"| V7["FAIL: HTTP status from the request, with authentication failed added for 401 and 403. Never the body"]
    V4 -->|"no"| V8["describe of the JSON body after the head, null when it does not parse or throws"]
    V8 --> V9{"a detail?"}
    V9 -->|"no"| V10["FAIL: HTTP status from the request, but the answer was not as expected"]
    V9 -->|"yes"| V11["OK: the detail"]
```

### clientVerdict and respVerdict

```mermaid
flowchart TD
    C1["clientVerdict of the result of runClient, name, describe, hidden and the signal"] --> C2{"timedOut?"}
    C2 -->|"yes"| C3["FAIL: stopped or timed out"]
    C2 -->|"no"| C4{"stderr starts with could not start the program?"}
    C4 -->|"yes"| C5["FAIL: NAME could not be started"]
    C4 -->|"no"| C6{"exit code not 0?"}
    C6 -->|"yes"| C7["FAIL: reasonOf of stderr, else NAME exited with code N. Never the output"]
    C6 -->|"no"| C8["describe of stdout, null when it throws"]
    C8 --> C9{"a detail?"}
    C9 -->|"no"| C10["FAIL: NAME gave an answer that was not as expected"]
    C9 -->|"yes"| C11["OK: the detail"]
    P1["respVerdict of the result of exchange, hidden and the signal"] --> P2{"timedOut?"}
    P2 -->|"yes"| P3["FAIL: stopped or timed out"]
    P2 -->|"no"| P4{"exit code 0?"}
    P4 -->|"yes"| P5{"the reply is PONG?"}
    P5 -->|"yes"| P6["OK: PONG"]
    P5 -->|"no"| P7["FAIL: the server did not answer PONG"]
    P4 -->|"no"| P8["FAIL: reasonOf of stderr and stdout, else the server answered with an error. Never the server text"]
```

## src/kinds/engines/http-service.js

What the two brokered kinds `elasticsearch` and `rabbitmq` share. A kind gives its names, its sample, its notes and one function, `fixedRefusal`; `httpServiceKind` builds the kind object from them and everything else is common. It imports the http engine for the reader, the words, the matching, the auth helpers and `send`, and the custom `http` kind only for `checkInput` and the audit functions of the tool, which are the same for every kind that takes a method and a path. The inventory field for the address is `url`, and the validated target keeps it as `baseUrl`, as the engine knows it. `plainSegment` is the way a fixed refusal reads a path segment: percent-encodings decoded and lower case, so that `_b%75lk` and `_BULK` are `_bulk`.

### readAuth, engineAuth, headersOf and authText

```mermaid
flowchart TD
    A1["readAuth of entry and where"] --> A2{"apiKeyEnv given together with userEnv or passwordEnv?"}
    A2 -->|"yes"| E1["ERROR: WHERE: give userEnv and passwordEnv, or apiKeyEnv, not both"]
    A2 -->|"no"| A3{"exactly one of userEnv and passwordEnv given?"}
    A3 -->|"yes"| E2["ERROR: WHERE: userEnv and passwordEnv must be given together"]
    A3 -->|"no"| A4{"apiKeyEnv given?"}
    A4 -->|"yes"| A5["checkSecretVariable of apiKeyEnv at WHERE: apiKeyEnv, holding the API key"]
    A5 --> O1["OK: apiKeyEnv with the variable name"]
    A4 -->|"no"| A6{"userEnv given, so passwordEnv too?"}
    A6 -->|"no"| O2["OK: null, no auth header"]
    A6 -->|"yes"| A7["checkSecretVariable of userEnv, holding the user name, then of passwordEnv, holding the password"]
    A7 --> O3["OK: basicUserEnv and basicPasswordEnv with the variable names"]
```

```mermaid
flowchart TD
    G1["engineAuth of auth"] --> G2{"an apiKeyEnv form?"}
    G2 -->|"yes"| G3["a header form with the same variable, so authProblem checks it is printable ASCII"]
    G2 -->|"no"| G4["the auth as it is: basic or null"]
    H1["headersOf of auth and the secrets"] --> H2{"an apiKeyEnv form?"}
    H2 -->|"yes"| H3["authorization: ApiKey and the key"]
    H2 -->|"no"| H4["authHeader of the engine: none, or authorization Basic and base64 of user, colon, password"]
    T1["authText of auth"] --> T2["no auth, or API key from VAR, or basic auth from VAR and VAR"]
```

### checkRules and plainSegment

```mermaid
flowchart TD
    C1["checkRules of allow, where, the example rule and pathOptions"] --> C2{"allow a list?"}
    C2 -->|"no, any"| C3["OK: nothing to check"]
    C2 -->|"yes"| C4{"a word rule at index N for which splitRule with pathOptions gives null?"}
    C4 -->|"yes"| E1["ERROR: WHERE: allow index N: a rule is a method and a path, for example EXAMPLE, and may end in +body to allow a JSON body"]
    C4 -->|"no, regex rules were compiled by checkAllow"| C3
    P1["plainSegment of a segment"] --> P2["each percent and two hex digits becomes that character, then lower case"]
    P2 --> P3["OK: _b%75lk and _BULK both give _bulk, so an encoding cannot hide a word from a fixed refusal,<br/>and %2F gives a lone slash, which is no word a fixed refusal looks for"]
```

### httpServiceKind, validate

`pathOptions` is `vhostSegment` true only when the spec sets `vhostSegment` to true, as `rabbitmq` does; `elasticsearch` does not, so its reader and its rules are those of the custom `http` kind. `matchKindRule` is `matchRequestRule` with `pathOptions`.

```mermaid
flowchart TD
    K1["httpServiceKind of spec"] --> K2{"spec.vhostSegment is true?"}
    K2 -->|"yes, rabbitmq"| K3["pathOptions: vhostSegment on, for the reader, the rules and the matching"]
    K2 -->|"no, elasticsearch"| K4["pathOptions: vhostSegment off, the reader and the rules as for the http kind"]
    V1["validate of an entry"] --> V2["checkKeys: name, url, userEnv, passwordEnv, description, allow, review, and apiKeyEnv only when the kind has apiKey"]
    V2 --> V3["validateBaseUrl of url at WHERE: url, in the engine section"]
    V3 --> V4["readAuth"]
    V4 --> V5["checkAllow, then checkRules with the kind's example and pathOptions, then checkReview without programs"]
    V5 --> V6["OK: the kind, name, baseUrl with a trailing slash, auth or null, description or empty, allow, review"]
    S1["secrets of a target"] --> S2["authSecrets of engineAuth of its auth, in the engine section"]
    N1["openingMessage"] --> N2["the base URL, a comma, then authText"]
    X1["ruleWarnings of a target, for start and check"] --> X2["allowWarnings of its allow list, then plainHttpWarnings of baseUrl at the field url, in the src/checks.js section"]
    O1["open of the target with its secrets"] --> O2{"authProblem of engineAuth gives a problem?"}
    O2 -->|"yes"| O3["FAIL: VAR holds a character that is not allowed, the target is skipped"]
    O2 -->|"no"| O4["OK: nothing to hold open"]
    R1["record"] --> R2["kind, name, description, allow, baseUrl, auth with the variable names only, state up, review true when reviewed"]
    H1["hint"] --> H2["the host of the base URL, and a dash and the description when there is one"]
    U1["tunnelTo of a target"] --> U2["urlAddress of baseUrl, in the engine section: host and port, 80 or 443 when none is written"]
    C1["tunnelChecksCertificate of a target"] --> C2{"baseUrl is https?"}
    C2 -->|"yes"| C3["true: the certificate is always checked, against the real host"]
    C2 -->|"no"| C4["false: the WARN line of the route, never a refusal"]
    M1["downMessage and backMessage"] --> M2["the call service is not answering, the call service is back"]
```

### httpServiceKind, decide and perform

```mermaid
flowchart TD
    D1["decide of the target and the request"] --> D2["readRequest with pathOptions, in the engine section"]
    D2 -->|"throws"| R1["REFUSE: the reader's reason and short text"]
    D2 --> D3["fixedRefusal of the kind on the request"]
    D3 -->|"a refusal"| R2["REFUSE: its reason and short text, no unmatched flag, so no reviewer is asked, whatever the rules and the target say"]
    D3 -->|"null"| D4["requestWords, then decide of allowlist with the target's allow and matchKindRule"]
    D4 --> D8["argv: reviewWords, the words with the query words after them"]
    D8 --> D5{"allowed, or no body sent?"}
    D5 -->|"yes"| D6["OK: the decision with argv"]
    D5 -->|"no"| D7["OK: the refusal with argv and notReviewed: a request with a body is not sent to the reviewer, who cannot see the body"]
    P1["perform of the target, the decision and the call context"] --> P2["readRequest of the input with pathOptions again, the same request that was decided"]
    P2 --> P3["headersOf the auth and the secrets, then send with the base URL, the request, the limits, the signal and connectOf of the opened entry: through its tunnel when it has one"]
    P3 --> P4["OK: the result of send as it is, nothing hidden here"]
    H1["hiddenForms of the target and the secrets"] --> H2["encodedForms of engineAuth of the auth: the base64 credential of basic auth, and jsonBodyForms of the secret values and of that credential: each as a JSON body shows it"]
```

### httpServiceKind, the notes and the tool

```mermaid
flowchart TD
    N1["agentSection"] --> N2["the heading with the title and the description, the tool with the target name, the allowed requests by describeAllow"]
    N2 --> N3{"allow is a list?"}
    N3 -->|"yes"| N4["how a rule is split into words, taken from the example rule, what star and three dots match, +body,<br/>and that the query is not checked against the rules"]
    N3 -->|"no"| N5["no rule note"]
    N4 --> N8{"pathOptions has vhostSegment on?"}
    N5 --> N8
    N8 -->|"yes"| N9["the vhostNote of the kind: how the default virtual host is written, with an example"]
    N8 -->|"no"| N6
    N9 --> N6["the refusedNote of the kind, then: these are refused whatever the rules say, and a reviewer cannot allow them"]
    N6 --> N7["no headers, no redirects, QUERY_NOTE of the http kind, what the reply holds, then REVIEWED when reviewed. The base URL is not shown"]
    T1["tool: name, nameKey target, detailKey request, detailShape object"] --> T2["auditedDetail, detailText and checkInput of the custom http kind, the input schema of http_request,<br/>the name and the description of the kind"]
```

### doctor

The doctor check of the two http kinds. The kind's spec gives `doctorPath` and `doctorDescribe`; the request is always GET of that path, never a rule or anything of the agent. It reads only the target and the tunnel of the entry, so it is also the trial at `start`, which runs before `open` on `{ kind, target }` and the tunnel.

```mermaid
flowchart TD
    D1["doctor of opened and the context"] --> D2["readRequest of GET and the path of the spec, with pathOptions"]
    D2 --> D3["send to the base URL with the headers of the target, the time limit of the context, 16 KiB at most, the signal and connectOf of the entry: through its tunnel when it has one"]
    D3 --> D4["httpVerdict with GET and the path as the request, the describe of the spec, and the hidden texts: the secret values and the base64 forms of the credential"]
    D4 --> D5["OK or FAIL: ok and a short detail"]
```

## src/kinds/elasticsearch/index.js

The `elasticsearch` kind: key `elasticsearch`, flag `es`, label `es`, tool `elasticsearch_request`, built by `httpServiceKind` with `apiKey` on, so an entry may name `userEnv` with `passwordEnv`, or `apiKeyEnv` (sent as `authorization: ApiKey VALUE`), or neither. `fixedRefusal` runs in `decide` after the reader and before any rule, so no rule, no `...`, no `regex(...)`, no reviewer and no `ksproxy check` can allow what it refuses. Segments are compared with `plainSegment`. `refused` builds the answer: the reason is a sentence that says what is refused and ends with `is refused for every elasticsearch target, whatever the rules say.`, and the short text is for the log.

### segmentRefusal

```mermaid
flowchart TD
    S1["segmentRefusal of the method and the plain segments"] --> S2["for each segment in order, with the segments after it"]
    S2 --> S3{"one of _bulk, _delete_by_query, _update_by_query, _reindex, _scripts, _snapshot, _security, _ingest, _ilm, _slm, _license, _xpack?"}
    S3 -->|"yes"| R1["REFUSE: WORD refused, for example _bulk refused, the reason names the word"]
    S3 -->|"no"| S4{"_nodes, and a later segment is shutdown?"}
    S4 -->|"yes"| R2["REFUSE: node shutdown refused, shutting a node down"]
    S4 -->|"no"| S5{"_nodes, and a later segment is reload_secure_settings?"}
    S5 -->|"yes"| R3["REFUSE: secure settings reload refused, reloading secure settings"]
    S5 -->|"no"| S6{"_cluster with a method other than GET, and a later segment is settings?"}
    S6 -->|"yes"| R4["REFUSE: cluster settings change refused, changing cluster settings"]
    S6 -->|"no"| S7{"_cluster with a method other than GET, and a later segment is reroute?"}
    S7 -->|"yes"| R5["REFUSE: cluster reroute refused, rerouting shards"]
    S7 -->|"no"| S8["next segment"]
    S8 --> S9["OK: null when no segment is refused"]
```

### fixedRefusal and scanBody

```mermaid
flowchart TD
    F1["fixedRefusal of the method, the segments, the query and the body text"] --> F2["plainSegment of each segment, then segmentRefusal"]
    F2 --> F3{"refused?"}
    F3 -->|"yes"| F0["REFUSE: as segmentRefusal says"]
    F3 -->|"no"| Q1{"a query name that is source or source_content_type in lower case, BODY_PARAMS?"}
    Q1 -->|"yes"| Q2["REFUSE: body in query refused, the query name NAME. Elasticsearch reads source as the request body"]
    Q1 -->|"no"| F4{"DELETE and the first segment is _all?"}
    F4 -->|"yes"| R1["REFUSE: delete of _all refused, DELETE on _all"]
    F4 -->|"no"| F5{"DELETE and at most one segment, an index or the root?"}
    F5 -->|"yes"| R2["REFUSE: index delete refused, DELETE on an index"]
    F5 -->|"no"| D1{"DELETE and a segment is _data_stream?"}
    D1 -->|"yes"| D2["REFUSE: data stream delete refused, DELETE on _data_stream"]
    D1 -->|"no"| F5a{"READ_ONLY_SEGMENTS: any segment is _mapping, _mappings or _settings and the method is not GET or HEAD?"}
    F5a -->|"yes"| R3a["REFUSE: read-only endpoint, METHOD on a path with a WORD segment"]
    F5a -->|"no"| F6{"SEARCH_ENDS: the last segment is _search, _count or _msearch and the method is not GET, HEAD or POST?"}
    F6 -->|"yes"| R3["REFUSE: read-only endpoint, METHOD on a path that ends in WORD"]
    F6 -->|"no"| F7{"a body?"}
    F7 -->|"no"| O1["OK: null, the rules decide"]
    F7 -->|"yes"| F8["scanBody of the parsed body"]
    F8 --> F9{"deep?"}
    F9 -->|"yes"| R4["REFUSE: body too deep, a body nested more than 32 levels"]
    F9 -->|"no"| F10{"a key found?"}
    F10 -->|"remove_index in any letter case"| R6["REFUSE: index delete refused, a remove_index key in the body, which deletes an index"]
    F10 -->|"another key"| R5["REFUSE: script in body refused, a KEY key in the body, the key clipped to 64"]
    F10 -->|"no"| O1
```

```mermaid
flowchart TD
    B1["scanBody of the root value"] --> B2["a list of work, each a value and its depth, starting at depth 1, so a deep body costs no stack"]
    B2 --> B3{"work left?"}
    B3 -->|"no"| B4["OK: null, no forbidden key"]
    B3 -->|"yes"| B5{"the value an object or an array, not null?"}
    B5 -->|"no"| B3
    B5 -->|"yes"| B6{"deeper than 32?"}
    B6 -->|"yes"| B7["OK: deep"]
    B6 -->|"no"| B8{"an array?"}
    B8 -->|"yes"| B9["each item at the next depth joins the work"]
    B8 -->|"no"| B10{"isRefusedKey of a key: its lower-cased name holds script, or is runtime_mappings, runtime or remove_index?"}
    B10 -->|"yes"| B11["OK: that key name"]
    B10 -->|"no"| B12["each value at the next depth joins the work"]
    B9 --> B3
    B12 --> B3
```

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `WORD refused` | a segment is one of `_bulk`, `_delete_by_query`, `_update_by_query`, `_reindex`, `_scripts`, `_snapshot`, `_security`, `_ingest`, `_ilm`, `_slm`, `_license`, `_xpack`, the word in place of WORD |
| `node shutdown refused` | `_nodes`, then `shutdown` in a later segment, any method |
| `secure settings reload refused` | `_nodes`, then `reload_secure_settings` in a later segment, any method |
| `cluster settings change refused` | `_cluster`, then `settings` in a later segment, a method other than GET |
| `cluster reroute refused` | `_cluster`, then `reroute` in a later segment, a method other than GET |
| `delete of _all refused` | DELETE with `_all` as the first segment |
| `index delete refused` | DELETE with no segment or one, or a body with a key `remove_index`, in any letter case, at any depth |
| `data stream delete refused` | DELETE on a path with a `_data_stream` segment |
| `read-only endpoint` | a method other than GET, HEAD or POST on a path ending in `_search`, `_count` or `_msearch`, or a method other than GET or HEAD on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere in it |
| `script in body refused` | a body with a key whose lower-cased name holds `script`, or is `runtime_mappings` or `runtime`, at any depth |
| `body too deep` | a body nested more than 32 levels |
| `body in query refused` | a query name `source` or `source_content_type`, in any letter case |

### doctor

The check is `GET /_cluster/health`. A good answer is a JSON body whose status is 1 to 16 lower case letters, and the detail is `cluster` and the status, for example `cluster green`. A red cluster still answers, so it is OK. Any other body is a failure.

## src/kinds/rabbitmq/index.js

The `rabbitmq` kind: key `rabbitmq`, flag `mq`, label `mq`, tool `rabbitmq_request`, built by `httpServiceKind` without `apiKey`, so an entry names `userEnv` with `passwordEnv`, or neither. It speaks the management HTTP API only. `fixedRefusal` runs in `decide` after the reader and before any rule, so no rule, no `...`, no `regex(...)`, no reviewer and no `ksproxy check` can allow what it refuses. Segments are compared with `plainSegment`. `refused` builds the answer as in the elasticsearch kind, with `rabbitmq` in the sentence. The first segment after `api` is the area. The kind sets `vhostSegment`, so the default virtual host `/` is addressed as the whole segment `%2F` or `%2f`, as in `GET /api/queues/%2F/orders`, and its word in the rules is `/%2F`; `vhostNote` tells the agent so. `plainSegment` reads that segment as a lone slash, which is never `api`, an area, `get`, `contents` or `publish`, so it neither hides nor sets off a fixed refusal: `POST /api/queues/%2F/q/get` is still a queue get, and `/%2F/api` is not an api path.

### fixedRefusal

```mermaid
flowchart TD
    F1["fixedRefusal of the method and the segments"] --> F2["plainSegment of each: the first, the area as the second, and the last"]
    F2 --> F3{"the first segment is not api, or there is none?"}
    F3 -->|"yes"| R1["REFUSE: not an api path, a path that does not start with /api"]
    F3 -->|"no"| F4{"the area is definitions and the method is not GET?"}
    F4 -->|"yes"| R2["REFUSE: definitions write refused, METHOD on /api/definitions"]
    F4 -->|"no"| F5{"the area is one of users, permissions, topic-permissions, user-limits, vhost-limits, parameters,<br/>global-parameters, policies, operator-policies, vhosts, auth, reset, and the method is not GET or HEAD?"}
    F5 -->|"yes"| R3["REFUSE: admin write refused, METHOD on /api/AREA"]
    F5 -->|"no"| F6{"the area is queues and the last segment is get?"}
    F6 -->|"yes"| R4["REFUSE: queue get refused, taking messages off a queue, any method"]
    F6 -->|"no"| F7{"the area is queues, the last segment is contents and the method is DELETE?"}
    F7 -->|"yes"| R5["REFUSE: queue purge refused, purging a queue"]
    F7 -->|"no"| F8{"the area is exchanges and the last segment is publish?"}
    F8 -->|"yes"| R6["REFUSE: publish refused, publishing a message, any method"]
    F8 -->|"no"| O1["OK: null, the rules decide"]
    A1["refused of what and short"] --> A2["the reason WHAT is refused for every rabbitmq target, whatever the rules say. and the short text"]
```

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `not an api path` | the first segment is not `api`, or the path is the root |
| `definitions write refused` | `definitions` as the area and a method other than GET |
| `admin write refused` | one of the admin areas and a method other than GET or HEAD |
| `queue get refused` | a path under `queues` that ends in `get`, any method |
| `queue purge refused` | DELETE on a path under `queues` that ends in `contents` |
| `publish refused` | a path under `exchanges` that ends in `publish`, any method |

### doctor

The check is `GET /api/whoami`. A good answer is a JSON body with a name that is a text that is not empty, and the detail is `user` and the name. When the name is the user name of the credential, `shown` hides it, so the detail is `user` and hidden in brackets. Any other body is a failure.

## src/kinds/engines/resp.js

The resp engine speaks the Redis protocol directly over TCP or TLS, so nothing has to be installed. It imports only `node:net` and `node:tls`. `streamConnector` gives `exchange` the `connect` hook of a target behind a tunnel: the tunnel's stream is the socket, with TLS over it when the target has `tls`. The http engine uses `streamConnector` too, for the socket of a tunnelled request and of the doctor check of an http target. The bytes a server sends and the words an agent chose are both hostile. `encodeCommand` writes one command; `ReplyReader` reads replies incrementally and strictly, with `readReply` as a one-shot form; `formatReply` prints a reply as the usual client does; `exchange` makes one call. A reply the reader refuses is a `ReplyError` (thrown by `refuse`), with `overflow` true when it passed the size limit. `MAX_DEPTH` is 32. `failure` builds the result of a failed call: exit code 1, no stdout, a fixed text on stderr. The result of a reply over the limit also says `truncated` and `ownStderr: true`: its stderr is the whole text that the exchange wrote, so the core shows it whole beside a stdout that lost its end (see `fitStreams` in the `src/tools.js` section).

### encodeCommand

```mermaid
flowchart TD
    E1["encodeCommand of words"] --> E2{"a non-empty array of strings?"}
    E2 -->|"no"| E3["THROW: a command is a non-empty list of strings"]
    E2 -->|"yes"| E4["star and the number of words, CRLF"]
    E4 --> E5["for each word: dollar and its length in UTF-8 bytes, CRLF, the bytes, CRLF"]
    E5 --> E6["OK: one Buffer. Every word is length-prefixed, so a CR or LF inside a word<br/>can never end the command or start another. The inline form is never written"]
```

### ReplyReader: push and the buffer

The reader keeps one buffer with a start and an end, and counts every byte the server sent.

```mermaid
flowchart TD
    C0["new ReplyReader of maxBytes and maxDepth"] --> C1["maxBytes not given: Infinity, no size limit. maxDepth not given: 32. The buffer starts empty, the stack empty"]
    P1["push of chunk"] --> P2{"bytes received so far plus the chunk over maxBytes?"}
    P2 -->|"yes"| P3["THROW ReplyError: the reply is larger than the output limit, overflow true"]
    P2 -->|"no"| P4{"start past half of the buffer?"}
    P4 -->|"yes"| P5["copy the unread bytes to the front, keep base, the bytes consumed before, and scanFrom in step"]
    P4 -->|"no"| P6{"the chunk does not fit after end?"}
    P5 --> P6
    P6 -->|"yes"| P7["a new buffer of twice the size, or just enough, the unread bytes copied in.<br/>The size comes from bytes received, never from a length the server wrote"]
    P6 -->|"no"| P8["copy the chunk after end"]
    P7 --> P8
    F1["fits of offset"] --> F2["true when base plus offset is at most maxBytes"]
```

### ReplyReader: element, the type byte and the line

```mermaid
flowchart TD
    L1["element"] --> L2{"no unread byte?"}
    L2 -->|"yes"| L0["INCOMPLETE"]
    L2 -->|"no"| L3{"the type byte one of + - : , number-sign ( _ for a line,<br/>dollar ! = for a blob, star percent ~ greater-than for an aggregate?"}
    L3 -->|"no"| R1["REFUSE: the reply has an unknown type byte 0xHH, the attribute type included"]
    L3 -->|"yes"| L4["look for CRLF from scanFrom, so no byte is searched twice"]
    L4 --> L5{"found?"}
    L5 -->|"no"| L6{"a length header and more than 21 bytes unread?"}
    L6 -->|"yes"| R2["REFUSE: a length is not a number"]
    L6 -->|"no"| L7["remember where to search on, INCOMPLETE"]
    L5 -->|"yes"| L8{"a line type?"}
    L8 -->|"yes"| L9["lineValue, then start moves past the line"]
    L8 -->|"no"| L10{"a blob type?"}
    L10 -->|"yes"| L11["blob"]
    L10 -->|"no"| L12["aggregate"]
```

### lineValue

```mermaid
flowchart TD
    V1["lineValue of type and line"] --> V2{"simple string or error?"}
    V2 -->|"yes"| V3{"a CR or an LF inside?"}
    V3 -->|"yes"| R1["REFUSE: a simple string or an error holds a line break"]
    V3 -->|"no"| V4["OK: simple or error, the bytes copied"]
    V2 -->|"no"| V5{"integer?"}
    V5 -->|"yes"| V6{"an optional sign and 1 to 20 digits?"}
    V6 -->|"no"| R2["REFUSE: an integer is not a number"]
    V6 -->|"yes"| V7["OK: integer, kept as text"]
    V5 -->|"no"| V8{"double?"}
    V8 -->|"yes"| V9{"a sign, then inf, nan or digits with a fraction and an exponent?"}
    V9 -->|"no"| R3["REFUSE: a double is not a number"]
    V9 -->|"yes"| V10["OK: double, as text"]
    V8 -->|"no"| V11{"boolean?"}
    V11 -->|"yes"| V12{"t or f?"}
    V12 -->|"no"| R4["REFUSE: a boolean is not t or f"]
    V12 -->|"yes"| V13["OK: true or false"]
    V11 -->|"no"| V14{"big number?"}
    V14 -->|"yes"| V15{"an optional sign and digits?"}
    V15 -->|"no"| R5["REFUSE: a big number is not a number"]
    V15 -->|"yes"| V16["OK: big, as text"]
    V14 -->|"no, a null"| V17{"the line empty?"}
    V17 -->|"no"| R6["REFUSE: a null holds data"]
    V17 -->|"yes"| V18["OK: null"]
```

### readLength and blob

```mermaid
flowchart TD
    N1["readLength of text and nullable"] --> N2{"a minus and digits, and not minus one where a null is allowed?"}
    N2 -->|"yes"| R1["REFUSE: a length is negative"]
    N2 -->|"no"| N3{"minus one, zero, or 1 to 18 digits without a leading zero?"}
    N3 -->|"no"| R2["REFUSE: a length is not a number"]
    N3 -->|"yes"| N4["the number, before anything is allocated from it"]
    B1["blob of type, text, body"] --> B2["readLength, nullable for a bulk string only"]
    B2 --> B3{"minus one?"}
    B3 -->|"yes"| B4["OK: null"]
    B3 -->|"no"| B5{"fits the header, the length and CRLF?"}
    B5 -->|"no"| B6["THROW ReplyError, overflow true, before the bytes arrive"]
    B5 -->|"yes"| B7{"all of it here?"}
    B7 -->|"no"| B8["INCOMPLETE, the header is read again next time"]
    B7 -->|"yes"| B9{"CRLF right after the data?"}
    B9 -->|"no"| R3["REFUSE: a bulk string does not end in CRLF"]
    B9 -->|"yes"| B10{"which type?"}
    B10 -->|"dollar"| B11["OK: bulk, the bytes copied"]
    B10 -->|"!"| B12["OK: error, a bulk error"]
    B10 -->|"="| B13{"at least 4 bytes, a colon fourth?"}
    B13 -->|"no"| R4["REFUSE: a verbatim string has no format"]
    B13 -->|"yes"| B14["OK: verbatim, the format and the text after the colon"]
```

### aggregate, read and readReply

The reader keeps the aggregates it is inside on a stack, so a reply split at any byte is read once.

```mermaid
flowchart TD
    A1["aggregate of kind, text, body"] --> A2["readLength, nullable for an array only, start moves past the header"]
    A2 --> A3{"minus one?"}
    A3 -->|"yes"| A4["OK: null"]
    A3 -->|"no"| A5["elements: the count, twice the count for a map"]
    A5 --> A6{"fits three bytes for each element?"}
    A6 -->|"no"| A7["THROW ReplyError, overflow true"]
    A6 -->|"yes"| A8{"no elements?"}
    A8 -->|"yes"| A9["OK: an empty array, map, set or push"]
    A8 -->|"no"| A10{"the stack already MAX_DEPTH, 32, deep?"}
    A10 -->|"yes"| R1["REFUSE: the reply is nested deeper than 32 levels"]
    A10 -->|"no"| A11["push a frame with the count still to read, OPENED"]
    D1["read"] --> D2["element"]
    D2 -->|"INCOMPLETE"| D3["null"]
    D2 -->|"OPENED"| D2
    D2 -->|"a value"| D4{"the stack empty?"}
    D4 -->|"yes"| D5["the reply"]
    D4 -->|"no"| D6["add it to the top frame, one less to read"]
    D6 --> D7{"the frame complete?"}
    D7 -->|"no"| D2
    D7 -->|"yes"| D8["pop it, its aggregate is the value"] --> D4
    Y1["readReply of buffer and options"] --> Y2["a new reader with the options, push, read: null when the reply is not complete, else the value and rest, the bytes after it. push and read THROW ReplyError, not caught here"]
```

### formatReply, lineSink, emitLines and emitEntry

`formatReply` stops building text once it has passed the output limit, so a reply that is deep and wide, which the reader lets through at the read limit (`readLimit` of `src/tools.js`: 288 KiB by default, at most 4 MiB and the margin, and more for a target with a secret of more than 128 characters), cannot grow to many megabytes of indented lines before the cut. Below the limit the text is the same as without one. Every line is ASCII, so its length is its size in bytes.

```mermaid
flowchart TD
    F1["formatReply of value and maxBytes, Infinity by default"] --> F2["lineSink of maxBytes: the lines kept, and their bytes, each with its newline"]
    F2 --> F3["emitLines of the value with no indent"]
    F3 --> F4["OK: the lines joined by newlines, a newline at the end. Over the limit it is the start of the whole text, a little longer than maxBytes, and the caller cuts it"]
    K1["lineSink"] --> K2["add a line, full when the bytes pass maxBytes, left: maxBytes less the bytes"]
    E1["emitLines of value, first, rest and the sink"] --> E2{"an aggregate?"}
    E2 -->|"no"| E3["add first and scalarText"]
    E2 -->|"yes"| E4{"empty?"}
    E4 -->|"yes"| E5["add first and (empty array), (empty set) or (empty hash), a push as an array"]
    E4 -->|"no"| E6{"items left and the sink not full?"}
    E6 -->|"no"| E7["stop: what follows is never built"]
    E6 -->|"yes"| E8["the number right-aligned, then a parenthesis, or the number sign for a map. head: first for item one, else rest, then the number. pad: rest and spaces as wide as the number"]
    E8 --> E9{"a map?"}
    E9 -->|"yes"| E10["emitEntry of the key and the value with head and pad"]
    E9 -->|"no"| E11["emitLines of the item with head and pad"]
    E10 --> E6
    E11 --> E6
```

```mermaid
flowchart TD
    M1["emitEntry of key, item, head, pad and the sink"] --> M2["the key into a lineSink of what the sink has left"]
    M2 --> M3{"the key passed that limit?"}
    M3 -->|"yes"| M4["add every key line, head before the first and pad before the others, and stop: the text is over the limit"]
    M3 -->|"no"| M5["add the key lines but the last the same way"]
    M5 --> M6["emitLines of the value: first is head or pad, the last key line, space, equals, greater-than, space. rest is pad and spaces as wide as that, so the value's further lines sit under its first"]
```

### scalarText, escapeBytes and escapeText

```mermaid
flowchart TD
    S1["scalarText"] --> S2["simple: escapeBytes. error: (error) and escapeBytes. integer, double, big number: (integer) N,<br/>(double) N, (big number) N. boolean: (true) or (false). null: (nil)"]
    S2 --> S3["bulk and verbatim: escapeBytes in double quotes"]
    S3 --> S4["escapeBytes: printable ASCII as it is, backslash, double quote, LF, CR, tab, bell, backspace<br/>as backslash escapes, every other byte as backslash x and two hex digits.<br/>A value cannot forge a line or hide a character"]
    T1["escapeText of text"] --> T2["escapeBytes of its UTF-8 bytes: the form a secret takes inside the output"]
```

### streamConnector

```mermaid
flowchart TD
    S1["streamConnector of a tunnel gives a connect hook of options and useTls"] --> S2["the hook: tunnel.connect makes one stream, an ssh child as a Duplex. It may THROW: exchange turns that into a failed call"]
    S2 --> S3{"TLS on?"}
    S3 -->|"no"| S4["the stream is the socket"]
    S3 -->|"yes"| S5["tls.connect with the options of exchange: the real host, the port, the server name of the real host unless it is an address,<br/>and the stream as socket. No other option: the system authorities, the certificate checked against the real host"]
    S5 -->|"throws"| S6["destroy the stream so that no ssh child is left, then THROW"]
    S5 -->|"a secure socket"| S7["the secure socket. Destroying it destroys the stream, and with it the ssh child"]
```

### exchange: setting up

```mermaid
flowchart TD
    X1["exchange of host, port, tls, user, password, db, words, timeoutMs, maxBytes, signal, connect"] --> X2{"a password?"}
    X2 -->|"yes"| X3["step: AUTH password, or AUTH user password when a user is set"]
    X2 -->|"no, a user alone is ignored"| X4{"db not 0?"}
    X3 --> X4
    X4 -->|"yes"| X5["step: SELECT db"]
    X4 -->|"no"| X6["step: the one command"]
    X5 --> X6
    X6 --> X7{"the signal already aborted?"}
    X7 -->|"yes"| X8["timed out, no socket made"]
    X7 -->|"no"| X9["one timer for the whole call, timeoutMs, and the signal, each ending it as timed out"]
    X9 --> X10["options: host and port, and servername equal to the host when TLS is on and the host is a name.<br/>Nothing turns the certificate check off: no option comes from the inventory"]
    X10 --> X11["connect, defaultConnect unless a test injects one: tls.connect or net.connect"]
    X11 -->|"throws"| X12["failure: the server could not be reached, or over TLS: could not be reached over TLS,<br/>or its certificate is not trusted for this host"]
    X11 -->|"a socket"| X13["continues in: exchange, the events"]
```

### exchange: the events

```mermaid
flowchart TD
    Z1["comes from: exchange, setting up"] --> Z2["on connect, or secureConnect for TLS: write the first step"]
    Z2 --> Z3["on data: push, then read every complete reply"]
    Z3 -->|"ReplyError overflow, the replies already read from this chunk are dropped"| Z4["the reply is larger than the output limit and was cut off, a fixed text without a number, truncated, exit 1,<br/>ownStderr: the core shows that text whole"]
    Z3 -->|"other ReplyError, the same drop"| Z5["the reply could not be read: the reader's own text"]
    Z3 -->|"replies"| Z6{"the last step?"}
    Z6 -->|"yes"| Z7["exit 1 for an error reply, else 0, stdout formatReply with maxBytes"]
    Z6 -->|"no"| Z8{"the simple string OK?"}
    Z8 -->|"no, an error or anything else"| Z9["AUTH: the server did not accept the credentials.<br/>SELECT: the server did not select database N. The server's text is never repeated"]
    Z8 -->|"yes"| Z10["write the next step, only now"]
    Z1 --> Z11["on error: before connecting, the reach failure, after it: the connection to the server failed"]
    Z1 --> Z12["on end or on close: before connecting, the reach failure, after it: the server closed the connection before it answered.<br/>A stream of a tunnel may end and never close, so end counts as well"]
    Z1 --> Z13["the timer or the signal: timed out, exit code null"]
    Z4 --> Z14["finish, once: clear the timer, drop the signal listener, destroy the socket, resolve.<br/>A second reply in the same chunk after the end is ignored"]
    Z5 --> Z14
    Z7 --> Z14
    Z9 --> Z14
    Z11 --> Z14
    Z12 --> Z14
    Z13 --> Z14
```

## src/kinds/redis/words.js

The words of a redis command. `readCommand` is the strict reader, `fixedRefusal` holds the commands no rule, reviewer or check may allow, and `matchCommandRule` is given to `decide` of `src/allowlist.js`. `MAX_COMMAND_BYTES` is 4096 and `MAX_WORDS` 64. `describeChar` names a character as U+XXXX unless it is printable ASCII, else in double quotes. `listOf` joins names with commas and a final "and".

### readCommand

```mermaid
flowchart TD
    C1["readCommand of command"] --> C2{"a string?"}
    C2 -->|"no"| R1["REFUSE: invalid command, command must be a string"]
    C2 -->|"yes"| C3{"over 4096 bytes?"}
    C3 -->|"yes"| R2["REFUSE: command too long"]
    C3 -->|"no"| C4["split on spaces and tabs"]
    C4 --> C5{"no word?"}
    C5 -->|"yes"| R3["REFUSE: empty command"]
    C5 -->|"no"| C6{"over 64 words?"}
    C6 -->|"yes"| R4["REFUSE: too many words"]
    C6 -->|"no"| C7{"a character other than ASCII letters, digits and<br/>_ @ % + = : , . / - * ? [ ] ! ~ ^ dollar number-sign and ( ), braces, less-than, greater-than, the bar?"}
    C7 -->|"yes"| R5["REFUSE: character X not allowed, X from describeChar: a quote, a backslash,<br/>a control character, anything not ASCII. A value with a space cannot be sent"]
    C7 -->|"no"| C8{"the first word a letter, then letters, digits, _ and -?"}
    C8 -->|"no"| R6["REFUSE: invalid command name"]
    C8 -->|"yes"| C9["OK: the words as given"]
```

### normalizeWords and matchCommandRule

The command name is compared without regard to letter case by upper-casing it, in the command and in each word rule alike.

```mermaid
flowchart TD
    N1["normalizeWords of words"] --> N2["the first word upper-cased"]
    N2 --> N3{"a second word, and the first one of ACL, CLIENT, CLUSTER, COMMAND, CONFIG, FUNCTION,<br/>LATENCY, MEMORY, MODULE, OBJECT, PUBSUB, SCRIPT, SLOWLOG, XGROUP, XINFO?"}
    N3 -->|"yes"| N4["the second word upper-cased too, it is the subcommand"]
    N3 -->|"no"| N5["every other word kept exactly"]
    N4 --> N5
    M1["matchCommandRule of normalised words and rule"] --> M2{"isRegexRule?"}
    M2 -->|"yes"| M3["matchRule: the pattern sees the normalised words joined by single spaces,<br/>so a regex rule writes the command name in capitals"]
    M2 -->|"no"| M4["the rule split into words and normalizeWords applied, then matchRule:<br/>a star is one word not starting with a minus, three dots the rest,<br/>backslash star a literal star word, a star inside a word literal"]
```

### fixedRefusal

Runs on the normalised words before any rule, in `decide`, in `ksproxy check` and again in `perform`.

```mermaid
flowchart TD
    F1["fixedRefusal of words"] --> F2{"the name in the code group: EVAL, EVALSHA, EVAL_RO, EVALSHA_RO,<br/>FCALL, FCALL_RO, FUNCTION, SCRIPT, MODULE, DEBUG, TFCALL, TFCALLASYNC, TFUNCTION, PFDEBUG, PFSELFTEST?"}
    F2 -->|"yes"| R1["REFUSE: runs server code, NAME is never allowed on a redis target: it runs code on the server"]
    F2 -->|"no"| F3{"SHUTDOWN, FLUSHALL, FLUSHDB, SWAPDB, REPLICAOF, SLAVEOF, FAILOVER,<br/>MIGRATE, RESTORE, RESTORE-ASKING, SAVE, BGSAVE, BGREWRITEAOF, REPLCONF?"}
    F3 -->|"yes"| R2["REFUSE: server-wide command, it changes the whole server or all of its data"]
    F3 -->|"no"| F4{"MONITOR, SUBSCRIBE, PSUBSCRIBE, SSUBSCRIBE, SYNC, PSYNC, WAIT, WAITAOF, BLPOP, BRPOP,<br/>BLMOVE, BRPOPLPUSH, BZPOPMIN, BZPOPMAX, BLMPOP, BZMPOP?"}
    F4 -->|"yes"| R3["REFUSE: blocking command, it blocks or never returns"]
    F4 -->|"no"| F5{"AUTH, HELLO, RESET, QUIT, SELECT, MULTI, EXEC, WATCH, DISCARD?"}
    F5 -->|"yes"| R4["REFUSE: connection command, ksproxy sets up the connection itself"]
    F5 -->|"no"| F6{"CLUSTER, CONFIG, ACL or CLIENT?"}
    F6 -->|"yes"| C1{"CONFIG GET?"}
    C1 -->|"yes"| C2{"configSecret: an argument after GET, in lower case, with a star, a question mark, an opening bracket or a backslash, or holding pass, auth or masteruser?"}
    C2 -->|"yes"| R7["REFUSE: config pattern or credential refused, CONFIG GET and that argument clipped to 40. A pattern or such a name can return credentials, masterauth or a TLS key passphrase"]
    C2 -->|"no"| F8
    C1 -->|"no"| F7{"the subcommand one of CLUSTER INFO, NODES, SLOTS, SHARDS, MYID,<br/>ACL WHOAMI, CLIENT INFO, ID, GETNAME?"}
    F7 -->|"yes"| F8["null"]
    F7 -->|"no, or no subcommand"| R5["REFUSE: subcommand not allowed, NAME SUB or NAME without a subcommand, of NAME only the allowed forms is (CONFIG, one form: CONFIG GET) or are (the others, joined by commas and a last and)"]
    F6 -->|"no"| F9{"XREAD or XREADGROUP with a word BLOCK in any letter case?"}
    F9 -->|"yes"| R6["REFUSE: blocking command, NAME with BLOCK is never allowed"]
    F9 -->|"no"| F8
```

### Short reasons in the log

| Short | When |
|---|---|
| `invalid command` | the command is not a string |
| `command too long` | over 4096 bytes |
| `empty command` | no word |
| `too many words` | over 64 words |
| `character X not allowed` | a character outside the plain word characters |
| `invalid command name` | the first word is not a command name |
| `runs server code` | a fixed refusal of the code group |
| `server-wide command` | a fixed refusal of the server group |
| `blocking command` | a fixed refusal of the blocking group, or XREAD and XREADGROUP with BLOCK |
| `connection command` | a fixed refusal of the connection group |
| `subcommand not allowed` | CLUSTER, CONFIG, ACL or CLIENT outside their read-only forms |
| `config pattern or credential refused` | CONFIG GET with a pattern argument, or an argument that holds `pass`, `auth` or `masteruser` |

## src/kinds/redis/index.js

The redis kind, brokered: `ksproxy start` holds the password and speaks the protocol through the resp engine. Its tool is `redis_command { target, command, timeout_seconds? }`, its label `rds`, its flag `redis`.

### validate, checkHostName, checkTls and checkCredentials

```mermaid
flowchart TD
    V1["validate of entry"] --> V2{"a key other than name, host, port, tls, db, userEnv, passwordEnv, description, allow, review?"}
    V2 -->|"yes"| R1["ERROR: unknown key"]
    V2 -->|"no"| V3["checkHostName"]
    V3 --> V4{"an IP address, or a letter or digit then up to 252 letters, digits, dots and minus signs?"}
    V4 -->|"no"| R2["ERROR: host: must be a host name or an IP address"]
    V4 -->|"yes"| V5{"port absent, or an integer from 1 to 65535?"}
    V5 -->|"no"| R3["ERROR: port: must be an integer from 1 to 65535"]
    V5 -->|"yes"| V6{"tls absent, or true or false?"}
    V6 -->|"no"| R4["ERROR: tls: must be true or false"]
    V6 -->|"yes"| V7{"db absent, or an integer from 0 to 65535?"}
    V7 -->|"no"| R7["ERROR: db: must be an integer from 0 to 65535"]
    V7 -->|"yes"| V8["checkCredentials: passwordEnv and userEnv each through checkSecretVariable"]
    V8 --> V9{"userEnv without passwordEnv?"}
    V9 -->|"yes"| R5["ERROR: userEnv: needs passwordEnv as well"]
    V9 -->|"no"| V10["checkAllow, checkReview without programs"]
    V10 --> V11["OK: the target, port 6379, tls false, db 0, userEnv and passwordEnv null by default"]
```

### decide, judged and perform

```mermaid
flowchart TD
    D1["decide of target and command"] --> J1["judged: readCommand, then normalizeWords"]
    J1 -->|"AllowError"| J2["REFUSE with its reason and short, never reviewed"]
    J1 --> J3["fixedRefusal"]
    J3 -->|"a refusal"| J4["REFUSE, no unmatched mark, so never sent to the reviewer"]
    J3 -->|"null"| D2["decide of allowlist.js with matchCommandRule"]
    D2 --> D3["the decision, with argv the normalised words, which a reviewer sees"]
    P1["perform of target, decision, secrets, input"] --> P2["readCommand and normalizeWords of the input again: readCommand may THROW its AllowError reason"]
    P2 --> P3{"fixedRefusal?"}
    P3 -->|"yes"| P4["THROW its reason, which the core turns into: the call failed inside the session"]
    P3 -->|"no"| P5["exchange with the host, port, tls and db of the target held by start, the normalised words, the password from the secrets, or none when passwordEnv is null,<br/>the user from the secrets, or none when userEnv is null"]
    P5 --> P6["OK: the result of exchange as it is, nothing hidden here"]
    P5 -.-> C1["connection of target, secrets and tunnel: host, port, tls and db of the target, user and password from the secrets or none when userEnv or passwordEnv is null,<br/>and when the opened entry has a tunnel, connect from streamConnector of that tunnel, else nothing is added and the connection is the direct one"]
    H1["hiddenForms of the target and the secrets"] --> H2["escapeText of each secret value, the user name and the password, as a reply shows them inside a string. The core hides them with the values"]
```

### The rest of the kind

```mermaid
flowchart TD
    K1["secrets"] --> K2["env: userEnv and passwordEnv that are set, files: none, users: userEnv when it is set, a user name is not a secret"]
    K3["openingMessage"] --> K4["host:port, over TLS when on, database N when not 0, then authText"]
    K4 --> K5{"authText: a passwordEnv?"}
    K5 -->|"no"| K6["no password"]
    K5 -->|"yes"| K7{"a userEnv?"}
    K7 -->|"no"| K8["password from VAR"]
    K7 -->|"yes"| K9["user from VAR and password from VAR"]
    K10["open"] --> K11["OK: nothing to open, a connection is made for each call"]
    T1["tunnelTo of target"] --> T2["host:port of the target, an IPv6 host in brackets. The kind takes the stream, so it has no tunnelListener"]
    T3["tunnelChecksCertificate of target"] --> T4["true exactly when tls is on: the certificate is then always checked against the real host, with the system authorities"]
    K12["record"] --> K13["kind, name, description, allow, host, port, tls, db, the two variable names, state up, review when reviewed"]
    K14["hint"] --> K15["host:port, then the description"]
    K16["agentSection"] --> K17["the heading with the target name and, only when there is a description, a dash and the description, the tool and an example, the allowed commands, how rules and letter case work unless allow is any,<br/>the word characters, the fixed refusals, how a reply is shown, REVIEWED when reviewed. Never the host"]
```

### doctor

```mermaid
flowchart TD
    D1["doctor of opened and the context"] --> D2["exchange with connection of the target, the secrets and opened.tunnel (only the target and the tunnel are read, so the entry of the trial works), the one word PING, 16 KiB at most and the signal"]
    D2 --> D3["respVerdict with the secret values and their escaped forms hidden"]
    D3 --> D4["OK: PONG, or FAIL: authentication failed, the server answered with an error, the server did not answer PONG, a connection reason, timed out or stopped"]
```

## src/kinds/kafka/index.js

The `kafka` kind: the Kafka command-line clients the user installed, run by `ksproxy start` through the command engine. It is brokered: `perform` runs `runClient`. Its names are `kafka` for the key, the flag and the word, `kfk` for the label; its tool is `kafka_exec` with `command` as a string. The first word of a call picks the client program from a fixed table, and the user fixes the server address and the client configuration file: the agent never names a program, a path, a server or a file. The kind imports `resolveProgram` and `matchCommandRule` from the command kind, `runClient` from the command engine, and `decide`, `tokenizeSshCommand`, `describeAllow`, `checkAllow`, `checkReview` and `absolutePath` from the core helpers.

The table of first words: `topics` runs `kafka-topics`, `groups` runs `kafka-consumer-groups`, `configs` runs `kafka-configs`, `acls` runs `kafka-acls`, `log-dirs` runs `kafka-log-dirs`, `broker-api-versions` runs `kafka-broker-api-versions`.

### kafka entries: validate and checkBootstrap

```mermaid
flowchart TD
    V1["validate of an entry"] --> V2["checkKeys: name, bootstrap, clientConfig, binDir, writes, description, allow, review"]
    V2 --> B1["checkBootstrap"]
    B1 --> B2{"a string whose comma parts are all host:port, a host of letters, digits, dots and minus, at most 253 characters, a port of 1 to 5 digits without a leading zero, at most 65535?"}
    B2 -->|"no, or not a string, or empty"| E1["ERROR: bootstrap: must be one or more host:port joined by commas, a host of letters, digits, dots and minus that does not start with minus, and a port from 1 to 65535"]
    B2 -->|"yes"| B3["the text as written"]
    B3 --> O1["continues in: optionalPath, checkWrites and checkKafkaAllow"]
```

### optionalPath, checkWrites and checkKafkaAllow

```mermaid
flowchart TD
    P1["comes from: checkBootstrap"] --> P2["optionalPath of clientConfig, then of binDir"]
    P2 --> P3{"absent?"}
    P3 -->|"yes"| P4["null"]
    P3 -->|"no"| P5["absolutePath: a non-empty string, an absolute path or one after the home prefix"]
    P5 -->|"fails"| E1["ERROR: field: must be a non-empty path, or must be an absolute path or start with the home prefix"]
    P5 --> P6["path.resolve of it"]
    P4 --> W1["checkWrites"]
    P6 --> W1
    W1 --> W2{"absent?"}
    W2 -->|"yes"| W3["false"]
    W2 -->|"no"| W4{"a boolean?"}
    W4 -->|"no"| E2["ERROR: writes: must be true or false"]
    W4 -->|"yes"| W5["the value"]
    W3 --> A1["checkKafkaAllow"]
    W5 --> A1
    A1 --> A2{"allow is any?"}
    A2 -->|"yes"| E3["ERROR: allow: any is not supported for kafka targets, list the commands"]
    A2 -->|"no"| A3["checkAllow without any: absent is empty, rules are checked and regex rules compiled"]
    A3 --> A5{"a regex rule whose regexSource has a lookaround, hasLookaround of the command kind?"}
    A5 -->|"yes"| E4["ERROR: allow N: a regex rule of a kafka target may not use a lookaround, because ksproxy could not tell which options the rule allows"]
    A5 -->|"no"| A6["checkReview without programs"]
    A6 --> A4["OK: kind kafka, name, bootstrap, clientConfig or null, binDir or null, writes, description or empty, allow, review"]
```

### locate, findClient and isRegularFile

`locate` runs when the target opens (`open`) and in `ksproxy check` (`forCheck`), with the environment of that command. A program inside ksproxy's own folders counts as not found, because `resolveProgram` refuses it.

```mermaid
flowchart TD
    L1["locate of the target and env"] --> L2{"clientConfig set and not a regular file by isRegularFile?"}
    L2 -->|"yes"| E1["FAIL: clientConfig PATH is not a regular file that exists"]
    L2 -->|"no"| L3["for each of the six programs in table order: findClient"]
    L3 --> L4{"found?"}
    L4 -->|"yes"| L5["programs maps the first word to the path"]
    L4 -->|"no"| L6["missing gets the program name"]
    L5 --> L7{"all six missing?"}
    L6 --> L7
    L7 -->|"yes"| E2["FAIL: none of the Kafka client programs was found on PATH, or in the binDir"]
    L7 -->|"no"| L8["OK: programs and missing"]
    F1["findClient of name, binDir and env"] --> F2["try the bare name, then the name with .sh"]
    F2 --> F3["resolveProgram of the name on PATH, or of binDir joined with the name"]
    F3 --> F4{"a program?"}
    F4 -->|"yes"| F5["the first one found"]
    F4 -->|"no, both tried"| F6["undefined"]
    I1["isRegularFile: stat follows links"] --> I2{"a regular file?"}
    I2 -->|"yes"| I3["true"]
    I2 -->|"no, or stat throws"| I4["false"]
```

### decide: decideKafka, the first refusals

Every refusal here is fixed: it has no `unmatched` flag, so no rule and no reviewer can overrule it. The words are all the words of the call, the first one included.

```mermaid
flowchart TD
    D1["decideKafka of the target and the command"] --> D2["tokenizeSshCommand: plain words only"]
    D2 -->|"throws"| R1["REFUSE: the tokenizer's reason and short text"]
    D2 --> D3{"the first word is in the table?"}
    D3 -->|"no"| R2["REFUSE: unknown kafka command WORD, the word cut to 64 characters, the first word must be one of the six, short: unknown kafka command"]
    D3 -->|"yes"| D4{"a word for which isFixedOption holds?"}
    D4 -->|"yes"| R3["REFUSE: WORD changes the server or the client configuration, or names a file, a configuration or a property, short: fixed option refused"]
    D4 -->|"no"| D5{"a word for which isPathWord holds?"}
    D5 -->|"yes"| R4["REFUSE: WORD looks like a path on this machine, short: path refused"]
    D5 -->|"no"| D6["continues in: decide, the write flags, the client and the rules"]
```

### decide: decideKafka, writes, the client and the rules

```mermaid
flowchart TD
    E0["comes from: decide, the first refusals"] --> E1{"a word that starts with an at sign?"}
    E1 -->|"yes"| R1["REFUSE: WORD looks like an argument file, short: path refused"]
    E1 -->|"no"| E2["write is the first word for which isWriteFlag holds"]
    E2 --> E3{"a write flag and writes is off?"}
    E3 -->|"yes"| R2["REFUSE: WORD is a write flag and writes are off for this target, short: writes are off"]
    E3 -->|"no"| E4{"the target has a program for the first word?"}
    E4 -->|"no"| R3["REFUSE: the client PROGRAM was not found when this target opened, short: client not found"]
    E4 -->|"yes"| E5["decide of the words, the allow list and matchCommandRule"]
    E5 --> E6{"not matched, and a write flag is among the words?"}
    E6 -->|"yes"| R4["REFUSE: WORD needs a rule that names it, short: write needs a rule, never sent to a reviewer"]
    E6 -->|"no"| E7["OK: the decision with all the words as argv: allowed with its rule, or not on allowlist or allowlist is empty with unmatched, for the reviewer"]
```

### The option and path checks: optionName, isFixedOption, isWriteFlag, looksLikePath and isPathWord

```mermaid
flowchart TD
    N1["optionName of a word"] --> N2{"starts with a dash?"}
    N2 -->|"no"| N3["null"]
    N2 -->|"yes"| N4["lower case, cut at the first equals sign, leading dashes removed"]
    X1["isFixedOption of a word"] --> X2{"optionName is null?"}
    X2 -->|"yes"| X3["false"]
    X2 -->|"no"| X4{"the name starts with one of the twenty fixed names: bootstrap-server, bootstrap-controller, command-config, config-file, zookeeper, zk-tls-config-file, admin.config, consumer.config, producer.config, consumer-property, producer-property, command-property, add-config-file, delete-config-file, offsets-file, from-file, reassignment-json-file, path-to-json-file, truststore, keystore?"}
    X4 -->|"yes"| X5["true"]
    X4 -->|"no"| X6{"the name holds file, config or propert, and is not entity-type, entity-name, entity-default, describe, all or a write flag?"}
    X6 -->|"yes"| X5
    X6 -->|"no"| X3
    W1["isWriteFlag: an optionName of at least MIN_ABBREVIATION, 2 characters, that starts one of the 22 write flags, so the flag itself or an abbreviation such as del"] --> W2["create, delete, alter, add, remove, add-config, delete-config, reset-offsets, delete-offsets, execute, partitions, replication-factor,<br/>replica-assignment, force, delete-records, to-earliest, to-latest, to-offset, to-datetime, to-current, shift-by, by-duration"]
    S1["looksLikePath of a text"] --> S2{"holds a slash, and starts with a slash, a tilde or a dot, or has a part that is two dots?"}
    S2 -->|"yes"| S3["true"]
    S2 -->|"no"| S4["false"]
    Q1["isPathWord of a word, its place and the words"] --> Q2{"the part before the first equals sign, or the word before this one, in lower case, is --topic, --group, --entity-name or --principal?"}
    Q2 -->|"yes"| Q3["false: a name may hold a slash"]
    Q2 -->|"no"| Q4["looksLikePath of the word, or of the text after its first equals sign"]
```

### The session: hint, openingMessage, secretFiles, open, record, forCheck and the messages

```mermaid
flowchart TD
    H1["hint"] --> H2{"a description?"}
    H2 -->|"yes"| H3["the bootstrap, a dash and the description"]
    H2 -->|"no"| H4["the bootstrap"]
    O1["openingMessage"] --> O2["the bootstrap, then no client configuration or with a client configuration file, then writes on or off. The path is never shown"]
    S1["secretFiles of the inventory entries"] --> S2["the clientConfig of each entry that has one, so local targets refuse a folder that holds it"]
    P1["open of the target with the env of start"] --> P2["locate"]
    P2 --> P3{"an error?"}
    P3 -->|"yes"| P4["FAIL: the error, the target is skipped"]
    P3 -->|"no"| P5["OK: programs as an extra, and one note per missing program: NAME was not found, calls that need it are refused"]
    R1["record"] --> R2["kind, name, description, allow, bootstrap, clientConfig or null, writes, programs, state up, review true when reviewed"]
    C1["forCheck"] --> C2["locate"]
    C2 --> C3{"an error?"}
    C3 -->|"yes"| C4["refusal: the error"]
    C3 -->|"no"| C5["the target with its programs"]
    M1["downMessage and backMessage"] --> M2["the call service is not answering, the call service is back"]
```

### perform, the tool and the notes

```mermaid
flowchart TD
    P1["perform of the recorded target, the decision, env, timeoutMs, maxBytes, signal"] --> P2["the first word of the decision's words picks the program, the rest are the words"]
    P2 --> P3["fixed arguments: --bootstrap-server and the bootstrap, then --command-config and the file when clientConfig is set"]
    P3 --> P4["runClient: no shell, an empty private folder, the minimal environment, a stop at the output limit"]
    P4 --> P5["OK: its result. The configuration file is read by the client only, never by ksproxy"]
    T1["tool kafka_exec: nameKey target, detailKey command, a string"] --> T2["toolBullet: kafka_exec with target, command and timeout_seconds, run one allowlisted Kafka client command on a kafka target"]
    N1["agentSection"] --> N2["the heading with the target name and, only when there is a description, a dash and the description, the tool, the table of first words, the allowed commands, what the user fixed and what is refused, a flag only where a rule writes it or the reviewer approves a call that no rule matches and has no write flag"]
    N2 --> N3["the write flags, refused unless writes are on and a rule allows, writes on or off here, an abbreviation counts as the flag, plain words only, wildcards never match a flag, the folder and the output limit"]
    N3 --> N4{"reviewed?"}
    N4 -->|"yes"| N5["REVIEWED"]
    N4 -->|"no"| N6["nothing more"]
```

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `unknown kafka command` | the first word is not one of the six |
| `fixed option refused` | a word that is, or starts with, one of the fixed option names, or whose name holds file, config or propert |
| `path refused` | a word with a slash that starts with a slash, a tilde or a dot or holds a two-dot part, or a word that starts with an at sign |
| `writes are off` | a write flag while the target has writes off |
| `write needs a rule` | a write flag with writes on and no rule that matches |
| `client not found` | the program of the first word was not found when the target opened |

### doctor

```mermaid
flowchart TD
    D1["doctor of opened and the context"] --> D2{"open found kafka-topics?"}
    D2 -->|"no"| D3["FAIL: kafka-topics was not found"]
    D2 -->|"yes"| D4["runClient with kafka-topics, the bootstrap servers, the client configuration when there is one, and the one word --list, 16 KiB at most and the signal"]
    D4 --> D5["clientVerdict named kafka-topics: the detail counts the lines that are not empty"]
    D5 --> D6["OK: N topics, or 1 topic, or FAIL: authentication failed, connection refused, could not connect, exited with code N, could not be started, timed out or stopped"]
```

## src/kinds/mongodb/document.js

The command document of the `mongodb` kind: the strict reader `readCommand`, the fixed refusals `judgeCommand`, the words the rules see, the bounds `boundCommand` sets before a document is sent, `passwordParts`, and the connection string through a service tunnel: `uriPieces`, `serviceAddress` and `throughTunnel`. The limits are `MAX_DOCUMENT_BYTES` (65536), `MAX_DEPTH` (20) and `RESULT_LIMIT` (100). `TUNNEL_SELECTION_MS` (30000) is how long `mongosh` waits for the server through a tunnel, in milliseconds. The lists `READ_COMMANDS`, `WRITE_COMMANDS`, `NEVER_COMMANDS`, `FORBIDDEN_KEYS`, `FORBIDDEN_STAGES`, `JOIN_STAGES` and `PROTOCOL_KEYS` are in the tables at the end of this section. Every refusal is an `AllowError` with a reason and a short text; `decide` of the kind turns it into a refusal without `unmatched`, so no rule, reviewer or `ksproxy check` gets past it.

### readCommand

```mermaid
flowchart TD
    R1["readCommand of the call"] --> R2{"a key other than command?"}
    R2 -->|"yes"| E1["REFUSE: unknown argument NAME, clipped to 64 characters and quoted, give target, command and timeout_seconds only, short unknown argument"]
    R2 -->|"no"| R3{"command is a plain object, by isPlainObject?"}
    R3 -->|"no: absent, null, an array, text, a number"| E2["REFUSE: command must be one JSON object in the database's command format"]
    R3 -->|"yes"| R4["copyValue of command at depth 1: the copy that is judged, bounded and sent"]
    R4 --> R5{"its JSON text over MAX_DOCUMENT_BYTES?"}
    R5 -->|"yes"| E3["REFUSE: the command is larger than 64 KiB"]
    R5 -->|"no"| R6["commandName of the copy, which may refuse"]
    R6 --> R7["OK: the copy"]
```

### copyValue and isPlainObject

```mermaid
flowchart TD
    P1["isPlainObject of a value"] --> P2{"an object, not null, not an array, with the prototype of a plain object or none?"}
    P2 -->|"yes"| P3["true"]
    P2 -->|"no"| P4["false"]
    C1["copyValue of a value at a depth"] --> C2{"an array or a plain object?"}
    C2 -->|"yes"| C3{"depth over MAX_DEPTH?"}
    C3 -->|"yes"| E1["REFUSE: the command nests deeper than 20 levels"]
    C3 -->|"no, an array"| C4["each item copied at depth plus 1"]
    C3 -->|"no, an object"| C5["each own key in order"]
    C5 --> C6{"the key is __proto__?"}
    C6 -->|"yes"| E2["REFUSE: the key __proto__ is not accepted"]
    C6 -->|"no"| C7{"the key holds a NUL?"}
    C7 -->|"yes"| E3["REFUSE: a key holds a NUL character"]
    C7 -->|"no"| C8["the value copied at depth plus 1 under the same key"]
    C2 -->|"no"| C9{"null, a string, true or false, or a finite number?"}
    C9 -->|"yes"| C10["the value itself"]
    C9 -->|"no"| E4["REFUSE: the command holds a value that is not JSON"]
```

### commandName and wordsOf

```mermaid
flowchart TD
    N1["commandName of a document"] --> N2{"any key?"}
    N2 -->|"no"| E1["REFUSE: the command document is empty, its first key names the command"]
    N2 -->|"yes"| N3{"the first key a letter then up to 63 letters, digits and _?"}
    N3 -->|"no"| E2["REFUSE: the command name must be a letter followed by up to 63 letters, digits and _"]
    N3 -->|"yes"| N4{"constructor or prototype?"}
    N4 -->|"yes"| E3["REFUSE: the command name NAME is not accepted"]
    N4 -->|"no"| N5["OK: the first key"]
    W1["wordsOf of a document and its name"] --> W2{"the value of the name a string?"}
    W2 -->|"no"| W3["the words: the name alone, for example listCollections"]
    W2 -->|"yes"| W4{"1 to 255 characters, no space and no control character?"}
    W4 -->|"no"| E4["REFUSE: the collection name must be 1 to 255 characters without spaces or control characters"]
    W4 -->|"yes"| W5["the words: the name and the collection, for example find orders"]
```

### judgeCommand and keyFrom

```mermaid
flowchart TD
    J1["judgeCommand of the document and the target's writes and joins"] --> J2["keyFrom of the document and FORBIDDEN_KEYS"]
    J2 --> J3{"a key found?"}
    J3 -->|"yes"| E1["REFUSE: the key KEY is never allowed, it runs JavaScript on the server or writes to a collection"]
    J3 -->|"no"| J7{"keyFrom of the document and FORBIDDEN_STAGES: a stage at any depth?"}
    J7 -->|"yes"| E2["REFUSE: the stage STAGE is never allowed, short forbidden stage"]
    J7 -->|"no"| J4["judgeOne, not inside explain: the words and write"]
    J4 --> J5{"keyFrom of the document and JOIN_STAGES: a join stage at any depth?"}
    J5 -->|"yes, and joins is not true"| E3["REFUSE: the stage STAGE reads collections other than the one the rules see, and this target does not set joins true, short join stage"]
    J5 -->|"yes, and joins is true"| J6["OK: words, write and joins true"]
    J5 -->|"no"| J8["OK: words, write and joins false"]
    F1["keyFrom of a value and a list"] --> F2{"an array?"}
    F2 -->|"yes"| F3["the first found in its items"]
    F2 -->|"no"| F4{"a plain object?"}
    F4 -->|"no"| F5["none"]
    F4 -->|"yes"| F6["each key in order: the key when it is in the list, else the first found in its value"]
```

### judgeOne

```mermaid
flowchart TD
    O1["judgeOne of a document, the target's writes and joins, and whether it is inside explain"] --> O2["commandName"]
    O2 --> O3{"explain?"}
    O3 -->|"yes, inside explain"| E2["REFUSE: explain may not hold another explain"]
    O3 -->|"yes"| O4{"its value a plain object?"}
    O4 -->|"no"| E3["REFUSE: explain must hold one command document"]
    O4 -->|"yes"| K1["checkProtocolKeys of the document"]
    K1 --> O5["judgeOne of the inner document, inside explain"]
    O5 --> O6["OK: words explain and the inner words, write as the inner"]
    O3 -->|"no"| K2["checkProtocolKeys of the document"]
    K2 --> O7["wordsOf, then writesWith of the name and writes"]
    O7 --> O8{"aggregate?"}
    O8 -->|"yes"| O9["checkPipeline of the pipeline"]
    O8 -->|"no"| O11{"create?"}
    O11 -->|"yes"| O12["checkView of the document and joins"]
    O11 -->|"no"| O10["OK: the words and write"]
    O9 --> O10
    O12 --> O10
```

### checkProtocolKeys and checkView

```mermaid
flowchart TD
    P1["checkProtocolKeys of a document"] --> P2{"a top-level key that starts with a dollar sign, or one of PROTOCOL_KEYS?"}
    P2 -->|"yes"| E4["REFUSE: the key KEY is not allowed at the top of a command, the client sets the database, the session and the transaction, short protocol key"]
    P2 -->|"no"| P3["OK"]
    V1["checkView of a create document and joins"] --> V2{"a top-level key of VIEW_KEYS, viewOn or pipeline, and joins not true?"}
    V2 -->|"yes"| E5["REFUSE: the key KEY of create makes a view that reads another collection than the one the rules see, and this target does not set joins true, short view refused"]
    V2 -->|"no"| V3["OK"]
```

A view made by `create` reads the collection it is made on, so a later `find` on the view's name reads that collection, which the rule that allowed the `create` never named. On a target without `joins` such a `create` is refused before the rules, like a join stage; `create` without these keys makes an ordinary collection. The check runs inside `explain` too.

The client sets `$db`, `lsid`, `txnNumber` and the other protocol fields itself. A key of that kind in the agent's document is refused rather than left to the client to overwrite. Only the top level of the command, and of the command inside `explain`, is checked: a filter may name a field `lsid`.

### writesWith and checkPipeline

```mermaid
flowchart TD
    W1["writesWith of the name and writes"] --> W2{"the name, lower-cased, in NEVER_COMMANDS lower-cased, or starts with replset?"}
    W2 -->|"yes"| E1["REFUSE: the command NAME is never allowed"]
    W2 -->|"no"| W3{"in READ_COMMANDS, compared as written?"}
    W3 -->|"yes"| W4["false: a read"]
    W3 -->|"no"| W5{"the target has writes?"}
    W5 -->|"no"| E2["REFUSE: the command NAME is not a read command, and this target does not allow writes"]
    W5 -->|"yes"| W7{"in WRITE_COMMANDS, compared as written?"}
    W7 -->|"no"| E5["REFUSE: the command NAME is neither a read command nor one of the commands that change data, short command not allowed"]
    W7 -->|"yes"| W6["true: a write, allowed only by a rule"]
    P1["checkPipeline of the pipeline"] --> P2{"a list?"}
    P2 -->|"no"| E3["REFUSE: aggregate needs a pipeline, a list of stages"]
    P2 -->|"yes"| P3{"each stage a plain object with exactly one key?"}
    P3 -->|"no"| E4["REFUSE: each stage of the pipeline must be an object with exactly one key, the stage name"]
    P3 -->|"yes"| P5["OK"]
```

On a target with `writes`, the read list and `WRITE_COMMANDS` are an allow list: `usersInfo`, `currentOp`, `profile`, `renameCollection` and every other administration command are refused, whatever the rules say. `NEVER_COMMANDS` stays as a second line: it is checked first and compared without regard to case. The forbidden stages are looked for at every depth by `judgeCommand`, so `checkPipeline` checks only the shape of the top pipeline.

### boundCommand and ownLimit

Run by `perform` on the judged copy, after the decision; the same object is returned.

```mermaid
flowchart TD
    B1["boundCommand of the document and the call's time limit"] --> B0{"the command is explain?"}
    B0 -->|"yes"| BX["boundCommand of the command inside it, with the same time limit"]
    BX --> B2
    B0 -->|"no"| B2{"the command is find?"}
    B2 -->|"yes"| B3{"ownLimit: limit an integer from 1 to RESULT_LIMIT?"}
    B3 -->|"yes"| B4["keep it"]
    B3 -->|"no"| B5["limit becomes 100"]
    B4 --> B6["batchSize the same as limit, singleBatch true"]
    B5 --> B6
    B2 -->|"no"| B7{"aggregate?"}
    B7 -->|"yes"| B8["cursor becomes batchSize 100, whatever was sent"]
    B6 --> B9{"find, aggregate, count, distinct, listCollections, collStats or dbStats?"}
    B8 --> B9
    B7 -->|"no"| B9
    B9 -->|"no"| B12["OK: the document"]
    B9 -->|"yes"| B10["most: the time limit minus 1000 ms, at least 1"]
    B10 --> B11{"maxTimeMS an integer from 1 to most minus 1?"}
    B11 -->|"yes"| B12
    B11 -->|"no"| B13["maxTimeMS becomes most"]
    B13 --> B12
```

### uriPieces

The one rule that finds the user information and the host list of a connection string, as text. `passwordParts`, `serviceAddress` and `throughTunnel` all use it, so the host that a tunnel reaches, the host list that is replaced and the passwords that are hidden are found in the same place.

```mermaid
flowchart TD
    U1["uriPieces of a connection string"] --> U2{"a scheme and two slashes at the start?"}
    U2 -->|"no"| U3["null"]
    U2 -->|"yes"| U4["the host part: the rest up to the first question mark or hash, or all of it, so a raw slash in the password is kept"]
    U4 --> U5["auth: the host part up to and with its last at sign, or empty without one"]
    U5 --> U6["hosts: from there to the first slash, or to the end of the host part"]
    U6 --> U7["path: from that slash to the end of the host part, or empty"]
    U7 --> U8{"the rest after the host part starts with a question mark?"}
    U8 -->|"yes"| U9["query: the text after it up to the first hash, or to the end"]
    U8 -->|"no"| U10["query: null"]
    U9 --> U11["fragment: the text from the first hash of that rest, or empty"]
    U10 --> U11
    U11 --> U12["OK: scheme, auth, hosts, path, query, fragment, which joined in this order give the string back"]
```

### passwordParts

```mermaid
flowchart TD
    W1["passwordParts of a connection string"] --> W2["uriPieces"]
    W2 -->|"null"| W4["none"]
    W2 --> W5["the user information: auth without its at sign, or nothing without one"]
    W5 --> W6["the password: the user information after its first colon, or nothing without one"]
    W6 --> W7["the options: the value of every option whose name ends in password, in any case"]
    W7 --> W10["secretProperties of each authMechanismProperties option, any case of its name"]
    W10 --> W8["the password, the option values and the property values that are not empty, each by bothForms"]
    B1["bothForms of a value"] --> B2{"the percent-decoding throws?"}
    B2 -->|"yes"| B3["the value as written, twice"]
    B2 -->|"no"| B4["the value as written, and decoded"]
    W8 --> W9["OK: every form, which hiddenForms gives to the core to hide in the output, with the whole connection string"]
    P1["secretProperties of the raw option value"] --> P2["the entries: split on a comma or on percent 2C"]
    P2 --> P3{"an entry has a colon or percent 3A, and the name before the first one ends in TOKEN or PASSWORD, any case?"}
    P3 -->|"yes"| P4["the value after it, as written, later colons kept"]
    P3 -->|"no"| P5["nothing from that entry"]
```

`mongodb://u:pa@ss@h/db` gives `pa@ss`, as the driver reads it, `mongodb://u:p/ss@h/db` gives `p/ss`, `?tlsCertificateKeyFilePassword=...` gives its value, and `?authMechanismProperties=AWS_SESSION_TOKEN:...` gives the token. As the user information ends at the last `@` before `?` or `#`, a path that holds `@` and a colon before it (`mongodb://h:1/d@x`) gives a piece that is not a password; it is hidden too, which is safe.

### optionNames and serviceAddress

`MONGO_PORT` is 27017. `TUNNEL_REFUSALS` holds the texts of the refusals; none holds any part of the string, as each becomes the SKIPPED reason of the target. `optionNames` reads each name of a query as the driver does (`URLSearchParams`: a plus sign is a space, a percent escape is decoded, a bad escape is kept as written) and lower-cases it, as the driver compares names: `TLS`, `%74ls` and `t%4Cs` are all `tls`, so no spelling gets past a refusal.

```mermaid
flowchart TD
    A1["serviceAddress of a string that passed uriProblem"] --> A2{"starts with mongodb+srv?"}
    A2 -->|"yes"| R1["REFUSE srv: the driver finds its hosts in DNS"]
    A2 -->|"no"| A3["uriPieces"]
    A3 --> A4{"more at signs in the whole string than the one of auth?"}
    A4 -->|"yes"| R2["REFUSE at: write it as percent 40, the driver could read it as the end of the user information"]
    A4 -->|"no"| A5{"auth holds a slash?"}
    A5 -->|"yes"| R3["REFUSE slash: write it as percent 2F"]
    A5 -->|"no"| A6{"hosts empty?"}
    A6 -->|"yes"| R4["REFUSE noHost"]
    A6 -->|"no"| A7{"hosts holds a comma?"}
    A7 -->|"yes"| R5["REFUSE several: a tunnel reaches one host"]
    A7 -->|"no"| A8{"hosts holds a percent sign, or ends in .sock in any case?"}
    A8 -->|"yes"| R6["REFUSE socket"]
    A8 -->|"no"| A9["optionNames of the query, none without one"]
    A9 --> A10{"a name starts with tls or ssl?"}
    A10 -->|"yes"| R7["REFUSE tls, whatever the value: the name check of the driver cannot pass through a replaced host"]
    A10 -->|"no"| A11{"a name is loadbalanced, whatever the value?"}
    A11 -->|"yes"| R8["REFUSE loadBalanced"]
    A11 -->|"no"| A12{"a name starts with proxy?"}
    A12 -->|"yes"| R9["REFUSE proxy: it would send the connection past the tunnel"]
    A12 -->|"no"| A13{"hosts has a colon after its closing bracket, or anywhere without a bracket?"}
    A13 -->|"yes"| A14["OK: hosts as written, host and port, or bracketed IPv6 and port"]
    A13 -->|"no"| A15["OK: hosts and port 27017"]
```

The tunnel engine checks the address again (`host:port` or `[v6]:port`, and IPv6 only without jumps), so a broken port is refused there with its own text. A fragment is not read for options: the driver ignores it.

### throughTunnel

```mermaid
flowchart TD
    T1["throughTunnel of the string and the loopback address"] --> T2["uriPieces of the string"]
    T2 --> T3{"a query?"}
    T3 -->|"no"| T4["no option kept"]
    T3 -->|"yes"| T5["the query split on each and sign, as written"]
    T5 --> T6["drop each empty piece, and each piece whose name by optionNames is directconnection, in any spelling"]
    T4 --> T6a{"a kept piece whose name by optionNames is serverselectiontimeoutms, in any spelling, even with an empty value?"}
    T6 --> T6a
    T6a -->|"yes"| T7["the options: those kept, then directConnection=true, joined by and signs"]
    T6a -->|"no"| T6b["the options: those kept, then serverSelectionTimeoutMS=TUNNEL_SELECTION_MS, 30000,<br/>then directConnection=true, joined by and signs. mongosh would wait only 2 s for a host 127.0.0.1"]
    T6b --> T8
    T7 --> T8["scheme, auth as written, the loopback address in place of the host list"]
    T8 --> T9{"a path?"}
    T9 -->|"yes"| T10["the path as written"]
    T9 -->|"no"| T11["a slash"]
    T10 --> T12["then a question mark, the options and the fragment as written"]
    T11 --> T12
    T12 --> T13["OK: the string for mongosh. Nothing is decoded and written again, so every password stays in the form passwordParts found it"]
```

### The lists as built

| List | Entries |
| --- | --- |
| `READ_COMMANDS` (compared as written) | `find`, `aggregate`, `count`, `distinct`, `listCollections`, `listIndexes`, `listDatabases`, `collStats`, `dbStats`, `serverStatus`, `ping`, `hello`, `isMaster`, `buildInfo`, `connectionStatus`, `hostInfo`, `whatsmyuri`, `explain` (judged by its inner command). `dataSize` is not on it: it takes a full namespace and so reaches other databases |
| `WRITE_COMMANDS` (compared as written; only with `writes`) | `insert`, `update`, `delete`, `findAndModify`, `createIndexes`, `dropIndexes`, `create`, `drop` |
| `NEVER_COMMANDS` (compared lower-cased, with every name that starts with `replSet`) | `eval`, `mapReduce`, `mapreduce`, `shutdown`, `fsync`, `replSetReconfig`, `createUser`, `updateUser`, `dropUser`, `dropAllUsersFromDatabase`, `grantRolesToUser`, `revokeRolesFromUser`, `createRole`, `updateRole`, `dropRole`, `dropAllRolesFromDatabase`, `grantPrivilegesToRole`, `revokePrivilegesFromRole`, `setParameter`, `getParameter`, `setFeatureCompatibilityVersion`, `dropDatabase`, `killOp`, `killSessions`, `killAllSessions`, `killCursors`, `getMore`, `logRotate`, `compact`, `repairDatabase`, `copydb`, `clone`, `applyOps`, `getLog`, `getCmdLineOpts`, `connPoolSync`, `authenticate`, `logout`, `saslStart`, `saslContinue` |
| `FORBIDDEN_KEYS` (any depth, compared exactly) | `$where`, `$function`, `$accumulator`, `$out`, `$merge`, `$code`, `$scope` |
| `FORBIDDEN_STAGES` (any depth) | `$currentOp`, `$listSessions`, `$listLocalSessions`, `$changeStream` |
| `JOIN_STAGES` (any depth; refused unless the target sets `joins`, then never sent to the reviewer) | `$lookup`, `$graphLookup`, `$unionWith` |
| `PROTOCOL_KEYS` (top level, with every key that starts with `$`) | `lsid`, `txnNumber`, `autocommit`, `startTransaction` |
| `VIEW_KEYS` (top level of `create`; refused unless the target sets `joins`) | `viewOn`, `pipeline` |

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `unknown argument` | the call holds an argument other than `target`, `command` and `timeout_seconds` |
| `not an object` | `command` is not one plain JSON object |
| `nested too deep` | an object or a list deeper than 20 levels, the document itself being level 1 |
| `bad key` | a key named `__proto__`, or a key with a NUL, at any depth |
| `not JSON` | a value JSON cannot hold |
| `command too large` | the JSON text of the document is over 64 KiB |
| `empty command` | a document, or the document inside `explain`, without a key |
| `bad command name` | a first key that is not a letter then letters, digits and `_`, or is `constructor` or `prototype` |
| `bad collection name` | the first value is a string that is empty, longer than 255 characters, or holds a space or a control character |
| `forbidden key` | a key of `FORBIDDEN_KEYS` at any depth |
| `command never allowed` | a command of `NEVER_COMMANDS` or starting with `replSet`, at the top or inside `explain` |
| `not a read command` | a command outside `READ_COMMANDS` on a target without `writes` |
| `command not allowed` | on a target with `writes`, a command on neither `READ_COMMANDS` nor `WRITE_COMMANDS` |
| `join stage` | a stage of `JOIN_STAGES` at any depth, on a target without `"joins": true` |
| `view refused` | `create` with a key of `VIEW_KEYS`, at the top or inside `explain`, on a target without `"joins": true` |
| `protocol key` | a top-level key that starts with `$`, or one of `PROTOCOL_KEYS` |
| `bad pipeline` | `aggregate` without a list as its pipeline, or a stage that is not an object with exactly one key |
| `forbidden stage` | a stage of `FORBIDDEN_STAGES` at any depth |
| `bad explain` | `explain` whose value is not a plain object, or that holds another `explain` |

## src/kinds/mongodb/script.js

`FIXED_SCRIPT` is the only code `mongosh` runs for the `mongodb` kind, the same text for every call; nothing in it is built from the agent's input, the inventory or the environment. `CLIENT_ARGS` is the frozen argument array of every call: `--nodb`, `--quiet`, `--norc`, `--eval` and the script. The script reads three variables of the client's environment: `MGO_URI` (the connection string), `MGO_DB` (the database) and `MGO_DOC` (the bounded document as JSON text). It uses no `eval`, `Function`, `load` or `require`, and never prints the environment. `mongosh --eval` prints the value of the script's last expression unless it is `undefined`, so the print of the reply is a `void` expression: the reply is the whole standard output.

### The steps of the fixed script

```mermaid
flowchart TD
    S1["connect with MGO_URI, then getSiblingDB of MGO_DB"] --> S2["EJSON.parse of MGO_DOC: data, never code"]
    S2 --> S3["runCommand of the document"]
    S3 --> S4{"the reply has a cursor whose id is not 0?"}
    S4 -->|"yes"| S5["runCommand killCursors: the collection from the cursor's ns after the first dot, the id from the reply"]
    S5 --> S6["the cursor id in the reply becomes 0"]
    S6 --> S7["stderr: more results exist, only the first batch is shown and the cursor was closed"]
    S4 -->|"no"| S8["stdout: EJSON.stringify of the reply, indented by 2, in a void expression"]
    S7 --> S8
    S1 -->|"any step throws"| X1["stderr: error, the codeName, else the error's name, else Error, then the message"]
    S2 -->|"throws"| X1
    S3 -->|"throws"| X1
    S5 -->|"throws"| X1
    X1 --> X2["quit with exit code 1, no stack and no connection string"]
```

## src/kinds/mongodb/index.js

The `mongodb` kind: a database reached with `mongosh` inside `ksproxy start`, which holds the connection string. Its names are `mongodb` for the key and the word, `mongo` for the flag, `mgo` for the label; its tool is `mongodb_command { target, command, timeout_seconds? }` with `detailShape: 'object'`, so the call is `{ command }` and the audit field is `request`.

### validate: checkDatabase, checkFlag and checkMongoAllow

```mermaid
flowchart TD
    V1["validate of an entry"] --> V2["checkKeys: name, uriEnv, database, writes, joins, description, allow, review"]
    V2 --> V3["checkSecretVariable of uriEnv, which holds the connection string"]
    V3 --> D1["checkDatabase"]
    D1 --> D2{"a string of 1 to 63 characters without the characters in the table below, a space or a control character?"}
    D2 -->|"no"| E1["ERROR: database: must be 1 to 63 characters without the characters below, spaces or control characters"]
    D2 -->|"yes"| W1["checkFlag of writes, then checkFlag of joins"]
    W1 --> W2{"absent?"}
    W2 -->|"yes"| W3["false"]
    W2 -->|"no"| W4{"true or false?"}
    W4 -->|"no"| E2["ERROR: KEY: must be true or false"]
    W4 -->|"yes"| W5["as given"]
    W3 --> A1["checkMongoAllow"]
    W5 --> A1
    A1 --> A2{"allow is any?"}
    A2 -->|"yes"| E3["ERROR: allow: any is not supported for mongodb targets, list the commands"]
    A2 -->|"no"| A3["checkAllow without any, then checkReview without programs"]
    A3 --> A4["OK: kind mongodb, name, uriEnv, database, writes, joins, description or empty, allow, review"]
```

`joins` lets a command use `$lookup`, `$graphLookup` and `$unionWith`, which read collections other than the one a rule names. Without it, `judgeCommand` refuses them.

| Refused in a database name |
| --- |
| `/` `\` `.` `"` `$` `*` `<` `>` `:` `\|` `?`, a space, a control character |

### The session: secrets, openingMessage, open with uriProblem, record and hint

```mermaid
flowchart TD
    S1["secrets of a target"] --> S2["env: uriEnv, files: none"]
    M1["openingMessage"] --> M2{"writes?"}
    M2 -->|"yes"| M3["database NAME, connection string from VAR, writes allowed by rule"]
    M2 -->|"no"| M4["database NAME, connection string from VAR, read only"]
    O1["open of the target with env and secrets"] --> U1["uriProblem of the value of uriEnv"]
    U1 --> U2{"starts with mongodb:// or mongodb+srv:// and holds no control character?"}
    U2 -->|"no"| E1["FAIL: VAR does not hold a connection string that starts with mongodb:// or mongodb+srv://, never the value"]
    U2 -->|"yes"| O2["resolveProgram of mongoshBin, with the PATH of start"]
    O2 --> O3{"an error?"}
    O3 -->|"yes"| E2["FAIL: the error, for example program mongosh was not found on PATH"]
    O3 -->|"no"| O4["OK: the absolute program as an extra"]
    R1["record"] --> R2["kind, name, description, allow, database, uriEnv, writes, joins, program, state up, review true when reviewed"]
    H1["hint"] --> H2{"a description?"}
    H2 -->|"yes"| H3["database NAME, a dash and the description"]
    H2 -->|"no"| H4["database NAME"]
    D1["downMessage and backMessage"] --> D2["the call service is not answering, the call service is back"]
```

### decide: decideMongo and notReviewedWhy

```mermaid
flowchart TD
    D1["decideMongo of the target and the call"] --> D2["readCommand, then judgeCommand with the target's writes and joins"]
    D2 -->|"throws"| R1["REFUSE: its reason and short text, without unmatched: no rule, reviewer or check gets past it"]
    D2 --> D3["decide of allowlist with the words and the target's allow: star, dots, backslash star and regex of the words joined by spaces"]
    D3 --> D4["the decision with the words as argv"]
    D4 --> D5{"allowed?"}
    D5 -->|"yes"| D6["OK: the decision"]
    D5 -->|"no"| W1["notReviewedWhy of the judged command"]
    W1 --> W2{"a write?"}
    W2 -->|"yes"| W3["notReviewed: a command outside the read list runs only when a rule allows it"]
    W2 -->|"no"| W4{"joins? only on a target with joins true"}
    W4 -->|"yes"| W5["notReviewed: it reads other collections through the join stages, which the reviewer cannot see"]
    W4 -->|"no"| W6["no note: unmatched, the reviewer may be asked"]
```

### perform: performMongo

```mermaid
flowchart TD
    P1["performMongo of the recorded target, the decision and the call's context"] --> P2["readCommand of the input: a decision after review keeps only the words"]
    P2 --> P3["judgeCommand of that copy again, with the target: a throw ends the call as call failed"]
    P3 --> P4["boundCommand of that same copy with the call's time limit"]
    P4 --> P5["runClient: the recorded program, CLIENT_ARGS, no words, homeInWorkFolder true"]
    P5 --> P6["the child's environment: PATH, LANG, LC_ALL, TMPDIR, MGO_URI by clientUri, MGO_DB, MGO_DOC, and HOME the call's working folder"]
    P6 --> P7{"the opened entry has a tunnel?"}
    P7 -->|"no"| P8["OK: the result of runClient as it is, nothing hidden here"]
    P7 -->|"yes"| P9["OK: the result with tunnelHidden replaced by hidden in stdout and stderr"]
    H1["hiddenForms of the target and the secrets"] --> H2["passwordParts of the connection string: each password in it as written and decoded"]
    H2 --> H3["then jsonForms of the whole string and those passwords: the fixed script prints the reply as extended JSON. The core hides them with the whole string"]
```

### tunnelTo: tunnelToMongo, clientUri and tunnelHidden

The kind has `tunnelListener: true`: `mongosh` is a program, so it connects to the loopback listener of the tunnel, `tunnel.host` and `tunnel.port` of the opened entry. It has no `tunnelChecksCertificate`, as TLS through a tunnel is refused, so `start` prints its WARN for every tunnelled mongodb target. It has no `tunnelProblem`: the host and the options are inside the secret, so every check waits for `tunnelTo` at open.

```mermaid
flowchart TD
    T1["tunnelToMongo of the target and the secrets"] --> T2["uriProblem"]
    T2 -->|"a problem"| T3["error: VAR does not hold a connection string that starts with mongodb:// or mongodb+srv://"]
    T2 -->|"none"| T4["serviceAddress of the string: host and port, or error with a refusal"]
    C1["clientUri of the tunnel of the entry and the string"] --> C2{"a tunnel?"}
    C2 -->|"no"| C3["the string as it is, byte for byte"]
    C2 -->|"yes"| C4["throughTunnel with tunnel.host, a colon and tunnel.port"]
    H1["tunnelHidden of the target, the secrets, the string for mongosh and the tunnel"] --> H2["every secret value and hiddenForms, as the core hides them"]
    H2 --> H3["the string for mongosh and its jsonForms"]
    H3 --> H4["the loopback address, host colon port"]
```

The core hides only the secret values and `hiddenForms(target, secrets)`, which know no port: no hook lets a kind add a text to hide per opened entry. So a call through a tunnel hides the rewritten string and the loopback address itself, which `mongosh` names in a connection error. The secrets are hidden in the same step, with merged spans, so that taking out the address can never split a password that holds it. The doctor check needs no such step: its detail is always one of the fixed texts of `clientVerdict`.

`mongosh` keeps a log of every run under its home folder (`.mongodb/mongosh/`), with the commands it ran and their arguments, and reads its settings from there. With `HOME` set to the call's working folder, the log and the settings are written into that folder, which `runClient` removes when the call ends, also after an error or at the time limit. Nothing is written to the home folder of `ksproxy start`. No settings file is written: whether `mongosh` reads its telemetry setting from that folder is not confirmed, so telemetry is left to the owner to check.

### The tool: auditedDetail, detailText and checkInput

```mermaid
flowchart TD
    A1["auditedDetail of the call"] --> A2{"command an object that is not a list?"}
    A2 -->|"no"| A3["command null, collection null"]
    A2 -->|"yes"| A4["command: the first key clipped to 64, or null without a key"]
    A4 --> A5{"its value a string?"}
    A5 -->|"yes"| A6["collection: the value clipped to 128"]
    A5 -->|"no"| A7["collection null. Never the filter, the pipeline or any value"]
    T1["detailText of the recorded detail"] --> T2{"command a string?"}
    T2 -->|"no"| T3["(invalid)"]
    T2 -->|"yes"| T4{"collection a string?"}
    T4 -->|"yes"| T5["the command and the collection"]
    T4 -->|"no"| T6["the command"]
    C1["checkInput of the words after the name"] --> C2["joined by spaces, then JSON.parse"]
    C2 --> C3{"parsed?"}
    C3 -->|"yes"| C4["command: the parsed value"]
    C3 -->|"no"| C5["command: the text, which the reader refuses as not an object"]
```

### The notes: agentSection, agentLines and code

```mermaid
flowchart TD
    N1["agentSection of a session target"] --> N2["the heading with the description when there is one"]
    N2 --> N3["agentLines: the tool and the document format with an example, the database, Extended JSON"]
    N3 --> N4["the allowed commands by describeAllow, and the words a rule sees"]
    N4 --> N5{"writes?"}
    N5 -->|"yes"| N6["the commands that change data run when a rule names them and are never reviewed, every other command is refused"]
    N5 -->|"no"| N7["read only, with the read commands"]
    N6 --> N8["never allowed: the keys and stages anywhere, each written as code by code, and the commands"]
    N7 --> N8
    N8 --> N13["the protocol keys at the top are refused"]
    N13 --> N9["results are bounded to 100, a cursor is closed, maxTimeMS of the timed commands and of the command inside explain"]
    N9 --> N14{"joins?"}
    N14 -->|"yes"| N15["the join stages read other collections and are never reviewed"]
    N14 -->|"no"| N16["the join stages are refused on this target, and so is create with viewOn or pipeline"]
    N15 --> N10{"reviewed?"}
    N16 --> N10
    N10 -->|"yes"| N11["REVIEWED"]
    N10 -->|"no"| N12["nothing more"]
```

### doctorMongo

```mermaid
flowchart TD
    D1["doctorMongo of opened and the context"] --> P1["programOf the entry"]
    P1 --> P2{"the entry has a program?"}
    P2 -->|"yes, after open"| P3["that program"]
    P2 -->|"no: the trial of a tunnel runs before open"| P4["resolveProgram of mongoshBin, as open does"]
    P4 -->|"an error"| E1["FAIL: the error, the secret values and the password parts hidden"]
    P3 --> D2["runClient with that program and the fixed client arguments, MGO_URI by clientUri with the tunnel of the entry, the database and the document ping 1 in the environment,<br/>HOME in the working folder of the call, removed when it ends, 16 KiB at most and the signal"]
    P4 --> D2
    D2 --> D3["clientVerdict named mongosh, the secret values and the password parts hidden"]
    D3 --> D4{"exit code 0 and the JSON output has ok 1?"}
    D4 -->|"yes"| D5["OK: ping answered"]
    D4 -->|"no"| D6["FAIL: authentication failed, connection refused, could not connect, exited with code N, could not be started, an answer that was not as expected, timed out or stopped"]
```

## src/kinds/engines/sql.js

The SQL reader. It stands between an untrusted agent and a database client that can run programs on this machine, so a statement it accepts is exactly one statement of plain SQL, split into words. `dialect` is `postgres`, `mysql` or `sqlite`. `MAX_STATEMENT_BYTES` is 16384. In a rule, `LITERAL_STAR` (backslash star) is the SQL star and `REST` (three dots) is the rest; `STAR_WARNING` is the text of the bare-star warning, `NAME_HOLE_WARNING` that of a star where only a name can stand, and `MODULE_HOLE_WARNING` that of a star in the arguments of a sqlite virtual table. `SQLITE_NAME_TEXT` is the reason of a single-quoted text where sqlite reads a name, and `SQLITE_RULE_NAME_WARNING` the warning of a sqlite rule that holds one. A star in a word rule is one value: a number, one single-quoted string, or in sqlite one blob literal. Quoted strings and names keep their quotes, so `'x'`, `x` and, in sqlite, `[x]` are different words.

### readStatement and readWords

```mermaid
flowchart TD
    S1["readStatement of text and dialect"] -->|"readWords with rule false"| W2{"a string?"}
    R1["splitRule of rule and dialect"] -->|"readWords with rule true"| W2
    W2 -->|"no"| E1["REFUSE: the statement must be a string, short invalid statement"]
    W2 -->|"yes"| W3{"over MAX_STATEMENT_BYTES in UTF-8?"}
    W3 -->|"yes"| E2["REFUSE: the statement is longer than 16384 bytes, short statement too long"]
    W3 -->|"no"| W4{"a control character anywhere, inside quotes too: C0 but tab, newline and CR, DEL, C1?"}
    W4 -->|"yes"| E3["REFUSE: the statement contains a control character, short control character"]
    W4 -->|"no"| W5["scan into words: see scan"]
    W5 --> W6{"a semicolon word that is not the last word?"}
    W6 -->|"yes"| E4["REFUSE: only one statement is allowed, short more than one statement"]
    W6 -->|"no"| W7["a last semicolon is dropped"]
    W7 --> W8{"no words left?"}
    W8 -->|"yes"| E5["REFUSE: the statement is empty, short empty statement"]
    W8 -->|"no, readStatement"| S2{"mysql, and the first word is a word of the mysql client?"}
    S2 -->|"yes"| E6["REFUSE: WORD is a command of the mysql client, not SQL, short client command"]
    S2 -->|"no"| S4{"sqlite, and a line of only go in any case or a slash, with blanks around, SQLITE_END_LINE?"}
    S4 -->|"yes"| E8["REFUSE: only one statement is allowed, the sqlite3 client ends a statement at such a line, short more than one statement"]
    S4 -->|"no"| S5{"sqlite, and sqliteNameAt of the words is not -1?"}
    S5 -->|"yes"| E9["REFUSE: SQLITE_NAME_TEXT, short string as name"]
    S5 -->|"no"| S3["OK: the words"]
    W8 -->|"no, splitRule"| R2{"three dots as a word that is not the last?"}
    R2 -->|"yes"| E7["REFUSE: three dots are only allowed as the last word, short rest not last"]
    R2 -->|"no"| R3["OK: the rule words"]
```

The words of the mysql client: `system`, `source`, `delimiter`, `tee`, `notee`, `pager`, `nopager`, `edit`, `use`, `connect`, `charset`, `warnings`, `nowarning`, `prompt`, `rehash`, `status`, `help`, `quit`, `exit`, `go`, `ego`, `print`, `resetconnection`, `query_attributes`, `ssl_session_data_print`, `clear` and `?`. The client takes them as its own commands when they start a statement, in any case.

`SQLITE_END_LINE`: the sqlite3 client takes a line that holds only `go` (in any case) or `/`, with spaces, tabs or a carriage return around it, as the end of a statement, as if it were `;`, and runs what follows as a second statement (seen on sqlite3 3.50.4 and 3.51.0: `select 1`, a line `go`, then `create table y(a)` created the table). A line is the text between two newlines, as the client reads it; a lone carriage return does not end a line. Every line is checked, inside a quote too, so a string that holds such a line is refused as well. A rule is not checked for it, as a rule is not checked for the words of the mysql client: the statement is.

### scan

```mermaid
flowchart TD
    C0["scan of text, dialect, rule: the next character"] --> C1{"space, tab, newline or CR?"}
    C1 -->|"yes"| C0
    C1 -->|"no"| C2{"a quote of the dialect: single or double for all, backtick for mysql and sqlite, open square bracket for sqlite?"}
    C2 -->|"yes"| C3["quotedEnd: the quoted text is one word, kept as written"]
    C3 --> C0
    C2 -->|"no"| C4{"a letter, digit or underscore?"}
    C4 -->|"yes"| C5["the run of them, lower-cased, then checkPrefix, which gives the end of the word: after the quote of a sqlite blob"]
    C5 --> C0
    C4 -->|"no"| C6{"a backslash?"}
    C6 -->|"yes, rule and a star follows"| C7["the word backslash star, LITERAL_STAR"]
    C7 --> C0
    C6 -->|"yes, otherwise"| E1["REFUSE: a backslash is not allowed outside a quoted string, short backslash"]
    C6 -->|"no"| C8{"a dollar sign?"}
    C8 -->|"postgres, and dollar, an optional tag, dollar"| E2["REFUSE: dollar-quoted text is not allowed, short dollar quote"]
    C8 -->|"any other"| E3["REFUSE: dollar is not allowed outside a quoted string, short dollar sign"]
    C8 -->|"no"| C9{"two dashes, slash star, or for mysql the hash sign?"}
    C9 -->|"yes"| E4["refuseComment, short comment"]
    C9 -->|"no"| C10{"rule and three dots here?"}
    C10 -->|"yes"| C11["the word REST"]
    C11 --> C0
    C10 -->|"no"| C12{"one of the punctuation marks, and in sqlite not the at sign, colon or hash sign?"}
    C12 -->|"yes"| C13["the mark as its own word"]
    C13 --> C0
    C12 -->|"no"| E5["REFUSE: character X is not allowed outside a quoted text, short character not allowed"]
```

The punctuation marks are `( ) , . = < > + - * / % ! | & ^ ~ : ; [ ] { } ? @ #` (`#` for postgres only, as it starts a comment in mysql). `describeChar` names a character above `~` as `U+XXXX` and any other in double quotes; a backtick in postgres, `@`, `:` and `#` in sqlite, and any character beyond ASCII outside a quote end here.

In sqlite, `@`, `:`, `#` and `$` start a parameter (`SQLITE_PARAMETER_MARKS` holds the first three; `$` is refused in every dialect). A parameter of the form `@name(...)` takes every character up to the next `)` or blank, a quote and a `;` too. So in `select @a(') ; delete from t; select (')` the reader would see one string where sqlite sees a parameter, a `;` and a second statement: on sqlite3 3.50.4 and 3.51.0 the second statement ran. The three marks are therefore not punctuation marks in sqlite. This also covers a line that starts with `#`, which the sqlite3 client skips as a comment line before a statement starts. `?` stays a mark: `?1` takes only digits.

### quotedEnd, checkPrefix and refuseComment

```mermaid
flowchart TD
    Q1["quotedEnd of text, start, dialect"] --> Q6["the closing character: a closing square bracket for an open one, else the same quote"]
    Q6 --> Q2{"the next character?"}
    Q2 -->|"none left"| E1["REFUSE: the quote Q is not closed, short unterminated quote"]
    Q2 -->|"the closing character, doubled"| Q7{"a sqlite name in square brackets?"}
    Q7 -->|"yes"| E8["REFUSE: a closing square bracket inside a name in square brackets is not allowed, sqlite has no escape for it, short bracket in name"]
    Q7 -->|"no"| Q3["part of the text, go on after both"]
    Q3 --> Q2
    Q2 -->|"the closing character alone"| Q4["OK: the end, after it"]
    Q2 -->|"a backslash"| E2["REFUSE: a backslash inside a quoted text is not allowed, then BACKSLASH_WHY of the dialect, short backslash"]
    Q2 -->|"anything else"| Q5["part of the text"]
    Q5 --> Q2
```

```mermaid
flowchart TD
    P1["checkPrefix of the word and what follows"] --> P5{"sqlite, the word x, and a single quote right after it?"}
    P5 -->|"yes"| P6["a blob literal: the end is quotedEnd from that quote, the word is x and the quoted text as written"]
    P5 -->|"no"| P2{"a quote of the dialect right after the word?"}
    P2 -->|"yes, postgres, the word e and a single quote"| E3["REFUSE: an escape string is not allowed, short escape string"]
    P2 -->|"yes, any other"| E4["REFUSE: a prefixed string WORD Q is not allowed, short prefixed string"]
    P2 -->|"no"| P3{"postgres, the word u, then an ampersand and a quote?"}
    P3 -->|"yes"| E5["REFUSE: a unicode escape string is not allowed, short prefixed string"]
    P3 -->|"no"| P4["OK: the word ends where its letters, digits and underscores end"]
    M1["refuseComment of dialect, versioned"] --> M2{"mysql slash star exclamation mark?"}
    M2 -->|"yes"| E6["REFUSE: a comment is not allowed, mysql runs the text of such a comment as SQL"]
    M2 -->|"no"| E7["REFUSE: a comment is not allowed in a DIALECT statement"]
```

`BACKSLASH_WHY` says why: for mysql, `mysql reads it as an escape`; for postgres, `postgres reads it as an escape when standard_conforming_strings is off`; for sqlite, `sqlite reads it as a plain character, but postgres and mysql read it as an escape, so a rule could not tell which is meant`. A postgres server reads a backslash in a plain string as text only while `standard_conforming_strings` is on. `psqlInvocation` sets it on, but the reader does not depend on that: with the setting off, `'\''` would end the string one quote later and let a second statement through.

In sqlite a name in square brackets ends at the first `]` and has no escape, as in sqlite itself. `[a]]` is refused with `a "]" inside a name in square brackets is not allowed: sqlite has no escape for it and ends the name at the first "]"` (where SQL Server would read the name `a]`); sqlite would refuse the lone `]` after `[a]` anyway. An open square bracket with no `]` after it is refused as `the quote [ is not closed`. A blob literal `X'..'` or `x'..'` is one word: `x` in lower case and the quoted text as written, so `X'00FF'` is the word `x'00FF'`. The reader does not check that the text is hex: sqlite refuses a bad blob before it runs anything. A word that touches a double quote, a backtick or an open square bracket is a prefixed string in sqlite (`x"a"`, `a[b]`), as in the other dialects.

### sqliteNameAt, quotedValue and itemValue: a single-quoted text is a value only

sqlite reads a single-quoted text as a name wherever its grammar wants a name and finds a string: `select * from 'users'` reads the table `users`, `insert into notes('done') values (1)` writes the column `done`, and `select 1 'n'` names the column `n`. A rule's `*` takes one value, and a quoted string is a value, so without this check the rule `update * set done = 1 where id = *` would let the agent change any table. The reader therefore keeps a single-quoted text in sqlite only where its words show a value, and refuses it anywhere else: where sqlite reads a name, and where sqlite refuses the statement, so nothing is guessed. Two places keep a text where sqlite reads no value: `on conflict('id')`, where sqlite reads an expression and refuses the statement, and the arguments of a virtual table (below).

```mermaid
flowchart TD
    N1["sqliteNameAt of the words"] --> N2["statementOf: the command after EXPLAIN or EXPLAIN QUERY PLAN, and for CREATE the object, with closesOf the words"]
    N2 --> N3{"ATTACH or DETACH?"}
    N3 -->|"yes"| N4["-1: they take only values, and the sqlite kind refuses them"]
    N3 -->|"no"| N5["a stack of brackets, first a values bracket, then each word in turn"]
    N5 --> N6{"which word?"}
    N6 -->|"open bracket"| N7["push a bracket of the kind groupKind gives"]
    N6 -->|"close bracket"| N8["pop, but never the first"]
    N6 -->|"clauseAt is true"| N9["the clause of the top bracket is this word"]
    N6 -->|"single-quoted, and quotedValue is false"| N10["this index: the reader refuses with SQLITE_NAME_TEXT"]
    N6 -->|"any other"| N5
    N7 --> N5
    N8 --> N5
    N9 --> N5
    Q1["quotedValue of the word at i"] --> Q2{"a dot before or after it, or an open bracket after it?"}
    Q2 -->|"yes"| Q3["false"]
    Q2 -->|"no"| Q4{"an open bracket or a comma before it?"}
    Q4 -->|"yes"| Q5["itemValue: false in names and columns, in keys when the item is the text alone, as the first word of a window, in tables but after a comma once a clause other than FROM, SET, WITH or WINDOW started, after a comma of FROM, SET, WITH or WINDOW"]
    Q4 -->|"no"| Q6{"what is before it?"}
    Q6 -->|"an operator mark or a word of SQLITE_VALUE_WORDS"| Q7["true"]
    Q6 -->|"from"| Q8["true only for the FROM of IS DISTINCT FROM"]
    Q6 -->|"into"| Q9["true only for VACUUM INTO"]
    Q6 -->|"any other"| Q10["true only for a word of SQLITE_EITHER that keywordAt finds to be the keyword, else false: an alias, a table, a type"]
```

`SQLITE_NAME_TEXT` is `a single-quoted text is allowed only where sqlite reads a value: here sqlite reads it as a name, such as a table, a column or an alias, or refuses it; quote a name with "...", backticks or [...]`, with the short reason `string as name`. The operator marks are `=`, `<`, `>`, `!`, `+`, `-`, `*`, `/`, `%`, `|`, `&` and `~`. `SQLITE_VALUE_WORDS` are `select`, `distinct`, `all`, `where`, `having`, `on`, `limit`, `when`, `then`, `else`, `case`, `and`, `or`, `not`, `is`, `between`, `escape`, `default` and `returning`. In a list of keys (`primary key (...)`, `unique (...)`, the columns of `create index ... on t (...)`) an item is a name when the text stands alone, followed by `,`, `)`, `collate`, `asc`, `desc` or `autoincrement` (`primary key('b' autoincrement)` makes `b` the key), and a value (an index expression) when more follows. sqlite drops the brackets around a whole item, so `(('b'))` and `(('b') collate nocase)` name the column `b`: a bracket that opens an item of a list of keys and is followed, after its close, by one of those words is a list of keys too, while `(('x') || body)` is an expression. In a bracket of tables (right after `from` or `join` but not the `from` of `is distinct from`, after a comma of `from`, or right after an open bracket inside one) sqlite reads a table, a join or a query: a text right after the open bracket is a table, and so is one after a comma, until a clause word other than `from`, `set`, `with` or `window` starts a query there. So `from ('users')`, `from t, ('users')`, `from (t, 'users')` and `join ('users')` read the table `users`, while `from (select 'a', 'b')` and `from (values ('a'))` keep their values. A comma inside a bracket of values, or in `select`, `group by`, `order by`, `limit`, `values` and `returning`, starts a value.

### groupKind, tableList, closesOf, nameLead and statementOf

```mermaid
flowchart TD
    G1["groupKind of the bracket at open, in this order"] --> G2{"the word before the bracket?"}
    G2 -->|"from but not after distinct, or join"| T1["tables"]
    G2 -->|"a comma or an open bracket, and tableList of the bracket around it"| T1
    G2 -->|"a comma or an open bracket in keys"| G9{"the word after its close, from closes, is a comma, a close bracket, collate, asc, desc or autoincrement?"}
    G9 -->|"yes: a whole item in a bracket of its own"| G4["keys"]
    G9 -->|"no, or the bracket is not closed: an expression"| G8["values"]
    G2 -->|"using, set, or foreign key"| G3["names"]
    G2 -->|"unique, or primary key"| G4
    G2 -->|"over, or as in a WINDOW clause"| G5["window"]
    G2 -->|"any other"| G6{"nameLead: the word before NAME or SCHEMA . NAME?"}
    G6 -->|"into, references, with, recursive, a comma of WITH, or as after INSERT INTO NAME"| G3
    G6 -->|"view, or exists in CREATE VIEW"| G3
    G6 -->|"table, or exists in CREATE TABLE"| G7["columns"]
    G6 -->|"on in CREATE INDEX"| G4
    G6 -->|"any other"| G8
    L1["tableList of a bracket"] --> L2["true when its clause is from, or it is a bracket of tables with no clause yet"]
    S1["closesOf the words"] --> S2["the index of the close bracket of each open bracket, by a stack in one pass, none for one not closed"]
```

closesOf runs once per statement, so a statement of many brackets is read in one pass. A bracket that is not closed makes no list of keys; sqlite refuses such a statement as incomplete input.

### clauseAt, keywordAt and endsValue

```mermaid
flowchart TD
    C1["clauseAt of the word at i"] --> C2{"which word?"}
    C2 -->|"from"| C3["true, but not after distinct"]
    C2 -->|"with"| C4["true only when NAME as, or NAME, a bracket, as, follows it, or follows the recursive after it: every WITH clause starts so, also inside INSERT, and an alias named with, or a table named with, with the alias recursive, does not"]
    C2 -->|"window"| C5["true when as stands two words later"]
    C2 -->|"any other"| C6["true for a word of SQLITE_CLAUSES"]
    K1["keywordAt of a word of SQLITE_EITHER"] --> K2{"which word?"}
    K2 -->|"any, right after a dot"| K7["false: a column or a table"]
    K2 -->|"by"| K3["true after order, group or partition"]
    K2 -->|"rows, range or groups after an open bracket"| K4["true"]
    K2 -->|"like, glob, regexp or match after not"| K5["endsValue of the word before the not"]
    K2 -->|"any other"| K6["endsValue of the word before"]
    E1["endsValue of the word at at"] --> E2["false for none, an open bracket, a comma, an operator mark, a word of SQLITE_VALUE_WORDS, from, join or in, after which a table starts, collate, as, over after a close bracket, a word of SQLITE_EITHER that is the keyword there, else true"]
```

`SQLITE_EITHER` are `by`, `like`, `glob`, `regexp`, `match`, `offset`, `rows`, `range` and `groups`: a value starts after each of them as a keyword, but sqlite also takes each as the name of a column or a table, so `select like 'x' from t` names the column `like` with the alias `x`, while `select a like 'x' from t` compares. After `in`, `collate`, `as` and the `over` of a window (after the `)` of a call) such a word is a table, a collation, an alias or a type, or a window, so `select 1 in like 'x'`, `select 'a' collate like 'x'` and `sum(id) over like 'x'` name the column `x`, and in `cast(1 as like 'x')` the text is part of the type. A column named `over` stays a column: `select over like 'x' from t` compares. Right after a `.` such a word is always a name, never a keyword: `select t.like 'x' from t` names the column `x` and is refused, while `select t.like like 'x' from t` compares. `SQLITE_CLAUSES` are `select`, `from`, `where`, `group`, `having`, `order`, `limit`, `window`, `values`, `set`, `returning`, `with`, `union`, `intersect` and `except`. sqlite also takes `with` and `window` as column names (`select with, 'x' from t`), so clauseAt counts them only where they start a clause. A WITH clause always starts with `with NAME as` or `with NAME (...) as`, with or without `recursive` after `with`, and clauseAt counts a `with` by that look-ahead only, wherever it stands: a `with` inside `insert into u with c as (...), 'd' as (...)` starts one, so `'d'` there is the name of a common table and is refused, while an alias named `with` starts none (`from t as with, u, ('users')` stays a list of tables, and `('users')` is refused; `select upper(a) as with, 'b' from t` keeps the value `'b'`). A table named `with` with the alias `recursive`, written without `as`, starts none either: `from with recursive, orders, ('users')` stays a list of tables, and `('users')` is refused, as sqlite reads the table `users` there. `statementOf` skips `explain` and `explain query plan`, and for `create` skips `temp`, `temporary` and `unique` to find the object. `nameLead` gives the word before `NAME (` or `SCHEMA . NAME (`.

Each place was run on node:sqlite (SQLite 3.54.1, an in-memory database): the lists `NAME_PLACES_SQLITE` and `VALUE_PLACES_SQLITE` in test/sql-reader.test.js hold every refused and every kept form. Each refused form gave the same result with its text written as a `"..."` name, or an error. Each kept form gave another result with its texts written as names, but for the arguments of ATTACH, DETACH and a PRAGMA, where a name and a value give the same, and for the one place below.

One place the reader cannot tell apart: the arguments of `create virtual table ... using MODULE(...)`. The module reads them its own way: fts5 takes `fts5('a')` as the column `a` and `content = 'users'` as the table `users`. The reader keeps them, and a `*` there gets `MODULE_HOLE_WARNING` (see moduleHole below).

### starWarning, nameHole, moduleHole, matchStatementRule, sqlRuleWarnings and sqlRuleWarning

```mermaid
flowchart TD
    A1["starWarning of rule words"] --> A2{"a star word right after select or after an open bracket?"}
    A2 -->|"yes"| A3["true"]
    A2 -->|"no"| A4["false"]
    H1["nameHole of rule words"] --> H2{"a star word right after from, join, into, update, table or describe, NAME_PLACES?"}
    H2 -->|"yes"| H3["true: only a name can stand there, and a star takes a value, so the rule can never match"]
    H2 -->|"no"| H4["false"]
    O1["moduleHole of rule words"] --> O2{"a star word after using NAME and an open bracket?"}
    O2 -->|"yes"| O3["true: a sqlite module reads its arguments its own way"]
    O2 -->|"no"| O4["false"]
    P1["ruleStatement of rule words"] --> P2["the words as a statement: a hole is the value 0, backslash star the SQL star, the three dots left out"]
    M1["matchStatementRule of words, rule, dialect"] --> M2{"isRegexRule?"}
    M2 -->|"yes"| M3["matchRuleDetail: the pattern on the words joined by single spaces, the whole of it, at most 1000 characters"]
    M2 -->|"no"| M4["matchSqlWords of the words and splitRule of the rule, see the next diagram"]
    M3 --> M6["true when not null"]
    W1["sqlRuleWarnings of allow and dialect"] --> W2["sqlRuleWarning of each rule: a list"]
    W2 --> W3{"isRegexRule?"}
    W3 -->|"yes"| W4["ruleWarning: this pattern can be very slow on some inputs, when it is"]
    W4 --> W9["then WIDE_WARNING when widePattern of regexSource of the rule"]
    W3 -->|"no"| W5["STAR_WARNING when starWarning of splitRule of it, then NAME_HOLE_WARNING when nameHole of it, then for sqlite MODULE_HOLE_WARNING when moduleHole of it, then SQLITE_RULE_NAME_WARNING when sqliteNameAt of ruleStatement of it is not -1"]
    W9 --> W8["allow[N]: the warning, for each warning of each rule, in order"]
    W5 --> W8
```

`STAR_WARNING` is `"*" matches one value here (a number or a quoted string); write \* for the SQL star`. `NAME_HOLE_WARNING` is `"*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule`. In sqlite the reader refuses a single-quoted text after these words (see sqliteNameAt), so such a rule never matches there either. `MODULE_HOLE_WARNING` is `"*" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = 'users' as a table); write each argument, or use a regex(...) rule`, for sqlite only. `SQLITE_RULE_NAME_WARNING` is `a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with "...", backticks or [...]`, for sqlite only: `select \* from 'orders' where id = *` and `select count(\*) 'n' from orders` get it. A rule that holds no warning gives no line, and the rule still works.

#### matchSqlWords and valueLength: a star is one value

In the SQL kinds a `*` hole matches one value, so that `where id = *` cannot be filled with a name such as `id`, which is true for every row. The reader splits `-1` into two words and `1.5` into three, so a hole takes 1 to 4 words. A sqlite blob literal (`x'00ff'`) is one word and one value, like a string; a name in square brackets is never a value. Only the sqlite reader gives a word that starts with `x'`: the other dialects refuse it as a prefixed string. It never tries a shorter number than the longest: where the rule words after a hole could also be read as part of a number (`limit * . *`), the longest reading is the only one, and it cannot allow more than the rule says. Every other kind keeps `matchWords`, where a star is one word.

```mermaid
flowchart TD
    S1["matchSqlWords of the words and the rule words"] --> S2["at: 0; the rule words without a last three dots"]
    S2 --> S3{"the next rule word?"}
    S3 -->|"a star"| S4["valueLength of the words at at"]
    S4 --> S5{"0?"}
    S5 -->|"yes"| F1["false"]
    S5 -->|"no"| S6["at moves past the value"]
    S3 -->|"backslash star"| S7{"the word at at is the SQL star?"}
    S3 -->|"another word"| S8{"the word at at is that word?"}
    S7 -->|"no"| F1
    S8 -->|"no"| F1
    S7 -->|"yes"| S9["at moves one word"]
    S8 -->|"yes"| S9
    S6 --> S3
    S9 --> S3
    S3 -->|"no rule word left"| S10{"the rule ended in three dots, or no word is left over?"}
    S10 -->|"yes"| T1["true"]
    S10 -->|"no"| F1
```

```mermaid
flowchart TD
    V1["valueLength of the words at at"] --> V2{"the word?"}
    V2 -->|"none"| Z["0"]
    V2 -->|"starts with a single quote, a string, or with x and a single quote, a sqlite blob"| V3["1"]
    V2 -->|"a minus or a plus sign"| V4{"signStarts: at the start, or after a punctuation mark that is not a closing bracket?"}
    V4 -->|"no, after a name, a value, a string or a closing bracket: the operator"| Z
    V4 -->|"yes"| V5["the digits are looked for one word on"]
    V2 -->|"anything else"| V6["the digits are looked for at at"]
    V5 --> V7{"that word is only digits, DIGITS?"}
    V6 --> V7
    V7 -->|"no: a name, a keyword, a quoted name, a punctuation mark, 1e5, 0x1f"| Z
    V7 -->|"yes"| V8{"a dot and then a word of only digits right after?"}
    V8 -->|"yes"| V9["the number with its fraction: the sign, the digits, the dot and the digits"]
    V8 -->|"no"| V10["the number: the sign when there is one, and the digits"]
    V9 --> V11["the count of words it takes, 1 to 4"]
    V10 --> V11
```

#### widePattern and classEnd

A regex rule is tried on the words joined by single spaces, and a quoted string is one word. A pattern such as `'.*'` meant for one string also matches `'a' or name < > 'b'`, so it lets more SQL through than the owner meant. The check is simple on purpose: it looks at each atom and the quantifier right after it, and a group counts as wide when it holds a wide atom anywhere.

```mermaid
flowchart TD
    P1["widePattern of the pattern source: the next atom, with a stack of open groups"] --> P2{"what is it?"}
    P2 -->|"a backslash"| P3["wide when it escapes S, W or D, which match a quote; the atom ends after the escaped character"]
    P2 -->|"an open square bracket"| P4["classEnd: the next closing square bracket that is not escaped, or the end of the source"]
    P4 --> P5{"the class starts with a caret and holds no single quote?"}
    P5 -->|"yes"| T1["true: a negated class that also matches a quote and a space"]
    P5 -->|"no"| P6["classReach of the class, nothing for a negated one: wide when it reaches a quote, or a space and something else"]
    P2 -->|"an open bracket"| P7["push not wide on the stack of groups, not an atom"]
    P2 -->|"a closing bracket"| P8["pop a group: wide when it held a wide atom, not wide when no group is open"]
    P2 -->|"a dot"| P9["wide"]
    P2 -->|"anything else"| P10["not wide"]
    P3 --> W1{"wide?"}
    P6 --> W1
    P8 --> W1
    P9 --> W1
    P10 --> P1
    P7 --> P1
    W1 -->|"no"| P1
    W1 -->|"yes"| W2{"unbounded: a star, a plus, or a brace with a number, a comma and no upper bound right after it?"}
    W2 -->|"yes"| T2["true: a wide atom repeated without end matches across words"]
    W2 -->|"no"| W3["mark every open group as wide, go on"]
    W3 --> P1
    P1 -->|"no character left"| F1["false"]
```

```mermaid
flowchart TD
    R1["classReach of the body of a class"] --> R2["quote, space and other start false; each item in turn"]
    R2 --> R3{"the item?"}
    R3 -->|"an escaped S, W or D"| R4["quote, space and other all true"]
    R3 -->|"an escaped s"| R5["space true"]
    R3 -->|"an escaped d or w"| R6["other true"]
    R3 -->|"a range from a to b"| R7["quote when the quote lies from a to b, space when the space does, other when a and b differ"]
    R3 -->|"one character"| R8["quote for a quote, space for a space, other for anything else"]
    R4 --> R9["the reach after the last item"]
    R5 --> R9
    R6 --> R9
    R7 --> R9
    R8 --> R9
```

`WIDE_WARNING` says why and what to write instead: `this pattern can match more than one word: a part that can match a quote, or a space and other characters (".", "\S", "\W", "[\s\S]", "[a-z ]" or a group holding one), repeated with no upper bound ("*", "+", "{n,}"), and a "[^...]" class that does not leave out ', also match spaces and quotes, so '.*' can match a string and the SQL after it; write '[^']*' for one quoted string`. An escaped dot (`\.*`), a dot inside a class (`[.]*`), spaces alone (`\s+`, `[ ]*`) and a repeat with an upper bound (`.{0,3}`) give no warning. The check does not see: a repeat with a large upper bound (`.{0,1000}`), a character written as a code (`\x27`, `\u0020`) inside or outside a class, and a back-reference to a group that matched a quote.

### plainName, calledFunction, headWords and hasPair

```mermaid
flowchart TD
    N1["plainName of a word"] --> N5{"starts with an open square bracket and is longer than one character?"}
    N5 -->|"yes, a sqlite name in square brackets"| N6["without the brackets, lower-cased, nothing made single as there is no escape"]
    N5 -->|"no, a lone open square bracket is the postgres mark"| N2{"starts with a double quote or a backtick?"}
    N2 -->|"yes"| N3["without the quotes, a doubled quote made single, lower-cased"]
    N2 -->|"no"| N4["the word"]
    F1["calledFunction of words, names, prefixes"] --> F2["each word followed by an open bracket, in order: NAME, its plainName"]
    F2 --> F6{"a dot before it, and a word before the dot?"}
    F6 -->|"yes"| F7["the qualified name: plainName of that word, a dot, NAME"]
    F6 -->|"no"| F8["the qualified name is NAME"]
    F7 --> F3{"NAME or the qualified name is one of names, or starts with one of prefixes?"}
    F8 --> F3
    F3 -->|"yes"| F4["the qualified name of the first such call"]
    F3 -->|"no, after the last call"| F5["undefined"]
    H1["headWords of words"] --> H2{"an open bracket or the word as?"}
    H2 -->|"yes"| H3["the words before the first of them"]
    H2 -->|"no"| H4["all the words"]
    P1["hasPair of words, firsts, seconds"] --> P2["true when a word of firsts is directly followed by a word of seconds"]
```

sqlite calls a function named in square brackets as it calls one named plainly, so a call of the function `load_extension` written with its name in square brackets and one quote-delimited argument is still a call of `load_extension` for `calledFunction`, and a call of `readfile` with the schema `main` and both names in square brackets is one of `main.readfile`.

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `invalid statement` | the statement is not a string |
| `statement too long` | over 16384 bytes |
| `control character` | a NUL or another control character but tab, newline and CR, anywhere |
| `backslash` | a backslash outside a quote or inside one |
| `comment` | two dashes, slash star, or for mysql a hash sign |
| `dollar quote` | postgres dollar-quoted text |
| `dollar sign` | any other dollar outside a quote |
| `unterminated quote` | a quote, or a sqlite open square bracket, that is not closed |
| `bracket in name` | a sqlite name in square brackets followed right away by another `]`, as in `[a]]` |
| `escape string` | a postgres `E'...'` string |
| `prefixed string` | a word touching a quote (`B'`, `X'` but a sqlite blob, `N'`, `_utf8'`, in sqlite also `a[`), or `U&'...'` |
| `character not allowed` | a backtick in postgres, `@`, `:` or `#` in sqlite, any character beyond ASCII outside a quote |
| `more than one statement` | a `;` that is not the last word, or in sqlite a line of only `go` or `/` |
| `empty statement` | nothing but spaces and one `;` |
| `client command` | a mysql statement that starts with a word of the mysql client |
| `rest not last` | a rule with three dots that are not its last word |
| `string as name` | in sqlite, a single-quoted text where sqlite reads a name or refuses it (see sqliteNameAt) |

## src/kinds/engines/sql-service.js

What the two brokered kinds `postgres` and `mysql` share. `sqlServiceKind` builds the kind object from a spec: the names, the title, the dialect, the default port, the sample, the extra inventory keys and `extra` (the client for mysql), `fixedRefusal`, `program`, `invocation`, the notes, the tool name, and for mysql `clientFamily`, which open calls for every `tls` mode, before the TLS check of `verify` and `require`, and `printedForms`, which every spec has. A spec may also give `tunnelProblem` and `checksCertificate`. Every kind built from it can be tunnelled, with a loopback listener, because its client is a program. It runs the client through `runClient` of the command engine and finds it with `resolveProgram` of the command kind. `checkReadOnly`, `checkSqlAllow` and `writesData` are exported for the `sqlite` kind, which is not built from a spec (it has no host, no password and no TLS) but reads `readOnly`, checks its rules and refuses a write on a read-only target the same way.

### validate: checkDbHost, checkDbName, checkReadOnly and checkSqlAllow

```mermaid
flowchart TD
    V1["validate of an entry"] --> V2["checkKeys: name, host, port, database, user, passwordEnv, readOnly, tls, caFile, description, allow, review and the extra keys"]
    V2 --> H1{"checkDbHost: a string of at most 253 characters, a letter or digit first, then letters, digits, dots and dashes?"}
    H1 -->|"no"| E1["ERROR: host: must be a host name or address of letters, digits, dot and dash, at most 253 characters, not starting with a dash"]
    H1 -->|"yes"| P1["checkInteger of port from 1 to 65535, the default port when absent: 5432 or 3306"]
    P1 --> D1{"checkDbName of database, then of user: 1 to 63 of letters, digits, underscore, dash, dot, not a dash first?"}
    D1 -->|"no"| E2["ERROR: FIELD: must be 1 to 63 letters, digits, underscore, dash and dot, not starting with a dash"]
    D1 -->|"yes"| S1["checkSecretVariable of passwordEnv, for the password"]
    S1 --> R1{"checkReadOnly: absent?"}
    R1 -->|"yes"| R2["true"]
    R1 -->|"no"| R3{"a boolean?"}
    R3 -->|"no"| E3["ERROR: readOnly: must be true or false"]
    R3 -->|"yes"| R4["as written"]
    R2 --> T1["checkTls, then checkCaFile with tls, see below"]
    R4 --> T1
    T1 --> A1["checkSqlAllow"]
    A1 --> A2{"allow is any?"}
    A2 -->|"yes"| E4["ERROR: allow: any is not supported for KIND targets, list the statements"]
    A2 -->|"no"| A3["checkAllow without any, then splitRule of each word rule"]
    A3 -->|"throws"| E5["ERROR: allow[N]: the reason of the reader"]
    A3 --> A4["extra of the kind, checkReview without programs"]
    A4 --> A5["OK: kind, name, host, port, database, user, passwordEnv, readOnly, tls, caFile, the extra, description or empty when absent, allow, review"]
```

No value can become an option of the client: the host, the database and the user never start with a dash, and each is its own argument or glued to its option.

### checkTls and checkCaFile

```mermaid
flowchart TD
    T1["checkTls of the entry and where"] --> T2{"tls absent?"}
    T2 -->|"yes"| T3{"the entry has a caFile?"}
    T3 -->|"yes"| T5["verify, since only verify uses a caFile"]
    T3 -->|"no"| T4["prefer: TLS when the server offers it, no check of the certificate. TLS is never required"]
    T2 -->|"no"| T6{"verify, require or prefer?"}
    T6 -->|"no"| E1["ERROR: tls: must be verify, require or prefer"]
    T6 -->|"yes"| T7["as written"]
    C1["checkCaFile of the entry, tls and where"] --> C2{"caFile absent?"}
    C2 -->|"yes"| C3["null"]
    C2 -->|"no"| C4{"absolutePath: a non-empty text, absolute or after ~/?"}
    C4 -->|"no"| E2["ERROR: caFile: must be a non-empty path, or must be an absolute path or start with ~/"]
    C4 -->|"yes"| C5{"tls is verify?"}
    C5 -->|"no"| E3["ERROR: caFile: is used only with tls verify, this target has tls MODE"]
    C5 -->|"yes"| C6["the path with ~/ expanded, normalised"]
```

- `checkDbHost` refuses a colon and a slash, so the host is never `::1` or the path of a Unix socket. For the mysql client, the host `localhost` is its Unix socket.
- With `require` or `prefer` nothing checks the certificate, so a CA file would do nothing there; it is an inventory error instead of a setting that seems to protect and does not.

### decide and writesData

```mermaid
flowchart TD
    D1["decide of the target and the query"] --> D2["readStatement with the dialect"]
    D2 -->|"throws"| R1["REFUSE: the reader's reason and short text, never reviewed"]
    D2 --> D3["fixedRefusal of the kind on the words"]
    D3 -->|"a refusal"| R2["REFUSE: its reason and short text, never reviewed"]
    D3 -->|"null"| D4{"readOnly is not false and writesData?"}
    D4 -->|"yes"| R3["REFUSE: WORD can change data or the schema, and this target is read-only, short read-only target, never reviewed"]
    D4 -->|"no"| D5["decide of allowlist with the words, the allow list and matchStatementRule"]
    D5 --> D6["OK: the decision with the words as argv: allowed with its rule, or not on allowlist, unmatched, for the reviewer"]
    W1["writesData of words"] --> W2{"the first word is one of WRITE_WORDS?"}
    W2 -->|"yes"| W3["true"]
    W2 -->|"no"| W6{"the word into, followed by anything but the at sign?"}
    W6 -->|"yes, select into makes a table"| W3
    W6 -->|"no"| W4{"the first word is with or explain, and insert, update, delete or merge is a word of it?"}
    W4 -->|"yes"| W3
    W4 -->|"no"| W5["false"]
```

`WRITE_WORDS` is one list for both dialects: `insert`, `update`, `delete`, `merge`, `truncate`, `create`, `alter`, `drop`, `grant`, `revoke`, `comment`, `refresh`, `reindex`, `cluster`, `call`, `replace`, `rename`, `vacuum`, `analyze`, `reassign`, `security`, `optimize`, `repair`, `checksum`, `cache` and `load`. A word of one dialect only is not a statement in the other, so it changes nothing there. `vacuum`, `analyze` and the mysql table statements are not stopped by a read-only transaction, so this check is what stops them. A `load data` or a postgres `load` is refused earlier, by the fixed refusal of the kind, which keeps its own reason. `into` followed by `@` fills a mysql user variable and writes no table.

None of these refusals has `unmatched`, so no rule, no `regex(...)` rule, no reviewer and no `ksproxy check` gets past them. The read-only transaction of the database is the second layer.

### The session: secrets, secretFiles, ruleWarnings, openingMessage, tlsText, bundleOf, record, learnedOf, hint and address

```mermaid
flowchart TD
    S1["secrets of a target"] --> S2["env: passwordEnv, files: none"]
    HF1["hiddenForms of the target and the secrets"] --> HF2["printedForms of the kind for the password: the forms a reply of the client can show it in, which the core hides with the password"]
    F1["secretFiles of the targets, or of the raw entries of another inventory file"] --> F2["each caFile that is a text: no local target may reach it, so no agent can replace it"]
    W1["ruleWarnings of a target"] --> W2["sqlRuleWarnings of its allow list and the dialect"]
    O1["openingMessage of the target and the context, none given counts as empty"] --> O2["address, then read-only, or read-write when readOnly is false, then tlsText of the target and bundleOf the target and ctx.extraCaBundle"]
    T1{"tlsText: a caFile?"} -->|"yes"| T2["TLS and the mode, then with caFile"]
    T1 -->|"no"| T3{"a bundle?"}
    T3 -->|"yes"| T4["TLS and the mode, then with the extra CAs: TLS verify with the extra CAs"]
    T3 -->|"no"| T5["TLS and the mode, as before"]
    B1{"bundleOf of a target and a bundle: tls is verify, no caFile, and the bundle is a text?"} -->|"yes"| B2["the bundle, the path that start or doctor wrote"]
    B1 -->|"no"| B3["null: the target gets exactly what it got before"]
    A1["address"] --> A2["USER at HOST colon PORT slash DATABASE"]
    R1["record"] --> R2["the validated target without its review settings, the program, learnedOf the opened, state up, review true when reviewed"]
    L1["learnedOf of the opened"] --> L2{"open learned a family?"}
    L2 -->|"yes"| L3["the family, which every call and the doctor check need"]
    L2 -->|"no"| L4["nothing"]
    H1["hint"] --> H2{"a description?"}
    H2 -->|"yes"| H3["address, a dash and the description"]
    H2 -->|"no"| H4["address"]
    M1["downMessage and backMessage"] --> M2["the call service is not answering, the call service is back"]
```

### open: the program, the CA file, the client family and the TLS check

```mermaid
flowchart TD
    O1["open of the target, with env, secrets, signal, say and extraCaBundle"] --> O2["resolveProgram of program of the kind: psqlBin, or mysqlBin with the client"]
    O2 -->|"an error"| F1["FAIL: the error, the target is skipped"]
    O2 --> O4{"a caFile, which only verify has, and isReadableFile says it is not a file this user can read?"}
    O4 -->|"yes"| F2["FAIL: caFile PATH is not a file that can be read"]
    O4 -->|"no"| O4b["caBundle: bundleOf the target and ctx.extraCaBundle, the bundle only for verify without a caFile, else null"]
    O4b --> O5{"the kind has clientFamily?"}
    O5 -->|"no, postgres"| O3{"tls is prefer?"}
    O5 -->|"yes, mysql, for every tls mode"| O6["clientFamily of the target, the program and the context"]
    O6 -->|"a family"| O3
    O6 -->|"an error and a way out"| S1["say the way out, on a line of its own that is never cut"]
    O3 -->|"yes"| K1["OK: the program and the family when there is one, as extras, and no TLS check runs"]
    O3 -->|"no"| C1["tlsCheck of the target with its family when there is one, with caBundle"]
    C1 --> C3{"a failure?"}
    C3 -->|"no"| K2["OK: the program, caBundle when it is not null, and the family when there is one, as extras"]
    C3 -->|"yes"| S1
    S1 --> F3["FAIL: the short reason, the target is skipped: SKIPPED at start, FAIL in doctor"]
```

With a tunnel the context of `open` holds `tunnel`, and the TLS check goes through it: `tlsCheck` gives the tunnel to the invocation, so the client of the check connects to the loopback port as a call does. Without one nothing changes.

`isReadableFile` is true for a regular file, or a link to one, that this user can read. The way out is said through `ctx.say`, because start cuts a log line to the width of the terminal and a said line is never cut.

`ctx.extraCaBundle` is the bundle of the extra CAs that `start` or `doctor` wrote, or null. Only a target with `"tls": "verify"` and no `caFile` uses it, and then psql gets it as `PGSSLROOTCERT` and the MySQL and MariaDB clients as `--ssl-ca`, so such a target trusts the default CAs of the process, the system's CAs and the extra ones, and psql 16 is not needed, since `system` is not used. The system's CAs are those that Node reads from the operating system's store, such as the macOS keychain or `/etc/ssl/certs`, so a database whose CA is only there keeps working when extra CAs are set. A target with its own `caFile` still trusts only that CA, `require` and `prefer` still check no certificate, and without any extra CA every target gets what it got before: the extras gain `caBundle` only when it is not null.

### tlsCheck, tlsFailure and certificateWayOut

```mermaid
flowchart TD
    C1["tlsCheck of the spec, the target, the program, env, secrets, signal, tunnel and caBundle"] --> C2["the invocation of the kind for select 1, with the password from the secrets, TLS_CHECK_MS, 5 seconds, the tunnel when there is one, and caBundle"]
    C2 --> C3["runClient with the program, at most 16 KiB and the signal of the context"]
    C3 --> C4{"exit code 0, or the time limit, or a stop?"}
    C4 -->|"yes"| N1["null: the target opens, and the text of a client that was stopped is never read"]
    C4 -->|"no"| F1["tlsFailure of the standard error, the target and caBundle, null when not given"]
    F1 --> F2{"root certificate file system does not exist?"}
    F2 -->|"yes"| R1["this psql cannot use the system's CAs, way out: that needs libpq 16 or later, name the CA in caFile"]
    F2 -->|"no"| F3{"does not support SSL, does not support it, or doesn't support it?"}
    F3 -->|"yes"| R2["the server does not offer TLS, way out: tls MODE needs TLS, set tls to prefer to connect without it"]
    F3 -->|"no"| F3a["withoutNames: the text in lower case, with the host, the user and the database of the target taken out as plain text only when the name holds the word certificate, in any case, and is longer than the word, the longest first. Every other name stays, a name that is exactly the word too"]
    F3a --> F4{"tls is verify, and the word certificate, in any case, in that text?"}
    F4 -->|"no"| N2["null: not about TLS, the target opens and a call shows the failure. With require nothing checks a certificate"]
    F4 -->|"yes"| F5{"certificateWayOut: a caFile?"}
    F5 -->|"no"| F6{"caBundle, the client got the bundle of the extra CAs?"}
    F6 -->|"no"| R3["the server's TLS certificate did not verify, way out: checked against the system's CAs and the host name HOST, name the CA in caFile, or set tls to require or prefer"]
    F6 -->|"yes"| R5["the same reason, way out: checked against the CAs that Node trusts, the extra CAs and the host name HOST,<br/>check that extraCaFiles or --extra-ca-file names the CA, name it in caFile, or set tls to require or prefer"]
    F5 -->|"yes"| R4["the same reason, way out: checked against the CA in caFile and the host name HOST, check caFile and the names in the certificate"]
```

- The check goes through the same client, settings and invocation as a call, so what it shows is what a call would do. It runs only for `verify` and `require`; a `prefer` target opens without contacting the server, as before.
- Only a failure about TLS skips the target. A wrong password or a server that is down opens it as before, and the first call shows the error; so does a check that reaches its time limit or is stopped, whose text is never read. With `require` an error that names a certificate, such as `connection requires a valid client certificate`, is not a TLS failure, since nothing checks the certificate there.
- The word certificate is looked for only after each of the host, the user and the database of the target that holds the word and is longer than it was taken out of the text, as plain text and in any case (a short name such as `a` or `cert`, and a name that is exactly `certificate`, stay in the text: for a target with such a name, a failure whose text shows the name is read as a certificate failure), so that a host such as `certificate-db.internal` with a wrong password is not a TLS failure, while a certificate text that also names the host still is one, except when the client's own word is part of a longer name written in the text.
- The texts are those of psql 17 (`SSL error: certificate verify failed`, `server certificate for ... does not match host name`, `server does not support SSL, but SSL was required`), of the MariaDB client (`TLS/SSL error: ...`) and of the MySQL client (`SSL connection error: ...`). A libpq older than 16 reads `PGSSLROOTCERT=system` as a file name and says that it does not exist; with the bundle of the extra CAs `PGSSLROOTCERT` is that file, so this text never comes and such a psql is enough. The reason and the way out are fixed texts and the host name; nothing of the client's output is shown.

### perform, the tool and the notes

```mermaid
flowchart TD
    P1["perform of the recorded target, the decision, env, secrets, timeoutMs, maxBytes, signal, input and the opened entry"] --> P2["invocation of the kind with the target, the query as the agent sent it, the password from the secrets, timeoutMs,<br/>and the tunnel and the caBundle of the opened entry, none and null when it has none"]
    P2 --> P3["runClient with the recorded program, the fixed arguments, the statement as one argument, env, the child environment and the folderPaths of the invocation"]
    P3 --> P4["OK: its result. answerCall hides the password in it before the cut"]
    T1["tool: postgres_query or mysql_query, nameKey target, detailKey query, a string"] --> T2["toolBullet: the tool with target, query and timeout_seconds, run one allowlisted SQL statement on a TITLE target"]
    N1["agentSection"] --> N2["the heading: the title and the name, then a dash and the description only when there is one"]
    N2 --> N2b["the tool with the target name, the allowed statements, one statement of plain SQL, how a rule is written: a star is one value, a number or one single-quoted string, never a name or a keyword, backslash star is the SQL star"]
    N2b --> N3{"readOnly is false?"}
    N3 -->|"yes"| N3a["the user allowed changes on this target"]
    N3 -->|"no"| N3b["read-only: runs in a read-only transaction, a statement that changes data or the schema is refused"]
    N3a --> N3c["the notes of the kind, the output limit and the rights of the database user"]
    N3b --> N3c
    N3c --> N4{"reviewed?"}
    N4 -->|"yes"| N5["REVIEWED"]
    N4 -->|"no"| N6["nothing more"]
```

The statement after a review is the query as sent, the same text the reader read; the reviewer only saw its words.

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `read-only target` | `writesData` on a target that does not say `"readOnly": false` |

### Tunnel: tunnelTo, tunnelChecksCertificate and tunnelProblem

```mermaid
flowchart TD
    T1["tunnelTo of the target"] --> T2{"the host holds a colon, so it is an IPv6 address?"}
    T2 -->|"yes"| T3["OK: the host in brackets, a colon and the port"]
    T2 -->|"no"| T4["OK: the host, a colon and the port"]
    T1 --> T5["the port is the target's, or the default port of the kind when the target has none"]
    C1["tunnelChecksCertificate of the target"] --> C2{"the spec says its client checks the certificate against the real name, and tls is verify?"}
    C2 -->|"yes"| C3["true: start prints no WARN"]
    C2 -->|"no"| C4["false: start prints one WARN, and never refuses for it"]
    P1["tunnelProblem"] --> P2{"the spec has one?"}
    P2 -->|"yes"| P3["the hook of the spec: a text or null"]
    P2 -->|"no"| P4["the kind has no tunnelProblem, and every target may have a route"]
```

- The kinds have `tunnelListener: true`: the core opens a loopback listener and gives the opened entry `tunnel.host` and `tunnel.port`.
- `checkDbHost` refuses a colon, so an inventory host is never IPv6 and the brackets are only for a direct call.
- Only postgres gives `checksCertificate`: libpq checks the certificate against `--host`, which stays the real name. mysql gives none, so its hook is always false.

### doctor and clientOf

```mermaid
flowchart TD
    D1["doctor of opened and the context"] --> D7["clientOf of the opened entry"]
    D7 --> D8{"opened has a program?"}
    D8 -->|"no, the trial before open"| D9["resolveProgram of program of the kind"]
    D9 -->|"an error: the program cannot be found"| D10a["FAIL: the error as the detail, never a way out"]
    D9 --> D9a{"a caFile, and isReadableFile says it is not a file this user can read?"}
    D9a -->|"yes"| D10b["FAIL: caFile PATH is not a file that can be read, the text of open, never a way out"]
    D9a -->|"no"| D11{"the family is known, or the kind has no clientFamily?"}
    D8 -->|"yes, open made it, and nothing is checked again"| D11
    D11 -->|"yes"| D12["the program, and the family opened has, if any"]
    D11 -->|"no"| D13["clientFamily of the target, the program and the context with the tunnel of opened"]
    D13 -->|"an error and a way out"| D10c["FAIL: the error of clientFamily as the detail, its way out as wayOut"]
    D13 -->|"a family"| D12
    D12 --> D0["the target of opened, with the family. caBundle: the caBundle of opened, which open kept,<br/>else bundleOf the target and ctx.extraCaBundle, for the entry of the trial, which open has not seen"]
    D0 --> D2["the invocation of the kind for the statement select 1, with the password from the secrets, the time limit,<br/>the tunnel of opened, none when it has none, and caBundle"]
    D2 --> D3["runClient with the program, 16 KiB at most and the signal"]
    D3 --> D3a{"exit code not 0, not timed out or stopped, tls verify or require, and tlsFailure of stderr, the target and caBundle gives a failure?"}
    D3a -->|"yes"| D3b["FAIL: its error as the detail, its way out as wayOut, as open's TLS check names them"]
    D3a -->|"no"| D4["clientVerdict named for the kind, with the detail select 1 answered for any exit code 0, and the secret values hidden"]
    D4 --> D5["OK: select 1 answered, or FAIL: authentication failed, connection refused, could not connect, exited with code N, could not be started, timed out or stopped"]
```

- At a start with a tunnel the trial runs this check before `open`, so the entry has no program and no family. `clientOf` finds them as `open` does, and checks the `caFile` as `open` does, with the same text and no way out, so the check works on that entry; an entry that `open` made has them, and nothing runs or is checked again. `caFileError` gives the text of a `caFile` that cannot be read, for `open` and for `clientOf`. The trial learns the family for `prefer` too, as `open` does, because the MariaDB client gets TLS options on `prefer`. The entry of the trial has no `caBundle` either: the core gives the trial `extraCaBundle` in its context, so a `postgres` target that uses the bundle of the extra CAs is checked with it through the tunnel as `open` checks it after; the check of `doctor` after `open` gets the `caBundle` of the entry.
- A TLS failure gives the reason and the way out of `open`'s TLS check, also when the text of the client names the loopback address and port of a tunnel; the way out names the fields and the host name of the target, never the route or the port. A family that cannot be learned, or the MariaDB client with `require`, gives the way out of `clientFamily`. The trial passes `wayOut` to `openTunnel`, and `openTarget` says it on a line of its own before SKIPPED (`start`) and before SKIPPED and FAIL (`doctor`). The check of `doctor` after `open` keeps only the detail.
- Any other failure, such as a wrong password or a server that is down, is the client's verdict without a way out; through a tunnel it still skips the target at `start`.

## src/kinds/postgres/index.js

The `postgres` kind: key `postgres`, flag `pg`, label `pg`, tool `postgres_query`, built by `sqlServiceKind` with the dialect `postgres`, the default port 5432, `program` from `psqlBin`, `postgresRefusal`, `psqlInvocation` and `printedForms`: `jsonForms` of the password. `psql` prints a text value as it is, but the server writes a json, jsonb or array value with a quote and a backslash escaped, and a call can read such a value in a row.

### postgresRefusal and copiesFile

```mermaid
flowchart TD
    F1["postgresRefusal of the words"] --> F2{"first word copy, and copiesFile: the word program, or from or to followed by a quoted string?"}
    F2 -->|"yes"| R1["REFUSE: COPY with a file or a program, short copy with a file or program"]
    F2 -->|"no"| F3{"first word do, load, listen, notify, unlisten, checkpoint or import?"}
    F3 -->|"yes"| R2["REFUSE: WORD runs code or acts on the server outside one query, short server command"]
    F3 -->|"no"| F4{"first word create, alter or drop, and a server object among headWords?"}
    F4 -->|"yes"| R3["REFUSE: WORD of this object can run code, change rights or reach outside the database, short server object"]
    F4 -->|"no"| F5{"first word set or reset, and a setting word anywhere, compared by plainName?"}
    F5 -->|"yes"| R4["REFUSE: changing the role, the transaction or the read-only setting, short role or read-only setting"]
    F5 -->|"no"| F6{"first word begin, start, commit, end, rollback, abort, savepoint, release, prepare, execute,<br/>deallocate, declare, fetch, move, close or lock?"}
    F6 -->|"yes"| R5["REFUSE: WORD controls the transaction or a cursor, short transaction control"]
    F6 -->|"no"| F7{"calledFunction: a server function or prefix followed by an open bracket?"}
    F7 -->|"yes"| R6["REFUSE: the function NAME reads or writes server files, runs SQL given as text, or acts on the server, short server function"]
    F7 -->|"no"| F8{"calledFunction: a wait function or prefix followed by an open bracket?"}
    F8 -->|"yes"| R7["REFUSE: the function NAME waits or takes a lock on the server, short waiting function"]
    F8 -->|"no"| O1["OK: null, the read-only check and the rules decide"]
```

| List | Words |
| --- | --- |
| server objects | `extension`, `language`, `function`, `procedure`, `routine`, `aggregate`, `role`, `user`, `group`, `database`, `tablespace`, `server`, `subscription`, `publication`, `event`, `foreign`, `operator`, `cast`, `conversion`, `transform`, `access`, `system` (so `alter system`) |
| setting words | `role`, `authorization`, `session_authorization`, `default_transaction_read_only`, `transaction_read_only`, `characteristics`, `transaction` |
| server functions | `pg_stat_file`, `lo_import`, `lo_export`, `lo_unlink`, `pg_terminate_backend`, `pg_cancel_backend`, `pg_reload_conf`, `pg_rotate_logfile`, `pg_execute_server_program`, `pg_logdir_ls`, `pg_promote`, `pg_switch_wal`, `pg_create_restore_point`, `pg_backup_start`, `pg_backup_stop`, `pg_start_backup`, `pg_stop_backup`, `pg_log_backend_memory_contexts`, `set_config`, `query_to_xml`, `query_to_xmlschema`, `query_to_xml_and_xmlschema`, `cursor_to_xml`, `cursor_to_xmlschema`, `ts_stat`, `ts_rewrite`, `pg_notify`, `connectby`, `xpath_table`, and the pg_cron names `schedule`, `schedule_in_database`, `unschedule`, `alter_job` |
| function prefixes | `pg_read_`, `pg_ls_`, `pg_file_`, `dblink`, `pg_background_`, `crosstab`, `cron.` (every function of the schema `cron`) |
| wait functions | `pg_sleep`, `pg_sleep_for`, `pg_sleep_until` |
| wait prefixes | `pg_advisory_`, `pg_try_advisory_` |

A function name is compared by `plainName`, alone and with its schema, so `pg_catalog."pg_read_file" (` and `"cron"."schedule" (` are caught too. A setting word is compared by `plainName` as well, so `set "role" = x` is refused like `set role x`.

### psqlInvocation

```mermaid
flowchart TD
    I1["psqlInvocation of the target, the statement, password, timeoutMs, tunnel and caBundle"] --> I4{"readOnly is false?"}
    I4 -->|"no"| I5["PGOPTIONS: -c default_transaction_read_only=on, -c statement_timeout=MS, -c standard_conforming_strings=on"]
    I4 -->|"no"| S1["settings: SET TRANSACTION READ ONLY, SET LOCAL statement_timeout = MS, SET LOCAL standard_conforming_strings = on"]
    I4 -->|"yes"| I6["PGOPTIONS: -c statement_timeout=MS, -c standard_conforming_strings=on"]
    I4 -->|"yes"| S2["settings: SET LOCAL statement_timeout = MS, SET LOCAL standard_conforming_strings = on"]
    S1 --> I2["fixed arguments: --no-psqlrc --quiet --no-align, --set ON_ERROR_STOP=1, --set FETCH_COUNT=1000, --pset footer=off, --single-transaction, --host HOST, --port PORT, --dbname DATABASE, --username USER, --no-password"]
    S2 --> I2
    I2 --> I8["then --command and one setting, for each setting in order, then a last --command"]
    I8 --> I3["words: the statement, one argument, so it is always the value of the last --command"]
    I5 --> I7["child environment: PGPASSWORD the password, PGCONNECT_TIMEOUT 10, PGAPPNAME ksproxy, PGOPTIONS"]
    I6 --> I7
    I7 --> H1{"a tunnel is given?"}
    H1 -->|"yes"| H2["--port is the tunnel's port, and PGHOSTADDR is the tunnel's loopback address, while --host stays the real name"]
    H1 -->|"no"| H3["--port is the target's port, no PGHOSTADDR: as before"]
    H2 --> T1{"tls is verify?"}
    H3 --> T1
    T1 -->|"yes"| T2["and PGSSLMODE verify-full, PGSSLROOTCERT the caFile, else caBundle, the bundle of the extra CAs,<br/>else system for the CAs of this system"]
    T1 -->|"no"| T3["and PGSSLMODE from SSL_MODES: require or prefer, as tls says, and no PGSSLROOTCERT"]
```

- With a tunnel, libpq connects to `PGHOSTADDR` and the tunnel's port, and still checks the certificate against `--host`, the real name, so `verify` is still a real check through a tunnel. Without a tunnel the arguments and the environment are what they were.
- `verify-full` makes libpq check the certificate against the CA and the host name against the certificate. `PGSSLROOTCERT=system` takes the CAs of this system, as the TLS library of libpq finds them; libpq 16 and later know it (psql 16 and later). Older libpq reads `system` as a file name in the working folder, which does not exist, so the check at open fails and says to name `caFile`. With the bundle of the extra CAs, which `sql-service.js` gives only to a `verify` target without a `caFile`, `PGSSLROOTCERT` is that file, so any libpq reads it and psql 16 is not needed.
- The child gets only the variables that `runClient` passes, so a `PGSSLMODE` of the environment of `ksproxy start` never reaches psql.
- psql runs every `--command` in order in one session, and `--single-transaction` wraps them all in one `BEGIN` and `COMMIT`. `SET TRANSACTION READ ONLY` comes first, so the agent's statement runs in a read-only transaction with the time limit set inside it, even when a connection pooler drops `PGOPTIONS` without an error. `--quiet` keeps the `SET` lines out of the output.
- The agent's statement cannot end the transaction early: `postgresRefusal` refuses transaction control and `SET TRANSACTION` or `SET SESSION CHARACTERISTICS`, and nothing runs after the statement but the `COMMIT`.
- A statement that cannot run inside a transaction, such as `VACUUM` or `CREATE DATABASE`, fails.
- `FETCH_COUNT=1000`: psql reads a result 1000 rows at a time instead of holding all of it in memory.

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `copy with a file or program` | COPY with `program`, or `from` or `to` followed by a quoted file name |
| `server command` | DO, LOAD, LISTEN, NOTIFY, UNLISTEN, CHECKPOINT, IMPORT |
| `server object` | CREATE, ALTER or DROP of a server object, `alter system` |
| `role or read-only setting` | SET or RESET of the role, the session authorization, the transaction or the read-only setting |
| `transaction control` | a statement that controls the transaction or a cursor |
| `server function` | a call of a listed function |
| `waiting function` | a call of `pg_sleep`, `pg_sleep_for`, `pg_sleep_until` or an advisory lock function |

## src/kinds/mysql/index.js

The `mysql` kind, which covers MariaDB: key `mysql`, flag `mysql`, label `my`, tool `mysql_query`, built by `sqlServiceKind` with the dialect `mysql`, the default port 3306, the extra key `client`, `program` from `mysqlBin` with the client, `mysqlRefusal`, `mysqlInvocation`, `clientFamily` and `printedForms` (`batchForms`). At most 1000 rows per result (`sql_select_limit`).

### mysqlRefusal

```mermaid
flowchart TD
    F1["mysqlRefusal of the words"] --> F2{"first word load, second data or xml?"}
    F2 -->|"yes"| R1["REFUSE: LOAD DATA and LOAD XML read a file on the server or on this machine, short load data"]
    F2 -->|"no"| F3{"hasPair into then outfile or dumpfile, or data or index then directory?"}
    F3 -->|"yes"| R2["REFUSE: they write files on the database server, short server file"]
    F3 -->|"no"| F4{"first word handler, install, uninstall, shutdown, restart, reset, purge, change, start, stop, kill,<br/>flush, grant, revoke, clone, binlog or import?"}
    F4 -->|"yes"| R3["REFUSE: WORD acts on the server, its rights or its replication, short server command"]
    F4 -->|"no"| F5{"first word begin, commit, rollback, savepoint, release, lock, unlock, prepare, execute, deallocate or xa?"}
    F5 -->|"yes"| R4["REFUSE: WORD controls the transaction or runs a prepared statement, short transaction control"]
    F5 -->|"no"| F6{"first word set, and global, persist, persist_only, password, transaction, transaction_read_only or tx_read_only anywhere, compared by plainName?"}
    F6 -->|"yes"| R5["REFUSE: changing a global setting, a password, the transaction or the read-only setting, short server setting"]
    F6 -->|"no"| F7{"first word create, alter, drop or rename, and user, role, function, procedure, event, trigger,<br/>server, tablespace, logfile, instance or resource among headWords?"}
    F7 -->|"yes"| R6["REFUSE: WORD of this object can run code, change rights or change the server, short server object"]
    F7 -->|"no"| F8{"calledFunction: load_file, sys_exec, sys_eval, sys_get or sys_set?"}
    F8 -->|"yes"| R7["REFUSE: the function NAME reads server files or runs a program, short server function"]
    F8 -->|"no"| F9{"calledFunction: one of WAIT_FUNCTIONS?"}
    F9 -->|"yes"| R8["REFUSE: the function NAME waits, repeats work or takes a lock on the server, and the time limit may not stop it there, short waiting function"]
    F9 -->|"no"| O1["OK: null, the read-only check and the rules decide"]
```

`set @@global.x` is caught because `global` is a word of it, and `set @x = 1, global y = 2` too. A quoted name counts by its plain name, so ``set `transaction_read_only` = 0`` is refused as well.

`WAIT_FUNCTIONS` are `sleep`, `benchmark`, `get_lock`, `release_lock`, `release_all_locks`, `is_free_lock`, `is_used_lock`, `master_pos_wait`, `source_pos_wait`, `wait_for_executed_gtid_set` and `wait_until_sql_thread_after_gtids`. The kind sets no time limit on the server, because `max_execution_time` (MySQL) and `max_statement_time` (MariaDB) are each unknown to the other server and would stop every connection. When the call's time limit stops the client, the server may go on with the statement; these functions are the ones that can wait without end.

### checkClient, mysqlInvocation and mysqlTunnelProblem

```mermaid
flowchart TD
    C1["checkClient of the entry"] --> C2{"client absent?"}
    C2 -->|"yes"| C3["client mysql"]
    C2 -->|"no"| C4{"mysql or mariadb?"}
    C4 -->|"no"| E1["ERROR: client: must be mysql or mariadb"]
    C4 -->|"yes"| C5["as written"]
    TP1["mysqlTunnelProblem of the target"] --> TP2{"tls is verify, also the verify a caFile gives?"}
    TP2 -->|"yes"| TP3["REFUSE: verify cannot be used through a tunnel, the clients check the name against the address they connect to, 127.0.0.1, write tls prefer and leave out caFile"]
    TP2 -->|"no"| TP4["null: the route is allowed"]
    I1["mysqlInvocation of the target, the statement, the password, the tunnel and caBundle"] --> I2{"readOnly is false?"}
    I2 -->|"no"| I3["init: SET SESSION sql_select_limit=1000, then SET SESSION TRANSACTION READ ONLY, joined by a semicolon"]
    I2 -->|"yes"| I4["init: SET SESSION sql_select_limit=1000"]
    I3 --> I5["fixed arguments: --no-defaults --batch --quick, --default-character-set=utf8mb4, --local-infile=0, --connect-timeout=10, the address, --database=DATABASE, --user=USER, the tlsArgs of the target and caBundle, --init-command=INIT"]
    I5 --> I9{"a tunnel is given?"}
    I9 -->|"yes"| I10["the address is --host=127.0.0.1, --port=the tunnel's port and --protocol=TCP"]
    I9 -->|"no"| I11["the address is --host=HOST and --port=PORT, as before"]
    I4 --> I5
    I5 --> I6["words: --execute= glued to the statement, one argument"]
    I6 --> I7["child environment: MYSQL_PWD the password"]
    I7 --> I8["folderPaths: MYSQL_TEST_LOGIN_FILE is no-login-file.cnf inside the working folder, a file that never exists"]
```

- Through a tunnel the client must connect over TCP to the loopback address, never `localhost`, which would be its Unix socket. Both the MySQL and the MariaDB client check the certificate's name against `--host`, so `verify` could never pass; the inventory refuses it with the text of `mysqlTunnelProblem`, which says what to write instead. `require` and `prefer` work, and `start` prints the WARN of a route that checks no certificate.
- `--default-character-set=utf8mb4`: the client reads the statement as UTF-8, whatever the locale of `ksproxy start`. Under a GBK, GB18030 or Big5 locale the client would otherwise read some bytes before a backtick as one character with it, and the rest of the text as a second statement or a client command.
- `--local-infile=0`: the client never sends a file of this machine to the server.
- `--quick`: the client prints each row as it comes instead of holding the whole result in memory.
- `MYSQL_TEST_LOGIN_FILE`: the MySQL client reads its login file (`.mylogin.cnf`) even with `--no-defaults`, and a password stored there would replace the one of the inventory. The variable points it at a file that does not exist.

### batchForms

```mermaid
flowchart TD
    B1["batchForms of a value"] --> B2["two texts: the value, and the value as JSON writes it (jsonForms)"]
    B2 --> B3["each with every backslash, tab, newline and NUL written as a backslash and a letter: two backslashes, backslash t, backslash n, backslash 0"]
    B3 --> B4["OK: each result once, without the value itself. The core hides them with the password"]
```

A password with one of those characters, in a row that a call reads, is shown by the client in the first form. A JSON text that a row holds (a JSON column, a settings text) shows the password with the JSON escapes, and the client then doubles each backslash: the second form. No other escape is covered.

### clientFamily and tlsArgs

```mermaid
flowchart TD
    F1["clientFamily of the target, the program, env, signal and tunnel"] --> F2["runClient of the program with --version, 5 seconds, at most 4 KiB"]
    F2 --> F3{"exit code 0?"}
    F3 -->|"no"| F3a{"tls is prefer?"}
    F3a -->|"yes"| E0["error: could not run PROGRAM --version, way out: ksproxy reads the version to choose the TLS options, check that the program runs"]
    F3a -->|"no"| E1["the same error, way out: the same text, or set tls to prefer"]
    F3 -->|"yes"| F4{"MariaDB in the output?"}
    F4 -->|"yes"| F5{"tls is require?"}
    F5 -->|"yes"| F6{"through a tunnel: the context has a tunnel?"}
    F6 -->|"no"| E2["error: the MariaDB client cannot require TLS without a check, way out: set tls to verify, with caFile when this system does not trust the CA, or to prefer"]
    F6 -->|"yes"| E3["the same error, way out: set tls to prefer: through a tunnel verify cannot be used, and the MariaDB client cannot require TLS without a check"]
    F5 -->|"no"| M1["family mariadb"]
    F4 -->|"no"| M2["family mysql"]
```

```mermaid
flowchart TD
    T1["tlsArgs of the target and caBundle"] --> T2{"tls is prefer?"}
    T2 -->|"yes"| T2a{"family mariadb?"}
    T2a -->|"yes"| T3a["--ssl and --skip-ssl-verify-server-cert: TLS when the server offers it, with no check, else plain text"]
    T2a -->|"no"| T3b["none: the MySQL client uses TLS when the server offers it"]
    T2 -->|"no"| T4{"family mariadb?"}
    T4 -->|"yes"| T5["--ssl and --ssl-verify-server-cert"]
    T4 -->|"no"| T6["--ssl-mode=VERIFY_IDENTITY for verify, --ssl-mode=REQUIRED for require"]
    T5 --> T7{"then a CA file: the caFile, else caBundle, the bundle of the extra CAs?"}
    T7 -->|"yes"| T8["--ssl-ca=FILE"]
    T7 -->|"no"| T9["nothing more: the client takes the CAs of this system"]
    T6 --> T7
```

- The program named by `client` can be either client: on Debian and Ubuntu, `mysql` is the MariaDB client, and Homebrew's `mariadb` also installs a `mysql`. The two take different TLS options, and each stops with an unknown-option error at the options of the other, so the family comes from the version text, not from the name.
- The MariaDB client requires TLS only when it checks the certificate: `--ssl` alone, or with `--skip-ssl-verify-server-cert`, goes on in plain text when the server offers no TLS. So `require` is refused for it, and the target is skipped.
- `prefer` gives the MariaDB client `--ssl --skip-ssl-verify-server-cert`, for every version of that client. From 11.4 the MariaDB client turns TLS on, and the check of the certificate on, when it gets no TLS option, so without these options it could not connect to a server without TLS. So `open` and `clientOf` learn the family for `prefer` too; `prefer` still runs no TLS check when the target opens. A `prefer` target whose client cannot say its version is skipped, and its way out does not tell it to set `prefer`.
- `--ssl-verify-server-cert` checks the CA and the host name; without `--ssl-ca` the MariaDB client and the MySQL client both use the default CAs of their TLS library, the CAs of this system. A MariaDB client of 11.4 or later without `--ssl-ca` also accepts a certificate it cannot check when the server proves that it knows the password, MariaDB's own check, which checks neither the CA nor the host name; with `--ssl-ca` (a `caFile`, or the bundle of the extra CAs) it does not.
- `caBundle` is the bundle of the extra CAs, which `sql-service.js` gives only to a `verify` target without a `caFile`, else null: then `--ssl-ca` names it, so the client trusts the default CAs of the process, the system's CAs and the extra ones. `verify` through a tunnel is still refused by `mysqlTunnelProblem`, so the bundle never goes to a tunnelled mysql target.

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `load data` | LOAD DATA or LOAD XML |
| `server file` | INTO OUTFILE, INTO DUMPFILE, DATA DIRECTORY or INDEX DIRECTORY |
| `server command` | a first word that acts on the server, its rights or its replication |
| `transaction control` | a statement that controls the transaction or runs a prepared statement |
| `server setting` | a SET of a global setting, a password, the transaction or the read-only setting |
| `server object` | CREATE, ALTER, DROP or RENAME of a server object |
| `server function` | a call of `load_file`, `sys_exec`, `sys_eval`, `sys_get` or `sys_set` |
| `waiting function` | a call of one of `WAIT_FUNCTIONS` |

## src/kinds/sqlite/index.js

The `sqlite` kind: key `sqlite`, no flag (its targets are chosen with the picker or `--all`, and `ksproxy check sqlite NAME ...` names it by its key), label `sqlt`, word `sqlite`, tool `sqlite_query { target, query, timeout_seconds? }`. It is brokered and has `tunnelRuns`: a file is on this machine, or on the last server of a `tunnel` route, where `sqlite3` runs through `tunnel.run` of the core (see `src/kinds/engines/tunnel.js`). There is no credential, so it has no `secrets`, no `hiddenForms` and no `secretFiles`, and its `sample` is empty: `ksproxy init` writes no sqlite target (`sampleInventory` leaves it out). It is not built by `sqlServiceKind`, which is for a host, a password and TLS, but it uses the SQL reader with the `sqlite` dialect and `checkReadOnly`, `checkSqlAllow` and `writesData` of `src/kinds/engines/sql-service.js`.

The agent's statement goes to `sqlite3` on standard input only, exactly as written: no `BEGIN`, `COMMIT`, `;` or newline is added (the owner's decision). `sqlite3` runs a last statement that has no `;` and no newline when its input ends (checked on 3.50.4). No command line holds a word of the statement: on this machine the arguments are `sqliteArgs`, on a server the words are `remoteWords`, each from the kind or the inventory.

### The inventory: validate, checkFile and tunnelProblem

```mermaid
flowchart TD
    V1["validate of an entry, which the core gave without tunnel and maxOutputKiB"] --> V2["checkKeys: name, file, readOnly, description, allow, review"]
    V2 -->|"another key"| E0["ERROR: unknown key KEY"]
    V2 --> F1{"checkFile: a text, a slash first, then only letters, digits, underscore, dot, slash and dash?"}
    F1 -->|"no"| E1["ERROR: file: must be an absolute path of letters, digits, underscore, dot, slash and dash"]
    F1 -->|"yes"| F2{"a part between two slashes is two dots?"}
    F2 -->|"yes"| E2["ERROR: file: must not have a two-dot part"]
    F2 -->|"no"| R1["checkReadOnly: true when absent, else a boolean, or ERROR: readOnly: must be true or false"]
    R1 --> A1["checkSqlAllow with the sqlite dialect: never any, each word rule split by the reader, else ERROR: allow or allow N"]
    A1 --> A2["checkReview without programs, a programs list is an ERROR"]
    A2 --> A3["OK: kind sqlite, name, file, readOnly, description or empty, allow, review"]
    A3 --> T1{"the entry had a tunnel, a file on a server?"}
    T1 -->|"no"| T2["a file of this machine, read-only, or read-write with readOnly false"]
    T1 -->|"yes"| T3{"tunnelProblem: readOnly is false?"}
    T3 -->|"yes"| E3["ERROR: KIND NAME: tunnel: READ_WRITE_TUNNEL"]
    T3 -->|"no"| T4["OK: the core keeps the route beside the target, never in it, and the file is read-only"]
```

- `READ_WRITE_TUNNEL` reads `"readOnly": false cannot be used through a tunnel: a statement cut short on its way to the server would still run, so a file on a server is read-only`. The statement reaches `sqlite3` on the server over the standard input of ssh; when the connection breaks in the middle of it, `sqlite3` gets the end of its input and runs the part it received, so `delete from t where id = 5` could run as `delete from t`. The owner chose to refuse writes on a server rather than add any text around the statement. On this machine the whole statement is written to the pipe before it is closed.
- The exact errors of checkFile, with WHERE such as `sqlite "shop"`: `WHERE: file: must be an absolute path of letters, digits, "_", ".", "/" and "-"` for a value that is not a text, does not start with `/` or holds another character, and `WHERE: file: must not have a ".." part`.
- The file holds only plain characters, so each shell on the way to a server reads it as it is written, and `runArgs` accepts it as a word. It cannot be a URI (`file:` needs a colon) or `:memory:`, and it never starts with a dash. A missing file is created by `sqlite3` on a read-write target, and fails on a read-only one.

### decide and localProblem

```mermaid
flowchart TD
    D1["decide of the target, the query and env"] --> G1{"the target is recorded onServer, a file on a server, or marked so by forCheck?"}
    G1 -->|"yes: the file is the server's, and no guard of this machine applies"| D2
    G1 -->|"no: a file of this machine"| G2["localProblem of the target and env"]
    G2 --> G3["fileProblem of the file and guardOf of the protected list of the record, or of an empty list when it has none, as the local kind does: ksproxy's own folders are always in it"]
    G3 -->|"a problem"| R0["REFUSE: file cannot be resolved: FILE, short unresolvable file, or OWN_FILES, short ksproxy files, never reviewed"]
    G3 -->|"null"| D2["readStatement with the sqlite dialect"]
    D2 -->|"throws"| R1["REFUSE: the reader's reason and short text, never reviewed"]
    D2 --> S1["sqliteRefusal of the text as written and the words, drawn below"]
    S1 -->|"a refusal"| R2["REFUSE: its reason and short text, never reviewed"]
    S1 -->|"null"| D3{"readOnly is not false, and writeWord gives a word: the first word when writesData says the words write, else a call of optimize, one of WRITE_FUNCTIONS?"}
    D3 -->|"yes"| R3["REFUSE: WORD can change data or the schema, and this target is read-only, short read-only target"]
    D3 -->|"no"| D4["decide of the allowlist with the words, the allow list and match, matchStatementRule with the sqlite dialect"]
    D4 --> D5["OK: the decision with the words as argv: allowed with its rule, or not on allowlist, unmatched, for the reviewer"]
```

- A file of this machine is checked again on every call, as `open` checked it, so a file swapped after `start` for a link to a protected path, or for a link that leads nowhere, is refused at the next call with the guard's text, and `sqlite3` does not run. `perform` and `probe` check it once more right before the run (see below), since a review can wait between `decide` and the run.
- Every target is guarded but one whose record says `onServer`, which `record` writes for a file on a server only. A target with neither the mark nor a list is guarded with an empty list, so ksproxy's own folders are refused there too. `ksproxy check` decides on the target that `forCheck` gives (below), so it guards as `start` does.

### sqliteRefusal and nameIn

```mermaid
flowchart TD
    S1["sqliteRefusal of the text as written and the words"] --> S2{"a line, split at each CR and LF, whose first character after spaces and tabs is a dot?"}
    S2 -->|"yes"| R1["REFUSE: a line that starts with a dot is a command of the sqlite3 client, not SQL, short dot command"]
    S2 -->|"no"| S3{"an unquoted word attach or detach?"}
    S3 -->|"yes"| R2["REFUSE: WORD opens or closes another database file, short attach"]
    S3 -->|"no"| S4{"an unquoted word vacuum?"}
    S4 -->|"yes"| R3["REFUSE: vacuum rewrites the database file, and VACUUM INTO writes a new file, short vacuum"]
    S4 -->|"no"| S5{"setsPragma: the word pragma, then an equals sign or an open bracket after it?"}
    S5 -->|"yes"| R4["REFUSE: a PRAGMA with a value can change the database or how sqlite3 reads it, PRAGMA NAME alone is left to the rules, short pragma"]
    S5 -->|"no"| S6{"calledFunction: one of FILE_FUNCTIONS followed by an open bracket, by its plain name, alone or after its schema?"}
    S6 -->|"yes"| R5["REFUSE: the function NAME reads or writes files, or loads code, on the machine where sqlite3 runs, short file function"]
    S6 -->|"no"| S7{"the first word whose nameIn is a name of ANYWHERE, in any place, any quotes and any letter case?"}
    S7 -->|"a file name"| R6["REFUSE: NAME reads or writes files, or the raw pages of the database file, short file function"]
    S7 -->|"a query name"| R7["REFUSE: NAME runs or prepares SQL given as text, which these checks and the rules never see, short query function"]
    S7 -->|"a pragma name"| R8["REFUSE: NAME runs a PRAGMA that can write to the database, short pragma"]
    S7 -->|"none"| N1["null"]
    I1["nameIn of a word"] --> I2{"in single quotes?"}
    I2 -->|"yes"| I3["the text inside, a doubled quote made single, in lower case: sqlite takes a string where only a name can stand"]
    I2 -->|"no"| I4["plainName: without double quotes, backticks or square brackets, in lower case"]
```

- None of the refusals before the rules has `unmatched`, so no rule, `regex(...)` rule, reviewer or `ksproxy check` gets past them.
- `FILE_FUNCTIONS`, refused when called, are the functions without a table form that read or write files, run a program or load code: `load_extension`, `readfile`, `writefile`, `edit`, `fts3_tokenizer`, `zipfile_cds` and `realpath`. `-safe` blocks most of them too, but not `realpath`. A column of the same name is not a call.
- `ANYWHERE` holds the names refused wherever they stand, with their short text. A table function takes its arguments through hidden columns as well as in brackets, so it needs no brackets: on 3.50.4 and 3.51.0, with `-safe` and `-readonly`, `select name, data from fsdir where path = 'FILE'` printed the file and `select name, data from zipfile where z = 'ZIP'` printed a member. File names (`file function`): `fsdir` (lists folders and reads files), `zipfile` (reads and writes zip files, also as `create virtual table t using zipfile(...)` and as an aggregate), `sqlite_dbpage` (reads and writes the raw pages of the database file), `sqlite_dbdata` and `sqlite_dbptr` (read the raw pages, deleted rows included). Query names (`query function`): `bytecode` and `tables_used` (prepare the statement given as text, in brackets or through the hidden column `stmt`; preparing `pragma writable_schema = 1` set it, which defeats the pragma refusal), `sha3_query` and `sha1_query` (run the query given as text and give its hash; a function inside the text, such as `fsdir`, would pass these checks). A pragma name (`pragma`): `pragma_optimize`, the table form of `PRAGMA optimize`, which can run ANALYZE: `select count(*) from pragma_optimize(65538)` created `sqlite_stat1` in a writable file.
- A name counts in any form: a call, a table, after a schema, in double quotes, backticks, square brackets or single quotes (sqlite reads `from 'sqlite_master'` as the table, checked on 3.50.4), in any letter case, in a view, a subquery or a write. A string with exactly such a name is refused as well, which costs nothing. The reader already refuses a single-quoted text where sqlite reads a name (see sqliteNameAt in `src/kinds/engines/sql.js`), so `select * from 'fsdir'` gets `string as name` before nameIn sees it; nameIn still reads single quotes for the places the reader keeps, such as the arguments of a virtual table.
- Every module and function of `sqlite3` was judged as in "The judged modules and functions" below.
- The dot line is checked on the text as written, every line, after the reader accepted it: the reader reads `.shell id` as words. `-safe` alone is not trusted: on 3.50.4 `.trace FILE` passes `-safe` and creates the file. sqlite3 3.50.4 takes a dot command only at the very start of a line, but a line with blanks before the dot is refused too, and so is such a line inside a quoted string.
- A word counts only unquoted: `"attach"` is a name. `explain attach ...` and `explain pragma x = 1` are refused, since the word is anywhere in the statement; some pragmas act while the statement is prepared.
- A `PRAGMA name` alone, or a `pragma_NAME(...)` table, is left to the rules. On a read-only target `-readonly` stops a pragma that would write; `PRAGMA name(value)` is refused even for a pragma that only reads, such as `table_info`, for which `select * from pragma_table_info('t')` is the way.
- `writesData` refuses `REPLACE INTO`, `INSERT OR REPLACE`, an upsert (`INSERT ... ON CONFLICT DO UPDATE`), and a `WITH` or `EXPLAIN` that holds a write, through its first word, `into` followed by a name, or its nested words. `writeWord` adds a call of `optimize`, which merges a full-text index from a `select` (`select optimize(ft) from ft`). `-readonly` is the second layer: the library refuses every write.

### The judged modules and functions

Every virtual-table module and every function of `sqlite3` 3.50.4 and 3.51.0, and of 3.39.4 and 3.49.1 for the names those add, was judged by one question: does it touch files, run SQL given as text, write outside the database, or load code? A module that the client was not built with cannot appear, since `load_extension` is refused.

| Name | Verdict | Reason |
| --- | --- | --- |
| `fsdir` | refused anywhere, `file function` | lists folders and reads files, also through its hidden columns `path` and `dir` |
| `zipfile` | refused anywhere, `file function` | reads and writes zip files, also through its hidden column `z`, `create virtual table` and as an aggregate |
| `sqlite_dbpage` | refused anywhere, `file function` | reads and writes the raw pages of the database file |
| `sqlite_dbdata`, `sqlite_dbptr` | refused anywhere, `file function` | read the raw pages of the database file, deleted rows included |
| `bytecode`, `tables_used` | refused anywhere, `query function` | prepare SQL given as text, also through the hidden column `stmt`; preparing some pragmas sets them |
| `sha3_query`, `sha1_query` | refused anywhere, `query function` | run SQL given as text |
| `pragma_optimize` | refused anywhere, `pragma` | runs `PRAGMA optimize`, which can run ANALYZE and write the statistics tables |
| `load_extension`, `readfile`, `writefile`, `edit`, `fts3_tokenizer`, `zipfile_cds`, `realpath` | refused when called, `file function` | load code, read or write a file, run an editor, register a tokenizer by a pointer, read the directory of a zip file, resolve a path |
| `optimize` | refused on a read-only target, `read-only target` | merges a full-text index inside the database |
| the other `pragma_NAME` tables | allowed | sqlite makes a table of each pragma that gives a result; its argument is the pragma's own argument for those that only read (`table_info`, `index_list`, `integrity_check` and the like), and only the schema for a setter such as `journal_mode`, whose table then only reads |
| `json_each`, `json_tree`, `generate_series`, `completion`, `dbstat`, `sqlite_stmt` | allowed | rows of a value, a series, completion words, page statistics, the statements of this connection |
| `fts1` to `fts5`, `fts3tokenize`, `fts4aux`, `fts5vocab`, `rtree`, `rtree_i32`, `geopoly` | allowed | index tables inside the database; making one is a write |
| the core, math, date, text, JSON, number, hash, encoding and random functions (`abs` to `zeroblob`, `json_*`, `decimal_*`, `ieee754_*`, `sha1`, `sha3`, `base64`, `uuid`, `regexp` and the like) | allowed | give a value from values |
| the full-text and spatial helpers (`bm25`, `highlight`, `snippet`, `matchinfo`, `offsets`, `fts5`, `geopoly_*`, `rtreecheck` and the like) | allowed | read an index or give a value |
| `sqlar_compress`, `sqlar_uncompress`, `lsmode`, the `shell_*` helpers, `sqlite_version`, `sqlite_source_id`, `sqlite_compileoption_*` | allowed | text and facts, no file |
| `sqlite_log`, `icu_load_collation`, `usleep`, `unknown` | allowed | writes only to a log that the refused `.log` opens; adds a collation to this connection; waits until the time limit; gives NULL |

### Short reasons in the log

| Short reason | When it is given |
| --- | --- |
| `dot command` | a line whose first character after blanks is `.` |
| `attach` | the word `attach` or `detach` |
| `vacuum` | the word `vacuum`, with or without `into` |
| `pragma` | the word `pragma` with `=` or `(` after it, or the name `pragma_optimize` in any place |
| `file function` | a call of one of `FILE_FUNCTIONS`, or a file name of `ANYWHERE` in any place |
| `query function` | a query name of `ANYWHERE` in any place: `bytecode`, `tables_used`, `sha3_query`, `sha1_query` |
| `read-only target` | `writesData`, or a call of `optimize`, on a target that does not say `"readOnly": false` |
| `ksproxy files` | a file of this machine that is now, or now lies inside, a protected path |
| `unresolvable file` | a file of this machine that is now a link that cannot be resolved |

### open, guardOf and fileProblem

```mermaid
flowchart TD
    O1["open of the target and the context"] --> O2{"the context has a tunnel, a file on a server?"}
    O2 -->|"yes"| K1["OK: no extras, nothing runs here: the trial ran the doctor check on the server before open"]
    O2 -->|"no"| O3{"secretFilesProblem: another inventory file could not be read?"}
    O3 -->|"yes"| F0["FAIL: that text, as the local kind says it"]
    O3 -->|"no"| P0["guardOf of sessionProtected of the secretFiles of every inventory, and env: protectedPaths, the root state and configuration folders and each secret file of any inventory, as written and by real path"]
    P0 --> P1["fileProblem of the file and those paths"]
    P1 --> P2{"realish of the file gives null: a link that leads nowhere, a loop, or a folder this user cannot read?"}
    P2 -->|"yes"| F1["FAIL: file cannot be resolved: FILE, short unresolvable file in decide"]
    P2 -->|"no"| P4{"for one of the paths: the file as resolved is it or inside it, the real file is it or inside it, or it lies inside the real file?"}
    P4 -->|"yes"| F2["FAIL: OWN_FILES, ksproxy's own files are off limits, the text of the local guard, short ksproxy files in decide, and nothing runs"]
    P4 -->|"no"| O4["resolveProgram of sqlite3Bin"]
    O4 -->|"an error"| F3["FAIL: its text: not found on PATH, not an executable file, or inside ksproxy's own folders"]
    O4 --> O5["runClient of the program with -init /dev/null --version, VERSION_MS 5 seconds, 4 KiB, HOME in the empty folder, the signal of open, no input"]
    O5 --> O6["versionProblem of the result, not remote"]
    O6 -->|"a text"| F4["FAIL: that text, the target is skipped: SKIPPED at start, FAIL in doctor"]
    O6 -->|"null"| K2["OK: the program as an extra"]
```

- The guard is the one of local targets: `rootStateDir` and `configDir` (every project, never the temporary state folder of `doctor`), every kubeconfig and every secret file that any inventory names, the extra CA files of every inventory, and the files of `--extra-ca-file`, which `start` and `doctor` add to `secretFiles` as they add them for local targets. The text is the local guard's, `ksproxy's own files are off limits`. The file itself holds no secret, so it is in no `secretFiles`.
- The guard runs at `start` and at `doctor`, which opens the target the same way, and again through `localProblem` in `decide`, `perform` and `probe`, with the protected list of the record, or an empty list for a target without one (`ksproxy check`, which opens nothing). `fileProblem` gives `{ reason, short }`: `open` says the reason, `decide` refuses with both, `perform` answers with the reason and exit code 1, `probe` says down.
- `-init /dev/null` comes first in the version check too: `sqlite3` reads `~/.sqliterc` before it prints its version. On 3.50.4 a `.sqliterc` in the folder that `HOME` names was not read at all, so `HOME` does not decide which file is read; `-init /dev/null` does.
- The kind uses no TLS: `sqlite3` reads a file, here or through ssh on a server, and connects to no service. So `open`, `openingMessage` and `doctor` never read `ctx.extraCaBundle`, which the core gives every kind, the trial of a target on a server included.

### versionProblem, sqliteNotFound, versionOf, newEnough and failureText

```mermaid
flowchart TD
    V1["versionProblem of the result, remote and the signal"] --> V2{"timed out, or stopped by the signal?"}
    V2 -->|"yes"| T1["the version check of sqlite3 timed out, or stopped"]
    V2 -->|"no"| V3{"remote, exit code 127, and sqliteNotFound: the first line of stderr names sqlite3 and says not found?"}
    V3 -->|"yes"| T2["NOT_ON_SERVER: sqlite3 was not found on the server"]
    V3 -->|"no"| V4{"exit code not 0?"}
    V4 -->|"yes"| T3["failureText: the first line of stderr, cleaned by shown and cut to 160 characters, or sqlite3 --version exited with code N when there is none"]
    V4 -->|"no"| V5["versionOf of stdout, trimmed: digits, a dot, digits, any more dot and digits, then a space or the end"]
    V5 --> V6{"a version, and newEnough: a major above 3, or 3 with a minor of 37 or more?"}
    V6 -->|"yes"| N1["null: -safe is there"]
    V6 -->|"no"| T4["sqlite3 3.37 or later is needed for -safe, found VERSION, or found no version"]
```

`-safe` came with sqlite3 3.37. On a server the version check runs in the `doctor` hook, which is the trial before `open`; a code 255 there is a failed route, which the trial names itself (`the route failed: ...`). A code 127 whose first line does not both name `sqlite3` and say `not found` is another program's, such as a jump server without `ssh` (`bash: line 1: ssh: command not found`), or the program's own, such as a `sqlite3` that cannot load its libraries (`sqlite3: error while loading shared libraries: ...`): failureText shows that line, and the text never says that `sqlite3` is missing when it is not known. bash (`bash: line 1: sqlite3: command not found`), dash (`sh: 1: sqlite3: not found`) and zsh (`zsh:1: command not found: sqlite3`) all say both.

### sqliteArgs, remoteWords, runSqlite, perform, probe and downMessage

```mermaid
flowchart TD
    A1["sqliteArgs of the target"] --> A2["FIXED_ARGS: -init /dev/null -safe -bail -batch, then -readonly unless readOnly is false, then the file"]
    A3["remoteWords of the target"] --> A4["sqlite3, then sqliteArgs: every word from the kind or the inventory, none from the agent"]
    R1["runSqlite of the target, the opened entry, the input, env, timeoutMs, maxBytes and the signal"] --> R2{"the opened entry has a tunnel?"}
    R2 -->|"yes, a file on a server"| R3["tunnel.run of remoteWords with the input on standard input, the time limit, the read limit and the signal"]
    R3 --> R4{"the run timed out or was stopped?"}
    R4 -->|"yes"| R5["its result with an empty stderr"]
    R4 -->|"no"| R6["its result, as it is"]
    R2 -->|"no, a file here"| R7["runClient of the program of open with sqliteArgs, the input on standard input, HOME in the empty private folder"]
    P1["perform of the target, the decision, env, timeoutMs, maxBytes, signal, input and opened"] --> P0{"no tunnel, and localProblem of the target and env gives a problem?"}
    P0 -->|"yes"| P3["exit code 1, no stdout, stderr: the reason, then sqlite3 did not run"]
    P0 -->|"no"| P2["runSqlite with the query exactly as the agent sent it, nothing added"]
    Q1["probe of the target, env and opened"] --> Q0{"no tunnel, and localProblem gives a problem?"}
    Q0 -->|"yes"| Q6["the guard's reason as the state: downMessage gives it as it is, such as ksproxy's own files are off limits"]
    Q0 -->|"no"| Q2["runSqlite of select 1, PROBE_MS 10 seconds, 16 KiB, no signal"]
    Q2 --> Q3{"exit code 0?"}
    Q3 -->|"yes"| Q4["up"]
    Q3 -->|"no"| Q5["down: downMessage gives select 1 did not answer, then backMessage select 1 answers again"]
```

- A run on a server that the time limit or the signal stopped has `RUN_FAILED` as its stderr, which names a failed route; the answer already says `timed out after Ns` first, so that text is dropped. A run that failed on its own keeps it.
- After a review the decision holds only the words, so `perform` gives `sqlite3` the query as sent: the same text the reader read.
- `perform` and `probe` run the guard of a file of this machine once more right before the run, since a review can wait between `decide` and `perform`, and a probe runs every health round. A refused file never reaches `sqlite3`: a read-write `sqlite3` would create a missing file at the end of a link.
- `-bail` stops at the first error, `-batch` keeps the client from waiting for a terminal, `-safe` blocks most of the dot commands and functions that reach files, programs or other databases. The probe runs every health round of `start` (30 seconds by default); on a server it is one ssh run over the shared connection, and with jumps a login on every hop after the first server. `downMessage(target, state)` gives the DOWN line: `select 1 did not answer` for the state `down`, else the state, which is the guard's reason for a file here; a file here that the guard refuses is never given to `sqlite3`.

### doctor and checkVerdict

```mermaid
flowchart TD
    D1["doctor of opened, env, timeoutMs and the signal: the check of ksproxy doctor, and the trial of a file on a server, before open"] --> D2{"opened has a tunnel?"}
    D2 -->|"yes"| D3["tunnel.run of sqlite3 -init /dev/null --version, the time limit, 16 KiB, the signal, no input"]
    D3 --> D4["versionProblem of the result, remote"]
    D4 -->|"a text"| F1["FAIL: that text. The trial makes it the SKIPPED line, unless the route failed"]
    D4 -->|"null"| D5
    D2 -->|"no, the program comes from open"| D5["runSqlite of select 1 with the time limit, 16 KiB and the signal"]
    D5 --> C1["checkVerdict of the result"]
    C1 --> C2{"timed out or stopped?"}
    C2 -->|"yes"| F2["FAIL: timed out, or stopped"]
    C2 -->|"no"| C3{"exit code 0?"}
    C3 -->|"no"| F3["FAIL: failureText: the first line of stderr, or sqlite3 exited with code N"]
    C3 -->|"yes"| C4{"stdout trimmed is 1?"}
    C4 -->|"yes"| K1["OK: select 1 answered"]
    C4 -->|"no"| F4["FAIL: sqlite3 gave an answer that was not as expected"]
```

`select 1` fails on a missing file of a read-only target and on a file that is not a database, so the check proves that `sqlite3` can read the file. There is no secret, so a detail hides nothing; it is cleaned by `shown` of `src/kinds/engines/doctor.js`.

### The session: record, forCheck, hint, openingMessage, ruleWarnings, the tool and agentSection

```mermaid
flowchart TD
    R1["record of opened, env, secretFiles and reviewed"] --> R2["the validated target without its review settings, state up, review true when reviewed, and for a file of this machine, an opened entry without a tunnel, the program and protected: sessionProtected of the secretFiles and env, else onServer true"]
    C1["forCheck of the inventory target, env, secretFiles, secretFilesProblem and route, for ksproxy check"] --> C2{"route is not null, a file on a server?"}
    C2 -->|"yes"| C3["the target with onServer true, as record marks it: no guard of this machine, also when secretFilesProblem is set, as open"]
    C2 -->|"no"| C4{"secretFilesProblem is set?"}
    C4 -->|"yes"| C5["refusal: the problem, cannot read FILE to protect the files it names"]
    C4 -->|"no"| C6["the target with protected: sessionProtected of the secretFiles and env, the list of record"]
    H1["hint"] --> H2{"a description?"}
    H2 -->|"yes"| H3["the file, a dash and the description"]
    H2 -->|"no"| H4["the file"]
    O1["openingMessage"] --> O2["the file, then read-only, or read-write when readOnly is false. start adds the route"]
    W1["ruleWarnings"] --> W2["sqlRuleWarnings of the allow list with the sqlite dialect"]
    T1["tool: sqlite_query, nameKey target, detailKey query, a string"] --> T2["toolBullet: run one allowlisted SQL statement on a SQLite target, and the cutHint of postgres and mysql"]
    N1["agentSection"] --> N2["the heading SQLite target and the name, then a dash and the description when there is one"]
    N2 --> N3["the tool, the allowed statements, one statement of plain SQL with no parameter and no line that starts with a dot, a single-quoted text is a value only, how a rule is written"]
    N3 --> N4{"readOnly is false?"}
    N4 -->|"yes"| N5["the user allowed changes on this target"]
    N4 -->|"no"| N6["read-only: sqlite3 opens the file read-only, a statement that changes data or the schema is refused"]
    N5 --> N7["never allowed: dot lines, ATTACH and DETACH, VACUUM, a PRAGMA with a value, PRAGMA NAME alone left to the rules as some act, the FILE_FUNCTIONS, the names of ANYWHERE wherever they stand, then the output limit"]
    N6 --> N7
    N7 --> N8{"reviewed?"}
    N8 -->|"yes"| N9["REVIEWED"]
    N8 -->|"no"| N10["nothing more"]
```

A file on a server has no program and no protected list in its record, only `onServer: true`, and nothing of its route: the core keeps the route outside the target. The protected list of a file of this machine is written to `session.json` with the record, as the local kind writes its own.

`ksproxy check` has no session, so `forCheck` makes the target that `decide` would see in one: a file on a server is marked `onServer`, and its path, which names a file of the server, is never looked at on this machine; a file here gets the list of `record`, so `check` refuses what `start` refuses. `check` has no `--listen` and no `--extra-ca-file`, so its list leaves out the TLS key of `--listen` and the files of `--extra-ca-file`, which `start` adds.

## src/kinds/engines/mcp-client.js

The MCP client engine: `ksproxy start` talks to one MCP server through it (the `mcp` kind, `src/kinds/mcp/index.js`). It imports only `node:child_process`, `node:fs` (to read the package version) and `hideSecrets` of `src/kinds/engines/http.js`; HTTP uses the global `fetch`. The protocol layer, `makeClient`, `listEveryTool` and `callOne`, knows nothing of the transport. Over stdio, `createSession` and `negotiate` run on `startStdio`, the program; over HTTP, `createHttpSession` and `negotiateHttp` give the same client. Everything the server sends is hostile: no answer may throw, grow memory without bound, or leave a promise that rejects with nobody waiting, since `start` stops every target on an uncaught error.

`connectStdio` and `connectHttp` are the functions that connect. The constants: `MODERN_VERSION` (`2026-07-28`), `LEGACY_VERSION` (`2025-11-25`, asked at `initialize`), `MAX_TOOLS` (2000), `MAX_MESSAGE_BYTES` (16 MiB, the default limit of one line of stdout, of one HTTP JSON body, and of one SSE line and one SSE event) and `MAX_LIST_BYTES` (16 MiB, the default limit of all the pages of `tools/list` together, as received: what one message may hold, so a server whose list fits one message works as before, while a list ten times the 1 MiB that a session may export serves no one).

Both take `hidden`, the texts the caller hides (the kind gives the secret values of the target and their forms, `hiddenOf`). Every server text the engine shows, an error of `initialize`, `server/discover` or `tools/list`, `serverInfo`, the name of an argument in a header refusal and the lines of `stderrTail`, has them hidden before it is cleaned or clipped, through `shownText`, which the kind uses too. So a clip never cuts a secret that the server wrote whole in two. Nothing is dropped from such a text for being a start of a secret, at its end or at the clip: the agent can make a server repeat its own words in an error message or a link, and a drop there would tell whether a guess starts a secret. `dropCut` is used only by `stderrLines`, for the stderr of a server in the owner's terminal, which the agent never gets.

The client it gives: `era` (the version in use), `serverInfo` (`name` and `version`), `listTools({ signal })` giving `{ tools, capped }`, `callTool(name, args, { timeoutMs, maxBytes, signal })` giving one of `{ result, truncated }`, `{ rpcError: { code, message } }`, `{ inputRequired: true }`, `{ timedOut: true }`, `{ tooLarge: true }` or `{ ended: { code, signal } }`, `ping({ signal })` giving true or false, `stderrTail(lines)`, `onEnd(callback)` and `close()`, a promise of the end.

`connectHttp({ url, headers, fetchImpl, signal, limitMs, maxMessageBytes })` gives the same client without `stderrTail`. Its `callTool` may also give `{ httpError: { status, retryAfter } }` (any status that is not 2xx, a redirect too; `retryAfter` in seconds or null; the body is never read), `{ unreachable: true }` or `{ unreachable: true, reason }` (fetch failed; `reason` is a fixed text chosen by the code of the error only, see `reachReason`) or `{ cutOff: true }` (the answer ended or broke before it came); a value the server wants in a header that cannot go there as it is gives `{ rpcError: { code: -32602, message } }` and nothing is sent. `ping` is true for a 429 too. The end comes only from `close`, with `code` and `signal` null. `headers()` is asked before every request, for the token, and no error text holds what it gives.

### connectStdio

```mermaid
flowchart TD
    C1["connectStdio of argv, env, cwd, signal, limitMs default 120000, maxMessageBytes default MAX_MESSAGE_BYTES,<br/>maxListBytes default MAX_LIST_BYTES, hidden default none"] --> C2{"the signal already aborted?"}
    C2 -->|"yes"| E1["REJECT: the start of the MCP server was stopped. Nothing is started"]
    C2 -->|"no"| C3["createSession, whose send and answer write through the transport, with the three limits"]
    C3 --> C4["startStdio: argv 0 with the other words, no shell, its own process group, exactly env, in cwd"]
    C4 -->|"spawn throws"| E2["REJECT: could not start the MCP server: the message"]
    C4 --> C5["a timer of limitMs and the signal each abort one inner controller, with their own reason"]
    C5 --> C6["negotiate with the inner signal"]
    C6 -->|"the era and the server's info"| C7["clear the timer, drop the signal listener"]
    C7 --> C8["OK: makeClient, with stderrTail and close of the transport"]
    C6 -->|"throws"| C9["kill: SIGKILL to the group, then wait until the program is gone"]
    C9 --> C10{"the child reported a spawn error, ENOENT for a missing program or folder?"}
    C10 -->|"yes"| E2
    C10 -->|"no"| C11{"the inner controller aborted?"}
    C11 -->|"yes, the timer"| E3["REJECT: the MCP server was not ready within N seconds"]
    C11 -->|"yes, the signal"| E4["REJECT: the start of the MCP server was stopped"]
    C11 -->|"no"| E5["REJECT: the error of negotiate"]
    E2 --> C12["in every case of the start: the timer cleared and the signal listener removed"]
    E3 --> C12
    E4 --> C12
    E5 --> C12
    C12 --> C13["an error after the program started carries stderrTail of it, for the kind to show where it may"]
```

### negotiate

`initialize` comes first: older servers built on the Python SDK stop on a method they do not know before `initialize`, newer ones answer `-32602`, and some may never answer a probe. Only a JSON-RPC error to it leads to `server/discover`. `initialize` declares no client capabilities, so a server has no reason to ask for sampling, elicitation or roots.

```mermaid
flowchart TD
    N1["negotiate of the session and the signal"] --> N2["initialize, queued: protocolVersion LEGACY_VERSION, capabilities empty, clientInfo ksproxy and its version"]
    N2 --> N3{"a result?"}
    N3 -->|"yes"| N4{"versionOf: its protocolVersion a text of the form YYYY-MM-DD?"}
    N4 -->|"no"| E1["THROW: the MCP server answered initialize without a protocol version"]
    N4 -->|"yes"| N5["send notifications/initialized"]
    N5 --> N6["OK: the era is the version the server answered, the info its serverInfo"]
    N3 -->|"no"| N7{"a JSON-RPC error?"}
    N7 -->|"no: the end, the wait stopped, too large, not JSON"| E2["THROW: failure of initialize"]
    N7 -->|"yes: Method not found, an unsupported version, any other"| N8["server/discover, queued, with _meta: protocolVersion MODERN_VERSION, clientInfo, clientCapabilities empty"]
    N8 --> N9{"a result?"}
    N9 -->|"no"| E3["THROW: failure of server/discover"]
    N9 -->|"yes"| N10["OK: the era MODERN_VERSION, the info its serverInfo"]
```

### createSession: requests, one call at a time

Over stdio, calls run one at a time per server: queued requests (`initialize`, `server/discover`, each page of `tools/list`, each call) go out one after another, so a line the transport skips or cannot read always belongs to the one request in flight, `current`. A call's time limit counts from when it was asked, so a call can time out in the queue; it is then never sent. A ping does not queue, so a probe is not held back by a long call; its answer is small and can never be the line skipped.

```mermaid
flowchart TD
    R1["request of method, params, signal, timeoutMs, call, queued default true"] --> R2{"the server has ended?"}
    R2 -->|"yes"| R3["OK: ended with its exit code and signal, nothing sent"]
    R2 -->|"no"| R4{"the signal already aborted?"}
    R4 -->|"yes"| R5["OK: timedOut, nothing sent"]
    R4 -->|"no"| R6["the next id: 1, 2, 3. The line is JSON.stringify of the message, a throw rejects this request only"]
    R6 --> R7["timeoutMs given: a timer. The signal given: a listener. Each calls abandon with timedOut"]
    R7 --> R8{"queued?"}
    R8 -->|"no, a ping"| R9["sent at once, waiting for its answer beside the queue"]
    R8 -->|"yes"| R10["at the end of the queue, then pump"]
    P1["pump: one call at a time per server, one queued request in flight"] --> P2{"the server ended, a request in flight, or the queue empty?"}
    P2 -->|"yes"| P3["nothing"]
    P2 -->|"no"| P4["the first of the queue becomes current, the request in flight, and is sent"]
    F1["finish of an entry and its outcome"] --> F2["out of the waiting answers or of the queue, no longer current, its timer and listener removed"]
    F2 --> F3["resolve the outcome, then pump: the next request goes out only now"]
    A1["abandon of an entry and its outcome"] --> A2{"a call that was sent?"}
    A2 -->|"yes"| A3["send notifications/cancelled with requestId and the reason: ksproxy stopped waiting for the answer"]
    A2 -->|"no, still queued, or not a call"| A4["finish"]
    A3 --> A4
```

### createSession: what the transport hands back

```mermaid
flowchart TD
    V1["receive of a message the transport read"] --> V2{"isObject: an object, not null, not an array?"}
    V2 -->|"no: 42, null, a batch"| V3["dropped"]
    V2 -->|"yes"| V4{"a text method?"}
    V4 -->|"yes"| V5{"isId: a text or a number id?"}
    V5 -->|"no"| V6["a notification: read and dropped, progress, log, list_changed and cancelled alike"]
    V5 -->|"yes"| V7["a request from the server: answer of serverAnswer, which the transport may drop. It never ends the call in flight"]
    V4 -->|"no"| V8{"its id waits for an answer?"}
    V8 -->|"no"| V9["dropped: a late answer, or an answer to nothing"]
    V8 -->|"yes"| V10["finish with answerOf the message and the bytes of its line"]
    S1["serverAnswer"] --> S2{"ping?"}
    S2 -->|"yes"| S3["an empty result"]
    S2 -->|"no: sampling, elicitation, roots, anything else"| S4["error -32601: ksproxy does not support requests from an MCP server"]
    Q1["fault of tooLarge or notJson"] --> Q2{"a request in flight?"}
    Q2 -->|"yes"| Q3["abandon it with that outcome"]
    Q2 -->|"no"| Q4["nothing: the line belonged to no request, a flood of notifications for one"]
    D1["end of the exit code and signal, once"] --> D2["every waiting and queued request: finish with ended"]
    D2 --> D3["watchEnd tells each onEnd callback. onEnd is watchEnd's, and learn is ignore"]
```

### answerOf and callOne

```mermaid
flowchart TD
    W1["answerOf of an answer"] --> W2{"error an object?"}
    W2 -->|"yes"| W3["rpcError: the code when it is an integer, else null. The message when it is a text, else empty"]
    W2 -->|"no"| W4{"result an object?"}
    W4 -->|"yes"| W5["result, and bytes: the size of the message as it was received"]
    W4 -->|"no"| W6["rpcError -32603: the MCP server sent an answer without a result"]
    K1["callOne, callTool of name, args, timeoutMs, maxBytes default no limit, signal"] --> K2["request tools/call as a call, queued: params name, arguments args, and _meta when modern"]
    K2 --> K3{"the outcome?"}
    K3 -->|"notJson"| K4["OK: rpcError -32700: the MCP server sent a line that is not JSON"]
    K3 -->|"timedOut, tooLarge, ended or rpcError"| K5["OK: the outcome as it is"]
    K3 -->|"a result"| K6{"modern, and its resultType input_required?"}
    K6 -->|"yes"| K7["OK: inputRequired"]
    K6 -->|"no, also a legacy result with that resultType"| K8["OK: cutText of the result and maxBytes"]
```

### cutText

`maxBytes` applies to the decoded text, not to the line: the line may be as large as `maxMessageBytes`, and the texts of the result are cut to `maxBytes` and marked truncated instead of failing. Every part after the cut is left out, so the cut is always the end of the answer: the core leaves out the end of a stream that was cut (`truncated`), where a secret can be cut, and a part after the cut would put such a piece before that end.

```mermaid
flowchart TD
    T1["cutText of a result and maxBytes"] --> T2{"content an array?"}
    T2 -->|"no"| T3["OK: the result as it is, truncated false"]
    T2 -->|"yes"| T4["left is maxBytes. For each part in order"]
    T4 --> T5["textOf the part, and its size in UTF-8 bytes: 0 for a part without text"]
    T5 --> T6{"more than left?"}
    T6 -->|"no"| T7["kept as it is, left less its size"]
    T6 -->|"yes"| T9{"left above 0?"}
    T9 -->|"yes"| T10["withText of the part and cutUtf8 of its text to left bytes, kept"]
    T9 -->|"no"| T11["the part left out"]
    T10 --> T14["OK: a copy of the result with the content so far, truncated true. Every later part is left out"]
    T11 --> T14
    T7 --> T12{"more parts?"}
    T12 -->|"yes"| T5
    T12 -->|"no"| T13["OK: a copy of the result with the content, truncated false. structuredContent stays as it is"]
```

### textOf, withText and cutUtf8

```mermaid
flowchart TD
    X1["textOf of a part"] --> X2{"an object of type text with a text?"}
    X2 -->|"yes"| X3["its text"]
    X2 -->|"no"| X4{"of type resource, its resource an object with a text?"}
    X4 -->|"yes"| X5["the resource's text"]
    X4 -->|"no: an image, audio, a blob, a link, anything else"| X6["null: no text"]
    U1["withText of a part and a text"] --> U2{"a text part?"}
    U2 -->|"yes"| U3["a copy with the new text"]
    U2 -->|"no"| U4["a copy whose resource is a copy with the new text"]
    Z1["cutUtf8 of text and bytes"] --> Z2["the UTF-8 bytes up to bytes, moved back past continuation bytes, so no character is split"]
```

### listEveryTool

A page without tools ends the list, so a server that sends an empty page with a cursor forever cannot hold the start; one that sends tools forever reaches `MAX_TOOLS`, and one that sends large pages forever reaches `maxListBytes` first: without it, 2,000 pages of 16 MiB could fill the memory of `start` before `MAX_TOOLS`.

```mermaid
flowchart TD
    L1["listEveryTool, listTools of signal"] --> L2["no tools, no cursor, 0 bytes"]
    L2 --> L3["request tools/list, queued: the cursor when there is one, and _meta when modern"]
    L3 --> L4{"a result?"}
    L4 -->|"no"| E1["THROW: failure of tools/list"]
    L4 -->|"yes"| L12["add the bytes of the page as it was received: its line, its JSON body or the data of its SSE event"]
    L12 --> L13{"more than maxListBytes in all?"}
    L13 -->|"yes"| E3["THROW: the list of tools of the MCP server takes more than N bytes over all its pages"]
    L13 -->|"no"| L5{"its tools an array?"}
    L5 -->|"no"| E2["THROW: the MCP server answered tools/list without a list of tools"]
    L5 -->|"yes"| L6{"for each tool of the page: MAX_TOOLS kept already?"}
    L6 -->|"yes"| L7["OK: the tools, capped true: the server had more"]
    L6 -->|"no"| L8["kept as it is, the kind checks each one"]
    L8 --> L6
    L6 -->|"the page is done"| L9["the cursor is nextCursor when it is a text, else none"]
    L9 --> L10{"no cursor, or an empty page?"}
    L10 -->|"yes"| L11["OK: the tools, capped false"]
    L10 -->|"no"| L3
```

### makeClient, ping and infoText

```mermaid
flowchart TD
    M1["makeClient of the session, the era and the server's info"] --> M2{"era is MODERN_VERSION?"}
    M2 -->|"yes"| M3["modern: every request carries _meta with protocolVersion, clientInfo and clientCapabilities"]
    M2 -->|"no"| M4["legacy: no _meta"]
    M3 --> M5["serverInfo: name and version, each through infoText"]
    M4 --> M5
    M5 --> M6["callTool is callOne, onEnd is the session's. infoText gets the hidden texts of the session"]
    M6 --> M7["listTools: listEveryTool, then the session's learn of the tools, the x-mcp-header marks over HTTP"]
    G1["ping of signal"] --> G2["request ping, not queued, with _meta when modern"]
    G2 --> G3{"a result, a JSON-RPC error, or HTTP 429?"}
    G3 -->|"yes"| G4["OK: true, the server answered. A 429 only says it is busy"]
    G3 -->|"no: ended, the signal, another HTTP error, out of reach"| G5["OK: false"]
    I1["infoText of a value and the hidden texts"] --> I2{"a text?"}
    I2 -->|"yes"| I3["shownText with cleanLine, at most 64 characters"]
    I2 -->|"no"| I4["empty"]
```

### failure

```mermaid
flowchart TD
    F1["failure of what, the outcome, and maxMessageBytes and hidden of the session"] --> F2{"ended?"}
    F2 -->|"yes"| F3["endText"]
    F2 -->|"no"| F4{"timedOut?"}
    F4 -->|"yes"| F5["the wait for WHAT was stopped"]
    F4 -->|"no"| F6{"tooLarge?"}
    F6 -->|"yes"| F7["the answer of the MCP server to WHAT is larger than LIMIT bytes"]
    F6 -->|"no"| F8{"notJson?"}
    F8 -->|"yes"| F9["the MCP server sent a line that is not JSON in answer to WHAT"]
    F8 -->|"no"| F10{"httpError?"}
    F10 -->|"yes"| F11["httpText"]
    F10 -->|"no"| F12{"unreachable?"}
    F12 -->|"yes"| F13["the MCP server could not be reached for WHAT, then a colon and the reason when it has one"]
    F12 -->|"no"| F14{"cutOff?"}
    F14 -->|"yes"| F15["the answer of the MCP server to WHAT ended early"]
    F14 -->|"no"| F16["the MCP server refused WHAT: its message through shownText with cleanLine, at most 300 characters"]
```

### endText, httpText and retryAfterOf

```mermaid
flowchart TD
    N1["endText of the exit code and signal"] --> N2{"a signal?"}
    N2 -->|"yes"| N3["the MCP server stopped (signal NAME)"]
    N2 -->|"no"| N4{"an exit code?"}
    N4 -->|"yes"| N5["the MCP server stopped (exit CODE)"]
    N4 -->|"no: ksproxy closed an HTTP connection"| N6["the connection to the MCP server was closed"]
    H1["httpText of what, the status and retryAfter"] --> H2{"status below 400: a redirect?"}
    H2 -->|"yes"| H3["the MCP server answered WHAT with a redirect (HTTP STATUS), which is not followed"]
    H2 -->|"no"| H4["the MCP server answered WHAT with HTTP STATUS, and with a retryAfter: a comma, then retry after N seconds"]
    R1["retryAfterOf the Retry-After header"] --> R2{"none?"}
    R2 -->|"yes"| R3["null"]
    R2 -->|"no"| R4{"1 to 9 digits?"}
    R4 -->|"yes"| R5["that number of seconds"]
    R4 -->|"no"| R6{"Date.parse reads a date?"}
    R6 -->|"yes"| R7["the seconds until then, rounded up, 0 once past"]
    R6 -->|"no"| R8["null: no text of the server is kept"]
```

### shownText, stderrLines and dropCut

The one order for every text of the server that ksproxy clips: hide, clean, hide again, clip. The engine uses it for its own texts, and the kind for an error message, a link, a MIME type and a part type of an answer (`src/kinds/mcp/answer.js`) and for a description (`src/kinds/mcp/export.js`). A secret is hidden while it is whole, so the clip, which the agent can move by the length of its own arguments, never shows a piece of a secret that the server wrote whole. Nothing is dropped for being a start of a hidden text, at the end of the text or at the clip: the agent can make a server repeat a guess in an error message or a link, and such a drop told whether the guess starts a secret. A start of a secret that the server itself wrote is shown as it is.

`stderrLines` gives the last lines of a local server's stderr (`stderrTail`), which only the owner's terminal shows (`tailLines` of the mcp kind), never the agent. It hides every hidden text in the whole text of the 64 KiB ring, cleans the whole text with its line ends kept (`cleanLines`; `\r\n` is one line end) and hides again, each hidden text also in its cleaned form, before it splits the text into lines. So a secret that spans lines, such as a key or a JSON credential written over several lines, also with `\r\n` or with a terminal escape inside it, is found whole. `dropCut` is used only there, on the whole cleaned text: at the start, where the ring may have cut a secret, and at the end, where the server may still be writing one. A character that the ring, or a server that stopped, cut in two leaves replacement characters at the start or the end; they are left out first, so the rest of the secret is still found. Three things can still show: a cut piece of 1 to 3 characters at either end; the rest of a secret when the cut falls inside a terminal escape written inside that secret, as cleaning then leaves a piece of the escape next to it; and a secret with a sequence inside it that starts with a single C1 control character (such as U+009B and then 0m), as cleaning takes out only that character.

```mermaid
flowchart TD
    S1["shownText of a text, the hidden texts, max and clean"] --> S2["String of the text, every place that a hidden text covers replaced by the hidden marker by hideSecrets"]
    S2 --> S3["clean: the caller's, cleanLine here. Then every hidden text hidden again, as cleaning can join the pieces of one"]
    S3 --> S5{"at most max characters?"}
    S5 -->|"yes"| S6["OK: the text, nothing dropped at its end"]
    S5 -->|"no"| S7["OK: the first max less 1 characters, nothing dropped at the clip, then an ellipsis"]
    D0["dropCut, only for stderrLines, the stderr lines in the owner's terminal"] --> D1
    D1["dropCut of a text, the hidden texts, the end"] --> D2["from the size of the longest hidden text less one down to 4: the first piece at that end<br/>that a longer hidden text ends with, at the start, or starts with, at the end, is cut off"]
    D2 --> D3["none: the text as it is. Pieces of 1 to 3 characters stay, as in the stderr lines"]
```

```mermaid
flowchart TD
    L1["stderrLines of the text of the ring, the hidden texts and count"] --> L2["replacement characters at the very start and the very end left out: a character that the ring or a server that stopped cut in two"]
    L2 --> L3["every hidden text hidden in the whole text, so a secret that spans lines is found"]
    L3 --> L6["cleanLines of the whole text: split at a newline or a carriage return and a newline, each line through cleanLine, joined by newlines"]
    L6 --> L9["forms: the hidden texts, and each as cleanLines gives it. Every form hidden again: cleaning can join the pieces of one"]
    L9 --> L4["dropCut at the start with the forms: the ring may have cut a secret"]
    L4 --> L5["dropCut at the end with the forms: the server may still be writing one"]
    L5 --> L7["split at newlines, lines empty after cleaning left out"]
    L7 --> L8["OK: the last count of them, none for 0"]
```

### cleanLine, tell, watchEnd, versionOf, isObject, isId, ignore and unanswered

```mermaid
flowchart TD
    L1["cleanLine of a text"] --> L2["terminal escapes removed: CSI, OSC up to BEL or ST, a lone ESC with one character"]
    L2 --> L3["a tab becomes a space, then every other C0 or C1 control character and the direction marks U+202A to U+202E and U+2066 to U+2069 are removed"]
    T1["tell of a callback and the end"] --> T2["the callback in try and catch: a throw is ignored, since an uncaught one would stop every target"]
    W1["watchEnd, the end of a transport"] --> W2["end of a value: kept, and told through tell once to each callback waiting"]
    W1 --> W3{"onEnd of a callback: ended already?"}
    W3 -->|"yes"| W4["tell it in a microtask"]
    W3 -->|"no"| W5["kept for the end"]
    V1["versionOf a result of initialize"] --> V2{"its protocolVersion a text of the form YYYY-MM-DD?"}
    V2 -->|"yes"| V3["that version"]
    V2 -->|"no"| V4["THROW: the MCP server answered initialize without a protocol version"]
    H1["isObject: not null, an object, not an array. isId: a text or a number. ignore: does nothing, the learn of the stdio session"]
    U1["unanswered of an outcome: tooLarge, notJson or cutOff, an answer not read to its end, while the server may still work on it"]
```

### lineReader

```mermaid
flowchart TD
    R1["lineReader of limit, onLine and onSkip: a function for each chunk of stdout"] --> R2["find the next newline in the chunk, from where it got to"]
    R2 --> R3{"skipping the current line?"}
    R3 -->|"no"| R4["add the bytes up to the newline, or to the chunk's end, to the line's size"]
    R4 --> R5{"the size over limit?"}
    R5 -->|"yes"| R6["skipping: the pieces kept are dropped, onSkip once"]
    R5 -->|"no"| R7["keep the piece"]
    R3 -->|"yes"| R8{"a newline in this chunk?"}
    R6 --> R8
    R7 --> R8
    R8 -->|"no"| R9["wait for the next chunk"]
    R8 -->|"yes"| R10{"skipping?"}
    R10 -->|"no"| R11["onLine of the pieces joined"]
    R10 -->|"yes"| R12["nothing: the line is gone, and never more than limit bytes of it were kept"]
    R11 --> R13["a new line starts after the newline, not skipping"]
    R12 --> R13
    R13 --> R2
```

### startStdio: the program and its events

```mermaid
flowchart TD
    S1["startStdio of argv, env, cwd and the session"] --> S2["spawn: no shell, detached in its own process group, stdin, stdout and stderr piped, exactly env and no other variable"]
    S2 --> S3["stdout: lineReader with maxMessageBytes of the session"]
    S3 -->|"a line"| S4{"only blanks?"}
    S4 -->|"yes"| S5["ignored"]
    S4 -->|"no"| S6{"JSON.parse works?"}
    S6 -->|"no"| S7["session fault with notJson"]
    S6 -->|"yes"| S8["session receive, with the bytes of the line"]
    S3 -->|"a line skipped"| S9["session fault with tooLarge"]
    S2 --> S10["stderr: kept in a ring of the newest 64 KiB, never sent anywhere"]
    S2 --> S11["an error on stdin, stdout or stderr, EPIPE once the server is gone or closed stdin: SIGKILL to the group"]
    S2 --> S12["error event: the spawn error is kept, ENOENT"]
    S2 --> S13["exit event: the exit code and signal kept, a grace timer of 500 ms destroys stdout and stderr"]
    S13 --> S14["so a program left in the group that holds stdout open cannot hold the end back"]
    S2 --> S15["close event, once: stopping, timers cleared, SIGKILL to the group for what is left in it"]
    S15 --> S16["session end with the exit code and signal, both null after a spawn error"]
    S16 --> S17["done settles with them"]
```

### startStdio: send, close, kill and stderrTail

```mermaid
flowchart TD
    W1["send of a line: a request, a notification, a cancel"] --> W2{"stdin still writable?"}
    W2 -->|"yes"| W3["write the line and a newline. JSON.stringify never writes a newline inside a message"]
    W2 -->|"no: closed or broken"| W4["nothing: the end settles what waits"]
    A1["answer of a line: the answer to a request of the server"] --> A2{"more than 1 MiB, ANSWER_BACKLOG, waits to be written to stdin?"}
    A2 -->|"yes: a server that asks and never reads"| A3["dropped, so what waits cannot grow"]
    A2 -->|"no"| W1
    C1["close"] --> C2{"stopping already, or ended?"}
    C2 -->|"yes"| C3["the same done promise"]
    C2 -->|"no"| C4["stopping. End stdin: a server should exit now"]
    C4 --> C5["after 2 s: SIGTERM to the group"]
    C5 --> C6["after 2 s more: SIGKILL to the group"]
    C4 --> C7["done settles at the close event, when the program is gone, with the exit code and signal"]
    C6 --> C7
    K1["kill"] --> K2["SIGKILL to the group at once, errors ignored, then done"]
    T1["stderrTail of lines"] --> T2["OK: stderrLines of the ring as UTF-8, the hidden texts of the session and lines"]
```

### The HTTP transport: requests at the same time

Over HTTP each request is one POST, and its answer is read only from the response to that POST, a JSON body or an SSE stream, and only when it carries that request's id. A line too large, data that is not JSON or an early end therefore belongs to that request without doubt, so requests are not queued: calls, pages and pings run at the same time, and one slow call holds back no other. Answers to other ids in a stream are dropped. In the 2025-11-25 era the `Mcp-Session-Id` is kept and sent; a 404 on it renews the session once, one renewal at a time. The deprecated HTTP+SSE transport, the GET stream and resumption with `Last-Event-ID` are not used.

### connectHttp

```mermaid
flowchart TD
    H1["connectHttp of url, headers default none, fetchImpl default fetch, signal, limitMs default 30000,<br/>maxMessageBytes default MAX_MESSAGE_BYTES, maxListBytes default MAX_LIST_BYTES, hidden default none"] --> H2{"the signal already aborted?"}
    H2 -->|"yes"| E1["REJECT: the connection to the MCP server was stopped. Nothing is sent"]
    H2 -->|"no"| H3["createHttpSession of url, headers, fetchImpl, limitMs, maxMessageBytes, maxListBytes and hidden"]
    H3 --> H4["a timer of limitMs and the signal each abort one inner controller, with their own reason"]
    H4 --> H5["negotiateHttp with the inner signal"]
    H5 -->|"the era and the server's info"| H6["OK: makeClient, with close of the session, and no stderrTail"]
    H5 -->|"throws"| H7["close the session: what waits ends, and DELETE when initialize gave a session"]
    H7 --> H8{"the inner controller aborted?"}
    H8 -->|"yes, the timer"| E2["REJECT: the MCP server did not answer within N seconds"]
    H8 -->|"yes, the signal"| E3["REJECT: the connection to the MCP server was stopped"]
    H8 -->|"no"| E4["REJECT: the error of negotiateHttp"]
    E2 --> H9["in every case: the timer cleared and the signal listener removed"]
    E3 --> H9
    E4 --> H9
    H6 --> H9
```

### negotiateHttp and initialize

Over HTTP the order is the specification's: `server/discover` first, and any HTTP error or JSON-RPC error to it means an older server. The body of an HTTP error is never read, so a 400 is not told apart from a 404.

```mermaid
flowchart TD
    N1["negotiateHttp of the session and the signal"] --> N2["request server/discover with _meta, in the 2026-07-28 form: MCP-Protocol-Version 2026-07-28 and Mcp-Method"]
    N2 --> N3{"a result?"}
    N3 -->|"yes"| N4["OK: the era MODERN_VERSION, the info its serverInfo"]
    N3 -->|"no"| N5{"an HTTP error, a redirect too, or a JSON-RPC error?"}
    N5 -->|"no: out of reach, cut off, too large, not JSON, the wait stopped"| E1["THROW: failure of server/discover"]
    N5 -->|"yes: 400 Mcp-Session-Id header is required, 404, 405, Method not found, Server not initialized"| I1["initialize of the signal"]
    I1 --> I2["post initialize: protocolVersion LEGACY_VERSION, capabilities empty, clientInfo. MCP-Protocol-Version LEGACY_VERSION, no session"]
    I2 --> I3{"a result?"}
    I3 -->|"no"| E2["THROW: failure of initialize"]
    I3 -->|"yes"| I4["versionOf the result, which throws without a version"]
    I4 --> I5{"an Mcp-Session-Id header that is empty or not visible ASCII, 0x21 to 0x7E?"}
    I5 -->|"yes"| E3["THROW: the MCP server sent a session id that is not visible ASCII"]
    I5 -->|"no"| I6["the era is the version answered, the session the header, or none"]
    I6 --> I7["note notifications/initialized within the signal, its answer not read"]
    I7 --> I8{"the signal aborted meanwhile?"}
    I8 -->|"yes"| E4["THROW: the signal's reason"]
    I8 -->|"no"| I9["OK: the era and the server's info"]
```

### createHttpSession: request, leave and settle

```mermaid
flowchart TD
    R1["request of method, params, signal, timeoutMs, call default false. queued is ignored"] --> R2{"closed?"}
    R2 -->|"yes"| R3["OK: ended, code and signal null, nothing sent"]
    R2 -->|"no"| R4{"the signal already aborted?"}
    R4 -->|"yes"| R5["OK: timedOut, nothing sent"]
    R4 -->|"no"| R6["entryOf: the next id, the message and its JSON. A throw of JSON.stringify rejects this request only"]
    R6 --> R7["in live. A timer of timeoutMs and a signal listener each call leave with timedOut"]
    R7 --> R8["exchange of the entry with its own stop signal"]
    R8 --> R9{"unanswered: tooLarge, notJson or cutOff?"}
    R9 -->|"yes"| L1["leave with the outcome"]
    R9 -->|"no"| S1["settle with the outcome"]
    L1 --> L2{"a call, the era not 2026-07-28, and still in live?"}
    L2 -->|"yes"| L3["cancel: closing a 2025-11-25 stream does not cancel the call, notifications/cancelled does"]
    L2 -->|"no: in the 2026-07-28 era closing the stream is the cancel"| S1
    L3 --> S1
    S1 --> S2{"still in live?"}
    S2 -->|"no: settled already, an outcome that came late"| S3["nothing"]
    S2 -->|"yes"| S4["out of live, the timer and listener removed, stop aborted so the POST and its stream close, the outcome resolved"]
```

### exchange and renew: one re-initialize at a time

```mermaid
flowchart TD
    X1["exchange of an entry and its signal"] --> X2["wait for a renewal under way, if there is one"]
    X2 --> X3["sent is the session now. post the entry"]
    X3 --> X4{"a session was sent, and the answer is HTTP 404?"}
    X4 -->|"no"| X5["OK: the outcome"]
    X4 -->|"yes"| X6["renew of sent"]
    X6 --> X7["post the entry once more with the session now. A second 404 is its httpError"]
    W1["renew of sent"] --> W2{"no renewal under way, and the session still the one sent?"}
    W2 -->|"yes"| W3["renewing: initialize within limitMs, then none again. A failure is ignored and the old session stays"]
    W2 -->|"no, one under way"| W4["join it: every request that met the same old session waits for the same renewal"]
    W2 -->|"no, the session changed since the request was sent"| W5["nothing: the request is only repeated"]
```

### post, fetchOnce and ownHeaders

```mermaid
flowchart TD
    P1["post of an entry and a signal"] --> P2{"the era 2026-07-28 and a tools/call?"}
    P2 -->|"yes"| P3["callHeaders of the params that are sent"]
    P3 -->|"a refusal"| P4["OK: rpcError -32602 with the refusal. Nothing is sent"]
    P2 -->|"no"| P5["fetchOnce: POST, ownHeaders and the call headers, the JSON of the message, the close signal and the signal"]
    P3 -->|"the headers"| P5
    P5 --> P6{"a response?"}
    P6 -->|"no"| P7["OK: unreachable, with the reason of fetchOnce when it has one"]
    P6 -->|"yes"| P8["its Mcp-Session-Id header kept on the entry, for initialize"]
    P8 --> P9{"a 2xx status?"}
    P9 -->|"yes"| P10["readAnswer for the entry's id"]
    P9 -->|"no: 3xx, 4xx or 5xx"| P11["httpError: the status and retryAfterOf Retry-After. The body is never read"]
    P10 --> P12["done: what was not read is closed"]
    P11 --> P12
    F1["fetchOnce of an init and signals"] --> F2["fetchImpl of url with headersFor, redirect manual so a 3xx comes back as it is, and the signals"]
    F2 -->|"throws: out of reach, a header that cannot be sent, headers throws, a stop"| F3["no response, so unreachable, with reachReason of the error, of src/kinds/engines/http.js. No text of the error is kept, as it may hold a header value"]
    F2 --> F4["the response, and done, which aborts its own controller"]
    O1["ownHeaders of a message"] --> O2["accept application/json and text/event-stream, content-type application/json"]
    O2 --> O3{"initialize?"}
    O3 -->|"yes"| O4["MCP-Protocol-Version LEGACY_VERSION, and no session"]
    O3 -->|"no"| O5["MCP-Protocol-Version the era, Mcp-Session-Id when there is one, Mcp-Method in the 2026-07-28 era for a message with a method"]
```

### headersFor and hide: the token

```mermaid
flowchart TD
    G1["headersFor of ksproxy's own headers"] --> G2["headers of the caller, asked again for every request: the token"]
    G2 --> G3["remember each value: the whole value, what follows its first space as it is and without the spaces at its ends,<br/>the token after Bearer, and each word of it, each of at least 8 characters"]
    G3 --> G4["then ksproxy's own headers set over them: they win, so the caller cannot change accept, the version or the session"]
    K1["hide of the message of a JSON-RPC error"] --> K2["hideSecrets of the message, the hidden texts and every remembered text, in one pass:<br/>every place any of them covers becomes [hidden], so no word of a token stays in clear"]
    K2 --> K3["a server that echoes the token in an error never puts it in an error text, a call's or a start's"]
```

`hide` replaced the remembered texts one after the other, the longest first. For a token with a space inside, such as `ab12 SECRETWORDLONG`, the long word went first, so the token was no longer found whole, and the short word `ab12` stayed in clear: the later hiding of `shownText` could not find the token either. `hideSecrets` covers every place that any of the texts covers, so the token is hidden whole, and a long word of it that stands alone is still hidden. Every JSON-RPC error of the server goes through `take`: at the start, in a call, and after a renewed session.

### callHeaders, headerText, headerMarks and learn

The 2026-07-28 era wants the tool name in `Mcp-Name` and each argument whose schema property has `x-mcp-header` in `Mcp-Param-NAME`, equal to the body. They are built from the params object that is sent, so they cannot differ from it, and a value a header cannot carry as it is stops the call before anything is sent.

```mermaid
flowchart TD
    C1["callHeaders of the params sent, the marks learned and the hidden texts"] --> C2["Mcp-Name: the tool name"]
    C2 --> C3["for each mark of that tool whose property is an own key of the arguments object: Mcp-Param-HEADER with its value"]
    C3 --> C4{"for each: a header name, and headerText of the value not null?"}
    C4 -->|"no header name"| C5["headerRefusal of WHAT, badName: the header name the server gave is not valid"]
    C4 -->|"headerText null"| C7["headerRefusal of WHAT: the value cannot go in a header as it is"]
    C4 -->|"yes, all"| C6["the headers"]
    T1["headerText of a value"] --> T2["a number or a boolean as String writes it, a text as it is, anything else none"]
    T2 --> T3{"a text of printable ASCII, 0x20 to 0x7E, at most 1000 characters, no space at either end, or empty?"}
    T3 -->|"yes"| T4["the text. The empty text passes"]
    T3 -->|"no: a control character, a letter outside ASCII, too long, null, an object"| T5["null"]
    M1["learn of the tools listTools gave"] --> M2["the marks of the last list are dropped"]
    M2 --> M3["headerMarks of each tool: the properties of its inputSchema, both objects, that have x-mcp-header"]
    M3 --> M4["header: the x-mcp-header text when it is 1 to 64 letters, digits, dashes or underscores, else null, so a call that gives that argument is refused"]
    M4 --> M5["kept by tool name when there is at least one"]
```

The refusal has two texts, with WHAT filled in: one for a header name of the server that is not valid, one for a value that cannot go in a header.

| WHAT | When |
|---|---|
| `the tool name` | the tool name cannot go in `Mcp-Name` |
| `the argument NAME` | the argument NAME, through `infoText`, so with the hidden texts hidden, cleaned and clipped to 64 characters |

| Refusal | When |
|---|---|
| `ksproxy cannot send this call: the MCP server wants WHAT in a header, but the header name it gives is not 1 to 64 letters, digits, _ or -` | the mark's header name is not valid |
| `ksproxy cannot send this call: the MCP server wants WHAT in a header, and its value is not printable ASCII of at most 1000 characters without a space at either end` | the value cannot go in a header as it is |

### readAnswer and bodyReader

```mermaid
flowchart TD
    A1["readAnswer of a 2xx response and the id"] --> A2{"a body?"}
    A2 -->|"no: 204"| A3["cutOff"]
    A2 -->|"yes"| A4{"content-type text/event-stream, in any letter case?"}
    A4 -->|"yes"| A5["eventReader"]
    A4 -->|"no: application/json, none, anything else"| A6["bodyReader"]
    A5 --> A7["read chunk by chunk, each one to the reader"]
    A6 --> A7
    A7 -->|"an outcome"| A8["that outcome. Nothing more is read"]
    A7 -->|"the end of the body"| A9["the reader's end"]
    A7 -->|"a read fails: the connection broke, or a stop"| A3
    B1["bodyReader: each chunk adds to the size"] --> B2{"over maxMessageBytes?"}
    B2 -->|"yes"| B3["tooLarge, at once"]
    B2 -->|"no"| B4["kept"]
    B4 -->|"the end"| B5{"only blanks?"}
    B5 -->|"yes: 202 and no body"| B6["cutOff"]
    B5 -->|"no"| B7["parsed, and cutOff when it is not the answer"]
```

### eventReader: an SSE stream

```mermaid
flowchart TD
    V1["eventReader of the id: lineReader with maxMessageBytes splits each chunk into lines"] --> V2{"an outcome already?"}
    V2 -->|"yes"| V3["the line is not read: what follows the answer in the same chunk"]
    V2 -->|"no"| V4["the line as UTF-8, without a CR at its end"]
    V4 --> V5{"empty: the end of an event?"}
    V5 -->|"yes"| V6["the data kept joined by newlines, then none kept"]
    V6 --> V7{"only blanks?"}
    V7 -->|"yes"| V8["nothing, a keep-alive"]
    V7 -->|"no"| V9["parsed: the answer, notJson, or read on"]
    V5 -->|"no"| V10{"a data line?"}
    V10 -->|"no: a comment, event, id or retry"| V11["ignored"]
    V10 -->|"yes"| V12["the event's size grows by the whole line, with data: and without the newline"]
    V12 --> V13{"over maxMessageBytes?"}
    V13 -->|"yes"| V14["tooLarge: data lines without an end cannot grow memory"]
    V13 -->|"no"| V15["kept: what follows data and its colon, less one space"]
    V1 -->|"a line over maxMessageBytes"| V16{"an outcome already?"}
    V16 -->|"no"| V14
    V16 -->|"yes"| V3
    V1 -->|"the stream ends without the answer"| V17["cutOff: an SSE stream closed before its answer, also when an event is still open: no empty line after its data"]
```

### parsed, take and answerServer

```mermaid
flowchart TD
    Q1["parsed of a text and the id"] --> Q2{"JSON.parse works?"}
    Q2 -->|"no"| Q3["notJson"]
    Q2 -->|"yes"| J1["take of the message, and the bytes of the text as received"]
    J1 --> J2{"an object?"}
    J2 -->|"no: 42, null, a batch"| J3["null: read on"]
    J2 -->|"yes"| J4{"a text method?"}
    J4 -->|"yes"| J5{"isId: a text or a number id?"}
    J5 -->|"yes"| J6["a request from the server: answerServer. Read on"]
    J5 -->|"no"| J3
    J4 -->|"no"| J7{"its id the request's?"}
    J7 -->|"no: an answer to another request, even one in flight"| J3
    J7 -->|"yes"| J8["answerOf the message and its bytes, the message of a JSON-RPC error through hide"]
    S1["answerServer of a request"] --> S2{"MAX_ANSWERS, 8, on their way already?"}
    S2 -->|"yes"| S3["dropped: a flood of requests cannot start a flood of POSTs"]
    S2 -->|"no"| S4["one more on its way: note of serverAnswer, ping an empty result, anything else -32601, within NOTE_LIMIT_MS"]
    S4 --> S5["when the note is done: one less on its way"]
```

### note, cancel, close and endSession

```mermaid
flowchart TD
    N1["note of a message and signals"] --> N2["fetchOnce: POST with ownHeaders, the message's JSON, the close signal and the signals"]
    N2 --> N3["whatever comes back, a status or a failure, is not read: done"]
    N4["cancel of an id"] --> N5["note of notifications/cancelled with requestId and the reason, within NOTE_LIMIT_MS, 2 seconds"]
    C1["close"] --> C2{"closed already?"}
    C2 -->|"yes"| C3["the same promise"]
    C2 -->|"no"| C4["ended, code and signal null. Every request in live settles with ended"]
    C4 --> C5["the close controller aborts every POST and note on its way"]
    C5 --> C6["watchEnd tells each onEnd callback"]
    C6 --> C7["endSession"]
    C7 --> C8{"a session?"}
    C8 -->|"no: the 2026-07-28 era, or a server without sessions"| C9["nothing sent"]
    C8 -->|"yes"| C10["DELETE with MCP-Protocol-Version and Mcp-Session-Id, within NOTE_LIMIT_MS. Any status, 405 too, or a failure is fine"]
    C9 --> C11["the promise settles with the end"]
    C10 --> C11
```

## src/kinds/mcp/index.js

The `mcp` kind: an MCP server that `ksproxy start` runs (`command`, over stdio) or reaches (`url`, over HTTP) with the credential it holds, and whose allowed tools the agent calls. It is brokered and has no `flag` (the owner's rule: no new flag): its names are `mcp` for the key, the label and the word, `MCP server` for the noun. `open` starts the server, lists its tools and keeps the live client in the opened entry (`extras.live`); `perform`, `probe`, `downMessage`, `close` and the `doctor` hook reach it there. Its tool `mcp_call { target, tool, arguments }` has `listed: false`: `toolDefinitions` never lists it, the agent sees each allowed tool as `TARGET__TOOL` from `mcp-tools.json` instead, and it still answers when called; a call of `TARGET__TOOL` is routed to it (`callDirect` in the `src/tools.js` section). `listFields` gives `list_targets` the exported tools of a target under the same names. The rules are in `src/kinds/mcp/rules.js`, the pinned-version check in `src/kinds/mcp/pin.js`, what is exported in `src/kinds/mcp/export.js` and the answer of a call in `src/kinds/mcp/answer.js`.

`limits` holds the time limits and the size limits (`startMs` 120000 for a local start and its tools, `connectMs` 30000 for a remote one, `probeMs` 10000, `pingEveryMs` 300000, `maxMessageBytes` 16 MiB for one message, `maxListBytes` 16 MiB, `MAX_LIST_BYTES` of the engine, for all the pages of `tools/list`); `connectors` holds how a target reaches its server, `stdio` (`connectStdio` of the engine) and `http`. Tests may change both. `connectors.http` is `connectHttp` of the engine. Both get `hiddenOf` the target as `hidden`, so the engine hides each secret in a server text before it clips it. The server's stderr never reaches the audit log: its last lines go to the terminal through `ctx.say`, each secret of the target hidden first (`sayTail`, `tailLines`).

The sample of `ksproxy init` runs `uvx mcp-atlassian@0.24.8` with `JIRA_URL` `https://jira.example.com`, a reserved name, so a user who starts the sample unchanged with a token set sends it to no real site.

### validate and checkCommand

```mermaid
flowchart TD
    V1["validate of an entry"] --> V2["checkKeys: name, description, allow, review, command, env, url, login, tokenEnv, userEnv, arguments, timeoutSeconds"]
    V2 --> V3{"review given?"}
    V3 -->|"yes"| E1["ERROR: review is not supported"]
    V3 -->|"no"| V4{"exactly one of command and url?"}
    V4 -->|"no"| E2["ERROR: give exactly one of command and url"]
    V4 -->|"yes"| V5["allow: checkMcpAllow. arguments: checkPinned. timeoutSeconds: 1 to 600, default 60"]
    V5 --> V6{"command?"}
    V6 -->|"yes, with login, tokenEnv or userEnv"| E3["ERROR: NAME is only for a remote MCP server"]
    V6 -->|"yes"| C1["checkCommand: 1 to 50 words, each at most 1024 bytes, no control characters"]
    C1 -->|"no"| E4["ERROR: command must be a list of 1 to 50 words"]
    C1 -->|"yes"| C2["the program, word 0: checkProgram of the command kind, then pinProblem of the words"]
    C2 -->|"a problem"| E5["ERROR: command and the problem, which says how to pin"]
    C2 -->|"none"| N1["checkServerEnv, next diagram"]
    V6 -->|"no, url, with env"| E6["ERROR: env is only for a local MCP server"]
    V6 -->|"no, url"| U1["checkUrl and checkLogin, the diagram after next"]
```

### checkServerEnv

```mermaid
flowchart TD
    N1["checkServerEnv of env"] --> N2{"absent?"}
    N2 -->|"yes"| N3["OK: no variable"]
    N2 -->|"no"| N4{"an object of at most 50 variables?"}
    N4 -->|"no"| E1["ERROR: env must be an object of at most 50 variables"]
    N4 -->|"yes"| N5{"each name: 1 to 128 characters, letters, digits and _, not a digit first?"}
    N5 -->|"no"| E2["ERROR: env NAME must be the name of an environment variable"]
    N5 -->|"yes"| N6{"the name starts with LD_ or DYLD_?"}
    N6 -->|"yes"| E3["ERROR: env NAME changes how programs are loaded"]
    N6 -->|"no"| N7{"the value a text?"}
    N7 -->|"yes"| N8{"at most 4096 bytes, no control character?"}
    N8 -->|"no"| E4["ERROR: env NAME a text value is at most 4096 bytes"]
    N8 -->|"yes"| N9["kept as written: a URL, a user name, a proxy or certificate setting"]
    N7 -->|"no"| N10{"an object whose only key is fromEnv?"}
    N10 -->|"no"| E5["ERROR: env NAME must be a text or a fromEnv object"]
    N10 -->|"yes"| N11["checkSecretVariable of its name: start reads it as a secret"]
```

| Error | When |
|---|---|
| `review: is not supported for mcp targets in this version` | `review` is given |
| `give exactly one of command (a local MCP server) and url (a remote one)` | both or neither |
| `command: must be a list of 1 to 50 words, ...` | not a list, empty, too long, a word too long or with a control character |
| `command[0]: program: must be an absolute path, ...` | the program as the command kind refuses it |
| `command: ...` | the text of `pinProblem` |
| `login: is only for a remote MCP server (url)`, and the same for `tokenEnv` and `userEnv` | with `command` |
| `env: must be an object of at most 50 variables, each a text or {"fromEnv": NAME}` | not an object, or too many |
| `env["N"]: must be the name of an environment variable: letters, digits and "_", not starting with a digit` | a name that is not 1 to 128 characters of that form |
| `env["N"]: N changes how programs are loaded; name another variable` | `LD_` or `DYLD_` first |
| `env["N"]: a text value is at most 4096 bytes, without control characters` | a text value too long or with a control character |
| `env["N"]: must be a text or {"fromEnv": NAME}` | a value that is not a text and not an object whose only key is `fromEnv` |
| `env: is only for a local MCP server (command)` | with `url` |

### checkUrl and checkLogin

```mermaid
flowchart TD
    U1["checkUrl of the value"] --> U2{"new URL of it works?"}
    U2 -->|"no"| E1["ERROR: url: must be a URL"]
    U2 -->|"yes"| U3{"the scheme is http or https, for any host?"}
    U3 -->|"no"| E2["ERROR: url: must use http or https"]
    U3 -->|"yes"| U4{"a user name, a password or a fragment?"}
    U4 -->|"yes"| E3["ERROR: url: must not contain a user name, a password or a fragment"]
    U4 -->|"no"| U5["OK: the href. A query stays, for example tools=all, unlike the generic service URL check"]
    L1["checkLogin"] --> L2{"login none, token or basic, none when absent?"}
    L2 -->|"no"| E4["ERROR: login: must be none, token or basic"]
    L2 -->|"yes"| L3["tokenEnv and userEnv through checkSecretVariable when given, else null"]
    L3 --> L4{"token or basic without tokenEnv?"}
    L4 -->|"yes"| E5["ERROR: login LOGIN needs tokenEnv"]
    L4 -->|"no"| L5{"none with tokenEnv?"}
    L5 -->|"yes"| E6["ERROR: tokenEnv needs login token or basic"]
    L5 -->|"no"| L6{"userEnv given exactly when login is basic?"}
    L6 -->|"no"| E7["ERROR: userEnv goes with login basic, and login basic needs it"]
    L6 -->|"yes"| L7["OK: login, tokenEnv, userEnv"]
    A1["engineAuth of a target"] --> A2["token: bearerEnv tokenEnv. basic: basicUserEnv userEnv and basicPasswordEnv tokenEnv. none: null"]
```

### The names, the secrets and the warnings

```mermaid
flowchart TD
    H1["hint"] --> H2["serverText: commandText of the command, the base name of the program then its words, clipped to 80, or the host of the url"]
    H2 --> H3["then a dash and the description when there is one"]
    O1["openingMessage"] --> O2{"url?"}
    O2 -->|"yes"| O3["its origin and path, never the query, then loginText: no login, token from TOKENENV, basic auth from USERENV and TOKENENV"]
    O2 -->|"no"| O4["commandText clipped to 120, then N variables"]
    S1["secrets"] --> S2{"url?"}
    S2 -->|"yes"| S3["authSecrets of engineAuth: the user of basic auth also in users, so it gets no short secret warning"]
    S2 -->|"no"| S4["env: each name of a fromEnv value of env, once. files: none"]
    F1["hiddenForms of the target and its secrets"] --> F2["url: encodedForms of engineAuth, the base64 credential of basic auth, and jsonBodyForms of the secret values and of that credential, as the http engine gives them"]
    F1 --> F5["command: trimmedForms of each secret value, from the http engine: the value without spaces, tabs or line ends at its two ends,<br/>where that is not empty and not the value, as a server that trims it shows it"]
    F5 --> F3["then jsonBodyForms of the secret values and of those forms: each as JSON writes it inside a string, with a slash escaped and with the signs less-than, greater-than and ampersand escaped, where that differs from every value"]
    F2 --> F4["the core hides these with the values. hiddenOf: the values and these forms, for what the kind hides itself"]
    F3 --> F4
```

### ruleWarnings, urlWarnings and commandWarnings

```mermaid
flowchart TD
    W1["ruleWarnings of the target, for start and check"] --> W2["regexWarnings of the rules"]
    W1 --> W6{"a remote target?"}
    W6 -->|"yes"| W7["urlWarnings: each query name of the url that holds key, token, secret, password, passwd, auth or sig, in any letter case,<br/>then plainHttpWarnings of the url at the field url, in the src/checks.js section"]
    W6 -->|"no"| W3{"a text value of env whose name holds TOKEN, PASSWORD, PASSWD, SECRET or KEY anywhere in it, in any letter case?"}
    W3 -->|"yes"| W4["one warning for each such variable, the plain text warning of the table"]
    W6 -->|"no"| W8["commandWarnings, one for each word at most"]
    W8 --> W9{"the word holds a URL with a user and a password: a scheme, then :// and USER:PASSWORD@?"}
    W9 -->|"yes"| W10["the user and password warning of the table"]
    W9 -->|"no"| W11{"an option, a dash first, whose name before any = holds token, password, passwd, secret, apikey,<br/>api-key or api_key, in any letter case: --token, --api-key=VALUE, --jira-token?"}
    W11 -->|"yes"| W12["the option warning of the table"]
    W11 -->|"no"| W14{"the word, or an option's value after its =, a header NAME: VALUE whose name holds<br/>auth, token, secret, key, password or passwd, in any letter case?"}
    W14 -->|"yes"| W15["the header warning of the table"]
    W14 -->|"no"| W16{"a setting NAME=VALUE, with a value, whose name holds one of the five words of env?"}
    W16 -->|"yes"| W17["the setting warning of the table: docker run -e NAME=VALUE"]
    W15 --> W13
    W17 --> W13
    W7 --> W13["each warning names the field and the index, never a name or a value: neither field is hidden,<br/>as the url and the command go whole to session.json, and the command and the url's origin and path to the OPENING line"]
    W10 --> W13
    W12 --> W13
```

| Warning | When |
|---|---|
| `env.NAME: holds a plain text, but its name looks like a secret; write {"fromEnv": NAME} so that start holds it and hides it` | a local target, a text value, a name that holds one of the five words |
| `url.query[N]: its name looks like a secret; the url is written whole to session.json, so give the secret through login "token" or "basic" with tokenEnv, which start holds and hides` | a remote target whose query name N, from 0, holds one of the seven words. A remote target has no `env`, so the advice is its login |
| `command[N]: holds a URL with a user name and a password; the command is written whole to session.json and shown on the OPENING line, so put the secret in env with {"fromEnv": NAME}` | a local target whose word N holds such a URL |
| `command[N]: looks like an option that gives a secret; the command is written whole to session.json and shown on the OPENING line, so put the secret in env with {"fromEnv": NAME}` | a local target whose word N is such an option, with or without `=VALUE` |
| `command[N]: looks like a header that gives a secret; the command is written whole to session.json and shown on the OPENING line, so put the secret in env with {"fromEnv": NAME}` | a local target whose word N, or the value of the option after its `=`, is a header line whose name holds a secret word (`Authorization: Bearer ...`, `X-Api-Key: ...`) |
| `command[N]: sets a variable whose name looks like a secret; the command is written whole to session.json and shown on the OPENING line, so put the secret in env with {"fromEnv": NAME}` | a local target whose word N, or the value of the option after its `=`, is `NAME=VALUE` with a value and a name that holds one of the five words (`-e GH_TOKEN=...`; `-e GH_TOKEN` alone passes the variable on and is fine) |
| `url: plain http: any credential, every request and every answer travel without TLS, and anyone on the way to HOST can read them; use https when the server has it` | a remote target whose url is http and whose host is not localhost, 127.0.0.1 or the IPv6 loopback |
| `allow[N].arguments.NAME: this pattern can be very slow on some inputs` | a regex value of a rule that `ruleWarning` finds slow |

### open, openLocal and serverEnv

```mermaid
flowchart TD
    P1["open of the target and ctx"] --> P2["hiddenOf the target and ctx.secrets"]
    P2 --> P3{"url?"}
    P3 -->|"yes"| R1["openRemote, next diagram"]
    P3 -->|"no"| L1["openLocal: resolveProgram of the program, on the PATH of start"]
    P1 -->|"anything throws"| E0["OK false: the failed text of the table. Never a rejection"]
    L1 -->|"an error"| E1["OK false: program NAME was not found on PATH, or is not an executable file, or is inside ksproxy's own folders"]
    L1 --> L2["mkdtemp of mcp- in workRoot of the command engine, the run folder of the state folder, mode 0700"]
    L2 -->|"fails"| E2["OK false: could not make the private folder of the MCP server"]
    L2 --> L3["serverEnv: minimalEnv without the own variables: PATH, HOME, LANG, LC_ALL, TMPDIR"]
    L3 --> L4["then XDG_CACHE_HOME, UV_CACHE_DIR and npm_config_cache when start has them"]
    L4 --> L5["then env of the target, each fromEnv value from the secrets. No other variable of start"]
    L5 --> L6["connectors.stdio: the resolved program and the words, that env, the folder as cwd,<br/>ctx.signal, limitMs startMs, maxMessageBytes, maxListBytes, hidden"]
    L6 -->|"rejects"| L7["the folder removed, then failure with the stderrTail the error carries, local"]
    L6 -->|"a client"| L8["finishOpen with the deadline startMs after the start"]
```

### openRemote and failure

```mermaid
flowchart TD
    R1["openRemote"] --> R2["authProblem of engineAuth and the secrets"]
    R2 -->|"a problem"| E1["OK false: VAR holds a character that is not allowed"]
    R2 -->|"none"| R3["connectors.http, connectHttp of the engine: url, headers, a function that gives authHeader,<br/>Bearer token or Basic base64 of user and token, ctx.signal, limitMs connectMs, maxMessageBytes, maxListBytes, hidden"]
    R3 -->|"rejects"| R4["failure, not local, no stderr"]
    R3 -->|"a client"| R5["finishOpen with the deadline connectMs after the start, no folder"]
    F1["failure of the error"] --> F2{"ctx.signal aborted: a stop was asked?"}
    F2 -->|"yes"| F3["OK false: the start of the MCP server was stopped. Nothing is said"]
    F2 -->|"no"| F4["say: the MCP server failed: the message, every secret hidden"]
    F4 --> F5["sayTail: the last 20 lines of stderr through tailLines, each said as stderr: LINE"]
    F5 --> F6{"local?"}
    F6 -->|"yes"| F7["OK false, the failed text of the table, fixed, for the SKIPPED line and the log"]
    F6 -->|"no"| F8["OK false: the unreached text of the table"]
```

| Text | Used when |
|---|---|
| `the MCP server failed; its last lines are in the start terminal` | a local start fails, or anything throws in `open` |
| `the MCP server could not be reached; the reason is in the start terminal` | a remote start fails |
| `the start of the MCP server was stopped` | a stop was asked meanwhile |

### finishOpen, onEnd and tailLines

```mermaid
flowchart TD
    O1["finishOpen of the target and the client"] --> O2["listTools with ctx.signal or a timer of what is left of the deadline"]
    O2 -->|"throws"| O3["closeQuietly the client, remove the folder, failure with stderrTail of the client"]
    O2 -->|"tools and capped"| O4["indexTools, then exportTools with hiddenOf: the exported tools and the notes"]
    O4 --> O5["capped: the first note is the capped text of the table"]
    O5 --> O6["live: the client, the folder, say, the hidden texts, the listed tools by name, how many, the exported tools,<br/>toolNames, ended null, closing false, the time of the last ping and its state up"]
    O6 --> O7["onEnd of the client: ended is the exit. Unless closing: say END TEXT, the target is down, then sayTail"]
    O7 --> O8["say: N tools listed, M exported. The UP line of the core has no text"]
    O8 --> O9["OK true: extras live, notes as WARN lines, which go to the log too: they hold only names the rules hold"]
    T1["tailLines of lines and the hidden texts, for the owner's terminal only, never for the agent"] --> T2["each line: hideSecrets again"]
    T2 --> T5["each line clipped to 500 characters"]
    D1["stderrTail of the engine, src/kinds/engines/mcp-client.js"] --> D2["the lines given: stderrLines already hid every secret in the whole text and dropped a cut one at its ends"]
```

| Note or line | When |
|---|---|
| `the MCP server lists more than 2000 tools; only the first 2000 were read` | the first note, when `listTools` was capped |
| `the MCP server failed: the list of tools of the MCP server takes more than N bytes over all its pages` | said when the pages of `tools/list` pass `maxListBytes`; the target is skipped |
| `N tools listed, M exported` | said at the end of a good open |
| `END TEXT; the target is down` | said when the server ends, unless `close` was asked |

### close, record and sessionFiles

```mermaid
flowchart TD
    C1["close of the opened entry, bounded by closeMs 10000, closeLimit mcpCloseMs"] --> C2["closing true, so the end of the server says nothing"]
    C2 --> C3["closeQuietly: close of the client. A failure is ignored"]
    C3 --> C5["a local server: stdin closed, SIGTERM after 2 s, SIGKILL after 2 more"]
    C3 --> C6["a remote one: every request ended, and DELETE of the session when there is one, within 2 seconds"]
    C5 --> C4["removeFolder: the private folder removed, none for a remote server. A failure is ignored: the reapStale of the command kind removes the run folder at the next start"]
    C6 --> C4
    R1["record"] --> R2["kind, name, description, allow, then command, or url, login, tokenEnv and userEnv,<br/>arguments, timeoutSeconds, tools, state up. No value of a secret"]
    R2 --> R3["tools is toolNames of the live object itself, the list sessionFiles may still shorten before session.json and AGENT.md are written"]
    F1["sessionFiles of the opened entries of the kind"] --> F2{"none?"}
    F2 -->|"yes"| F3["no file: a session without an mcp target gets no mcp-tools.json"]
    F2 -->|"no"| F4["toolsFileText with process.pid and processStartTime of it, the start time session.json holds"]
    F4 --> F5["for each target that lost tools to the budget: its toolNames shortened in place,<br/>and its say: N more tools are not exported, the tools of a session take at most 1 MiB"]
    F5 --> F6["OK: mcp-tools.json"]
```

### perform

```mermaid
flowchart TD
    P1["perform of the recorded target, the decision and ctx with the opened entry"] --> P2["readCall of ctx.input again: decide allowed it"]
    P2 --> P3{"the tool among the tools the server listed at open?"}
    P3 -->|"no"| E1["exit 1, stderr: the first text of the table"]
    P3 -->|"listed twice"| E2["exit 1, stderr: the second text of the table"]
    P3 -->|"yes"| P4["the pinned arguments of the target that the schema declares, all when it has no top-level properties,<br/>added over the call's arguments"]
    P4 --> P5{"the schema has top-level properties and an argument is not one of them?"}
    P5 -->|"yes"| E3["exit 1, stderr: the third text of the table"]
    P5 -->|"no"| P9{"a pinned argument left out, as the tool does not declare it?"}
    P9 -->|"yes"| P10{"allowingRule of the rules, the tool and the arguments that are sent: a rule?"}
    P10 -->|"no: decide matched a rule only through a pinned value that is not sent"| E4["exit 1, stderr: the fourth text of the table"]
    P10 -->|"yes"| P6
    P9 -->|"no: the arguments decide matched"| P6["the time limit: the smaller of the call's and timeoutSeconds of the target"]
    P6 --> P7["callTool of the live client with that limit, ctx.maxBytes and ctx.signal"]
    P7 --> P8["OK: answerOf the outcome, with maxBytes, the limit in seconds and the hidden texts of live"]
```

| Exit 1, stderr | When |
|---|---|
| `the MCP server did not list the tool T when the target opened; the call was not sent` | the tool is not among those listed at open |
| `the MCP server lists the tool T more than once; the call was not sent` | the server listed the tool twice |
| `the tool T declares no argument "NAME"; the call was not sent` | an argument the schema does not declare. NAME is JSON-quoted and clipped to 64 characters before the quotes are added |
| `no rule allows T without the pinned arguments it does not declare (NAMES), which ksproxy does not send; the call was not sent` | with `"arguments": {"project": "SANDBOX"}` and only the rule `{"tool": "delete_issue", "arguments": {"project": "SANDBOX"}}`, a `delete_issue` that does not declare `project`. NAMES are the pinned arguments left out, joined by commas. The warning at start, `allow[N]: the tool T declares no argument NAME`, says so before any call |

### probe, downMessage, doctor, decide and checkInput

```mermaid
flowchart TD
    Q1["probe with the opened entry"] --> Q2{"the server ended?"}
    Q2 -->|"yes"| Q3["down"]
    Q2 -->|"no"| Q4{"local?"}
    Q4 -->|"yes"| Q5["up: free, on every tick"]
    Q4 -->|"no"| Q6{"pinged less than pingEveryMs ago?"}
    Q6 -->|"yes"| Q7["the state of that ping"]
    Q6 -->|"no"| Q8["ping with a limit of probeMs: an answer, or a 429 the transport counts as one, is up, else down"]
    D1["downMessage"] --> D2["the end text when the server ended, else: the MCP server did not answer a ping"]
    D1 --> D3["backMessage: the MCP server answers again"]
    K1["doctor of the opened entry"] --> K2["OK: N tools listed, M exported. A local server adds:<br/>the credential is checked only by a call. Doctor never calls a tool"]
    X1["decide"] --> X2["decideCall of src/kinds/mcp/rules.js, on the recorded or the inventory target"]
    I1["checkInput of the words after the name"] --> I2["the first word is the tool. The rest, joined by spaces, as JSON for arguments, or the text when it is not JSON, which decide refuses"]
```

### mcp_call: auditedDetail, detailText and the agent notes

```mermaid
flowchart TD
    T1["the tool mcp_call: target, tool, arguments, timeout_seconds. detailShape object, detailKey request, listed false"] --> T2["auditedDetail of the call"]
    T2 --> T3["tool clipped to 128, or null. arguments: at most 50, each name clipped to 64, each value through auditedValue, or null"]
    T3 --> T4["auditedValue: a text clipped to 500, anything else as sortedJson clipped to 500"]
    T1 --> T5["detailText of what the audit recorded: the tool and its arguments as sorted JSON clipped to 2000 characters, the tool alone without any, else invalid"]
    A1["agentSection through agentLines"] --> A2["the heading with the description, then the tools in the tool list as TARGET__TOOL, or none"]
    A2 --> A3["the allowed tools from describeRules, the pinned argument names to leave out"]
    A3 --> A4["that a rule on a query argument does not limit what the query reads, that answers are text, the time limit"]
    A1 --> A5["toolBullet: TARGET__TOOL, and mcp_call reaches the same tools"]
    F1["listFields of the recorded target, for list_targets"] --> F2["tools: each text of its tools, none when it has no list, as TARGET__TOOL, the names of the tool list and of AGENT.md"]
```

## src/kinds/mcp/rules.js

The rules of an `mcp` target and its pinned arguments. A rule is a tool name, which allows that tool with any arguments, or `{ "tool": NAME, "arguments": { NAME: VALUE } }`, which also requires each named top-level argument to be present and to match. Arguments a rule does not name are free. The generic rule checks are not used: they refuse `regex(` inside a rule. `TOOL_NAME` is the form of a tool name (letters, digits and `_ . -`, 1 to 128 characters), `MAX_ARGUMENT_BYTES` the most JSON a call's arguments may take (192 KiB). `ruleTool` and `ruleArguments` give the tool and the named arguments of a rule of either form.

### checkMcpAllow, checkRule, checkNamed and checkPinned

```mermaid
flowchart TD
    A1["checkMcpAllow of the entry"] --> A2{"allow absent?"}
    A2 -->|"yes"| A3["OK: an empty list, which the core warns about"]
    A2 -->|"no"| A4{"any?"}
    A4 -->|"yes"| E1["ERROR: allow any is not supported, the table gives the text"]
    A4 -->|"no"| A5{"a list?"}
    A5 -->|"no"| E2["ERROR: allow must be a list of rules"]
    A5 -->|"yes"| R1["checkRule of each"]
    R1 --> R2{"a text?"}
    R2 -->|"yes"| R3{"TOOL_NAME?"}
    R3 -->|"no"| E3["ERROR: allow[N] must be a tool name, or an object"]
    R3 -->|"yes"| R4["kept as written"]
    R2 -->|"an object"| R5["checkKeys: tool and arguments only. tool: TOOL_NAME, else the tool ERROR of the table"]
    R5 --> R6["arguments through checkNamed with checkRuleValue: tool and arguments, an empty object when absent"]
    R2 -->|"anything else"| E3
    N1["checkNamed"] --> N2{"an object of at most 50 names?"}
    N2 -->|"no"| E4["ERROR: arguments: must be an object of at most 50 arguments"]
    N2 -->|"yes"| N3["checkArgumentName of each: __proto__, constructor and prototype are refused,<br/>then letters, digits and _ . -, at most 64, not . or - first"]
    N3 --> N4["each value checked. Object.fromEntries makes the copy, so no key can set a prototype"]
    P1["checkPinned of arguments"] --> P2["absent: none. Else checkNamed: each value a text of at most 1000 characters, a number or a boolean"]
```

| Error | When |
|---|---|
| `allow: "any" is not supported for mcp targets; list the tools` | `allow` is `any` |
| `allow: must be a list of rules: a tool name, or {"tool": NAME, "arguments": {...}}` | `allow` is not a list |
| `allow[N]: must be a tool name of letters, digits and _ . - (at most 128 characters), or {"tool": NAME, "arguments": {...}}` | a rule that is a text but not a tool name, or neither a text nor an object |
| `allow[N]: tool: must be a tool name of letters, digits and _ . - (at most 128 characters)` | the `tool` of an object rule is not a tool name |

### checkRuleValue

```mermaid
flowchart TD
    V1["checkRuleValue"] --> V2{"a number or a boolean?"}
    V2 -->|"yes"| V3["OK: equal values match"]
    V2 -->|"no"| V4{"a text of at most 1000 characters?"}
    V4 -->|"no"| E1["ERROR: must be a string of at most 1000 characters, a number, true or false"]
    V4 -->|"yes"| V5{"trimmed, it starts with regex open?"}
    V5 -->|"no"| V6["OK: the star is present with any value, backslash star is the text star, anything else is equal text"]
    V5 -->|"yes"| V7{"a whole regex rule: it ends with the closing parenthesis?"}
    V7 -->|"no"| E2["ERROR: regex must be the whole value"]
    V7 -->|"yes"| V8{"the pattern empty?"}
    V8 -->|"yes"| E3["ERROR: the regex pattern is empty"]
    V8 -->|"no"| V9{"it compiles alone and wrapped in a group from start to end?"}
    V9 -->|"no"| E4["ERROR: the regex does not compile: the message"]
    V9 -->|"yes"| V10["OK"]
```

### readCall and decideCall

```mermaid
flowchart TD
    C1["readCall of the input"] --> C2{"an object?"}
    C2 -->|"no"| E1["REFUSE: the call must be an object with tool and arguments, invalid call"]
    C2 -->|"yes"| C3{"a field other than tool and arguments?"}
    C3 -->|"yes"| E2["REFUSE: the call has the unknown field F, invalid call"]
    C3 -->|"no"| C4{"tool a TOOL_NAME?"}
    C4 -->|"no"| E3["REFUSE: tool must be the name of a tool, invalid tool name"]
    C4 -->|"yes"| C5{"arguments absent or null, an empty object then, or an object?"}
    C5 -->|"no"| E4["REFUSE: arguments must be a JSON object, invalid arguments"]
    C5 -->|"yes"| C9{"nested more than MAX_JSON_DEPTH, 64 levels, by tooDeep, a cycle too?"}
    C9 -->|"yes"| E7["REFUSE: the arguments are nested more than 64 levels deep, arguments too deep"]
    C9 -->|"no"| C6{"JSON.stringify works, a BigInt does not?"}
    C6 -->|"no"| E5["REFUSE: the arguments cannot be written as JSON, invalid arguments"]
    C6 -->|"yes"| C7{"at most MAX_ARGUMENT_BYTES?"}
    C7 -->|"no"| E6["REFUSE: the arguments are larger than 196608 bytes of JSON, arguments too large"]
    C7 -->|"yes"| C8["OK: tool and arguments"]
    D1["decideCall of the target and the input"] --> D2["readCall, its refusal as it is"]
    D2 --> D3{"a pinned argument given with another value?"}
    D3 -->|"yes"| E7["REFUSE: the argument N is fixed to V for this target, leave it out, fixed argument differs"]
    D3 -->|"no"| D4{"allow empty?"}
    D4 -->|"yes"| E8["REFUSE: the allowlist for this target is empty, so every call is refused, allowlist is empty"]
    D4 -->|"no"| D5["allowingRule: the first rule that matches, the pinned arguments added over the call's"]
    D5 -->|"one"| D6["ALLOW: rule is describeRule of it"]
    D5 -->|"none"| E9["REFUSE: no rule allows T, with these arguments when a rule names T, then Allowed: describeRules, not on allowlist"]
```

The two texts the diagram shortens:

| Reason | When |
|---|---|
| `the call has the unknown field "F"; give tool and arguments` | F is JSON-quoted, after it is clipped to 64 characters |
| `tool must be the name of a tool of this MCP server: letters, digits and _ . -` | `tool` is not a text of that form |

### allowingRule, matches, matchValue, sortedJson, describeRule and regexWarnings

```mermaid
flowchart TD
    G1["allowingRule of allow, the tool and the arguments"] --> G2["the first rule that matches, or none. decideCall asks it with the pinned arguments added,<br/>perform of src/kinds/mcp/index.js asks it again with the arguments that are sent"]
    M1["matches of a rule, the tool and the arguments"] --> M2{"ruleTool is the tool?"}
    M2 -->|"no"| M3["no"]
    M2 -->|"yes"| M4["every named argument through matchValue, present only as an own key: a prototype is never read"]
    V1["matchValue of present, actual, expected"] --> V2{"expected the star?"}
    V2 -->|"yes"| V3["present"]
    V2 -->|"no"| V4{"present?"}
    V4 -->|"no"| V5["no"]
    V4 -->|"yes"| V6{"expected backslash star?"}
    V6 -->|"yes"| V7["actual is the text star"]
    V6 -->|"no"| V8{"a regex rule?"}
    V8 -->|"yes"| V9["matchRuleDetail of src/allowlist.js on one text: a text as it is, else sortedJson.<br/>The whole text, at most 1000 characters, 100 ms, a slow match does not match"]
    V8 -->|"no"| V10["actual equals expected, the same type"]
    S1["sortedJson of a value and max"] --> S2["compact JSON, the keys of each object sorted, written until it passes max characters, then cut:<br/>no recursion past that, however deep the value"]
    R1["describeRule"] --> R2["the tool, then its named arguments as compact JSON. describeRules: joined by semicolons, clipped to 1000, or nothing (empty allowlist) for an empty list"]
    W1["regexWarnings of allow"] --> W2["for each regex value that ruleWarning finds slow: the allow[N].arguments.NAME warning, with the text of ruleWarning"]
```

### Short reasons in the log

| Short | Reason |
|---|---|
| `invalid call` | the call is not an object, or it has a field other than `tool` and `arguments` |
| `invalid tool name` | `tool` is not a tool name |
| `invalid arguments` | `arguments` is not an object, or cannot be written as JSON |
| `arguments too deep` | the arguments are nested more than 64 levels deep, checked by `tooDeep` before `JSON.stringify` |
| `arguments too large` | the arguments are larger than 196608 bytes of JSON |
| `fixed argument differs` | a pinned argument given with another value |
| `allowlist is empty` | the target has no rule |
| `not on allowlist` | no rule allows the tool with these arguments |

## src/kinds/mcp/pin.js

The pinned-version check of a local server's command, `pinProblem(argv)`: `null` when the command may run, else why not and how to pin it. `argv[0]` is compared by its base name in lower case, since a disk that ignores case runs `npx` for `NPX`. A runner that downloads a package at every start must name an exact version; each runner reads its options from a table, and an option the table does not hold is refused (failing closed), so nothing unpinned slips in through an option ksproxy cannot read. `nerdctl` and `finch` are read as `docker`, and `go run` needs an exact module version. `npm`, `pnpm`, `pnpx`, `yarn`, `bun`, `uv`, `deno`, `dnx`, `pixi`, `mise` and `corepack` are refused whatever their words, and so are `python -m pipx` and `python -m uv`: each can download and run a package in a way the check cannot read (a subcommand after an option's value, an abbreviation such as `npm exe`, `create` and `init`, a script's own list of packages, a missing import fetched when it runs). Any other program is the owner's own and is not checked. A package's own dependencies are not pinned by any of these (`uvx --exclude-newer DATE` fixes them to a date). `pinnedNpm` tests `name@1.2.3` or `@scope/name@1.2.3` (an exact version, with a pre-release or build part); `pinnedPython` tests `name==VERSION` or `name@VERSION`, extras allowed, never a wildcard, `latest`, a range, or a git, URL or path spec. A VERSION is one or more numbers joined by dots (`1`, `1.2`, `1.2.3`), then at most one of `aN`, `bN` or `rcN`, then at most `.postN`, then at most `.devN`. An image tag is at most 128 characters of letters, digits, `_`, `.` and `-`, not starting with `.` or `-`.

| Runner | Options with a value | Options without | Refused | Must be pinned |
|---|---|---|---|---|
| `npx` | `-p`, `--package` | `-y`, `--yes`, `--no`, `-q`, `--quiet` | `-c`, `--call` | each `-p` value; else the package word |
| `bunx` | `-p`, `--package` | `--bun`, `--silent`, `--verbose`, `--no-install` | | each `-p` value; else the package word |
| `uvx` | `--from`, `--with`, `--python`, `-p`, `--exclude-newer` | `--isolated`, `--no-cache`, `-n`, `--quiet`, `-q`, `--verbose`, `-v`, `--offline`, `--refresh`, `--no-progress`, `--native-tls` | `--with-requirements`, `--with-editable` | `--from` and each `--with`; without `--from`, the word is `name@1.2.3` |
| `pipx run` | `--spec`, `--python` | `--no-cache`, `--verbose`, `-v`, `--quiet`, `-q`, `--system-site-packages` | `--pip-args`; any subcommand but `run` | `--spec`; without it, the word is `name==1.2.3` |
| `docker run`, `podman run`, `nerdctl run`, `finch run` | `-e`, `--env`, `--env-file`, `-v`, `--volume`, `--mount`, `--name`, `--network`, `--net`, `-w`, `--workdir`, `-u`, `--user`, `--entrypoint`, `--platform`, `--pull`, `-m`, `--memory`, `--cpus`, `-l`, `--label`, `--add-host`, `--cap-add`, `--cap-drop`, `--security-opt`, `--tmpfs`, `-h`, `--hostname`, `--dns`, `--ulimit`, `--shm-size`, `--log-driver`, `--log-opt`, `--userns`, `--pids-limit` | `-i`, `--interactive`, `--rm`, `--init`, `--read-only`, `-q`, `--quiet`, `--privileged`, `--no-healthcheck` | `-t`, `--tty`, `-d`, `--detach`; any subcommand but `run`; `-i` and `--rm` are required | the image: a tag other than `latest` after the last `/`, or `@sha256:` and 64 hex digits |
| `go run`, the function `go` | | | | each word that is a module query (a host with a dot, a path, then `@VERSION`) names `vX.Y.Z`; a word such as an email address is not one, and any other `go` command is not checked |
| `python`, `python3`, `python3.N` with `-m pipx` or `-m uv` among the options before the script (`-W` and `-X` take a value) | | | always: `PYTHON -m MODULE is not accepted: it can download and run a package that ksproxy cannot see pinned; use X`, X is `pipx run with an exact version` or `uvx with an exact version`; any other module is not checked | |
| `npm`, `pnpm`, `pnpx`, `yarn`, `bun`, `uv`, `deno`, `dnx`, `pixi`, `mise`, `corepack` | | | always, whatever the words: `PROGRAM is not accepted: it can download and run a package that ksproxy cannot see pinned; use X`, where PROGRAM is the base name as written and X is in the table below | |

| Program | X |
|---|---|
| `npm`, `pnpm`, `pnpx`, `yarn` | `npx with an exact version` |
| `bun` | `bunx with an exact version` |
| `uv` | `uvx with an exact version, or python for a script of your own` |
| `deno` | `npx with an exact version, or node for a script of your own` |
| `dnx`, `pixi`, `mise`, `corepack` | `npx, bunx, uvx or pipx run with an exact version, or a program you installed` |

### pinProblem and readOptions

```mermaid
flowchart TD
    P1["pinProblem of argv"] --> P2["the base name of argv 0, in lower case"]
    P2 --> P3{"npx, bunx, uvx, pipx, docker, podman, nerdctl, finch or go?"}
    P3 -->|"yes"| P4["the check of that runner on the other words"]
    P3 -->|"no"| P5{"npm, pnpm, pnpx, yarn, bun, uv, deno, dnx, pixi, mise or corepack?"}
    P5 -->|"yes"| E1["PROBLEM: PROGRAM is not accepted, it can download and run a package unseen, use X"]
    P5 -->|"no"| P7{"a Python, and pythonModule finds -m pipx or -m uv before its script?"}
    P7 -->|"yes"| E4["PROBLEM: PYTHON -m MODULE is not accepted, use pipx run or uvx"]
    P7 -->|"no"| P6["OK null: the owner's own program"]
    R1["readOptions of the words, the table and the runner"] --> R2{"for each word: --?"}
    R2 -->|"yes"| R3["the options end, the next word is the positional"]
    R2 -->|"no"| R4{"does not start with a dash, or is a lone dash?"}
    R4 -->|"yes"| R3b["the options end at this word, the positional"]
    R4 -->|"no"| R5["the name: up to = for a long option"]
    R5 --> R6{"refused?"}
    R6 -->|"yes"| E2["PROBLEM: RUNNER NAME and the reason"]
    R6 -->|"no"| R7{"takes a value?"}
    R7 -->|"yes"| R8["the value after =, or the next word. None: PROBLEM: RUNNER NAME needs a value"]
    R7 -->|"no"| R9{"a flag of the table, without =?"}
    R9 -->|"yes"| R10["kept"]
    R9 -->|"no"| E3["PROBLEM: ksproxy does not know the option WORD of RUNNER, it reads every option so that nothing unpinned runs"]
```

### npmRunner, uvx, pipx, containerRunner and imageProblem

```mermaid
flowchart TD
    N1["npmRunner of a table and the runner, for npx and bunx"] --> N2["readOptions. unpinnedSpec: the first -p or --package value that pinnedNpm refuses"]
    N2 -->|"one"| E1["PROBLEM: RUNNER -p VALUE has no exact version, write the package as name@1.2.3"]
    N2 --> N3{"a positional word?"}
    N3 -->|"no"| E2["PROBLEM: RUNNER names nothing to run"]
    N3 -->|"yes"| N4{"no -p given and the word not pinnedNpm?"}
    N4 -->|"yes"| E3["PROBLEM: RUNNER runs WORD without an exact version"]
    N4 -->|"no"| N5["OK null"]
    U1["uvx"] --> U2["readOptions. unpinnedSpec of --from and every --with with pinnedPython"]
    U2 --> U3["then a positional, and without --from it must be name@version, else the same PROBLEM texts with the uvx hint"]
    X1["pipx"] --> X2{"the first word run?"}
    X2 -->|"no"| E4["PROBLEM: pipx is accepted only as pipx run"]
    X2 -->|"yes"| X3["readOptions of the rest. --spec through pinnedPython. Without --spec the word must be name==version"]
    C1["containerRunner, for docker and podman"] --> C2{"the first word run?"}
    C2 -->|"no"| E5["PROBLEM: RUNNER is accepted only as RUNNER run -i --rm IMAGE:TAG"]
    C2 -->|"yes"| C3["readOptions. -i or --interactive needed, so the server reads its messages. --rm needed, so no container stays"]
    C3 --> C4["no image word: PROBLEM: RUNNER run names no image. Else imageProblem"]
    I1["imageProblem"] --> I2{"an at sign in the image?"}
    I2 -->|"yes"| I3["OK only with sha256 and 64 hex digits at the end"]
    I2 -->|"no"| I4["the tag: after the colon of the part after the last slash. None, latest or an odd tag:<br/>PROBLEM: RUNNER runs the image IMAGE without a fixed tag"]
```

The exact texts. RUNNER is `npx`, `bunx`, `uvx`, `pipx run`, `docker run` or `podman run` as the table above names it, except in the two rows marked bare, where it is `docker` or `podman` alone. NAME is the option and VALUE its value. WORD is the option or the package word as written. Each text that ends in `HINT` is followed by `; ` and the hint of its runner.

| Text | When |
|---|---|
| `PROGRAM is not accepted: it can download and run a package that ksproxy cannot see pinned; use X` | the program is `npm`, `pnpm`, `pnpx`, `yarn`, `bun`, `uv`, `deno`, `dnx`, `pixi`, `mise` or `corepack`, whatever its words |
| `PYTHON -m MODULE is not accepted: it can download and run a package that ksproxy cannot see pinned; use X` | a Python with `-m pipx` or `-m uv` before its script |
| `go run runs WORD without an exact version; write the module as path@v1.2.3` | a module query of `go run` without `vX.Y.Z` |
| `RUNNER NAME REASON` | an option the table refuses, with the reason of the table |
| `RUNNER NAME needs a value` | an option with a value that is last |
| `ksproxy does not know the option WORD of RUNNER; it reads every option so that nothing unpinned runs` | an option the table does not hold |
| `RUNNER NAME VALUE has no exact version; HINT` | a `-p`, `--package`, `--from`, `--with` or `--spec` value that is not pinned |
| `RUNNER names nothing to run; HINT` | `npx`, `bunx`, `uvx` or `pipx run` with options, or with nothing, and no package word |
| `RUNNER runs WORD without an exact version; HINT` | the package word is not pinned, and no `-p`, `--from` or `--spec` was given |
| `pipx is accepted only as pipx run; HINT` | `pipx` with another first word |
| `RUNNER is accepted only as RUNNER run -i --rm IMAGE:TAG` | `docker` or `podman` (bare RUNNER) with another first word |
| `RUNNER needs -i, so that the server reads its messages` | `docker run` without `-i` or `--interactive` |
| `RUNNER needs --rm, so that no container is left behind` | `docker run` without `--rm` |
| `RUNNER names no image; HINT` | `docker run` with options and no image word |
| `RUNNER runs the image IMAGE without a fixed tag; HINT` | (bare RUNNER) the image has no tag, `latest`, a tag that is not valid, or `@` without a `sha256` digest |

The four hints:

| Runner | Hint |
|---|---|
| `npx`, `bunx` | `write the package as name@1.2.3 or @scope/name@1.2.3` |
| `uvx` | `write name@1.2.3, or --from 'name==1.2.3' and the command` |
| `pipx run` | `write --spec name==1.2.3 and the command, or name==1.2.3` |
| `docker run`, `podman run` | `write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)` |

## src/kinds/mcp/export.js

What an `mcp` target gives the agent's tool list, and the file `mcp-tools.json` that `ksproxy mcp` reads it from. Only a tool a rule names is exported, and only when its definition is safe for the agent's API. The limits: `MAX_EXPORTED` (200 tools a target), `MAX_NAME` (50 characters of `TARGET__TOOL`, as Claude Code adds `mcp__ksproxy__` and the API takes at most 64), `MAX_SCHEMA_BYTES` (64 KiB), `MAX_DESCRIPTION` (1000 characters), `SESSION_BUDGET` (1 MiB of definitions a session) and `TOOLS_FILE` (`mcp-tools.json`). `isDuplicate` tells an entry of `indexTools` for a name listed more than once.

### indexTools and exportTools

```mermaid
flowchart TD
    I1["indexTools of the listed tools"] --> I2["each object with a text name, by name. A name seen again: listed twice, for every later look-up"]
    I2 --> I3["each kept tool with properties: the names of the top-level properties of its schema, or null"]
    X1["exportTools of the target, the index and the hidden texts"] --> X2["for each rule, in order: its tool"]
    X2 --> X3{"listed?"}
    X3 -->|"no"| N1["note: the server does not list the tool"]
    X3 -->|"yes, with properties"| N2["for each argument the rule names that is not a property: note: the tool declares no argument"]
    N2 --> X4{"seen already in an earlier rule?"}
    X4 -->|"yes"| X5["nothing more"]
    X4 -->|"listed twice"| N3["note: tool T is not exported, listed more than once"]
    X4 -->|"no"| D1["definitionOf, next diagram"]
    D1 -->|"a reason"| N4["note: tool T is not exported: REASON"]
    D1 -->|"a definition"| X6{"MAX_EXPORTED exported already?"}
    X6 -->|"yes"| X7["counted. At the end, note: N more tools are not exported"]
    X6 -->|"no"| X8["exported: the tool and its definition"]
```

| Note | When |
|---|---|
| `allow[N]: the MCP server does not list the tool T` | the rule N names a tool the server did not list |
| `allow[N]: the tool T declares no argument A` | the rule N names an argument that is not a top-level property of the tool |
| `tool T is not exported: the MCP server lists it more than once` | the server listed the tool twice |
| `tool T is not exported: REASON` | `definitionOf` gave a reason, the next table |
| `N more tools that the rules name are not exported: a target exports at most 200` | N tools that the rules name could not be exported because 200 were exported already |

### definitionOf

```mermaid
flowchart TD
    D1["definitionOf of the target, the tool and the hidden texts"] --> D2{"the name of letters, digits, _ and -?"}
    D2 -->|"no"| R1["REASON: the name"]
    D2 -->|"yes"| D3{"TARGET__TOOL at most MAX_NAME?"}
    D3 -->|"no"| R2["REASON: the full name is too long"]
    D3 -->|"yes"| D4{"the schema an object with type object?"}
    D4 -->|"no"| R3["REASON: no type object at the top"]
    D4 -->|"yes"| D5{"oneOf, anyOf or allOf at the top?"}
    D5 -->|"yes"| R4["REASON: a combiner at the top"]
    D5 -->|"no"| D6{"nested more than 64 levels, by tooDeep?"}
    D6 -->|"yes"| R5["REASON: nested too deep"]
    D6 -->|"no"| D11{"schemaHidesText: a hidden character in a key or in a value the server checks?"}
    D11 -->|"yes"| R7["REASON: a hidden character"]
    D11 -->|"no"| D7["agentSchema, then copySchema: the cleaned copy, after the pinned arguments are taken out"]
    D7 --> D8{"the copy larger than MAX_SCHEMA_BYTES?"}
    D8 -->|"yes"| R6["REASON: larger than 64 KiB"]
    D8 -->|"no"| D9["the description through shownText of the engine with cleaned, at most MAX_DESCRIPTION, then the prefix and trimEnd"]
    D9 --> D10["the definition: name TARGET__TOOL, description, inputSchema. Never outputSchema, annotations or title"]
    R1 --> N1["every reason goes to the note: tool T is not exported: REASON"]
    R2 --> N1
    R3 --> N1
    R4 --> N1
    R5 --> N1
    R6 --> N1
    R7 --> N1
```

| Reason, in the order they are tried | When |
|---|---|
| `its name holds characters other than letters, digits, _ and -` | the tool name has any other character |
| `TARGET__TOOL is longer than 50 characters` | the full name, with the real target and tool, is longer than `MAX_NAME` |
| `its input schema does not have type "object" at the top` | the schema is not an object, or its `type` is not `object` |
| `its input schema has oneOf, anyOf or allOf at the top` | the schema has any of the three keys |
| `its input schema is nested more than 64 levels deep` | `tooDeep` of the schema with the limit 64 |
| `its input schema holds a hidden character (a control, format or variation selector character) in a key or in a value other than a description or a title` | `schemaHidesText` of the schema: a hidden character in any key, or in any text that is not the value of a `description` or a `title` key |
| `its input schema is larger than 64 KiB` | the cleaned copy, after the pinned arguments are taken out, is larger than `MAX_SCHEMA_BYTES` as JSON |

The description of a definition is `[from the MCP server "TARGET"] ` and the server's description. The server's description has every secret hidden, is cleaned, has every secret hidden again and is clipped to 1000 characters (`shownText`), in that order, so a secret that crosses the clip shows no piece; the prefix is not counted in the 1000; the whole text is then trimmed at its end.

The hidden characters are one set, `HIDDEN_CHARS`, both for cleaning and for refusing: control characters but the newline and the tab, format characters (direction marks, Unicode tags, zero-width marks), lone surrogates, U+2028, U+2029, and the variation selectors U+FE00 to U+FE0F and U+E0100 to U+E01EF. In a description or a title they are removed, as these are only read; anywhere else in a schema (a property name, a default, an enum value, an example, a pattern) they cannot be removed without changing what the server checks, so the tool is not exported. A newline or a tab in a value is not hidden.

### cleanText, schemaHidesText, agentSchema, copySchema, placeOf, hiddenNumber and secretNumbers

```mermaid
flowchart TD
    T1["cleanText of a text and the hidden texts"] --> T2["every hidden text replaced by the hidden marker first, so a tab or a hidden character inside a secret does not save it"]
    T2 --> T4["cleaned: tabs as spaces, then every character of HIDDEN_CHARS removed"]
    T4 --> T3["then every hidden text replaced again: removing a character can join the pieces of one"]
    H1["schemaHidesText of a schema, with a stack, no recursion"] --> H2{"a key, at any level, that holdsHidden: a character of HIDDEN_CHARS?"}
    H2 -->|"yes"| H3["true"]
    H2 -->|"no"| H4{"a text that holdsHidden and is not the value of a description or a title key?"}
    H4 -->|"yes"| H3
    H4 -->|"no, for every value"| H5["false"]
    D1["tooDeep and MAX_JSON_DEPTH, 64 levels, from src/kinds/shared.js"] --> D2["the input schema checked with them, see the shared.js section"]
    A1["agentSchema of the schema and the pinned arguments"] --> A2["a shallow copy, the pinned names out of the top-level properties and required"]
    E1["the description of a definition"] --> E2["the server's description through cleanText, clipped to MAX_DESCRIPTION, then the prefix from the MCP server TARGET in brackets, then trimmed at the end"]
```

```mermaid
flowchart TD
    C1["copySchema of a value, the hidden texts with their secretNumbers, and the place, KEYWORDS at the top"] --> C2{"an array?"}
    C2 -->|"yes"| C3["each item copied in the same place, an item LEFT_OUT not kept"]
    C2 -->|"no"| C4{"an object?"}
    C4 -->|"yes"| C5["Object.fromEntries: each key hidden, a key such as __proto__ stays an ordinary key"]
    C5 --> C6["a text under description or title through cleanText, every other value copied in placeOf its key, an entry LEFT_OUT not kept"]
    C4 -->|"no"| C8{"a number?"}
    C8 -->|"yes"| N1["hiddenNumber"]
    C8 -->|"no"| C7["a text hidden, a boolean or null as it is"]
    P1["placeOf a key in a place"] --> P2{"VALUES, or KEYWORDS and the key default, enum, const or examples?"}
    P2 -->|"yes"| P3["VALUES: data, at any depth"]
    P2 -->|"no"| P4{"KEYWORDS and the key properties, patternProperties, defs, definitions, dependentSchemas or dependencies?"}
    P4 -->|"yes"| P5["NAMES: its keys are names, its values schemas"]
    P4 -->|"no"| P6["KEYWORDS: a property named default is a schema, not data"]
    N1 --> N2["its text as JSON writes it: all of it hidden when the number is one of secretNumbers, else every hidden text hidden in it"]
    N2 --> N3{"the text changed?"}
    N3 -->|"no"| N4["the number as it is"]
    N3 -->|"yes, in VALUES"| N5["that text, a string, in place of the number"]
    N3 -->|"yes, elsewhere"| N6["LEFT_OUT: the schema needs a number there, so the keyword or item goes"]
    S1["secretNumbers of the hidden texts"] --> S2["each one written as a decimal number, as Number reads it, when finite: a long one is rounded as JSON.parse rounds it"]
    S2 --> S3["only a number whose JSON text has SHORT_NUMBER, 8, characters or more: 42 of the secret 00000042 would tell its value"]
```

### toolsFileText

```mermaid
flowchart TD
    F1["toolsFileText of the opened entries, the pid and start time, and cut"] --> F2{"no entry?"}
    F2 -->|"yes"| F3["null: no file"]
    F2 -->|"no"| F4["for each entry in list order, each exported tool in order"]
    F4 --> F5["the bytes of its definition as JSON added to what is used"]
    F5 --> F6{"over SESSION_BUDGET, or a definition before was?"}
    F6 -->|"yes"| F7["the list ends here: this and every later tool left out"]
    F6 -->|"no"| F8["kept: target, tool, timeoutSeconds of the target, definition"]
    F7 --> F9["each entry that lost tools: cut of the entry and how many"]
    F8 --> F9
    F9 --> F10["OK: one line of compact JSON: version 1, pid, processStartedAt, tools, then a newline"]
```

`mcp-tools.json` is `{ "version": 1, "pid": PID, "processStartedAt": MS or null, "tools": [{ "target", "tool", "timeoutSeconds", "definition": { "name", "description", "inputSchema" } }] }`: the pid and the start time are those of the process that runs `start`, as `session.json` holds them, so a reader can tell a file left by an earlier run.

## src/kinds/mcp/answer.js

One outcome of `callTool` as the result that `perform` gives the core, `answerOf(outcome, { maxBytes, seconds })`: `{ exitCode, stdout, stderr, timedOut?, truncated?, ownStderr? }`. The core writes it as `exit code: N` and the two streams, hides every secret value of the target and fits the output to its limit. `exitCode` is 0 for a result, 1 for a result with `isError` and for every failure except a time limit, which gives `null` with `timedOut`. `endText`, exported from the engine `src/kinds/engines/mcp-client.js` and used here, gives the end of a server as a sentence, `cutBytes` the first bytes of a text, `INPUT_REQUIRED` the text of a server that asked for input. `plain` passes a text of the server that is not the answer itself through `shownText` of the engine, with the hidden texts that `perform` gives (the secret values of the target and their forms): each hidden first, then `asSpaces` turns each control character, U+2028, U+2029 and each direction mark into a space, each hidden again, and only then the clip. Nothing is dropped at the end or at the clip for being a start of a secret: the agent can make a server repeat a guess in an error message or a link, and such a drop told whether the guess starts a secret. The clip edge moves with the length of the agent's own arguments when a server echoes them, so a secret clipped before it was hidden would show all but its last character. `failed` makes a failure with exit code 1. The answer itself is cut only at its end, and the result is then marked `truncated`, so the core leaves out the end of the stream, where a secret can be cut. A time limit gives `ownStderr: true`: its stderr is the whole note that this file wrote, and the core shows it whole (see `fitStreams` in the `src/tools.js` section).

### answerOf

```mermaid
flowchart TD
    A1["answerOf of the outcome"] --> A2{"a result?"}
    A2 -->|"yes"| R1["resultText, next diagram"]
    A2 -->|"no"| A3{"timedOut?"}
    A3 -->|"yes"| A4["exit null, timedOut, ownStderr, stderr: the MCP server did not answer within N seconds"]
    A3 -->|"no"| A5{"rpcError?"}
    A5 -->|"yes"| A6["the message through plain, hidden then clipped, 1000 characters. Empty after cleaning: the without a message text.<br/>It starts ksproxy cannot send this call: as it is. Else: the MCP server answered with an error: the message"]
    A5 -->|"no"| A7{"httpError?"}
    A7 -->|"yes"| A8["the MCP server answered HTTP STATUS, then retry after N seconds for a whole number of seconds. Never the body"]
    A7 -->|"no"| A9["unreachable: the MCP server could not be reached, then a colon and the reason when it is a text. cutOff: the answer of the MCP server was cut off"]
    A9 --> A10["ended: endText of the engine, the MCP server stopped, exit N or signal S, or the connection closed. inputRequired: INPUT_REQUIRED"]
    A10 --> A11["tooLarge: the answer of the MCP server was too large to read. Anything else: the MCP server gave an answer that ksproxy cannot read"]
```

| Stderr | When |
|---|---|
| `the MCP server did not answer within N seconds` | `timedOut`, with exit code null |
| `the MCP server answered with an error: MESSAGE` | `rpcError`, whatever the code. This includes the engine's own errors, `the MCP server sent a line that is not JSON` (-32700) and `the MCP server sent an answer without a result` (-32603) |
| `the MCP server answered with an error, without a message` | `rpcError` whose message is empty after `plain` and trimming |
| `ksproxy cannot send this call: ...` | `rpcError` whose message starts so: given as it is, without the prefix |
| `the MCP server answered HTTP STATUS` and `, retry after N seconds` | `httpError`, the second part for a whole number of seconds that is 0 or more. STATUS is `?` when it is not a whole number |
| `the MCP server could not be reached` and `: REASON` | `unreachable`, the reason when there is one (the fixed list of `reachReason`, see kinds/mcp.md) |
| `the answer of the MCP server was cut off` | `cutOff` |
| `the MCP server stopped (signal S)`, `the MCP server stopped (exit N)` | `ended`, a signal first, then an exit code |
| `the connection to the MCP server was closed` | `ended` with neither a code nor a signal |
| `the server asked for input, which ksproxy does not give` | `inputRequired` |
| `the answer of the MCP server was too large to read` | `tooLarge` |
| `the MCP server gave an answer that ksproxy cannot read` | none of the above |

### resultText and partText

```mermaid
flowchart TD
    R1["resultText of a result, truncated, maxBytes and the hidden texts"] --> R2["the content parts, none when it is not a list, each through partText, joined by newlines"]
    R2 --> R3{"no part with text, hasText, and a structuredContent?"}
    R3 -->|"yes"| R4["structuredText: compact JSON added, or a line saying it is nested more than MAX_ANSWER_DEPTH, 1000 levels, by tooDeep, or cannot be written as JSON, a BigInt"]
    R3 -->|"no"| R5["the parts alone"]
    R4 --> R6["cutBytes at maxBytes, never in a character"]
    R5 --> R6
    R6 --> R7["exit 1 with isError true, else 0. truncated when the engine or the cut left something out"]
    P1["partText of a part"] --> P2{"type?"}
    P2 -->|"text"| P3["its text, or a line: a text part without text, not shown"]
    P2 -->|"image or audio"| P4["one line: TYPE, mimeOf, decodedBytes of the base64 data, not shown"]
    P2 -->|"resource"| P5["its text, or one line: resource, mimeOf, decodedBytes of the blob, not shown"]
    P2 -->|"resource_link"| P6["one line: link, the URI through plain, hidden then clipped, 1000 characters"]
    P2 -->|"anything else"| P7["one line: a part of type T through plain, 100 characters, not shown. Not an object: a part that is not an object, not shown"]
    M1["mimeOf: the MIME type through plain, hidden then clipped, 100 characters, or no type"] --> P4
    B1["decodedBytes: three quarters of the length less the padding, without decoding"] --> P4
```
